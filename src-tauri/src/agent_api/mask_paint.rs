//! PR14: the mask painter — the server-side rasterizer behind `POST /v1/masks/paint`.
//!
//! One closed JSON grammar in, one content-addressed mask PNG out: a black canvas
//! (PRESERVE) is stamped WHITE (EDIT — the DEAS mask law, no invert), the stamps are
//! the brush (round / rect / ellipse / line capsules along polylines) and the solid
//! rects, the optional global blur mirrors the row chain's `ImageBlur` convention, and
//! the bytes ride the EXISTING content-addressed buffer write (this module mints the
//! raster; the ledger, the live-row guard, the dedup and the collision law are
//! inherited whole — PR12 decisions 1+7).
//!
//! # Conventions (the ruling set, 2026-12-15)
//!
//! - Polarity: WHITE = EDIT, black = preserve, no invert. All-white and all-black
//!   rasters are ACCEPTED with no special law; the row-time behavior of an all-black
//!   mask is UNMEASURED and the caller's geometry wall / reader QC are the guards.
//! - Pixels are sampled at their integer lattice point `(x, y)`; a stamp or capsule
//!   of diameter/`size` covers a pixel when its distance to the stamp center /
//!   segment is `<= size/2` INCLUSIVE. The stamp geometry (round/rect/ellipse) is
//!   EXACT INTEGER (`4*d^2 <= size^2` — no float boundary at the stamp edge); the
//!   `line` capsule's distance-to-segment test rides f64 (deterministic IEEE 754;
//!   canvas-scale segments are exact to ~1e-11 px, pathological i32-spanning ones
//!   to ~1e-3 px — the boundary is deterministic either way, which is the law).
//! - Step law: stamps ride each polyline segment at spacing
//!   `step = max(1, minor/4)` (integer division) — round/line: `minor = size`,
//!   rect: `minor = min(width, height)`, ellipse: `minor = round(size*ratio)`
//!   clamped to `>= 1`. `line` SKIPS stamping entirely: an exact per-segment
//!   capsule (distance-to-segment test, round caps). Stamps combine by per-pixel
//!   MAX (white wins); the rects are solid hard-edged fills regardless of type.
//! - The ellipse's major axis is horizontal (`size`) and the minor axis vertical
//!   (`size*ratio`); `ratio = 1.0` is a circle. The default ratio 0.5 stays: an
//!   ellipse brush looks elliptical (R18 — the owner call if he meant
//!   circles-by-default is flagged in the leg report).
//! - Blur: the row chain runs `ImageBlur(blur_radius=n, sigma=1)` and the stock
//!   node (ComfyUI `nodes_post_processing.py`) builds a normalized Gaussian over a
//!   +/-n window with REFLECT padding — the effective pixel sigma IS n. The door
//!   mirrors it: separable 1D weights `w(k) prop exp(-k^2/(2n^2))`, k = -n..n,
//!   normalized, quantized to fixed-point u16 (sum EXACTLY 65536, the rounding
//!   residual rides the center weight), the per-pixel convolution runs in pure
//!   INTEGER arithmetic (deterministic — same spec twice is the same bytes),
//!   reflect padding per axis (reproduces the 2D kernel exactly — the Gaussian is
//!   separable). blur = 0 and absent blur are both legal and both crisp.
//! - Work bound: the canvas law alone is NOT a work bound — stamping work scales
//!   with polyline length x brush size, and a stroke's points may sit far outside
//!   the canvas. The door estimates the raster work in saturating u64 BEFORE
//!   spending CPU (stamps x stamp area per segment, capsule bbox area per line
//!   segment — each stamp counted at its FULL bbox area, the upper bound: a
//!   clipped-area-only count would zero out an out-of-canvas stamp and let a long
//!   polyline pass the cap while iterating billions of clipped-out stamp
//!   placements) and refuses over 2^28. Consecutive duplicate points collapse
//!   before counting; every stamp's bbox is clipped against the canvas in O(1)
//!   before the pixel loop.
//!
//! # Determinism
//!
//! Same spec in, same bytes out: integer-exact stamp geometry, fixed-point integer
//! blur, and the `png` crate (exact-pinned `=0.17.16`, no timestamp chunks). The
//! golden-byte pins below lock it.

use png::{BitDepth, ColorType, Encoder};
use serde::{Deserialize, Serialize};

use super::mask_ledger::{self, MaskLane};

/// The paint body's FIXED cap (R14): 4 MiB, not `caps::resolve` — the cap is not
/// guard-configurable, and there is no batch split (one raster = one mask).
pub(crate) const MAX_PAINT_BODY: usize = 4 * 1024 * 1024;
/// The points-per-stroke bound (R1): 1..=1000 per stroke.
pub(crate) const MAX_STROKE_POINTS: usize = 1000;
/// The per-call element bound (amendment v3, owner's law): `strokes` 1..=10 and
/// `rects` 0..=10 — one constant so no array is unbounded.
pub(crate) const MAX_PAINT_ELEMENTS: usize = 10;
/// The raster-work ceiling (R1): 2^28 estimated stamp-pixels.
pub(crate) const MAX_PAINT_WORK: u64 = 1 << 28;
/// The blur edge ceiling, the maskBlur row law reused (jobs.rs:741-755).
pub(crate) const MAX_PAINT_BLUR: i64 = 31;
/// The ellipse ratio's closed range (amendment v2).
pub(crate) const RATIO_MIN: f64 = 0.05;
pub(crate) const RATIO_MAX: f64 = 1.0;
/// The ellipse's default ratio: an ellipse brush looks elliptical (R18).
pub(crate) const DEFAULT_RATIO: f64 = 0.5;

/// The brush type's closed vocabulary (amendment v2). `round` is the default when
/// `type` is absent; the word applies to STROKES only — the rects are ALWAYS solid
/// fills regardless of type, and `line` with rects-only is legal and inert.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum BrushType {
    Round,
    Rect,
    Ellipse,
    Line,
}

impl BrushType {
    /// The wire word: the closed vocabulary's lowercase form, one home (the
    /// echo rides it; the serde vocabulary and the echo can never drift).
    pub(crate) fn word(self) -> &'static str {
        match self {
            BrushType::Round => "round",
            BrushType::Rect => "rect",
            BrushType::Ellipse => "ellipse",
            BrushType::Line => "line",
        }
    }
}

/// The brush spec: one brush per door call (a per-stroke override is a LATER
/// extension). `width`/`height` shape the `rect` stamp (default `size` x `size`);
/// `ratio` shapes the `ellipse` stamp (minor = `size` x ratio, default 0.5).
/// The fields are inert under the types they do not shape (documented, not
/// refused — the same posture R11 sets for `line` with rects-only).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct BrushSpec {
    /// The closed type vocabulary; absent resolves to `round`.
    #[serde(rename = "type", default)]
    pub(crate) kind: Option<BrushType>,
    /// The brush size: an integer 8..=8192 (the round/line diameter, the rect
    /// default edge, the ellipse major axis).
    pub(crate) size: i64,
    /// The rect stamp's width (default `size`).
    #[serde(default)]
    pub(crate) width: Option<i64>,
    /// The rect stamp's height (default `size`).
    #[serde(default)]
    pub(crate) height: Option<i64>,
    /// The ellipse ratio 0.05..=1.0 (minor = size x ratio; default 0.5).
    #[serde(default)]
    pub(crate) ratio: Option<f64>,
}

/// One solid rect fill: integer pixels, FULLY INSIDE the canvas (R9) — the
/// stroke stamps are the clipping case, the rects are not.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RectSpec {
    pub(crate) x: i64,
    pub(crate) y: i64,
    pub(crate) width: i64,
    pub(crate) height: i64,
}

/// One polyline stroke: 1..=1000 integer points (floats refuse by shape, the
/// hint names the law); each coordinate in i32 range. A stroke whose stamps all
/// fall outside the canvas is LEGAL and paints nothing.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct StrokeSpec {
    pub(crate) points: Vec<[i64; 2]>,
}

/// The paint door's closed body grammar (R7): EXACTLY these keys, unknown keys
/// refuse BY NAME (`deny_unknown_fields` + the serde error text + the house
/// closed-grammar hint). The query string is ignored — the body is the grammar.
/// Duplicate JSON keys are last-wins (the serde precedent; no wall).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct PaintRequest {
    /// The lane word: the closed pair, parsed through the ledger's own home.
    pub(crate) lane: String,
    /// The slot: a JSON integer 1..=10 (the canonical-text no-leading-zero law
    /// is a TEXT-QUERY law and does not apply here — R21). Absent = the
    /// ledger's auto law (lowest free, else oldest).
    #[serde(default)]
    pub(crate) slot: Option<i64>,
    /// The canvas width: the FULL canvas law on the REQUESTED dims (R5 — the
    /// %8 alignment is not a free choice: the sibling byte door refuses
    /// non-%8 mask uploads; one family, one law).
    pub(crate) width: i64,
    /// The canvas height.
    pub(crate) height: i64,
    /// The brush: REQUIRED (R7).
    pub(crate) brush: BrushSpec,
    /// The solid rect fills: 0..=10, empty LEGAL beside a non-empty strokes.
    #[serde(default)]
    pub(crate) rects: Option<Vec<RectSpec>>,
    /// The brush strokes: 1..=10 when present; an EMPTY array refuses by its
    /// own bound (R8).
    #[serde(default)]
    pub(crate) strokes: Option<Vec<StrokeSpec>>,
    /// The baked blur: an integer 0..=31 AND smaller than the canvas's min edge
    /// (R12). Absent resolves to 0 (crisp) in the echo.
    #[serde(default)]
    pub(crate) blur: Option<i64>,
    /// The ERASER brush (owner 2026-12-17): a SECOND brush whose stamps/rects
    /// SUBTRACT (set to PRESERVE/black) from the canvas instead of adding. Applied
    /// after the add stamps and before the blur, so an erased edge feathers with
    /// the added one. Absent = no erase.
    #[serde(default)]
    pub(crate) eraser: Option<BrushSpec>,
    /// The eraser's solid rect fills (subtract): 0..=10, FULLY INSIDE.
    #[serde(default)]
    pub(crate) erase_rects: Option<Vec<RectSpec>>,
    /// The eraser's strokes (subtract): 1..=10 when present.
    #[serde(default)]
    pub(crate) erase_strokes: Option<Vec<StrokeSpec>>,
    /// The BASE mask (owner 2026-12-17): an existing mask placement
    /// (`deas-masks/<sha>.png`) the raster starts FROM instead of a black canvas,
    /// so an eraser can cut a previously-minted mask. Decoded grayscale; its dims
    /// must equal the canvas. Absent = a fresh black canvas.
    #[serde(default)]
    pub(crate) base: Option<String>,
    /// The OPACITY (owner 2026-12-17): 0..=1, scales the final white toward gray so
    /// the inpaint applies a proportionally weaker edit (the mask chain's float
    /// blend honors a partial mask). Absent = 1.0 (full).
    #[serde(default)]
    pub(crate) opacity: Option<f64>,
}

