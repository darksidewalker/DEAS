#!/usr/bin/env python3
"""PR10c/PR10d contract tests for tools/deas_call.py - the MACHINE-door surface.

No network, no plane, no VRAM: every case calls the tool's own functions with a
fake config / fake cycle answer / canned HTTP answers (the module's `request`
and `request_bytes` are monkeypatched where a door needs one). PR10d widens the
net: --quiet purity per subcommand, the full exit-code matrix (every taxonomy
class the plane emits), rc=3-proven-zero-HTTP local refusals, verify_cycle edge
cases, and the @file ingestion walls.

What is covered (the task's three changes):
  1. --quiet stdout purity: with QUIET on, stdout carries ONLY the machine
     payload (parseable as JSON); banners/notes/chatter ride stderr.
  2. exit-code classes: 0 ok, 1 door refusal (HTTP error answer), 2 transport /
     argparse / operator refusal, 3 LOCAL pre-flight refusal (wall FAIL, bad
     config, missing file/flag, done-row-with-missing-file).
  3. verify_cycle: pass/fail/skip under output_root set/unset.

Run (from the DEAS repo root, or anywhere - the path bootstrap below):
    python tools/tests/test_deas_call_contract.py
or:
    python -m unittest tools.tests.test_deas_call_contract -v   (repo root)
"""
from __future__ import annotations

import io
import json
import os
import sys
import tempfile
import unittest
import urllib.parse
from contextlib import redirect_stderr, redirect_stdout
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import deas_call  # noqa: E402


def _quiet_on(case):
    """Set deas_call.QUIET for the duration of one test (saved/restored)."""
    original = deas_call.QUIET
    deas_call.QUIET = True
    case.addCleanup(setattr, deas_call, "QUIET", original)


class Args:
    """Stand-in for the argparse Namespace (attribute bag, nothing else)."""

    def __init__(self, **kw):
        self.__dict__.update(kw)


def _cfg(**over):
    cfg = {
        "base_url": "http://127.0.0.1:1",  # never dialed: no test sends a request
        "api_key": "TESTKEY",
        "timeout_s": 1,
        "still_defaults": {"mode": "t2i", "width": None, "height": None, "steps": None,
                           "cfg": None, "sampler": None, "scheduler": None,
                           "denoise": None},
        "film_defaults": {},
        "seed": None,
        "output_prefix": "agent-call",
        "output_root": None,
        "models": {"anima": {"handle": "0123456789ab", "family": "anima"}},
        "default_model": "anima",
        "default_film_model": "h3",
        "family_grids": {},
        "family_modes": {"anima": ["t2i", "i2i"]},
        "h3_edit": {}, "h3": {},
        "rack_strength": 1.0,
        "rtx": {"enabled": False},
    }
    cfg.update(over)
    return cfg


def _still_row(**over):
    row = {"model": "0123456789ab", "mode": "t2i", "positivePrompt": "a paper boat",
           "outputPrefix": "agent-call"}
    row.update(over)
    return row


class TestQuietStdoutPurity(unittest.TestCase):
    """Change 1: --quiet keeps stdout JSON-only; default output unchanged."""

    def test_dry_run_quiet_stdout_parses_as_json(self):
        _quiet_on(self)
        out, err = io.StringIO(), io.StringIO()
        notes = [("note", "model seat: 'anima' -> 0123456789ab (alias from CONFIG)")]
        with redirect_stdout(out), redirect_stderr(err):
            code = deas_call.run_job(_cfg(), _still_row(), notes, True, "still", "anima")
        self.assertEqual(code, 0)
        payload = json.loads(out.getvalue())          # <-- the purity assertion
        self.assertEqual(payload["positivePrompt"], "a paper boat")
        self.assertIn("DRY-RUN", err.getvalue())      # banner moved to stderr
        self.assertNotIn("DRY-RUN", out.getvalue())

    def test_dry_run_default_mode_keeps_banner_on_stdout(self):
        out, err = io.StringIO(), io.StringIO()
        with redirect_stdout(out), redirect_stderr(err):
            code = deas_call.run_job(_cfg(), _still_row(), [], True, "still", "anima")
        self.assertEqual(code, 0)
        self.assertIn("--- DRY-RUN:", out.getvalue())   # human output unchanged
        self.assertEqual(err.getvalue(), "")

    def test_wall_check_notes_ride_stderr_under_quiet(self):
        _quiet_on(self)
        out, err = io.StringIO(), io.StringIO()
        with redirect_stdout(out), redirect_stderr(err):
            deas_call.wall_check(_cfg(), _still_row(), "still", "anima")
        self.assertIn("WALL-CHECK", err.getvalue())
        self.assertNotIn("WALL-CHECK", out.getvalue())

    def test_next_move_goes_to_stderr_under_quiet(self):
        _quiet_on(self)
        out, err = io.StringIO(), io.StringIO()
        # the drain reminder text is what matters, and human() routes it:
        with redirect_stdout(out), redirect_stderr(err):
            deas_call.human(deas_call.next_move())
        self.assertIn("drain reminder", err.getvalue())
        self.assertEqual(out.getvalue(), "")


class TestExitCodeClasses(unittest.TestCase):
    """Change 2: 0 ok / 1 door refusal / 2 transport-usage / 3 local refusal."""

    def test_emit_door_refusal_is_1(self):
        out = io.StringIO()
        with redirect_stdout(out):
            code = deas_call.emit(422, b'{"error":"BODY_INVALID","hint":"x"}')
        self.assertEqual(code, 1)                     # door refusal: UNCHANGED
        self.assertIn("BODY_INVALID", out.getvalue())  # reason rides the JSON

    def test_emit_success_is_0(self):
        with redirect_stdout(io.StringIO()):
            self.assertEqual(deas_call.emit(200, b'{"ok":true}'), 0)

    def test_transport_is_2(self):
        err = io.StringIO()
        with redirect_stderr(err):
            self.assertEqual(deas_call.fail("transport: dead plane"), 2)

    def test_wall_fail_dry_run_is_3(self):
        # canvas edge 7 breaks the 8-alignment wall: a LOCAL refusal, exit 3.
        row = _still_row(dials={"width": 7, "height": 64})
        out, err = io.StringIO(), io.StringIO()
        with redirect_stdout(out), redirect_stderr(err):
            code = deas_call.run_job(_cfg(), row, [], True, "still", "anima")
        self.assertEqual(code, 3)

    def test_blank_prompt_wall_is_3(self):
        out, err = io.StringIO(), io.StringIO()
        with redirect_stdout(out), redirect_stderr(err):
            code = deas_call.run_job(_cfg(), _still_row(positivePrompt="   "),
                                     [], True, "still", "anima")
        self.assertEqual(code, 3)

    def test_bad_config_is_3(self):
        # an unresolvable model seat is a config refusal: nothing was sent -> 3.
        with tempfile.NamedTemporaryFile("w", suffix=".json", delete=False,
                                         encoding="utf-8") as fh:
            json.dump({"models": {}, "default_model": None}, fh)
            path = fh.name
        old_env = os.environ.get("DEAS_CALL_CONFIG")
        os.environ["DEAS_CALL_CONFIG"] = path
        try:
            out, err = io.StringIO(), io.StringIO()
            with redirect_stdout(out), redirect_stderr(err):
                code = deas_call.main(["still", "x", "--model", "nosuch", "--dry-run"])
            self.assertEqual(code, 3)
            self.assertIn("not a 12-hex model handle", err.getvalue())
        finally:
            os.unlink(path)
            if old_env is None:
                os.environ.pop("DEAS_CALL_CONFIG", None)
            else:
                os.environ["DEAS_CALL_CONFIG"] = old_env

    def test_missing_at_file_is_3(self):
        with self.assertRaises(SystemExit) as ctx:
            deas_call.read_verbatim("@definitely-not-a-file-9f3a2b.json")
        self.assertEqual(ctx.exception.code, 3)

    def test_operator_gate_refusal_is_3(self):
        # queue clear without --yes: nothing sent -> local refusal 3.
        out, err = io.StringIO(), io.StringIO()
        with redirect_stdout(out), redirect_stderr(err):
            code = deas_call.main(["queue", "clear"])
        self.assertEqual(code, 3)
        self.assertIn("--yes", err.getvalue())

    def test_operator_class_door_is_2(self):
        # the operator door PRINTS and refuses with 2 - the unchanged class.
        out, err = io.StringIO(), io.StringIO()
        with redirect_stdout(out), redirect_stderr(err):
            code = deas_call.main(["operator"])
        self.assertEqual(code, 2)
        self.assertIn("REFUSED", out.getvalue())

    def test_argparse_usage_is_2(self):
        with self.assertRaises(SystemExit) as ctx:
            deas_call.main(["--not-a-flag"])
        self.assertEqual(ctx.exception.code, 2)


class TestVerifyCycle(unittest.TestCase):
    """Change 3: the local-truth check after a blocking cycle answer."""

    def _answer(self, rows):
        return json.dumps({"ok": True, "rows": rows}).encode("utf-8")

    def test_skipped_without_output_root(self):
        _quiet_on(self)
        out, err = io.StringIO(), io.StringIO()
        with redirect_stdout(out), redirect_stderr(err):
            code = deas_call.verify_cycle(_cfg(), self._answer([]))
        self.assertIsNone(code)                       # old exit behaviour rides
        self.assertIn("verify: skipped (no output_root in config)", err.getvalue())
        # PR10d-4: quiet mode ALSO carries the verdict as a machine document.
        self.assertEqual(json.loads(out.getvalue()),
                         {"verify": "skipped", "reason": "no output_root in config"})

    def test_pass_when_every_file_present(self):
        _quiet_on(self)
        with tempfile.TemporaryDirectory() as root:
            (Path(root) / "a.webp").write_bytes(b"x")
            sub = Path(root) / "films"; sub.mkdir()
            (sub / "b.mp4").write_bytes(b"x")
            answer = self._answer([
                {"id": "r1", "status": "done",
                 "outputs": [{"filename": "a.webp", "subfolder": "", "type": "output"}]},
                {"id": "r2", "status": "done",
                 "outputs": [{"filename": "b.mp4", "subfolder": "films",
                              "type": "output"}]},
            ])
            err = io.StringIO()
            with redirect_stdout(io.StringIO()), redirect_stderr(err):
                code = deas_call.verify_cycle(_cfg(output_root=root), answer)
        self.assertIsNone(code)
        self.assertIn("verify: 2/2 files present", err.getvalue())

    def test_done_row_missing_file_is_3(self):
        _quiet_on(self)
        with tempfile.TemporaryDirectory() as root:
            answer = self._answer([
                {"id": "row-42", "status": "done",
                 "outputs": [{"filename": "gone.webp", "subfolder": "",
                              "type": "output"}]},
            ])
            err = io.StringIO()
            with redirect_stdout(io.StringIO()), redirect_stderr(err):
                code = deas_call.verify_cycle(_cfg(output_root=root), answer)
        self.assertEqual(code, 3)
        self.assertIn("verify: MISSING gone.webp (row row-42, status done)",
                      err.getvalue())

    def test_temp_outputs_are_not_deliverables(self):
        _quiet_on(self)
        with tempfile.TemporaryDirectory() as root:
            answer = self._answer([
                {"id": "r1", "status": "done",
                 "outputs": [{"filename": "t.png", "type": "temp"},
                             {"filename": "k.png", "type": "output"}]},
            ])
            (Path(root) / "k.png").write_bytes(b"x")
            err = io.StringIO()
            with redirect_stdout(io.StringIO()), redirect_stderr(err):
                code = deas_call.verify_cycle(_cfg(output_root=root), answer)
        self.assertIsNone(code)
        self.assertIn("verify: 1/1 files present", err.getvalue())

    def test_dialmake_row_verifies_against_models_root_not_output_root(self):
        # D2 (2026-12-17): a dialmake row's deliverable is the dial file on the MODELS
        # root's dial shelf, never under output_root - verifying it against output_root
        # made every successful dialmake exit 3 on a false miss. The "dials" subfolder
        # is the dial shelf's signature (cycle.rs dial_make_outputs): it verifies
        # against models_root instead.
        _quiet_on(self)
        with tempfile.TemporaryDirectory() as root, tempfile.TemporaryDirectory() as models:
            shelf = Path(models) / "loras" / "dials"
            shelf.mkdir(parents=True)
            (shelf / "calm_dial.safetensors").write_bytes(b"x")
            answer = self._answer([
                {"id": "d1", "status": "done",
                 "outputs": [{"filename": "calm_dial.safetensors", "subfolder": "dials",
                              "type": "output"}]},
            ])
            err = io.StringIO()
            with redirect_stdout(io.StringIO()), redirect_stderr(err):
                code = deas_call.verify_cycle(
                    _cfg(output_root=root, models_root=models), answer)
        self.assertIsNone(code)
        self.assertIn("verify: 1/1 files present", err.getvalue())

    def test_dialmake_row_is_exempt_when_models_root_unset(self):
        # With models_root unset the dial is EXEMPTED with a note, never a false miss.
        _quiet_on(self)
        with tempfile.TemporaryDirectory() as root:
            answer = self._answer([
                {"id": "d1", "status": "done",
                 "outputs": [{"filename": "calm_dial.safetensors", "subfolder": "dials",
                              "type": "output"}]},
            ])
            err = io.StringIO()
            with redirect_stdout(io.StringIO()), redirect_stderr(err):
                code = deas_call.verify_cycle(_cfg(output_root=root), answer)
        self.assertIsNone(code)
        self.assertIn("dial file(s) exempt", err.getvalue())


class TestQuietFlagSurface(unittest.TestCase):
    """--quiet parses on every nesting level (the global-flag law)."""

    def test_quiet_parses_after_every_subcommand(self):
        parser = deas_call.build_parser()
        for argv in (["--quiet", "status"],
                     ["status", "--quiet"],
                     ["video", "story", "--session", "s", "--steps", "@x",
                      "--base", "@y", "--quiet"],
                     ["defaults", "show", "--quiet"],
                     ["gen", "--quiet"],
                     ["queue", "list", "--quiet"]):
            args = parser.parse_args(argv)
            self.assertTrue(getattr(args, "quiet", False), argv)


class TestStatusQuietSingleDoc(unittest.TestCase):
    """status --quiet: ONE parseable document {health, cycle, queue}."""

    def test_status_quiet_emits_one_json_document(self):
        _quiet_on(self)
        health = json.dumps({"ok": True, "cycle": "idle", "version": "0.4.7"}).encode()
        cycle = json.dumps({"ok": True, "cycle": "idle"}).encode()
        queue = json.dumps({"ok": True, "count": 0, "rows": []}).encode()
        canned = {"/v1/health": (200, health), "/v1/cycle": (200, cycle),
                  "/v1/queue": (200, queue)}

        def fake_request(cfg, method, path, body=None, timeout=None):
            key = path.split("?")[0]
            return canned[key]

        original = deas_call.request
        deas_call.request = fake_request
        self.addCleanup(setattr, deas_call, "request", original)
        args = Args(all=False)
        out, err = io.StringIO(), io.StringIO()
        with redirect_stdout(out), redirect_stderr(err):
            code = deas_call.cmd_status(_cfg(), args)
        self.assertEqual(code, 0)
        doc = json.loads(out.getvalue())             # the single-doc assertion
        self.assertEqual(sorted(doc), ["cycle", "health", "queue"])
        self.assertEqual(doc["health"]["version"], "0.4.7")
        self.assertIn("--- health", err.getvalue())  # banner -> stderr

    def test_status_default_mode_still_three_verbatim_emits(self):
        health = json.dumps({"ok": True}).encode()
        cycle = json.dumps({"ok": True}).encode()
        queue = json.dumps({"ok": True, "count": 0, "rows": []}).encode()
        canned = {"/v1/health": (200, health), "/v1/cycle": (200, cycle),
                  "/v1/queue": (200, queue)}

        def fake_request(cfg, method, path, body=None, timeout=None):
            return canned[path.split("?")[0]]

        original = deas_call.request
        deas_call.request = fake_request
        self.addCleanup(setattr, deas_call, "request", original)
        out, err = io.StringIO(), io.StringIO()
        with redirect_stdout(out), redirect_stderr(err):
            code = deas_call.cmd_status(_cfg(), Args(all=False))
        self.assertEqual(code, 0)
        self.assertIn("--- health (HTTP 200) ---", out.getvalue())
        self.assertIn('{"ok": true}', out.getvalue())  # verbatim, byte-for-byte


# ═══════════════════════════════════════════════════════════════════════════
# PR10d: the machine contract, exercised offline (fake transport / fixtures)
# ═══════════════════════════════════════════════════════════════════════════

HEX64 = "a" * 64  # a valid 64-lowercase-hex sourceId for the story grammar

# bytes that must NEVER ride a --quiet stdout (they are human-channel content)
HUMAN_BYTES = ("DRY-RUN", "WALL-CHECK", "drain reminder", "[note]", "[ok]",
               "[FAIL]", "[skip]", "[warn]", "REFUSED", "verify:", "--- ",
               "staged", "rows that would flip", "story grammar checked")


def _patch_transport(case, responses=None, forbid=False):
    """Swap deas_call.request / request_bytes for a scripted fake.

    responses maps (METHOD, path-without-query) -> (status, body bytes);
    unscripted keys are an AssertionError (no test silently dials anything).
    forbid=True arms FAIL-ON-ATTEMPT: ANY HTTP call raises - that is how the
    "rc=3 never reaches the plane" law is proven. Returns the call log."""
    calls: list[tuple[str, str]] = []

    def fake(cfg, method, path, body=None, timeout=None, **kw):
        # PR12: request_bytes grew optional headers=/limit= kwargs (the geometry
        # wall's capped head fetch); the fake swallows them - no test scripts a
        # per-call header, only the (method, path) answer.
        key = (method.upper(), path.split("?")[0])
        calls.append(key)
        if forbid:
            raise AssertionError(
                f"a local refusal must not reach the plane, but {key} was attempted")
        if responses is None or key not in responses:
            raise AssertionError(f"unscripted request: {key}")
        return responses[key]

    orig_request, orig_bytes = deas_call.request, deas_call.request_bytes
    deas_call.request = fake
    deas_call.request_bytes = fake

    def restore():
        deas_call.request = orig_request
        deas_call.request_bytes = orig_bytes
        deas_call.QUIET = False

    case.addCleanup(restore)
    return calls


def _use_config(case, **over):
    """Point DEAS_CALL_CONFIG at a throwaway config (hermetic main() tests)."""
    fd, path = tempfile.mkstemp(suffix=".json")
    with os.fdopen(fd, "w", encoding="utf-8") as fh:
        json.dump(_cfg(**over), fh)
    old = os.environ.get("DEAS_CALL_CONFIG")
    os.environ["DEAS_CALL_CONFIG"] = path
    case.addCleanup(os.unlink, path)

    def restore():
        if old is None:
            os.environ.pop("DEAS_CALL_CONFIG", None)
        else:
            os.environ["DEAS_CALL_CONFIG"] = old

    case.addCleanup(restore)
    return path


def _capture_main(argv):
    out, err = io.StringIO(), io.StringIO()
    with redirect_stdout(out), redirect_stderr(err):
        code = deas_call.main(argv)
    return code, out.getvalue(), err.getvalue()


def _run_main(case, argv, **cfg_over):
    _use_config(case, **cfg_over)
    return _capture_main(argv)


def _json200(obj):
    return (200, json.dumps(obj).encode("utf-8"))


