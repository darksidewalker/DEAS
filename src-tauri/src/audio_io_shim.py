"""DEAS launcher for the CPU Stems runtime: reads and writes audio with the bundled soundfile.

torchaudio 2.10 and newer hand `torchaudio.load`/`torchaudio.save` to TorchCodec, which needs shared FFmpeg
libraries (libavcodec/libavformat/…). The isolated CPU runtime ships neither, and its Windows profile has no
checked TorchCodec wheel, while `soundfile` is already in the CPU package lock and its wheel carries
libsndfile. So DEAS runs the hash-pinned upstream CLI through this small launcher instead of patching the
upstream snapshot files: the two I/O functions are replaced, everything else (models, resampling, the real
FlexAttention compile) stays upstream. The GPU path keeps its own environment, where TorchCodec is installed
as a checked extra.

Usage: python -s -E audio-io-shim.py <snapshot>/main.py <cli arguments…>
"""

import os
import runpy
import sys

import numpy as np
import soundfile
import torch
import torchaudio


def _load(path, *args, **kwargs):
    data, rate = soundfile.read(str(path), always_2d=True, dtype="float32")
    # torchaudio hands out [channels, frames]; soundfile returns [frames, channels].
    return torch.from_numpy(np.ascontiguousarray(data.T)), rate


def _save(path, waveform, sample_rate, *args, **kwargs):
    samples = waveform.detach().cpu().numpy()
    # torchaudio saved float tensors as 32-bit float WAV; soundfile would otherwise write 16-bit PCM and
    # quantize what the next stage (stem gains, remix) still needs in full precision.
    subtype = {"float32": "FLOAT", "float64": "DOUBLE"}.get(samples.dtype.name, "PCM_16")
    soundfile.write(
        str(path),
        np.ascontiguousarray(samples.T if samples.ndim == 2 else samples),
        sample_rate,
        subtype=subtype,
    )


torchaudio.load = _load
torchaudio.save = _save

main = os.path.abspath(sys.argv[1])
# Running a script puts its own directory first on sys.path; the upstream CLI imports its siblings by name.
sys.path.insert(0, os.path.dirname(main))
sys.argv = sys.argv[1:]
runpy.run_path(main, run_name="__main__")
