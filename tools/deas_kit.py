#!/usr/bin/env python3
"""deas_kit.py - the agent-friendly companion to the DEAS Agent API.

Stdlib only (Python 3.12+). Every answer the plane gives is printed VERBATIM -
this tool never wraps, rewords or swallows a server body, an error taxonomy word
or a refusal hint (owner ruling 2026-12-10: agents must receive DEAS errors,
models and responses back verbatim).

Box-specific detail (base URL, port, API key, model aliases, timeouts) lives in
the config file, never in this script:
    tools/deas_kit.json          (this box's config - git-excluded)
    tools/deas_kit.example.json  (the tracked template)
Override the path with DEAS_KIT_CONFIG.

The five-second tour:
    python tools/deas_kit.py health
    python tools/deas_kit.py add t2i "a shrine maiden feeding koi" --model anima
    python tools/deas_kit.py gen            <- ONE blocking call drains the spool
    python tools/deas_kit.py outputs
    python tools/deas_kit.py download raw/my-picture-00001.png

Every command prints the server's answer byte-for-byte and exits 0 on a 2xx,
1 on an HTTP error body (printed), 2 on a transport failure. `raw` is the
full escape hatch: any method, any path, any body.

git-bash note: MSYS rewrites bare `/v1/...` arguments into Windows paths before
Python ever sees them. From git-bash, prefix with MSYS_NO_PATHCONV=1 or use
the cmd/powershell shell; from any other shell the paths work as written.
"""
from __future__ import annotations

import http.client
import json
import mimetypes
import os
import sys
import time
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path

HERE = Path(__file__).resolve().parent
CONFIG_CANDIDATES = [
    os.environ.get("DEAS_KIT_CONFIG"),
    str(HERE / "deas_kit.json"),
    str(HERE / "deas_kit.example.json"),
]

# The plane's own closed mode vocabulary (defaults.rs:50 MODES - FOURTEEN words;
# T10: `dialmake` grew in with owner ruling 2026-12-10 21:55 and the stale
# 13-word list here false-REFUSED a legal row). The plane stays the authority -
# this list only catches a typo before a request is spent.
MODES = [
    "t2i", "i2i", "inpaint", "refine", "upscale", "refmod", "ref2va",
    "video", "music", "t2v", "i2v", "v2v", "t2m", "dialmake",
]


def _out():
    for stream in (sys.stdout, sys.stderr):
        try:
            stream.reconfigure(encoding="utf-8", errors="replace")
        except Exception:
            pass


def load_config() -> dict:
    """Resolve the config, and REFUSE LOUDLY on the template (T17).

    The old chain silently fell back to deas_kit.example.json, whose
    "api_key": "YOUR-KEY" placeholder then earned a confusing 401 from the
    plane. A template or placeholder key is refused HERE with the fix named,
    never spent as a request.

    N7: DEAS_KIT_CONFIG naming a MISSING file is no longer ignored silently - one
    stderr line names both files (the one requested, the one that answered), so a
    stale/renamed override can never point the operator at the wrong plane
    unnoticed.
    """
    env_path = os.environ.get("DEAS_KIT_CONFIG")
    if env_path and not Path(env_path).is_file():
        fallback = next((c for c in CONFIG_CANDIDATES[1:]
                         if c and Path(c).is_file()), None)
        sys.stderr.write(
            f"WARNING: DEAS_KIT_CONFIG names '{env_path}' which does not exist - "
            f"falling back to '{fallback}'\n" if fallback else
            f"WARNING: DEAS_KIT_CONFIG names '{env_path}' which does not exist - "
            "and no other config candidate does either\n")
    for candidate in CONFIG_CANDIDATES:
        if candidate and Path(candidate).is_file():
            with open(candidate, "r", encoding="utf-8") as handle:
                cfg = json.load(handle)
            cfg["_path"] = candidate
            key = cfg.get("api_key")
            if key is None or key == "" or key == "YOUR-KEY":
                sys.exit(
                    f"REFUSED: {candidate} carries the placeholder api_key {key!r} - "
                    "it is the TEMPLATE, and sending it earns a confusing 401 from "
                    "the plane. Copy tools/deas_kit.example.json to tools/deas_kit.json "
                    "and put the plane's real standing key in it (DEAS's Agent API "
                    "panel), or set DEAS_KIT_CONFIG at a real config file."
                )
            return cfg
    sys.exit(
        "no config found: create tools/deas_kit.json (see tools/deas_kit.example.json) "
        "or set DEAS_KIT_CONFIG"
    )