class TestQuietPurityPerCommand(unittest.TestCase):
    """PR10d deliverable 1.1: with --quiet, stdout is EXACTLY the machine
    payload (one parseable JSON document, or the documented empty-stream shape
    for the byte doors and the operator refusal); every banner/note/verify line
    rides stderr. Driven against a fake transport - the plane is never dialed."""

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)
        self.steps = self.root / "steps.json"
        self.steps.write_text(json.dumps([{"seconds": 5, "action": "walk"}]),
                              encoding="utf-8")
        self.base = self.root / "base.json"
        self.base.write_text(json.dumps({"model": "0123456789ab", "mode": "ref2va",
                                         "positivePrompt": "the keeper climbs"}),
                             encoding="utf-8")
        self.dials = self.root / "dials.json"
        self.dials.write_text(json.dumps({"imageCompression": 2}), encoding="utf-8")
        self.rows = self.root / "rows.json"
        self.rows.write_text(json.dumps({"model": "0123456789ab", "mode": "t2i",
                                         "positivePrompt": "a paper boat"}),
                             encoding="utf-8")
        self.pairs = self.root / "pairs.txt"
        self.pairs.write_text("blurry ||| sharp\n", encoding="utf-8")
        self.subjects = self.root / "subjects.txt"
        self.subjects.write_text("two faces\n", encoding="utf-8")
        self.blob = self.root / "blob.bin"
        self.blob.write_bytes(b"\x89PNG-ish-bytes")

    def _quiet(self, argv, responses=None, forbid=False, cfg_over=None,
               expect_json=True, expect_rc=0, whole_doc=True):
        calls = _patch_transport(self, responses=responses, forbid=forbid)
        code, out, err = _run_main(self, list(argv) + ["--quiet"], **(cfg_over or {}))
        self.assertEqual(code, expect_rc, f"rc mismatch for {argv}: {err}")
        for poison in HUMAN_BYTES:
            self.assertNotIn(poison, out,
                             f"human bytes {poison!r} leaked into quiet stdout for {argv}")
        if expect_json and whole_doc:
            json.loads(out)          # the purity assertion: stdout is ONE document
        elif expect_json:
            for line in out.splitlines():   # PR10d-4 NDJSON: every line parses
                json.loads(line)
        else:
            self.assertEqual(out, "")  # the documented empty-stream shape
        return out, err, calls

    # ── the GET/POST doors (server answer = the machine payload) ──

    def test_quiet_queue_list(self):
        _, err, calls = self._quiet(["queue", "list"], responses={
            ("GET", "/v1/queue"): _json200({"ok": True, "count": 0, "rows": []})})
        self.assertEqual(calls, [("GET", "/v1/queue")])

    def test_quiet_gen_verify_skipped_line_rides_stderr(self):
        # PR10d-4: the stderr line stays AND the verdict rides stdout as a doc.
        out, err, _ = self._quiet(["gen"], responses={
            ("POST", "/v1/generate"): _json200({"ok": True, "rows": []})},
            whole_doc=False)
        self.assertIn("verify: skipped", err)
        docs = [json.loads(line) for line in out.splitlines()]
        self.assertEqual(len(docs), 2)               # answer line + verify doc
        self.assertEqual(docs[-1], {"verify": "skipped",
                                    "reason": "no output_root in config"})

    def test_quiet_gen_verify_pass_line_rides_stderr(self):
        out_root = self.root / "outputs"
        out_root.mkdir()
        (out_root / "a.webp").write_bytes(b"x")
        answer = {"ok": True, "rows": [{"id": "r1", "status": "done",
                                        "outputs": [{"filename": "a.webp",
                                                    "type": "output"}]}]}
        out, err, _ = self._quiet(["gen"],
                                  responses={("POST", "/v1/generate"): _json200(answer)},
                                  cfg_over={"output_root": str(out_root)}, whole_doc=False)
        self.assertIn("verify: 1/1 files present", err)
        docs = [json.loads(line) for line in out.splitlines()]
        self.assertEqual(docs[-1], {"verify": "ok", "checked": 1, "present": 1})

    def test_quiet_gen_verify_miss_is_3(self):
        out, err, _ = self._quiet(
            ["gen"],
            responses={("POST", "/v1/generate"): _json200(
                {"ok": True, "rows": [{"id": "r1", "status": "done",
                                       "outputs": [{"filename": "gone.webp"}]}]})},
            cfg_over={"output_root": str(self.root)}, expect_rc=3, whole_doc=False)
        self.assertIn("verify: MISSING gone.webp", err)
        docs = [json.loads(line) for line in out.splitlines()]
        self.assertEqual(docs[-1]["verify"], "missing")

    def test_quiet_jobs_outputs_inputs(self):
        for cmd, path in ((["jobs"], "/v1/jobs"), (["outputs"], "/v1/outputs"),
                          (["inputs"], "/v1/inputs")):
            with self.subTest(command=cmd[0]):
                self._quiet(cmd, responses={("GET", path): _json200({"ok": True})})

    def test_quiet_preview(self):
        self._quiet(["preview", "abc123", "0"], responses={
            ("GET", "/v1/outputs/abc123/0"): _json200({"ok": True, "index": 0})})

    def test_quiet_resolve(self):
        self._quiet(["resolve", "0123456789ab"], responses={
            ("GET", "/v1/resolve/0123456789ab"): _json200({"ok": True})})

    def test_quiet_promote(self):
        self._quiet(["promote", "boat.webp"], responses={
            ("POST", "/v1/inputs/promote"): _json200({"ok": True, "name": "boat.webp"})})

    def test_quiet_models_find(self):
        self._quiet(["models", "find", "boat"], responses={
            ("GET", "/v1/models"): _json200({"ok": True, "models": []})})

    def test_quiet_defaults_show(self):
        self._quiet(["defaults", "show"], responses={
            ("GET", "/v1/defaults"): _json200({"ok": True, "dials": {}})})

    def test_quiet_defaults_show_key(self):
        self._quiet(["defaults", "show", "--key", "anima:t2i"], responses={
            ("GET", "/v1/defaults"): _json200({"ok": True, "preview": {"fields": []}})})

    def test_quiet_defaults_stage_is_local_and_pure(self):
        # stage NEVER sends: forbid-armed transport proves it, and stdout is the
        # staged write body - the snapshot path note rides stderr.
        snap = self.root / "snapshot.json"
        _, err, calls = self._quiet(["defaults", "stage", "--key", "anima:t2i",
                                     "--dials", f"@{self.dials}", "--body", str(snap)],
                                    forbid=True)
        self.assertEqual(calls, [])
        self.assertIn("staged (NOT sent)", err)
        self.assertTrue(snap.is_file())

    def test_quiet_defaults_restore(self):
        snap = self.root / "snapshot2.json"
        snap.write_text(json.dumps({"key": "anima:t2i", "dials": {"imageCompression": 2}}),
                        encoding="utf-8")
        out, err, calls = self._quiet(["defaults", "restore", "--body", str(snap)],
                                     responses={("GET", "/v1/health"): _json200(
                                                     {"ok": True, "cycle": "idle"}),
                                                 ("POST", "/v1/defaults"): _json200(
                                                     {"ok": True, "applied": True})})
        self.assertEqual(json.loads(out)["ok"], True)

    def test_quiet_refmod_create_dry_run(self):
        _, err, calls = self._quiet(["refmod", "create", "--name", "N", "--description", "D",
                                     "--dry-run"], forbid=True)
        self.assertEqual(calls, [])
        self.assertIn("DRY-RUN", err)

    def test_quiet_refmod_create_wall_fail_is_3_with_pure_stdout(self):
        bad = self.root / "badconcept.json"
        bad.write_text(json.dumps({"conceptType": "weird"}), encoding="utf-8")
        _, err, calls = self._quiet(["refmod", "create", "--name", "N",
                                     "--json", f"@{bad}", "--dry-run"],
                                    forbid=True, expect_rc=3)
        self.assertEqual(calls, [])
        self.assertIn("conceptType", err)

    def test_quiet_refmod_status(self):
        self._quiet(["refmod", "status", "rm-9"], responses={
            ("GET", "/v1/refmods/rm-9"): _json200({"ok": True})})

    def test_quiet_refmod_cancel_dry_run(self):
        _, err, calls = self._quiet(["refmod", "cancel", "rm-1", "--dry-run"], forbid=True)
        self.assertEqual(calls, [])
        self.assertIn("DRY-RUN", err)

    def test_quiet_dial_status(self):
        self._quiet(["dial", "status", "row-7"], responses={
            ("GET", "/v1/dials/row-7"): _json200({"ok": True})})

    def test_quiet_video_prepare_dry_run(self):
        _, err, calls = self._quiet(["video", "prepare", "--file", "x.mp4", "--dry-run"],
                                    forbid=True)
        self.assertEqual(calls, [])
        self.assertIn("DRY-RUN", err)

    def test_quiet_video_story_dry_run(self):
        _, err, _ = self._quiet(["video", "story", "--session", "s1", "--source-id", HEX64,
                                 "--steps", f"@{self.steps}", "--base", f"@{self.base}",
                                 "--dry-run"], forbid=True)
        self.assertIn("DRY-RUN", err)

    def test_quiet_video_join_dry_run(self):
        _, err, calls = self._quiet(["video", "join", "--file", "a.mp4", "--dry-run"],
                                    forbid=True)
        self.assertEqual(calls, [])
        self.assertIn("DRY-RUN", err)

    def test_quiet_session(self):
        self._quiet(["session", "sess-1_x"], responses={
            ("GET", "/v1/sessions/sess-1_x"): _json200({"ok": True})})

    def test_quiet_files_in_empty_stdout_with_note_on_stderr(self):
        dst = self.root / "dl" / "x.png"
        responses = {("GET", "/v1/files/inputs/x.png"): (200, b"RAWBYTES")}
        self._quiet(["files", "in", "x.png", "--out", str(dst)],
                    responses=responses, expect_json=False)
        self.assertEqual(dst.read_bytes(), b"RAWBYTES")

    def test_quiet_files_out_empty_stdout_with_note_on_stderr(self):
        dst = self.root / "dl2" / "b.webp"
        responses = {("GET", "/v1/files/outputs/films/b.webp"): (200, b"RAWBYTES")}
        self._quiet(["files", "out", "films/b.webp", "--out", str(dst)],
                    responses=responses, expect_json=False)
        self.assertEqual(dst.read_bytes(), b"RAWBYTES")

    def test_quiet_undo(self):
        queue = _json200({"ok": True, "count": 1,
                          "rows": [{"id": "r-1", "status": "queued"}]})
        _, err, calls = self._quiet(["undo", "r-1"], responses={
            ("GET", "/v1/queue"): queue,
            ("DELETE", "/v1/queue/r-1"): _json200({"ok": True, "cancelled": "r-1"})})
        self.assertEqual(calls, [("GET", "/v1/queue"), ("DELETE", "/v1/queue/r-1")])

    def test_quiet_operator_empty_stdout_refusal_on_stderr(self):
        _, err, calls = self._quiet(["operator"], expect_json=False, expect_rc=2)
        self.assertEqual(calls, [])
        self.assertIn("REFUSED", err)

    def test_quiet_upload_dry_run(self):
        _, err, calls = self._quiet(["upload", str(self.blob), "--kind", "image",
                                     "--dry-run"], forbid=True)
        self.assertEqual(calls, [])
        self.assertIn("DRY-RUN", err)

    def test_quiet_still_dry_run(self):
        _, err, calls = self._quiet(["still", "a paper boat", "--model", "anima",
                                     "--dry-run"], forbid=True)
        self.assertEqual(calls, [])
        self.assertIn("DRY-RUN", err)
        self.assertIn("WALL-CHECK", err)
        self.assertIn("model seat", err)

    def test_quiet_film_dry_run(self):
        cfg_over = {
            "models": {"anima": {"handle": "0123456789ab", "family": "anima"},
                       "h3": {"handle": "abcdef012345", "family": "minimax-h3"}},
            "h3": {"audioVae": "h3_vae.pt", "shiftVideo": 10, "shiftAudio": 3},
        }
        _, err, _ = self._quiet(["film", "the keeper climbs", "--input", "placement.png",
                                 "--dry-run"],
                                responses={("GET", "/v1/inputs"): _json200(
                                    {"inputs": [{"name": "placement.png"}]})},
                                cfg_over=cfg_over)
        self.assertIn("DRY-RUN", err)

    def test_quiet_dialmake_dry_run(self):
        _, err, calls = self._quiet(["dialmake", "--pairs", f"@{self.pairs}",
                                     "--subjects", f"@{self.subjects}", "--dry-run"],
                                    forbid=True, cfg_over={"dialmake_model": "Minimax\\m.safetensors"})
        self.assertEqual(calls, [])
        self.assertIn("DRY-RUN", err)

    def test_quiet_queue_rows_dry_run(self):
        _, err, calls = self._quiet(["queue", f"@{self.rows}", "--dry-run"], forbid=True)
        self.assertEqual(calls, [])
        self.assertIn("DRY-RUN", err)

    def test_quiet_queue_delete_dry_run(self):
        _, err, calls = self._quiet(["queue", "delete", "r-42", "--dry-run"], forbid=True)
        self.assertEqual(calls, [])
        self.assertIn("DRY-RUN", err)

    def test_quiet_queue_clear_dry_run_lists_flips_on_stderr(self):
        _, err, _ = self._quiet(["queue", "clear", "--dry-run", "--yes"], responses={
            ("GET", "/v1/queue"): _json200({"ok": True, "count": 1,
                                             "rows": [{"id": "r-1", "status": "queued"}]})})
        self.assertIn("rows that would flip", err)
        self.assertIn("r-1", err)


class TestQuietNonQuietParity(unittest.TestCase):
    """The default (non-quiet) path still prints the human text - --quiet only
    MOVES it to stderr, it never removes it."""

    def test_video_join_dry_run_default_banner_on_stdout(self):
        _use_config(self)
        out, err = io.StringIO(), io.StringIO()
        with redirect_stdout(out), redirect_stderr(err):
            code = deas_call.main(["video", "join", "--file", "a.mp4", "--dry-run"])
        self.assertEqual(code, 0)
        self.assertIn("--- DRY-RUN: exact request body (would POST /v1/videos/join) ---",
                      out.getvalue())
        self.assertEqual(err.getvalue(), "")

    def test_files_out_default_note_on_stdout(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        dst = Path(tmp.name) / "b.webp"
        responses = {("GET", "/v1/files/outputs/b.webp"): (200, b"RAWBYTES")}
        _patch_transport(self, responses=responses)
        code, out, err = _run_main(self, ["files", "out", "b.webp", "--out", str(dst)])
        self.assertEqual(code, 0)
        self.assertIn("wrote 8 bytes", out)

    def test_undo_default_answer_on_stdout(self):
        responses = {("GET", "/v1/queue"): _json200(
                         {"ok": True, "count": 1, "rows": [{"id": "r-1", "status": "queued"}]}),
                     ("DELETE", "/v1/queue/r-1"): _json200({"ok": True})}
        _patch_transport(self, responses=responses)
        code, out, err = _run_main(self, ["undo", "r-1"])
        self.assertEqual(code, 0)
        self.assertIn('{"ok": true}', out)

    def test_operator_default_lists_on_stdout(self):
        code, out, err = _run_main(self, ["operator"])
        self.assertEqual(code, 2)
        self.assertIn("operator-class doors", out)
        self.assertIn("REFUSED", out)
        self.assertEqual(err, "")


class TestQuietFlagEveryNesting(unittest.TestCase):
    """--quiet parses at EVERY nesting level (the global-flag law, PR10d
    widening over the original surface)."""

    def test_quiet_parses_on_every_remaining_subcommand(self):
        parser = deas_call.build_parser()
        for argv in (["files", "in", "x.png", "--out", "y.png", "--quiet"],
                     ["files", "out", "a.webp", "--out", "y.webp", "--quiet"],
                     ["undo", "r-1", "--quiet"],
                     ["operator", "--quiet"],
                     ["upload", "f.bin", "--kind", "image", "--dry-run", "--quiet"],
                     ["refmod", "create", "--name", "n", "--quiet"],
                     ["refmod", "status", "rm-1", "--quiet"],
                     ["dial", "status", "r-1", "--quiet"],
                     ["video", "prepare", "--file", "x.mp4", "--dry-run", "--quiet"],
                     ["video", "join", "--file", "a.mp4", "--dry-run", "--quiet"],
                     ["session", "s-1", "--quiet"],
                     ["promote", "n.webp", "--quiet"],
                     ["resolve", "q", "--quiet"],
                     ["preview", "i", "0", "--quiet"],
                     ["models", "find", "q", "--quiet"],
                     ["defaults", "restore", "--quiet"],
                     ["defaults", "stage", "--key", "a:b", "--dials", "@x", "--quiet"],
                     ["film", "p", "--input", "x", "--quiet"],
                     ["dialmake", "--pairs", "@x", "--quiet"],
                     ["queue", "@rows.json", "--quiet"],
                     ["queue", "clear", "--quiet"],
                     ["gen", "--key", "k", "--quiet"],
                     ["status", "--all", "--quiet"],
                     ["still", "p", "--quiet"],
                     ["jobs", "--quiet"],
                     ["--quiet", "operator"],
                     ["--quiet", "video", "prepare", "--file", "x.mp4"],
                     # PR12 leg C: the mask buffer's three verbs (two nesting levels)
                     ["mask", "set", "f.png", "--lane", "inpaint", "--quiet"],
                     ["mask", "set", "f.png", "--lane", "regional", "--slot", "3",
                      "--dry-run", "--quiet"],
                     ["mask", "list", "--quiet"],
                     ["mask", "list", "--lane", "regional", "--quiet"],
                     ["mask", "get", "inpaint", "3", "--out", "y.png", "--quiet"],
                     ["mask", "get", "regional", "10", "--out", "y.png",
                      "--range", "0-65535", "--quiet"],
                     # PR14: the paint door's spec carrier (two nesting levels)
                     ["mask", "paint", PAINT_SPEC_TEXT, "--quiet"],
                     ["mask", "paint", "@spec.json", "--dry-run", "--quiet"],
                     ["--quiet", "mask", "list"]):
            with self.subTest(argv=argv):
                args = parser.parse_args(argv)
                self.assertTrue(getattr(args, "quiet", False), argv)


class TestQuietNdjsonStream(unittest.TestCase):
    """PR10d-4: quiet stdout is NDJSON - compact single-line documents, one per
    phase, in phase order; `verify` is a document, not a comment. Fake transport
    only - the plane is never dialed, no write door is ever real."""

    RECEIPT = {"ok": True, "id": "row-1", "status": "queued",
               "modelHandle": "0123456789ab", "seed": 7, "createdAt": "t0",
               "envelope": {"mode": "t2i"}}
    CYCLE = {"ok": True, "cycleId": "c-1",
             "rows": [{"id": "row-1", "status": "done",
                       "outputs": [{"filename": "a.webp", "subfolder": "",
                                    "type": "output"}]}],
             "freed": True, "modelRestored": True, "autoCycleVram": True,
             "freeOnQueueEnd": True, "completedAt": "t1"}

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)
        (self.root / "a.webp").write_bytes(b"x")

    def _go_transport(self, **cfg_over):
        return _patch_transport(self, responses={
            ("POST", "/v1/queue"): _json200(self.RECEIPT),
            ("POST", "/v1/generate"): _json200(self.CYCLE)}, **cfg_over)

    def _docs(self, out):
        """Split a quiet stdout into per-line documents; fails on any blank line
        or any line that does not parse ALONE (the stream-shape law)."""
        lines = out.splitlines()
        for line in lines:
            self.assertTrue(line.strip(), "blank line in an NDJSON stream")
            json.loads(line)                        # each line parses alone
        return [json.loads(line) for line in lines]

    def test_go_quiet_stdout_is_ndjson_in_phase_order(self):
        # still --go --quiet: queue-receipt line, cycle-answer line, verify doc.
        # json.load of the WHOLE stdout must fail (the stream is not one doc)
        # while every line parses alone - the documented shape.
        self._go_transport()
        code, out, err = _run_main(self, ["still", "a paper boat", "--model", "anima",
                                          "--go", "--quiet"], output_root=str(self.root))
        self.assertEqual(code, 0, err)
        docs = self._docs(out)
        self.assertEqual(len(docs), 3)
        self.assertEqual(docs[0], self.RECEIPT)    # phase 1: the queue receipt
        self.assertEqual(docs[1], self.CYCLE)     # phase 2: the cycle answer
        self.assertEqual(docs[2], {"verify": "ok", "checked": 1, "present": 1})
        for poison in HUMAN_BYTES:
            self.assertNotIn(poison, out)
        with self.assertRaises(json.JSONDecodeError):
            json.load(io.StringIO(out))          # the whole stream is NOT one doc

    def test_go_non_quiet_still_prints_the_human_banners(self):
        # the SAME command without --quiet: banners on stdout, human verify line,
        # and NO machine verify document anywhere.
        self._go_transport()
        code, out, err = _run_main(self, ["still", "a paper boat", "--model", "anima",
                                          "--go"], output_root=str(self.root))
        self.assertEqual(code, 0, err)
        self.assertIn('--- GO: the ONE blocking POST /v1/generate', out)
        self.assertIn("drain reminder", out)
        self.assertIn("verify: 1/1 files present", out)
        self.assertNotIn('"verify"', out)         # no machine doc on human stdout
        self.assertIn("queued", out)             # receipt rides verbatim

    def test_video_story_go_quiet_stream(self):
        # the story path has its OWN --go site (cmd_video), but the same law:
        # story-receipt line, cycle-answer line, verify doc (skipped: no root).
        steps = self.root / "steps.json"
        steps.write_text(json.dumps([{"seconds": 5, "action": "walk"}]), encoding="utf-8")
        base = self.root / "base.json"
        base.write_text(json.dumps({"model": "0123456789ab", "mode": "ref2va",
                                    "positivePrompt": "the keeper climbs"}),
                        encoding="utf-8")
        _patch_transport(self, responses={
            ("POST", "/v1/videos/story"): _json200({"ok": True, "session": "s1",
                                                     "rows": []}),
            ("POST", "/v1/generate"): _json200(self.CYCLE)})
        code, out, err = _run_main(self, [
            "video", "story", "--session", "s1", "--source-id", "a" * 64,
            "--steps", f"@{steps}", "--base", f"@{base}", "--go", "--quiet"])
        self.assertEqual(code, 0, err)
        docs = self._docs(out)
        self.assertEqual(len(docs), 3)
        self.assertEqual(docs[0]["ok"], True)     # phase 1: the story receipt
        self.assertEqual(docs[1], self.CYCLE)    # phase 2: the cycle answer
        self.assertEqual(docs[2], {"verify": "skipped",
                                   "reason": "no output_root in config"})

    def test_single_shot_quiet_stays_one_line(self):
        # a single-shot door is exactly ONE compact line (the unchanged shape).
        _patch_transport(self, responses={("GET", "/v1/queue"): _json200(
            {"ok": True, "count": 0, "rows": []})})
        code, out, err = _run_main(self, ["queue", "list", "--quiet"])
        self.assertEqual(code, 0, err)
        self.assertEqual(len(out.splitlines()), 1)
        json.loads(out)

    def test_quiet_emit_non_json_body_rides_raw(self):
        # the degenerate case: a body that is not JSON cannot be compacted; it
        # rides RAW and unmangled rather than being mangled into a refusal.
        _patch_transport(self, responses={("GET", "/v1/jobs"): (200, b"<html>oops")})
        _use_config(self)
        out, err = io.StringIO(), io.StringIO()
        with redirect_stdout(out), redirect_stderr(err):
            deas_call.QUIET = True
            try:
                code = deas_call.main(["jobs", "--quiet"])
            finally:
                deas_call.QUIET = False
        self.assertEqual(code, 0)
        self.assertEqual(out.getvalue(), "<html>oops\n")

    def test_verify_documents_shapes(self):
        # the three shapes on stdout in quiet mode, driven through verify_cycle.
        _quiet_on(self)
        answer = json.dumps({"ok": True, "rows": [
            {"id": "r1", "status": "done",
             "outputs": [{"filename": "a.webp", "subfolder": "", "type": "output"}]}]}).encode()
        out, err = io.StringIO(), io.StringIO()
        with redirect_stdout(out), redirect_stderr(err):
            code = deas_call.verify_cycle(_cfg(output_root=str(self.root)), answer)
        self.assertIsNone(code)
        self.assertEqual(json.loads(out.getvalue()),
                         {"verify": "ok", "checked": 1, "present": 1})

    def test_verify_missing_document_shape_is_3(self):
        _quiet_on(self)
        answer = json.dumps({"ok": True, "rows": [
            {"id": "row-9", "status": "done",
             "outputs": [{"filename": "gone.webp", "subfolder": "films",
                          "type": "output"}]}]}).encode()
        out, err = io.StringIO(), io.StringIO()
        with redirect_stdout(out), redirect_stderr(err):
            code = deas_call.verify_cycle(_cfg(output_root=str(self.root)), answer)
        self.assertEqual(code, 3)
        self.assertIn("verify: MISSING gone.webp", err.getvalue())
        doc = json.loads(out.getvalue())
        self.assertEqual(doc["verify"], "missing")
        self.assertEqual(doc["checked"], 1)
        self.assertEqual(doc["missing"], [{"row": "row-9", "status": "done",
                                          "filename": "gone.webp",
                                          "subfolder": "films"}])

    def test_verify_skipped_reasons_are_the_closed_four(self):
        _quiet_on(self)
        cases = [
            (_cfg(), json.dumps({"rows": []}).encode(), "no output_root in config"),
            (_cfg(output_root=str(self.root)), None, "no cycle answer to verify"),
            (_cfg(output_root=str(self.root)), b"not json", "the cycle answer is not JSON"),
            (_cfg(output_root=str(self.root)), json.dumps({"ok": True}).encode(),
             "the cycle answer carries no rows"),
        ]
        for cfg, answer, reason in cases:
            with self.subTest(reason=reason):
                out, err = io.StringIO(), io.StringIO()
                with redirect_stdout(out), redirect_stderr(err):
                    code = deas_call.verify_cycle(cfg, answer)
                self.assertIsNone(code)            # skip keeps the old exit behaviour
                self.assertEqual(json.loads(out.getvalue()),
                                 {"verify": "skipped", "reason": reason})

    def test_non_quiet_verify_lines_are_unchanged(self):
        # no machine doc on the human path: the `verify:` line IS the verdict.
        _use_config(self, output_root=str(self.root))
        answer = json.dumps({"ok": True, "rows": [
            {"id": "r1", "status": "done",
             "outputs": [{"filename": "a.webp", "type": "output"}]}]}).encode()
        out, err = io.StringIO(), io.StringIO()
        with redirect_stdout(out), redirect_stderr(err):
            code = deas_call.verify_cycle(_cfg(output_root=str(self.root)), answer)
        self.assertIsNone(code)
        self.assertEqual(out.getvalue(), "verify: 1/1 files present\n")
        self.assertEqual(err.getvalue(), "")


# the taxonomy classes the plane really emits (measured; routes.rs/jobs.rs words)
DOOR_TAXONOMY = [
    (422, "BODY_INVALID"),
    (422, "MODE_UNSUPPORTED"),
    (422, "MODEL_MISSING"),
    (422, "INPUT_MISSING"),
    (404, "ROUTE_NOT_FOUND"),
    (409, "CYCLE_IN_FLIGHT"),
    (503, "MAINTENANCE_ACTIVE"),
    (404, "JOB_UNKNOWN"),
]


