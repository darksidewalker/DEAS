#!/usr/bin/env python3
"""deas_battery.py - the live API map-and-test battery for DEAS 0.4.2+.

Runs the SAFE surface of the Agent API against a live plane and records, per door:
what it answers, what it refuses, and which grammar the refusals reveal. Zero-cost
by construction: every row this battery queues is deleted (and the delete VERIFIED,
T4) before any cycle, no generate call is ever made, and the dangerous doors
(bench, free, stop, sever, refmod creation, heavy scans) are never touched - they
are listed as SKIPPED with the reason.

Usage:  python tools/deas_battery.py [--log PATH]
Config: the kit's own config law (N9): DEAS_KIT_CONFIG when set, else
        tools/deas_kit.json - loaded through deas_kit.load_config, so the
        placeholder-key refusal (T17) and a missing file are handled there. T16: the BOX FACTS the probes
need (the round-trip input placement, the dial-rack names, the probe output
prefixes) live in the optional "battery" block of that config. The probe model
handles ship as NO code default: the alias law (bat_handle) resolves them from
the config's "models" map (alias -> 12-hex handle; the battery block overrides
any of them) - a handle is content identity (the 12-hex sha256 prefix of the file), so it never moves while the bytes are the same; if a seat refuses, GET /v1/models lists what the shelf actually holds.

Material artifacts, honestly (T16): the uploaded 8x8 test image STAYS on the input
plane (there is no single-file input delete door - the bench sweeps are owner-only
hazards); its placement is printed. The promote probe's copied input likewise has
no delete door and the probe SKIPs its cleanup step with that reason.
"""
from __future__ import annotations

import json
import os
import re
import sys
import time
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path

HERE = Path(__file__).resolve().parent
_CFG = None
RESULTS: list[tuple[str, str, str]] = []  # (door, verdict, note)
REAL_INPUT = os.environ.get("DEAS_BATTERY_INPUT") or ""  # placement name; resolved at start if empty
# m9 (PRF2-C): "zero-cost by construction" assumed no concurrent cycle - the queue
# door is NOT cycle-guarded, so an owner cycle running beside the battery would
# DRAIN the probe rows (rendering them = real VRAM cost) before delete_verified
# lands. ONE GET /v1/cycle at start decides; phase != idle -> every queueing probe
# SKIPs instead. Resolved once in main(), read by the gate below.
CYCLE_IDLE = False
CYCLE_PHASE = "unresolved"

# T16 + the scrub: the box facts. The probe handles ship as NO code default - the
# alias law (bat_handle) resolves them from the config's "models" map, and the
# config's "battery" block overrides any of them. Nothing here is a law: a handle is
# content identity (unchanged by scans, only by different bytes in the file) and stays
# valid while that file is on the shelf; placements change when the input shelf changes.
BATTERY_DEFAULTS = {
    "anima_handle": None,
    "sdxl_handle": None,
    "krea2_handle": None,
    "qwen21_handle": None,
    "moss_handle": None,
    "h3_handle": None,
    "yue2_handle": None,
    # the h3 round-trip row's input placement (a placed image on THIS box):
    "h3_input_placement": "",  # empty = reuse the auto-resolved first image on the shelf,
    # the i2i/grammar probes' input placement: empty = auto-resolve the first
    # image on the shelf (or DEAS_BATTERY_INPUT wins over everything):
    "input_placement": "",
    # the dial-rack names the combination-law probes ride:
    "rack_dial": "dials/h3_evil_dread.safetensors",
    "curve_dial": "dials/h3_motion.safetensors",
    # output prefixes (the server appends -NNNNNN; the rows never render):
    "probe_prefix": "battery-probe",
    "roundtrip_prefix": "battery-rt",
    # the house dialmake model (the d1f2cfd subjects probe): a box fact like the
    # handles - a library name, valid while that file is on the shelf; override in the
    # config battery block.
    "dialmake_model": ("Minimax\\dasiwa_minimax_h3_ref2va_v5xs_pruned_graviton_turbo"
                       "_int8_row-wise_convrot_runtime_mixed.safetensors"),
}


def cfg() -> dict:
    global _CFG
    if _CFG is None:
        # N9: the battery rides the kit's own config law - DEAS_KIT_CONFIG
        # respected, placeholder-key refusal (T17) and the missing-file exit come
        # from deas_kit.load_config instead of a bare read of one path.
        import deas_kit
        _CFG = deas_kit.load_config()
    return _CFG


# The alias law's hex gate (the same law deas_call.py's resolve_model carries):
# a probe handle is a 12-lowercase-hex handle from the config's "models" map.
HEX12 = re.compile(r"[0-9a-f]{12}")


def _usable(value) -> bool:
    """A FILLED value: a non-empty string that is not a template placeholder."""
    return isinstance(value, str) and value.strip() and not value.startswith("<")


def bat_handle(alias: str) -> str:
    """The alias law at the battery: alias -> 12-hex handle from the config's
    "models" map (deas_kit.json). Anything else is a hard refusal naming the fix
    - never a guess, never a silent passthrough."""
    entry = (cfg().get("models") or {}).get(alias)
    if isinstance(entry, dict):
        entry = entry.get("handle")
    if isinstance(entry, str) and HEX12.fullmatch(entry):
        return entry
    raise SystemExit(
        f'"{alias}" is not a 12-hex model handle and the config carries no models.'
        f'"{alias}" alias - list handles with GET /v1/models, then either paste a '
        f'handle or add the alias to your local deas_kit.json '
        f'("models": {{"{alias}": "<handle>"}})')


def bat(key: str):
    """A box fact: the config's battery block wins. An unfilled *_handle seat then
    rides the alias law (the config's "models" map) - never a code-default handle."""
    block = cfg().get("battery") or {}
    value = block.get(key)
    if key.endswith("_handle"):
        if not _usable(value):
            value = bat_handle(key[: -len("_handle")])
        return value
    if value is None:
        value = BATTERY_DEFAULTS[key]
    return value


def call(method: str, path: str, body=None, timeout: int = 30, key: bool = True):
    """One call; returns (status, parsed-or-text body). Never raises on HTTP errors."""
    c = cfg()
    url = c["base_url"].rstrip("/") + path
    data = json.dumps(body).encode() if body is not None else None
    req = urllib.request.Request(url, data=data, method=method)
    if key:
        req.add_header("x-api-key", c.get("api_key", ""))
    if data is not None:
        req.add_header("Content-Type", "application/json")
    try:
        with urllib.request.urlopen(req, timeout=timeout) as resp:
            raw = resp.read()
            try:
                return resp.status, json.loads(raw)
            except (json.JSONDecodeError, ValueError):
                return resp.status, f"<{len(raw)} binary bytes>"
    except urllib.error.HTTPError as exc:
        raw = exc.read()
        try:
            return exc.code, json.loads(raw)
        except (json.JSONDecodeError, ValueError):
            return exc.code, f"<{len(raw)} bytes> " + raw[:120].decode("utf-8", "replace")
    except Exception as exc:  # transport
        return -1, f"{type(exc).__name__}: {exc}"


