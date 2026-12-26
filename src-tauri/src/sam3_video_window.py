"""Bounded, silent Core video acquisition for the manual DEAS SAM3 mask preview."""
import contextlib
import logging
import math
import os
import threading
import time
from fractions import Fraction
from pathlib import Path
import sys


def cgroup_available(available, group, root):
    """Intersect every inherited v2 hard limit with the current OS available pool."""
    root = Path(root)
    if not group.startswith("/") or ".." in Path(group).parts:
        raise ValueError("SAM3_VIDEO_WINDOW: invalid cgroup memory hierarchy")
    current = root / group.lstrip("/")
    if not current.is_dir():
        raise ValueError("SAM3_VIDEO_WINDOW: cgroup memory hierarchy unavailable")
    while True:
        limit_file = current / "memory.max"
        if limit_file.exists():
            limit = limit_file.read_text().strip()
            if limit != "max":
                used = int((current / "memory.current").read_text().strip())
                limit = int(limit)
                if limit < 0 or used < 0:
                    raise ValueError("SAM3_VIDEO_WINDOW: invalid cgroup memory accounting")
                available = min(available, max(0, limit - used))
        if current == root:
            return available
        current = current.parent


def available_memory():
    import psutil
    available = psutil.virtual_memory().available
    if sys.platform.startswith("linux"):
        try:
            entries = Path("/proc/self/cgroup").read_text().splitlines()
            group = next(line.split("::", 1)[1] for line in entries if line.startswith("0::"))
            available = cgroup_available(available, group, "/sys/fs/cgroup")
        except (OSError, ValueError, StopIteration) as error:
            raise ValueError("SAM3_VIDEO_WINDOW: cannot verify Linux cgroup-v2 memory headroom; analysis refused") from error
    return available


# Serialize admission through acquisition: no second decoder spends an unmaterialized reservation.
_decode_lock = threading.Lock()
_log = logging.getLogger(__name__)
BUDGET_SHARE = 0.75


def reclaim_host_memory(target, measure=None, tag="SAM3_VIDEO_WINDOW"):
    """Ask ComfyUI to drop what it only keeps for speed until `target` bytes are available.

    ComfyUI's RAM-pressure cache holds the previous run's outputs and model pins until free RAM
    falls below its own headroom (10 % of RAM), so right after a large generation a post-process
    can see too little free memory although ComfyUI would release it on demand. Same staged order
    as the node pack's encode reclaim: inactive cache entries, model pins, then active entries
    (ComfyUI itself evicts those under pressure; anything evicted is reloaded when needed).
    """
    import gc
    measure = measure or available_memory
    before = available = measure()
    if available >= target:
        return available
    try:
        from comfy import memory_management, model_management
    except ImportError:
        return available
    release_cache = getattr(memory_management, "extra_ram_release", None)
    free_pins = getattr(model_management, "free_pins", None)
    cleanup_models = getattr(model_management, "cleanup_models", None)
    for stage in ("inactive", "pins", "active"):
        if stage == "pins":
            if free_pins is not None:
                free_pins(max(0, target - available) + 512 * 1024 ** 2)
        elif release_cache is not None:
            release_cache(target, free_active=stage == "active")
        gc.collect()
        if cleanup_models is not None:
            cleanup_models()
        available = measure()
        if available >= target:
            break
    soft_empty = getattr(model_management, "soft_empty_cache", None)
    if soft_empty is not None:
        soft_empty()
    _log.info("%s reclaimed host memory %.2f -> %.2f GiB (target %.2f GiB)", tag,
              before / 1024 ** 3, available / 1024 ** 3, target / 1024 ** 3)
    return available


def window_estimate(width, height, count, max_objects):
    """Incremental host bytes of one admitted window (see window_plan)."""
    # Incremental host estimate: acquisition/copies, union + RGB mask, encode staging;
    # packed 1008-square tracker masks including stack/copy, plus per-object working masks.
    pixels = int(width) * int(height)
    # TrackToMask unpacks the whole window before float conversion/interpolation.
    estimated = count * (pixels * 68 + 1008 * 1008 * 8 + 128) + count * max_objects * 1008 * 126 * 3 + max_objects * 1008 * 1008 * 16
    # Shot mode adds a CPU union destination and bounded float64 RGB scoring tiles.
    return estimated + 128 * 128 * 3 * 8 * 3


def window_plan(width, height, fps, frames, seconds, start, duration, max_objects, available, reclaim=None):
    """(frames, estimate, budget) of a frame-exact window; available=None checks metadata only."""
    values = (width, height, fps, frames, seconds, start, duration, max_objects) + (() if available is None else (available,))
    if any(isinstance(v, bool) or not math.isfinite(v) for v in values):
        raise ValueError("SAM3_VIDEO_WINDOW: finite numeric metadata and window required")
    if (width <= 0 or height <= 0 or int(width) != width or int(height) != height
            or frames <= 0 or int(frames) != frames or seconds <= 0
            or start < 0 or duration <= 0 or not math.isfinite(start + duration)
            or start >= seconds or start + duration > seconds + 1e-9
            or not 1 <= max_objects <= 64 or int(max_objects) != max_objects):
        raise ValueError("SAM3_VIDEO_WINDOW: invalid source metadata or out-of-source window")
    if not 1 <= fps <= 120 or Fraction(fps) != Fraction(round(float(fps) * 1000), 1000):
        raise ValueError("SAM3_VIDEO_WINDOW: source fps cannot be preserved by Core CreateVideo (1..120, exact millisecond rate)")
    if abs(float(frames / fps) - seconds) > max(1e-6, 0.01 / float(fps)):
        raise ValueError("SAM3_VIDEO_WINDOW: unsupported variable-rate or inconsistent frame metadata")
    # Require exact frame boundaries; Core truncates second-based trim PTS otherwise.
    first, count = start * float(fps), duration * float(fps)
    if abs(first - round(first)) > 1e-6 or abs(count - round(count)) > 1e-6 or round(count) < 1:
        raise ValueError("SAM3_VIDEO_WINDOW: start and duration must align to source frames")
    count = int(round(count))
    estimated = window_estimate(width, height, count, max_objects)
    if available is None:
        return count, estimated, None
    budget = int(available * BUDGET_SHARE)
    if reclaim is not None and estimated > budget:
        # Free ComfyUI's caches before refusing: the shortfall is usually the previous run.
        available = reclaim(math.ceil(estimated / BUDGET_SHARE) + 1)
        budget = int(available * BUDGET_SHARE)
    if available <= 0 or estimated > budget:
        raise ValueError(f"SAM3_VIDEO_WINDOW: estimated incremental host memory {estimated} bytes exceeds 75% of available memory ({budget} bytes); shorten the window or reduce maxObjects")
    return count, estimated, budget


def checked_packets(packets, time_base, fps, start, count, interrupt):
    """Fail closed on non-CFR/unknown packet timing without allocating decoded frames."""
    first = round(start * float(fps))
    seen = set()
    for packet in packets:
        interrupt()
        if packet.size == 0:
            continue
        if packet.pts is None or packet.dts is None:
            raise ValueError("SAM3_VIDEO_WINDOW: timestamped video packets required")
        frame_index = packet.pts * time_base * fps
        if frame_index.denominator != 1:
            raise ValueError("SAM3_VIDEO_WINDOW: variable-rate timestamps cannot preserve source fps")
        index = int(frame_index)
        if first <= index < first + count:
            if index in seen:
                raise ValueError("SAM3_VIDEO_WINDOW: duplicate frame timestamp")
            seen.add(index)
        # DTS, unlike PTS, is ordered for B-frame streams.
        if packet.dts * time_base * fps >= first + count:
            break
    if len(seen) != count:
        raise ValueError("SAM3_VIDEO_WINDOW: encoded window frame count differs from admitted metadata")


def checked_frames(frames, width, height, count, interrupt):
    seen = 0
    while True:
        interrupt()
        try:
            frame = next(frames)
        except StopIteration:
            break
        seen += 1
        if seen > count or tuple(frame.shape) != (height, width, 3):
            raise ValueError("SAM3_VIDEO_WINDOW: decoded frame count/dimensions differ from admitted metadata")
        yield frame
    if seen != count:
        raise ValueError("SAM3_VIDEO_WINDOW: decoded frame count differs from admitted metadata")


def source_identity(stat):
    return stat.st_dev, stat.st_ino, stat.st_size, stat.st_mtime_ns


class CheckedPacket:
    def __init__(self, packet, width, height, interrupt):
        self.packet, self.width, self.height, self.interrupt = packet, width, height, interrupt

    def __getattr__(self, name):
        return getattr(self.packet, name)

    def decode(self):
        video = self.packet.stream.type == "video"
        for frame in self.packet.decode():
            self.interrupt()
            if video and (frame.width, frame.height) != (self.width, self.height):
                raise ValueError("SAM3_VIDEO_WINDOW: decoded dimensions changed before RGB conversion")
            yield frame


class CheckedContainer:
    def __init__(self, container, width, height, interrupt):
        self.container, self.width, self.height, self.interrupt = container, width, height, interrupt

    def __getattr__(self, name):
        return getattr(self.container, name)

    def demux(self, *streams):
        for packet in self.container.demux(*streams):
            yield CheckedPacket(packet, self.width, self.height, self.interrupt)


class SAM3VideoWindow:
    @classmethod
    def INPUT_TYPES(cls):
        return {"required": {
            "video": ("VIDEO",),
            # Model loader precedes admission, so resident checkpoint pages are already accounted.
            "model": ("MODEL",),
            "start_seconds": ("FLOAT", {"default": 0.0, "min": 0.0, "max": 1.7976931348623157e308}),
            "duration_seconds": ("FLOAT", {"default": 1.0, "min": 0.0, "max": 1.7976931348623157e308}),
            "max_objects": ("INT", {"default": 8, "min": 1, "max": 64}),
        }, "optional": {
            # Refinement keeps the source soundtrack; mask analysis never decodes audio.
            "include_audio": ("BOOLEAN", {"default": False}),
        }}
    RETURN_TYPES = ("VIDEO",)
    FUNCTION = "window"
    CATEGORY = "DEAS/internal"

    @classmethod
    def IS_CHANGED(cls, **kwargs):
        # Memory availability and source identity must be rechecked on every explicit submission.
        return float("nan")

    def window(self, video, model, start_seconds, duration_seconds, max_objects, include_audio=False):
        from comfy.model_base import SAM3
        from comfy_api.latest import InputImpl
        if not isinstance(video, InputImpl.VideoFromFile):
            raise ValueError("SAM3_VIDEO_WINDOW: a Core LoadVideo file is required")
        if not isinstance(getattr(model, "model", None), SAM3):
            raise ValueError("SAM3_VIDEO_WINDOW: selected checkpoint is not a Core SAM3 model")
        return (open_window(video, start_seconds, duration_seconds, max_objects, include_audio),)


def source_file(video):
    """Admitted top-level managed input file of a Core LoadVideo value, with its stat identity."""
    import folder_paths
    from comfy_api.latest import InputImpl
    if not isinstance(video, InputImpl.VideoFromFile):
        raise ValueError("SAM3_VIDEO_WINDOW: a Core LoadVideo file is required")
    path = video.get_stream_source()
    if not isinstance(path, str):
        raise ValueError("SAM3_VIDEO_WINDOW: managed input file required")
    root = os.path.realpath(folder_paths.get_input_directory())
    real = os.path.realpath(path)
    if os.path.dirname(real) != root or not os.path.isfile(real):
        raise ValueError("SAM3_VIDEO_WINDOW: source must be a top-level managed input file")
    return real


