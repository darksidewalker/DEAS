"""CPU-only contract tests for the LTX streaming export; no learned decoder or GPU inference is exercised."""
import importlib.util
import os
from pathlib import Path
import sys
import types
import unittest

HERE = Path(__file__).parent
CORE = Path(os.path.expanduser(os.environ.get('DEAS_TEST_COMFY_ROOT', '~/dev/deas-environment/ComfyUI')))
LTX_VAE_SOURCE = CORE / 'comfy/ldm/lightricks/vae/causal_video_autoencoder.py'


def owned():
    spec = importlib.util.spec_from_file_location('h3_stream_video', HERE / 'h3_stream_video.py')
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


HAS_TORCH = importlib.util.find_spec('torch') is not None
HAS_CORE = HAS_TORCH and LTX_VAE_SOURCE.exists()


def core_classes():
    """The stock LTXV classes from the owned Core, constructed without weights."""
    import torch
    if str(CORE) not in sys.path:
        sys.path.insert(0, str(CORE))
    import comfy.options
    comfy.options.enable_args_parsing()
    previous = sys.argv
    try:
        sys.argv = ['test', '--cpu']
        from comfy.ldm.lightricks.vae.causal_conv3d import CausalConv3d
        from comfy.ldm.lightricks.vae.causal_video_autoencoder import Decoder, VideoVAE
    finally:
        sys.argv = previous
    return torch, CausalConv3d, Decoder, VideoVAE


def tiny_vae(torch, CausalConv3d, Decoder, VideoVAE, mapping=None):
    model = VideoVAE.__new__(VideoVAE)
    torch.nn.Module.__init__(model)
    decoder = Decoder.__new__(Decoder)
    torch.nn.Module.__init__(decoder)
    decoder.conv_in = CausalConv3d(3, 3, kernel_size=3)
    decoder.conv_out = CausalConv3d(3, 3, kernel_size=3)
    decoder._output_scale = (3, (8, 8, 8), 7)
    model.decoder = decoder
    return types.SimpleNamespace(
        first_stage_model=model, latent_channels=128,
        process_output=mapping if mapping is not None else (lambda t: (t + 1) / 2),
        vae_output_dtype=lambda: torch.float32)


@unittest.skipUnless(HAS_TORCH, 'optional torch absent')
class MappedSinkTests(unittest.TestCase):
    """The LTX output mapping rides the sink protocol: the stock [-1,1] -> [0,1] law, per write."""

    def test_mapped_sink_applies_the_output_mapping_per_write(self):
        import torch
        module = owned()
        frames = 5
        mapping = lambda t: t.add_(1.0).div_(2.0).clamp_(0.0, 1.0)
        collected = []
        sink = module.FrameSink((1, 3, frames, 4, 4), lambda f: collected.append(f.clone()), lambda: None)
        mapped = module._MappedSink(sink, mapping)
        raw = torch.full((1, 3, 2, 4, 4), -1.0)
        raw[0, :, 1] = 1.0
        mapped[:, :, 0:2].copy_(raw)
        mapped[:, :, 2:5].copy_(torch.full((1, 3, 3, 4, 4), 1.0))
        mapped.finish()
        self.assertEqual(len(collected), frames)
        self.assertEqual(sink.position, frames)
        # -1 maps to 0 and 1 stays 1; every consumed frame sits in [0,1] (the sink's own law).
        first, last = collected[0], collected[-1]
        self.assertAlmostEqual(float(first.min()), 0.0)
        self.assertAlmostEqual(float(last.max()), 1.0)
        self.assertTrue(all(0.0 <= float(f.min()) and float(f.max()) <= 1.0 for f in collected))

    def test_mapped_sink_accepts_bf16_decode_chunks(self):
        # The VAE decodes in vae_dtype (bf16 on GPU); stock order casts to
        # vae_output_dtype() (float32) before process_output. The mapped sink
        # must do the same, or every first chunk dies on the float32 law.
        import torch
        module = owned()
        collected = []
        sink = module.FrameSink((1, 3, 2, 4, 4), lambda f: collected.append(f.clone()), lambda: None)
        mapped = module._MappedSink(sink, lambda t: t.add_(1.0).div_(2.0).clamp_(0.0, 1.0))
        mapped[:, :, 0:2].copy_(torch.full((1, 3, 2, 4, 4), -1.0, dtype=torch.bfloat16))
        mapped.finish()
        self.assertEqual(len(collected), 2)
        self.assertEqual(collected[0].dtype, torch.float32)
        self.assertAlmostEqual(float(collected[0].min()), 0.0)

    def test_mapped_sink_rejects_a_mapping_that_leaves_the_unit_range(self):
        import torch
        module = owned()
        collected = []
        sink = module.FrameSink((1, 3, 2, 4, 4), lambda f: collected.append(f.clone()), lambda: None)
        mapped = module._MappedSink(sink, lambda t: (t + 1) / 2)
        with self.assertRaises(ValueError):
            mapped[:, :, 0:2].copy_(torch.full((1, 3, 2, 4, 4), 2.0))

    def test_mapped_sink_delegates_the_whole_remainder_and_finish(self):
        import torch
        module = owned()
        collected = []
        sink = module.FrameSink((1, 3, 3, 2, 2), lambda f: collected.append(f.clone()), lambda: None)
        mapped = module._MappedSink(sink, lambda t: t / 2)
        mapped.copy_(torch.full((1, 3, 3, 2, 2), 0.8))
        self.assertEqual(len(collected), 3)
        # The whole-remainder write rides the mapping too: 0.8 -> 0.4.
        self.assertTrue(all(abs(float(f.min()) - 0.4) < 1e-6 for f in collected))
        self.assertIs(mapped.finish(), None)