def rec(door: str, verdict: str, note: str = ""):
    RESULTS.append((door, verdict, note))
    print(f"[{verdict:>4}] {door}  {note[:110]}")


def cycle_gate(door: str) -> bool:
    """m9: never queue a probe row beside a live cycle. The queue door is not
    cycle-guarded (docs 2), so a row queued while an owner cycle drains WOULD
    render - the battery's zero-cost promise breaks silently. phase != idle (or
    unreadable) -> the probe SKIPs with the reason, never queues."""
    if CYCLE_IDLE:
        return True
    rec(door, "SKIP",
        f"GET /v1/cycle phase '{CYCLE_PHASE}' != idle - the battery never queues "
        "probe rows into a live cycle (the queue door is NOT cycle-guarded; a drain "
        "would render them); re-run when the cycle is idle")
    return False


def hint_of(body) -> str:
    if isinstance(body, dict):
        return str(body.get("hint") or body.get("error") or body.get("reason") or "")
    return str(body)


def delete_verified(rid: str) -> tuple[bool, str]:
    """T4: a queued probe row's DELETE is VERIFIED - a failed delete is reported
    with the FULL row id so a leftover renderable row can be removed by hand."""
    status, resp = call("DELETE", f"/v1/queue/{urllib.parse.quote(rid)}")
    if status == 200:
        return True, f"{status}"
    return False, f"DELETE answered {status} {str(resp)[:70]} - LEFTOVER ROW {rid}"


# ---------------------------------------------------------------- read doors
def phase_reads():
    for name, path in [
        ("health", "/v1/health"), ("status", "/v1/status"), ("routes", "/v1/routes"),
        ("errors", "/v1/errors"), ("families", "/v1/families"), ("models", "/v1/models"),
        ("models/status", "/v1/models/status"), ("defaults", "/v1/defaults"),
        ("queue", "/v1/queue"), ("inputs", "/v1/inputs"), ("outputs", "/v1/outputs"),
        ("cycle", "/v1/cycle"), ("resume", "/v1/resume"), ("jobs", "/v1/jobs"),
        ("history", "/v1/history"), ("scan", "/v1/scan"),
    ]:
        status, body = call("GET", path)
        if status == 200:
            extra = ""
            if isinstance(body, dict):
                for key in ("count", "version", "state", "phase", "cycle"):
                    if key in body:
                        extra = f"{key}={body[key]}"
                        break
            rec(f"GET {name}", "PASS", f"200 {extra}")
        else:
            rec(f"GET {name}", "FAIL", f"{status} {str(body)[:80]}")

    # openapi: shape check
    status, body = call("GET", "/v1/openapi.json")
    if status == 200 and isinstance(body, dict):
        paths = body.get("paths", {})
        rec("GET openapi.json", "PASS", f"openapi {body.get('openapi')}, {len(paths)} paths")
    else:
        rec("GET openapi.json", "FAIL", f"{status}")

    # models filter + resolve
    status, body = call("GET", "/v1/models?q=audio_vae")
    n = len(body.get("models", body.get("rows", []))) if isinstance(body, dict) else -1
    rec("GET models?q=audio_vae", "PASS" if status == 200 and n > 0 else "FAIL", f"{n} rows")
    for label, query, want in [
        ("resolve handle", bat("h3_handle"), "identity"),
        ("resolve unknown", "ffffffffffff", "empty/scan"),
    ]:
        status, body = call("GET", f"/v1/resolve/{query}")
        rec(f"GET {label}", "PASS" if status == 200 else "FAIL", f"{status} {str(body)[:70]}")

    # sessions + job detail: malformed/unknown ids
    status, body = call("GET", "/v1/sessions/_imports")
    rec("GET sessions reserved id", "PASS" if status == 400 else "FAIL",
        f"{status} {hint_of(body)[:60]}")
    status, body = call("GET", "/v1/sessions/" + urllib.parse.quote("a b/c"))
    rec("GET sessions slash id (route law)", "PASS" if status in (400, 404) else "FAIL",
        f"{status} {hint_of(body)[:60]}")
    status, body = call("GET", "/v1/jobs/00000000-0000-0000-0000-000000000000")
    rec("GET jobs unknown", "PASS" if status in (404, 503) else "FAIL",
        f"{status} {hint_of(body)[:60]}")
    status, body = call("GET", "/v1/outputs/00000000-0000-0000-0000/0")
    rec("GET output unknown", "PASS" if status in (404, 503) else "FAIL",
        f"{status} {hint_of(body)[:60]}")


# ------------------------------------------------------- row grammar refusals
def refusal(name: str, method: str, path: str, body, want_words: tuple = ()):
    status, resp = call(method, path, body)
    # M5: a refusal probe that UNEXPECTEDLY answers 200/201 has queued a row - on a
    # drifted plane that row is renderable and would fire on the next cycle. The
    # T4 law applies here like everywhere else: delete + VERIFY, and record FAIL
    # naming the FULL row id when the delete fails.
    if status in (200, 201) and isinstance(resp, dict) and resp.get("id"):
        ok, note = delete_verified(resp["id"])
        rec(f"door {name}", "FAIL",
            f"UNEXPECTED QUEUE {resp['id']}: probe expected a refusal - {note}"
            if not ok else
            f"UNEXPECTED QUEUE: probe expected a refusal; row queued then "
            f"deleted+verified ({resp['id']}) - the plane's grammar has drifted")
        return
    hint = hint_of(resp)
    ok = status in (400, 422) and (not want_words or any(w in hint for w in want_words))
    rec(f"door {name}", "PASS" if ok else "FAIL",
        f"{status} {str(resp.get('error') if isinstance(resp, dict) else resp)[:40]} | {hint[:70]}")


def queued_rtx(name: str, body):
    """An ACCEPTANCE probe (owner ruling 2026-12-13: rtxPost rides any image row):
    the row queues, then the delete is VERIFIED (T4) - a failed delete FAILs and
    names the row."""
    if not cycle_gate(f"door {name}"):
        return
    status, resp = call("POST", "/v1/queue", body)
    rid = resp.get("id") if isinstance(resp, dict) else None
    if status in (200, 201) and rid:
        ok, note = delete_verified(rid)
        rec(f"door {name}", "PASS" if ok else "FAIL",
            f"{status} queued {rid}, deleted+verified" if ok else note)
    else:
        rec(f"door {name}", "FAIL", f"{status} {hint_of(resp)[:70]}")