impl BrushSpec {
    /// The resolved brush type: absent resolves to `round` (R7).
    pub(crate) fn resolved_type(&self) -> BrushType {
        self.kind.unwrap_or(BrushType::Round)
    }

    /// The rect stamp's dimensions: `width`/`height` when given, `size` x `size`
    /// when not (amendment v2).
    pub(crate) fn rect_dims(&self) -> (i64, i64) {
        (
            self.width.unwrap_or(self.size),
            self.height.unwrap_or(self.size),
        )
    }

    /// The ellipse's minor axis in pixels: `round(size*ratio)` clamped to >= 1
    /// (the ratio's closed range keeps the product >= 0.4; the clamp keeps the
    /// stamp geometry well-defined at the extreme). `ratio` absent = 0.5 (R18).
    pub(crate) fn ellipse_minor(&self) -> i64 {
        let ratio = self.ratio.unwrap_or(DEFAULT_RATIO);
        (((self.size as f64) * ratio + 0.5) as i64).max(1)
    }

    /// The step law's `minor` axis per type (R6): round/line `size`, rect
    /// `min(width, height)`, ellipse `round(size*ratio)`.
    fn step_minor(&self) -> i64 {
        match self.resolved_type() {
            BrushType::Rect => {
                let (width, height) = self.rect_dims();
                width.min(height)
            }
            BrushType::Ellipse => self.ellipse_minor(),
            _ => self.size,
        }
    }

    /// The step law itself: `step = max(1, minor/4)`, integer division (R6).
    pub(crate) fn step(&self) -> i64 {
        (self.step_minor() / 4).max(1)
    }
}

/// The grammar laws, ONE wall (R15): every refusal is `bodyInvalid` and names
/// the law it broke. Returns the resolved lane. The work bound is the grammar
/// wall's last clause ([`work_estimate`] + the door's cap check) — it rides the
/// same wall class because it refuses before any CPU is spent.
pub(crate) fn validate(req: &PaintRequest) -> Result<MaskLane, String> {
    let lane = mask_ledger::lane_from_word(&req.lane).ok_or_else(|| {
        format!(
            "unknown lane '{}'; the closed vocabulary is {}",
            req.lane,
            mask_ledger::MASK_LANES.join("|")
        )
    })?;
    if let Some(slot) = req.slot {
        if !(1..=i64::from(mask_ledger::SLOTS_PER_LANE)).contains(&slot) {
            return Err(format!(
                "the slot is refused ({slot}); the closed grammar is a JSON integer 1..={} (the canonical-text no-leading-zero law is a text-query law and does not apply to the JSON body)",
                mask_ledger::SLOTS_PER_LANE
            ));
        }
    }
    // The canvas law on the REQUESTED dims (R5): the stock predicates, not
    // check_pixels — the header parse passes silently on failure, and the
    // rasterizer's own PNG always parses, so the law rides the request.
    for (field, edge) in [("width", req.width), ("height", req.height)] {
        if edge < 0 || !crate::jobs::canvas_edge_ok(edge as u64) {
            return Err(format!(
                "the canvas {field} is refused ({edge}): the canvas law is an integer 8..=8192 aligned to 8 (the stock canvas law the render arms enforce, and the same law the sibling byte door runs on mask uploads)"
            ));
        }
    }
    if !crate::jobs::canvas_pixels_ok(req.width as u64, req.height as u64) {
        return Err(format!(
            "the canvas {}x{} exceeds the 16.7M pixel ceiling (the stock canvas law)",
            req.width, req.height
        ));
    }
    // The brush: size, the rect stamp's dims, the ellipse ratio.
    if !(8..=8192).contains(&req.brush.size) {
        return Err(format!(
            "brush.size is refused ({}): an integer 8..=8192 (the round/line diameter, the rect default edge, the ellipse major axis)",
            req.brush.size
        ));
    }
    for (field, value) in [
        ("brush.width", req.brush.width),
        ("brush.height", req.brush.height),
    ] {
        if let Some(value) = value {
            if value < 1 {
                return Err(format!(
                    "{field} is refused ({value}): the rect stamp's edges are integers >= 1 (absent = brush.size)"
                ));
            }
        }
    }
    if let Some(ratio) = req.brush.ratio {
        if !ratio.is_finite() || !(RATIO_MIN..=RATIO_MAX).contains(&ratio) {
            return Err(format!(
                "brush.ratio is refused ({ratio}): a finite number {RATIO_MIN}..={RATIO_MAX} (the ellipse minor axis = size x ratio; 1.0 is a circle, the default 0.5 stays elliptical)"
            ));
        }
    }
    // The rects: 0..=10, FULLY INSIDE the canvas, integer >= 1 (R9). The stroke
    // stamps are the clipping case — a brush at the edge legitimately paints a
    // partial arc; the rects are not.
    if let Some(rects) = &req.rects {
        if rects.len() > MAX_PAINT_ELEMENTS {
            return Err(format!(
                "rects carries {} elements; the closed cap is 0..={} per call (the owner's stroke cap, mirrored for symmetry)",
                rects.len(),
                MAX_PAINT_ELEMENTS
            ));
        }
        for (index, rect) in rects.iter().enumerate() {
            if rect.width < 1 || rect.height < 1 {
                return Err(format!(
                    "rects[{index}] is refused: the fill's width/height are integers >= 1"
                ));
            }
            if rect.x < 0
                || rect.y < 0
                || rect.x + rect.width > req.width
                || rect.y + rect.height > req.height
            {
                return Err(format!(
                    "rects[{index}] does not lie fully inside the {}x{} canvas: 0 <= x, x+width <= width, 0 <= y, y+height <= height (the rects are the hard-edged solid fills; the stroke stamps are the clipping case)",
                    req.width, req.height
                ));
            }
        }
    }
    // The strokes: 1..=10, points 1..=1000, integer pairs in i32 range (R8,
    // R10, R1). An EMPTY strokes array refuses by its own bound.
    if let Some(strokes) = &req.strokes {
        if strokes.is_empty() || strokes.len() > MAX_PAINT_ELEMENTS {
            return Err(format!(
                "strokes is refused ({} element(s)); the closed grammar is 1..={} per call (the owner's law: up to {} brush strokes in one call)",
                strokes.len(),
                MAX_PAINT_ELEMENTS,
                MAX_PAINT_ELEMENTS
            ));
        }
        for (index, stroke) in strokes.iter().enumerate() {
            if stroke.points.is_empty() || stroke.points.len() > MAX_STROKE_POINTS {
                return Err(format!(
                    "strokes[{index}].points is refused ({} point(s)); the closed grammar is 1..={} points per stroke",
                    stroke.points.len(),
                    MAX_STROKE_POINTS
                ));
            }
            for (point_index, point) in stroke.points.iter().enumerate() {
                if point
                    .iter()
                    .any(|coord| *coord < i64::from(i32::MIN) || *coord > i64::from(i32::MAX))
                {
                    return Err(format!(
                        "strokes[{index}].points[{point_index}] carries a coordinate outside the i32 range; coordinates are clipped to the canvas, so a point far outside paints nothing"
                    ));
                }
            }
        }
    }
    // The blur: 0..=31 AND smaller than the canvas's min edge (R12 — the
    // maskBlur row law reused; the canvas is the source-size proxy via the
    // geometry wall).
    if let Some(blur) = req.blur {
        let min_edge = req.width.min(req.height);
        if !((0..=MAX_PAINT_BLUR).contains(&blur)) || blur >= min_edge {
            return Err(format!(
                "blur is refused ({blur}): an integer 0..=31 AND smaller than the canvas's min edge ({min_edge}) — the maskBlur row law reused; blur 31 needs a canvas whose min edge is at least 32"
            ));
        }
    }
    // The eraser brush: the SAME laws as the add brush, under its own prefix.
    if let Some(eraser) = &req.eraser {
        if !(8..=8192).contains(&eraser.size) {
            return Err(format!(
                "eraser.size is refused ({}): an integer 8..=8192 (the eraser is a brush like the add brush; the round/line diameter, the rect default edge, the ellipse major axis)",
                eraser.size
            ));
        }
        for (field, value) in [
            ("eraser.width", eraser.width),
            ("eraser.height", eraser.height),
        ] {
            if let Some(value) = value {
                if value < 1 {
                    return Err(format!(
                        "{field} is refused ({value}): the eraser rect stamp's edges are integers >= 1 (absent = eraser.size)"
                    ));
                }
            }
        }
        if let Some(ratio) = eraser.ratio {
            if !ratio.is_finite() || !(RATIO_MIN..=RATIO_MAX).contains(&ratio) {
                return Err(format!(
                    "eraser.ratio is refused ({ratio}): a finite number {RATIO_MIN}..={RATIO_MAX}"
                ));
            }
        }
    }
    // The eraser's rects: 0..=10, FULLY INSIDE, integer >= 1 (the add rects' law).
    if let Some(rects) = &req.erase_rects {
        if rects.len() > MAX_PAINT_ELEMENTS {
            return Err(format!(
                "eraseRects carries {} elements; the closed cap is 0..={} per call",
                rects.len(),
                MAX_PAINT_ELEMENTS
            ));
        }
        for (index, rect) in rects.iter().enumerate() {
            if rect.width < 1 || rect.height < 1 {
                return Err(format!(
                    "eraseRects[{index}] is refused: the fill's width/height are integers >= 1"
                ));
            }
            if rect.x < 0
                || rect.y < 0
                || rect.x + rect.width > req.width
                || rect.y + rect.height > req.height
            {
                return Err(format!(
                    "eraseRects[{index}] does not lie fully inside the {}x{} canvas",
                    req.width, req.height
                ));
            }
        }
    }
    // The eraser's strokes: 1..=10, points 1..=1000, i32-range coords (the add
    // strokes' law).
    if let Some(strokes) = &req.erase_strokes {
        if strokes.is_empty() || strokes.len() > MAX_PAINT_ELEMENTS {
            return Err(format!(
                "eraseStrokes is refused ({} element(s)); the closed grammar is 1..={} per call",
                strokes.len(),
                MAX_PAINT_ELEMENTS
            ));
        }
        for (index, stroke) in strokes.iter().enumerate() {
            if stroke.points.is_empty() || stroke.points.len() > MAX_STROKE_POINTS {
                return Err(format!(
                    "eraseStrokes[{index}].points is refused ({} point(s)); the closed grammar is 1..={} points per stroke",
                    stroke.points.len(),
                    MAX_STROKE_POINTS
                ));
            }
            for (point_index, point) in stroke.points.iter().enumerate() {
                if point
                    .iter()
                    .any(|coord| *coord < i64::from(i32::MIN) || *coord > i64::from(i32::MAX))
                {
                    return Err(format!(
                        "eraseStrokes[{index}].points[{point_index}] carries a coordinate outside the i32 range"
                    ));
                }
            }
        }
    }
    // The eraser law (red-team W1): eraseStrokes RIDE the eraser brush's geometry -
    // rasterize's erase arm needs the brush to stamp along each polyline, so without
    // an `eraser` block the strokes are a SILENT NO-OP (the door used to answer
    // ok:true having painted nothing). Refuse BY NAME. eraseRects needs no eraser
    // (it is a solid subtract fill) and stays standalone.
    if req
        .erase_strokes
        .as_ref()
        .is_some_and(|strokes| !strokes.is_empty())
        && req.eraser.is_none()
    {
        return Err(
            "eraseStrokes is refused: the strokes ride the eraser brush's geometry - give the body an \"eraser\" block (size, and width/height/ratio for a rect stamp) or drop eraseStrokes (eraseRects needs no eraser)".to_owned(),
        );
    }
    // The base: a non-empty placement that passes the MASK NAME law (red-team C2):
    // the same name law the regions' mask locator rides - uuid or 64-lowercase-hex
    // stem under deas-masks/ - so traversal, absolute form and foreign names refuse
    // HERE, at the grammar wall, before the route's containment walk ever runs.
    if let Some(base) = &req.base {
        if base.trim().is_empty() {
            return Err(
                "base is refused (it is empty): an existing mask placement (deas-masks/<sha>.png) the raster starts from".to_owned(),
            );
        }
        if !crate::jobs::mask_name(base) {
            return Err(format!(
                "base is refused ('{base}'): a mask placement under the mask NAME law (deas-masks/<uuid>.png or deas-masks/<64-lowercase-hex>.png) - traversal, absolute form and foreign names refuse by name"
            ));
        }
    }
    // The opacity: 0..=1 finite.
    if let Some(opacity) = req.opacity {
        if !opacity.is_finite() || !(0.0..=1.0).contains(&opacity) {
            return Err(format!(
                "opacity is refused ({opacity}): a finite number 0..=1 (the mask's strength; 1 is full, a lower value scales the white toward gray so the inpaint applies a proportionally weaker edit)"
            ));
        }
    }
    // At least one of rects/strokes/eraseRects/eraseStrokes, or a base (R8): a call
    // with nothing to paint AND no base refuses, naming the law.
    let has_rects = req.rects.as_ref().is_some_and(|rects| !rects.is_empty());
    let has_strokes = req
        .strokes
        .as_ref()
        .is_some_and(|strokes| !strokes.is_empty());
    let has_erase_rects = req
        .erase_rects
        .as_ref()
        .is_some_and(|rects| !rects.is_empty());
    let has_erase_strokes = req
        .erase_strokes
        .as_ref()
        .is_some_and(|strokes| !strokes.is_empty());
    if !has_rects && !has_strokes && !has_erase_rects && !has_erase_strokes && req.base.is_none() {
        return Err(
            "the body must carry at least one non-empty of rects/strokes/eraseRects/eraseStrokes, or a base: a paint with nothing to paint and no base is refused".to_owned(),
        );
    }
    Ok(lane)
}