@unittest.skipUnless(HAS_CORE, 'optional torch/Core absent')
class TemporalCarryTests(unittest.TestCase):
    """The temporal heart: the causal conv's carried cache makes consecutive windows equal the
    full-timeline decode, and the decoder's shape law fixes the frame count the sink must see."""

    def test_windowed_conv_carry_equals_the_full_timeline(self):
        torch, CausalConv3d, _, _ = core_classes()
        total, height = 13, 2
        x = torch.arange(3 * total * height * height, dtype=torch.float32).reshape(1, 3, total, height, height)
        for windows in ([total], [1, total - 1], [3, 5, total - 8], [2, 2, 2, 2, 2, 3], [total // 2, total - total // 2]):
            with self.subTest(windows=windows):
                conv = CausalConv3d(3, 3, kernel_size=3)
                conv.temporal_cache_state = {}
                full = conv(x, causal=True)
                self.assertEqual(full.shape[2], total)
                conv.temporal_cache_state = {}
                pieces, start = [], 0
                for size in windows:
                    pieces.append(conv(x[:, :, start:start + size], causal=True))
                    start += size
                self.assertEqual(start, total)
                self.assertTrue(torch.equal(full, torch.cat(pieces, dim=2)))

    def test_decode_output_shape_is_the_latent_law_the_sink_sees(self):
        torch, _, Decoder, _ = core_classes()
        decoder = Decoder.__new__(Decoder)
        torch.nn.Module.__init__(decoder)
        decoder._output_scale = (3, (8, 8, 8), 7)
        # LTXV: T_out = T*8 - 7 (one leading pixel frame per latent frame), 8x spatial.
        self.assertEqual(tuple(decoder.decode_output_shape((1, 128, 1, 4, 4))), (1, 3, 1, 32, 32))
        self.assertEqual(tuple(decoder.decode_output_shape((1, 128, 3, 4, 4))), (1, 3, 17, 32, 32))


@unittest.skipUnless(HAS_TORCH, 'optional torch absent')
class ChunkedSinkTests(unittest.TestCase):
    """The DEAS side of the window law: the decoder's chunked finalized writes (the run_up
    pattern) reach the sink in exact frame order, count and bookkeeping, equal to one tensor."""

    def test_chunked_writes_equal_the_tensor_destination(self):
        import torch
        module = owned()
        for frames, chunks in [(1, None), (8, None), (9, [4, 5]), (16, [1] * 16), (7, [3, 1, 3])]:
            with self.subTest(frames=frames, chunks=chunks):
                def decode(output_buffer):
                    out = torch.empty((1, 3, frames, 4, 4))
                    for i in range(frames):
                        out[0, :, i] = torch.full((3, 4, 4), (i % 7) / 6.)
                    offset = 0
                    for size in chunks or [frames]:
                        output_buffer[:, :, offset:offset + size].copy_(out[:, :, offset:offset + size])
                        offset += size
                    return output_buffer
                expected = torch.empty((1, 3, frames, 4, 4))
                decode(expected)
                collected = []
                sink = module.FrameSink((1, 3, frames, 4, 4), lambda f: collected.append(f.clone()), lambda: None)
                self.assertIs(decode(sink), sink)
                sink.finish()
                actual = torch.stack(collected).permute(3, 0, 1, 2).unsqueeze(0)
                self.assertTrue(torch.equal(expected, actual))
                self.assertEqual(sink.outstanding, 0)
                self.assertEqual(sink.peak_outstanding, 1)

    def test_a_short_write_is_refused_and_names_the_count(self):
        import torch
        module = owned()
        sink = module.FrameSink((1, 3, 4, 2, 2), lambda f: None, lambda: None)
        sink[:, :, 0:2].copy_(torch.zeros((1, 3, 2, 2, 2)))
        with self.assertRaises(ValueError):
            sink.finish()


@unittest.skipUnless(HAS_CORE, 'optional torch/Core absent')
class ValidateLtxTests(unittest.TestCase):
    """The stock contract gate: real Core classes, the pinned write path and the rejections."""

    def test_validate_admits_the_stock_contract_and_verifies_the_pin(self):
        module = owned()
        torch, CausalConv3d, Decoder, VideoVAE = core_classes()
        vae = tiny_vae(torch, CausalConv3d, Decoder, VideoVAE)
        video = torch.zeros(1, 128, 3, 4, 4)
        # Passing this proves the pinned source digest matches the owned Core exactly.
        self.assertEqual(module.validate_ltx(vae, video), (1, 3, 17, 32, 32))

    def test_validate_refuses_everything_but_the_stock_row(self):
        module = owned()
        torch, CausalConv3d, Decoder, VideoVAE = core_classes()
        vae = tiny_vae(torch, CausalConv3d, Decoder, VideoVAE)
        video = torch.zeros(1, 128, 3, 4, 4)
        for bad in (torch.zeros(2, 128, 3, 4, 4), torch.zeros(1, 64, 3, 4, 4),
                    torch.zeros(1, 128, 3, 4), torch.zeros(1, 128, 0, 4, 4),
                    torch.zeros(1, 128, 3, 4, 4, dtype=torch.int64), 'not a latent'):
            with self.assertRaises(ValueError):
                module.validate_ltx(vae, bad)
        wrong = tiny_vae(torch, CausalConv3d, Decoder, VideoVAE)
        wrong.first_stage_model = object()
        with self.assertRaises(ValueError):
            module.validate_ltx(wrong, video)
        patched = tiny_vae(torch, CausalConv3d, Decoder, VideoVAE)
        patched.first_stage_model.decode = lambda *args, **kwargs: None
        with self.assertRaises(ValueError):
            module.validate_ltx(patched, video)
        patched_decoder = tiny_vae(torch, CausalConv3d, Decoder, VideoVAE)
        patched_decoder.first_stage_model.decoder.run_up = lambda *args, **kwargs: None
        with self.assertRaises(ValueError):
            module.validate_ltx(patched_decoder, video)
        nonfinite = tiny_vae(torch, CausalConv3d, Decoder, VideoVAE, mapping=lambda t: torch.full_like(t, float('nan')))
        with self.assertRaises(ValueError):
            module.validate_ltx(nonfinite, video)
        wrong_dtype = tiny_vae(torch, CausalConv3d, Decoder, VideoVAE)
        wrong_dtype.vae_output_dtype = lambda: torch.float16
        with self.assertRaises(ValueError):
            module.validate_ltx(wrong_dtype, video)


class NodeTests(unittest.TestCase):
    """The node's public shape: the house schema, the lazy baseline gate and the registry."""

    def test_schema_and_lazy_gate(self):
        from unittest.mock import patch
        module = owned()
        self.assertTrue(hasattr(module, 'DEAS_LTXStreamVideoSave'), 'node missing')
        house = types.SimpleNamespace(DaSiWa_EnhancedVideoCombine=types.SimpleNamespace(INPUT_TYPES=lambda: {
            'required': {'images': ('IMAGE',), 'frame_rate': ('FLOAT', {'default': 24}),
                         'pingpong': ('BOOLEAN',), 'pass_frames': ('BOOLEAN',)},
            'optional': {'audio': ('AUDIO',), 'seed': ('INT',)}, 'hidden': {'prompt': 'PROMPT'}}))
        with patch.object(module, '_pack', return_value=house):
            schema = module.DEAS_LTXStreamVideoSave.INPUT_TYPES()
        self.assertEqual(set(schema['required']), {'samples', 'vae', 'audio_vae', 'frame_rate'})
        self.assertEqual(schema['required']['samples'], ('LATENT', {'lazy': True}))
        self.assertNotIn('audio', schema['optional'])
        self.assertEqual(schema['optional']['baseline'], ('STRING', {'default': '', 'forceInput': True}))
        node = module.DEAS_LTXStreamVideoSave()
        self.assertEqual(node.check_lazy_status(samples=None, baseline=None), ['baseline'])
        self.assertEqual(node.check_lazy_status(samples=None, baseline=''), ['samples'])
        self.assertEqual(node.check_lazy_status(samples={}, baseline=''), [])
        with self.assertRaises(ValueError):
            node.check_lazy_status(samples=None, baseline='/nonexistent/baseline.mp4')

    @unittest.skipUnless(HAS_CORE, 'optional torch/Core absent')
    def test_sound_reaches_the_file_and_a_latent_without_sound_is_refused(self):
        """GPU session 2026-12-23: a separated video latent saved a silent file, and the joint one died on the
        V3 NodeOutput wrapper of Core's audio decoder. The real Core node runs here, with a fake audio VAE."""
        from unittest.mock import patch
        torch = core_classes()[0]
        from comfy.nested_tensor import NestedTensor
        module, seen = owned(), {}
        house = types.SimpleNamespace(_audio_file=lambda value: (seen.setdefault('audio', value), None))
        audio_vae = types.SimpleNamespace(decode=lambda latent: torch.ones(1, 480, 2),
                                          first_stage_model=types.SimpleNamespace(output_sample_rate=48000))
        joint = NestedTensor((torch.zeros(1, 128, 2, 4, 4), torch.zeros(1, 8, 5, 16)))
        def save(samples):
            with patch.object(module, '_pack', return_value=house), patch.object(module, 'validate_ltx', return_value=(1, 3, 9, 32, 32)), \
                    patch.object(module, 'publish', side_effect=lambda decode, shape, audio, *a, **k: audio):
                return module.DEAS_LTXStreamVideoSave().combine(
                    {'samples': samples}, None, audio_vae, 24, 'Auto', 'Auto', '8-bit', 20, True, 'x', True)
        saved = save(joint)
        self.assertIs(saved, seen['audio'])
        self.assertEqual((tuple(saved['waveform'].shape), saved['sample_rate']), ((1, 2, 480), 48000))
        with self.assertRaisesRegex(ValueError, 'no sound'):
            save(torch.zeros(1, 128, 2, 4, 4))

    def test_registry_names_both_families(self):
        module = owned()
        self.assertEqual(module.NODE_CLASS_MAPPINGS.get('DEAS_LTXStreamVideoSave').__name__, 'DEAS_LTXStreamVideoSave')
        self.assertEqual(module.NODE_DISPLAY_NAME_MAPPINGS['DEAS_LTXStreamVideoSave'], 'DEAS LTX Streaming Video Save')
        # The H3 node keeps its own registrations untouched.
        self.assertEqual(module.NODE_CLASS_MAPPINGS.get('DEAS_H3StreamVideoSave').__name__, 'DEAS_H3StreamVideoSave')


if __name__ == '__main__':
    unittest.main()
