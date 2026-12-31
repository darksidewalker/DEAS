"""One request per managed process, or one Prompt Forge write in `session` mode; exit releases the model and its GPU/CPU memory."""
import ctypes
import inspect
import json
import math
import os
from pathlib import Path
import random
import sys

MAX_INPUT = 1024 * 1024
MAX_OUTPUT = 1024 * 1024
# Reference pictures travel in the line as text: six of up to 12 MB (SESSION_INPUT in llm.rs).
SESSION_INPUT = 80 * 1024 * 1024
SESSION_CONTEXTS = (32768, 16384, 8192)
# Measured on real GGUFs: the cost of each context token, plus a small fixed overhead.
CONTEXT_BYTES = 215 * 1024
MODEL_OVERHEAD = 512 * 1024 * 1024


def _nvidia_bin_dirs(roots):
    """NVIDIA CUDA runtime DLL directories under the given site-packages roots.

    The cu12/cu13 wheels place them at nvidia/<cu>/bin and nvidia/<cu>/bin/<arch>;
    glob both so the layout a wheel actually used is found without hardcoding it.
    """
    import glob
    dirs = []
    for root in roots:
        for pat in (os.path.join(root, "nvidia", "*", "bin"),
                    os.path.join(root, "nvidia", "*", "bin", "*")):
            dirs.extend(d for d in glob.glob(pat) if os.path.isdir(d))
    return dirs


def _cuda_dll_dirs():
    """This environment's NVIDIA CUDA DLL dirs, for the Windows GPU offload.

    Windows only and only when the dirs exist: Linux/AMD/CPU keep their own DLL
    resolution (rpath / LD_LIBRARY_PATH), and a missing dir is simply skipped.
    """
    if sys.platform != "win32" or not hasattr(os, "add_dll_directory"):
        return []
    roots = []
    try:
        import site
        roots.extend(site.getsitepackages())
    except Exception:
        pass
    roots.append(os.path.join(sys.prefix, "Lib", "site-packages"))
    return _nvidia_bin_dirs(roots)


def load_llama():
    if os.name == "nt":
        # The CUDA wheel cannot find its runtime DLLs until torch has loaded them.
        try:
            import torch  # noqa: F401
        except ImportError:
            pass
        for d in _cuda_dll_dirs():
            try:
                os.add_dll_directory(d)
            except OSError:
                pass
    # The owned worker's working directory is the approved environment root.
    # Keep an optional local wheel separate from ComfyUI's managed packages.
    runtime = Path.cwd() / "llm-runtime"
    if runtime.exists():
        if runtime.resolve() != runtime or not (runtime / "llama_cpp" / "__init__.py").is_file():
            raise RuntimeError("Invalid local LLM runtime directory")
        sys.path.insert(0, str(runtime))
    import llama_cpp
    using_local_runtime = runtime.is_dir()
    if using_local_runtime and not Path(llama_cpp.__file__).resolve().is_relative_to(runtime):
        raise RuntimeError("The local LLM runtime was not loaded")
    # Backends packaged as separate DLLs are normally registered by Llama's
    # constructor. Register them before DEAS probes whether to request GPU layers.
    if using_local_runtime and "mmproj_path" in inspect.signature(llama_cpp.Llama).parameters:
        from llama_cpp.llama import ggml_backend_load_all_from_path

        with llama_cpp.Llama._Llama__backend_lock:
            if not llama_cpp.Llama._Llama__backend_initialized:
                llama_cpp.llama_backend_init()
                lib = Path(llama_cpp.__file__).resolve().parent / "lib"
                ggml_backend_load_all_from_path(ctypes.c_char_p(str(lib).encode("utf-8")))
                llama_cpp.Llama._Llama__backend_initialized = True
    return llama_cpp


def thinking_off(llama_cpp, model):
    """Prompt rewrites gain nothing from reasoning; templates that ask get told no."""
    template = model.metadata.get("tokenizer.chat_template")
    if not template or "enable_thinking" not in template:
        return
    eos = model.token_eos()
    model.chat_handler = llama_cpp.llama_chat_format.Jinja2ChatFormatter(
        template="{%- set enable_thinking = false -%}" + template,
        eos_token=model.detokenize([eos], special=True).decode("utf-8", "ignore"),
        bos_token=model.detokenize([model.token_bos()], special=True).decode("utf-8", "ignore"),
        stop_token_ids=[eos],
    ).to_chat_handler()


