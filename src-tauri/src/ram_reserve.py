"""DEAS RAM reserve: free host RAM for a large stage BEFORE it allocates, sparing the models it needs.

ComfyUI checks its RAM headroom only between nodes and before model loads, so a node that allocates a
whole video in one call (RelayVSR `VSRDecode`: 2432x1408x192 float32 = 7.9 GB) can push the host into
swap first (incident 2026-12-16). DEAS inserts `DEAS_RamReserve` as a pass-through right before such a
node: it sizes the coming allocation, then releases, in this order, until the target is free:

1. old-workflow cache entries (ComfyUI's own inactive-only cache release),
2. pinned RAM copies of models the running prompt does not use,
3. pinned RAM copies of models the prompt used earlier but that are idle now (e.g. the text encoder).

Models handed to `keep` (the next stage's own model/VAE) and any model marked active are never
touched. Releasing a pin drops only the RAM copy of the weights; GPU residency stays and the weights
are re-read from the model file when that model runs again. Nothing is globally unloaded.

`POST /deas/ram/release {"target_available": bytes}` runs only tier 2 for DEAS's pressure watchdog.
"""

import gc
import logging

import comfy.memory_management as memory_management
import comfy.model_management as model_management
import comfy.system_memory as system_memory
from aiohttp import web
from server import PromptServer

GIB = 1024 ** 3
MIB = 1024 ** 2
_TIERS = ("FAST_PIN_SUBSETS", "PIN_SUBSETS", "LOADED_PIN_SUBSETS")
_LOG = "[DEAS RAM reserve]"


class _Any(str):
    def __ne__(self, other):
        return False


ANY = _Any("*")


def available():
    return system_memory.virtual_memory_available()


def _model_id(obj):
    patcher = getattr(obj, "patcher", obj)  # VAE/CLIP wrap a ModelPatcher
    inner = getattr(patcher, "model", None)
    return id(inner) if inner is not None else None


def release_pins(target, keep_ids=(), include_prompt=True):
    """Release pinned RAM of idle models until `target` bytes are available. Returns bytes freed (estimate)."""
    freed = 0
    prompt_tiers = (False, True) if include_prompt else (False,)
    for in_prompt in prompt_tiers:
        for tier in _TIERS:
            subsets = getattr(model_management, tier, None)
            if subsets is None:
                continue
            for loaded in list(model_management.current_loaded_models):
                shortfall = target - available()
                if shortfall <= 0:
                    return freed
                patcher = loaded.model
                if patcher is None or not patcher.is_dynamic():
                    continue
                if id(patcher.model) in keep_ids:
                    continue
                pins = patcher.model.dynamic_pins.get(patcher.load_device)
                if not pins or not pins.get("hostbufs_initialized") or pins.get("active"):
                    continue
                if (pins.get("prompt_refs", 0) > 0) != in_prompt:
                    continue
                try:
                    freed += patcher.partially_unload_ram(shortfall + 512 * MIB, subsets=subsets) or 0
                except Exception:  # a release failure must never fail the generation
                    logging.warning("%s pin release failed for %s", _LOG, type(patcher.model).__name__, exc_info=True)
    return freed


def reserve(need, keep=()):
    headroom = max(int(getattr(memory_management, "RAM_CACHE_HEADROOM", 0) or 0), 2 * GIB)
    target = need + headroom
    before = available()
    if before >= target:
        logging.info("%s need=%.1f GiB available=%.1f GiB: nothing to free", _LOG, need / GIB, before / GIB)
        return
    release_cache = getattr(memory_management, "extra_ram_release", None)
    if release_cache is not None:
        release_cache(target)  # inactive (older workflow) cache entries only
    keep_ids = {i for i in (_model_id(k) for k in keep if k is not None) if i is not None}
    release_pins(target, keep_ids)
    gc.collect()
    after = available()
    level = logging.INFO if after >= target else logging.WARNING
    logging.log(level, "%s need=%.1f GiB available %.1f -> %.1f GiB (target %.1f GiB)%s", _LOG, need / GIB,
                before / GIB, after / GIB, target / GIB,
                "" if after >= target else "; still short, the stage may swap")