def leg_refusal_probe(name: str, body):
    """W1 addition (ada732e): a row carrying BOTH rtxPost and a canvas-reshaping
    leg (refine / inputResize / inpaintCrop / latentUpscale scale!=1) REFUSES BY
    NAME with the shared leg-law words. Zero-cost: on a plane whose build PREDATES
    W1 the leg law is not live and the row QUEUES - then the delete runs (verified,
    T4) and the probe SKIPs honestly instead of false-FAILing."""
    if not cycle_gate(f"door {name}"):
        return
    status, resp = call("POST", "/v1/queue", body)
    hint = hint_of(resp)
    if status in (400, 422):
        ok = ("Invalid rtxPost" in hint and "cannot yet measure" in hint
              and "run rtxPost alone on a plain row" in hint)
        rec(f"door {name}", "PASS" if ok else "FAIL",
            f"{status} {str(resp.get('error') if isinstance(resp, dict) else resp)[:40]}"
            + (" | leg-law words matched" if ok else f" | UNEXPECTED words | {hint[:90]}"))
    elif status in (200, 201) and isinstance(resp, dict) and resp.get("id"):
        rid = resp["id"]
        ok, note = delete_verified(rid)
        rec(f"door {name}", "SKIP" if ok else "FAIL",
            (f"plane build predates W1 (ada732e): the leg law is not live, the row "
             f"queued and was deleted ({rid})" if ok else note))
    else:
        rec(f"door {name}", "FAIL", f"{status} {hint[:90]}")


def phase_grammar():
    base = {"model": bat("anima_handle"), "mode": "t2i", "positivePrompt": "battery probe",
            "outputPrefix": bat("probe_prefix")}

    def row(**extra):
        r = dict(base)
        r.update(extra)
        return r

    refusal("t2i forbids inputImage", "POST", "/v1/queue",
            row(inputImage=REAL_INPUT), ("inputImage",))
    refusal("i2i requires denoise", "POST", "/v1/queue",
            {"model": bat("anima_handle"), "mode": "i2i", "positivePrompt": "p",
             "outputPrefix": bat("probe_prefix"), "inputImage": REAL_INPUT},
            ("denoise",))
    refusal("unknown mode word", "POST", "/v1/queue", row(mode="tt2i"), ("vocabulary",))
    refusal("unknown top-level key", "POST", "/v1/queue", row(grain="extra"), ("not an intent key",))
    # T12: the old ("") expectation was VACUOUS ("" is in every hint). The measured
    # door words name the foreign key and the closed dial set.
    refusal("unknown dial key", "POST", "/v1/queue",
            row(dials={"width": 512, "grain": 1}),
            ("unknown field", "closed dial names"))
    refusal("imageCompression out of range", "POST", "/v1/queue",
            row(imageCompression=200), ("0..=100",))
    # Owner ruling 2026-12-13: rtxPost is legal for ANY image family and any image mode —
    # the two probes below WERE refusals (mode wall / pairing) and are now ACCEPTANCE
    # probes: the row queues, then is deleted (this battery is queue-only). The
    # PASS/SKIP counts shift by design. The shape refusal stays.
    queued_rtx("anima t2i carries rtxPost (mode wall gone)",
               row(rtxPost={"denoise": "Ultra"}))
    queued_rtx("anima i2i carries rtxPost (pairing law gone)",
               {"model": bat("anima_handle"), "mode": "i2i", "positivePrompt": "p",
                "outputPrefix": bat("probe_prefix"), "inputImage": REAL_INPUT,
                "dials": {"denoise": 0.99}, "rtxPost": {"denoise": "Ultra"}})
    # W1 addition (ada732e): the rtxPost+refine pairing now refuses BY NAME with
    # the shared leg-law words (mode 'refine' so the refine key itself is legal -
    # the refusal must be the LEG law, not the mode wall). Queue-only; on a
    # pre-W1 plane the row queues and is deleted (T4), recorded as SKIP.
    leg_refusal_probe("rtxPost+refine refuses by name (W1 leg law)",
                      row(mode="refine",
                          refine={"width": 512, "height": 512, "denoise": 0.5},
                          rtxPost={"denoise": "Ultra"}))
    refusal("rtxPost off shape", "POST", "/v1/queue",
            {"model": bat("h3_handle"), "family": "minimax-h3", "mode": "i2i",
             "positivePrompt": "p", "outputPrefix": bat("probe_prefix"),
             "inputImage": REAL_INPUT,
             "h3Edit": {"shiftVideo": 10, "shiftAudio": 3},
             "dials": {"denoise": 0.99}, "rtxPost": {"denoise": "Best"}},
            ("Invalid rtxPost",))
    refusal("refmods without the switch", "POST", "/v1/queue",
            {"model": bat("h3_handle"), "family": "minimax-h3", "mode": "i2i",
             "positivePrompt": "p", "outputPrefix": bat("probe_prefix"),
             "inputImage": REAL_INPUT,
             "dials": {"denoise": 0.99},
             "h3Edit": {"shiftVideo": 10, "shiftAudio": 3,
                        "refmods": [{"slot": 1, "name": "x", "strength": 1.0}]}},
            ("ref2img",))
    refusal("ref2img without audioVae", "POST", "/v1/queue",
            {"model": bat("h3_handle"), "family": "minimax-h3", "mode": "i2i",
             "positivePrompt": "p", "outputPrefix": bat("probe_prefix"),
             "inputImage": REAL_INPUT,
             "h3Edit": {"shiftVideo": 10, "shiftAudio": 3, "ref2img": True}},
            ("audioVae",))
    refusal("latentUpscale half block", "POST", "/v1/queue",
            {"model": bat("h3_handle"), "family": "minimax-h3", "mode": "i2i",
             "positivePrompt": "p", "outputPrefix": bat("probe_prefix"),
             "inputImage": REAL_INPUT,
             "h3Edit": {"shiftVideo": 10, "shiftAudio": 3},
             "dials": {"denoise": 0.99},
             "latentUpscale": {"model": "up.safetensors", "scale": 2}},
            ("recipe",))
    refusal("refine.tiled boolean", "POST", "/v1/queue",
            row(mode="refine", refine={"width": 512, "height": 512, "denoise": 0.5,
                                       "tiled": True}), ("tiled",))
    refusal("inpaint requires a mask", "POST", "/v1/queue",
            {"model": bat("anima_handle"), "mode": "inpaint", "positivePrompt": "p",
             "outputPrefix": bat("probe_prefix"), "inputImage": REAL_INPUT,
             "dials": {"denoise": 0.6}}, ("inputMask",))
    refusal("upscale requires upscaleModel", "POST", "/v1/queue",
            {"model": bat("anima_handle"), "mode": "upscale", "positivePrompt": "p",
             "outputPrefix": bat("probe_prefix"), "inputImage": REAL_INPUT,
             "inputResize": {"width": 768, "height": 768, "crop": "center"},
             "dials": {"denoise": 0.5, "width": 768, "height": 768}},
            ("upscaleModel",))
    # M4: the wait:"none" generate probe is REMOVED entirely. Standing box law:
    # this tool never POSTs /v1/generate at all - the docstring promise "no generate
    # call is ever made" is TRUE by construction, not by the plane's build. The
    # WAIT_RETIRED refusal itself is pinned by the engine's own tests
    # (wait.rs parse_wait) and needs no live probe; there is no zero-cost live
    # door that answers the wait vocabulary without risking a real generate.
    # T12: the 401 expectation is FALSE on a keyless plane (auth.rs check_key:
    # no standing key configured -> a keyless request is LEGAL). Gate on the
    # plane's own word: GET /v1/status publishes keyRequired.
    status, st = call("GET", "/v1/status")
    if status == 200 and isinstance(st, dict) and st.get("keyRequired") is True:
        status, body = call("POST", "/v1/queue", {"model": bat("anima_handle"), "mode": "t2i"},
                            key=False)
        # M5: if the gate lied and the keyless row QUEUED anyway, T4 applies.
        if status in (200, 201) and isinstance(body, dict) and body.get("id"):
            ok, note = delete_verified(body["id"])
            rec("door queue no key", "FAIL",
                f"keyless row QUEUED despite keyRequired=true: {note}")
        else:
            rec("door queue no key", "PASS" if status == 401 else "FAIL",
                f"{status} {str(body.get('error') if isinstance(body, dict) else body)[:40]}")
    else:
        rec("door queue no key", "SKIP",
            f"plane publishes keyRequired={st.get('keyRequired') if isinstance(st, dict) else '?'}"
            " (GET /v1/status): a keyless request is legal here - the 401 expectation"
            " does not apply")


