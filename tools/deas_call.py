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
    THE EXIT-CODE LAW (PR10c, one home):
      0 = success (2xx answer, or a clean dry-run);
      1 = the DOOR refused - an HTTP error answer was received, its body printed
          verbatim and the reason/taxonomy rides IN that JSON (never reworded);
      2 = transport failure / timeout / operator-class refusal / argparse usage;
      3 = LOCAL pre-flight refusal - this tool's own wall mirror says the row is
          illegal, the config is bad, or a required file/flag is missing: NOTHING
          was ever sent (a `done` row whose file is missing under output_root is
          the same class - local truth failure).
    The server-refusal behaviour (0/1 on HTTP answers, 2 on transport) is UNCHANGED.
  * NEVER AUTO-GENERATE - job commands QUEUE and print the receipt + the exact next
    command (one blocking POST /v1/generate {"wait":"cycle"}). `gen` is the one
    subcommand that sends that call; it drains whatever is queued.
  * WALL-AWARE - queue body cap 128 KiB (agent_api/routes.rs MAX_QUEUE_BODY),
    16384 UTF-16-unit prompt cap (docs AGENT-API.md 2; jobs.rs:1533), closed wait vocabulary (only
    wait:"cycle"; wait:"none" is WAIT_RETIRED, docs 2), walls fire grammar-before-
    existence and CYCLE_IN_FLIGHT guards generate/defaults, NEVER the queue (docs 2).
  * MASK BUFFER (PR12 leg C) - `mask set|list|get` rides the plane's three buffer
    doors (POST/GET /v1/masks): raw PNG bytes in, the door's RESOLVED slot/placement
    out; the byte door writes to a required --out (never silent binary to stdout).
    `mask paint` (PR14) rides POST /v1/masks/paint - the server-side brush rasterizer:
    the closed JSON spec rides VERBATIM (law 1), the local wall mirror checks the
    door's grammar (rc 3, nothing sent), and the answer carries the door's RESOLVED
    values plus the resolved spec.
    A row's inputMask also accepts the slot form `mask:<lane>/<1-10>` anywhere a
    placement is accepted - the plane resolves it server-side, this tool passes it
    through, refuses the MALFORMED form locally (rc 3, nothing sent), and the
    geometry wall resolves a held slot through the lane table before it compares.
  * COLOUR PAINTER (PR15 leg C) - `paint` rides POST /v1/images/paint: the
    server-side rasterizer composites the agent's colour ops over an EXISTING
    input image and writes a NEW image (no model, no card, no cycle); the
    painted placement is already an input (deas-inputs/paints/<sha256>.png), so
    the low-denoise inpaint that follows consumes it directly. The body rides
    VERBATIM (law 1) either as --source + repeatable --op or as --spec @file;
    the local wall mirror checks the door's grammar (rc 3, nothing sent) AND
    refuses the key combinations the door would DROP (width/height under
    round/line, shape under round/ellipse/glow, size beside both axes). The
    plan echo names each op's resolved ANCHOR - x,y means TOP-LEFT for
    rect/shade, CENTRE for round/ellipse/glow, INERT for line - and which key
    feeds each extent axis (the measured glow trap: width/height override size).
  * MASK-GEOMETRY WALL (PR12) - a row carrying BOTH an input image and an
    inputMask gets a client-side pixel-size comparison BEFORE anything is sent
    (two capped GETs on the files-in door + a stdlib PNG IHDR parse; no image
    library): unequal sizes are a LOCAL refusal (rc 3, nothing queued), because
    the plane never compares them and would only find out after the cycle.
    Sizes that cannot be established SKIP (a stderr note, quiet mode a one-line
    document) and never change an exit code. CONFIG geometry_check (default true)
    is the permanent switch; --no-geometry-check bypasses one run.
  * The door's walls are the authority; this script's wall-check is a courtesy that
    mirrors source (cited per check) so an agent fixes a row BEFORE it spends a
    request. git-bash note: prefix with MSYS_NO_PATHCONV=1 or run from cmd/powershell.
  * MACHINE MODE (--quiet, every subcommand) - stdout is NDJSON (PR10d-4): ONLY
    compact single-line JSON documents, one per phase, in phase order, no blank
    lines and no pretty-printing (a `--go` drain is exactly: queue-receipt line,
    cycle-answer line, verify-document line; single-shot doors stay one line).
    Banners, wall-check notes, the next_move() drain reminder and the human
    verify lines go to STDERR. Genuine errors are never suppressed. Default (no
    --quiet) is the human output, byte-for-byte as before - pretty JSON included.
  * LOCAL TRUTH AFTER A CYCLE (PR10c) - after a blocking cycle answer, every output
    filename the answer names is stat-ed under CONFIG output_root (`verify:` line;
    PR10d-4: in --quiet the verdict ALSO rides stdout as a compact `verify`
    document - ok / missing / skipped-with-reason); a done row with no file exits 3.
    No bytes are ever downloaded.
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

    # ── model aliases: alias -> {handle, family}. A handle is CONTENT IDENTITY: the
    # 12-hex sha256 prefix the library fingerprint computes for that file, so the
    # same bytes always give the same handle. Scans, restarts, renames and duplicate
    # copies change NOTHING - only different bytes in the file do (resolver.rs
    # handle_of). A seat that 422s with LIBRARY_SCAN_REQUIRED is a file the shelf does
    # not hold as named (removed, replaced, or never fingerprinted): re-list with
    # GET /v1/models (docs 1). `family` drives the wall-checks (canvas grids, dial
    # laws). rtxPost is family-blind since owner ruling 2026-12-13 (any image
    # family, any image mode). Handles are BOX facts: this file ships none -
    # put your aliases in this CONFIG or in tools/deas_call.json (shape and example
    # aliases: tools/deas_call.example.json). A plain-string value carries the handle
    # only (no known family). THE ALIAS LAW (resolve_model, ONE home): a model seat
    # holds a 12-lowercase-hex handle (passthrough) or an alias from this map;
    # anything else is a hard refusal naming the fix. WRITE THE HANDLE - the alias is
    # local shorthand for whoever owns this file, never a wire format.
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
        # sheet (routes.rs:1511 - JSON shape is the discriminator, one or the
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
    # PR10c: the folder the DEAS app WRITES its outputs to (absolute path). When
    # set, `gen` (and every --go drain) stat-ed every output filename the cycle
    # answer names against it and exit 3 on a miss; unset = the verify line prints
    # "skipped" and the old exit behaviour rides. BOX FACT: shipped None, set it in
    # tools/deas_call.json only (template: tools/deas_call.example.json).
    "output_root": None,
    # PR12: the mask-vs-input geometry wall - when a row carries BOTH an input
    # image and an inputMask, compare their PNG pixel sizes client-side BEFORE
    # anything is sent (the plane never does; a wrong-size mask is discovered by
    # the backend AFTER the cycle is paid for). False = the wall never runs;
    # --no-geometry-check bypasses a single run (the same convention as --quiet).
    "geometry_check": True,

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
# T5: the prompt cap counts UTF-16 CODE UNITS and forbids NUL - jobs.rs:1533
# (`s.encode_utf16().count() <= 16384 && !s.contains('\0')`, the door's hint words
# "maximum 16384 UTF-16 units, no NUL"); docs 2 words it "16 KiB". UTF-8 bytes
# overcount BMP text and undercount nothing - measure the door's own unit.
MAX_PROMPT_UNITS = 16_384
CANVAS_MIN = 8                    # jobs.rs CANVAS_MIN (LATENT_GRID)
MAX_CANVAS_EDGE = 8192            # jobs.rs MAX_CANVAS_EDGE
MAX_CANVAS_PIXELS = 16_777_216    # jobs.rs canvas_pixels_ok uses <= (source wins;
                                  # docs 2 words it "under" - the code allows equal)
MAX_VIDEO_PIXEL_FRAMES = 4_294_967_296  # fill_plane.rs:2451 refuses ABOVE it (<=)
RTX_QUALITIES = ["Low", "Medium", "High", "Ultra"]            # jobs_video_post.rs
RTX_UPSCALE_MODES = ["VSR", "High Bitrate", "Streaming Medium", "Streaming Ultra"]
DIAL_ROWS_CAP = 8                 # jobs_video.rs DIAL_ROWS
DIAL_LEVEL = 20.0                # jobs_video.rs DIAL_LEVEL (strength bound)
# jobs_dial_make.rs validate_dial_make_request: the CLOSED 8-key dialmake grammar.
DIALMAKE_KEYS = ["model", "pairs", "name", "subjects", "inject", "debias",
                 "nuisance_dims", "folder"]
DIALMAKE_INJECTS = ["post_refiner (hook)", "pre_refiner (LoRA file)"]
# PR12 leg C: the mask buffer's closed vocabulary (mask_ledger.rs MASK_LANES /
# SLOTS_PER_LANE, one home each) - the three mask doors and the slot form ride it.
MASK_LANES = ("inpaint", "regional")
MASK_SLOTS_PER_LANE = 10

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


# PR10c: the --quiet switch (set from args in main; one global, one reader: human()).
# With it set, stdout carries ONLY machine payloads and every human-facing line goes
# to stderr. Default False = today's output, byte-for-byte.
QUIET = False


def human(text: str = "") -> None:
    """One human-facing line. Default: stdout, identical to print(). With --quiet:
    stderr, so a machine parsing stdout sees only JSON payloads. Never used for the
    server answers themselves (those ride emit() on stdout, verbatim, always)."""
    if QUIET:
        sys.stderr.write(text + "\n")
    else:
        print(text)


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
        # PR10d: an override that is not valid JSON (or not decodable) is a LOCAL
        # refusal - the message names the file and main() folds it to exit 3. The
        # old code let the exception escape as a raw traceback (CLI exit 1,
        # colliding with the door-refusal class).
        try:
            with open(path, "r", encoding="utf-8") as handle:
                cfg = deep_merge(cfg, json.load(handle))
        except (json.JSONDecodeError, UnicodeDecodeError) as exc:
            raise SystemExit(f"config '{path}' is not valid JSON: {exc}")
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
    """Print a server answer and map it to an exit code (0/1 law).

    Non-quiet: VERBATIM, byte-for-byte, as always. Quiet (PR10d-4 NDJSON law):
    the answer must ride as exactly ONE compact single-line document - a body
    that parses as JSON is re-serialized compactly (same content, same key
    order); a body that does NOT parse rides RAW and unmangled (the degenerate
    case: the stream law cannot promise one line for a non-JSON answer)."""
    if QUIET:
        text = body.decode("utf-8", errors="replace")
        try:
            doc = json.loads(text)
        except json.JSONDecodeError:
            sys.stdout.write(text + "\n")
        else:
            sys.stdout.write(json.dumps(doc, ensure_ascii=False,
                                        separators=(",", ":")) + "\n")
        sys.stdout.flush()
    else:
        sys.stdout.write(body.decode("utf-8", errors="replace"))
        sys.stdout.write("\n")
        sys.stdout.flush()
    return 0 if 200 <= status < 300 else 1


def emit_doc(doc, *, ascii_only: bool = False) -> None:
    """One machine document on stdout, in the mode's own format (PR10d-4).

    Quiet (NDJSON law): compact, single-line, ensure_ascii=False - no
    pretty-printing on the machine channel, ever. Non-quiet: the historical
    pretty form (indent=2); `ascii_only` reproduces the byte-exact legacy form
    of the sites that printed with json.dumps' default ensure_ascii=True."""
    if QUIET:
        sys.stdout.write(json.dumps(doc, ensure_ascii=False, separators=(",", ":")) + "\n")
    else:
        sys.stdout.write(json.dumps(doc, indent=2, ensure_ascii=ascii_only) + "\n")
    sys.stdout.flush()