def decode_bytes(latent, vae):
    """Bytes of the frames `vae` decodes from this latent, 0 when it cannot say.

    The prepared graph only knows the requested canvas; a latent upscale in between (H3 Regenerate
    800x448 -> 2560x1440) makes the decode ten times larger than that."""
    samples = latent.get("samples") if isinstance(latent, dict) else None
    size = getattr(getattr(vae, "first_stage_model", None), "decode_output_shape", None)
    if samples is None or size is None:
        return 0
    try:
        if getattr(samples, "is_nested", False):  # video + audio
            samples = samples.unbind()[0]
        total = model_management.intermediate_dtype().itemsize
        for edge in size(samples.shape):
            total *= int(edge)
        return total
    except Exception:
        logging.warning("%s cannot size this decode; using the requested canvas", _LOG, exc_info=True)
        return 0


class RamReserve:
    @classmethod
    def INPUT_TYPES(cls):
        return {
            "required": {
                "value": (ANY, {"tooltip": "Passed through unchanged; wire the next stage's input through here."}),
                "extra_bytes": ("INT", {"default": 0, "min": 0, "max": 2 ** 62}),
            },
            "optional": {
                "images": ("IMAGE", {"tooltip": "Frames whose scaled copy the next stage allocates."}),
                "scale": ("INT", {"default": 1, "min": 1, "max": 8}),
                "keep": (ANY, {"tooltip": "Model/VAE the next stage runs; its RAM copy is never released."}),
            },
        }

    RETURN_TYPES = (ANY,)
    FUNCTION = "run"
    CATEGORY = "DEAS/internal"

    def run(self, value, extra_bytes=0, images=None, scale=1, keep=None):
        need = max(int(extra_bytes), decode_bytes(value, keep))
        if images is not None and hasattr(images, "shape") and len(images.shape) == 4:
            frames, height, width, channels = images.shape
            element = model_management.intermediate_dtype().itemsize
            need += int(frames) * int(height) * scale * int(width) * scale * int(channels) * element
        if need > 0:
            try:
                reserve(need, keep=(keep,))
            except Exception:
                logging.warning("%s reserve failed; the stage runs without it", _LOG, exc_info=True)
        return (value,)


class RamReserveDecode:
    """The same reserve on the decoder's VAE edge, for graphs whose latent edge must stay direct.

    A node of its own, so that DEAS never sends its inputs to a backend with an older adapter."""
    @classmethod
    def INPUT_TYPES(cls):
        return {"required": {
            "vae": ("VAE", {"tooltip": "Passed through unchanged; its RAM copy is never released."}),
            "latent": ("LATENT", {"tooltip": "The latent the next stage decodes; only its size is read."}),
            "extra_bytes": ("INT", {"default": 0, "min": 0, "max": 2 ** 62}),
            "copies": ("INT", {"default": 1, "min": 1, "max": 8,
                               "tooltip": "Full-length copies of the frames the next stage holds at once."}),
        }}

    RETURN_TYPES = ("VAE",)
    FUNCTION = "run"
    CATEGORY = "DEAS/internal"

    def run(self, vae, latent, extra_bytes=0, copies=1):
        need = max(int(extra_bytes), decode_bytes(latent, vae)) * copies
        return RamReserve().run(vae, need, keep=vae)


@PromptServer.instance.routes.post("/deas/ram/release")
async def ram_release(request):
    try:
        body = await request.json()
        target = int(body.get("target_available", 0))
    except Exception:
        return web.json_response({"error": "expected {target_available: bytes}"}, status=400)
    before = available()
    if target <= 0 or before >= target:
        return web.json_response({"freed": 0, "available": before})
    # Only models the running prompt does not reference: the executor may be mid-node.
    release_pins(target, include_prompt=False)
    after = available()
    logging.info("%s watchdog release: available %.1f -> %.1f GiB (target %.1f GiB)", _LOG, before / GIB, after / GIB, target / GIB)
    return web.json_response({"freed": max(0, after - before), "available": after})


NODE_CLASS_MAPPINGS = {"DEAS_RamReserve": RamReserve, "DEAS_RamReserveDecode": RamReserveDecode}
NODE_DISPLAY_NAME_MAPPINGS = {"DEAS_RamReserve": "DEAS RAM Reserve (internal)",
                              "DEAS_RamReserveDecode": "DEAS RAM Reserve Decode (internal)"}