# ------------------------------------------------- queue/delete round-trips
def roundtrip_rows():
    """T16: every handle is a config box fact (BATTERY_DEFAULTS ride)."""
    return [
        ("anima t2i", {"model": bat("anima_handle"), "mode": "t2i",
                       "positivePrompt": "battery round trip",
                       "outputPrefix": bat("roundtrip_prefix")}),
        ("sdxl t2i", {"model": bat("sdxl_handle"), "mode": "t2i",
                      "positivePrompt": "battery round trip",
                      "outputPrefix": bat("roundtrip_prefix")}),
        ("krea-2 t2i", {"model": bat("krea2_handle"), "mode": "t2i",
                        "positivePrompt": "battery round trip",
                        "outputPrefix": bat("roundtrip_prefix")}),
        ("qwen2.1 t2i", {"model": bat("qwen21_handle"), "mode": "t2i",
                         "positivePrompt": "battery round trip",
                         "outputPrefix": bat("roundtrip_prefix")}),
        ("moss t2i", {"model": bat("moss_handle"), "mode": "t2i",
                      "positivePrompt": "battery round trip",
                      "outputPrefix": bat("roundtrip_prefix")}),
        ("h3 i2i", {"model": bat("h3_handle"), "family": "minimax-h3", "mode": "i2i",
                    "positivePrompt": "battery round trip",
                    "outputPrefix": bat("roundtrip_prefix"),
                    "inputImage": (bat("h3_input_placement") or REAL_INPUT),
                    "h3Edit": {"shiftVideo": 10, "shiftAudio": 3},
                    "dials": {"width": 896, "height": 1152, "denoise": 0.99}}),
        ("h3 t2v", {"model": bat("h3_handle"), "family": "minimax-h3", "mode": "t2v",
                    "positivePrompt": "battery round trip",
                    "outputPrefix": bat("roundtrip_prefix"),
                    "frames": 73, "frameRate": 24,
                    "dials": {"width": 512, "height": 512, "steps": 8, "cfg": 1,
                              "sampler": "lcm", "scheduler": "beta"},
                    "h3": {"mode": "T2VA",
                           "audioVae": "Minimax\\minimax_h3_audio_vae_fp32.safetensors",
                           "shiftVideo": 10, "shiftAudio": 3}}),
        ("h3 v2v (undocumented)", {"model": bat("h3_handle"), "family": "minimax-h3",
                                   "mode": "v2v",
                                   "positivePrompt": "battery round trip",
                                   "outputPrefix": bat("roundtrip_prefix"),
                                   "frames": 73, "frameRate": 24,
                                   "h3": {"mode": "I2VA",
                                          "audioVae": "Minimax\\minimax_h3_audio_vae_fp32.safetensors",
                                          "shiftVideo": 10, "shiftAudio": 3}}),
        ("yue2 music (undocumented)", {"model": bat("yue2_handle"), "mode": "music",
                                       "positivePrompt": "battery round trip",
                                       "outputPrefix": bat("roundtrip_prefix")}),
    ]


def phase_roundtrips():
    # m9: one gate for the whole phase (nine rows would just be nine identical
    # SKIP lines) - the phase records one SKIP and moves on when a cycle is live.
    if not cycle_gate("roundtrip rows (all)"):
        return
    for name, row in roundtrip_rows():
        status, body = call("POST", "/v1/queue", row)
        if status in (200, 201) and isinstance(body, dict) and body.get("id"):
            rid = body["id"]
            ok, note = delete_verified(rid)
            # T4: a failed delete FAILs with the FULL row id in the note.
            rec(f"roundtrip {name}", "PASS" if ok else "FAIL",
                f"queued {rid} deleted+verified family={body.get('envelope', {}).get('family')}"
                if ok else note)
        else:
            rec(f"roundtrip {name}", "FAIL",
                f"{status} {hint_of(body)[:90]}")


