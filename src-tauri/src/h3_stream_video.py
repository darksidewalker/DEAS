"""DEAS-owned synchronous H3/LTX pixel decode/export; importable without Core or torch."""
import contextlib
import errno
import json
import math
import os
from pathlib import Path
import shutil
import sys
import tempfile
from fractions import Fraction


class CodecFailure(RuntimeError):
    """Only failures originating in codec operations may trigger a fresh decode."""


class ValidationFailure(ValueError):
    """A finished encode failed DEAS's own readback checks.

    Container tags are written and read back differently per codec/container combination, so
    this class of failure is retryable with the next candidate rather than fatal: a decode of
    hundreds of frames must never end with no product at all.
    """

    def __init__(self, message, *, diagnosis=None, stage=None):
        super().__init__(message)
        self.diagnosis = diagnosis if diagnosis is not None else {}
        self.stage = str(stage) if stage else None


def _codec(call, *args, configuration=False, **kwargs):
    import av
    try:
        return call(*args, **kwargs)
    except av.FFmpegError as error:
        resource_error = any(text in str(error).casefold() for text in
                             ('out of memory', 'cannot allocate memory', 'not enough memory',
                              'no space left', 'disk quota', 'input/output error'))
        if resource_error or abs(error.errno or 0) in {errno.ENOMEM, errno.ENOSPC, errno.EDQUOT, errno.EIO, errno.EINTR, errno.EACCES}:
            raise
        raise CodecFailure(str(error)) from error
    except ValueError as error:
        # PyAV rejects unsupported container/codec pairs before FFmpeg is called.
        if not configuration:
            raise
        raise CodecFailure(str(error)) from error


def available_memory():
    import psutil
    available = psutil.virtual_memory().available
    # Both the current cgroup and its parents can impose the effective limit.
    try:
        line = next(line for line in Path('/proc/self/cgroup').read_text().splitlines() if line.startswith('0::'))
        group = Path('/sys/fs/cgroup') / line.split('::', 1)[1].lstrip('/')
        while group.is_relative_to('/sys/fs/cgroup'):
            maximum = (group / 'memory.max').read_text().strip()
            if maximum != 'max':
                available = min(available, max(0, int(maximum) - int((group / 'memory.current').read_text())))
            if group == Path('/sys/fs/cgroup'):
                break
            group = group.parent
    except (OSError, StopIteration, ValueError):
        pass
    return int(available)


class AdmissionFailure(MemoryError):
    """This encoder does not fit in free RAM; a lighter candidate still may."""

    def __init__(self, message, needed=0):
        super().__init__(message)
        self.needed = needed


# Peak host bytes per output pixel of one encoder (frame conversion, lookahead, references), measured
# with this module's settings at 5120x2880 and 1920x1080 (docs/VERIFICATION.md) and rounded up; the
# constant covers its session. Unmeasured encoders keep the former 40 float RGB frames.
ENCODER_BYTES_PER_PIXEL = {'h264_nvenc': 130, 'hevc_nvenc': 130, 'av1_nvenc': 180, 'libx264': 230,
                           'libx265': 290, 'libvpx-vp9': 230, 'libsvtav1': 850}
ENCODER_BASE_BYTES = 512 * 1024 ** 2


def encoder_memory(encoder, pixels):
    per_pixel = ENCODER_BYTES_PER_PIXEL.get(encoder)
    return pixels * 3 * 4 * 40 if per_pixel is None else pixels * per_pixel + ENCODER_BASE_BYTES


def first_encoder_memory(house, codec, container, pixels):
    """RAM of the encoder publish() tries first; it re-checks every later candidate itself."""
    if house._animated_image_settings(container):
        return encoder_memory(None, pixels)
    available = house._available_encoders()
    for selected in (*house._codec_candidates(codec), 'H.264'):
        for encoder in house._ENCODER_NAMES[selected]:
            if encoder in available:
                return encoder_memory(encoder, pixels)
    return encoder_memory(None, pixels)