class TestExitCodeMatrixDoors(unittest.TestCase):
    """PR10d deliverable 1.2: every refusal class the plane emits maps to exit 1
    and carries the reason/taxonomy IN the printed JSON (never reworded)."""

    def test_every_door_taxonomy_class_is_1_with_reason(self):
        for status, word in DOOR_TAXONOMY:
            with self.subTest(taxonomy=word):
                body = json.dumps({"ok": False, "error": word,
                                   "hint": f"synthesised {word} answer"}).encode("utf-8")
                _patch_transport(self, responses={("GET", "/v1/jobs"): (status, body)})
                code, out, err = _run_main(self, ["jobs"])
                self.assertEqual(code, 1)
                doc = json.loads(out)
                self.assertEqual(doc["error"], word)
                self.assertEqual(out.strip(), json.dumps(
                    {"ok": False, "error": word,
                     "hint": f"synthesised {word} answer"}))

    def test_door_refusal_on_a_write_door_is_1(self):
        body = json.dumps({"ok": False, "error": "CYCLE_IN_FLIGHT"}).encode("utf-8")
        _patch_transport(self, responses={("POST", "/v1/inputs/promote"): (409, body)})
        code, out, _ = _run_main(self, ["promote", "boat.webp"])
        self.assertEqual(code, 1)
        self.assertIn("CYCLE_IN_FLIGHT", out)

    def test_transport_and_timeout_are_2(self):
        def dead(cfg, method, path, body=None, timeout=None):
            raise deas_call.Transport("ConnectionError: dead plane")

        orig = deas_call.request
        deas_call.request = dead
        self.addCleanup(setattr, deas_call, "request", orig)
        _use_config(self)
        out, err = io.StringIO(), io.StringIO()
        with redirect_stdout(out), redirect_stderr(err):
            code = deas_call.main(["queue", "list"])
        self.assertEqual(code, 2)
        self.assertIn("transport", err.getvalue())
        self.assertEqual(out.getvalue(), "")

    def test_gen_transport_keeps_the_mid_cycle_words(self):
        def dead(cfg, method, path, body=None, timeout=None):
            raise deas_call.Transport("timeout: the hold dropped")

        orig = deas_call.request
        deas_call.request = dead
        self.addCleanup(setattr, deas_call, "request", orig)
        _use_config(self)
        out, err = io.StringIO(), io.StringIO()
        with redirect_stdout(out), redirect_stderr(err):
            code = deas_call.main(["gen"])
        self.assertEqual(code, 2)
        self.assertIn("KEEPS RUNNING", err.getvalue())

    def test_main_boundary_folds_integer_1_to_3_and_strings_to_3(self):
        # the boundary law: an integer 1 that ESCAPES a handler is also a local
        # refusal; a string code rides stderr and folds to 3.
        def boom_one(cfg, args):
            raise SystemExit(1)

        def boom_str(cfg, args):
            raise SystemExit("a local refusal sentence")

        orig = deas_call._dispatch
        _use_config(self)
        try:
            deas_call._dispatch = boom_one
            self.assertEqual(deas_call.main(["jobs"]), 3)
            deas_call._dispatch = boom_str
            err = io.StringIO()
            with redirect_stderr(err):
                self.assertEqual(deas_call.main(["jobs"]), 3)
            self.assertIn("a local refusal sentence", err.getvalue())
        finally:
            deas_call._dispatch = orig


class TestZeroHttpLocalRefusals(unittest.TestCase):
    """PR10d deliverable 1.3: every LOCAL pre-flight refusal exits 3 with the
    request layer ARMED TO FAIL - not one HTTP request is attempted."""

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)
        self.malformed = self.root / "malformed.json"
        self.malformed.write_text("{oops not json", encoding="utf-8")
        self.baddials = self.root / "baddials.json"
        self.baddials.write_text(json.dumps({"nope": 1}), encoding="utf-8")
        self.badsteps = self.root / "badsteps.json"
        self.badsteps.write_text("{oops", encoding="utf-8")
        self.steps = self.root / "steps.json"
        self.steps.write_text(json.dumps([{"seconds": 5, "action": "walk"}]),
                              encoding="utf-8")
        self.base = self.root / "base.json"
        self.base.write_text(json.dumps({"model": "0123456789ab", "mode": "ref2va",
                                         "positivePrompt": "x"}), encoding="utf-8")

    def _refuses_3(self, argv, expect_text=None, **cfg_over):
        calls = _patch_transport(self, forbid=True)
        code, out, err = _run_main(self, argv, **cfg_over)
        self.assertEqual(code, 3, f"expected rc 3 for {argv}, got {code}: {err}")
        self.assertEqual(calls, [], f"a local refusal reached the plane: {calls}")
        if expect_text is not None:
            self.assertIn(expect_text, out + err)
        return out + err

    def test_blank_prompt_wall_is_3_zero_http(self):
        self._refuses_3(["still", "   ", "--dry-run"], "prompt is blank")

    def test_blank_prompt_wall_is_3_zero_http_on_the_real_path_too(self):
        # Red-team W2: the door-can't-catch prompt laws fire BEFORE the POST on the
        # REAL path too - the dry-run branch folded them into rc 3, but the real path
        # used to queue a blank prompt and waste the cycle. rc 3, zero HTTP.
        self._refuses_3(["still", "   "], "prompt is blank")

    def test_nul_prompt_wall_is_3_zero_http_on_the_real_path(self):
        # Red-team W2: the NUL wall rides the real path too (one home: prompt_law_problems).
        self._refuses_3(["still", "a\0b"], "prompt carries a NUL")

    def test_over_cap_prompt_wall_is_3_zero_http_on_the_real_path(self):
        # Red-team W2: the over-cap wall rides the real path too.
        self._refuses_3(["still", "y" * (deas_call.MAX_PROMPT_UNITS + 1)], "UTF-16 units >")

    def test_canvas_wall_is_3_zero_http(self):
        self._refuses_3(["still", "x", "--model", "anima", "--width", "7", "--dry-run"],
                        "outside 8..=8192")

    def test_missing_at_file_is_3_zero_http(self):
        self._refuses_3(["still", "@Z:/no/such/file-9f3a2b.json", "--dry-run"], "unreadable")

    def test_malformed_rows_json_is_3_zero_http(self):
        self._refuses_3(["queue", f"@{self.malformed}", "--dry-run"], "not valid JSON")

    def test_queue_clear_gate_refusal_is_3_zero_http(self):
        self._refuses_3(["queue", "clear"], "--yes")

    def test_unknown_seat_is_3_zero_http(self):
        self._refuses_3(["still", "x", "--model", "nosuchseat", "--dry-run"], "12-hex")

    def test_bad_dials_stage_is_3_zero_http(self):
        snap = self.root / "snap.json"
        self._refuses_3(["defaults", "stage", "--key", "anima:t2i",
                         "--dials", f"@{self.baddials}", "--body", str(snap)],
                        "not a dial or a sheet knob")

    def test_malformed_steps_json_is_3_zero_http(self):
        self._refuses_3(["video", "story", "--session", "s1", "--source-id", HEX64,
                         "--steps", f"@{self.badsteps}", "--base", f"@{self.base}"],
                        "not valid JSON")

    def test_upload_missing_file_is_3_zero_http(self):
        self._refuses_3(["upload", str(self.root / "gone.bin"), "--kind", "image"],
                        "not a file")

    def test_bad_session_id_is_3_zero_http(self):
        self._refuses_3(["session", "_imports"], "session id")

    def test_refmod_create_with_nothing_is_3_zero_http(self):
        self._refuses_3(["refmod", "create"], "wants --name")

    def test_queue_delete_without_id_is_3_zero_http(self):
        self._refuses_3(["queue", "delete"], "wants the row id")

    def test_dial_without_what_is_3_zero_http(self):
        self._refuses_3(["dial"], "dial wants")

    def test_job_without_id_is_3_zero_http(self):
        self._refuses_3(["job"], "job wants")

    def test_story_bad_session_is_3_zero_http(self):
        self._refuses_3(["video", "story", "--session", "bad id!", "--source-id", HEX64,
                         "--steps", f"@{self.steps}", "--base", f"@{self.base}"],
                        "continuity id")

    def test_story_video_missing_file_is_3_zero_http(self):
        self._refuses_3(["video", "story", "--session", "s1",
                         "--steps", f"@{self.steps}", "--base", f"@{self.base}",
                         "--video", str(self.root / "gone.mp4")], "not a file")

    def test_i2i_dry_run_still_consults_the_defaults_sheet(self):
        # the PR10d lazy-sheet fix must NOT drop the consult where the verdict
        # needs it: an i2i row missing nothing still GETs the sheet once.
        calls = _patch_transport(self, responses={
            ("GET", "/v1/defaults"): _json200({"ok": True, "preview": {"fields": []}}),
            ("GET", "/v1/inputs"): _json200({"inputs": [{"name": "x.png"}]})})
        code, out, err = _run_main(self, ["still", "edit", "--model", "anima",
                                          "--mode", "i2i", "--input", "x.png",
                                          "--denoise", "0.5", "--dry-run"])
        self.assertEqual(code, 0, err)
        self.assertIn(("GET", "/v1/defaults"), calls)


class TestConfigRefusals(unittest.TestCase):
    """PR10d defect fixes: a config that is not valid JSON (or not decodable) is
    a clean LOCAL refusal naming the file - never a raw traceback, never exit 1."""

    def _env_config(self, case, content_bytes):
        fd, path = tempfile.mkstemp(suffix=".json")
        with os.fdopen(fd, "wb") as fh:
            fh.write(content_bytes)
        old = os.environ.get("DEAS_CALL_CONFIG")
        os.environ["DEAS_CALL_CONFIG"] = path
        case.addCleanup(os.unlink, path)

        def restore():
            if old is None:
                os.environ.pop("DEAS_CALL_CONFIG", None)
            else:
                os.environ["DEAS_CALL_CONFIG"] = old

        case.addCleanup(restore)
        return path

    def test_malformed_config_json_is_3_naming_the_file(self):
        path = self._env_config(self, b"{not valid json")
        calls = _patch_transport(self, forbid=True)
        code, out, err = _capture_main(["jobs"])
        self.assertEqual(code, 3)
        self.assertEqual(calls, [])
        self.assertIn("not valid JSON", err)
        self.assertIn(path, err)

    def test_binary_config_is_3_naming_the_file(self):
        path = self._env_config(self, b"\xff\xfe\x00\x01binary-not-text")
        code, out, err = _capture_main(["jobs"])
        self.assertEqual(code, 3)
        self.assertIn(path, err)

    def test_placeholder_key_is_3_without_any_http(self):
        # _require_key fires BEFORE any socket work; no transport patch needed -
        # if it ever moved after the dial, this would answer 2 (port 1), not 3.
        _use_config(self, api_key="REPLACE-WITH-YOUR-KEY")
        code, out, err = _capture_main(["jobs"])
        self.assertEqual(code, 3)
        self.assertIn("placeholder", err)

    def test_missing_override_names_both_files_and_falls_back(self):
        # N7 law: a DEAS_CALL_CONFIG that names a MISSING file warns, naming both
        # the requested and the answering file, then falls back.
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        bundled = Path(tmp.name) / "deas_call.json"
        bundled.write_text(json.dumps(_cfg()), encoding="utf-8")
        orig = deas_call.HERE
        deas_call.HERE = Path(tmp.name)
        self.addCleanup(setattr, deas_call, "HERE", orig)
        missing = Path(tmp.name) / "nope.json"
        old = os.environ.get("DEAS_CALL_CONFIG")
        os.environ["DEAS_CALL_CONFIG"] = str(missing)

        def restore_env():
            if old is None:
                os.environ.pop("DEAS_CALL_CONFIG", None)
            else:
                os.environ["DEAS_CALL_CONFIG"] = old

        self.addCleanup(restore_env)
        _patch_transport(self, responses={
            ("GET", "/v1/health"): _json200({"ok": True, "cycle": "idle", "version": "0.4.7"}),
            ("GET", "/v1/cycle"): _json200({"ok": True, "cycle": "idle"}),
            ("GET", "/v1/queue"): _json200({"ok": True, "count": 0, "rows": []})})
        code, out, err = _capture_main(["status"])
        self.assertEqual(code, 0)
        self.assertIn("WARNING", err)
        self.assertIn(str(missing), err)
        self.assertIn(str(bundled), err)


class TestVerifyCycleEdges(unittest.TestCase):
    """PR10d deliverable 1.4: verify_cycle's edge cases under a temp tree."""

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)
        _quiet_on(self)

    def _answer(self, rows):
        return json.dumps({"ok": True, "rows": rows}).encode("utf-8")

    def _verify(self, cfg_root, answer):
        err = io.StringIO()
        with redirect_stdout(io.StringIO()), redirect_stderr(err):
            code = deas_call.verify_cycle(_cfg(output_root=cfg_root), answer)
        return code, err.getvalue()

    def test_empty_string_root_is_skipped(self):
        err = io.StringIO()
        with redirect_stdout(io.StringIO()), redirect_stderr(err):
            code = deas_call.verify_cycle(_cfg(output_root=""), self._answer([]))
        self.assertIsNone(code)
        self.assertIn("verify: skipped", err.getvalue())

    def test_relative_root_resolves_against_cwd(self):
        cwd = os.getcwd()
        os.chdir(self.root)
        self.addCleanup(os.chdir, cwd)
        (self.root / "out").mkdir()
        (self.root / "out" / "x.webp").write_bytes(b"x")
        code, err = self._verify("out", self._answer(
            [{"id": "r1", "status": "done",
              "outputs": [{"filename": "x.webp", "type": "output"}]}]))
        self.assertIsNone(code)
        self.assertIn("verify: 1/1 files present", err)

    def test_trailing_separator_in_root(self):
        (self.root / "a.webp").write_bytes(b"x")
        for sep in ("/", os.sep):
            with self.subTest(separator=sep):
                code, err = self._verify(str(self.root) + sep, self._answer(
                    [{"id": "r1", "status": "done",
                      "outputs": [{"filename": "a.webp"}]}]))
                self.assertIsNone(code)
                self.assertIn("1/1", err)

    def test_spaces_in_root(self):
        spaced = self.root / "with spaces inside"
        spaced.mkdir()
        (spaced / "a.webp").write_bytes(b"x")
        code, err = self._verify(str(spaced), self._answer(
            [{"id": "r1", "status": "done", "outputs": [{"filename": "a.webp"}]}]))
        self.assertIsNone(code)
        self.assertIn("1/1", err)

    def test_nested_subfolder(self):
        deep = self.root / "films" / "2026" / "a"
        deep.mkdir(parents=True)
        (deep / "b.mp4").write_bytes(b"x")
        code, err = self._verify(str(self.root), self._answer(
            [{"id": "r1", "status": "done",
              "outputs": [{"filename": "b.mp4", "subfolder": "films/2026/a",
                           "type": "output"}]}]))
        self.assertIsNone(code)
        self.assertIn("1/1", err)

    def test_output_without_a_type_word_is_counted(self):
        (self.root / "a.webp").write_bytes(b"x")
        code, err = self._verify(str(self.root), self._answer(
            [{"id": "r1", "status": "done", "outputs": [{"filename": "a.webp"}]}]))
        self.assertIsNone(code)
        self.assertIn("1/1", err)

    def test_input_type_is_excluded_like_temp(self):
        (self.root / "k.png").write_bytes(b"x")
        code, err = self._verify(str(self.root), self._answer(
            [{"id": "r1", "status": "done",
              "outputs": [{"filename": "src.png", "type": "input"},
                          {"filename": "k.png", "type": "output"}]}]))
        self.assertIsNone(code)
        self.assertIn("1/1", err)

    def test_multiple_rows_only_one_missing(self):
        (self.root / "a.webp").write_bytes(b"x")
        code, err = self._verify(str(self.root), self._answer(
            [{"id": "r1", "status": "done",
              "outputs": [{"filename": "a.webp", "type": "output"}]},
             {"id": "r2", "status": "done",
              "outputs": [{"filename": "b.webp", "type": "output"}]}]))
        self.assertEqual(code, 3)
        self.assertIn("MISSING b.webp (row r2, status done)", err)
        self.assertNotIn("a.webp", err)

    def test_zero_output_answer(self):
        code, err = self._verify(str(self.root), self._answer(
            [{"id": "r1", "status": "done", "outputs": []}]))
        self.assertIsNone(code)
        self.assertIn("verify: 0/0 files present", err)

    def test_row_without_outputs_key(self):
        code, err = self._verify(str(self.root), self._answer(
            [{"id": "r1", "status": "failed"}]))
        self.assertIsNone(code)
        self.assertIn("0/0", err)

    def test_none_answer_is_skipped(self):
        code, err = self._verify(str(self.root), None)
        self.assertIsNone(code)
        self.assertIn("verify: skipped (no cycle answer to verify)", err)

    def test_non_json_answer_is_skipped(self):
        code, err = self._verify(str(self.root), b"not json at all")
        self.assertIsNone(code)
        self.assertIn("verify: skipped (the cycle answer is not JSON)", err)

    def test_answer_without_rows_is_skipped(self):
        for answer in (b'{"ok": true}', b'{"rows": "not a list"}', b'[]'):
            with self.subTest(answer=answer):
                code, err = self._verify(str(self.root), answer)
                self.assertIsNone(code)
                self.assertIn("verify: skipped", err)

    def test_escaping_subfolder_is_never_a_pass(self):
        # PR10d containment fix: the file exists ABOVE the root - the answer's
        # "../" subfolder must not turn that into a false pass.
        (self.root / "x.webp").write_bytes(b"x")
        inner = self.root / "inner"
        inner.mkdir()
        code, err = self._verify(str(inner), self._answer(
            [{"id": "r1", "status": "done",
              "outputs": [{"filename": "x.webp", "subfolder": "..", "type": "output"}]}]))
        self.assertEqual(code, 3)
        self.assertIn("escapes output_root", err)


class TestAtFileWalls(unittest.TestCase):
    """PR10d deliverable 1.5: the @file ingestion walls - BOM, CRLF, unicode,
    oversize, missing/directory/non-UTF-8, backslash paths, the literal-@ escape."""

    ROW = {"model": "0123456789ab", "mode": "t2i", "positivePrompt": "a paper boat"}

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)

    def _quiet_rows(self, path):
        calls = _patch_transport(self, forbid=True)
        code, out, err = _run_main(self, ["queue", f"@{path}", "--dry-run", "--quiet"])
        return code, out, err, calls

    def test_bom_rows_file_parses(self):
        p = self.root / "bom.json"
        p.write_bytes(b"\xef\xbb\xbf" + json.dumps(self.ROW).encode("utf-8"))
        code, out, err, calls = self._quiet_rows(p)
        self.assertEqual(code, 0, err)
        self.assertEqual(calls, [])
        doc = json.loads(out)
        self.assertEqual(doc["positivePrompt"], "a paper boat")

    def test_bom_read_json_verbatim(self):
        p = self.root / "bomsteps.json"
        p.write_bytes(b"\xef\xbb\xbf" + json.dumps([{"seconds": 5}]).encode("utf-8"))
        self.assertEqual(deas_call.read_json_verbatim(f"@{p}", "--steps"), [{"seconds": 5}])

    def test_crlf_rows_file_parses(self):
        p = self.root / "crlf.json"
        p.write_bytes(('{\r\n  "model": "0123456789ab",\r\n  "mode": "t2i",'
                       '\r\n  "positivePrompt": "a paper boat"\r\n}\r\n').encode("utf-8"))
        code, out, err, calls = self._quiet_rows(p)
        self.assertEqual(code, 0, err)
        self.assertEqual(json.loads(out)["positivePrompt"], "a paper boat")

    def test_unicode_prompt_rides_verbatim(self):
        row = dict(self.ROW, positivePrompt="紙の船 \u2014 a paper boat \U0001f6a4")
        p = self.root / "uni.json"
        p.write_text(json.dumps(row, ensure_ascii=False), encoding="utf-8")
        code, out, err, calls = self._quiet_rows(p)
        self.assertEqual(code, 0, err)
        self.assertEqual(json.loads(out)["positivePrompt"], row["positivePrompt"])

    def test_oversize_prompt_wall_is_3(self):
        row = dict(self.ROW, positivePrompt="x" * 16_385)
        p = self.root / "big.json"
        p.write_text(json.dumps(row), encoding="utf-8")
        code, out, err, calls = self._quiet_rows(p)
        self.assertEqual(code, 3)
        self.assertEqual(calls, [])
        self.assertIn("16384", out + err)

    def test_over_128kib_body_wall_is_3(self):
        # The body crosses 128 KiB (131072 B) via a huge NEGATIVE prompt: the
        # prompt law wall (positivePrompt only, and it fires first in the
        # per-row preflight) stays silent, so the body-cap wall is the refuser.
        row = dict(self.ROW, negativePrompt="x" * 140_000)
        p = self.root / "huge.json"
        p.write_text(json.dumps(row), encoding="utf-8")
        code, out, err, calls = self._quiet_rows(p)
        self.assertEqual(code, 3)
        self.assertEqual(calls, [])
        self.assertIn("128 KiB", out + err)

    def test_at_with_no_path_is_3(self):
        with self.assertRaises(SystemExit) as ctx:
            deas_call.read_verbatim("@")
        self.assertEqual(ctx.exception.code, 3)

    def test_queue_at_no_path_is_3(self):
        _use_config(self)
        calls = _patch_transport(self, forbid=True)
        # read_verbatim raises SystemExit(3) DIRECTLY inside the dispatch; the
        # boundary folds the integer unchanged - no exception escapes main().
        code, out, err = _capture_main(["queue", "@", "--dry-run"])
        self.assertEqual(code, 3)
        self.assertEqual(calls, [])
        self.assertIn("unreadable", err)

    def test_directory_as_at_file_is_3_naming_the_path(self):
        err = io.StringIO()
        with redirect_stderr(err), self.assertRaises(SystemExit) as ctx:
            deas_call.read_verbatim(f"@{self.root}")
        self.assertEqual(ctx.exception.code, 3)
        self.assertIn(str(self.root), err.getvalue())
        self.assertIn("unreadable", err.getvalue())

    def test_non_utf8_at_file_is_3_naming_the_path(self):
        p = self.root / "bin.json"
        p.write_bytes(b"\xff\xfe\x00 not text")
        err = io.StringIO()
        with redirect_stderr(err), self.assertRaises(SystemExit) as ctx:
            deas_call.read_verbatim(f"@{p}")
        self.assertEqual(ctx.exception.code, 3)
        self.assertIn(str(p), err.getvalue())

    def test_backslash_windows_path_reads(self):
        p = self.root / "row file.json"
        p.write_text(json.dumps(self.ROW), encoding="utf-8")
        value = "@" + str(p)          # backslashes on Windows, native spelling
        if os.sep == "\\":
            self.assertIn("\\", value)
        self.assertEqual(json.loads(deas_call.read_verbatim(value)), self.ROW)
        code, out, err, calls = self._quiet_rows(str(p))
        self.assertEqual(code, 0, err)

    def test_literal_at_escape_rides_verbatim(self):
        # the surgical escape: '--@text' rides the text after the two dashes,
        # no file read.
        self.assertEqual(deas_call.read_verbatim("--@hello"), "@hello")
        self.assertEqual(deas_call.read_verbatim("--@a file.json"), "@a file.json")


# ═══════════════════════════════════════════════════════════════════════════
# PR12: the mask-vs-input geometry wall - offline, scripted fake transport only.
# The wall's law: a row carrying BOTH an input image and an inputMask gets the
# two PNG IHDR sizes compared client-side; unequal = rc 3 with NOTHING posted,
# unestablishable = a skip that never changes an exit code.
# ═══════════════════════════════════════════════════════════════════════════

IMG_PLACEMENT = "deas-inputs/hero.png"
MASK_PLACEMENT = "deas-masks/5b1c19b9-aa5e-4722-ac1d-3fdfd657ec5f.png"

# PR14: the paint door's fixtures (the spec carrier + the resolved answer).
PAINT_SPEC = {"lane": "inpaint", "width": 64, "height": 64,
              "brush": {"size": 8},
              "rects": [{"x": 0, "y": 0, "width": 8, "height": 8}]}
PAINT_SPEC_TEXT = json.dumps(PAINT_SPEC)
PAINT_ANSWER = {"ok": True, "lane": "inpaint", "slot": 3,
                "placement": MASK_PLACEMENT, "bytes": 4096, "sha256": HEX64,
                "paint": {"width": 64, "height": 64,
                          "brush": {"type": "round", "size": 8},
                          "rects": [{"x": 0, "y": 0, "width": 8, "height": 8}],
                          "blur": 0}}