# ------------------------------------------------------------- material path
def phase_material():
    import base64
    # a 8x8 png
    png = base64.b64decode(
        "iVBORw0KGgoAAAANSUhEUgAAAAgAAAAICAYAAADED76LAAAAPUlEQVR4nGNgYGD4z8DAwMDAxMDAwMDAyMDAwMDAwMAAAEyUBPFnaWJlAAAAAElFTkSuQmCC")
    c = cfg()
    url = c["base_url"].rstrip("/") + "/v1/uploads?kind=image"
    req = urllib.request.Request(url, data=png, method="POST")
    req.add_header("x-api-key", c.get("api_key", ""))
    req.add_header("Content-Type", "application/octet-stream")
    try:
        with urllib.request.urlopen(req, timeout=30) as resp:
            body = json.loads(resp.read())
        placement = body.get("placement")
        rec("POST upload image", "PASS" if placement else "FAIL", f"placement={placement}")
        if placement:
            # T16, honestly: the upload STAYS. There is no single-file input delete
            # door (the bench sweeps are owner-only hazards), so the artifact is
            # left and its placement printed - never a fabricated cleanup.
            print(f"       artifact note: the uploaded test image stays on the input "
                  f"plane at '{placement}' (no delete door for uploads; cleanup is an "
                  f"owner action)")
            enc = urllib.parse.quote(placement, safe="")
            status, raw = call("GET", f"/v1/files/inputs/{enc}")
            rec("GET files/inputs (uploaded)", "PASS" if status == 200 else "FAIL",
                f"{status} {str(raw)[:60]}")
    except urllib.error.HTTPError as exc:
        rec("POST upload image", "FAIL", f"{exc.code} {exc.read()[:80]}")
    except Exception as exc:  # m7: plane down = a FAIL verdict, never a traceback
        rec("POST upload image", "FAIL",
            f"transport: {type(exc).__name__}: {exc} - the plane is unreachable; "
            "the remaining phases continue and summarize")
        rec("GET files/inputs (uploaded)", "SKIP", "the upload never landed")
    # promote an existing output
    status, body = call("GET", "/v1/outputs")
    rows = body.get("rows", []) if isinstance(body, dict) else []
    if rows:
        first = rows[0]
        name = first.get("filename")
        sub = first.get("subfolder")
        # m6: the door's grammar is {subfolder?, name} (routes.rs:3291) - a
        # subfoldered output promotes WITH its subfolder; the bare name alone was a
        # dead target and the verdict rode on box state, not the door's law.
        body = {"name": name}
        if sub:
            body["subfolder"] = sub
        status, resp = call("POST", "/v1/inputs/promote", body)
        rec("POST promote output", "PASS" if status == 200 else "FAIL",
            f"{status} {str(resp)[:80]} (name={name}"
            + (f", subfolder={sub}" if sub else ", no subfolder") + ")")
        # T16, honestly: the promoted copy STAYS. The plane has no delete door for
        # promoted inputs (only the owner-only bench sweeps reach input files), so
        # the cleanup step is SKIPPED with that reason - never a fabricated door.
        rec("cleanup promoted input", "SKIP",
            "no delete door exists for promoted inputs (the bench sweeps are owner-only "
            "hazards): the promoted copy stays; cleanup is an owner action")
    else:
        rec("POST promote output", "SKIP", "the output plane is empty - nothing to promote")
        rec("cleanup promoted input", "SKIP", "no promote ran - nothing to clean")


# ------------------------------------------------------------ defaults write
def phase_defaults():
    """T3: snapshot-restore. GET the stored value FIRST; the probe never clobbers
    an operator's stored default - an OCCUPIED scope SKIPs the probe, an EMPTY
    scope is set, verified, and restored to the value that was there (absent ->
    null is the restore). The old code overwrote the scope then CLEARED it."""
    key = "sdxl:t2i"
    status, prev = call("GET", "/v1/defaults?family=sdxl&mode=t2i")
    fields = (prev.get("preview", {}) or {}).get("fields", []) if isinstance(prev, dict) else []
    steps = next((f for f in fields if f.get("field") == "steps"), {})
    if steps.get("source") == "combo":
        rec("POST defaults set", "SKIP",
            f"scope occupied: operator stored steps={steps.get('value')} for {key}; "
            "the probe never overwrites an operator default (T3)")
    elif status != 200:
        rec("POST defaults set", "SKIP",
            f"GET /v1/defaults preview unreadable ({status}); probe skipped (T3)")
    else:
        stored = False
        try:
            status, body = call("POST", "/v1/defaults",
                                {"confirm": True, "key": key, "dials": {"steps": 12}})
            if status == 200:
                stored = True
                rec("POST defaults set", "PASS", "steps=12 stored (the scope was empty)")
                status, prev2 = call("GET", "/v1/defaults?family=sdxl&mode=t2i")
                fields2 = (prev2.get("preview", {}) or {}).get("fields", []) if isinstance(prev2, dict) else []
                steps2 = next((f for f in fields2 if f.get("field") == "steps"), {})
                rec("GET defaults preview (combo source)",
                    "PASS" if steps2.get("source") == "combo" and steps2.get("value") == 12 else "FAIL",
                    f"steps={steps2}")
            else:
                rec("POST defaults set", "FAIL", f"{status} {hint_of(body)[:70]}")
        finally:
            # m5 (T3 law): the restore runs on ANY exit path - Ctrl-C, a 409, an
            # exception mid-verify. The probe must never leave steps=12 sitting in
            # the sdxl:t2i scope. The stored value BEFORE the probe was ABSENT, so
            # null IS the restore value; a failed restore names the manual fix like
            # delete_verified names a leftover row.
            if stored:
                status, body = call("POST", "/v1/defaults",
                                    {"confirm": True, "key": key, "dials": {"steps": None}})
                if status == 200:
                    rec("POST defaults restore (prior value: absent)", "PASS", f"{status}")
                else:
                    rec("POST defaults restore (prior value: absent)", "FAIL",
                        f"{status} - MANUAL FIX: POST /v1/defaults "
                        '{"confirm":true,"key":"sdxl:t2i","dials":{"steps":null}} '
                        "(steps=12 is STILL STORED)")
    # a refused write: out of range (refused AT the wall - nothing is stored)
    status, body = call("POST", "/v1/defaults",
                        {"confirm": True, "key": "anima:t2i", "dials": {"width": 30000}})
    rec("POST defaults range wall", "PASS" if status == 400 else "FAIL",
        f"{status} {hint_of(body)[:60]}")


# ------------------------------------------------------------------ skipped
def phase_skipped():
    for door, why in [
        ("POST /v1/inputs/bench + /v1/outputs/bench", "sweeps WHOLE roots - owner-only"),
        ("POST /v1/free, /v1/stop, /v1/watchdog/sever", "operator doors, disturb the card"),
        ("POST /v1/refmods (create)", "trains on the backend - a VRAM-class job, not a door probe"),
        ("POST /v1/scan, /v1/models/refresh, /v1/fingerprint", "whole-library walks, minutes each"),
        ("POST /v1/generate (any wait)", "a render costs a VRAM cycle; tested separately on go-ahead"),
        ("POST /v1/videos/story, prepare", "needs a placed video; prepare is zero-VRAM but probes FFmpeg"),
    ]:
        rec(f"SKIP {door}", "SKIP", why)


