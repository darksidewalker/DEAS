//! Movie Maker music video (UX-22d8): listens to a song so scenes can be cut to it. FFmpeg decodes the file, the rest is plain
//! arithmetic on the CPU: a note-onset curve from a small spectrum, the tempo from its repetition, beats that follow it, bars (4/4 is
//! assumed) and how much the sound changes at each bar. Nothing is written, no model is used, the song never leaves the PC.
use serde::Serialize;
use std::{path::Path, process::Command, sync::atomic::AtomicBool, time::Duration};

const RATE: usize = 11_025;
const WINDOW: usize = 1024;
const HOP: usize = 110;
const BANDS: usize = 24;
/// One hop of the onset curve in seconds.
const STEP: f64 = HOP as f64 / RATE as f64;
/// The longest film Movie Maker plans.
const MAX_SECONDS: f64 = 900.0;

/// What the scene cut needs to know about a song. Times are seconds in the file.
#[derive(Debug, Serialize, PartialEq)]
pub struct SongMap {
    pub seconds: f64,
    /// Tempo in beats per minute; `None` when the sound has no steady pulse (then `beats` and `bars` are empty).
    pub bpm: Option<f64>,
    pub beats: Vec<f64>,
    pub bars: Vec<Bar>,
}
/// The first beat of a bar and how strongly the sound changes there (0 to 1; a new verse or chorus stands out).
#[derive(Debug, Serialize, PartialEq)]
pub struct Bar {
    pub at: f64,
    pub change: f64,
}

/// In-place radix-2 FFT (`re.len()` a power of two).
fn fft(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let angle = -2.0 * std::f32::consts::PI / len as f32;
        for start in (0..n).step_by(len) {
            for k in 0..len / 2 {
                let (s, c) = (angle * k as f32).sin_cos();
                let (a, b) = (start + k, start + k + len / 2);
                let (r, i) = (re[b] * c - im[b] * s, re[b] * s + im[b] * c);
                (re[b], im[b]) = (re[a] - r, im[a] - i);
                (re[a], im[a]) = (re[a] + r, im[a] + i);
            }
        }
        len <<= 1;
    }
}

/// Log energy per band for every hop; bands widen with frequency, as hearing does.
fn spectrum(samples: &[f32]) -> Vec<[f32; BANDS]> {
    let hann: Vec<f32> = (0..WINDOW)
        .map(|i| 0.5 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 / WINDOW as f32).cos())
        .collect();
    let edges: Vec<usize> = (0..=BANDS)
        .map(|b| {
            let hz = 40.0 * (5_000.0f64 / 40.0).powf(b as f64 / BANDS as f64);
            (hz * WINDOW as f64 / RATE as f64).round() as usize
        })
        .collect();
    let (mut re, mut im) = (vec![0f32; WINDOW], vec![0f32; WINDOW]);
    (0..samples.len() / HOP)
        .map(|frame| {
            // Centred on the hop, so an onset is reported when it sounds.
            let from = (frame * HOP) as isize - (WINDOW / 2) as isize;
            for (i, h) in hann.iter().enumerate() {
                let at = from + i as isize;
                re[i] = usize::try_from(at)
                    .ok()
                    .and_then(|at| samples.get(at))
                    .map_or(0.0, |s| s * h);
            }
            im.fill(0.0);
            fft(&mut re, &mut im);
            std::array::from_fn(|b| {
                let (lo, hi) = (edges[b].max(1), edges[b + 1].max(edges[b].max(1) + 1));
                let energy: f32 = (lo..hi).map(|k| re[k] * re[k] + im[k] * im[k]).sum();
                (1.0 + 50.0 * (energy / (hi - lo) as f32).sqrt()).ln()
            })
        })
        .collect()
}

/// How much louder the bands `range` get at each hop, with the slow part removed.
fn onsets(bands: &[[f32; BANDS]], range: std::ops::Range<usize>) -> Vec<f32> {
    let mut rise = vec![0f32; bands.len()];
    for n in 2..bands.len() {
        rise[n] = range
            .clone()
            .map(|b| (bands[n][b] - bands[n - 2][b]).max(0.0))
            .sum();
    }
    let half = (0.5 / STEP) as usize;
    let mut sums = vec![0f64; rise.len() + 1];
    for (n, v) in rise.iter().enumerate() {
        sums[n + 1] = sums[n] + f64::from(*v);
    }
    (0..rise.len())
        .map(|n| {
            let (a, b) = (n.saturating_sub(half), (n + half).min(rise.len()));
            (rise[n] - ((sums[b] - sums[a]) / (b - a).max(1) as f64) as f32).max(0.0)
        })
        .collect()
}