/// Consecutive duplicate points collapse before counting AND before painting
/// (R1) — `[A, A, B]` is the stroke `[A, B]`.
fn collapse_duplicates(points: &[[i64; 2]]) -> Vec<[i64; 2]> {
    let mut collapsed: Vec<[i64; 2]> = Vec::with_capacity(points.len());
    for &point in points {
        if collapsed.last() != Some(&point) {
            collapsed.push(point);
        }
    }
    collapsed
}

/// The stamp area a brush's stamps count at: the rect stamp's width x height,
/// the ellipse's major x minor, round/line size x size. One home — the add and
/// erase arms ride it identically.
fn brush_stamp_area(brush: &BrushSpec) -> u64 {
    let size = brush.size as u64;
    match brush.resolved_type() {
        BrushType::Rect => {
            let (width, height) = brush.rect_dims();
            (width as u64).saturating_mul(height as u64)
        }
        BrushType::Ellipse => size.saturating_mul(brush.ellipse_minor() as u64),
        // Round stamps AND line capsules both bound at size x size.
        _ => size.saturating_mul(size),
    }
}

/// The stamping work one stroke list rides under ONE brush's resolved geometry:
/// consecutive duplicates collapse before counting (R1), a single point is one
/// stamp (or one point-capsule for `line`), and each segment counts either the
/// line capsule's bbox or floor(len/step)+1 stamps at their FULL bbox area. The
/// add and erase arms ride it identically — the erase arm passes the ERASER's
/// own brush, because rasterize's erase arm stamps the eraser, not the add brush.
fn strokes_work(strokes: &[StrokeSpec], brush: &BrushSpec) -> u64 {
    let kind = brush.resolved_type();
    let size = brush.size as u64;
    let stamp_area = brush_stamp_area(brush);
    let step = brush.step() as u64;
    let mut work = 0u64;
    for stroke in strokes {
        let points = collapse_duplicates(&stroke.points);
        if points.len() == 1 {
            // One point = one stamp (or one point-capsule for `line`).
            work = work.saturating_add(stamp_area);
            continue;
        }
        for window in points.windows(2) {
            let dx = (window[1][0] - window[0][0]).unsigned_abs();
            let dy = (window[1][1] - window[0][1]).unsigned_abs();
            if kind == BrushType::Line {
                // The capsule's bbox: the segment's bbox expanded by the
                // radius on every side (2 * size/2 = size exactly).
                work = work.saturating_add(
                    dx.saturating_add(size)
                        .saturating_mul(dy.saturating_add(size)),
                );
            } else {
                // The stamps along the segment: floor(len/step) + 1, each
                // at its full bbox area.
                let length_sq = (dx as u128)
                    .saturating_mul(dx as u128)
                    .saturating_add((dy as u128).saturating_mul(dy as u128));
                let length = (length_sq as f64).sqrt();
                let stamps = (length / step as f64).floor() as u64 + 1;
                work = work.saturating_add(stamps.saturating_mul(stamp_area));
            }
        }
    }
    work
}

/// The pre-rasterize work estimate in saturating u64 (R1): the stamp pixels for
/// round/rect/ellipse (stamps x stamp area per segment, a single point = one
/// stamp) and the capsule bbox area per line segment — on BOTH arms: the add
/// rects/strokes AND the erase rects/eraseStrokes. The erase strokes ride the
/// ERASER's own resolved geometry (type/step/stamp area), mirroring the
/// add-stroke arm — the cap used to ignore the erase arms entirely, so an
/// erase-only spec passed at work=0 and could hold the lane for hours. Each
/// stamp counts at its FULL bbox area — the upper bound on the pixel loop (a
/// clipped-area-only count would zero out an out-of-canvas stamp and let a long
/// polyline pass the cap while iterating billions of clipped-out stamp
/// placements; the pixel loop itself still clips every stamp's bbox in O(1)).
/// The caller refuses over [`MAX_PAINT_WORK`]. validate runs before the bound
/// and refuses non-empty eraseStrokes without an eraser, so the eraser is
/// guaranteed present at count time.
pub(crate) fn work_estimate(req: &PaintRequest) -> u64 {
    let mut work = 0u64;
    if let Some(rects) = &req.rects {
        for rect in rects {
            work = work.saturating_add((rect.width as u64).saturating_mul(rect.height as u64));
        }
    }
    if let Some(strokes) = &req.strokes {
        work = work.saturating_add(strokes_work(strokes, &req.brush));
    }
    // The ERASE arms ride the same law: the erase rects are the add rects'
    // solid-fill law, and the erase strokes ride the ERASER's own geometry.
    if let Some(rects) = &req.erase_rects {
        for rect in rects {
            work = work.saturating_add((rect.width as u64).saturating_mul(rect.height as u64));
        }
    }
    if let (Some(strokes), Some(eraser)) = (&req.erase_strokes, &req.eraser) {
        work = work.saturating_add(strokes_work(strokes, eraser));
    }
    work
}

/// The rasterizer: black canvas (preserve), WHITE = EDIT stamps, the blur, the
/// PNG encode. Runs under `spawn_blocking` (R2) — the door never rasterizes on
/// the lane thread. The refusal carries its CLASS (D1): a base shape law the
/// caller broke is [`RasterRefusal::Caller`] (the door answers bodyInvalid), the
/// encode failing on a law-validated canvas is [`RasterRefusal::Plane`]
/// (maintenanceActive); the text names the cause either way (R22).
pub(crate) fn rasterize(req: &PaintRequest, base: Option<&[u8]>) -> Result<Vec<u8>, RasterRefusal> {
    let width = req.width as usize;
    let height = req.height as usize;
    // The BASE: an existing mask the raster starts from, else a fresh black canvas.
    let mut canvas = match base {
        Some(bytes) => decode_grayscale(bytes, width, height)?,
        None => vec![0u8; width.saturating_mul(height)],
    };
    // The add rects: solid hard-edged fills (R11 — regardless of the brush type).
    if let Some(rects) = &req.rects {
        for rect in rects {
            let x0 = rect.x as usize;
            let y0 = rect.y as usize;
            let span = rect.width as usize;
            for row in canvas.chunks_mut(width).skip(y0).take(rect.height as usize) {
                row[x0..x0 + span].fill(255);
            }
        }
    }
    // The add strokes: the brush along each polyline (R6).
    if let Some(strokes) = &req.strokes {
        for stroke in strokes {
            paint_stroke(
                &mut canvas,
                width,
                height,
                &req.brush,
                &stroke.points,
                false,
            );
        }
    }
    // The ERASE rects: solid hard-edged SUBTRACT fills (set to PRESERVE/black).
    if let Some(rects) = &req.erase_rects {
        for rect in rects {
            let x0 = rect.x as usize;
            let y0 = rect.y as usize;
            let span = rect.width as usize;
            for row in canvas.chunks_mut(width).skip(y0).take(rect.height as usize) {
                row[x0..x0 + span].fill(0);
            }
        }
    }
    // The ERASE strokes: the eraser brush subtracts along each polyline.
    if let Some(strokes) = &req.erase_strokes {
        if let Some(eraser) = &req.eraser {
            for stroke in strokes {
                paint_stroke(&mut canvas, width, height, eraser, &stroke.points, true);
            }
        }
    }
    // The baked blur: blur = 0 and absent are both crisp (R4).
    if let Some(blur) = req.blur {
        if blur > 0 {
            gaussian_blur(&mut canvas, width, height, blur as usize);
        }
    }
    // The OPACITY: scale the final white toward gray so the inpaint applies a
    // proportionally weaker edit (the mask chain's float blend honors it). At 1.0
    // the scale is 255 and the loop is the identity, so it is skipped.
    if let Some(opacity) = req.opacity {
        if opacity < 1.0 {
            let scale = (opacity * 255.0).round() as u32;
            for pixel in canvas.iter_mut() {
                *pixel = ((*pixel as u32 * scale) / 255) as u8;
            }
        }
    }
    encode_png(&canvas, width, height)
}

/// The round stamp's coverage test, one home: a pixel at integer lattice `(x, y)`
/// is covered when `4*d^2 <= size^2` (the inclusive `d <= size/2` law in exact
/// integer — no float boundary).
fn covered_round(x: i64, y: i64, center_x: i64, center_y: i64, size: i64) -> bool {
    let dx = 2 * (x - center_x);
    let dy = 2 * (y - center_y);
    dx * dx + dy * dy <= size * size
}