def phase_queue_empty():
    """T4's closing law: after the battery, NO row may sit in 'queued' - a leftover
    renderable row would fire on the next generate cycle. Terminal rows (done/
    failed) are history, not spool; only 'queued' fails here."""
    status, body = call("GET", "/v1/queue")
    rows = body.get("rows", []) if isinstance(body, dict) else []
    leftover = [r.get("id") for r in rows
                if isinstance(r, dict) and r.get("status") == "queued"]
    rec("GET queue empty (no leftover queued rows)",
        "PASS" if status == 200 and not leftover else "FAIL",
        f"{len(rows)} history rows, {len(leftover)} queued" if status == 200
        else f"{status} {str(body)[:70]}")
    for rid in leftover:
        print(f"       LEFTOVER ROW: {rid} - delete it by hand (deas_call.py "
              f"queue delete {rid})")


def write_log(log_path: str):
    """m8: the verdict lines the docstring promises --log actually writes."""
    try:
        lines = [f"[{verdict:>4}] {door}  {note}" for door, verdict, note in RESULTS]
        Path(log_path).write_text("\n".join(lines) + "\n", encoding="utf-8")
        print(f"log written: {log_path}")
    except OSError as exc:
        print(f"WARNING: --log write failed: {type(exc).__name__}: {exc}",
              file=sys.stderr)


def main():
    for stream in (sys.stdout, sys.stderr):
        try:
            stream.reconfigure(encoding="utf-8", errors="replace")
        except Exception:
            pass
    # m8: the docstring always promised --log PATH; NOW a parser exists for it.
    # Anything else on the command line is refused, not silently ignored.
    log_path: str | None = None
    argv = sys.argv[1:]
    i = 0
    while i < len(argv):
        arg = argv[i]
        if arg in ("-h", "--help"):
            print(__doc__.strip())
            return 0
        if arg == "--log":
            if i + 1 >= len(argv):
                print("--log wants a PATH (the file the verdict lines ride)",
                      file=sys.stderr)
                return 2
            log_path = argv[i + 1]
            i += 2
            continue
        print(f"unrecognized argument: {arg} - the battery takes only --log PATH",
              file=sys.stderr)
        return 2
    global REAL_INPUT, CYCLE_IDLE, CYCLE_PHASE
    if not REAL_INPUT:
        # T16: the config's battery.input_placement rides next (env wins over both).
        REAL_INPUT = bat("input_placement") or ""
    if not REAL_INPUT:
        st, body = call("GET", "/v1/inputs")
        for r in (body or {}).get("inputs", (body or {}).get("rows", [])) if isinstance(body, dict) else []:
            if r.get("kind") == "image":
                REAL_INPUT = r.get("name", "")
                break
    if not REAL_INPUT:
        print("REAL_INPUT unset and the input shelf holds no image - "
              "set DEAS_BATTERY_INPUT=<placement name>, battery.input_placement in "
              "deas_kit.json, or upload an image; aborting")
        return 2
    # m9: ONE cycle phase check before anything queues. The queue door is NOT
    # cycle-guarded (docs 2), so a live owner cycle beside the battery would drain
    # the probe rows mid-flight; phase != idle -> every queueing probe SKIPs.
    status, body = call("GET", "/v1/cycle")
    if status == 200 and isinstance(body, dict) and body.get("phase"):
        CYCLE_PHASE = str(body.get("phase"))
        CYCLE_IDLE = CYCLE_PHASE == "idle"
    else:
        CYCLE_IDLE = False
        CYCLE_PHASE = f"unreadable ({status} {str(body)[:40]})"
    if not CYCLE_IDLE:
        print(f"NOTE: GET /v1/cycle phase '{CYCLE_PHASE}' != idle - the queueing "
              "probes will SKIP (never queue into a live cycle); reads continue")
    started = time.time()
    try:
        phase_reads()
        phase_grammar()
        phase_tool_mirrors()
        phase_dials()
        phase_new_walls()
        phase_roundtrips()
        phase_material()
        phase_defaults()
        phase_queue_empty()
        phase_skipped()
    finally:
        # m8: the log rides ANY completion path - an exception mid-battery still
        # leaves every verdict recorded so far on disk.
        if log_path is not None:
            write_log(log_path)
    elapsed = time.time() - started
    counts = {}
    for _, verdict, _ in RESULTS:
        counts[verdict] = counts.get(verdict, 0) + 1
    print(f"\n== battery done in {elapsed:.1f}s == {counts}")
    fails = [(d, v, n) for d, v, n in RESULTS if v == "FAIL"]
    if fails:
        print("\nFAILURES:")
        for d, v, n in fails:
            print(f"  {d}: {n}")
    return 1 if fails else 0


