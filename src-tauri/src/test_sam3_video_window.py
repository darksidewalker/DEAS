"""Focused stdlib tests; --comfy-root additionally exercises the installed Core decoder on CPU."""
import importlib.util
import math
import os
from pathlib import Path
import sys
import tempfile
import unittest
from fractions import Fraction
from unittest.mock import patch

spec = importlib.util.spec_from_file_location("sam3_video_window", Path(__file__).with_name("sam3_video_window.py"))
assert spec is not None and spec.loader is not None
window = importlib.util.module_from_spec(spec)
spec.loader.exec_module(window)


needs_torch = unittest.skipIf(importlib.util.find_spec("torch") is None, "requires installed torch")


def tracked(*masks):
    """Tracker output whose bit-packed masks are exactly these [frames, H, W] masks (W a multiple of 8)."""
    import torch
    stacked = torch.stack([m > 0.5 for m in masks], dim=1)
    bits = stacked.unflatten(-1, (-1, 8)).to(torch.uint8) * torch.tensor([1 << b for b in range(8)], dtype=torch.uint8)
    return {"packed_masks": bits.sum(-1, dtype=torch.uint8), "orig_size": tuple(masks[0].shape[1:]),
            "n_frames": masks[0].shape[0]}


def plan(**kwargs):
    values = dict(width=64, height=48, fps=Fraction(24), frames=24, seconds=1,
                  start=0, duration=0.5, max_objects=4, available=10**10)
    values.update(kwargs)
    return window.window_plan(**values)


class WindowTests(unittest.TestCase):
    def test_managed_mapping_and_shot_schema_import_without_core(self):
        self.assertEqual(set(window.NODE_CLASS_MAPPINGS), {"DEAS_SAM3VideoWindow", "DEAS_SAM3ShotMask", "DEAS_H3FaceRefine",
                                                          "DEAS_SourceVideoStreamSave", "DEAS_H3FaceRefineStreamSave",
                                                          "DEAS_H3FaceRefineSave", "DEAS_H3FacePreview", "DEAS_H3SourceClip",
                                                          "DEAS_VideoEnhanceStreamSave", "DEAS_VideoPostStreamSave"})
        node = window.NODE_CLASS_MAPPINGS["DEAS_SAM3ShotMask"]
        self.assertEqual(node.RETURN_TYPES, ("MASK",))
        self.assertEqual(node.FUNCTION,"mask")
        inputs = node.INPUT_TYPES()["required"]
        self.assertEqual({k:v[0] for k,v in inputs.items()}, {
            "images":"IMAGE", "model":"MODEL", "conditioning":"CONDITIONING",
            "detection_threshold":"FLOAT", "max_objects":"INT", "detect_interval":"INT", "scene_threshold":"FLOAT"})
        self.assertEqual(inputs["scene_threshold"][1], {"default":0.3,"min":5e-324,"max":1.0})

    def test_hard_cuts_are_found_relative_to_the_clips_own_motion(self):
        # The measured H3 REF2VA clip: ~0.007 per frame, hard cuts at 81/190/285 scoring 0.19-0.22,
        # all below the fixed 0.3 that was the only test before.
        scores = [0.0] + [0.007] * 361
        for frame, score in ((81, 0.205), (190, 0.217), (285, 0.187)):
            scores[frame] = score
        self.assertEqual(window.cut_frames(scores, 0.3), [81, 190, 285])
        # Steady fast motion is not a cut, nor a small spike under the floor; the threshold still is.
        self.assertEqual(window.cut_frames([0.0] + [0.2] * 40, 0.3), [])
        self.assertEqual(window.cut_frames([0.0] + [0.001] * 20 + [0.03] + [0.001] * 20, 0.3), [])
        self.assertEqual(window.cut_frames([0.0, 0.35, 0.35, 0.35], 0.3), [1, 2, 3])
        # A flash cuts in and out (a one-frame shot only splits tracking).
        flash = [0.0] + [0.005] * 30
        flash[10] = flash[11] = 0.25
        self.assertEqual(window.cut_frames(flash, 0.3), [10, 11])
        self.assertEqual(window.cut_frames([0.0], 0.3), [])
        self.assertEqual(window.cut_frames([0.0, 0.2], 0.3), [])

    def test_skip_selection_is_parsed_strictly(self):
        self.assertIsNone(window.parse_skip(""))
        self.assertIsNone(window.parse_skip('{"shots":[],"tracks":[]}'))
        found = window.parse_skip('{"shots":[[10,20]],"tracks":[[[12,1,2,3,4],[0,1,2,3,4]]]}')
        self.assertEqual(found, {"shots": [(10, 20)], "tracks": [[(0, 1, 2, 3, 4), (12, 1, 2, 3, 4)]]})
        for bad in ("[]", "{", '{"faces":[]}', '{"shots":[[2,2]]}', '{"shots":[[1]]}', '{"tracks":[[]]}',
                    '{"tracks":[[[0,1,2,3,null]]]}', '{"tracks":[[[0,1,2,3,true]]]}'):
            with self.subTest(bad), self.assertRaisesRegex(ValueError, "invalid skip selection"):
                window.parse_skip(bad)

    def test_a_left_out_face_is_recognised_by_where_it_is(self):
        # It moves 10 px a second to the right; the samples are 12 frames apart.
        moving = [(f, 100 + f * 10 / 24, 50, 140 + f * 10 / 24, 100) for f in range(0, 241, 12)]
        skip = {"shots": [], "tracks": [moving]}
        at = lambda f, dx=0: (100 + f * 10 / 24 + dx, 50, 140 + f * 10 / 24 + dx, 100)
        # Another window of the same clip, tracked a little differently and with gaps.
        self.assertTrue(window.skipped_face(skip, [at(f, 3) if f % 7 else None for f in range(97, 180)], 97))
        self.assertFalse(window.skipped_face(skip, [at(f, 60) for f in range(97, 180)], 97), "a neighbour")
        self.assertFalse(window.skipped_face(skip, [at(f) for f in range(97, 180)], 300), "the same place later")
        self.assertFalse(window.skipped_face(skip, [None] * 5, 0))
        # Someone who only passes that place for a moment is not the face that stayed there.
        crossing = [at(f) if f < 110 else at(f, 400) for f in range(97, 180)]
        self.assertFalse(window.skipped_face(skip, crossing, 97))

    def test_a_left_out_shot_covers_the_windows_that_mostly_lie_in_it(self):
        skip = {"shots": [(100, 200)], "tracks": []}
        self.assertTrue(window.skipped_shot(skip, 100, 200))
        self.assertTrue(window.skipped_shot(skip, 150, 230))
        self.assertFalse(window.skipped_shot(skip, 160, 260))
        self.assertFalse(window.skipped_shot(skip, 0, 100))

    def test_shots_and_faces_join_across_overlapping_windows(self):
        shots = []
        # Window [0,60) with a cut at 50, then window [48,108): the cut is seen again, the last shot goes on.
        self.assertEqual([window.join_shots(shots, 0, 50, 0), window.join_shots(shots, 50, 60, 0)], [0, 1])
        self.assertEqual([window.join_shots(shots, 48, 50, 48), window.join_shots(shots, 50, 108, 48)], [0, 1])
        self.assertEqual(shots, [[0, 50], [50, 108]])
        box = (0, 0, 10, 10)
        face = {"shot": 1, "boxes": {f: box for f in range(50, 60)}}
        self.assertIs(window.join_face([face], 1, {f: (1, 0, 11, 10) for f in range(50, 80)}, set()), face)
        self.assertIsNone(window.join_face([face], 1, {f: (30, 0, 40, 10) for f in range(50, 80)}, set()))
        self.assertIsNone(window.join_face([face], 0, {50: box}, set()), "never across a cut")
        self.assertIsNone(window.join_face([face], 1, {50: box}, {id(face)}), "one tracked object per face")

    def test_stream_windows_cover_in_order_with_equal_sizes_and_minimum_overlap(self):
        self.assertEqual(window.stream_windows(294, 294, 12), [(0, 294)])
        self.assertEqual(window.stream_windows(5, 241, 12), [(0, 5)])
        for total in range(1, 400, 7):
            for length in (29, 30, 61, 241):
                for overlap in (0, 12):
                    with self.subTest(total=total, length=length, overlap=overlap):
                        spans = window.stream_windows(total, length, overlap)
                        self.assertEqual((spans[0][0], spans[-1][1]), (0, total))
                        self.assertEqual(len({b - a for a, b in spans}), 1)
                        self.assertTrue(all(b - a <= length for a, b in spans))
                        for (a, b), (c, d) in zip(spans, spans[1:]):
                            self.assertLess(a, c)
                            self.assertGreaterEqual(b - c, overlap)
                            self.assertLess(b, d)
        with self.assertRaises(ValueError):
            window.stream_windows(100, 12, 12)

    def test_enhance_windows_size_for_the_upscaled_output_and_count_interpolated_frames(self):
        self.assertEqual(window.enhance_output_size(1280, 720, 2.0), (2560, 1440))
        self.assertEqual(window.enhance_output_size(65, 49, 1.5), (98, 74))
        self.assertEqual([window.enhance_total_frames(n, m) for n, m in [(3600, 1), (3600, 2), (1, 4), (10, 4)]],
                         [3600, 7199, 1, 37])
        def frames(available, *args, **kwargs):
            return window.enhance_window_frames(lambda n: window.enhance_memory(*args, n, **kwargs), available)
        gib = 1024 ** 3
        self.assertEqual(frames(54 * gib, 1280, 720, 2.0, 1), window.ENHANCE_WINDOW_CAP)
        tight = frames(64 * gib, 1920, 1080, 4.0, 2)
        self.assertTrue(0 < tight < window.ENHANCE_WINDOW_CAP, tight)
        self.assertLess(frames(64 * gib, 1920, 1080, 4.0, 4), tight)
        self.assertEqual(frames(gib, 1920, 1080, 4.0, 2), 0)
        self.assertLess(frames(64 * gib, 1920, 1080, 4.0, 2, encoder=10 * gib), tight)
        # Scarce RAM still allows a short window, and always leaves the margin free.
        memory = lambda n: window.enhance_memory(2560, 1440, 2.0, 1, n, 3 * gib, True)
        short = window.enhance_window_frames(memory, 9 * gib)
        self.assertTrue(1 <= short <= window.ENHANCE_SHORT_WINDOW, short)
        self.assertLessEqual(memory(short), 7 * gib)

    def test_relay_plan_fits_a_5k_generation_in_a_released_host_and_counts_interpolation(self):
        gib = 1024 ** 3
        plain = window.relay_memory(2560, 1440, 2, 277, 16, 1, 3 * gib, True)
        self.assertLess(plain + window.STREAM_MARGIN, 11 * gib)
        self.assertGreater(plain, 3 * gib + 16 * 5120 * 2880 * 12)
        self.assertGreater(window.relay_memory(2560, 1440, 2, 277, 16, 2, 3 * gib, True), plain)
        self.assertGreater(window.relay_memory(2560, 1440, 2, 277, 16, 1, 3 * gib, False), plain)
        self.assertEqual(window.spendable_memory(4 * gib), 3 * gib)
        self.assertEqual(window.spendable_memory(40 * gib), 38 * gib)

    def test_stream_window_frames_fit_half_the_admission_budget_and_cap(self):
        one = window.window_estimate(1920, 1088, 1, 4)
        # The 12.25 s 1920x1088 refinement that window_plan refused on ~54 GB free RAM.
        self.assertGreater(window.window_estimate(1920, 1088, 294, 4), 54_401_000_000 * window.BUDGET_SHARE)
        frames = window.stream_window_frames(1920, 1088, 4, 54_401_000_000)
        self.assertTrue(100 <= frames <= window.STREAM_WINDOW_CAP, frames)
        self.assertLessEqual(window.window_estimate(1920, 1088, frames, 4),
                             54_401_000_000 * window.BUDGET_SHARE * window.STREAM_BUDGET_SHARE)
        self.assertEqual(window.stream_window_frames(64, 48, 4, 10**13), window.STREAM_WINDOW_CAP)
        self.assertEqual(window.stream_window_frames(1920, 1088, 4, one), 0)
        self.assertLess(window.stream_window_frames(3840, 2176, 4, 54_401_000_000), frames)

    def test_metadata_only_plan_never_checks_memory(self):
        count, estimate, budget = plan(available=None)
        self.assertEqual((count, budget), (12, None))
        self.assertEqual(estimate, window.window_estimate(64, 48, 12, 4))
        with self.assertRaises(ValueError):
            plan(available=None, start=2)

    def test_cgroup_pool_intersects_ancestors_and_never_adds_used_pages_twice(self):
        with tempfile.TemporaryDirectory(prefix="deas-cgroup-") as directory:
            root=Path(directory)
            child=root / "service" / "worker"
            child.mkdir(parents=True)
            (root / "memory.max").write_text("1000")
            (root / "memory.current").write_text("700")
            (child / "memory.max").write_text("max")
            self.assertEqual(window.cgroup_available(800,"/service/worker",root),300)
            self.assertEqual(window.cgroup_available(200,"/service/worker",root),200)
            (child / "memory.max").write_text("100")
            (child / "memory.current").write_text("90")
            self.assertEqual(window.cgroup_available(800,"/service/worker",root),10)
            (child / "memory.current").write_text("101")
            self.assertEqual(window.cgroup_available(800,"/service/worker",root),0)
            with self.assertRaises(ValueError):
                window.cgroup_available(800,"/../escape",root)
            (child / "memory.current").write_text("invalid")
            with self.assertRaises(ValueError):
                window.cgroup_available(800,"/service/worker",root)

    def test_source_plan_and_memory_are_proportional(self):
        count, estimate, budget = plan()
        self.assertEqual(count, 12)
        self.assertEqual(budget, 7_500_000_000)
        self.assertGreater(estimate, 0)
        self.assertEqual(plan(available=estimate * 2)[1], estimate)
        with self.assertRaisesRegex(ValueError, "75% of available"):
            plan(available=estimate)

    def test_short_budget_reclaims_comfy_caches_before_refusing(self):
        _, estimate, _ = plan()
        asked = []
        def reclaim(target):
            asked.append(target)
            return target
        # The previous run's caches were enough: admission proceeds after one reclaim.
        count, _, budget = plan(available=estimate, reclaim=reclaim)
        self.assertEqual(count, 12)
        self.assertEqual(len(asked), 1)
        self.assertGreaterEqual(asked[0] * window.BUDGET_SHARE, estimate)
        self.assertGreaterEqual(budget, estimate)
        # Enough headroom up front never touches ComfyUI's caches.
        plan(available=estimate * 2, reclaim=lambda target: self.fail("no reclaim needed"))
        # Live inputs that cannot be freed still refuse with the same message.
        with self.assertRaisesRegex(ValueError, "75% of available"):
            plan(available=estimate, reclaim=lambda target: estimate)

    def test_reclaim_releases_in_comfy_order_and_stops_once_enough(self):
        from types import ModuleType, SimpleNamespace
        calls, pool = [], {"free": 100}
        memory = ModuleType("comfy.memory_management")
        model = ModuleType("comfy.model_management")
        def release(target, free_active=False):
            calls.append(("active" if free_active else "inactive", target))
            pool["free"] += 50
        def pins(size):
            calls.append(("pins", size))
            pool["free"] += 400
        memory.extra_ram_release = release
        model.free_pins = pins
        model.cleanup_models = lambda: calls.append(("cleanup",))
        model.soft_empty_cache = lambda: calls.append(("empty",))
        comfy = SimpleNamespace(memory_management=memory, model_management=model)
        with patch.dict(sys.modules, {"comfy": comfy, "comfy.memory_management": memory,
                                      "comfy.model_management": model}):
            got = window.reclaim_host_memory(500, measure=lambda: pool["free"])
            self.assertEqual(got, 550)
            self.assertEqual([c[0] for c in calls], ["inactive", "cleanup", "pins", "cleanup", "empty"])
            self.assertEqual(calls[2][1], 500 - 150 + 512 * 1024 ** 2)
            calls.clear()
            self.assertEqual(window.reclaim_host_memory(10, measure=lambda: pool["free"]), 550)
            self.assertEqual(calls, [], "enough memory must not evict anything")

    def test_whole_window_unpacked_tracker_masks_are_included_for_tiny_sources(self):
        count, estimate, _ = plan(width=8,height=8,max_objects=1)
        self.assertGreaterEqual(estimate,count*1008*1008*8)
        with self.assertRaisesRegex(ValueError,"75% of available"):
            plan(width=8,height=8,max_objects=1,available=count*1008*1008*4)

    def test_changed_frame_dimensions_are_rejected_before_rgb_conversion(self):
        from types import SimpleNamespace
        frame=SimpleNamespace(width=4096,height=4096,to_ndarray=lambda **kwargs: self.fail("RGB conversion must not run"))
        packet=SimpleNamespace(stream=SimpleNamespace(type="video"),decode=lambda:[frame])
        with self.assertRaisesRegex(ValueError,"before RGB conversion"):
            list(window.CheckedPacket(packet,64,48,lambda:None).decode())
        frame.width=64;frame.height=48
        self.assertEqual(list(window.CheckedPacket(packet,64,48,lambda:None).decode()),[frame])
        # Audio frames carry no geometry and pass through when refinement keeps the soundtrack.
        sound=SimpleNamespace(samples=1024)
        audio=SimpleNamespace(stream=SimpleNamespace(type="audio"),decode=lambda:[sound])
        self.assertEqual(list(window.CheckedPacket(audio,64,48,lambda:None).decode()),[sound])

    def test_invalid_metadata_numeric_windows_and_unsupported_rates_fail_closed(self):
        for changes in [dict(width=0), dict(height=-1), dict(frames=0), dict(frames=1.5),
                        dict(fps=0), dict(fps=121), dict(fps=Fraction(24000,1001)),
                        dict(fps=Fraction(30000,1001)), dict(seconds=2), dict(start=-0.1),
                        dict(start=1), dict(start=0.75), dict(start=math.nan), dict(start=True),
                        dict(duration=0), dict(duration=math.inf), dict(duration=0.01),
                        dict(start=0.01), dict(max_objects=0), dict(max_objects=65),
                        dict(max_objects=1.1), dict(available=0), dict(available=math.inf)]:
            with self.subTest(changes=changes), self.assertRaises(ValueError):
                plan(**changes)
        self.assertEqual(plan(fps=Fraction(2997,100), frames=2997, seconds=100,
                              duration=100,available=10**12)[0], 2997)

    def test_packet_timing_rejects_vfr_missing_duplicate_and_incomplete_windows(self):
        from types import SimpleNamespace
        def packets(stamps):
            return iter(SimpleNamespace(pts=p, dts=d, size=10) for p,d in stamps)
        check=lambda: None
        window.checked_packets(packets([(0,-2),(3,-1),(1,0),(2,1)]),Fraction(1,24),Fraction(24),0,4,check)
        for stamps in [[(0,0),(0,1)], [(None,0)], [(0,None)], [(0,0)]]:
            with self.assertRaises(ValueError):
                window.checked_packets(packets(stamps),Fraction(1,24),Fraction(24),0,2,check)
        with self.assertRaisesRegex(ValueError,"variable-rate"):
            window.checked_packets(packets([(1,0)]),Fraction(1,48),Fraction(24),0,1,check)

    def test_decoded_count_dimensions_and_cancellation_are_checked(self):
        class Frame:
            shape = (48,64,3)
        check = lambda: None
        self.assertEqual(len(list(window.checked_frames(iter([Frame()]*2),64,48,2,check))),2)
        for fs in [[], [Frame()], [Frame()]*3]:
            with self.assertRaisesRegex(ValueError,"frame count"):
                list(window.checked_frames(iter(fs),64,48,2,check))
        with self.assertRaisesRegex(ValueError,"dimensions"):
            list(window.checked_frames(iter([Frame()]),48,64,1,check))
        def cancelled():
            raise RuntimeError("cancelled")
        with self.assertRaisesRegex(RuntimeError,"cancelled"):
            list(window.checked_frames(iter([Frame()]),64,48,1,cancelled))


