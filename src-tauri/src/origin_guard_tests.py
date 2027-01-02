"""Offline rules of origin_guard.py. aiohttp and ComfyUI's server module are stubbed."""
import asyncio
import sys
import types


class Headers(dict):
    """aiohttp's multi dict as far as the guard uses it."""
    def add(self, name, value):
        self.setdefault(name, []).append(value)


class Response:
    def __init__(self, status=200, headers=None, prepared=False):
        self.status, self.headers, self.prepared = status, Headers(headers or {}), prepared


existing = object()
app = types.SimpleNamespace(middlewares=[existing])
sys.modules["aiohttp"] = types.SimpleNamespace(web=types.SimpleNamespace(middleware=lambda f: f, Response=Response))
sys.modules["server"] = types.SimpleNamespace(PromptServer=types.SimpleNamespace(instance=types.SimpleNamespace(app=app)))
scope = {}
exec(compile(sys.argv[1], "origin_guard.py", "exec"), scope)
guard, refusal = scope["deas_origin_guard"], scope["refusal"]
assert app.middlewares == [guard, existing], "the guard must run before every other middleware"

HOST = "127.0.0.1:41234"
WRITES = ["/prompt", "/api/prompt", "/history", "/interrupt", "/upload/image", "/userdata/workflows%2Fx.json", "/dasiwa/h3/forge/people"]


def why(method, path, **headers):
    return refusal(method, path, {"Host": HOST, **{k.replace("_", "-"): v for k, v in headers.items()}})


for path in WRITES:
    assert why("POST", path) is None  # DEAS native code and curl
    for origin in (f"http://{HOST}", "tauri://localhost", "http://tauri.localhost", "https://tauri.localhost"):
        assert why("POST", path, Origin=origin) is None, origin
    for origin in ("https://evil.example", "null", "", "http://127.0.0.1:3000", f"https://{HOST}", "http://tauri.localhost.evil.example"):
        assert why("POST", path, Origin=origin) == "origin", origin
    for site in ("cross-site", "same-site"):
        assert why("POST", path, Sec_Fetch_Site=site) == "site"
    assert why("POST", path, Sec_Fetch_Site="same-origin") is None
# WebSocket upgrades are GETs with an Origin.
assert why("GET", "/ws", Origin="https://evil.example") == "origin"
assert why("GET", "/ws", Origin=f"http://{HOST}") is None
# The window's own reads: the Comfy tab's page and finished media, nothing else.
for path in ("/", "/view", "/api/view"):
    assert why("GET", path, Sec_Fetch_Site="cross-site") is None
    assert why("POST", path, Sec_Fetch_Site="cross-site") == "site"
    assert why("GET", path, Origin="https://evil.example") == "origin"
for path in ("/history", "/object_info", "/view/", "/viewer", "/dasiwa_ltx_director_get_audio"):
    assert why("GET", path, Sec_Fetch_Site="cross-site") == "site"
# DNS rebinding: a foreign name in Host is refused even when the page calls it same-origin.
for host in ("evil.example:41234", "evil.example", "127.0.0.1.evil.example", "192.0.2.2:41234", "", "[bad"):
    assert refusal("GET", "/", {"Host": host, "Sec-Fetch-Site": "same-origin"}) == "host", host
for host in ("localhost:41234", "LOCALHOST", "[::1]:41234", "127.0.0.1"):
    assert refusal("GET", "/", {"Host": host}) is None, host

# The health poll is exempt from the Origin check on loopback, so refuses_websites must
# probe "/": a foreign Origin on system_stats correctly answers 200, not 403.
assert why("GET", "/api/system_stats", Origin="https://evil.example") is None
assert why("GET", "/system_stats", Origin="https://evil.example") is None
assert why("GET", "/", Origin="https://evil.example") == "origin"
assert refusal("GET", "/", {"Host": "website.invalid"}) == "host"

calls = []


async def handler(request):
    calls.append(request.path)
    return Response()


def ask(method, path, headers):
    return asyncio.run(guard(types.SimpleNamespace(method=method, path=path, headers=headers, remote="127.0.0.1"), handler))


refused = ask("POST", "/prompt", {"Host": HOST, "Origin": "https://evil.example"})
assert (refused.status, calls) == (403, [])
assert ask("POST", "/prompt", {"Host": HOST}).status == 200 and calls == ["/prompt"]

# Only the DEAS window and the backend's own pages may frame it; a policy of ComfyUI stays.
FRAMES = "frame-ancestors 'self' http://tauri.localhost https://tauri.localhost tauri://localhost"
assert ask("GET", "/", {"Host": HOST}).headers == {"Content-Security-Policy": [FRAMES]}


async def own_policy(request):
    return Response(headers={"Content-Security-Policy": ["default-src 'self'"]}, prepared=request.path == "/ws")


for path, policies in (("/", ["default-src 'self'", FRAMES]), ("/ws", ["default-src 'self'"])):
    page = types.SimpleNamespace(method="GET", path=path, headers={"Host": HOST}, remote="127.0.0.1")
    assert asyncio.run(guard(page, own_policy)).headers["Content-Security-Policy"] == policies

# Split deployment (PLAN B-17b): other machines need the pairing code, this one keeps the rules above.
import os
os.environ["DEAS_PAIR_TOKEN"] = "s3cret"
scope2 = {}
exec(compile(sys.argv[1], "origin_guard.py", "exec"), scope2)
refusal2, guard2 = scope2["refusal"], scope2["deas_origin_guard"]
LAN = {"Host": "192.0.2.10:8188"}
for given in ({}, {"X-DEAS-Token": "wrong"}, {"X-DEAS-Token": ""}, {"X-DEAS-Token": "s3cr\u00e9t"}):
    assert refusal2("POST", "/prompt", {**LAN, **given}, "192.0.2.3") == "token"
assert refusal2("GET", "/api/system_stats", LAN, "192.0.2.3") == "token"
assert refusal2("POST", "/prompt", {**LAN, "X-DEAS-Token": "s3cret"}, "192.0.2.3") is None
assert refusal2("POST", "/prompt", {"Host": HOST}) is None
assert refusal2("POST", "/prompt", {"Host": HOST, "X-DEAS-Token": "s3cret", "Origin": "https://evil.example"}) == "origin"
# Without a code nobody outside gets in, not even with an empty one.
assert refusal("GET", "/", {**LAN, "X-DEAS-Token": ""}, "192.0.2.3") == "token"
assert refusal("GET", "/", {"Host": HOST}, None) == "token"
calls2 = []


async def handler2(request):
    calls2.append(request.path)
    return Response()


def ask2(headers):
    return asyncio.run(guard2(types.SimpleNamespace(method="POST", path="/prompt", headers=headers, remote="192.0.2.3"), handler2))


assert (ask2(LAN).status, calls2) == (401, [])
assert ask2({**LAN, "X-DEAS-Token": "s3cret"}).status == 200 and calls2 == ["/prompt"]