# ------------------------------------------------- queue/delete round-trips
def phase_tool_mirrors():
    """P4 T-A: the four new wall mirrors in deas_call.py self-tested OFFLINE -
    zero-cost by construction (the mirror functions are PURE: no queue call, no
    cycle, no HTTP). Each synthetic row is a PR3-matrix shape; the verdict is
    whether the mirror catches what the engine refuses, with the engine's own
    words (cells A1-A3, B1-B3, C1r-C3r, D4)."""
    try:
        import deas_call as dc
    except Exception as exc:
        rec("mirrors: import deas_call", "FAIL", f"{type(exc).__name__}: {exc}")
        return

    def check(name: str, problems, want_fragment: str | None, want_count: int = 1):
        ok = len(problems) == want_count and (
            want_fragment is None or (want_count and want_fragment in problems[0]))
        rec(f"mirror {name}", "PASS" if ok else "FAIL",
            f"{len(problems)} problem(s)" + (f" | {problems[0][:80]}" if problems else ""))

    # 1. mode-key forbids (fill_plane.rs MODE_SPECS; wall fires BEFORE the leg wall).
    check("mode-forbids t2i+refine", dc.mode_forbid_problems(
        {"mode": "t2i", "refine": {"width": 512, "height": 512, "denoise": 0.5}}),
        "mode 't2i' does not run key 'refine'; it would trip the stock compiler's pairing laws")
    check("mode-forbids legal t2i passes", dc.mode_forbid_problems(
        {"mode": "t2i", "positivePrompt": "p"}), None, 0)
    check("i2i latentUpscale NOT mode-forbidden (LEG M14a)", dc.mode_forbid_problems(
        {"mode": "i2i", "latentUpscale": {"model": "u.safetensors", "scale": 2}}), None, 0)
    check("inpaint forbids latentUpscale", dc.mode_forbid_problems(
        {"mode": "inpaint", "latentUpscale": {"model": "u.safetensors", "scale": 2}}),
        "does not run key 'latentUpscale'")

    # 2. H3 lane-vs-mode (D14; grammar before existence - no placement lookup).
    check("lane wall t2v+videos", dc.lane_mode_problems(
        {"mode": "t2v", "videos": ["x"]}, "minimax-h3"),
        "the 'videos' lane belongs to mode ref2va only on the MiniMax H3 families")
    check("lane wall silent on ref2va", dc.lane_mode_problems(
        {"mode": "ref2va", "videos": ["x"]}, "minimax-h3"), None, 0)
    # d1f2cfd WIDENING: the non-H3 lane refusal fires in EVERY mode (the
    # ltx-2/wan compiler arms read no reference lane - including ltx-2 ref2va).
    check("lane wall non-H3 refuses (t2v+videos on wan)", dc.lane_mode_problems(
        {"mode": "t2v", "videos": ["x"]}, "wan"),
        "dropped by this recipe: the stock video compiler reads them only into")
    check("lane wall non-H3 ref2va also refuses (ltx-2)", dc.lane_mode_problems(
        {"mode": "ref2va", "videos": ["x"]}, "ltx-2"),
        "consumes neither lane")
    check("lane wall unresolved family silent (door decides)", dc.lane_mode_problems(
        {"mode": "t2v", "videos": ["x"]}, None), None, 0)
    check("lane wall both lanes plural", dc.lane_mode_problems(
        {"mode": "i2v", "videos": ["x"], "audio": ["y"]}, "minimax-h3"),
        "the 'videos', 'audio' lanes belong to mode ref2va")

    # 3. inputResize closed shape (ONE engine sentence for every violation).
    frag = "inputResize needs {width,height,crop,pad?}"
    check("inputResize missing height/crop", dc.input_resize_problems({"width": 1000}), frag)
    check("inputResize crop top", dc.input_resize_problems(
        {"width": 512, "height": 512, "crop": "top"}), frag)
    check("inputResize foreign key", dc.input_resize_problems(
        {"width": 512, "height": 512, "crop": "center", "foo": 1}), frag)
    check("inputResize legal center passes", dc.input_resize_problems(
        {"width": 768, "height": 768, "crop": "center"}), None, 0)
    check("inputResize legal pad passes", dc.input_resize_problems(
        {"width": 512, "height": 512, "crop": "disabled",
         "pad": {"left": 128, "right": 128, "top": 64, "bottom": 64}}), None, 0)
    # m1 (fill_plane.rs:4614-4626): pad is EXACTLY four sides - partial refuses.
    check("inputResize partial pad refuses (m1)", dc.input_resize_problems(
        {"width": 512, "height": 512, "crop": "disabled",
         "pad": {"left": 128}}), frag)
    # m2 one level deeper: an explicit-null pad refuses (presence, not non-None).
    check("inputResize null pad refuses (m2)", dc.input_resize_problems(
        {"width": 512, "height": 512, "crop": "disabled", "pad": None}), frag)
    # m2: the shape mirrors refuse an explicit null block (both directions: the
    # wall_check PRESENCE gates are pinned live below via dc.wall_check).
    check("rtxPost explicit null refuses shape (m2)", dc.check_rtx_shape(None),
        "non-empty object")
    check("inputResize explicit null refuses shape (m2)",
          dc.input_resize_problems(None), frag)
    # d1f2cfd: the dialmake subjects door law, both directions.
    check("dialmake subjects missing refuses", dc.dialmake_subject_problems(
        {"mode": "dialmake", "model": "m", "pairs": "a ||| b"}),
        "subjects is required as a non-blank string")
    check("dialmake subjects blank refuses", dc.dialmake_subject_problems(
        {"mode": "dialmake", "subjects": "   "}),
        "spend the whole cycle")
    check("dialmake subjects null refuses", dc.dialmake_subject_problems(
        {"mode": "dialmake", "subjects": None}),
        "subjects is required as a non-blank string")
    check("dialmake subjects legal passes", dc.dialmake_subject_problems(
        {"mode": "dialmake", "subjects": "a fox"}), None, 0)

    # 4. video closed-key set (D4: rtxPost is absent from the video set).
    check("video closed-key rtxPost on t2v", dc.video_key_problems(
        {"mode": "t2v", "rtxPost": {"denoise": "High"}}),
        "'rtxPost' is not an intent key the 't2v' door accepts")
    check("video closed-key legal ref2va row passes", dc.video_key_problems(
        {"mode": "ref2va", "model": "h", "family": "minimax-h3", "positivePrompt": "p",
         "outputPrefix": "x", "frames": 73, "frameRate": 24, "seed": 1,
         "images": ["i"], "refmods": [], "dials": [{"dial": "dials/x.safetensors",
                                                    "strength": 1.0}], "h3": {}}), None, 0)
    check("video closed-key silent on image modes", dc.video_key_problems(
        {"mode": "t2i", "rtxPost": {"denoise": "High"}}), None, 0)

    # m2 at the wall_check level: the PRESENCE gates (an explicit null must FAIL
    # the checklist) - both directions, stdout captured (wall_check prints).
    import contextlib
    import io

    def wall(row):
        buf = io.StringIO()
        with contextlib.redirect_stdout(buf):
            ok = dc.wall_check({}, row, "queue")
        return ok, buf.getvalue()

    ok, out = wall({"mode": "t2i", "rtxPost": None})
    rec("wall rtxPost null gate (m2)",
        "PASS" if not ok and "non-empty object" in out else "FAIL", f"ok={ok}")
    ok, out = wall({"mode": "i2i", "inputResize": None})
    rec("wall inputResize null gate (m2)",
        "PASS" if not ok and "inputResize needs" in out else "FAIL", f"ok={ok}")
    ok, out = wall({"mode": "t2i", "rtxPost": {"denoise": "High"}})
    rec("wall rtxPost legal passes null gate (m2)", "PASS" if ok else "FAIL",
        f"ok={ok}")
    # d1f2cfd: the dialmake subjects wall fires inside wall_check too.
    ok, out = wall({"mode": "dialmake", "model": "m", "pairs": "a ||| b"})
    rec("wall dialmake subjects gate (d1f2cfd)",
        "PASS" if not ok and "subjects is required" in out else "FAIL", f"ok={ok}")