def _png_head(width, height):
    """A real PNG's opening bytes: the 8-byte signature, then the FIRST chunk -
    its 4-byte big-endian length (13), type 'IHDR', and the first IHDR fields
    (width, height, big-endian) plus a few payload bytes."""
    return (b"\x89PNG\r\n\x1a\n" + (13).to_bytes(4, "big") + b"IHDR"
            + width.to_bytes(4, "big") + height.to_bytes(4, "big")
            + b"\x08\x06\x00\x00\x00")


def _files_key(placement):
    return ("GET", "/v1/files/inputs/" + urllib.parse.quote(placement, safe=""))


class TestPngSize(unittest.TestCase):
    """png_size: the stdlib IHDR parser - valid, truncated, non-PNG, the two
    extreme sizes, and the garbage shapes that must all fold to None."""

    def test_valid_header(self):
        self.assertEqual(deas_call.png_size(_png_head(1024, 768)), (1024, 768))

    def test_truncated_is_none(self):
        head = _png_head(64, 64)
        for cut in (b"", head[:8], head[:20], head[:23]):
            with self.subTest(length=len(cut)):
                self.assertIsNone(deas_call.png_size(cut))

    def test_non_png_is_none(self):
        self.assertIsNone(deas_call.png_size(b"GIF89a" + b"\x00" * 40))
        self.assertIsNone(deas_call.png_size(os.urandom(40)))
        self.assertIsNone(deas_call.png_size(b""))

    def test_max_canvas_size_is_returned_not_refused(self):
        # the plane's pixel law (8..=8192, <= 16.7 Mpx) is the backend's; the
        # parser REPORTS an 8192x8192 header, it never refuses it.
        self.assertEqual(deas_call.png_size(_png_head(8192, 8192)), (8192, 8192))

    def test_small_7x7_header_is_returned(self):
        # below the plane's 8px floor, still a perfectly valid PNG header.
        self.assertEqual(deas_call.png_size(_png_head(7, 7)), (7, 7))

    def test_garbage_shapes_are_none(self):
        sig = b"\x89PNG\r\n\x1a\n"
        self.assertIsNone(deas_call.png_size(
            sig + (13).to_bytes(4, "big") + b"PLTE" + b"\x00" * 16))   # wrong chunk type
        self.assertIsNone(deas_call.png_size(
            sig + (99).to_bytes(4, "big") + b"IHDR" + b"\x00" * 16))   # wrong length
        self.assertIsNone(deas_call.png_size(
            sig + (13).to_bytes(4, "big") + b"IHDR"
            + (0).to_bytes(4, "big") + (64).to_bytes(4, "big")))       # zero edge


class TestGeometryWall(unittest.TestCase):
    """The wall's classification: equal proceeds, unequal refuses with no POST,
    unfetchable skips, and both bypasses (the flag and the config key)."""

    def _row(self):
        return {"model": "0123456789ab", "mode": "inpaint",
                "positivePrompt": "a drinks machine restocked",
                "outputPrefix": "agent-call",
                "inputImage": IMG_PLACEMENT, "inputMask": MASK_PLACEMENT,
                "dials": {"denoise": 0.6}}

    def test_equal_sizes_proceeds(self):
        calls = _patch_transport(self, responses={
            _files_key(IMG_PLACEMENT): (200, _png_head(1024, 1024)),
            _files_key(MASK_PLACEMENT): (200, _png_head(1024, 1024)),
        })
        out, err = io.StringIO(), io.StringIO()
        with redirect_stdout(out), redirect_stderr(err):
            verdict = deas_call.geometry_gate(_cfg(), self._row())
        self.assertTrue(verdict)
        self.assertEqual(err.getvalue(), "")          # equal = silent proceed
        self.assertIn(("GET", "/v1/files/inputs/" + urllib.parse.quote(IMG_PLACEMENT, safe="")),
                      calls)
        self.assertFalse(any(m == "POST" for m, _ in calls))

    def test_unequal_sizes_refuse_and_no_post(self):
        calls = _patch_transport(self, responses={
            _files_key(IMG_PLACEMENT): (200, _png_head(1024, 1024)),
            _files_key(MASK_PLACEMENT): (200, _png_head(512, 512)),
        })
        err = io.StringIO()
        with redirect_stderr(err):
            verdict = deas_call.geometry_gate(_cfg(), self._row())
        self.assertFalse(verdict)
        text = err.getvalue()
        self.assertIn(MASK_PLACEMENT, text)          # both placements named...
        self.assertIn(IMG_PLACEMENT, text)
        self.assertIn("512x512", text)              # ...both sizes...
        self.assertIn("1024x1024", text)
        self.assertIn("re-draw/re-export", text)    # ...and the fix.
        self.assertEqual(calls.count(("GET", "/v1/files/inputs/"
                                      + urllib.parse.quote(IMG_PLACEMENT, safe=""))), 1)
        self.assertFalse(any(m == "POST" for m, _ in calls),
                         "the geometry refusal must never ask the request layer to POST")

    def test_run_job_refusal_is_rc3_with_pure_stdout(self):
        _quiet_on(self)
        calls = _patch_transport(self, responses={
            _files_key(IMG_PLACEMENT): (200, _png_head(1024, 1024)),
            _files_key(MASK_PLACEMENT): (200, _png_head(512, 512)),
        })
        out, err = io.StringIO(), io.StringIO()
        with redirect_stdout(out), redirect_stderr(err):
            code = deas_call.run_job(_cfg(), self._row(), [], True, "still", "anima")
        self.assertEqual(code, 3)
        self.assertEqual(out.getvalue(), "")         # stdout stays pure: NOTHING printed
        self.assertIn("inputMask", err.getvalue())
        self.assertFalse(any(m == "POST" for m, _ in calls))

    def test_unfetchable_mask_skips_and_proceeds(self):
        calls = _patch_transport(self, responses={
            _files_key(IMG_PLACEMENT): (200, _png_head(1024, 1024)),
            _files_key(MASK_PLACEMENT): (404, b'{"error":"NOT_FOUND"}'),
        })
        out, err = io.StringIO(), io.StringIO()
        with redirect_stdout(out), redirect_stderr(err):
            verdict = deas_call.geometry_gate(_cfg(), self._row())
        self.assertTrue(verdict)                    # a skip never refuses
        self.assertIn("geometry: skipped", err.getvalue())
        self.assertEqual(out.getvalue(), "")        # no document outside --quiet
        self.assertFalse(any(m == "POST" for m, _ in calls))

    def test_transport_failure_skips(self):
        def boom(cfg, method, path, data, timeout=None, **kw):
            raise deas_call.Transport("ConnectionRefusedError: dead plane")
        orig = deas_call.request_bytes
        deas_call.request_bytes = boom
        self.addCleanup(setattr, deas_call, "request_bytes", orig)
        err = io.StringIO()
        with redirect_stderr(err):
            verdict = deas_call.geometry_gate(_cfg(), self._row())
        self.assertTrue(verdict)
        self.assertIn("geometry: skipped", err.getvalue())

    def test_single_leg_rows_never_fetch(self):
        # a mask without an image, an image without a mask: no both-legs row,
        # no fetch, silent proceed - forbid=True arms fail-on-ANY-HTTP-call.
        _patch_transport(self, forbid=True)
        err = io.StringIO()
        with redirect_stderr(err):
            self.assertTrue(deas_call.geometry_gate(
                _cfg(), {"mode": "inpaint", "inputMask": MASK_PLACEMENT}))
            self.assertTrue(deas_call.geometry_gate(
                _cfg(), {"mode": "i2i", "inputImage": IMG_PLACEMENT}))
        self.assertEqual(err.getvalue(), "")

    # ── the bypasses, driven through main() like a real invocation ──

    def _inpaint_argv(self, extra=()):
        return ["still", "a drinks machine restocked", "--model", "anima",
                "--mode", "inpaint", "--input", IMG_PLACEMENT,
                "--input-mask", MASK_PLACEMENT, "--denoise", "0.6",
                "--dry-run", "--quiet", *extra]

    def _dry_run_responses(self):
        return {
            ("GET", "/v1/inputs"): _json200({"inputs": [{"name": IMG_PLACEMENT},
                                                         {"name": MASK_PLACEMENT}]}),
            ("GET", "/v1/defaults"): _json200({"preview": {"fields": []}}),
            _files_key(IMG_PLACEMENT): (200, _png_head(1024, 1024)),
            _files_key(MASK_PLACEMENT): (200, _png_head(512, 512)),
        }

    def test_flag_bypasses_the_wall(self):
        calls = _patch_transport(self, responses=self._dry_run_responses())
        code, out, err = _run_main(
            self, self._inpaint_argv(["--no-geometry-check"]),
            family_modes={"anima": ["t2i", "i2i", "inpaint"]})
        self.assertEqual(code, 0, err)
        self.assertFalse(any(p.startswith("/v1/files/inputs/") for _, p in calls),
                         "--no-geometry-check must skip the fetches entirely")
        json.loads(out)                             # the dry-run row still rides

    def test_config_key_bypasses_the_wall(self):
        calls = _patch_transport(self, responses=self._dry_run_responses())
        code, out, err = _run_main(
            self, self._inpaint_argv(), geometry_check=False,
            family_modes={"anima": ["t2i", "i2i", "inpaint"]})
        self.assertEqual(code, 0, err)
        self.assertFalse(any(p.startswith("/v1/files/inputs/") for _, p in calls),
                         'geometry_check:false must skip the fetches entirely')
        json.loads(out)

    def test_wall_fires_through_main_is_rc3(self):
        calls = _patch_transport(self, responses=self._dry_run_responses())
        code, out, err = _run_main(
            self, self._inpaint_argv(),
            family_modes={"anima": ["t2i", "i2i", "inpaint"]})
        self.assertEqual(code, 3)
        self.assertEqual(out, "")                 # stdout pure: refusal is stderr-only
        self.assertIn("re-draw/re-export", err)
        self.assertFalse(any(m == "POST" for m, _ in calls))


class TestGeometryQuietShape(unittest.TestCase):
    """The quiet-mode shape: the skip rides as ONE parseable NDJSON line, and
    the refusal keeps stdout pure (the sentence rides stderr only)."""

    def test_skip_document_is_one_parseable_line(self):
        _quiet_on(self)
        _patch_transport(self, responses={
            _files_key(IMG_PLACEMENT): (200, _png_head(1024, 1024)),
            _files_key(MASK_PLACEMENT): (404, b'{"error":"NOT_FOUND"}'),
        })
        row = {"mode": "inpaint", "inputImage": IMG_PLACEMENT,
               "inputMask": MASK_PLACEMENT}
        out, err = io.StringIO(), io.StringIO()
        with redirect_stdout(out), redirect_stderr(err):
            verdict = deas_call.geometry_gate(_cfg(), row)
        self.assertTrue(verdict)
        lines = out.getvalue().splitlines()
        self.assertEqual(len(lines), 1)            # exactly ONE line...
        doc = json.loads(lines[0])                  # ...that parses alone (NDJSON law)
        self.assertEqual(doc["geometry"], "skipped")
        self.assertTrue(doc["reason"])
        self.assertIn("geometry: skipped", err.getvalue())   # the note rides stderr too

    def test_refusal_keeps_stdout_pure_under_quiet(self):
        _quiet_on(self)
        _patch_transport(self, responses={
            _files_key(IMG_PLACEMENT): (200, _png_head(1024, 1024)),
            _files_key(MASK_PLACEMENT): (200, _png_head(512, 512)),
        })
        row = {"mode": "inpaint", "inputImage": IMG_PLACEMENT,
               "inputMask": MASK_PLACEMENT}
        out, err = io.StringIO(), io.StringIO()
        with redirect_stdout(out), redirect_stderr(err):
            verdict = deas_call.geometry_gate(_cfg(), row)
        self.assertFalse(verdict)
        self.assertEqual(out.getvalue(), "")       # stdout: nothing at all
        self.assertIn(MASK_PLACEMENT, err.getvalue())
        for poison in HUMAN_BYTES:                # no human bytes on the machine channel
            self.assertNotIn(poison, out.getvalue())


# ═══════════════════════════════════════════════════════════════════════════
# PR12 leg C: the mask buffer's machine surface - the three verbs' exit classes,
# the rc-3 wall matrix (nothing sent, proven with forbid=True), the slot form's
# passthrough + the geometry wall's slot-resolution leg, quiet purity per verb.
# The plane is DOWN: every case rides the scripted fake or a local fixture.
# ═══════════════════════════════════════════════════════════════════════════

MASK_ANSWER = {"ok": True, "lane": "inpaint", "slot": 3, "placement": MASK_PLACEMENT,
               "bytes": 4096, "sha256": HEX64}


def _held_row(lane, slot, placement=MASK_PLACEMENT):
    return {"lane": lane, "slot": slot, "state": "held", "placement": placement,
            "bytes": 4096, "sha256": HEX64, "createdAt": "2026-12-14T00:00:00Z",
            "lastUsedBy": "r-000001"}


def _free_row(lane, slot):
    return {"lane": lane, "slot": slot, "state": "free"}


def _mask_table(held=None):
    """The full 20-slot table: every slot of both lanes, the named (lane, slot)
    pairs held and the rest free - free slots included, the cap IS the count."""
    held = held or {}
    rows = []
    for lane in deas_call.MASK_LANES:
        for slot in range(1, deas_call.MASK_SLOTS_PER_LANE + 1):
            if (lane, slot) in held:
                rows.append(_held_row(lane, slot, held[(lane, slot)]))
            else:
                rows.append(_free_row(lane, slot))
    return {"ok": True, "count": len(rows), "rows": rows, "note": "the full table"}


def _quiet_main(case, argv, responses=None, forbid=False, cfg_over=None,
                expect_json=True, expect_rc=0, whole_doc=True):
    """The PR10d purity harness (the same law TestQuietPurityPerCommand._quiet
    carries): --quiet keeps stdout JSON-only, the rc is the expected class, and
    no HUMAN_BYTES ever ride the machine channel."""
    calls = _patch_transport(case, responses=responses, forbid=forbid)
    code, out, err = _run_main(case, list(argv) + ["--quiet"], **(cfg_over or {}))
    case.assertEqual(code, expect_rc, f"rc mismatch for {argv}: {err}")
    for poison in HUMAN_BYTES:
        case.assertNotIn(poison, out,
                         f"human bytes {poison!r} leaked into quiet stdout for {argv}")
    if expect_json and whole_doc:
        json.loads(out)          # the purity assertion: stdout is ONE document
    elif expect_json:
        for line in out.splitlines():   # PR10d-4 NDJSON: every line parses
            json.loads(line)
    else:
        case.assertEqual(out, "")  # the documented empty-stream shape
    return out, err, calls


class TestMaskSlotFormGrammar(unittest.TestCase):
    """The slot form's local grammar (one home: mask_slot_form /
    input_mask_problem) - the door's closed law mirrored (e16.rs
    resolve_mask_slots: prefix, third-segment refusal, lane vocabulary,
    canonical slot integer)."""

    def test_canonical_forms_parse(self):
        for lane in deas_call.MASK_LANES:
            for slot in range(1, deas_call.MASK_SLOTS_PER_LANE + 1):
                value = f"mask:{lane}/{slot}"
                self.assertEqual(deas_call.mask_slot_form(value), (lane, slot), value)

    def test_non_slot_values_are_not_slot_form(self):
        # placements ride untouched (e16.rs: the resolver never restates them);
        # the uppercase prefix is NOT the slot form - the door passes it through
        # to the fill wall, this mirror never interprets it.
        for value in ("deas-masks/5b1c19b9.png", "mask", "MASK:inpaint/1",
                      "mask:Inpaint/1", "", None, 3, b"mask:inpaint/1"):
            self.assertIsNone(deas_call.mask_slot_form(value), repr(value))

    def test_malformed_slot_forms_are_problems(self):
        # every class the door's FORM wall names: bad lane word, slot outside
        # 1..10, three segments, no slot, leading zero, whitespace - all rc 3
        # locally, nothing sent.
        for value in ("mask:style/1", "mask:INPAINT/1", "mask:inpaint/0",
                      "mask:inpaint/11", "mask:inpaint/-1", "mask:inpaint/01",
                      "mask:inpaint/", "mask:inpaint", "mask:/1",
                      "mask:inpaint/1/2", "mask:inpaint/ 1", "mask:inpaint/1 ",
                      "mask:regional/0", "mask:regional/10/1"):
            self.assertIsNotNone(deas_call.input_mask_problem(value), value)

    def test_placements_and_legal_forms_have_no_problem(self):
        for value in ("deas-masks/5b1c19b9-aa5e-4722-ac1d-3fdfd657ec5f.png",
                      "mask:inpaint/10", "mask:regional/1", "mask:inpaint/9",
                      "", None, 7):
            self.assertIsNone(deas_call.input_mask_problem(value), repr(value))

    def test_lane_word_wall(self):
        self.assertIsNone(deas_call.mask_lane_problem("inpaint"))
        self.assertIsNone(deas_call.mask_lane_problem("regional"))
        for bad in ("Inpaint", "REGIONAL", "style", "", None, 3):
            self.assertIsNotNone(deas_call.mask_lane_problem(bad), repr(bad))

    def test_slot_number_wall(self):
        for good in (1, 5, 10):
            self.assertIsNone(deas_call.mask_slot_problem(good))
        for bad in (0, 11, -1, True, "3", None, 3.0):
            self.assertIsNotNone(deas_call.mask_slot_problem(bad), repr(bad))


class TestMaskSet(unittest.TestCase):
    """mask set: the write door's exit classes + the rc-3 wall matrix (every
    local refusal proven with ZERO HTTP via forbid=True)."""

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)
        self.png = self.root / "mask.png"
        self.png.write_bytes(_png_head(1024, 1024) + b"\x00" * 16)
        self.gif = self.root / "mask.gif"
        self.gif.write_bytes(b"GIF89a" + b"\x00" * 40)
        self.empty = self.root / "empty.png"
        self.empty.write_bytes(b"")

    def test_happy_rides_the_resolved_answer(self):
        calls = _patch_transport(self, responses={
            ("POST", "/v1/masks"): _json200(MASK_ANSWER)})
        code, out, err = _run_main(self, ["mask", "set", str(self.png),
                                          "--lane", "inpaint", "--slot", "3"])
        self.assertEqual(code, 0, err)
        self.assertEqual(calls, [("POST", "/v1/masks")])
        doc = json.loads(out)
        self.assertEqual(doc["slot"], 3)                    # the RESOLVED slot
        self.assertEqual(doc["placement"], MASK_PLACEMENT)
        self.assertEqual(doc["sha256"], HEX64)

    def test_query_grammar_lane_and_optional_slot(self):
        seen = {}

        def fake(cfg, method, path, data=None, timeout=None, **kw):
            seen["call"] = (method, path)
            seen["data"] = data
            return (200, json.dumps(MASK_ANSWER).encode())

        original = deas_call.request_bytes
        deas_call.request_bytes = fake
        self.addCleanup(setattr, deas_call, "request_bytes", original)
        _use_config(self)
        code, out, err = _capture_main(["mask", "set", str(self.png),
                                        "--lane", "regional", "--slot", "7"])
        self.assertEqual(code, 0, err)
        self.assertEqual(seen["call"], ("POST", "/v1/masks?lane=regional&slot=7"))
        self.assertEqual(seen["data"], self.png.read_bytes())   # raw, no envelope
        _use_config(self)
        code, out, err = _capture_main(["mask", "set", str(self.png),
                                        "--lane", "inpaint"])
        self.assertEqual(code, 0, err)
        self.assertEqual(seen["call"], ("POST", "/v1/masks?lane=inpaint"))

    def test_door_refusal_classes_are_rc1(self):
        # the wire taxonomy: error = SCREAMING code, reason = camelCase word
        # (errors.rs) - the script rides the body verbatim, never reworded.
        scripted = {}

        def fake(cfg, method, path, data=None, timeout=None, **kw):
            return scripted["answer"]

        original = deas_call.request_bytes
        deas_call.request_bytes = fake
        self.addCleanup(setattr, deas_call, "request_bytes", original)
        _use_config(self)
        for status, code_word, reason in ((400, "BODY_INVALID", "bodyInvalid"),
                                          (409, "MASK_SLOT_BUSY", "maskSlotBusy"),
                                          (413, "CAP_EXCEEDED", "capExceeded"),
                                          (503, "MAINTENANCE_ACTIVE", "maintenanceActive")):
            with self.subTest(status=status):
                scripted["answer"] = (status, json.dumps(
                    {"error": code_word, "reason": reason,
                     "hint": "the door's own sentence"}).encode())
                code, out, err = _capture_main(
                    ["mask", "set", str(self.png), "--lane", "inpaint"])
                self.assertEqual(code, 1, err)             # the DOOR refused
                self.assertEqual(json.loads(out)["reason"], reason)

    def test_transport_is_rc2(self):
        def boom(cfg, method, path, data=None, timeout=None, **kw):
            raise deas_call.Transport("ConnectionRefusedError: dead plane")
        original = deas_call.request_bytes
        deas_call.request_bytes = boom
        self.addCleanup(setattr, deas_call, "request_bytes", original)
        _use_config(self)
        code, out, err = _capture_main(["mask", "set", str(self.png),
                                        "--lane", "inpaint"])
        self.assertEqual(code, 2)
        self.assertIn("transport", err)

    def test_missing_file_is_rc3_zero_http(self):
        _patch_transport(self, forbid=True)
        _use_config(self)
        code, out, err = _capture_main(["mask", "set", str(self.root / "gone.png"),
                                        "--lane", "inpaint"])
        self.assertEqual(code, 3)
        self.assertIn("not a file", err)

    def test_directory_is_rc3_zero_http(self):
        _patch_transport(self, forbid=True)
        _use_config(self)
        code, out, err = _capture_main(["mask", "set", str(self.root),
                                        "--lane", "inpaint"])
        self.assertEqual(code, 3)
        self.assertIn("not a file", err)

    def test_non_png_is_rc3_zero_http(self):
        _patch_transport(self, forbid=True)
        _use_config(self)
        code, out, err = _capture_main(["mask", "set", str(self.gif),
                                        "--lane", "inpaint"])
        self.assertEqual(code, 3)
        self.assertIn("not a PNG", err)

    def test_empty_file_is_rc3_zero_http(self):
        _patch_transport(self, forbid=True)
        _use_config(self)
        code, out, err = _capture_main(["mask", "set", str(self.empty),
                                        "--lane", "inpaint"])
        self.assertEqual(code, 3)
        self.assertIn("empty", err)

    def test_bad_lane_is_rc3_zero_http(self):
        _patch_transport(self, forbid=True)
        _use_config(self)
        for lane in ("style", "Inpaint", ""):
            with self.subTest(lane=lane):
                code, out, err = _capture_main(["mask", "set", str(self.png),
                                                "--lane", lane])
                self.assertEqual(code, 3)
                self.assertIn("mask lane", err)

    def test_slot_out_of_range_is_rc3_zero_http(self):
        _patch_transport(self, forbid=True)
        _use_config(self)
        for slot in ("0", "11", "-1"):
            with self.subTest(slot=slot):
                code, out, err = _capture_main(["mask", "set", str(self.png),
                                                "--lane", "inpaint", "--slot", slot])
                self.assertEqual(code, 3)
                self.assertIn("outside 1..=10", err)

    def test_non_integer_slot_is_argparse_rc2(self):
        # argparse usage errors escape main() as SystemExit(2) - the house law
        # (test_argparse_usage_is_2); forbid=True still proves zero HTTP.
        _patch_transport(self, forbid=True)
        _use_config(self)
        with self.assertRaises(SystemExit) as ctx:
            deas_call.main(["mask", "set", str(self.png),
                            "--lane", "inpaint", "--slot", "abc"])
        self.assertEqual(ctx.exception.code, 2)

    def test_missing_lane_is_argparse_rc2(self):
        _patch_transport(self, forbid=True)
        _use_config(self)
        with self.assertRaises(SystemExit) as ctx:
            deas_call.main(["mask", "set", str(self.png)])
        self.assertEqual(ctx.exception.code, 2)

    def test_dry_run_sends_nothing(self):
        # the house dry-run-doc pattern (test_quiet_upload_dry_run): under
        # --quiet stdout carries the plan document ALONE, the banner rides stderr.
        out, err, calls = _quiet_main(
            self, ["mask", "set", str(self.png), "--lane", "regional",
                   "--slot", "5", "--dry-run"], forbid=True)
        self.assertEqual(calls, [])
        doc = json.loads(out)
        self.assertEqual(doc["method"], "POST")
        self.assertEqual(doc["path"], "/v1/masks?lane=regional&slot=5")
        self.assertIn("mask.png", doc["body"])
        self.assertIn("DRY-RUN", err)                     # banner rides stderr

    def test_quiet_stdout_is_the_answer_document(self):
        out, err, calls = _quiet_main(
            self, ["mask", "set", str(self.png), "--lane", "inpaint", "--slot", "3"],
            responses={("POST", "/v1/masks"): _json200(MASK_ANSWER)})
        doc = json.loads(out)
        self.assertEqual(doc["lane"], "inpaint")
        self.assertEqual(doc["slot"], 3)
        self.assertEqual(doc["placement"], MASK_PLACEMENT)


