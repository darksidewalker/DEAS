#!/usr/bin/env python3
"""deas_call.py - the purpose-built job caller for the DEAS Agent API (this box).

THE FILE AN AGENT EDITS ONCE: the CONFIG block at the very top ships DEAS DEFAULTS
as default (owner ruling 2026-12-12: "the companion file should not ship my
preferences as default"). BOX FACTS (models_root, dialmake_model, the rtx enable
switch, model aliases, output prefix) live in the optional deep-merge override
tools/deas_call.json (same shape as CONFIG) if present; DEAS_CALL_CONFIG overrides
the path; tools/deas_call.example.json documents every key. Stdlib only
(Python 3.12+).

The five-second tour:
    python tools/deas_call.py still "a paper boat on still water" --model anima
    python tools/deas_call.py film "the keeper climbs the stairs" --input <placement> --model h3
    python tools/deas_call.py still ... --dry-run      <- exact row + wall checklist, offline
    python tools/deas_call.py gen                      <- ONE blocking wait:cycle call
    python tools/deas_call.py status                   <- health + cycle + queue, one shot

LAWS THIS FILE OBEYS (citations per law inline):
  * VERBATIM PASSTHROUGH - prompts and pair files ride the row byte-for-byte; this
    script NEVER authors, templates, concatenates or edits prompt text (owner ruling
    2026-12-08, AGENTS.md). Same law for --pairs/--subjects on dialmake.
  * SERVER ANSWERS PRINTED BYTE-FOR-BYTE - no rewording, no swallowed hints.
    Exit 0 on 2xx, 1 on an HTTP error (body printed), 2 on a transport failure.
  * NEVER AUTO-GENERATE - job commands QUEUE and print the receipt + the exact next
    command (one blocking POST /v1/generate {"wait":"cycle"}). `gen` is the one
    subcommand that sends that call; it drains whatever is queued.
  * WALL-AWARE - queue body cap 128 KiB (agent_api/routes.rs MAX_QUEUE_BODY),
    16384 UTF-16-unit prompt cap (docs AGENT-API.md 2; jobs.rs:1134), closed wait vocabulary (only
    wait:"cycle"; wait:"none" is WAIT_RETIRED, docs 2), walls fire grammar-before-
    existence and CYCLE_IN_FLIGHT guards generate/defaults, NEVER the queue (docs 2).
  * The door's walls are the authority; this script's wall-check is a courtesy that
    mirrors source (cited per check) so an agent fixes a row BEFORE it spends a
    request. git-bash note: prefix with MSYS_NO_PATHCONV=1 or run from cmd/powershell.
"""
from __future__ import annotations

import argparse
import json
import math
import os
import re
import sys
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path

# ═══════════════════════════════════════════════════════════════════════════════
# CONFIG — THE ONLY BLOCK AN AGENT EDITS. Everything below is law, not preference.
# Deep-merge override: tools/deas_call.json (same shape), or DEAS_CALL_CONFIG=<path>.
# ═══════════════════════════════════════════════════════════════════════════════
CONFIG: dict = {
    # ── the plane (docs AGENT-API.md 1: the port lives in DEAS's Agent API panel) ──
    "base_url": "http://127.0.0.1:8790",  # fresh-install default; your plane's port lives in deas_call.json,
    # The key from your DEAS Agent API panel - the companion NEVER ships one.
    # Set it in this CONFIG, in tools/deas_call.json, or in the file DEAS_CALL_CONFIG names.
    "api_key": None,
    "timeout_s": 60,             # ordinary doors
    "generate_timeout_s": 7500,  # the ONE blocking wait:cycle call (docs 2: it answers
                                # when the cycle ends; never time it out mid-cycle)

    # ── model aliases: alias -> {handle, family}. Handles are the 12-hex sha256
    # prefix from GET /v1/models; they drift with library scans — when one 422s,
    # re-discover (docs 1). `family` drives the wall-checks (canvas grids, dial
    # laws). rtxPost is family-blind since owner ruling 2026-12-13 (any image
    # family, any image mode). Handles are BOX facts: this file ships none -
    # put your aliases in this CONFIG or in tools/deas_call.json (shape and example
    # aliases: tools/deas_call.example.json). A plain-string value carries the handle
    # only (no known family). THE ALIAS LAW (resolve_model, ONE home): a model seat
    # holds a 12-lowercase-hex handle (passthrough) or an alias from this map;
    # anything else is a hard refusal naming the fix.
    "models": {},
    "default_model": "anima",
    "default_film_model": "h3",

    # ── row defaults (docs 2, the closed dials set). None = DO NOT STAMP: the
    # family default rides (source "stock") and the defaults-sheet value rides a
    # dial-free row (source "combo", docs 5.4) — stamping would shadow both.
    "still_defaults": {
        "mode": "t2i",
        # width/height ship None (owner ruling 2026-12-12: the companion file ships
        # DEAS defaults as default, not this box's preferences): the FAMILY default
        # rides (qwen21 2048^2, minimax-h3-image 1024x768, ...). --width/--height
        # still override per row.
        "width": None, "height": None,
        "steps": None, "cfg": None,
        "sampler": None, "scheduler": None,
        "denoise": None,                 # i2i/inpaint REQUIRE it; set a house value here
    },
    "film_defaults": {
        # DO-NOT-STAMP as default: a film recipe is a house preference (the docs
        # 3.7 tested H3 ref2va shape), and the defaults sheet is this box's fact.
        # None = DO NOT STAMP: with --dial rack rows the ladder rides the defaults
        # sheet (routes.rs:1440 - JSON shape is the discriminator, one or the
        # other, never both); without a rack the family plugin's stock tier and
        # the sheet complete the row. Set the house recipe HERE or in
        # tools/deas_call.json (shape: tools/deas_call.example.json).
        "width": None, "height": None,
        "steps": None, "cfg": None,
        "sampler": None, "scheduler": None,
        "frames": None,      # docs 3.6 frames law: 17k+5 grid; the door completes
        "frameRate": None,   # frames/frameRate from the plugin's video block
    },
    # Seed policy (docs 2): None = do not stamp a seed (random per row); an integer
    # = fixed seed, reproducible pixels. --seed overrides per row either way.
    "seed": None,
    # outputPrefix stem (docs 4: the server appends -NNNNNN and never overwrites).
    "output_prefix": "agent-call",

    # ── H3 blocks ──
    # h3Edit (docs 3.5): REQUIRED for the H3 picture-edit arm (i2i/inpaint on
    # minimax-h3); the door refuses i2i without dials.denoise. H3 inpaint rows need
    # it at COMPILE time even though the door does not require it (docs 3.2 TIP).
    "h3_edit": {"shiftVideo": 10, "shiftAudio": 3},
    # h3 block for H3 VIDEO rows (docs 3.6/3.7): audioVae, shiftVideo, shiftAudio
    # are REQUIRED at the door (fill_plane.rs h3 law, shifts 0.01..=100).
    # audioVae is a SHELF fact: the name is copied verbatim from GET /v1/models
    # (backslashes doubled in JSON) - BOX FACT, shipped None; set it in
    # tools/deas_call.json ("h3": {"audioVae": "..."}).
    # ref2va carries NO h3.mode word - the door writes REF2VA (fill_plane.rs).
    "h3": {
        "audioVae": None,
        "shiftVideo": 10, "shiftAudio": 3,
    },
    # ── Dial Rack defaults (docs 3.6b): strength -20..20 (jobs_video.rs DIAL_LEVEL),
    # at most 8 rows per row (DIAL_ROWS). A --dial without :strength rides this.
    "rack_strength": 1.0,

    # ── RTX (docs 3.5b + jobs_video_post.rs validate_rtx) ──
    # enabled: the SHIPPED default is FALSE - DEAS attaches nothing unless the row
    # says so (owner ruling 2026-12-12). This box enables it in tools/deas_call.json
    # (rtx.enabled=true, the owner's box preference); the switch lives in the config,
    # the block below is the attach SHAPE.
    # rtxPost is the NVIDIA RTX refine/upscale stage on an IMAGE row: owner ruling
    # 2026-12-13 makes it legal for ANY image family and any image mode (the old
    # h3Edit/minimax-h3 pairing law is gone; jobs.rs; docs 3.5b). The NVIDIA vendor
    # gate is unchanged (the door still refuses a non-NVIDIA plan).
    # Closed shape (validate_rtx, ONE home for both arms): {denoise?, deblur?,
    # upscale?:{mode,quality,scale}, chunkFrames?}; quality words Low|Medium|High|
    # Ultra; upscale modes "VSR"|"High Bitrate"|"Streaming Medium"|"Streaming
    # Ultra"; the upscale block REQUIRES all three keys when present; scale 1..4;
    # chunkFrames 1..1024. This block mirrors the source's own test row
    # (jobs_video_post.rs validate_rtx tests). --rtx-scale overrides upscale.scale;
    # the legal range is 1..4 but 1..2 is the sane window (the node multiplies the
    # canvas - the RESULT must stay 8..8192 x8 and <= 16,777,216 px, jobs.rs).
    # `enabled` is THIS TOOL's switch and never rides the row (stripped at build).
    "rtx": {"enabled": False, "denoise": "High",
            "upscale": {"mode": "VSR", "quality": "Ultra", "scale": 1.5}},
    "rtx_scale_warn_below": 1.0,
    "rtx_scale_warn_above": 2.0,

    # ── wall-check tables (courtesy mirrors; the door is the authority) ──
    # Family canvas grids (docs 2 canvas law: the family plugin's `multiple` must
    # divide every edge; 8 is the generic latent-grid floor). Unknown family = the
    # check degrades to the generic 8-alignment with a note.
    "family_grids": {
        "anima": 16, "moss-image": 16, "krea-2": 16,
        "minimax-h3": 32, "minimax-h3-hyperflow": 32,
        "sdxl": 64,
    },
    # Which modes each family declares (GET /v1/families, measured 2026-12-12 on
    # 0.4.5). NOTE: minimax-h3 does NOT declare t2i - its still arm is i2i/inpaint
    # (the H3 TEXT-TO-IMAGE family is minimax-h3-image, a different model).
    "family_modes": {
        "anima": ["t2i", "i2i", "inpaint", "refine", "upscale"],
        "moss-image": ["t2i", "i2i", "inpaint", "refine", "upscale"],
        "sdxl": ["t2i", "i2i", "inpaint", "refine", "upscale"],
        "krea-2": ["t2i", "i2i", "inpaint", "refine", "upscale"],
        "qwen-image-2.1": ["t2i", "i2i", "inpaint", "refine", "upscale"],
        "minimax-h3": ["i2i", "inpaint", "refine", "upscale", "refmod",
                       "ref2va", "video", "t2v", "i2v", "v2v", "dialmake"],
        "minimax-h3-hyperflow": ["ref2va", "video", "t2v", "i2v"],
    },
    # The engine's models root (GET /v1/scan reveals it) - a BOX FACT: shipped as
    # None, set it in tools/deas_call.json ("models_root"). The dial rack shelf is
    # <models_root>/loras/dials/<name>.safetensors (docs 3.6b) and dialmake's
    # model is a folder-relative name under <models_root>/diffusion_models/
    # (jobs_dial_make.rs disk wall: an unlisted name refuses MODEL_MISSING).
    "models_root": None,
    # dialmake's house default model: a listed H3-stack name in the backend's
    # combo form (folder-relative) - also a BOX FACT, shipped as None; set it in
    # tools/deas_call.json ("dialmake_model") or pass --model per row. The disk
    # wall scans BOTH <models_root>/diffusion_models/ AND <models_root>/unet/
    # (jobs_dial_make.rs:607: category in ["diffusion_models", "unet"]).
    "dialmake_model": None,
    # Snapshot file for `defaults stage/restore` (a local artifact, not repo data).
    # A BARE name resolves BESIDE the override config that loaded (this box:
    # tools/, the same git-excluded home as deas_call.json itself - the sibling is
    # excluded in .git/info/exclude); an absolute path moves it anywhere. Never let
    # it appear in `git status`: keep it in an excluded home or out of the tree.
    "defaults_snapshot": "deas_call.snapshot.json",
}

# ── wall constants, each with its source home ─────────────────────────────────
MAX_QUEUE_BODY = 128 * 1024        # agent_api/routes.rs MAX_QUEUE_BODY (docs 2)
# T5: the prompt cap counts UTF-16 CODE UNITS and forbids NUL - jobs.rs:1134
# (`s.encode_utf16().count() <= 16384 && !s.contains('\0')`, the door's hint words
# "maximum 16384 UTF-16 units, no NUL"); docs 2 words it "16 KiB". UTF-8 bytes
# overcount BMP text and undercount nothing - measure the door's own unit.
MAX_PROMPT_UNITS = 16_384
CANVAS_MIN = 8                    # jobs.rs CANVAS_MIN (LATENT_GRID)
MAX_CANVAS_EDGE = 8192            # jobs.rs MAX_CANVAS_EDGE
MAX_CANVAS_PIXELS = 16_777_216    # jobs.rs canvas_pixels_ok uses <= (source wins;
                                  # docs 2 words it "under" - the code allows equal)
MAX_VIDEO_PIXEL_FRAMES = 4_294_967_296  # fill_plane.rs:2302 refuses ABOVE it (<=)
RTX_QUALITIES = ["Low", "Medium", "High", "Ultra"]            # jobs_video_post.rs
RTX_UPSCALE_MODES = ["VSR", "High Bitrate", "Streaming Medium", "Streaming Ultra"]
DIAL_ROWS_CAP = 8                 # jobs_video.rs DIAL_ROWS
DIAL_LEVEL = 20.0                # jobs_video.rs DIAL_LEVEL (strength bound)
# jobs_dial_make.rs validate_dial_make_request: the CLOSED 8-key dialmake grammar.
DIALMAKE_KEYS = ["model", "pairs", "name", "subjects", "inject", "debias",
                 "nuisance_dims", "folder"]
DIALMAKE_INJECTS = ["post_refiner (hook)", "pre_refiner (LoRA file)"]

HERE = Path(__file__).resolve().parent


# ═══════════════════════════════════════════════════════════════════════════════
# transport + verbatim emit (law: answers print byte-for-byte; exit 0/1/2)
# ═══════════════════════════════════════════════════════════════════════════════
def _out() -> None:
    for stream in (sys.stdout, sys.stderr):
        try:
            stream.reconfigure(encoding="utf-8", errors="replace")
        except Exception:
            pass


class Transport(Exception):
    """A transport failure (not an HTTP answer): exit 2."""


def deep_merge(base: dict, over: dict) -> dict:
    """CONFIG + override, deep: override dicts merge key-wise, any other value wins."""
    out = dict(base)
    for key, value in over.items():
        if isinstance(value, dict) and isinstance(out.get(key), dict):
            out[key] = deep_merge(out[key], value)
        else:
            out[key] = value
    return out


# N6/T17: the template's placeholder key is refused HERE with the fix named, never
# spent as a request earning a confusing 401 (the same loud refusal deas_kit.py's
# load_config has shipped since T17; deas_call.example.json carries the placeholder).
PLACEHOLDER_KEYS = {"REPLACE-WITH-YOUR-KEY", "YOUR-KEY", ""}


def _require_key(cfg: dict) -> str:
    key = cfg.get("api_key")
    if not key:
        raise SystemExit('no api_key: set "api_key" in the CONFIG block of tools/deas_call.py, '
                         'in tools/deas_call.json, or in the file named by DEAS_CALL_CONFIG '
                         "(the key sits on DEAS's Agent API panel)")
    if key in PLACEHOLDER_KEYS:
        raise SystemExit(
            f"REFUSED: the config carries the placeholder api_key {key!r} - it is the "
            "TEMPLATE (deas_call.example.json), and sending it earns a confusing 401 "
            "from the plane. Put the plane's real standing key in tools/deas_call.json, "
            "in the CONFIG block, or in the file DEAS_CALL_CONFIG names.")
    return key


def load_config() -> dict:
    """CONFIG, deep-merged with the override file when one exists.

    Path: DEAS_CALL_CONFIG env, then tools/deas_call.json (this box's local
    override). CONFIG itself is the box's truth; the override file is the patch.
    """
    cfg = dict(CONFIG)
    env_path = os.environ.get("DEAS_CALL_CONFIG")
    if env_path and not Path(env_path).is_file():
        # N7: a config override that names a MISSING file must not be ignored
        # silently - the operator would talk to the wrong plane without a word.
        # One stderr line names BOTH files: the one requested and the one that
        # answers (the bundled local override).
        fallback = str(HERE / "deas_call.json")
        sys.stderr.write(
            f"WARNING: DEAS_CALL_CONFIG names '{env_path}' which does not exist - "
            f"falling back to '{fallback}'\n")
        env_path = None
    path = env_path or str(HERE / "deas_call.json")
    if Path(path).is_file():
        with open(path, "r", encoding="utf-8") as handle:
            cfg = deep_merge(cfg, json.load(handle))
        cfg["_override"] = path
    return cfg


def request(cfg: dict, method: str, path: str, body=None, timeout=None) -> tuple[int, bytes]:
    """One HTTP call. Returns (status, body bytes); prints nothing - callers print.

    Every /v1 door wants x-api-key (docs 1). Bodies serialize with
    ensure_ascii=False so a verbatim non-ASCII prompt rides byte-for-byte.
    """
    url = cfg["base_url"].rstrip("/") + path
    data = json.dumps(body, ensure_ascii=False).encode("utf-8") if body is not None else None
    req = urllib.request.Request(url, data=data, method=method.upper())
    req.add_header("x-api-key", _require_key(cfg))
    if data is not None:
        req.add_header("Content-Type", "application/json")
    try:
        with urllib.request.urlopen(req, timeout=timeout or cfg.get("timeout_s", 60)) as resp:
            return resp.status, resp.read()
    except urllib.error.HTTPError as exc:
        return exc.code, exc.read()
    except (urllib.error.URLError, OSError, TimeoutError) as exc:
        raise Transport(f"{type(exc).__name__}: {exc}") from exc


def emit(status: int, body: bytes) -> int:
    """Print a server answer VERBATIM and map it to an exit code (0/1 law)."""
    sys.stdout.write(body.decode("utf-8", errors="replace"))
    sys.stdout.write("\n")
    sys.stdout.flush()
    return 0 if 200 <= status < 300 else 1


def fail(message: str) -> int:
    sys.stderr.write(message + "\n")
    return 2


def next_move() -> str:
    """The exact next command after a queue (law 5: never auto-generate)."""
    return ('drain reminder - nothing has been generated: when you mean it, run '
            'python tools/deas_call.py gen   (ONE blocking POST /v1/generate '
            '{"wait":"cycle"})')