class Transport(Exception):
    pass


def request(cfg: dict, method: str, path: str, body=None, raw_bytes=None,
            content_type="application/json", timeout=None) -> tuple[int, bytes]:
    """One HTTP call. Returns (status, body bytes); prints nothing - callers print."""
    url = cfg["base_url"].rstrip("/") + path
    data = raw_bytes
    if body is not None and raw_bytes is None:
        data = json.dumps(body).encode("utf-8")
    req = urllib.request.Request(url, data=data, method=method.upper())
    req.add_header("x-api-key", cfg.get("api_key", ""))
    if data is not None:
        req.add_header("Content-Type", content_type)
    try:
        with urllib.request.urlopen(req, timeout=timeout or cfg.get("timeout_s", 60)) as resp:
            return resp.status, resp.read()
    except urllib.error.HTTPError as exc:
        return exc.code, exc.read()
    except (urllib.error.URLError, OSError, TimeoutError) as exc:
        raise Transport(f"{type(exc).__name__}: {exc}") from exc


def emit(status: int, body: bytes) -> int:
    """Print a server answer VERBATIM and map it to an exit code."""
    sys.stdout.write(body.decode("utf-8", errors="replace"))
    sys.stdout.write("\n")
    sys.stdout.flush()
    return 0 if 200 <= status < 300 else 1


def fail(message: str) -> int:
    sys.stderr.write(message + "\n")
    return 2


def resolve_model(cfg: dict, model: str | None) -> str:
    """Alias -> handle from the config, or the value passed straight through."""
    if not model:
        default = cfg.get("default_model")
        if not default:
            raise SystemExit("--model is required (no default_model in the config)")
        model = default
    return cfg.get("models", {}).get(model, model)


def parse_value(text: str):
    try:
        return json.loads(text)
    except (json.JSONDecodeError, ValueError):
        return text


def cmd_add(cfg: dict, args) -> int:
    if args.mode not in MODES:
        return fail(f"mode '{args.mode}' is outside the closed vocabulary: {'|'.join(MODES)}")
    row: dict = {"mode": args.mode, "model": resolve_model(cfg, args.model)}
    if args.family:
        row["family"] = args.family
    row["positivePrompt"] = args.prompt
    row["outputPrefix"] = args.out or f"agent-{int(time.time())}"
    if args.seed is not None:
        row["seed"] = args.seed
    dials: dict = {}
    for item in args.dial or []:
        if "=" not in item:
            return fail(f"--dial wants key=value, got '{item}'")
        key, _, value = item.partition("=")
        dials[key] = parse_value(value)
    if dials:
        row["dials"] = dials
    for item in args.key or []:
        if "=" not in item:
            return fail(f"--key wants key=json, got '{item}'")
        key, _, value = item.partition("=")
        row[key] = parse_value(value)
    if args.extra_file:
        with open(args.extra_file, "r", encoding="utf-8") as handle:
            row.update(json.load(handle))
    for flag, key in (
        (args.input_image, "inputImage"),
        (args.input_mask, "inputMask"),
        (args.upscale_model, "upscaleModel"),
    ):
        if flag:
            row[key] = flag
    status, body = request(cfg, "POST", "/v1/queue", body=row)
    return emit(status, body)


def cmd_gen(cfg: dict, args) -> int:
    if args.wait != "cycle":
        return fail(
            "wait:'none' (push mode) is retired by the plane (WAIT_RETIRED) and is never "
            "safe here: an unwaited row stays 'running' forever. This tool only drives "
            "wait:'cycle' - one blocking call that answers when the drain ends."
        )
    status, body = request(
        cfg, "POST", "/v1/generate",
        body={"wait": "cycle"},
        timeout=cfg.get("generate_timeout_s", 7500),
    )
    return emit(status, body)


def cmd_upload(cfg: dict, args) -> int:
    path = Path(args.file)
    if not path.is_file():
        return fail(f"no such file: {path}")
    kind = args.kind
    if not kind:
        guessed = (mimetypes.guess_type(path.name)[0] or "").split("/")[0]
        if guessed in ("image", "video", "audio"):
            kind = guessed
    if not kind:
        return fail(f"cannot infer the upload kind from '{path.name}' - pass --kind")
    if kind == "mask" and not path.suffix.lower() in (".png", ".webp"):
        return fail("masks land as PNG/WebP - pass --kind explicitly for odd formats")
    with open(path, "rb") as handle:
        status, body = request(cfg, "POST", f"/v1/uploads?kind={kind}",
                               raw_bytes=handle.read(),
                               content_type="application/octet-stream",
                               timeout=cfg.get("upload_timeout_s", 300))
    return emit(status, body)


