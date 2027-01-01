"""The model list of this machine for a paired DEAS (PLAN B-17c), installed only while other machines are allowed.

``GET /deas/models`` lists the model files; ``GET /deas/models/header`` returns the first bytes of one of them: the
names and shapes of its tensors, never its weights. DEAS recognises a model by them. The request guard decides who may ask.
"""
import asyncio
import os

import folder_paths
from aiohttp import web
from server import PromptServer

# The folders DEAS knows (``MODEL_FOLDERS`` in settings.rs); ComfyUI answers old names of a folder itself.
CATEGORIES = ("checkpoints", "diffusion_models", "loras", "vae", "vae_approx", "text_encoders", "clip_vision", "controlnet",
              "upscale_models", "latent_upscale_models", "frame_interpolation", "audio_encoders", "embeddings", "style_models",
              "gligen", "hypernetworks", "detection", "geometry_estimation", "background_removal")
HEADER_LIMIT = 64 * 1024 * 1024
GGUF_HEAD = 24 * 1024 * 1024


def listed():
    rows = []
    for category in CATEGORIES:
        try:
            names = folder_paths.get_filename_list(category)
        except KeyError:
            continue
        for name in names:
            path = folder_paths.get_full_path(category, name)
            if path and os.path.isfile(path):
                rows.append({"category": category, "name": name, "size": os.path.getsize(path), "modified": int(os.path.getmtime(path))})
    return rows


def head(path):
    lower = path.lower()
    with open(path, "rb") as file:
        if lower.endswith((".safetensors", ".sft")):
            first = file.read(8)
            length = int.from_bytes(first, "little")
            return first + file.read(length) if length <= HEADER_LIMIT else b""
        return file.read(GGUF_HEAD) if lower.endswith(".gguf") else b""


@PromptServer.instance.routes.get("/deas/models")
async def models(request):
    return web.json_response({"models": await asyncio.to_thread(listed)})


@PromptServer.instance.routes.get("/deas/models/header")
async def header(request):
    category, name = request.query.get("category", ""), request.query.get("name", "")
    # Only files ComfyUI lists itself; a name can never lead out of the model folders.
    if category not in CATEGORIES or name not in await asyncio.to_thread(folder_paths.get_filename_list, category):
        return web.Response(status=404)
    path = folder_paths.get_full_path(category, name)
    return web.Response(body=await asyncio.to_thread(head, path), content_type="application/octet-stream")


NODE_CLASS_MAPPINGS = {}
NODE_DISPLAY_NAME_MAPPINGS = {}