def _admit(shape, directory, audio, bit_depth, endpoints, encoder=None, working_memory=0):
    frame = shape[3] * shape[4] * 3
    audio_bytes = 0 if audio is None else audio[0].nbytes
    # Decoder activations are Core-owned; reserve frame conversion and codec queues here, plus
    # what the caller's own frame windows will hold (`working_memory`).
    memory = encoder_memory(encoder, shape[3] * shape[4]) + audio_bytes * 2 + endpoints * frame * 4 + working_memory
    available = available_memory()
    if memory > available - min(2 * 1024 ** 3, available // 4):
        raise AdmissionFailure(f'{encoder or "The encoder"} needs about {memory / 2**30:.1f} GiB free RAM at '
                               f'{shape[4]}x{shape[3]}; {available / 2**30:.1f} GiB is free', memory)
    required_disk = frame * shape[2] * (2 if bit_depth == 10 else 1) + audio_bytes * 2 + endpoints * frame * 4
    if required_disk > shutil.disk_usage(directory).free * .75:
        raise OSError(errno.ENOSPC, 'Insufficient free disk for private H3 export')


# Matroska-family containers silently drop metadata keys that are not ALL UPPERCASE: measured
# against the shipped ffmpeg (libavformat matroska muxer), writing 'prompt'/'workflow' into MKV
# or WebM yields no user tags at all, while 'PROMPT' and 'DEAS' survive at 260 KB. DEAS writes
# lowercase provenance keys, so an Auto-codec H3 export (AV1 -> Matroska) used to fail its own
# readback check after a full generation. Provenance therefore goes into one uppercase envelope
# tag for those containers; MP4 keeps the per-key tags that already work.
MATROSKA_FAMILY = ('MKV', 'WebM')
ENVELOPE_TAG = 'DEAS'


def _container_tags(container_name, metadata):
    """The tag dictionary this container can actually carry."""
    if not metadata:
        return None
    if container_name in MATROSKA_FAMILY:
        return {ENVELOPE_TAG: metadata}
    return metadata


def _validate_video(path, shape, count, rate, audio, audio_encoder, metadata, interrupt,
                    metadata_strict=True, container_name=None):
    """Verify the encoded file; returns metadata problems when metadata_strict is False."""
    problems = []
    import av
    with av.open(str(path)) as media:
        if len(media.streams.video) != 1:
            raise ValueError('Export must contain one video stream')
        stream = media.streams.video[0]
        if (stream.width, stream.height) != (shape[4], shape[3]):
            raise ValueError('Encoded video dimensions differ')
        seen = 0
        for frame in media.decode(video=0):
            interrupt()
            if frame.pts is None or abs(Fraction(frame.pts) * frame.time_base - Fraction(seen, 1) / rate) > max(Fraction(1, 1000), Fraction(1, 1) / rate / 100):
                raise ValueError('Encoded video timing differs')
            seen += 1
        if seen != count:
            raise ValueError('Encoded video frame count differs')
        tags = dict(media.metadata)
        for key, value in (_container_tags(container_name, metadata) or {}).items():
            name = str(key)
            written = json.dumps(value, separators=(",", ":"), ensure_ascii=False)
            read = next((v for k, v in tags.items() if k.casefold() == name.casefold()), None)
            problem = None
            if read is None:
                problem = (f"metadata key {name!r} is absent after readback ({len(written)} "
                           f"characters were written; the container reported "
                           f"{sorted(tags) or 'no user tags'})")
            else:
                try:
                    parsed = json.loads(read)
                except ValueError as error:
                    problem = (f"metadata key {name!r} read back as invalid JSON ({error}); read "
                               f"starts with {read[:60]!r}")
                else:
                    # ComfyUI prompt graphs carry `is_changed: [NaN]`, and NaN never equals
                    # itself, so object equality rejects provenance that came back byte for byte
                    # (measured 2026-11-19: all seven encoder candidates were rejected this way
                    # and only the last, lenient one published). Canonical re-serialization is
                    # the honest comparison: the bytes are what the container is expected to keep.
                    if read == written or json.dumps(parsed, separators=(",", ":"),
                                                     ensure_ascii=False) == written:
                        continue
                    offset = next((i for i, (a, b) in enumerate(zip(written, read)) if a != b),
                                  min(len(written), len(read)))
                    window = slice(max(0, offset - 24), offset + 24)
                    problem = (f"metadata key {name!r} differs after readback ({len(read)} "
                               f"characters read against {len(written)} written; first difference "
                               f"at character {offset}; wrote {written[window]!r}, read "
                               f"{read[window]!r})")
            if metadata_strict:
                raise ValidationFailure(f'Encoded {problem}',
                                        diagnosis={'key': name,
                                                   'container': container_name,
                                                   'written_characters': len(written),
                                                   'read_characters': None if read is None else len(read),
                                                   'container_tags': sorted(tags)},
                                        stage=path)
            problems.append(problem)
    if audio is not None and audio_encoder:
        with av.open(str(path)) as media:
            if len(media.streams.audio) != 1:
                raise ValueError('Encoded audio missing')
            stream = media.streams.audio[0]
            samples = 0
            start = previous_end = None
            for frame in media.decode(audio=0):
                interrupt()
                if frame.pts is None:
                    raise ValueError('Encoded audio has no timestamp')
                timestamp = frame.pts * frame.time_base
                if start is None:
                    start = timestamp
                if previous_end is not None and abs(timestamp - previous_end) > Fraction(1, 1000):
                    raise ValueError('Encoded audio timeline has a gap')
                previous_end = timestamp + Fraction(frame.samples, frame.sample_rate)
                samples += frame.samples
            wanted = round(Fraction(audio[0].shape[1] * stream.rate, audio[1]))
            padding = {'aac': 1024, 'libopus': 960, 'libmp3lame': 1152}.get(audio_encoder, 1)
            declared = None if stream.duration is None else stream.duration * stream.time_base * stream.rate
            if start is None or abs(start) > Fraction(1, 1000) or not wanted <= samples < wanted + padding:
                raise ValueError('Encoded audio sample coverage differs')
            if declared is not None and abs(declared - wanted) > 1:
                raise ValueError('Encoded audio presentation duration differs')
    return problems


def exact_size(text, width, height):
    """The saved size of a `width`x`height` picture for "1920x1080@1920x1088" (saved size @ rendered canvas).

    A stage that enlarged the canvas evenly enlarges the saved size with it; one with a size of its own
    (H3 Regenerate) keeps the largest cut of the same shape. Mirrored by `exact_size.rs` and `resolution.ts`.
    """
    saved, canvas = (tuple(int(n) for n in part.split("x")) for part in text.split("@"))
    if width * canvas[1] == height * canvas[0]:
        size = tuple(edge * width // canvas[0] for edge in saved)
    elif width * saved[1] <= height * saved[0]:
        size = (width, width * saved[1] // saved[0])
    else:
        size = (height * saved[0] // saved[1], height)
    return tuple(max(2, edge - edge % 2) for edge in size)


def exact_window(text, width, height):
    """(top, left, height, width) of the centred cut."""
    w, h = exact_size(text, width, height)
    if w > width or h > height:
        raise ValueError(f"Exact output size {w}x{h} is larger than the {width}x{height} picture")
    return (height - h) // 2, (width - w) // 2, h, w


class ExactSize:
    """Cuts finished pictures to the exact output size, directly in front of a saver. A view: no copy, no rescaling."""

    @classmethod
    def INPUT_TYPES(cls):
        return {"required": {"image": ("IMAGE",), "exact_size": ("STRING", {"default": ""})}}

    RETURN_TYPES = ("IMAGE",)
    FUNCTION = "cut"
    CATEGORY = "DEAS/internal"

    def cut(self, image, exact_size):
        top, left, height, width = exact_window(exact_size, image.shape[2], image.shape[1])
        return (image[:, top:top + height, left:left + width, :],)


class ExactSource:
    """Puts a picture of the exact size back into the middle of the canvas it is rendered on, so that the cut in
    front of the saver lies exactly on it. The added rim repeats the edge pixels; it never reaches the file."""

    @classmethod
    def INPUT_TYPES(cls):
        return {"required": {"image": ("IMAGE",), "exact_size": ("STRING", {"default": ""})}}

    RETURN_TYPES = ("IMAGE",)
    FUNCTION = "pad"
    CATEGORY = "DEAS/internal"

    def pad(self, image, exact_size):
        import torch

        saved, canvas = (tuple(int(n) for n in part.split("x")) for part in exact_size.split("@"))
        size = (image.shape[2], image.shape[1])
        if size == canvas:
            return (image,)
        if size != saved:
            raise ValueError(f"The picture is {size[0]}x{size[1]}, not {saved[0]}x{saved[1]} as the job says")
        top, left, height, width = exact_window(exact_size, *canvas)
        rim = (left, canvas[0] - width - left, top, canvas[1] - height - top)
        return (torch.nn.functional.pad(image.movedim(-1, 1), rim, mode="replicate").movedim(1, -1),)


def encode_stream(decode, shape, output_path, helper, *, container_name, encoder,
                  frame_rate, bit_depth, quality, audio=None, audio_encoder=None,
                  audio_bitrate='192k', metadata=None, interrupt=lambda: None,
                  crop_to_audio=False, save_first_frame=False, save_last_frame=False,
                  metadata_strict=True, on_warning=None, working_memory=0, window=None):
    """Decode anew for this attempt; publish only validated output, never overwrite.

    With metadata_strict False a metadata-tag round-trip problem is reported through
    on_warning and the file is still published; every other check stays fatal. Set
    DEAS_H3_KEEP_FAILED=1 to keep a rejected stage file next to the intended output for
    diagnosis (off by default: that file can be gigabytes).

    `window` (exact_window) is the part of every decoded frame that is written; None writes all of it.
    """
    import av
    import torch
    from PIL import Image
    target = Path(output_path)
    if target.exists():
        raise FileExistsError(target)
    shape = tuple(shape)
    FrameSink(shape, lambda frame: None, interrupt)
    top, left, height, width = window or (0, 0, shape[3], shape[4])
    written = (*shape[:3], height, width)
    rate = helper._rate(frame_rate)
    if rate <= 0 or bit_depth not in (8, 10):
        raise ValueError('Invalid video rate or bit depth')
    count = shape[2]
    if crop_to_audio and audio is not None:
        count = min(count, math.ceil(Fraction(audio[0].shape[1], audio[1]) * rate))
    if count <= 0:
        raise ValueError('Video has no frames')
    _admit(shape, target.parent, audio, bit_depth, int(save_first_frame) + int(save_last_frame),
           encoder, working_memory)
    published = []
    interrupt()
    with tempfile.TemporaryDirectory(prefix='.deas-h3-', dir=target.parent) as directory:
        stage = Path(directory) / target.name
        output = None
        exports = []
        try:
            options = {'movflags': '+faststart+use_metadata_tags', 'movie_timescale': '48000'} if container_name == 'MP4' else {'loop': '0'} if container_name == 'Animated WebP' else {}
            output = _codec(av.open, str(stage), 'w', format=helper.FORMAT_NAMES[container_name], options=options)
            helper._metadata(output, _container_tags(container_name, metadata))
            video = _codec(helper._configure_video_stream, output, encoder, width, height, frame_rate, bit_depth, quality, configuration=True)
            video.codec_context.thread_count = 1
            audio_stream = None
            if audio is not None and audio_encoder:
                audio_stream, audio_rate = _codec(helper._configure_audio_stream, output, audio_encoder, audio[1], audio[0].shape[0], audio_bitrate, configuration=True)
            encoded = 0
            def consume(frame):
                nonlocal encoded
                interrupt()
                if encoded >= count:
                    return
                frame = frame[top:top + height, left:left + width]
                if shutil.disk_usage(directory).free <= frame.numel() * 4:
                    raise OSError(errno.ENOSPC, 'Disk exhausted during H3 export')
                if bit_depth == 10:
                    array = torch.round(frame * 1023).to(torch.int32).mul_(64).to(torch.uint16).numpy()
                else:
                    array = torch.round(frame * 255).to(torch.uint8).numpy()
                for packet in _codec(video.encode, _codec(helper._video_frame, array, encoded, rate, bit_depth)):
                    _codec(output.mux, packet)
                for suffix, enabled in (('first', save_first_frame and encoded == 0), ('last', save_last_frame and encoded == count - 1)):
                    if enabled:
                        endpoint = Path(directory) / f'{target.stem}-{suffix}-frame.png'
                        pixels = torch.round(frame * 255).to(torch.uint8).numpy()
                        Image.fromarray(pixels).save(endpoint, 'PNG')
                        exports.append(endpoint)
                encoded += 1
            sink = FrameSink(shape, consume, interrupt)
            decode(sink)
            sink.finish()
            if encoded != count:
                raise ValueError('H3 export ended early')
            interrupt()
            for packet in _codec(video.encode, None):
                interrupt()
                _codec(output.mux, packet)
            if audio_stream is not None:
                _codec(helper._encode_audio, _InterruptMux(output, interrupt), audio_stream, audio, audio_rate)
            interrupt()
            _codec(output.close)
            output = None
            try:
                problems = _validate_video(stage, written, count, rate, audio, audio_encoder,
                                          metadata, interrupt, metadata_strict=metadata_strict,
                                          container_name=container_name)
            except ValidationFailure as error:
                if os.environ.get('DEAS_H3_KEEP_FAILED'):
                    keep = target.parent / f'{target.stem}.validation-failed-{encoder}{target.suffix}'
                    if keep.exists():
                        keep.unlink()
                    stage.rename(keep)
                    error.stage, error.diagnosis['retained'] = str(keep), str(keep)
                raise
            for problem in problems or ():
                if on_warning is not None:
                    on_warning(f'{container_name}/{encoder}: {problem}')
            for endpoint in exports:
                with Image.open(endpoint) as check:
                    check.verify()
            interrupt()
            for source in [*exports, stage]:
                destination = target.parent / source.name
                # Windows rename and POSIX links atomically refuse existing destinations.
                if os.name == 'nt':
                    os.rename(source, destination)
                else:
                    os.link(source, destination)
                published.append(destination)
            return [str(path) for path in published[:-1]]
        except BaseException:
            for path in published:
                path.unlink()
            raise
        finally:
            if output is not None:
                with contextlib.suppress(Exception):
                    output.close()


class _InterruptMux:
    def __init__(self, output, interrupt):
        self.output, self.interrupt = output, interrupt

    def mux(self, packet):
        self.interrupt()
        return self.output.mux(packet)



_PACK_CACHE = None
_PACK_BASENAME = 'nodes_enhanced_video_combine.py'


def _pack_path():
    import folder_paths
    return os.path.normcase(os.path.abspath(str(
        Path(folder_paths.base_path) / 'custom_nodes/ComfyUI-DaSiWa-Nodes/nodes/nodes_enhanced_video_combine.py')))


def _pack():
    # /object_info calls INPUT_TYPES for every class, and these adapters look the house video
    # saver up here. Path.resolve() asks the filesystem for each sys.modules entry (thousands),
    # which measured 0.4-0.8 s per adapter class per request on Windows - 97% of the whole
    # object_info INPUT_TYPES budget. Compare normalized paths and remember the module.
    global _PACK_CACHE
    expected = _pack_path()
    cached = _PACK_CACHE
    if cached is not None:
        loaded = getattr(cached, '__file__', None)
        if (loaded and hasattr(cached, 'DaSiWa_EnhancedVideoCombine')
                and os.path.normcase(os.path.abspath(loaded)) == expected):
            return cached
    for module in tuple(sys.modules.values()):
        path = getattr(module, '__file__', None)
        # basename first: abspath is a filesystem query on Windows and sys.modules holds
        # ~5000 entries in a torch environment, so resolving every entry cost ~0.4 s per class.
        if not path or os.path.basename(path) != _PACK_BASENAME:
            continue
        if os.path.normcase(os.path.abspath(path)) == expected and hasattr(module, 'DaSiWa_EnhancedVideoCombine'):
            _PACK_CACHE = module
            return module
    raise RuntimeError('Installed DaSiWa Enhanced Video Combine must be loaded before H3 streaming export')


def validate_h3(vae, video):
    import ast
    import hashlib
    import inspect
    import textwrap
    import torch
    from comfy.ldm.minimax.vae import MiniMaxH3VideoVAE
    model = vae.first_stage_model
    if type(model) is not MiniMaxH3VideoVAE:
        raise ValueError('Streaming requires the stock MiniMaxH3VideoVAE (video or Sol decoder); image VAEs are unsupported')
    if not isinstance(video, torch.Tensor) or video.is_nested or video.ndim != 5 or tuple(video.shape[:2]) != (1, 24) or min(video.shape) <= 0 or not video.is_floating_point():
        raise ValueError('Expected one H3 video latent with shape [1,24,T,H,W]')
    if model.noncausal:
        # Sol-H3-VAE: one whole-clip pass whose finalized native blocks are written to the buffer in
        # order (`decode_noncausal` over `NonCausalViT3DDecoder.iter_decode`), so the sink sees the same
        # contiguous float32 writes as the causal path, only as three-index batch slices.
        from comfy.ldm.minimax.vae import NonCausalViT3DDecoder
        if type(model.decoder) is not NonCausalViT3DDecoder or video.shape[2] < 2:
            raise ValueError('Sol streaming requires the stock whole-clip decoder and a multi-latent video')
        names, pinned = ('_finalize_pixels', 'decode_output_shape', 'decode_noncausal', 'decode'), '06b7b771aead54f5bd80449584399b8c388ff2e19ac305af450da041b50206cd'
        extra = [(model.decoder.iter_decode, NonCausalViT3DDecoder.iter_decode)]
    else:
        names, pinned = ('_finalize_pixels', 'decode_output_shape', 'blend', '_decode_temporal_pad_frames',
                         '_decode_temporal_frame_plan', '_decode_temporal_chunks', 'decode_temporal', 'decode'), 'bc97cd6159eae9537a32df3220e262b8ecdc8f653b3cbb1168c0efb61187f124'
        extra = []
    dumps = []
    for method, stock in [(getattr(model, name), getattr(MiniMaxH3VideoVAE, name)) for name in names] + extra:
        if getattr(method, '__func__', None) is not stock:
            raise ValueError('Patched H3 decoder entry points are unsupported')
        dumps.append(ast.dump(ast.parse(textwrap.dedent(inspect.getsource(method))).body[0], include_attributes=False))
    # Pin the private sink protocol, normalization and the decode algorithm (raw-blend/pad/trim, or Sol's block order) together.
    if hashlib.sha256('\n'.join(dumps).encode()).hexdigest() != pinned:
        raise ValueError('Core H3 decode contract changed; revalidate streaming before use')
    probe = torch.tensor([-1., .25, 2.])
    if vae.process_output(probe) is not probe or not torch.equal(probe, torch.tensor([-1., .25, 2.])) or vae.vae_output_dtype() != torch.float32:
        raise ValueError('Streaming requires native H3 identity float32 output processing')
    shape = tuple(model.decode_output_shape(tuple(video.shape)))
    FrameSink(shape, lambda frame: None, lambda: None)
    return shape


_LTX_PIN = '05552505e79f3e8b59af57d91cedb46c223f5b13b0fd65b42826fc9168a74038'


def validate_ltx(vae, video):
    import ast
    import hashlib
    import inspect
    import textwrap
    import torch
    from comfy.ldm.lightricks.vae.causal_conv3d import CausalConv3d
    from comfy.ldm.lightricks.vae.causal_video_autoencoder import Decoder, VideoVAE, mark_conv3d_ended
    model = vae.first_stage_model
    if type(model) is not VideoVAE:
        raise ValueError('Streaming requires the stock LTXV VideoVAE; other VAEs are unsupported')
    if not isinstance(video, torch.Tensor) or video.is_nested or video.ndim != 5 or video.shape[0] != 1 or min(video.shape) <= 0 or not video.is_floating_point():
        raise ValueError('Expected one LTX video latent [1,C,T,H,W] with positive dimensions')
    if getattr(vae, 'latent_channels', None) is not None and video.shape[1] != vae.latent_channels:
        raise ValueError("Expected the loaded VAE's LTX video latent channel count")
    decoder = model.decoder
    if type(decoder) is not Decoder or type(decoder.conv_in) is not CausalConv3d or type(decoder.conv_out) is not CausalConv3d:
        raise ValueError('Streaming requires the stock LTXV causal decoder')
    # Pin the private sink protocol, the output mapping and the decode/write path together:
    # VideoVAE.decode forwards the buffer to the decoder, forward/forward_orig/run_up are the
    # only writers, the causal conv carries the temporal context between its chunked calls and
    # decode_output_shape fixes the frame count the sink must see.
    checks = ((model, 'decode', VideoVAE.decode), (decoder, 'forward', Decoder.forward),
              (decoder, 'forward_orig', Decoder.forward_orig), (decoder, 'run_up', Decoder.run_up),
              (decoder, 'decode_output_shape', Decoder.decode_output_shape),
              (decoder.conv_in, 'forward', CausalConv3d.forward), (decoder.conv_out, 'forward', CausalConv3d.forward))
    dumps = []
    for owner, name, stock in checks:
        bound = getattr(owner, name, None)
        if getattr(bound, '__func__', bound) is not stock:
            raise ValueError('Patched LTX decoder entry points are unsupported')
        dumps.append(ast.dump(ast.parse(textwrap.dedent(inspect.getsource(stock))).body[0], include_attributes=False))
    dumps.append(ast.dump(ast.parse(textwrap.dedent(inspect.getsource(mark_conv3d_ended))).body[0], include_attributes=False))
    if hashlib.sha256('\n'.join(dumps).encode()).hexdigest() != _LTX_PIN:
        raise ValueError('Core LTX decode contract changed; revalidate streaming before use')
    probe = torch.tensor([-1., .25, 2.])
    mapped = vae.process_output(probe.clone())
    if mapped.shape != probe.shape or not torch.isfinite(mapped).all() or vae.vae_output_dtype() != torch.float32:
        raise ValueError('Streaming requires finite float32 output processing')
    shape = tuple(decoder.decode_output_shape(tuple(video.shape)))
    FrameSink(shape, lambda frame: None, lambda: None)
    return shape


_WAN_PIN = '96070b74021095e83dcb4373540408b0c1c29b1231e874204882a1795df9303b'


_LTX25_PIN = '11673120dcf18c875f8e2c81a85b11b8bc5f87948f284782cf15018b0b9dcba8'
# Context around a decoded piece, in latent cells: the decoder attends to its neighbourhood only.
# Against the whole-clip decode: 6 in time = 62 dB (worst frame 55), 4 in space = 60 dB at a cut;
# Core's own fallback for clips that do not fit (256 px tiles) = 35 dB (docs/VERIFICATION.md).
LTX25_TIME_CONTEXT = (6, 4)
LTX25_SPACE_CONTEXT = 4
LTX25_WINDOW = 8  # latent frames written at once; a window made of tiles is collected in RAM


def ltx25_shape(vae, video):
    """(1, 3, frames, height, width) of the stock LTX 2.5 decode of this latent."""
    import torch
    from comfy.ldm.lightricks.vae.na_diffusion_decoder import CausalDiffusionVAE
    if type(vae.first_stage_model) is not CausalDiffusionVAE:
        raise ValueError('Streaming LTX 2.5 requires its own video VAE; other VAEs are unsupported')
    if not isinstance(video, torch.Tensor) or video.is_nested or video.ndim != 5 or video.shape[0] != 1 or min(video.shape) <= 0 or not video.is_floating_point():
        raise ValueError('Expected one LTX video latent [1,C,T,H,W] with positive dimensions')
    if getattr(vae, 'latent_channels', None) is not None and video.shape[1] != vae.latent_channels:
        raise ValueError("Expected the loaded VAE's LTX video latent channel count")
    decoder = vae.first_stage_model.decoder
    frames, height, width = (int(edge) for edge in video.shape[2:])
    shape = (1, 3, decoder.temporal_upscale * (frames - 1) + 1, height * decoder.spatial_upscale, width * decoder.spatial_upscale)
    FrameSink(shape, lambda frame: None, lambda: None)
    return shape


def ltx25_windowed(model):
    """Whether Core still has the decoder whose pieces `decode_ltx25_piece` puts together."""
    import ast
    import hashlib
    import inspect
    import textwrap
    from comfy.ldm.lightricks.vae import na_diffusion_decoder as core
    decoder = model.decoder
    if type(decoder) is not core.NADiffusionDecoder or decoder.model_output_type != 'x0' or decoder.default_inference_timesteps.shape[0] != 1:
        return False
    stock = (core.CausalDiffusionVAE.decode, core.NADiffusionDecoder.forward, core.NADiffusionDecoder.forward_pre_diffusion,
             core.NADiffusionDecoder.forward_diff_step, core.LinearPixelShuffleUpsample.forward)
    dumps = [ast.dump(ast.parse(textwrap.dedent(inspect.getsource(function))).body[0], include_attributes=False) for function in stock]
    return hashlib.sha256('\n'.join(dumps).encode()).hexdigest() == _LTX25_PIN


def split_range(size, count):
    edges = [round(size * k / count) for k in range(count + 1)]
    return list(zip(edges, edges[1:]))


def ltx25_plan(frames, height, width, cells):
    """(latent frames per window, time context, rows, columns) with the least decoding whose largest
    piece has at most `cells` latent cells; the smallest piece when nothing fits."""
    def piece(size, count, context):
        return max(min(size, b + context) - max(0, a - context) for a, b in split_range(size, count))
    smallest = None
    for context in LTX25_TIME_CONTEXT:
        best = None
        for rows in range(1, max(1, height // 4) + 1):
            for columns in range(1, max(1, width // 4) + 1):
                area = piece(height, rows, LTX25_SPACE_CONTEXT) * piece(width, columns, LTX25_SPACE_CONTEXT)
                for length in range(1, min(frames, LTX25_WINDOW) + 1):
                    size = min(frames, length + 2 * context) * area
                    if smallest is None or size < smallest[0]:
                        smallest = (size, (length, context, rows, columns))
                    work = size * rows * columns * math.ceil(frames / length)
                    if size <= cells and (best is None or work < best[0]):
                        best = (work, (length, context, rows, columns))
        if best is not None:
            return best[1]
    return smallest[1]


def decode_ltx25_piece(model, latent, time, rows, columns):
    """Core's single-step decode of one piece of the un-normalized latent, seeing only the piece.

    Each latent frame has its own noise seed, so neighbouring pieces see the same noise where they
    overlap (Core draws one block for the whole clip, which a piece cannot reproduce cheaply)."""
    import torch
    decoder = model.decoder
    total, height, width = latent.shape[2:]
    scale, step = decoder.spatial_upscale, decoder.temporal_upscale
    context = decoder.forward_pre_diffusion(latent[:, :, slice(*time), slice(*rows), slice(*columns)],
                                            drop_leading_frame=time[0] == 0, pad_trailing=time[1] == total)
    noise = []
    for index in range(*time):
        generator = torch.Generator(device=latent.device).manual_seed(index)
        block = torch.randn((1, decoder.out_channels, 1 if index == 0 else step, height * scale, width * scale),
                            dtype=latent.dtype, device=latent.device, generator=generator)
        noise.append(block[..., rows[0] * scale:rows[1] * scale, columns[0] * scale:columns[1] * scale].clone())
        del block
    timestep = decoder.default_inference_timesteps.to(latent.device)[0].expand(1)
    return decoder.forward_diff_step(context, torch.cat(noise, 2), timestep)


def ltx25_window(model, latent, start, end, context, rows, columns, interrupt):
    """Decoded frames of latent frames [start, end); in RAM when the picture is made of tiles."""
    import torch
    total, height, width = latent.shape[2:]
    scale, step = model.decoder.spatial_upscale, model.decoder.temporal_upscale
    first = lambda index: 0 if index == 0 else step * (index - 1) + 1
    time = (max(0, start - context), min(total, end + context))
    skip, count = first(start) - first(time[0]), first(end) - first(start)
    out = None
    for top, bottom in split_range(height, rows):
        for left, right in split_range(width, columns):
            interrupt()
            y = (max(0, top - LTX25_SPACE_CONTEXT), min(height, bottom + LTX25_SPACE_CONTEXT)) if rows > 1 else (0, height)
            x = (max(0, left - LTX25_SPACE_CONTEXT), min(width, right + LTX25_SPACE_CONTEXT)) if columns > 1 else (0, width)
            piece = decode_ltx25_piece(model, latent, time, y, x)[:, :, skip:skip + count]
            if rows == columns == 1:
                return piece
            if out is None:
                out = torch.empty((1, piece.shape[1], count, height * scale, width * scale), dtype=piece.dtype)
            out[..., top * scale:bottom * scale, left * scale:right * scale] = piece[
                ..., (top - y[0]) * scale:(bottom - y[0]) * scale, (left - x[0]) * scale:(right - x[0]) * scale].cpu()
            del piece
    return out


def decode_ltx25_stream(vae, video, sink, interrupt, log=print):
    """LTX 2.5's decoder denoises the clip in one pass, so nothing in it can be handed out early.

    When the whole clip fits on the GPU this is Core's own decode, whose frames go to the encoder one
    group at a time instead of as two float copies in RAM (identical picture). A longer or larger clip
    is decoded in overlapping windows, and tiles if needed, sized from the free VRAM."""
    import torch
    import comfy.model_management as mm
    model, total = vae.first_stage_model, int(video.shape[2])
    position = 0

    def emit(frames):
        nonlocal position
        for start in range(0, frames.shape[2], 8):
            interrupt()
            part = frames[:, :, start:start + 8].to(device='cpu', dtype=torch.float32)
            sink[:, :, position:position + part.shape[2]].copy_(part)
            position += part.shape[2]

    vae.throw_exception_if_invalid()
    vae.prepare_decode(tuple(video.shape))
    needed = vae.memory_used_decode(tuple(video.shape), vae.vae_dtype)
    free = vae.patcher.get_free_memory(vae.device)
    windowed = ltx25_windowed(model)
    with torch.inference_mode(), mm.cuda_device_context(vae.device):
        whole = None
        # Never try a clip that does not fit: Windows then swaps GPU memory to RAM instead of failing,
        # and the one-pass decode takes minutes (measured: 425 s instead of 59 s on 16 GB).
        if needed <= free:
            try:
                whole = model.decode(video.to(device=vae.device, dtype=vae.vae_dtype))
            except mm.OOM_EXCEPTION:
                pass  # handled below, once the exception no longer holds the GPU tensors
        if whole is not None:
            emit(whole)
            return
        mm.soft_empty_cache()
        if not windowed:
            log('WARN the clip does not fit on the GPU and this ComfyUI changed the LTX 2.5 decoder; '
                "using ComfyUI's tiled decode, which needs the whole clip in RAM")
            tile = 256 // model.decoder.spatial_upscale  # the size Core falls back to itself
            emit(vae.decode_tiled(video, tile_x=tile, tile_y=tile, overlap=tile // 4).movedim(-1, 1).mul(2).sub(1))
            return
        latent = model.per_channel_statistics.un_normalize(video.to(device=vae.device, dtype=vae.vae_dtype))
        per_cell = needed / math.prod(video.shape[2:])
        cells, start, plan = int(min(free, needed) * .9 / per_cell), 0, None
        while start < total:
            if plan is None:
                plan = ltx25_plan(*(int(edge) for edge in video.shape[2:]), cells)
                log(f'{total} latent frames in windows of {plan[0]} (context {plan[1]}), {plan[2]}x{plan[3]} tiles')
            length, context, rows, columns = plan
            end = min(total, start + length)
            try:
                frames = ltx25_window(model, latent, start, end, context, rows, columns, interrupt)
            except mm.OOM_EXCEPTION:
                frames = None
            if frames is None:
                mm.soft_empty_cache()
                previous, cells = plan, int(cells * .6)
                plan = ltx25_plan(*(int(edge) for edge in video.shape[2:]), cells)
                if plan == previous:
                    raise RuntimeError('Not enough VRAM to decode this LTX 2.5 clip, even in the smallest pieces; '
                                       'close other GPU programs or choose a smaller size')
                log(f'VRAM ran out; continuing with windows of {plan[0]} (context {plan[1]}), {plan[2]}x{plan[3]} tiles')
                continue
            emit(frames)
            del frames
            start = end


def validate_wan(vae, video):
    import ast
    import hashlib
    import inspect
    import textwrap
    import torch
    from comfy.ldm.wan.vae import WanVAE, count_cache_layers
    model = vae.first_stage_model
    if type(model) is not WanVAE:
        raise ValueError('Streaming requires the stock Wan 2.1 WanVAE (comfy.ldm.wan.vae); the Wan 2.2 layout and other VAEs are unsupported')
    if not isinstance(video, torch.Tensor) or video.is_nested or video.ndim != 5 or video.shape[0] != 1 or min(video.shape) <= 0 or not video.is_floating_point():
        raise ValueError('Expected one Wan video latent [1,C,T,H,W] with positive dimensions')
    if getattr(vae, 'latent_channels', None) is not None and video.shape[1] != vae.latent_channels:
        raise ValueError("Expected the loaded VAE's Wan video latent channel count")
    if getattr(getattr(model, 'decode', None), '__func__', None) is not WanVAE.decode:
        raise ValueError('Patched Wan decode entry point is unsupported')
    # Pin the windowed decode protocol and the cache counter together: the adapter replicates the
    # stock window loop (first window one latent frame, then two per window, the feat_cache carry)
    # and streams each window's chunks into the sink instead of accumulating them.
    dumps = []
    for function in (WanVAE.decode, count_cache_layers):
        dumps.append(ast.dump(ast.parse(textwrap.dedent(inspect.getsource(function))).body[0], include_attributes=False))
    if hashlib.sha256('\n'.join(dumps).encode()).hexdigest() != _WAN_PIN:
        raise ValueError('Core Wan decode contract changed; revalidate streaming before use')
    probe = torch.tensor([-1., .25, 2.])
    mapped = vae.process_output(probe.clone())
    if mapped.shape != probe.shape or not torch.isfinite(mapped).all() or vae.vae_output_dtype() != torch.float32:
        raise ValueError('Streaming requires finite float32 output processing')
    # The stock frame-count law (sd.py's Wan ratios): one leading pixel frame per timeline, then
    # four per latent frame; 8x spatial. FrameSink.finish catches any drift at runtime.
    shape = (1, 3, video.shape[2] * 4 - 3, video.shape[3] * 8, video.shape[4] * 8)
    FrameSink(shape, lambda frame: None, lambda: None)
    return shape


def decode_wan_stream(model, latent, sink, interrupt, count_cache):
    """The Wan window loop, stock-faithful: replicate `WanVAE.decode`'s windows (first one latent
    frame, then two, the feat_cache/feat_idx carry) and route each window's chunks into the sink
    instead of accumulating them. `count_cache` is the stock `count_cache_layers`, injected so the
    loop stays testable without Core. Returns the frame count written."""
    import torch
    iter_ = 1 + latent.shape[2] // 2
    feat_map = None
    if iter_ > 1:
        feat_map = [None] * count_cache(model.decoder)
    x = model.conv2(latent)
    position = 0
    for i in range(iter_):
        interrupt()
        conv_idx = [0]
        if i == 0:
            window = model.decoder(x[:, :, i:i + 1, :, :], feat_cache=feat_map, feat_idx=conv_idx)
        else:
            window = model.decoder(x[:, :, 1 + 2 * (i - 1):1 + 2 * i, :, :], feat_cache=feat_map, feat_idx=conv_idx)
        frames = torch.cat(window, 2)
        t = frames.shape[2]
        sink[:, :, position:position + t].copy_(frames)
        position += t
        del window, frames
    if position != sink.shape[2]:
        raise ValueError('Wan decoder wrote the wrong frame count')
    return position


def publish(decode, shape, audio, depth, *, house, codec, container, frame_rate, quality,
            save_metadata, filename_prefix, save_output, crop_to_audio, audio_codec, audio_bitrate,
            save_first_frame, save_last_frame, seed, prompt, extra_pnginfo, interrupt,
            log_tag='DEAS H3 Streaming Video Save', working_memory=0, exact_size=''):
    """Encode `decode(sink)` with the house codec/container candidates and publish the first
    validated file under the house naming; returns the node result (empty IMAGE, filename).

    `decode` runs again for each candidate that fails after encoding (see encode_stream)."""
    import torch
    import folder_paths
    output_dir = folder_paths.get_output_directory() if save_output else folder_paths.get_temp_directory()
    prefix = house._format_filename_prefix(filename_prefix, seed=seed)
    window = exact_window(exact_size, shape[4], shape[3]) if exact_size else (0, 0, shape[3], shape[4])
    height, width = window[2:]
    directory, name, counter, subfolder, _ = folder_paths.get_save_image_path(prefix, output_dir, width, height)
    metadata = house._metadata_file(prompt, extra_pnginfo) if save_metadata else None
    available = house._available_encoders()
    errors, refused = [], None
    animated = house._animated_image_settings(container)
    candidates = []
    if animated:
        for encoder in house._animated_image_encoder_candidates(container):
            candidates.append((container, container, encoder, None))
    else:
        pairs = [(selected, target) for selected in house._codec_candidates(codec)
                 for target in (house._auto_container_candidates(selected, container) if codec == 'Auto' else house._container_candidates(selected, container))]
        if ('H.264', 'MP4') not in pairs:
            pairs.append(('H.264', 'MP4'))
        for selected, target in pairs:
            for encoder in house._ENCODER_NAMES[selected]:
                for audio_encoder in house._audio_encoder_candidates(audio_codec, target) if audio is not None else (None,):
                    candidates.append((selected, target, encoder, audio_encoder))
    for attempt, (selected, target, encoder, audio_encoder) in enumerate(candidates):
        if encoder not in available or (audio_encoder is not None and audio_encoder not in available):
            continue
        # The final candidate publishes even when only the metadata round-trip failed: after
        # an expensive decode a file without container provenance still beats no file, and
        # the warning names exactly what is missing.
        lenient_metadata = attempt == len(candidates) - 1
        active_audio = None if animated else audio
        active_depth = 8 if target == 'Animated WebP' else depth
        extension = animated[0] if animated else house._CONTAINER_EXTENSIONS[target]
        path = Path(directory) / house._output_filename(name, counter, extension, active_audio is not None)
        try:
            exports = encode_stream(decode, shape, path, house.helper_pyav_video,
                container_name=target, encoder=encoder, frame_rate=frame_rate,
                bit_depth=active_depth, quality=quality, audio=active_audio,
                audio_encoder=audio_encoder, audio_bitrate=audio_bitrate,
                metadata=None if animated else metadata, interrupt=interrupt,
                crop_to_audio=False if animated else crop_to_audio,
                save_first_frame=save_first_frame, save_last_frame=save_last_frame,
                metadata_strict=not lenient_metadata or bool(animated),
                working_memory=working_memory, window=window,
                on_warning=lambda note: print(f'[{log_tag}] WARN published '
                                              f'without full container provenance: {note}',
                                              flush=True))
        except (CodecFailure, ValidationFailure) as error:
            reason = f'{selected}/{target}/{encoder}/{audio_encoder}: {error}'
            if isinstance(error, ValidationFailure):
                print(f'[{log_tag}] readback check rejected this candidate, '
                      f'trying the next one: {reason} (stage: {error.stage}, diagnosis: '
                      f'{error.diagnosis})', flush=True)
            errors.append(reason)
            continue
        except AdmissionFailure as error:
            # Refused before any frame was decoded: a lighter encoder may still fit.
            if f'{encoder}: too little RAM' not in errors:
                errors.append(f'{encoder}: too little RAM')
                print(f'[{log_tag}] WARN skipping {encoder}: {error}', flush=True)
            if refused is None or error.needed < refused.needed:
                refused = error
            continue
        output_type = 'output' if save_output else 'temp'
        mime = animated[2] if animated else {'MP4': 'video/mp4', 'WebM': 'video/webm', 'MKV': 'video/x-matroska'}[target]
        asset = {'filename': path.name, 'subfolder': subfolder, 'type': output_type,
                 'format': mime, 'codec': selected, 'bit_depth': active_depth,
                 'container': target, 'width': width, 'height': height, 'fps': frame_rate}
        ui = {'images': [{'filename': Path(endpoint).name, 'subfolder': subfolder,
              'type': output_type, 'format': 'image/png', 'width': width, 'height': height}
              for endpoint in exports]}
        if animated:
            ui['images'].insert(0, asset)
        else:
            ui['gifs'] = [asset]
        return {'ui': ui, 'result': (torch.empty((0, height, width, 3)), str(path))}
    if refused is not None:
        raise MemoryError(f'No encoder fits in free RAM. The lightest: {refused}. Choose a smaller output '
                          'size or close other programs. Tried: ' + ' | '.join(errors)) from refused
    raise RuntimeError('No usable H3 streaming encoder: ' + ' | '.join(errors))


class DEAS_H3StreamVideoSave:
    @classmethod
    def INPUT_TYPES(cls):
        import copy
        schema = copy.deepcopy(_pack().DaSiWa_EnhancedVideoCombine.INPUT_TYPES())
        required = schema['required']
        for name in ('images', 'pingpong', 'pass_frames'):
            required.pop(name)
        schema['required'] = {'samples': ('LATENT', {'lazy': True}), 'vae': ('VAE',), 'audio_vae': ('VAE',), **required}
        schema['optional'].pop('audio')
        schema['optional']['exact_size'] = ('STRING', {'default': ''})
        schema['optional']['baseline'] = ('STRING', {'default': '', 'forceInput': True})
        return schema

    RETURN_TYPES = ('IMAGE', 'STRING')
    RETURN_NAMES = ('frames', 'filename')
    FUNCTION = 'combine'
    OUTPUT_NODE = True
    CATEGORY = 'DEAS/Video'

    def check_lazy_status(self, samples=None, baseline='', **kwargs):
        if baseline is None:
            return ['baseline']
        if not isinstance(baseline, str) or (baseline and not Path(baseline).is_file()):
            raise ValueError('Baseline must be a completed eager filename before streaming samples')
        return ['samples'] if samples is None else []

    def combine(self, samples, vae, audio_vae, frame_rate, codec, container, bit_depth,
                quality, save_metadata, filename_prefix, save_output, crop_to_audio=False,
                audio_codec='Auto', audio_bitrate='192k', log_level='Standard',
                save_first_frame=False, save_last_frame=False, seed=None, prompt=None,
                extra_pnginfo=None, free_memory_if_needed=False, baseline='', exact_size=''):
        import torch
        import folder_paths
        import comfy.model_management as mm
        from comfy_extras.nodes_audio import vae_decode_audio
        self.check_lazy_status(samples=samples, baseline=baseline)
        house = _pack()
        if not isinstance(samples, dict) or 'samples' not in samples:
            raise ValueError('Expected a Core LATENT dictionary')
        packed = samples['samples']
        if getattr(packed, 'is_nested', False):
            parts = packed.unbind()
            if len(parts) != 2 or parts[-1].shape[0] != 1:
                raise ValueError('Expected single-batch nested H3 video/audio latent')
            video = parts[0]
        else:
            video = packed
        shape = validate_h3(vae, video)
        interrupt = mm.throw_exception_if_processing_interrupted
        import time
        last_reclaim = 0.
        def check_export():
            nonlocal last_reclaim
            interrupt()
            now = time.monotonic()
            if free_memory_if_needed and now - last_reclaim >= 5:
                audio_bytes = 0 if audio is None else audio[0].nbytes
                house._reclaim_encode_ram(shape[3] * shape[4] * 3 * 4 * 40 + audio_bytes * 2)
                last_reclaim = now
        interrupt()
        # Audio remains the exact Core full-timeline decode/normalization, not a second eager input.
        audio_value = vae_decode_audio(audio_vae, samples) if getattr(packed, 'is_nested', False) else None
        audio, _ = house._audio_file(audio_value)
        check_export()
        def decode(sink):
            interrupt()
            vae.throw_exception_if_invalid()
            vae.prepare_decode(tuple(video.shape))
            with torch.inference_mode(), mm.cuda_device_context(vae.device):
                latent = video.to(device=vae.device, dtype=vae.vae_dtype)
                result = vae.first_stage_model.decode(latent, output_buffer=sink)
                if result is not sink:
                    raise ValueError('H3 decode did not honor its output sink')
            sink.finish()
        depth = {'8-bit': 8, '10-bit': 10}.get(bit_depth)
        if depth is None:
            if codec == 'Auto':
                depth = 8
            else:
                # House Auto-depth samples at most 250k RGB values: collect only that grid.
                total = math.prod(shape)
                step = max(1, (total + 249_999) // 250_000)
                values = torch.empty((total + step - 1) // step)
                offset = written = 0
                def sample(frame):
                    nonlocal offset, written
                    flat = frame.reshape(-1)
                    first = (-offset) % step
                    selected = flat[first::step]
                    values[written:written + selected.numel()] = selected
                    offset += flat.numel()
                    written += selected.numel()
                probe = FrameSink(shape, sample, interrupt)
                _admit(shape, folder_paths.get_temp_directory(), audio, 10, 0)
                decode(probe)
                depth = house.detect_bit_depth(values)
                del values
        return publish(decode, shape, audio, depth, house=house, codec=codec, container=container,
                       frame_rate=frame_rate, quality=quality, save_metadata=save_metadata,
                       filename_prefix=filename_prefix, save_output=save_output,
                       crop_to_audio=crop_to_audio, audio_codec=audio_codec,
                       audio_bitrate=audio_bitrate, save_first_frame=save_first_frame,
                       save_last_frame=save_last_frame, seed=seed, prompt=prompt,
                       extra_pnginfo=extra_pnginfo, interrupt=check_export, exact_size=exact_size)

    @classmethod
    def IS_CHANGED(cls, **kwargs):
        return float('nan')


_CLIP_CORE = ('custom_nodes', 'ComfyUI-DaSiWa-Nodes', 'nodes', 'h3_continuity', 'core.py')


def _clip_store():
    """The node pack's own checkpoint store: its identity, shape and parent-chain checks apply."""
    import folder_paths
    expected = os.path.normcase(os.path.abspath(str(Path(folder_paths.base_path).joinpath(*_CLIP_CORE))))
    for module in tuple(sys.modules.values()):
        path = getattr(module, '__file__', None)
        if not path or os.path.basename(path) != 'core.py' or not hasattr(module, 'ClipStore'):
            continue
        if os.path.normcase(os.path.abspath(path)) == expected:
            return module.ClipStore()
    raise RuntimeError('The DaSiWa node pack with H3 Continuity must be loaded to refine a saved clip')


class DEAS_H3ClipLoad:
    """Read-only: one finished Continuity checkpoint as the draft latent of a later refine pass."""

    @classmethod
    def INPUT_TYPES(cls):
        return {'required': {
            'session': ('STRING', {'default': ''}), 'clip_id': ('STRING', {'default': ''}),
            'width': ('INT', {'default': 0, 'min': 0, 'max': 8192}),
            'height': ('INT', {'default': 0, 'min': 0, 'max': 8192}),
            'frames': ('INT', {'default': 0, 'min': 0, 'max': 1_000_000})}}

    RETURN_TYPES = ('LATENT',)
    RETURN_NAMES = ('latent',)
    FUNCTION = 'load'
    CATEGORY = 'DEAS/Video'

    @staticmethod
    def _check(metadata, width, height, frames):
        found = (metadata['width'], metadata['height'], metadata['frames'])
        if found != (width, height, frames):
            raise ValueError(f'The saved clip is {found[0]}x{found[1]} with {found[2]} frames, not the '
                             f'{width}x{height} with {frames} frames that were chosen; read the clips again')

    def load(self, session, clip_id, width, height, frames):
        store = _clip_store()
        # Headers first: a clip that is not the chosen one never reaches the RAM.
        self._check(store.inspect(session, clip_id), width, height, frames)
        latent, metadata = store.load(session, clip_id)
        self._check(metadata, width, height, frames)
        return (latent,)

    @classmethod
    def IS_CHANGED(cls, session, clip_id, **kwargs):
        # A finished checkpoint never changes; its completion stamp covers a deleted and reused id.
        data = _clip_store().metadata(session, clip_id)
        return f"{session}/{clip_id}/{data.get('completed_ns')}"


def source_frame_indices(count, source_rate, rate, wanted):
    """The source frame nearest in time to each output frame, up to the end of either."""
    from fractions import Fraction
    source, target = Fraction(source_rate).limit_denominator(100_000), Fraction(rate).limit_denominator(100_000)
    if count < 1 or source <= 0 or target <= 0:
        raise ValueError('The source clip has no usable frames or frame rate')
    step, indices = source / target, []
    for n in range(wanted):
        if n * step >= count:
            break
        indices.append(min(count - 1, math.floor(n * step + Fraction(1, 2))))
    return indices


def keep_source_sound(source, generated):
    """The source clip's own sound for as long as it runs, then the generated track (which continues it)."""
    from comfy_extras.nodes_audio import match_audio_sample_rates
    if source is None:
        raise ValueError(NO_SOURCE_SOUND)
    own, track, rate = match_audio_sample_rates(source['waveform'], source['sample_rate'],
                                                generated['waveform'], generated['sample_rate'])
    channels = max(own.shape[1], track.shape[1])
    own, track = (x.repeat(1, channels, 1) if x.shape[1] == 1 else x for x in (own.to(track), track))
    if own.shape[1] != track.shape[1]:
        # Surround sources: the generated track is stereo and the export expects its layout.
        own = own.mean(dim=1, keepdim=True).repeat(1, track.shape[1], 1)
    out, n = track.clone(), min(own.shape[-1], track.shape[-1])
    out[..., :n] = own[..., :n]
    fade = min(n, round(rate * 0.01))
    if n < track.shape[-1] and fade:
        import torch
        ramp = torch.linspace(0, 1, fade, dtype=out.dtype, device=out.device)
        out[..., n - fade:n] = own[..., n - fade:n] * (1 - ramp) + track[..., n - fade:n] * ramp
    return {'waveform': out, 'sample_rate': rate}


NO_SOURCE_SOUND = 'This source clip has no sound. Turn "Keep the source sound" off, or choose a clip with sound'


class DEAS_LTXSourceVideo:
    """The part of a source clip a video-to-video window covers, at the window's own frame rate, with its sound."""

    @classmethod
    def INPUT_TYPES(cls):
        return {'required': {
            'video': ('VIDEO',), 'frame_rate': ('FLOAT', {'default': 24., 'min': 1., 'max': 120., 'step': .001}),
            'frames': ('INT', {'default': 121, 'min': 1, 'max': 3600}),
            'need_sound': ('BOOLEAN', {'default': False})}}

    RETURN_TYPES = ('IMAGE', 'AUDIO')
    RETURN_NAMES = ('images', 'audio')
    FUNCTION = 'load'
    CATEGORY = 'DEAS/Video'

    def load(self, video, frame_rate, frames, need_sound=False):
        # Decode only what the window needs (plus two source frames of slack), never the whole file.
        seconds = frames / frame_rate
        rate = float(video.get_frame_rate())
        part = video.as_trimmed(0, seconds + (2 / rate if rate > 0 else 1), strict_duration=False) or video
        components = part.get_components()
        images, audio = components.images, components.audio
        if need_sound and (audio is None or audio['waveform'].shape[-1] == 0):
            raise ValueError(NO_SOURCE_SOUND)
        indices = source_frame_indices(images.shape[0], components.frame_rate, frame_rate, frames)
        images = images[:len(indices)] if indices == list(range(len(indices))) else images[indices]
        if audio is not None:
            samples = round(seconds * audio['sample_rate'])
            audio = {'waveform': audio['waveform'][..., :samples], 'sample_rate': audio['sample_rate']}
        return (images, audio)


class DEAS_LTXSourceSound:
    @classmethod
    def INPUT_TYPES(cls):
        return {'required': {'source': ('AUDIO',), 'generated': ('AUDIO',)}}

    RETURN_TYPES = ('AUDIO',)
    FUNCTION = 'keep'
    CATEGORY = 'DEAS/Video'

    def keep(self, source, generated):
        return (keep_source_sound(source, generated),)


class DEAS_LTXRelayWindow:
    """Keeps Prompt Relay's segments at their time in a sampling pass that carries guide frames.

    Guides are appended behind the window as extra latent frames. The relay reads time from the token count, so with
    them its timeline is stretched and every segment starts late. Here the penalty is built for the window's own
    tokens only; the guide tokens behind them get none.
    """

    @classmethod
    def INPUT_TYPES(cls):
        return {'required': {'model': ('MODEL',), 'video_latent': ('LATENT',)}}

    RETURN_TYPES = ('MODEL',)
    FUNCTION = 'align'
    CATEGORY = 'DEAS/Video'

    def align(self, model, video_latent):
        import torch
        shape = video_latent['samples'].shape
        if len(shape) != 5:
            raise ValueError('Expected the pass\'s 5-D LTX video latent')
        relay = model.model_options.get('transformer_options', {}).get('promptrelay_mask_fn')
        if relay is None:
            return (model,)
        window = shape[2] * shape[3] * shape[4]

        def mask(queries, keys, dtype, device, options):
            if options.get('promptrelay_attn_type') != 'attn2' or queries <= window:
                return relay(queries, keys, dtype, device, options)
            own = relay(window, keys, dtype, device, options)
            return None if own is None else torch.nn.functional.pad(own, (0, 0, 0, queries - window))

        patched = model.clone()
        patched.model_options.setdefault('transformer_options', {})['promptrelay_mask_fn'] = mask
        return (patched,)


class DEAS_LTXStreamVideoSave:
    @classmethod
    def INPUT_TYPES(cls):
        import copy
        schema = copy.deepcopy(_pack().DaSiWa_EnhancedVideoCombine.INPUT_TYPES())
        required = schema['required']
        for name in ('images', 'pingpong', 'pass_frames'):
            required.pop(name)
        schema['required'] = {'samples': ('LATENT', {'lazy': True}), 'vae': ('VAE',), 'audio_vae': ('VAE',), **required}
        schema['optional'].pop('audio')
        schema['optional']['exact_size'] = ('STRING', {'default': ''})
        schema['optional']['baseline'] = ('STRING', {'default': '', 'forceInput': True})
        schema['optional']['source_audio'] = ('AUDIO',)
        return schema

    RETURN_TYPES = ('IMAGE', 'STRING')
    RETURN_NAMES = ('frames', 'filename')
    FUNCTION = 'combine'
    OUTPUT_NODE = True
    CATEGORY = 'DEAS/Video'

    def check_lazy_status(self, samples=None, baseline='', **kwargs):
        if baseline is None:
            return ['baseline']
        if not isinstance(baseline, str) or (baseline and not Path(baseline).is_file()):
            raise ValueError('Baseline must be a completed eager filename before streaming samples')
        return ['samples'] if samples is None else []

    @staticmethod
    def _shape(vae, video):
        return validate_ltx(vae, video)

    @staticmethod
    def _decode(vae, video, sink, interrupt):
        import torch
        import comfy.model_management as mm
        vae.throw_exception_if_invalid()
        vae.prepare_decode(tuple(video.shape))
        with torch.inference_mode(), mm.cuda_device_context(vae.device):
            latent = video.to(device=vae.device, dtype=vae.vae_dtype)
            if vae.first_stage_model.decode(latent, output_buffer=sink) is not sink:
                raise ValueError('LTX decode did not honor its output sink')

    @staticmethod
    def _working_memory(shape):
        return 0

    def combine(self, samples, vae, audio_vae, frame_rate, codec, container, bit_depth,
                quality, save_metadata, filename_prefix, save_output, crop_to_audio=False,
                audio_codec='Auto', audio_bitrate='192k', log_level='Standard',
                save_first_frame=False, save_last_frame=False, seed=None, prompt=None,
                extra_pnginfo=None, free_memory_if_needed=False, baseline='', source_audio=None, exact_size=''):
        import torch
        import folder_paths
        import comfy.model_management as mm
        from comfy_extras.nodes_lt_audio import LTXVAudioVAEDecode
        self.check_lazy_status(samples=samples, baseline=baseline)
        house = _pack()
        if not isinstance(samples, dict) or 'samples' not in samples:
            raise ValueError('Expected a Core LATENT dictionary')
        packed = samples['samples']
        if getattr(packed, 'is_nested', False):
            parts = packed.unbind()
            if len(parts) != 2 or parts[-1].shape[0] != 1:
                raise ValueError('Expected single-batch nested LTX video/audio latent')
            video = parts[0]
        else:
            # LTX always samples a sound stream: saving without it would lose it silently.
            raise ValueError('Expected the joint LTX video/audio latent; a separated video latent has no sound')
        shape = self._shape(vae, video)
        interrupt = mm.throw_exception_if_processing_interrupted
        import time
        last_reclaim = 0.
        def check_export():
            nonlocal last_reclaim
            interrupt()
            now = time.monotonic()
            if free_memory_if_needed and now - last_reclaim >= 5:
                audio_bytes = 0 if audio is None else audio[0].nbytes
                house._reclaim_encode_ram(shape[3] * shape[4] * 3 * 4 * 40 + audio_bytes * 2)
                last_reclaim = now
        interrupt()
        # Audio remains the exact Core full-timeline decode, not a second eager input.
        audio_value = LTXVAudioVAEDecode.execute(samples, audio_vae).result[0]  # V3 node: a NodeOutput, not the value
        if source_audio is not None:
            audio_value = keep_source_sound(source_audio, audio_value)
        audio, _ = house._audio_file(audio_value)
        check_export()
        def decode(sink):
            interrupt()
            # The decoders give [-1, 1] pixels; the stock VAEDecode path maps them with the VAE's
            # own process_output, and the streaming path applies the exact same mapping per
            # finalized write (H3 decodes finalized [0, 1] natively and never rides this).
            self._decode(vae, video, _MappedSink(sink, vae.process_output), interrupt)
            sink.finish()
        depth = {'8-bit': 8, '10-bit': 10}.get(bit_depth)
        if depth is None:
            if codec == 'Auto':
                depth = 8
            else:
                # House Auto-depth samples at most 250k RGB values: collect only that grid.
                total = math.prod(shape)
                step = max(1, (total + 249_999) // 250_000)
                values = torch.empty((total + step - 1) // step)
                offset = written = 0
                def sample(frame):
                    nonlocal offset, written
                    flat = frame.reshape(-1)
                    first = (-offset) % step
                    selected = flat[first::step]
                    values[written:written + selected.numel()] = selected
                    offset += flat.numel()
                    written += selected.numel()
                probe = FrameSink(shape, sample, interrupt)
                _admit(shape, folder_paths.get_temp_directory(), audio, 10, 0)
                decode(probe)
                depth = house.detect_bit_depth(values)
                del values
        return publish(decode, shape, audio, depth, house=house, codec=codec, container=container,
                       frame_rate=frame_rate, quality=quality, save_metadata=save_metadata,
                       filename_prefix=filename_prefix, save_output=save_output,
                       crop_to_audio=crop_to_audio, audio_codec=audio_codec,
                       audio_bitrate=audio_bitrate, save_first_frame=save_first_frame,
                       save_last_frame=save_last_frame, seed=seed, prompt=prompt,
                       extra_pnginfo=extra_pnginfo, interrupt=check_export,
                       working_memory=self._working_memory(shape), exact_size=exact_size)

    @classmethod
    def IS_CHANGED(cls, **kwargs):
        return float('nan')


class DEAS_LTX25StreamVideoSave(DEAS_LTXStreamVideoSave):
    """The LTX saver for LTX 2.5's diffusion video VAE; a node of its own, so that a backend with an
    older adapter is known to lack it before anything is sampled."""

    @staticmethod
    def _shape(vae, video):
        return ltx25_shape(vae, video)

    @staticmethod
    def _decode(vae, video, sink, interrupt):
        decode_ltx25_stream(vae, video, sink, interrupt,
                            log=lambda note: print(f'[DEAS LTX 2.5 Streaming Video Save] {note}', flush=True))

    @staticmethod
    def _working_memory(shape):
        # A window collected from tiles (half precision) and the float group on its way to the encoder.
        return shape[3] * shape[4] * 3 * (LTX25_WINDOW * 8 * 2 + 8 * 4)


class DEAS_WanStreamVideoSave:
    @classmethod
    def INPUT_TYPES(cls):
        import copy
        schema = copy.deepcopy(_pack().DaSiWa_EnhancedVideoCombine.INPUT_TYPES())
        required = schema['required']
        for name in ('images', 'pingpong', 'pass_frames'):
            required.pop(name)
        schema['required'] = {'samples': ('LATENT', {'lazy': True}), 'vae': ('VAE',), **required}
        # Wan rows are video-only: no audio lane exists, so neither audio_vae nor an audio input rides.
        schema['optional'].pop('audio')
        schema['optional']['exact_size'] = ('STRING', {'default': ''})
        return schema

    RETURN_TYPES = ('IMAGE', 'STRING')
    RETURN_NAMES = ('frames', 'filename')
    FUNCTION = 'combine'
    OUTPUT_NODE = True
    CATEGORY = 'DEAS/Video'

    def check_lazy_status(self, samples=None, **kwargs):
        return ['samples'] if samples is None else []

    def combine(self, samples, vae, frame_rate, codec, container, bit_depth,
                quality, save_metadata, filename_prefix, save_output, crop_to_audio=False,
                audio_codec='Auto', audio_bitrate='192k', log_level='Standard',
                save_first_frame=False, save_last_frame=False, seed=None, prompt=None,
                extra_pnginfo=None, free_memory_if_needed=False, exact_size=''):
        import torch
        import folder_paths
        import comfy.model_management as mm
        self.check_lazy_status(samples=samples)
        house = _pack()
        if not isinstance(samples, dict) or 'samples' not in samples:
            raise ValueError('Expected a Core LATENT dictionary')
        video = samples['samples']
        if getattr(video, 'is_nested', False):
            raise ValueError('Wan rows are video-only; an AV latent cannot ride the Wan stream saver')
        shape = validate_wan(vae, video)
        interrupt = mm.throw_exception_if_processing_interrupted
        import time
        last_reclaim = 0.
        def check_export():
            nonlocal last_reclaim
            interrupt()
            now = time.monotonic()
            if free_memory_if_needed and now - last_reclaim >= 5:
                house._reclaim_encode_ram(shape[3] * shape[4] * 3 * 4 * 40)
                last_reclaim = now
        interrupt()
        def decode(sink):
            interrupt()
            vae.throw_exception_if_invalid()
            vae.prepare_decode(tuple(video.shape))
            with torch.inference_mode(), mm.cuda_device_context(vae.device):
                latent = video.to(device=vae.device, dtype=vae.vae_dtype)
                # WanVAE.decode has no output-buffer seam, so the adapter replicates its stock
                # window loop and routes each window's chunks into the sink; the stock [-1,1] ->
                # [0,1] mapping rides per finalized write like every other streaming family.
                mapped = _MappedSink(sink, vae.process_output)
                from comfy.ldm.wan.vae import count_cache_layers
                decode_wan_stream(vae.first_stage_model, latent, mapped, interrupt, count_cache_layers)
            sink.finish()
        depth = {'8-bit': 8, '10-bit': 10}.get(bit_depth)
        if depth is None:
            if codec == 'Auto':
                depth = 8
            else:
                # House Auto-depth samples at most 250k RGB values: collect only that grid.
                total = math.prod(shape)
                step = max(1, (total + 249_999) // 250_000)
                values = torch.empty((total + step - 1) // step)
                offset = written = 0
                def sample(frame):
                    nonlocal offset, written
                    flat = frame.reshape(-1)
                    first = (-offset) % step
                    selected = flat[first::step]
                    values[written:written + selected.numel()] = selected
                    offset += flat.numel()
                    written += selected.numel()
                probe = FrameSink(shape, sample, interrupt)
                _admit(shape, folder_paths.get_temp_directory(), None, 10, 0)
                decode(probe)
                depth = house.detect_bit_depth(values)
                del values
        return publish(decode, shape, None, depth, house=house, codec=codec, container=container,
                       frame_rate=frame_rate, quality=quality, save_metadata=save_metadata,
                       filename_prefix=filename_prefix, save_output=save_output,
                       crop_to_audio=crop_to_audio, audio_codec=audio_codec,
                       audio_bitrate=audio_bitrate, save_first_frame=save_first_frame,
                       save_last_frame=save_last_frame, seed=seed, prompt=prompt,
                       extra_pnginfo=extra_pnginfo, interrupt=check_export, exact_size=exact_size)

    @classmethod
    def IS_CHANGED(cls, **kwargs):
        return float('nan')


NODE_CLASS_MAPPINGS = {'DEAS_ExactSize': ExactSize, 'DEAS_ExactSource': ExactSource, 'DEAS_LTXSourceVideo': DEAS_LTXSourceVideo, 'DEAS_LTXSourceSound': DEAS_LTXSourceSound, 'DEAS_LTXRelayWindow': DEAS_LTXRelayWindow, 'DEAS_H3ClipLoad': DEAS_H3ClipLoad, 'DEAS_H3StreamVideoSave': DEAS_H3StreamVideoSave, 'DEAS_LTXStreamVideoSave': DEAS_LTXStreamVideoSave, 'DEAS_LTX25StreamVideoSave': DEAS_LTX25StreamVideoSave, 'DEAS_WanStreamVideoSave': DEAS_WanStreamVideoSave}
NODE_DISPLAY_NAME_MAPPINGS = {'DEAS_ExactSize': 'DEAS Exact Output Size', 'DEAS_ExactSource': 'DEAS Exact Source Size', 'DEAS_LTXSourceVideo': 'DEAS LTX Source Clip', 'DEAS_LTXSourceSound': 'DEAS LTX Keep Source Sound', 'DEAS_LTXRelayWindow': 'DEAS LTX Relay Window', 'DEAS_H3ClipLoad': 'DEAS H3 Saved Clip', 'DEAS_H3StreamVideoSave': 'DEAS H3 Streaming Video Save', 'DEAS_LTXStreamVideoSave': 'DEAS LTX Streaming Video Save', 'DEAS_LTX25StreamVideoSave': 'DEAS LTX 2.5 Streaming Video Save', 'DEAS_WanStreamVideoSave': 'DEAS Wan Streaming Video Save'}


class FrameSink:
    """Accept only Core's finalized, contiguous BCTHW writes; own at most one frame."""

    def __init__(self, shape, consume, interrupt):
        if len(shape) != 5 or shape[0] != 1 or shape[1] != 3 or any(type(x) is not int or x <= 0 for x in shape):
            raise ValueError('Expected positive single-batch RGB BCTHW output')
        self.shape = tuple(shape)
        self.consume = consume
        self.interrupt = interrupt
        self.position = 0
        self.outstanding = self.peak_outstanding = 0

    def __getitem__(self, key):
        # Causal decode writes [:, :, span, :, :]; Sol writes [0:1, :, span] (batch slice, implicit spatial).
        if isinstance(key, tuple) and len(key) == 3 and key[0] in (slice(None), slice(0, 1)) and key[1] == slice(None):
            key = (slice(None), slice(None), key[2], slice(None), slice(None))
        if not isinstance(key, tuple) or len(key) != 5:
            raise ValueError('Unsupported sink indexing')
        if any(key[i] != slice(None) for i in (0, 1, 3, 4)):
            raise ValueError('stream sink requires full batch/channel/spatial writes')
        span = key[2]
        if not isinstance(span, slice) or span.step is not None or span.start != self.position or not isinstance(span.stop, int) or not self.position < span.stop <= self.shape[2]:
            raise ValueError('Noncontiguous frame write')
        return _Write(self, span.stop)

    def copy_(self, part):
        return _Write(self, self.shape[2]).copy_(part)

    def finish(self):
        self.interrupt()
        if self.position != self.shape[2]:
            raise ValueError('stream decoder did not write the exact frame count')


class _Write:
    def __init__(self, sink, stop):
        self.sink, self.stop = sink, stop

    def copy_(self, part):
        import torch
        sink = self.sink
        expected = (1, 3, self.stop - sink.position, *sink.shape[3:])
        if not isinstance(part, torch.Tensor) or tuple(part.shape) != expected or part.dtype != torch.float32:
            raise ValueError('stream finalized write shape/dtype changed')
        for index in range(part.shape[2]):
            sink.interrupt()
            frame = part[0, :, index].detach().to(device='cpu').permute(1, 2, 0).contiguous()
            if not torch.isfinite(frame).all() or frame.min() < 0 or frame.max() > 1:
                raise ValueError('stream sink requires finalized [0,1] pixels')
            sink.outstanding += 1
            sink.peak_outstanding = max(sink.peak_outstanding, sink.outstanding)
            try:
                sink.consume(frame)
            finally:
                sink.outstanding -= 1
            del frame
            sink.position += 1
        return self


class _MappedWrite:
    """Applies the VAE's output mapping to each finalized write before the sink sees it."""

    def __init__(self, write, mapping):
        self.write, self.mapping = write, mapping

    def copy_(self, part):
        import torch
        # Stock order is decode in vae_dtype -> cast to vae_output_dtype()
        # (float32) -> process_output; cast first so the in-place mapping
        # runs in float32 and the sink's float32 law sees the same values.
        return self.write.copy_(self.mapping(part.to(torch.float32)))


class _MappedSink:
    """Presents a sink's write protocol with the VAE's output mapping applied per write.

    LTXV's decoder emits [-1, 1] pixels; the stock VAEDecode path maps them to [0, 1] with the
    VAE's own `process_output`, and the streaming path must apply the exact same mapping or the
    sink's [0,1] law rejects the writes. H3 decodes finalized [0,1] natively and never rides this.
    """

    def __init__(self, sink, mapping):
        self.sink, self.mapping = sink, mapping

    def __getitem__(self, key):
        return _MappedWrite(self.sink[key], self.mapping)

    @property
    def shape(self):
        return self.sink.shape

    def copy_(self, part):
        # Whole-remainder protocol: cast to float32 first (stock order), map,
        # write immediately, hand back what the stock sink returns.
        import torch
        return self.sink.copy_(self.mapping(part.to(torch.float32)))

    def finish(self):
        return self.sink.finish()