# ═══════════════════════════════════════════════════════════════════════════════
# argument helpers
# ═══════════════════════════════════════════════════════════════════════════════
def read_verbatim(value: str | None) -> str | None:
    """@file reads the file BYTE-for-byte (law 1); a bare value rides as typed.

    Used for prompts and for dialmake's --pairs/--subjects. No trimming, no
    templating: the file's bytes ARE the row's value (utf-8 decoded, newlines kept).

    T14: a missing/unreadable @file is a clean exit 2 with the path named, never
    a raw traceback. The literal-@ escape: a value of the form "--@..." rides the
    text after the two dashes VERBATIM (no file read) - the surgical form, so a
    prompt that merely STARTS with "--" is never corrupted.
    """
    if value is None:
        return None
    if value.startswith("--") and value[2:].startswith("@"):
        return value[2:]
    if value.startswith("@"):
        path = value[1:]
        try:
            with open(path, "r", encoding="utf-8", newline="") as handle:
                return handle.read()
        except (OSError, UnicodeDecodeError) as exc:
            # N1/T14: a non-UTF-8 @file is the same clean exit-2 class as a missing
            # one - the path is named, never a raw traceback.
            sys.stderr.write(f"@file '{path}' is unreadable: {exc}\n")
            raise SystemExit(2)
    return value


def read_json_verbatim(value: str, flag: str):
    """Parse an @file/block JSON and ride it VERBATIM (law 1): the script only
    inserts the KEY - the content is never authored, templated or edited."""
    text = read_verbatim(value)
    if text is None:
        raise SystemExit(f"{flag} wants @file.json (or a bare JSON literal)")
    try:
        return json.loads(text)
    except json.JSONDecodeError as exc:
        raise SystemExit(f"{flag}: not valid JSON: {exc}")


# The alias law's hex gate: a model seat's passthrough form is a 12-lowercase-hex
# handle (the sha256 prefix from GET /v1/models, docs 1). Anything else must be a
# CONFIG alias - never a guess, never a silent passthrough.
HEX12 = re.compile(r"[0-9a-f]{12}")


def resolve_model(cfg: dict, alias: str | None) -> tuple[str, str | None]:
    """THE ALIAS LAW (one home): a model seat holds EITHER a 12-lowercase-hex
    handle (passed through untouched, no known family) OR a short alias resolved
    from CONFIG "models" (alias -> {handle, family}, or a plain-string handle).
    Anything else is a hard refusal naming the fix - the map is CONFIG, never
    logic (brief law), and a silent passthrough would send garbage to the door.
    """
    name = alias or cfg.get("default_model")
    if not name:
        raise SystemExit("--model is required (no default_model in CONFIG)")
    if HEX12.fullmatch(name):
        return name, None
    entry = cfg.get("models", {}).get(name)
    if isinstance(entry, dict):
        handle = entry.get("handle")
        if isinstance(handle, str) and handle:
            return handle, entry.get("family")
    elif isinstance(entry, str) and entry:
        return entry, None
    raise SystemExit(
        f'"{name}" is not a 12-hex model handle and the config carries no models.'
        f'"{name}" alias - list handles with GET /v1/models, then either paste a '
        f'handle or add the alias to your local deas_call.json '
        f'("models": {{"{name}": "<handle>"}})')


# ═══════════════════════════════════════════════════════════════════════════════
# wall-check helpers (courtesy mirrors of source; each cites its home)
# ═══════════════════════════════════════════════════════════════════════════════
def check_canvas(cfg: dict, width, height, family):
    """The generic wall + the family grid + the pixel budget.

    jobs.rs canvas_edge_ok: 8..=8192 and %8==0; canvas_pixels_ok: product <=
    MAX_CANVAS_PIXELS (the code says <=, docs 2 words "under" - source wins).
    The family grid (docs 2): the family plugin's multiple must divide every edge.
    """
    problems = []
    for name, edge in (("width", width), ("height", height)):
        if not isinstance(edge, int) or not (CANVAS_MIN <= edge <= MAX_CANVAS_EDGE):
            problems.append(f"{name} {edge} outside {CANVAS_MIN}..={MAX_CANVAS_EDGE}")
        elif edge % 8 != 0:
            problems.append(f"{name} {edge} not aligned to 8")
    grid = cfg.get("family_grids", {}).get(family) if family else None
    if grid and isinstance(width, int) and isinstance(height, int):
        for name, edge in (("width", width), ("height", height)):
            if edge % grid != 0:
                problems.append(f"{name} {edge} breaks the {family} {grid}-pixel grid")
    if isinstance(width, int) and isinstance(height, int) and width > 0 and height > 0:
        product = width * height
        if product > MAX_CANVAS_PIXELS:
            problems.append(f"{width}x{height} = {product} px over {MAX_CANVAS_PIXELS}")
    return problems


def check_rtx_shape(block: dict):
    """Mirror of jobs_video_post.rs validate_rtx (ONE home for both arms).

    Top level: non-empty object, keys within {denoise, deblur, upscale,
    chunkFrames}, all optional. denoise/deblur: quality words. upscale: optional
    block, but when present mode+quality+scale are ALL required and NO foreign
    key rides (keys_in demands a non-empty object whose keys are ALL allowed).
    scale 1.0..=4.0. chunkFrames: integer 1..=1024.

    T6 (both halves, measured against validate_rtx): an EXPLICIT null refuses -
    `is_none_or` treats a present null as Some(Null), and quality(Null)/
    keys_in(Null) are false - so the mirror must test PRESENCE, not non-None.
    And the upscale block is closed BOTH ways: missing keys AND foreign keys
    (mode|quality|scale exactly) refuse.
    """
    problems = []
    if not isinstance(block, dict) or not block:
        return ["rtxPost must be a non-empty object"]
    unknown = [k for k in block if k not in ("denoise", "deblur", "upscale", "chunkFrames")]
    if unknown:
        problems.append(f"unknown rtxPost keys {unknown} (closed set)")
    for key in ("denoise", "deblur"):
        if key in block:                      # T6: presence, not non-None
            value = block[key]
            if value not in RTX_QUALITIES:    # an explicit null is NOT a quality word
                problems.append(f"rtxPost.{key} {value!r} outside Low|Medium|High|Ultra "
                                "(an explicit null refuses)")
    if "upscale" in block:                    # T6: an explicit null refuses too
        upscale = block["upscale"]
        if not isinstance(upscale, dict) or not upscale:
            problems.append("rtxPost.upscale must be a non-empty object")
        else:
            missing = [k for k in ("mode", "quality", "scale") if k not in upscale]
            foreign = [k for k in upscale if k not in ("mode", "quality", "scale")]
            if missing:
                problems.append(f"rtxPost.upscale missing {missing} (all three required)")
            if foreign:
                problems.append(f"rtxPost.upscale carries foreign keys {foreign} "
                                "(closed set mode|quality|scale, jobs_video_post.rs keys_in)")
            if not missing and not foreign:
                if upscale["mode"] not in RTX_UPSCALE_MODES:
                    problems.append(f"rtxPost.upscale.mode '{upscale['mode']}' outside "
                                    + "|".join(RTX_UPSCALE_MODES))
                if upscale["quality"] not in RTX_QUALITIES:
                    problems.append(f"rtxPost.upscale.quality '{upscale['quality']}' outside "
                                    + "|".join(RTX_QUALITIES))
                scale = upscale["scale"]
                if not isinstance(scale, (int, float)) or isinstance(scale, bool) \
                        or not (1.0 <= scale <= 4.0):
                    problems.append(f"rtxPost.upscale.scale {scale} outside 1..4")
    if "chunkFrames" in block:                # T6: an explicit null refuses
        chunk = block["chunkFrames"]
        if not isinstance(chunk, int) or isinstance(chunk, bool) \
                or not (1 <= chunk <= 1024):
            problems.append(f"rtxPost.chunkFrames {chunk!r} outside 1..=1024 "
                            "(an explicit null refuses)")
    return problems