class TestMaskList(unittest.TestCase):
    """mask list: the table rendering (human channel), the quiet document, the
    exit classes, and the verbatim fallbacks."""

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.table = _mask_table({("inpaint", 1): MASK_PLACEMENT,
                                  ("regional", 2): "deas-masks/" + "c" * 64 + ".png"})

    def test_human_table_renders_every_slot(self):
        _patch_transport(self, responses={("GET", "/v1/masks"): _json200(self.table)})
        _use_config(self)
        code, out, err = _capture_main(["mask", "list"])
        self.assertEqual(code, 0, err)
        self.assertIn("lane 'inpaint':", out)
        self.assertIn("lane 'regional':", out)
        self.assertIn(MASK_PLACEMENT, out)               # the held record's fields
        self.assertIn(HEX64[:12], out)
        self.assertIn("2026-12-14T00:00:00Z", out)
        self.assertIn("r-000001", out)
        self.assertIn("2/20 slots held", out)
        # every slot of both lanes rides: 20 slot lines, free slots included
        self.assertEqual(sum(1 for line in out.splitlines()
                             if line.strip().startswith("slot")), 20)
        self.assertIn("free", out)

    def test_quiet_rides_the_table_document(self):
        out, err, calls = _quiet_main(self, ["mask", "list"],
                                      responses={("GET", "/v1/masks"): _json200(self.table)})
        doc = json.loads(out)
        self.assertEqual(doc["count"], 20)
        self.assertEqual(len(doc["rows"]), 20)
        self.assertEqual({row["state"] for row in doc["rows"]}, {"free", "held"})
        self.assertNotIn("lane 'inpaint':", out)         # the table is the human channel

    def test_lane_filter_rides_the_query(self):
        seen = {}

        def fake(cfg, method, path, body=None, timeout=None, **kw):
            seen["path"] = path
            return (200, json.dumps(self.table).encode())

        original = deas_call.request
        deas_call.request = fake
        self.addCleanup(setattr, deas_call, "request", original)
        _use_config(self)
        code, out, err = _capture_main(["mask", "list", "--lane", "regional"])
        self.assertEqual(code, 0, err)
        self.assertEqual(seen["path"], "/v1/masks?lane=regional")

    def test_refusal_is_rc1_verbatim(self):
        body = json.dumps({"error": "MAINTENANCE_ACTIVE", "reason": "maintenanceActive",
                           "hint": "the ledger is unreadable"}).encode()
        _patch_transport(self, responses={("GET", "/v1/masks"): (503, body)})
        _use_config(self)
        code, out, err = _capture_main(["mask", "list"])
        self.assertEqual(code, 1)
        self.assertIn("maintenanceActive", out)

    def test_bad_lane_is_rc3_zero_http(self):
        _patch_transport(self, forbid=True)
        _use_config(self)
        code, out, err = _capture_main(["mask", "list", "--lane", "style"])
        self.assertEqual(code, 3)
        self.assertIn("mask lane", err)

    def test_non_json_body_rides_verbatim(self):
        _patch_transport(self, responses={("GET", "/v1/masks"): (200, b"not json")})
        _use_config(self)
        code, out, err = _capture_main(["mask", "list"])
        self.assertEqual(code, 0)
        self.assertIn("not json", out)

    def test_json_without_rows_rides_verbatim(self):
        _patch_transport(self, responses={("GET", "/v1/masks"): (200, b'{"ok":true}')})
        _use_config(self)
        code, out, err = _capture_main(["mask", "list"])
        self.assertEqual(code, 0)
        self.assertIn('{"ok":true}', out)               # raw body, unmangled

    def test_transport_is_rc2(self):
        def boom(cfg, method, path, body=None, timeout=None, **kw):
            raise deas_call.Transport("URLError: dead plane")
        original = deas_call.request
        deas_call.request = boom
        self.addCleanup(setattr, deas_call, "request", original)
        _use_config(self)
        code, out, err = _capture_main(["mask", "list"])
        self.assertEqual(code, 2)


class TestMaskGet(unittest.TestCase):
    """mask get: the byte door's law - required --out (never binary to stdout),
    the 404/409 taxonomy as rc 1, the Range passthrough, the rc-3 grammar."""

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)
        self.bytes = _png_head(1024, 1024) + b"\x00" * 16
        self.out = self.root / "sub" / "mask.png"

    def test_bytes_land_in_out(self):
        _patch_transport(self, responses={
            ("GET", "/v1/masks/inpaint/3"): (200, self.bytes)})
        _use_config(self)
        code, out, err = _capture_main(["mask", "get", "inpaint", "3",
                                        "--out", str(self.out)])
        self.assertEqual(code, 0, err)
        self.assertEqual(self.out.read_bytes(), self.bytes)
        self.assertIn(f"wrote {len(self.bytes)} bytes", out)   # note on stdout

    def test_quiet_stdout_is_empty_the_note_rides_stderr(self):
        out, err, calls = _quiet_main(
            self, ["mask", "get", "inpaint", "3", "--out", str(self.out)],
            responses={("GET", "/v1/masks/inpaint/3"): (200, self.bytes)},
            expect_json=False)
        self.assertIn("wrote", err)                     # the note moved to stderr
        self.assertEqual(self.out.read_bytes(), self.bytes)

    def test_free_slot_404_is_rc1_naming_the_taxonomy(self):
        body = json.dumps({"error": "ROUTE_NOT_FOUND", "reason": "routeNotFound",
                           "hint": "mask slot inpaint/3 is free - no mask is held "
                                   "there; GET /v1/masks lists all 20 slots"}).encode()
        _patch_transport(self, responses={("GET", "/v1/masks/inpaint/3"): (404, body)})
        _use_config(self)
        code, out, err = _capture_main(["mask", "get", "inpaint", "3",
                                        "--out", str(self.out)])
        self.assertEqual(code, 1)
        self.assertIn("routeNotFound", out)
        self.assertFalse(self.out.exists())            # a refusal never writes

    def test_swept_slot_404_is_rc1(self):
        body = json.dumps({"error": "ROUTE_NOT_FOUND", "reason": "routeNotFound",
                           "hint": "the slot's placement is not on the shelf: a bench "
                                   "sweep moves the whole input tree into .bench/"}).encode()
        _patch_transport(self, responses={("GET", "/v1/masks/inpaint/1"): (404, body)})
        _use_config(self)
        code, out, err = _capture_main(["mask", "get", "inpaint", "1",
                                        "--out", str(self.out)])
        self.assertEqual(code, 1)
        self.assertIn(".bench", out)

    def test_cap_restate_409_is_rc1(self):
        body = json.dumps({"error": "CAP_EXCEEDED", "reason": "capExceeded",
                           "hint": "the named file crosses the single-file download "
                                   "cap"}).encode()
        _patch_transport(self, responses={("GET", "/v1/masks/regional/2"): (409, body)})
        _use_config(self)
        code, out, err = _capture_main(["mask", "get", "regional", "2",
                                        "--out", str(self.out)])
        self.assertEqual(code, 1)
        self.assertIn("capExceeded", out)

    def test_partial_content_206_is_success(self):
        _patch_transport(self, responses={
            ("GET", "/v1/masks/inpaint/3"): (206, self.bytes[:29])})
        _use_config(self)
        code, out, err = _capture_main(["mask", "get", "inpaint", "3",
                                        "--out", str(self.out)])
        self.assertEqual(code, 0, err)
        self.assertEqual(self.out.read_bytes(), self.bytes[:29])

    def test_transport_is_rc2(self):
        def boom(cfg, method, path, data=None, timeout=None, **kw):
            raise deas_call.Transport("URLError: dead plane")
        original = deas_call.request_bytes
        deas_call.request_bytes = boom
        self.addCleanup(setattr, deas_call, "request_bytes", original)
        _use_config(self)
        code, out, err = _capture_main(["mask", "get", "inpaint", "3",
                                        "--out", str(self.out)])
        self.assertEqual(code, 2)

    def test_bad_lane_is_rc3_zero_http(self):
        _patch_transport(self, forbid=True)
        _use_config(self)
        for lane in ("style", "INPAINT", ""):
            with self.subTest(lane=lane):
                code, out, err = _capture_main(["mask", "get", lane, "3",
                                                "--out", str(self.out)])
                self.assertEqual(code, 3)

    def test_slot_out_of_range_is_rc3_zero_http(self):
        _patch_transport(self, forbid=True)
        _use_config(self)
        for slot in ("0", "11"):
            with self.subTest(slot=slot):
                code, out, err = _capture_main(["mask", "get", "inpaint", slot,
                                                "--out", str(self.out)])
                self.assertEqual(code, 3)
                self.assertIn("outside 1..=10", err)

    def test_out_is_required(self):
        _patch_transport(self, forbid=True)
        _use_config(self)
        with self.assertRaises(SystemExit) as ctx:   # argparse usage class
            deas_call.main(["mask", "get", "inpaint", "3"])
        self.assertEqual(ctx.exception.code, 2)

    def test_range_rides_the_header(self):
        seen = {}

        def fake(cfg, method, path, data=None, timeout=None, **kw):
            seen["headers"] = kw.get("headers")
            return (200, self.bytes)

        original = deas_call.request_bytes
        deas_call.request_bytes = fake
        self.addCleanup(setattr, deas_call, "request_bytes", original)
        _use_config(self)
        for spec, expected in (("0-65535", {"Range": "bytes=0-65535"}),
                               ("bytes=0-99", {"Range": "bytes=0-99"}),
                               ("0-0", {"Range": "bytes=0-0"})):
            with self.subTest(spec=spec):
                code, out, err = _capture_main(
                    ["mask", "get", "inpaint", "3", "--out", str(self.out),
                     "--range", spec])
                self.assertEqual(code, 0, err)
                self.assertEqual(seen["headers"], expected)

    def test_no_range_rides_no_header(self):
        seen = {}

        def fake(cfg, method, path, data=None, timeout=None, **kw):
            seen["headers"] = kw.get("headers")
            return (200, self.bytes)

        original = deas_call.request_bytes
        deas_call.request_bytes = fake
        self.addCleanup(setattr, deas_call, "request_bytes", original)
        _use_config(self)
        code, out, err = _capture_main(["mask", "get", "inpaint", "3",
                                        "--out", str(self.out)])
        self.assertEqual(code, 0, err)
        self.assertEqual(seen["headers"], {})

    def test_malformed_range_is_rc3_zero_http(self):
        _patch_transport(self, forbid=True)
        _use_config(self)
        for spec in ("abc", "5-1", "0-", "-5", "bytes=0-9-9", "0_1", "bytes="):
            with self.subTest(spec=spec):
                code, out, err = _capture_main(
                    ["mask", "get", "inpaint", "3", "--out", str(self.out),
                     "--range", spec])
                self.assertEqual(code, 3)


class TestMaskPaint(unittest.TestCase):
    """mask paint (PR14): the rasterizer door's local wall mirror + exit
    classes. Every rc-3 wall is proven with ZERO HTTP via forbid=True; the spec
    rides VERBATIM after the walls (law 1: the script only parses it)."""

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)

    def spec_text(self, **over):
        spec = json.loads(json.dumps(PAINT_SPEC))
        for key, value in over.items():
            if value is None:
                spec.pop(key, None)
            else:
                spec[key] = value
        return json.dumps(spec)

    def test_happy_rides_the_resolved_answer(self):
        calls = _patch_transport(self, responses={
            ("POST", "/v1/masks/paint"): _json200(PAINT_ANSWER)})
        code, out, err = _run_main(self, ["mask", "paint", self.spec_text()])
        self.assertEqual(code, 0, err)
        self.assertEqual(calls, [("POST", "/v1/masks/paint")])
        doc = json.loads(out)
        self.assertEqual(doc["slot"], 3)                    # the RESOLVED slot
        self.assertEqual(doc["placement"], MASK_PLACEMENT)
        self.assertEqual(doc["paint"]["brush"]["type"], "round")
        self.assertEqual(doc["paint"]["blur"], 0)

    def test_spec_rides_verbatim_and_the_query_never_does(self):
        seen = {}

        def fake(cfg, method, path, body=None, timeout=None, **kw):
            seen["call"] = (method, path)
            seen["body"] = body
            return (200, json.dumps(PAINT_ANSWER).encode())

        original = deas_call.request
        deas_call.request = fake
        self.addCleanup(setattr, deas_call, "request", original)
        _use_config(self)
        code, out, err = _capture_main(
            ["mask", "paint", self.spec_text(slot=4, blur=3)])
        self.assertEqual(code, 0, err)
        self.assertEqual(seen["call"], ("POST", "/v1/masks/paint"))
        self.assertNotIn("?", seen["call"][1], "the query string never rides")
        # The spec's fields ride untouched (law 1: never authored, never edited).
        self.assertEqual(seen["body"]["slot"], 4)
        self.assertEqual(seen["body"]["blur"], 3)
        self.assertEqual(seen["body"]["brush"], {"size": 8})

    def test_at_file_rides_and_a_missing_one_is_rc3(self):
        spec_path = self.root / "spec.json"
        spec_path.write_text(self.spec_text(slot=7), encoding="utf-8")
        calls = _patch_transport(self, responses={
            ("POST", "/v1/masks/paint"): _json200(PAINT_ANSWER)})
        code, out, err = _run_main(self, ["mask", "paint", f"@{spec_path}"])
        self.assertEqual(code, 0, err)
        self.assertEqual(calls, [("POST", "/v1/masks/paint")])
        # A missing @file is the same clean LOCAL class (rc 3, nothing sent).
        _patch_transport(self, forbid=True)
        _use_config(self)
        code, out, err = _capture_main(["mask", "paint", "@nope.json"])
        self.assertEqual(code, 3)
        self.assertIn("unreadable", err)

    def test_bad_json_and_non_object_specs_are_rc3(self):
        _patch_transport(self, forbid=True)
        _use_config(self)
        code, out, err = _capture_main(["mask", "paint", "{not json"])
        self.assertEqual(code, 3)
        self.assertIn("not valid JSON", err)
        for spec in ("[]", "3", '"lane"', "null", "true"):
            with self.subTest(spec=spec):
                code, out, err = _capture_main(["mask", "paint", spec])
                self.assertEqual(code, 3)
                self.assertIn("JSON object", err)

    def test_wall_matrix_is_rc3_zero_http(self):
        # Every law the door's grammar wall enforces, mirrored locally (R24):
        # the closed key set (BY NAME), the lane/slot vocabularies, the canvas
        # pair, the brush, the rects' containment, the strokes' bounds, the blur
        # pair and the at-least-one law. The work bound + the body cap ride the
        # door (not mirrored locally).
        _patch_transport(self, forbid=True)
        _use_config(self)
        cases = [
            (self.spec_text(color="red"), "color"),
            (json.dumps({"lane": "inpaint", "width": 64, "height": 64,
                         "brush": {"size": 8, "soft": 1},
                         "rects": [{"x": 0, "y": 0, "width": 8, "height": 8}]}), "soft"),
            (json.dumps({"lane": "inpaint", "width": 64, "height": 64,
                         "brush": {"size": 8},
                         "rects": [{"x": 0, "y": 0, "width": 8, "height": 8, "z": 1}]}), "unknown rect key"),
            (json.dumps({"lane": "inpaint", "width": 64, "height": 64,
                         "brush": {"size": 8},
                         "strokes": [{"points": [[1, 2]], "speed": 3}]}), "unknown stroke key"),
            (self.spec_text(lane="style"), "mask lane"),
            (self.spec_text(lane=None), "mask lane"),
            (self.spec_text(slot=0), "outside 1..=10"),
            (self.spec_text(slot=11), "outside 1..=10"),
            (self.spec_text(slot=True), "outside 1..=10"),
            (self.spec_text(width=4), "8..=8192"),
            (self.spec_text(width=12), "aligned to 8"),
            (self.spec_text(width=64.5), "float"),
            (self.spec_text(width=None), "width"),
            (self.spec_text(width=8192, height=8192), "16.7M"),
            (self.spec_text(brush={"size": 7}), "brush.size"),
            (self.spec_text(brush={"size": 8193}), "brush.size"),
            (self.spec_text(brush=None), "brush is REQUIRED"),
            (self.spec_text(brush={"size": 8, "type": "circle"}), "closed vocabulary"),
            (self.spec_text(brush={"size": 8, "ratio": 1.5}), "ratio"),
            (self.spec_text(brush={"size": 8, "ratio": 0.04}), "ratio"),
            (self.spec_text(brush={"size": 8, "width": 0}), "brush.width"),
            (self.spec_text(rects=[{"x": 60, "y": 0, "width": 8, "height": 8}]),
             "fully inside"),
            (self.spec_text(rects=[{"x": -1, "y": 0, "width": 8, "height": 8}]),
             "fully inside"),
            (self.spec_text(rects=[{"x": 0, "y": 0, "width": 0, "height": 8}]), ">= 1"),
            (self.spec_text(rects=[{"x": 0.5, "y": 0, "width": 8, "height": 8}]),
             "float"),
            (self.spec_text(rects=[{"x": 0, "y": 0, "width": 8, "height": 8}] * 11),
             "0..=10"),
            (self.spec_text(rects=[], strokes=[]), "strokes is refused"),
            (self.spec_text(rects=None, strokes=None), "at least one"),
            (self.spec_text(rects=[]), "at least one"),
            (self.spec_text(rects=None, strokes=[{"points": []}]), "1..=1000"),
            (self.spec_text(rects=None, strokes=[{"points": [[1, 2, 3]]}]),
             "integer pair"),
            (self.spec_text(rects=None, strokes=[{"points": [[1.5, 2]]}]), "i32"),
            (self.spec_text(rects=None, strokes=[{"points": [[2147483648, 0]]}]), "i32"),
            (self.spec_text(rects=None,
                            strokes=[{"points": [[i, 0] for i in range(1001)]}]),
             "1..=1000"),
            (self.spec_text(rects=None,
                            strokes=[{"points": [[1, 2]]}] * 11), "1..=10"),
            (self.spec_text(blur=32), "blur"),
            (self.spec_text(blur=-1), "blur"),
            (self.spec_text(blur=31.5), "blur"),
            (self.spec_text(width=32, height=24, blur=31), "min edge"),
            # Red-team W1: eraseStrokes without an eraser refuse BY NAME (the
            # strokes ride the eraser brush's geometry - without it they are a
            # silent no-op)
            (self.spec_text(rects=None,
                            eraseStrokes=[{"points": [[8, 8], [16, 16]]}]),
             "eraseStrokes is refused: the strokes ride the eraser"),
            # Red-team C2 mirror: the base rides the mask NAME law - traversal,
            # absolute form and foreign names refuse BY NAME
            (self.spec_text(base="../x.png"), "mask NAME"),
            (self.spec_text(base="/abs/x.png"), "mask NAME"),
            (self.spec_text(base="x.png"), "mask NAME"),
        ]
        for spec, needle in cases:
            with self.subTest(spec=spec[:60]):
                code, out, err = _capture_main(["mask", "paint", spec])
                self.assertEqual(code, 3, err)
                self.assertIn(needle, err)

    def test_strokes_only_and_empty_rects_are_legal(self):
        # An empty rects array is legal ONLY beside a non-empty strokes (R8).
        calls = _patch_transport(self, responses={
            ("POST", "/v1/masks/paint"): _json200(PAINT_ANSWER)})
        spec = json.dumps({"lane": "inpaint", "width": 64, "height": 64,
                           "brush": {"type": "line", "size": 16},
                           "rects": [], "strokes": [{"points": [[4, 4], [60, 28]]}],
                           "blur": 3})
        code, out, err = _run_main(self, ["mask", "paint", spec])
        self.assertEqual(code, 0, err)
        self.assertEqual(calls, [("POST", "/v1/masks/paint")])

    def test_dry_run_sends_nothing(self):
        # the house dry-run-doc pattern: under --quiet stdout carries the plan
        # document ALONE (the spec rides as the body), the banner rides stderr.
        out, err, calls = _quiet_main(
            self, ["mask", "paint", self.spec_text(slot=5), "--dry-run"], forbid=True)
        self.assertEqual(calls, [])
        doc = json.loads(out)
        self.assertEqual(doc["method"], "POST")
        self.assertEqual(doc["path"], "/v1/masks/paint")
        self.assertEqual(doc["body"]["slot"], 5)
        self.assertIn("DRY-RUN", err)

    def test_quiet_stdout_is_the_answer_document(self):
        out, err, calls = _quiet_main(
            self, ["mask", "paint", self.spec_text()],
            responses={("POST", "/v1/masks/paint"): _json200(PAINT_ANSWER)})
        doc = json.loads(out)
        self.assertEqual(doc["lane"], "inpaint")
        self.assertEqual(doc["slot"], 3)
        self.assertEqual(doc["paint"]["brush"]["type"], "round")

    def test_door_refusal_classes_are_rc1(self):
        # the wire taxonomy rides verbatim (errors.rs) - never reworded.
        scripted = {}

        def fake(cfg, method, path, body=None, timeout=None, **kw):
            return scripted["answer"]

        original = deas_call.request
        deas_call.request = fake
        self.addCleanup(setattr, deas_call, "request", original)
        _use_config(self)
        for status, code_word, reason in ((400, "BODY_INVALID", "bodyInvalid"),
                                          (409, "MASK_SLOT_BUSY", "maskSlotBusy"),
                                          (413, "CAP_EXCEEDED", "capExceeded"),
                                          (503, "MAINTENANCE_ACTIVE", "maintenanceActive")):
            with self.subTest(status=status):
                scripted["answer"] = (status, json.dumps(
                    {"error": code_word, "reason": reason,
                     "hint": "the door's own sentence"}).encode())
                code, out, err = _capture_main(["mask", "paint", self.spec_text()])
                self.assertEqual(code, 1, err)             # the DOOR refused
                self.assertEqual(json.loads(out)["reason"], reason)

    def test_transport_is_rc2(self):
        def boom(cfg, method, path, body=None, timeout=None, **kw):
            raise deas_call.Transport("ConnectionRefusedError: dead plane")
        original = deas_call.request
        deas_call.request = boom
        self.addCleanup(setattr, deas_call, "request", original)
        _use_config(self)
        code, out, err = _capture_main(["mask", "paint", self.spec_text()])
        self.assertEqual(code, 2)
        self.assertIn("transport", err)

    def test_missing_spec_is_argparse_rc2(self):
        _patch_transport(self, forbid=True)
        _use_config(self)
        with self.assertRaises(SystemExit) as ctx:
            deas_call.main(["mask", "paint"])
        self.assertEqual(ctx.exception.code, 2)


