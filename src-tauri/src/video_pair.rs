//! Two videos in one libmpv player (PLAN R-01). The player decodes both on one clock and packs every pair of frames side by
//! side (A left, B right); `video_pair_gl.rs` draws the chosen view of that picture, so the view, the divider and the zoom
//! change without decoding or filtering anything again, also while paused.
use crate::tve_finish::ClipInfo;
use serde::Deserialize;
use std::path::PathBuf;

/// Longest side of one packed picture; larger clips are compared at this size.
const MAX_EDGE: u32 = 4096;
pub const MAX_ZOOM: f64 = 16.0;

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Mode {
    Side,
    Wipe,
    Blend,
    Difference,
}
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Sound {
    A,
    B,
    Off,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Pair {
    /// The longer clip is the player's own file, so its length is the comparison's.
    pub main: PathBuf,
    pub external: PathBuf,
    /// `lavfi-complex`: both pictures fitted into `width`×`height`, packed A|B.
    pub graph: String,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    /// mpv's audio track of A and B; `None` = that clip has no sound.
    pub audio: [Option<usize>; 2],
}

/// The larger picture sets the size; the other one is fitted into it whole.
fn canvas(a: &ClipInfo, b: &ClipInfo) -> (u32, u32) {
    let area = |i: &ClipInfo| i.width as u64 * i.height as u64;
    let big = if area(b) > area(a) { b } else { a };
    let scale = 1.0f64.min(MAX_EDGE as f64 / big.width.max(big.height) as f64);
    // The tiny offset keeps an exact size exact: 7681 · (4096/7681) is 4095.999….
    let even = |n: u32| (((n as f64 * scale + 0.01) / 2.0).floor() as u32).max(1) * 2;
    (even(big.width), even(big.height))
}

/// `streams` = how many audio tracks each file has (mpv numbers the main file's tracks first).
pub fn pair(a: &ClipInfo, b: &ClipInfo, streams: [usize; 2]) -> Pair {
    let swapped = b.seconds > a.seconds;
    let (width, height) = canvas(a, b);
    let rate = |i: &ClipInfo| i.fps_numerator as f64 / i.fps_denominator as f64;
    let fast = if rate(b) > rate(a) { b } else { a };
    let fit = format!(
        "fps={}/{},scale={width}:{height}:force_original_aspect_ratio=decrease:force_divisible_by=2:out_color_matrix=bt709:out_range=tv,pad={width}:{height}:(ow-iw)/2:(oh-ih)/2,setsar=1,format=yuv420p",
        fast.fps_numerator, fast.fps_denominator
    );
    let (va, vb) = if swapped { (2, 1) } else { (1, 2) };
    let first = streams[usize::from(swapped)];
    let track = |index: usize| {
        (streams[index] > 0).then_some(if (index == 1) == swapped {
            1
        } else {
            first + 1
        })
    };
    let (main, external) = if swapped { (b, a) } else { (a, b) };
    Pair {
        main: PathBuf::from(&main.path),
        external: PathBuf::from(&external.path),
        // hstack holds the last frame of the clip that ends first.
        graph: format!("[vid{va}]{fit}[a];[vid{vb}]{fit}[b];[a][b]hstack=inputs=2:shortest=0[vo]"),
        width,
        height,
        fps: rate(fast),
        audio: [track(0), track(1)],
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// What of the packed picture is shown, and how.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct View {
    pub mode: Mode,
    /// Divider position (wipe), share of B (blend) or brightening of the difference, each 0–1.
    pub amount: f64,
    pub zoom: f64,
    /// Middle of the shown part, 0–1 in one clip's picture.
    pub centre: (f64, f64),
}
impl Default for View {
    fn default() -> Self {
        Self {
            mode: Mode::Side,
            amount: 0.5,
            zoom: 1.0,
            centre: (0.5, 0.5),
        }
    }
}
impl View {
    /// The shown picture's size: two panes beside each other, or one.
    pub fn size(&self, pair: &Pair) -> (u32, u32) {
        let panes = if self.mode == Mode::Side { 2 } else { 1 };
        (pair.width * panes, pair.height)
    }
    /// The picture centred in an area of the same units, never distorted.
    pub fn place(&self, pair: &Pair, width: f64, height: f64) -> Rect {
        let (w, h) = self.size(pair);
        let scale = (width / w as f64).min(height / h as f64);
        let (w, h) = (w as f64 * scale, h as f64 * scale);
        Rect {
            x: (width - w) / 2.0,
            y: (height - h) / 2.0,
            width: w,
            height: h,
        }
    }
    fn pane(&self, r: Rect) -> f64 {
        r.width / if self.mode == Mode::Side { 2.0 } else { 1.0 }
    }
    fn clamp(&mut self) {
        let edge = 0.5 / self.zoom;
        self.centre.0 = self.centre.0.clamp(edge, 1.0 - edge);
        self.centre.1 = self.centre.1.clamp(edge, 1.0 - edge);
    }
    /// Zoom by `factor`, keeping the picture point under (`x`, `y`) in place. Both clips move together.
    pub fn zoom_at(&mut self, r: Rect, x: f64, y: f64, factor: f64) {
        if r.width <= 0.0 || r.height <= 0.0 || !factor.is_finite() {
            return;
        }
        let pane = self.pane(r);
        let u = ((x - r.x).clamp(0.0, r.width - 0.001) % pane) / pane - 0.5;
        let v = ((y - r.y) / r.height).clamp(0.0, 1.0) - 0.5;
        let next = (self.zoom * factor).clamp(1.0, MAX_ZOOM);
        self.centre.0 += u / self.zoom - u / next;
        self.centre.1 += v / self.zoom - v / next;
        self.zoom = next;
        self.clamp();
    }
    pub fn pan(&mut self, r: Rect, dx: f64, dy: f64) {
        if r.width <= 0.0 || r.height <= 0.0 {
            return;
        }
        self.centre.0 -= dx / self.pane(r) / self.zoom;
        self.centre.1 -= dy / r.height / self.zoom;
        self.clamp();
    }
    /// Puts the wipe divider at `x`.
    pub fn divide(&mut self, r: Rect, x: f64) {
        if r.width > 0.0 {
            self.amount = ((x - r.x) / r.width).clamp(0.0, 1.0);
        }
    }
    pub fn fit(&mut self) {
        self.zoom = 1.0;
        self.centre = (0.5, 0.5);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clip(path: &str, width: u32, height: u32, fps: u32, seconds: f64) -> ClipInfo {
        ClipInfo {
            path: path.into(),
            name: path.into(),
            seconds,
            width,
            height,
            fps_numerator: fps,
            fps_denominator: 1,
            has_audio: true,
            video_codec: "h264".into(),
            pixel_format: "yuv420p".into(),
            audio_codec: None,
            sample_rate: None,
            channels: None,
            color_space: None,
            quarter_turns: 0,
        }
    }

    #[test]
    fn the_longer_clip_leads_and_a_stays_left() {
        let a = clip("/a.mp4", 640, 360, 24, 2.0);
        let b = clip("/b.mp4", 1920, 1080, 60, 5.0);
        let p = pair(&a, &b, [1, 2]);
        assert_eq!(p.main, PathBuf::from("/b.mp4"));
        assert_eq!((p.width, p.height, p.fps), (1920, 1080, 60.0));
        // B is the player's own file here, so A is its second video and its third sound track.
        assert!(p.graph.starts_with("[vid2]fps=60/1,scale=1920:1080:"));
        assert!(p.graph.contains("[a];[vid1]fps=60/1"));
        assert_eq!(p.audio, [Some(3), Some(1)]);
        let p = pair(&b, &a, [2, 0]);
        assert_eq!(p.main, PathBuf::from("/b.mp4"));
        assert!(p.graph.starts_with("[vid1]"));
        assert_eq!(p.audio, [Some(1), None]);
        assert_eq!(pair(&b, &a, [0, 1]).audio, [None, Some(1)]);
        let huge = clip("/c.mp4", 7681, 4321, 24, 1.0);
        assert_eq!(pair(&huge, &a, [0, 0]).width, 4096);
        assert_eq!(pair(&huge, &a, [0, 0]).height, 2304);
    }

    #[test]
    fn zoom_keeps_the_point_under_the_pointer_in_both_panes() {
        let p = pair(
            &clip("/a", 100, 100, 24, 1.0),
            &clip("/b", 100, 100, 24, 1.0),
            [0, 0],
        );
        let mut v = View::default();
        let r = v.place(&p, 400.0, 400.0);
        assert_eq!((r.x, r.y, r.width, r.height), (0.0, 100.0, 400.0, 200.0));
        let shown = |v: &View, u: f64, w: f64| {
            (
                v.centre.0 + (u - 0.5) / v.zoom,
                v.centre.1 + (w - 0.5) / v.zoom,
            )
        };
        // (250, 150) is a quarter into the right pane both ways.
        let before = shown(&v, 0.25, 0.25);
        v.zoom_at(r, 250.0, 150.0, 4.0);
        let after = shown(&v, 0.25, 0.25);
        assert!((before.0 - after.0).abs() < 1e-9 && (before.1 - after.1).abs() < 1e-9);
        // Panning stops at the edges and zooming out ends at the whole picture.
        v.pan(r, 10_000.0, -10_000.0);
        assert_eq!(v.centre, (0.125, 0.875));
        v.zoom_at(r, 0.0, 0.0, 0.0001);
        assert_eq!((v.zoom, v.centre), (1.0, (0.5, 0.5)));
        v.mode = Mode::Wipe;
        let r = v.place(&p, 400.0, 200.0);
        assert_eq!((r.x, r.width), (100.0, 200.0));
        v.divide(r, 150.0);
        assert_eq!(v.amount, 0.25);
        v.divide(r, -50.0);
        assert_eq!(v.amount, 0.0);
    }
}