def rtx_result_canvas(width: int, height: int, scale: float):
    """Mirror of jobs_video_post.rs rtx_result_canvas: the node multiplies the
    source edges by scale, then aligns UP to 8 (div_ceil(8)*8 of ceil(edge*scale)).
    Without an upscale block the stage is Off and the canvas is the source's own."""
    align_up = lambda edge: -(-edge // 8) * 8
    scaled = lambda edge: align_up(math.ceil(edge * scale))
    return scaled(width), scaled(height)


# The shared refusal sentence (W1 R1, ada732e): ONE home in the Rust
# (jobs_video_post::rtx_post_leg_refusal, consumed by the door at
# fill_plane.rs:5196 and the compiler at jobs.rs:1032). This mirror fails a row
# with the ENGINE'S OWN WORDS when rtxPost rides a leg the stage cannot measure.
RTX_LEG_SENTENCE = ("Invalid rtxPost: this row also carries {leg}, and the RTX stage "
                    "cannot yet measure that leg's output canvas - the legs can be "
                    "combined later; until then run rtxPost alone on a plain row")


def rtx_leg_refusal(row: dict) -> str | None:
    """Byte-mirror of jobs_video_post::rtx_post_leg_refusal (ada732e):
    refine / inputResize / inpaintCrop refuse BY NAME (key PRESENCE, a null
    value rides - `row.get(leg).is_some()`), first hit wins in that order;
    then latentUpscale reshapes when scale != 1 or the regenerate block is
    present, naming the leg 'latentUpscale (regenerate)' or
    'latentUpscale (scale N)' (N rounded to 2 decimals, Rust Display form).
    """
    for leg in ("refine", "inputResize", "inpaintCrop"):
        if leg in row:                        # presence, not non-None (Rust is_some)
            return RTX_LEG_SENTENCE.format(leg=leg)
    block = row.get("latentUpscale")
    if isinstance(block, dict):
        scale = block.get("scale")
        if not (isinstance(scale, (int, float)) and not isinstance(scale, bool)):
            scale = 1.0                       # as_f64().unwrap_or(1.0)
        if block.get("regenerate") is not None:
            return RTX_LEG_SENTENCE.format(leg="latentUpscale (regenerate)")
        if scale != 1.0:
            shown = round(scale * 100) / 100
            return RTX_LEG_SENTENCE.format(leg=f"latentUpscale (scale {shown:g})")
    return None


# ═══════════════════════════════════════════════════════════════════════════════
# T-A wall mirrors (P4 fold, 2026-12-13): the four wall families the engine answers
# at POST /v1/queue that this mirror used to pass SILENTLY (PR3 matrix B1-B3,
# C1-C3, D4 + the mode-key cells A1-A3). One-home pattern, same as
# RTX_LEG_SENTENCE: the engine's sentence lives in a constant and the check cites
# its source. The door is the authority; these only catch the row before a
# request is spent. WALL ORDER (PR3 finding, measured): the mode-key FORBIDS wall
# and the video closed-key wall fire in the extras loop, the lane-vs-mode wall
# right after it, the inputResize shape wall with the block itself - ALL BEFORE
# the rtxPost leg wall.
# ═══════════════════════════════════════════════════════════════════════════════

# 1. mode-key FORBIDS (fill_plane.rs MODE_SPECS `forbids`, :568; the wall is the
#    extras loop at :1409). Rendered from source: the five image modes carry
#    forbids lists, the other nine words (refmod, ref2va, video, music, t2v, i2v,
#    v2v, t2m, dialmake) carry NONE. `latentUpscale` is deliberately ABSENT from
#    i2i's list (LEG M14a comment): stock accepts it there and the pairing law
#    owns it, not the mode wall.
MODE_FORBIDS_SENTENCE = ("mode '{mode}' does not run key '{key}'; it would trip the "
                         "stock compiler's pairing laws")
# 1b. mode-key REQUIRES (M3): the engine's requires wall (fill_plane.rs:1577-1590,
# MODE_SPECS `requires`) fires for ALL families after the extras loop: a mode cannot
# run without these intent keys. The engine's own sentence - note the parenthetical
# rides EVERY missing key, and `denoise` is checked against the RESOLVED dial fields
# (row dials OR the defaults sheet), so a row missing only denoise may still be legal.
MODE_REQUIRES_SENTENCE = ("mode '{mode}' cannot run without '{key}'; supply it in the "
                          "request (denoise may come from the defaults sheet)")
MODE_REQUIRES: dict[str, tuple[str, ...]] = {
    "i2i": ("inputImage", "denoise"),
    "inpaint": ("inputImage", "denoise", "inputMask"),
    "refine": ("refine",),
    "upscale": ("inputImage", "denoise", "inputResize", "upscaleModel"),
}


# m4 (fill_plane.rs:1471-1590): the requires wall runs AFTER the sheet injection -
# refine/upscaleModel/latentUpscale ride the sheet as KNOBS, denoise rides its dial,
# and inputResize is injected from a stored upscaleModel (fill_plane.rs:1524-1535).
# So a row missing one of THESE keys may still be legal: the mirror consults the
# LOADED sheet (try_defaults_sheet, one GET) and only refuses when the sheet cannot
# carry the key. inputImage/inputMask never ride a sheet.
SHEET_KNOB_REQUIRES = ("refine", "upscaleModel", "latentUpscale")


def try_defaults_sheet(cfg: dict, family: str | None, mode: str | None) -> set[str] | None:
    """The sheet-carried keys for one combo (source "combo", non-null value), or
    None when the plane is down / the combo is unresolved / the preview is
    unreadable - every None path degrades the requires mirror to honest notes."""
    if not family or not mode:
        return None
    query = urllib.parse.urlencode({"family": family, "mode": mode})
    try:
        status, body = request(cfg, "GET", f"/v1/defaults?{query}")
    except Transport:
        return None
    if not (200 <= status < 300):
        return None
    try:
        fields = json.loads(body).get("preview", {}).get("fields", [])
    except (json.JSONDecodeError, AttributeError):
        return None
    return {f.get("field") for f in fields
            if isinstance(f, dict) and f.get("source") == "combo"
            and f.get("value") is not None}


def mode_require_problems(row: dict, sheet: set[str] | None = None,
                          family: str | None = None) -> list[tuple[str, str]]:
    """Returns (level, text) pairs. Presence semantics match the Rust: non-denoise
    keys test row-key PRESENCE (extras.contains_key); denoise tests the resolved
    dial, which covers BOTH the top-level control key and the dials object.
    m4: EVERY sheet-capable required key (denoise, refine, upscaleModel, latentUpscale
    and inputResize-via-the-sheet's-upscaleModel) downgrades to a NOTE when the
    sheet may carry it - `sheet` None (offline/unreadable) keeps the honest
    UNVERIFIED note; a resolved sheet answers it: carried -> note (legal), absent
    -> FAIL. inputImage/inputMask never ride a sheet: always FAIL when missing.
    denoise law (the door's own, fill_plane.rs:1562-1589): the ONLY arm that pins
    denoise is h3Edit.ref2img (the door writes 1.0 and the preview says pinned);
    every other still row must supply denoise in the row (top level or dials) or
    take it from the defaults sheet, else the door refuses."""
    out: list[tuple[str, str]] = []
    mode = row.get("mode")
    required = MODE_REQUIRES.get(mode) if isinstance(mode, str) else None
    if not required:
        return out
    dials = row.get("dials")
    for key in required:
        if key == "denoise":
            # The door reads dial_value(fields, "denoise") (fill_plane.rs:1578), which
            # covers BOTH seats a row may state it in: the top-level control key
            # (IMAGE_SHEET_KNOBS, fill_plane.rs:1022, read from extras into the ladder)
            # AND the dials object. Satisfied when the value is present in EITHER.
            if row.get("denoise") is not None:
                continue
            if isinstance(dials, dict) and dials.get("denoise") is not None:
                continue
            # The ONE arm that pins denoise: h3Edit.ref2img. It has no strength dial,
            # so the door WRITES 1.0 and the preview says pinned (fill_plane.rs:1562,
            # jobs::h3_ref2img_engaged). Every other still row falls through to the
            # normal sheet/row/note/FAIL path - the family-wide waiver was the lie.
            if (row.get("h3Edit") or {}).get("ref2img") is True:
                out.append(("ok", "denoise is pinned to 1 by the h3Edit.ref2img arm; "
                                  "the door writes it and the preview says pinned"))
                continue
            if sheet is None:
                out.append(("note", MODE_REQUIRES_SENTENCE.format(mode=mode, key=key)
                            + " - UNVERIFIED offline: the defaults sheet may carry it"))
            elif "denoise" in sheet:
                out.append(("note", "denoise rides the defaults sheet (source combo, "
                                    "GET /v1/defaults preview) - the row is legal"))
            else:
                out.append(("FAIL", MODE_REQUIRES_SENTENCE.format(mode=mode, key=key)))
            continue
        if key in row:                    # presence, like extras.contains_key
            continue
        if key in ("inputImage", "inputMask"):
            out.append(("FAIL", MODE_REQUIRES_SENTENCE.format(mode=mode, key=key)))
        elif sheet is None:
            out.append(("note", MODE_REQUIRES_SENTENCE.format(mode=mode, key=key)
                        + " - UNVERIFIED offline: the defaults sheet may carry it"))
        elif key == "inputResize":
            if "upscaleModel" in sheet:
                out.append(("note", "inputResize is injected from the sheet's stored "
                                    "upscaleModel (fill_plane.rs:1524-1535) - the row "
                                    "is legal"))
            else:
                out.append(("FAIL", MODE_REQUIRES_SENTENCE.format(mode=mode, key=key)))
        elif key in sheet:
            out.append(("note", f"'{key}' rides the defaults sheet (source combo) - "
                                "the row is legal"))
        else:
            out.append(("FAIL", MODE_REQUIRES_SENTENCE.format(mode=mode, key=key)))
    return out


# d1f2cfd: subjects joined the dialmake DOOR law (jobs_dial_make.rs
# validate_dial_make_request, one home for every caller): a missing/blank
# subjects row refuses at the queue instead of spending the cycle and dying at
# backend validation. Byte-mirror of the engine sentence.
DIALMAKE_SUBJECTS_SENTENCE = ("Invalid dial make: subjects is required as a non-blank "
                             "string - the maker node validates it, so a missing or "
                             "blank subjects row would spend the whole cycle and die "
                             "at backend validation")


def dialmake_subject_problems(row: dict) -> list[str]:
    """The dialmake subjects law (d1f2cfd): subjects must be a non-blank string -
    missing, null, non-string or whitespace-only refuses at the queue."""
    subjects = row.get("subjects")
    if not (isinstance(subjects, str) and subjects.strip()):
        return [DIALMAKE_SUBJECTS_SENTENCE]
    return []


MODE_FORBIDS: dict[str, tuple[str, ...]] = {
    "t2i": ("inputImage", "inputMask", "maskBlur", "inpaintCrop", "inputLayers",
            "inputResize", "upscaleModel", "refine", "latentUpscale", "h3Edit",
            "faceRefine"),
    "i2i": ("inputMask", "maskBlur", "inpaintCrop", "upscaleModel", "refine"),
    "inpaint": ("inputResize", "upscaleModel", "refine", "latentUpscale"),
    "refine": ("inputMask", "maskBlur", "inpaintCrop", "upscaleModel", "latentUpscale"),
    "upscale": ("refine", "inputMask", "maskBlur", "inpaintCrop", "latentUpscale"),
}


def mode_forbid_problems(row: dict) -> list[str]:
    """Presence-based, exactly like the Rust (the loop walks the extras map and
    tests `forbids.contains(&key)` - a key PRESENT with any value refuses)."""
    mode = row.get("mode")
    forbidden = MODE_FORBIDS.get(mode) if isinstance(mode, str) else None
    if not forbidden:
        return []
    return [MODE_FORBIDS_SENTENCE.format(mode=mode, key=key)
            for key in row if key in forbidden]


# 2. H3 lane-vs-mode (fill_plane.rs D14 arm, right after the extras loop; the
#    family gate is jobs_video::is_h3 = minimax-h3 | minimax-h3-hyperflow).
H3_FAMILIES = ("minimax-h3", "minimax-h3-hyperflow")


def lane_mode_problems(row: dict, family: str | None) -> list[str]:
    """The `videos`/`audio` lanes refuse BY NAME wherever no recipe reads them:
    the H3 families refuse them in every mode but ref2va (D14); a NON-H3 family
    refuses them in EVERY mode (d1f2cfd widening - the ltx-2/wan compiler arms
    read no reference lane). Grammar fires before existence - no placement lookup
    here (PR3 B2 note)."""
    # d1f2cfd WIDENING: the silent-drop class ends everywhere. The lanes refuse
    # BY NAME wherever no recipe reads them: the H3 families refuse them in every
    # mode but ref2va (D14); a NON-H3 family refuses them in EVERY mode - the
    # ltx-2/wan compiler arms never read the arrays (including ltx-2's own ref2va
    # row, whose block has no media leg). An unresolved family (None) cannot
    # mirror the recipe law offline - the door decides.
    lanes = [name for name in ("videos", "audio")
             if isinstance(row.get(name), list) and row[name]]
    if not lanes or family is None:
        return []
    mode = row.get("mode")
    word = "lane" if len(lanes) == 1 else "lanes"
    verb = "belongs" if len(lanes) == 1 else "belong"
    # the Rust joins with "', '" (fill_plane.rs D14): two lanes read 'videos', 'audio'.
    joined = "', '".join(lanes)
    if family in H3_FAMILIES:
        if mode == "ref2va":
            return []
        return [f"the '{joined}' {word} {verb} to mode ref2va only on the "
                "MiniMax H3 families (stock: the REF2VA media bag is their only reader); "
                f"mode '{mode}' drops them - use mode ref2va or remove the {word}"]
    # the engine's non-H3 branch (fill_plane.rs, the "!(is_h3 && ref2va)" arm):
    # its own sentence, byte-mirrored.
    return [f"the '{joined}' {word} dropped by this recipe: the stock video compiler "
            "reads them only into the MiniMax H3 families' REF2VA media bag, and family "
            f"'{family}' mode '{mode}' consumes neither lane - remove the {word} or run "
            "the row on a MiniMax H3 family in mode ref2va"]


# 3. inputResize closed shape (the queue-door wall; docs 3.4's sentence is the
#    engine's own, PR3 C1r/C2r/C3r measured verbatim). ONE sentence for every
#    violation: foreign keys, missing/foreign crop words, off-grid edges, pad.
INPUT_RESIZE_SENTENCE = ("inputResize needs {width,height,crop,pad?}: crop is "
                         "center|disabled, width/height integers 8..=8192 aligned to 8, "
                         "pad is {left,right,top,bottom} each 0..=8192 aligned to 8")


def input_resize_problems(block) -> list[str]:
    """Closed key set BOTH ways (a foreign key refuses - PR3 C3r), crop words
    center|disabled, every edge an int 8..=8192 aligned to 8, pad keys closed.
    The engine answers ONE sentence for all of them, so the mirror collapses."""
    if not isinstance(block, dict):
        return [INPUT_RESIZE_SENTENCE]
    if any(k not in ("width", "height", "crop", "pad") for k in block):
        return [INPUT_RESIZE_SENTENCE]
    for key in ("width", "height"):
        value = block.get(key)
        if not isinstance(value, int) or isinstance(value, bool) \
                or not (8 <= value <= 8192) or value % 8 != 0:
            return [INPUT_RESIZE_SENTENCE]
    if block.get("crop") not in ("center", "disabled"):
        return [INPUT_RESIZE_SENTENCE]
    pad = block.get("pad")
    if "pad" in block:                      # PRESENCE: an explicit null pad refuses too
        if not isinstance(pad, dict) or len(pad) != 4 \
                or any(k not in ("left", "right", "top", "bottom") for k in pad):
            # m1 (fill_plane.rs:4614-4626): pad is EXACTLY {left,right,top,bottom}
            # (o.len() == 4) - a partial pad refuses with this sentence.
            return [INPUT_RESIZE_SENTENCE]
        for value in pad.values():
            if not isinstance(value, int) or isinstance(value, bool) \
                    or not (0 <= value <= 8192) or value % 8 != 0:
                return [INPUT_RESIZE_SENTENCE]
    return []


# 4. video closed-key set (fill_plane.rs:1965's refusal; the 14 optional keys are
#    VIDEO_PASSTHROUGH_KEYS at :92; PR3 D4 measured the sentence verbatim).
VIDEO_PASSTHROUGH_KEYS = ("dials", "streamDecode", "faceRefine", "enhancedPreview",
                          "latentUpscale", "videoPost", "sourceVideo", "output",
                          "loras", "options", "firstFrame", "lastFrame", "chunks",
                          "audioEnhance")
VIDEO_MODES = ("t2v", "i2v", "v2v", "video", "ref2va")
# the request fields, slots, control keys, reference arrays, bags and family
# blocks the video arm's own match consumes (fill_plane.rs:1934-1958); ltx/wan
# refuse as another family's block with THEIR OWN sentence, so they ride here.
VIDEO_ROW_KEYS = frozenset((
    "family", "mode", "model",
    "checkpoint", "positivePrompt", "outputPrefix", "diffusion",
    "seed", "frames", "frameRate",
    "images", "videos", "audio", "refmods", "h3", "ltx", "wan",
)) | frozenset(VIDEO_PASSTHROUGH_KEYS)
VIDEO_CLOSED_SENTENCE = ("'{key}' is not an intent key the '{mode}' door accepts; the "
                         'closed set is the video recipe\'s optional keys dials, '
                         'streamDecode, faceRefine, enhancedPreview, latentUpscale, '
                         'videoPost, sourceVideo, output, loras, options, firstFrame, '
                         'lastFrame, chunks, audioEnhance, the slots ["checkpoint", '
                         '"positivePrompt", "outputPrefix", "diffusion"], the control '
                         'keys seed/frames/frameRate, the reference arrays '
                         "images/videos/audio, the 'refmods' bag and the 'h3' block")


def video_key_problems(row: dict) -> list[str]:
    """On a video-mode row, any top-level key outside the closed set refuses BY
    NAME with the engine's sentence (PR3 D4: rtxPost on a t2v row)."""
    mode = row.get("mode")
    if mode not in VIDEO_MODES:
        return []
    return [VIDEO_CLOSED_SENTENCE.format(key=key, mode=mode)
            for key in row if key not in VIDEO_ROW_KEYS]


# M6: the engine's frames law is a RANGE gate then a GRID gate (fill_plane.rs
# check_video_ranges: `integer("frames").filter(|f| (offset.max(1)..=3600))`, then
# `(frames - offset) % step == 0`). The grid per family is video_grid() (fill_plane.rs,
# pinned by video_grids_mirror_the_stock_latent_law): H3 17k+5, ltx-2 8k+1, wan 4k+1,
# unknown families default 8k+1. The old mirror hard-coded the H3 grid with a floor of
# 22 - it false-REFUSED the legal frames=5 (offset itself) and false-PASSED 3609
# (over the ceiling).
VIDEO_GRIDS: dict[str, tuple[int, int]] = {
    "minimax-h3": (17, 5), "minimax-h3-hyperflow": (17, 5),
    "ltx-2": (8, 1), "wan": (4, 1),
}
FRAMES_CEILING = 3600               # fill_plane.rs: the 1..=3600 range gate


def check_frames_grid(frames, family: str | None = None) -> list[str]:
    """Mirror of the engine's frames law, BOTH directions (M6): the range gate
    offset.max(1)..=3600 first (the door's own sentence), then the family's k+offset
    grid. family None on a film row rides the H3 grid - the film arm IS H3."""
    step, offset = VIDEO_GRIDS.get(family or "minimax-h3", (8, 1))
    low = max(offset, 1)
    if not isinstance(frames, int) or isinstance(frames, bool) \
            or not (low <= frames <= FRAMES_CEILING):
        return [f"frames must be an integer {low}..={FRAMES_CEILING}; supply it in "
                "the request (the door's range gate, fill_plane.rs)"]
    if (frames - offset) % step != 0:
        return [f"frames {frames} must be {step}k+{offset} for family "
                f"'{family or 'minimax-h3'}' (the latent grid law)"]
    return []


def rack_row(cfg: dict, name: str) -> dict | None:
    """A --dial name[:strength] -> a rack row (docs 3.6b intent-parity law).

    The wire value is `dials/<name>.safetensors` (jobs_video.rs dial_file: the
    "dials/" prefix + .safetensors suffix are mandatory, forward slashes); a value
    already carrying the prefix rides as typed. strength is the CONFIG rack default
    when absent. Returns None when the shape is unusable.
    """
    dial, _, rest = name.partition(":")
    if not dial:
        return None
    if not dial.startswith("dials/"):
        dial = f"dials/{dial}"
        if not dial.lower().endswith(".safetensors"):
            dial += ".safetensors"
    try:
        strength = float(rest) if rest else float(cfg.get("rack_strength", 1.0))
    except ValueError:
        return None
    return {"dial": dial, "strength": strength}


# ═══════════════════════════════════════════════════════════════════════════════
# the wall-check checklist --dry-run prints (works offline; live where it can)
# ═══════════════════════════════════════════════════════════════════════════════
def try_inputs(cfg: dict) -> set[str] | None:
    """GET /v1/inputs placement names (docs 4), or None when the plane is down.

    Dry-run works offline: an unreachable plane degrades this check to a note,
    never a failure - the door enforces INPUT_MISSING at queue time anyway
    (docs 2 wall order: existence AFTER grammar).
    """
    try:
        status, body = request(cfg, "GET", "/v1/inputs")
    except Transport:
        return None
    if not (200 <= status < 300):
        return None
    try:
        return {item["name"] for item in json.loads(body).get("inputs", [])}
    except (json.JSONDecodeError, KeyError, TypeError):
        return None


def wall_check(cfg: dict, row: dict, kind: str, family: str | None = None) -> bool:
    """Print the WALL-CHECK checklist for one row; True when nothing hard-failed.

    The checklist the kit itself evaluates: canvas law, prompt cap, queue-body cap,
    rtx pairing + result canvas, rack rows + dial files, frames grid + pixel-frames
    budget, input placements, family mode wall. Wall order note (docs 2): at the
    door, grammar fires BEFORE existence, and CYCLE_IN_FLIGHT guards
    generate/defaults - NEVER the queue (a row queues beside a live cycle).

    `family` is the ALIAS-RESOLVED family for rows that carry no family stamp
    (still rows: the door resolves the family from the model, docs 1/2) - without
    it the family-grid and mode-wall checks would degrade to the generic wall.
    """
    ok = True
    lines: list[tuple[str, str]] = []
    family = row.get("family") or family

    def add(level, text):
        nonlocal ok
        lines.append((level, text))
        if level == "FAIL":
            ok = False

    prompt = row.get("positivePrompt")
    if isinstance(prompt, str):
        # T5: the door counts UTF-16 units and forbids NUL (jobs.rs:1134) - not
        # UTF-8 bytes, and the NUL wall was missing from this mirror entirely.
        if "\0" in prompt:
            add("FAIL", "prompt carries a NUL (the door refuses: 'maximum 16384 "
                        "UTF-16 units, no NUL', jobs.rs:1134)")
        units = len(prompt.encode("utf-16-le")) // 2
        if units > MAX_PROMPT_UNITS:
            add("FAIL", f"prompt {units} UTF-16 units > {MAX_PROMPT_UNITS} cap "
                        "(jobs.rs:1134; docs 2 words it the 16 KiB cap)")
        else:
            add("ok", f"prompt {units} UTF-16 units <= {MAX_PROMPT_UNITS} cap, no NUL "
                      "(jobs.rs:1134)")

    body = json.dumps(row, ensure_ascii=False).encode("utf-8")
    if len(body) > MAX_QUEUE_BODY:
        add("FAIL", f"queue body {len(body)} B > {MAX_QUEUE_BODY} B (128 KiB, routes.rs)")
    else:
        add("ok", f"queue body {len(body)} B <= {MAX_QUEUE_BODY} B (128 KiB, routes.rs)")

    dials = row.get("dials")
    if isinstance(dials, dict):
        # Only STAMPED edges are wall-checked: an unstamped width/height rides the
        # family default (source "stock") and the defaults sheet ("combo"), so the
        # canvas law has nothing to bind there (owner ruling 2026-12-12).
        if dials.get("width") is None or dials.get("height") is None:
            # No stamped canvas reads plainly: the old f-string printed the literal
            # "NonexNone" for the unstamped pair. A half-stamped edge keeps its pair.
            pair = "none in the row" if dials.get("width") is None \
                and dials.get("height") is None \
                else f"{dials.get('width')}x{dials.get('height')}"
            add("note", f"canvas unstamped ({pair}): "
                        "the family default + defaults sheet ride (stock/combo)")
        problems = check_canvas(cfg, dials.get("width"), dials.get("height"), family)
        problems = [p for p in problems
                    if "None" not in p]  # the None edges are the family default's law
        if problems:
            for problem in problems:
                add("FAIL", f"canvas: {problem}")
        elif dials.get("width") is not None and dials.get("height") is not None:
            grid = cfg.get("family_grids", {}).get(family) if family else None
            grid_note = f", {family} grid {grid}" if grid else ", generic 8-alignment"
            add("ok", f"canvas {dials.get('width')}x{dials.get('height')}: "
                      f"8..8192 x8{grid_note}, px <= {MAX_CANVAS_PIXELS} (jobs.rs)")
    elif isinstance(dials, list):
        # the Dial Rack ARRAY (docs 3.6b): row cap, per-row shape, dial file law.
        if len(dials) > DIAL_ROWS_CAP:
            add("FAIL", f"dial rack has {len(dials)} rows, cap {DIAL_ROWS_CAP} (jobs_video.rs)")
        root = cfg.get("models_root")
        shelf = Path(root) / "loras" / "dials" if root else None
        if shelf is None:
            add("note", "CONFIG models_root is None (a box fact: set \"models_root\" in "
                        "tools/deas_call.json) - dial file existence unverified")
        for item in dials:
            if not isinstance(item, dict) or not isinstance(item.get("dial"), str):
                add("FAIL", f"rack row is not {{dial, strength, on?, time?}}: {item}")
                continue
            strength = item.get("strength")
            if not isinstance(strength, (int, float)) or isinstance(strength, bool) \
                    or not (-DIAL_LEVEL <= strength <= DIAL_LEVEL):
                add("FAIL", f"rack row strength {strength} outside -20..20 (jobs_video.rs)")
            dial = item["dial"]
            if not dial.startswith("dials/") or not dial.lower().endswith(".safetensors"):
                add("FAIL", f"rack dial '{dial}' must be dials/<name>.safetensors "
                            "(jobs_video.rs dial_file)")
                continue
            if shelf is not None and (shelf / dial[len("dials/"):]).is_file():
                add("ok", f"dial file {dial} exists on the shelf")
            elif shelf is not None:
                add("FAIL", f"dial file {dial} NOT under {shelf} (queue-time MODEL_MISSING, "
                            "docs 3.6b)")

    # T-A mirror order = the engine's own (PR3 wall-order finding): the mode-key
    # FORBIDS wall and the video closed-key wall fire in the extras loop, the
    # lane-vs-mode wall right after it, the inputResize shape wall with the block
    # itself - ALL BEFORE the rtxPost leg wall below.
    for problem in mode_forbid_problems(row):
        add("FAIL", problem)
    for problem in video_key_problems(row):
        add("FAIL", problem)
    for problem in lane_mode_problems(row, family):
        add("FAIL", problem)
    # m2 (T6 one level up): PRESENCE, not non-None - an explicit-null inputResize
    # reaches the door's shape wall (value.as_object() fails) and refuses; the old
    # `is not None` gate hid it here.
    if "inputResize" in row:
        for problem in input_resize_problems(row["inputResize"]):
            add("FAIL", problem)
    # M3/m4: the mode REQUIRES wall (fill_plane.rs:1577, all families) - engine order
    # is right here, after the extras/lane/inputResize walls and before the rtxPost
    # leg. m4: the sheet is CONSULTED (one GET; offline -> honest notes) for every
    # sheet-capable required key, not just denoise.
    mode = row.get("mode")
    sheet = try_defaults_sheet(cfg, family, mode if isinstance(mode, str) else None)
    for level, text in mode_require_problems(row, sheet, family):
        add(level, text)
    # d1f2cfd: the dialmake subjects door law (jobs_dial_make.rs, one home).
    if mode == "dialmake":
        for problem in dialmake_subject_problems(row):
            add("FAIL", problem)

    # m2: PRESENCE, not non-None - an explicit-null rtxPost reaches the door's
    # validate_rtx (keys_in(Null) is false) and refuses.
    if "rtxPost" in row:
        # W1 R1 (ada732e): the LEG law first, with the engine's own words -
        # refine / inputResize / inpaintCrop / a reshaping latentUpscale refuse
        # BY NAME (jobs_video_post::rtx_post_leg_refusal; door fill_plane.rs:5196,
        # compiler jobs.rs:1032).
        refusal = rtx_leg_refusal(row)
        if refusal:
            add("FAIL", refusal)
        block = row["rtxPost"]
        if not isinstance(block, dict):
            add("FAIL", "rtxPost: must be a non-empty object (an explicit null or any "
                        "non-object refuses - jobs_video_post.rs validate_rtx)")
            block = {}
        for problem in check_rtx_shape(block):
            add("FAIL", f"rtxPost: {problem}")
        # Owner ruling 2026-12-13: no pairing law left — the stage rides any image row.
        # The RESULT canvas law and the scale window stay.
        upscale = block.get("upscale")
        if not isinstance(upscale, dict):
            upscale = {}
        scale = upscale.get("scale", 1.0)
        source_w = dials.get("width") if isinstance(dials, dict) else None
        source_h = dials.get("height") if isinstance(dials, dict) else None
        if isinstance(scale, (int, float)) and not isinstance(scale, bool):
            if isinstance(source_w, int) and isinstance(source_h, int):
                rw, rh = rtx_result_canvas(source_w, source_h, scale)
                # T8: the door's RESULT wall is edges 8..=8192 aligned to 8 AND
                # the pixel product (jobs_video_post.rs rtx_post_canvas_law,
                # the shared predicate, R6/T15) - NO family grid on the RESULT:
                # the grid binds the SOURCE dials only, and this mirror used to
                # apply it to the product too (a false refusal).
                problems = check_canvas(cfg, rw, rh, None)
                if problems:
                    for problem in problems:
                        add("FAIL", f"rtx result canvas {rw}x{rh}: {problem}")
                else:
                    add("ok", f"rtx result canvas {rw}x{rh} holds the stock law "
                              "(jobs.rs rtx_result_canvas; edges %8 + px product, "
                              "no family grid on the result)")
            else:
                # T8: the skip is no longer silent - unstamped edges ride the
                # family default + defaults sheet, and this mirror cannot read
                # the sheet offline; say so instead of passing a row unmeasured.
                add("note", f"rtx result canvas unstamped ({source_w}x{source_h}): "
                            "the family default + defaults sheet ride the source "
                            "edges; the door measures the merged dial pair "
                            "(fill_plane.rs rtxPost arm) - unverified here")
            if not (cfg.get("rtx_scale_warn_below", 1.0) <= scale
                    <= cfg.get("rtx_scale_warn_above", 2.0)):
                add("warn", f"rtx scale {scale} outside the sane "
                            f"{cfg.get('rtx_scale_warn_below', 1.0)}.."
                            f"{cfg.get('rtx_scale_warn_above', 2.0)} window "
                            "(legal 1..4 - the node multiplies the canvas)")

    # film: frames grid + pixels-frames budget (fill_plane.rs:2302 refuses ABOVE
    # MAX_VIDEO_PIXEL_FRAMES). T9: a RACK row's canvas resolves from the defaults
    # sheet + family (routes.rs:1440), NOT from CONFIG film_defaults - the budget
    # is marked unverified there instead of computed against the wrong extent.
    if kind == "film":
        # M6: the family's own grid (the film arm rides H3 when no family resolved).
        # An unstamped frames rides the door's stock completion (fill_plane.rs):
        # note, not FAIL - the grid wall is unverified offline, like T9's rack note.
        frames = row.get("frames")
        if frames is None:
            add("note", "frames not stamped: the door completes frameRate/frames from "
                        "the family plugin's video block (source 'stock', "
                        "fill_plane.rs) - grid/budget walls unverified offline")
        else:
            for problem in check_frames_grid(frames, family or "minimax-h3"):
                add("FAIL", f"frames: {problem}")
        if isinstance(dials, list):
            add("note", "pixels-frames budget unverified on a rack row: the canvas "
                        "resolves from the defaults sheet + family (routes.rs:1440), "
                        "which this mirror does not read offline (T9)")
        elif isinstance(dials, dict):
            frames_w = dials.get("width")
            frames_h = dials.get("height")
            if not isinstance(frames_w, int):
                frames_w = cfg["film_defaults"].get("width")
            if not isinstance(frames_h, int):
                frames_h = cfg["film_defaults"].get("height")
            if isinstance(frames_w, int) and isinstance(frames_h, int) \
                    and isinstance(frames, int):
                budget = frames_w * frames_h * frames
                if budget > MAX_VIDEO_PIXEL_FRAMES:
                    add("FAIL", f"pixels-frames {frames_w}x{frames_h}x{frames} = {budget} > "
                                f"{MAX_VIDEO_PIXEL_FRAMES} (fill_plane.rs)")
                else:
                    add("ok", f"pixels-frames {budget} <= {MAX_VIDEO_PIXEL_FRAMES} "
                              "(fill_plane.rs)")
            else:
                add("note", "pixels-frames budget unverified: an unstamped canvas "
                            "edge rides the defaults sheet (this mirror cannot read it)")

    # input placements: listed by GET /v1/inputs when the plane answers (docs 4).
    named = []
    if isinstance(row.get("inputImage"), str):
        named.append(row["inputImage"])
    for item in row.get("images") or []:
        if isinstance(item, str):
            named.append(item)
    if named:
        placements = try_inputs(cfg)
        if placements is None:
            add("note", "GET /v1/inputs unreachable - placements unverified offline "
                        "(the door enforces INPUT_MISSING at queue)")
        else:
            for name in named:
                if name in placements:
                    add("ok", f"input placement '{name}' is on the shelf")
                else:
                    add("FAIL", f"input placement '{name}' NOT in GET /v1/inputs "
                                "(INPUT_MISSING at the door)")

    mode = row.get("mode")
    if family and family in cfg.get("family_modes", {}):
        declared = cfg["family_modes"][family]
        if mode and mode not in declared:
            add("FAIL", f"family '{family}' does not declare mode '{mode}' "
                        f"(declares: {', '.join(declared)}) - MODE_UNSUPPORTED (docs 2)")
        else:
            add("ok", f"mode '{mode}' declared by family '{family}'")
    elif family:
        add("note", f"family '{family}' not in CONFIG family_modes - mode wall unverified")

    print("WALL-CHECK (courtesy mirror of source - the door's walls are the authority;")
    print("walls fire grammar BEFORE existence; CYCLE_IN_FLIGHT never guards the queue, docs 2):")
    for level, text in lines:
        print(f"  [{level}] {text}")
    return ok


# ═══════════════════════════════════════════════════════════════════════════════
# row builders — the VERBATIM law: prompts arrive whole and ride as-is (law 1)
# ═══════════════════════════════════════════════════════════════════════════════
def build_still(cfg: dict, args) -> tuple[dict, list[tuple[str, str]]]:
    """Assemble the still-image row. Returns (row, extra notes for the checklist)."""
    model, family = resolve_model(cfg, args.model)
    mode = args.mode or cfg["still_defaults"].get("mode", "t2i")
    prompt = read_verbatim(args.prompt)
    if prompt is None:
        raise SystemExit("a prompt is required (positional, or @file)")
    seat = args.model or cfg["default_model"]
    notes: list[tuple[str, str]] = [
        ("note", f"model seat: '{seat}' -> {model} "
                 f"({'12-hex passthrough' if HEX12.fullmatch(seat) else 'alias from CONFIG'}, "
                 f"family {family or 'unknown'})")]

    row: dict = {"model": model, "mode": mode, "positivePrompt": prompt,
                 "outputPrefix": args.out or cfg["output_prefix"]}
    dials: dict = {}
    defaults = cfg["still_defaults"]
    width = args.width if args.width is not None else defaults.get("width")
    height = args.height if args.height is not None else defaults.get("height")
    if width is not None:
        dials["width"] = width
    if height is not None:
        dials["height"] = height
    for key in ("steps", "cfg", "sampler", "scheduler"):
        value = getattr(args, key, None)
        if value is None:
            value = defaults.get(key)
        if value is not None:
            dials[key] = value
    # denoise: REQUIRED on i2i-family rows (docs 3.1/3.2 - the door refuses without
    # it); a CONFIG house value rides when the flag is absent.
    denoise = args.denoise
    if denoise is None and mode in ("i2i", "inpaint"):
        denoise = defaults.get("denoise")
    if denoise is not None:
        dials["denoise"] = denoise
    if args.seed is not None:
        row["seed"] = args.seed
    elif cfg.get("seed") is not None:
        row["seed"] = cfg["seed"]
    if args.input:
        row["inputImage"] = args.input
    # T-B (P4): the inpaint grammar the tool used to lack - the three mask keys are
    # top-level row keys (docs 3.2), every @json rides VERBATIM (law 1).
    if getattr(args, "input_mask", None):
        row["inputMask"] = args.input_mask
    if getattr(args, "mask_blur", None) is not None:
        if not (0 <= args.mask_blur <= 31):
            raise SystemExit("--mask-blur is an integer 0..31 (docs 3.2)")
        row["maskBlur"] = args.mask_blur
    if getattr(args, "inpaint_crop", None) is not None:
        row["inpaintCrop"] = read_json_verbatim(args.inpaint_crop, "--inpaint-crop")
    if dials:
        row["dials"] = dials
    # dials additions (closed dials set, docs 2): negativePrompt, imageFormat,
    # seedMode ride INSIDE dials.
    if args.negative is not None:
        # T1: @file is READ byte-for-byte like every other verbatim value - the
        # old code shipped the literal "@file" string into dials.negativePrompt.
        dials["negativePrompt"] = read_verbatim(args.negative)
    if args.image_format is not None:
        dials["imageFormat"] = args.image_format
    if args.seed_mode is not None:
        dials["seedMode"] = args.seed_mode
    if dials:
        row["dials"] = dials
    # top-level control keys (docs 2/3.3/3.4): imageCompression, upscaleModel,
    # refine, latentUpscale, faceRefine, loras. Every @json rides VERBATIM - the
    # script only inserts the key. `queue @file` is the sanctioned escape hatch for
    # any row shape the flags do not cover.
    if args.loras is not None:
        row["loras"] = read_json_verbatim(args.loras, "--loras")
    if args.image_compression is not None:
        if not (0 <= args.image_compression <= 100):
            raise SystemExit("--image-compression is an integer 0..=100 (REVERSED: "
                             "0 lossless, 100 maximum loss, docs 3.3)")
        row["imageCompression"] = args.image_compression
    if args.upscale_model is not None:
        row["upscaleModel"] = args.upscale_model
    for key, value in (("refine", args.refine), ("latentUpscale", args.latent_upscale),
                       ("faceRefine", args.face_refine)):
        if value is not None:
            row[key] = read_json_verbatim(value, f"--{key}")

    # H3 picture-edit arm: h3Edit belongs to i2i/inpaint on minimax-h3 (docs 3.5;
    # jobs.rs h3 law: it is exactly the minimax still edit). Never the `h3` block
    # (video-only), no sigmas/refine here (docs 3.5).
    if family == "minimax-h3" and mode in ("i2i", "inpaint"):
        row["h3Edit"] = dict(cfg["h3_edit"])
        # M3: the H3 denoise wall was a false FAIL - the door's requires wall accepts
        # denoise from the defaults sheet ("denoise may come from the defaults sheet",
        # fill_plane.rs:1583). This builder cannot read the sheet: NOTE, not FAIL.
        if denoise is None:
            notes.append(("note", f"mode '{mode}' on H3 carries no dials.denoise: the "
                                  "requires wall accepts denoise from the defaults sheet "
                                  "(fill_plane.rs) - unverified offline"))
    # (the inpaint-without-inputMask FAIL moved to the generic mode-REQUIRES mirror in
    # wall_check, M3 - ONE home, the engine's own sentence.)

    # rtxPost: gated by CONFIG rtx.enabled (SHIPPED FALSE - DEAS attaches nothing
    # unless the row says so, owner ruling 2026-12-12; this box enables it in
    # tools/deas_call.json). Owner ruling 2026-12-13: legal for ANY image family and
    # any image mode (t2i/i2i/inpaint/refine/upscale) — the pairing law is gone.
    # Video rows stay skipped with the alternatives note. `enabled` is this tool's
    # switch and never rides the row.
    if args.no_rtx:
        notes.append(("skip", "--no-rtx: rtxPost not attached"))
    elif not cfg["rtx"].get("enabled", False):
        notes.append(("skip", "rtxPost NOT attached: rtx.enabled=false in CONFIG (the "
                              "shipped default - DEAS attaches nothing unless the row says "
                              "so). The box enables it in tools/deas_call.json."))
    elif mode in ("t2i", "i2i", "inpaint", "refine", "upscale"):
        block = {k: v for k, v in json.loads(json.dumps(cfg["rtx"])).items()
                 if k != "enabled"}
        if args.rtx_scale is not None:
            block.setdefault("upscale", {})["scale"] = args.rtx_scale
        row["rtxPost"] = block
        notes.append(("ok", "rtxPost attached: any image family, any image mode "
                            "(owner ruling 2026-12-13, docs 3.5b)"))
    else:
        notes.append(("skip", f"rtxPost NOT attached (mode '{mode}'): the stage rides "
                              "IMAGE rows only (owner ruling 2026-12-13); legal "
                              "alternatives: upscaleModel, latentUpscale, refine"))
    return row, notes


def build_film(cfg: dict, args) -> tuple[dict, list[tuple[str, str]]]:
    """Assemble the ref2va film row (docs 3.7). --input is required: the reference
    picture rides `images` (a placement string). The prompt rides verbatim."""
    model, family = resolve_model(cfg, args.model or cfg.get("default_film_model"))
    prompt = read_verbatim(args.prompt)
    if prompt is None:
        raise SystemExit("a prompt is required (positional, or @file)")
    if not args.input:
        raise SystemExit("--input is required on a film row: the reference placement "
                         "(GET /v1/inputs; docs 3.7)")
    seat = args.model or cfg.get("default_film_model")
    notes: list[tuple[str, str]] = [
        ("note", f"model seat: '{seat}' -> {model} "
                 f"({'12-hex passthrough' if HEX12.fullmatch(seat) else 'alias from CONFIG'}, "
                 f"family {family or 'unknown'})")]
    if family and family not in ("minimax-h3", "minimax-h3-hyperflow"):
        notes.append(("FAIL", f"family '{family}' has no ref2va arm - the film recipe and "
                              "the rack are MiniMax H3 (docs 3.6b/3.7)"))

    defaults = cfg["film_defaults"]
    row: dict = {"model": model, "mode": "ref2va",
                 "positivePrompt": prompt,
                 "outputPrefix": args.out or cfg["output_prefix"],
                 "images": [args.input]}
    if family:
        row["family"] = family
    # frames/frameRate: ship DO-NOT-STAMP - the door completes them from the family
    # plugin's video block (source "stock", fill_plane.rs); house values ride via
    # CONFIG/deas_call.json or the flags.
    frames = args.frames if args.frames is not None else defaults.get("frames")
    if frames is not None:
        row["frames"] = frames
    frame_rate = args.fps if args.fps is not None else defaults.get("frameRate")
    if frame_rate is not None:
        row["frameRate"] = frame_rate
    if args.seed is not None:
        row["seed"] = args.seed
    elif cfg.get("seed") is not None:
        row["seed"] = cfg["seed"]

    rack = []
    for item in args.dial or []:
        built = rack_row(cfg, item)
        if built is None:
            raise SystemExit(f"--dial wants name[:strength] (or dials/<file>.safetensors"
                             f"[:strength]), got '{item}'")
        rack.append(built)

    if rack:
        # The JSON shape is the discriminator (routes.rs:1440): an ARRAY dials key
        # rides the rack and the ladder is NOT stamped - width/steps/cfg/sampler/
        # scheduler resolve from the defaults sheet (docs 5.4) and the family.
        row["dials"] = rack
        notes.append(("note", "--dial rack rows sent: dials is the ARRAY shape, so the "
                              "ladder OBJECT is not stamped - steps/cfg/sampler/scheduler "
                              "resolve from the defaults sheet (routes.rs:1440, docs 5.4)"))
    else:
        dials: dict = {}
        width = args.width if args.width is not None else defaults.get("width")
        height = args.height if args.height is not None else defaults.get("height")
        if width is not None:
            dials["width"] = width
        if height is not None:
            dials["height"] = height
        for key in ("steps", "cfg", "sampler", "scheduler"):
            value = getattr(args, key, None)
            if value is None:
                value = defaults.get(key)
            if value is not None:
                dials[key] = value
        if dials:
            row["dials"] = dials

    # The h3 block: audioVae/shiftVideo/shiftAudio REQUIRED at the door
    # (fill_plane.rs h3 law). ref2va carries NO h3.mode word - the door writes
    # REF2VA itself (fill_plane.rs: "mode ref2va always runs REF2VA").
    h3_block = {k: v for k, v in cfg["h3"].items() if v is not None}
    if "audioVae" not in h3_block:
        notes.append(("FAIL", "h3.audioVae is None (a SHELF fact, shipped none): set "
                              "\"h3\": {\"audioVae\": \"<name from GET /v1/models>\"} in "
                              "tools/deas_call.json - the door requires it (fill_plane.rs "
                              "h3 law) and the row only earns that refusal"))
    row["h3"] = h3_block
    # video-row top-level keys that ride VERBATIM (docs 3.9 + the refmods bag):
    # the script only inserts the key; `queue @file` is the escape hatch for the
    # rest of the video row's closed key set.
    for key, value in (("videoPost", args.video_post), ("output", args.output),
                       ("refmods", args.refmods)):
        if value is not None:
            row[key] = read_json_verbatim(value, f"--{key}")
    return row, notes


def build_dialmake(cfg: dict, args) -> tuple[dict, list[tuple[str, str]]]:
    """Assemble the dialmake row (docs 5.1b + jobs_dial_make.rs).

    The CLOSED 8-key grammar (DIALMAKE_KEYS): model, pairs, name, subjects, inject,
    debias, nuisance_dims, folder. model+pairs required; the rest optional. pairs
    and subjects ride VERBATIM (law 1). No family (omitted = H3), no dials, no
    prompt, no turbo - the row's closed grammar refuses them (docs 5.1b).
    """
    pairs = read_verbatim(args.pairs)
    if pairs is None:
        raise SystemExit("--pairs is required (@file: one pair per line 'A ||| B', "
                         "# starts a comment; A = NEGATIVE pole, B = POSITIVE, the "
                         "vector is B-A, docs 5.1b direction law)")
    subjects = read_verbatim(args.subjects)
    notes: list[tuple[str, str]] = []
    if subjects is None or not subjects.strip():
        # d1f2cfd: subjects joined the door law (validate_dial_make_request) - a
        # missing OR blank subjects row refuses at the queue now; the builder folds
        # the engine's own sentence into the dry-run/exit code like every wall note.
        notes.append(("FAIL", DIALMAKE_SUBJECTS_SENTENCE))
    model = args.model or cfg.get("dialmake_model")
    if not model:
        raise SystemExit("--model is required: a listed H3-stack model name in the "
                         "backend's combo form (folder-relative, BACKSLASH separators on "
                         "Windows, e.g. 'Minimax\\\\<file>.safetensors' - a "
                         "forward-slash spelling is refused by the 40-entry UNETLoader "
                         "combo, jobs_dial_make.rs). CONFIG dialmake_model ships as "
                         "None (a box fact): set \"dialmake_model\" in "
                         "tools/deas_call.json, or pass --model. An unlisted name refuses "
                         "MODEL_MISSING at the door, jobs_dial_make.rs.")
    row: dict = {"mode": "dialmake", "model": model, "pairs": pairs}
    if args.name is not None:
        row["name"] = args.name
        if len(args.name) > 80 or not all(
                c.isascii() and (c.isalnum() or c in "_- ") for c in args.name):
            notes.append(("FAIL", "name is letters, digits, '_', '-' or spaces, max 80"))
    if subjects is not None:
        row["subjects"] = subjects
    if args.inject is not None:
        row["inject"] = args.inject
        if args.inject not in DIALMAKE_INJECTS:
            notes.append(("FAIL", f"inject '{args.inject}' outside "
                                  + " | ".join(DIALMAKE_INJECTS)))
    if args.debias is not None:
        row["debias"] = args.debias
    if args.nuisance_dims is not None:
        row["nuisance_dims"] = args.nuisance_dims
        if not (1 <= args.nuisance_dims <= 12):
            notes.append(("FAIL", "nuisance_dims is a whole number 1-12"))
    if args.folder is not None:
        row["folder"] = args.folder
        if not args.folder.strip():
            notes.append(("FAIL", "folder: an empty value is refused (bodyInvalid)"))
    # the pairs law: at least one live pair, one per line, '|||' separator.
    live = [line for line in pairs.splitlines() if line.strip()
            and not line.lstrip().startswith("#")]
    if not live:
        notes.append(("FAIL", "pairs has no live pair ('#' lines are comments)"))
    elif any("|||" not in line for line in live):
        notes.append(("FAIL", "every live pair line needs the 'A ||| B' separator"))
    else:
        notes.append(("ok", f"pairs: {len(live)} live pair line(s); direction law "
                            "A=NEGATIVE pole, B=POSITIVE pole, vector B-A (docs 5.1b)"))
    # the dialmake model is a folder-relative name the door's disk wall resolves
    # under BOTH diffusion_models/ AND unet/ (jobs_dial_make.rs:607 scans exactly
    # those two categories - T7: the mirror used to check diffusion_models alone
    # and so false-FAILed a legal unet/ name).
    if "/" in model:
        # G10b (P4): the backend's combos list folder-relative paths with the
        # ON-DISK separator; a forward-slash spelling is not that form and the
        # 40-entry UNETLoader combo refuses it (measured 2026-12-13).
        notes.append(("FAIL", "the model must be the backend's combo name: on-disk "
                              "separators - BACKSLASHES on Windows ('Minimax\\\\<file>."
                              "safetensors'); a forward-slash spelling is refused by the "
                              "40-entry UNETLoader combo (jobs_dial_make.rs, measured "
                              "2026-12-13)"))
    root = cfg.get("models_root")
    if not root:
        notes.append(("note", "CONFIG models_root is None (a box fact: set \"models_root\" "
                              "in tools/deas_call.json) - dialmake model existence "
                              "unverified"))
    else:
        root = Path(root)
        if root.is_dir():
            found = None
            for category in ("diffusion_models", "unet"):
                candidate = root / category / model.replace("/", os.sep)
                if candidate.is_file():
                    found = candidate
                    break
            if found is not None:
                notes.append(("ok", f"dialmake model file exists under {found} "
                                    "(the door scans diffusion_models AND unet)"))
            else:
                notes.append(("FAIL", f"dialmake model '{model}' NOT under "
                                      f"{root}/diffusion_models/ or {root}/unet/ - "
                                      "MODEL_MISSING at the door"))
        else:
            notes.append(("note", f"models root {root} unreadable - dialmake model "
                                  "existence unverified offline"))
    notes.append(("note", "dialmake NEVER drains by itself: the row queues and the "
                          "maker graph rides the NEXT generate cycle under the VRAM "
                          "cycle (owner ruling 2026-12-10 21:55, docs 5.1b)"))
    return row, notes


def build_queue_rows(cfg: dict, path: str) -> list[dict]:
    """Read a rows file: one row object, or an array of row objects. Verbatim
    (law 1): the script parses and re-serializes JSON, never touching content."""
    text = read_verbatim(path)
    if text is None:
        raise SystemExit("queue wants @rows.json or a plain path")
    try:
        parsed = json.loads(text)
    except json.JSONDecodeError as exc:
        raise SystemExit(f"{path}: not valid JSON: {exc}")
    if isinstance(parsed, dict):
        return [parsed]
    if isinstance(parsed, list) and all(isinstance(item, dict) for item in parsed):
        return parsed
    raise SystemExit("rows file must be one row object or an array of row objects")


def resolve_row_model(cfg: dict, row: dict) -> tuple[dict, str | None, str | None]:
    """The alias law at the queue door: a row's `model` seat is a 12-lowercase-hex
    handle (passthrough) or a CONFIG alias (resolved here); anything else is the
    same hard refusal resolve_model carries. dialmake rows are EXEMPT - the docs
    put a folder-relative combo NAME there (jobs_dial_make.rs), not a handle.
    Returns (row, alias-resolved family or None, original seat or None); the row
    is copied only when the seat changed, so untouched rows stay verbatim."""
    seat = row.get("model")
    if row.get("mode") == "dialmake" or not isinstance(seat, str):
        return row, None, None
    resolved, family = resolve_model(cfg, seat)
    return (row if resolved == seat else {**row, "model": resolved}), family, seat


# ═══════════════════════════════════════════════════════════════════════════════
# subcommand handlers
# ═══════════════════════════════════════════════════════════════════════════════
def run_generate(cfg: dict) -> tuple[int, bytes | None]:
    """The ONE blocking drain call `--go` rides (brief law 17): POST /v1/generate
    {"wait":"cycle"} with generate_timeout from config. If the connection drops
    mid-cycle the cycle KEEPS RUNNING (docs 2): poll nothing, read GET /v1/cycle.
    The raw answer rides alongside the exit code (None on a transport failure) so
    callers can read cycle facts out of it - the story auto-join report names the
    joined film from it; the verbatim print stays here."""
    try:
        status, body = request(cfg, "POST", "/v1/generate", body={"wait": "cycle"},
                               timeout=cfg.get("generate_timeout_s", 7500))
    except Transport as exc:
        return fail(f"transport (generate): {exc} - if the connection dropped mid-cycle "
                    "the cycle KEEPS RUNNING (docs 2): poll nothing, read GET /v1/cycle"), None
    return emit(status, body), body


def story_join_summary(answer: bytes | None) -> None:
    """The PR9 auto-join report: name the joined film(s) the cycle answer
    carries. The join row is found by its OUTPUTS - the assembler's H3_Joined
    naming is the output's own, never a filename this script invents. Only rows
    whose status is `done` are attributed (a failed row carries no outputs, but
    the status filter is the law, not an assumption); when MORE THAN ONE candidate
    rode the cycle (e.g. a manual H3_Joined_<sha> join drained beside the story)
    the films are reported as unattributed candidates instead of being named the
    story's. A story whose segments did not ALL complete (or that had a single
    segment) carries no join row, and the silence is reported as such."""
    if answer is None:
        return
    try:
        parsed = json.loads(answer.decode("utf-8", errors="replace"))
    except json.JSONDecodeError:
        return
    rows = parsed.get("rows") if isinstance(parsed, dict) else None
    films = []
    for row in rows if isinstance(rows, list) else []:
        if not isinstance(row, dict) or row.get("status") != "done":
            continue
        outputs = row.get("outputs")
        for out in outputs if isinstance(outputs, list) else []:
            name = out.get("filename") if isinstance(out, dict) else None
            if isinstance(name, str) and "H3_Joined" in name:
                films.append(name)
    print()
    if len(films) == 1:
        print("auto-join: the story's segments were assembled into: " + films[0])
    elif films:
        print("auto-join: candidate joined films (cannot tell which story they "
              "belong to - a manual join may have ridden the same cycle): "
              + ", ".join(films))
    else:
        print("auto-join: no joined film in this cycle's answer - an incomplete "
              "story (a segment that failed or never rendered) or a "
              "single-segment story carries no join row; re-drain, or join "
              "manually with 'video join' once the clips are there")


def run_job(cfg: dict, row: dict, notes: list[tuple[str, str]], dry_run: bool,
            kind: str, family: str | None = None, go: bool = False) -> int:
    """Shared job path: dry-run prints the row + checklist; otherwise QUEUE ONLY
    (law 5: never auto-generate) and print the receipt + the exact next command.
    `--go` is the one exception the agent asked for BY FLAG: after the queue
    answer, ONE blocking POST /v1/generate {"wait":"cycle"}."""
    if dry_run:
        print("--- DRY-RUN: exact row JSON (would POST /v1/queue) ---")
        print(json.dumps(row, indent=2, ensure_ascii=False))
        print()
        for level, text in notes:
            print(f"  [{level}] {text}")
        ok = wall_check(cfg, row, kind, family)
        # T13: a builder-level [FAIL] note (H3 denoise, dialmake pairs, name law,
        # ...) folds into the dry-run exit code - the old code exited 0 on a row
        # it had just printed as FAIL.
        note_fail = any(level == "FAIL" for level, _ in notes)
        print()
        print("dry-run only: nothing was queued. The real run queues the row and "
              "prints the receipt + the next command.")
        return 0 if (ok and not note_fail) else 1
    for level, text in notes:
        if level == "FAIL":
            print(f"  [{level}] {text}", file=sys.stderr)
    # MAJOR (PRF2-C): the queue POST behind still/film/dialmake/--go carries the
    # same transport guard every other door carries - a dead plane exits 2 with
    # the tool's own message, never a traceback/exit 1.
    try:
        status, body = request(cfg, "POST", "/v1/queue", body=row)
    except Transport as exc:
        return fail(f"transport: {exc}")
    code = emit(status, body)
    if code == 0:
        print()
        print(next_move())
        if go:
            print()
            print('--- GO: the ONE blocking POST /v1/generate {"wait":"cycle"} ---')
            code, _ = run_generate(cfg)
    return code


def cmd_still(cfg: dict, args) -> int:
    row, notes = build_still(cfg, args)
    # the resolved family drives the grid/mode wall-checks (the row carries none)
    return run_job(cfg, row, notes, args.dry_run, "still",
                   resolve_model(cfg, args.model)[1], go=getattr(args, "go", False))


def cmd_film(cfg: dict, args) -> int:
    row, notes = build_film(cfg, args)
    return run_job(cfg, row, notes, args.dry_run, "film", go=getattr(args, "go", False))


def cmd_dialmake(cfg: dict, args) -> int:
    row, notes = build_dialmake(cfg, args)
    return run_job(cfg, row, notes, args.dry_run, "dialmake", go=getattr(args, "go", False))


def cmd_queue(cfg: dict, args) -> int:
    action = args.action
    if action in ("list", "delete", "clear"):
        if action == "list":
            try:
                status, body = request(cfg, "GET", "/v1/queue")
            except Transport as exc:
                return fail(f"transport: {exc}")
            return emit(status, body)
        if action == "delete":
            if not args.rest:
                raise SystemExit("queue delete wants the row id (GET /v1/queue prints them)")
            row_id = urllib.parse.quote(args.rest[0], safe="")
            if args.dry_run:
                # M2: destructive doors honour --dry-run - the plan prints, ZERO
                # requests go out (the audit covers every mutating door in this tool).
                print("--- DRY-RUN: the request plan (nothing sent) ---")
                print(json.dumps({"method": "DELETE", "path": f"/v1/queue/{row_id}",
                                  "effect": "flips the named still-queued row to "
                                            "cancelled (routes.rs queue_delete M4 law)"},
                                 indent=2))
                return 0
            try:
                status, body = request(cfg, "DELETE", f"/v1/queue/{row_id}")
            except Transport as exc:
                return fail(f"transport: {exc}")
            return emit(status, body)
        # clear: the gated rewrite. The confirm is the CALLER's flag - the RAW DOOR
        # HAS NO GATE (routes.rs queue_clear: zero-key body, any phase, measured
        # bare {"cleared":0,"ok":true}). T-D (P4): --yes and --confirm are the same
        # gate; both spellings are accepted, one refusal sentence.
        if not (args.confirm or args.yes):
            raise SystemExit("queue clear REFUSED: it flips EVERY still-queued row to "
                             "cancelled - re-run with --yes or --confirm when you mean it")
        if args.dry_run:
            # M2: same law as delete - print the plan (and, zero-cost, the rows that
            # WOULD flip via a GET), send nothing.
            affected: list[str] | str = "(GET /v1/queue unreachable - affected rows "\
                                         "unlisted; the clear still flips every queued row)"
            try:
                status, body = request(cfg, "GET", "/v1/queue")
                if 200 <= status < 300:
                    affected = [r["id"] for r in json.loads(body).get("rows", [])
                                if isinstance(r, dict) and r.get("status") == "queued"]
            except Transport:
                pass
            print("--- DRY-RUN: the request plan (nothing sent) ---")
            print(json.dumps({"method": "POST", "path": "/v1/queue/clear", "body": {},
                              "effect": "flips EVERY still-queued row to cancelled"},
                             indent=2))
            print(f"rows that would flip ({len(affected) if isinstance(affected, list) else '?'}):")
            if isinstance(affected, list):
                for rid in affected:
                    print(f"  {rid}")
            else:
                print(f"  {affected}")
            return 0
        try:
            status, body = request(cfg, "POST", "/v1/queue/clear", body={})
        except Transport as exc:
            return fail(f"transport: {exc}")
        return emit(status, body)
    # `queue @file` stays: the verbatim rows escape hatch (the sanctioned door for
    # row shapes the flags do not cover).
    rows = [resolve_row_model(cfg, row) for row in build_queue_rows(cfg, action)]
    if args.dry_run:
        code = 0
        for index, (row, family, seat) in enumerate(rows):
            print(f"--- DRY-RUN row {index + 1}/{len(rows)}: exact row JSON ---")
            print(json.dumps(row, indent=2, ensure_ascii=False))
            if seat is not None:
                print(f"  [note] model seat: '{seat}' -> {row['model']} "
                      f"({'12-hex passthrough' if seat == row['model'] else 'alias from CONFIG'}, "
                      f"family {family or 'unknown'})")
            print()
            if not wall_check(cfg, row, "queue", family):
                code = 1
        print()
        print("dry-run only: nothing was queued.")
        return code
    code = 0
    for row, _family, _seat in rows:
        # MAJOR (PRF2-C) class: the @rows loop had the same raw-Transport hole -
        # a dead plane is exit 2 here too, never a traceback.
        try:
            status, body = request(cfg, "POST", "/v1/queue", body=row)
        except Transport as exc:
            return fail(f"transport: {exc}")
        emit(status, body)
        if not (200 <= status < 300):
            code = 1
    if code == 0:
        print()
        print(next_move())
    return code


def cmd_gen(cfg: dict, args) -> int:
    """The ONE blocking call: POST /v1/generate {"wait":"cycle"} (docs 2).

    It answers when the whole spool drained and the card hand-back finished. If the
    connection drops mid-cycle the cycle KEEPS RUNNING (docs 2): poll nothing, call
    GET /v1/cycle later. The wait vocabulary is closed: wait:"none" is WAIT_RETIRED
    and is never sent by this tool. --key is the idempotency passthrough (routes.rs
    generate body grammar {wait?, key?}: the ledger re-attaches a known key).
    """
    body: dict = {"wait": "cycle"}
    if args.key is not None:
        body["key"] = args.key
    # MAJOR (PRF2-C): a dead plane or a mid-hold drop is the tool's exit-2
    # vocabulary, never a raw traceback colliding with the HTTP-error exit 1 -
    # the same guard run_generate carries, with its mid-cycle words.
    try:
        status, body_out = request(cfg, "POST", "/v1/generate", body=body,
                                   timeout=cfg.get("generate_timeout_s", 7500))
    except Transport as exc:
        return fail(f"transport (generate): {exc} - if the connection dropped mid-cycle "
                    "the cycle KEEPS RUNNING (docs 2): poll nothing, read GET /v1/cycle")
    return emit(status, body_out)




def cmd_status(cfg: dict, args) -> int:
    """One shot: health + cycle posture + queue spool.

    T-E (P4): the queue dump DEFAULTS to the LIVE rows -
    GET /v1/queue is the durable journal and the terminal history buries the live
    facts (~50 KB measured on a 3261-row journal). --all prints the full journal
    VERBATIM. health and cycle are always verbatim.

    M1: the LIVE set is the spool's own vocabulary (spool.rs RowStatus, words
    queued|draining|done|failed|cancelled|wedged): LIVE = everything NOT terminal
    (done/failed/cancelled) - `draining` (the drain owns it) and `wedged` (the
    watchdog latched onto it) are live facts the old queued/running filter SILENTLY
    DROPPED ("running" is not a word the spool ever emits). The filter is the
    complement of the terminal trio, so a future status word can never hide again.
    """
    code = 0
    for label, path in (("health", "/v1/health"), ("cycle", "/v1/cycle")):
        try:
            status, body = request(cfg, "GET", path)
        except Transport as exc:
            return fail(f"transport ({label}): {exc} (is the plane up on {cfg['base_url']}?)")
        print(f"--- {label} (HTTP {status}) ---")
        emit(status, body)
        if not (200 <= status < 300):
            code = 1
    try:
        status, body = request(cfg, "GET", "/v1/queue")
    except Transport as exc:
        return fail(f"transport (queue): {exc}")
    if args.all:
        print(f"--- queue (HTTP {status}) - FULL JOURNAL, verbatim ---")
        emit(status, body)
        if not (200 <= status < 300):
            code = 1
        return code
    try:
        parsed = json.loads(body)
    except (json.JSONDecodeError, ValueError):
        parsed = None
    if 200 <= status < 300 and isinstance(parsed, dict):
        # M1: LIVE = not in the terminal trio (spool.rs RowStatus words: the spool
        # emits queued|draining|done|failed|cancelled|wedged - "running" never existed).
        # The complement form keeps draining/wedged (and any future word) visible.
        rows = [row for row in parsed.get("rows", [])
                if isinstance(row, dict)
                and row.get("status") not in ("done", "failed", "cancelled")]
        view = {"ok": True, "count": len(rows), "rows": rows,
                "note": f"LIVE rows only (queued/draining/wedged - everything not "
                        f"terminal done/failed/cancelled, spool.rs RowStatus) - the "
                        f"journal holds {parsed.get('count', '?')} rows incl. terminal "
                        "history; --all prints the full journal verbatim"}
        print(f"--- queue (HTTP {status}) - LIVE rows only --all for the journal ---")
        sys.stdout.write(json.dumps(view, indent=2, ensure_ascii=False) + "\n")
        sys.stdout.flush()
    else:
        print(f"--- queue (HTTP {status}) ---")
        emit(status, body)
        code = 1
    return code


# ═══════════════════════════════════════════════════════════════════════════════
# coverage doors — verbatim GET passthroughs, the spool/job/refmod/dial/video/
# session/file doors, the raw-byte upload, promote/resolve, undo and the
# operator refusal. Verbatim law everywhere: answers print byte-for-byte.
# ═══════════════════════════════════════════════════════════════════════════════

# `info <what>`: the CLOSED word->path map. Anything outside it is refused -
# the kit never guesses a path (brief law 5).
INFO_WORDS = {
    "plane": "/v1", "health": "/v1/health", "cycle": "/v1/cycle",
    "status": "/v1/status", "routes": "/v1/routes", "errors": "/v1/errors",
    "openapi": "/v1/openapi.json", "families": "/v1/families",
    "models": "/v1/models", "models-status": "/v1/models/status",
    "resume": "/v1/resume", "scan": "/v1/scan", "history": "/v1/history",
}

# The operator-class doors (brief law 19): subcommand-less by design. The kit
# PRINTS this list and REFUSES to send them blind. Bench doors: NEVER (hazard:
# a bench sweep MOVES every file under its root; un-benching is an owner action).
OPERATOR_DOORS = [
    ("POST /v1/scan", "whole-library metadata scan; minutes on a big library"),
    ("POST /v1/fingerprint", "E10 alias of POST /v1/scan (scope all)"),
    ("POST /v1/models/refresh", "rebuilds the library index snapshot; minutes, zero VRAM"),
    ("POST /v1/watchdog/sever", "runs the watchdog sever arm; disturbs a tripped row"),
    ("POST /v1/free", "manual VRAM free; disturbs the card"),
    ("POST /v1/stop", "whole-Workbench Stop"),
    ("POST /v1/inputs/bench", "NEVER - hazard: whole-root sweep MOVES every input file"),
    ("POST /v1/outputs/bench", "NEVER - hazard: whole-root sweep MOVES every output file"),
]

# The story body's CLOSED key set + the step grammar (routes.rs STORY_BODY_KEYS /
# STORY_STEP_KEYS / STORY_OVERLAP_LADDER / STORY_ACTION_MAX_CHARS; docs 5.2).
STORY_BODY_KEYS = ["session", "sourceId", "steps", "base"]
STORY_STEP_KEYS = ["seconds", "action", "prompt", "overlapFrames", "useReferences",
                   "outputMode", "capture"]
STORY_OVERLAP_LADDER = (73, 56, 39, 22, 5)
STORY_MAX_STEPS = 16
STORY_ACTION_MAX_CHARS = 50_000

# results.rs REFMOD_FIELDS (the stock closed set) + the e16 reference arrays the
# door folds (images/videos/audio ride at the door too).
REFMOD_FIELDS = ["name", "description", "conceptType", "media", "refmods", "vae",
                 "audioVae"]
REFMOD_REF_KEYS = ["images", "videos", "audio"]
REFMOD_CONCEPTS = ["generic", "identity", "style", "motion", "audio"]
REFMOD_DESCRIPTION_CHARS = 4_000

# routes.rs uploads_route: the closed query vocabulary is kind, name, batch,
# subfolder; the kind words are uploads.rs UploadKind::VOCABULARY.
UPLOAD_KINDS = ("image", "audio", "video", "mask")


def cmd_info(cfg: dict, args) -> int:
    if args.what not in INFO_WORDS:
        sys.stderr.write(
            f"REFUSED: '{args.what}' is not an info word. The closed map is: "
            + ", ".join(sorted(INFO_WORDS))
            + " (sessions are not an info word: they take an id - use `session <id>`).\n")
        return 2
    try:
        status, body = request(cfg, "GET", INFO_WORDS[args.what])
    except Transport as exc:
        return fail(f"transport: {exc}")
    return emit(status, body)


def cmd_models(cfg: dict, args) -> int:
    # `models find <query>` -> GET /v1/models?q= (the closed query grammar is q only).
    query = urllib.parse.quote(args.query, safe="")
    try:
        status, body = request(cfg, "GET", f"/v1/models?q={query}")
    except Transport as exc:
        return fail(f"transport: {exc}")
    return emit(status, body)


def request_bytes(cfg: dict, method: str, path: str, data: bytes | None,
                  timeout=None) -> tuple[int, bytes]:
    """One HTTP call carrying RAW bytes (the uploads door's body law: one closed
    choice, no base64 envelope, no multipart restatement - routes.rs)."""
    url = cfg["base_url"].rstrip("/") + path
    req = urllib.request.Request(url, data=data, method=method.upper())
    req.add_header("x-api-key", _require_key(cfg))
    if data is not None:
        req.add_header("Content-Type", "application/octet-stream")
    try:
        with urllib.request.urlopen(req, timeout=timeout or cfg.get("timeout_s", 60)) as resp:
            return resp.status, resp.read()
    except urllib.error.HTTPError as exc:
        return exc.code, exc.read()
    except (urllib.error.URLError, OSError, TimeoutError) as exc:
        raise Transport(f"{type(exc).__name__}: {exc}") from exc


def model_name_ok(name: str) -> bool:
    """Mirror of jobs.rs model_name (uploads.rs leans on it for the subfolder and
    composed-placement laws): <= 255 bytes, every '/'-segment non-empty, not '.' or
    '..', no edge whitespace, no control characters, no backslash/colon/percent."""
    if len(name.encode("utf-8")) > 255:
        return False
    for segment in name.split("/"):
        if not segment or segment in (".", "..") or segment.strip() != segment:
            return False
        if any(ord(c) < 32 or ord(c) == 127 for c in segment):
            return False
        if any(c in segment for c in "\\:%"):
            return False
    return True


def cmd_upload(cfg: dict, args) -> int:
    """POST /v1/uploads raw bytes. The query grammar is CLOSED: kind, name, batch,
    subfolder (routes.rs parse_query). subfolder+name pair TOGETHER and only for
    image|audio|video (ruling E22); masks keep the stock uuid-mint law. Client-side
    mirrors of uploads.rs check_name/check_subfolder/check_scoped_name fire first."""
    if args.kind not in UPLOAD_KINDS:
        raise SystemExit(f"--kind is one of {'|'.join(UPLOAD_KINDS)}")
    # N5: the name/subfolder grammar now mirrors uploads.rs exactly. The engine
    # pairs subfolder WITH name (subfolder without a name refuses), but NAME-ONLY is
    # legal at the root (routes.rs uploads_write: validated by check_name, then the
    # uuid-mint law owns placement - the old "give both or neither" was a false
    # refusal of a legal request).
    if args.subfolder and not args.name:
        raise SystemExit("a subfolder placement needs an explicit name; the closed "
                         "grammar pairs subfolder with name (the uuid-mint law is the "
                         "root's, uploads.rs check_name)")
    if args.subfolder and args.kind == "mask":
        raise SystemExit("masks keep the stock uuid placement law; subfolder is legal "
                         "only for kind=image|audio|video")
    if args.name:
        # check_name (root law) / check_scoped_name (subfolder law), uploads.rs:104-152.
        if len(args.name.encode("utf-8")) > 255:
            raise SystemExit("--name exceeds 255 bytes (uploads.rs check_name)")
        if any(c in args.name for c in ("/", "\\")) or args.name in (".", ".."):
            raise SystemExit("--name is a bare filename: no path separators, no "
                             "traversal names (uploads.rs check_name)")
        if any(ord(c) < 32 or ord(c) == 127 for c in args.name):
            raise SystemExit("--name carries control characters (uploads.rs check_name)")
        # m3: NAME-ONLY carries check_name and NOTHING MORE - routes.rs scope
        # (None, Some(name)) runs uploads::check_name alone; the model_name law
        # (colon/percent/edge-whitespace bans) is check_scoped_name's, and applying
        # it here false-REFUSED legal doors ("a:b.png", " x.png ").
        if args.subfolder:
            if "[" in args.name or "]" in args.name:
                raise SystemExit("--name (with subfolder) carries no brackets - the "
                                 "stock recipe grammar reserves them "
                                 "(uploads.rs check_scoped_name)")
            if args.name.startswith("."):
                raise SystemExit("--name (with subfolder) is not dot-prefixed - a dot "
                                 "name hides the placement from the inventory walk "
                                 "(uploads.rs check_scoped_name)")
            if not model_name_ok(args.name):
                raise SystemExit("--name (with subfolder) fails the stock model_name "
                                 "law: no empty segment, no '.', no edge whitespace, no "
                                 "control chars, no backslash/colon/percent "
                                 "(uploads.rs check_scoped_name -> jobs.rs model_name)")
    if args.subfolder:
        segments = args.subfolder.split("/")
        if len(segments) > 8 or len(args.subfolder.encode("utf-8")) > 128:
            raise SystemExit("--subfolder is 1-8 segments (max 128 bytes) under "
                             "deas-inputs/ (uploads.rs check_subfolder)")
        if not model_name_ok(args.subfolder):
            raise SystemExit("--subfolder fails the stock model_name segment law: no "
                             "empty segment, no traversal name, no edge whitespace, no "
                             "control chars, no backslash/colon/percent (jobs.rs)")
        if any(s.startswith(".") for s in segments):
            raise SystemExit("no dot-prefixed subfolder segment - it would hide the "
                             "placement from the listing (uploads.rs check_subfolder)")
        if args.name:
            # check_placement (uploads.rs:205-212): the composed reference must pass
            # the model_name whole-identifier law (the 255-byte ceiling).
            composed = f"deas-inputs/{args.subfolder}/{args.name}"
            if not model_name_ok(composed):
                raise SystemExit("the composed placement deas-inputs/... exceeds the "
                                 "255-byte reference law; shorten the subfolder or the "
                                 "name (uploads.rs check_placement)")
    src = Path(args.file)
    if not src.is_file():
        raise SystemExit(f"{args.file}: not a file")
    data = src.read_bytes()
    if not data:
        raise SystemExit("the body must carry the raw media bytes (the door refuses empty)")
    params = {"kind": args.kind}
    if args.name:
        params["name"] = args.name
    if args.batch:
        params["batch"] = args.batch
    if args.subfolder:
        params["subfolder"] = args.subfolder
    query = urllib.parse.urlencode(params)
    if args.dry_run:
        print("--- DRY-RUN: the request plan (nothing sent) ---")
        print(json.dumps({"method": "POST", "path": f"/v1/uploads?{query}",
                          "body": f"<raw bytes of {src.name}: {len(data)} bytes>"},
                         indent=2))
        return 0
    try:
        status, body = request_bytes(cfg, "POST", f"/v1/uploads?{query}", data)
    except Transport as exc:
        return fail(f"transport: {exc}")
    return emit(status, body)


def cmd_jobs(cfg: dict, args) -> int:
    try:
        status, body = request(cfg, "GET", "/v1/jobs")
    except Transport as exc:
        return fail(f"transport: {exc}")
    return emit(status, body)


def cmd_job(cfg: dict, args) -> int:
    what = args.what
    if what is None:
        raise SystemExit("job wants an id (`job <id>`) or `job cancel <id>`")
    if what == "cancel":
        if not args.rest:
            raise SystemExit("job cancel wants the row id")
        job_id = urllib.parse.quote(args.rest[0], safe="")
        try:
            status, body = request(cfg, "POST", f"/v1/jobs/{job_id}/cancel")
        except Transport as exc:
            return fail(f"transport: {exc}")
        return emit(status, body)
    job_id = urllib.parse.quote(what, safe="")
    try:
        status, body = request(cfg, "GET", f"/v1/jobs/{job_id}")
    except Transport as exc:
        return fail(f"transport: {exc}")
    return emit(status, body)


def cmd_get(cfg: dict, args, path: str) -> int:
    """A plain verbatim GET door (preview/outputs/inputs/session/dial status)."""
    try:
        status, body = request(cfg, "GET", path)
    except Transport as exc:
        return fail(f"transport: {exc}")
    return emit(status, body)


def cmd_preview(cfg: dict, args) -> int:
    return cmd_get(cfg, args, f"/v1/outputs/{urllib.parse.quote(args.id, safe='')}"
                              f"/{args.index}")


def cmd_outputs(cfg: dict, args) -> int:
    return cmd_get(cfg, args, "/v1/outputs")


def cmd_inputs(cfg: dict, args) -> int:
    return cmd_get(cfg, args, "/v1/inputs")


def cmd_promote(cfg: dict, args) -> int:
    """POST /v1/inputs/promote — the closed grammar {name, subfolder?} (routes.rs:
    unknown fields refuse BY NAME). The server copies one output into the input
    plane; the answer carries the placement name jobs reference."""
    body: dict = {"name": args.name}
    if args.subfolder is not None:
        body["subfolder"] = args.subfolder
    try:
        status, resp = request(cfg, "POST", "/v1/inputs/promote", body=body)
    except Transport as exc:
        return fail(f"transport: {exc}")
    return emit(status, resp)


def cmd_resolve(cfg: dict, args) -> int:
    """GET /v1/resolve/{q} — the three reference forms (12-hex handle, model name,
    absolute path); percent-encode the path form's separators (routes.rs)."""
    query = urllib.parse.quote(args.query, safe="")
    return cmd_get(cfg, args, f"/v1/resolve/{query}")


def cmd_session(cfg: dict, args) -> int:
    """GET /v1/sessions/{id} — one H3 continuity session. The client-side mirror of
    results.rs session_wall fires first (alphanumeric, '-', '_', <= 80 bytes,
    never '_imports')."""
    session = args.id
    if not session_ok(session):
        raise SystemExit("session id: a continuity id (alphanumeric, '-', '_', at most "
                         "80 bytes, never '_imports' - results.rs session_wall)")
    return cmd_get(cfg, args, f"/v1/sessions/{urllib.parse.quote(session, safe='')}")


def cmd_files(cfg: dict, args) -> int:
    """files in <placement> | files out <path> --out PATH — raw bytes via the two
    byte doors. The input name is the placement grammar percent-encoded; the output
    path is output-root-relative (slashes literal or percent-encoded, each raw
    segment decodes once - routes.rs)."""
    if args.what == "in":
        path = "/v1/files/inputs/" + urllib.parse.quote(args.target, safe="")
    else:
        path = "/v1/files/outputs/" + urllib.parse.quote(args.target, safe="/")
    try:
        status, body = request_bytes(cfg, "GET", path, None)
    except Transport as exc:
        return fail(f"transport: {exc}")
    if not (200 <= status < 300):
        return emit(status, body)
    out = Path(args.out)
    if str(out.parent) != ".":
        out.parent.mkdir(parents=True, exist_ok=True)
    out.write_bytes(body)
    print(f"wrote {len(body)} bytes -> {out} (HTTP {status})")
    return 0


def cmd_refmod(cfg: dict, args) -> int:
    """refmod create|status <id>|cancel <id>. SOURCE CONTRADICTS THE BRIEF ON
    `list`: stock has NO RefMod list form - the creation answer's promptId is the
    only way in (results.rs refmod_status docstring). The create body is the E16
    surface: the closed set is results.rs REFMOD_FIELDS plus the reference arrays."""
    what = args.what
    if what is None:
        raise SystemExit("refmod wants create|status <id>|cancel <id> (there is NO list "
                         "form - stock law, see `refmod list` for the refusal)")
    if what == "list":
        sys.stderr.write(
            "REFUSED: there is no RefMod list door - stock has no list form, so the "
            "creation answer's promptId is the only way in (results.rs refmod_status "
            "docstring; source wins over the brief).\n")
        return 2
    if what in ("status", "cancel"):
        if not args.rest:
            raise SystemExit(f"refmod {what} wants the promptId the creation answer carried")
        refmod_id = urllib.parse.quote(args.rest[0], safe="")
        if what == "status":
            return cmd_get(cfg, args, f"/v1/refmods/{refmod_id}")
        if args.dry_run:
            # The sibling write form rehearses like every mutating door: the plan
            # prints, ZERO requests go out (status stays read-only, no flag).
            print("--- DRY-RUN: the request plan (nothing sent) ---")
            print(json.dumps({"method": "POST",
                              "path": f"/v1/refmods/{refmod_id}/cancel",
                              "body": {},
                              "effect": "the RefMod cancel leg - the promptId names "
                                       "the export to cancel"}, indent=2))
            return 0
        try:
            status, body = request(cfg, "POST", f"/v1/refmods/{refmod_id}/cancel")
        except Transport as exc:
            return fail(f"transport: {exc}")
        return emit(status, body)
    # create: POST /v1/refmods (the Director export door; refused mid-cycle at the
    # door - CYCLE_IN_FLIGHT). --images and --json ride VERBATIM (law 1).
    if args.name is None and args.description is None and args.images is None \
            and args.json is None:
        raise SystemExit("refmod create wants --name/--description/--images/--json "
                         "(at least one of them; the door's grammar is all-optional)")
    body: dict = {}
    if args.name is not None:
        body["name"] = args.name
    if args.description is not None:
        body["description"] = args.description
    if args.images is not None:
        body["images"] = read_json_verbatim(args.images, "--images")
    if args.json is not None:
        extra = read_json_verbatim(args.json, "--json")
        if not isinstance(extra, dict):
            raise SystemExit("--json must be a JSON object of RefMod keys")
        unknown = [k for k in extra
                   if k not in REFMOD_FIELDS and k not in REFMOD_REF_KEYS]
        if unknown:
            raise SystemExit(f"unknown RefMod request field(s) {unknown}; the closed set "
                             "is " + ", ".join(REFMOD_FIELDS + REFMOD_REF_KEYS))
        body.update(extra)
    # courtesy walls (the door is the authority): collected as notes so --dry-run
    # prints them beside the body (the style every other dry-run door carries).
    walls: list[tuple[str, str]] = []
    if isinstance(body.get("description"), str) \
            and len(body["description"]) > REFMOD_DESCRIPTION_CHARS:
        walls.append(("FAIL", f"description over {REFMOD_DESCRIPTION_CHARS} chars "
                              "(jobs_refmod::text cap)"))
    concept = body.get("conceptType")
    if concept is not None and concept not in REFMOD_CONCEPTS:
        walls.append(("FAIL", f"conceptType '{concept}' outside "
                      + "|".join(REFMOD_CONCEPTS) + " (jobs_refmod::CONCEPTS)"))
    if args.dry_run:
        print("--- DRY-RUN: exact request body (would POST /v1/refmods) ---")
        print(json.dumps(body, indent=2, ensure_ascii=False))
        print()
        for level, text in walls:
            print(f"  [{level}] {text}")
        if not walls:
            print("  [ok] description length + conceptType walls hold (jobs_refmod "
                  "text cap / CONCEPTS); no other wall binds this body shape")
        print()
        print("dry-run only: nothing was posted.")
        return 1 if any(level == "FAIL" for level, _ in walls) else 0
    for level, text in walls:
        if level == "FAIL":
            print(f"  [{level}] {text}", file=sys.stderr)
    if any(level == "FAIL" for level, _ in walls):
        return 1
    try:
        status, resp = request(cfg, "POST", "/v1/refmods", body=body)
    except Transport as exc:
        return fail(f"transport: {exc}")
    return emit(status, resp)


def cmd_dial(cfg: dict, args) -> int:
    """dial status <rowId> — GET /v1/dials/{id}. Creation is NOT here: a dial
    create rides the `dialmake` queue row (owner ruling 2026-12-10 21:55)."""
    what = args.what
    if what != "status" or not args.rest:
        raise SystemExit("dial wants `dial status <rowId>` (the creation answer's rowId; "
                         "creation rides the `dialmake` row, owner ruling 2026-12-10)")
    return cmd_get(cfg, args, f"/v1/dials/{urllib.parse.quote(args.rest[0], safe='')}")


def session_ok(session: str) -> bool:
    """The continuity-id law (results.rs session_wall mirror): alphanumeric, '-', '_',
    <= 80 bytes, never '_imports'."""
    return bool(session) and session != "_imports" and len(session.encode("utf-8")) <= 80 \
        and all(c.isascii() and (c.isalnum() or c in "-_") for c in session)


def story_problems(body: dict) -> list[str]:
    """Client-side mirror of the story door's closed grammar (routes.rs
    video_story: BY NAME at body AND step level). Prompts ride VERBATIM - the
    script validates shape and refuses, it never authors or edits text."""
    problems: list[str] = []
    unknown = [k for k in body if k not in STORY_BODY_KEYS]
    if unknown:
        problems.append(f"unknown story field(s) {unknown}; the closed grammar is "
                        + ", ".join(STORY_BODY_KEYS))
    if not session_ok(body.get("session") or ""):
        problems.append("'session' must be a continuity id (alphanumeric, '-', '_', "
                        "<= 80 bytes, never '_imports')")
    source = body.get("sourceId")
    if not (isinstance(source, str) and len(source) == 64
            and all(c in "0123456789abcdef" for c in source)):
        problems.append("'sourceId' must be the exact 64-lowercase-hex from POST "
                        "/v1/videos/prepare")
    steps = body.get("steps")
    if not isinstance(steps, list) or not (1 <= len(steps) <= STORY_MAX_STEPS):
        problems.append(f"'steps' must hold 1..={STORY_MAX_STEPS} step objects")
        steps = []
    for index, step in enumerate(steps if isinstance(steps, list) else []):
        if not isinstance(step, dict):
            problems.append(f"step {index} must be a JSON object")
            continue
        unknown = [k for k in step if k not in STORY_STEP_KEYS]
        if unknown:
            problems.append(f"step {index}: unknown field(s) {unknown}; the closed step "
                            f"grammar is " + ", ".join(STORY_STEP_KEYS))
        seconds = step.get("seconds")
        if not isinstance(seconds, int) or isinstance(seconds, bool) \
                or not (1 <= seconds <= 15):
            problems.append(f"step {index}: 'seconds' must be an integer 1..=15")
        action = step.get("action")
        if not isinstance(action, str) or not action \
                or len(action) > STORY_ACTION_MAX_CHARS:
            problems.append(f"step {index}: 'action' must be a non-empty string of at "
                            f"most {STORY_ACTION_MAX_CHARS} characters")
        prompt = step.get("prompt")
        if prompt is not None and (not isinstance(prompt, str) or not prompt):
            problems.append(f"step {index}: 'prompt', when present, must be a non-empty "
                            "string (it REPLACES base.positivePrompt for that step)")
        overlap = step.get("overlapFrames")
        if overlap is not None and (not isinstance(overlap, int)
                                    or isinstance(overlap, bool)
                                    or overlap not in STORY_OVERLAP_LADDER):
            problems.append(f"step {index}: 'overlapFrames' must be one of "
                            + "|".join(map(str, STORY_OVERLAP_LADDER)))
        for key in ("useReferences", "capture"):
            value = step.get(key)
            if value is not None and not isinstance(value, bool):
                problems.append(f"step {index}: '{key}' must be a boolean")
        mode = step.get("outputMode")
        if mode is not None and mode not in ("full", "segment"):
            problems.append(f"step {index}: 'outputMode' must be full|segment")
    base = body.get("base")
    if not isinstance(base, dict) or not base:
        problems.append("'base' must be the ordinary ref2va row object")
    else:
        if base.get("mode") != "ref2va":
            problems.append(f"'base.mode' must be 'ref2va' (got '{base.get('mode')}'; "
                            "the h3.continuity.durationSeconds interlock is REF2VA "
                            "stock-side, docs 5.2)")
        h3 = base.get("h3")
        if isinstance(h3, dict) and "continuity" in h3:
            problems.append("'base.h3.continuity' is refused BY NAME: the door builds "
                            "each step's continuity (strip it from the base row)")
    return problems


def cmd_video(cfg: dict, args) -> int:
    if args.what == "prepare":
        # POST /v1/videos/prepare: the CLOSED single-key body {"file": placement}.
        if args.dry_run:
            print("--- DRY-RUN: exact request body (would POST /v1/videos/prepare) ---")
            print(json.dumps({"file": args.file}, indent=2))
            return 0
        try:
            status, body = request(cfg, "POST", "/v1/videos/prepare",
                                   body={"file": args.file})
        except Transport as exc:
            return fail(f"transport: {exc}")
        return emit(status, body)
    if args.what == "story":
        if args.video and args.source_id:
            raise SystemExit("--video and --source-id are mutually exclusive: one "
                             "story opens from ONE prepared source")
        if not args.video and not args.source_id:
            raise SystemExit("video story needs --source-id (the 64-lowercase-hex "
                             "from POST /v1/videos/prepare) or --video <file> (the "
                             "tool uploads and prepares it for you)")
        steps = read_json_verbatim(args.steps, "--steps")
        if not isinstance(steps, list):
            raise SystemExit("--steps must be a JSON array of step objects (the steps "
                             "file; prompts ride verbatim, never authored)")
        base = read_json_verbatim(args.base, "--base")
        if not isinstance(base, dict):
            raise SystemExit("--base must be a JSON object: the ordinary ref2va row "
                             "template (without h3.continuity - the door builds it)")
        # The base row's model seat rides the SAME alias law the queue door carries
        # (resolve_row_model): an alias resolves to its 12-hex handle before the
        # story POST - and before the --video upload/prepare leg; an unresolvable
        # seat refuses there with the alias sentence. The rest of the base row
        # rides untouched (resolve_row_model copies the row only when it changes).
        base, _base_family, _base_seat = resolve_row_model(cfg, base)
        if args.video:
            # --video: upload the local file at the INPUT ROOT placement (kind=
            # video, no name/subfolder - the uuid-mint law owns placement, and
            # videos/prepare lists top-level input files only), then prepare: the
            # answered sourceId opens the story. The --source-id path stays below.
            src = Path(args.video)
            if not src.is_file():
                raise SystemExit(f"{args.video}: not a file")
            data = src.read_bytes()
            if not data:
                raise SystemExit("the upload refuses an empty file")
            if args.dry_run:
                print("--- DRY-RUN: the video story plan (nothing sent) ---")
                print(json.dumps({
                    "1_upload": {"method": "POST", "path": "/v1/uploads?kind=video",
                                 "body": f"<raw bytes of {src.name}: {len(data)} "
                                         "bytes> (root placement, uuid-mint law)"},
                    "2_prepare": {"method": "POST", "path": "/v1/videos/prepare",
                                  "body": {"file": "<the placement the upload "
                                                  "answers>"}},
                    "3_story": {"method": "POST", "path": "/v1/videos/story",
                                "body": {"session": args.session,
                                         "sourceId": "<the sourceId prepare "
                                                     "answers>",
                                         "steps": f"{len(steps)} step object(s)",
                                         "base": base}},
                }, indent=2, ensure_ascii=False))
                print()
                print(f"story grammar checked at submit: {len(steps)} step(s); "
                      "dry-run only: nothing was uploaded or queued.")
                return 0
            try:
                status, up = request_bytes(cfg, "POST", "/v1/uploads?kind=video", data)
            except Transport as exc:
                return fail(f"transport (upload): {exc}")
            if not 200 <= status < 300:
                return emit(status, up)
            try:
                placement = json.loads(
                    up.decode("utf-8", errors="replace"))["placement"]
            except (json.JSONDecodeError, KeyError, TypeError) as exc:
                raise SystemExit(f"the upload answer carries no placement: {exc}")
            try:
                status, pre = request(cfg, "POST", "/v1/videos/prepare",
                                      body={"file": placement})
            except Transport as exc:
                return fail(f"transport (prepare): {exc}")
            if not 200 <= status < 300:
                return emit(status, pre)
            try:
                answered = json.loads(pre.decode("utf-8", errors="replace"))
            except json.JSONDecodeError as exc:
                raise SystemExit(f"the prepare answer is not JSON: {exc}")
            # The prepare door answers its facts under `prepared` (routes.rs):
            # {ok, prepared:{sourceId, filename, seconds, fps, width, height,
            # hasAudio, sha256}, nextMove}. Read the nested sourceId; fall back
            # to a top-level one only if a future door flattens it.
            block = answered.get("prepared") if isinstance(answered.get("prepared"),
                                                         dict) else answered
            source_id = block.get("sourceId")
            if not isinstance(source_id, str) or not source_id:
                raise SystemExit("the prepare answer carries no sourceId; the door "
                                 f"answered keys {sorted(answered)!r} - read "
                                 "GET /v1/videos/prepare's contract in the guide")
            print(f"prepared: {src.name} -> {placement} -> sourceId {source_id}")
        else:
            source_id = args.source_id
        body = {"session": args.session, "sourceId": source_id,
                "steps": steps, "base": base}
        problems = story_problems(body)
        for problem in problems:
            print(f"  [FAIL] {problem}", file=sys.stderr)
        if problems:
            return 1
        if args.dry_run:
            print("--- DRY-RUN: exact request body (would POST /v1/videos/story) ---")
            print(json.dumps(body, indent=2, ensure_ascii=False))
            print()
            print(f"story grammar checked: {len(steps)} step(s), closed step keys "
                  + ", ".join(STORY_STEP_KEYS))
            print("dry-run only: nothing was queued.")
            return 0
        try:
            status, resp = request(cfg, "POST", "/v1/videos/story", body=body)
        except Transport as exc:
            return fail(f"transport: {exc}")
        code = emit(status, resp)
        if code == 0:
            print()
            print(next_move())
            if args.go:
                if args.no_join:
                    print()
                    print("note: --no-join is recorded, but it cannot do what it "
                          "says - the engine auto-joins a COMPLETE story at the end "
                          "of its own drain; only an incomplete story (a segment "
                          "that failed or never rendered) carries no join row")
                print()
                print('--- GO: the ONE blocking POST /v1/generate {"wait":"cycle"} ---')
                code, answer = run_generate(cfg)
                if code == 0:
                    story_join_summary(answer)
        return code
    if args.what == "join":
        # the join body the brief names: {kind:"files", files:[{filename}]}.
        if not args.file:
            raise SystemExit("join needs at least one --file <INPUT-side placement name>")
        body = {"kind": "files", "files": [{"filename": f} for f in args.file]}
        if args.dry_run:
            print("--- DRY-RUN: exact request body (would POST /v1/videos/join) ---")
            print(json.dumps(body, indent=2, ensure_ascii=False))
            return 0
        try:
            status, resp = request(cfg, "POST", "/v1/videos/join", body=body)
        except Transport as exc:
            return fail(f"transport: {exc}")
        code = emit(status, resp)
        if code == 0:
            print()
            print(next_move())
            if args.go:
                print()
                print('--- GO: the ONE blocking POST /v1/generate {"wait":"cycle"} ---')
                code, _ = run_generate(cfg)
        return code
    raise SystemExit("video wants prepare|story|join")


def cmd_undo(cfg: dict, args) -> int:
    """undo <rowId>: ONLY while the row is still QUEUED (GET /v1/queue check, then
    DELETE). A draining or terminal row is the drain's (routes.rs queue_delete M4
    law) - refusing is the point of this door."""
    try:
        status, body = request(cfg, "GET", "/v1/queue")
    except Transport as exc:
        return fail(f"transport: {exc}")
    if not (200 <= status < 300):
        emit(status, body)
        return 1
    try:
        rows = json.loads(body).get("rows", [])
    except (json.JSONDecodeError, AttributeError):
        rows = []
    row = next((r for r in rows
                if isinstance(r, dict) and r.get("id") == args.row), None)
    if row is None:
        sys.stderr.write(f"REFUSED: no queue row with id '{args.row}' (GET /v1/queue).\n")
        return 2
    if row.get("status") != "queued":
        sys.stderr.write(
            f"REFUSED: row '{args.row}' is '{row.get('status')}', not 'queued' - only "
            "a still-queued row can be undone (routes.rs queue_delete M4 law).\n")
        return 2
    try:
        status, body = request(cfg, "DELETE",
                               f"/v1/queue/{urllib.parse.quote(args.row, safe='')}")
    except Transport as exc:
        return fail(f"transport: {exc}")
    return emit(status, body)


def cmd_operator(cfg: dict, args) -> int:
    """The operator-class doors (brief law 19): subcommand-less by design. This
    door PRINTS the list and REFUSES - the kit never sends these blind."""
    print("operator-class doors - the kit will NOT send these blind. Read the door's "
          "purpose in GET /v1/routes first:")
    for door, note in OPERATOR_DOORS:
        print(f"  {door}  -  {note}")
    print()
    print("bench doors: NEVER - a bench sweep MOVES every file under its root "
          "(hazard: un-benching is an owner action, there is no door back).")
    print()
    print("REFUSED: no operator door was sent.")
    return 2# ═══════════════════════════════════════════════════════════════════════════════
# defaults sheet — show / stage / restore (docs 5.4, 5.4b)
#
# The sheet is the knob block that rides every dial-free row (source "combo").
# Writes are refused mid-cycle at the door (409 CYCLE_IN_FLIGHT, docs 2 — the
# guard fires on defaults WRITES, never on the queue), so `restore` checks the
# posture on GET /v1/health's own `cycle` word BEFORE sending and refuses loudly.
# ═══════════════════════════════════════════════════════════════════════════════
# The closed sheet vocabulary (docs 5.4 + 5.4b): the eleven dials plus the five
# knobs. A key outside it is refused at the write (bodyInvalid names the key).
SHEET_DIALS = ("width", "height", "steps", "cfg", "sampler", "scheduler",
               "negativePrompt", "denoise", "imageFormat", "seedMode", "options")
SHEET_KNOBS = ("imageCompression", "videoCompression", "refine", "upscaleModel",
               "latentUpscale")


def sheet_problems(dials: dict) -> list[str]:
    """Courtesy mirror of the write walls (docs 5.4b: range-checked AT THE WRITE).

    Closed key set, the encode dials' own ranges and direction (0 lossless, max
    loss), and the three-state merge shape (a value SETS, null CLEARS, absent
    KEEPS). The door is the authority; this only catches the shape before a
    request is spent.
    """
    problems = []
    for key in dials:
        if key not in SHEET_DIALS + SHEET_KNOBS:
            problems.append(f"'{key}' is not a dial or a sheet knob (closed set, docs 5.4b)")
    for key in ("imageCompression", "videoCompression"):
        value = dials.get(key)
        if value is not None:
            cap = 100 if key == "imageCompression" else 51
            if not isinstance(value, int) or isinstance(value, bool) or not (0 <= value <= cap):
                problems.append(f"dials.{key} must be an integer 0..={cap} "
                                "(0 lossless, max loss, docs 5.4b)")
    if dials.get("imageFormat") is not None and dials["imageFormat"] not in ("png", "webp"):
        problems.append("dials.imageFormat is png|webp, never jpg (docs 2)")
    if dials.get("seedMode") is not None and dials["seedMode"] not in ("fixed", "random"):
        problems.append("dials.seedMode is fixed|random (docs 2)")
    return problems


def _snapshot_path(cfg: dict) -> Path:
    """N4: the snapshot's default home. A bare CONFIG name resolves BESIDE the
    override config file that actually loaded (this box: tools/, the same
    git-excluded home as deas_call.json - excluded in .git/info/exclude); an
    absolute name is used as-is, so an operator can move it out of the tree."""
    name = cfg.get("defaults_snapshot") or "deas_call.snapshot.json"
    path = Path(name)
    if path.is_absolute():
        return path
    override = cfg.get("_override")
    return (Path(override).parent if override else HERE) / path


def cmd_defaults(cfg: dict, args) -> int:
    """show (GET only) / stage (local snapshot, never sends) / restore (gated POST)."""
    if args.what == "show":
        # docs 5.4: GET /v1/defaults is the whole sheet; family+mode query is the
        # preview resolution (per-field values + source words).
        if args.key:
            family, _, mode = args.key.partition(":")
            query = urllib.parse.urlencode({"family": family, "mode": mode})
            path = f"/v1/defaults?{query}"
        else:
            path = "/v1/defaults"
        try:
            status, body = request(cfg, "GET", path)
        except Transport as exc:
            return fail(f"transport: {exc}")
        return emit(status, body)

    snapshot = Path(args.body) if args.body else _snapshot_path(cfg)
    if args.what == "stage":
        # Stage builds the WRITE body locally and saves the snapshot; it NEVER
        # sends (law: nothing spends a request without the agent meaning it).
        if not args.key:
            raise SystemExit("stage wants --key fam:mode (the combo whose sheet is written)")
        if not args.dials:
            raise SystemExit("stage wants --dials @file.json (the dials/knobs block: "
                             "a value SETS, null CLEARS, absent KEEPS — docs 5.4)")
        block = read_verbatim(args.dials)
        try:
            dials = json.loads(block)
        except json.JSONDecodeError as exc:
            raise SystemExit(f"--dials is not valid JSON: {exc}")
        if not isinstance(dials, dict):
            raise SystemExit("the dials block must be a JSON object")
        problems = sheet_problems(dials)
        for problem in problems:
            print(f"  [FAIL] {problem}", file=sys.stderr)
        if problems:
            return 1
        body = {"confirm": True, "key": args.key, "dials": dials}
        snapshot.write_text(json.dumps(body, indent=2, ensure_ascii=False), encoding="utf-8")
        print(f"staged (NOT sent): {snapshot}")
        print(json.dumps(body, indent=2, ensure_ascii=False))
        print("restore sends it: python tools/deas_call.py defaults restore "
              "(refuses while a cycle is live — CYCLE_IN_FLIGHT guards defaults writes)")
        return 0

    # restore: the gated write. POST /v1/defaults refuses mid-cycle (docs 2), so
    # the posture is read on GET /v1/health's own `cycle` word first and the
    # refusal is loud — a write that trips the wall is a wasted request.
    try:
        status, body = request(cfg, "GET", "/v1/health")
    except Transport as exc:
        return fail(f"transport: {exc}")
    if not (200 <= status < 300):
        print(f"health answered HTTP {status}:", file=sys.stderr)
        emit(status, body)
        return 1
    try:
        cycle = json.loads(body).get("cycle")
    except json.JSONDecodeError:
        cycle = None
    if cycle != "idle":
        sys.stderr.write(
            f"REFUSED: the cycle is '{cycle}' (GET /v1/health), not idle. Defaults "
            "writes answer 409 CYCLE_IN_FLIGHT mid-cycle (docs 2) — wait for the "
            "cycle to end, then restore again.\n")
        return 1
    if not snapshot.is_file():
        raise SystemExit(f"no snapshot at {snapshot} (stage one first)")
    try:
        staged = json.loads(snapshot.read_text(encoding="utf-8"))
    except (json.JSONDecodeError, OSError) as exc:
        raise SystemExit(f"snapshot unreadable: {exc}")
    if not isinstance(staged, dict) or "key" not in staged or "dials" not in staged:
        raise SystemExit("snapshot is not a {key, dials} block (stage one first)")
    body = {"confirm": True, "key": staged["key"], "dials": staged["dials"]}
    try:
        status, answer = request(cfg, "POST", "/v1/defaults", body=body)
    except Transport as exc:
        return fail(f"transport: {exc}")
    return emit(status, answer)


# ═══════════════════════════════════════════════════════════════════════════════
# argparse — terse help; the laws live in the docstring and the inline comments
# ═══════════════════════════════════════════════════════════════════════════════
def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        prog="deas_call.py",
        description="the purpose-built DEAS Agent API job caller (this box). "
                    "Job commands QUEUE only and print the receipt + the next "
                    "command; `gen` is the one blocking wait:cycle call.",
        epilog="prompts and pair files ride byte-for-byte; nothing here authors text "
               "(owner ruling 2026-12-08). Any value accepts @file (read byte-for-byte); "
               "the surgical escape is '--@text': a value starting with --@ rides the "
               "text after the two dashes VERBATIM, no file read - so a prompt that "
               "merely starts with '@' or '--' is never corrupted. --no-rtx skips the "
               "box's default rtxPost attach (CONFIG rtx.enabled). Server answers print "
               "verbatim; exit 0=2xx, 1=HTTP error, 2=transport failure.")
    sub = parser.add_subparsers(dest="command", required=True)

    def job_flags(p, *, rtx=True, model=True):
        if model:
            p.add_argument("--model", help="CONFIG alias from models, or a 12-hex "
                                           "handle passed through (anything else refuses)")
        p.add_argument("--out", help="outputPrefix stem (default: CONFIG output_prefix; "
                                     "the server appends -NNNNNN, docs 4)")
        p.add_argument("--seed", type=int, help="fixed seed (reproducible pixels, docs 2)")
        p.add_argument("--dry-run", action="store_true",
                       help="print the exact row JSON + wall checklist; queue nothing")
        p.add_argument("--go", action="store_true",
                       help="after the queue answer, ONE blocking POST /v1/generate "
                            '{"wait":"cycle"} (generate_timeout from CONFIG)')
        if rtx:
            p.add_argument("--no-rtx", action="store_true",
                           help="skip the rtxPost attach: the row queues WITHOUT rtxPost "
                                "(this tool's escape hatch over the CONFIG rtx.enabled "
                                "switch - image jobs only)")
            p.add_argument("--rtx-scale", type=float,
                           help="rtxPost upscale.scale override (legal 1..4; sane 1..2, "
                                "jobs.rs canvas law)")

    still = sub.add_parser("still", help="image job row: queue it (never generate)")
    still.add_argument("prompt", nargs="?", help="prompt text, or @file (verbatim)")
    still.add_argument("--mode", default=None,
                       help="t2i (default) | i2i | inpaint | refine | upscale")
    still.add_argument("--input", help="inputImage placement name (i2i/inpaint/upscale/refine)")
    still.add_argument("--input-mask",
                       help="inputMask placement (a deas-masks/ name from a kind=mask "
                            "upload; inpaint rows, docs 3.2)")
    still.add_argument("--mask-blur", type=int,
                       help="top-level maskBlur integer 0..31 (docs 3.2)")
    still.add_argument("--inpaint-crop",
                       help="@json: the inpaintCrop block rides VERBATIM (6-key object "
                            "{x,y,width,height,targetWidth,targetHeight}, docs 3.2)")
    still.add_argument("--width", type=int)
    still.add_argument("--height", type=int)
    still.add_argument("--steps", type=int)
    still.add_argument("--cfg", type=float)
    still.add_argument("--sampler")
    still.add_argument("--scheduler")
    still.add_argument("--denoise", type=float,
                       help="REQUIRED on i2i/inpaint rows (docs 3.1/3.5)")
    # row flags the wall-check can see (brief law 20). Every @json rides VERBATIM -
    # the script only inserts the key. `queue @file` is the sanctioned escape hatch
    # for any row shape these flags do not cover (docs 2 row grammar).
    still.add_argument("--loras", help="@file: the loras array rides VERBATIM "
                                       "([{name, strength}], docs 3.3)")
    still.add_argument("--negative", help="dials.negativePrompt (text or @file, "
                                          "verbatim; T1: @file is READ, never shipped "
                                          "literal; the '--@' escape rides a literal @)")
    still.add_argument("--image-format", choices=("png", "webp"),
                       help="dials.imageFormat (never jpg, docs 2)")
    still.add_argument("--image-compression", type=int,
                       help="top-level imageCompression 0..=100 (REVERSED: 0 lossless, "
                            "100 maximum loss, docs 3.3)")
    still.add_argument("--seed-mode", choices=("fixed", "random"), help="dials.seedMode")
    still.add_argument("--upscale-model",
                       help="top-level upscaleModel NAME as the models door prints it "
                            "(mode:upscale rows, docs 3.4)")
    still.add_argument("--refine", help="@json: the refine block rides VERBATIM (docs 3.4)")
    still.add_argument("--latent-upscale",
                       help="@json: the latentUpscale block rides VERBATIM (docs 3.4)")
    still.add_argument("--face-refine",
                       help="@json: the faceRefine block rides VERBATIM (docs 3.4)")
    job_flags(still)

    film = sub.add_parser("film", help="ref2va film row: queue it (never generate)")
    film.add_argument("prompt", nargs="?", help="prompt text, or @file (verbatim)")
    film.add_argument("--input", required=True, help="reference image placement (docs 3.7)")
    film.add_argument("--frames", type=int, help="H3 17k+5 grid: 22,39,56,73,90... (docs 3.6)")
    film.add_argument("--fps", type=int, help="frameRate (default 24)")
    film.add_argument("--dial", action="append", metavar="NAME[:STRENGTH]",
                      help="Dial Rack row (repeatable; rack ARRAY shape, docs 3.6b)")
    film.add_argument("--width", type=int)
    film.add_argument("--height", type=int)
    film.add_argument("--steps", type=int)
    film.add_argument("--cfg", type=float)
    film.add_argument("--sampler")
    film.add_argument("--scheduler")
    # video-row top-level keys that ride VERBATIM (brief law 20): the script only
    # inserts the key; `queue @file` is the sanctioned escape hatch for the rest of
    # the video row's closed key set (docs 3.6 hazard).
    film.add_argument("--video-post", help="@json: the videoPost block rides VERBATIM "
                                           "(docs 3.9)")
    film.add_argument("--output", help="@json: the output encode block rides VERBATIM "
                                       "(docs 3.9)")
    film.add_argument("--refmods", help="@json: the refmods bag rides VERBATIM "
                                        "(<=8 rows, docs 5)")
    # no rtx flags: rtxPost is an IMAGE-row block; the video row's closed key set
    # refuses it by name (docs 3.6 hazard, jobs.rs video grammar).
    job_flags(film, rtx=False)

    dialmake = sub.add_parser(
        "dialmake",
        help="dial-create row: queue it, print the drain reminder, NEVER drain "
             "(owner ruling 2026-12-10 21:55, docs 5.1b)")
    dialmake.add_argument("--pairs", required=True,
                          help="@file: one pair per line 'A ||| B', # comments; A=NEGATIVE "
                               "pole, B=POSITIVE, vector B-A (docs 5.1b). Verbatim.")
    dialmake.add_argument("--subjects",
                          help="@file or text, verbatim. REQUIRED non-blank at the DOOR "
                               "(d1f2cfd, jobs_dial_make.rs): a missing or blank subjects "
                               "row refuses at the queue - the maker node validates it, so "
                               "it could never spend the cycle")
    dialmake.add_argument("--model", help="H3-stack model name, folder-relative combo form "
                                          "with BACKSLASH separators on Windows (the "
                                          "backend's own combo form; default: CONFIG "
                                          "dialmake_model)")
    dialmake.add_argument("--name", help="letters/digits/_/-/spaces, max 80; absent computes "
                                         "WITHOUT saving (docs 5.1b)")
    dialmake.add_argument("--inject", choices=DIALMAKE_INJECTS)
    dialmake.add_argument("--debias", action=argparse.BooleanOptionalAction, default=None)
    dialmake.add_argument("--nuisance-dims", type=int, help="whole number 1-12 (default 3)")
    dialmake.add_argument("--folder", help="non-empty; pinned to the engine library root")
    # no shared job flags: the dialmake row's grammar is the closed 8-key set
    # (docs 5.1b) - no outputPrefix, no seed, no rtx; --model is its own above.
    dialmake.add_argument("--dry-run", action="store_true",
                          help="print the exact row JSON + wall checklist; queue nothing")
    dialmake.add_argument("--go", action="store_true",
                          help="after the queue answer, ONE blocking POST /v1/generate "
                               '{"wait":"cycle"} (generate_timeout from CONFIG)')

    queue = sub.add_parser("queue", help="list|delete|clear the spool, or @file rows")
    queue.add_argument("action", nargs="?",
                       help="list | delete <id> | clear (--confirm) | @rows.json: one "
                            "row object or an array (the verbatim escape hatch)")
    queue.add_argument("rest", nargs="*")
    queue.add_argument("--confirm", action="store_true",
                       help="REQUIRED by `queue clear` (the gated rewrite)")
    queue.add_argument("--yes", action="store_true",
                       help="same gate as --confirm - both spellings are accepted")
    queue.add_argument("--dry-run", action="store_true",
                       help="print the plan / rows + wall checklist and send NOTHING "
                            "(delete/clear name the request they would fire; @rows "
                            "queues nothing)")

    gen = sub.add_parser("gen", help='THE one blocking POST /v1/generate {"wait":"cycle"} '
                                     '(drains the whole spool; never wait:none, docs 2)')
    gen.add_argument("--key",
                     help="the idempotency key passthrough (routes.rs generate body "
                          "{wait?, key?}: the ledger re-attaches a known key)")

    status_p = sub.add_parser("status", help="health + cycle + queue in one shot (GETs); "
                                             "queue defaults to LIVE rows")
    status_p.add_argument("--all", action="store_true",
                          help="print the FULL queue journal verbatim (the default shows "
                               "only LIVE rows - queued/draining/wedged, everything not "
                               "terminal done/failed/cancelled, M1; the journal carries "
                               "terminal history too, T-E)")

    defaults = sub.add_parser("defaults", help="the defaults sheet (docs 5.4/5.4b)")
    dsub = defaults.add_subparsers(dest="what", required=True)
    show = dsub.add_parser("show", help="GET the sheet (or one combo preview)")
    show.add_argument("--key", help="fam:mode -> the preview resolution "
                                    "(GET /v1/defaults?family=&mode=)")
    stage = dsub.add_parser("stage", help="build a write body + save the snapshot; NEVER sends")
    stage.add_argument("--key", required=True, help="fam:mode combo (docs 5.4)")
    stage.add_argument("--dials", required=True,
                       help="@file.json: the dials/knobs block (value SETS, null CLEARS, "
                            "absent KEEPS)")
    stage.add_argument("--body", help="snapshot path to write (default: CONFIG "
                                      "defaults_snapshot, resolved beside the loaded "
                                      "override config - a git-excluded local home, N4)")
    restore = dsub.add_parser("restore", help="POST the staged write (refuses mid-cycle)")
    restore.add_argument("--body", help="snapshot path (default: CONFIG defaults_snapshot, "
                                        "resolved beside the loaded override config, N4)")

    # ── coverage doors (brief laws 5-19) ──
    info = sub.add_parser("info", help="verbatim GET passthrough (closed word map)")
    info.add_argument("what", help="one of: " + ", ".join(sorted(INFO_WORDS)))

    models = sub.add_parser("models", help="library reads")
    msub = models.add_subparsers(dest="what", required=True)
    mfind = msub.add_parser("find", help="GET /v1/models?q= (substring filter)")
    mfind.add_argument("query")

    upload = sub.add_parser("upload", help="POST /v1/uploads raw bytes (the byte door)")
    upload.add_argument("file", help="the local file whose bytes ride raw (no envelope)")
    upload.add_argument("--kind", required=True, choices=UPLOAD_KINDS)
    upload.add_argument("--name", help="final segment; pairs with --subfolder only")
    upload.add_argument("--subfolder",
                        help="1-8 segments under deas-inputs/ (image|audio|video only)")
    upload.add_argument("--batch", help="the per-batch upload budget label")
    upload.add_argument("--dry-run", action="store_true",
                        help="print the request plan without sending")

    sub.add_parser("jobs", help="GET /v1/jobs")
    job = sub.add_parser("job", help="job <id> | job cancel <id>")
    job.add_argument("what", nargs="?")
    job.add_argument("rest", nargs="*")

    sub.add_parser("outputs", help="GET /v1/outputs (the output plane enumerated)")
    sub.add_parser("inputs", help="GET /v1/inputs (the input-plane inventory)")
    preview = sub.add_parser("preview", help="GET /v1/outputs/{id}/{index} (JSON preview)")
    preview.add_argument("id")
    preview.add_argument("index", type=int)

    promote = sub.add_parser("promote", help="POST /v1/inputs/promote {name, subfolder?}")
    promote.add_argument("name", help="the bare output filename (GET /v1/outputs prints it)")
    promote.add_argument("--subfolder", help="output-root subfolder (default: the root)")

    resolve = sub.add_parser("resolve", help="GET /v1/resolve/{q} (percent-encoded)")
    resolve.add_argument("query",
                         help="a 12-hex handle, a model name, or a path reference")

    refmod = sub.add_parser("refmod",
                            help="refmod create|status <id>|cancel <id> (stock has NO "
                                 "list form)")
    refmod.add_argument("what", nargs="?")
    refmod.add_argument("rest", nargs="*")
    refmod.add_argument("--name")
    refmod.add_argument("--description")
    refmod.add_argument("--images",
                        help="@file: the images placement array rides VERBATIM")
    refmod.add_argument("--json",
                        help="@file: extra keys (conceptType/media/refmods/vae/audioVae "
                             "+ reference arrays) ride VERBATIM; closed set enforced")
    refmod.add_argument("--dry-run", action="store_true",
                        help="refmod create/cancel: print the exact request body plus "
                             "the wall notes and send NOTHING (status stays read-only)")

    dial = sub.add_parser("dial", help="dial status <rowId> (creation rides the "
                                       "dialmake row)")
    dial.add_argument("what", nargs="?")
    dial.add_argument("rest", nargs="*")

    video = sub.add_parser("video", help="prepare|story|join (the H3 continuity chain)")
    vsub = video.add_subparsers(dest="what", required=True)
    vprep = vsub.add_parser("prepare", help="POST /v1/videos/prepare {file}")
    vprep.add_argument("--file", required=True,
                       help="a placed input ROOT name (GET /v1/inputs prints them)")
    vprep.add_argument("--dry-run", action="store_true")
    vstory = vsub.add_parser("story",
                             help="POST /v1/videos/story (the whole chain, one cycle)")
    vstory.add_argument("--session", required=True,
                        help="a continuity id (alphanumeric, '-', '_', <=80, never "
                             "'_imports')")
    vstory.add_argument("--source-id",
                        help="the 64-lowercase-hex from POST /v1/videos/prepare "
                             "(or use --video to upload + prepare in one step)")
    vstory.add_argument("--video",
                        help="a LOCAL video file: the tool uploads it (kind=video, "
                             "root placement - the uuid-mint law), prepares it, and "
                             "opens the story from the answered sourceId; mutually "
                             "exclusive with --source-id")
    vstory.add_argument("--no-join", action="store_true",
                        help="recorded, but the ENGINE auto-joins a complete story "
                             "at the end of its own drain - this flag cannot "
                             "disable that server-side leg; an incomplete story "
                             "simply carries no join row")
    vstory.add_argument("--steps", required=True,
                        help="@file: the steps array (1..=16, closed 7-key steps); "
                             "prompts ride verbatim, never authored")
    vstory.add_argument("--base", required=True,
                        help="@file: the ordinary ref2va row template (must NOT carry "
                             "h3.continuity - the door builds it)")
    vstory.add_argument("--go", action="store_true",
                        help="after the story answer, ONE blocking POST /v1/generate "
                             '{"wait":"cycle"}')
    vstory.add_argument("--dry-run", action="store_true")
    vjoin = vsub.add_parser("join",
                            help='POST /v1/videos/join {kind:"files", '
                                 'files:[{filename}]}')
    vjoin.add_argument("--file", action="append", required=True,
                       help="an INPUT-side placement name (repeatable): uploads land at "
                            "the input root and a PROMOTED deas-inputs/ placement also "
                            "joins (the assembler's dir is wider than videos/prepare's); "
                            "an output-side name queues then fails at the assembler (docs 5.3)")
    vjoin.add_argument("--go", action="store_true")
    vjoin.add_argument("--dry-run", action="store_true")

    session = sub.add_parser("session", help="GET /v1/sessions/{id} (one continuity "
                                             "session's clips)")
    session.add_argument("id")

    files = sub.add_parser("files", help="files in <placement> | files out <path> "
                                         "--out PATH (raw bytes)")
    files.add_argument("what", choices=("in", "out"))
    files.add_argument("target", help="the placement name (in) or the output-root-"
                                      "relative path (out)")
    files.add_argument("--out", required=True, help="the local file the bytes land in")

    undo = sub.add_parser("undo",
                          help="DELETE a STILL-QUEUED row (GET /v1/queue check, then "
                               "DELETE; refuses anything else)")
    undo.add_argument("row")

    sub.add_parser("operator",
                   help="the operator-class door list - PRINTS it and REFUSES "
                        "(the kit never sends these blind)")
    return parser


