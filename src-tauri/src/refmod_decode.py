"""DEAS-owned RefMod reader: header-only member facts and the stored latent of one member.

Core's VAEDecode/VAEDecodeAudio do the decode; nothing here samples, writes or changes a RefMod.
Name lookup and metadata follow the DaSiWa pack's `helper_refmod_format.py` (folders, `refmod_meta`,
sidecar JSON, `latent` versus `ref_N` keys), so both list the same files.
"""
import asyncio
import json
import logging
import math
import os

META_KEYS = ("refmod_meta", "audio_refmod_meta")
KINDS = ("image", "video", "audio")
DTYPES = ("F16", "BF16", "F32", "F64")
FPS = 24  # the MiniMax H3 VAE's own rate; RefMods store no other
LATENTS_PER_SECOND = 40  # H3 audio VAE: 32 kHz, 800 samples per latent
# Decoded float32 RGB held by Core in RAM, and the longest sound; checked before any tensor is read.
MAX_PIXEL_BYTES = 4 * 1024 ** 3
MAX_AUDIO_LATENTS = 600 * LATENTS_PER_SECOND


def roots():
    import folder_paths
    found = []
    try:
        found.extend(folder_paths.get_folder_paths("refmods"))
    except Exception:
        pass  # category not registered: only models/refmods is searched
    found.append(os.path.join(folder_paths.models_dir, "refmods"))
    seen, result = set(), []
    for root in found:
        root = os.path.abspath(os.path.expanduser(root))
        identity = os.path.normcase(os.path.realpath(root))
        if identity not in seen:
            seen.add(identity)
            result.append(root)
    return result


def locate(name):
    parts = name.split("/") if isinstance(name, str) else []
    if (not parts or len(name) > 1024 or any(part in ("", ".", "..") or part != part.strip() for part in parts)
            or any(c in "\\:%" or ord(c) < 32 for c in name)):
        raise ValueError("Invalid RefMod name")
    for root in roots():
        folder = os.path.join(root, *parts[:-1])
        wanted = parts[-1] + ".safetensors"
        exact = os.path.join(folder, wanted)
        if os.path.isfile(exact):
            return exact
        try:
            match = next((f for f in os.listdir(folder) if f.casefold() == wanted.casefold()), None)
        except OSError:
            continue
        if match and os.path.isfile(os.path.join(folder, match)):
            return os.path.join(folder, match)
    raise ValueError("This RefMod is no longer in the refmods folders")


def identity(path):
    """Changes whenever the file is replaced or edited, so a decode never reads another bundle."""
    stat = os.stat(path)
    return f"{stat.st_mtime_ns}-{stat.st_size}"


def _metadata(handle, path):
    header = handle.metadata() or {}
    for key in META_KEYS:
        if key in header:
            return json.loads(header[key])
    sidecar = os.path.splitext(path)[0] + ".json"
    if os.path.isfile(sidecar) and os.path.getsize(sidecar) <= 16 * 1024 ** 2:
        with open(sidecar, encoding="utf-8") as handle:
            return json.load(handle)
    return None


def _entries(meta):
    if isinstance(meta, dict) and meta.get("kind") != "bundle":
        entries = [meta]
    else:
        entries = meta.get("members") if isinstance(meta, dict) and meta.get("_format_version") == 5 else None
    if (not isinstance(entries, list) or not 1 <= len(entries) <= 256
            or not all(isinstance(m, dict) and m.get("kind") in KINDS for m in entries)):
        raise ValueError("This RefMod has no supported metadata")
    return entries


def _stills(meta, frames):
    """How many separate pictures a `stack` member holds. Its latents are unrelated stills placed on the
    time axis; one video decode would blend neighbours into each other. 0 = a real clip."""
    if meta.get("source") != "stack":
        return 0
    shapes = [part.strip().split("x")[0] for part in str(meta.get("source_shape", "")).split("+")]
    return frames if len(shapes) == frames and all(s == "1" for s in shapes) else 0


def _describe(index, meta, shape, dtype):
    text = meta.get("description")
    fact = {"index": index, "kind": meta["kind"], "description": text[:2000] if isinstance(text, str) else ""}
    sound = meta["kind"] == "audio"
    valid = shape is not None and dtype in DTYPES and all(size > 0 for size in shape)
    if sound:
        valid = valid and len(shape) == 4 and tuple(shape[:3]) == (1, 32, 2)
    else:
        valid = (valid and len(shape) == 5 and tuple(shape[:2]) == (1, 24)
                 and (meta["kind"] == "video" or shape[2] == 1))
    if not valid:
        return {**fact, "output": meta["kind"], "problem": "layout"}
    if sound:
        fact.update(output="audio", seconds=shape[3] / LATENTS_PER_SECOND)
        return {**fact, "problem": "too-large"} if shape[3] > MAX_AUDIO_LATENTS else fact
    time, height, width = shape[2], shape[3] * 16, shape[4] * 16
    pictures = 1 if time == 1 else _stills(meta, time)
    # Four frames per latent; the first latent of every five keeps one (17k+5 frames for 5k+2 latents).
    frames = pictures or 4 * time - 3 * math.ceil(time / 5)
    fact.update(width=width, height=height)
    fact.update({"output": "image", "pictures": pictures} if pictures else
                {"output": "video", "frames": frames, "seconds": frames / FPS})
    return {**fact, "problem": "too-large"} if frames * width * height * 12 > MAX_PIXEL_BYTES else fact