def _verify_doc(doc: dict) -> None:
    """PR10d-4: the verify verdict as a MACHINE document - stdout, quiet mode
    ONLY. Non-quiet keeps the human `verify:` lines on stdout byte-for-byte;
    quiet keeps those lines on stderr AND adds this compact document, so a
    machine caller sees the pass/miss/skip verdict without parsing prose."""
    if QUIET:
        emit_doc(doc)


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
                text = handle.read()
            # PR10d: a leading UTF-8 BOM is an encoding marker, not content - left
            # in, it breaks every JSON consumer below (json.loads fails on U+FEFF).
            # Strip exactly one; the bytes after it ride verbatim.
            return text[1:] if text.startswith("\ufeff") else text
        except (OSError, UnicodeDecodeError) as exc:
            # N1/T14: a non-UTF-8 @file is the same clean refusal class as a missing
            # one - the path is named, never a raw traceback. PR10c: a missing or
            # unreadable @file is a LOCAL pre-flight refusal (nothing was sent):
            # exit 3, not the old 2.
            sys.stderr.write(f"@file '{path}' is unreadable: {exc}\n")
            raise SystemExit(3)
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
    Write the handle: the alias exists for the person who owns the config file, and
    a seat that leaves this machine should always be a handle (the handle is the
    file's 12-hex sha256 prefix - content identity, unchanged by scans or renames).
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
# fill_plane.rs:5630 and the compiler at jobs.rs:1433). This mirror fails a row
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
    # N9 (orchestrator ruling): regions on mode "upscale" is REFUSED — at the mode's
    # denoise-0 floor a region conditioning can never be visible (the Rust mirror is
    # MODE_SPECS's upscale `forbids`). PR13 stage 3 (owner direction 2026-12-15):
    # inpaint ADMITS regions now — the inpaint leg preserves the unmasked source while
    # the regions chain pushes multiple prompts into the edited sections in one render.
    "upscale": ("refine", "inputMask", "maskBlur", "inpaintCrop", "latentUpscale",
                "regions"),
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


def prompt_law_problems(row: dict) -> list[str]:
    """The door-can't-catch prompt laws, ONE home: blank, NUL and over-cap prompts.

    The queue door ACCEPTS a blank prompt (measured 2026-12-14: it queued and
    answered 200) but the compiler can never use it - the row would spend the cycle
    and die at PREPARE. Both run_job paths fold these into rc 3: the dry-run
    checklist and the REAL pre-POST wall (red-team W2 — the real path used to queue
    a blank prompt and waste the cycle)."""
    problems: list[str] = []
    prompt = row.get("positivePrompt")
    if isinstance(prompt, str):
        if not prompt.strip():
            problems.append("prompt is blank - this tool's pre-flight law refuses a row "
                            "that could never render (the queue accepts it; the compiler "
                            "cannot use it - it would spend the cycle)")
        if "\0" in prompt:
            problems.append("prompt carries a NUL (the door refuses: 'maximum 16384 "
                            "UTF-16 units, no NUL', jobs.rs:1533)")
        units = len(prompt.encode("utf-16-le")) // 2
        if units > MAX_PROMPT_UNITS:
            problems.append(f"prompt {units} UTF-16 units > {MAX_PROMPT_UNITS} cap "
                            "(jobs.rs:1533; docs 2 words it the 16 KiB cap)")
    return problems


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
    # PR10c/T5 + red-team W2: the prompt laws (blank/NUL/over-cap) are ONE home with
    # the real path's pre-POST wall - prompt_law_problems.
    for text in prompt_law_problems(row):
        add("FAIL", text)
    if isinstance(prompt, str) and prompt.strip() and "\0" not in prompt \
            and len(prompt.encode("utf-16-le")) // 2 <= MAX_PROMPT_UNITS:
        units = len(prompt.encode("utf-16-le")) // 2
        add("ok", f"prompt {units} UTF-16 units <= {MAX_PROMPT_UNITS} cap, no NUL "
                  "(jobs.rs:1533)")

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
    # PR13 stage 1: the regions grammar wall (jobs.rs compile + fill_plane's
    # check_passthrough_shape arm) — same posture: grammar before existence.
    if "regions" in row:
        problems = regions_problems(row["regions"])
        if problems:
            for problem in problems:
                add("FAIL", problem)
        else:
            add("ok", f"regions: {len(row['regions'])} entries, closed grammar "
                      "(PR13: background-only global positive, image-wide negative)")
        # PR13 stage 2 red-team fix 5: the invoke family gate where the family is
        # a LOCAL fact (the row's stamp, diffusion.family, or the seat's alias);
        # a bare hex handle carries none — the door resolves it and refuses there,
        # and the note says so.
        for problem in invoke_family_problems(row, family):
            add("FAIL", problem)
        invoke_entries = isinstance(row["regions"], list) and [
            entry for entry in row["regions"]
            if isinstance(entry, dict) and entry.get("style") == "invoke"]
        if invoke_entries and invoke_family_named(row, family) is None \
                and not problems:
            add("note", "regions: style \"invoke\" on a bare hex handle - the family "
                        "gate is DOOR-SIDE (the seat carries no local family fact; "
                        "the door resolves the family and refuses off the three "
                        "admitted families, modeUnsupported)")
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
    # PR10d: the sheet consult is LAZY - one GET only when the mode actually
    # REQUIRES keys the sheet could carry (mode_require_problems needs it to
    # decide note-vs-FAIL). A mode with no requires entry used to spend a GET
    # whose answer could not change any verdict - and a --dry-run local refusal
    # then reached the plane, against the rc=3 "nothing was ever sent" law.
    # Offline the verdicts are identical: an unconsulted sheet degrades to the
    # same honest notes a dead plane produced.
    sheet = try_defaults_sheet(cfg, family, mode) if isinstance(mode, str) \
        and MODE_REQUIRES.get(mode) else None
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
        # BY NAME (jobs_video_post::rtx_post_leg_refusal; door fill_plane.rs:5630,
        # compiler jobs.rs:1433).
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

    # film: frames grid + pixels-frames budget (fill_plane.rs:2451 refuses ABOVE
    # MAX_VIDEO_PIXEL_FRAMES). T9: a RACK row's canvas resolves from the defaults
    # sheet + family (routes.rs:1511), NOT from CONFIG film_defaults - the budget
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
                        "resolves from the defaults sheet + family (routes.rs:1511), "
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

    human("WALL-CHECK (courtesy mirror of source - the door's walls are the authority;")
    human("walls fire grammar BEFORE existence; CYCLE_IN_FLIGHT never guards the queue, docs 2):")
    for level, text in lines:
        human(f"  [{level}] {text}")
    return ok


# ═══════════════════════════════════════════════════════════════════════════════
# PR12 leg C: the mask buffer's client surface - the slot form, the lane/slot
# grammar, and the geometry wall's slot-resolution leg (one home for all three).
# ═══════════════════════════════════════════════════════════════════════════════
# The buffer (docs §4 "The mask buffer", mask_ledger.rs): 10 slots per lane
# (inpaint, regional), bytes placed content-addressed, referenced from rows as
# `mask:<lane>/<slot>` - the queue door resolves the slot server-side BEFORE the
# existence law (e16.rs resolve_mask_slots), so every wall downstream sees only
# the legal placement. This section mirrors the CLOSED grammar locally (courtesy:
# the door is the authority) and resolves a held slot for the geometry wall.

MASK_SLOT_PREFIX = "mask:"            # e16.rs MASK_SLOT_PREFIX
# The canonical slot form, byte-for-byte the door's law: e16.rs strips the
# prefix, refuses a third segment, then mask_ledger::slot_from_text demands a
# canonical integer (value.to_string() == text - "01" refuses, as " 1" does).
MASK_SLOT_FORM = re.compile(r"mask:(inpaint|regional)/(10|[1-9])")


def mask_slot_form(value):
    """Parse a `mask:<lane>/<slot>` placement into (lane, slot), or None when the
    value is NOT slot form (a placement name such as deas-masks/<uuid>.png rides
    untouched - the resolver never restates those laws, e16.rs) or is malformed
    (the caller decides what a malformed form means: the row walls refuse it,
    the geometry wall skips it)."""
    if not isinstance(value, str) or not value.startswith(MASK_SLOT_PREFIX):
        return None
    match = MASK_SLOT_FORM.fullmatch(value)
    return (match.group(1), int(match.group(2))) if match else None


def input_mask_problem(value) -> str | None:
    """The LOCAL grammar wall for an inputMask seat (one home: still's
    --input-mask and every queue @file row's inputMask). Grammar fires before
    existence: a `mask:`-prefixed value that is not exactly mask:<lane>/<slot>
    with lane inpaint|regional and a canonical 1..10 slot is malformed HERE -
    rc 3, nothing sent (the plane would answer bodyInvalid at the queue, naming
    the same closed grammar, e16.rs resolve_mask_slots). Any other value is a
    placement name and this wall never touches it."""
    if not isinstance(value, str) or not value.startswith(MASK_SLOT_PREFIX):
        return None
    if mask_slot_form(value) is not None:
        return None
    return (f"inputMask '{value}' is not a legal slot form: the closed grammar is "
            "mask:inpaint/<1-10> or mask:regional/<1-10> (a placement name such as "
            "deas-masks/<uuid>.png rides untouched; the slot form resolves "
            "server-side at the queue door)")


# PR13 stage 1: the regions row grammar — the door's closed laws mirrored LOCALLY
# (rc 3, nothing sent): jobs.rs compile's validation section + fill_plane's
# check_passthrough_shape("regions") arm. One home per law, same as every wall here.
REGION_KEYS = ("mask", "area", "prompt", "weight", "order", "style")
MAX_REGIONS = 8  # jobs.rs MAX_REGIONS — the closed 1..8 cap
REGION_WEIGHT = (0.0, 10.0)  # the stock nodes' strength range (weight -> strength)
REGION_STYLES = ("stock", "invoke")  # PR13 stage 2 leg A: the closed style vocabulary
# PR13 stage 2 leg B: the MEASURED invoke weight cap (jobs.rs INVOKE_WEIGHT_CAP) —
# above it the invoke arm's output scaling (t5xxl_weights) pushes the model's fp16
# activations past the overflow ceiling mid-denoise and the row renders BLACK
# (measured); the stock style has no such limit (output-blend semantics).
INVOKE_WEIGHT_CAP = 2.0


def regions_problems(regions) -> list[str]:
    """The LOCAL grammar wall for the regions row (one home, same scoping as
    input_mask_problem above): the closed entry grammar — the 1..8 cap, the closed
    entry keys, the exactly-one locator (mask placement OR area rectangle), the
    area bounds (finite fractions 0..1, width/height > 0, x+width and y+height
    within 1), the prompt law (non-empty, 16384 UTF-16 units, no NUL — the same
    cap the global prompts carry) and the weight/order laws. Grammar fires BEFORE
    existence: a malformed mask:<lane>/<slot> refuses HERE (rc 3); a placement
    name rides untouched — this wall does NOT restate the placement law (the door's
    mask law owns it: jobs.rs mask_name, the uuid OR 64-lowercase-hex sha256 form),
    and the mode-level refusals (inpaint/upscale modes), the H3 pairing and the
    area-on-temporal wall are other walls' laws (mode_forbid_problems / the
    door's check_pairing_laws). The area-on-temporal wall is DOOR-SIDE ONLY by
    ruling: a family's temporal latency is not a fact a row or a hex handle
    carries, so the script adds no local check it cannot compute — the door
    refuses an area locator on a temporal-latent family and names the fix
    (replace each area locator with a mask locator) before any card is bought.
    PR13 stage 2 leg A — the per-entry `style`: the closed vocabulary ("stock"/
    "invoke"), the mask-shaped law (an area locator beside "invoke" refuses) and
    the per-row mechanism law (an explicit "stock" beside an "invoke" refuses) are
    LOCAL — the entry carries every fact they read. Leg B adds the invoke WEIGHT
    CAP to that same local set: weight is a row-local fact too (unlike the family
    gate), so invoke + weight > INVOKE_WEIGHT_CAP refuses HERE (rc 3) with the
    measured fp16-overflow law named — the same band the door and both compilers
    refuse BY NAME, never a silent clamp. The invoke family gate (anima, krea-2,
    sdxl) is SPLIT (red-team fix 5): where the family IS a local fact — the row's `family`
    stamp, the `diffusion.family` seat or the seat's alias-resolved family — the
    script refuses it HERE when it falls outside those three (invoke_family_problems,
    the door's mirror); a BARE HEX
    HANDLE carries no local family fact, so that case stays DOOR-SIDE ONLY (the
    wall output says so; the door resolves the family from the model reference and
    refuses it before any card is bought).
    The NaN guard is the compile's own: an empty array refuses by the 1..8 law,
    and the base conditioning covers the whole image — every region is an
    ADDITIONAL entry, so no row is ever fully blocked. An absent key is no work
    (the mirror never invents one)."""
    if regions is None:
        return []
    if not isinstance(regions, list):
        return [f"regions must be an array of 1..={MAX_REGIONS} entries, "
                f"got {type(regions).__name__}"]
    if not regions:
        return ["regions is empty - the closed law is 1..8 entries "
                "(the empty array refuses)"]
    if len(regions) > MAX_REGIONS:
        return [f"regions has {len(regions)} entries - the closed cap is "
                f"1..={MAX_REGIONS}"]
    problems: list[str] = []
    # Red-team C1 — the invoke weight cap is ROW-LEVEL: the row's mechanism routes
    # every entry through the invoke arm when any entry says "invoke", so the
    # fp16-overflow cap binds every entry's weight, not just the invoke-styled one.
    row_has_invoke = any(isinstance(entry, dict)
                         and entry.get("style") == "invoke" for entry in regions)
    for index, entry in enumerate(regions):
        if not isinstance(entry, dict):
            problems.append(f"regions[{index}] must be an object "
                            "{{mask|area, prompt, weight?, order?, style?}}")
            continue
        unknown = [key for key in entry if key not in REGION_KEYS]
        if unknown:
            problems.append(f"regions[{index}] carries unknown key(s) {unknown}; "
                            "the closed set is mask|area (exactly one), prompt, "
                            "weight?, order?, style?")
        has_mask = "mask" in entry
        has_area = "area" in entry
        if has_mask == has_area:
            problems.append(f"regions[{index}] needs exactly one locator: mask "
                            "or area, never both and never neither")
        if has_mask:
            value = entry["mask"]
            if not isinstance(value, str):
                # The free type check (M4): the door's mask law reads a string or
                # refuses — a non-string mirror silently passes nothing.
                problems.append(f"regions[{index}].mask must be a string: a "
                                "deas-masks/ placement or a mask:<lane>/<slot> slot "
                                f"form (got {type(value).__name__})")
            elif value.startswith(MASK_SLOT_PREFIX):
                if mask_slot_form(value) is None:
                    problems.append(
                        f"regions[{index}].mask '{value}' is not a legal slot "
                        "form: the closed grammar is mask:inpaint/<1-10> or "
                        "mask:regional/<1-10> (a placement name such as "
                        "deas-masks/<uuid>.png rides untouched; the slot form "
                        "resolves server-side at the queue door)")
        if has_area:
            area = entry["area"]
            numeric = lambda v: isinstance(v, (int, float)) and not isinstance(v, bool)
            if not isinstance(area, dict) or set(area) != {"x", "y", "width", "height"}:
                problems.append(f"regions[{index}].area must be "
                                "{{x,y,width,height}} as fractions 0..1")
            else:
                for key in ("x", "y", "width", "height"):
                    value = area[key]
                    if not numeric(value) or not math.isfinite(value) \
                            or not (0.0 <= value <= 1.0):
                        problems.append(f"regions[{index}].area.{key} must be a "
                                        "finite fraction 0..1")
                if all(numeric(area[key]) for key in ("x", "y", "width", "height")):
                    if area["width"] <= 0.0 or area["height"] <= 0.0:
                        problems.append(f"regions[{index}].area width/height must "
                                        "be greater than 0")
                    if area["x"] + area["width"] > 1.0 \
                            or area["y"] + area["height"] > 1.0:
                        problems.append(f"regions[{index}].area x + width and "
                                        "y + height stay within 1")
        prompt = entry.get("prompt")
        if not isinstance(prompt, str) or not prompt:
            problems.append(f"regions[{index}].prompt must be a non-empty string")
        else:
            if "\0" in prompt:
                problems.append(f"regions[{index}].prompt carries a NUL")
            units = len(prompt.encode("utf-16-le")) // 2
            if units > MAX_PROMPT_UNITS:
                problems.append(f"regions[{index}].prompt {units} UTF-16 units > "
                                f"{MAX_PROMPT_UNITS} cap")
        if "weight" in entry:
            weight = entry["weight"]
            if not (isinstance(weight, (int, float)) and not isinstance(weight, bool)) \
                    or not math.isfinite(weight) \
                    or not (REGION_WEIGHT[0] <= weight <= REGION_WEIGHT[1]):
                problems.append(f"regions[{index}].weight must be a finite number "
                                "0..=10 (the stock nodes' strength)")
        if "order" in entry:
            order = entry["order"]
            if not isinstance(order, int) or isinstance(order, bool) or order < 0:
                problems.append(f"regions[{index}].order must be an integer >= 0 "
                                "(a tie-break only — DEAS-defined semantics)")
        # PR13 stage 2 leg A — the per-entry `style`: the closed vocabulary and the
        # mask-shaped law (the family gate lives in invoke_family_problems — see the
        # docstring).
        if "style" in entry:
            style = entry["style"]
            if style not in REGION_STYLES:
                problems.append(f"regions[{index}].style must be \"stock\" or "
                                f"\"invoke\" (got {style!r})")
            elif style == "invoke" and has_area:
                problems.append(f"regions[{index}]: style \"invoke\" is mask-shaped - "
                                "area locators stay stock-only")
        # The MEASURED invoke weight cap fires ROW-LEVEL (red-team C1): the row's
        # mechanism routes every entry through the invoke arm when any entry says
        # "invoke", so the cap binds EVERY entry's weight. It fires only for a weight
        # the range law ABOVE already admitted (finite, 0..=10) — the same gating as
        # the door/compilers, where the range law answers first. Refuse BY NAME,
        # never silently clamp.
        if row_has_invoke:
            weight = entry.get("weight")
            if isinstance(weight, (int, float)) and not isinstance(weight, bool) \
                    and math.isfinite(weight) \
                    and REGION_WEIGHT[0] <= weight <= REGION_WEIGHT[1] \
                    and weight > INVOKE_WEIGHT_CAP:
                own_invoke = entry.get("style") == "invoke"
                problems.append(
                    f"regions[{index}].weight: style \"invoke\" caps weight at "
                    f"{INVOKE_WEIGHT_CAP:.1f} - above it the model's fp16 "
                    "activations overflow and the row renders black (measured); "
                    + ("use style \"stock\" for stronger regional blending "
                       "(weight up to 10)" if own_invoke else
                       "the row's invoke arm routes every entry through the invoke "
                       "node, so this cap binds it too - the whole row must go "
                       "stock to carry a heavier weight"))
    # PR13 stage 2 leg A — the row is ONE mechanism: an explicit "stock" beside an
    # "invoke" refuses (the mirror of the native compilers' mixed-row law).
    styles = [entry.get("style") for entry in regions if isinstance(entry, dict)]
    if "invoke" in styles and "stock" in styles:
        problems.append("regions: style is per-row in this build - an explicit "
                        "\"stock\" entry beside an \"invoke\" entry refuses; give "
                        "the whole row one style")
    return problems


def invoke_family_named(row: dict, resolved_family: str | None) -> str | None:
    """The family fact an invoke row carries LOCALLY, in the door's own chain: the
    row's `family` stamp, then the `diffusion.family` seat (the clipType fallback
    cannot prove a family and is not read), then the seat's alias-resolved family.
    None = no local fact — a bare hex handle: the door resolves the family from
    the model file and refuses there (door-side only)."""
    stamp = row.get("family")
    if isinstance(stamp, str) and stamp:
        return stamp
    diffusion = row.get("diffusion")
    if isinstance(diffusion, dict):
        seat = diffusion.get("family")
        if isinstance(seat, str) and seat:
            return seat
    return resolved_family


def invoke_family_problems(row: dict, resolved_family: str | None) -> list[str]:
    """PR13 stage 2 red-team fix 5 — the invoke family gate where the family IS a
    local fact (the mirror of the door's wall, fill_plane/jobs.rs): an explicit
    family + style "invoke" regions on a family OUTSIDE the three admitted ports
    (anima, krea-2, sdxl) refuses HERE (rc 3, nothing sent). The previous posture
    was door-side-only; the red-team split: where the row or its seat alias names a
    family, the script computes the same refusal the door would; a BARE HEX HANDLE
    carries no local family fact — the door resolves the family from the model file
    and refuses there (the wall output says so)."""
    regions = row.get("regions")
    if not isinstance(regions, list) or not any(
            isinstance(entry, dict) and entry.get("style") == "invoke"
            for entry in regions):
        return []
    named = invoke_family_named(row, resolved_family)
    if named is None or named in ("anima", "krea-2", "sdxl"):
        return []
    return [f"regions: style \"invoke\" is admitted on the anima, krea-2 and sdxl "
            f"families only (each family compiles to its own ported InvokeAI "
            f"cross-attention node); this row names {named} - the door refuses "
            f"the same row (modeUnsupported)"]


def mask_lane_problem(lane) -> str | None:
    """The lane word's local mirror (mask_ledger.rs lane_from_word: the closed
    case-sensitive pair inpaint|regional)."""
    if not isinstance(lane, str) or lane not in MASK_LANES:
        return (f"'{lane}' is not a mask lane: the closed vocabulary is "
                + "|".join(MASK_LANES))
    return None


def mask_slot_problem(slot) -> str | None:
    """The slot number's local mirror (mask_ledger.rs slot_from_text: canonical
    integer 1..=10 - argparse's type=int already refuses the non-integers with
    usage-rc 2; this wall refuses the out-of-range with the LOCAL rc 3)."""
    if not isinstance(slot, int) or isinstance(slot, bool) \
            or not (1 <= slot <= MASK_SLOTS_PER_LANE):
        return (f"slot {slot!r} is outside 1..={MASK_SLOTS_PER_LANE} (the buffer "
                "holds 10 slots per lane, canonical integer form)")
    return None


# PR14: the paint door's local wall mirror (R24). The door owns the WORK BOUND
# (the stamp estimate) and the FIXED 4 MiB body cap (capExceeded rides rc 1 from
# the door); everything below is the grammar wall mirrored LOCALLY (rc 3, nothing
# sent) - the same laws, the same closed vocabularies, one home each.
MASK_PAINT_KEYS = ("lane", "slot", "width", "height", "brush", "rects", "strokes", "blur", "eraser", "eraseRects", "eraseStrokes", "base", "opacity")
MASK_PAINT_BRUSH_KEYS = ("type", "size", "width", "height", "ratio")
MASK_PAINT_RECT_KEYS = ("x", "y", "width", "height")
MASK_PAINT_STROKE_KEYS = ("points",)
MASK_PAINT_TYPES = ("round", "rect", "ellipse", "line")
MASK_PAINT_MAX_ELEMENTS = 10          # rects 0..=10, strokes 1..=10 (the owner's law)
MASK_PAINT_MAX_STROKE_POINTS = 1000   # points per stroke
MASK_PAINT_BRUSH_SIZE = (8, 8192)     # brush.size 8..=8192
MASK_PAINT_CANVAS_EDGE = (8, 8192)    # the canvas law's edge pair (%8 aligned)
MASK_PAINT_CANVAS_PIXELS = 16_777_216 # the canvas law's product ceiling
MASK_PAINT_BLUR_MAX = 31              # the maskBlur row law's ceiling
MASK_PAINT_RATIO = (0.05, 1.0)         # the ellipse ratio's closed range
MASK_PAINT_I32 = (-2_147_483_648, 2_147_483_647)
# Red-team C2 mirror: the base rides the mask NAME law (jobs.rs mask_name - a uuid
# or 64-lowercase-hex stem under deas-masks/, the optional " [temp]" suffix aside),
# so traversal, absolute form and foreign names refuse at the local wall too.
MASK_BASE_NAME = re.compile(
    r"deas-masks/(?:[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-"
    r"[0-9a-fA-F]{4}-[0-9a-fA-F]{12}|[0-9a-f]{64})\.png(?: \[temp\])?$")


def mask_paint_problem(spec) -> str | None:
    """The paint spec's local wall mirror (PR14 R24): every law the door's
    grammar wall enforces, checked LOCALLY (rc 3, nothing sent) - the closed key
    set (unknown keys BY NAME), the lane/slot vocabularies, the canvas pair, the
    brush (size/type/width/height/ratio), the rects' containment, the strokes'
    bounds, the blur pair and the at-least-one law. The spec rides VERBATIM
    after the walls (law 1: the script only parses it, never authors a field).
    The work bound and the body cap ride the door (the estimate needs the stamp
    computation; the cap is the door's fixed wall)."""
    if not isinstance(spec, dict):
        return ("the paint spec must be a JSON object "
                "{lane, slot?, width, height, brush, rects?, strokes?, blur?, "
                "eraser?, eraseRects?, eraseStrokes?, base?, opacity?}, "
                f"got {type(spec).__name__}")
    for key in spec:
        if key not in MASK_PAINT_KEYS:
            return (f"unknown key '{key}'; the closed grammar is "
                    "{" + ", ".join(MASK_PAINT_KEYS) + "} (unknown keys refuse by name)")
    problem = mask_lane_problem(spec.get("lane"))
    if problem:
        return problem
    if spec.get("slot") is not None:
        problem = mask_slot_problem(spec["slot"])
        if problem:
            return problem
    for field in ("width", "height"):
        value = spec.get(field)
        if not isinstance(value, int) or isinstance(value, bool):
            return (f"the canvas {field} is refused ({value!r}): an integer "
                    "8..=8192 aligned to 8 (a float refuses by shape)")
        low, high = MASK_PAINT_CANVAS_EDGE
        if not (low <= value <= high and value % 8 == 0):
            return (f"the canvas {field} is refused ({value}): an integer "
                    "8..=8192 aligned to 8")
    if spec["width"] * spec["height"] > MASK_PAINT_CANVAS_PIXELS:
        return (f"the canvas {spec['width']}x{spec['height']} exceeds the "
                "16.7M pixel ceiling (the stock canvas law)")
    brush = spec.get("brush")
    if not isinstance(brush, dict):
        return ("the brush is REQUIRED: {size, type?, width?, height?, ratio?} "
                f"(got {brush!r})")
    for key in brush:
        if key not in MASK_PAINT_BRUSH_KEYS:
            return (f"unknown brush key '{key}'; the closed grammar is "
                    "{" + ", ".join(MASK_PAINT_BRUSH_KEYS) + "} (unknown keys refuse by name)")
    size = brush.get("size")
    low, high = MASK_PAINT_BRUSH_SIZE
    if not isinstance(size, int) or isinstance(size, bool) or not (low <= size <= high):
        return (f"brush.size is refused ({size!r}): an integer {low}..={high} "
                "(the round/line diameter, the rect default edge, the ellipse major axis)")
    if brush.get("type") is not None and brush["type"] not in MASK_PAINT_TYPES:
        return (f"brush.type '{brush['type']}' is outside the closed vocabulary "
                + "|".join(MASK_PAINT_TYPES))
    for field in ("width", "height"):
        value = brush.get(field)
        if value is not None and (not isinstance(value, int) or isinstance(value, bool)
                                  or value < 1):
            return (f"brush.{field} is refused ({value!r}): an integer >= 1 "
                    "(absent = brush.size)")
    ratio = brush.get("ratio")
    if ratio is not None:
        if (isinstance(ratio, bool) or not isinstance(ratio, (int, float))
                or not (MASK_PAINT_RATIO[0] <= ratio <= MASK_PAINT_RATIO[1])):
            return (f"brush.ratio is refused ({ratio!r}): a number "
                    f"{MASK_PAINT_RATIO[0]}..={MASK_PAINT_RATIO[1]} (the ellipse minor "
                    "axis = size x ratio; 1.0 is a circle)")
    rects = spec.get("rects")
    if rects is not None:
        if not isinstance(rects, list):
            return "rects must be a list of {x, y, width, height} solid fills"
        if len(rects) > MASK_PAINT_MAX_ELEMENTS:
            return (f"rects carries {len(rects)} elements; the closed cap is "
                    f"0..={MASK_PAINT_MAX_ELEMENTS} per call")
        for index, rect in enumerate(rects):
            if not isinstance(rect, dict):
                return f"rects[{index}] must be an object {{x, y, width, height}}"
            for key in rect:
                if key not in MASK_PAINT_RECT_KEYS:
                    return (f"unknown rect key '{key}'; the closed grammar is "
                            "{" + ", ".join(MASK_PAINT_RECT_KEYS) + "} (unknown keys refuse by name)")
            for field in ("x", "y", "width", "height"):
                value = rect.get(field)
                if not isinstance(value, int) or isinstance(value, bool):
                    return (f"rects[{index}].{field} is refused ({value!r}): an "
                            "integer (a float refuses by shape)")
            if rect["width"] < 1 or rect["height"] < 1:
                return (f"rects[{index}] is refused: the fill's width/height are "
                        "integers >= 1")
            if (rect["x"] < 0 or rect["y"] < 0
                    or rect["x"] + rect["width"] > spec["width"]
                    or rect["y"] + rect["height"] > spec["height"]):
                return (f"rects[{index}] does not lie fully inside the "
                        f"{spec['width']}x{spec['height']} canvas: 0 <= x, "
                        "x+width <= width, 0 <= y, y+height <= height (the stroke "
                        "stamps are the clipping case, the rects are not)")
    strokes = spec.get("strokes")
    if strokes is not None:
        if not isinstance(strokes, list):
            return "strokes must be a list of {points: [[x, y], ...]} polylines"
        if len(strokes) == 0 or len(strokes) > MASK_PAINT_MAX_ELEMENTS:
            return (f"strokes is refused ({len(strokes)} element(s)); the closed "
                    f"grammar is 1..={MASK_PAINT_MAX_ELEMENTS} per call "
                    "(the owner's stroke cap)")
        for index, stroke in enumerate(strokes):
            if not isinstance(stroke, dict):
                return f"strokes[{index}] must be an object {{points: [[x, y], ...]}}"
            for key in stroke:
                if key not in MASK_PAINT_STROKE_KEYS:
                    return (f"unknown stroke key '{key}'; the closed grammar is "
                            "{" + ", ".join(MASK_PAINT_STROKE_KEYS) + "} (unknown keys refuse by name)")
            points = stroke.get("points")
            if (not isinstance(points, list) or not points
                    or len(points) > MASK_PAINT_MAX_STROKE_POINTS):
                return (f"strokes[{index}].points is refused; the closed grammar is "
                        f"1..={MASK_PAINT_MAX_STROKE_POINTS} points per stroke")
            for point_index, point in enumerate(points):
                if not isinstance(point, list) or len(point) != 2:
                    return (f"strokes[{index}].points[{point_index}] must be an "
                            "integer pair [x, y]")
                for coord in point:
                    if (isinstance(coord, bool) or not isinstance(coord, int)
                            or not (MASK_PAINT_I32[0] <= coord <= MASK_PAINT_I32[1])):
                        return (f"strokes[{index}].points[{point_index}] carries a "
                                "coordinate that is not an i32 integer (a float "
                                "refuses by shape; coordinates are clipped to the canvas)")
    blur = spec.get("blur")
    if blur is not None:
        if isinstance(blur, bool) or not isinstance(blur, int):
            return f"blur is refused ({blur!r}): an integer 0..={MASK_PAINT_BLUR_MAX}"
        if blur < 0 or blur > MASK_PAINT_BLUR_MAX:
            return (f"blur is refused ({blur}): an integer 0..={MASK_PAINT_BLUR_MAX} "
                    "AND smaller than the canvas's min edge (the maskBlur row law)")
        if blur >= min(spec["width"], spec["height"]):
            return (f"blur is refused ({blur}): it must be smaller than the "
                    f"canvas's min edge ({min(spec['width'], spec['height'])}) - "
                    "the maskBlur row law reused")
    eraser = spec.get("eraser")
    if eraser is not None:
        if not isinstance(eraser, dict):
            return "eraser must be an object {type?, size, width?, height?, ratio?}"
        for key in eraser:
            if key not in MASK_PAINT_BRUSH_KEYS:
                return (f"unknown eraser key '{key}'; the closed grammar is "
                        "{" + ", ".join(MASK_PAINT_BRUSH_KEYS) + "} (unknown keys refuse by name)")
        esize = eraser.get("size")
        low, high = MASK_PAINT_BRUSH_SIZE
        if not isinstance(esize, int) or isinstance(esize, bool) or not (low <= esize <= high):
            return (f"eraser.size is refused ({esize!r}): an integer {low}..={high}")
        if eraser.get("type") is not None and eraser["type"] not in MASK_PAINT_TYPES:
            return (f"eraser.type '{eraser['type']}' is outside the closed vocabulary "
                    + "|".join(MASK_PAINT_TYPES))
        for field in ("width", "height"):
            value = eraser.get(field)
            if value is not None and (not isinstance(value, int) or isinstance(value, bool)
                                      or value < 1):
                return (f"eraser.{field} is refused ({value!r}): an integer >= 1")
        eratio = eraser.get("ratio")
        if eratio is not None:
            if (isinstance(eratio, bool) or not isinstance(eratio, (int, float))
                    or not (MASK_PAINT_RATIO[0] <= eratio <= MASK_PAINT_RATIO[1])):
                return (f"eraser.ratio is refused ({eratio!r}): a number "
                        f"{MASK_PAINT_RATIO[0]}..={MASK_PAINT_RATIO[1]}")
    erase_rects = spec.get("eraseRects")
    if erase_rects is not None:
        if not isinstance(erase_rects, list):
            return "eraseRects must be a list of {x, y, width, height} solid fills"
        if len(erase_rects) > MASK_PAINT_MAX_ELEMENTS:
            return (f"eraseRects carries {len(erase_rects)} elements; the closed cap is "
                    f"0..={MASK_PAINT_MAX_ELEMENTS} per call")
        for index, rect in enumerate(erase_rects):
            if not isinstance(rect, dict):
                return f"eraseRects[{index}] must be an object {{x, y, width, height}}"
            for key in rect:
                if key not in MASK_PAINT_RECT_KEYS:
                    return (f"unknown eraseRects[{index}] key '{key}'; the closed grammar is "
                            "{" + ", ".join(MASK_PAINT_RECT_KEYS) + "} (unknown keys refuse by name)")
            for field in ("x", "y", "width", "height"):
                value = rect.get(field)
                if not isinstance(value, int) or isinstance(value, bool):
                    return (f"eraseRects[{index}].{field} is refused ({value!r}): an integer")
            if rect["width"] < 1 or rect["height"] < 1:
                return (f"eraseRects[{index}] is refused: the fill's width/height are integers >= 1")
            if (rect["x"] < 0 or rect["y"] < 0
                    or rect["x"] + rect["width"] > spec["width"]
                    or rect["y"] + rect["height"] > spec["height"]):
                return (f"eraseRects[{index}] does not lie fully inside the "
                        f"{spec['width']}x{spec['height']} canvas")
    erase_strokes = spec.get("eraseStrokes")
    if erase_strokes is not None:
        if not isinstance(erase_strokes, list):
            return "eraseStrokes must be a list of {points: [[x, y], ...]} polylines"
        if len(erase_strokes) == 0 or len(erase_strokes) > MASK_PAINT_MAX_ELEMENTS:
            return (f"eraseStrokes is refused ({len(erase_strokes)} element(s)); the closed "
                    f"grammar is 1..={MASK_PAINT_MAX_ELEMENTS} per call")
        for index, stroke in enumerate(erase_strokes):
            if not isinstance(stroke, dict):
                return f"eraseStrokes[{index}] must be an object {{points: [[x, y], ...]}}"
            for key in stroke:
                if key not in MASK_PAINT_STROKE_KEYS:
                    return (f"unknown eraseStrokes[{index}] key '{key}'; the closed grammar is "
                            "{" + ", ".join(MASK_PAINT_STROKE_KEYS) + "} (unknown keys refuse by name)")
            points = stroke.get("points")
            if (not isinstance(points, list) or not points
                    or len(points) > MASK_PAINT_MAX_STROKE_POINTS):
                return (f"eraseStrokes[{index}].points is refused; the closed grammar is "
                        f"1..={MASK_PAINT_MAX_STROKE_POINTS} points per stroke")
            for point_index, point in enumerate(points):
                if not isinstance(point, list) or len(point) != 2:
                    return (f"eraseStrokes[{index}].points[{point_index}] must be an "
                            "integer pair [x, y]")
                for coord in point:
                    if (isinstance(coord, bool) or not isinstance(coord, int)
                            or not (MASK_PAINT_I32[0] <= coord <= MASK_PAINT_I32[1])):
                        return (f"eraseStrokes[{index}].points[{point_index}] carries a "
                                "coordinate that is not an i32 integer")
        # Red-team W1: eraseStrokes ride the eraser brush's geometry - without an
        # `eraser` block they are a silent no-op (the door used to answer ok:true
        # having painted nothing), so they refuse BY NAME. eraseRects needs no
        # eraser (a solid subtract fill) and stays standalone.
        if erase_strokes and eraser is None:
            return ("eraseStrokes is refused: the strokes ride the eraser brush's "
                    "geometry - give the spec an \"eraser\" block (size, and "
                    "width/height/ratio for a rect stamp) or drop eraseStrokes "
                    "(eraseRects needs no eraser)")
    base = spec.get("base")
    if base is not None:
        if not isinstance(base, str) or not base.strip():
            return ("base is refused: a non-empty mask placement (deas-masks/<sha>.png) "
                    "the raster starts from")
        # Red-team C2 mirror: the base rides the mask NAME law, so traversal, absolute
        # form and foreign names refuse HERE too (the door's containment walk is the
        # escape wall behind this one).
        if not MASK_BASE_NAME.fullmatch(base):
            return (f"base is refused ('{base}'): a mask placement under the mask NAME "
                    "law (deas-masks/<uuid>.png or deas-masks/<64-lowercase-hex>.png) - "
                    "traversal, absolute form and foreign names refuse by name")
    opacity = spec.get("opacity")
    if opacity is not None:
        if (isinstance(opacity, bool) or not isinstance(opacity, (int, float))
                or not math.isfinite(opacity) or not (0.0 <= opacity <= 1.0)):
            return (f"opacity is refused ({opacity!r}): a finite number 0..=1 (the mask's "
                    "strength; 1 is full, a lower value scales the white toward gray)")
    has_rects = isinstance(rects, list) and len(rects) > 0
    has_strokes = isinstance(strokes, list) and len(strokes) > 0
    has_erase_rects = isinstance(erase_rects, list) and len(erase_rects) > 0
    has_erase_strokes = isinstance(erase_strokes, list) and len(erase_strokes) > 0
    if not has_rects and not has_strokes and not has_erase_rects \
            and not has_erase_strokes and base is None:
        return ("the spec must carry at least one non-empty of "
                "rects/strokes/eraseRects/eraseStrokes, or a base: a paint with "
                "nothing to paint and no base is refused")
    return None


def resolve_mask_slot(cfg: dict, lane: str, slot: int) -> tuple[str | None, str | None]:
    """The slot form's resolution leg for the geometry wall (PR12 leg C):
    GET /v1/masks?lane=<lane> - the lane table, the same door `mask list` rides -
    and pull the slot's own record. Returns (placement, None) when the slot is
    HELD and carries a placement; (None, reason) on every other path (free or
    unknown slot, non-2xx, unreadable table, transport failure), and the wall
    SKIPs on all of them exactly like an unfetchable placement: the wall never
    changes an exit code, the queue door owns the slot's own legality."""
    try:
        status, body = request(cfg, "GET",
                               f"/v1/masks?lane={urllib.parse.quote(lane, safe='')}")
    except Transport as exc:
        return None, f"the plane did not answer ({exc})"
    if not (200 <= status < 300):
        return None, f"GET /v1/masks?lane={lane} answered HTTP {status}"
    try:
        rows = json.loads(body).get("rows")
    except (json.JSONDecodeError, AttributeError):
        return None, "GET /v1/masks answered a body that is not the slot table"
    for row in rows if isinstance(rows, list) else []:
        if isinstance(row, dict) and row.get("slot") == slot \
                and row.get("state") == "held":
            placement = row.get("placement")
            if isinstance(placement, str) and placement:
                return placement, None
            return None, (f"slot {lane}/{slot} is held but carries no placement - "
                          "the table will not guess it")
    return None, (f"slot {lane}/{slot} is not held (free or unknown - POST "
                  "/v1/masks places one; the queue door refuses a free slot with "
                  "inputMissing)")


# ═══════════════════════════════════════════════════════════════════════════════
# PR15 leg C: the colour painter's client surface - POST /v1/images/paint
# ═══════════════════════════════════════════════════════════════════════════════
# The door's real grammar is color_paint.rs (ColorPaintRequest / ColorOp,
# deny_unknown_fields on BOTH): {source, width?, height?, colors[1..=20]}, each op
# {color, type?, shape?, size?, x, y, width?, height?, points?, opacity?, blur?}.
# The local wall mirrors EVERY law the door's validate() enforces (rc 3, nothing
# sent); the work bound (2^28 units), the FIXED 2 MiB body cap, the source wall
# (existence / png|webp / the canvas law / the width-height-EQUALS geometry wall)
# and the shelf law ride the DOOR - they need the source's own bytes. LAW 1: the
# spec rides VERBATIM after the walls - the script only parses it, never authors,
# templates, reorders or defaults a field.
#
# THE TWO FRICTIONS THE LIVE DRIVE FOUND (PR15-PREMISE-TEST §7-§8), made explicit
# instead of hidden:
#   1. x,y means a DIFFERENT thing by op type: TOP-LEFT for rect/shade, CENTRE
#      for round/ellipse/glow, INERT for line (its geometry is the points
#      polyline). The plan echo names each op's resolved anchor.
#   2. width/height OVERRIDE size per axis - the measured glow trap: size:40 with
#      width/height:300x200 paints the 300x200 box and size is ignored. The echo
#      names which key feeds each axis, and the three key combinations the DOOR
#      would DROP are REFUSED locally instead of riding inert: width/height under
#      round/line (no axis to shape), shape under round/ellipse/glow (their
#      geometry IS the clip; line refuses the key at the door), and size beside
#      BOTH axes (fully overridden).

COLOR_PAINT_KEYS = ("source", "width", "height", "colors")
COLOR_PAINT_OP_KEYS = ("color", "type", "shape", "size", "x", "y", "width",
                       "height", "points", "opacity", "blur", "erase")
COLOR_PAINT_TYPES = ("round", "rect", "ellipse", "line", "glow", "shade")
COLOR_PAINT_SHAPES = ("rect", "ellipse")
COLOR_PAINT_MAX_OPS = 20               # MAX_COLOR_OPS - the owner's cap, stated twice
COLOR_PAINT_MAX_POINTS = 1000          # MAX_PAINT_POINTS (the sibling's bound, carried)
COLOR_PAINT_SIZE = (1, 8192)           # OP_SIZE_MIN..MAX (the floor is 1, not the sibling's 8)
COLOR_PAINT_OP_SIZE_DEFAULT = 64       # DEFAULT_OP_SIZE - the ECHO's fallback ONLY, never authored into a body
COLOR_PAINT_BLUR_MAX = 31              # MAX_COLOR_PAINT_BLUR (the row chain's ImageBlur range)
COLOR_PAINT_I32 = (-2_147_483_648, 2_147_483_647)
COLOR_PAINT_I64 = (-9_223_372_036_854_775_808, 9_223_372_036_854_775_807)
COLOR_PAINT_HEX = re.compile(r"#[0-9a-fA-F]{6}")

# The anchor law, ONE home (color_paint.rs conventions): the two box-anchored
# types carry TOP-LEFT, the three centred ones CENTRE, line is INERT.
COLOR_PAINT_ANCHORS = {
    "round": ("CENTRE", "x,y is the disc's centre"),
    "rect": ("TOP-LEFT", "x,y is the box's top-left corner"),
    "ellipse": ("CENTRE", "x,y is the ellipse's centre"),
    "line": ("INERT", "x,y is inert - the geometry IS the points polyline"),
    "glow": ("CENTRE", "x,y is the falloff's centre"),
    "shade": ("TOP-LEFT", "x,y is the ramp box's top-left corner"),
}


def _color_hex_problem(text) -> str | None:
    """One #rrggbb triple's local parse (color_paint.rs Rgb::parse): a '#', then
    exactly six ASCII hex digits, nothing else - the design's {r,g,b} object form
    is NOT carried (a second form would widen a closed grammar)."""
    if not isinstance(text, str) or not text.startswith("#"):
        return "it must start with '#'"
    hex_part = text[1:]
    if len(hex_part) != 6 or not all(ch in "0123456789abcdefABCDEF" for ch in hex_part):
        return "it must be exactly six hex digits (#rrggbb)"
    return None


def color_paint_op_problem(op, index: int) -> str | None:
    """One op's local wall mirror: the door's validate() law for a single
    ColorOp (color_paint.rs), plus the three DROP laws the live drive taught.
    Type-dependent laws ride the RESOLVED type (an absent `type` resolves to
    `round`), exactly like the door's resolved_shape()."""
    if not isinstance(op, dict):
        return (f"colors[{index}] must be an object {{color, type?, shape?, size?, x, y, "
                "width?, height?, points?, opacity?, blur?}}, got "
                f"{type(op).__name__}")
    for key in op:
        if key not in COLOR_PAINT_OP_KEYS:
            return (f"colors[{index}] carries unknown key '{key}'; the closed grammar is "
                    "{" + ", ".join(COLOR_PAINT_OP_KEYS) + "} (unknown keys refuse by name)")
    kind = op.get("type")
    if kind is not None and kind not in COLOR_PAINT_TYPES:
        return (f"colors[{index}].type '{kind}' is outside the closed vocabulary "
                + "|".join(COLOR_PAINT_TYPES) + " (an absent type resolves to round)")
    resolved = "round" if kind is None else kind
    # The colour: one #rrggbb, or two for `shade` and two ONLY for `shade`.
    color = op.get("color")
    if color is None:
        return (f"colors[{index}].color is REQUIRED: '#rrggbb' (or two of them joined "
                "by '-' for type 'shade'); the door's serde refuses a missing field")
    if not isinstance(color, str):
        return (f"colors[{index}].color is refused ({color!r}): a string (a non-string "
                "refuses by shape at the door)")
    head, sep, tail = color.partition("-")   # split_once('-'): the FIRST dash splits
    problem = _color_hex_problem(head)
    if problem:
        return (f"colors[{index}].color is refused ('{color}'): {problem}; the closed "
                "vocabulary is '#' + exactly six hex digits (#rrggbb), or for type "
                "'shade' two of them joined by '-' (#rrggbb-#rrggbb)")
    if resolved != "shade":
        if sep:
            return (f"colors[{index}].color carries a second colour ('{color}'); only "
                    "type 'shade' ramps between two colours (the closed vocabulary is "
                    "one #rrggbb for every other type)")
    else:
        if not sep:
            return (f"colors[{index}].color is refused ('{color}'): type 'shade' is a "
                    "two-colour linear ramp and needs both ends (#rrggbb-#rrggbb); a "
                    "single colour is a flat fill and belongs to round/rect/ellipse")
        problem = _color_hex_problem(tail)
        if problem:
            return (f"colors[{index}].color's second colour is refused ('{color}'): "
                    f"{problem}; the closed grammar is two '#' + six hex digits joined "
                    "by '-'")
    # The clip vocabulary, then the per-type clip law (the door refuses it under
    # line BY NAME; this tool additionally refuses it under the three types whose
    # own geometry already IS the clip - the door would DROP the key there).
    shape = op.get("shape")
    if shape is not None:
        if shape not in COLOR_PAINT_SHAPES:
            return (f"colors[{index}].shape '{shape}' is outside the closed vocabulary "
                    + "|".join(COLOR_PAINT_SHAPES))
        if resolved == "line":
            return (f"colors[{index}].shape is refused under type 'line': a polyline has "
                    "no extent box to clip - the capsule IS the shape. The clip "
                    "vocabulary is rect|ellipse and reads only the types that fill a box "
                    "(rect, shade); the law is that no op paints one pixel outside the "
                    "shape it declares (type vocabulary: " + "|".join(COLOR_PAINT_TYPES) + ")")
        if resolved in ("round", "ellipse", "glow"):
            return (f"colors[{index}].shape is refused under type '{resolved}': the door "
                    "reads the clip ONLY under the box-anchored types (rect, shade) - "
                    "round/ellipse/glow are already ellipse-clipped by their own "
                    "geometry, so a shape there rides inert and the door would DROP it. "
                    "This tool refuses a dropped key instead of letting it ride: use "
                    "shape only under rect/shade (the clip vocabulary is rect|ellipse)")
    # DROP LAW 1: round/line shape no axis - their extent IS size, and the door
    # never reads width/height under them (resolved_dims drops them there).
    if resolved in ("round", "line"):
        for field in ("width", "height"):
            if op.get(field) is not None:
                return (f"colors[{index}].{field} is refused under type '{resolved}': "
                        f"{resolved} carries no second axis - its extent IS size, and "
                        "the door never reads width/height under it (it would DROP the "
                        "key). This tool refuses a dropped key instead of letting it ride "
                        "inert: drop width/height, or use a type that shapes an axis "
                        "(rect/ellipse/glow/shade)")
    # DROP LAW 2: size beside BOTH axes is fully overridden - the measured glow
    # trap (size:40 with width/height:300x200 paints the 300x200 box, size ignored).
    if (resolved not in ("round", "line") and op.get("size") is not None
            and op.get("width") is not None and op.get("height") is not None):
        return (f"colors[{index}].size is refused beside BOTH width and height: the "
                "extent is then fully shaped by the two axes and the door never reads "
                "size (the measured glow trap: size:40 with width/height:300x200 paints "
                "the 300x200 box and size is ignored). Drop size, or drop the axis you "
                "do not mean to override (a single-axis override still falls back to "
                "size on the other axis)")
    low, high = COLOR_PAINT_SIZE
    size = op.get("size")
    if size is not None:
        if isinstance(size, bool) or not isinstance(size, int):
            return (f"colors[{index}].size is refused ({size!r}): an integer {low}..={high} "
                    "(a float refuses by shape)")
        if not (low <= size <= high):
            return (f"colors[{index}].size is refused ({size}): an integer {low}..={high} "
                    "(the fallback extent for every type: the disc/capsule diameter, the "
                    "rect default edge, the ellipse's axes, the glow's falloff box, the "
                    "shade's ramp box)")
    for field in ("width", "height"):
        value = op.get(field)
        if value is None:
            continue
        if isinstance(value, bool) or not isinstance(value, int):
            return (f"colors[{index}].{field} is refused ({value!r}): an integer "
                    f"{low}..={high} (the shaped axis extent; absent = size - a float "
                    "refuses by shape)")
        if not (low <= value <= high):
            return (f"colors[{index}].{field} is refused ({value}): an integer "
                    f"{low}..={high} (the shaped axis extent; absent = size)")
    # The anchor: REQUIRED for every op (the door's serde has no default for it),
    # an integer; its MEANING is per type (the anchor table, one home above).
    for field in ("x", "y"):
        if field not in op:
            return (f"colors[{index}] is missing '{field}': the anchor is REQUIRED (the "
                    "door's serde refuses a missing field). Its meaning is per type: "
                    "top-left for rect/shade, centre for round/ellipse/glow, inert for "
                    "line")
        value = op[field]
        if isinstance(value, bool) or not isinstance(value, int):
            return (f"colors[{index}].{field} is refused ({value!r}): an integer (the "
                    "anchor; a float refuses by shape)")
        if not (COLOR_PAINT_I64[0] <= value <= COLOR_PAINT_I64[1]):
            return (f"colors[{index}].{field} is refused ({value}): outside the i64 "
                    "range (the door's serde refuses one beyond it)")
    opacity = op.get("opacity")
    if opacity is not None:
        if isinstance(opacity, bool) or not isinstance(opacity, (int, float)):
            return (f"colors[{index}].opacity is refused ({opacity!r}): a finite number "
                    "0..=1 (the alpha over the previous result; 0 paints nothing, 1 "
                    "replaces - a non-number refuses by shape)")
        if not math.isfinite(opacity) or not (0.0 <= opacity <= 1.0):
            return (f"colors[{index}].opacity is refused ({opacity}): a finite number "
                    "0..=1 (the alpha over the previous result; 0 paints nothing, 1 "
                    "replaces)")
    erase = op.get("erase")
    if erase is not None and not isinstance(erase, bool):
        return (f"colors[{index}].erase is refused ({erase!r}): a boolean (true restores "
                "the source inside this op's shape; color is required but ignored)")
    blur = op.get("blur")
    if blur is not None:
        if isinstance(blur, bool) or not isinstance(blur, int):
            return (f"colors[{index}].blur is refused ({blur!r}): an integer "
                    f"0..={COLOR_PAINT_BLUR_MAX} (a float refuses by shape)")
        if blur < 0 or blur > COLOR_PAINT_BLUR_MAX:
            return (f"colors[{index}].blur is refused ({blur}): an integer "
                    f"0..={COLOR_PAINT_BLUR_MAX} (the row chain's ImageBlur convention; "
                    "this op's own feather, applied to its coverage only)")
    # The points: `line` REQUIRES them, every other type refuses them.
    points = op.get("points")
    if points is not None and resolved != "line":
        return (f"colors[{index}].points is refused under type '{resolved}': the closed "
                "grammar reads points for 'line' ONLY (every other type is one shape at "
                "one place, anchored at x/y)")
    if resolved == "line":
        if points is None:
            return (f"colors[{index}] is type 'line' and carries no points: the capsule "
                    f"needs its polyline (1..={COLOR_PAINT_MAX_POINTS} points); use "
                    "round/rect/ellipse/glow/shade for a shape at one place")
        if not isinstance(points, list):
            return (f"colors[{index}].points is refused: a list of 1..="
                    f"{COLOR_PAINT_MAX_POINTS} integer pairs [x, y] (the capsule rides "
                    "the polyline)")
        if not points or len(points) > COLOR_PAINT_MAX_POINTS:
            return (f"colors[{index}].points is refused ({len(points)} point(s)); type "
                    f"'line' needs 1..={COLOR_PAINT_MAX_POINTS} points (the capsule "
                    "rides the polyline)")
        for point_index, point in enumerate(points):
            if not isinstance(point, list) or len(point) != 2:
                return (f"colors[{index}].points[{point_index}] must be an integer pair "
                        "[x, y]")
            for coord in point:
                if isinstance(coord, bool) or not isinstance(coord, int):
                    return (f"colors[{index}].points[{point_index}] carries a coordinate "
                            "that is not an i32 integer (a float refuses by shape)")
                if not (COLOR_PAINT_I32[0] <= coord <= COLOR_PAINT_I32[1]):
                    return (f"colors[{index}].points[{point_index}] carries a coordinate "
                            "outside the i32 range; coordinates are clipped to the "
                            "canvas, so a point far outside paints nothing")
    return None


def color_paint_problem(body) -> str | None:
    """The paint body's local wall mirror (PR15 leg C): every law the door's
    grammar wall enforces, checked LOCALLY (rc 3, nothing sent) - the closed key
    set (unknown keys BY NAME), the source's non-empty law, the canvas pair's
    positivity, the 1..=20 op cap, and EVERY per-op law via color_paint_op_problem.
    The spec rides VERBATIM after the walls (law 1: the script only parses it, never
    authors a field). The work bound (2^28 units), the FIXED 2 MiB body cap, the
    source wall (existence / png|webp / the canvas law / the width-height-EQUALS
    geometry wall) and the shelf law ride the DOOR - they need the source's own
    bytes, which this wall never fetches."""
    if not isinstance(body, dict):
        return ("the paint body must be a JSON object "
                "{source, width?, height?, colors[1..=20]}, got "
                f"{type(body).__name__}")
    for key in body:
        if key not in COLOR_PAINT_KEYS:
            return (f"unknown key '{key}'; the closed grammar is "
                    "{" + ", ".join(COLOR_PAINT_KEYS) + "} (unknown keys refuse by name)")
    source = body.get("source")
    if source is None:
        return ("source is REQUIRED: an existing placement under the input root "
                "(deas-inputs/...) - the door's serde refuses a missing field")
    if not isinstance(source, str):
        return (f"source is refused ({source!r}): a STRING placement name under the "
                "input root (deas-inputs/...)")
    if not source.strip():
        return ("source is refused (it is empty): an existing placement under the "
                "input root (deas-inputs/...)")
    for field in ("width", "height"):
        value = body.get(field)
        if value is None:
            continue
        if isinstance(value, bool) or not isinstance(value, int):
            return (f"the canvas {field} is refused ({value!r}): an integer (a float "
                    "refuses by shape)")
        if value < 1:
            return (f"the canvas {field} is refused ({value}): a positive integer; it "
                    "must also EQUAL the source image's own pixel size (the geometry "
                    "wall - the plane's inpaint chain never checks mask vs image size, "
                    "so the door does)")
    colors = body.get("colors")
    if not isinstance(colors, list):
        return ("colors is refused: a list of 1..=20 colour ops (each {color, type?, "
                "shape?, size?, x, y, width?, height?, points?, opacity?, blur?})")
    if not colors or len(colors) > COLOR_PAINT_MAX_OPS:
        return (f"colors is refused ({len(colors)} op(s)); the closed grammar is "
                f"1..={COLOR_PAINT_MAX_OPS} ops per call, applied IN ORDER (later over "
                "earlier) - the owner's cap")
    for index, op in enumerate(colors):
        problem = color_paint_op_problem(op, index)
        if problem:
            return problem
    return None


def color_paint_plan(body: dict) -> list[str]:
    """The plan echo (the friction fix, made visible): one line per op naming the
    RESOLVED type, the anchor x,y resolved to (TOP-LEFT / CENTRE / INERT - it
    means a different thing by type), the resolved extent and which key feeds each
    axis (the measured glow trap: width/height override size), and the clip for
    the two types that READ it. The echo READS the body - it never edits it
    (law 1); the DEFAULT_OP_SIZE fallback shown for an absent size is the echo's
    own resolution note, never a field written into the body."""
    lines = [f"paint plan - {len(body['colors'])} op(s) over '{body['source']}' "
             "(the canvas IS the source's own pixel size unless width/height EQUAL it; "
             "the ops apply IN ORDER, later over earlier):"]
    for index, op in enumerate(body["colors"]):
        kind = op.get("type")
        resolved = "round" if kind is None else kind
        anchor, anchor_note = COLOR_PAINT_ANCHORS[resolved]
        size = op.get("size")
        width = op.get("width")
        height = op.get("height")
        if resolved in ("round", "line"):
            value = size if size is not None else COLOR_PAINT_OP_SIZE_DEFAULT
            geo = (f"disc diameter {value}" if resolved == "round"
                   else f"capsule thickness {value}")
            ext = " (size)" if size is not None else " (size default)"
        else:
            x_val = width if width is not None else (
                size if size is not None else COLOR_PAINT_OP_SIZE_DEFAULT)
            y_val = height if height is not None else (
                size if size is not None else COLOR_PAINT_OP_SIZE_DEFAULT)
            x_src = ("width" if width is not None
                     else "size" if size is not None else "size default")
            y_src = ("height" if height is not None
                     else "size" if size is not None else "size default")
            geo_word = {"rect": "box", "ellipse": "ellipse",
                        "glow": "falloff box", "shade": "ramp box"}[resolved]
            geo = f"{geo_word} {x_val}x{y_val}"
            ext = (f" ({x_src})" if x_src == y_src
                   else f" (x-axis: {x_src}, y-axis: {y_src})")
        clip_note = ""
        if resolved in ("rect", "shade"):
            # resolved_clip: the given word, else `rect` for the two box types.
            clip = op.get("shape") or "rect"
            clip_note = ("; clip=rect (the whole extent box)" if clip == "rect"
                         else "; clip=ellipse (the ellipse inscribed in the box)")
        lines.append(f"  op {index + 1}: {resolved:<8} anchor={anchor:<9} "
                     f"{anchor_note}; {geo}{ext}{clip_note}")
    return lines


# ═══════════════════════════════════════════════════════════════════════════════
# PR12: the mask-vs-input geometry wall (client-side pre-flight, GET-only)
# ═══════════════════════════════════════════════════════════════════════════════
# The plane NEVER compares a mask's pixel dimensions with its input image's: the
# inputMask law checks the NAME grammar `deas-masks/<uuid>.png` only (jobs.rs
# mask_name :2402, fill_plane.rs :4598, inputs.rs :373/385), so a wrong-size mask
# is discovered by the backend AFTER the queue drains and the cycle is paid for.
# This wall closes the hole client-side: a row carrying BOTH an input image and
# an inputMask gets both placements' heads fetched through the SAME read door
# `files in` rides (GET /v1/files/inputs/<placement>, routes.rs serve_input_file;
# docs "Listings & the files doors" - Range supported), their PNG IHDR chunks
# parsed with stdlib bytes (NO image library anywhere in this tool), and the two
# sizes compared. Unequal = LOCAL refusal (rc 3, nothing ever sent to
# POST /v1/queue). A size that cannot be established SKIPs - the note rides
# stderr, quiet mode adds one {"geometry":"skipped","reason":...} document, and
# the run continues exactly as before; a skip never changes an exit code.
#
# Byte cap: the IHDR chunk lives in the first 33 bytes of every PNG, but each
# file is fetched with a 64 KiB cap (GEOMETRY_HEAD_BYTES) - a Range request AND a
# read() limit - so a 1.8 MB mask never rides into RAM for a 33-byte question.
# If the door ever drops Range support the cap still holds: read(limit) stops at
# 64 KiB either way. The plane's own pixel law (edges 8..=8192, <= 16.7 Mpx,
# uploads.rs:224) is NOT enforced here - the backend owns that law; a size
# crossing it is REPORTED as a note, never refused by this wall.

GEOMETRY_HEAD_BYTES = 64 * 1024
PNG_SIGNATURE = b"\x89PNG\r\n\x1a\n"

# The refusal sentence: one line, both placements, both sizes, the fix. The fix
# names the door the mask RODE (PR12 leg C): a placement re-uploads with
# kind=mask, a slot form re-places with `mask set` - both keep the re-draw law.
GEOMETRY_REFUSAL = ("inputMask '{mask}' is {mw}x{mh} but inputImage '{image}' is "
                    "{iw}x{ih} - the plane never compares mask pixels with the "
                    "input's (the inputMask law checks the NAME grammar only), so a "
                    "wrong-size mask is discovered by the backend AFTER the queue "
                    "drains and the cycle is paid for; {fix}")
GEOMETRY_REFUSAL_FIX = ("re-draw/re-export the mask at {iw}x{ih}, re-upload it "
                        "(kind=mask) and queue the new placement")
GEOMETRY_REFUSAL_FIX_SLOT = ("re-draw/re-export the mask at {iw}x{ih} and re-place "
                             "it into the slot with `mask set` (POST /v1/masks)")


def png_size(data: bytes) -> tuple[int, int] | None:
    """(width, height) out of a PNG's IHDR chunk, stdlib only - no image library,
    no full-file parse. The head layout: 8-byte signature, then the FIRST chunk -
    4-byte big-endian length (13), 4-byte type ('IHDR'), then the chunk's own
    fields, of which width and height are the first two big-endian uint32s.
    None = the size cannot be established: too short, signature missing, first
    chunk not IHDR (or its length not 13), or a zero edge. ABSURD sizes are
    returned, not refused - the plane's pixel law (edges 8..=8192, <= 16.7 Mpx,
    uploads.rs:224) is the backend's to enforce; this wall only reports it
    (geometry_gate notes it) and compares equality."""
    if len(data) < 24 or not data.startswith(PNG_SIGNATURE):
        return None
    if data[12:16] != b"IHDR" or data[8:12] != (13).to_bytes(4, "big"):
        return None
    width = int.from_bytes(data[16:20], "big")
    height = int.from_bytes(data[20:24], "big")
    if width == 0 or height == 0:
        return None
    return width, height


def fetch_png_head(cfg: dict, placement: str) -> bytes | None:
    """The head bytes of one placed input, or None on any failure (transport,
    non-2xx, unreachable plane). GET-ONLY - this wall never POSTs. The door is
    the same one `files in` rides and it supports Range (docs), so the request
    asks for the first GEOMETRY_HEAD_BYTES and read() caps at the same number:
    a big mask never rides into RAM for a header question."""
    path = "/v1/files/inputs/" + urllib.parse.quote(placement, safe="")
    try:
        status, body = request_bytes(cfg, "GET", path, None,
                                     headers={"Range": f"bytes=0-{GEOMETRY_HEAD_BYTES - 1}"},
                                     limit=GEOMETRY_HEAD_BYTES)
    except Transport:
        return None
    if not (200 <= status < 300):
        return None
    return body


def _geometry_skip(reason: str) -> None:
    """One skip note - stderr in BOTH modes (the wall's own diagnostics, like
    load_config's WARNING line); quiet mode ADDS the machine document, one
    compact line, so a --quiet stdout stays pure NDJSON."""
    sys.stderr.write(f"geometry: skipped - {reason}\n")
    if QUIET:
        emit_doc({"geometry": "skipped", "reason": reason})


def geometry_gate(cfg: dict, row: dict, *, enabled: bool = True) -> bool:
    """The wall's verdict: True = the row proceeds (queued or dry-run as before),
    False = LOCAL refusal (rc 3, NOTHING sent). Rows without both legs, and every
    unestablishable size, return True - a skip never changes an exit code. The
    refusal sentence rides stderr in BOTH modes, so stdout stays pure under
    --quiet; `enabled` is the resolved switch (geometry_enabled)."""
    if not enabled:
        return True
    image = row.get("inputImage")
    if not (isinstance(image, str) and image):
        # a film row's reference rides `images` (docs 3.7); the first string entry
        # is the input picture the mask would be compared against.
        images = row.get("images")
        image = next((s for s in images if isinstance(s, str) and s), None) \
            if isinstance(images, list) else None
    mask = row.get("inputMask")
    if not (isinstance(image, str) and image) or not (isinstance(mask, str) and mask):
        return True                       # no both-legs row: nothing to measure
    # PR12 leg C: a slot form resolves through the lane table FIRST - before any
    # head is fetched (a row whose mask cannot be resolved has nothing to compare,
    # so a skip costs ZERO fetches) - and every resolution failure SKIPs exactly
    # like an unfetchable placement: the wall never changes an exit code, and the
    # queue door owns the slot's own legality (inputMissing on a free slot,
    # bodyInvalid on a malformed form - both at the door, never here).
    if mask.startswith(MASK_SLOT_PREFIX):
        lane_slot = mask_slot_form(mask)
        if lane_slot is None:
            _geometry_skip(f"inputMask '{mask}' is not a legal slot form (the closed "
                           "grammar is mask:<lane>/<slot>, lane inpaint|regional, slot "
                           "1..10 canonical - the row-grammar wall owns the refusal; "
                           "this wall cannot measure it)")
            return True
        mask_target, reason = resolve_mask_slot(cfg, *lane_slot)
        if mask_target is None:
            _geometry_skip(f"inputMask '{mask}': {reason}")
            return True
    else:
        mask_target = mask
    image_size = png_size(fetch_png_head(cfg, image) or b"")
    mask_size = png_size(fetch_png_head(cfg, mask_target) or b"")
    if image_size is None or mask_size is None:
        # SKIP - never a refusal, never an exit-code change (docs law: the door
        # is the authority; this wall only catches what it CAN establish).
        unknown = [name for name, size in
                   ((f"inputImage '{image}'", image_size),
                    (f"inputMask '{mask}'", mask_size)) if size is None]
        _geometry_skip("cannot establish the pixel size of " + " and ".join(unknown)
                       + " (fetch failed, non-2xx, truncated or non-PNG bytes)")
        return True
    if image_size != mask_size:
        fix = (GEOMETRY_REFUSAL_FIX_SLOT if mask.startswith(MASK_SLOT_PREFIX)
               else GEOMETRY_REFUSAL_FIX).format(iw=image_size[0], ih=image_size[1])
        sys.stderr.write(GEOMETRY_REFUSAL.format(
            mask=mask, mw=mask_size[0], mh=mask_size[1],
            image=image, iw=image_size[0], ih=image_size[1], fix=fix) + "\n")
        return False
    # equal: proceed. REPORT - never refuse - when a size crosses the plane's own
    # pixel law (edges 8..=8192, <= 16.7 Mpx, uploads.rs:224): the backend enforces
    # that law downstream; this wall only compares sizes.
    for label, (width, height) in ((f"inputImage '{image}'", image_size),
                                   (f"inputMask '{mask}'", mask_size)):
        if not (CANVAS_MIN <= width <= MAX_CANVAS_EDGE
                and CANVAS_MIN <= height <= MAX_CANVAS_EDGE) \
                or width * height > MAX_CANVAS_PIXELS:
            sys.stderr.write(
                f"geometry: note - {label} is {width}x{height}, outside the plane's "
                f"pixel law (edges {CANVAS_MIN}..={MAX_CANVAS_EDGE}, <= "
                f"{MAX_CANVAS_PIXELS} px, uploads.rs:224): the backend may refuse "
                "it downstream; this wall only compares sizes\n")
    return True


def geometry_enabled(cfg: dict, args) -> bool:
    """The wall's switch, resolved once per run: CONFIG geometry_check (shipped
    True) AND the invocation not carrying --no-geometry-check (the global flag,
    the same convention --quiet rides)."""
    return bool(cfg.get("geometry_check", True)) \
        and not getattr(args, "no_geometry_check", False)


# ═════════════════════════════════════════════════════════════════════════════
# PR13 stage 2 leg A red-team: the regions mask-aspect wall (client-side pre-flight)
# ═════════════════════════════════════════════════════════════════════════════
# The invoke arm derives the image token grid from the mask's OWN aspect (the node
# logs the derivation when the exact 16x grid misses): a region mask whose aspect
# differs from the row canvas transposes the grid and misaligns every region
# SILENTLY. The door cannot wall this one: the mask ledger (PR12) stores
# placements, byte counts and hashes — never pixel resolutions — so the door
# cannot stat the mask bytes cheaply for every row. The wall rides HERE, where the
# size IS knowable: the same capped IHDR head fetch the inputMask geometry wall
# rides (GET /v1/files/inputs/<placement>, Range + the 64 KiB cap), slot forms
# resolving through the lane table first (the same leg). The canvas aspect comes
# from the row's OWN stamped dials (width/height); an unstamped canvas (family
# default + defaults sheet) is not measurable client-side and SKIPs. Unequal
# aspect = LOCAL refusal (rc 3, nothing sent); an unestablishable size SKIPs
# exactly like the geometry wall — a skip never changes an exit code. The door
# refuses the two refine walls that need no mask bytes (invoke + refine.tiled,
# invoke + an aspect-changing refine); this wall is the mask side of the same
# ruling (docs 3.3b names the split).

REGION_ASPECT_REFUSAL = (
    "regions[{index}].mask '{mask}' is {mw}x{mh} ({m_ratio}) but the row canvas is "
    "{cw}x{ch} ({c_ratio}) - style \"invoke\" derives the image token grid from the "
    "mask's aspect, so a mask whose aspect differs from the canvas misaligns every "
    "region silently. The door cannot see mask pixels (the mask ledger stores "
    "placements, byte counts and hashes, never resolutions), so this wall checks "
    "client-side: {fix}")
REGION_ASPECT_FIX = (
    "re-draw/re-export the mask at the canvas's aspect (the canvas's own pixels, or "
    "any same-aspect size), re-upload it (kind=mask) and queue the new placement")
REGION_ASPECT_FIX_SLOT = (
    "re-draw/re-export the mask at the canvas's aspect and re-place it into the slot "
    "with `mask set` (POST /v1/masks)")


def _aspect_ratio(width: int, height: int) -> str:
    """The size as a reduced ratio ("4:3"), for the refusal's naming."""
    divisor = math.gcd(width, height)
    return f"{width // divisor}:{height // divisor}"


def regions_aspect_gate(cfg: dict, row: dict, *, enabled: bool = True) -> bool:
    """The wall's verdict for an invoke-style regions row: True = the row proceeds,
    False = LOCAL refusal (rc 3, NOTHING sent). Rows without invoke regions, and
    every unestablishable size or unstamped canvas, return True — a skip never
    changes an exit code. Same switch as the geometry wall (geometry_check /
    --no-geometry-check): the two walls are one concept (the client-side geometry
    pre-flight), two comparisons."""
    if not enabled:
        return True
    regions = row.get("regions")
    if not isinstance(regions, list) or not any(
            isinstance(entry, dict) and entry.get("style") == "invoke"
            for entry in regions):
        return True                              # no invoke row: nothing to measure
    dials = row.get("dials")
    canvas = (dials.get("width"), dials.get("height")) if isinstance(dials, dict) \
        else (None, None)
    if not (isinstance(canvas[0], int) and not isinstance(canvas[0], bool)
            and isinstance(canvas[1], int) and not isinstance(canvas[1], bool)):
        _geometry_skip(
            "an invoke regions row's canvas is unstamped (the family default + "
            "defaults sheet ride): the mask-aspect wall cannot measure the canvas "
            "client-side; the door's own walls (refine.tiled, the refine aspect) "
            "still fire")
        return True
    cw, ch = canvas
    refused = False
    for index, entry in enumerate(regions):
        if not isinstance(entry, dict):
            continue
        mask = entry.get("mask")
        if not isinstance(mask, str) or not mask:
            continue
        # PR12 leg C's posture: a slot form resolves through the lane table FIRST;
        # every resolution failure SKIPs exactly like an unfetchable placement.
        if mask.startswith(MASK_SLOT_PREFIX):
            lane_slot = mask_slot_form(mask)
            if lane_slot is None:
                _geometry_skip(f"regions[{index}].mask '{mask}' is not a legal slot "
                               "form (the row-grammar wall owns the refusal; this "
                               "wall cannot measure it)")
                continue
            mask_target, reason = resolve_mask_slot(cfg, *lane_slot)
            if mask_target is None:
                _geometry_skip(f"regions[{index}].mask '{mask}': {reason}")
                continue
        else:
            mask_target = mask
        size = png_size(fetch_png_head(cfg, mask_target) or b"")
        if size is None:
            _geometry_skip(f"cannot establish the pixel size of "
                           f"regions[{index}].mask '{mask}' (fetch failed, non-2xx, "
                           "truncated or non-PNG bytes)")
            continue
        mw, mh = size
        if mw * ch != cw * mh:                  # cross-mult: the exact aspect law
            sys.stderr.write(REGION_ASPECT_REFUSAL.format(
                index=index, mask=mask, mw=mw, mh=mh, m_ratio=_aspect_ratio(mw, mh),
                cw=cw, ch=ch, c_ratio=_aspect_ratio(cw, ch),
                fix=(REGION_ASPECT_FIX_SLOT if mask.startswith(MASK_SLOT_PREFIX)
                     else REGION_ASPECT_FIX)) + "\n")
            refused = True
    return not refused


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
        # PR12 leg C: the slot form's LOCAL grammar fires here (one home:
        # input_mask_problem) - a malformed mask:<lane>/<slot> is rc 3, nothing
        # sent; a placement name rides untouched (the door's NAME law owns it).
        problem = input_mask_problem(args.input_mask)
        if problem:
            raise SystemExit(problem)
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
        # The JSON shape is the discriminator (routes.rs:1511): an ARRAY dials key
        # rides the rack and the ladder is NOT stamped - width/steps/cfg/sampler/
        # scheduler resolve from the defaults sheet (docs 5.4) and the family.
        row["dials"] = rack
        notes.append(("note", "--dial rack rows sent: dials is the ARRAY shape, so the "
                              "ladder OBJECT is not stamped - steps/cfg/sampler/scheduler "
                              "resolve from the defaults sheet (routes.rs:1511, docs 5.4)"))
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
    code = emit(status, body)
    # PR10c local truth: after a SUCCESSFUL cycle answer, every output filename the
    # answer names must exist under output_root (a done row with no file is not
    # success). A miss folds into the code as 3; a door refusal keeps its 1.
    if code == 0:
        vcode = verify_cycle(cfg, body)
        if vcode is not None:
            code = vcode
    return code, body


def verify_cycle(cfg: dict, answer: bytes | None) -> int | None:
    """PR10c: stat every output filename the cycle answer names under CONFIG
    output_root - bytes are NEVER downloaded, this only checks the folder the app
    writes. None = nothing verdicted (keep the caller's exit code); 3 = a named
    file is MISSING (a local truth failure: a done row with no file must not look
    like success). With output_root unset the verdict is the old behaviour: one
    'skipped' line and None."""
    root = cfg.get("output_root")
    if not root:
        human("verify: skipped (no output_root in config)")
        _verify_doc({"verify": "skipped", "reason": "no output_root in config"})
        return None
    models_root = cfg.get("models_root")
    if answer is None:
        human("verify: skipped (no cycle answer to verify)")
        _verify_doc({"verify": "skipped", "reason": "no cycle answer to verify"})
        return None
    try:
        parsed = json.loads(answer.decode("utf-8", errors="replace"))
    except json.JSONDecodeError:
        human("verify: skipped (the cycle answer is not JSON)")
        _verify_doc({"verify": "skipped", "reason": "the cycle answer is not JSON"})
        return None
    rows = parsed.get("rows") if isinstance(parsed, dict) else None
    if not isinstance(rows, list):
        human("verify: skipped (the cycle answer carries no rows)")
        _verify_doc({"verify": "skipped", "reason": "the cycle answer carries no rows"})
        return None
    total = present = 0
    dial_exempt = 0
    missing: list[str] = []
    miss_docs: list[dict] = []   # PR10d-4: the machine mirror of `missing`
    root_real = os.path.realpath(str(root))

    def _miss(out: dict, row: dict, name: str) -> None:
        sub = out.get("subfolder")
        miss_docs.append({"row": row.get("id"), "status": row.get("status"),
                          "filename": name,
                          "subfolder": sub if isinstance(sub, str) else ""})
    for row in rows:
        if not isinstance(row, dict):
            continue
        outputs = row.get("outputs")
        for out in outputs if isinstance(outputs, list) else []:
            if not isinstance(out, dict):
                continue
            name = out.get("filename")
            if not isinstance(name, str) or not name:
                continue
            # type "temp" intermediates are not deliverables; everything else (and
            # any answer shape without a type word) is stat-ed.
            if out.get("type") not in (None, "output"):
                continue
            sub = out.get("subfolder")
            # D2 (2026-12-17): a dialmake row's deliverable is the dial file on the
            # MODELS root's dial shelf (<models_root>/loras/dials/<name>.safetensors),
            # never under output_root - verifying it against output_root made every
            # successful dialmake exit 3 on a false miss. The subfolder "dials" is the
            # dial shelf's signature (cycle.rs dial_make_outputs / jobs_dial_make.rs
            # saved_dial_reference). Verify it against models_root when the box fact
            # is set; exempt it with a note when it is not.
            if isinstance(sub, str) and sub.replace("\\", "/").strip("/") == "dials":
                total += 1
                if not models_root:
                    dial_exempt += 1
                    continue
                dial_path = Path(models_root, "loras", "dials", name)
                if dial_path.is_file():
                    present += 1
                else:
                    missing.append(f"verify: MISSING {name} (row {row.get('id')}, "
                                   f"status {row.get('status')}) - the dial file is "
                                   f"not under the models root's dial shelf")
                    _miss(out, row, name)
                continue
            total += 1
            path = Path(root, sub, name) if isinstance(sub, str) and sub \
                else Path(root, name)
            # PR10d containment: a resolved path that escapes output_root (a
            # "../" subfolder in the answer) is never stat-ed - a file outside
            # the root is not a delivered file, and counting it would be a
            # false pass.
            real = os.path.realpath(str(path))
            if not (real == root_real or real.startswith(root_real + os.sep)):
                missing.append(f"verify: MISSING {name} (row {row.get('id')}, "
                               f"status {row.get('status')}) - the named path escapes "
                               f"output_root; it is not a delivered file")
                _miss(out, row, name)
                continue
            if path.is_file():
                present += 1
            else:
                missing.append(f"verify: MISSING {name} (row {row.get('id')}, "
                               f"status {row.get('status')})")
                _miss(out, row, name)
    if miss_docs:
        for line in missing:
            human(line)
        _verify_doc({"verify": "missing", "checked": total, "missing": miss_docs})
        return 3
    if dial_exempt:
        human(f"verify: {dial_exempt} dial file(s) exempt (CONFIG models_root is "
              "None - a box fact: set \"models_root\" to verify the dial shelf)")
    human(f"verify: {present}/{total} files present")
    _verify_doc({"verify": "ok", "checked": total, "present": present})
    return None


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
    human()
    if len(films) == 1:
        human("auto-join: the story's segments were assembled into: " + films[0])
    elif films:
        human("auto-join: candidate joined films (cannot tell which story they "
              "belong to - a manual join may have ridden the same cycle): "
              + ", ".join(films))
    else:
        human("auto-join: no joined film in this cycle's answer - an incomplete "
              "story (a segment that failed or never rendered) or a "
              "single-segment story carries no join row; re-drain, or join "
              "manually with 'video join' once the clips are there")


def run_job(cfg: dict, row: dict, notes: list[tuple[str, str]], dry_run: bool,
            kind: str, family: str | None = None, go: bool = False,
            geometry: bool = True) -> int:
    """Shared job path: dry-run prints the row + checklist; otherwise QUEUE ONLY
    (law 5: never auto-generate) and print the receipt + the exact next command.
    `--go` is the one exception the agent asked for BY FLAG: after the queue
    answer, ONE blocking POST /v1/generate {"wait":"cycle"}."""
    # PR12: the mask-vs-input geometry wall fires BEFORE anything prints or is
    # sent - a row whose mask pixels disagree with its input's is a LOCAL refusal
    # (rc 3, nothing queued). `geometry` is the resolved switch (geometry_enabled).
    if not geometry_gate(cfg, row, enabled=geometry):
        return 3
    if dry_run:
        human("--- DRY-RUN: exact row JSON (would POST /v1/queue) ---")
        emit_doc(row)
        human()
        for level, text in notes:
            human(f"  [{level}] {text}")
        ok = wall_check(cfg, row, kind, family)
        # T13: a builder-level [FAIL] note (H3 denoise, dialmake pairs, name law,
        # ...) folds into the dry-run exit code - the old code exited 0 on a row
        # it had just printed as FAIL. PR10c: a wall FAIL is a LOCAL refusal -
        # exit 3, never the door-refusal 1.
        note_fail = any(level == "FAIL" for level, _ in notes)
        human()
        human("dry-run only: nothing was queued. The real run queues the row and "
              "prints the receipt + the next command.")
        return 0 if (ok and not note_fail) else 3
    for level, text in notes:
        if level == "FAIL":
            # genuine error: stderr in BOTH modes (never suppressed, never stdout).
            print(f"  [{level}] {text}", file=sys.stderr)
    # Red-team W2: the door-can't-catch prompt laws (blank/NUL/over-cap) fire BEFORE
    # the POST on the REAL path too - the dry-run branch folded them into rc 3, but
    # the real path used to queue a blank prompt and waste the cycle. FAIL -> rc 3,
    # nothing sent (the same local-refusal class as every other pre-flight wall).
    prompt_problems = prompt_law_problems(row)
    if prompt_problems:
        for text in prompt_problems:
            print(f"  [FAIL] {text}", file=sys.stderr)
        return 3
    # MAJOR (PRF2-C): the queue POST behind still/film/dialmake/--go carries the
    # same transport guard every other door carries - a dead plane exits 2 with
    # the tool's own message, never a traceback/exit 1.
    try:
        status, body = request(cfg, "POST", "/v1/queue", body=row)
    except Transport as exc:
        return fail(f"transport: {exc}")
    code = emit(status, body)
    if code == 0:
        human()
        human(next_move())
        if go:
            human()
            human('--- GO: the ONE blocking POST /v1/generate {"wait":"cycle"} ---')
            code, _ = run_generate(cfg)
    return code


def cmd_still(cfg: dict, args) -> int:
    row, notes = build_still(cfg, args)
    # the resolved family drives the grid/mode wall-checks (the row carries none)
    return run_job(cfg, row, notes, args.dry_run, "still",
                   resolve_model(cfg, args.model)[1], go=getattr(args, "go", False),
                   geometry=geometry_enabled(cfg, args))


def cmd_film(cfg: dict, args) -> int:
    row, notes = build_film(cfg, args)
    return run_job(cfg, row, notes, args.dry_run, "film",
                   go=getattr(args, "go", False), geometry=geometry_enabled(cfg, args))


def cmd_dialmake(cfg: dict, args) -> int:
    row, notes = build_dialmake(cfg, args)
    return run_job(cfg, row, notes, args.dry_run, "dialmake",
                   go=getattr(args, "go", False), geometry=geometry_enabled(cfg, args))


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
                human("--- DRY-RUN: the request plan (nothing sent) ---")
                emit_doc({"method": "DELETE", "path": f"/v1/queue/{row_id}",
                          "effect": "removes the named journal entry "
                                   "(routes.rs queue_delete M4 law)"},
                         ascii_only=True)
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
            human("--- DRY-RUN: the request plan (nothing sent) ---")
            emit_doc({"method": "POST", "path": "/v1/queue/clear", "body": {},
                      "effect": "flips EVERY still-queued row to cancelled"},
                     ascii_only=True)
            human(f"rows that would flip ({len(affected) if isinstance(affected, list) else '?'}):")
            if isinstance(affected, list):
                for rid in affected:
                    human(f"  {rid}")
            else:
                human(f"  {affected}")
            return 0
        try:
            status, body = request(cfg, "POST", "/v1/queue/clear", body={})
        except Transport as exc:
            return fail(f"transport: {exc}")
        return emit(status, body)
    # `queue @file` stays: the verbatim rows escape hatch (the sanctioned door for
    # row shapes the flags do not cover).
    rows = [resolve_row_model(cfg, row) for row in build_queue_rows(cfg, action)]
    # PR12: the geometry wall is a PRE-FLIGHT pass over EVERY row before anything
    # is sent - one wrong-size mask refuses the whole run (rc 3) and NOTHING
    # queues (the plane would only find the mismatch after the cycle is paid).
    geometry = geometry_enabled(cfg, args)
    for row, family, _seat in rows:
        # PR12 leg C: the slot form's LOCAL grammar pre-flight (same law and
        # same posture as the geometry gate beside it): a malformed
        # mask:<lane>/<slot> refuses the whole run (rc 3) and NOTHING queues.
        problem = input_mask_problem(row.get("inputMask"))
        if problem:
            sys.stderr.write(problem + "\n")
            return 3
        # PR13 stage 1: the same LOCAL pre-flight for a row's regions grammar —
        # a malformed entry refuses the whole run (rc 3) and NOTHING queues.
        for problem in regions_problems(row.get("regions")):
            sys.stderr.write(problem + "\n")
            return 3
        # PR13 stage 2 red-team fix 5: the invoke family gate where the family is
        # a LOCAL fact (the row's stamp, diffusion.family, or the seat's alias);
        # a bare hex handle carries none — that case is door-side (the wall
        # output says so).
        for problem in invoke_family_problems(row, family):
            sys.stderr.write(problem + "\n")
            return 3
        if not geometry_gate(cfg, row, enabled=geometry):
            return 3
        # PR13 stage 2 red-team: the invoke arm's mask-aspect wall (the mask side
        # of the refine-wall ruling — the door refuses the refine walls that need
        # no mask bytes; THIS wall refuses a wrong-aspect mask client-side, where
        # the size IS knowable). Same switch as the geometry wall.
        if not regions_aspect_gate(cfg, row, enabled=geometry):
            return 3
        # Red-team W2's queue twin: the door-can't-catch prompt laws (blank/NUL/
        # over-cap) fire BEFORE the POST on the @file verbatim path too — the
        # dry-run branch folded them via wall_check, but the real path used to
        # queue a blank prompt and waste the cycle. Same fold as run_job: FAIL ->
        # rc 3, nothing sent (the same local-refusal class as every other wall).
        prompt_problems = prompt_law_problems(row)
        if prompt_problems:
            for text in prompt_problems:
                print(f"  [FAIL] {text}", file=sys.stderr)
            return 3
    if args.dry_run:
        code = 0
        for index, (row, family, seat) in enumerate(rows):
            human(f"--- DRY-RUN row {index + 1}/{len(rows)}: exact row JSON ---")
            emit_doc(row)
            if seat is not None:
                human(f"  [note] model seat: '{seat}' -> {row['model']} "
                      f"({'12-hex passthrough' if seat == row['model'] else 'alias from CONFIG'}, "
                      f"family {family or 'unknown'})")
            human()
            if not wall_check(cfg, row, "queue", family):
                # PR10c: the wall mirror refusing a row is a LOCAL pre-flight
                # refusal (nothing was sent) - exit 3, never the door-refusal 1.
                code = 3
        human()
        human("dry-run only: nothing was queued.")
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
        human()
        human(next_move())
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
    code = emit(status, body_out)
    # PR10c local truth (same law run_generate carries for the --go path).
    if code == 0:
        vcode = verify_cycle(cfg, body_out)
        if vcode is not None:
            code = vcode
    return code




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

    PR10c --quiet: the three answers ride as ONE parseable document
    {"health": ..., "cycle": ..., "queue": ...} (each the parsed answer, or the
    raw text when an answer is not JSON); the banners stay on stderr. The default
    path is unchanged: three verbatim emits with their banners.
    """
    code = 0
    docs: dict = {}

    def _doc(body: bytes):
        try:
            return json.loads(body.decode("utf-8", errors="replace"))
        except json.JSONDecodeError:
            return body.decode("utf-8", errors="replace")

    def _finish() -> int:
        if QUIET:
            # PR10d-4: the merged document keeps its shape (one document,
            # health/cycle/queue) but rides the NDJSON format law: compact,
            # single-line, on stdout.
            emit_doc(docs)
        return code

    for label, path in (("health", "/v1/health"), ("cycle", "/v1/cycle")):
        try:
            status, body = request(cfg, "GET", path)
        except Transport as exc:
            return fail(f"transport ({label}): {exc} (is the plane up on {cfg['base_url']}?)")
        human(f"--- {label} (HTTP {status}) ---")   # banner: stdout, or stderr under quiet
        if QUIET:
            docs[label] = _doc(body)
        else:
            emit(status, body)
        if not (200 <= status < 300):
            code = 1
    try:
        status, body = request(cfg, "GET", "/v1/queue")
    except Transport as exc:
        return fail(f"transport (queue): {exc}")
    if args.all:
        human(f"--- queue (HTTP {status}) - FULL JOURNAL, verbatim ---")
        if QUIET:
            docs["queue"] = _doc(body)
        else:
            emit(status, body)
        if not (200 <= status < 300):
            code = 1
        return _finish()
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
        if QUIET:
            docs["queue"] = view
        human(f"--- queue (HTTP {status}) - LIVE rows only --all for the journal ---")
        if not QUIET:
            sys.stdout.write(json.dumps(view, indent=2, ensure_ascii=False) + "\n")
            sys.stdout.flush()
    else:
        human(f"--- queue (HTTP {status}) ---")
        if QUIET:
            docs["queue"] = _doc(body)
        else:
            emit(status, body)
        code = 1
    return _finish()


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
                  timeout=None, *, headers=None, limit=None) -> tuple[int, bytes]:
    """One HTTP call carrying RAW bytes (the uploads door's body law: one closed
    choice, no base64 envelope, no multipart restatement - routes.rs).

    PR12 adds two OPTIONAL keyword params for the geometry wall's capped head
    fetch: `headers` rides extra request headers (the Range leg), `limit` caps
    resp.read() so a big file never rides into RAM for a header question.
    Both default None = the original behaviour, byte-for-byte (every existing
    caller rides it unchanged)."""
    url = cfg["base_url"].rstrip("/") + path
    req = urllib.request.Request(url, data=data, method=method.upper())
    req.add_header("x-api-key", _require_key(cfg))
    for name, value in (headers or {}).items():
        req.add_header(name, value)
    if data is not None:
        req.add_header("Content-Type", "application/octet-stream")
    try:
        with urllib.request.urlopen(req, timeout=timeout or cfg.get("timeout_s", 60)) as resp:
            return resp.status, resp.read(limit) if limit is not None else resp.read()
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
    mirrors of uploads.rs check_name/check_subfolder/check_scoped_name fire first.
    The --kind vocabulary itself is argparse's: `choices=UPLOAD_KINDS` on the parser
    (the only home) refuses an unknown kind before this function ever runs, so no
    in-body kind check exists or is needed."""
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
        human("--- DRY-RUN: the request plan (nothing sent) ---")
        emit_doc({"method": "POST", "path": f"/v1/uploads?{query}",
                  "body": f"<raw bytes of {src.name}: {len(data)} bytes>"},
                 ascii_only=True)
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
    human(f"wrote {len(body)} bytes -> {out} (HTTP {status})")
    return 0


def cmd_mask(cfg: dict, args) -> int:
    """The mask buffer's doors (docs §4, PR12 leg C + PR14): set | list | get |
    paint. Masks are not queue rows: no --go chaining rides them (a slot write is
    not a drain unit - the queue door resolves the row's slot form when it queues)."""
    if args.what == "set":
        return cmd_mask_set(cfg, args)
    if args.what == "list":
        return cmd_mask_list(cfg, args)
    if args.what == "paint":
        return cmd_mask_paint(cfg, args)
    return cmd_mask_get(cfg, args)


def cmd_mask_set(cfg: dict, args) -> int:
    """POST /v1/masks?lane=&slot= — the buffer's write door: raw PNG bytes in the
    body (the uploads door's OWN chain reused: the uploadSingleMiB cap, PNG-only,
    the canvas law - routes.rs masks_write). LOCAL walls first (rc 3, nothing
    sent): lane word, slot range, file exists/is-a-file, non-empty, PNG magic -
    grammar before existence, the house law. The answer carries the door's OWN
    resolved values {ok, lane, slot, placement, bytes, sha256} and rides emit()
    verbatim: slot is the RESOLVED one (absent --slot = the LOWEST FREE slot, else
    the OLDEST record's slot; a chosen occupied slot runs the live-row guard -
    409 maskSlotBusy while a queued/draining row references it - then replaces)."""
    problem = mask_lane_problem(args.lane)
    if problem:
        raise SystemExit(problem)
    if args.slot is not None:
        problem = mask_slot_problem(args.slot)
        if problem:
            raise SystemExit(problem)
    src = Path(args.file)
    if not src.is_file():
        raise SystemExit(f"{args.file}: not a file")
    data = src.read_bytes()
    if not data:
        raise SystemExit(f"{args.file}: the body must carry the raw mask PNG bytes "
                         "(the door refuses an empty body)")
    if not data.startswith(PNG_SIGNATURE):
        raise SystemExit(f"{args.file}: not a PNG - the mask buffer admits PNG only "
                         "(the uploads door's mask arm reused; a non-PNG body is 400 "
                         "bodyInvalid at the door)")
    params = {"lane": args.lane}
    if args.slot is not None:
        params["slot"] = str(args.slot)
    query = urllib.parse.urlencode(params)
    if args.dry_run:
        human("--- DRY-RUN: the request plan (nothing sent) ---")
        emit_doc({"method": "POST", "path": f"/v1/masks?{query}",
                  "body": f"<raw bytes of {src.name}: {len(data)} bytes>"},
                 ascii_only=True)
        return 0
    try:
        status, body = request_bytes(cfg, "POST", f"/v1/masks?{query}", data)
    except Transport as exc:
        return fail(f"transport: {exc}")
    return emit(status, body)


def cmd_mask_paint(cfg: dict, args) -> int:
    """POST /v1/masks/paint - the server-side brush mask painter (PR14): the
    closed JSON spec {lane, slot?, width, height, brush, rects?, strokes?, blur?,
    eraser?, eraseRects?, eraseStrokes?, base?, opacity?}
    rides VERBATIM (law 1: the script only parses it to check the walls - it
    never authors, templates or edits a field). LOCAL walls first (rc 3, nothing
    sent): the closed key set (unknown keys BY NAME), the lane/slot vocabularies,
    the canvas pair, the brush (size/type/width/height/ratio), the rects'
    containment, the strokes' bounds, the blur pair and the at-least-one law -
    grammar before the door. The work bound and the FIXED 4 MiB body cap ride the
    door (bodyInvalid / capExceeded, rc 1). The answer carries the door's OWN
    resolved values plus the RESOLVED spec: {ok, lane, slot, placement, bytes,
    sha256, paint} and rides emit() verbatim: slot is the RESOLVED one (absent =
    the LOWEST FREE slot, else the OLDEST record's slot; an occupied slot a LIVE
    row references answers 409 maskSlotBusy)."""
    spec = read_json_verbatim(args.spec, "spec")
    problem = mask_paint_problem(spec)
    if problem:
        raise SystemExit(problem)
    if args.dry_run:
        human("--- DRY-RUN: the request plan (nothing sent) ---")
        emit_doc({"method": "POST", "path": "/v1/masks/paint", "body": spec},
                 ascii_only=True)
        return 0
    try:
        status, resp = request(cfg, "POST", "/v1/masks/paint", body=spec)
    except Transport as exc:
        return fail(f"transport: {exc}")
    return emit(status, resp)


def color_paint_body(args) -> dict:
    """The body the `paint` verb sends (PR15 leg C). TWO forms, mutually exclusive:
    `--spec` rides the file's/literal's own JSON VERBATIM (law 1: the script only
    parses it to check the walls - it never authors, templates, reorders or
    defaults a field); `--source` + repeatable `--op` ASSEMBLES {source, colors}
    - the ops ride in call order, each parsed and checked but never edited. Every
    wall is LOCAL (rc 3, nothing sent)."""
    if args.spec is not None:
        if args.source is not None or args.op:
            raise SystemExit(
                "--spec and --source/--op are the two body forms and are MUTUALLY "
                "EXCLUSIVE: --spec @file.json (or a bare JSON literal) carries the "
                "WHOLE body {source, width?, height?, colors} verbatim, while "
                "--source + repeatable --op assembles it - pick ONE (mixing them "
                "would make the tool author the body)")
        body = read_json_verbatim(args.spec, "--spec")
        problem = color_paint_problem(body)
        if problem:
            raise SystemExit(problem)
        return body
    if args.source is None:
        if args.op:
            raise SystemExit(
                "--op wants --source: the body's source key is REQUIRED (an existing "
                "placement under the input root, deas-inputs/...) - or give the whole "
                "body with --spec @file.json")
        raise SystemExit(
            "paint wants EITHER --source <placement> + repeatable --op <op-json> (the "
            "tool assembles {source, colors:[...]}) OR --spec @file.json (the whole "
            "body {source, width?, height?, colors} rides verbatim)")
    source = args.source
    if not isinstance(source, str) or not source.strip():
        raise SystemExit(
            "--source is refused: an existing placement under the input root "
            "(deas-inputs/...) - a non-empty string")
    if not args.op:
        raise SystemExit(
            f"--source '{source}' wants at least one --op: the closed grammar is "
            "1..=20 ops per call, applied IN ORDER (later over earlier) - the owner's "
            "cap (or give the whole body with --spec @file.json)")
    ops = []
    for index, raw in enumerate(args.op):
        op = read_json_verbatim(raw, f"--op #{index + 1}")
        if not isinstance(op, dict):
            raise SystemExit(
                f"--op #{index + 1} must be a JSON object {{color, type?, shape?, "
                "size?, x, y, width?, height?, points?, opacity?, blur?}}, got "
                f"{type(op).__name__}")
        ops.append(op)
    body = {"source": source, "colors": ops}
    problem = color_paint_problem(body)
    if problem:
        raise SystemExit(problem)
    return body


def cmd_paint(cfg: dict, args) -> int:
    """POST /v1/images/paint - the COLOUR painter (PR15 leg C): the server-side
    rasterizer composites the agent's colour ops over an EXISTING input image and
    writes a NEW image (no model, no card, no cycle). The body rides VERBATIM
    (law 1: the script only parses it to check the walls - it never authors,
    templates, reorders or defaults a field). LOCAL walls first (rc 3, nothing
    sent): the mode law (exactly one of --source+--op / --spec), the closed key
    sets (unknown keys BY NAME), the source's non-empty law, the 1..=20 op cap,
    and EVERY per-op law the door's validate() enforces - plus the three DROP
    laws the live drive taught (width/height under round/line, shape under
    round/ellipse/glow, size beside both axes). The plan echo names each op's
    resolved ANCHOR (top-left / centre / inert - it means a different thing by
    type) and which key feeds each extent axis. The work bound (2^28), the FIXED
    2 MiB cap, the source wall (existence / png|webp / the canvas law / the
    width-height-EQUALS geometry wall) and the shelf law ride the DOOR. The
    answer carries the door's OWN resolved values plus the RESOLVED spec:
    {ok, placement, sha256, bytes, width, height, colors} - the placement IS the
    content address (deas-inputs/paints/<sha256>.png), already an input (no
    promote needed), so the low-denoise inpaint consumes it directly."""
    body = color_paint_body(args)
    for line in color_paint_plan(body):
        human(line)
    if args.dry_run:
        human("--- DRY-RUN: the request plan (nothing sent) ---")
        emit_doc({"method": "POST", "path": "/v1/images/paint", "body": body},
                 ascii_only=True)
        return 0
    try:
        status, resp = request(cfg, "POST", "/v1/images/paint", body=body)
    except Transport as exc:
        return fail(f"transport: {exc}")
    return emit(status, resp)


def cmd_mask_list(cfg: dict, args) -> int:
    """GET /v1/masks[?lane=] — the full buffer table, FREE SLOTS INCLUDED (the cap
    IS the slot count, never truncated like the listings). The human channel renders
    the table readably (one block per lane; held rows carry the record's own
    fields); --quiet carries the answer as ONE compact document - the table IS the
    payload, nothing is derived. A non-2xx answer emits verbatim (rc 1, the
    taxonomy rides the body); a 2xx body that is not the table shape also emits
    verbatim rather than guessing."""
    if args.lane is not None:
        problem = mask_lane_problem(args.lane)
        if problem:
            raise SystemExit(f"--lane {problem}")
    path = "/v1/masks"
    if args.lane is not None:
        path += "?lane=" + urllib.parse.quote(args.lane, safe="")
    try:
        status, body = request(cfg, "GET", path)
    except Transport as exc:
        return fail(f"transport: {exc}")
    if not (200 <= status < 300) or QUIET:
        # a refusal rides verbatim (rc 1); the quiet path rides the answer as one
        # compact document (the NDJSON law).
        return emit(status, body)
    try:
        parsed = json.loads(body)
    except json.JSONDecodeError:
        return emit(status, body)
    rows = parsed.get("rows") if isinstance(parsed, dict) else None
    if not isinstance(rows, list) or not rows:
        return emit(status, body)
    lanes_word = "|".join(MASK_LANES)
    human(f"mask buffer - the full table: {len(rows)} slots, {MASK_SLOTS_PER_LANE} "
          f"per lane ({lanes_word}), free slots included - the cap IS the slot "
          "count")
    held = 0
    lane = None
    for row in rows:
        if not isinstance(row, dict):
            continue
        if row.get("lane") != lane:
            lane = row.get("lane")
            human()
            human(f"lane '{lane}':")
        slot = row.get("slot")
        if row.get("state") == "held":
            held += 1
            sha = row.get("sha256")
            sha12 = sha[:12] if isinstance(sha, str) and len(sha) >= 12 else sha
            human(f"  slot {slot!s:>2}  held   {row.get('placement', '?')}  "
                  f"{row.get('bytes', '?')} B  sha256 {sha12}  "
                  f"created {row.get('createdAt', '?')}  last used by "
                  f"{row.get('lastUsedBy', '?')}")
        else:
            human(f"  slot {slot!s:>2}  {row.get('state', '?')}")
    human()
    human(f"{held}/{len(rows)} slots held - reference a held slot as "
          "mask:<lane>/<slot> from a row's inputMask (the queue door resolves it "
          "server-side)")
    return 0


def cmd_mask_get(cfg: dict, args) -> int:
    """GET /v1/masks/{lane}/{slot} — one slot's bytes, the house byte-door law:
    --out REQUIRED (never silent binary to stdout), a non-2xx answer emits verbatim
    (a free slot or a swept-away file is 404 routeNotFound - the swept hint names
    the .bench law; the cap bite is the 409 capExceeded restate - both rc 1 with
    the taxonomy in the body). --range rides a `bytes=START-END` header (the door
    supports Range: 206 partial, 416 unsatisfiable - the LOCAL wall only refuses
    the MALFORMED grammar, rc 3, nothing sent)."""
    problem = mask_lane_problem(args.lane)
    if problem:
        raise SystemExit(problem)
    problem = mask_slot_problem(args.slot)
    if problem:
        raise SystemExit(problem)
    headers = {}
    if args.range:
        spec = args.range[6:] if args.range.startswith("bytes=") else args.range
        match = re.fullmatch(r"(\d+)-(\d+)", spec)
        if not match or int(match.group(1)) > int(match.group(2)):
            raise SystemExit(f"--range '{args.range}' is not a byte range: the grammar "
                             "is START-END (e.g. 0-65535; a 'bytes=' prefix is "
                             "optional), decimal integers, START <= END")
        headers["Range"] = f"bytes={match.group(1)}-{match.group(2)}"
    path = f"/v1/masks/{args.lane}/{args.slot}"
    try:
        status, body = request_bytes(cfg, "GET", path, None, headers=headers)
    except Transport as exc:
        return fail(f"transport: {exc}")
    if not (200 <= status < 300):
        return emit(status, body)
    out = Path(args.out)
    if str(out.parent) != ".":
        out.parent.mkdir(parents=True, exist_ok=True)
    out.write_bytes(body)
    human(f"wrote {len(body)} bytes -> {out} (HTTP {status})")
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
            human("--- DRY-RUN: the request plan (nothing sent) ---")
            emit_doc({"method": "POST",
                      "path": f"/v1/refmods/{refmod_id}/cancel",
                      "body": {},
                      "effect": "the RefMod cancel leg - the promptId names "
                               "the export to cancel"}, ascii_only=True)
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
        human("--- DRY-RUN: exact request body (would POST /v1/refmods) ---")
        emit_doc(body)
        human()
        for level, text in walls:
            human(f"  [{level}] {text}")
        if not walls:
            human("  [ok] description length + conceptType walls hold (jobs_refmod "
                  "text cap / CONCEPTS); no other wall binds this body shape")
        human()
        human("dry-run only: nothing was posted.")
        # PR10c: the wall mirror refusing the body is a LOCAL refusal - exit 3.
        return 3 if any(level == "FAIL" for level, _ in walls) else 0
    for level, text in walls:
        if level == "FAIL":
            print(f"  [{level}] {text}", file=sys.stderr)
    if any(level == "FAIL" for level, _ in walls):
        return 3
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
            human("--- DRY-RUN: exact request body (would POST /v1/videos/prepare) ---")
            emit_doc({"file": args.file}, ascii_only=True)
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
                human("--- DRY-RUN: the video story plan (nothing sent) ---")
                emit_doc({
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
                })
                human()
                human(f"story grammar checked at submit: {len(steps)} step(s); "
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
            human(f"prepared: {src.name} -> {placement} -> sourceId {source_id}")
        else:
            source_id = args.source_id
        body = {"session": args.session, "sourceId": source_id,
                "steps": steps, "base": base}
        problems = story_problems(body)
        for problem in problems:
            print(f"  [FAIL] {problem}", file=sys.stderr)
        if problems:
            # PR10c: the story grammar mirror refusing the body is a LOCAL refusal
            # (nothing was sent) - exit 3, never the door-refusal 1.
            return 3
        if args.dry_run:
            human("--- DRY-RUN: exact request body (would POST /v1/videos/story) ---")
            emit_doc(body)
            human()
            human(f"story grammar checked: {len(steps)} step(s), closed step keys "
                  + ", ".join(STORY_STEP_KEYS))
            human("dry-run only: nothing was queued.")
            return 0
        try:
            status, resp = request(cfg, "POST", "/v1/videos/story", body=body)
        except Transport as exc:
            return fail(f"transport: {exc}")
        code = emit(status, resp)
        if code == 0:
            human()
            human(next_move())
            if args.go:
                if args.no_join:
                    human()
                    human("note: --no-join is recorded, but it cannot do what it "
                          "says - the engine auto-joins a COMPLETE story at the end "
                          "of its own drain; only an incomplete story (a segment "
                          "that failed or never rendered) carries no join row")
                human()
                human('--- GO: the ONE blocking POST /v1/generate {"wait":"cycle"} ---')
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
            human("--- DRY-RUN: exact request body (would POST /v1/videos/join) ---")
            emit_doc(body)
            return 0
        try:
            status, resp = request(cfg, "POST", "/v1/videos/join", body=body)
        except Transport as exc:
            return fail(f"transport: {exc}")
        code = emit(status, resp)
        if code == 0:
            human()
            human(next_move())
            if args.go:
                human()
                human('--- GO: the ONE blocking POST /v1/generate {"wait":"cycle"} ---')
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
    human("operator-class doors - the kit will NOT send these blind. Read the door's "
          "purpose in GET /v1/routes first:")
    for door, note in OPERATOR_DOORS:
        human(f"  {door}  -  {note}")
    human()
    human("bench doors: NEVER - a bench sweep MOVES every file under its root "
          "(hazard: un-benching is an owner action, there is no door back).")
    human()
    human("REFUSED: no operator door was sent.")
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
            # PR10c: the sheet-value mirror refusing the block is a LOCAL refusal
            # (nothing was sent) - exit 3.
            return 3
        body = {"confirm": True, "key": args.key, "dials": dials}
        snapshot.write_text(json.dumps(body, indent=2, ensure_ascii=False), encoding="utf-8")
        human(f"staged (NOT sent): {snapshot}")
        emit_doc(body)
        human("restore sends it: python tools/deas_call.py defaults restore "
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
        # PR10c: the posture refusal is LOCAL - nothing was sent (the write is the
        # point of this door and it never fired) - exit 3.
        sys.stderr.write(
            f"REFUSED: the cycle is '{cycle}' (GET /v1/health), not idle. Defaults "
            "writes answer 409 CYCLE_IN_FLIGHT mid-cycle (docs 2) — wait for the "
            "cycle to end, then restore again.\n")
        return 3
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
               "verbatim; exit law (PR10c): 0=success, 1=the DOOR refused (HTTP error "
               "body carries the reason), 2=transport/timeout/operator-refusal/usage, "
               "3=LOCAL pre-flight refusal (wall/config/missing file - nothing sent). "
               "--quiet (every subcommand) keeps stdout JSON-only.")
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
    gen.add_argument("--verify", action="store_true",
                     help="spell out the PR10c local-truth check explicitly: after the "
                          "cycle answer, every output filename the answer names is "
                          "stat-ed under CONFIG output_root (a miss exits 3). The check "
                          "runs AUTOMATICALLY whenever output_root is set; with no "
                          "output_root the verify line prints 'skipped' and the exit "
                          "code is unchanged. No bytes are downloaded.")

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

    mask = sub.add_parser("mask", help="the mask buffer (10 slots per lane, docs §4): "
                                       "set | list | get | paint")
    msub = mask.add_subparsers(dest="what", required=True)
    mset = msub.add_parser("set", help="POST /v1/masks: place a local PNG (raw bytes; "
                                       "the uploads door's own chain)")
    mset.add_argument("file", help="the local PNG whose bytes ride raw (PNG-only: the "
                                   "door's own sniffer answers bodyInvalid otherwise)")
    mset.add_argument("--lane", required=True,
                      help="inpaint | regional (the closed pair, case-sensitive)")
    mset.add_argument("--slot", type=int,
                      help="1..10 (absent = the LOWEST FREE slot of the lane, else "
                           "the OLDEST record's slot - the ledger's own law)")
    mset.add_argument("--dry-run", action="store_true",
                      help="print the request plan without sending")
    mpaint = msub.add_parser("paint", help="POST /v1/masks/paint: the server-side brush "
                                           "rasterizer (the closed JSON spec rides verbatim)")
    mpaint.add_argument("spec",
                        help="the paint spec: a JSON object literal or @file.json "
                             "({lane, slot?, width, height, brush{type?, size, width?, "
                             "height?, ratio?}, rects?, strokes?, blur?, eraser?, "
                             "eraseRects?, eraseStrokes?, base?, opacity?}) - the walls "
                             "mirror the door's grammar locally (rc 3, nothing sent)")
    mpaint.add_argument("--dry-run", action="store_true",
                        help="print the request plan without sending")
    mlist = msub.add_parser("list", help="GET /v1/masks: the full buffer table, FREE "
                                         "SLOTS INCLUDED (the cap IS the slot count)")
    mlist.add_argument("--lane", help="one lane word (absent = both lanes)")
    mget = msub.add_parser("get", help="GET /v1/masks/{lane}/{slot}: one slot's bytes "
                                       "to --out (never binary to stdout)")
    mget.add_argument("lane", help="inpaint | regional")
    mget.add_argument("slot", type=int, help="1..10")
    mget.add_argument("--out", required=True,
                      help="the local file the bytes land in (the house byte-door "
                           "law: --out is REQUIRED, stdout never carries binary)")
    mget.add_argument("--range",
                      help="byte range START-END (e.g. 0-65535; a 'bytes=' prefix is "
                           "optional - the door supports Range: 206 partial, 416 "
                           "unsatisfiable)")

    paint = sub.add_parser("paint",
                          help="POST /v1/images/paint: the COLOUR painter - composite "
                               "agent-chosen colours over an existing input image "
                               "(no model, no card, no cycle; the painted placement is "
                               "already an input)")
    paint.add_argument("--source",
                      help="the placement the ops paint over (an existing "
                           "deas-inputs/... name; op mode - the canvas IS the "
                           "source's own pixel size unless width/height EQUAL it)")
    paint.add_argument("--op", action="append", metavar="OP-JSON",
                      help="one colour op as a JSON object literal or @file "
                           "{color, type?, shape?, size?, x, y, width?, height?, "
                           "points?, opacity?, blur?} - REPEATABLE, applied IN ORDER "
                           "(later over earlier); the grammar is the door's exactly "
                           "(type round|rect|ellipse|line|glow|shade - no aliases)")
    paint.add_argument("--spec",
                      help="@file.json or a bare JSON literal: the WHOLE body "
                           "{source, width?, height?, colors[1..=20]} rides VERBATIM "
                           "(mutually exclusive with --source/--op)")
    paint.add_argument("--dry-run", action="store_true",
                      help="print the request plan without sending")

    undo = sub.add_parser("undo",
                          help="DELETE a STILL-QUEUED row (GET /v1/queue check, then "
                               "DELETE; refuses anything else)")
    undo.add_argument("row")

    sub.add_parser("operator",
                   help="the operator-class door list - PRINTS it and REFUSES "
                        "(the kit never sends these blind)")
    _global_flags_everywhere(parser)
    return parser


def _global_flags_everywhere(parser: argparse.ArgumentParser) -> None:
    """PR10c: --quiet is a GLOBAL flag - it rides EVERY subcommand, at every
    nesting level (argparse binds options to the parser the flag follows, so a
    top-level-only --quiet would be 'unrecognized' after the subcommand word).
    One recursive walk adds it everywhere; main() reads args.quiet once.
    PR12: --no-geometry-check rides the SAME walk - the same convention, the same
    SUPPRESS law (a subparser's own default would overwrite the top-level value)."""
    parser.add_argument("--quiet", action="store_true", default=argparse.SUPPRESS,
                        help="machine mode: stdout carries ONLY the machine payload(s) "
                             "(the row JSON of a dry-run, the server answer JSON); "
                             "banners, wall-check notes, the drain reminder and the "
                             "verify line go to stderr. Errors are never suppressed.")
    parser.add_argument("--no-geometry-check", action="store_true",
                        default=argparse.SUPPRESS,
                        help="skip the PR12 mask-vs-input geometry wall for this run "
                             "(the CONFIG geometry_check key, default true, is the "
                             "permanent switch; a skipped wall never changes an exit "
                             "code, a refused one exits 3)")
    # default=SUPPRESS is the argparse law for a flag that rides every level: a
    # subparser's OWN default would OVERWRITE the top-level value on `--quiet
    # status` (subparsers re-parse into the same namespace). Suppressed, each
    # level only writes the attribute when the flag is actually present; main()
    # reads it with getattr(args, "quiet", False).
    for action in parser._actions:
        if isinstance(action, argparse._SubParsersAction):
            for subparser in action.choices.values():
                _global_flags_everywhere(subparser)


def _fold_refusal(exc: SystemExit) -> int:
    """THE EXIT-CODE BOUNDARY (PR10c). A SystemExit whose code is a STRING is
    one of this tool's own refusals (config, grammar, wall, missing file/flag):
    the message rides stderr and the code is the LOCAL pre-flight 3 - nothing
    was ever sent. Integer codes pass through unchanged (argparse usage 2,
    transport 2, operator refusals 2); an integer 1 that reaches here is also a
    local refusal -> 3 (the door's own refusals never raise SystemExit - they
    RETURN 1 from emit())."""
    code = exc.code
    if code is None:
        return 0
    if isinstance(code, str):
        sys.stderr.write(code + "\n")
        return 3
    return 3 if code == 1 else int(code)


def main(argv: list[str] | None = None) -> int:
    _out()
    global QUIET
    try:
        # PR10d: the config load folds at the SAME boundary as the dispatch -
        # load_config runs before argparse, and an escaped string-SystemExit
        # (bad config JSON, fixed above) would surface as CLI exit 1, colliding
        # with the door-refusal class.
        cfg = load_config()
    except SystemExit as exc:
        return _fold_refusal(exc)
    args = build_parser().parse_args(argv)
    QUIET = bool(getattr(args, "quiet", False))
    try:
        return _dispatch(cfg, args)
    except SystemExit as exc:
        return _fold_refusal(exc)


def _dispatch(cfg: dict, args) -> int:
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
    if args.command == "mask":
        return cmd_mask(cfg, args)
    if args.command == "paint":
        return cmd_paint(cfg, args)
    if args.command == "undo":
        return cmd_undo(cfg, args)
    if args.command == "operator":
        return cmd_operator(cfg, args)
    raise SystemExit(f"unknown subcommand: {args.command}")


if __name__ == "__main__":
    sys.exit(main())