class TestSlotFormGeometryWall(unittest.TestCase):
    """The geometry wall's slot-resolution leg: a slot form resolves through the
    lane table, the held slot's placement rides the existing capped fetch, and
    every resolution failure SKIPs exactly like an unfetchable placement."""

    def _row(self, mask="mask:inpaint/3"):
        return {"model": "0123456789ab", "mode": "inpaint",
                "positivePrompt": "a drinks machine restocked",
                "outputPrefix": "agent-call",
                "inputImage": IMG_PLACEMENT, "inputMask": mask,
                "dials": {"denoise": 0.6}}

    def _responses(self, mask_head, lane_table=None):
        return {
            _files_key(IMG_PLACEMENT): (200, _png_head(1024, 1024)),
            _files_key(MASK_PLACEMENT): (200, mask_head),
            ("GET", "/v1/masks"): _json200(
                lane_table if lane_table is not None
                else _mask_table({("inpaint", 3): MASK_PLACEMENT})),
        }

    def test_held_slot_equal_sizes_proceed(self):
        calls = _patch_transport(self, responses=self._responses(_png_head(1024, 1024)))
        err = io.StringIO()
        with redirect_stderr(err):
            verdict = deas_call.geometry_gate(_cfg(), self._row())
        self.assertTrue(verdict)
        self.assertEqual(err.getvalue(), "")           # equal = silent proceed
        self.assertIn(("GET", "/v1/masks"), calls)     # the lane table was consulted
        self.assertFalse(any(m == "POST" for m, _ in calls))

    def test_held_slot_unequal_sizes_refuse_with_the_slot_fix(self):
        calls = _patch_transport(self, responses=self._responses(_png_head(512, 512)))
        err = io.StringIO()
        with redirect_stderr(err):
            verdict = deas_call.geometry_gate(_cfg(), self._row())
        self.assertFalse(verdict)
        text = err.getvalue()
        self.assertIn("mask:inpaint/3", text)          # the slot form is named...
        self.assertIn("mask set", text)               # ...with the buffer's fix door
        self.assertIn("re-draw/re-export", text)
        self.assertIn("512x512", text)
        self.assertIn("1024x1024", text)
        self.assertFalse(any(m == "POST" for m, _ in calls),
                         "the geometry refusal must never ask the request layer to POST")

    def test_free_slot_skips_without_touching_the_files_door(self):
        calls = _patch_transport(self, responses={
            _files_key(IMG_PLACEMENT): (200, _png_head(1024, 1024)),
            ("GET", "/v1/masks"): _json200(_mask_table()),   # every slot free
        })
        err = io.StringIO()
        with redirect_stderr(err):
            verdict = deas_call.geometry_gate(_cfg(), self._row())
        self.assertTrue(verdict)                      # a skip never refuses
        self.assertIn("geometry: skipped", err.getvalue())
        self.assertIn("not held", err.getvalue())
        self.assertNotIn(_files_key(MASK_PLACEMENT), calls)  # never fetched
        self.assertFalse(any(m == "POST" for m, _ in calls))

    def test_transport_failure_on_the_table_skips(self):
        def fake(cfg, method, path, body=None, timeout=None, **kw):
            if path.startswith("/v1/masks"):
                raise deas_call.Transport("ConnectionRefusedError: dead plane")
            return (200, _png_head(1024, 1024))
        orig_request, orig_bytes = deas_call.request, deas_call.request_bytes
        deas_call.request = fake
        deas_call.request_bytes = fake
        self.addCleanup(setattr, deas_call, "request", orig_request)
        self.addCleanup(setattr, deas_call, "request_bytes", orig_bytes)
        err = io.StringIO()
        with redirect_stderr(err):
            verdict = deas_call.geometry_gate(_cfg(), self._row())
        self.assertTrue(verdict)
        self.assertIn("geometry: skipped", err.getvalue())
        self.assertIn("did not answer", err.getvalue())

    def test_non_2xx_table_skips(self):
        _patch_transport(self, responses={
            _files_key(IMG_PLACEMENT): (200, _png_head(1024, 1024)),
            ("GET", "/v1/masks"): (503, b'{"error":"MAINTENANCE_ACTIVE"}'),
        })
        err = io.StringIO()
        with redirect_stderr(err):
            verdict = deas_call.geometry_gate(_cfg(), self._row())
        self.assertTrue(verdict)
        self.assertIn("HTTP 503", err.getvalue())

    def test_held_row_without_placement_skips(self):
        table = _mask_table()
        for row in table["rows"]:
            if row["lane"] == "inpaint" and row["slot"] == 3:
                row["state"] = "held"                 # a held record, no placement
        _patch_transport(self, responses={
            _files_key(IMG_PLACEMENT): (200, _png_head(1024, 1024)),
            ("GET", "/v1/masks"): _json200(table),
        })
        err = io.StringIO()
        with redirect_stderr(err):
            verdict = deas_call.geometry_gate(_cfg(), self._row())
        self.assertTrue(verdict)
        self.assertIn("carries no placement", err.getvalue())

    def test_malformed_slot_form_skips_without_http(self):
        # the row-grammar wall owns the refusal; the wall itself can only skip
        # (forbid=True proves ZERO HTTP for every malformed class).
        _patch_transport(self, forbid=True)
        for mask in ("mask:style/1", "mask:inpaint/0", "mask:inpaint/1/2",
                     "mask:inpaint"):
            with self.subTest(mask=mask):
                err = io.StringIO()
                with redirect_stderr(err):
                    verdict = deas_call.geometry_gate(_cfg(), self._row(mask))
                self.assertTrue(verdict)
                self.assertIn("not a legal slot form", err.getvalue())

    def test_quiet_skip_document_for_a_slot_form(self):
        _quiet_on(self)
        _patch_transport(self, responses={
            _files_key(IMG_PLACEMENT): (200, _png_head(1024, 1024)),
            ("GET", "/v1/masks"): _json200(_mask_table()),   # slot 3 free
        })
        out, err = io.StringIO(), io.StringIO()
        with redirect_stdout(out), redirect_stderr(err):
            verdict = deas_call.geometry_gate(_cfg(), self._row())
        self.assertTrue(verdict)
        lines = out.getvalue().splitlines()
        self.assertEqual(len(lines), 1)            # exactly ONE line...
        doc = json.loads(lines[0])                  # ...that parses alone (NDJSON law)
        self.assertEqual(doc["geometry"], "skipped")
        self.assertIn("mask:inpaint/3", doc["reason"])
        self.assertIn("geometry: skipped", err.getvalue())   # the note rides stderr too


class TestSlotFormRows(unittest.TestCase):
    """The slot form in row shaping: passthrough (still + queue rows), the rc-3
    grammar matrix on both paths, and the wall firing through main()."""

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)
        self.rows = self.root / "rows.json"

    def _write_rows(self, row):
        self.rows.write_text(json.dumps(row), encoding="utf-8")
        return "@" + str(self.rows)

    def _inpaint_argv(self, mask, extra=()):
        return ["still", "a drinks machine restocked", "--model", "anima",
                "--mode", "inpaint", "--input", IMG_PLACEMENT,
                "--input-mask", mask, "--denoise", "0.6", "--dry-run", *extra]

    # the wall-check's family-mode mirror needs inpaint declared (the fake config
    # ships only t2i/i2i for anima)
    _CFG_OVER = {"family_modes": {"anima": ["t2i", "i2i", "inpaint"]}}

    def _wall_responses(self, mask_head):
        # the dry-run's wall-check consults the sheet + the inputs shelf; the
        # geometry wall consults the lane table + both heads.
        return {
            ("GET", "/v1/defaults"): _json200({"preview": {"fields": []}}),
            ("GET", "/v1/inputs"): _json200({"inputs": [{"name": IMG_PLACEMENT}]}),
            ("GET", "/v1/masks"): _json200(_mask_table({("inpaint", 3): MASK_PLACEMENT})),
            _files_key(IMG_PLACEMENT): (200, _png_head(1024, 1024)),
            _files_key(MASK_PLACEMENT): (200, mask_head),
        }

    def test_still_dry_run_rides_the_slot_form_verbatim(self):
        out, err, calls = _quiet_main(
            self, self._inpaint_argv("mask:inpaint/3"),
            responses=self._wall_responses(_png_head(1024, 1024)),
            cfg_over=self._CFG_OVER)
        doc = json.loads(out)                       # the dry-run row, one line
        self.assertEqual(doc["inputMask"], "mask:inpaint/3")   # passthrough, verbatim
        self.assertEqual(doc["inputImage"], IMG_PLACEMENT)
        self.assertFalse(any(m == "POST" for m, _ in calls),
                         "a dry-run queues nothing")
        self.assertIn(("GET", "/v1/masks"), calls)  # the wall resolved the slot

    def test_still_wall_fires_through_main_is_rc3(self):
        out, err, calls = _quiet_main(
            self, self._inpaint_argv("mask:inpaint/3"),
            responses=self._wall_responses(_png_head(512, 512)),
            expect_rc=3, expect_json=False, cfg_over=self._CFG_OVER)
        self.assertEqual(out, "")                  # stdout pure: refusal is stderr-only
        self.assertIn("re-draw/re-export", err)
        self.assertIn("mask set", err)
        self.assertFalse(any(m == "POST" for m, _ in calls))

    def test_still_malformed_slot_form_is_rc3_zero_http(self):
        _patch_transport(self, forbid=True)
        _use_config(self)
        for mask in ("mask:style/1", "mask:inpaint/0", "mask:inpaint/11",
                     "mask:inpaint/1/2", "mask:inpaint", "mask:inpaint/01"):
            with self.subTest(mask=mask):
                code, out, err = _capture_main(self._inpaint_argv(mask))
                self.assertEqual(code, 3)
                self.assertIn("slot form", err)

    def test_placement_form_rides_untouched(self):
        # the slot-form wall never reinterprets a placement name.
        responses = {
            ("GET", "/v1/defaults"): _json200({"preview": {"fields": []}}),
            ("GET", "/v1/inputs"): _json200({"inputs": [{"name": IMG_PLACEMENT}]}),
            _files_key(IMG_PLACEMENT): (200, _png_head(1024, 1024)),
            _files_key(MASK_PLACEMENT): (200, _png_head(1024, 1024)),
        }
        out, err, calls = _quiet_main(self, self._inpaint_argv(MASK_PLACEMENT),
                                      responses=responses, cfg_over=self._CFG_OVER)
        doc = json.loads(out)
        self.assertEqual(doc["inputMask"], MASK_PLACEMENT)
        self.assertFalse(any(p == "/v1/masks" for _, p in calls),
                         "a placement form never consults the slot table")

    def test_queue_row_slot_form_rides_verbatim_to_the_door(self):
        row = {"model": "0123456789ab", "mode": "inpaint",
               "positivePrompt": "a drinks machine restocked",
               "outputPrefix": "agent-call",
               "inputImage": IMG_PLACEMENT, "inputMask": "mask:regional/7",
               "dials": {"denoise": 0.6}}
        placement = "deas-masks/" + "c" * 64 + ".png"
        posted = []

        def fake(cfg, method, path, body=None, timeout=None, **kw):
            key = (method.upper(), path.split("?")[0])
            if key == ("POST", "/v1/queue"):
                posted.append(body)
                return (200, json.dumps({"ok": True, "id": "r-1",
                                         "status": "queued"}).encode())
            if key == ("GET", "/v1/masks"):
                return (200, json.dumps(
                    _mask_table({("regional", 7): placement})).encode())
            if key == _files_key(IMG_PLACEMENT):
                return (200, _png_head(1024, 1024))
            if key == _files_key(placement):
                return (200, _png_head(1024, 1024))
            raise AssertionError(f"unscripted request: {key}")

        orig_request, orig_bytes = deas_call.request, deas_call.request_bytes
        deas_call.request = fake
        deas_call.request_bytes = fake
        self.addCleanup(setattr, deas_call, "request", orig_request)
        self.addCleanup(setattr, deas_call, "request_bytes", orig_bytes)
        _use_config(self)
        code, out, err = _capture_main(["queue", self._write_rows(row)])
        self.assertEqual(code, 0, err)
        self.assertEqual(len(posted), 1)
        # the plane receives the SLOT FORM - it resolves the slot server-side
        self.assertEqual(posted[0]["inputMask"], "mask:regional/7")

    def test_queue_malformed_slot_form_is_rc3_zero_http(self):
        row = {"model": "0123456789ab", "mode": "inpaint",
               "positivePrompt": "a drinks machine restocked",
               "inputImage": IMG_PLACEMENT, "inputMask": "mask:inpaint/1/2",
               "dials": {"denoise": 0.6}}
        _patch_transport(self, forbid=True)
        _use_config(self)
        for dry in ([], ["--dry-run"]):
            with self.subTest(dry=dry):
                code, out, err = _capture_main(
                    ["queue", self._write_rows(row), *dry])
                self.assertEqual(code, 3)          # the grammar fires BEFORE the run
                self.assertIn("slot form", err)
                self.assertEqual(out, "")         # nothing printed, nothing sent

    def test_queue_real_path_blank_prompt_is_rc3_zero_http(self):
        # Red-team: the @file verbatim path ran only the mask/regions/invoke/
        # geometry gates before POSTing — a blank-prompt row queued on the REAL
        # path while --dry-run said rc 3. The same fold as run_job now fires on
        # the per-row preflight: rc 3, nothing sent (the row carries no input
        # legs, so every other gate skips and the prompt wall is the refuser).
        row = {"model": "0123456789ab", "mode": "t2i",
               "positivePrompt": "   ", "outputPrefix": "agent-call"}
        _patch_transport(self, forbid=True)
        _use_config(self)
        code, out, err = _capture_main(["queue", self._write_rows(row)])
        self.assertEqual(code, 3)
        self.assertIn("prompt is blank", err)
        self.assertEqual(out, "")                 # stdout pure: refusal is stderr-only


# ═══════════════════════════════════════════════════════════════════════════
# PR13 stage 1: the regions row grammar - the door's closed laws mirrored
# LOCALLY (jobs.rs compile + fill_plane check_passthrough_shape), rc-3-proven
# zero-HTTP refusals, and the verbatim ride through the queue door.
# ═══════════════════════════════════════════════════════════════════════════

class TestRegionsGrammar(unittest.TestCase):
    """The regions grammar's local mirror: one home per law (regions_problems),
    the same closed vocabularies as the door, grammar BEFORE existence."""

    AREA = {"x": 0.0, "y": 0.0, "width": 0.5, "height": 0.5}
    MASK = "deas-masks/5b1c19b9-aa5e-4722-ac1d-3fdfd657ec5f.png"

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)
        self.rows = self.root / "rows.json"

    def _write_rows(self, row):
        self.rows.write_text(json.dumps(row), encoding="utf-8")
        return "@" + str(self.rows)

    def test_absent_key_is_no_work(self):
        self.assertEqual(deas_call.regions_problems(None), [])

    def test_the_good_shapes_have_no_problem(self):
        good = [
            [{"mask": self.MASK, "prompt": "x"}],
            [{"area": self.AREA, "prompt": "x"}],
            [{"mask": "mask:inpaint/3", "prompt": "x", "weight": 0.5, "order": 2}],
            [{"mask": "mask:regional/10", "prompt": "x"}],
            [{"area": {"x": 0.5, "y": 0.5, "width": 0.5, "height": 0.5},
              "prompt": "x", "weight": 10, "order": 0}],
            [{"area": {"x": 0, "y": 0, "width": 1, "height": 1}, "prompt": "x"}],
        ]
        for regions in good:
            self.assertEqual(deas_call.regions_problems(regions), [])

    def test_the_bad_classes_name_their_law(self):
        # (value, needle the refusal must carry)
        bad = [
            ([], "1..8"),
            ("regions", "array"),
            ({"mask": self.MASK, "prompt": "x"}, "array"),
        ]
        for regions, needle in bad:
            problems = deas_call.regions_problems(regions)
            self.assertTrue(problems, repr(regions))
            self.assertTrue(any(needle in p for p in problems),
                            f"{regions}: {problems}")
        nine = [{"area": self.AREA, "prompt": f"r{n}"} for n in range(9)]
        self.assertTrue(any("cap" in p for p in deas_call.regions_problems(nine)))
        # the closed entry keys, BY NAME
        problems = deas_call.regions_problems(
            [{"area": self.AREA, "prompt": "x", "priority": 1}])
        self.assertTrue(any("priority" in p for p in problems), problems)
        # the exactly-one locator law, both directions
        for regions in ([{"prompt": "x"}],
                        [{"mask": self.MASK, "area": self.AREA, "prompt": "x"}]):
            problems = deas_call.regions_problems(regions)
            self.assertTrue(any("exactly one locator" in p for p in problems),
                            problems)
        # the area bounds
        for area in ({"x": 0, "y": 0, "width": 0},
                     {"x": 0.6, "y": 0, "width": 0.5, "height": 0.5},
                     {"x": 0, "y": 0, "width": 1.5, "height": 0.5},
                     {"x": 0, "y": 0, "width": 0.5},
                     {"x": "0", "y": 0, "width": 0.5, "height": 0.5}):
            problems = deas_call.regions_problems(
                [{"area": area, "prompt": "x"}])
            self.assertTrue(problems, repr(area))
        # the prompt laws (the same cap the global prompts carry)
        for prompt in ("", 5, None, "x" * 16_385, "nul\u0000here"):
            problems = deas_call.regions_problems(
                [{"area": self.AREA, "prompt": prompt}])
            self.assertTrue(problems, repr(prompt))
        # weight/order laws
        for weight in (-0.1, 10.1, "1", None, True):
            problems = deas_call.regions_problems(
                [{"area": self.AREA, "prompt": "x", "weight": weight}])
            self.assertTrue(problems, repr(weight))
        for order in (-1, 1.5, "1", None, True):
            problems = deas_call.regions_problems(
                [{"area": self.AREA, "prompt": "x", "order": order}])
            self.assertTrue(problems, repr(order))
        # the malformed slot form, named by seat
        problems = deas_call.regions_problems(
            [{"mask": "mask:style/1", "prompt": "x"}])
        self.assertTrue(any("regions[0].mask" in p for p in problems), problems)
        self.assertTrue(any("slot form" in p for p in problems), problems)

    def test_regions_mode_wall_mirror(self):
        # PR13 stage 3 (owner direction 2026-12-15): inpaint ADMITS regions now - the
        # inpaint leg preserves the unmasked source while the regions chain pushes
        # multiple prompts into the edited sections in one render. mode_forbid_problems
        # is presence-based, so an inpaint row carrying regions has no forbiddance.
        row = {"mode": "inpaint", "regions": [{"area": self.AREA, "prompt": "x"}]}
        self.assertEqual(deas_call.mode_forbid_problems(row), [])
        # N9 (orchestrator ruling): the upscale mode STILL refuses it - at the mode's
        # denoise-0 floor a region conditioning can never be visible, so the key would
        # be a silent no-op there.
        row = {"mode": "upscale", "regions": [{"area": self.AREA, "prompt": "x"}]}
        problems = deas_call.mode_forbid_problems(row)
        self.assertEqual(len(problems), 1, problems)
        self.assertIn("mode 'upscale' does not run key 'regions'", problems[0])
        # the image modes that run it carry no forbiddance
        for mode in ("t2i", "i2i", "refine", "inpaint"):
            row = {"mode": mode, "regions": [{"area": self.AREA, "prompt": "x"}]}
            self.assertEqual(deas_call.mode_forbid_problems(row), [], mode)

    def test_the_mask_seat_type_check(self):
        # M4: the mask seat's FREE type check - a non-string mask refuses HERE
        # (the door's mask law reads a string or refuses; the mirror never
        # silently passes one). The placement law itself (uuid vs sha256 form)
        # is NOT restated here - the door's mask_name owns it.
        for value in (5, None, True, ["deas-masks/x.png"], {"a": 1}):
            problems = deas_call.regions_problems([{"mask": value, "prompt": "x"}])
            self.assertTrue(problems, repr(value))
            self.assertTrue(any("regions[0].mask" in p and "string" in p
                                for p in problems), problems)
        # both legal string forms ride untouched (grammar only, no placement law)
        self.assertEqual(deas_call.regions_problems(
            [{"mask": "deas-masks/5b1c19b9-aa5e-4722-ac1d-3fdfd657ec5f.png", "prompt": "x"}]), [])
        self.assertEqual(deas_call.regions_problems(
            [{"mask": "deas-masks/"
                   "3f2b1c4d5e6f4a7b8c9d0e1f2a3b4c5d6e7f8a9b0c1d2e3f4a5b6c7d8e9f0a1b.png",
              "prompt": "x"}]), [])

    def test_the_style_grammar(self):
        # PR13 stage 2 leg A — the per-entry `style`: the closed vocabulary, the
        # mask-shaped law and the per-row mechanism law are LOCAL (the entry
        # carries every fact they read); the anima-only family gate is DOOR-SIDE
        # ONLY (the same posture as the area-on-temporal wall — which family a
        # row resolves to is not a fact the regions entries or a bare handle
        # carry; the door refuses it and names the law).
        self.assertEqual(deas_call.regions_problems(
            [{"mask": self.MASK, "prompt": "x", "style": "invoke"}]), [])
        self.assertEqual(deas_call.regions_problems(
            [{"mask": self.MASK, "prompt": "x", "style": "stock"}]), [])
        self.assertEqual(deas_call.regions_problems(
            [{"mask": self.MASK, "prompt": "x"}]), [], "absent style is no work")
        # the closed vocabulary, BY NAME
        for style in ("turbo", "Stock", "INVOKE", "", 1, None, True):
            problems = deas_call.regions_problems(
                [{"mask": self.MASK, "prompt": "x", "style": style}])
            self.assertTrue(problems, repr(style))
            self.assertTrue(any("style" in p for p in problems), problems)
        # the mask-shaped law: an area locator beside "invoke" refuses
        problems = deas_call.regions_problems(
            [{"area": self.AREA, "prompt": "x", "style": "invoke"}])
        self.assertTrue(any("mask-shaped" in p for p in problems), problems)
        # the per-row mechanism law: an explicit "stock" beside an "invoke"
        problems = deas_call.regions_problems([
            {"mask": self.MASK, "prompt": "x", "style": "invoke"},
            {"mask": self.MASK, "prompt": "y", "style": "stock"},
        ])
        self.assertTrue(any("per-row" in p for p in problems), problems)
        # the invoke arm with several mask entries is clean (the mixed law reads
        # EXPLICIT styles only - absent ones ride the row's arm)
        self.assertEqual(deas_call.regions_problems([
            {"mask": self.MASK, "prompt": "x", "style": "invoke"},
            {"mask": self.MASK, "prompt": "y"},
        ]), [])

    def test_the_invoke_weight_cap(self):
        # PR13 stage 2 leg B - the MEASURED invoke weight cap: weight is a row-local
        # fact (unlike the family gate), so the script computes the same refusal the
        # door and both compilers would (rc 3, nothing sent). The cap fires only for
        # a weight the range law ABOVE admitted (finite, 0..=10) - the same gating as
        # the door, where the range law answers first. Refuse BY NAME, never clamp.
        # the measured ceiling admits, and the floor stays 0
        self.assertEqual(deas_call.regions_problems(
            [{"mask": self.MASK, "prompt": "x", "style": "invoke", "weight": 2.0}]), [])
        self.assertEqual(deas_call.regions_problems(
            [{"mask": self.MASK, "prompt": "x", "style": "invoke", "weight": 0}]), [])
        # the measured band refuses, by name: just over, the measured black, the cap
        for weight in (2.1, 3, 10):
            problems = deas_call.regions_problems(
                [{"mask": self.MASK, "prompt": "x", "style": "invoke", "weight": weight}])
            self.assertTrue(problems, repr(weight))
            self.assertTrue(any("caps weight at 2.0" in p for p in problems), problems)
            self.assertTrue(any("renders black" in p for p in problems), problems)
            self.assertTrue(any("stock" in p for p in problems), problems)
        # the cap is INVOKE-ONLY: stock weight 10 rides (output-blend semantics)
        self.assertEqual(deas_call.regions_problems(
            [{"area": self.AREA, "prompt": "x", "style": "stock", "weight": 10}]), [])
        # ...and an absent style rides the stock arm with the same exemption
        self.assertEqual(deas_call.regions_problems(
            [{"area": self.AREA, "prompt": "x", "weight": 10}]), [])
        # a weight OUTSIDE the range law refuses by the RANGE law (the cap does not
        # double-answer a weight the range law already refused - same gating as the door)
        problems = deas_call.regions_problems(
            [{"mask": self.MASK, "prompt": "x", "style": "invoke", "weight": 10.1}])
        self.assertTrue(any("0..=10" in p for p in problems), problems)
        self.assertFalse(any("caps weight" in p for p in problems), problems)

    def test_the_invoke_weight_cap_is_row_level(self):
        # Red-team C1 - the cap is ROW-LEVEL: the row's mechanism routes every entry
        # through the invoke arm when any entry says "invoke", so an UNSTYPED entry's
        # weight over the cap refuses by name (it used to slip past the per-entry
        # wall and render black). The same row with every weight at the ceiling is
        # clean, and a row with NO invoke entry keeps the stock exemption.
        problems = deas_call.regions_problems([
            {"mask": self.MASK, "prompt": "x", "style": "invoke"},
            {"mask": self.MASK, "prompt": "y", "weight": 5},
        ])
        self.assertTrue(problems, "the unstyled entry over the cap must refuse")
        self.assertTrue(any("regions[1].weight" in p for p in problems), problems)
        self.assertTrue(any("caps weight at 2.0" in p for p in problems), problems)
        self.assertTrue(any("renders black" in p for p in problems), problems)
        # the same row with every weight at the ceiling is clean
        self.assertEqual(deas_call.regions_problems([
            {"mask": self.MASK, "prompt": "x", "style": "invoke"},
            {"mask": self.MASK, "prompt": "y", "weight": 2.0},
        ]), [])
        # a row with no invoke entry keeps the stock exemption (weight 10 rides)
        self.assertEqual(deas_call.regions_problems(
            [{"area": self.AREA, "prompt": "x", "weight": 10}]), [])

    def test_wall_check_answers_regions(self):
        _quiet_on(self)
        out, err = io.StringIO(), io.StringIO()
        row = _still_row(regions=[{"area": self.AREA, "prompt": "x"}])
        with redirect_stdout(out), redirect_stderr(err):
            ok = deas_call.wall_check(_cfg(), row, "queue", "anima")
        self.assertTrue(ok)
        self.assertIn("regions: 1 entries", err.getvalue())
        # the bad shape flips the wall
        out, err = io.StringIO(), io.StringIO()
        row = _still_row(regions=[{"area": self.AREA}])  # missing prompt
        with redirect_stdout(out), redirect_stderr(err):
            ok = deas_call.wall_check(_cfg(), row, "queue", "anima")
        self.assertFalse(ok)
        self.assertIn("regions[0].prompt", err.getvalue())

    def test_queue_row_regions_ride_verbatim_to_the_door(self):
        row = {"model": "0123456789ab", "mode": "t2i",
               "positivePrompt": "a paper boat",
               "outputPrefix": "agent-call",
               "regions": [{"mask": "mask:regional/7", "prompt": "x", "weight": 0.5},
                           {"area": self.AREA, "prompt": "y"}]}
        posted = []

        def fake(cfg, method, path, body=None, timeout=None, **kw):
            if (method.upper(), path.split("?")[0]) == ("POST", "/v1/queue"):
                posted.append(body)
                return (200, json.dumps({"ok": True, "id": "r-1",
                                         "status": "queued"}).encode())
            raise AssertionError(f"unscripted request: {method} {path}")

        orig_request, orig_bytes = deas_call.request, deas_call.request_bytes
        deas_call.request = fake
        deas_call.request_bytes = fake
        self.addCleanup(setattr, deas_call, "request", orig_request)
        self.addCleanup(setattr, deas_call, "request_bytes", orig_bytes)
        _use_config(self)
        code, out, err = _capture_main(["queue", self._write_rows(row)])
        self.assertEqual(code, 0, err)
        self.assertEqual(len(posted), 1)
        # the plane receives the rows VERBATIM - the slot form resolves server-side
        self.assertEqual(posted[0]["regions"], row["regions"])

    def test_queue_malformed_regions_is_rc3_zero_http(self):
        row = {"model": "0123456789ab", "mode": "t2i",
               "positivePrompt": "a paper boat",
               "regions": [{"mask": "mask:inpaint/1/2", "prompt": "x"}]}
        _patch_transport(self, forbid=True)
        _use_config(self)
        for dry in ([], ["--dry-run"]):
            with self.subTest(dry=dry):
                code, out, err = _capture_main(
                    ["queue", self._write_rows(row), *dry])
                self.assertEqual(code, 3)          # the grammar fires BEFORE the run
                self.assertIn("slot form", err)
                self.assertEqual(out, "")         # nothing printed, nothing sent

    def test_queue_invoke_weight_cap_is_rc3_zero_http(self):
        # PR13 stage 2 leg B: the invoke weight cap is a LOCAL refusal - weight is a
        # row-local fact, so the script refuses it (rc 3) with the measured law named
        # and NOTHING is sent (the transport stays armed to fail). The admitted shapes
        # ride: 2.0 invoke and stock 10 queue clean (the verbatim-ride test above
        # covers the wire; the cap wall never touches a good row).
        _patch_transport(self, forbid=True)
        _use_config(self)
        row = {"model": "0123456789ab", "mode": "t2i",
               "positivePrompt": "a paper boat",
               "regions": [{"mask": self.MASK, "prompt": "x",
                            "style": "invoke", "weight": 2.1}]}
        for dry in ([], ["--dry-run"]):
            with self.subTest(dry=dry):
                code, out, err = _capture_main(
                    ["queue", self._write_rows(row), *dry])
                self.assertEqual(code, 3)          # the cap fires BEFORE the run
                self.assertIn("caps weight at 2.0", err)
                self.assertIn("renders black", err)
                self.assertEqual(out, "")         # nothing printed, nothing sent
        # the admitted boundary and the stock exemption are no work at the wall
        self.assertEqual(deas_call.regions_problems(
            [{"mask": self.MASK, "prompt": "x", "style": "invoke", "weight": 2.0}]), [])
        self.assertEqual(deas_call.regions_problems(
            [{"mask": self.MASK, "prompt": "x", "style": "stock", "weight": 10}]), [])


