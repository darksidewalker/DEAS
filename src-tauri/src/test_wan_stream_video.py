"""CPU-only contract tests for the Wan streaming export; no learned decoder or GPU inference is exercised."""
import ast
import importlib.util
import os
from pathlib import Path
import sys
import types
import unittest

HERE = Path(__file__).parent
CORE = Path(os.path.expanduser(os.environ.get('DEAS_TEST_COMFY_ROOT', '~/dev/deas-environment/ComfyUI')))
WAN_VAE_SOURCE = CORE / 'comfy/ldm/wan/vae.py'


def owned():
    spec = importlib.util.spec_from_file_location('h3_stream_video', HERE / 'h3_stream_video.py')
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


HAS_TORCH = importlib.util.find_spec('torch') is not None
HAS_CORE = HAS_TORCH and WAN_VAE_SOURCE.exists()


class FakeDecoder:
    """The stock decoder's call contract: windowed calls with the feat_cache/feat_idx carry,
    returning the list-of-chunks shape, with deterministic in-range output whose values depend on
    the carried cache (so a wrong carry order changes the product)."""

    def __init__(self, torch):
        self.torch = torch
        self.calls = []

    def __call__(self, x, feat_cache=None, feat_idx=None):
        torch = self.torch
        if feat_idx is None:
            feat_idx = [0]
        self.calls.append((x.shape[2], round(float(x.sum()), 6)))
        if feat_cache is not None:
            idx = feat_idx[0]
            cached = feat_cache[idx]
            feat_cache[idx] = x[:, :, -1:, :, :]
            feat_idx[0] += 1
        else:
            cached = None
        base = torch.sigmoid(x[:, :3]) * 0.5 + (0.25 if cached is not None else 0.0)
        return [base, base * 0.5]


class FakeModel:
    def __init__(self, torch):
        self.conv2 = lambda t: t * 2.0
        self.decoder = FakeDecoder(torch)


@unittest.skipUnless(HAS_CORE, 'optional torch/Core source absent')
class LoopEquivalenceTests(unittest.TestCase):
    """The temporal heart: the adapter's replicated window loop equals the stock `WanVAE.decode`
    exactly - same window slices, same carry order, same frame order and count - for every
    timeline shape, with the stock algorithm extracted from the owned Core source."""

    def stock_decode(self, torch):
        tree = ast.parse(WAN_VAE_SOURCE.read_text())
        cls = next(n for n in tree.body if isinstance(n, ast.ClassDef) and n.name == 'WanVAE')
        meth = next(n for n in cls.body if isinstance(n, ast.FunctionDef) and n.name == 'decode')
        namespace = {'torch': torch, 'count_cache_layers': lambda model: 3}
        exec(compile(ast.fix_missing_locations(ast.Module(body=[meth], type_ignores=[])),
                     str(WAN_VAE_SOURCE), 'exec'), namespace)
        return namespace['decode']

    def test_the_replicated_loop_equals_the_stock_decode(self):
        import torch
        module = owned()
        stock_decode = self.stock_decode(torch)
        for latents in (1, 2, 3, 4, 5, 7, 8, 9, 17):
            with self.subTest(latents=latents):
                z = torch.linspace(-2, 2, 4 * latents * 2 * 2).reshape(1, 4, latents, 2, 2)
                stock_model = FakeModel(torch)
                expected = stock_decode(stock_model, z)
                # The fake's law: two chunks per window frame, each window contributing its slices.
                frames = 2 * latents
                self.assertEqual(tuple(expected.shape), (1, 3, frames, 2, 2))
                adapter_model = FakeModel(torch)
                collected = []
                sink = module.FrameSink((1, 3, frames, 2, 2), lambda f: collected.append(f.clone()), lambda: None)
                written = module.decode_wan_stream(adapter_model, z, sink, lambda: None, lambda model: 3)
                sink.finish()
                self.assertEqual(written, frames)
                actual = torch.stack(collected).permute(3, 0, 1, 2).unsqueeze(0)
                self.assertTrue(torch.equal(expected, actual))
                # The window slicing and the carry order are identical call for call.
                self.assertEqual(adapter_model.decoder.calls, stock_model.decoder.calls)
                self.assertEqual(sink.outstanding, 0)
                self.assertEqual(sink.peak_outstanding, 1)

    def test_a_short_writer_is_refused_and_names_the_count(self):
        import torch
        module = owned()
        z = torch.linspace(-2, 2, 4 * 3 * 2 * 2).reshape(1, 4, 3, 2, 2)
        model = FakeModel(torch)
        sink = module.FrameSink((1, 3, 8, 2, 2), lambda f: None, lambda: None)  # one frame short
        with self.assertRaises(ValueError):
            module.decode_wan_stream(model, z, sink, lambda: None, lambda m: 3)