def _sound_of(entries, facts, index):
    """The audio member encoded from the same clip as this video: Create RefMod stores it directly after."""
    if index + 1 >= len(entries) or facts[index]["output"] != "video" or facts[index + 1]["kind"] != "audio":
        return None
    a, b = entries[index], entries[index + 1]
    keys = ("source_item_id", "source", "source_refmod", "source_audio", "source_media_mode", "trim_start", "trim_end")
    together = a.get("source_media_mode") == "video_audio" or a.get("source_audio")
    same = a.get("source_item_id") and a.get("source") and all(a.get(k) == b.get(k) for k in keys)
    return index + 1 if together and same and not facts[index + 1].get("problem") else None


def _read(name):
    from safetensors import safe_open
    path = locate(name)
    before = identity(path)
    with safe_open(path, framework="pt", device="cpu") as handle:
        meta = _metadata(handle, path)
        entries, keys = _entries(meta), set(handle.keys())
        facts = []
        for index, entry in enumerate(entries):
            key = f"ref_{index}" if meta["kind"] == "bundle" else "latent"
            part = handle.get_slice(key) if key in keys else None
            facts.append(_describe(index, entry, part and list(part.get_shape()), part and str(part.get_dtype())))
    for index, fact in enumerate(facts):
        sound = _sound_of(entries, facts, index)
        if sound is not None:
            fact["sound"] = sound
    if identity(path) != before:
        raise ValueError("This RefMod changed while it was read; open it again")
    return path, before, meta, facts


def contents(name):
    """Member facts from the file header only: no tensor, VAE or GPU is touched."""
    _, stamp, meta, facts = _read(name)
    text = meta.get("description")
    return {"name": name, "identity": stamp, "description": text[:2000] if isinstance(text, str) else "", "members": facts}


class RefModMember:
    CATEGORY = "DEAS/internal"
    RETURN_TYPES = ("LATENT", "VAE")
    RETURN_NAMES = ("samples", "vae")
    FUNCTION = "load"

    @classmethod
    def INPUT_TYPES(cls):
        return {"required": {
            "name": ("STRING", {"default": ""}),
            "identity": ("STRING", {"default": ""}),
            "member": ("INT", {"default": 0, "min": 0, "max": 255}),
            "vae": ("VAE",),
            # Unique per request, so a repeated decode writes its files again.
            "request_id": ("STRING", {"default": ""}),
        }}

    def load(self, name, identity, member, vae, request_id):
        import torch
        from safetensors import safe_open
        path, stamp, meta, facts = _read(name)
        if stamp != identity:
            raise ValueError("This RefMod changed since its contents were read; open it again")
        if not 0 <= member < len(facts):
            raise ValueError("This RefMod has no such member")
        fact = facts[member]
        if fact.get("problem"):
            raise ValueError(f"RefMod member {member + 1} cannot be decoded: {fact['problem']}")
        sound = fact["kind"] == "audio"
        # A wrong VAE decodes to noise instead of failing, so its class decides.
        model = getattr(vae, "first_stage_model", None)
        if type(model).__name__ != ("MiniMaxH3AudioVAE" if sound else "MiniMaxH3VideoVAE") or not hasattr(model, "decoder"):
            raise ValueError(f"Choose the MiniMax H3 {'audio' if sound else 'video'} VAE; the selected file is another VAE or has no decoder")
        with safe_open(path, framework="pt", device="cpu") as handle:
            latent = handle.get_tensor(f"ref_{member}" if meta["kind"] == "bundle" else "latent").float()
        if not torch.isfinite(latent).all():
            raise ValueError(f"RefMod member {member + 1} holds invalid numbers")
        if fact["output"] == "image" and latent.shape[2] > 1:
            latent = latent.permute(2, 1, 0, 3, 4)  # [1,24,N,H,W] -> N independent stills
        return ({"samples": latent}, vae)


def register():
    from aiohttp import web
    from server import PromptServer

    @PromptServer.instance.routes.get("/deas/refmods/contents")
    async def refmod_contents(request):
        try:
            return web.json_response(await asyncio.to_thread(contents, request.query.get("name", "")))
        except ValueError as error:
            return web.json_response({"error": str(error)}, status=400)
        except Exception as error:  # damaged archive, unreadable file
            logging.warning("DEAS RefMod contents failed: %s", type(error).__name__)
            return web.json_response({"error": "This RefMod file cannot be read"}, status=400)


try:
    register()
except (ImportError, AttributeError):
    pass  # imported without a running ComfyUI server (tests)

NODE_CLASS_MAPPINGS = {"DEAS_RefModMember": RefModMember}