class PostStreamContractTests(unittest.TestCase):
    """PLAN P-02d1: the generation post stream saver's ABI and its baseline-first lazy gate."""
    def schema(self):
        from types import SimpleNamespace
        pack = SimpleNamespace(DaSiWa_EnhancedVideoCombine=SimpleNamespace(INPUT_TYPES=lambda: {
            "required": {"frame_rate": ("FLOAT", {"default": 24.0})}, "optional": {}}))
        with patch.object(window, "_saver_schema", return_value={"required": {"codec": (["Auto"],)}, "optional": {}}), \
                patch.object(window, "_stream_module", return_value=SimpleNamespace(_pack=lambda: pack)):
            return window.VideoPostStreamSave.INPUT_TYPES()

    def test_frames_audio_and_models_are_lazy_behind_a_required_baseline_filename(self):
        node = self.schema()
        self.assertEqual(node["required"]["images"], ("IMAGE", {"lazy": True}))
        self.assertEqual(node["required"]["frame_rate"], ("FLOAT", {"default": 24.0}))
        self.assertEqual(node["required"]["baseline"], ("STRING", {"forceInput": True}))
        self.assertIn("codec", node["required"])
        for name, kind in [("audio", "AUDIO"), ("upscale_model", "UPSCALE_MODEL"), ("interp_model", "INTERP_MODEL"),
                           ("relay_model", "MODEL"), ("relay_vae", "VAE")]:
            self.assertEqual(node["optional"][name], (kind, {"lazy": True}), name)
        self.assertEqual(node["optional"]["multiplier"][0], "INT")
        self.assertEqual(node["optional"]["relay_detail"][0], "FLOAT")
        self.assertEqual(window.VideoPostStreamSave.RETURN_TYPES, ("IMAGE", "STRING"))
        self.assertTrue(window.VideoPostStreamSave.OUTPUT_NODE)

    def test_lazy_inputs_are_requested_only_once_the_baseline_file_exists(self):
        node = window.VideoPostStreamSave()
        self.assertEqual(node.check_lazy_status(baseline=None, images=None, relay_model=None), ["baseline"])
        with tempfile.TemporaryDirectory() as root:
            missing = os.path.join(root, "missing.mp4")
            with self.assertRaisesRegex(ValueError, "completed file"):
                node.check_lazy_status(baseline=missing, images=None)
            done = os.path.join(root, "done.mp4")
            Path(done).write_bytes(b"x")
            # Connected-but-unevaluated inputs arrive as None; unconnected ones are absent.
            self.assertEqual(node.check_lazy_status(baseline=done, images=None, audio=None, relay_model=None,
                                                    relay_vae=None, frame_rate=24.0),
                             ["images", "audio", "relay_model", "relay_vae"])
            self.assertEqual(node.check_lazy_status(baseline=done, images=object(), upscale_model=object()), [])

    @needs_torch
    def test_invalid_frames_rate_and_unknown_inputs_are_refused(self):
        import torch
        node = window.VideoPostStreamSave()
        with tempfile.TemporaryDirectory() as root:
            done = os.path.join(root, "done.mp4")
            Path(done).write_bytes(b"x")
            saver = dict(codec="H.264", container="MP4", bit_depth="8-bit", quality=20, save_metadata=False,
                         filename_prefix="p", save_output=True)
            interp = object()
            with self.assertRaisesRegex(ValueError, "unknown inputs"):
                node.save(torch.zeros(2, 4, 4, 3), 24.0, done, interp_model=interp, multiplier=2, pingpong=True, **saver)
            with self.assertRaisesRegex(ValueError, "non-empty IMAGE batch"):
                node.save(torch.zeros(0, 4, 4, 3), 24.0, done, interp_model=interp, multiplier=2, **saver)
            with self.assertRaisesRegex(ValueError, "frame_rate"):
                node.save(torch.zeros(2, 4, 4, 3), 0.0, done, interp_model=interp, multiplier=2, **saver)
            with self.assertRaisesRegex(ValueError, "choose an upscale model"):
                node.save(torch.zeros(2, 4, 4, 3), 24.0, done, **saver)

    @needs_torch
    def test_tensor_windows_are_views_in_order_and_check_for_stop(self):
        import torch
        images = torch.arange(7 * 2 * 2 * 3, dtype=torch.float32).reshape(7, 2, 2, 3)
        stops = []
        parts = list(window.tensor_windows(images)(3, lambda: stops.append(1)))
        self.assertEqual([p.shape[0] for p in parts], [3, 3, 1])
        self.assertTrue(torch.equal(torch.cat(parts), images))
        self.assertTrue(all(p.data_ptr() == images[3 * k].data_ptr() for k, p in enumerate(parts)), "views, not copies")
        self.assertEqual(len(stops), 3)


class RelayMemorySaverTests(unittest.TestCase):
    """The streamed RelayVSR memory saver (same constants as DaSiWa_RelayVSRMemorySaver, node
    pack 0.5.73+): set around the keyframe forward, restored afterwards, no-op without Core."""
    @staticmethod
    def _stub_vsr():
        module = type(sys)("comfy.ldm.wan.model_vsr")
        module.RELAY_WAN_CHUNK_TOKENS = 32768
        module.RELAY_WAN_CACHE_KEYFRAMES = 7
        return module

    @staticmethod
    def _stub_modules(vsr):
        comfy, ldm, wan = type(sys)("comfy"), type(sys)("comfy.ldm"), type(sys)("comfy.ldm.wan")
        comfy.ldm, ldm.wan, wan.model_vsr = ldm, wan, vsr
        cli = type(sys)("comfy.cli_args")
        cli.args = type("Args", (), {})()  # an older Core without the memory compiler option
        return {"comfy": comfy, "comfy.ldm": ldm, "comfy.ldm.wan": wan, "comfy.ldm.wan.model_vsr": vsr,
                "comfy.cli_args": cli}

    def test_the_helper_sets_the_saver_constants_and_restores_afterwards(self):
        vsr = self._stub_vsr()
        with patch.dict(sys.modules, self._stub_modules(vsr)):
            with window.relay_memory_saver(True):
                self.assertEqual((vsr.RELAY_WAN_CHUNK_TOKENS, vsr.RELAY_WAN_CACHE_KEYFRAMES),
                                 (window.RELAY_SAVER_CHUNK_TOKENS, window.RELAY_SAVER_CACHE_KEYFRAMES))
            self.assertEqual((vsr.RELAY_WAN_CHUNK_TOKENS, vsr.RELAY_WAN_CACHE_KEYFRAMES), (32768, 7))

    def test_restore_happens_even_when_the_body_raises(self):
        vsr = self._stub_vsr()
        with patch.dict(sys.modules, self._stub_modules(vsr)):
            with self.assertRaises(RuntimeError):
                with window.relay_memory_saver(True):
                    raise RuntimeError("oom")
            self.assertEqual((vsr.RELAY_WAN_CHUNK_TOKENS, vsr.RELAY_WAN_CACHE_KEYFRAMES), (32768, 7))

    def test_core_memory_compiler_is_off_only_while_the_saver_runs(self):
        from types import ModuleType, SimpleNamespace
        cli = ModuleType("comfy.cli_args")
        cli.args = SimpleNamespace(disable_comfy_compiler=False)
        with patch.dict(sys.modules, {**self._stub_modules(self._stub_vsr()), "comfy.cli_args": cli}):
            with self.assertRaises(RuntimeError):
                with window.relay_memory_saver(True):
                    self.assertTrue(cli.args.disable_comfy_compiler)
                    raise RuntimeError("oom")
            self.assertFalse(cli.args.disable_comfy_compiler)

    def test_disabled_and_missing_core_are_noops(self):
        vsr = self._stub_vsr()
        with patch.dict(sys.modules, self._stub_modules(vsr)):
            with window.relay_memory_saver(False):
                self.assertEqual(vsr.RELAY_WAN_CHUNK_TOKENS, 32768)
        # No comfy.ldm.wan.model_vsr in sys.modules at all: the helper must not touch anything.
        with patch.dict(sys.modules, {"comfy": None, "comfy.ldm": None, "comfy.ldm.wan": None}):
            with window.relay_memory_saver(True):
                pass

    def test_stream_saver_schema_offers_the_memory_saver_input(self):
        with patch.object(window, "_saver_schema", return_value={"required": {}, "optional": {}}):
            node = window.VideoEnhanceStreamSave.INPUT_TYPES()
        self.assertEqual(node["optional"]["relay_memory_saver"],
                         ("BOOLEAN", {"default": True}))


def torch_equal(a, b):
    import torch
    return a.shape == b.shape and bool(torch.equal(a, b))


class CoreWindowTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        if "--comfy-root" not in sys.argv:
            raise unittest.SkipTest("explicit installed Core path required")
        import av
        import numpy as np
        cls.temp = tempfile.TemporaryDirectory(prefix="deas-sam-window-")
        cls.root = cls.temp.name
        cls.path = os.path.join(cls.root,"source.mp4")
        with av.open(cls.path,"w") as container:
            stream=container.add_stream("libx264",rate=24)
            stream.width=64; stream.height=48; stream.pix_fmt="yuv444p"
            for n in range(24):
                frame=av.VideoFrame.from_ndarray(np.full((48,64,3),n*8,dtype=np.uint8),format="rgb24")
                for packet in stream.encode(frame): container.mux(packet)
            for packet in stream.encode(): container.mux(packet)

    @classmethod
    def tearDownClass(cls):
        if hasattr(cls,"temp"): cls.temp.cleanup()

    def source(self):
        from comfy_api.latest import InputImpl
        return InputImpl.VideoFromFile(self.path)

    def model(self):
        from types import SimpleNamespace
        from comfy.model_base import SAM3
        # Type-only loader fixture: no weights, GPU allocation or inference.
        return SimpleNamespace(model=SAM3.__new__(SAM3))

    def test_whole_source_sentinel_resolves_before_both_admission_checks(self):
        with patch("folder_paths.get_input_directory", return_value=self.root), \
                patch.object(window, "window_plan", wraps=window.window_plan) as planner:
            bounded, = window.SAM3VideoWindow().window(self.source(), self.model(), 0, 0, 4)
            self.assertEqual(bounded.get_active_trim_window(), (0, 1.0))
            self.assertEqual(tuple(bounded.get_components().images.shape), (24, 48, 64, 3))
            self.assertEqual(planner.call_count, 2)
            for call in planner.call_args_list:
                self.assertEqual(call.args[5:7], (0, 1.0))

    def test_invalid_window_values_cannot_become_whole_source_sentinels(self):
        for start, duration in [(False, 0), (0, False), (True, 0), (0, True),
                                ("0", 0), (0, "0"), (None, 0), (0, None),
                                (math.nan, 0), (0, math.nan), (math.inf, 0), (0, math.inf)]:
            with self.subTest(start=start, duration=duration), \
                    patch("folder_paths.get_input_directory", return_value=self.root), \
                    patch.object(window, "window_plan", wraps=window.window_plan) as planner:
                with self.assertRaisesRegex(ValueError, "finite numeric"):
                    window.SAM3VideoWindow().window(self.source(), self.model(), start, duration, 4)
                planner.assert_not_called()
        with patch("folder_paths.get_input_directory", return_value=self.root):
            with self.assertRaises(ValueError):
                window.SAM3VideoWindow().window(self.source(), self.model(), 0.25, 0, 4)

    def test_five_second_audio_source_whole_legacy_and_silent_saver_readback(self):
        import av
        import subprocess
        from types import SimpleNamespace
        from comfy_api.latest import InputImpl
        from comfy_extras.nodes_video import GetVideoComponents
        from server import PromptServer
        # Use the installed saver without starting a server or loading any models.
        core = Path(sys.argv[sys.argv.index("--comfy-root") + 1])
        saver_path = core / "custom_nodes/ComfyUI-DaSiWa-Nodes/nodes"
        if not (saver_path / "nodes_enhanced_video_combine.py").is_file():
            self.skipTest("DaSiWa saver is not installed in the selected Core")
        sys.path.insert(0, str(saver_path))
        try:
            with patch.object(PromptServer, "instance", SimpleNamespace(
                    routes=SimpleNamespace(get=lambda path: lambda f: f)), create=True):
                import nodes_enhanced_video_combine as combine
        finally:
            sys.path.remove(str(saver_path))
        source = os.path.join(self.root, "five-seconds.mp4")
        subprocess.run(["ffmpeg", "-hide_banner", "-loglevel", "error", "-y",
                        "-f", "lavfi", "-i", "testsrc2=size=64x48:rate=24:duration=5",
                        "-f", "lavfi", "-i", "sine=frequency=440:sample_rate=48000:duration=5",
                        "-c:v", "libx264", "-pix_fmt", "yuv420p", "-threads", "1",
                        "-c:a", "aac", "-shortest", source], check=True)
        for start, duration, audio, count in [(0, 0, True, 120), (0, 5, True, 120),
                                             (0, 2, True, 48), (1, 2, True, 48),
                                             (0, 0, False, 120)]:
            with self.subTest(start=start, duration=duration, audio=audio), \
                    patch("folder_paths.get_input_directory", return_value=self.root):
                bounded, = window.SAM3VideoWindow().window(
                    InputImpl.VideoFromFile(source), self.model(), start, duration, 1, include_audio=audio)
                images, sound, fps = GetVideoComponents.execute(bounded).result[:3]
                self.assertEqual((len(images), fps), (count, 24.0))
                if audio:
                    self.assertEqual(sound["sample_rate"], 48000)
                    self.assertEqual(sound["waveform"].shape[-1], count * 2000)
                    self.assertGreater(float(sound["waveform"].square().mean().sqrt()), 0.01)
                else:
                    self.assertIsNone(sound)
                with patch("folder_paths.get_output_directory", return_value=self.root), \
                        patch.dict(combine._ENCODER_NAMES, {"H.264": ("libx264",)}):
                    result = combine.DaSiWa_EnhancedVideoCombine().combine(
                        images=images, frame_rate=fps, codec="H.264", container="MP4", bit_depth="8-bit",
                        quality=20, pingpong=False, save_metadata=False, filename_prefix="whole-source",
                        save_output=True, pass_frames=False, crop_to_audio=False, audio_codec="AAC",
                        audio_bitrate="192k", audio=sound)
                desc = result["ui"]["gifs"][0]
                output = os.path.join(self.root, desc["subfolder"], desc["filename"])
                with av.open(output) as container:
                    video = container.streams.video[0]
                    self.assertEqual(video.average_rate, Fraction(24))
                    self.assertAlmostEqual(float(video.duration * video.time_base), count / 24)
                    self.assertEqual(len(list(container.decode(video))), count)
                    self.assertEqual(len(container.streams.audio), int(audio))
                if audio:
                    with av.open(output) as container:
                        stream = container.streams.audio[0]
                        self.assertAlmostEqual(float(stream.duration * stream.time_base), count / 24, delta=0.03)
                        energy = sum(float(f.to_ndarray().astype("float64").__abs__().sum())
                                     for f in container.decode(stream))
                        self.assertGreater(energy, 0)

    def test_core_trim_is_applied_before_silent_bounded_decode(self):
        from comfy_extras.nodes_video import GetVideoComponents
        with patch("folder_paths.get_input_directory",return_value=self.root):
            bounded,=window.SAM3VideoWindow().window(self.source(),self.model(),0.25,0.25,4)
            self.assertEqual(bounded.get_active_trim_window(),(0.25,0.25))
            result=GetVideoComponents.execute(bounded).result
            self.assertEqual(tuple(result[0].shape),(6,48,64,3))
            self.assertIsNone(result[1])
            self.assertEqual(result[2],24.0)
            self.assertAlmostEqual(float(result[0][0].mean()),48/255,delta=0.02)

    def test_memory_rechecked_before_get_components_and_source_swap_rejected(self):
        from comfy_api.latest import InputImpl
        with patch("folder_paths.get_input_directory",return_value=self.root):
            bounded,=window.SAM3VideoWindow().window(self.source(),self.model(),0,0.25,4)
            with patch("psutil.virtual_memory") as memory, patch.object(InputImpl.VideoFromFile,"get_components_internal",side_effect=AssertionError("decode must not run")):
                memory.return_value.available=1
                with self.assertRaisesRegex(ValueError,"memory"):
                    bounded.get_components()
            with patch("psutil.virtual_memory") as memory, patch.object(InputImpl.VideoFromFile,"as_trimmed",side_effect=AssertionError("trim must not run")):
                memory.return_value.available=1
                with self.assertRaisesRegex(ValueError,"memory"):
                    window.SAM3VideoWindow().window(self.source(),self.model(),0,0.25,4)
            with patch("os.stat") as stat:
                stat.return_value.st_dev=-1
                with self.assertRaisesRegex(ValueError,"source changed"):
                    bounded.get_components()

    def test_source_change_during_decode_is_rejected_before_tracking(self):
        from comfy_api.latest import InputImpl
        original = InputImpl.VideoFromFile.get_components_internal
        saved = os.stat(self.path)
        def changed(video, container):
            components = original(video, container)
            os.utime(self.path, ns=(saved.st_atime_ns, saved.st_mtime_ns + 1_000_000))
            return components
        try:
            with patch("folder_paths.get_input_directory",return_value=self.root):
                bounded,=window.SAM3VideoWindow().window(self.source(),self.model(),0,0.25,4)
                with patch.object(InputImpl.VideoFromFile,"get_components_internal",autospec=True,side_effect=changed):
                    with self.assertRaisesRegex(ValueError,"source changed"):
                        bounded.get_components()
        finally:
            os.utime(self.path, ns=(saved.st_atime_ns, saved.st_mtime_ns))

    def test_admission_never_calls_core_trim_duration_decode_fallback(self):
        from comfy_api.latest import InputImpl
        with patch("folder_paths.get_input_directory",return_value=self.root):
            with patch.object(InputImpl.VideoFromFile,"as_trimmed",side_effect=AssertionError("unbound trim lookup")), patch.object(InputImpl.VideoFromFile,"get_duration",side_effect=AssertionError("unbound duration lookup")):
                bounded,=window.SAM3VideoWindow().window(self.source(),self.model(),0.25,0.25,4)
                self.assertEqual(bounded.get_active_trim_window(),(0.25,0.25))
                self.assertEqual(tuple(bounded.get_components().images.shape),(6,48,64,3))

    def test_source_replaced_between_stat_and_open_is_rejected(self):
        import builtins
        import shutil
        original_open = builtins.open
        replacement = self.path + ".replacement"
        shutil.copy2(self.path,replacement)
        def swapped(path,*args,**kwargs):
            if os.fspath(path) == self.path and os.path.exists(replacement):
                os.replace(replacement,self.path)
            return original_open(path,*args,**kwargs)
        with patch("folder_paths.get_input_directory",return_value=self.root):
            bounded,=window.SAM3VideoWindow().window(self.source(),self.model(),0,0.25,4)
            with patch("builtins.open",side_effect=swapped):
                with self.assertRaisesRegex(ValueError,"source changed"):
                    bounded.get_components()

    def test_codec_max_pixels_option_rejects_excessive_surface(self):
        import av
        from av.error import FFmpegError
        with av.open(self.path,"r") as container:
            stream=container.streams.video[0]
            stream.codec_context.options={"max_pixels":"64"}
            with self.assertRaises(FFmpegError):
                list(container.decode(stream))

    def test_core_api_saver_dispatch_preserves_flat_dynamic_inputs_and_no_face_masks(self):
        import asyncio
        import av
        import execution
        from comfy_extras.nodes_sam3 import SAM3_TrackToMask
        from comfy_extras.nodes_video import CreateVideo, SaveVideo
        from comfy_extras.nodes_mask import MaskToImage
        masks = SAM3_TrackToMask.execute({"packed_masks":None,"orig_size":(49,65),"n_frames":3}).result[0]
        self.assertEqual(tuple(masks.shape),(3,49,65))
        self.assertEqual(float(masks.sum()),0)
        images = MaskToImage.execute(masks).result[0]
        video = CreateVideo.execute(images,24,bit_depth=8,color_space="sRGB",chroma_subsampling="444").result[0]
        data,missing,v3 = execution.get_input_data({"video":video,"filename_prefix":"no-faces",
            "format":"mp4","format.codec":"h264"},SaveVideo,"7")
        self.assertEqual(missing,{})
        self.assertEqual(data["format"],["mp4"])
        self.assertEqual(data["format.codec"],["h264"])
        with patch("folder_paths.get_output_directory",return_value=self.root):
            result = asyncio.run(execution._async_map_node_over_list("cpu-probe","7",SaveVideo,data,
                SaveVideo.FUNCTION,v3_data=v3))[0]
        descriptor = result.ui.as_dict()["images"][0]
        with av.open(os.path.join(self.root,descriptor["filename"])) as container:
            stream = container.streams.video[0]
            self.assertEqual((stream.width,stream.height),(65,49))
            self.assertEqual(stream.average_rate,Fraction(24))
            self.assertEqual(len(container.streams.audio),0)
            frames=list(container.decode(stream))
            self.assertEqual(len(frames),3)
            self.assertEqual(int(frames[0].to_ndarray(format="rgb24").max()),0)

    def chunk_fixture(self, size="64x48", name="chunked.mp4"):
        import subprocess
        source = os.path.join(self.root, name)
        if not os.path.exists(source):
            subprocess.run(["ffmpeg", "-hide_banner", "-loglevel", "error", "-y",
                            "-f", "lavfi", "-i", f"color=gray:size={size}:rate=24:duration=5",
                            "-f", "lavfi", "-i", "sine=frequency=440:sample_rate=48000:duration=5",
                            "-c:v", "libx264", "-pix_fmt", "yuv444p", "-qp", "0", "-threads", "1",
                            "-c:a", "aac", "-shortest", source], check=True)
        return source

    def test_window_audio_matches_stock_load_video_audio(self):
        from comfy_api.latest import InputImpl
        source = self.chunk_fixture()
        # Stock LoadVideo decodes without the window's seek(0), which drops AAC priming at start 0.
        for start, duration in [(0, 5), (1, 2), (0.5, 4.5)]:
            with self.subTest(start=start, duration=duration):
                expected = InputImpl.VideoFromFile(source, start_time=start, duration=duration).get_components().audio
                audio = window.window_audio(source, start, duration, lambda: None)
                self.assertEqual(audio["sample_rate"], expected["sample_rate"])
                self.assertTrue(torch_equal(audio["waveform"], expected["waveform"]))

    def recorded_stream(self, source, refine=None, window_frames=30, start=0, duration=0):
        """Run stream_source_save into a recording sink instead of an encoder."""
        import torch
        from types import SimpleNamespace
        from comfy_api.latest import InputImpl
        stream = window._stream_module()
        recorded, published = [], {}
        house = SimpleNamespace(_audio_file=lambda audio: ((audio["waveform"][0], audio["sample_rate"]) if audio else None, None),
                                _reclaim_encode_ram=lambda target: None)
        def publish(decode, shape, audio, depth, **kwargs):
            published.update(shape=shape, audio=audio, depth=depth, **kwargs)
            sink = stream.FrameSink(shape, recorded.append, lambda: None)
            decode(sink)
            return {"result": (torch.empty(0), "out.mp4")}
        saver = dict(codec="H.264", container="MP4", bit_depth="Auto", quality=20, save_metadata=False,
                     filename_prefix="chunked", save_output=True)
        with patch("folder_paths.get_input_directory", return_value=self.root), \
                patch.object(window, "_stream_module", return_value=SimpleNamespace(
                    _pack=lambda: house, publish=publish, FrameSink=stream.FrameSink,
                    first_encoder_memory=lambda *args: 0)), \
                patch.object(window, "stream_window_frames", return_value=window_frames):
            window.stream_source_save(InputImpl.VideoFromFile(source), start, duration, 2, saver, refine)
        return recorded, published

    def test_chunked_source_stream_emits_every_frame_once_in_order_with_window_audio(self):
        import torch
        source = self.chunk_fixture()
        recorded, published = self.recorded_stream(source)
        self.assertEqual(len(recorded), 120)
        self.assertEqual(published["shape"], (1, 3, 120, 48, 64))
        self.assertEqual((published["frame_rate"], published["depth"]), (24.0, 8))
        self.assertEqual(published["audio"][0].shape[-1], 120 * 2000)
        gray = recorded[0].mean().item()
        self.assertTrue(all(abs(frame.mean().item() - gray) < 0.01 for frame in recorded))
        recorded, published = self.recorded_stream(source, start=1, duration=2)
        self.assertEqual((len(recorded), published["audio"][0].shape[-1]), (48, 48 * 2000))

    def test_chunked_refine_offsets_windows_and_crossfades_shared_frames(self):
        import torch
        source = self.chunk_fixture()
        calls = []
        def fake_refine(images, offset, audio=None, **kwargs):
            calls.append((offset, len(images), audio["waveform"].shape[-1]))
            return torch.full_like(images, 0.1 + 0.2 * len(calls))
        refine = dict(sam_model=None, sam_conditioning=None, detection_threshold=0.5, max_objects=2,
                      detect_interval=1, scene_threshold=0.0, noise=None, guider=None, sampler=None,
                      sigmas=None, vae=None, crop_factor=2.5, feather=6, audio_vae=object(),
                      min_face=0, subjects="all")
        with patch.object(window, "refine_frames", side_effect=fake_refine):
            recorded, _ = self.recorded_stream(source, refine=refine, window_frames=60)
        spans = window.stream_windows(120, 60, window.STREAM_OVERLAP)
        self.assertEqual([(a, b - a) for a, b in spans], [(offset, n) for offset, n, _ in calls])
        self.assertTrue(all(samples == 240000 for _, _, samples in calls), "refine sees the whole window soundtrack")
        self.assertEqual(len(recorded), 120)
        means = [round(frame.mean().item(), 4) for frame in recorded]
        self.assertEqual(len(spans), 3)
        values = [0.3, 0.5, 0.7]
        for k, (a, b) in enumerate(spans):
            own_from = spans[k - 1][1] if k else 0
            own_to = spans[k + 1][0] if k + 1 < len(spans) else b
            self.assertTrue(all(abs(m - values[k]) < 1e-4 for m in means[own_from:own_to]), (k, means[own_from:own_to]))
            if k + 1 < len(spans):
                fade = means[spans[k + 1][0]:b]
                self.assertEqual(len(fade), b - spans[k + 1][0])
                self.assertTrue(all(values[k] < m < values[k + 1] for m in fade) and fade == sorted(fade), fade)

    def test_chunked_nodes_publish_through_the_installed_house_saver(self):
        import av
        import torch
        from types import SimpleNamespace
        from comfy_api.latest import InputImpl
        from server import PromptServer
        core = Path(sys.argv[sys.argv.index("--comfy-root") + 1])
        saver_path = core / "custom_nodes/ComfyUI-DaSiWa-Nodes/nodes"
        if not (saver_path / "nodes_enhanced_video_combine.py").is_file():
            self.skipTest("DaSiWa saver is not installed in the selected Core")
        sys.path.insert(0, str(saver_path))
        try:
            with patch.object(PromptServer, "instance", SimpleNamespace(
                    routes=SimpleNamespace(get=lambda path: lambda f: f)), create=True):
                import nodes_enhanced_video_combine as combine
        finally:
            sys.path.remove(str(saver_path))
        source = self.chunk_fixture()
        original = window.SourceVideoStreamSave.INPUT_TYPES()
        refined = window.H3FaceRefineStreamSave.INPUT_TYPES()
        self.assertNotIn("frame_rate", original["required"])
        self.assertNotIn("audio", original["optional"])
        for name in window.REFINE_LAZY[:-1]:
            self.assertTrue(refined["required"][name][1].get("lazy"), name)
        self.assertTrue(refined["optional"]["audio_vae"][1].get("lazy"))
        self.assertNotIn("images", refined["required"])
        self.assertEqual(refined["optional"]["baseline"][0], "STRING")
        self.assertEqual(window.H3FaceRefineStreamSave().check_lazy_status(baseline=None), ["baseline"])
        saver = dict(codec="H.264", container="MP4", bit_depth="8-bit", quality=10, save_metadata=True,
                     filename_prefix="chunked_original", save_output=True, crop_to_audio=False,
                     audio_codec="AAC", audio_bitrate="192k", log_level="Standard",
                     save_first_frame=False, save_last_frame=False, seed=3, prompt={"chunked": True})
        def fake_refine(images, offset, audio=None, **kwargs):
            return torch.full_like(images, 0.25)
        with patch("folder_paths.get_input_directory", return_value=self.root), \
                patch("folder_paths.get_output_directory", return_value=self.root), \
                patch.dict(combine._ENCODER_NAMES, {"H.264": ("libx264",)}), \
                patch.object(window, "stream_window_frames", return_value=48):
            first = window.SourceVideoStreamSave().save(InputImpl.VideoFromFile(source), 0, 0, 2, **saver)
            baseline = first["result"][1]
            self.assertTrue(Path(baseline).is_file())
            self.assertEqual(window.H3FaceRefineStreamSave().check_lazy_status(
                baseline=baseline, sam_model=None, guider=None, video=1), ["sam_model", "guider"])
            with patch.object(window, "refine_frames", side_effect=fake_refine):
                second = window.H3FaceRefineStreamSave().save(
                    InputImpl.VideoFromFile(source), 0, 0, 2, sam_model=None, sam_conditioning=None,
                    detection_threshold=0.5, detect_interval=1, scene_threshold=0.0, noise=None, guider=None,
                    sampler=None, sigmas=None, vae=None, crop_factor=2.5, feather=6, audio_vae=object(),
                    baseline=baseline, **{**saver, "filename_prefix": "chunked"})
        for path, gray in ((baseline, None), (second["result"][1], 0.25)):
            with av.open(path) as media:
                frames = [f.to_ndarray(format="rgb24") for f in media.decode(video=0)]
                self.assertEqual(len(frames), 120)
                self.assertEqual(len(media.streams.audio), 1)
                self.assertIn("chunked", media.metadata.get("prompt", ""))
            if gray is not None:
                self.assertTrue(all(abs(f.mean() / 255 - gray) < 0.02 for f in frames))

    def test_chunked_refine_refuses_a_budget_below_one_crossfaded_window(self):
        source = self.chunk_fixture()
        refine = dict(sam_model=None, sam_conditioning=None, detection_threshold=0.5, max_objects=2,
                      detect_interval=1, scene_threshold=0.0, noise=None, guider=None, sampler=None,
                      sigmas=None, vae=None, crop_factor=2.5, feather=6, audio_vae=object(),
                      min_face=0, subjects="all")
        with self.assertRaisesRegex(MemoryError, "29-frame window"):
            self.recorded_stream(source, refine=refine, window_frames=20)

    def test_face_preview_reports_each_face_once_with_pictures_and_boxes(self):
        import json
        import torch
        from PIL import Image
        from comfy_api.latest import InputImpl
        source = self.chunk_fixture()
        def fake_track(images, first, end, *args):
            masks = torch.zeros(2, end - first, 48, 64)
            masks[0, :, 10:30, 8:24] = 1
            masks[1, :, 40:46, 40:48] = 1
            return tracked(*masks)
        with patch("folder_paths.get_input_directory", return_value=self.root), \
                patch("folder_paths.get_output_directory", return_value=self.root), \
                patch.object(window, "stream_window_frames", return_value=60), \
                patch.object(window, "track_shot", side_effect=fake_track):
            ui = window.H3FacePreview().preview(InputImpl.VideoFromFile(source), None, None, 0.5, 4, 1, 0.0, "DEAS/faces")["ui"]
        out, = ui["images"]
        self.assertEqual((out["type"], out["subfolder"]), ("output", "DEAS"))
        picture = Image.open(Path(self.root) / out["subfolder"] / out["filename"])
        data = json.loads(picture.text[window.PREVIEW_KEY])
        self.assertEqual((data["frames"], data["fps"], data["found"], data["shots"]), (120, 24.0, 2, [[0, 120]]))
        self.assertEqual(picture.size, (2 * 3 * 160, 160))
        large, small = data["faces"]
        self.assertEqual([(f["first"], f["last"], f["seen"], f["shot"]) for f in (large, small)], [(0, 119, 120, 0)] * 2)
        self.assertEqual((large["height"], small["height"]), (20, 6))
        self.assertEqual([b[0] for b in large["boxes"]], [*range(0, 120, 12), 119])
        # The boxes lead the refinement to exactly that face.
        skip = window.parse_skip(json.dumps({"tracks": [small["boxes"]]}))
        def boxes(face):
            return [window.box_at([tuple(b) for b in face["boxes"]], f) for f in range(36, 96)]
        self.assertTrue(window.skipped_face(skip, boxes(small), 36))
        self.assertFalse(window.skipped_face(skip, boxes(large), 36))

    def test_source_clip_is_padded_to_the_h3_grid_and_keeps_its_count(self):
        import torch
        from comfy_api.latest import InputImpl
        source = self.chunk_fixture("64x64", "square.mp4")
        with patch("folder_paths.get_input_directory", return_value=self.root):
            with self.assertRaisesRegex(ValueError, "steps of 32 pixels; this video is 64x48"):
                window.H3SourceClip().load(InputImpl.VideoFromFile(self.chunk_fixture()))
            images, audio, count = window.H3SourceClip().load(InputImpl.VideoFromFile(source))
            self.assertEqual((count, images.shape[0]), (120, 124))
            self.assertTrue(torch.equal(images[120:], images[119:120].expand(4, -1, -1, -1)))
            self.assertGreater(audio["waveform"].shape[-1], 0)
            with patch.object(window, "H3_MAX_FRAMES", 119), self.assertRaisesRegex(ValueError, "Cut it first"):
                window.H3SourceClip().load(InputImpl.VideoFromFile(source))

    def test_non_file_and_external_paths_rejected(self):
        with patch("folder_paths.get_input_directory",return_value=self.root):
            with self.assertRaisesRegex(ValueError,"not a Core SAM3"):
                window.SAM3VideoWindow().window(self.source(),None,0,0.25,4)
            with self.assertRaisesRegex(ValueError,"LoadVideo"):
                window.SAM3VideoWindow().window(object(),None,0,0.25,4)
        with patch("folder_paths.get_input_directory",return_value=os.path.join(self.root,"other")):
            with self.assertRaisesRegex(ValueError,"top-level"):
                window.SAM3VideoWindow().window(self.source(),self.model(),0,0.25,4)

    def test_enhance_source_and_windows_follow_a_trim_window(self):
        import torch
        from comfy_api.latest import InputImpl
        trimmed = InputImpl.VideoFromFile(self.path, start_time=0.5, duration=0.5)
        expected = trimmed.get_frame_count()
        width, height, fps, frames = window.enhance_source(self.path, lambda: None, trim=(0.5, 0.5))
        self.assertEqual((width, height, fps), (64, 48, Fraction(24)))
        self.assertEqual(frames, expected)
        decoded = list(window.enhance_windows(self.path, 5, lambda: None, trim=(0.5, 0.5)))
        self.assertEqual(len(decoded), (expected + 4) // 5)
        joined = torch.cat(decoded)
        self.assertEqual(joined.shape[0], expected)
        self.assertTrue(torch_equal(joined[0], trimmed.get_components().images[0]))
        width, height, fps, frames = window.enhance_source(self.path, lambda: None)
        self.assertEqual((width, height, fps, frames), (64, 48, Fraction(24), 24))
        joined = torch.cat(list(window.enhance_windows(self.path, 5, lambda: None)))
        self.assertEqual(joined.shape[0], 24)


class CoreShotTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        if "--comfy-root" not in sys.argv:
            raise unittest.SkipTest("explicit installed Core path required")

    def frames(self, levels, h=5, w=7):
        import torch
        return torch.tensor(levels, dtype=torch.float32)[:, None, None, None].expand(-1,h,w,3)

    def run_shots(self, images, threshold=0.3, no_faces=False):
        import torch
        import comfy.model_management as mm
        from types import SimpleNamespace
        from comfy_extras.nodes_sam3 import SAM3_TrackToMask
        calls = []
        def forward_video(**kwargs):
            frames = kwargs["images"]
            calls.append((frames, kwargs))
            n = len(frames)
            # Actual Core tracker execute + TrackToMask, only model inference is synthetic.
            packed = None if no_faces else torch.full((n,2,2,1), 1 if len(calls)%2 else 128, dtype=torch.uint8)
            return {"packed_masks":packed, "n_frames":n, "scores":[]}
        model = SimpleNamespace(model=SimpleNamespace(get_dtype=lambda:torch.float32,
            diffusion_model=SimpleNamespace(forward_video=forward_video)))
        conditioning = [object()]
        with patch.object(mm,"load_model_gpu"), patch("comfy_extras.nodes_sam3._extract_text_prompts",return_value=[(None,None,None)]), patch.object(SAM3_TrackToMask,"execute",wraps=SAM3_TrackToMask.execute) as union:
            with self.assertLogs(window._log,level="INFO") as logs:
                masks, = window.SAM3ShotMask().mask(images,model,conditioning,0.55,8,2,threshold)
            self.assertEqual(union.call_count,len(calls))
            for call in union.call_args_list:
                self.assertEqual(call.kwargs["object_indices"],"")
        self.assertEqual(masks.device.type,"cpu")
        self.assertEqual(masks.dtype,torch.float32)
        self.assertEqual(tuple(masks.shape),tuple(images.shape[:3]))
        self.assertEqual(len(logs.output),len(calls))
        for line in logs.output:
            self.assertIn("DEAS_SAM3ShotMask",line)
            self.assertIn("window_relative_frames_zero_based_half_open=[",line)
        offset = 0
        for frames, kwargs in calls:
            torch.testing.assert_close(frames,images[offset:offset+len(frames)].movedim(-1,1),rtol=0,atol=0)
            self.assertEqual(frames.untyped_storage().data_ptr(),images.untyped_storage().data_ptr())
            self.assertIsNone(kwargs["initial_masks"])
            self.assertEqual(kwargs["detect_interval"],2)
            self.assertEqual(kwargs["new_det_thresh"],0.55)
            self.assertEqual(kwargs["max_objects"],8)
            offset += len(frames)
        return masks, [len(f) for f,_ in calls]

    def test_resets_order_original_views_and_core_union(self):
        masks, lengths = self.run_shots(self.frames([0,0,1,1,0]))
        self.assertEqual(lengths,[2,2,1])
        self.assertGreater(float(masks[0,0,0]),0)
        self.assertEqual(float(masks[2,0,0]),0)
        self.assertGreater(float(masks[4,0,0]),0)

    def test_one_frame_no_cut_and_flash_edges(self):
        for levels, expected in [([0],[1]), ([0,0,0],[3]), ([0,1,0],[1,1,1]),
                                 ([0,1,1],[1,2]), ([0,0,1],[2,1]), ([0,0.25],[1,1])]:
            with self.subTest(levels=levels):
                _, lengths = self.run_shots(self.frames(levels),threshold=0.25)
                self.assertEqual(lengths,expected)
        _, lengths = self.run_shots(self.frames([0,1]),threshold=1)
        self.assertEqual(lengths,[1,1])

    def test_no_faces_remain_zero_and_tiles_cover_odd_edges(self):
        masks, lengths = self.run_shots(self.frames([0,1,1],h=129,w=131),no_faces=True)
        self.assertEqual(lengths,[1,2])
        self.assertEqual(float(masks.sum()),0)

    def test_mean_score_not_max_or_downsample_and_input_not_mutated(self):
        import torch
        images = self.frames([0,0],h=129,w=131).clone()
        images[1,-1,-1,:] = 1
        original = images.clone()
        _, lengths = self.run_shots(images,threshold=0.01)
        self.assertEqual(lengths,[2])
        torch.testing.assert_close(images,original,rtol=0,atol=0)

    def test_invalid_frames_thresholds_and_union_fail_closed(self):
        import torch
        from comfy_api.latest import io
        from comfy_extras.nodes_sam3 import SAM3_VideoTrack, SAM3_TrackToMask
        node = window.SAM3ShotMask()
        def run(images,threshold=0.3):
            return node.mask(images,object(),object(),0.5,8,1,threshold)
        for images in [torch.empty(0,2,2,3),torch.zeros(1,2,2,4),torch.zeros(1,2,2,3,dtype=torch.uint8),
                       self.frames([math.nan]),self.frames([math.inf]),self.frames([-0.1]),self.frames([1.1])]:
            with self.subTest(shape=images.shape), patch.object(SAM3_VideoTrack,"execute") as tracker:
                with self.assertRaises(ValueError): run(images)
                tracker.assert_not_called()
        for threshold in [True,0,-1,1.1,math.nan,math.inf,"0.3"]:
            with self.assertRaises(ValueError): run(self.frames([0]),threshold)
        track = {"orig_size":(5,7),"n_frames":1,"packed_masks":None}
        for masks in [torch.zeros(2,5,7),torch.zeros(1,7,5),torch.full((1,5,7),math.nan),torch.full((1,5,7),1.1)]:
            with patch.object(SAM3_VideoTrack,"execute",return_value=io.NodeOutput(track)), patch.object(SAM3_TrackToMask,"execute",return_value=io.NodeOutput(masks)):
                with self.assertRaises(ValueError): run(self.frames([0]))
        for bad in [{**track,"n_frames":2},{**track,"orig_size":(7,5)}, {**track,"packed_masks":torch.zeros(2,1,2,1,dtype=torch.uint8)},
                    {**track,"packed_masks":torch.zeros(1,1,2,1)},
                    {**track,"packed_masks":torch.zeros(1,1,1009,1,dtype=torch.uint8)},
                    {**track,"packed_masks":torch.zeros(1,1,1,127,dtype=torch.uint8)}]:
            with patch.object(SAM3_VideoTrack,"execute",return_value=io.NodeOutput(bad)), patch.object(SAM3_TrackToMask,"execute") as union:
                with self.assertRaises(ValueError): run(self.frames([0]))
                union.assert_not_called()

    def test_interrupt_during_scoring_and_between_shots(self):
        import comfy.model_management as mm
        from comfy_api.latest import io
        from comfy_extras.nodes_sam3 import SAM3_VideoTrack
        with patch.object(mm,"throw_exception_if_processing_interrupted",side_effect=RuntimeError("scoring stop")), patch.object(SAM3_VideoTrack,"execute") as tracker:
            with self.assertRaisesRegex(RuntimeError,"scoring stop"):
                window.SAM3ShotMask().mask(self.frames([0,1]),None,None,0.5,8,1,0.3)
            tracker.assert_not_called()
        count = 0
        def tracker(**kwargs):
            nonlocal count
            count += 1
            return io.NodeOutput({"orig_size":(5,7),"n_frames":1,"packed_masks":None})
        checks = 0
        def interrupt():
            nonlocal checks
            checks += 1
            # Two scoring tiles, pre-allocation, pre-shot, post-track, union tile, next-shot.
            if checks == 7: raise RuntimeError("between shots")
        with patch.object(mm,"throw_exception_if_processing_interrupted",side_effect=interrupt), patch.object(SAM3_VideoTrack,"execute",side_effect=tracker):
            with self.assertRaisesRegex(RuntimeError,"between shots"):
                window.SAM3ShotMask().mask(self.frames([0,1]),None,None,0.5,8,1,0.3)
        self.assertEqual(count,1)


class CoreRefineTests(unittest.TestCase):
    """Crop/pad/stitch arithmetic with real Core helpers; only SAM/H3 inference is synthetic."""
    @classmethod
    def setUpClass(cls):
        if "--comfy-root" not in sys.argv:
            raise unittest.SkipTest("explicit installed Core path required")

    def test_crop_box_scales_with_face_height_clamps_to_frame_and_reports_presence(self):
        import torch
        mask = torch.zeros(10, 100, 200, dtype=torch.bool)
        mask[2:8, 40:60, 100:120] = True
        tops, lefts, side, present = window.crop_box(mask, 2.5)
        self.assertEqual((tops, lefts, side), ([25] * 10, [85] * 10, 50))
        self.assertEqual(present.nonzero().flatten().tolist(), [2, 3, 4, 5, 6, 7])
        edge = torch.zeros(3, 100, 200, dtype=torch.bool)
        edge[:, 0:10, 190:200] = True
        self.assertEqual(window.crop_box(edge, 2.5)[:3], ([0] * 3, [175] * 3, 25))
        huge = torch.zeros(2, 100, 200, dtype=torch.bool)
        huge[:, 10:90, 10:20] = True
        self.assertEqual(window.crop_box(huge, 8.0)[2], 100)
        self.assertIsNone(window.crop_box(torch.zeros(4, 8, 8, dtype=torch.bool), 2.5))
        self.assertEqual((window.face_height(mask), window.face_height(huge)), (20, 80))
        # A face crossing the frame: same face-scaled side, box follows it, smoothed, held when lost.
        walk = torch.zeros(20, 100, 400, dtype=torch.bool)
        for f in range(20):
            if f != 10:
                walk[f, 40:60, 10 + 18 * f:30 + 18 * f] = True
        tops, lefts, side, present = window.crop_box(walk, 2.5)
        self.assertEqual((side, int(present.sum()), set(tops)), (50, 19, {25}))
        self.assertEqual(lefts, sorted(lefts))
        self.assertGreater(lefts[-1] - lefts[0], 250)
        for f in present.nonzero().flatten().tolist():  # the face stays inside its moving crop
            self.assertTrue(walk[f, :, lefts[f]:lefts[f] + side].sum() == walk[f].sum(), f)
        self.assertTrue(max(b - a for a, b in zip(lefts, lefts[1:])) <= 20)
        self.assertEqual(window.face_height(torch.zeros(2, 4, 4, dtype=torch.bool)), 0)

    def test_feather_grows_and_softens_without_leaking_far(self):
        import torch
        mask = torch.zeros(1, 21, 21, dtype=torch.bool)
        mask[0, 10, 10] = True
        self.assertTrue(torch.equal(window.feather_mask(mask, 0), mask.float()))
        soft = window.feather_mask(mask, 2)
        self.assertEqual(soft[0, 10, 10].item(), 1.0)
        self.assertTrue(0 < soft[0, 10, 13].item() < 1)
        self.assertEqual(soft[0, 0, 0].item(), 0.0)

    def test_shot_audio_slices_frame_exact_and_silent_pads_to_h3_length(self):
        import torch
        wave = torch.arange(1, 96001, dtype=torch.float32)[None, None].repeat(1, 2, 1)
        clip = window.shot_audio({"waveform": wave, "sample_rate": 48000}, 24, 48, 39)
        self.assertEqual(clip["sample_rate"], 48000)
        self.assertEqual(clip["waveform"].shape, (1, 2, 78000))
        self.assertEqual(clip["waveform"][0, 0, 0].item(), 48001)
        self.assertEqual(clip["waveform"][0, 0, 47999].item(), 96000)
        self.assertEqual(clip["waveform"][0, :, 48000:].abs().sum().item(), 0)

    def test_refine_refuses_non_h3_rate_before_any_inference(self):
        import torch
        with self.assertRaisesRegex(ValueError, "24 fps"):
            window.H3FaceRefine().refine(torch.zeros(5, 8, 8, 3), 30.0, None, None, 0.5, 4, 1, 0.0,
                                         None, None, None, None, None, 2.5, 6)

    def test_still_image_refines_one_frame_with_padding_and_preserves_unmasked_pixels(self):
        import torch
        from types import SimpleNamespace
        from comfy_extras import nodes_sam3, nodes_custom_sampler
        from comfy_extras.nodes_minimax_h3 import temporal_shape
        self.assertEqual(window.H3FaceRefine.INPUT_TYPES()["optional"].get("still_image"),
                         ("BOOLEAN", {"default": False}))
        images = torch.full((1, 64, 96, 3), 0.25)
        original = images.clone()
        mask = torch.zeros(1, 64, 96)
        mask[:, 20:30, 40:50] = 1
        seen = {}
        class Vae:
            def encode(self, pixels):
                seen["pixels"] = pixels.clone()
                return torch.zeros(1, 24, temporal_shape(1)[1], 48, 48)
            def decode(self, latent):
                return torch.ones(1, temporal_shape(1)[0], 768, 768, 3)
        def sample(**kwargs):
            seen["noise_mask"] = kwargs["latent_image"]["noise_mask"].unbind()
            seen["sound"] = kwargs["latent_image"]["samples"].unbind()[1]
            return SimpleNamespace(result=({"samples": kwargs["latent_image"]["samples"]},))
        track = tracked(mask)
        with patch.object(window, "track_shot", return_value=track) as tracker, \
                patch.object(nodes_sam3.SAM3_TrackToMask, "execute", return_value=SimpleNamespace(result=(mask,))), \
                patch.object(nodes_custom_sampler.SamplerCustomAdvanced, "execute", side_effect=sample):
            out, = window.H3FaceRefine().refine(images, 24.0, None, None, 0.5, 4, 1, 0.0,
                                               None, None, None, None, Vae(), 2.5, 0, still_image=True,
                                               colour_match=0.0)
        self.assertEqual(tracker.call_args.args[1:3], (0, 1))
        self.assertEqual(tuple(seen["pixels"].shape), (5, 768, 768, 3))
        self.assertTrue(torch.equal(seen["pixels"], seen["pixels"][:1].expand_as(seen["pixels"])))
        self.assertEqual(float(seen["sound"].abs().sum()), 0)
        self.assertEqual(tuple(out.shape), tuple(images.shape))
        self.assertAlmostEqual(out[:, 20:30, 40:50].mean().item(), 1.0, places=4)
        outside = out.clone(); outside[:, 20:30, 40:50] = 0.25
        self.assertTrue(torch.equal(outside, original))
        self.assertTrue(torch.equal(images, original))
        self.assertEqual((float(seen["noise_mask"][0].min()), float(seen["noise_mask"][1].max())), (1.0, 0.0))

    def test_still_mode_rejects_multi_frame_audio_and_coercions_before_tracking(self):
        import torch
        from comfy_extras import nodes_custom_sampler
        audio = {"waveform": torch.zeros(1, 2, 100), "sample_rate": 48000}
        with patch.object(window, "track_shot", return_value={"packed_masks": None}) as tracker, \
                patch.object(nodes_custom_sampler.SamplerCustomAdvanced, "execute") as sampler:
            for count, flag, sound in [(2, True, None), (5, True, None), (1, 1, None),
                                        (1, "true", None), (1, None, None), (1, True, audio)]:
                with self.subTest(count=count, flag=flag, audio=sound is not None):
                    with self.assertRaisesRegex(ValueError, "still_image"):
                        window.H3FaceRefine().refine(torch.zeros(count, 8, 8, 3), 24.0,
                            None, None, 0.5, 4, 1, 0.0, None, None, None, None, None, 2.5, 0,
                            audio=sound, audio_vae=object() if sound else None, still_image=flag)
            tracker.assert_not_called()
            sampler.assert_not_called()

    def test_still_no_face_and_short_video_shots_keep_exact_source_without_sampling(self):
        import torch
        from comfy_extras import nodes_custom_sampler
        with patch.object(window, "track_shot", return_value={"packed_masks": None}) as tracker, \
                patch.object(nodes_custom_sampler.SamplerCustomAdvanced, "execute") as sampler:
            for count in [1, 2, 3, 4]:
                images = torch.full((count, 8, 8, 3), 0.25)
                out, = window.H3FaceRefine().refine(images, 24.0, None, None, 0.5, 4, 1, 0.0,
                                                   None, None, None, None, None, 2.5, 0)
                self.assertTrue(torch.equal(out, images))
            images = torch.tensor([0., 0., 1., 1., 0., 0.])[:, None, None, None].expand(-1, 8, 8, 3)
            out, = window.H3FaceRefine().refine(images, 24.0, None, None, 0.5, 4, 1, 0.3,
                                               None, None, None, None, None, 2.5, 0)
            self.assertTrue(torch.equal(out, images))
            tracker.assert_not_called()
            images = torch.full((1, 8, 8, 3), 0.25)
            out, = window.H3FaceRefine().refine(images, 24.0, None, None, 0.5, 4, 1, 0.0,
                                               None, None, None, None, None, 2.5, 0, still_image=True)
            self.assertTrue(torch.equal(out, images))
            tracker.assert_called_once()
            sampler.assert_not_called()

    def test_refine_pads_to_h3_grid_holds_audio_and_stitches_only_the_feathered_face(self):
        import torch
        from types import SimpleNamespace
        from comfy_extras import nodes_sam3, nodes_custom_sampler
        from comfy_extras.nodes_minimax_h3 import temporal_shape
        frames, h, w = 30, 64, 96
        images = torch.full((frames, h, w, 3), 0.25)
        mask = torch.zeros(frames, h, w)
        mask[:, 20:30, 40:50] = 1
        seen = {}
        class Vae:
            def encode(self, pixels):
                seen["pixels"] = tuple(pixels.shape)
                return torch.zeros(1, 24, temporal_shape(frames)[1], 48, 48)
            def decode(self, latent):
                return torch.ones(1, 39, 768, 768, 3)
        def sample(**kwargs):
            seen["noise_mask"] = kwargs["latent_image"]["noise_mask"].unbind()
            return SimpleNamespace(result=({"samples": kwargs["latent_image"]["samples"]},))
        track = tracked(mask)
        with patch.object(window, "track_shot", return_value=track), \
                patch.object(nodes_sam3.SAM3_TrackToMask, "execute", return_value=SimpleNamespace(result=(mask,))), \
                patch.object(nodes_custom_sampler.SamplerCustomAdvanced, "execute", side_effect=sample):
            out, = window.H3FaceRefine().refine(images, 24.0, None, None, 0.5, 4, 1, 0.0, None, None, None, None,
                                               Vae(), 2.5, 0, colour_match=0.0)
        self.assertEqual(seen["pixels"], (39, 768, 768, 3))
        video_mask, audio_mask = seen["noise_mask"]
        self.assertEqual((video_mask.min().item(), audio_mask.max().item()), (1.0, 0.0))
        self.assertEqual(out.shape, images.shape)
        self.assertAlmostEqual(out[:, 20:30, 40:50].mean().item(), 1.0, places=4)
        outside = out.clone(); outside[:, 20:30, 40:50] = 0.25
        self.assertTrue(torch.equal(outside, images))
        # A minimum face size above the 10 px face keeps the original pixels without sampling.
        seen.clear()
        with patch.object(window, "track_shot", return_value=track), \
                patch.object(nodes_sam3.SAM3_TrackToMask, "execute", return_value=SimpleNamespace(result=(mask,))), \
                patch.object(nodes_custom_sampler.SamplerCustomAdvanced, "execute", side_effect=sample):
            out, = window.H3FaceRefine().refine(images, 24.0, None, None, 0.5, 4, 1, 0.0, None, None, None, None,
                                               Vae(), 2.5, 0, min_face=11)
        self.assertEqual(seen, {})
        self.assertTrue(torch.equal(out, images))

    def test_refine_primary_subject_refines_only_the_largest_tracked_face(self):
        import torch
        from types import SimpleNamespace
        from comfy_extras import nodes_sam3, nodes_custom_sampler
        from comfy_extras.nodes_minimax_h3 import temporal_shape
        frames, h, w = 30, 64, 96
        images = torch.full((frames, h, w, 3), 0.25)
        small, big = torch.zeros(frames, h, w), torch.zeros(frames, h, w)
        small[:, 5:9, 5:9] = 1
        big[:, 30:44, 60:74] = 1
        asked = []
        def masks(track_data, object_indices):
            asked.append(object_indices)
            return SimpleNamespace(result=({"0": small, "1": big}[object_indices],))
        class Vae:
            def encode(self, pixels):
                return torch.zeros(1, 24, temporal_shape(frames)[1], 48, 48)
            def decode(self, latent):
                return torch.ones(1, 39, 768, 768, 3)
        sample = lambda **kw: SimpleNamespace(result=({"samples": kw["latent_image"]["samples"]},))
        def run(subjects):
            asked.clear()
            with patch.object(window, "track_shot", return_value=tracked(small, big)), \
                    patch.object(nodes_sam3.SAM3_TrackToMask, "execute", side_effect=masks), \
                    patch.object(nodes_custom_sampler.SamplerCustomAdvanced, "execute", side_effect=sample):
                return window.H3FaceRefine().refine(images, 24.0, None, None, 0.5, 4, 1, 0.0, None, None, None,
                                                    None, Vae(), 2.5, 0, subjects=subjects,
                                                    colour_match=0.0)[0]
        out = run("primary")
        self.assertEqual(asked, ["1"])
        self.assertTrue(torch.equal(out[:, 5:9, 5:9], images[:, 5:9, 5:9]))
        self.assertAlmostEqual(out[:, 30:44, 60:74].mean().item(), 1.0, places=4)
        run("all")
        self.assertEqual(asked, ["0", "1"])
        with self.assertRaisesRegex(ValueError, "subjects"):
            run("everyone")

    def test_left_out_faces_and_shots_keep_their_pixels_and_primary_picks_from_the_rest(self):
        import torch
        from types import SimpleNamespace
        from comfy_extras import nodes_custom_sampler
        from comfy_extras.nodes_minimax_h3 import temporal_shape
        frames = 30
        images = torch.full((frames, 64, 96, 3), 0.25)
        small, big = torch.zeros(frames, 64, 96), torch.zeros(frames, 64, 96)
        small[:, 5:13, 8:16] = 1
        big[:, 30:44, 64:78] = 1
        class Vae:
            def encode(self, pixels):
                return torch.zeros(1, 24, temporal_shape(frames)[1], 48, 48)
            def decode(self, latent):
                return torch.ones(1, 39, 768, 768, 3)
        sample = lambda **kw: SimpleNamespace(result=({"samples": kw["latent_image"]["samples"]},))
        # Frames 100.. of the source; the big face was left out in the preview.
        track = [(100, 64, 30, 78, 44), (129, 64, 30, 78, 44)]
        def run(**kwargs):
            with patch.object(window, "track_shot", return_value=tracked(small, big)) as tracker, \
                    patch.object(nodes_custom_sampler.SamplerCustomAdvanced, "execute", side_effect=sample):
                out = window.refine_frames(images, 100, None, None, 0.5, 4, 1, 0.0, None, None, None, None, Vae(), 2.5, 0,
                                           colour_match=0.0, **kwargs)
            return out, tracker.call_count
        for subjects in ("all", "primary"):
            out, _ = run(skip={"shots": [], "tracks": [track]}, subjects=subjects)
            self.assertTrue(torch.equal(out[:, 30:44, 64:78], images[:, 30:44, 64:78]))
            self.assertAlmostEqual(out[:, 5:13, 8:16].mean().item(), 1.0, places=4)
        out, tracked_shots = run(skip={"shots": [(90, 140)], "tracks": []})
        self.assertIs(out, images)
        self.assertEqual(tracked_shots, 0, "a left-out shot is not even tracked")
        # Only a caller that owns the frames has them changed in place.
        out, _ = run()
        self.assertIsNot(out, images)
        self.assertEqual(images.max().item(), 0.25)
        own = images.clone()
        with patch.object(window, "track_shot", return_value=tracked(small, big)), \
                patch.object(nodes_custom_sampler.SamplerCustomAdvanced, "execute", side_effect=sample):
            same = window.refine_frames(own, 0, None, None, 0.5, 4, 1, 0.0, None, None, None, None, Vae(), 2.5, 0,
                                        colour_match=0.0, owned=True)
        self.assertIs(same, own)
        self.assertTrue(torch.equal(own, out))

    def test_track_boxes_follow_the_masks_in_source_pixels(self):
        import torch
        mask = torch.zeros(3, 64, 96)
        mask[0, 20:30, 41:53] = 1
        mask[2, 0:64, 95:96] = 1
        track = tracked(mask, torch.zeros(3, 64, 96))
        self.assertEqual(window.track_boxes(track), [[(41, 20, 53, 30), None, (95, 0, 96, 64)], [None] * 3])
        track["orig_size"] = (128, 288)
        self.assertEqual(window.track_boxes(track)[0][0], (123, 40, 159, 60))
        self.assertEqual(window.track_boxes({"packed_masks": None}), [])

    @unittest.skipIf(importlib.util.find_spec("scipy") is None, "requires installed scipy")
    def test_stray_mask_pixels_do_not_stretch_a_face(self):
        import torch
        mask = torch.zeros(4, 128, 256)
        mask[:, 40:80, 100:140] = 1        # the face, 1600 pixels
        mask[0, 3, 250] = mask[0, 120, 1] = 1  # stray pixels
        mask[1, 80, 140] = 1               # touches a corner of the face
        mask[2, 84:90, 100:110] = 1        # a real fragment, 3.75 % of it
        mask[3] = 0
        lone = torch.zeros(4, 128, 256)
        lone[1, 5, 9] = 1                  # nothing larger in this frame: kept
        track = tracked(mask, lone)
        before = track["packed_masks"].clone()
        clean = window.drop_specks(track)
        self.assertEqual(window.track_boxes(track)[0][0], (1, 3, 251, 121))
        self.assertEqual(window.track_boxes(clean), [
            [(100, 40, 140, 80), (100, 40, 141, 81), (100, 40, 140, 90), None], [None, (9, 5, 10, 6), None, None]])
        self.assertTrue(torch.equal(track["packed_masks"], before), "the tracker's own result is not changed")
        self.assertTrue(torch.equal(clean["packed_masks"][1:], before[1:]))
        self.assertEqual(window.drop_specks({"packed_masks": None}), {"packed_masks": None})
        side = lambda t: window.crop_box(self.unpacked(t, 0), 2.5)[2]
        self.assertEqual((side(track), side(clean)), (128, 125))

    @staticmethod
    def unpacked(track, obj):
        import torch
        packed = track["packed_masks"][:, obj]
        return torch.stack([(packed >> bit) & 1 for bit in range(8)], dim=-1).flatten(2).bool()

    def test_refine_save_streams_the_same_pixels_as_the_image_node(self):
        import torch
        from types import SimpleNamespace
        from comfy_extras import nodes_custom_sampler
        from comfy_extras.nodes_minimax_h3 import temporal_shape
        frames = 30
        images = torch.rand(frames, 64, 96, 3)
        mask = torch.zeros(frames, 64, 96)
        mask[:, 20:30, 40:50] = 1
        class Vae:
            def encode(self, pixels):
                return torch.zeros(1, 24, temporal_shape(frames)[1], 48, 48)
            def decode(self, latent):
                return torch.ones(1, 39, 768, 768, 3) * 0.75
        sample = lambda **kw: SimpleNamespace(result=({"samples": kw["latent_image"]["samples"]},))
        written = {}
        class Sink:
            def __getitem__(self, key):
                return SimpleNamespace(copy_=lambda part, at=key[2].start: written.__setitem__(at, part[0, :, 0].permute(1, 2, 0)))
            def finish(self):
                written["done"] = True
        class Stream:
            def _pack(self):
                return SimpleNamespace(_audio_file=lambda audio: (audio, None))
            def publish(self, decode, shape, audio, depth, **kwargs):
                written.update(shape=shape, depth=depth, rate=kwargs["frame_rate"], tag=kwargs["log_tag"])
                decode(Sink())
                return "saved"
        saver = dict(codec="Auto", container="MP4", bit_depth="Auto", quality=10, save_metadata=True,
                     filename_prefix="x", save_output=True)
        original = images.clone()
        with tempfile.NamedTemporaryFile() as baseline, patch.object(window, "_stream_module", return_value=Stream()), \
                patch.object(window, "track_shot", return_value=tracked(mask)), \
                patch.object(nodes_custom_sampler.SamplerCustomAdvanced, "execute", side_effect=sample):
            args = (None, None, 0.5, 4, 1, 0.0, None, None, None, None, Vae(), 2.5, 4)
            self.assertEqual(window.H3FaceRefineSave().save(images, 24.0, baseline.name, 24.0, *args, **saver), "saved")
            whole, = window.H3FaceRefine().refine(images, 24.0, *args)
        self.assertEqual((written["shape"], written["depth"], written["rate"], written["done"]), ((1, 3, frames, 64, 96), 8, 24.0, True))
        self.assertTrue(torch.equal(torch.stack([written[f] for f in range(frames)]), whole))
        self.assertTrue(torch.equal(images, original))
        self.assertFalse(torch.equal(whole, original))
        lazy = window.H3FaceRefineSave().check_lazy_status
        self.assertEqual(lazy(baseline=None, images=None), ["baseline"])
        self.assertEqual(lazy(baseline="", images=None, audio=None, vae=1, sam_model=None), ["images", "audio", "sam_model"])

    def refine_run(self, images, mask, **kwargs):
        """One tracked face through H3FaceRefine with a synthetic H3 pass that returns all-ones
        crops; returns the output and the sigmas the sampler was given."""
        import torch
        from types import SimpleNamespace
        from comfy_extras import nodes_sam3, nodes_custom_sampler
        from comfy_extras.nodes_minimax_h3 import temporal_shape
        frames = images.shape[0]
        seen = {}
        class Vae:
            def encode(self, pixels):
                return torch.zeros(1, 24, temporal_shape(frames)[1], 48, 48)
            def decode(self, latent):
                return torch.ones(1, temporal_shape(frames)[0], 768, 768, 3)
        def sample(**kw):
            seen["sigmas"] = kw["sigmas"]
            return SimpleNamespace(result=({"samples": kw["latent_image"]["samples"]},))
        track = tracked(mask)
        args = dict(sigmas=None, guider=None)
        args.update(kwargs)
        with patch.object(window, "track_shot", return_value=track), \
                patch.object(nodes_sam3.SAM3_TrackToMask, "execute", return_value=SimpleNamespace(result=(mask,))), \
                patch.object(nodes_custom_sampler.SamplerCustomAdvanced, "execute", side_effect=sample):
            sigmas, guider = args.pop("sigmas"), args.pop("guider")
            out, = window.H3FaceRefine().refine(images, 24.0, None, None, 0.5, 4, 1, 0.0, None, guider, None,
                                               sigmas, Vae(), 2.5, 0, **args)
        return out, seen.get("sigmas")

    def test_strength_builds_a_continuous_schedule_scaled_down_for_large_faces(self):
        import torch
        import comfy.model_sampling
        import comfy.samplers
        from types import SimpleNamespace
        self.assertEqual((window.face_scale(10), window.face_scale(30), window.face_scale(120),
                          window.face_scale(500)), (1.0, 1.0, 0.35, 0.35))
        self.assertAlmostEqual(window.face_scale(75), 0.675)

        class Sampling(comfy.model_sampling.ModelSamplingAV, comfy.model_sampling.CONST):
            pass
        sampling = Sampling()
        sampling.set_parameters(shift=10.0, audio_shift=3.0)
        guider = SimpleNamespace(model_patcher=SimpleNamespace(get_model_object=lambda name: sampling))

        def basic(steps, denoise):  # Core BasicScheduler arithmetic
            return comfy.samplers.calculate_sigmas(sampling, "simple", int(steps / denoise)).cpu()[-(steps + 1):]
        # The H3 REF2VA bug case: 8 steps at shift 10, strength 0.3 split the generation schedule
        # at sigma ~0.77; a small face keeps that strength, a 200 px face starts far lower.
        old_split = comfy.samplers.calculate_sigmas(sampling, "simple", 8).cpu()[-3:]
        self.assertGreater(float(old_split[0]), 0.75)
        small = window.refine_sigmas(guider, "simple", 8, 0.3)
        torch.testing.assert_close(small, basic(3, 0.3))
        large = window.refine_sigmas(guider, "simple", 8, 0.3 * window.face_scale(200))
        torch.testing.assert_close(large, basic(2, 0.105))
        self.assertLess(float(large[0]), 0.6)
        self.assertEqual(float(large[-1]), 0.0)

        frames, h, w = 30, 64, 96
        images = torch.full((frames, h, w, 3), 0.25)
        mask = torch.zeros(frames, h, w)
        mask[:, 20:30, 40:50] = 1
        legacy = torch.tensor([0.5, 0.2, 0.0])
        _, given = self.refine_run(images, mask, sigmas=legacy, colour_match=0.0)
        self.assertIs(given, legacy)
        with self.assertLogs(window._log, level="INFO") as logs:
            _, given = self.refine_run(images, mask, sigmas=legacy, guider=guider, strength=0.25, steps=8,
                                       colour_match=0.0)
        torch.testing.assert_close(given, basic(2, 0.25))  # a 10 px face: full strength
        self.assertTrue(any("face=10px strength=0.250 steps=2" in line for line in logs.output))
        for bad in [dict(strength=1.5, steps=8), dict(strength=0.3, steps=0), dict(strength=True, steps=8),
                    dict(strength=0.3, steps=8, scheduler=""), dict(colour_match=-1.0)]:
            with self.subTest(bad=bad), self.assertRaisesRegex(ValueError, "strength"):
                self.refine_run(images, mask, **bad)

    def test_paste_mask_is_averaged_over_neighbouring_frames(self):
        import torch
        frames, h, w = 30, 64, 96
        images = torch.full((frames, h, w, 3), 0.25)
        mask = torch.zeros(frames, h, w)
        mask[10:20, 20:30, 40:50] = 1
        out, _ = self.refine_run(images, mask, colour_match=0.0)
        face = out[:, 25, 45, 0]
        # The face fades in and out over the averaging window instead of popping.
        expected = {8: 0.2, 9: 0.4, 10: 0.6, 11: 0.8, 12: 1.0, 17: 1.0, 18: 0.8, 19: 0.6, 20: 0.4, 21: 0.2}
        for f, share in expected.items():
            self.assertAlmostEqual(face[f].item(), 0.25 + 0.75 * share, places=4, msg=f)
        self.assertTrue(torch.equal(out[:7], images[:7]))
        self.assertTrue(torch.equal(out[23:], images[23:]))

    def test_colour_match_gives_the_refined_face_the_replaced_face_statistics(self):
        import torch
        frames, h, w = 30, 64, 96
        images = torch.full((frames, h, w, 3), 0.25)
        images[:, 20:30, 40:45] = 0.15
        images[:, 20:30, 45:50] = 0.35
        mask = torch.zeros(frames, h, w)
        mask[:, 20:30, 40:50] = 1
        out, _ = self.refine_run(images, mask)  # default colour_match 1.0
        # All-ones crops have no spread: only the mean moves, onto the original face's mean.
        self.assertAlmostEqual(out[:, 20:30, 40:50].mean().item(), 0.25, places=4)
        half, _ = self.refine_run(images, mask, colour_match=0.5)
        self.assertAlmostEqual(half[:, 20:30, 40:50].mean().item(), 0.625, places=4)
        # Spread is matched too: a textured refined face takes the original's std.
        torch.manual_seed(0)
        refined = torch.rand(frames, 10, 10, 3) * 0.4 + 0.5
        crops = torch.nn.functional.pad(refined.movedim(-1, 1), (5, 5, 5, 5)).movedim(1, -1)
        original = images.clone()
        matched = window.colour_matched(crops, original, mask.bool(), [(15, 35)] * frames, 20, 1.0)
        region = matched[:, 5:15, 5:15]
        source = original[:, 20:30, 40:50]
        for c in range(3):
            self.assertAlmostEqual(region[..., c].mean().item(), source[..., c].mean().item(), places=3)
            self.assertAlmostEqual(region[..., c].std(unbiased=False).item(),
                                   source[..., c].std(unbiased=False).item(), places=3)


class CoreEnhanceTests(unittest.TestCase):
    """Streamed TVE upscale/RIFE against the whole-clip Core nodes, with real model files (CPU)."""
    @classmethod
    def setUpClass(cls):
        if "--comfy-root" not in sys.argv:
            raise unittest.SkipTest("explicit installed Core path required")
        cls.upscale = os.environ.get("DEAS_TEST_UPSCALE_MODEL", "")
        cls.rife = os.environ.get("DEAS_TEST_RIFE_MODEL", "")
        if not (os.path.isfile(cls.upscale) and os.path.isfile(cls.rife)):
            raise unittest.SkipTest("DEAS_TEST_UPSCALE_MODEL and DEAS_TEST_RIFE_MODEL must name model files")
        import subprocess
        cls.temp = tempfile.TemporaryDirectory(prefix="deas-enhance-stream-")
        cls.root = cls.temp.name
        cls.source = os.path.join(cls.root, "motion.mp4")
        subprocess.run(["ffmpeg", "-hide_banner", "-loglevel", "error", "-y",
                        "-f", "lavfi", "-i", "testsrc2=size=64x48:rate=24:duration=1",
                        "-f", "lavfi", "-i", "sine=frequency=440:sample_rate=48000:duration=1",
                        "-c:v", "libx264", "-pix_fmt", "yuv444p", "-qp", "0", "-threads", "1",
                        "-c:a", "aac", "-shortest", cls.source], check=True)

    @classmethod
    def tearDownClass(cls):
        if hasattr(cls, "temp"):
            cls.temp.cleanup()

    def models(self):
        from comfy_extras.nodes_upscale_model import UpscaleModelLoader
        from comfy_extras.nodes_frame_interpolation import FrameInterpolationModelLoader
        with patch("folder_paths.get_full_path_or_raise", side_effect=lambda folder, name: name):
            upscale = window._node_result(UpscaleModelLoader.execute(self.upscale))
            rife = window._node_result(FrameInterpolationModelLoader.execute(self.rife))
        return upscale, rife

    def streamed(self, upscale, rife, multiplier, window_frames, source=None, video=None):
        import torch
        from types import SimpleNamespace
        from comfy_api.latest import InputImpl
        stream = window._stream_module()
        recorded, published = [], {}
        house = SimpleNamespace(_audio_file=lambda audio: ((audio["waveform"][0], audio["sample_rate"]) if audio else None, None),
                                _reclaim_encode_ram=lambda target: None)
        def publish(decode, shape, audio, depth, **kwargs):
            published.update(shape=shape, audio=audio, **kwargs)
            decode(stream.FrameSink(shape, recorded.append, lambda: None))
            return {"result": (torch.empty(0), "out.mp4")}
        saver = dict(codec="H.264", container="MP4", bit_depth="8-bit", quality=20, save_metadata=False,
                     filename_prefix="enhanced", save_output=True)
        with patch("folder_paths.get_input_directory", return_value=self.root), \
                patch.object(window, "_stream_module", return_value=SimpleNamespace(
                    _pack=lambda: house, publish=publish, FrameSink=stream.FrameSink,
                    first_encoder_memory=lambda *args: 0)), \
                patch.object(window, "enhance_window_frames", return_value=window_frames):
            window.VideoEnhanceStreamSave().save(video or InputImpl.VideoFromFile(source or self.source), upscale_model=upscale,
                                                 interp_model=rife, multiplier=multiplier, **saver)
        return recorded, published

    def test_streamed_windows_equal_the_whole_clip_core_upscale_and_interpolation(self):
        import torch
        from comfy_api.latest import InputImpl
        from comfy_extras.nodes_upscale_model import ImageUpscaleWithModel
        from comfy_extras.nodes_frame_interpolation import FrameInterpolate
        upscale, rife = self.models()
        images = InputImpl.VideoFromFile(self.source).get_components().images
        self.assertEqual(tuple(images.shape), (24, 48, 64, 3))
        whole = window._node_result(ImageUpscaleWithModel.execute(upscale, images))
        whole_rife = window._node_result(FrameInterpolate.execute(rife, whole, 2))
        for multiplier, expected, window_frames in [(1, whole, 7), (2, whole_rife, 7), (2, whole_rife, 24)]:
            with self.subTest(multiplier=multiplier, window_frames=window_frames):
                recorded, published = self.streamed(upscale, rife if multiplier > 1 else None, multiplier, window_frames)
                self.assertEqual(published["shape"], (1, 3, expected.shape[0], 96, 128))
                self.assertEqual(published["frame_rate"], 24.0 * multiplier)
                self.assertEqual(published["audio"][1], 48000)
                self.assertEqual(len(recorded), expected.shape[0])
                difference = max((frame - expected[k].float()).abs().max().item() for k, frame in enumerate(recorded))
                self.assertLess(difference, 2e-3, difference)

    def test_a_sliced_source_enhances_only_its_range_like_the_core_nodes_on_that_slice(self):
        # PLAN P-09d: Core `Video Slice` hands the saver a trimmed VideoFromFile; frames, count and
        # audio must be the slice's, equal to the whole-clip Core nodes run on the same slice.
        from comfy_api.latest import InputImpl
        from comfy_extras.nodes_upscale_model import ImageUpscaleWithModel
        from comfy_extras.nodes_frame_interpolation import FrameInterpolate
        upscale, rife = self.models()
        sliced = InputImpl.VideoFromFile(self.source).as_trimmed(0.25, 0.5)
        images = sliced.get_components().images
        self.assertLess(images.shape[0], 24)
        whole = window._node_result(ImageUpscaleWithModel.execute(upscale, images))
        whole_rife = window._node_result(FrameInterpolate.execute(rife, whole, 2))
        for multiplier, expected in [(1, whole), (2, whole_rife)]:
            with self.subTest(multiplier=multiplier):
                recorded, published = self.streamed(upscale, rife if multiplier > 1 else None, multiplier, 5,
                                                     video=InputImpl.VideoFromFile(self.source).as_trimmed(0.25, 0.5))
                self.assertEqual(published["shape"], (1, 3, expected.shape[0], 96, 128))
                self.assertEqual(len(recorded), expected.shape[0])
                difference = max((frame - expected[k].float()).abs().max().item() for k, frame in enumerate(recorded))
                self.assertLess(difference, 2e-3, difference)
                # The soundtrack is the slice's too (0.5 s at 48 kHz), not the whole second.
                self.assertLessEqual(published["audio"][0].shape[-1], int(0.5 * 48000) + 1024)

    def test_ntsc_rate_and_a_container_without_a_frame_count_stream_too(self):
        import subprocess
        import av
        from comfy_api.latest import InputImpl
        from comfy_extras.nodes_upscale_model import ImageUpscaleWithModel
        source = os.path.join(self.root, "ntsc.mkv")
        subprocess.run(["ffmpeg", "-hide_banner", "-loglevel", "error", "-y",
                        "-f", "lavfi", "-i", "testsrc2=size=64x48:rate=30000/1001:duration=1",
                        "-c:v", "libx264", "-pix_fmt", "yuv420p", "-threads", "1", source], check=True)
        with av.open(source) as media:
            self.assertEqual(media.streams.video[0].frames, 0, "fixture must lack a stream frame count")
        upscale, _ = self.models()
        images = InputImpl.VideoFromFile(source).get_components().images
        whole = window._node_result(ImageUpscaleWithModel.execute(upscale, images))
        recorded, published = self.streamed(upscale, None, 1, 7, source)
        self.assertAlmostEqual(published["frame_rate"], 30000 / 1001)
        self.assertIsNone(published["audio"])
        self.assertEqual(len(recorded), whole.shape[0])
        self.assertLess(max((frame - whole[k].float()).abs().max().item() for k, frame in enumerate(recorded)), 2e-3)

    def test_upscale_runs_a_few_frames_per_model_call(self):
        upscale, _ = self.models()
        seen = []
        from comfy_extras.nodes_upscale_model import ImageUpscaleWithModel
        original = ImageUpscaleWithModel.execute
        def spy(model, image):
            seen.append(image.shape[0])
            return original(model, image)
        with patch.object(ImageUpscaleWithModel, "execute", side_effect=spy):
            self.streamed(upscale, None, 1, 24)
        self.assertEqual(sum(seen), 24)
        self.assertTrue(all(n <= window.ENHANCE_GPU_BATCH for n in seen), seen)

    def test_streamed_enhance_publishes_through_the_installed_house_saver(self):
        import av
        from types import SimpleNamespace
        from comfy_api.latest import InputImpl
        from server import PromptServer
        core = Path(sys.argv[sys.argv.index("--comfy-root") + 1])
        saver_path = core / "custom_nodes/ComfyUI-DaSiWa-Nodes/nodes"
        if not (saver_path / "nodes_enhanced_video_combine.py").is_file():
            self.skipTest("DaSiWa saver is not installed in the selected Core")
        sys.path.insert(0, str(saver_path))
        try:
            with patch.object(PromptServer, "instance", SimpleNamespace(
                    routes=SimpleNamespace(get=lambda path: lambda f: f)), create=True):
                import nodes_enhanced_video_combine as combine
        finally:
            sys.path.remove(str(saver_path))
        node = window.VideoEnhanceStreamSave.INPUT_TYPES()
        self.assertEqual(node["required"]["video"], ("VIDEO",))
        self.assertNotIn("images", node["required"])
        self.assertNotIn("frame_rate", node["required"])
        self.assertEqual({k: node["optional"][k][0] for k in ("upscale_model", "interp_model", "multiplier")},
                         {"upscale_model": "UPSCALE_MODEL", "interp_model": "INTERP_MODEL", "multiplier": "INT"})
        upscale, rife = self.models()
        saver = dict(codec="H.264", container="MP4", bit_depth="8-bit", quality=10, save_metadata=True,
                     filename_prefix="tve_stream", save_output=True, crop_to_audio=False,
                     audio_codec="AAC", audio_bitrate="192k", log_level="Standard",
                     save_first_frame=False, save_last_frame=False, seed=3, prompt={"tve": True})
        with patch("folder_paths.get_input_directory", return_value=self.root), \
                patch("folder_paths.get_output_directory", return_value=self.root), \
                patch.dict(combine._ENCODER_NAMES, {"H.264": ("libx264",)}), \
                patch.object(window, "enhance_window_frames", return_value=10):
            result = window.VideoEnhanceStreamSave().save(InputImpl.VideoFromFile(self.source), upscale_model=upscale,
                                                          interp_model=rife, multiplier=2, **saver)
        asset = result["ui"]["gifs"][0]
        self.assertEqual((asset["width"], asset["height"], asset["fps"]), (128, 96, 48.0))
        with av.open(result["result"][1]) as media:
            frames = sum(1 for _ in media.decode(video=0))
            self.assertEqual(len(media.streams.audio), 1)
            self.assertIn("tve", media.metadata.get("prompt", ""))
        self.assertEqual(frames, 47)

    def test_finished_windows_are_released_before_the_next_one_is_made(self):
        import torch
        import weakref
        made, alive = [], []
        def upscale(model, images, interrupt, batch=4):
            alive.append(sum(ref() is not None for ref in made))
            result = images.repeat_interleave(2, 1).repeat_interleave(2, 2)
            made.append(weakref.ref(result.untyped_storage()))
            return result
        class Model:
            scale = 2.0
        with patch.object(window, "upscale_frames", side_effect=upscale):
            recorded, _ = self.post_streamed(torch.rand(20, 48, 64, 3), None, Model(), None, 1, 5)
        self.assertEqual((len(recorded), alive), (20, [0, 0, 0, 0]))

    def test_idle_models_are_released_before_the_plan_is_refused(self):
        import torch
        class Model:
            scale = 2.0
        calls = []
        def reclaim(target, measure=None, tag=""):
            calls.append((target, tag))
            return 10 ** 6
        with patch.object(window, "reclaim_host_memory", side_effect=reclaim):
            with self.assertRaisesRegex(MemoryError, "one 128x96 frame window, but only .* after releasing"):
                self.post_streamed(torch.rand(3, 48, 64, 3), None, Model(), None, 1, 0)
        self.assertEqual(len(calls), 1)
        self.assertGreater(calls[0][0], window.STREAM_MARGIN)
        self.assertEqual(calls[0][1], window.POST_TAG)

    def test_a_budget_below_one_frame_is_refused_before_decoding(self):
        upscale, _ = self.models()
        with self.assertRaisesRegex(MemoryError, "one 128x96 frame window"):
            self.streamed(upscale, None, 1, 0)

    def post_streamed(self, images, audio, upscale, rife, multiplier, window_frames, bit_depth="8-bit", codec="H.264"):
        import torch
        from types import SimpleNamespace
        stream = window._stream_module()
        recorded, published = [], {}
        house = SimpleNamespace(_audio_file=lambda audio: ((audio["waveform"][0], audio["sample_rate"]) if audio else None, None),
                                _reclaim_encode_ram=lambda target: None, detect_bit_depth=lambda images: 10)
        def publish(decode, shape, audio, depth, **kwargs):
            published.update(shape=shape, audio=audio, depth=depth, **kwargs)
            decode(stream.FrameSink(shape, recorded.append, lambda: None))
            return {"result": (torch.empty(0), "out.mp4")}
        saver = dict(codec=codec, container="MP4", bit_depth=bit_depth, quality=20, save_metadata=False,
                     filename_prefix="processed", save_output=True)
        baseline = os.path.join(self.root, "baseline.mp4")
        Path(baseline).write_bytes(b"x")
        with patch.object(window, "_stream_module", return_value=SimpleNamespace(
                    _pack=lambda: house, publish=publish, FrameSink=stream.FrameSink,
                    first_encoder_memory=lambda *args: 0)), \
                patch.object(window, "enhance_window_frames", return_value=window_frames):
            window.VideoPostStreamSave().save(images, 24.0, baseline, audio=audio, upscale_model=upscale,
                                              interp_model=rife, multiplier=multiplier, **saver)
        return recorded, published

    def test_in_memory_post_stream_equals_the_whole_clip_core_upscale_and_interpolation(self):
        # PLAN P-02d1: a generation job's decoded frames, not a file, feed the same windowed core.
        import torch
        from comfy_api.latest import InputImpl
        from comfy_extras.nodes_upscale_model import ImageUpscaleWithModel
        from comfy_extras.nodes_frame_interpolation import FrameInterpolate
        upscale, rife = self.models()
        components = InputImpl.VideoFromFile(self.source).get_components()
        images, audio = components.images, components.audio
        before = images.clone()
        whole = window._node_result(ImageUpscaleWithModel.execute(upscale, images))
        whole_rife = window._node_result(FrameInterpolate.execute(rife, whole, 2))
        for multiplier, expected, window_frames in [(1, whole, 7), (2, whole_rife, 7), (2, whole_rife, 24), (2, whole_rife, 5)]:
            with self.subTest(multiplier=multiplier, window_frames=window_frames):
                recorded, published = self.post_streamed(images, audio, upscale, rife if multiplier > 1 else None,
                                                         multiplier, window_frames)
                self.assertEqual(published["shape"], (1, 3, expected.shape[0], 96, 128))
                self.assertEqual(published["frame_rate"], 24.0 * multiplier)
                self.assertEqual(published["audio"][0].data_ptr(), audio["waveform"][0].data_ptr(), "the job's own soundtrack")
                self.assertEqual(published["log_tag"], window.POST_TAG)
                self.assertEqual(len(recorded), expected.shape[0])
                difference = max((frame - expected[k].float()).abs().max().item() for k, frame in enumerate(recorded))
                self.assertLess(difference, 2e-3, difference)
        self.assertTrue(torch.equal(images, before), "the decoded batch is never modified")

    def test_in_memory_post_stream_bit_depth_follows_the_house_auto_rule(self):
        import torch
        upscale, _ = self.models()
        images = torch.rand(3, 48, 64, 3)
        for bit_depth, codec, depth in [("Auto", "Auto", 8), ("Auto", "H.264", 10), ("8-bit", "H.264", 8), ("10-bit", "Auto", 10)]:
            with self.subTest(bit_depth=bit_depth, codec=codec):
                _, published = self.post_streamed(images, None, upscale, None, 1, 2, bit_depth=bit_depth, codec=codec)
                self.assertEqual(published["depth"], depth)
                self.assertIsNone(published["audio"])



class CoreRelayTests(unittest.TestCase):
    """Streamed RelayVSR against the whole-clip core nodes (RelayVSRConditioning, KSampler, VSR
    Decode) on CPU: a random-weight Flash decoder with the release architecture and a recorded
    deterministic stand-in for the one-step keyframe sampler (no 5B weights needed)."""
    @classmethod
    def setUpClass(cls):
        if "--comfy-root" not in sys.argv:
            raise unittest.SkipTest("explicit installed Core path required")
        import subprocess
        cls.temp = tempfile.TemporaryDirectory(prefix="deas-relay-stream-")
        cls.root = cls.temp.name
        cls.source = os.path.join(cls.root, "relay.mp4")
        # 34 frames: keyframes 0, 15, 30, 33 (a short last window).
        subprocess.run(["ffmpeg", "-hide_banner", "-loglevel", "error", "-y",
                        "-f", "lavfi", "-i", "testsrc2=size=64x48:rate=24",
                        "-f", "lavfi", "-i", "sine=frequency=440:sample_rate=48000:duration=2",
                        "-frames:v", "34", "-c:v", "libx264", "-pix_fmt", "yuv444p", "-qp", "0", "-threads", "1",
                        "-c:a", "aac", "-shortest", cls.source], check=True)

    @classmethod
    def tearDownClass(cls):
        if hasattr(cls, "temp"):
            cls.temp.cleanup()

    def flash(self, factor=2):
        import json
        import torch
        import comfy.sd
        import comfy.ldm.wan.model_vsr as vsr
        generator = torch.Generator().manual_seed(7)
        weights = {k: torch.randn(v.shape, generator=generator) * 0.02 for k, v in vsr.RelayFlash(factor).state_dict().items()}
        return comfy.sd.VAE(sd=weights, metadata={"config": json.dumps({"upscale_factor": factor})})

    def model(self, stride=8):
        import torch
        from types import SimpleNamespace
        diffusion = SimpleNamespace(positive_conditioning=torch.zeros(4, 8), latent_stride=stride, lq_proj_in=object())
        return SimpleNamespace(model=SimpleNamespace(diffusion_model=diffusion,
                                                     latent_format=SimpleNamespace(latent_channels=48)))

    @staticmethod
    def sampler(calls):
        import torch
        def sample(model, seed, steps, cfg, sampler_name, scheduler, positive, negative, latent, denoise=1.0):
            keyframes = positive[0][1]["lq_images"]
            calls.append(dict(seed=seed, steps=steps, cfg=cfg, sampler=sampler_name, scheduler=scheduler,
                              denoise=denoise, same_negative=negative is positive, keyframes=keyframes.clone(),
                              shape=tuple(latent["samples"].shape)))
            noise = torch.randn(latent["samples"].shape, generator=torch.Generator().manual_seed(seed))
            return ({"samples": noise * 0.5 + keyframes.mean(dim=(1, 2, 3)).view(1, 1, -1, 1, 1)},)
        return sample

    def whole(self, vae, detail):
        import nodes
        from comfy_api.latest import InputImpl
        from comfy_extras.nodes_wan import RelayVSRConditioning, VSRDecode
        images = InputImpl.VideoFromFile(self.source).get_components().images
        calls = []
        positive, latent = RelayVSRConditioning.execute(self.model(), images).result
        with patch.object(nodes, "common_ksampler", side_effect=self.sampler(calls)):
            samples = nodes.KSampler().sample(self.model(), 0, 1, 1.0, "euler", "simple", positive, positive, latent, denoise=1.0)[0]
        return images, window._node_result(VSRDecode.execute(vae, samples, images, detail)), calls

    def streamed(self, vae, detail, window_frames, model=None, rife=None):
        import nodes
        import torch
        from types import SimpleNamespace
        from comfy_api.latest import InputImpl
        stream = window._stream_module()
        recorded, published, calls = [], {}, []
        house = SimpleNamespace(_audio_file=lambda audio: ((audio["waveform"][0], audio["sample_rate"]) if audio else None, None),
                                _reclaim_encode_ram=lambda target: None)
        def publish(decode, shape, audio, depth, **kwargs):
            published.update(shape=shape, audio=audio, **kwargs)
            decode(stream.FrameSink(shape, recorded.append, lambda: None))
            return {"result": (torch.empty(0), "out.mp4")}
        saver = dict(codec="H.264", container="MP4", bit_depth="8-bit", quality=20, save_metadata=False,
                     filename_prefix="enhanced", save_output=True)
        with patch("folder_paths.get_input_directory", return_value=self.root), \
                patch.object(window, "_stream_module", return_value=SimpleNamespace(
                    _pack=lambda: house, publish=publish, FrameSink=stream.FrameSink,
                    first_encoder_memory=lambda *args: 0)), \
                patch.object(window, "enhance_window_frames", return_value=window_frames), \
                patch.object(nodes, "common_ksampler", side_effect=self.sampler(calls)):
            window.VideoEnhanceStreamSave().save(InputImpl.VideoFromFile(self.source), relay_model=model or self.model(),
                                                 relay_vae=vae, relay_detail=detail, interp_model=rife,
                                                 multiplier=2 if rife else 1, **saver)
        return recorded, published, calls

    def test_streamed_windows_equal_the_whole_clip_core_relay_vsr(self):
        import torch
        vae = self.flash()
        for detail, window_frames in [(1.0, 7), (0.5, 34), (1.0, 16)]:
            with self.subTest(detail=detail, window_frames=window_frames):
                images, expected, whole_calls = self.whole(vae, detail)
                self.assertEqual(tuple(images.shape), (34, 48, 64, 3))
                self.assertEqual(tuple(expected.shape), (34, 96, 128, 3))
                recorded, published, calls = self.streamed(vae, detail, window_frames)
                # The keyframe model ran once, on exactly the frames the core node picks, with the template settings.
                self.assertEqual(len(calls), 1)
                self.assertTrue(torch.equal(calls[0].pop("keyframes"), whole_calls[0].pop("keyframes")))
                self.assertEqual(calls[0], whole_calls[0])
                self.assertEqual(calls[0], dict(seed=0, steps=1, cfg=1.0, sampler="euler", scheduler="simple", denoise=1.0,
                                                same_negative=True, shape=(1, 48, 4, 6, 8)))
                self.assertEqual(published["shape"], (1, 3, 34, 96, 128))
                self.assertEqual(published["frame_rate"], 24.0)
                self.assertEqual(published["audio"][1], 48000)
                self.assertEqual(len(recorded), 34)
                difference = max((frame - expected[k].float().clamp(0, 1)).abs().max().item() for k, frame in enumerate(recorded))
                self.assertLess(difference, 1e-5, difference)

    def test_rife_after_streamed_relay_vsr_equals_the_whole_clip_chain(self):
        path = os.environ.get("DEAS_TEST_RIFE_MODEL", "")
        if not os.path.isfile(path):
            self.skipTest("DEAS_TEST_RIFE_MODEL must name a RIFE model file")
        from comfy_extras.nodes_frame_interpolation import FrameInterpolate, FrameInterpolationModelLoader
        with patch("folder_paths.get_full_path_or_raise", side_effect=lambda folder, name: name):
            rife = window._node_result(FrameInterpolationModelLoader.execute(path))
        vae = self.flash()
        _, relayed, _ = self.whole(vae, 1.0)
        expected = window._node_result(FrameInterpolate.execute(rife, relayed, 2))
        recorded, published, _ = self.streamed(vae, 1.0, 7, rife=rife)
        self.assertEqual(published["shape"], (1, 3, 67, 96, 128))
        self.assertEqual(published["frame_rate"], 48.0)
        self.assertEqual(len(recorded), 67)
        difference = max((frame - expected[k].float().clamp(0, 1)).abs().max().item() for k, frame in enumerate(recorded))
        self.assertLess(difference, 2e-3, difference)

    def test_in_memory_post_stream_equals_the_whole_clip_core_relay_vsr(self):
        import nodes
        import torch
        from types import SimpleNamespace
        vae = self.flash()
        stream = window._stream_module()
        images, expected, whole_calls = self.whole(vae, 1.0)
        before = images.clone()
        for window_frames in (7, 16, 34):
            with self.subTest(window_frames=window_frames):
                recorded, published, calls = [], {}, []
                house = SimpleNamespace(_audio_file=lambda audio: (None, None), _reclaim_encode_ram=lambda target: None)
                def publish(decode, shape, audio, depth, **kwargs):
                    published.update(shape=shape, **kwargs)
                    decode(stream.FrameSink(shape, recorded.append, lambda: None))
                    return {"result": (torch.empty(0), "out.mp4")}
                baseline = os.path.join(self.root, "baseline.mp4")
                Path(baseline).write_bytes(b"x")
                with patch.object(window, "_stream_module", return_value=SimpleNamespace(
                            _pack=lambda: house, publish=publish, FrameSink=stream.FrameSink,
                    first_encoder_memory=lambda *args: 0)), \
                        patch.object(window, "enhance_window_frames", return_value=window_frames), \
                        patch.object(nodes, "common_ksampler", side_effect=self.sampler(calls)):
                    window.VideoPostStreamSave().save(images, 24.0, baseline, relay_model=self.model(), relay_vae=vae,
                                                      relay_detail=1.0, codec="H.264", container="MP4", bit_depth="8-bit",
                                                      quality=20, save_metadata=False, filename_prefix="p", save_output=True)
                self.assertEqual(len(calls), 1)
                self.assertTrue(torch.equal(calls[0].pop("keyframes"), whole_calls[0]["keyframes"]))
                self.assertEqual(published["shape"], (1, 3, 34, 96, 128))
                self.assertEqual(len(recorded), 34)
                difference = max((frame - expected[k].float().clamp(0, 1)).abs().max().item() for k, frame in enumerate(recorded))
                self.assertLess(difference, 1e-5, difference)
        self.assertTrue(torch.equal(images, before))

    def test_mismatched_factor_and_half_inputs_are_refused_before_decoding(self):
        with self.assertRaisesRegex(ValueError, "x2, the Flash decoder x4"):
            self.streamed(self.flash(4), 1.0, 7)
        with self.assertRaisesRegex(ValueError, "both its model and its Flash decoder"):
            window.stream_enhance_save(None, {}, relay_model=self.model())

    def test_short_vram_retries_the_keyframe_model_with_its_cache_in_ram(self):
        import comfy.ldm.wan.model_vsr as vsr
        import comfy.model_management as mm
        import torch
        original, attempts = vsr.RelayVSRSelfAttention.forward, []
        def latent(model, keyframes):
            attempts.append(vsr.RelayVSRSelfAttention.forward is not original)
            if len(attempts) <= failures:
                raise mm.OOM_EXCEPTION("CUDA")
            return "latent"
        model, keyframes = self.model(), torch.zeros(4, 48, 64, 3)
        with patch.object(window, "relay_keyframe_latent", side_effect=latent), \
                patch.object(window, "relay_cache_bytes", return_value=10 ** 9), \
                patch.object(window, "reclaim_host_memory", side_effect=lambda *a, **k: free):
            for failures, free, outcome in [(0, 0, "latent"), (1, 10 ** 10, "latent"),
                                            (2, 10 ** 10, "not enough VRAM for RelayVSR on 64x48"), (1, 10 ** 9, "cache to RAM needs")]:
                with self.subTest(failures=failures, free=free):
                    attempts.clear()
                    if outcome == "latent":
                        self.assertEqual(window.relay_keyframes_fitted(model, keyframes, True, "T"), "latent")
                    else:
                        with self.assertRaisesRegex(RuntimeError, outcome):
                            window.relay_keyframes_fitted(model, keyframes, True, "T")
                    self.assertEqual(attempts, [False, True][:1 if failures == 0 or free == 10 ** 9 else 2])
                    self.assertIs(vsr.RelayVSRSelfAttention.forward, original)

    def test_the_attention_cache_size_follows_the_factor(self):
        from types import SimpleNamespace
        def size(stride):
            return window.relay_cache_bytes(SimpleNamespace(latent_stride=stride, num_heads=24, dim=3072, blocks=range(30)), 1440, 2560)
        self.assertAlmostEqual(size(8) / 1024 ** 3, 7.5, delta=0.3)
        self.assertEqual(size(4), 4 * size(8))

    def test_the_attention_cache_in_ram_gives_identical_results(self):
        import comfy.ldm.wan.model_vsr as vsr
        import comfy.ops
        import torch
        torch.manual_seed(1)
        model = vsr.RelayVSRWanModel(upscale_factor=2, patch_size=(1, 2, 2), in_dim=48, out_dim=48, dim=96, ffn_dim=128,
                                     freq_dim=32, text_dim=16, text_len=8, num_heads=4, num_layers=2,
                                     operations=comfy.ops.disable_weight_init, device="cpu", dtype=torch.float32)
        for value in (*model.parameters(), *model.buffers()):
            torch.nn.init.normal_(value, std=0.05)
        inputs = (torch.randn(1, 48, 7, 6, 8), torch.tensor([500.0]), torch.randn(1, 8, 16))
        lq = torch.rand(1, 3, 7, 48, 64)
        stores, plain = [], vsr.RelayVSRSelfAttention.forward
        def spy(module, x, freqs, cache, start, store, transformer_options={}):
            stores.append(cache is not None and store)
            return plain(module, x, freqs, cache, start, store, transformer_options=transformer_options)
        with torch.no_grad(), patch.object(vsr, "RELAY_WAN_CHUNK_TOKENS", 1), patch.object(vsr, "RELAY_WAN_CACHE_KEYFRAMES", 0):
            expected = model(*inputs, lq_pixels=lq, transformer_options={})
            with patch.object(vsr.RelayVSRSelfAttention, "forward", spy), window.relay_cache_on_host():
                got = model(*inputs, lq_pixels=lq, transformer_options={})
        self.assertTrue(any(stores), "the chunked pass must use the cache")
        self.assertTrue(torch.isfinite(expected).all() and expected.abs().max() > 0)
        self.assertTrue(torch.equal(got, expected))

    def test_a_budget_below_the_keyframes_is_refused_before_decoding(self):
        with patch.object(window, "reclaim_host_memory", return_value=10**6):
            with self.assertRaisesRegex(MemoryError, "RelayVSR needs about"):
                self.streamed(self.flash(), 1.0, 7)

    def test_schema_offers_the_relay_inputs(self):
        with patch.object(window, "_saver_schema", return_value={"required": {}, "optional": {}}):
            node = window.VideoEnhanceStreamSave.INPUT_TYPES()
        self.assertEqual({k: node["optional"][k][0] for k in ("relay_model", "relay_vae", "relay_detail")},
                         {"relay_model": "MODEL", "relay_vae": "VAE", "relay_detail": "FLOAT"})

if __name__ == "__main__":
    if "--comfy-root" in sys.argv:
        root=sys.argv[sys.argv.index("--comfy-root")+1]
        sys.path.insert(0,root)
        # Core policy must be set before its model-management import.
        from comfy.cli_args import args
        args.cpu=True
    unittest.main(argv=[sys.argv[0]],verbosity=2)