def main(argv: list[str] | None = None) -> int:
    _out()
    cfg = load_config()
    args = build_parser().parse_args(argv)
    if args.command == "still":
        return cmd_still(cfg, args)
    if args.command == "film":
        return cmd_film(cfg, args)
    if args.command == "dialmake":
        return cmd_dialmake(cfg, args)
    if args.command == "queue":
        return cmd_queue(cfg, args)
    if args.command == "gen":
        return cmd_gen(cfg, args)
    if args.command == "status":
        return cmd_status(cfg, args)
    if args.command == "defaults":
        return cmd_defaults(cfg, args)
    if args.command == "info":
        return cmd_info(cfg, args)
    if args.command == "models":
        return cmd_models(cfg, args)
    if args.command == "upload":
        return cmd_upload(cfg, args)
    if args.command == "jobs":
        return cmd_jobs(cfg, args)
    if args.command == "job":
        return cmd_job(cfg, args)
    if args.command == "outputs":
        return cmd_outputs(cfg, args)
    if args.command == "inputs":
        return cmd_inputs(cfg, args)
    if args.command == "preview":
        return cmd_preview(cfg, args)
    if args.command == "promote":
        return cmd_promote(cfg, args)
    if args.command == "resolve":
        return cmd_resolve(cfg, args)
    if args.command == "refmod":
        return cmd_refmod(cfg, args)
    if args.command == "dial":
        return cmd_dial(cfg, args)
    if args.command == "video":
        return cmd_video(cfg, args)
    if args.command == "session":
        return cmd_session(cfg, args)
    if args.command == "files":
        return cmd_files(cfg, args)
    if args.command == "undo":
        return cmd_undo(cfg, args)
    if args.command == "operator":
        return cmd_operator(cfg, args)
    raise SystemExit(f"unknown subcommand: {args.command}")


if __name__ == "__main__":
    sys.exit(main())