def open_window(video, start_seconds, duration_seconds, max_objects, include_audio=False, admit=True):
    """Admitted, frame-exact Core decode of [start, start+duration) of a managed input video.

    The returned VideoFromFile decodes only when get_components() is called and re-checks the
    source identity and the host-memory budget then; `.source` carries the probed metadata.
    admit=False checks the window against the source metadata but not yet against free memory
    (a chunked reader admits each of its own windows instead).
    """
    import av
    import comfy.model_management as mm
    from comfy_api.latest import InputImpl

    if any(isinstance(v, bool) or not isinstance(v, (int, float)) or not math.isfinite(v)
           for v in (start_seconds, duration_seconds)):
        raise ValueError("SAM3_VIDEO_WINDOW: finite numeric window required")
    real = source_file(video)
    source_stat = os.stat(real)
    identity = source_identity(source_stat)
    with open(real, "rb") as source, av.open(source, mode="r") as container:
        if source_identity(os.fstat(source.fileno())) != identity:
            raise ValueError("SAM3_VIDEO_WINDOW: source changed during metadata admission")
        if len(container.streams.video) != 1:
            raise ValueError("SAM3_VIDEO_WINDOW: exactly one video stream required")
        stream = container.streams.video[0]
        if (not stream.average_rate or not stream.frames or stream.duration is None
                or not stream.time_base or stream.start_time not in (0, None)):
            raise ValueError("SAM3_VIDEO_WINDOW: complete zero-origin frame metadata required before decode")
        width, height = stream.width, stream.height
        fps = Fraction(stream.average_rate)
        frames = stream.frames
        seconds = float(stream.duration * stream.time_base)
    # Window times are absolute in the full source file, not an inherited input trim.
    if start_seconds == 0 and duration_seconds == 0:
        duration_seconds = seconds
    window_plan(width, height, fps, frames, seconds, start_seconds, duration_seconds,
                max_objects, available_memory() if admit else None, reclaim_host_memory if admit else None)
    # Bounds are already checked against admitted metadata. Core as_trimmed() reopens
    # the path for duration discovery and may decode before this guard is installed.

    class BoundedVideo(InputImpl.VideoFromFile):
        def _decode_frames(self, container, video_stream, audio_stream, audio_frames, alphas):
            # Core owns decode/color conversion/trim; masks never acquire source audio.
            # Limit codec surfaces as well as rejecting changed dimensions before RGB allocation.
            max_pixels = ((width + 63) // 64 * 64) * ((height + 63) // 64 * 64)
            video_stream.codec_context.options = {**video_stream.codec_context.options, "max_pixels": str(max_pixels)}
            checked = CheckedContainer(container, width, height, mm.throw_exception_if_processing_interrupted)
            frames_iter = super()._decode_frames(checked, video_stream, audio_stream if include_audio else None,
                                                 audio_frames if include_audio else [], alphas)
            yield from checked_frames(iter(frames_iter), width, height, self.admitted_frames,
                                      mm.throw_exception_if_processing_interrupted)

        def get_components(self):
            while not _decode_lock.acquire(timeout=0.1):
                mm.throw_exception_if_processing_interrupted()
            try:
                mm.throw_exception_if_processing_interrupted()
                current = os.stat(real)
                if (current.st_dev, current.st_ino, current.st_size, current.st_mtime_ns) != identity:
                    raise ValueError("SAM3_VIDEO_WINDOW: source changed after admission")
                self.admitted_frames, estimated, budget = window_plan(
                    width, height, fps, frames, seconds, start_seconds, duration_seconds,
                    max_objects, available_memory(), reclaim_host_memory)
                # This is an incremental planning reservation, not allocated RAM or a VRAM guarantee.
                # Available memory already excludes resident model/tensor pages; do not subtract them twice.
                _log.info("SAM3_VIDEO_WINDOW admission frames=%d estimate_bytes=%d available_share_bytes=%d",
                          self.admitted_frames, estimated, budget)
                # Probe and Core decode share one opened identity, not independently reopened paths.
                with open(real, "rb") as source:
                    if source_identity(os.fstat(source.fileno())) != identity:
                        raise ValueError("SAM3_VIDEO_WINDOW: source changed before decode")
                    with av.open(source, mode="r") as probe:
                        stream = probe.streams.video[0]
                        if stream.time_base is None:
                            raise ValueError("SAM3_VIDEO_WINDOW: source time base changed")
                        probe.seek(int(start_seconds / stream.time_base), stream=stream)
                        checked_packets(probe.demux(stream), Fraction(stream.time_base), fps,
                                        start_seconds, self.admitted_frames,
                                        mm.throw_exception_if_processing_interrupted)
                        probe.seek(0)
                        components = self.get_components_internal(probe)
                    mm.throw_exception_if_processing_interrupted()
                    if source_identity(os.fstat(source.fileno())) != identity or source_identity(os.stat(real)) != identity:
                        raise ValueError("SAM3_VIDEO_WINDOW: source changed during decode")
                if components.frame_rate != fps or components.images.shape[0] != self.admitted_frames:
                    raise ValueError("SAM3_VIDEO_WINDOW: Core changed admitted frame timing")
                return components
            finally:
                _decode_lock.release()

    bounded = BoundedVideo(real, start_time=start_seconds, duration=duration_seconds)
    bounded.source = {"path": real, "identity": identity, "width": width, "height": height, "fps": fps,
                      "frames": frames, "seconds": seconds, "start": start_seconds, "duration": duration_seconds}
    return bounded


# Adaptive hard-cut test: a frame whose change from its predecessor is CUT_RATIO times the median
# change of the CUT_WINDOW frames on either side (and at least CUT_FLOOR) starts a new shot, so a
# cut is found relative to the clip's own motion. Measured on an H3 REF2VA clip: the three hard
# cuts scored 0.19-0.22 against a 0.007 median, below the fixed 0.3 that alone never fired.
CUT_WINDOW = 12
CUT_RATIO = 8.0
CUT_FLOOR = 0.04


def cut_frames(scores, scene_threshold):
    """Frames (>= 1) that start a shot: score >= scene_threshold always cuts, the adaptive test
    above also cuts; scores[f] is the mean absolute RGB change from frame f-1 (scores[0] unused)."""
    import statistics
    cuts = []
    for f in range(1, len(scores)):
        score = scores[f]
        if score >= scene_threshold:
            cuts.append(f)
            continue
        around = scores[max(1, f - CUT_WINDOW):f] + scores[f + 1:f + 1 + CUT_WINDOW]
        if around and score >= CUT_FLOOR and score >= CUT_RATIO * statistics.median(around):
            cuts.append(f)
    return cuts


def shot_boundaries(images, scene_threshold, tag):
    """Half-open shot boundaries of a float RGB window; None disables cut detection."""
    import torch
    import comfy.model_management as mm
    if (not isinstance(images, torch.Tensor) or images.ndim != 4
            or images.shape[3] != 3 or min(images.shape) <= 0
            or not images.is_floating_point()):
        raise ValueError(f"{tag}: nonempty floating RGB [N,H,W,3] required")
    n, h, w, _ = images.shape
    if scene_threshold is None:
        return [0, n]
    scores = [0.0] * n
    # Mean absolute RGB difference on original float [0,1] frames; cut_frames decides (a flash
    # may also cut, which only splits tracking).
    for frame in range(n):
        score = 0.0
        for y in range(0, h, 128):
            for x in range(0, w, 128):
                mm.throw_exception_if_processing_interrupted()
                tile = images[frame, y:y+128, x:x+128]
                if not torch.isfinite(tile).all().item() or tile.min().item() < 0 or tile.max().item() > 1:
                    raise ValueError(f"{tag}: RGB values must be finite in [0,1]")
                if frame:
                    # Convert tiles only; no full-window/frame RGB difference or contiguous copy.
                    delta = tile.to(dtype=torch.float64) - images[frame-1, y:y+128, x:x+128].to(dtype=torch.float64)
                    score += delta.abs_().sum().item()
                    del delta
        scores[frame] = score / (h * w * 3)
    return [0, *cut_frames(scores, scene_threshold), n]


def track_shot(images, first, end, model, conditioning, detection_threshold, max_objects, detect_interval, tag):
    import torch
    import comfy.model_management as mm
    from comfy_extras.nodes_sam3 import SAM3_VideoTrack
    h, w = images.shape[1:3]
    # Each Core execute creates a fresh forward_video state, including detection cadence.
    track = SAM3_VideoTrack.execute(images=images[first:end], model=model,
        conditioning=conditioning, detection_threshold=detection_threshold,
        max_objects=max_objects, detect_interval=detect_interval).result[0]
    mm.throw_exception_if_processing_interrupted()
    if (not isinstance(track, dict) or track.get("orig_size") != (h, w)
            or track.get("n_frames") != end-first):
        raise ValueError(f"{tag}: tracker frame count/dimensions changed")
    packed = track.get("packed_masks")
    if packed is not None and (not isinstance(packed, torch.Tensor) or packed.ndim != 4
            or packed.dtype != torch.uint8 or packed.shape[0] != end-first
            or packed.shape[1] > max_objects or not 0 < packed.shape[2] <= 1008
            or not 0 < packed.shape[3] <= 126):
        raise ValueError(f"{tag}: invalid packed tracker shape")
    return track


class SAM3ShotMask:
    @classmethod
    def INPUT_TYPES(cls):
        return {"required": {
            "images": ("IMAGE",),
            "model": ("MODEL",),
            "conditioning": ("CONDITIONING",),
            "detection_threshold": ("FLOAT", {"default": 0.5, "min": 0.0, "max": 1.0}),
            "max_objects": ("INT", {"default": 8, "min": 1, "max": 64}),
            "detect_interval": ("INT", {"default": 1, "min": 1, "max": 2147483647}),
            "scene_threshold": ("FLOAT", {"default": 0.3, "min": 5e-324, "max": 1.0}),
        }}
    RETURN_TYPES = ("MASK",)
    FUNCTION = "mask"
    CATEGORY = "DEAS/internal"

    def mask(self, images, model, conditioning, detection_threshold, max_objects,
             detect_interval, scene_threshold):
        import torch
        import comfy.model_management as mm
        from comfy_extras.nodes_sam3 import SAM3_TrackToMask

        if (isinstance(scene_threshold, bool) or not isinstance(scene_threshold, (int, float))
                or not math.isfinite(scene_threshold) or not 0 < scene_threshold <= 1):
            raise ValueError("SAM3_SHOT_MASK: scene_threshold must be finite in (0,1]")
        boundaries = shot_boundaries(images, scene_threshold, "SAM3_SHOT_MASK")
        n, h, w, _ = images.shape
        mm.throw_exception_if_processing_interrupted()
        masks = torch.empty((n, h, w), dtype=torch.float32, device="cpu")
        for shot, (first, end) in enumerate(zip(boundaries, boundaries[1:]), 1):
            mm.throw_exception_if_processing_interrupted()
            _log.info("DEAS_SAM3ShotMask shot=%d/%d window_relative_frames_zero_based_half_open=[%d,%d)", shot, len(boundaries)-1, first, end)
            track = track_shot(images, first, end, model, conditioning, detection_threshold,
                               max_objects, detect_interval, "SAM3_SHOT_MASK")
            packed = track.get("packed_masks")
            union = SAM3_TrackToMask.execute(track_data=track, object_indices="").result[0]
            if (not isinstance(union, torch.Tensor) or tuple(union.shape) != (end-first, h, w)
                    or not union.is_floating_point()):
                raise ValueError("SAM3_SHOT_MASK: union frame count/dimensions changed")
            for frame in range(end-first):
                for y in range(0, h, 128):
                    for x in range(0, w, 128):
                        mm.throw_exception_if_processing_interrupted()
                        tile = union[frame, y:y+128, x:x+128]
                        if not torch.isfinite(tile).all().item() or tile.min().item() < 0 or tile.max().item() > 1:
                            raise ValueError("SAM3_SHOT_MASK: union values must be finite in [0,1]")
                        masks[first+frame, y:y+128, x:x+128].copy_(tile)
            del union, track, packed
        mm.throw_exception_if_processing_interrupted()
        return (masks,)


H3_FPS = 24
# Square crop canvas on H3's 32-pixel grid at its 768 short edge (core nodes_minimax_h3 BASE_SHORT_EDGE).
H3_CANVAS = 768


# Strength by face size (as the H3-FaceRefine reference's per-frame denoise): a small face has no
# detail to keep and gets the full strength, a large face keeps its own detail and gets a share of
# it; linear between the two heights (source pixels). Here per tracked face and shot.
FACE_PX_SMALL = 30
FACE_PX_LARGE = 120
LARGE_FACE_SCALE = 0.35
# Frames the paste mask is averaged over, so its edge does not shimmer from frame to frame.
MASK_SMOOTH = 5


def face_scale(height):
    """Share of the refine strength a face of this height (source px) gets."""
    if height <= FACE_PX_SMALL:
        return 1.0
    if height >= FACE_PX_LARGE:
        return LARGE_FACE_SCALE
    return 1.0 + (LARGE_FACE_SCALE - 1.0) * (height - FACE_PX_SMALL) / (FACE_PX_LARGE - FACE_PX_SMALL)


def face_heights(mask):
    """Per-frame extent (px) of a bool [m,H,W] track mask, only frames where it is present."""
    rows = mask.any(dim=2)
    return [int(r.nonzero()[-1]) - int(r.nonzero()[0]) + 1 for r in rows if r.any()]


def refine_sigmas(guider, scheduler, steps, denoise):
    """Core BasicScheduler(steps', denoise) on the guider's model: a steps'/denoise-long full
    schedule, its lowest steps'+1 sigmas. steps' = the generation's steps times the denoise, at
    least 2, so a refine costs what the old split of the generation schedule cost; unlike a split
    the strength is continuous, so a lower strength really starts at a lower sigma."""
    import comfy.samplers
    executed = max(2, math.ceil(steps * denoise - 1e-9))
    total = int(executed / denoise)
    sampling = guider.model_patcher.get_model_object("model_sampling")
    return comfy.samplers.calculate_sigmas(sampling, scheduler, total).cpu()[-(executed + 1):]


def colour_matched(refined, original, mask, boxes, side, amount):
    """Refined crops with the per-channel mean/std of the face they replace (over the whole shot,
    so the correction itself cannot flicker); amount 0 keeps them, 1 matches fully."""
    import torch
    if amount <= 0:
        return refined
    sums = torch.zeros(4, 3, dtype=torch.float64)
    count = 0
    for f, (t, l) in enumerate(boxes):
        m = mask[f, t:t + side, l:l + side]
        if not m.any():
            continue
        o, r = original[f, t:t + side, l:l + side][m].double(), refined[f][m].double()
        sums += torch.stack([o.sum(0), (o * o).sum(0), r.sum(0), (r * r).sum(0)])
        count += o.shape[0]
    if count < 2:
        return refined
    mo, mr = sums[0] / count, sums[2] / count
    so = (sums[1] / count - mo * mo).clamp(min=0).sqrt()
    sr = (sums[3] / count - mr * mr).clamp(min=0).sqrt()
    scale = torch.where(sr > 1e-6, (so / sr.clamp(min=1e-6)).clamp(0.5, 2.0), torch.ones_like(sr))
    matched = (refined - mr.float()) * scale.float() + mo.float()
    return (refined + (matched - refined) * amount).clamp(0, 1)


def face_height(mask):
    """Tallest per-frame extent of a bool [m,H,W] track mask, in pixels (0 when never present)."""
    rows = mask.any(dim=2)
    return max((int(r.nonzero()[-1]) - int(r.nonzero()[0]) + 1 for r in rows if r.any()), default=0)


def crop_box(mask, crop_factor, smooth=9):
    """Square crop of one tracked object over one shot; mask is bool [m,H,W].

    Returns (tops, lefts, side, present) with one top/left per frame. A face that stays inside a
    face-sized square keeps one static box; a face that travels further gets a box of the same
    face-scaled side that follows its centre, smoothed over `smooth` frames (a jittering crop would
    read as camera shake to H3) and held at the last/next seen position where the track drops out.
    """
    import torch
    m, height, width = mask.shape
    rows, cols = mask.any(dim=2), mask.any(dim=1)
    present = rows.any(dim=1)
    if not present.any():
        return None
    ys, xs = torch.nonzero(rows.any(dim=0)).flatten(), torch.nonzero(cols.any(dim=0)).flatten()
    y0, y1, x0, x1 = int(ys[0]), int(ys[-1]) + 1, int(xs[0]), int(xs[-1]) + 1
    # Context scales with the tallest per-frame face, as the reference's crop_factor does.
    face = face_height(mask)
    widest = max(int(c.nonzero()[-1]) - int(c.nonzero()[0]) + 1 for c in cols[present])
    side = min(max(round(face * crop_factor), widest), height, width)
    if max(y1 - y0, x1 - x0) <= side:
        top = min(max((y0 + y1) // 2 - side // 2, 0), height - side)
        left = min(max((x0 + x1) // 2 - side // 2, 0), width - side)
        return [top] * m, [left] * m, side, present
    seen = present.nonzero().flatten().tolist()
    centres, extents = {}, {}
    for f in seen:
        r, c = rows[f].nonzero().flatten(), cols[f].nonzero().flatten()
        extents[f] = (int(r[0]), int(r[-1]) + 1, int(c[0]), int(c[-1]) + 1)
        centres[f] = ((extents[f][0] + extents[f][1]) / 2, (extents[f][2] + extents[f][3]) / 2)
    track = torch.tensor([centres[min(seen, key=lambda s: (abs(s - f), s))] for f in range(m)])
    k = min(smooth, m) | 1
    padded = torch.cat([track[:1].expand(k // 2, 2), track, track[-1:].expand(k // 2, 2)])
    track = padded.unfold(0, k, 1).mean(dim=-1)
    tops, lefts = [], []
    for f, (cy, cx) in enumerate(track.tolist()):
        top, left = round(cy - side / 2), round(cx - side / 2)
        if f in extents:  # smoothing lags at fast turns: never let the face leave its crop
            fy0, fy1, fx0, fx1 = extents[f]
            top, left = min(max(top, fy1 - side), fy0), min(max(left, fx1 - side), fx0)
        tops.append(min(max(top, 0), height - side))
        lefts.append(min(max(left, 0), width - side))
    return tops, lefts, side, present


# Pieces of a tracked mask smaller than this share of its largest piece in the same frame are specks.
# On 34 faces of nine clips the tracker's stray pixels were at most 0.1 % of the face; dropping
# everything below 1 % took at most 0.2 % of a track's area and left no box stretched by one.
SPECK_SHARE = 0.01


def drop_specks(track):
    """The track without stray mask pixels. A single one far from the face stretches its box across the
    picture: the refinement's crop then covers the whole frame, and the face in it is hardly enlarged."""
    import numpy as np
    import torch
    from scipy import ndimage
    packed = track.get("packed_masks")
    if packed is None:
        return track
    cleaned = packed.cpu().numpy().copy()
    for frame in cleaned.reshape(-1, *cleaned.shape[2:]):
        rows, cols = np.flatnonzero(frame.any(axis=1)), np.flatnonzero(frame.any(axis=0))
        if not len(rows):
            continue
        part = frame[rows[0]:rows[-1] + 1, cols[0]:cols[-1] + 1]
        # Touching corners count as connected.
        labels, count = ndimage.label(np.unpackbits(part, axis=1, bitorder="little"), np.ones((3, 3)))
        if count < 2:
            continue
        sizes = np.bincount(labels.ravel())
        sizes[0] = 0
        keep = sizes >= max(1, SPECK_SHARE * sizes.max())
        part[:] = np.packbits(keep[labels], axis=1, bitorder="little")
    return {**track, "packed_masks": torch.from_numpy(cleaned).to(packed.device)}


def track_boxes(track):
    """Per tracked object its box (left, top, right, bottom) in source pixels per frame, None where
    absent. Read from the tracker's bit-packed low-resolution masks, so finding, skipping or drawing
    a face never needs its full-size mask."""
    import torch
    packed = track.get("packed_masks")
    if packed is None:
        return []
    height, width = track["orig_size"]
    grid_h, grid_w = packed.shape[2], packed.shape[3] * 8
    rows = packed.any(dim=3)
    # [m, objects, byte columns] per bit, interleaved to one column per mask pixel (bit 0 first).
    cols = torch.stack([((packed >> bit) & 1).any(dim=2) for bit in range(8)], dim=-1).flatten(2)
    boxes = []
    for obj in range(packed.shape[1]):
        frames = []
        for f in range(packed.shape[0]):
            r = rows[f, obj].nonzero().flatten()
            if not len(r):
                frames.append(None)
                continue
            c = cols[f, obj].nonzero().flatten()
            frames.append((int(c[0]) * width / grid_w, int(r[0]) * height / grid_h,
                           (int(c[-1]) + 1) * width / grid_w, (int(r[-1]) + 1) * height / grid_h))
        boxes.append(frames)
    return boxes


def box_heights(boxes):
    return [round(b[3] - b[1]) for b in boxes if b is not None]


def box_overlap(a, b):
    """Intersection over union of two (left, top, right, bottom) boxes."""
    w, h = min(a[2], b[2]) - max(a[0], b[0]), min(a[3], b[3]) - max(a[1], b[1])
    if w <= 0 or h <= 0:
        return 0.0
    both = w * h
    return both / ((a[2] - a[0]) * (a[3] - a[1]) + (b[2] - b[0]) * (b[3] - b[1]) - both)


# A tracked face is the one that was unticked when their boxes agree this much on average, over at
# least this share of the frames it is seen in.
SKIP_OVERLAP = 0.4
SKIP_SHARE = 0.25


def parse_skip(text):
    """Faces and frame ranges the user unticked in the preview: {"shots": [[first, end], ...],
    "tracks": [[[frame, left, top, right, bottom], ...], ...]} in frames of the whole source."""
    import json
    if not text:
        return None
    try:
        data = json.loads(text)
        if not isinstance(data, dict) or not set(data) <= {"shots", "tracks"}:
            raise ValueError("unknown fields")

        def row(values, length):
            if (not isinstance(values, list) or len(values) != length
                    or any(isinstance(v, bool) or not isinstance(v, (int, float)) or not math.isfinite(v) for v in values)):
                raise ValueError("finite numbers expected")
            return tuple(values)
        shots = [row(shot, 2) for shot in data.get("shots", [])]
        tracks = [sorted(row(box, 5) for box in track) for track in data.get("tracks", [])]
        if any(end <= first for first, end in shots) or any(not track for track in tracks):
            raise ValueError("empty range or face")
    except (ValueError, TypeError) as error:
        raise ValueError(f"DEAS_H3_FACE_REFINE: invalid skip selection: {error}") from error
    return {"shots": shots, "tracks": tracks} if shots or tracks else None


def skipped_shot(skip, first, end):
    """Most of [first, end) lies in shots the user left out."""
    covered = sum(max(0, min(end, b) - max(first, a)) for a, b in skip["shots"])
    return covered * 2 > end - first


def box_at(track, frame):
    """Box of a sampled track at a frame, linear between its samples; None outside them."""
    before = after = None
    for sample in track:
        if sample[0] <= frame:
            before = sample
        if sample[0] >= frame:
            after = sample
            break
    if before is None or after is None:
        return None
    share = 0.0 if after[0] == before[0] else (frame - before[0]) / (after[0] - before[0])
    return tuple(a + (b - a) * share for a, b in zip(before[1:], after[1:]))


def skipped_face(skip, boxes, first):
    """Whether these per-frame boxes (frame `first` onwards) follow a face the user left out."""
    seen = [(first + f, box) for f, box in enumerate(boxes) if box is not None]
    for track in skip["tracks"]:
        shared = [box_overlap(box, other) for frame, box in seen if (other := box_at(track, frame)) is not None]
        if shared and len(shared) >= SKIP_SHARE * len(seen) and sum(shared) / len(shared) >= SKIP_OVERLAP:
            return True
    return False


def feather_mask(mask, radius):
    """Grow then soften a [m,h,w] mask by radius pixels so the stitch has no hard seam."""
    import torch.nn.functional as F
    out = mask[:, None].float()
    if radius > 0:
        k = 2 * radius + 1
        out = F.max_pool2d(out, k, stride=1, padding=radius)
        out = F.avg_pool2d(out, k, stride=1, padding=radius, count_include_pad=False)
    return out[:, 0].clamp(0, 1)


def shot_audio(audio, first, end, frames):
    """Soundtrack of frames [first,end), silent-padded to the H3 clip's frame count."""
    import torch.nn.functional as F
    wave, rate = audio["waveform"], audio["sample_rate"]
    a, b, total = (round(n * rate / H3_FPS) for n in (first, end, first + frames))
    clip = wave[..., a:min(b, wave.shape[-1])]
    return {"waveform": F.pad(clip, (0, max(0, total - a - clip.shape[-1])))[..., :total - a], "sample_rate": rate}


def check_refine(fps, crop_factor, feather, audio, audio_vae, subjects, still_image, frames):
    """Refinement arguments, checked before any tracking or inference."""
    if float(fps) != H3_FPS:
        raise ValueError(f"DEAS_H3_FACE_REFINE: MiniMax H3 refines 24 fps video only; source is {fps} fps")
    if not math.isfinite(crop_factor) or crop_factor < 1.2 or isinstance(feather, bool) or not isinstance(feather, int) or not 0 <= feather <= 256:
        raise ValueError("DEAS_H3_FACE_REFINE: crop_factor >= 1.2 and feather 0..256 required")
    if audio is not None and audio_vae is None:
        raise ValueError("DEAS_H3_FACE_REFINE: audio needs the audio_vae input")
    if subjects not in ("all", "primary"):
        raise ValueError("DEAS_H3_FACE_REFINE: subjects must be 'all' or 'primary'")
    if not isinstance(still_image, bool) or (still_image and (frames != 1 or audio is not None)):
        raise ValueError("DEAS_H3_FACE_REFINE: still_image requires exactly one image without audio")


def check_strength(strength, steps, scheduler, colour_match):
    """Strength/schedule/colour arguments, checked before any tracking or inference."""
    numbers = (strength, colour_match)
    if (any(isinstance(v, bool) or not isinstance(v, (int, float)) or not math.isfinite(v) for v in numbers)
            or not 0 <= strength <= 1 or not 0 <= colour_match <= 1
            or isinstance(steps, bool) or not isinstance(steps, int) or not 0 <= steps <= 200
            or (strength > 0 and steps < 1) or not isinstance(scheduler, str) or not scheduler):
        raise ValueError("DEAS_H3_FACE_REFINE: strength 0..1 (with steps >= 1), a scheduler name and colour_match 0..1 required")


def refine_frames(images, offset, sam_model, sam_conditioning, detection_threshold, max_objects,
                  detect_interval, scene_threshold, noise, guider, sampler, sigmas, vae, crop_factor,
                  feather, audio=None, audio_vae=None, min_face=0, subjects="all", still_image=False,
                  strength=0.0, steps=0, scheduler="simple", colour_match=1.0, skip=None, owned=False):
    """`images` with refined faces, frames [offset, offset+n) of `audio`'s timeline (validated inputs).

    The input stays untouched unless it is `owned` by the caller; without a refined face it is returned
    as it is, so a full copy exists only when something changed, and only after all sampling.
    """
    patches = face_patches(images, offset, sam_model, sam_conditioning, detection_threshold, max_objects,
                           detect_interval, scene_threshold, noise, guider, sampler, sigmas, vae, crop_factor,
                           feather, audio, audio_vae, min_face, subjects, still_image, strength, steps,
                           scheduler, colour_match, skip)
    if not patches:
        return images
    out = images if owned else images.clone()
    for f in range(len(out)):
        paste_faces(out[f], patches, f)
    return out


def paste_faces(frame, patches, index):
    """Blend the refined faces of frame `index` into it, in place."""
    for first, boxes, refined, alpha in patches:
        if first <= index < first + len(boxes):
            f = index - first
            (t, l), side = boxes[f], refined.shape[1]
            region = frame[t:t + side, l:l + side]
            frame[t:t + side, l:l + side] = region * (1 - alpha[f]) + refined[f] * alpha[f]


def face_patches(images, offset, sam_model, sam_conditioning, detection_threshold, max_objects,
                 detect_interval, scene_threshold, noise, guider, sampler, sigmas, vae, crop_factor,
                 feather, audio=None, audio_vae=None, min_face=0, subjects="all", still_image=False,
                 strength=0.0, steps=0, scheduler="simple", colour_match=1.0, skip=None):
    """Refined faces of `images` as (first frame, (top, left) per frame, crops, blend masks), in paste
    order. Only the crops are held, never a second copy of the frames.

    strength > 0 builds each face's own schedule (refine_sigmas, scaled by face_scale) and ignores
    `sigmas`; strength 0 samples the given `sigmas` as they are (older graphs)."""
    import statistics
    import torch
    import comfy.utils
    import comfy.nested_tensor
    import comfy.model_management as mm
    from comfy_extras.nodes_sam3 import SAM3_TrackToMask
    from comfy_extras.nodes_custom_sampler import SamplerCustomAdvanced
    from comfy_extras.nodes_minimax_h3 import temporal_shape, _encode_ref_audio
    boundaries = shot_boundaries(images, scene_threshold or None, "DEAS_H3_FACE_REFINE")
    patches = []
    for first, end in zip(boundaries, boundaries[1:]):
        mm.throw_exception_if_processing_interrupted()
        if end - first < 5 and not still_image:
            _log.info("DEAS_H3FaceRefine shot=[%d,%d) skipped: shorter than H3's 5-frame minimum", first, end)
            continue
        if skip and skipped_shot(skip, offset + first, offset + end):
            _log.info("DEAS_H3FaceRefine shot=[%d,%d) skipped: left out in the face preview", first, end)
            continue
        track = drop_specks(track_shot(images, first, end, sam_model, sam_conditioning, detection_threshold,
                                       max_objects, detect_interval, "DEAS_H3_FACE_REFINE"))
        packed = track.get("packed_masks")
        boxes_of = track_boxes(track)
        objects = []
        for obj, boxes in enumerate(boxes_of):
            tallest = max(box_heights(boxes), default=0)
            if skip and skipped_face(skip, boxes, offset + first):
                _log.info("DEAS_H3FaceRefine shot=[%d,%d) object=%d skipped: left out in the face preview", first, end, obj)
            elif tallest < max(1, min_face):
                if tallest:
                    _log.info("DEAS_H3FaceRefine shot=[%d,%d) object=%d skipped: face %d px < minimum %d px",
                              first, end, obj, tallest, min_face)
            else:
                objects.append(obj)
        if subjects == "primary" and len(objects) > 1:
            # Set bits of the bit-packed tracker masks = mask area per object; argmax keeps the lower index on ties.
            area = sum(((packed >> b) & 1).sum(dim=(0, 2, 3), dtype=torch.int64) for b in range(8))
            objects = [max(objects, key=lambda obj: (int(area[obj]), -obj))]
            _log.info("DEAS_H3FaceRefine shot=[%d,%d) subjects=primary object=%d of %d", first, end, objects[0], len(area))
        for obj in objects:
            mm.throw_exception_if_processing_interrupted()
            mask = SAM3_TrackToMask.execute(track_data=track, object_indices=str(obj)).result[0].cpu() > 0.5
            box = crop_box(mask, crop_factor)
            if box is None:
                continue
            tops, lefts, side, present = box
            count = end - first
            face_sigmas = sigmas
            if strength > 0:
                height = statistics.median(face_heights(mask))
                denoise = strength * face_scale(height)
                face_sigmas = refine_sigmas(guider, scheduler, steps, denoise)
                _log.info("DEAS_H3FaceRefine shot=[%d,%d) object=%d face=%dpx strength=%.3f steps=%d start_sigma=%.3f",
                          first, end, obj, height, denoise, len(face_sigmas) - 1, float(face_sigmas[0]))
            length, latent_t, audio_t = temporal_shape(count)
            moving = len(set(tops)) > 1 or len(set(lefts)) > 1
            _log.info("DEAS_H3FaceRefine shot=[%d,%d) object=%d crop=(top=%d,left=%d,side=%d%s) canvas=%d h3_frames=%d present=%d",
                      first, end, obj, tops[0], lefts[0], side, ", moving" if moving else "", H3_CANVAS, length,
                      int(present.sum()))
            crop = torch.stack([images[first + f, t:t + side, l:l + side] for f, (t, l) in enumerate(zip(tops, lefts))])
            # Explicit tail padding to H3's 17k+5 grid; padded frames are discarded after decode.
            crop = torch.cat([crop, crop[-1:].expand(length - count, -1, -1, -1)]) if length > count else crop
            crop = comfy.utils.common_upscale(crop.movedim(-1, 1), H3_CANVAS, H3_CANVAS, "lanczos", "disabled").movedim(1, -1)
            video = vae.encode(crop)
            if video.ndim != 5 or video.shape[2] != latent_t:
                raise ValueError(f"DEAS_H3_FACE_REFINE: video latent {tuple(video.shape)} does not match {latent_t} H3 latent frames")
            if audio is None:
                sound = torch.zeros([1, 32, 2, audio_t])
            else:
                sound, _ = _encode_ref_audio(audio_vae, shot_audio(audio, offset + first, offset + end, length))
                # The silent-padded tail can round one latent step differently; never more.
                if abs(sound.shape[-1] - audio_t) > 1:
                    raise ValueError(f"DEAS_H3_FACE_REFINE: audio latent {sound.shape[-1]} differs from {audio_t}")
                sound = torch.nn.functional.pad(sound, (0, max(0, audio_t - sound.shape[-1])))[..., :audio_t]
            video, sound = video.to(mm.intermediate_device()), sound.to(mm.intermediate_device())
            latent = {"samples": comfy.nested_tensor.NestedTensor((video, sound)),
                      "noise_mask": comfy.nested_tensor.NestedTensor((torch.ones_like(video), torch.zeros_like(sound)))}
            sampled = SamplerCustomAdvanced.execute(noise=noise, guider=guider, sampler=sampler,
                                                    sigmas=face_sigmas, latent_image=latent).result[0]["samples"]
            mm.throw_exception_if_processing_interrupted()
            refined = vae.decode(sampled.unbind()[0] if sampled.is_nested else sampled)
            refined = refined.reshape(-1, *refined.shape[-3:])[:count].float().cpu()
            if refined.shape[0] != count:
                raise ValueError("DEAS_H3_FACE_REFINE: decoded frame count differs from the shot")
            refined = comfy.utils.common_upscale(refined.movedim(-1, 1), side, side, "bicubic", "disabled").movedim(1, -1).clamp(0, 1)
            boxes = list(zip(tops, lefts))
            refined = colour_matched(refined, images[first:end], mask, boxes, side, colour_match)
            reach = MASK_SMOOTH // 2
            # The tracked face of the neighbouring frames, seen through each frame's box.
            alpha = torch.stack([feather_mask(mask[max(0, f - reach):min(count, f + reach + 1), t:t + side, l:l + side],
                                              feather).mean(dim=0)[..., None] for f, (t, l) in enumerate(boxes)])
            patches.append((first, boxes, refined, alpha))
            del crop, video, sound, latent, sampled, refined, alpha
        del track, packed
    mm.throw_exception_if_processing_interrupted()
    return patches


class H3FaceRefine:
    """Per shot and tracked face: square crop -> H3 partial denoise at 768 -> stitch back.

    Sampling uses the graph's own noise/guider/sampler/sigmas, so model loading, sigma shift
    and the denoise split stay house graph nodes; the source soundtrack is held (audio noise
    mask 0) so lip motion stays bound to it, and only the stitched video is returned.
    """
    @classmethod
    def INPUT_TYPES(cls):
        return {"required": {
            "images": ("IMAGE",),
            "fps": ("FLOAT", {"default": 24.0, "min": 0.0, "max": 1000.0}),
            "sam_model": ("MODEL",),
            "sam_conditioning": ("CONDITIONING",),
            "detection_threshold": ("FLOAT", {"default": 0.5, "min": 0.0, "max": 1.0}),
            "max_objects": ("INT", {"default": 4, "min": 1, "max": 64}),
            "detect_interval": ("INT", {"default": 1, "min": 1, "max": 2147483647}),
            # 0 disables cut detection: the whole window is one shot.
            "scene_threshold": ("FLOAT", {"default": 0.0, "min": 0.0, "max": 1.0}),
            "noise": ("NOISE",),
            "guider": ("GUIDER",),
            "sampler": ("SAMPLER",),
            "sigmas": ("SIGMAS",),
            "vae": ("VAE",),
            "crop_factor": ("FLOAT", {"default": 2.5, "min": 1.2, "max": 8.0}),
            "feather": ("INT", {"default": 6, "min": 0, "max": 256}),
        }, "optional": {
            "audio": ("AUDIO",),
            "audio_vae": ("VAE",),
            # Faces never taller than this many pixels keep their original pixels (0 = refine all):
            # a tiny face upscaled to the 768 canvas costs a full H3 pass for little detail.
            "min_face": ("INT", {"default": 0, "min": 0, "max": 4096}),
            # primary = per shot only the tracked object with the largest mask area (the main subject).
            "subjects": (["all", "primary"], {"default": "all"}),
            "still_image": ("BOOLEAN", {"default": False}),
            # > 0: share of a full schedule (BasicScheduler denoise), scaled down for large faces;
            # 0 samples `sigmas` unchanged (graphs from before this input).
            "strength": ("FLOAT", {"default": 0.0, "min": 0.0, "max": 1.0, "step": 0.01}),
            "steps": ("INT", {"default": 0, "min": 0, "max": 200}),
            "scheduler": ("STRING", {"default": "simple"}),
            # Per-channel mean/std of the refined face matched to the face it replaces.
            "colour_match": ("FLOAT", {"default": 1.0, "min": 0.0, "max": 1.0, "step": 0.05}),
        }}
    RETURN_TYPES = ("IMAGE",)
    FUNCTION = "refine"
    CATEGORY = "DEAS/internal"

    def refine(self, images, fps, sam_model, sam_conditioning, detection_threshold, max_objects,
               detect_interval, scene_threshold, noise, guider, sampler, sigmas, vae, crop_factor,
               feather, audio=None, audio_vae=None, min_face=0, subjects="all", still_image=False,
               strength=0.0, steps=0, scheduler="simple", colour_match=1.0):
        check_refine(fps, crop_factor, feather, audio, audio_vae, subjects, still_image, len(images))
        check_strength(strength, steps, scheduler, colour_match)
        return (refine_frames(images, 0, sam_model, sam_conditioning, detection_threshold, max_objects,
                              detect_interval, scene_threshold, noise, guider, sampler, sigmas, vae,
                              crop_factor, feather, audio, audio_vae, min_face, subjects, still_image,
                              strength, steps, scheduler, colour_match),)


# Chunked standalone refinement: a video of any length is read, analysed and refined in frame
# windows that each fit the host-memory budget, and encoded while it is produced, so neither the
# source nor the result ever exists as one full-length frame tensor.
STREAM_WINDOW_CAP = 241  # 10 s at 24 fps; also bounds the length of one H3 face pass
STREAM_OVERLAP = 12  # 0.5 s refined by both neighbouring windows, then crossfaded
# Share of window_plan's admission budget a window may plan for: the rest covers the crossfade
# tail, encoder queues, endpoint frames and the soundtrack.
STREAM_BUDGET_SHARE = 0.5


def stream_window_frames(width, height, max_objects, available, cap=STREAM_WINDOW_CAP):
    """Largest window (frames, <= cap) whose window_plan estimate fits the stream budget."""
    budget = available * BUDGET_SHARE * STREAM_BUDGET_SHARE
    fixed = window_estimate(width, height, 0, max_objects)
    per_frame = window_estimate(width, height, 1, max_objects) - fixed
    return max(0, min(cap, int((budget - fixed) // per_frame)))


def stream_windows(total, length, overlap):
    """Half-open windows covering [0, total) in order; neighbours share at least `overlap` frames.

    Windows are equally long (<= length) so none is a short leftover: every window gives H3 and
    the tracker the same context.
    """
    if total <= 0 or length <= 0 or overlap < 0:
        raise ValueError("stream windows need positive frames and length")
    if total <= length:
        return [(0, total)]
    if length <= overlap:
        raise ValueError("stream window must be longer than its overlap")
    count = math.ceil((total - overlap) / (length - overlap))
    size = math.ceil((total + (count - 1) * overlap) / count)
    starts = [k * (size - overlap) for k in range(count - 1)] + [total - size]
    return [(start, start + size) for start in starts]


def window_audio(path, start, duration, interrupt):
    """The soundtrack Core's LoadVideo returns for [start, start+duration), decoded on its own.

    Core interleaves audio with video, so its own decode runs over the window; each frame is
    dropped as soon as it is produced, so this holds one frame plus the audio.
    """
    import av
    import numpy as np
    import torch
    from comfy_api.latest import InputImpl
    from comfy_api.latest._input_impl import video_types

    class Discard:
        def append(self, frame):
            pass

    source = InputImpl.VideoFromFile(path, start_time=start, duration=duration)
    frames = []
    with av.open(path, mode="r") as container:
        stream = video_types.last_decodable_audio_stream(container)
        if stream is None:
            return None
        rate = int(stream.sample_rate) if stream.sample_rate else 1
        video_stream = source._get_first_video_stream(container)
        for _ in source._decode_frames(container, video_stream, stream, frames, Discard()):
            interrupt()
    if not frames:
        return None
    data = np.concatenate(frames, axis=1)
    if duration:
        data = data[..., :int(duration * rate)]
    return {"waveform": torch.from_numpy(data).unsqueeze(0), "sample_rate": rate}


_STREAM_CACHE = None


def _stream_module():
    """The installed DEAS streaming export next to this file (Comfy loads both as custom nodes)."""
    import importlib.util
    global _STREAM_CACHE
    cached = _STREAM_CACHE
    if cached is not None and hasattr(cached, "publish"):
        return cached
    here = Path(__file__).resolve()
    for name in ("deas_h3_stream_video.py", "h3_stream_video.py"):
        path = here.with_name(name)
        wanted = os.path.normcase(str(path))
        # normcase+abspath rather than Path.resolve(): resolve() touches the filesystem for every
        # sys.modules entry, and /object_info runs this scan for each stream-save class.
        for module in tuple(sys.modules.values()):
            loaded = getattr(module, "__file__", None)
            # basename first: abspath is a filesystem query on Windows and a torch environment
            # keeps ~5000 entries in sys.modules, so resolving every entry cost ~0.4 s per class.
            if not loaded or os.path.basename(loaded) != name:
                continue
            if os.path.normcase(os.path.abspath(loaded)) == wanted and hasattr(module, "publish"):
                _STREAM_CACHE = module
                return module
        if path.is_file():
            spec = importlib.util.spec_from_file_location("deas_face_refine_stream_export", path)
            module = importlib.util.module_from_spec(spec)
            spec.loader.exec_module(module)
            _STREAM_CACHE = module
            return module
    raise RuntimeError("DEAS streaming video export is not installed; Backend restart reinstalls it")


def _saver_schema():
    import copy
    schema = copy.deepcopy(_stream_module()._pack().DaSiWa_EnhancedVideoCombine.INPUT_TYPES())
    for name in ("images", "pingpong", "pass_frames", "frame_rate"):
        schema["required"].pop(name)
    schema["optional"].pop("audio", None)
    schema["optional"]["exact_size"] = ("STRING", {"default": ""})
    return schema


def _publish(stream, house, decode, shape, audio, depth, rate, saver, check, tag, working_memory=0):
    """The house saver's encoding of a frame-by-frame decode, with this node's own saver inputs."""
    return stream.publish(decode, shape, audio, depth, house=house, codec=saver["codec"],
                          container=saver["container"], frame_rate=float(rate), quality=saver["quality"],
                          save_metadata=saver["save_metadata"], filename_prefix=saver["filename_prefix"],
                          save_output=saver["save_output"], crop_to_audio=saver.get("crop_to_audio", False),
                          audio_codec=saver.get("audio_codec", "Auto"), audio_bitrate=saver.get("audio_bitrate", "192k"),
                          save_first_frame=saver.get("save_first_frame", False),
                          save_last_frame=saver.get("save_last_frame", False), seed=saver.get("seed"),
                          prompt=saver.get("prompt"), extra_pnginfo=saver.get("extra_pnginfo"),
                          interrupt=check, log_tag=tag, working_memory=working_memory,
                          exact_size=saver.get("exact_size", ""))


def refine_windows(width, height, total, max_objects, tag):
    """Frame windows of a refinement (and of its preview, which must see the same shots and faces)."""
    length = stream_window_frames(width, height, max_objects, available_memory())
    # A refine window must hold both crossfades plus H3's 5-frame minimum shot.
    least = min(total, 2 * STREAM_OVERLAP + 5)
    if length < least:
        raise MemoryError(f"{tag}: not enough free RAM for even a {least}-frame window at {width}x{height} "
                          f"({window_estimate(width, height, least, max_objects)} bytes planned); "
                          "close other programs or lower the video resolution")
    return stream_windows(total, length, STREAM_OVERLAP)


def stream_source_save(video, start_seconds, duration_seconds, max_objects, saver, refine=None,
                       tag="DEAS_SOURCE_STREAM"):
    """Encode [start, start+duration) of a managed input video window by window; with `refine`
    (refine_frames keyword arguments) each window is face-refined first and window seams are
    crossfaded over their shared frames. Returns the house saver result."""
    import time
    import torch
    import comfy.model_management as mm
    stream = _stream_module()
    house = stream._pack()
    interrupt = mm.throw_exception_if_processing_interrupted
    probe = open_window(video, start_seconds, duration_seconds, max_objects, admit=False)
    meta = probe.source
    fps, width, height = meta["fps"], meta["width"], meta["height"]
    first = int(round(meta["start"] * fps))
    total = int(round(meta["duration"] * fps))
    if refine is not None:
        check_refine(fps, refine["crop_factor"], refine["feather"], None, None, refine["subjects"], False, total)
    overlap = STREAM_OVERLAP if refine is not None else 0
    if refine is not None:
        windows = refine_windows(width, height, total, max_objects, tag)
    else:
        length = stream_window_frames(width, height, max_objects, available_memory())
        if length < 1:
            raise MemoryError(f"{tag}: not enough free RAM for a single {width}x{height} frame; "
                              "close other programs or lower the video resolution")
        windows = stream_windows(total, length, overlap)
    _log.info("%s frames=%d windows=%d window_frames=%d overlap=%d %dx%d", tag, total, len(windows),
              windows[0][1] - windows[0][0], overlap, width, height)
    audio_value = window_audio(meta["path"], meta["start"], meta["duration"], interrupt)
    if refine is not None and audio_value is not None and refine.get("audio_vae") is None:
        raise ValueError(f"{tag}: audio needs the audio_vae input")
    audio, _ = house._audio_file(audio_value)
    shape = (1, 3, total, height, width)
    last_reclaim = 0.

    def check_export():
        nonlocal last_reclaim
        interrupt()
        now = time.monotonic()
        if saver.get("free_memory_if_needed") and now - last_reclaim >= 5:
            house._reclaim_encode_ram(height * width * 3 * 4 * 40 + (0 if audio is None else audio[0].nbytes * 2))
            last_reclaim = now

    def frames(a, b):
        part = open_window(video, float(Fraction(first + a) / fps), float(Fraction(b - a) / fps), max_objects)
        images = part.get_components().images
        if tuple(images.shape) != (b - a, height, width, 3):
            raise ValueError(f"{tag}: window [{a},{b}) decoded {tuple(images.shape)}")
        return images

    def decode(sink):
        position = 0

        def emit(frame):
            nonlocal position
            # Core decodes float planes as-is; the encoder takes finalized [0,1] pixels.
            sink[:, :, position:position + 1, :, :].copy_(
                frame.float().clamp(0, 1).permute(2, 0, 1).reshape(1, 3, 1, height, width).contiguous())
            position += 1

        tail = None
        for index, (a, b) in enumerate(windows):
            check_export()
            out = frames(a, b)
            if refine is not None:
                _log.info("%s window %d/%d frames [%d,%d)", tag, index + 1, len(windows), a, b)
                # This window was decoded for the refinement alone: no second copy of it.
                out = refine_frames(out, a, audio=audio_value, owned=True, **refine)
            done = 0
            if tail is not None:
                # The previous window refined these frames too: fade from its result to this one.
                weight = torch.arange(1, tail.shape[0] + 1, dtype=torch.float32) / (tail.shape[0] + 1)
                for j in range(tail.shape[0]):
                    emit(tail[j] * (1 - weight[j]) + out[j] * weight[j])
                done = tail.shape[0]
            following = windows[index + 1][0] if index + 1 < len(windows) else b
            for j in range(done, following - a):
                emit(out[j])
            tail = out[following - a:].clone() if index + 1 < len(windows) else None
            del out
        sink.finish()

    depth = {"8-bit": 8, "10-bit": 10}.get(saver["bit_depth"])
    if depth is None:
        # Probing pixel depth would refine everything twice: follow the source's coded depth.
        depth = 8 if saver["codec"] == "Auto" or probe.get_bit_depth() <= 8 else 10
    return _publish(stream, house, decode, shape, audio, depth, fps, saver, check_export, tag)


SAVER_KEYS = ("codec", "container", "bit_depth", "quality", "save_metadata", "filename_prefix", "save_output",
              "crop_to_audio", "audio_codec", "audio_bitrate", "log_level", "save_first_frame",
              "save_last_frame", "seed", "prompt", "extra_pnginfo", "free_memory_if_needed", "exact_size")


class SourceVideoStreamSave:
    """Original product of a chunked refinement: the source window re-encoded window by window."""
    @classmethod
    def INPUT_TYPES(cls):
        schema = _saver_schema()
        schema["required"] = {"video": ("VIDEO",),
                              "start_seconds": ("FLOAT", {"default": 0.0, "min": 0.0, "max": 1.7976931348623157e308}),
                              "duration_seconds": ("FLOAT", {"default": 0.0, "min": 0.0, "max": 1.7976931348623157e308}),
                              "max_objects": ("INT", {"default": 4, "min": 1, "max": 64}),
                              **schema["required"]}
        return schema
    RETURN_TYPES = ("IMAGE", "STRING")
    RETURN_NAMES = ("frames", "filename")
    FUNCTION = "save"
    OUTPUT_NODE = True
    CATEGORY = "DEAS/internal"

    @classmethod
    def IS_CHANGED(cls, **kwargs):
        return float("nan")

    def save(self, video, start_seconds, duration_seconds, max_objects, **saver):
        unknown = set(saver) - set(SAVER_KEYS)
        if unknown:
            raise ValueError(f"DEAS_SOURCE_STREAM: unknown inputs {sorted(unknown)}")
        return stream_source_save(video, start_seconds, duration_seconds, max_objects, saver)


REFINE_STRENGTH = ("strength", "steps", "scheduler", "colour_match")
REFINE_LAZY = ("sam_model", "sam_conditioning", "noise", "guider", "sampler", "sigmas", "vae", "audio_vae")


class H3FaceRefineStreamSave:
    """Processed product of a standalone face refinement of any length (see stream_source_save).

    The models arrive lazily after the baseline file exists, so the Original is published before
    any refinement model is loaded."""
    @classmethod
    def INPUT_TYPES(cls):
        schema = SourceVideoStreamSave.INPUT_TYPES()
        refine = H3FaceRefine.INPUT_TYPES()
        required = {**schema["required"]}
        for name, spec in refine["required"].items():
            if name in ("images", "fps", "max_objects"):
                continue
            if name in REFINE_LAZY:
                spec = (spec[0], {**(spec[1] if len(spec) > 1 else {}), "lazy": True})
            required[name] = spec
        schema["required"] = required
        schema["optional"] = {**schema["optional"],
                              "audio_vae": ("VAE", {"lazy": True}),
                              "min_face": refine["optional"]["min_face"],
                              "subjects": refine["optional"]["subjects"],
                              **{name: refine["optional"][name] for name in REFINE_STRENGTH},
                              "baseline": ("STRING", {"default": "", "forceInput": True}),
                              # Faces and shots the user left out in the preview (parse_skip).
                              "skip": ("STRING", {"default": ""})}
        return schema
    RETURN_TYPES = ("IMAGE", "STRING")
    RETURN_NAMES = ("frames", "filename")
    FUNCTION = "save"
    OUTPUT_NODE = True
    CATEGORY = "DEAS/internal"

    @classmethod
    def IS_CHANGED(cls, **kwargs):
        return float("nan")

    def check_lazy_status(self, baseline="", **kwargs):
        if baseline is None:
            return ["baseline"]
        if not isinstance(baseline, str) or (baseline and not Path(baseline).is_file()):
            raise ValueError("DEAS_FACE_REFINE_STREAM: baseline must be a completed file before refinement")
        return [name for name in REFINE_LAZY if name in kwargs and kwargs[name] is None]

    def save(self, video, start_seconds, duration_seconds, max_objects, sam_model, sam_conditioning,
             detection_threshold, detect_interval, scene_threshold, noise, guider, sampler, sigmas, vae,
             crop_factor, feather, audio_vae=None, min_face=0, subjects="all", baseline="",
             strength=0.0, steps=0, scheduler="simple", colour_match=1.0, skip="", **saver):
        self.check_lazy_status(baseline=baseline)
        check_strength(strength, steps, scheduler, colour_match)
        unknown = set(saver) - set(SAVER_KEYS)
        if unknown:
            raise ValueError(f"DEAS_FACE_REFINE_STREAM: unknown inputs {sorted(unknown)}")
        refine = {"sam_model": sam_model, "sam_conditioning": sam_conditioning,
                  "detection_threshold": detection_threshold, "max_objects": max_objects,
                  "detect_interval": detect_interval, "scene_threshold": scene_threshold, "noise": noise,
                  "guider": guider, "sampler": sampler, "sigmas": sigmas, "vae": vae,
                  "crop_factor": crop_factor, "feather": feather, "audio_vae": audio_vae,
                  "min_face": min_face, "subjects": subjects, "strength": strength, "steps": steps,
                  "scheduler": scheduler, "colour_match": colour_match, "skip": parse_skip(skip)}
        return stream_source_save(video, start_seconds, duration_seconds, max_objects, saver, refine,
                                  tag="DEAS_FACE_REFINE_STREAM")


REFINE_TAG = "DEAS_FACE_REFINE_SAVE"
REFINE_SAVE_LAZY = ("images", "audio", *REFINE_LAZY)


class H3FaceRefineSave:
    """Processed product of a generation's face refinement when nothing else follows it: the faces are
    refined on the decoded frames and blended in one frame at a time on the way into the encoder, so
    the refined video never exists as a second full-length frame tensor."""
    @classmethod
    def INPUT_TYPES(cls):
        import copy
        schema = _saver_schema()
        refine = H3FaceRefine.INPUT_TYPES()

        def spec(name, value):
            return (value[0], {**(value[1] if len(value) > 1 else {}), "lazy": True}) if name in REFINE_SAVE_LAZY else value
        frame_rate = copy.deepcopy(_stream_module()._pack().DaSiWa_EnhancedVideoCombine.INPUT_TYPES()["required"]["frame_rate"])
        schema["required"] = {"frame_rate": frame_rate, "baseline": ("STRING", {"forceInput": True}),
                              **{name: spec(name, value) for name, value in refine["required"].items()},
                              **schema["required"]}
        schema["optional"] = {**schema["optional"],
                              **{name: spec(name, value) for name, value in refine["optional"].items() if name != "still_image"}}
        return schema
    RETURN_TYPES = ("IMAGE", "STRING")
    RETURN_NAMES = ("frames", "filename")
    FUNCTION = "save"
    OUTPUT_NODE = True
    CATEGORY = "DEAS/internal"

    @classmethod
    def IS_CHANGED(cls, **kwargs):
        return float("nan")

    def check_lazy_status(self, baseline=None, **kwargs):
        if baseline is None:
            return ["baseline"]
        if not isinstance(baseline, str) or (baseline and not Path(baseline).is_file()):
            raise ValueError(f"{REFINE_TAG}: baseline must be a completed file before refinement")
        return [name for name in REFINE_SAVE_LAZY if name in kwargs and kwargs[name] is None]

    def save(self, images, frame_rate, baseline, fps, sam_model, sam_conditioning, detection_threshold, max_objects,
             detect_interval, scene_threshold, noise, guider, sampler, sigmas, vae, crop_factor, feather,
             audio=None, audio_vae=None, min_face=0, subjects="all", strength=0.0, steps=0, scheduler="simple",
             colour_match=1.0, **saver):
        import comfy.model_management as mm
        self.check_lazy_status(baseline=baseline)
        unknown = set(saver) - set(SAVER_KEYS)
        if unknown:
            raise ValueError(f"{REFINE_TAG}: unknown inputs {sorted(unknown)}")
        check_refine(fps, crop_factor, feather, audio, audio_vae, subjects, False, len(images))
        check_strength(strength, steps, scheduler, colour_match)
        stream = _stream_module()
        house = stream._pack()
        # Same depth rule as the streamed post chain: the frames are unquantized floats.
        depth = {"8-bit": 8, "10-bit": 10}.get(saver["bit_depth"])
        if depth is None:
            depth = 8 if saver["codec"] == "Auto" else house.detect_bit_depth(images)
        patches = face_patches(images, 0, sam_model, sam_conditioning, detection_threshold, max_objects,
                               detect_interval, scene_threshold, noise, guider, sampler, sigmas, vae, crop_factor,
                               feather, audio, audio_vae, min_face, subjects, False, strength, steps, scheduler,
                               colour_match)
        count, height, width = images.shape[:3]
        sound, _ = house._audio_file(audio)

        def decode(sink):
            for f in range(count):
                # clamp() copies: the decoded frames belong to the Original and stay as they are.
                frame = images[f, ..., :3].float().clamp(0, 1)
                paste_faces(frame, patches, f)
                sink[:, :, f:f + 1, :, :].copy_(
                    frame.clamp(0, 1).permute(2, 0, 1).reshape(1, 3, 1, height, width).contiguous())
            sink.finish()
        return _publish(stream, house, decode, (1, 3, count, height, width), sound, depth, frame_rate, saver,
                        mm.throw_exception_if_processing_interrupted, REFINE_TAG)


PREVIEW_TAG = "DEAS_H3_FACE_PREVIEW"
PREVIEW_KEY = "deas_face_tracks"  # PNG text entry the interface reads the faces from
PREVIEW_TILE = 160
PREVIEW_SAMPLES = 3  # pictures per face: first, middle and last sighting
PREVIEW_COLUMNS = 4  # faces per row of the sheet
PREVIEW_FACES = 128
PREVIEW_STRIDE = 12  # frames between the boxes handed to the refinement, which interpolates


def join_shots(known, first, end, window_start):
    """Index of shot [first, end) in the clip's shot list, extended across overlapping windows."""
    for index, shot in enumerate(known):
        if shot[0] == first or (first == window_start and shot[0] <= first < shot[1]):
            if end > shot[1]:
                index = len(known) - 1
                known[index][1] = max(known[index][1], end)
            return index
    known.append([first, end])
    return len(known) - 1


def join_face(faces, shot, boxes, taken):
    """The face of an earlier window that these {frame: box} continue, or None."""
    best, found = 0.5, None
    for face in faces:
        if face["shot"] != shot or id(face) in taken:
            continue
        shared = [box_overlap(box, face["boxes"][frame]) for frame, box in boxes.items() if frame in face["boxes"]]
        score = sum(shared) / len(shared) if shared else 0.0
        if score > best:
            best, found = score, face
    return found


def face_tile(frame, box):
    """uint8 [TILE, TILE, 3] picture of a face with its surroundings."""
    import comfy.utils
    height, width = frame.shape[:2]
    side = min(max(16, round(2 * max(box[2] - box[0], box[3] - box[1]))), height, width)
    top = min(max(round((box[1] + box[3] - side) / 2), 0), height - side)
    left = min(max(round((box[0] + box[2] - side) / 2), 0), width - side)
    crop = frame[top:top + side, left:left + side, :3].float().movedim(-1, 0)[None]
    small = comfy.utils.common_upscale(crop, PREVIEW_TILE, PREVIEW_TILE, "area", "disabled")[0].movedim(0, -1)
    return (small.clamp(0, 1) * 255).round().byte().cpu()


def find_faces(windows, read, track):
    """(shots, faces) of a clip read in overlapping windows: `read(a, b)` gives the frames,
    `track(images)` yields (first, end, per-object boxes) per shot of them."""
    shots, faces = [], []
    for a, b in windows:
        images, taken = read(a, b), set()
        for start, end, objects in track(images):
            shot = join_shots(shots, a + start, a + end, a)
            for boxes in objects:
                seen = {a + start + f: box for f, box in enumerate(boxes) if box is not None}
                if not seen:
                    continue
                face = join_face(faces, shot, seen, taken)
                if face is None:
                    face = {"shot": shot, "boxes": {}, "tiles": {}}
                    faces.append(face)
                taken.add(id(face))
                frames = sorted(seen)
                for frame in {frames[0], frames[len(frames) // 2], frames[-1]}:
                    face["tiles"][frame] = face_tile(images[frame - a], seen[frame])
                face["boxes"].update(seen)
        del images
    return shots, faces


def face_report(face):
    """What the interface shows and hands back for one face (frames of the whole source)."""
    frames = sorted(face["boxes"])
    kept = [f for n, f in enumerate(frames) if n % PREVIEW_STRIDE == 0 or f == frames[-1]]
    heights = sorted(box_heights(face["boxes"].values()))
    return {"shot": face["shot"], "first": frames[0], "last": frames[-1], "seen": len(frames),
            "height": heights[-1], "median": heights[len(heights) // 2],
            "boxes": [[f, *(round(v, 1) for v in face["boxes"][f])] for f in kept]}


class H3FacePreview:
    """Read-only look at the faces a standalone refinement would find: same windows, shots and tracker
    settings, one row of pictures per face in a contact sheet. The face list travels in the PNG."""
    @classmethod
    def INPUT_TYPES(cls):
        refine = H3FaceRefine.INPUT_TYPES()["required"]
        return {"required": {
            "video": ("VIDEO",),
            "sam_model": ("MODEL",),
            "sam_conditioning": ("CONDITIONING",),
            **{name: refine[name] for name in ("detection_threshold", "max_objects", "detect_interval", "scene_threshold")},
            "filename_prefix": ("STRING", {"default": "DEAS/SAM3/faces"}),
        }}
    RETURN_TYPES = ()
    FUNCTION = "preview"
    OUTPUT_NODE = True
    CATEGORY = "DEAS/internal"

    @classmethod
    def IS_CHANGED(cls, **kwargs):
        return float("nan")

    def preview(self, video, sam_model, sam_conditioning, detection_threshold, max_objects, detect_interval,
                scene_threshold, filename_prefix):
        import json
        import folder_paths
        import torch
        import comfy.utils
        import comfy.model_management as mm
        from PIL import Image, ImageDraw
        from PIL.PngImagePlugin import PngInfo
        probe = open_window(video, 0, 0, max_objects, admit=False)
        meta = probe.source
        fps, total = meta["fps"], int(round(meta["duration"] * meta["fps"]))
        # The refinement's own source rules: a preview of a clip it refuses would be no help.
        check_refine(fps, 1.2, 0, None, None, "all", False, total)
        windows = refine_windows(meta["width"], meta["height"], total, max_objects, PREVIEW_TAG)
        progress = comfy.utils.ProgressBar(len(windows))

        def read(a, b):
            mm.throw_exception_if_processing_interrupted()
            _log.info("%s frames [%d,%d) of %d", PREVIEW_TAG, a, b, total)
            part = open_window(video, float(Fraction(a) / fps), float(Fraction(b - a) / fps), max_objects)
            return part.get_components().images

        def track(images):
            edges = shot_boundaries(images, scene_threshold or None, PREVIEW_TAG)
            for first, end in zip(edges, edges[1:]):
                mm.throw_exception_if_processing_interrupted()
                # Shots below H3's 5-frame minimum are never refined.
                yield first, end, [] if end - first < 5 else track_boxes(drop_specks(track_shot(
                    images, first, end, sam_model, sam_conditioning, detection_threshold, max_objects,
                    detect_interval, PREVIEW_TAG)))
            progress.update(1)

        shots, faces = find_faces(windows, read, track)
        faces.sort(key=lambda face: (face["shot"], min(face["boxes"]), -max(box_heights(face["boxes"].values()))))
        found, faces = len(faces), faces[:PREVIEW_FACES]
        columns = min(PREVIEW_COLUMNS, max(1, len(faces)))
        rows = max(1, math.ceil(len(faces) / columns))
        sheet = torch.zeros(rows * PREVIEW_TILE, columns * PREVIEW_SAMPLES * PREVIEW_TILE, 3, dtype=torch.uint8)
        for n, face in enumerate(faces):
            frames = sorted(face["tiles"])
            for k, frame in enumerate((frames[0], frames[len(frames) // 2], frames[-1])):
                y, x = n // columns * PREVIEW_TILE, (n % columns * PREVIEW_SAMPLES + k) * PREVIEW_TILE
                sheet[y:y + PREVIEW_TILE, x:x + PREVIEW_TILE] = face["tiles"][frame]
        picture = Image.fromarray(sheet.numpy())
        draw = ImageDraw.Draw(picture)
        for n in range(len(faces)):
            y, x = n // columns * PREVIEW_TILE, n % columns * PREVIEW_SAMPLES * PREVIEW_TILE
            draw.rectangle((x, y, x + 9 + 7 * len(str(n + 1)), y + 15), fill=(0, 0, 0))
            draw.text((x + 5, y + 2), str(n + 1), fill=(255, 255, 255))
        info = PngInfo()
        info.add_text(PREVIEW_KEY, json.dumps({
            "version": 1, "fps": float(fps), "frames": total, "width": meta["width"], "height": meta["height"],
            "tile": PREVIEW_TILE, "samples": PREVIEW_SAMPLES, "columns": columns, "found": found,
            "shots": shots, "faces": [face_report(face) for face in faces]}, separators=(",", ":")))
        folder, name, counter, subfolder, _ = folder_paths.get_save_image_path(
            filename_prefix, folder_paths.get_output_directory(), picture.width, picture.height)
        filename = f"{name}_{counter:05}_.png"
        picture.save(os.path.join(folder, filename), pnginfo=info)
        _log.info("%s shots=%d faces=%d", PREVIEW_TAG, len(shots), found)
        return {"ui": {"images": [{"filename": filename, "subfolder": subfolder, "type": "output"}]}}


H3_MAX_FRAMES = 362  # H3's longest 17k+5 clip, 15 s at 24 fps


class H3SourceClip:
    """An existing video as an H3 baseline for a second pass: its frames held to H3's 17k+5 grid by
    repeating the last one, its soundtrack and its own frame count (to cut the padding off again)."""
    @classmethod
    def INPUT_TYPES(cls):
        return {"required": {"video": ("VIDEO",)}}
    RETURN_TYPES = ("IMAGE", "AUDIO", "INT")
    RETURN_NAMES = ("images", "audio", "frames")
    FUNCTION = "load"
    CATEGORY = "DEAS/internal"

    @classmethod
    def IS_CHANGED(cls, **kwargs):
        return float("nan")

    def load(self, video):
        import torch
        tag = "DEAS_H3_SOURCE_CLIP"
        clip = open_window(video, 0, 0, 1, include_audio=True)
        meta = clip.source
        count = int(round(meta["duration"] * meta["fps"]))
        if meta["fps"] != H3_FPS:
            raise ValueError(f"{tag}: MiniMax H3 works at 24 fps only; this video has {float(meta['fps']):g} fps")
        if meta["width"] % 32 or meta["height"] % 32:
            raise ValueError(f"{tag}: MiniMax H3 needs a width and height in steps of 32 pixels; this video is "
                             f"{meta['width']}x{meta['height']}")
        if count > H3_MAX_FRAMES:
            raise ValueError(f"{tag}: at most {H3_MAX_FRAMES} frames (15 s) in one pass; this video has {count}. "
                             "Cut it first")
        parts = clip.get_components()
        images = parts.images[..., :3]
        # Three jerk steps of the De-rope oracle need more than H3's shortest clip.
        length = max(22, 5 + 17 * math.ceil(max(0, count - 5) / 17))
        if length > count:
            images = torch.cat([images, images[-1:].expand(length - count, -1, -1, -1)])
        _log.info("%s %dx%d frames=%d padded=%d", tag, meta["width"], meta["height"], count, length)
        return (images, parts.audio, count)


ENHANCE_TAG = "DEAS_VIDEO_ENHANCE_STREAM"
ENHANCE_WINDOW_CAP = 64
# Frames per model call: bounds VRAM (core ImageUpscaleWithModel moves its whole input to the GPU).
ENHANCE_GPU_BATCH = 4
ENHANCE_SHORT_WINDOW = 8  # longer windows only save seams, so they never justify using scarce RAM
STREAM_MARGIN = 2 * 1024 ** 3


def enhance_output_size(width, height, scale):
    """Core tiled_scale's output size: round(scale * edge)."""
    return round(width * scale), round(height * scale)


def spendable_memory(available):
    """Free RAM a stream may plan for: all but 2 GiB (a quarter on hosts with less than 8 GiB free)."""
    return available - min(STREAM_MARGIN, available // 4)


def enhance_memory(width, height, scale, multiplier, length, encoder=0, in_memory=False):
    """Peak host bytes of the streamed upscale/interpolation with windows of `length` source frames."""
    out_w, out_h = enhance_output_size(width, height, scale)
    source, out = width * height * 3 * 4, out_w * out_h * 3 * 4
    # A file window is decode staging + its float copy; generation frames are views of the job's batch.
    staging = 0 if in_memory else source * 3
    # The upscaled window and its joined copy, plus the interpolated window.
    per_frame = staging + out * (2 + (multiplier if multiplier > 1 else 0))
    # One model call's own output copies, the frames carried across windows and the sink's frame.
    fixed = out * (2 * ENHANCE_GPU_BATCH + 4 + multiplier)
    return fixed + per_frame * length + encoder


def enhance_window_frames(memory, available, cap=ENHANCE_WINDOW_CAP):
    """Source frames per window whose peak `memory(length)` fits: long windows only from the
    comfortable share of free RAM, short ones from everything above the safety margin."""
    comfortable = available * BUDGET_SHARE * STREAM_BUDGET_SHARE
    spendable = spendable_memory(available)
    for length in range(cap, 0, -1):
        if memory(length) <= (spendable if length <= ENHANCE_SHORT_WINDOW else comfortable):
            return length
    return 0


def enhance_total_frames(frames, multiplier):
    """FrameInterpolate's output count: every source frame plus (multiplier-1) between each pair."""
    return frames if multiplier <= 1 or frames < 2 else (frames - 1) * multiplier + 1


@contextlib.contextmanager
def quiet_progress():
    """Core nodes called per window must not each reset the queue's progress bar."""
    import comfy.utils
    hook = comfy.utils.PROGRESS_BAR_HOOK
    comfy.utils.PROGRESS_BAR_HOOK = None
    try:
        yield
    finally:
        comfy.utils.PROGRESS_BAR_HOOK = hook


def _node_result(output):
    result = getattr(output, "result", None)
    return result[0] if result is not None else output[0]


def upscale_frames(model, images, interrupt, batch=ENHANCE_GPU_BATCH):
    """Core ImageUpscaleWithModel on a few frames at a time; results stay on the intermediate device."""
    import torch
    from comfy_extras.nodes_upscale_model import ImageUpscaleWithModel
    parts = []
    with quiet_progress():
        for k in range(0, images.shape[0], batch):
            interrupt()
            parts.append(_node_result(ImageUpscaleWithModel.execute(model, images[k:k + batch])))
    return torch.cat(parts) if len(parts) > 1 else parts[0]


def interpolate_frames(model, images, multiplier):
    from comfy_extras.nodes_frame_interpolation import FrameInterpolate
    with quiet_progress():
        return _node_result(FrameInterpolate.execute(model, images, multiplier))


def _discard_store():
    """An alpha sink of the same store type Core decodes into (that type decides its 8-bit scaling)."""
    from comfy_api.latest._input_impl import video_types

    class Discard(type(video_types.frame_store())):
        def __init__(self):
            pass

        def append(self, frame):
            pass
    return Discard()


def enhance_source(path, interrupt, trim=(0.0, 0.0)):
    """(width, height, fps, frames) of Core's decode of a whole file, without decoding it all.

    Width/height come from Core's first decoded frame (rotation/crop applied); the frame count is
    the stream's own count, else its non-empty video packets (one decoded frame each). With a
    non-zero trim the first frame is the trimmed decode's and the count is the trimmed frame
    count, so only the slice is announced."""
    import av
    from comfy_api.latest import InputImpl
    source = InputImpl.VideoFromFile(path, start_time=trim[0], duration=trim[1])
    with av.open(path, mode="r") as container:
        stream = source._get_first_video_stream(container)
        fps = Fraction(stream.average_rate) if stream.average_rate else None
        frames = int(stream.frames or 0)
        first = next(iter(source._decode_frames(container, stream, None, [], _discard_store())), None)
    if first is None or not fps or fps <= 0:
        raise ValueError(f"{ENHANCE_TAG}: the source has no decodable video frames or frame rate")
    if trim != (0.0, 0.0):
        frames = source.get_frame_count()
    elif frames <= 0:
        with av.open(path, mode="r") as container:
            stream = container.streams.video[0]
            for packet in container.demux(stream):
                interrupt()
                frames += bool(packet.size)
    return int(first.shape[1]), int(first.shape[0]), fps, frames


def enhance_windows(path, length, interrupt, trim=(0.0, 0.0)):
    """Core's own decode of the whole file in one pass, yielded as float IMAGE windows of `length` frames.

    With a non-zero trim only the trimmed slice is decoded."""
    import av
    from comfy_api.latest import InputImpl
    from comfy_api.latest._input_impl import video_types
    source = InputImpl.VideoFromFile(path, start_time=trim[0], duration=trim[1])
    with av.open(path, mode="r") as container:
        stream = source._get_first_video_stream(container)
        stream.thread_type = "AUTO"
        store, count = video_types.frame_store(), 0
        for frame in source._decode_frames(container, stream, None, [], _discard_store()):
            interrupt()
            store.append(frame)
            count += 1
            if count == length:
                yield store.tensor()
                store, count = video_types.frame_store(), 0
        if count:
            yield store.tensor()


RELAY_WINDOW_FRAMES = 16  # one Flash window: keyframe interval (15) + the shared end keyframe

# The chunking of DaSiWa_RelayVSRMemorySaver (node pack 0.5.73+), kept here because the stream
# saver is DEAS-bundled and must not depend on that pack being installed. Constants and bench by
# lonecatone23 (LC Relay VSR Upscale, ComfyUI_LC_MaskMaker_nodes; civitai.red/articles/38504).
RELAY_SAVER_CHUNK_TOKENS = 8192
RELAY_SAVER_CACHE_KEYFRAMES = 0


@contextlib.contextmanager
def relay_memory_saver(enabled=True):
    """Runs the RelayVSR keyframe forward with the low-VRAM chunking: smaller passes keep the VRAM
    flat (lonecatone23's bench: 23.5 min → 118 s for a 5 s ×4 clip on an 8 GB laptop, 21 GB → 14.4 GB
    peak on a 32 GB card, output within 0.2/255 of native). Degrades to a no-op when the Core
    module or the constants are missing; the previous values are restored even on an error."""
    if not enabled:
        yield
        return
    try:
        import comfy.ldm.wan.model_vsr as vsr
    except Exception:
        yield
        return
    saved = (vsr.RELAY_WAN_CHUNK_TOKENS, vsr.RELAY_WAN_CACHE_KEYFRAMES)
    vsr.RELAY_WAN_CHUNK_TOKENS = RELAY_SAVER_CHUNK_TOKENS
    vsr.RELAY_WAN_CACHE_KEYFRAMES = RELAY_SAVER_CACHE_KEYFRAMES
    # Core's memory compiler aborts the whole backend process here once VRAM runs short ("CUDA error:
    # invalid argument" thrown while unwinding; reproduced with 7 and 11 GiB free VRAM). Without it the
    # same pass fits, or fails as an ordinary out-of-memory error. Core reads the option on every use.
    from comfy.cli_args import args
    compiler = getattr(args, "disable_comfy_compiler", None)
    if compiler is not None:
        args.disable_comfy_compiler = True
    try:
        yield
    finally:
        if compiler is not None:
            args.disable_comfy_compiler = compiler
        vsr.RELAY_WAN_CHUNK_TOKENS, vsr.RELAY_WAN_CACHE_KEYFRAMES = saved


def relay_cache_bytes(diffusion, keyframes_height, keyframes_width):
    """Size of Core's RelayVSR attention cache: int8 keys and values of three keyframes per layer."""
    from comfy.ldm.wan.model_vsr import RELAY_WAN_CONTEXT
    patch = diffusion.latent_stride * 2  # source pixels per token: 16 for the x2 model, 8 for x4
    tokens = math.ceil(keyframes_height / patch) * math.ceil(keyframes_width / patch)
    scales = diffusion.num_heads * 4
    return 2 * (RELAY_WAN_CONTEXT - 1) * tokens * (diffusion.dim + scales) * len(diffusion.blocks)


@contextlib.contextmanager
def relay_cache_on_host():
    """Keeps Core's per-layer RelayVSR attention cache in RAM and only the running layer's on the GPU.

    Core allocates all layers' caches on the GPU at once (about 4 GiB for 1920x1088 keyframes, 7.5 GiB
    for 2560x1440), which is what an 8 GB card runs out of. Same values, only stored elsewhere."""
    import torch
    from torch.overrides import TorchFunctionMode
    import comfy.ldm.wan.model_vsr as vsr
    attention = vsr.RelayVSRSelfAttention
    original = attention.forward

    class HostCache(TorchFunctionMode):
        def __torch_function__(self, func, types, args=(), kwargs=None):
            kwargs = dict(kwargs or {})
            # The caches are the only 7-dimensional buffers of this forward pass.
            if func is torch.empty and args and isinstance(args[0], (tuple, list)) and len(args[0]) == 7:
                kwargs["device"] = "cpu"
            return func(*args, **kwargs)

    def forward(self, x, freqs, cache, start, store, transformer_options={}):
        if cache is None:
            return original(self, x, freqs, cache, start, store, transformer_options=transformer_options)
        layer = tuple(part.to(x.device) for part in cache)
        result = original(self, x, freqs, layer, start, store, transformer_options=transformer_options)
        if store:
            for host, part in zip(cache, layer):
                host.copy_(part)
        return result

    attention.forward = forward
    try:
        with HostCache():
            yield
    finally:
        attention.forward = original


def relay_keyframes_fitted(model, keyframes, memory_saver, tag):
    """The keyframe pass; when the GPU is too small it runs again with the attention cache in RAM."""
    import comfy.model_management as mm
    try:
        with relay_memory_saver(memory_saver):
            return relay_keyframe_latent(model, keyframes)
    except mm.OOM_EXCEPTION:
        pass  # retried below: the exception must be gone before its GPU tensors can be freed
    mm.soft_empty_cache()
    cache = relay_cache_bytes(model.model.diffusion_model, *keyframes.shape[1:3])
    available = reclaim_host_memory(cache + STREAM_MARGIN, tag=tag)
    size = f"{keyframes.shape[2]}x{keyframes.shape[1]}"
    advice = "choose a smaller source size or an upscale model instead"
    if cache > spendable_memory(available):
        raise RuntimeError(f"{tag}: not enough VRAM for RelayVSR on {size} frames, and moving its cache to RAM needs "
                           f"{(cache + STREAM_MARGIN) / 2**30:.1f} GiB ({available / 2**30:.1f} GiB is free); {advice}")
    _log.info("%s VRAM is short: RelayVSR attention cache (%.1f GiB) moves to RAM", tag, cache / 2**30)
    try:
        with relay_memory_saver(True), relay_cache_on_host():
            return relay_keyframe_latent(model, keyframes)
    except mm.OOM_EXCEPTION as error:
        raise RuntimeError(f"{tag}: not enough VRAM for RelayVSR on {size} frames; {advice}") from error


def relay_memory(width, height, scale, frames, length, multiplier=1, encoder=0, in_memory=False):
    """Peak host bytes of the streamed RelayVSR path: the larger of its keyframe pass (every 15th
    frame, collected and joined) and its decode pass (one Flash window, then the encoder)."""
    out_w, out_h = enhance_output_size(width, height, scale)
    source, out = width * height * 3 * 4, out_w * out_h * 3 * 4
    staging = 0 if in_memory else source * 3 * length
    keyframe_pass = 2 * (frames // 15 + 2) * source
    # Low-quality frames (buffer + joined copy), the upscaled window, the held and sink frames.
    decode_pass = RELAY_WINDOW_FRAMES * (2 * source + out) + out * 4 + encoder
    if multiplier > 1:
        decode_pass += out * (ENHANCE_GPU_BATCH + 2 + ENHANCE_GPU_BATCH * multiplier)
    return staging + max(keyframe_pass, decode_pass)


def split_windows(frames, length):
    """The same frames in pieces of at most `length` (views), so interpolation never needs its
    joined and interpolated copies of a whole RelayVSR window."""
    with contextlib.closing(frames):
        for images in frames:
            for start in range(0, images.shape[0], length):
                yield images[start:start + length]
            del images


def relay_keyframe_batch(path, length, interrupt, trim=(0.0, 0.0), windows=None):
    """(decoded frame count, float keyframes) from one Core decode pass; the keyframes are exactly
    `images[relay_keyframes(count)]` of the whole-clip decode (every 15th frame plus the last).

    `windows(length, interrupt)` replaces the file decode (P-02d: in-memory generation frames)."""
    import torch
    from comfy.ldm.wan.model_vsr import RELAY_KEYFRAME_INTERVAL
    picked, count, last = [], 0, None
    source = windows(length, interrupt) if windows else enhance_windows(path, length, interrupt, trim=trim)
    for images in source:
        for k in range(images.shape[0]):
            if (count + k) % RELAY_KEYFRAME_INTERVAL == 0:
                picked.append(images[k:k + 1].clone())
        count += images.shape[0]
        last = images[-1:].clone()
        del images
    if count == 0:
        raise ValueError(f"{ENHANCE_TAG}: the source has no decodable video frames")
    if (count - 1) % RELAY_KEYFRAME_INTERVAL != 0:
        picked.append(last)
    return count, torch.cat(picked)


def relay_keyframe_latent(model, keyframes, seed=0):
    """Core RelayVSRConditioning + KSampler (1 step, cfg 1, euler/simple) on the keyframes alone.

    RelayVSRConditioning picks `images[relay_keyframes(n)]` itself; given only the keyframes it
    would pick again, so its two lines are mirrored here (the CPU oracle pins them to the node)."""
    import torch
    import nodes
    import comfy.model_management as mm
    from comfy.ldm.wan.model_vsr import relay_latent_size
    diffusion = model.model.diffusion_model
    positive = [[diffusion.positive_conditioning.unsqueeze(0).clone(), {"lq_images": keyframes}]]
    size = relay_latent_size(keyframes.shape[1], keyframes.shape[2], diffusion.latent_stride)
    latent = torch.zeros([1, model.model.latent_format.latent_channels, keyframes.shape[0], *size],
                         device=mm.intermediate_device())
    return nodes.common_ksampler(model, seed, 1, 1.0, "euler", "simple", positive, positive,
                                 {"samples": latent}, denoise=1.0)[0]["samples"]


def relay_windows(vae, latent, path, count, length, detail, interrupt, trim=(0.0, 0.0), windows=None):
    """VSR Decode window by window: the Flash decoder restarts its history at every keyframe and
    reads only the two keyframe latents around a window, so decoding [k_i, k_i+1] alone with
    latent[:, :, i:i+2] gives exactly the whole-clip frames (the shared keyframe is emitted once)."""
    import torch
    from comfy.ldm.wan.model_vsr import relay_keyframes
    keys = relay_keyframes(count)

    def decode(lq, latents):
        out = vae.decode(latents, vae_options={"lq_images": lq, "detail": detail})
        return out.reshape(-1, *out.shape[-3:])

    buffer, window, index = [], 0, 0
    source = windows(length, interrupt) if windows else enhance_windows(path, length, interrupt, trim=trim)
    with contextlib.closing(source) as decoded:
        for images in decoded:
            for frame in images:
                if index >= count:
                    raise ValueError(f"{ENHANCE_TAG}: the source decoded more frames on its second pass ({count} first)")
                buffer.append(frame.clone())
                if len(keys) == 1:
                    yield decode(torch.stack(buffer), latent)
                    buffer = []
                elif index == keys[window + 1]:
                    # Not kept in a local: it would stay resident while the next window decodes.
                    yield decode(torch.stack(buffer), latent[:, :, window:window + 2])[min(window, 1):]
                    buffer, window = [buffer[-1]], window + 1
                index += 1
            del images
    if index != count:
        raise ValueError(f"{ENHANCE_TAG}: the source decoded {index} frames on its second pass, {count} on its first")


def check_enhance(upscale_model, interp_model, multiplier, relay_model, relay_vae, relay_detail):
    """The streamed chain's argument rules (shared by the file and in-memory sources); returns the
    effective multiplier."""
    relay = relay_model is not None or relay_vae is not None
    if relay and (relay_model is None or relay_vae is None):
        raise ValueError(f"{ENHANCE_TAG}: RelayVSR needs both its model and its Flash decoder")
    if relay and upscale_model is not None:
        raise ValueError(f"{ENHANCE_TAG}: RelayVSR replaces the upscale model; choose one")
    if not 0 <= relay_detail <= 1:
        raise ValueError(f"{ENHANCE_TAG}: RelayVSR detail must be 0..1")
    if upscale_model is None and not relay and (interp_model is None or multiplier < 2):
        raise ValueError(f"{ENHANCE_TAG}: choose an upscale model, RelayVSR or frame interpolation")
    if not 1 <= multiplier <= 16 or int(multiplier) != multiplier:
        raise ValueError(f"{ENHANCE_TAG}: multiplier must be 1..16")
    return int(multiplier) if interp_model is not None else 1


def stream_enhance_save(video, saver, upscale_model=None, interp_model=None, multiplier=1,
                        relay_model=None, relay_vae=None, relay_detail=1.0, memory_saver=True):
    """Model upscale and/or RIFE interpolation of a whole managed input video, window by window.

    Each window is decoded, upscaled in small GPU batches and interpolated, then encoded; only one
    window plus the frame carried across the seam is resident, so any length fits. Interpolation
    is pairwise, so prepending the previous window's last frame and dropping its duplicate gives
    exactly FrameInterpolate's whole-clip result."""
    import comfy.model_management as mm
    multiplier = check_enhance(upscale_model, interp_model, multiplier, relay_model, relay_vae, relay_detail)
    interrupt = mm.throw_exception_if_processing_interrupted
    path = source_file(video)
    trim = tuple(float(x) for x in video.get_active_trim_window())
    if not (trim[0] >= 0 and trim[1] >= 0):
        raise ValueError(f"{ENHANCE_TAG}: trim start and duration must be >= 0, got {trim}")
    if trim != (0.0, 0.0):
        _log.info("%s trim start=%.3f duration=%.3f", ENHANCE_TAG, trim[0], trim[1])
    # One sequential Core decode: any frame rate (NTSC, variable) and no per-window seeking.
    width, height, fps, total = enhance_source(path, interrupt, trim=trim)
    depth = {"8-bit": 8, "10-bit": 10}.get(saver["bit_depth"])
    if depth is None:
        depth = 8 if saver["codec"] == "Auto" or video.get_bit_depth() <= 8 else 10
    return _stream_enhance(
        lambda length, check: enhance_windows(path, length, check, trim=trim),
        lambda: window_audio(path, trim[0], trim[1], interrupt),
        (width, height, fps, total), depth, saver, upscale_model, interp_model, multiplier,
        relay_model, relay_vae, relay_detail, memory_saver)


def _stream_enhance(windows, read_audio, source, depth, saver, upscale_model, interp_model, multiplier,
                    relay_model, relay_vae, relay_detail, memory_saver, tag=ENHANCE_TAG, in_memory=False):
    """The shared windowed upscale/RelayVSR/RIFE → encoder core. `windows(length, interrupt)`
    yields the source as float IMAGE windows (a fresh pass per call: the keyframe pass and every
    encoder candidate read it again); `source` = (width, height, fps, frames)."""
    import comfy.model_management as mm
    import comfy.utils
    import torch
    relay = relay_model is not None
    stream = _stream_module()
    house = stream._pack()
    interrupt = mm.throw_exception_if_processing_interrupted
    width, height, fps, total = source
    if relay:
        flash = getattr(relay_vae, "first_stage_model", None)
        diffusion = getattr(getattr(relay_model, "model", None), "diffusion_model", None)
        if type(flash).__name__ != "RelayFlash" or not hasattr(diffusion, "lq_proj_in"):
            raise ValueError(f"{tag}: relay_model/relay_vae must be a RelayVSR model and its Flash decoder")
        scale = int(flash.upscale_factor)
        if diffusion.latent_stride != 16 // scale:
            raise ValueError(f"{tag}: the RelayVSR model is x{16 // diffusion.latent_stride}, the Flash decoder x{scale}; use the same factor")
    else:
        scale = float(upscale_model.scale) if upscale_model is not None else 1.0
    out_w, out_h = enhance_output_size(width, height, scale)
    encoder = stream.first_encoder_memory(house, saver["codec"], saver["container"], out_w * out_h)

    def memory(length):
        if relay:
            return relay_memory(width, height, scale, total, length, multiplier, encoder, in_memory)
        return enhance_memory(width, height, scale, multiplier, length, encoder, in_memory)

    cap = RELAY_WINDOW_FRAMES if relay else ENHANCE_WINDOW_CAP
    # Right after a generation ComfyUI still holds its models in RAM; ask for them before refusing.
    available = reclaim_host_memory(memory(min(cap, ENHANCE_SHORT_WINDOW)) + STREAM_MARGIN, tag=tag)
    length = enhance_window_frames(memory, available, cap)
    if length < 1 or memory(length) > spendable_memory(available):
        needed = (memory(1) + STREAM_MARGIN) / 2**30
        what = (f"RelayVSR needs about {needed:.1f} GiB free RAM for {total} frames at {width}x{height} -> {out_w}x{out_h}"
                if relay else f"about {needed:.1f} GiB free RAM is needed for one {out_w}x{out_h} frame window")
        raise MemoryError(f"{tag}: {what}, but only {available / 2**30:.1f} GiB is free after releasing idle models; "
                          "choose a smaller output size or close other programs")
    _log.info("%s memory plan %.1f GiB (encoder %.1f) of %.1f GiB free", tag, memory(length) / 2**30,
              encoder / 2**30, available / 2**30)
    relay_latent = None
    if relay:
        # Pass 1: the exact decoded count and the keyframes; the one-step keyframe model runs once.
        total, keyframes = relay_keyframe_batch(None, length, interrupt, windows=windows)
        relay_latent = relay_keyframes_fitted(relay_model, keyframes, memory_saver, tag)
        _log.info("%s RelayVSR x%d keyframes=%d frames=%d", tag, scale, keyframes.shape[0], total)
        del keyframes
        # The keyframe model is done; its RAM copy would otherwise crowd out the encoder.
        reclaim_host_memory(memory(length) + STREAM_MARGIN, tag=tag)
    frames_out = enhance_total_frames(total, multiplier)
    _log.info("%s frames=%d->%d window_frames=%d %dx%d->%dx%d x%d", tag, total, frames_out,
              length, width, height, out_w, out_h, multiplier)
    audio, _ = house._audio_file(read_audio())
    shape = (1, 3, frames_out, out_h, out_w)
    last_reclaim = 0.

    def check_export():
        nonlocal last_reclaim
        interrupt()
        now = time.monotonic()
        if saver.get("free_memory_if_needed") and now - last_reclaim >= 5:
            house._reclaim_encode_ram(out_h * out_w * 3 * 4 * 40 + (0 if audio is None else audio[0].nbytes * 2))
            last_reclaim = now

    def decode(sink):
        # Every encoder candidate decodes again, so progress restarts with it.
        progress = comfy.utils.ProgressBar(frames_out)
        position = 0
        carried = last = None

        def emit(frame):
            nonlocal position
            sink[:, :, position:position + 1, :, :].copy_(
                frame.float().clamp(0, 1).permute(2, 0, 1).reshape(1, 3, 1, out_h, out_w).contiguous())
            position += 1

        read = 0
        frames = (relay_windows(relay_vae, relay_latent, None, total, length, relay_detail, check_export,
                                windows=windows)
                  if relay else windows(length, check_export))
        if relay and multiplier > 1:
            frames = split_windows(frames, ENHANCE_GPU_BATCH)
        index = 0
        with contextlib.closing(frames) as decoded:
            # No enumerate(): it keeps the previous window alive while the next one decodes.
            for images in decoded:
                if relay:
                    # Already upscaled; the source frame count is exact from the first pass.
                    a, b = read, read + images.shape[0]
                    read = b
                else:
                    if tuple(images.shape[1:]) != (height, width, 3):
                        raise ValueError(f"{tag}: frame size changed to {tuple(images.shape[1:3])}")
                    if read + images.shape[0] > total:
                        # More frames than the stream announced: the encoder was sized for `total`.
                        _log.warning("%s source decoded more than its %d announced frames; the rest is dropped", tag, total)
                        images = images[:total - read]
                        if images.shape[0] == 0:
                            break
                    a, b = read, read + images.shape[0]
                    read = b
                    if upscale_model is not None:
                        images = upscale_frames(upscale_model, images, check_export)
                if tuple(images.shape[1:3]) != (out_h, out_w):
                    raise ValueError(f"{tag}: upscale returned {tuple(images.shape[1:3])}, expected {(out_h, out_w)}")
                if multiplier > 1:
                    joined = images if carried is None else torch.cat((carried, images))
                    carried = images[-1:].clone()
                    images = interpolate_frames(interp_model, joined, multiplier) if joined.shape[0] > 1 else joined
                    if index > 0:
                        images = images[1:]
                    del joined
                for frame in images:
                    emit(frame)
                del frame
                last = images[-1].clone()
                progress.update_absolute(position, frames_out)
                _log.info("%s window %d frames [%d,%d) written=%d/%d", tag, index + 1, a, b, position, frames_out)
                del images
                index += 1
                if read == total:
                    break
        if 0 < position < frames_out and last is not None:
            # Fewer frames than announced (packets without a picture): hold the last one, say so.
            _log.warning("%s source decoded %d of %d announced frames; the last frame is held", tag, read, total)
            while position < frames_out:
                emit(last)
        if position != frames_out:
            raise ValueError(f"{tag}: wrote {position} of {frames_out} frames")
        sink.finish()

    return _publish(stream, house, decode, shape, audio, depth, fps * multiplier, saver, check_export, tag,
                    working_memory=max(0, memory(length) - encoder))


POST_TAG = "DEAS_VIDEO_POST_STREAM"
# Everything the processed product needs arrives after the baseline file exists (PLAN P-02d).
POST_LAZY = ("images", "audio", "upscale_model", "interp_model", "relay_model", "relay_vae")


def tensor_windows(images):
    """`windows(length, interrupt)` over an in-memory IMAGE batch: views, never copies, so the
    decoded frames stay the only full-length tensor."""
    def windows(length, interrupt):
        for start in range(0, images.shape[0], length):
            interrupt()
            yield images[start:start + length]
    return windows


def stream_post_save(images, frame_rate, audio, saver, upscale_model=None, interp_model=None, multiplier=1,
                     relay_model=None, relay_vae=None, relay_detail=1.0, memory_saver=True):
    """A generation job's TVE chain (model upscale or RelayVSR, then RIFE) on its decoded frames,
    window by window into the encoder (PLAN P-02d): only the processed product is bounded; the
    decoded batch is the job's own and is never modified."""
    import math
    multiplier = check_enhance(upscale_model, interp_model, multiplier, relay_model, relay_vae, relay_detail)
    if not (hasattr(images, "ndim") and images.ndim == 4 and images.shape[0] >= 1 and images.shape[-1] == 3):
        raise ValueError(f"{POST_TAG}: images must be a non-empty IMAGE batch")
    if not (isinstance(frame_rate, (int, float)) and math.isfinite(frame_rate) and frame_rate > 0):
        raise ValueError(f"{POST_TAG}: frame_rate must be a positive number")
    depth = {"8-bit": 8, "10-bit": 10}.get(saver["bit_depth"])
    if depth is None:
        # House Auto rule: 8-bit for Auto codec, else the measured depth. Measured on the decoded
        # frames (the TVE stream reads its source's depth the same way): a VAE decode and the
        # learned upscale/RIFE outputs are all unquantized floats.
        depth = 8 if saver["codec"] == "Auto" else _stream_module()._pack().detect_bit_depth(images)
    return _stream_enhance(tensor_windows(images), lambda: audio,
                           (int(images.shape[2]), int(images.shape[1]), float(frame_rate), int(images.shape[0])),
                           depth, saver, upscale_model, interp_model, multiplier, relay_model, relay_vae,
                           relay_detail, memory_saver, tag=POST_TAG, in_memory=True)


class VideoPostStreamSave:
    """Processed product of a generation job's streamable TVE chain (PLAN P-02d): the decoded
    frames are upscaled/interpolated and encoded window by window, so the full-size output batch
    is never built. Frames, audio and models are lazy behind the baseline filename, so the
    Original (B7) is published before any post model loads (H3FaceRefineStreamSave precedent)."""
    @classmethod
    def INPUT_TYPES(cls):
        import copy
        schema = _saver_schema()
        frame_rate = copy.deepcopy(_stream_module()._pack().DaSiWa_EnhancedVideoCombine.INPUT_TYPES()["required"]["frame_rate"])
        schema["required"] = {"images": ("IMAGE", {"lazy": True}), "frame_rate": frame_rate,
                              "baseline": ("STRING", {"forceInput": True}), **schema["required"]}
        schema["optional"] = {**schema["optional"],
                              "audio": ("AUDIO", {"lazy": True}),
                              "upscale_model": ("UPSCALE_MODEL", {"lazy": True}),
                              "interp_model": ("INTERP_MODEL", {"lazy": True}),
                              "multiplier": ("INT", {"default": 1, "min": 1, "max": 16}),
                              "relay_model": ("MODEL", {"lazy": True}),
                              "relay_vae": ("VAE", {"lazy": True}),
                              "relay_detail": ("FLOAT", {"default": 1.0, "min": 0.0, "max": 1.0, "step": 0.01}),
                              "relay_memory_saver": ("BOOLEAN", {"default": True})}
        return schema
    RETURN_TYPES = ("IMAGE", "STRING")
    RETURN_NAMES = ("frames", "filename")
    FUNCTION = "save"
    OUTPUT_NODE = True
    CATEGORY = "DEAS/internal"

    @classmethod
    def IS_CHANGED(cls, **kwargs):
        return float("nan")

    # ComfyUI passes a connected, not yet evaluated lazy input as None and omits an unconnected one.
    def check_lazy_status(self, baseline=None, **kwargs):
        if baseline is None:
            return ["baseline"]
        if not isinstance(baseline, str) or (baseline and not Path(baseline).is_file()):
            raise ValueError(f"{POST_TAG}: baseline must be a completed file before post-processing")
        return [name for name in POST_LAZY if name in kwargs and kwargs[name] is None]

    def save(self, images, frame_rate, baseline, audio=None, upscale_model=None, interp_model=None,
             multiplier=1, relay_model=None, relay_vae=None, relay_detail=1.0, relay_memory_saver=True, **saver):
        self.check_lazy_status(baseline=baseline)
        unknown = set(saver) - set(SAVER_KEYS)
        if unknown:
            raise ValueError(f"{POST_TAG}: unknown inputs {sorted(unknown)}")
        return stream_post_save(images, frame_rate, audio, saver, upscale_model, interp_model, multiplier,
                                relay_model, relay_vae, relay_detail, relay_memory_saver)


class VideoEnhanceStreamSave:
    """TVE model upscale or RelayVSR / RIFE interpolation of any length: the source is read,
    processed and encoded in memory-bounded windows instead of as one IMAGE batch."""
    @classmethod
    def INPUT_TYPES(cls):
        schema = _saver_schema()
        schema["required"] = {"video": ("VIDEO",), **schema["required"]}
        schema["optional"] = {**schema["optional"],
                              "upscale_model": ("UPSCALE_MODEL",),
                              "interp_model": ("INTERP_MODEL",),
                              "multiplier": ("INT", {"default": 1, "min": 1, "max": 16}),
                              "relay_model": ("MODEL",),
                              "relay_vae": ("VAE",),
                              "relay_detail": ("FLOAT", {"default": 1.0, "min": 0.0, "max": 1.0, "step": 0.01}),
                              "relay_memory_saver": ("BOOLEAN", {"default": True})}
        return schema
    RETURN_TYPES = ("IMAGE", "STRING")
    RETURN_NAMES = ("frames", "filename")
    FUNCTION = "save"
    OUTPUT_NODE = True
    CATEGORY = "DEAS/internal"

    @classmethod
    def IS_CHANGED(cls, **kwargs):
        return float("nan")

    def save(self, video, upscale_model=None, interp_model=None, multiplier=1, relay_model=None,
             relay_vae=None, relay_detail=1.0, relay_memory_saver=True, **saver):
        unknown = set(saver) - set(SAVER_KEYS)
        if unknown:
            raise ValueError(f"{ENHANCE_TAG}: unknown inputs {sorted(unknown)}")
        return stream_enhance_save(video, saver, upscale_model, interp_model, multiplier,
                                   relay_model, relay_vae, relay_detail, relay_memory_saver)


NODE_CLASS_MAPPINGS = {"DEAS_SAM3VideoWindow": SAM3VideoWindow, "DEAS_SAM3ShotMask": SAM3ShotMask,
                       "DEAS_H3FaceRefine": H3FaceRefine, "DEAS_SourceVideoStreamSave": SourceVideoStreamSave,
                       "DEAS_H3FaceRefineStreamSave": H3FaceRefineStreamSave,
                       "DEAS_H3FaceRefineSave": H3FaceRefineSave, "DEAS_H3FacePreview": H3FacePreview,
                       "DEAS_H3SourceClip": H3SourceClip,
                       "DEAS_VideoEnhanceStreamSave": VideoEnhanceStreamSave,
                       "DEAS_VideoPostStreamSave": VideoPostStreamSave}