class TestInvokeFamilyGate(unittest.TestCase):
    """Red-team fix 5, widened (leg B): the invoke family gate where the family IS
    a local fact — the row's `family` stamp, the `diffusion.family` seat, or the
    seat's alias-resolved family. The three ported families (anima, krea-2, sdxl)
    are admitted; a family OUTSIDE them refuses. A bare hex handle carries none:
    door-side only, and the wall output says so."""

    MASK = "deas-masks/5b1c19b9-aa5e-4722-ac1d-3fdfd657ec5f.png"
    INVOKE = [{"mask": MASK, "prompt": "x", "style": "invoke"}]

    def test_explicit_families_refuse_outside_the_three(self):
        for family in ("flux2", "qwen-image-2.1"):
            row = {"mode": "t2i", "family": family, "regions": self.INVOKE}
            problems = deas_call.invoke_family_problems(row, None)
            self.assertTrue(problems, family)
            self.assertTrue(any("anima, krea-2 and sdxl families only" in p for p in problems), problems)
        # the three admitted families pass on their own stamp (the door's chain, minus clipType)
        for family in ("anima", "krea-2", "sdxl"):
            row = {"mode": "t2i", "family": family, "regions": self.INVOKE}
            self.assertEqual(deas_call.invoke_family_problems(row, None), [], family)

    def test_admitted_and_unknown_family_pass(self):
        row = {"mode": "t2i", "family": "anima", "regions": self.INVOKE}
        self.assertEqual(deas_call.invoke_family_problems(row, None), [])
        # a bare hex handle: no local family fact -> door-side only
        self.assertEqual(deas_call.invoke_family_problems(
            {"mode": "t2i", "regions": self.INVOKE}, None), [])
        # ...but an alias-resolved family IS a local fact: an admitted one passes,
        # an unadmitted one refuses
        self.assertEqual(deas_call.invoke_family_problems(
            {"mode": "t2i", "regions": self.INVOKE}, "sdxl"), [])
        self.assertTrue(deas_call.invoke_family_problems(
            {"mode": "t2i", "regions": self.INVOKE}, "flux2"))
        # the diffusion.family seat is read the same way (the door's chain, minus clipType)
        row = {"mode": "t2i",
               "diffusion": {"textEncoder": "c.safetensors",
                             "clipType": "stable_diffusion",
                             "vae": "v.safetensors", "family": "krea-2"},
               "regions": self.INVOKE}
        self.assertEqual(deas_call.invoke_family_problems(row, None), [])
        row = {"mode": "t2i",
               "diffusion": {"textEncoder": "c.safetensors",
                             "clipType": "stable_diffusion",
                             "vae": "v.safetensors", "family": "flux2"},
               "regions": self.INVOKE}
        self.assertTrue(deas_call.invoke_family_problems(row, None))

    def test_non_invoke_rows_are_no_work(self):
        self.assertEqual(deas_call.invoke_family_problems(
            {"mode": "t2i", "family": "sdxl",
             "regions": [{"mask": self.MASK, "prompt": "x"}]}, None), [])
        self.assertEqual(deas_call.invoke_family_problems(
            {"mode": "t2i", "family": "sdxl"}, None), [])
        self.assertEqual(deas_call.invoke_family_problems(
            {"mode": "t2i", "family": "sdxl", "regions": "nope"}, None), [])

    def test_the_row_stamp_outranks_the_alias(self):
        # the door's chain reads the row's own family first: an anima stamp on a
        # sdxl-alias seat passes the local gate (the same chain the door reads).
        row = {"mode": "t2i", "family": "anima", "regions": self.INVOKE}
        self.assertEqual(deas_call.invoke_family_problems(row, "sdxl"), [])
        # an unadmitted stamp outranks an admitted alias the same way
        row = {"mode": "t2i", "family": "flux2", "regions": self.INVOKE}
        self.assertTrue(deas_call.invoke_family_problems(row, "krea-2"))
        # a bare row on an unadmitted alias seat refuses; on an admitted one it passes
        row = {"mode": "t2i", "regions": self.INVOKE}
        self.assertTrue(deas_call.invoke_family_problems(row, "flux2"))
        self.assertEqual(deas_call.invoke_family_problems(row, "krea-2"), [])

    def test_wall_check_notes_the_hex_handle_case(self):
        _quiet_on(self)
        out, err = io.StringIO(), io.StringIO()
        row = _still_row(regions=self.INVOKE)   # a hex seat: no local family fact
        with redirect_stdout(out), redirect_stderr(err):
            ok = deas_call.wall_check(_cfg(), row, "queue", None)
        self.assertTrue(ok)
        self.assertIn("DOOR-SIDE", err.getvalue())
        # an explicit family OUTSIDE the three admitted ports flips the wall
        out, err = io.StringIO(), io.StringIO()
        row = _still_row(family="flux2", regions=self.INVOKE)
        with redirect_stdout(out), redirect_stderr(err):
            ok = deas_call.wall_check(_cfg(), row, "queue", None)
        self.assertFalse(ok)
        self.assertIn("anima, krea-2 and sdxl families only", err.getvalue())
        # ...while an admitted family passes the local gate
        out, err = io.StringIO(), io.StringIO()
        row = _still_row(family="krea-2", regions=self.INVOKE)
        with redirect_stdout(out), redirect_stderr(err):
            ok = deas_call.wall_check(_cfg(), row, "queue", None)
        self.assertTrue(ok)


class TestRegionsAspectWall(unittest.TestCase):
    """The invoke arm's mask-aspect wall (red-team fix, the mask side of the
    refine-wall ruling): a region mask whose pixel aspect differs from the row's
    stamped canvas refuses client-side (rc 3, nothing sent); slot forms resolve
    through the lane table; an unstamped canvas and every unestablishable size
    SKIP exactly like the geometry wall."""

    MASK = "deas-masks/5b1c19b9-aa5e-4722-ac1d-3fdfd657ec5f.png"
    OTHER_MASK = ("deas-masks/3f2b1c4d5e6f4a7b8c9d0e1f2a3b4c5d6e7f8a9b0c1d2e3f4a5b"
                  "6c7d8e9f0a1b.png")

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)
        self.rows = self.root / "rows.json"

    def _write_rows(self, row):
        self.rows.write_text(json.dumps(row), encoding="utf-8")
        return "@" + str(self.rows)

    def _row(self, mask=None, dials=None):
        return {"model": "0123456789ab", "mode": "t2i",
                "positivePrompt": "a paper boat", "outputPrefix": "agent-call",
                "dials": dials if dials is not None else {"width": 1024, "height": 1024},
                "regions": [{"mask": mask or self.MASK, "prompt": "x",
                             "style": "invoke"}]}

    def test_same_aspect_proceeds_silently(self):
        calls = _patch_transport(self, responses={
            _files_key(self.MASK): (200, _png_head(512, 512)),  # 1:1 on a 1:1 canvas
        })
        err = io.StringIO()
        with redirect_stderr(err):
            verdict = deas_call.regions_aspect_gate(_cfg(), self._row())
        self.assertTrue(verdict)
        self.assertEqual(err.getvalue(), "")        # equal = silent proceed
        self.assertFalse(any(m == "POST" for m, _ in calls))

    def test_transposed_aspect_refuses_with_no_post(self):
        calls = _patch_transport(self, responses={
            _files_key(self.MASK): (200, _png_head(1024, 768)),  # 4:3 on a 1:1 canvas
        })
        err = io.StringIO()
        with redirect_stderr(err):
            verdict = deas_call.regions_aspect_gate(_cfg(), self._row())
        self.assertFalse(verdict)
        text = err.getvalue()
        self.assertIn("1024x768", text)            # both sizes...
        self.assertIn("1024x1024", text)
        self.assertIn("4:3", text)                 # ...and both aspects
        self.assertIn("1:1", text)
        self.assertIn("re-draw/re-export", text)   # ...and the fix
        self.assertFalse(any(m == "POST" for m, _ in calls),
                         "the aspect refusal must never ask the request layer to POST")

    def test_non_square_canvas_reads_the_rows_own_dials(self):
        # a 1024x768 canvas (4:3): a 512x384 mask (4:3) proceeds...
        calls = _patch_transport(self, responses={
            _files_key(self.MASK): (200, _png_head(512, 384)),
        })
        row = self._row(dials={"width": 1024, "height": 768})
        err = io.StringIO()
        with redirect_stderr(err):
            self.assertTrue(deas_call.regions_aspect_gate(_cfg(), row))
        self.assertEqual(err.getvalue(), "")
        # ...and its transpose (768x512) refuses.
        calls = _patch_transport(self, responses={
            _files_key(self.MASK): (200, _png_head(768, 512)),
        })
        err = io.StringIO()
        with redirect_stderr(err):
            self.assertFalse(deas_call.regions_aspect_gate(_cfg(), row))
        self.assertIn("3:2", err.getvalue())   # 768x512 reduces to 3:2 vs the 4:3 canvas

    def test_slot_form_resolves_through_the_lane_table(self):
        calls = _patch_transport(self, responses={
            _files_key(self.MASK): (200, _png_head(1024, 768)),
            ("GET", "/v1/masks"): _json200(
                _mask_table({("regional", 5): self.MASK})),
        })
        row = self._row(mask="mask:regional/5")
        err = io.StringIO()
        with redirect_stderr(err):
            verdict = deas_call.regions_aspect_gate(_cfg(), row)
        self.assertFalse(verdict)                  # the slot's mask is 4:3 on 1:1
        self.assertIn("mask:regional/5", err.getvalue())
        self.assertIn("mask set", err.getvalue())  # the buffer's fix door
        self.assertIn(("GET", "/v1/masks"), calls)

    def test_free_slot_skips_without_touching_the_files_door(self):
        calls = _patch_transport(self, responses={
            ("GET", "/v1/masks"): _json200(_mask_table()),   # every slot free
        })
        row = self._row(mask="mask:regional/5")
        err = io.StringIO()
        with redirect_stderr(err):
            self.assertTrue(deas_call.regions_aspect_gate(_cfg(), row))
        self.assertIn("geometry: skipped", err.getvalue())
        self.assertIn("not held", err.getvalue())
        self.assertFalse(any(p.startswith("/v1/files/inputs/") for _, p in calls))

    def test_unstamped_canvas_skips_with_zero_http(self):
        _patch_transport(self, forbid=True)   # the canvas is not measurable client-side
        err = io.StringIO()
        with redirect_stderr(err):
            self.assertTrue(deas_call.regions_aspect_gate(
                _cfg(), self._row(dials={})))
        self.assertIn("geometry: skipped", err.getvalue())
        self.assertIn("unstamped", err.getvalue())

    def test_non_invoke_rows_never_fetch(self):
        _patch_transport(self, forbid=True)
        for regions in ([{"mask": self.MASK, "prompt": "x"}],          # absent style
                        [{"mask": self.MASK, "prompt": "x", "style": "stock"}],
                        [{"area": {"x": 0, "y": 0, "width": 0.5,
                                   "height": 0.5}, "prompt": "x"}]):
            row = {"mode": "t2i", "regions": regions,
                   "dials": {"width": 1024, "height": 1024}}
            self.assertTrue(deas_call.regions_aspect_gate(_cfg(), row))
        self.assertTrue(deas_call.regions_aspect_gate(_cfg(), {"mode": "t2i"}))

    def test_unfetchable_mask_skips(self):
        _patch_transport(self, responses={
            _files_key(self.MASK): (404, b'{"error":"NOT_FOUND"}'),
        })
        err = io.StringIO()
        with redirect_stderr(err):
            self.assertTrue(deas_call.regions_aspect_gate(_cfg(), self._row()))
        self.assertIn("geometry: skipped", err.getvalue())

    def test_several_masks_report_every_mismatch(self):
        _patch_transport(self, responses={
            _files_key(self.MASK): (200, _png_head(1024, 768)),        # 4:3 refuse
            _files_key(self.OTHER_MASK): (200, _png_head(768, 1024)),  # 3:4 refuse
        })
        row = {"model": "0123456789ab", "mode": "t2i",
               "positivePrompt": "a paper boat", "outputPrefix": "agent-call",
               "dials": {"width": 1024, "height": 1024},
               "regions": [{"mask": self.MASK, "prompt": "x", "style": "invoke"},
                           {"mask": self.OTHER_MASK, "prompt": "y",
                            "style": "invoke"}]}
        err = io.StringIO()
        with redirect_stderr(err):
            self.assertFalse(deas_call.regions_aspect_gate(_cfg(), row))
        text = err.getvalue()
        self.assertIn("regions[0]", text)
        self.assertIn("regions[1]", text)

    def test_the_switch_bypasses_the_wall(self):
        calls = _patch_transport(self, responses={
            _files_key(self.MASK): (200, _png_head(1024, 768)),
        })
        self.assertTrue(deas_call.regions_aspect_gate(
            _cfg(), self._row(), enabled=False))
        self.assertEqual(calls, [])               # disabled: no fetch at all

    def test_quiet_skip_document(self):
        _quiet_on(self)
        _patch_transport(self, responses={
            ("GET", "/v1/masks"): _json200(_mask_table()),   # slot 5 free
        })
        row = self._row(mask="mask:regional/5")
        out, err = io.StringIO(), io.StringIO()
        with redirect_stdout(out), redirect_stderr(err):
            self.assertTrue(deas_call.regions_aspect_gate(_cfg(), row))
        lines = out.getvalue().splitlines()
        self.assertEqual(len(lines), 1)           # exactly ONE line...
        doc = json.loads(lines[0])                 # ...that parses alone (NDJSON law)
        self.assertEqual(doc["geometry"], "skipped")
        self.assertIn("mask:regional/5", doc["reason"])
        self.assertIn("geometry: skipped", err.getvalue())

    def test_queue_row_wrong_aspect_is_rc3_zero_http(self):
        # the wiring: the wall fires in the queue pre-flight, BEFORE anything is
        # sent — in BOTH the dry-run and the real run (the grammar fires first).
        row = {"model": "0123456789ab", "mode": "t2i",
               "positivePrompt": "a paper boat",
               "dials": {"width": 1024, "height": 1024},
               "regions": [{"mask": self.MASK, "prompt": "x", "style": "invoke"}]}
        _patch_transport(self, responses={
            _files_key(self.MASK): (200, _png_head(1024, 768)),
        })
        _use_config(self)
        for dry in ([], ["--dry-run"]):
            with self.subTest(dry=dry):
                code, out, err = _capture_main(
                    ["queue", self._write_rows(row), *dry])
                self.assertEqual(code, 3)
                self.assertIn("misaligns every", err)
                self.assertEqual(out, "")        # nothing printed, nothing sent


# ═══════════════════════════════════════════════════════════════════════════
# PR15 leg C: the colour painter's door surface (POST /v1/images/paint) -
# offline, scripted fake transport only. The plane is never dialed.
# ═══════════════════════════════════════════════════════════════════════════

COLOR_PAINT_SOURCE = "deas-inputs/hero.png"
COLOR_PAINT_OP = {"color": "#ff0000", "type": "round", "x": 32, "y": 32, "size": 16}
COLOR_PAINT_BODY = {"source": COLOR_PAINT_SOURCE, "colors": [COLOR_PAINT_OP]}
COLOR_PAINT_PLACEMENT = "deas-inputs/paints/" + HEX64 + ".png"
COLOR_PAINT_ANSWER = {"ok": True, "placement": COLOR_PAINT_PLACEMENT,
                      "sha256": HEX64, "bytes": 4096, "width": 64, "height": 64,
                      "colors": [{"color": "#ff0000", "type": "round",
                                  "shape": "ellipse", "x": 32, "y": 32,
                                  "opacity": 1.0, "blur": 0, "size": 16}]}


def _op_argv(*ops, source=COLOR_PAINT_SOURCE, extra=()):
    argv = ["paint", "--source", source]
    for op in ops:
        argv += ["--op", op if isinstance(op, str) else json.dumps(op)]
    return argv + list(extra)