/// The ellipse coverage test: `(dx/a)^2 + (dy/b)^2 <= 1` with a = size/2,
/// b = minor/2, scaled to exact integers: `(2dx*minor)^2 + (2dy*size)^2 <=
/// (size*minor)^2`.
fn covered_ellipse(x: i64, y: i64, center_x: i64, center_y: i64, size: i64, minor: i64) -> bool {
    let dx = 2 * (x - center_x);
    let dy = 2 * (y - center_y);
    dx * dx * minor * minor + dy * dy * size * size <= size * size * minor * minor
}

/// The rect stamp coverage test: `2|dx| <= width` and `2|dy| <= height`
/// (inclusive — the same floor-half convention as the round stamp).
fn covered_rect(x: i64, y: i64, center_x: i64, center_y: i64, width: i64, height: i64) -> bool {
    (2 * (x - center_x)).abs() <= width && (2 * (y - center_y)).abs() <= height
}

/// Paints one polyline stroke. `line` skips stamping entirely: an exact
/// per-segment capsule (round caps). The stamp types ride the step law's
/// spacing along each segment; a single-point stroke is one stamp (or one
/// point-capsule). Stamps combine by per-pixel MAX (white wins — R6).
fn paint_stroke(
    canvas: &mut [u8],
    width: usize,
    height: usize,
    brush: &BrushSpec,
    points: &[[i64; 2]],
    subtract: bool,
) {
    let collapsed = collapse_duplicates(points);
    let kind = brush.resolved_type();
    let size = brush.size;
    if kind == BrushType::Line {
        if collapsed.len() == 1 {
            capsule(
                canvas,
                width,
                height,
                collapsed[0],
                collapsed[0],
                size,
                subtract,
            );
        } else {
            for window in collapsed.windows(2) {
                capsule(canvas, width, height, window[0], window[1], size, subtract);
            }
        }
        return;
    }
    // The stamp's bbox half-extents per type (the floor-half convention: a
    // pixel offset is an integer, so `|offset| <= size/2` (real) is exactly
    // `|offset| <= floor(size/2)`).
    let (half_x, half_y) = match kind {
        BrushType::Rect => {
            let (rect_width, rect_height) = brush.rect_dims();
            (rect_width / 2, rect_height / 2)
        }
        BrushType::Ellipse => (size / 2, brush.ellipse_minor() / 2),
        _ => (size / 2, size / 2),
    };
    if collapsed.len() == 1 {
        stamp(
            canvas,
            width,
            height,
            brush,
            kind,
            collapsed[0][0],
            collapsed[0][1],
            half_x,
            half_y,
            subtract,
        );
        return;
    }
    let step = brush.step();
    for window in collapsed.windows(2) {
        let (x0, y0) = (window[0][0], window[0][1]);
        let dx = window[1][0] - x0;
        let dy = window[1][1] - y0;
        // The segment length in exact integer (i128: the coordinate span is
        // i32-bounded, so dx*dx + dy*dy needs more than i64).
        let length_sq = (dx as i128) * (dx as i128) + (dy as i128) * (dy as i128);
        let length = (length_sq as f64).sqrt();
        let count = (length / step as f64).floor() as i64 + 1;
        for index in 0..count {
            // The stamp centers ride the segment at arc length 0, step,
            // 2*step, ... (the last position never passes the segment end);
            // the step law's spacing guarantees the coverage — every point on
            // the segment lies within `step <= minor/4` of a stamp center, and
            // the stamp's extent along the line direction is at least
            // `minor/4`, so no gap can open (the stroke's own tip is within
            // `step` of the last stamp, covered the same way).
            let arc = index as f64 * step as f64;
            let t = arc / length;
            let cx = (x0 as f64 + dx as f64 * t).round() as i64;
            let cy = (y0 as f64 + dy as f64 * t).round() as i64;
            stamp(
                canvas, width, height, brush, kind, cx, cy, half_x, half_y, subtract,
            );
        }
    }
}

/// One stamp of the resolved type at the integer center, clipped in O(1)
/// against the canvas before the pixel loop (R1), combined by per-pixel MAX.
#[allow(clippy::too_many_arguments)]
fn stamp(
    canvas: &mut [u8],
    width: usize,
    height: usize,
    brush: &BrushSpec,
    kind: BrushType,
    cx: i64,
    cy: i64,
    half_x: i64,
    half_y: i64,
    subtract: bool,
) {
    // The O(1) bbox clip (R1): a stamp entirely outside paints nothing, and a
    // partial stamp iterates only its in-canvas slice.
    let x0 = (cx - half_x).max(0);
    let x1 = (cx + half_x + 1).min(width as i64);
    let y0 = (cy - half_y).max(0);
    let y1 = (cy + half_y + 1).min(height as i64);
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let (rect_width, rect_height) = brush.rect_dims();
    let minor = brush.ellipse_minor();
    let size = brush.size;
    for y in y0..y1 {
        let row = &mut canvas[(y * width as i64 + x0) as usize..(y * width as i64 + x1) as usize];
        for (offset, pixel) in row.iter_mut().enumerate() {
            let x = x0 + offset as i64;
            let inside = match kind {
                BrushType::Rect => covered_rect(x, y, cx, cy, rect_width, rect_height),
                BrushType::Ellipse => covered_ellipse(x, y, cx, cy, size, minor),
                _ => covered_round(x, y, cx, cy, size),
            };
            if inside {
                // WHITE = EDIT; the add stamps combine by per-pixel MAX (white
                // wins); the ERASER's stamps SUBTRACT (set to PRESERVE/black).
                if subtract {
                    *pixel = 0;
                } else {
                    *pixel = 255;
                }
            }
        }
    }
}

/// The `line` capsule: every pixel within `size/2` of the SEGMENT (distance-to-
/// segment test, round caps), the bbox clipped in O(1) first (the floor radius
/// contains every covered lattice pixel: an integer coordinate within the true
/// radius is within the floor radius). The projection rides f64 — deterministic
/// IEEE 754, exact to ~1e-11 px at canvas scale; the single-point capsule is a
/// disc (the segment of length zero).
fn capsule(
    canvas: &mut [u8],
    width: usize,
    height: usize,
    from: [i64; 2],
    to: [i64; 2],
    size: i64,
    subtract: bool,
) {
    let radius = size / 2;
    let x0 = (from[0].min(to[0]) - radius).max(0);
    let x1 = (from[0].max(to[0]) + radius + 1).min(width as i64);
    let y0 = (from[1].min(to[1]) - radius).max(0);
    let y1 = (from[1].max(to[1]) + radius + 1).min(height as i64);
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let seg_dx = (to[0] - from[0]) as f64;
    let seg_dy = (to[1] - from[1]) as f64;
    let seg_len_sq = seg_dx * seg_dx + seg_dy * seg_dy;
    let half = size as f64 / 2.0;
    let half_sq = half * half;
    for y in y0..y1 {
        let row = &mut canvas[(y * width as i64 + x0) as usize..(y * width as i64 + x1) as usize];
        for (offset, pixel) in row.iter_mut().enumerate() {
            let x = x0 + offset as i64;
            let px = x as f64 - from[0] as f64;
            let py = y as f64 - from[1] as f64;
            let inside = if seg_len_sq > 0.0 {
                // The closest point on the segment: t = projection / |seg|^2,
                // clamped to [0, 1] (the round caps).
                let t = ((px * seg_dx + py * seg_dy) / seg_len_sq).clamp(0.0, 1.0);
                let dx = px - t * seg_dx;
                let dy = py - t * seg_dy;
                dx * dx + dy * dy <= half_sq
            } else {
                // The point capsule: a disc around the single point.
                px * px + py * py <= half_sq
            };
            if inside {
                if subtract {
                    *pixel = 0;
                } else {
                    *pixel = 255;
                }
            }
        }
    }
}

/// The separable fixed-point Gaussian blur (R4): the row chain's convention
/// exactly — a normalized Gaussian over a +/-n window with the effective pixel
/// sigma = n, REFLECT padding per axis. The 1D weights ride f64
/// `w(k) prop exp(-k^2/(2n^2))`, k = -n..n, normalized, quantized to u16 with
/// the sum EXACTLY 65536 (the rounding residual rides the center weight); the
/// per-pixel convolution runs in pure integer arithmetic (deterministic),
/// rounding to nearest (`(acc + 32768) >> 16`). Two passes (horizontal then
/// vertical) reproduce the 2D kernel exactly — the Gaussian is separable.
fn gaussian_blur(canvas: &mut [u8], width: usize, height: usize, radius: usize) {
    // The weights: f64 -> normalized -> u16, sum exactly 65536.
    let span = radius * 2 + 1;
    let mut weights_f64 = Vec::with_capacity(span);
    let mut total = 0.0f64;
    for offset in 0..span {
        let k = offset as i64 - radius as i64;
        let weight = (-((k * k) as f64) / (2.0 * (radius * radius) as f64)).exp();
        weights_f64.push(weight);
        total += weight;
    }
    let scale = 65536.0 / total;
    let mut weights: Vec<u16> = weights_f64
        .iter()
        .map(|weight| (weight * scale).round() as u16)
        .collect();
    // The rounding residual: give it to the center weight (the largest), so
    // the quantized kernel sums to EXACTLY 65536.
    let sum: u32 = weights.iter().map(|weight| u32::from(*weight)).sum();
    let residual = 65536i64 - i64::from(sum);
    weights[radius] = (i64::from(weights[radius]) + residual) as u16;
    debug_assert_eq!(
        weights.iter().map(|weight| u32::from(*weight)).sum::<u32>(),
        65536
    );
    // Pass 1: horizontal (per row), reflect padding per axis.
    let mut scratch = vec![0u8; width * height];
    for (y, row_pixels) in canvas.chunks_exact(width).enumerate() {
        let out = &mut scratch[y * width..(y + 1) * width];
        for (x, slot) in out.iter_mut().enumerate() {
            let mut acc = 0u64;
            for (offset, weight) in weights.iter().enumerate() {
                let source_x = reflect(x as i64 + offset as i64 - radius as i64, width);
                acc += u64::from(row_pixels[source_x]) * u64::from(*weight);
            }
            *slot = ((acc + 32768) >> 16) as u8;
        }
    }
    // Pass 2: vertical (per column), from the scratch into the canvas.
    for y in 0..height {
        for x in 0..width {
            let mut acc = 0u64;
            for (offset, weight) in weights.iter().enumerate() {
                let source_y = reflect(y as i64 + offset as i64 - radius as i64, height);
                acc += u64::from(scratch[source_y * width + x]) * u64::from(*weight);
            }
            canvas[y * width + x] = ((acc + 32768) >> 16) as u8;
        }
    }
}

/// The reflect padding index (R4 — the stock node's `F.pad(..., 'reflect')`:
/// the mirror WITHOUT repeating the edge; index -1 reflects to 1). The blur
/// law keeps the radius below the canvas's min edge, so the reflect is always
/// well-defined (pad <= len-1).
fn reflect(index: i64, len: usize) -> usize {
    let len = len as i64;
    if index < 0 {
        (-index) as usize
    } else if index >= len {
        (2 * len - 2 - index) as usize
    } else {
        index as usize
    }
}