# m11: the input-root placement prefixes. A name under ANY of them is fetched
# through the inputs files door; anything else is output-root-relative.
INPUT_ROOT_PREFIXES = ("deas-input", "deas-masks")

# m11: the operator-class paths `raw` refuses without an explicit --yes - the same
# hazard class deas_call.py OPERATOR_DOORS prints and refuses blind. The gate is
# caller-side (the doors themselves have no caller gate).
OPERATOR_RAW_PATHS = {
    "POST /v1/inputs/bench": "NEVER - hazard: whole-root sweep MOVES every input file",
    "POST /v1/outputs/bench": "NEVER - hazard: whole-root sweep MOVES every output file",
    "POST /v1/free": "manual VRAM free; disturbs the card",
    "POST /v1/stop": "whole-Workbench Stop",
    "POST /v1/watchdog/sever": "runs the watchdog sever arm; disturbs a tripped row",
    "POST /v1/scan": "whole-library metadata scan; minutes on a big library",
    "POST /v1/fingerprint": "E10 alias of POST /v1/scan (scope all)",
    "POST /v1/models/refresh": "rebuilds the library index snapshot; minutes, zero VRAM",
}


class DownloadTargetRefused(Exception):
    """m10: the name cannot be clamped under the target directory."""


def download_target(out_dir: Path, name: str) -> Path:
    """m10: the local write target, CLAMPED under out_dir. Refuses an absolute
    name - a Path join with '/evil/x.png' REPLACES the base - and any '..'
    escape, checked in BOTH the literal and the percent-DECODED form (the door
    decodes each segment once, so %2e%2e must not sneak a traversal past the
    literal check)."""
    base = out_dir.resolve()
    for candidate in (name, urllib.parse.unquote(name)):
        rel = Path(candidate.replace("/", os.sep))
        if rel.is_absolute():
            raise DownloadTargetRefused(
                f"'{name}' is an ABSOLUTE download name - the local write is clamped "
                f"under --out {out_dir}")
        target = (out_dir / rel).resolve()
        if not target.is_relative_to(base):
            raise DownloadTargetRefused(
                f"'{name}' escapes --out {out_dir} ('..' traversal, literal or "
                f"percent-encoded) - the local write stays inside the target directory")
    return (out_dir / Path(name.replace("/", os.sep))).resolve()


def cmd_download(cfg: dict, args) -> int:
    out_dir = Path(args.out or cfg.get("outputs_root") or ".")
    code = 0
    for name in args.path:
        # m10: clamp FIRST - a refused name spends no request and writes nothing.
        try:
            target = download_target(out_dir, name)
        except DownloadTargetRefused as exc:
            return fail(f"download REFUSED: {exc} (deas_kit.py download)")
        # N2: the name is PERCENT-ENCODED per segment (a space used to crash with a
        # raw http.client.InvalidURL); the local target keeps the FULL relative
        # path, so two placements sharing a basename (a/x.png, b/x.png) land in
        # different local files instead of silently overwriting one another.
        encoded = urllib.parse.quote(name, safe="/")
        # m11: EVERY known input-root placement prefix routes to the inputs door -
        # deas-masks/ is a real placement family seen live on the shelf and used to
        # ride the OUTPUTS door and fail. Input placements carry the percent-encoded
        # form; outputs are root-relative.
        path = (f"/v1/files/inputs/{encoded}"
                if name.startswith(INPUT_ROOT_PREFIXES)
                else f"/v1/files/outputs/{encoded}")
        try:
            status, body = request(cfg, "GET", path,
                                   timeout=cfg.get("download_timeout_s", 300))
        except (Transport, ValueError, OSError, http.client.InvalidURL) as exc:
            return fail(f"{name}: {type(exc).__name__}: {exc}")
        if not (200 <= status < 300):
            sys.stdout.write(body.decode("utf-8", errors="replace") + "\n")
            code = 1
            continue
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(body)
        sys.stdout.write(f"{name} -> {target} ({len(body)} bytes)\n")
    return code


