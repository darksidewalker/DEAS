"""DEAS-owned request guard for the owned ComfyUI backend.

DEAS starts ComfyUI with ``--enable-cors-header`` so that the Comfy tab can load it in a frame.
That flag replaces ComfyUI's own check against other websites, so any page open in a browser
could queue jobs, overwrite inputs or write workflows here. This middleware is that check for the
owned backend: it is loopback-only, so the Host must be loopback too (DNS rebinding).
``backend.rs`` probes it after every start and stops the backend when it does not refuse.

Split deployment (PLAN B-17b): when the environment settings carry a pairing code, the owned
backend listens on the LAN and requests from other machines must carry it in ``X-DEAS-Token``;
without it the guard answers 401. What comes from this machine follows the rules above, so the
DEAS window here keeps working without the code.
"""
import hmac
import logging
import os
from urllib.parse import urlsplit

from aiohttp import web
from server import PromptServer

LOOPBACK = {"127.0.0.1", "localhost", "::1"}
PEERS = {"127.0.0.1", "::1", "::ffff:127.0.0.1"}
# Set by backend.rs from deas-settings.json `pairToken`; empty = loopback-only mode.
TOKEN = os.environ.get("DEAS_PAIR_TOKEN", "")
APP_ORIGINS = {"tauri://localhost", "http://tauri.localhost", "https://tauri.localhost"}
# What the DEAS window itself loads across origins without an Origin header: the Comfy tab's page
# and finished media. Both only read; a foreign page cannot read the answer.
APP_READS = {"/", "/view", "/api/view"}

# Who may show a page of this backend in a frame: itself and the DEAS window. Another website
# could otherwise lay the real Comfy page under its own buttons and have the user click in it.
FRAMES = "frame-ancestors 'self' " + " ".join(sorted(APP_ORIGINS))


def refusal(method, path, headers, peer="127.0.0.1"):
    """Why the request is refused, or None. Programs (DEAS itself, curl) send no browser headers."""
    if peer not in PEERS:
        given = headers.get("X-DEAS-Token") or ""
        # A page that rebinds its name cannot know the code, so it replaces the checks below.
        return None if TOKEN and hmac.compare_digest(given.encode(), TOKEN.encode()) else "token"
    host = headers.get("Host", "")
    try:
        loopback = urlsplit("//" + host).hostname in LOOPBACK
    except ValueError:
        loopback = False
    if not loopback:
        return "host"
    # The owned backend's own health poll is a loopback read; allow it whatever
    # its origin, so a stray probe cannot turn into a warning storm.
    if method in ("GET", "HEAD") and path in ("/api/system_stats", "/system_stats"):
        return None
    origin = headers.get("Origin")
    if origin is not None:
        ok = origin in APP_ORIGINS or origin.lower() == f"http://{host}".lower() \
            or (method in ("GET", "HEAD") and origin == "null")
        return None if ok else "origin"
    if headers.get("Sec-Fetch-Site") in ("cross-site", "same-site") and not (method in ("GET", "HEAD") and path in APP_READS):
        return "site"
    return None


@web.middleware
async def deas_origin_guard(request, handler):
    reason = refusal(request.method, request.path, request.headers, request.remote)
    if reason:
        status = 401 if reason == "token" else 403
        # INFO, not WARNING: a refusal is the guard working, and backend.rs probes it
        # twice at every start, so WARNING would cry wolf on a healthy backend.
        logging.info("DEAS refused a request (%s) to %s", reason, request.path)
        return web.Response(status=status, headers={"X-DEAS-Origin-Guard": reason})
    response = await handler(request)
    # Added, not set: ComfyUI may send a policy of its own, and a browser obeys all of them.
    # A finished download or WebSocket has sent its headers already.
    if not response.prepared:
        response.headers.add("Content-Security-Policy", FRAMES)
    return response


# First in the list = outermost: nothing, not even a CORS preflight answer, runs before it.
# ComfyUI sets PromptServer.instance before custom nodes load; a loader that imports
# this module earlier must not fail the import, so skip the install when it is absent
# (backend.rs probes refusal() directly, not through the middleware).
_instance = getattr(PromptServer, "instance", None)
if _instance is not None:
    _instance.app.middlewares.insert(0, deas_origin_guard)

NODE_CLASS_MAPPINGS = {}
NODE_DISPLAY_NAME_MAPPINGS = {}