/// The rasterizer's refusal CLASS (D1, 2026-12-17). A CALLER refusal is a shape
/// law the CALLER's own base broke - dims that do not equal the canvas, a base
/// that is not Grayscale 8-bit, a malformed PNG - and the door answers
/// `bodyInvalid` naming the law, because the caller sent the bad base. A PLANE
/// refusal is a fault of the raster itself on a law-validated canvas (the PNG
/// encode failed) and stays `maintenanceActive`. Before this split every raster
/// refusal answered maintenanceActive, so a caller geometry error wore a
/// plane-fault word.
#[derive(Debug)]
pub(crate) enum RasterRefusal {
    Caller(String),
    Plane(String),
}

impl RasterRefusal {
    /// The refusal's words, whichever class carries them.
    pub(crate) fn problem(&self) -> &str {
        match self {
            Self::Caller(problem) | Self::Plane(problem) => problem,
        }
    }
}

/// Decodes a BASE mask PNG (grayscale 8-bit, the mask painter's own output shape)
/// into a width*height byte canvas. The dims must EQUAL the canvas; a mismatch
/// refuses by name. The colour law is enforced HERE (red-team W4): a base that is
/// not Grayscale 8-bit refuses BY NAME - an RGB/RGBA/palette base or a 16-bit
/// strip used to decode silently and misread the canvas - and the decoded buffer
/// must be exactly width*height bytes. Every refusal here is a CALLER refusal
/// (D1): the base is the caller's file, so the door answers bodyInvalid.
fn decode_grayscale(bytes: &[u8], width: usize, height: usize) -> Result<Vec<u8>, RasterRefusal> {
    let mut reader = png::Decoder::new(bytes).read_info().map_err(|problem| {
        RasterRefusal::Caller(format!("the base mask PNG did not parse: {problem}"))
    })?;
    let info = reader.info();
    if (info.width as usize) != width || (info.height as usize) != height {
        return Err(RasterRefusal::Caller(format!(
            "the base mask is {}x{} but the canvas is {}x{}: the base must equal the canvas dims",
            info.width, info.height, width, height
        )));
    }
    let (color, depth) = reader.output_color_type();
    if color != ColorType::Grayscale {
        return Err(RasterRefusal::Caller(format!(
            "the base mask is {color:?}: the base must be grayscale 8-bit (the painter's own output shape) - an RGB/RGBA/palette base refuses by name rather than misread"
        )));
    }
    if depth != BitDepth::Eight {
        return Err(RasterRefusal::Caller(format!(
            "the base mask is {depth:?} bit depth: the base must be 8-bit (the painter's own output shape) - a 16-bit strip refuses by name rather than misread"
        )));
    }
    let mut buffer = vec![0u8; reader.output_buffer_size()];
    reader.next_frame(&mut buffer).map_err(|problem| {
        RasterRefusal::Caller(format!("the base mask PNG did not decode: {problem}"))
    })?;
    if buffer.len() != width * height {
        return Err(RasterRefusal::Caller(format!(
            "the base mask decoded to {} bytes but the {}x{} canvas needs {} (one byte per pixel): the base does not match the canvas it rides",
            buffer.len(),
            width,
            height,
            width * height
        )));
    }
    Ok(buffer)
}