/// Beat length in hops: the lag at which the onset curve repeats best (55 to 190 BPM, leaning to 120), if it repeats at all.
fn period(onset: &[f32]) -> Option<f64> {
    let energy: f64 = onset.iter().map(|v| f64::from(*v) * f64::from(*v)).sum();
    let (lo, hi) = (
        (60.0 / 190.0 / STEP) as usize,
        (60.0 / 55.0 / STEP) as usize + 1,
    );
    if energy <= 0.0 || onset.len() < hi * 4 {
        return None;
    }
    let repeat = |lag: usize| -> f64 {
        onset
            .iter()
            .zip(&onset[lag..])
            .map(|(a, b)| f64::from(*a) * f64::from(*b))
            .sum::<f64>()
            / energy
    };
    // A real beat also repeats after two and four of them.
    let score = |lag: usize| {
        let more = |k: usize| {
            if lag * k + 2 < onset.len() / 2 {
                (lag * k - 1..=lag * k + 1).map(repeat).fold(0.0, f64::max)
            } else {
                0.0
            }
        };
        let bpm = 60.0 / (lag as f64 * STEP);
        let lean = (-0.5 * ((bpm / 120.0).log2() / 0.9).powi(2)).exp();
        (repeat(lag) + 0.5 * more(2) + 0.25 * more(4)) * lean
    };
    let scores: Vec<f64> = (lo..=hi).map(score).collect();
    let best = (0..scores.len()).max_by(|a, b| scores[*a].total_cmp(&scores[*b]))?;
    if repeat(lo + best) < 0.08 {
        return None;
    }
    // Between two hops: the top of the parabola through the neighbours.
    let shift = if best > 0 && best + 1 < scores.len() {
        let (a, b, c) = (scores[best - 1], scores[best], scores[best + 1]);
        let curve = a - 2.0 * b + c;
        if curve.abs() > 1e-12 {
            (0.5 * (a - c) / curve).clamp(-0.5, 0.5)
        } else {
            0.0
        }
    } else {
        0.0
    };
    Some((lo + best) as f64 + shift)
}

/// Beats as hops: the path through the onset curve whose steps stay near `period` (dynamic programming after D. Ellis, 2007).
fn beats(onset: &[f32], period: f64) -> Vec<usize> {
    let mean = onset.iter().sum::<f32>() / onset.len().max(1) as f32;
    let scale = (onset.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / onset.len().max(1) as f32)
        .sqrt()
        .max(1e-6);
    let (near, far) = ((period * 0.5) as usize, (period * 2.0) as usize);
    let mut total = vec![0f64; onset.len()];
    let mut before = vec![usize::MAX; onset.len()];
    for n in 0..onset.len() {
        let own = f64::from(onset[n] / scale);
        let mut best = 0.0;
        for step in near.max(1)..=far.min(n) {
            let bent = (step as f64 / period).ln();
            let score = total[n - step] - 100.0 * bent * bent;
            if score > best {
                best = score;
                before[n] = n - step;
            }
        }
        total[n] = own + best;
    }
    let tail = onset.len().saturating_sub(far.max(1));
    let Some(mut at) = (tail..onset.len()).max_by(|a, b| total[*a].total_cmp(&total[*b])) else {
        return Vec::new();
    };
    let mut path = vec![at];
    while before[at] != usize::MAX {
        at = before[at];
        path.push(at);
    }
    path.reverse();
    path
}