def fitting_contexts(path, mmproj=None):
    """Windows pages an oversized model to system memory instead of refusing it, so ask first."""
    try:
        import torch
        if not torch.cuda.is_available():
            return SESSION_CONTEXTS
        free = torch.cuda.mem_get_info()[0]
        size = os.path.getsize(path) + MODEL_OVERHEAD
        if mmproj:
            size += os.path.getsize(mmproj)
    except Exception:
        return SESSION_CONTEXTS
    fits = tuple(n for n in SESSION_CONTEXTS if size + n * CONTEXT_BYTES <= free)
    if not fits:
        raise MemoryError("Not enough free GPU memory")
    return fits


def projector_key(llama_cpp):
    params = inspect.signature(llama_cpp.Llama).parameters
    return next((name for name in ("mmproj_path", "mmproj") if name in params), None)


def open_model(llama_cpp, path, mmproj=None):
    """The largest context that fits: a smaller card still gets a working, shorter one."""
    key = projector_key(llama_cpp)
    kwargs = {key: mmproj} if mmproj and key else {}
    layers = -1 if llama_cpp.llama_supports_gpu_offload() else 0
    contexts = fitting_contexts(path, mmproj if kwargs else None) if layers else SESSION_CONTEXTS
    for n_ctx in contexts:
        try:
            model = llama_cpp.Llama(model_path=path, n_ctx=n_ctx, n_gpu_layers=layers, verbose=False, **kwargs)
            break
        except Exception:
            if n_ctx == contexts[-1]:
                raise
    try:
        if not kwargs:
            thinking_off(llama_cpp, model)
    except Exception:
        pass  # A model that keeps thinking is slower, not broken; the reply parser drops it.
    return model


def session_round(model, request):
    messages, tools = request["messages"], request.get("tools")
    if not isinstance(messages, list) or not messages or (tools is not None and not isinstance(tools, list)):
        raise ValueError("Invalid messages")
    # The wire shape is a JSON string; chat templates walk an object.
    for message in messages:
        for call in message.get("tool_calls") or []:
            call["function"]["arguments"] = json.loads(call["function"]["arguments"] or "{}")
    options = {key: request[key] for key in ("temperature", "top_p", "presence_penalty", "max_tokens") if request.get(key) is not None}
    if tools:
        options.update(tools=tools, tool_choice="auto")
    # llama-cpp-python derives a fixed seed when given none, so Regenerate would repeat itself.
    result = model.create_chat_completion(messages=messages, stream=False, seed=random.getrandbits(32), **options)["choices"][0]
    return {"text": result["message"].get("content") or "", "finish": result.get("finish_reason")}


def wants_pictures(messages):
    """True when any message carries image content parts (the OpenAI wire shape)."""
    return isinstance(messages, list) and any(
        isinstance(message.get("content"), list)
        and any(isinstance(p, dict) and p.get("type") == "image_url" for p in message["content"])
        for message in messages
    )


def serve():
    """One JSON line in, one out, until stdin closes. The first line names the model."""
    protocol = os.fdopen(os.dup(1), "wb")
    # Native libraries may print to fd 1 even with verbose=False; reserve stdout for JSON.
    os.dup2(2, 1)
    model = None
    vision = False
    try:
        while True:
            line = sys.stdin.buffer.readline(SESSION_INPUT + 1)
            if not line:
                return 0
            if len(line) > SESSION_INPUT:
                raise ValueError("Request too large")
            request = json.loads(line)
            stage = "model"
            try:
                if model is None:
                    path = request["modelPath"]
                    if not isinstance(path, str) or not os.path.isabs(path) or not path.lower().endswith(".gguf") or not os.path.isfile(path):
                        raise ValueError("Invalid model")
                    mmproj = request.get("mmproj")
                    if mmproj is not None and (not isinstance(mmproj, str) or not os.path.isabs(mmproj) or not mmproj.lower().endswith(".gguf") or not os.path.isfile(mmproj)):
                        raise ValueError("Invalid projector")
                    stage = "runtime"
                    llama_cpp = load_llama()
                    stage = "load"
                    vision = bool(mmproj and projector_key(llama_cpp))
                    model = open_model(llama_cpp, path, mmproj)
                    reply = {"ready": True, "context": model.n_ctx()}
                else:
                    stage = "failed"
                    if wants_pictures(request.get("messages")) and not vision:
                        reply = {"error": "vision_runtime" if mmproj else "no_vision"}
                    else:
                        reply = session_round(model, request)
            except Exception as error:
                # Never expose exception text: tokenizer/model errors can contain the user's prompt.
                reply = {"error": "memory" if isinstance(error, MemoryError) else "context" if "exceed context" in str(error) else stage,
                         # The type name only (for DEAS Logs); the message stays private.
                         "kind": type(error).__name__}
            protocol.write(json.dumps(reply, ensure_ascii=True).encode("utf-8") + b"\n")
            protocol.flush()
    finally:
        if model is not None:
            model.close()


