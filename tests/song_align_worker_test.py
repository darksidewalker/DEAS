"""Pure parts of the lyrics worker: `python3 tests/song_align_worker_test.py` (needs numpy)."""
import importlib.util
from pathlib import Path

import numpy as np

spec = importlib.util.spec_from_file_location("w", Path(__file__).parents[1] / "src-tauri/src/song_align_worker.py")
w = importlib.util.module_from_spec(spec)
spec.loader.exec_module(w)
sound = np.ones(300 * 100, np.float32)
sound[95 * 100:97 * 100] = 0
cuts = w.pieces(sound, rate=100)
assert cuts[0] == (0, 95 * 100 + 25) and cuts[-1][1] == len(sound)
assert all(a[1] == b[0] for a, b in zip(cuts, cuts[1:])) and all(b - a <= 125 * 100 for a, b in cuts)
assert w.pieces(sound[:12000], rate=100) == [(0, 12000)]
assert not w.fits([]) and not w.fits([(1, 1, "a"), (1, 1, "b"), (2, 3, "c")]) and w.fits([(1, 2, "a"), (2, 2, "b")])
assert w.words_of([(0, 1, "a"), (0.5, 0.5, "b"), (9, 11, "c")], 1, 10) == [[1, 2, "a"], [1.5, 1.52, "b"], [10, 10, "c"]]
print("ok")
