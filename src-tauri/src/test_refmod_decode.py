"""CPU contracts of the RefMod reader: python src-tauri/src/test_refmod_decode.py (needs torch + safetensors)."""
import importlib.util
import json
from pathlib import Path
import tempfile
import types
import unittest

import torch
from safetensors.torch import save_file

spec = importlib.util.spec_from_file_location("deas_refmod_decode", Path(__file__).with_name("refmod_decode.py"))
adapter = importlib.util.module_from_spec(spec)
spec.loader.exec_module(adapter)


def vae(kind, decoder=True):
    model = type(kind, (), {"decoder": object()} if decoder else {})()
    return types.SimpleNamespace(first_stage_model=model)


VIDEO, AUDIO = vae("MiniMaxH3VideoVAE"), vae("MiniMaxH3AudioVAE")


class RefModDecode(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)
        adapter.roots = lambda: [str(self.root)]

    def bundle(self, name, *members, **meta):
        path = self.root / f"{name}.safetensors"
        path.parent.mkdir(parents=True, exist_ok=True)
        save_file({f"ref_{i}": t.clone() for i, (t, _) in enumerate(members)}, path, metadata={"refmod_meta": json.dumps(
            {"_format_version": 5, "kind": "bundle", "members": [m for _, m in members], **meta})})
        return path

    def load(self, name, member, model, stamp=None):
        return adapter.RefModMember().load(name, stamp or adapter.contents(name)["identity"], member, model, "r")

    def test_mixed_bundle_facts_and_exact_latents(self):
        clip = {"source_item_id": "m1", "source": "deas-inputs/a.mp4", "source_media_mode": "video_audio", "trim_start": 0}
        image, video, sound = torch.rand(1, 24, 1, 4, 6), torch.rand(1, 24, 7, 4, 4), torch.rand(1, 32, 2, 40)
        path = self.bundle("chars/hero", (image, {"kind": "image", "description": "front"}),
                           (video, {"kind": "video", **clip}), (sound, {"kind": "audio", **clip}),
                           (sound, {"kind": "audio", "source_item_id": "m2", "source": "b.wav"}), description="set")
        before = path.read_bytes()
        facts = adapter.contents("chars/hero")
        self.assertEqual(facts["description"], "set")
        self.assertEqual(facts["members"], [
            {"index": 0, "kind": "image", "description": "front", "output": "image", "pictures": 1, "width": 96, "height": 64},
            {"index": 1, "kind": "video", "description": "", "output": "video", "frames": 22, "seconds": 22 / 24,
             "width": 64, "height": 64, "sound": 2},
            {"index": 2, "kind": "audio", "description": "", "output": "audio", "seconds": 1.0},
            {"index": 3, "kind": "audio", "description": "", "output": "audio", "seconds": 1.0}])
        for member, tensor, model in ((0, image, VIDEO), (1, video, VIDEO), (2, sound, AUDIO)):
            self.assertTrue(torch.equal(self.load("chars/hero", member, model)[0]["samples"], tensor))
        self.assertEqual(path.read_bytes(), before)

    def test_stacked_stills_decode_one_by_one_and_real_clips_stay_whole(self):
        latent = torch.rand(1, 24, 3, 2, 2).half()
        stack = {"kind": "video", "source": "stack", "source_shape": "1x2x2 +1x2x2 +1x2x2"}
        self.bundle("stack", (latent, stack), (latent, {**stack, "source_shape": "2x2x2 +1x2x2"}))
        members = adapter.contents("stack")["members"]
        self.assertEqual((members[0]["output"], members[0]["pictures"]), ("image", 3))
        self.assertEqual((members[1]["output"], members[1]["frames"]), ("video", 9))
        samples = self.load("stack", 0, VIDEO)[0]["samples"]
        self.assertEqual((tuple(samples.shape), samples.dtype), ((3, 24, 1, 2, 2), torch.float32))
        self.assertTrue(torch.equal(samples[2, :, 0], latent[0, :, 2].float()))
        self.assertEqual(tuple(self.load("stack", 1, VIDEO)[0]["samples"].shape), (1, 24, 3, 2, 2))

    def test_legacy_single_file_and_sidecar(self):
        latent = torch.rand(1, 24, 2, 2, 2)
        save_file({"latent": latent}, self.root / "old.safetensors", metadata={"refmod_meta": json.dumps({"kind": "video", "_format_version": 2})})
        save_file({"latent": torch.rand(1, 32, 2, 4)}, self.root / "voice.safetensors")
        (self.root / "voice.json").write_text(json.dumps({"kind": "audio"}), encoding="utf-8")
        self.assertEqual(adapter.contents("old")["members"][0]["frames"], 5)
        self.assertTrue(torch.equal(self.load("old", 0, VIDEO)[0]["samples"], latent))
        self.assertEqual(adapter.contents("voice")["members"][0]["output"], "audio")

    def test_damaged_and_oversized_members_stay_listed_but_refuse(self):
        self.bundle("bad", (torch.zeros(1, 4, 1, 2, 2), {"kind": "image"}), (torch.full((1, 24, 1, 2, 2), float("nan")), {"kind": "image"}),
                    (torch.zeros(1, 24, 1, 2, 2), {"kind": "image"}))
        self.assertEqual([m.get("problem") for m in adapter.contents("bad")["members"]], ["layout", None, None])
        with self.assertRaisesRegex(ValueError, "layout"):
            self.load("bad", 0, VIDEO)
        with self.assertRaisesRegex(ValueError, "invalid numbers"):
            self.load("bad", 1, VIDEO)
        with self.assertRaisesRegex(ValueError, "no such member"):
            self.load("bad", 3, VIDEO)
        self.assertEqual(adapter._describe(0, {"kind": "video"}, [1, 24, 600, 90, 160], "F32")["problem"], "too-large")
        self.assertEqual(adapter._describe(0, {"kind": "audio"}, [1, 32, 2, 24001], "F32")["problem"], "too-large")
        # A bundle may declare more members than it stores.
        save_file({"ref_0": torch.zeros(1, 24, 1, 2, 2)}, self.root / "short.safetensors", metadata={"refmod_meta": json.dumps(
            {"_format_version": 5, "kind": "bundle", "members": [{"kind": "image"}, {"kind": "image"}]})})
        self.assertEqual([m.get("problem") for m in adapter.contents("short")["members"]], [None, "layout"])

    def test_wrong_vae_changed_file_and_bad_names(self):
        path = self.bundle("one", (torch.zeros(1, 24, 1, 2, 2), {"kind": "image"}), (torch.zeros(1, 32, 2, 4), {"kind": "audio"}))
        for member, model in ((0, AUDIO), (1, VIDEO), (0, vae("AutoencoderKL")), (0, vae("MiniMaxH3VideoVAE", decoder=False))):
            with self.assertRaisesRegex(ValueError, "MiniMax H3"):
                self.load("one", member, model)
        with self.assertRaisesRegex(ValueError, "changed"):
            self.load("one", 0, VIDEO, stamp="1-1")
        for name in ("", "../one", "/one", "a//b", "a\\b", "c:one", "%2e%2e/one", "one ", None):
            with self.assertRaisesRegex(ValueError, "Invalid RefMod name"):
                adapter.contents(name)
        with self.assertRaisesRegex(ValueError, "no longer"):
            adapter.contents("missing")
        save_file({"latent": torch.zeros(1)}, self.root / "lora.safetensors")
        with self.assertRaisesRegex(ValueError, "no supported metadata"):
            adapter.contents("lora")
        self.assertTrue(path.is_file())


if __name__ == "__main__":
    unittest.main()
