"""Contract of the DEAS RAM reserve's sizing (stubbed ComfyUI; no torch needed)."""
import importlib.util
import sys
import unittest
from pathlib import Path
from types import ModuleType, SimpleNamespace
from unittest.mock import patch


def load():
    memory = ModuleType("comfy.memory_management")
    model = ModuleType("comfy.model_management")
    model.intermediate_dtype = lambda: SimpleNamespace(itemsize=4)
    system = ModuleType("comfy.system_memory")
    comfy = ModuleType("comfy")
    comfy.memory_management, comfy.model_management, comfy.system_memory = memory, model, system
    server = ModuleType("server")
    server.PromptServer = SimpleNamespace(instance=SimpleNamespace(
        routes=SimpleNamespace(post=lambda path: lambda handler: handler)))
    aiohttp = ModuleType("aiohttp")
    aiohttp.web = SimpleNamespace()
    names = {"comfy": comfy, "comfy.memory_management": memory, "comfy.model_management": model,
             "comfy.system_memory": system, "server": server, "aiohttp": aiohttp}
    spec = importlib.util.spec_from_file_location("deas_ram_reserve_test", Path(__file__).with_name("ram_reserve.py"))
    module = importlib.util.module_from_spec(spec)
    with patch.dict(sys.modules, names):
        spec.loader.exec_module(module)
    return module


class Vae:
    first_stage_model = SimpleNamespace(
        decode_output_shape=lambda shape: (shape[0], 3, 277, shape[3] * 16, shape[4] * 16))


class ReserveTests(unittest.TestCase):
    def setUp(self):
        self.module = load()

    def need(self, value, extra, keep):
        with patch.object(self.module, "reserve") as reserve:
            self.assertEqual(self.module.RamReserve().run(value, extra, keep=keep), (value,))
        return reserve.call_args.args[0]

    def test_an_upscaled_latent_reserves_what_it_really_decodes(self):
        requested = 800 * 448 * 277 * 12
        video = SimpleNamespace(shape=(1, 48, 70, 90, 160))
        nested = SimpleNamespace(is_nested=True, unbind=lambda: (video, None))
        for samples in (video, nested):
            self.assertEqual(self.need({"samples": samples}, requested, Vae()), 2560 * 1440 * 277 * 12)

    def test_a_separate_latent_sizes_the_decode_and_its_copies(self):
        vae, latent = Vae(), {"samples": SimpleNamespace(shape=(1, 48, 70, 90, 160))}
        with patch.object(self.module, "reserve") as reserve:
            self.assertEqual(self.module.RamReserveDecode().run(vae, latent, 1000, 2), (vae,))
        self.assertEqual(reserve.call_args.args[0], 2 * 2560 * 1440 * 277 * 12)
        self.assertEqual(reserve.call_args.kwargs["keep"], (vae,))

    def test_unknown_values_keep_the_requested_size(self):
        self.assertEqual(self.need(object(), 1000, Vae()), 1000)
        self.assertEqual(self.need({"samples": SimpleNamespace(shape=(1, 2, 3, 4, 5))}, 1000, None), 1000)
        with self.assertLogs(level="WARNING"):
            self.assertEqual(self.need({"samples": SimpleNamespace(shape=(1, 2))}, 1000, Vae()), 1000)


if __name__ == "__main__":
    unittest.main()