@unittest.skipUnless(HAS_TORCH, 'optional torch absent')
class MappedSinkTests(unittest.TestCase):
    """The Wan mapping rides the sink protocol: the stock [-1,1] -> [0,1] law, per write."""

    def test_window_writes_map_and_delegate_the_shape(self):
        import torch
        module = owned()
        collected = []
        sink = module.FrameSink((1, 3, 4, 2, 2), lambda f: collected.append(f.clone()), lambda: None)
        mapped = module._MappedSink(sink, lambda t: t.add_(1.0).div_(2.0).clamp_(0.0, 1.0))
        self.assertEqual(mapped.shape, sink.shape)
        mapped[:, :, 0:2].copy_(torch.full((1, 3, 2, 2, 2), -1.0))
        mapped[:, :, 2:4].copy_(torch.full((1, 3, 2, 2, 2), 1.0))
        mapped.finish()
        self.assertEqual(len(collected), 4)
        self.assertAlmostEqual(float(collected[0].min()), 0.0)
        self.assertAlmostEqual(float(collected[-1].max()), 1.0)

    def test_a_mapping_that_leaves_the_unit_range_is_refused(self):
        import torch
        module = owned()
        sink = module.FrameSink((1, 3, 2, 2, 2), lambda f: None, lambda: None)
        mapped = module._MappedSink(sink, lambda t: (t + 1) / 2)
        with self.assertRaises(ValueError):
            mapped[:, :, 0:2].copy_(torch.full((1, 3, 2, 2, 2), 2.0))


@unittest.skipUnless(HAS_CORE, 'optional torch/Core absent')
class ValidateWanTests(unittest.TestCase):
    """The stock contract gate: the real Core class, the pinned loop source and the rejections."""

    def wan_vae(self, torch):
        if str(CORE) not in sys.path:
            sys.path.insert(0, str(CORE))
        import comfy.options
        comfy.options.enable_args_parsing()
        previous = sys.argv
        try:
            sys.argv = ['test', '--cpu']
            from comfy.ldm.wan.vae import WanVAE
        finally:
            sys.argv = previous
        model = WanVAE.__new__(WanVAE)
        torch.nn.Module.__init__(model)
        return WanVAE, types.SimpleNamespace(
            first_stage_model=model, latent_channels=16,
            process_output=lambda t: (t + 1) / 2,
            vae_output_dtype=lambda: torch.float32)

    def test_validate_admits_the_stock_contract_and_verifies_the_pin(self):
        module = owned()
        import torch
        WanVAE, vae = self.wan_vae(torch)
        # Passing proves the pinned source digest matches the owned Core exactly.
        self.assertEqual(module.validate_wan(vae, torch.zeros(1, 16, 5, 4, 4)), (1, 3, 17, 32, 32))
        # The stock frame-count law: one leading pixel frame, then four per latent frame.
        for latents in (1, 2, 3, 4, 17):
            self.assertEqual(module.validate_wan(vae, torch.zeros(1, 16, latents, 4, 4))[2], latents * 4 - 3)

    def test_validate_refuses_everything_but_the_stock_row(self):
        module = owned()
        import torch
        WanVAE, vae = self.wan_vae(torch)
        video = torch.zeros(1, 16, 3, 4, 4)
        for bad in (torch.zeros(2, 16, 3, 4, 4), torch.zeros(1, 48, 3, 4, 4),
                    torch.zeros(1, 16, 3, 4), torch.zeros(1, 16, 0, 4, 4),
                    torch.zeros(1, 16, 3, 4, 4, dtype=torch.int64), 'not a latent'):
            with self.assertRaises(ValueError):
                module.validate_wan(vae, bad)
        wrong = types.SimpleNamespace(first_stage_model=object(), latent_channels=16,
                                      process_output=lambda t: t, vae_output_dtype=lambda: torch.float32)
        with self.assertRaises(ValueError):
            module.validate_wan(wrong, video)
        patched = types.SimpleNamespace(first_stage_model=vae.first_stage_model, latent_channels=16,
                                        process_output=lambda t: t, vae_output_dtype=lambda: torch.float32)
        patched.first_stage_model.decode = lambda *args, **kwargs: None
        with self.assertRaises(ValueError):
            module.validate_wan(patched, video)
        nonfinite = types.SimpleNamespace(first_stage_model=vae.first_stage_model, latent_channels=16,
                                          process_output=lambda t: torch.full_like(t, float('nan')),
                                          vae_output_dtype=lambda: torch.float32)
        with self.assertRaises(ValueError):
            module.validate_wan(nonfinite, video)
        wrong_dtype = types.SimpleNamespace(first_stage_model=vae.first_stage_model, latent_channels=16,
                                            process_output=lambda t: t, vae_output_dtype=lambda: torch.float16)
        with self.assertRaises(ValueError):
            module.validate_wan(wrong_dtype, video)