/// The PNG encode: Grayscale, 8-bit depth, one byte per pixel row-major (the
/// in-tree precedent — `media_metadata.rs`'s 1x1 fixture and `jobs_preview.rs`'
/// encoder shape). The `png` crate is exact-pinned `=0.17.16` and writes no
/// timestamp chunks: same pixels in, same bytes out (R20).
fn encode_png(pixels: &[u8], width: usize, height: usize) -> Result<Vec<u8>, RasterRefusal> {
    let mut bytes = Vec::new();
    let mut encoder = Encoder::new(&mut bytes, width as u32, height as u32);
    encoder.set_color(ColorType::Grayscale);
    encoder.set_depth(BitDepth::Eight);
    encoder
        .write_header()
        .and_then(|mut writer| writer.write_image_data(pixels))
        .map_err(|problem| {
            RasterRefusal::Plane(format!("the mask PNG encode failed: {problem}"))
        })?;
    Ok(bytes)
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn request(value: serde_json::Value) -> PaintRequest {
        serde_json::from_value(value).expect("the fixture parses")
    }

    /// A minimal legal body: a round brush with one solid rect.
    fn minimal() -> serde_json::Value {
        json!({"lane": "inpaint", "width": 64, "height": 64,
               "brush": {"size": 8}, "rects": [{"x": 0, "y": 0, "width": 8, "height": 8}]})
    }

    // ── grammar: the closed key set, the required keys, the vocabularies ──

    #[test]
    fn the_grammar_is_closed_and_unknown_keys_refuse_by_name() {
        // The house deny_unknown_fields pattern: the serde error text NAMES the
        // key (the door wraps it with the closed-grammar hint).
        let mut body = minimal();
        body["color"] = json!("red");
        let problem = serde_json::from_value::<PaintRequest>(body)
            .unwrap_err()
            .to_string();
        assert!(problem.contains("color"), "names the key: {problem}");
        // A nested unknown key refuses the same way.
        let mut body = minimal();
        body["brush"]["softness"] = json!(0.5);
        let problem = serde_json::from_value::<PaintRequest>(body)
            .unwrap_err()
            .to_string();
        assert!(problem.contains("softness"), "names the key: {problem}");
        // The brush is REQUIRED.
        let mut body = minimal();
        body.as_object_mut().unwrap().remove("brush");
        let problem = serde_json::from_value::<PaintRequest>(body)
            .unwrap_err()
            .to_string();
        assert!(
            problem.contains("brush"),
            "names the missing key: {problem}"
        );
    }

    #[test]
    fn floats_refuse_by_shape_on_every_integer_field() {
        // The shape law: an integer field refuses a float (the door's hint
        // names the law; the serde error carries the shape mismatch).
        for field in ["width", "height"] {
            let mut body = minimal();
            body[field] = json!(64.5);
            assert!(
                serde_json::from_value::<PaintRequest>(body).is_err(),
                "{field}: a float refuses"
            );
        }
        let mut body = minimal();
        body["brush"]["size"] = json!(8.5);
        assert!(serde_json::from_value::<PaintRequest>(body).is_err());
        let mut body = minimal();
        body["slot"] = json!(3.0);
        assert!(serde_json::from_value::<PaintRequest>(body).is_err());
        let mut body = minimal();
        body["blur"] = json!(4.5);
        assert!(serde_json::from_value::<PaintRequest>(body).is_err());
        // A stroke point carrying a float refuses by shape.
        let mut body = minimal();
        body.as_object_mut().unwrap().remove("rects");
        body["strokes"] = json!([{"points": [[1.5, 2]]}]);
        assert!(serde_json::from_value::<PaintRequest>(body).is_err());
        // A rect coordinate carrying a float refuses by shape.
        let mut body = minimal();
        body["rects"] = json!([{"x": 1.5, "y": 0, "width": 8, "height": 8}]);
        assert!(serde_json::from_value::<PaintRequest>(body).is_err());
    }

    #[test]
    fn the_laws_refuse_with_named_hints() {
        // lane: the closed pair.
        let mut body = minimal();
        body["lane"] = json!("style");
        assert!(validate(&request(body))
            .unwrap_err()
            .contains("closed vocabulary"));
        // slot: JSON integer 1..=10 (no canonical-text law on the body).
        let mut body = minimal();
        body["slot"] = json!(0);
        assert!(validate(&request(body)).unwrap_err().contains("slot"));
        let mut body = minimal();
        body["slot"] = json!(11);
        assert!(validate(&request(body)).unwrap_err().contains("1..=10"));
        let mut body = minimal();
        body["slot"] = json!(3);
        assert!(validate(&request(body)).is_ok(), "3 is legal");
        // canvas: 8..=8192, %8, <= 16.7Mpx — the stock predicates.
        let mut body = minimal();
        body["width"] = json!(4);
        assert!(validate(&request(body)).unwrap_err().contains("8..=8192"));
        let mut body = minimal();
        body["width"] = json!(12);
        assert!(validate(&request(body))
            .unwrap_err()
            .contains("aligned to 8"));
        let mut body = minimal();
        body["width"] = json!(8192);
        body["height"] = json!(8192);
        assert!(validate(&request(body)).unwrap_err().contains("16.7M"));
        let mut body = minimal();
        body["width"] = json!(-8);
        assert!(validate(&request(body)).is_err());
        // brush.size: 8..=8192.
        let mut body = minimal();
        body["brush"]["size"] = json!(7);
        assert!(validate(&request(body)).unwrap_err().contains("8..=8192"));
        let mut body = minimal();
        body["brush"]["size"] = json!(8193);
        assert!(validate(&request(body)).is_err());
        // brush.ratio: 0.05..=1.0.
        let mut body = minimal();
        body["brush"]["ratio"] = json!(0.04);
        assert!(validate(&request(body)).is_err());
        let mut body = minimal();
        body["brush"]["ratio"] = json!(1.1);
        assert!(validate(&request(body)).is_err());
        let mut body = minimal();
        body["brush"]["ratio"] = json!(0.05);
        assert!(validate(&request(body)).is_ok());
        // the rect stamp's edges: integers >= 1.
        let mut body = minimal();
        body["brush"]["width"] = json!(0);
        assert!(validate(&request(body)).is_err());
        // blur: 0..=31 AND < min edge (the maskBlur row law).
        let mut body = minimal();
        body["blur"] = json!(32);
        assert!(validate(&request(body)).is_err());
        let mut body = minimal();
        body["width"] = json!(64);
        body["height"] = json!(64);
        body["blur"] = json!(31);
        assert!(validate(&request(body)).is_ok(), "31 < 64 is legal");
        let mut body = minimal();
        body["width"] = json!(32);
        body["height"] = json!(24);
        body["blur"] = json!(31);
        assert!(
            validate(&request(body)).is_err(),
            "31 >= the 24 min edge refuses (R12)"
        );
    }

    #[test]
    fn the_rects_lie_fully_inside_and_the_strokes_carry_the_bounds() {
        // A rect breaching the canvas refuses, naming the canvas.
        let mut body = minimal();
        body["rects"] = json!([{"x": 60, "y": 0, "width": 8, "height": 8}]);
        assert!(validate(&request(body))
            .unwrap_err()
            .contains("fully inside"));
        let mut body = minimal();
        body["rects"] = json!([{"x": 0, "y": 0, "width": 0, "height": 8}]);
        assert!(validate(&request(body)).is_err());
        let mut body = minimal();
        body["rects"] = json!([{"x": -1, "y": 0, "width": 8, "height": 8}]);
        assert!(validate(&request(body)).is_err());
        // The element caps: rects 0..=10, strokes 1..=10 (the owner's law).
        let rects: Vec<_> = (0..11)
            .map(|index| json!({"x": index, "y": 0, "width": 1, "height": 1}))
            .collect();
        let mut body = minimal();
        body["rects"] = json!(rects);
        assert!(validate(&request(body)).unwrap_err().contains("0..=10"));
        let strokes: Vec<_> = (0..11)
            .map(|index| json!({"points": [[index, 0]]}))
            .collect();
        let mut body = minimal();
        body.as_object_mut().unwrap().remove("rects");
        body["strokes"] = json!(strokes);
        assert!(validate(&request(body)).unwrap_err().contains("1..=10"));
        // An EMPTY strokes array refuses by its own bound.
        let mut body = minimal();
        body.as_object_mut().unwrap().remove("rects");
        body["strokes"] = json!([]);
        assert!(validate(&request(body)).is_err());
        // An empty rects array is LEGAL beside a non-empty strokes.
        let mut body = minimal();
        body["rects"] = json!([]);
        body["strokes"] = json!([{"points": [[4, 4]]}]);
        assert!(validate(&request(body)).is_ok());
        // At least one non-empty: only-empty/absent refuses, naming the law.
        let mut body = minimal();
        body["rects"] = json!([]);
        assert!(validate(&request(body))
            .unwrap_err()
            .contains("at least one non-empty"));
        let mut body = minimal();
        body.as_object_mut().unwrap().remove("rects");
        assert!(validate(&request(body))
            .unwrap_err()
            .contains("at least one"));
        // The points: 1..=1000 per stroke, i32-range coordinates.
        let many_points: Vec<serde_json::Value> =
            (0..1001).map(|index| json!([index, 0])).collect();
        let mut body = minimal();
        body.as_object_mut().unwrap().remove("rects");
        body["strokes"] = json!([{"points": many_points}]);
        assert!(validate(&request(body)).unwrap_err().contains("1..=1000"));
        let mut body = minimal();
        body.as_object_mut().unwrap().remove("rects");
        body["strokes"] = json!([{"points": [[i64::from(i32::MIN) - 1, 0]]}]);
        assert!(validate(&request(body)).unwrap_err().contains("i32"));
        let mut body = minimal();
        body.as_object_mut().unwrap().remove("rects");
        body["strokes"] = json!([{"points": [[i64::from(i32::MAX), i64::from(i32::MIN)]]}]);
        assert!(
            validate(&request(body)).is_ok(),
            "the range edges are legal"
        );
    }

    #[test]
    fn the_brush_type_vocabulary_is_closed_and_defaults_to_round() {
        for word in ["round", "rect", "ellipse", "line"] {
            let mut body = minimal();
            body["brush"]["type"] = json!(word);
            assert!(validate(&request(body)).is_ok(), "{word}");
        }
        let mut body = minimal();
        body["brush"]["type"] = json!("circle");
        let problem = serde_json::from_value::<PaintRequest>(body)
            .unwrap_err()
            .to_string();
        assert!(problem.contains("circle"), "names the word: {problem}");
        // Absent type resolves to round (R7) — the echo law's fill.
        let spec: BrushSpec = serde_json::from_value(json!({"size": 8})).expect("parses");
        assert_eq!(spec.resolved_type(), BrushType::Round);
        assert_eq!(spec.ellipse_minor(), 4, "the default ratio 0.5 stays");
        // The step law: max(1, minor/4) per type.
        let round: BrushSpec = serde_json::from_value(json!({"size": 16})).expect("parses");
        assert_eq!(round.step(), 4);
        let tiny: BrushSpec = serde_json::from_value(json!({"size": 8})).expect("parses");
        assert_eq!(tiny.step(), 2);
        let rect: BrushSpec =
            serde_json::from_value(json!({"type": "rect", "size": 16, "width": 100, "height": 9}))
                .expect("parses");
        assert_eq!(rect.step(), 2, "minor = min(100, 9) = 9 -> 9/4 = 2");
    }

    // ── the work bound (R1) ──

    #[test]
    fn the_work_estimate_bounds_the_raster_and_counts_the_stamps() {
        // A small spec is far under the cap.
        assert!(work_estimate(&request(minimal())) <= MAX_PAINT_WORK);
        // The canvas law alone is NOT a work bound: a long polyline at a big
        // brush crosses 2^28 even on a small canvas — the stamping work scales
        // with length x size, and an out-of-canvas span is counted too (the
        // full-bbox-area upper bound: the clipped-area-only reading would let
        // it through while iterating billions of clipped-out stamps).
        let body = json!({"lane": "inpaint", "width": 64, "height": 64,
                          "brush": {"size": 8192},
                          "strokes": [{"points": [[0, 0], [2000000000, 2000000000]]}]});
        assert!(
            work_estimate(&request(body)) > MAX_PAINT_WORK,
            "a long big-brush stroke crosses the cap"
        );
        // Duplicate points collapse before counting: [A, A, A] = one stamp.
        let repeated = json!({"lane": "inpaint", "width": 64, "height": 64,
                              "brush": {"size": 8},
                              "strokes": [{"points": [[4, 4], [4, 4], [4, 4]]}]});
        let single = json!({"lane": "inpaint", "width": 64, "height": 64,
                            "brush": {"size": 8},
                            "strokes": [{"points": [[4, 4]]}]});
        assert_eq!(
            work_estimate(&request(repeated)),
            work_estimate(&request(single)),
            "consecutive duplicates collapse"
        );
        // The line type counts the capsule bbox per segment: (32+8)x(0+8).
        let line = json!({"lane": "inpaint", "width": 64, "height": 64,
                          "brush": {"type": "line", "size": 8},
                          "strokes": [{"points": [[0, 0], [32, 0]]}]});
        assert_eq!(work_estimate(&request(line)), 320);
        // The saturating sum never wraps: ten maximal strokes stay in u64.
        let strokes: Vec<_> = (0..10)
            .map(|_| json!({"points": [[-2000000000, -2000000000], [2000000000, 2000000000]]}))
            .collect();
        let body = json!({"lane": "inpaint", "width": 8192, "height": 2048,
                          "brush": {"size": 8192}, "strokes": strokes});
        assert!(
            work_estimate(&request(body)) > MAX_PAINT_WORK,
            "the maximal spec crosses the cap"
        );
    }

    #[test]
    fn the_erase_arms_ride_the_work_cap_too() {
        // Red-team: the cap used to count only rects/strokes, so an ERASE-ONLY
        // spec passed at work=0 and could hold the lane for hours. The erase
        // rects ride the add rects' solid-fill law; the erase strokes ride the
        // ERASER's own resolved geometry (round size 8: step 2, 64 px stamps).
        // Ten 1000-point erase strokes at 2e6 px per segment: ~1e6 stamps per
        // segment at 64 px each, ten strokes — far over 2^28.
        let strokes: Vec<_> = (0..10)
            .map(|_| {
                let points: Vec<_> = (0..1000)
                    .map(|index| json!([index * 2_000_000, 0]))
                    .collect();
                json!({"points": points})
            })
            .collect();
        let body = json!({"lane": "inpaint", "width": 64, "height": 64,
                          "brush": {"size": 8},
                          "eraser": {"size": 8},
                          "eraseStrokes": strokes});
        let spec = request(body);
        validate(&spec).expect("the grammar wall admits the erase-only spec");
        assert!(
            work_estimate(&spec) > MAX_PAINT_WORK,
            "an erase-only heavy spec crosses the cap"
        );
        // The erase RECTS count too (the add rects' law): ten full-canvas
        // fills on a 1024x1024 canvas = 10 x 1048576, and the count is exact.
        let rects: Vec<_> = (0..10)
            .map(|_| json!({"x": 0, "y": 0, "width": 1024, "height": 1024}))
            .collect();
        let body = json!({"lane": "inpaint", "width": 1024, "height": 1024,
                          "brush": {"size": 8}, "eraseRects": rects});
        let spec = request(body);
        validate(&spec).expect("eraseRects is standalone-legal");
        assert_eq!(
            work_estimate(&spec),
            10 * 1024 * 1024,
            "the erase rects count at the solid-fill law"
        );
    }

    // ── the rasterizer: coverage, clipping, reflect, determinism ──

    fn raster(body: serde_json::Value) -> Vec<u8> {
        rasterize(&request(body), None).expect("the rasterizer accepts the legal spec")
    }

    fn decode(bytes: &[u8]) -> (u32, u32, Vec<u8>) {
        // The png 0.17 decode shape (the media.rs / jobs_outputs.rs precedent):
        // read_info answers the Reader, the Info rides reader.info().
        let mut reader = png::Decoder::new(bytes)
            .read_info()
            .expect("the PNG parses");
        let mut buffer = vec![0u8; reader.output_buffer_size()];
        reader.next_frame(&mut buffer).expect("the frame decodes");
        (reader.info().width, reader.info().height, buffer)
    }

    #[test]
    fn the_round_stamp_covers_its_disc_and_clips_at_the_edge() {
        // A 64x64 canvas, one round stamp size 16 at (32, 32): the disc covers
        // |offset| <= 8 (the inclusive floor-half law), the corners do not.
        let body = json!({"lane": "inpaint", "width": 64, "height": 64,
                          "brush": {"size": 16}, "strokes": [{"points": [[32, 32]]}]});
        let (_, _, pixels) = decode(&raster(body));
        let at = |x: usize, y: usize| pixels[y * 64 + x];
        assert_eq!(at(32, 32), 255, "the center is white");
        assert_eq!(at(40, 32), 255, "offset 8 along x is inside (inclusive)");
        assert_eq!(at(32, 40), 255, "offset 8 along y is inside");
        assert_eq!(at(41, 32), 0, "offset 9 is outside");
        // The diagonal: dx=dy=5 -> 4*(25+25)=200 <= 256 inside.
        assert_eq!(at(37, 37), 255);
        // dx=dy=6 -> 4*(36+36)=288 > 256 outside.
        assert_eq!(at(38, 38), 0);
        // Everything else stays black (the preserve field): the size-16 disc
        // covers exactly the 197 lattice points of x^2+y^2 <= 64.
        assert_eq!(
            pixels.iter().filter(|value| **value == 255).count(),
            197,
            "the size-16 disc covers exactly 197 pixels"
        );
        // A stamp at the edge paints a PARTIAL arc (the clipping case, R10):
        // the quarter-disc x,y >= 0, x^2+y^2 <= 64 covers 58 pixels.
        let body = json!({"lane": "inpaint", "width": 64, "height": 64,
                          "brush": {"size": 16}, "strokes": [{"points": [[0, 0]]}]});
        let (_, _, pixels) = decode(&raster(body));
        assert_eq!(pixels[0], 255, "the corner stamp's center lands");
        assert_eq!(
            pixels.iter().filter(|value| **value == 255).count(),
            58,
            "the partial arc stays inside the canvas"
        );
        // A stamp entirely outside paints NOTHING (legal, all-black result).
        let body = json!({"lane": "inpaint", "width": 64, "height": 64,
                          "brush": {"size": 8}, "strokes": [{"points": [[5000, 5000]]}]});
        let (_, _, pixels) = decode(&raster(body));
        assert!(
            pixels.iter().all(|value| *value == 0),
            "an all-outside stroke is legal and paints nothing"
        );
    }

    #[test]
    fn the_rect_ellipse_and_line_stamps_follow_their_geometry() {
        // The rect stamp: width 16 x height 8 at (32, 32) — 2|dx| <= 16 and
        // 2|dy| <= 8: 17 wide, 9 tall.
        let body = json!({"lane": "inpaint", "width": 64, "height": 64,
                          "brush": {"type": "rect", "size": 16, "width": 16, "height": 8},
                          "strokes": [{"points": [[32, 32]]}]});
        let (_, _, pixels) = decode(&raster(body));
        let at = |x: usize, y: usize| pixels[y * 64 + x];
        assert_eq!(at(24, 32), 255, "dx -8 is inside (2*8 <= 16)");
        assert_eq!(at(23, 32), 0, "dx -9 is outside");
        assert_eq!(at(32, 28), 255, "dy -4 is inside");
        assert_eq!(at(32, 27), 0, "dy -5 is outside");
        // The ellipse: size 16, ratio 0.5 -> minor 8 (vertical), major 16
        // (horizontal): at dy=0 the half-span is 8, at dx=0 it is 4.
        let body = json!({"lane": "inpaint", "width": 64, "height": 64,
                          "brush": {"type": "ellipse", "size": 16, "ratio": 0.5},
                          "strokes": [{"points": [[32, 32]]}]});
        let (_, _, pixels) = decode(&raster(body));
        let at = |x: usize, y: usize| pixels[y * 64 + x];
        assert_eq!(at(40, 32), 255, "the major axis reaches 8");
        assert_eq!(at(41, 32), 0);
        assert_eq!(at(32, 36), 255, "the minor axis reaches 4");
        assert_eq!(at(32, 37), 0);
        // The diagonal point (dx=5, dy=2): (2*5*8)^2 + (2*2*16)^2 = 6400 +
        // 4096 = 10496 <= (16*8)^2 = 16384: inside.
        assert_eq!(at(37, 34), 255);
        // The line capsule: thickness 8 along y=32 from x=8 to x=56 — every
        // pixel within 4 of the segment, round caps at both ends.
        let body = json!({"lane": "inpaint", "width": 64, "height": 64,
                          "brush": {"type": "line", "size": 8},
                          "strokes": [{"points": [[8, 32], [56, 32]]}]});
        let (_, _, pixels) = decode(&raster(body));
        let at = |x: usize, y: usize| pixels[y * 64 + x];
        assert_eq!(at(32, 32), 255, "the segment's body");
        assert_eq!(at(32, 36), 255, "4 below the segment is inside");
        assert_eq!(at(32, 37), 0, "5 below is outside");
        assert_eq!(at(4, 32), 255, "the round cap reaches 4 past the end");
        assert_eq!(at(3, 32), 0, "5 past the end is outside");
        assert_eq!(at(4, 29), 0, "the cap is a DISC, not a square");
        // The single-point line capsule is a disc (the zero-length segment).
        let body = json!({"lane": "inpaint", "width": 64, "height": 64,
                          "brush": {"type": "line", "size": 8},
                          "strokes": [{"points": [[32, 32]]}]});
        let (_, _, pixels) = decode(&raster(body));
        let at = |x: usize, y: usize| pixels[y * 64 + x];
        assert_eq!(at(36, 32), 255, "4 along x is inside");
        assert_eq!(at(37, 32), 0, "5 along x is outside");
        assert_eq!(at(32, 35), 255, "3 along y is inside (3 <= 4)");
        assert_eq!(at(32, 37), 0, "5 along y is outside");
    }

    #[test]
    fn the_step_law_stamps_a_polyline_with_overlap_coverage() {
        // Size 16 round: step = max(1, 16/4) = 4. A 32-long horizontal stroke
        // from (8, 32) to (40, 32) stamps at x = 8, 12, ..., 40 (9 stamps);
        // the union of the size-16 discs covers x = 0..=48 on the line and
        // nothing beyond the caps.
        let body = json!({"lane": "inpaint", "width": 64, "height": 64,
                          "brush": {"size": 16},
                          "strokes": [{"points": [[8, 32], [40, 32]]}]});
        let (_, _, pixels) = decode(&raster(body));
        let at = |x: usize, y: usize| pixels[y * 64 + x];
        for x in 0..64 {
            if (0..=48).contains(&x) {
                assert_eq!(at(x, 32), 255, "the stroke covers x={x}");
            } else {
                assert_eq!(at(x, 32), 0, "x={x} is beyond the caps");
            }
        }
        // The corner: a two-segment stroke stamps at the shared point and the
        // tip (the last stamp lands exactly on the end when the length is a
        // multiple of the step).
        let body = json!({"lane": "inpaint", "width": 64, "height": 64,
                          "brush": {"size": 8},
                          "strokes": [{"points": [[8, 8], [56, 8], [56, 56]]}]});
        let (_, _, pixels) = decode(&raster(body));
        assert_eq!(pixels[8 * 64 + 56], 255, "the corner point is stamped");
        assert_eq!(pixels[56 * 64 + 56], 255, "the end point is covered");
        // Duplicate points collapse: the stroke [A, A, B] paints EXACTLY the
        // stroke [A, B] — the same bytes, not just the same coverage.
        let plain = json!({"lane": "inpaint", "width": 64, "height": 64,
                           "brush": {"size": 8},
                           "strokes": [{"points": [[8, 8], [56, 8]]}]});
        let mut repeated = plain.clone();
        repeated["strokes"][0]["points"] = json!([[8, 8], [8, 8], [56, 8]]);
        assert_eq!(raster(plain), raster(repeated), "duplicates collapse");
    }

    #[test]
    fn the_blur_mirrors_the_row_chain_and_stays_deterministic() {
        // The golden-byte law (R4/R20): same spec twice -> same bytes.
        let body = json!({"lane": "inpaint", "width": 32, "height": 32,
                          "brush": {"size": 8}, "blur": 4,
                          "rects": [{"x": 8, "y": 8, "width": 16, "height": 16}]});
        let first = raster(body.clone());
        let second = raster(body);
        assert_eq!(first, second, "golden bytes: same spec -> same bytes");
        // The blur=0 and absent forms are both crisp and byte-identical.
        let crisp = json!({"lane": "inpaint", "width": 32, "height": 32,
                           "brush": {"size": 8},
                           "rects": [{"x": 8, "y": 8, "width": 16, "height": 16}]});
        let mut zeroed = crisp.clone();
        zeroed["blur"] = json!(0);
        assert_eq!(raster(crisp), raster(zeroed), "blur 0 = absent = crisp");
        // A constant field stays constant under the blur (the interior of a
        // rect larger than the kernel's reach): the center pixel's whole
        // window is white -> exactly 255. The corner ramps; the far field
        // stays black.
        let body = json!({"lane": "inpaint", "width": 32, "height": 32,
                          "brush": {"size": 8}, "blur": 4,
                          "rects": [{"x": 8, "y": 8, "width": 16, "height": 16}]});
        let (_, _, pixels) = decode(&raster(body));
        let at = |x: usize, y: usize| pixels[y * 32 + x];
        assert_eq!(at(16, 16), 255, "the interior stays white");
        assert_eq!(at(12, 12), 255, "the window [8..20]^2 is all white");
        assert!(at(8, 8) > 0 && at(8, 8) < 255, "the corner ramps");
        assert_eq!(at(0, 0), 0, "the far field stays black");
        // The hand-computed small case: ONE white pixel at (3, 3) on 8x8 with
        // blur 1. The 1D kernel w = [exp(-0.5), 1, exp(-0.5)] normalized and
        // quantized to u16 (sum 65536) is [17963, 29610, 17963]; the 2D kernel
        // is its outer product. The exact fixed-point values (the two-pass
        // integer convolution, round-to-nearest): center 52, the 4 neighbors
        // 32, the 4 diagonals 19, everything else in reach 0.
        let body = json!({"lane": "inpaint", "width": 8, "height": 8,
                          "brush": {"size": 8}, "blur": 1,
                          "rects": [{"x": 3, "y": 3, "width": 1, "height": 1}]});
        let (_, _, pixels) = decode(&raster(body));
        let at = |x: usize, y: usize| pixels[y * 8 + x];
        assert_eq!(at(3, 3), 52, "the center: 0.4516^2*255 = 51.9 -> 52");
        assert_eq!(
            at(4, 3),
            32,
            "the +x neighbor: 0.2742*0.4516*255 = 31.6 -> 32"
        );
        assert_eq!(at(2, 3), 32, "the -x neighbor");
        assert_eq!(at(3, 4), 32, "the +y neighbor");
        assert_eq!(at(3, 2), 32, "the -y neighbor");
        assert_eq!(at(4, 4), 19, "the +xy diagonal: 0.2742^2*255 = 19.2 -> 19");
        assert_eq!(at(2, 2), 19);
        assert_eq!(at(4, 2), 19);
        assert_eq!(at(2, 4), 19);
        assert_eq!(at(5, 3), 0, "beyond the kernel: black");
        assert_eq!(at(0, 0), 0, "the far field: black");
        // The reflect padding, pinned exactly: a white COLUMN at x=1 (all y)
        // on 8x8 with blur 1. Pixel (0, 4)'s window reflects index -1 to 1
        // (the white column) — the reflect value is 140; a zero-padding kernel
        // would answer ~70 and a replicate kernel ~115.
        let body = json!({"lane": "inpaint", "width": 8, "height": 8,
                          "brush": {"size": 8}, "blur": 1,
                          "rects": [{"x": 1, "y": 0, "width": 1, "height": 8}]});
        let (_, _, pixels) = decode(&raster(body));
        let at = |x: usize, y: usize| pixels[y * 8 + x];
        assert_eq!(at(0, 4), 140, "reflect: index -1 -> 1 (the white column)");
        assert_eq!(at(1, 4), 115, "the column's own center");
        assert_eq!(at(2, 4), 70, "the far side of the column");
        assert_eq!(at(0, 0), 140, "the corner reflects the same column");
    }

    #[test]
    fn the_blur_weights_sum_to_exactly_65536_for_every_radius() {
        // The quantization law: every radius 1..=31 lands the u16 weights on
        // the exact 65536 sum (the residual rides the center weight).
        for radius in 1..=31usize {
            let span = radius * 2 + 1;
            let mut total = 0.0f64;
            let mut weights_f64 = Vec::with_capacity(span);
            for offset in 0..span {
                let k = offset as i64 - radius as i64;
                let weight = (-((k * k) as f64) / (2.0 * (radius * radius) as f64)).exp();
                weights_f64.push(weight);
                total += weight;
            }
            let scale = 65536.0 / total;
            let mut weights: Vec<u16> = weights_f64
                .iter()
                .map(|weight| (weight * scale).round() as u16)
                .collect();
            let sum: u32 = weights.iter().map(|weight| u32::from(*weight)).sum();
            let residual = 65536i64 - i64::from(sum);
            let corrected_center = i64::from(weights[radius]) + residual;
            assert!(
                (0..=i64::from(u16::MAX)).contains(&corrected_center),
                "radius {radius}: the residual-corrected center weight stays inside u16"
            );
            weights[radius] = corrected_center as u16;
            assert_eq!(
                weights.iter().map(|weight| u32::from(*weight)).sum::<u32>(),
                65536,
                "radius {radius}: the quantized kernel sums to exactly 65536"
            );
        }
    }

    #[test]
    fn the_reflect_padding_mirrors_without_repeating_the_edge() {
        // The stock node's F.pad 'reflect': index -1 -> 1 (NOT 0), index len
        // -> len-2. The numpy 'reflect' law, the torch 'reflect' mode.
        assert_eq!(reflect(-1, 8), 1);
        assert_eq!(reflect(-7, 8), 7);
        assert_eq!(reflect(8, 8), 6);
        assert_eq!(reflect(12, 8), 2);
        // The max pad (radius = len-1, the blur law's bound): index 14 with
        // len 8 reflects all the way back to 0.
        assert_eq!(reflect(14, 8), 0);
        assert_eq!(reflect(0, 8), 0);
        assert_eq!(reflect(7, 8), 7);
    }

    #[test]
    fn the_encode_is_grayscale_8_bit_and_the_polarity_holds() {
        // WHITE = EDIT (R16): the encode is Grayscale/8-bit, one byte per
        // pixel, and the all-white / all-black rasters are both ACCEPTED with
        // no special law (R17).
        let all_white = json!({"lane": "inpaint", "width": 8, "height": 8,
                               "brush": {"size": 8},
                               "rects": [{"x": 0, "y": 0, "width": 8, "height": 8}]});
        let bytes = raster(all_white);
        let (width, height, pixels) = decode(&bytes);
        assert_eq!((width, height), (8, 8));
        assert!(
            pixels.iter().all(|value| *value == 255),
            "all-white is legal"
        );
        let all_black = json!({"lane": "inpaint", "width": 8, "height": 8,
                               "brush": {"size": 8},
                               "strokes": [{"points": [[9000, 9000]]}]});
        let (_, _, pixels) = decode(&raster(all_black));
        assert!(pixels.iter().all(|value| *value == 0), "all-black is legal");
        // The decoder's color type is the law: Grayscale, 8-bit.
        let reader = png::Decoder::new(bytes.as_slice())
            .read_info()
            .expect("parses");
        assert_eq!(reader.info().color_type, png::ColorType::Grayscale);
        assert_eq!(reader.info().bit_depth, png::BitDepth::Eight);
    }

    #[test]
    fn the_eraser_rect_subtracts_from_the_added_mask() {
        // An add rect covering the canvas, then an eraser rect cutting a hole.
        let body = json!({"lane": "inpaint", "width": 64, "height": 64,
                          "brush": {"size": 8},
                          "rects": [{"x": 0, "y": 0, "width": 64, "height": 64}],
                          "eraser": {"size": 8},
                          "eraseRects": [{"x": 24, "y": 24, "width": 16, "height": 16}]});
        let (_, _, pixels) = decode(&raster(body));
        assert_eq!(pixels[0], 255, "the add rect painted the corner");
        assert_eq!(pixels[32 * 64 + 32], 0, "the eraser cut the centre");
    }

    #[test]
    fn the_base_is_the_starting_canvas_and_the_eraser_cuts_it() {
        // A base mask (all white), then an eraser rect cuts it: the base's white
        // survives outside the cut, the cut goes to preserve.
        let base_body = json!({"lane": "inpaint", "width": 64, "height": 64,
                               "brush": {"size": 8},
                               "rects": [{"x": 0, "y": 0, "width": 64, "height": 64}]});
        let base_bytes = raster(base_body);
        let body = json!({"lane": "inpaint", "width": 64, "height": 64,
                          "brush": {"size": 8},
                          "eraser": {"size": 8},
                          "eraseRects": [{"x": 24, "y": 24, "width": 16, "height": 16}],
                          "base": "deas-masks/x.png"});
        let (_, _, pixels) = decode(&rasterize(&request(body), Some(&base_bytes)).expect("legal"));
        assert_eq!(pixels[0], 255, "the base's white survives at the corner");
        assert_eq!(pixels[32 * 64 + 32], 0, "the eraser cut the base's centre");
    }

    #[test]
    fn the_base_refuses_traversal_and_absolute_form_by_name() {
        // Red-team C2: the base rides the mask NAME law at the grammar wall -
        // traversal and absolute form refuse BY NAME (the route's containment walk
        // is the escape wall behind them).
        for base in ["../x.png", "/abs/x.png", "deas-masks/../x.png", "x.png"] {
            let mut body = minimal();
            body["base"] = json!(base);
            let problem = validate(&request(body)).unwrap_err();
            assert!(
                problem.contains("base"),
                "{base}: names the field: {problem}"
            );
        }
        // a legal placement name passes the wall (existence is the route's walk)
        let mut body = minimal();
        body["base"] = json!("deas-masks/3f2b1c4d-5e6f-4a7b-8c9d-0e1f2a3b4c5d.png");
        validate(&request(body)).expect("a uuid placement name passes the base law");
    }

    #[test]
    fn erase_strokes_without_an_eraser_refuse_by_name() {
        // Red-team W1: eraseStrokes ride the eraser brush's geometry - without an
        // `eraser` block they are a silent no-op, so they refuse BY NAME. eraseRects
        // needs no eraser and stays standalone.
        let mut body = minimal();
        body.as_object_mut().unwrap().remove("rects");
        body["eraseStrokes"] = json!([{"points": [[8, 8], [16, 16]]}]);
        let problem = validate(&request(body.clone())).unwrap_err();
        assert!(problem.contains("eraseStrokes"), "names the key: {problem}");
        assert!(problem.contains("eraser"), "names the law: {problem}");
        // with the eraser block the same body is legal
        body["eraser"] = json!({"size": 8});
        validate(&request(body)).expect("eraseStrokes beside an eraser is legal");
        // eraseRects alone stays standalone (no eraser needed)
        let mut body = minimal();
        body.as_object_mut().unwrap().remove("rects");
        body["eraseRects"] = json!([{"x": 0, "y": 0, "width": 8, "height": 8}]);
        validate(&request(body)).expect("eraseRects needs no eraser");
    }

    #[test]
    fn a_non_grayscale_base_refuses_by_name() {
        // Red-team W4: the base must be grayscale 8-bit - an RGB base refuses by
        // name rather than decoding silently and misreading the canvas.
        let mut rgb = Vec::new();
        {
            let mut encoder = Encoder::new(&mut rgb, 64, 64);
            encoder.set_color(ColorType::Rgb);
            encoder.set_depth(BitDepth::Eight);
            encoder
                .write_header()
                .and_then(|mut writer| writer.write_image_data(&vec![128u8; 64 * 64 * 3]))
                .expect("the RGB fixture encodes");
        }
        let mut body = minimal();
        body.as_object_mut().unwrap().remove("rects");
        body["base"] = json!("deas-masks/3f2b1c4d-5e6f-4a7b-8c9d-0e1f2a3b4c5d.png");
        let refusal = rasterize(&request(body.clone()), Some(&rgb)).unwrap_err();
        assert!(
            matches!(refusal, RasterRefusal::Caller(_)),
            "a base shape law is a CALLER refusal (D1): {refusal:?}"
        );
        assert!(
            refusal.problem().contains("grayscale"),
            "names the law: {}",
            refusal.problem()
        );
        // a 16-bit grayscale base refuses by name too
        let mut sixteen = Vec::new();
        {
            let mut encoder = Encoder::new(&mut sixteen, 64, 64);
            encoder.set_color(ColorType::Grayscale);
            encoder.set_depth(BitDepth::Sixteen);
            encoder
                .write_header()
                .and_then(|mut writer| writer.write_image_data(&vec![0u8; 64 * 64 * 2]))
                .expect("the 16-bit fixture encodes");
        }
        let refusal = rasterize(&request(body.clone()), Some(&sixteen)).unwrap_err();
        assert!(
            matches!(refusal, RasterRefusal::Caller(_)),
            "a base shape law is a CALLER refusal (D1): {refusal:?}"
        );
        assert!(
            refusal.problem().contains("bit depth"),
            "names the law: {}",
            refusal.problem()
        );
        // the legal grayscale 8-bit base still rides
        let grey = raster(json!({"lane": "inpaint", "width": 64, "height": 64,
                                 "brush": {"size": 8},
                                 "rects": [{"x": 0, "y": 0, "width": 64, "height": 64}]}));
        let out = rasterize(&request(body), Some(&grey)).expect("legal");
        assert!(!out.is_empty(), "the legal base rides the raster");
    }

    #[test]
    fn a_base_that_misses_the_canvas_dims_is_a_caller_refusal() {
        // D1 (2026-12-17): a base whose dims do not equal the canvas is the CALLER's
        // geometry error - it refuses as a Caller class (the door answers bodyInvalid
        // naming the law), never as a plane fault.
        let wrong = raster(json!({"lane": "inpaint", "width": 32, "height": 32,
                                  "brush": {"size": 8},
                                  "rects": [{"x": 0, "y": 0, "width": 32, "height": 32}]}));
        let mut body = minimal();
        body.as_object_mut().unwrap().remove("rects");
        body["base"] = json!("deas-masks/3f2b1c4d-5e6f-4a7b-8c9d-0e1f2a3b4c5d.png");
        let refusal = rasterize(&request(body), Some(&wrong)).unwrap_err();
        assert!(
            matches!(refusal, RasterRefusal::Caller(_)),
            "a dims mismatch is a CALLER refusal: {refusal:?}"
        );
        assert!(
            refusal.problem().contains("must equal the canvas dims"),
            "names the law: {}",
            refusal.problem()
        );
    }

    #[test]
    fn the_opacity_scales_the_white_toward_gray() {
        let body = json!({"lane": "inpaint", "width": 64, "height": 64,
                          "brush": {"size": 8},
                          "rects": [{"x": 0, "y": 0, "width": 64, "height": 64}],
                          "opacity": 0.5});
        let (_, _, pixels) = decode(&raster(body));
        assert_eq!(pixels[0], 128, "opacity 0.5 scales 255 to 128");
    }

    #[test]
    fn the_raster_is_deterministic_across_independent_runs() {
        // The golden-byte law (R20): a multi-stroke, multi-rect, blurred spec
        // rasterizes to the SAME bytes every time — the fixed-point integer
        // path carries no float nondeterminism.
        let body = json!({"lane": "regional", "width": 64, "height": 32,
                          "brush": {"type": "ellipse", "size": 24, "ratio": 0.5},
                          "blur": 5,
                          "rects": [{"x": 0, "y": 0, "width": 16, "height": 8},
                                    {"x": 48, "y": 24, "width": 16, "height": 8}],
                          "strokes": [{"points": [[8, 16], [24, 8], [40, 24], [56, 16]]},
                                      {"points": [[4, 28], [60, 28]]}]});
        let first = raster(body.clone());
        let second = raster(body);
        assert_eq!(first, second, "same spec -> same bytes");
        // And the sha256 of the bytes is the placement (the content-address
        // law the door rides — mirrored here so the pin is self-contained).
        use sha2::{Digest, Sha256};
        let sha = format!("{:x}", Sha256::digest(&first));
        assert_eq!(sha.len(), 64);
    }
}