class TestColorPaint(unittest.TestCase):
    """paint (PR15 leg C): the colour door's local wall mirror + exit classes.
    Every rc-3 wall is proven with ZERO HTTP via forbid=True; the body rides
    VERBATIM after the walls (law 1: the script only parses it, never authors a
    field). The two frictions the live drive found are pinned: the anchor echo
    (x,y means TOP-LEFT / CENTRE / INERT by type) and the three DROP laws."""

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)

    # -- the happy paths ---------------------------------------------------

    def test_happy_op_mode_rides_the_answer(self):
        # the quiet channel: stdout is the ONE answer document, the plan echo is
        # a stderr note (the NDJSON law)
        out, err, calls = _quiet_main(
            self, _op_argv(COLOR_PAINT_OP),
            responses={("POST", "/v1/images/paint"): _json200(COLOR_PAINT_ANSWER)})
        self.assertEqual(calls, [("POST", "/v1/images/paint")])
        doc = json.loads(out)
        self.assertEqual(doc["placement"], COLOR_PAINT_PLACEMENT)
        # the door's OWN resolved echo rides verbatim (the clip filled per type)
        self.assertEqual(doc["colors"][0]["shape"], "ellipse")
        self.assertEqual(doc["colors"][0]["opacity"], 1.0)
        self.assertIn("anchor=CENTRE", err)

    def test_happy_spec_mode_rides_the_answer(self):
        out, err, calls = _quiet_main(
            self, ["paint", "--spec", json.dumps(COLOR_PAINT_BODY)],
            responses={("POST", "/v1/images/paint"): _json200(COLOR_PAINT_ANSWER)})
        self.assertEqual(calls, [("POST", "/v1/images/paint")])
        self.assertEqual(json.loads(out)["ok"], True)

    def test_op_mode_assembles_in_call_order(self):
        # three ops of three different types: the colors array IS the call order
        posted = []

        def fake(cfg, method, path, body=None, timeout=None, **kw):
            posted.append(body)
            return (200, json.dumps(COLOR_PAINT_ANSWER).encode())

        original = deas_call.request
        deas_call.request = fake
        self.addCleanup(setattr, deas_call, "request", original)
        _use_config(self)
        argv = _op_argv(
            {"color": "#ff0000", "type": "round", "x": 8, "y": 8, "size": 16},
            {"color": "#00ff00", "type": "rect", "x": 0, "y": 0,
             "width": 32, "height": 32},
            {"color": "#ffffff", "type": "glow", "x": 32, "y": 32,
             "width": 20, "height": 20}, source=COLOR_PAINT_SOURCE)
        code, out, err = _capture_main(argv)
        self.assertEqual(code, 0, err)
        self.assertEqual(len(posted), 1)
        colors = posted[0]["colors"]
        self.assertEqual([op["type"] for op in colors],
                         ["round", "rect", "glow"], "the ops ride IN CALL ORDER")
        self.assertEqual(posted[0]["source"], COLOR_PAINT_SOURCE)

    def test_body_width_height_rides_in_spec_mode(self):
        posted = []

        def fake(cfg, method, path, body=None, timeout=None, **kw):
            posted.append(body)
            return (200, json.dumps(COLOR_PAINT_ANSWER).encode())

        original = deas_call.request
        deas_call.request = fake
        self.addCleanup(setattr, deas_call, "request", original)
        _use_config(self)
        body = {"source": COLOR_PAINT_SOURCE, "width": 64, "height": 64,
                "colors": [COLOR_PAINT_OP]}
        code, out, err = _capture_main(["paint", "--spec", json.dumps(body)])
        self.assertEqual(code, 0, err)
        self.assertEqual(posted[0]["width"], 64)
        self.assertEqual(posted[0]["height"], 64)

    def test_at_file_spec_and_op_rides_and_a_missing_one_is_rc3(self):
        spec_path = self.root / "spec.json"
        spec_path.write_text(json.dumps(COLOR_PAINT_BODY), encoding="utf-8")
        op_path = self.root / "op.json"
        op_path.write_text(json.dumps(COLOR_PAINT_OP), encoding="utf-8")
        calls = _patch_transport(self, responses={
            ("POST", "/v1/images/paint"): _json200(COLOR_PAINT_ANSWER)})
        code, out, err = _run_main(self, ["paint", "--spec", f"@{spec_path}"])
        self.assertEqual(code, 0, err)
        code, out, err = _run_main(self, _op_argv(f"@{op_path}"))
        self.assertEqual(code, 0, err)
        self.assertEqual(calls, [("POST", "/v1/images/paint")] * 2)
        # a missing @file is the same clean LOCAL class (rc 3, nothing sent)
        _patch_transport(self, forbid=True)
        _use_config(self)
        code, out, err = _capture_main(["paint", "--spec", "@nope.json"])
        self.assertEqual(code, 3)
        self.assertIn("unreadable", err)
        code, out, err = _capture_main(_op_argv("@nope.json"))
        self.assertEqual(code, 3)
        self.assertIn("unreadable", err)

    def test_verbatim_law_no_field_is_authored(self):
        # law 1: an op WITHOUT type stays without type in the request body (the
        # echo resolves round, the body never gains the field); size rides as given.
        posted = []

        def fake(cfg, method, path, body=None, timeout=None, **kw):
            posted.append(body)
            return (200, json.dumps(COLOR_PAINT_ANSWER).encode())

        original = deas_call.request
        deas_call.request = fake
        self.addCleanup(setattr, deas_call, "request", original)
        _use_config(self)
        op = {"color": "#ff0000", "x": 5, "y": 5, "size": 12}
        code, out, err = _capture_main(_op_argv(op))
        self.assertEqual(code, 0, err)
        self.assertEqual(posted[0]["colors"][0], op,
                         "the op rides byte-for-byte: no defaulting, no reordering")
        self.assertNotIn("type", posted[0]["colors"][0])

    def test_legal_boundaries_are_rc0(self):
        # every boundary the door admits: size/blur/opacity extremes, the 20-op cap,
        # a 1000-point line, a single-axis override, a partial-extent rect.
        calls = _patch_transport(self, responses={
            ("POST", "/v1/images/paint"): _json200(COLOR_PAINT_ANSWER)})
        _use_config(self)
        ops20 = [{"color": "#ff0000", "type": "round", "x": i, "y": 0, "size": 1}
                 for i in range(20)]
        cases = [
            ("size floor", _op_argv({"color": "#ff0000", "x": 0, "y": 0, "size": 1})),
            ("size ceiling", _op_argv({"color": "#ff0000", "x": 0, "y": 0, "size": 8192})),
            ("blur floor/ceiling", _op_argv({"color": "#ff0000", "x": 0, "y": 0,
                                             "size": 8, "blur": 0},
                                            {"color": "#00ff00", "x": 0, "y": 0,
                                             "size": 8, "blur": 31})),
            ("opacity floor/ceiling", _op_argv({"color": "#ff0000", "x": 0, "y": 0,
                                                "size": 8, "opacity": 0.0},
                                               {"color": "#00ff00", "x": 0, "y": 0,
                                                "size": 8, "opacity": 1})),
            ("absent type resolves round", _op_argv({"color": "#ff0000", "x": 0, "y": 0})),
            ("single-axis override", _op_argv(
                {"color": "#ff0000", "type": "glow", "x": 0, "y": 0, "size": 40,
                 "width": 300})),
            ("both axes, no size", _op_argv(
                {"color": "#ff0000", "type": "ellipse", "x": 0, "y": 0,
                 "width": 64, "height": 32})),
            ("line capsule", _op_argv(
                {"color": "#ff0000", "type": "line", "x": 0, "y": 0, "size": 4,
                 "points": [[0, 0], [63, 63]]})),
            ("1000-point line", _op_argv(
                {"color": "#ff0000", "type": "line", "x": 0, "y": 0, "size": 4,
                 "points": [[i, 0] for i in range(1000)]})),
            ("shade ramp clipped", _op_argv(
                {"color": "#123c52-#4fc8d8", "type": "shade", "shape": "ellipse",
                 "x": 0, "y": 0, "width": 64, "height": 64})),
            ("the 20-op cap", _op_argv(*ops20)),
        ]
        for label, argv in cases:
            with self.subTest(case=label):
                code, out, err = _capture_main(argv)
                self.assertEqual(code, 0, err)
        self.assertEqual(len(calls), len(cases))

    # -- the wall matrix (every law, rc 3, ZERO HTTP) -----------------------

    def test_wall_matrix_is_rc3_zero_http(self):
        # Every law the door's grammar wall enforces, mirrored locally, plus the
        # three DROP laws the live drive taught. The work bound, the 2 MiB cap,
        # the source wall (existence/format/canvas/geometry) and the shelf law
        # ride the door (not mirrored locally - they need the source's bytes).
        _patch_transport(self, forbid=True)
        _use_config(self)
        good = {"color": "#ff0000", "x": 0, "y": 0, "size": 8}
        cases = [
            # body level
            (json.dumps({"source": COLOR_PAINT_SOURCE, "colors": [good], "junk": 1}),
             "unknown key 'junk'"),
            (json.dumps({"colors": [good]}), "source is REQUIRED"),
            (json.dumps({"source": "", "colors": [good]}), "it is empty"),
            (json.dumps({"source": "   ", "colors": [good]}), "it is empty"),
            (json.dumps({"source": 5, "colors": [good]}), "a STRING placement"),
            (json.dumps({"source": COLOR_PAINT_SOURCE, "width": 0,
                         "colors": [good]}), "positive integer"),
            (json.dumps({"source": COLOR_PAINT_SOURCE, "width": -8,
                         "colors": [good]}), "positive integer"),
            (json.dumps({"source": COLOR_PAINT_SOURCE, "width": 64.5,
                         "colors": [good]}), "refuses by shape"),
            (json.dumps({"source": COLOR_PAINT_SOURCE, "height": True,
                         "colors": [good]}), "refuses by shape"),
            (json.dumps({"source": COLOR_PAINT_SOURCE, "colors": {}}),
             "a list of 1..=20"),
            (json.dumps({"source": COLOR_PAINT_SOURCE, "colors": []}), "0 op(s)"),
            (json.dumps({"source": COLOR_PAINT_SOURCE, "colors": []}), "1..=20"),
            (json.dumps({"source": COLOR_PAINT_SOURCE,
                         "colors": [dict(good, x=i) for i in range(21)]}),
             "21 op(s)"),
            # op level: shape
            (json.dumps({"source": COLOR_PAINT_SOURCE, "colors": ["round"]}),
             "must be an object"),
            (json.dumps({"source": COLOR_PAINT_SOURCE,
                         "colors": [dict(good, radius=3)]}), "unknown key 'radius'"),
            (json.dumps({"source": COLOR_PAINT_SOURCE,
                         "colors": [dict(good, type="circle")]}),
             "outside the closed vocabulary"),
            # op level: color
            (json.dumps({"source": COLOR_PAINT_SOURCE, "colors": [{"x": 0, "y": 0}]}),
             "color is REQUIRED"),
            (json.dumps({"source": COLOR_PAINT_SOURCE,
                         "colors": [dict(good, color=5)]}), "refuses by shape"),
            (json.dumps({"source": COLOR_PAINT_SOURCE,
                         "colors": [dict(good, color="#ff00")]}),
             "exactly six hex digits"),
            (json.dumps({"source": COLOR_PAINT_SOURCE,
                         "colors": [dict(good, color="ff0000")]}),
             "must start with '#'"),
            (json.dumps({"source": COLOR_PAINT_SOURCE,
                         "colors": [dict(good, color="#gg0000")]}),
             "exactly six hex digits"),
            (json.dumps({"source": COLOR_PAINT_SOURCE, "colors": [
                dict(good, color="#123c52", type="shade")]}),
             "needs both ends"),
            (json.dumps({"source": COLOR_PAINT_SOURCE,
                         "colors": [dict(good, color="#ff0000-#00ff00")]}),
             "carries a second colour"),
            (json.dumps({"source": COLOR_PAINT_SOURCE, "colors": [
                dict(good, color="#123c52-#gg0000", type="shade")]}),
             "second colour is refused"),
            # op level: extents
            (json.dumps({"source": COLOR_PAINT_SOURCE,
                         "colors": [dict(good, size=0)]}), "1..=8192"),
            (json.dumps({"source": COLOR_PAINT_SOURCE,
                         "colors": [dict(good, size=8193)]}), "1..=8192"),
            (json.dumps({"source": COLOR_PAINT_SOURCE,
                         "colors": [dict(good, size=8.5)]}), "refuses by shape"),
            (json.dumps({"source": COLOR_PAINT_SOURCE, "colors": [
                dict(good, type="rect", width=0)]}), "1..=8192"),
            (json.dumps({"source": COLOR_PAINT_SOURCE, "colors": [
                dict(good, type="glow", height=99999)]}), "1..=8192"),
            (json.dumps({"source": COLOR_PAINT_SOURCE, "colors": [
                dict(good, type="rect", width=16.5)]}), "refuses by shape"),
            # op level: the clip (vocabulary + the per-type law)
            (json.dumps({"source": COLOR_PAINT_SOURCE, "colors": [
                dict(good, type="rect", shape="circle")]}),
             "outside the closed vocabulary"),
            (json.dumps({"source": COLOR_PAINT_SOURCE, "colors": [
                {"color": "#ff0000", "type": "line", "x": 0, "y": 0, "size": 4,
                 "points": [[0, 0], [1, 1]], "shape": "rect"}]}),
             "refused under type 'line'"),
            (json.dumps({"source": COLOR_PAINT_SOURCE, "colors": [
                dict(good, shape="rect")]}), "reads the clip ONLY"),
            (json.dumps({"source": COLOR_PAINT_SOURCE, "colors": [
                dict(good, type="ellipse", shape="ellipse")]}),
             "reads the clip ONLY"),
            (json.dumps({"source": COLOR_PAINT_SOURCE, "colors": [
                dict(good, type="glow", shape="ellipse")]}),
             "reads the clip ONLY"),
            # op level: opacity / blur
            (json.dumps({"source": COLOR_PAINT_SOURCE,
                         "colors": [dict(good, opacity=-0.1)]}), "0..=1"),
            (json.dumps({"source": COLOR_PAINT_SOURCE,
                         "colors": [dict(good, opacity=1.5)]}), "0..=1"),
            (json.dumps({"source": COLOR_PAINT_SOURCE,
                         "colors": [dict(good, opacity="1")]}), "refuses by shape"),
            (json.dumps({"source": COLOR_PAINT_SOURCE,
                         "colors": [dict(good, opacity=True)]}), "refuses by shape"),
            (json.dumps({"source": COLOR_PAINT_SOURCE,
                         "colors": [dict(good, blur=-1)]}), "0..=31"),
            (json.dumps({"source": COLOR_PAINT_SOURCE,
                         "colors": [dict(good, blur=32)]}), "0..=31"),
            (json.dumps({"source": COLOR_PAINT_SOURCE,
                         "colors": [dict(good, blur=3.5)]}), "refuses by shape"),
            # op level: the anchor
            (json.dumps({"source": COLOR_PAINT_SOURCE, "colors": [
                {"color": "#ff0000", "y": 0, "size": 8}]}), "missing 'x'"),
            (json.dumps({"source": COLOR_PAINT_SOURCE, "colors": [
                {"color": "#ff0000", "x": 0, "size": 8}]}), "missing 'y'"),
            (json.dumps({"source": COLOR_PAINT_SOURCE,
                         "colors": [dict(good, x=1.5)]}), "refuses by shape"),
            (json.dumps({"source": COLOR_PAINT_SOURCE,
                         "colors": [dict(good, y="3")]}), "refuses by shape"),
            (json.dumps({"source": COLOR_PAINT_SOURCE,
                         "colors": [dict(good, x=True)]}), "refuses by shape"),
            (json.dumps({"source": COLOR_PAINT_SOURCE,
                         "colors": [dict(good, x=None)]}), "refuses by shape"),
            (json.dumps({"source": COLOR_PAINT_SOURCE, "colors": [
                dict(good, x=9_223_372_036_854_775_808)]}), "outside the i64 range"),
            # op level: the points
            (json.dumps({"source": COLOR_PAINT_SOURCE,
                         "colors": [dict(good, points=[[0, 0]])]}),
             "reads points for 'line' ONLY"),
            (json.dumps({"source": COLOR_PAINT_SOURCE, "colors": [
                dict(good, type="line")]}), "carries no points"),
            (json.dumps({"source": COLOR_PAINT_SOURCE, "colors": [
                dict(good, type="line", points=[])]}), "0 point(s)"),
            (json.dumps({"source": COLOR_PAINT_SOURCE, "colors": [
                dict(good, type="line",
                     points=[[i, 0] for i in range(1001)])]}), "1001 point(s)"),
            (json.dumps({"source": COLOR_PAINT_SOURCE, "colors": [
                dict(good, type="line", points=[[0, 0, 0]])]}), "integer pair"),
            (json.dumps({"source": COLOR_PAINT_SOURCE, "colors": [
                dict(good, type="line", points=[[1.5, 0]])]}), "refuses by shape"),
            (json.dumps({"source": COLOR_PAINT_SOURCE, "colors": [
                dict(good, type="line", points=[[2_147_483_648, 0]])]}),
             "outside the i32 range"),
            (json.dumps({"source": COLOR_PAINT_SOURCE, "colors": [
                dict(good, type="line", points=[[True, 0]])]}),
             "not an i32 integer"),
            # THE THREE DROP LAWS (the live drive's friction, made explicit)
            (json.dumps({"source": COLOR_PAINT_SOURCE, "colors": [
                dict(good, type="round", width=10)]}), "carries no second axis"),
            (json.dumps({"source": COLOR_PAINT_SOURCE, "colors": [
                dict(good, type="line", points=[[0, 0], [1, 1]], height=10)]}),
             "carries no second axis"),
            (json.dumps({"source": COLOR_PAINT_SOURCE, "colors": [
                dict(good, type="glow", width=300, height=200)]}),
             "beside BOTH width and height"),
        ]
        for spec, needle in cases:
            with self.subTest(spec=spec[:70]):
                code, out, err = _capture_main(["paint", "--spec", spec])
                self.assertEqual(code, 3, err)
                self.assertIn(needle, err)
                self.assertEqual(out, "")     # a local refusal prints nothing

    def test_mode_walls_are_rc3_zero_http(self):
        # the two body forms are mutually exclusive; --op wants --source;
        # --source wants at least one --op; nothing at all names both forms.
        _patch_transport(self, forbid=True)
        _use_config(self)
        spec = json.dumps(COLOR_PAINT_BODY)
        op = json.dumps(COLOR_PAINT_OP)
        cases = [
            (["paint", "--spec", spec, "--op", op], "MUTUALLY EXCLUSIVE"),
            (["paint", "--spec", spec, "--source", COLOR_PAINT_SOURCE],
             "MUTUALLY EXCLUSIVE"),
            (["paint", "--op", op], "--op wants --source"),
            (["paint"], "paint wants EITHER"),
            (["paint", "--source", COLOR_PAINT_SOURCE], "at least one --op"),
            (["paint", "--source", "  ", "--op", op], "non-empty string"),
            (["paint", "--source", COLOR_PAINT_SOURCE, "--op", "[1,2]"],
             "must be a JSON object"),
            (["paint", "--source", COLOR_PAINT_SOURCE, "--op", "3"],
             "must be a JSON object"),
            (["paint", "--source", COLOR_PAINT_SOURCE, "--op", "{not json"],
             "not valid JSON"),
            (["paint", "--spec", "{not json"], "not valid JSON"),
        ]
        for argv, needle in cases:
            with self.subTest(argv=argv):
                code, out, err = _capture_main(argv)
                self.assertEqual(code, 3, err)
                self.assertIn(needle, err)
                self.assertEqual(out, "")

    def test_bad_json_and_non_object_specs_are_rc3(self):
        _patch_transport(self, forbid=True)
        _use_config(self)
        for spec in ("[]", "3", '"source"', "null", "true"):
            with self.subTest(spec=spec):
                code, out, err = _capture_main(["paint", "--spec", spec])
                self.assertEqual(code, 3)
                self.assertIn("JSON object", err)

    # -- the anchor echo (friction 1 + 2, made visible) ---------------------

    def test_anchor_echo_names_the_resolution_per_op(self):
        # the three anchor words, the extent sources and the clip, all on the
        # human channel (stdout, non-quiet)
        calls = _patch_transport(self, responses={
            ("POST", "/v1/images/paint"): _json200(COLOR_PAINT_ANSWER)})
        argv = _op_argv(
            {"color": "#ff0000", "type": "round", "x": 32, "y": 32, "size": 16},
            {"color": "#ff0000", "type": "rect", "x": 8, "y": 8,
             "width": 8, "height": 8},
            {"color": "#ff0000", "type": "line", "x": 0, "y": 0, "size": 4,
             "points": [[0, 0], [8, 8]]},
            {"color": "#ff0000", "type": "glow", "x": 32, "y": 32, "size": 40,
             "width": 300},
            {"color": "#ff0000", "type": "ellipse", "x": 32, "y": 32},
            {"color": "#123c52-#4fc8d8", "type": "shade", "shape": "ellipse",
             "x": 0, "y": 0, "width": 64, "height": 32})
        code, out, err = _run_main(self, argv)
        self.assertEqual(code, 0, err)
        self.assertIn("anchor=CENTRE", out)
        self.assertIn("anchor=TOP-LEFT", out)
        self.assertIn("anchor=INERT", out)
        self.assertIn("x,y is the disc's centre", out)
        self.assertIn("x,y is the box's top-left corner", out)
        self.assertIn("the geometry IS the points polyline", out)
        # the extent sources: size only, the partial override, the default
        self.assertIn("disc diameter 16 (size)", out)
        self.assertIn("(x-axis: width, y-axis: size)", out)
        self.assertIn("ellipse 64x64 (size default)", out)
        # the clip rides for the two types that READ it
        self.assertIn("clip=ellipse (the ellipse inscribed in the box)", out)
        self.assertIn("clip=rect (the whole extent box)", out)

    def test_anchor_echo_rides_stderr_under_quiet(self):
        # the NDJSON law: stdout stays the ONE answer document, the echo +
        # banner move to stderr
        out, err, calls = _quiet_main(
            self, _op_argv(COLOR_PAINT_OP, extra=["--dry-run"]), forbid=True)
        self.assertEqual(calls, [])
        doc = json.loads(out)
        self.assertEqual(doc["method"], "POST")
        self.assertEqual(doc["path"], "/v1/images/paint")
        self.assertEqual(doc["body"], COLOR_PAINT_BODY)
        self.assertIn("anchor=CENTRE", err)
        self.assertIn("DRY-RUN", err)

    def test_quiet_stdout_is_the_answer_document(self):
        out, err, calls = _quiet_main(
            self, _op_argv(COLOR_PAINT_OP),
            responses={("POST", "/v1/images/paint"): _json200(COLOR_PAINT_ANSWER)})
        doc = json.loads(out)
        self.assertEqual(doc["placement"], COLOR_PAINT_PLACEMENT)
        self.assertEqual(doc["colors"][0]["type"], "round")
        self.assertIn("anchor=CENTRE", err)   # the echo is a NOTE: stderr only

    # -- the exit-code matrix ----------------------------------------------

    def test_dry_run_sends_nothing(self):
        out, err, calls = _quiet_main(
            self, ["paint", "--spec", json.dumps(COLOR_PAINT_BODY), "--dry-run"],
            forbid=True)
        self.assertEqual(calls, [])
        doc = json.loads(out)
        self.assertEqual(doc["method"], "POST")
        self.assertEqual(doc["path"], "/v1/images/paint")
        self.assertEqual(doc["body"]["source"], COLOR_PAINT_SOURCE)
        self.assertIn("DRY-RUN", err)

    def test_door_refusal_classes_are_rc1(self):
        # the wire taxonomy rides verbatim (errors.rs) - never reworded
        scripted = {}

        def fake(cfg, method, path, body=None, timeout=None, **kw):
            return scripted["answer"]

        original = deas_call.request
        deas_call.request = fake
        self.addCleanup(setattr, deas_call, "request", original)
        _use_config(self)
        for status, code_word, reason in ((400, "BODY_INVALID", "bodyInvalid"),
                                          (404, "ROUTE_NOT_FOUND", "routeNotFound"),
                                          (413, "CAP_EXCEEDED", "capExceeded"),
                                          (503, "MAINTENANCE_ACTIVE", "maintenanceActive")):
            with self.subTest(status=status):
                scripted["answer"] = (status, json.dumps(
                    {"error": code_word, "reason": reason,
                     "hint": "the door's own sentence"}).encode())
                # --quiet: stdout is the answer document ALONE (the echo is a note)
                code, out, err = _capture_main(_op_argv(COLOR_PAINT_OP) + ["--quiet"])
                self.assertEqual(code, 1, err)             # the DOOR refused
                self.assertEqual(json.loads(out)["reason"], reason)

    def test_transport_is_rc2(self):
        def boom(cfg, method, path, body=None, timeout=None, **kw):
            raise deas_call.Transport("ConnectionRefusedError: dead plane")
        original = deas_call.request
        deas_call.request = boom
        self.addCleanup(setattr, deas_call, "request", original)
        _use_config(self)
        code, out, err = _capture_main(_op_argv(COLOR_PAINT_OP))
        self.assertEqual(code, 2)
        self.assertIn("transport", err)

    def test_argparse_usage_is_rc2(self):
        _patch_transport(self, forbid=True)
        _use_config(self)
        with self.assertRaises(SystemExit) as ctx:
            deas_call.main(["paint", "--op"])      # --op wants a value
        self.assertEqual(ctx.exception.code, 2)


if __name__ == "__main__":
    unittest.main(verbosity=2)