class NodeTests(unittest.TestCase):
    """The node's public shape: the video-only schema, the lazy gate and the registry."""

    def test_schema_and_lazy_gate(self):
        from unittest.mock import patch
        module = owned()
        self.assertTrue(hasattr(module, 'DEAS_WanStreamVideoSave'), 'node missing')
        house = types.SimpleNamespace(DaSiWa_EnhancedVideoCombine=types.SimpleNamespace(INPUT_TYPES=lambda: {
            'required': {'images': ('IMAGE',), 'frame_rate': ('FLOAT', {'default': 24}),
                         'pingpong': ('BOOLEAN',), 'pass_frames': ('BOOLEAN',)},
            'optional': {'audio': ('AUDIO',), 'seed': ('INT',)}, 'hidden': {'prompt': 'PROMPT'}}))
        with patch.object(module, '_pack', return_value=house):
            schema = module.DEAS_WanStreamVideoSave.INPUT_TYPES()
        self.assertEqual(set(schema['required']), {'samples', 'vae', 'frame_rate'})
        self.assertEqual(schema['required']['samples'], ('LATENT', {'lazy': True}))
        self.assertNotIn('audio', schema['optional'])
        # Wan rows are video-only: no audio slot, and no baseline product in stream scope.
        self.assertNotIn('audio_vae', schema['required'])
        self.assertNotIn('baseline', schema['optional'])
        node = module.DEAS_WanStreamVideoSave()
        self.assertEqual(node.check_lazy_status(samples=None), ['samples'])
        self.assertEqual(node.check_lazy_status(samples={}), [])

    def test_registry_names_all_three_families(self):
        module = owned()
        self.assertEqual(module.NODE_CLASS_MAPPINGS.get('DEAS_WanStreamVideoSave').__name__, 'DEAS_WanStreamVideoSave')
        self.assertEqual(module.NODE_DISPLAY_NAME_MAPPINGS['DEAS_WanStreamVideoSave'], 'DEAS Wan Streaming Video Save')
        # The H3 and LTX nodes keep their own registrations untouched.
        self.assertIn('DEAS_H3StreamVideoSave', module.NODE_CLASS_MAPPINGS)
        self.assertIn('DEAS_LTXStreamVideoSave', module.NODE_CLASS_MAPPINGS)


if __name__ == '__main__':
    unittest.main()