def new_wall_verdict(name: str, status: int, resp, want_words: tuple, wall_name: str):
    """Verdict for a d1f2cfd wall probe: a refusal carrying the wall's OWN words
    = PASS; a row that QUEUES on a plane whose binary predates d1f2cfd = delete +
    verified (T4) + honest SKIP (the wall is not live there - exactly the W1
    leg-law pattern); anything else FAILs with the door's own words."""
    if status in (400, 422):
        hint = hint_of(resp)
        ok = any(w in hint for w in want_words)
        rec(f"door {name}", "PASS" if ok else "FAIL",
            f"{status} {hint[:100]}" + ("" if ok else " | UNEXPECTED words"))
    elif status in (200, 201) and isinstance(resp, dict) and resp.get("id"):
        ok, note = delete_verified(resp["id"])
        rec(f"door {name}", "SKIP" if ok else "FAIL",
            (f"plane build predates d1f2cfd ({wall_name} not live): the row queued "
             f"and was deleted ({resp['id']})" if ok else note))
    else:
        rec(f"door {name}", "FAIL", f"{status} {hint_of(resp)[:90]}")


def phase_new_walls():
    """The d1f2cfd walls, LIVE and zero-cost (refusal, or queue+delete+verified).
    The standing plane binary may PREDATE d1f2cfd - then the row queues (the old
    door has no subjects/lane law) and the probe SKIPs with the delete verified.
    m9: both probes ride the cycle gate - never queue into a live cycle."""
    # Wall 1: dialmake subjects (jobs_dial_make.rs validate_dial_make_request -
    # missing/blank subjects refuses AT the queue now).
    model = bat("dialmake_model")
    if not model:
        rec("door dialmake subjects (d1f2cfd)", "SKIP",
            "battery.dialmake_model is not set on this box - the probe needs the "
            "house dialmake model name")
    elif cycle_gate("door dialmake subjects (d1f2cfd)"):
        status, resp = call("POST", "/v1/queue",
                            {"mode": "dialmake", "model": model,
                             "pairs": "battery probe negative ||| battery probe positive"})
        new_wall_verdict("dialmake subjects (d1f2cfd)", status, resp,
                         ("subjects is required",), "the subjects law")
    # Wall 2: the lane drop WIDENED to non-H3 recipes (fill_plane.rs D14 arm).
    # The widened arm fires ONLY for non-H3 families, and a family stamp that
    # disagrees with the model's library family is refused by the coherence wall
    # first (measured 2026-12-13) - so the probe needs a REAL wan/ltx-2 model on
    # the shelf. This box has none (GET /v1/models?q=wan / ?q=ltx -> 0 rows,
    # measured): the probe SKIPs with that reason instead of false-FAILing; the
    # offline mirror tests pin the wall both directions regardless.
    shelf_model = None
    for query in ("wan", "ltx"):
        status, body = call("GET", f"/v1/models?q={query}")
        rows = body.get("models", []) if isinstance(body, dict) else []
        if status == 200 and rows:
            shelf_model = rows[0].get("handle") or rows[0].get("name")
            break
    if not shelf_model:
        rec("door non-H3 lane drop (d1f2cfd)", "SKIP",
            "no wan/ltx-2 model on the shelf (GET /v1/models?q=wan|ltx -> 0 rows): "
            "the widened lane law needs a non-H3 recipe to resolve; the offline "
            "mirror tests pin it both directions")
    elif cycle_gate("door non-H3 lane drop (d1f2cfd)"):
        status, resp = call("POST", "/v1/queue",
                            {"model": shelf_model, "mode": "t2v",
                             "positivePrompt": "battery probe",
                             "outputPrefix": bat("probe_prefix"),
                             "frames": 73, "frameRate": 24,
                             "videos": [REAL_INPUT]})
        new_wall_verdict("non-H3 lane drop (d1f2cfd)", status, resp,
                         ("dropped by this recipe",), "the widened lane law")


def phase_dials():
    """The H3 Dial Rack row vocabulary (dials-parity leg): accepted vocabulary, the node's
    combination law at the door, and the family wall. Zero-cost: queued rows are deleted
    (T4: the delete is VERIFIED - a failed delete FAILs and names the row)."""
    h3base = {"model": bat("h3_handle"), "family": "minimax-h3", "mode": "t2v",
              "h3": {"mode": "T2VA", "audioVae": "Minimax\\minimax_h3_audio_vae_fp32.safetensors",
                     "shiftVideo": 10, "shiftAudio": 3},
              "positivePrompt": "battery probe", "outputPrefix": bat("probe_prefix")}

    def queued(name: str, dials):
        if not cycle_gate(f"dials {name}"):
            return
        body = dict(h3base)
        body["dials"] = dials
        status, body_json = call("POST", "/v1/queue", body)
        rid = body_json.get("id") if isinstance(body_json, dict) else None
        if status not in (200, 201) or not rid:
            rec(f"dials {name}", "FAIL", f"{status} {hint_of(body_json)[:90]}")
            return
        ok, note = delete_verified(rid)
        rec(f"dials {name}", "PASS" if ok else "FAIL",
            f"{status} queued {rid}, deleted+verified" if ok else note)

    queued("intent-parity row", [{"dial": bat("rack_dial"), "strength": 2.0}])
    refusal("hold row key is out of intent scope", "POST", "/v1/queue",
            {**h3base, "dials": [{"dial": bat("curve_dial"), "strength": 1.0, "hold": True}]},
            ("hold rows",))
    refusal("envelope key is out of intent scope", "POST", "/v1/queue",
            {**h3base, "dials": [{"dial": bat("curve_dial"), "strength": 1.0, "envelope": "bell"}]},
            ("step envelopes",))
    refusal("blocks key is out of intent scope", "POST", "/v1/queue",
            {**h3base, "dials": [{"dial": bat("curve_dial"), "strength": 1.0, "blocks": [1.0, 0.5]}]},
            ("block strengths",))
    refusal("solo key is out of intent scope", "POST", "/v1/queue",
            {**h3base, "dials": [{"dial": bat("curve_dial"), "strength": 1.0, "solo": True}]},
            ("{dial, strength, on?, time?}",))
    refusal("dials rack shape off the image arm", "POST", "/v1/queue",
            {"model": bat("anima_handle"), "mode": "t2i", "positivePrompt": "p",
             "outputPrefix": bat("probe_prefix"),
             "dials": [{"dial": bat("curve_dial"), "strength": 1.0}]},
            ("dials",))
    refusal("audio-driven curve is out of scope", "POST", "/v1/queue",
            {**h3base, "dials": [{"dial": bat("curve_dial"), "strength": 1.0,
                                  "time": {"type": "audio", "feature": "onset"}}]},
            ("audio-driven",))
    refusal("strength past the pack cap", "POST", "/v1/queue",
            {**h3base, "dials": [{"dial": bat("curve_dial"), "strength": 21.0}]},
            ("20",))


if __name__ == "__main__":
    sys.exit(main())