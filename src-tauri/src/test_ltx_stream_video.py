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
                for weights in conv.parameters():  # Core's layers skip their initialisation: the memory is arbitrary
                    torch.nn.init.normal_(weights, std=.1)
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


class Ltx25PlanTests(unittest.TestCase):
    def test_plans_cover_the_clip_fit_the_budget_and_never_grow_with_less_memory(self):
        module = owned()
        for frames, height, width in ((1, 14, 24), (13, 22, 40), (46, 34, 60)):
            previous = None
            for cells in (10 ** 9, 20000, 9000, 4000, 3000):
                length, context, rows, columns = module.ltx25_plan(frames, height, width, cells)
                self.assertTrue(1 <= length <= module.LTX25_WINDOW and context in module.LTX25_TIME_CONTEXT)
                spans = module.split_range(height, rows)
                self.assertEqual((spans[0][0], spans[-1][1]), (0, height))
                self.assertTrue(all(a[1] == b[0] for a, b in zip(spans, spans[1:])))
                margin = 2 * module.LTX25_SPACE_CONTEXT
                edge = lambda size, count: size if count == 1 else min(size, -(-size // count) + margin)
                size = min(frames, length + 2 * context) * edge(height, rows) * edge(width, columns)
                if previous is not None and previous <= cells:
                    self.assertLessEqual(size, max(cells, previous))
                previous = size
        self.assertEqual(module.ltx25_plan(8, 22, 40, 10 ** 9)[2:], (1, 1))
        # Nothing fits: the smallest piece, so that the decode is at least tried.
        self.assertEqual(module.ltx25_plan(46, 34, 60, 1)[:2], (1, min(module.LTX25_TIME_CONTEXT)))


@unittest.skipUnless(HAS_CORE, 'optional torch/Core absent')
class Ltx25DecodeTests(unittest.TestCase):
    """The stock decoder class with small random weights: which pieces are decoded and put where."""

    def vae(self, free, needed=10 ** 6):
        torch = core_classes()[0]
        from comfy.ldm.lightricks.vae import na_diffusion_decoder as core
        torch.manual_seed(3)
        model = core.CausalDiffusionVAE.__new__(core.CausalDiffusionVAE)
        torch.nn.Module.__init__(model)
        model.decoder = core.NADiffusionDecoder(
            in_channels=8, head_dim=16, stage_channels=(32, 16, 16, 16, 16), stage_depths=(1, 1, 1, 1, 1),
            stage_kernels=((3, 3, 3), (3, 3, 3), (3, 3, 3), (3, 3, 3), (3, 3, 3)),
            upsamples=(((1, 2, 2), 2), ((2, 1, 1), 1), ((2, 2, 2), 1), ((2, 2, 2), 1)), stage5_kernel=(3, 3, 3), t_emb_dim=16)
        for value in model.decoder.parameters():
            torch.nn.init.normal_(value, std=.05)
        model.per_channel_statistics = types.SimpleNamespace(un_normalize=lambda x: x)
        return torch, types.SimpleNamespace(
            first_stage_model=model, latent_channels=8, device=torch.device('cpu'), vae_dtype=torch.float32,
            process_output=lambda t: t.add_(1.).div_(2.).clamp_(0., 1.), throw_exception_if_invalid=lambda: None,
            prepare_decode=lambda shape: 1, memory_used_decode=lambda shape, dtype: needed,
            patcher=types.SimpleNamespace(get_free_memory=lambda device: free))

    def stream(self, module, torch, vae, latent, notes=None):
        frames = []
        sink = module.FrameSink(module.ltx25_shape(vae, latent), lambda frame: frames.append(frame.clone()), lambda: None)
        module.decode_ltx25_stream(vae, latent, module._MappedSink(sink, vae.process_output), lambda: None,
                                   log=(notes if notes is not None else []).append)
        sink.finish()
        return torch.stack(frames)

    def test_a_clip_that_fits_is_exactly_the_stock_decode(self):
        module = owned()
        torch, vae = self.vae(free=10 ** 9)
        latent = torch.randn(1, 8, 4, 6, 9)
        with torch.inference_mode():
            stock = vae.process_output(vae.first_stage_model.decode(latent))[0].permute(1, 2, 3, 0)
        self.assertEqual(module.ltx25_shape(vae, latent), (1, 3, 25, 192, 288))
        self.assertTrue(torch.equal(self.stream(module, torch, vae, latent), stock))

    def test_pieces_reproduce_the_decode_of_the_whole_clip(self):
        from unittest.mock import patch
        module = owned()
        torch, vae = self.vae(free=1)
        latent = torch.randn(1, 8, 9, 12, 13)
        with torch.inference_mode():
            whole = vae.process_output(module.decode_ltx25_piece(vae.first_stage_model, latent, (0, 9), (0, 12), (0, 13)))[0].permute(1, 2, 3, 0)
        for plan in ((3, 6, 1, 1), (4, 6, 2, 1), (2, 6, 2, 3)):
            with self.subTest(plan=plan), patch.object(module, 'ltx25_plan', return_value=plan):
                got = self.stream(module, torch, vae, latent)
            self.assertEqual(got.shape, whole.shape)
            self.assertLess((got - whole).abs().max().item(), 2e-3)

    def test_running_out_of_vram_goes_on_with_smaller_pieces_where_it_stopped(self):
        from unittest.mock import patch
        module = owned()
        torch, vae = self.vae(free=1)
        import comfy.model_management as mm
        latent, notes, calls = torch.randn(1, 8, 9, 12, 13), [], []
        real = module.ltx25_window
        def window(model, latent, start, end, context, rows, columns, interrupt):
            calls.append((start, end, rows, columns))
            if start == 3 and rows == 1:
                raise mm.OOM_EXCEPTION('CUDA')
            return real(model, latent, start, end, context, rows, columns, interrupt)
        with patch.object(module, 'ltx25_window', side_effect=window), \
                patch.object(module, 'ltx25_plan', side_effect=[(3, 6, 1, 1), (4, 6, 2, 1)]):
            self.assertEqual(self.stream(module, torch, vae, latent, notes).shape[0], 65)
        self.assertEqual(calls, [(0, 3, 1, 1), (3, 6, 1, 1), (3, 7, 2, 1), (7, 9, 2, 1)])
        self.assertIn('VRAM ran out', notes[1])
        with patch.object(module, 'ltx25_window', side_effect=mm.OOM_EXCEPTION('CUDA')), \
                patch.object(module, 'ltx25_plan', return_value=(1, 4, 3, 3)), \
                self.assertRaisesRegex(RuntimeError, 'Not enough VRAM to decode this LTX 2.5 clip'):
            self.stream(module, torch, vae, latent)

    def test_a_changed_core_decoder_falls_back_to_the_stock_decode(self):
        from unittest.mock import patch
        module = owned()
        torch, vae = self.vae(free=1)
        import comfy.model_management as mm
        self.assertTrue(module.ltx25_windowed(vae.first_stage_model), 'the installed Core matches the pin')
        latent, notes = torch.randn(1, 8, 2, 4, 4), []
        stock = torch.rand(1, 9, 128, 128, 3)
        vae.decode = lambda samples: stock
        with patch.object(module, '_LTX25_PIN', 'other'), \
                patch.object(vae.first_stage_model, 'decode', side_effect=mm.OOM_EXCEPTION('CUDA')):
            got = self.stream(module, torch, vae, latent, notes)
        self.assertLess((got - stock[0]).abs().max().item(), 1e-6)
        self.assertIn('changed the LTX 2.5 decoder', notes[0])
        with self.assertRaisesRegex(ValueError, 'its own video VAE'):
            module.ltx25_shape(types.SimpleNamespace(first_stage_model=object()), latent)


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
        self.assertTrue(issubclass(module.NODE_CLASS_MAPPINGS['DEAS_LTX25StreamVideoSave'], module.DEAS_LTXStreamVideoSave))
        self.assertIn('DEAS_LTX25StreamVideoSave', module.NODE_DISPLAY_NAME_MAPPINGS)
        # The H3 node keeps its own registrations untouched.
        self.assertEqual(module.NODE_CLASS_MAPPINGS.get('DEAS_H3StreamVideoSave').__name__, 'DEAS_H3StreamVideoSave')


class SourceFrameTests(unittest.TestCase):
    """Which source frame each output frame shows: motion keeps its speed at any source rate."""

    def test_the_nearest_source_frame_in_time(self):
        pick = owned().source_frame_indices
        self.assertEqual(pick(121, 24, 24, 121), list(range(121)))
        # NTSC against 24 fps: every frame once, not a doubled first one.
        self.assertEqual(pick(200, 24000 / 1001, 24, 121), list(range(121)))
        self.assertEqual(pick(300, 60, 24, 5), [0, 3, 5, 8, 10])
        thirty = pick(300, 30, 24, 121)
        self.assertEqual(thirty[-1], 150)  # five seconds in, not four
        self.assertEqual(len(set(thirty)), 121)
        self.assertEqual(pick(50, 12, 24, 7), [0, 1, 1, 2, 2, 3, 3])

    def test_a_short_clip_ends_with_its_last_frame(self):
        pick = owned().source_frame_indices
        self.assertEqual(len(pick(60, 30, 24, 121)), 48)
        self.assertEqual(pick(60, 30, 24, 121)[-1], 59)
        for bad in ((0, 24, 24, 9), (10, 0, 24, 9)):
            with self.assertRaises(ValueError):
                pick(*bad)

    @unittest.skipUnless(HAS_TORCH, 'optional torch absent')
    def test_the_node_reads_the_window_only_and_names_a_silent_clip(self):
        import torch
        module, asked = owned(), []
        def video(sound):
            audio = {'waveform': torch.ones(1, 2, 48000 * 3), 'sample_rate': 48000} if sound else None
            parts = types.SimpleNamespace(images=torch.arange(90.).reshape(90, 1, 1, 1), audio=audio, frame_rate=30)
            clip = types.SimpleNamespace(get_frame_rate=lambda: 30, get_components=lambda: parts)
            clip.as_trimmed = lambda start, seconds, strict_duration: (asked.append((start, seconds)), clip)[1]
            return clip
        images, audio = module.DEAS_LTXSourceVideo().load(video(True), 24., 49, True)
        self.assertEqual(asked[0][0], 0)
        self.assertAlmostEqual(asked[0][1], 49 / 24 + 2 / 30)
        self.assertEqual((images.shape[0], float(images[48, 0, 0, 0])), (49, 60.))
        self.assertEqual(audio['waveform'].shape[-1], 98000)
        self.assertIsNone(module.DEAS_LTXSourceVideo().load(video(False), 24., 49)[1])
        with self.assertRaisesRegex(ValueError, 'no sound'):
            module.DEAS_LTXSourceVideo().load(video(False), 24., 49, True)


@unittest.skipUnless(HAS_CORE, 'optional torch/Core absent')
class SourceSoundTests(unittest.TestCase):
    """Keep the source sound, with the real Core nodes the graph uses."""

    def test_the_file_carries_the_clips_own_track_then_the_generated_one(self):
        torch = core_classes()[0]
        keep = owned().keep_source_sound
        generated = {'waveform': torch.full((1, 2, 48000), .25), 'sample_rate': 48000}
        mono = {'waveform': torch.full((1, 1, 24000), .5), 'sample_rate': 48000}
        out = keep(mono, generated)
        self.assertEqual((tuple(out['waveform'].shape), out['sample_rate']), ((1, 2, 48000), 48000))
        self.assertTrue(torch.all(out['waveform'][..., :23520] == .5))
        self.assertTrue(torch.all(out['waveform'][..., 24000:] == .25))
        longer = {'waveform': torch.full((1, 2, 90000), .5), 'sample_rate': 48000}
        self.assertTrue(torch.all(keep(longer, generated)['waveform'] == .5))
        self.assertEqual(keep(longer, generated)['waveform'].shape[-1], 48000)
        slow = {'waveform': torch.full((1, 2, 44100), .5), 'sample_rate': 44100}
        self.assertEqual(keep(slow, generated)['waveform'].shape[-1], 48000)
        surround = {'waveform': torch.full((1, 6, 48000), .5), 'sample_rate': 48000}
        self.assertEqual(tuple(keep(surround, generated)['waveform'].shape), (1, 2, 48000))
        with self.assertRaisesRegex(ValueError, 'no sound'):
            keep(None, generated)

    def test_the_streamed_saver_keeps_it_too(self):
        from unittest.mock import patch
        torch = core_classes()[0]
        from comfy.nested_tensor import NestedTensor
        module = owned()
        house = types.SimpleNamespace(_audio_file=lambda value: (value, None))
        audio_vae = types.SimpleNamespace(decode=lambda latent: torch.zeros(1, 480, 2),
                                          first_stage_model=types.SimpleNamespace(output_sample_rate=48000))
        joint = NestedTensor((torch.zeros(1, 128, 2, 4, 4), torch.zeros(1, 8, 5, 16)))
        own = {'waveform': torch.ones(1, 2, 480), 'sample_rate': 48000}
        with patch.object(module, '_pack', return_value=house), patch.object(module, 'validate_ltx', return_value=(1, 3, 9, 32, 32)), \
                patch.object(module, 'publish', side_effect=lambda decode, shape, audio, *a, **k: audio):
            saved = module.DEAS_LTXStreamVideoSave().combine(
                {'samples': joint}, None, audio_vae, 24, 'Auto', 'Auto', '8-bit', 20, True, 'x', True, source_audio=own)
        self.assertTrue(torch.all(saved['waveform'] == 1))

    def test_core_fits_the_frozen_sound_to_the_window_and_leaves_the_rest_open(self):
        torch = core_classes()[0]
        import comfy.utils
        from comfy_extras.nodes_lt import LTXVConcatAVLatent, LTXVSeparateAVLatent
        from comfy_extras.nodes_mask import SolidMask
        mask = SolidMask.execute(0., 16, 16).result[0]
        empty = LTXVConcatAVLatent.execute({'samples': torch.zeros(1, 128, 4, 4, 4)}, {'samples': torch.zeros(1, 8, 26, 16)}).result[0]
        for length in (13, 26, 40):
            # The shape Core's SetLatentNoiseMask stores.
            sound = {'samples': torch.ones(1, 8, length, 16), 'noise_mask': mask.reshape((-1, 1, 16, 16))}
            joint = LTXVConcatAVLatent.execute(empty, sound).result[0]
            _, audio = LTXVSeparateAVLatent.execute(joint).result
            kept = min(length, 26)
            self.assertEqual(tuple(audio['samples'].shape), (1, 8, 26, 16))
            frozen = comfy.utils.reshape_mask(audio['noise_mask'], audio['samples'].shape)
            self.assertTrue(torch.all(audio['samples'][:, :, :kept] == 1) and torch.all(frozen[:, :, :kept] == 0))
            self.assertTrue(torch.all(frozen[:, :, kept:] == 1))


RELAY = CORE / 'custom_nodes/ComfyUI-DaSiWa-Nodes/nodes/ltx_director/prompt_relay.py'


@unittest.skipUnless(HAS_TORCH and RELAY.exists(), 'optional torch/node pack absent')
class RelayWindowTests(unittest.TestCase):
    """The node pack's own relay mask, in passes at two canvases, with and without guide frames."""

    FRAMES, KEYS = 19, 64

    def relay(self):
        import torch
        spec = importlib.util.spec_from_file_location('prompt_relay', RELAY)
        pack = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(pack)
        segments = pack.build_segments([(4, 10), (10, 20)], [9, 10])
        # Tokens per frame of the first pass (2x3); the second pass has four times as many.
        return torch, pack.create_mask_fn(segments, 6, self.FRAMES)

    def boundary(self, mask, tokens):
        """The first window frame in which the second segment costs less than the first."""
        rows = [mask[n * tokens] for n in range(self.FRAMES)]
        return next(n for n, row in enumerate(rows) if row[10] > row[4])

    def align(self, torch, inner, height, width):
        class Model:
            def __init__(self, options): self.model_options = options
            def clone(self): return Model({'transformer_options': dict(self.model_options.get('transformer_options', {}))})
        source = Model({'transformer_options': {'promptrelay_mask_fn': inner}})
        latent = {'samples': torch.zeros(1, 128, self.FRAMES, height, width)}
        patched, = owned().DEAS_LTXRelayWindow().align(source, latent)
        self.assertIs(source.model_options['transformer_options']['promptrelay_mask_fn'], inner)
        return patched.model_options['transformer_options']['promptrelay_mask_fn']

    def test_segments_change_at_the_same_frame_in_every_pass_with_guides(self):
        torch, inner = self.relay()
        options = {'promptrelay_attn_type': 'attn2'}
        for height, width in ((2, 3), (4, 6)):
            tokens = height * width
            plain = inner(self.FRAMES * tokens, self.KEYS, torch.float32, 'cpu', options)
            want = self.boundary(plain, tokens)
            self.assertEqual(want, 9)
            aligned = self.align(torch, inner, height, width)
            self.assertTrue(torch.equal(aligned(self.FRAMES * tokens, self.KEYS, torch.float32, 'cpu', options), plain))
            for guides in (1, 4, self.FRAMES):  # a keyframe, a pinned 25-frame tail, a whole source clip
                queries = (self.FRAMES + guides) * tokens
                mask = aligned(queries, self.KEYS, torch.float32, 'cpu', options)
                self.assertEqual(tuple(mask.shape), (queries, self.KEYS))
                self.assertTrue(torch.equal(mask[:self.FRAMES * tokens], plain))
                self.assertTrue(torch.all(mask[self.FRAMES * tokens:] == 0))
            # What it repairs: a source clip as guide doubles the tokens and halves the relay's clock.
            late = inner(2 * self.FRAMES * tokens, self.KEYS, torch.float32, 'cpu', options)
            self.assertGreater(self.boundary(late, tokens), 15)

    def test_sound_and_models_without_a_relay_pass_through(self):
        torch, inner = self.relay()
        aligned = self.align(torch, inner, 2, 3)
        options = {'promptrelay_attn_type': 'audio_attn2'}
        self.assertTrue(torch.equal(aligned(200, self.KEYS, torch.float32, 'cpu', options),
                                    inner(200, self.KEYS, torch.float32, 'cpu', options)))
        self.assertIsNone(aligned(300, self.KEYS, torch.float32, 'cpu',
                                  {'promptrelay_attn_type': 'attn2', 'cond_or_uncond': [1]}))
        bare = types.SimpleNamespace(model_options={})
        self.assertIs(owned().DEAS_LTXRelayWindow().align(bare, {'samples': torch.zeros(1, 128, 2, 2, 2)})[0], bare)


if __name__ == '__main__':
    unittest.main()