/// The map of a decoded song (mono, `RATE`).
pub fn analyse(samples: &[f32]) -> SongMap {
    let seconds = (samples.len() as f64 / RATE as f64 * 1000.0).round() / 1000.0;
    let nothing = |seconds| SongMap {
        seconds,
        bpm: None,
        beats: Vec::new(),
        bars: Vec::new(),
    };
    let bands = spectrum(samples);
    let onset = onsets(&bands, 0..BANDS);
    let Some(period) = period(&onset) else {
        return nothing(seconds);
    };
    let beats = beats(&onset, period);
    if beats.len() < 8 {
        return nothing(seconds);
    }
    // The bar starts on the beat of four where the low notes come in most often.
    let low = onsets(&bands, 0..BANDS / 4);
    let hit = |at: usize| {
        low[at.saturating_sub(3)..(at + 4).min(low.len())]
            .iter()
            .copied()
            .fold(0.0, f32::max)
    };
    let first = (0..4)
        .max_by(|a, b| {
            let sum = |k: usize| {
                let v: Vec<f32> = beats.iter().skip(k).step_by(4).map(|n| hit(*n)).collect();
                v.iter().sum::<f32>() / v.len().max(1) as f32
            };
            sum(*a).total_cmp(&sum(*b))
        })
        .unwrap_or(0);
    let starts: Vec<usize> = beats.iter().skip(first).step_by(4).copied().collect();
    // Mean sound of each bar; the change at a bar compares the four bars before it with the four after it.
    let sound: Vec<[f32; BANDS]> = starts
        .iter()
        .enumerate()
        .map(|(n, from)| {
            let to = starts.get(n + 1).copied().unwrap_or(bands.len());
            let part = &bands[*from..to.max(from + 1).min(bands.len())];
            std::array::from_fn(|b| {
                part.iter().map(|v| v[b]).sum::<f32>() / part.len().max(1) as f32
            })
        })
        .collect();
    let mean = |list: &[[f32; BANDS]], b: usize| {
        list.iter().map(|v| v[b]).sum::<f32>() / list.len().max(1) as f32
    };
    let raw: Vec<f32> = (0..sound.len())
        .map(|n| {
            if n == 0 {
                return 0.0;
            }
            let (a, b) = (
                &sound[n.saturating_sub(4)..n],
                &sound[n..(n + 4).min(sound.len())],
            );
            (0..BANDS)
                .map(|k| (mean(a, k) - mean(b, k)).powi(2))
                .sum::<f32>()
                .sqrt()
        })
        .collect();
    let top = raw.iter().copied().fold(0.0, f32::max).max(1e-6);
    let at = |hop: usize| ((hop as f64 * STEP).min(seconds) * 1000.0).round() / 1000.0;
    let steps = beats.len() - 1;
    let beat = (beats[steps] - beats[0]) as f64 * STEP / steps as f64;
    SongMap {
        seconds,
        bpm: Some((600.0 / beat).round() / 10.0),
        beats: beats.iter().map(|n| at(*n)).collect(),
        bars: starts
            .iter()
            .zip(&raw)
            .map(|(n, change)| Bar {
                at: at(*n),
                change: (f64::from(change / top) * 1000.0).round() / 1000.0,
            })
            .collect(),
    }
}

/// Decodes a song to a new file of mono 32-bit samples at `rate`; returns its length. The same file checks as the mix; at most `MAX_SECONDS`.
pub(crate) fn decode_to(path: &Path, rate: usize, raw: &Path) -> Result<f64, String> {
    let seconds = crate::movie_mix::audio_seconds(&path.to_string_lossy())?;
    if seconds > MAX_SECONDS {
        return Err("MOVIE_SONG_LONG".into());
    }
    let mut command = Command::new(crate::managed_tools::program("ffmpeg"));
    command
        .args(["-hide_banner", "-nostdin", "-v", "error"])
        .args(["-protocol_whitelist", "file", "-i"])
        .arg(path)
        .args(["-map", "0:a:0", "-ac", "1", "-ar"])
        .arg(rate.to_string())
        .args(["-f", "f32le", "-n"])
        .arg(raw);
    crate::video_post::run_encode(command, Duration::from_secs(180), &AtomicBool::new(false))
        .map_err(|e| {
            if e.starts_with("VIDEO_TOOL_MISSING") {
                "MOVIE_MIX_TOOL".to_string()
            } else {
                "MOVIE_SONG_READ".to_string()
            }
        })?;
    Ok(seconds)
}
fn decode(path: &Path) -> Result<Vec<f32>, String> {
    let folder = tempfile::tempdir().map_err(|_| "MOVIE_SONG_READ".to_string())?;
    let raw = folder.path().join("song.f32");
    decode_to(path, RATE, &raw)?;
    let bytes = std::fs::read(&raw).map_err(|_| "MOVIE_SONG_READ".to_string())?;
    Ok(bytes
        .chunks_exact(4)
        .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .map(|v| if v.is_finite() { v } else { 0.0 })
        .collect())
}
pub fn song_map(path: &Path) -> Result<SongMap, String> {
    let samples = decode(path)?;
    if samples.len() < RATE * 2 {
        return Err("MOVIE_SONG_SHORT".into());
    }
    Ok(analyse(&samples))
}
fn report(result: &Result<SongMap, String>) {
    let line = match result {
        Ok(m) => format!(
            "INFO: Movie Maker listened to the song seconds={:.1} bpm={} bars={}",
            m.seconds,
            m.bpm.map_or("none".into(), |b| b.to_string()),
            m.bars.len()
        ),
        Err(code) => format!("WARN: Movie Maker could not read the song code={code}"),
    };
    crate::logs::push(crate::logs::Source::Deas, &line);
}
/// Tempo, beats, bars and section changes of a music file.
#[tauri::command]
pub async fn native_movie_song_map(path: String) -> Result<SongMap, String> {
    let out = tauri::async_runtime::spawn_blocking(move || song_map(Path::new(&path)))
        .await
        .map_err(|_| "MOVIE_SONG_READ".to_string())?;
    report(&out);
    out
}

#[cfg(test)]
#[path = "movie_song_tests.rs"]
mod tests;