def cmd_defaults_set(cfg: dict, args) -> int:
    # T-D (P4): --yes and --confirm are the same gate; both spellings are accepted.
    if not (args.yes or args.confirm):
        return fail("a defaults write changes every future dial-free row of that scope; "
                    "re-run with --yes or --confirm when you mean it")
    dials = {}
    for item in args.dial or []:
        if "=" not in item:
            return fail(f"--dial wants key=value (or key=null), got '{item}'")
        key, _, value = item.partition("=")
        dials[key] = None if value == "null" else parse_value(value)
    body = {"confirm": True, "key": args.key, "dials": dials}
    status, resp = request(cfg, "POST", "/v1/defaults", body=body)
    return emit(status, resp)


def main() -> int:
    _out()
    import argparse

    parser = argparse.ArgumentParser(prog="deas_kit.py", description=__doc__.splitlines()[0])
    sub = parser.add_subparsers(dest="command", required=True)

    for name, path in (("health", "/v1/health"), ("status", "/v1/status"),
                       ("routes", "/v1/routes"), ("errors", "/v1/errors"),
                       ("families", "/v1/families"), ("queue", "/v1/queue"),
                       ("inputs", "/v1/inputs"), ("outputs", "/v1/outputs")):
        sub.add_parser(name, help=f"GET {path}")

    p = sub.add_parser("models", help="GET /v1/models?q=")
    p.add_argument("query", nargs="?")

    p = sub.add_parser("defaults", help="GET /v1/defaults preview for one family:mode")
    p.add_argument("family")
    p.add_argument("mode")

    p = sub.add_parser("add", help="queue ONE row (auto-filled from the config); "
                                   "the sheet defaults ride dial-free rows")
    p.add_argument("mode")
    p.add_argument("prompt")
    p.add_argument("--model", help="a config alias or a handle/name/sha passed through")
    p.add_argument("--family")
    p.add_argument("--out", help="outputPrefix (default agent-<epoch>)")
    p.add_argument("--seed", type=int)
    p.add_argument("--dial", action="append", help="key=value into dials (repeatable)")
    p.add_argument("--key", action="append", help="key=json top-level (repeatable)")
    p.add_argument("--extra-file", help="a JSON object merged as top-level keys")
    p.add_argument("--input-image")
    p.add_argument("--input-mask")
    p.add_argument("--upscale-model")

    p = sub.add_parser("gen", help="ONE blocking POST /v1/generate {wait:'cycle'}")
    p.add_argument("--wait", default="cycle")

    p = sub.add_parser("delete", help="DELETE /v1/queue/{id}")
    p.add_argument("id")

    p = sub.add_parser("clear-queue", help="POST /v1/queue/clear (gated: --yes or --confirm)")
    p.add_argument("--yes", action="store_true")
    p.add_argument("--confirm", action="store_true",
                   help="same gate as --yes - both spellings are accepted")

    p = sub.add_parser("upload", help="POST /v1/uploads?kind=... (raw bytes)")
    p.add_argument("file")
    p.add_argument("--kind", choices=["image", "video", "audio", "mask"])

    p = sub.add_parser("download", help="GET /v1/files/... to disk")
    p.add_argument("path", nargs="+")
    p.add_argument("--out", help="local directory (default the config outputs_root)")

    p = sub.add_parser("promote", help="POST /v1/inputs/promote (an output becomes an input)")
    p.add_argument("name")

    p = sub.add_parser("refmod-create", help="POST /v1/refmods")
    p.add_argument("name")
    p.add_argument("--images", nargs="*", default=[])
    p.add_argument("--description")
    p.add_argument("--concept", choices=["generic", "identity", "style", "motion", "audio"])

    p = sub.add_parser("refmod-status", help="GET /v1/refmods/{id}")
    p.add_argument("id")

    p = sub.add_parser("refmod-cancel", help="POST /v1/refmods/{id}/cancel")
    p.add_argument("id")

    p = sub.add_parser("set-defaults", help="POST /v1/defaults (a write; needs --yes or --confirm)")
    p.add_argument("key", help="the family:mode combo key, e.g. anima:t2i")
    p.add_argument("--dial", action="append", help="key=value or key=null (repeatable)")
    p.add_argument("--yes", action="store_true")
    p.add_argument("--confirm", action="store_true",
                   help="same gate as --yes - both spellings are accepted")

    p = sub.add_parser("raw", help="the verbatim escape hatch: any method/path/body")
    p.add_argument("method")
    p.add_argument("path")
    p.add_argument("body", nargs="?")
    p.add_argument("--yes", action="store_true",
                   help="REQUIRED for the operator-class paths (bench/free/stop/sever/"
                        "scan/fingerprint/models-refresh) - the same gate deas_call.py "
                        "refuses blind")

    p = sub.add_parser("config", help="show the effective config (the key is masked)")

    args = parser.parse_args()
    cfg = load_config()

    simple = {"health": "/v1/health", "status": "/v1/status", "routes": "/v1/routes",
              "errors": "/v1/errors", "families": "/v1/families", "queue": "/v1/queue",
              "inputs": "/v1/inputs", "outputs": "/v1/outputs"}
    try:
        if args.command in simple:
            status, body = request(cfg, "GET", simple[args.command])
            return emit(status, body)
        if args.command == "models":
            query = f"?q={urllib.parse.quote(args.query)}" if args.query else ""
            status, body = request(cfg, "GET", f"/v1/models{query}")
            return emit(status, body)
        if args.command == "defaults":
            status, body = request(cfg, "GET",
                                   f"/v1/defaults?family={urllib.parse.quote(args.family)}&mode={urllib.parse.quote(args.mode)}")
            return emit(status, body)
        if args.command == "add":
            return cmd_add(cfg, args)
        if args.command == "gen":
            return cmd_gen(cfg, args)
        if args.command == "delete":
            status, body = request(cfg, "DELETE", f"/v1/queue/{urllib.parse.quote(args.id)}")
            return emit(status, body)
        if args.command == "clear-queue":
            # T2: the gate the sibling already had (deas_call.py queue clear:
            # "it flips EVERY still-queued row to cancelled"). Same words, same
            # law - the flag is the caller's confirmation, the door takes no body.
            # T-D (P4): the RAW door has no gate (zero-key body, any phase); the
            # gate is caller-side. --yes and --confirm are the same gate, and the
            # refusal words are the shared ones (deas_call.py queue clear).
            if not (args.yes or args.confirm):
                return fail("queue clear REFUSED: it flips EVERY still-queued row to "
                            "cancelled - re-run with --yes or --confirm when you mean it")
            status, body = request(cfg, "POST", "/v1/queue/clear", body={})
            return emit(status, body)
        if args.command == "upload":
            return cmd_upload(cfg, args)
        if args.command == "download":
            return cmd_download(cfg, args)
        if args.command == "promote":
            status, body = request(cfg, "POST", "/v1/inputs/promote",
                                   body={"name": args.name})
            return emit(status, body)
        if args.command == "refmod-create":
            body = {"name": args.name}
            if args.images:
                body["images"] = args.images
            if args.description:
                body["description"] = args.description
            if args.concept:
                body["conceptType"] = args.concept
            status, resp = request(cfg, "POST", "/v1/refmods", body=body)
            return emit(status, resp)
        if args.command == "refmod-status":
            status, body = request(cfg, "GET", f"/v1/refmods/{urllib.parse.quote(args.id)}")
            return emit(status, body)
        if args.command == "refmod-cancel":
            status, body = request(cfg, "POST",
                                   f"/v1/refmods/{urllib.parse.quote(args.id)}/cancel",
                                   body={})
            return emit(status, body)
        if args.command == "set-defaults":
            return cmd_defaults_set(cfg, args)
        if args.command == "raw":
            # m11: the operator-class paths carry the deas_call.py gate - they move
            # files, disturb the card or spend minutes; --yes is the caller's
            # confirmation, same words class as queue clear.
            hazard = OPERATOR_RAW_PATHS.get(f"{args.method.upper()} {args.path}")
            if hazard and not args.yes:
                return fail(f"raw REFUSED: {args.method.upper()} {args.path} is an "
                            f"operator-class door ({hazard}) - re-run with --yes when "
                            "you mean it")
            # N3: a malformed JSON body is the tool's exit-2 vocabulary, never a
            # raw traceback.
            try:
                body = json.loads(args.body) if args.body else None
            except json.JSONDecodeError as exc:
                return fail(f"raw: body is not valid JSON: {exc}")
            status, resp = request(cfg, args.method, args.path, body=body)
            return emit(status, resp)
        if args.command == "config":
            shown = dict(cfg)
            key = shown.get("api_key", "")
            shown["api_key"] = (key[:4] + "..." + key[-4:]) if len(key) > 8 else "(set)"
            print(json.dumps(shown, indent=2))
            return 0
    except Transport as exc:
        return fail(f"transport: {exc} (is the plane up on {cfg['base_url']}?)")
    return fail(f"unhandled command '{args.command}'")


if __name__ == "__main__":
    sys.exit(main())