def generate(payload):
    request = payload["request"]
    path = payload["modelPath"]
    if not isinstance(path, str) or not os.path.isabs(path) or not path.lower().endswith(".gguf") or not os.path.isfile(path):
        raise ValueError("Invalid model")
    wanted = request.get("contextTokens", 4096)
    if type(wanted) is not int or wanted not in (4096,) + SESSION_CONTEXTS:
        raise ValueError("Invalid context")
    tokens, temperature = request["maxTokens"], request["temperature"]
    if type(tokens) is not int or not 1 <= tokens < 4096:
        raise ValueError("Invalid token budget")
    if type(temperature) not in (int, float) or not math.isfinite(temperature) or not 0 <= temperature <= 2:
        raise ValueError("Invalid temperature")
    system, prompt = request["system"], request["prompt"]
    if not isinstance(system, str) or not isinstance(prompt, str) or not prompt.strip() or "\0" in system + prompt or len((system + prompt).encode("utf-8")) > 128 * 1024:
        raise ValueError("Invalid prompt")
    llama_cpp = load_llama()
    layers = -1 if llama_cpp.llama_supports_gpu_offload() else 0
    # The asked window, else the largest smaller one that fits the free memory; 4096 always remains as the last try.
    larger = ()
    if wanted > 4096:
        try:
            larger = fitting_contexts(path) if layers else SESSION_CONTEXTS
        except MemoryError:
            larger = ()
    contexts = sorted({n for n in larger if 4096 < n <= wanted}, reverse=True) + [4096]
    model = None
    for n_ctx in contexts:
        try:
            model = llama_cpp.Llama(model_path=path, n_ctx=n_ctx, n_gpu_layers=layers, verbose=False)
            break
        except Exception:
            if n_ctx == contexts[-1]:
                raise
    try:
        # `json`: constrain decoding to one JSON object (planner steps); small models otherwise unbalance brackets.
        extra = {"response_format": {"type": "json_object"}} if request.get("json") is True else {}
        result = model.create_chat_completion(
            messages=[{"role": "system", "content": system}, {"role": "user", "content": prompt}],
            max_tokens=tokens, temperature=temperature, stream=False, seed=random.getrandbits(32), **extra,
        )
        text = result["choices"][0]["message"]["content"]
        if not isinstance(text, str) or not text.strip() or "\0" in text or len(text.encode("utf-8")) > MAX_OUTPUT:
            raise ValueError("Invalid model response")
        return {"text": text}
    finally:
        model.close()


def main():
    try:
        if sys.argv[1:] == ["session"]:
            return serve()
        raw = sys.stdin.buffer.read(MAX_INPUT + 1)
        if len(raw) > MAX_INPUT:
            raise ValueError("Request too large")
        payload = json.loads(raw)
        # Native libraries may print to fd 1 even with verbose=False; reserve stdout for JSON.
        output = os.dup(1)
        try:
            os.dup2(2, 1)
            result = generate(payload)
            encoded = json.dumps(result, ensure_ascii=True).encode("utf-8")
            if len(encoded) > MAX_OUTPUT:
                raise ValueError("Response too large")
            with os.fdopen(os.dup(output), "wb") as protocol:
                protocol.write(encoded)
        finally:
            os.close(output)
    except Exception as error:
        # Never expose exception text: tokenizer/model errors can contain the user's prompt.
        # The type name alone is logged by DEAS.
        sys.stderr.write(f"Local LLM worker failed: {type(error).__name__}\n")
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
