"""GGUF worker CUDA DLL discovery; no model, GPU or ComfyUI required."""
import importlib.util
import os
import tempfile
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent


def _load():
    spec = importlib.util.spec_from_file_location("deas_llm_worker", HERE / "llm_worker.py")
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


class CudaDllDirsTest(unittest.TestCase):
    def setUp(self):
        self.w = _load()

    def test_nvidia_bin_dirs_finds_cu_layouts(self):
        with tempfile.TemporaryDirectory() as tmp:
            sp = Path(tmp) / "site-packages"
            (sp / "nvidia" / "cu13" / "bin" / "x86_64").mkdir(parents=True)
            (sp / "nvidia" / "cu12" / "bin").mkdir(parents=True)
            dirs = self.w._nvidia_bin_dirs([str(sp)])
            self.assertIn(str(sp / "nvidia" / "cu13" / "bin" / "x86_64"), dirs)
            self.assertIn(str(sp / "nvidia" / "cu12" / "bin"), dirs)

    def test_nvidia_bin_dirs_ignores_files(self):
        with tempfile.TemporaryDirectory() as tmp:
            sp = Path(tmp) / "site-packages"
            (sp / "nvidia" / "cu13" / "bin").mkdir(parents=True)
            (sp / "nvidia" / "cu13" / "bin" / "loose.dll").write_text("x")
            dirs = self.w._nvidia_bin_dirs([str(sp)])
            self.assertIn(str(sp / "nvidia" / "cu13" / "bin"), dirs)
            self.assertTrue(all(os.path.isdir(d) for d in dirs))

    def test_cuda_dll_dirs_empty_off_windows(self):
        orig = self.w.sys.platform
        try:
            self.w.sys.platform = "linux"
            self.assertEqual(self.w._cuda_dll_dirs(), [])
        finally:
            self.w.sys.platform = orig


if __name__ == "__main__":
    unittest.main()
