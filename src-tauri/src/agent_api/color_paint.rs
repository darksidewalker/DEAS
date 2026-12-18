//! PR15 leg A: the colour painter — the server-side rasterizer behind
//! `POST /v1/images/paint`.
//!
//! One closed JSON grammar in, one content-addressed COLOUR image out: the
//! source image is decoded, the agent's colour ops are composited over it IN
//! ORDER (later over earlier), and the bytes are written to
//! `deas-inputs/paints/<sha256>.png`. No model, no card, no cycle — the whole
//! point is that an agent paints the target colour structure itself so the
//! inpaint that follows needs a fraction of the denoise (denoise is lossy; a
//! painted colour shift needs far less of it).
//!
//! # The measured law this module is built around
//!
//! `docs/PR15-PREMISE-TEST.md` §7 measured four pre-passes at denoise 0.25 and
//! 0.45. The decisive column is **leakage outside the shape**: a rectangular
//! fill under an elliptical mask leaked 5.80 mean change onto the background
//! where every other arm sat at 0.31-0.78, and clipping the field to the shape
//! dropped it to 0.31 — the tightest of any arm (§8 consequence 1). So:
//! **every op clips its OWN field. No op may paint one pixel outside the shape
//! it declares.** That is not a nicety; it is the difference between the best
//! arm and the loudest "pasted" tell. The pins below assert it per type.
//!
//! # The clip law (leg B, defect 1)
//!
//! The live drive found the one type that broke it: a `shade` op ramps across
//! its WHOLE BOX, so a shade under a silhouette painted 24-109 of change onto
//! the background at its box's own corners — the measured worst variant
//! (a rectangular fill under an elliptical mask leaked 5.80 where the clipped
//! version leaked 0.31, and a reader ranked it last of four). The fix is the
//! optional `shape` key, and its law is one sentence:
//!
//! **`shape` names the region the op's field is CLIPPED to inside the op's own
//! extent frame — `rect` is the whole extent box, `ellipse` the ellipse
//! inscribed in it — and no op may paint one pixel outside the shape it
//! declares.**
//!
//! Which types READ it, and why the rest do not:
//!
//! | type | reads `shape`? | default | why |
//! |---|---|---|---|
//! | `rect` | YES | `rect` | its field is a box; `ellipse` clips it to the inscribed ellipse |
//! | `shade` | YES | `rect` | the same: the ramp keeps its projection law, the clip decides WHICH pixels get it |
//! | `round` | no | `ellipse` | the disc IS the ellipse inscribed in its `size`x`size` box |
//! | `ellipse` | no | `ellipse` | already the inscribed ellipse of its own extent box |
//! | `glow` | no | `ellipse` | the radial falloff is already zero outside its ellipse |
//! | `line` | refuses | — | a polyline has no extent box to clip |
//!
//! The inert readings are the house posture for a key a type does not shape
//! (`width`/`height` under `round`/`line`, leg A's R11), and they are what keeps
//! this ADDITIVE: every spec that predates the key rasters to the same bytes it
//! always did. `shape` can only ever REMOVE coverage a type declared, never add
//! a pixel outside the op's own extent frame.
//!
//! # Conventions (the ruling set, 2026-12-15)
//!
//! - Ops are applied IN ORDER, each composited over the result of the last
//!   (source-over, the painter's algorithm). The cap is the owner's, stated
//!   twice: **1..=20 ops**, one named constant ([`MAX_COLOR_OPS`]).
//! - The shape's anchor is `(x, y)` for every op, and its meaning is per type:
//!   the CENTRE for `round`/`ellipse`/`glow`, the TOP-LEFT corner for
//!   `rect`/`shade` (the sibling door's `RectSpec` convention — x,y is the
//!   box's corner and width/height its extent). `line`'s anchor is inert: its
//!   geometry is the `points` polyline (absolute), exactly like the mask
//!   painter's strokes.
//! - Extents: `size` is the fallback for every type; `width`/`height` override
//!   where the type has an axis to shape (`rect`, `ellipse`, `glow`, `shade`).
//!   They are INERT under the types they do not shape — documented, never
//!   refused (the sibling door's R11 posture).
//! - Pixels are sampled at their integer lattice point and a shape covers a
//!   pixel when its distance test is INCLUSIVE at `size/2` (the floor-half
//!   convention: `|offset| <= size/2` (real) is exactly
//!   `|offset| <= floor(size/2)` for integer offsets). Every test is EXACT
//!   INTEGER (`4*d^2 <= size^2` for the disc — no float boundary at the edge),
//!   the same law the mask painter's stamps ride.
//! - `line` is an exact per-segment capsule (round caps) and skips stamping
//!   entirely, exactly like the sibling; its distance-to-segment projection
//!   rides f64 (deterministic IEEE 754 — the boundary is deterministic either
//!   way, which is the law).
//! - `glow` is a radial falloff, not a hard fill: coverage is
//!   `256 * (1 - t)^2` with `t = d^2 / r^2` in integers, so the centre is fully
//!   opaque at the op's own opacity and the edge fades to nothing. A linear
//!   ramp is a stage-2 candidate.
//! - `shade` is a two-colour linear ramp (`#rrggbb-#rrggbb`) clipped to its
//!   shape (`rect` by default, `ellipse` when asked), ramped along the
//!   anchor -> opposite-corner vector with the projection CLAMPED to `[0, 1]`.
//!   A square box therefore ramps diagonally and a wide flat box ramps almost
//!   horizontally; the clamp means a feathered bleed inside the shape's own
//!   extent frame takes the nearest endpoint's colour. THE CLIP IS THE LAW: an
//!   elliptical `shade` ramps INSIDE its ellipse and paints NOTHING outside it
//!   (leg B, defect 1 — the box fill was the measured worst variant).
//! - The source's own container law is the decoder's, not this module's: WebP
//!   is read with `read_image`, which answers a STILL image and, for an
//!   animated one, its FIRST frame. `num_frames()` is NOT a liveness test — it
//!   counts `ANMF` chunks and is therefore ZERO for every still WebP, which is
//!   exactly the trap that made the door refuse the plane's own WebP output
//!   (leg B, defect 3).
//! - Colour space: the decoder's colour type is the law (the sibling's own
//!   lesson). The accepted source set is **PNG and WebP** — the two image
//!   decoders this crate pins (`png =0.17.16`, `image-webp =0.2.4`); everything
//!   else refuses BY NAME. PNG is normalized through the decoder's
//!   `normalize_to_color8` (palette -> RGB, sub-8-bit -> 8-bit, 16-bit -> the
//!   high byte), and an alpha channel is DROPPED: the painted output is RGB
//!   8-bit by contract, so a source that carries alpha loses it.
//! - Blur is PER OP and feathers that op's COVERAGE only (the colour field
//!   stays per-pixel exact — a ramp is already smooth, and blurring it would
//!   cost three channels to move one). The KERNEL is the sibling door's
//!   separable fixed-point integer Gaussian: weights `w(k) prop
//!   exp(-k^2/(2n^2))`, quantized to u16 summing EXACTLY 65536 (the residual
//!   rides the centre), pure-integer convolution with round-to-nearest.
//!   The PADDING is not, and the difference is the whole point: this blur
//!   feathers ONE SHAPE, so the field it convolves is the shape's own coverage
//!   — zero everywhere outside the shape's bbox by construction — and the
//!   window is exactly that shape's bbox grown by the radius, which is the
//!   kernel's support. The convolution therefore pads with ZERO at the window's
//!   edge, which is EXACT (the true field is zero there) rather than the
//!   sibling's whole-canvas REFLECT (which mirrors a canvas that this blur
//!   never owns). A shape whose bbox runs off the canvas keeps its true
//!   coverage off-canvas, so a shape centred past the edge feathers correctly
//!   into the visible part. Consequence, stated: a shape that FILLS the canvas
//!   and asks for a feather fades at the canvas border, because its own edge
//!   is the border — use blur 0 for a crisp full fill, or size the shape past
//!   the edge. The sibling's "smaller than the canvas's min edge" clause does
//!   not bite here: it protects a whole-canvas reflect, and this window is the
//!   shape's own.
//! - Blend arithmetic is FIXED-POINT (design §6.4): opacity and coverage are
//!   Q8 integers 0..=256 and the composite is
//!   `out = base + ((target - base) * alpha + 128) >> 8`, which is the exact
//!   identity at `alpha = 256` and leaves `base` untouched at `alpha = 0`. No
//!   float ever reaches a pixel, so the golden pins cannot drift.
//! - Work bound: the canvas law is NOT a work bound. The estimate counts, per
//!   op, the window's FULL bbox area (unclipped — the sibling's law: a
//!   clipped-area-only count would zero out an out-of-canvas op and let a
//!   20-op spec pass the cap while iterating billions of clipped-out pixels)
//!   times the per-pixel cost: `3` (the composite's three channels) plus,
//!   ONLY when the op asks for one, the two separable blur passes at their tap
//!   count `2*(2*blur+1)`. Refused over [`MAX_COLOR_WORK`] in saturating u64
//!   BEFORE any raster CPU is spent.
//!
//! # Determinism
//!
//! Same spec in, same bytes out: integer-exact shape geometry, fixed-point
//! integer alpha and blur, and the `png` crate (exact-pinned `=0.17.16`, no
//! timestamp chunks). The golden-byte pins below lock it.
//!
//! # What this door does NOT do
//!
//! It emits no mask. The coverage mask is the grayscale painter's job
//! (`POST /v1/masks/paint`, PR14) and the two compose: the agent paints the
//! colour here and the coverage there with the SAME shape and geometry, and the
//! inpaint row consumes both. Touching the mask buffer, its ledger, the compile
//! paths or the queue is out of scope for this module.

use png::{BitDepth, ColorType, Encoder};
use serde::{Deserialize, Serialize};
use std::path::Path;

use super::errors::{ApiError, ErrorKind};
use super::files;

/// The paint body's FIXED cap: 2 MiB, not `caps::resolve` — the cap is not
/// guard-configurable, and there is no batch split (one raster = one image).
///
/// Why HALF the sibling door's 4 MiB: the mask grammar carries up to 10 strokes
/// of 1000 points each PER CALL, this one carries at most 20 ops each with ONE
/// point list, whose worst case measures ~0.5 MiB (20 x 1000 points at ~26
/// bytes of JSON). 2 MiB is 4x headroom over the closed grammar's own maximum —
/// tighter than the sibling's because this body has no per-op stroke array.
pub(crate) const MAX_COLOR_PAINT_BODY: usize = 2 * 1024 * 1024;
/// The owner's cap, stated twice (2026-12-15 07:40): **up to 20 COLOURS IN
/// SEQUENCE** on one image. One named constant so no call is unbounded.
pub(crate) const MAX_COLOR_OPS: usize = 20;
/// The points-per-line bound, carried from the sibling door (R1).
pub(crate) const MAX_PAINT_POINTS: usize = 1000;
/// The raster-work ceiling: 2^28 work units.
///
/// The NUMBER is the sibling's on purpose (one constant, one word, one hint
/// shape); the UNIT is not. Here a unit is a three-channel blend tap or one
/// weighted blur tap, so the same ceiling is a tighter real budget than it was
/// for a MAX stamp — deliberate: the colour raster does more work per pixel.
pub(crate) const MAX_COLOR_WORK: u64 = 1 << 28;
/// The blur edge ceiling, the row chain's `ImageBlur` range reused.
pub(crate) const MAX_COLOR_PAINT_BLUR: i64 = 31;
/// The op's extent floor and ceiling. The floor is 1, NOT the sibling's 8: the
/// premise test's one missing cue is a HARD-EDGED SPECULAR — "small, bright,
/// crisp" (§7) — and an 8-px floor forbids it.
pub(crate) const OP_SIZE_MIN: i64 = 1;
pub(crate) const OP_SIZE_MAX: i64 = 8192;
/// The extent a type falls back to when `size` is absent. One constant, one
/// home: 64 px is visible at the canvas law's 8-px floor without covering a
/// typical face, and it is the smallest power of two in the legal range.
pub(crate) const DEFAULT_OP_SIZE: i64 = 64;
/// The source read ceiling: 64 MiB. The canvas law admits 16,777,216 px, which
/// the door's own decode holds in at most 4 bytes/pixel (67,108,864 decoded);
/// a PNG of that canvas is far smaller on disk, so 64 MiB is headroom over
/// every image the canvas law admits and it stops a multi-gigabyte drop from
/// ever being read into memory.
pub(crate) const MAX_SOURCE_BYTES: u64 = 64 * 1024 * 1024;
/// The subfolder the painted images land in, under `deas-inputs/` — the E22
/// subfolder grammar admits it (an image kind), and the wall is RUN on it at the
/// door, not assumed (a future edit to the constant cannot land a name the
/// inventory walk would hide).
pub(crate) const PAINT_SUBFOLDER: &str = "paints";
/// The head window the source wall reads for its magic sniff and header dims
/// (the sibling pixel law's own 64).
pub(crate) const SOURCE_HEAD_BYTES: usize = 64;

/// The per-op shape vocabulary: the mask painter's four brushes plus the two
/// gradient ops the premise test proved necessary (§8 consequence 2 —
/// "shading is not optional"). `round` is the default when `type` is absent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum PaintShape {
    /// A hard disc centred at `(x, y)`, diameter `size`.
    Round,
    /// A hard box with its top-left corner at `(x, y)`, extent `width` x `height`.
    Rect,
    /// A hard ellipse centred at `(x, y)`, major axis `width` (horizontal),
    /// minor axis `height` (vertical).
    Ellipse,
    /// An exact per-segment capsule of thickness `size` along `points`.
    Line,
    /// A radial falloff centred at `(x, y)`: coverage `256*(1-t)^2`.
    Glow,
    /// A two-colour linear ramp (`#rrggbb-#rrggbb`) clipped to its box.
    Shade,
}

/// The per-op CLIP vocabulary (leg B, defect 1): the region the op's field is
/// clipped to inside the op's own extent frame. Two words, closed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum PaintClip {
    /// The whole extent box (the box-anchored types' own default).
    Rect,
    /// The ellipse inscribed in that box — the clip a silhouette needs.
    Ellipse,
}

impl PaintClip {
    /// The wire word, one home (the echo rides it, so the serde vocabulary and
    /// the echo can never drift).
    pub(crate) const fn word(self) -> &'static str {
        match self {
            PaintClip::Rect => "rect",
            PaintClip::Ellipse => "ellipse",
        }
    }

    /// The closed vocabulary, surfaced verbatim in the refusal hint.
    pub(crate) const VOCABULARY: &'static str = "rect|ellipse";
}

impl PaintShape {
    /// The wire word: the closed vocabulary's lowercase form, one home (the
    /// echo rides it, so the serde vocabulary and the echo can never drift).
    pub(crate) const fn word(self) -> &'static str {
        match self {
            PaintShape::Round => "round",
            PaintShape::Rect => "rect",
            PaintShape::Ellipse => "ellipse",
            PaintShape::Line => "line",
            PaintShape::Glow => "glow",
            PaintShape::Shade => "shade",
        }
    }

    /// The closed vocabulary, surfaced verbatim in every refusal hint.
    pub(crate) const VOCABULARY: &'static str = "round|rect|ellipse|line|glow|shade";
}

/// One colour op. The closed key set — unknown keys refuse BY NAME.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct ColorOp {
    /// `#rrggbb`, or for `shade` two of them joined by `-`.
    pub(crate) color: String,
    /// The closed shape vocabulary; absent resolves to `round`.
    #[serde(rename = "type", default)]
    pub(crate) kind: Option<PaintShape>,
    /// The CLIP on this op's field (leg B, defect 1): `rect` is the whole
    /// extent box, `ellipse` the ellipse inscribed in it. Read by `rect` and
    /// `shade` (the two box-anchored types), refused under `line`, inert under
    /// the types whose own geometry already is its clip. Absent resolves per
    /// type — `rect` for `rect`/`shade`, `ellipse` for the rest — so every
    /// spec that predates the key keeps its bytes.
    #[serde(default)]
    pub(crate) shape: Option<PaintClip>,
    /// The fallback extent for every type: an integer 1..=8192.
    #[serde(default)]
    pub(crate) size: Option<i64>,
    /// The anchor: the centre for round/ellipse/glow, the top-left corner for
    /// rect/shade, inert for line.
    pub(crate) x: i64,
    pub(crate) y: i64,
    /// The shaped axis extents (rect, ellipse, glow, shade); default `size`.
    #[serde(default)]
    pub(crate) width: Option<i64>,
    #[serde(default)]
    pub(crate) height: Option<i64>,
    /// The polyline for `line` (and the only geometry it reads): 1..=1000
    /// integer points.
    #[serde(default)]
    pub(crate) points: Option<Vec<[i64; 2]>>,
    /// 0..=1 (a finite number); absent resolves to 1.0 in the echo.
    #[serde(default)]
    pub(crate) opacity: Option<f64>,
    /// An integer 0..=31 (the row chain's `ImageBlur` range); absent is crisp.
    #[serde(default)]
    pub(crate) blur: Option<i64>,
    /// The ERASER (owner 2026-12-17): when true this op RESTORES the source's own
    /// pixels inside its shape's coverage instead of painting `color` — the
    /// "second brush" that deletes a section of the paint. It rides the op's own
    /// `shape`/clip geometry, `opacity` and `blur` like any other op (so a partial
    /// or feathered erase works). `color` is still required by the grammar but is
    /// IGNORED under erase. Absent resolves to false.
    #[serde(default)]
    pub(crate) erase: Option<bool>,
}

/// The door's closed body grammar. EXACTLY these keys; the query string is
/// ignored — the body is the grammar. Duplicate JSON keys are last-wins (the
/// serde precedent; no wall).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct ColorPaintRequest {
    /// An existing placement under the input root (`deas-inputs/...`). The
    /// canvas is the source's own pixel size unless `width`/`height` are given,
    /// and then they MUST equal it — the geometry wall (the plane's inpaint
    /// chain never checks mask vs image size, so this door must).
    pub(crate) source: String,
    /// The canvas width the caller expects; must EQUAL the source's.
    #[serde(default)]
    pub(crate) width: Option<i64>,
    /// The canvas height the caller expects; must EQUAL the source's.
    #[serde(default)]
    pub(crate) height: Option<i64>,
    /// 1..=20 ops, applied IN ORDER (later over earlier).
    pub(crate) colors: Vec<ColorOp>,
}

impl ColorOp {
    /// The resolved shape type: absent resolves to `round`.
    pub(crate) fn resolved_shape(&self) -> PaintShape {
        self.kind.unwrap_or(PaintShape::Round)
    }

    /// The resolved clip: the given word, or the type's own default
    /// (`rect` for the two box-anchored types — today's behaviour — `ellipse`
    /// for the rest, whose own geometry already is that clip). One home, so the
    /// raster and the echo cannot drift.
    pub(crate) fn resolved_clip(&self) -> PaintClip {
        match self.shape {
            Some(clip) => clip,
            None => match self.resolved_shape() {
                PaintShape::Rect | PaintShape::Shade => PaintClip::Rect,
                _ => PaintClip::Ellipse,
            },
        }
    }

    /// The resolved `size` (the fallback extent): the given value or
    /// [`DEFAULT_OP_SIZE`].
    pub(crate) fn resolved_size(&self) -> i64 {
        self.size.unwrap_or(DEFAULT_OP_SIZE)
    }

    /// The resolved axis extents per type: `round`/`line` carry no second axis
    /// (their extent IS `size`), every other type reads `width`/`height` and
    /// falls back to `size` per axis.
    pub(crate) fn resolved_dims(&self) -> (i64, i64) {
        match self.resolved_shape() {
            PaintShape::Round | PaintShape::Line => {
                let size = self.resolved_size();
                (size, size)
            }
            other => {
                let _ = other;
                (
                    self.width.unwrap_or_else(|| self.resolved_size()),
                    self.height.unwrap_or_else(|| self.resolved_size()),
                )
            }
        }
    }

    /// The resolved opacity as a Q8 integer 0..=256 (256 = fully opaque).
    pub(crate) fn resolved_opacity_q8(&self) -> u16 {
        match self.opacity {
            None => 256,
            Some(value) => {
                #[allow(clippy::cast_sign_loss, clippy::cast_possible_truncation)]
                let scaled = (value * 256.0).round() as i64;
                scaled.clamp(0, 256) as u16
            }
        }
    }

    /// The resolved erase flag: absent resolves to false (a normal paint op).
    pub(crate) fn resolved_erase(&self) -> bool {
        self.erase.unwrap_or(false)
    }

    /// The op's unclipped bounding box `(x0, y0, x1, y1)` EXCLUSIVE, the upper
    /// bound on the pixels it can touch (the sibling's full-bbox law). The line
    /// capsule's box is its polyline's box expanded by the floor radius.
    pub(crate) fn bounding_box(&self) -> (i64, i64, i64, i64) {
        let (width, height) = self.resolved_dims();
        match self.resolved_shape() {
            PaintShape::Rect | PaintShape::Shade => {
                (self.x, self.y, self.x + width, self.y + height)
            }
            PaintShape::Line => {
                let radius = self.resolved_size() / 2;
                let points = self.points.as_deref().unwrap_or_default();
                if points.is_empty() {
                    return (self.x, self.y, self.x, self.y);
                }
                let mut x0 = i64::MAX;
                let mut y0 = i64::MAX;
                let mut x1 = i64::MIN;
                let mut y1 = i64::MIN;
                for point in points {
                    x0 = x0.min(point[0]);
                    y0 = y0.min(point[1]);
                    x1 = x1.max(point[0]);
                    y1 = y1.max(point[1]);
                }
                (x0 - radius, y0 - radius, x1 + radius + 1, y1 + radius + 1)
            }
            // Centred shapes: the floor half-extents each way.
            _ => {
                let half_x = width / 2;
                let half_y = height / 2;
                (
                    self.x - half_x,
                    self.y - half_y,
                    self.x + half_x + 1,
                    self.y + half_y + 1,
                )
            }
        }
    }
}

/// Consecutive duplicate points collapse before counting AND before painting —
/// `[A, A, B]` is the stroke `[A, B]` (the sibling's law, carried).
fn collapse_duplicates(points: &[[i64; 2]]) -> Vec<[i64; 2]> {
    let mut collapsed: Vec<[i64; 2]> = Vec::with_capacity(points.len());
    for &point in points {
        if collapsed.last() != Some(&point) {
            collapsed.push(point);
        }
    }
    collapsed
}

/// One `#rrggbb` triple.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Rgb(pub(crate) u8, pub(crate) u8, pub(crate) u8);

impl Rgb {
    /// Parses ONE `#rrggbb`. The closed vocabulary: a `#`, then exactly six hex
    /// digits, nothing else (the brief states `#rrggbb`; the design's `{r,g,b}`
    /// object form is NOT carried — the measured spec wins and a second form
    /// would widen a closed grammar).
    pub(crate) fn parse(text: &str) -> Result<Self, String> {
        let hex = text
            .strip_prefix('#')
            .ok_or_else(|| "it must start with '#'".to_owned())?;
        if hex.len() != 6 || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err("it must be exactly six hex digits (#rrggbb)".to_owned());
        }
        let channel =
            |at: usize| u8::from_str_radix(&hex[at..at + 2], 16).expect("six validated hex digits");
        Ok(Rgb(channel(0), channel(2), channel(4)))
    }
}

/// The grammar laws, ONE wall: every refusal names the law it broke. The
/// canvas geometry wall is NOT here — it needs the source's own dims and rides
/// the source wall at the door (this function never touches the filesystem).
pub(crate) fn validate(req: &ColorPaintRequest) -> Result<(), String> {
    if req.source.trim().is_empty() {
        return Err(
            "source is refused (it is empty): an existing placement under the input root (deas-inputs/...)".to_owned(),
        );
    }
    for (field, edge) in [("width", req.width), ("height", req.height)] {
        if let Some(edge) = edge {
            if edge < 1 {
                return Err(format!(
                    "the canvas {field} is refused ({edge}): a positive integer; it must also EQUAL the source image's own pixel size (the geometry wall — the plane's inpaint chain never checks mask vs image size, so this door does)"
                ));
            }
        }
    }
    if req.colors.is_empty() || req.colors.len() > MAX_COLOR_OPS {
        return Err(format!(
            "colors is refused ({} op(s)); the closed grammar is 1..={} ops per call, applied IN ORDER (later over earlier) — the owner's cap",
            req.colors.len(),
            MAX_COLOR_OPS
        ));
    }
    for (index, op) in req.colors.iter().enumerate() {
        let shape = op.resolved_shape();
        // The colour: one hex triple, or two for `shade` and two ONLY for
        // `shade`.
        let (first, second) = match op.color.split_once('-') {
            None => (op.color.as_str(), None),
            Some((head, tail)) => (head, Some(tail)),
        };
        let parsed = Rgb::parse(first).map_err(|problem| {
            format!(
                "colors[{index}].color is refused ('{}'): {problem}; the closed vocabulary is '#' + exactly six hex digits (#rrggbb), or for type 'shade' two of them joined by '-' (#rrggbb-#rrggbb)",
                op.color
            )
        })?;
        if shape != PaintShape::Shade {
            if second.is_some() {
                return Err(format!(
                    "colors[{index}].color carries a second colour ('{}'); only type 'shade' ramps between two colours (the closed vocabulary is one #rrggbb for every other type)",
                    op.color
                ));
            }
        } else {
            let Some(tail) = second else {
                return Err(format!(
                    "colors[{index}].color is refused ('{}'): type 'shade' is a two-colour linear ramp and needs both ends (#rrggbb-#rrggbb); a single colour is a flat fill and belongs to round/rect/ellipse",
                    op.color
                ));
            };
            Rgb::parse(tail).map_err(|problem| {
                format!(
                    "colors[{index}].color's second colour is refused ('{}'): {problem}; the closed grammar is two '#' + six hex digits joined by '-'",
                    op.color
                )
            })?;
        }
        let _ = parsed;
        // The extents.
        if let Some(size) = op.size {
            if !(OP_SIZE_MIN..=OP_SIZE_MAX).contains(&size) {
                return Err(format!(
                    "colors[{index}].size is refused ({size}): an integer {OP_SIZE_MIN}..={OP_SIZE_MAX} (the fallback extent for every type: the disc/capsule diameter, the rect default edge, the ellipse's axes, the glow's falloff box, the shade's ramp box)"
                ));
            }
        }
        for (field, value) in [("width", op.width), ("height", op.height)] {
            if let Some(value) = value {
                if !(OP_SIZE_MIN..=OP_SIZE_MAX).contains(&value) {
                    return Err(format!(
                        "colors[{index}].{field} is refused ({value}): an integer {OP_SIZE_MIN}..={OP_SIZE_MAX} (the shaped axis extent; absent = size). The extent frame is the clip's own frame: shape '{}' clips this op's field to {} and no op paints one pixel outside the shape it declares",
                        op.resolved_clip().word(),
                        if op.resolved_clip() == PaintClip::Rect {
                            "the whole box"
                        } else {
                            "the ellipse inscribed in it"
                        }
                    ));
                }
            }
        }
        // THE CLIP LAW (leg B, defect 1): the clip names the region the op's
        // field is bounded by inside its own extent frame. A `line` has no
        // extent frame — its geometry is the polyline — so a clip word there
        // would be a lie, and it refuses BY NAME like the points law does.
        if op.resolved_shape() == PaintShape::Line && op.shape.is_some() {
            return Err(format!(
                "colors[{index}].shape is refused under type 'line': a polyline has no extent box to clip — the capsule IS the shape. The clip vocabulary is {} and reads only the types that fill a box (rect, shade); the law is that no op paints one pixel outside the shape it declares (type vocabulary: {})",
                PaintClip::VOCABULARY,
                PaintShape::VOCABULARY
            ));
        }
        // The opacity and the blur.
        if let Some(opacity) = op.opacity {
            if !opacity.is_finite() || !(0.0..=1.0).contains(&opacity) {
                return Err(format!(
                    "colors[{index}].opacity is refused ({opacity}): a finite number 0..=1 (the alpha over the previous result; 0 paints nothing, 1 replaces)"
                ));
            }
        }
        if let Some(blur) = op.blur {
            if !(0..=MAX_COLOR_PAINT_BLUR).contains(&blur) {
                return Err(format!(
                    "colors[{index}].blur is refused ({blur}): an integer 0..=31 (the row chain's ImageBlur convention; this op's own feather, applied to its coverage only)"
                ));
            }
        }
        // The points: `line` REQUIRES them, every other type refuses them.
        match (&op.points, shape) {
            (Some(points), PaintShape::Line) => {
                if points.is_empty() || points.len() > MAX_PAINT_POINTS {
                    return Err(format!(
                        "colors[{index}].points is refused ({} point(s)); type 'line' needs 1..={} points (the capsule rides the polyline)",
                        points.len(),
                        MAX_PAINT_POINTS
                    ));
                }
                for (point_index, point) in points.iter().enumerate() {
                    if point
                        .iter()
                        .any(|coord| *coord < i64::from(i32::MIN) || *coord > i64::from(i32::MAX))
                    {
                        return Err(format!(
                            "colors[{index}].points[{point_index}] carries a coordinate outside the i32 range; coordinates are clipped to the canvas, so a point far outside paints nothing"
                        ));
                    }
                }
            }
            (Some(_), other) => {
                return Err(format!(
                    "colors[{index}].points is refused under type '{}': the closed grammar reads points for 'line' ONLY (every other type is one shape at one place, anchored at x/y)",
                    other.word()
                ));
            }
            (None, PaintShape::Line) => {
                return Err(format!(
                    "colors[{index}] is type 'line' and carries no points: the capsule needs its polyline (1..={} points); use round/rect/ellipse/glow/shade for a shape at one place",
                    MAX_PAINT_POINTS
                ));
            }
            (None, _) => {}
        }
    }
    Ok(())
}

/// The pre-rasterize work estimate in saturating u64: per op, the window's
/// FULL bbox area (unclipped — the upper bound on the pixel loop) times the
/// composite's three channels plus the two separable blur passes at their tap
/// count. The caller refuses over [`MAX_COLOR_WORK`].
pub(crate) fn work_estimate(req: &ColorPaintRequest) -> u64 {
    let mut work = 0u64;
    for op in &req.colors {
        let blur = op.blur.unwrap_or(0).max(0) as u64;
        // The window is the bbox expanded by the radius on every side, and the
        // blur's two separable passes exist only when there IS a blur.
        let grow = 2 * blur;
        let taps = 3u64.saturating_add(if blur > 0 {
            (2 * blur + 1).saturating_mul(2)
        } else {
            0
        });
        if op.resolved_shape() == PaintShape::Line {
            let size = op.resolved_size() as u64;
            let points = op.points.as_deref().map(collapse_duplicates);
            match points.as_deref() {
                None | Some([]) => {}
                Some([_single]) => {
                    let width = size.saturating_add(grow);
                    let height = size.saturating_add(grow);
                    work = work.saturating_add(width.saturating_mul(height).saturating_mul(taps));
                }
                Some(rest) => {
                    for window in rest.windows(2) {
                        let dx = (window[1][0] - window[0][0]).unsigned_abs();
                        let dy = (window[1][1] - window[0][1]).unsigned_abs();
                        let width = dx.saturating_add(size).saturating_add(grow);
                        let height = dy.saturating_add(size).saturating_add(grow);
                        work =
                            work.saturating_add(width.saturating_mul(height).saturating_mul(taps));
                    }
                }
            }
            continue;
        }
        let (bbox_x0, bbox_y0, bbox_x1, bbox_y1) = op.bounding_box();
        let width = (bbox_x1 - bbox_x0).unsigned_abs().saturating_add(grow);
        let height = (bbox_y1 - bbox_y0).unsigned_abs().saturating_add(grow);
        work = work.saturating_add(width.saturating_mul(height).saturating_mul(taps));
    }
    work
}

/// The decoded source: width, height and RGB8 pixels, row-major. The one shape
/// every downstream stage reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SourceImage {
    pub(crate) width: usize,
    pub(crate) height: usize,
    pub(crate) pixels: Vec<u8>,
}

/// The format a source's magic bytes name. `None` is "not a format this door
/// knows by magic"; the accepted pair is returned as its word.
fn sniff_format(head: &[u8]) -> Option<&'static str> {
    if head.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some("png");
    }
    if head.starts_with(b"RIFF") && head.get(8..12) == Some(b"WEBP") {
        return Some("webp");
    }
    if head.starts_with(&[0xffu8, 0xd8, 0xff]) {
        return Some("jpeg");
    }
    if head.starts_with(b"GIF8") {
        return Some("gif");
    }
    if head.starts_with(b"BM") {
        return Some("bmp");
    }
    if head.starts_with(&[b'I', b'I', 0x2a, 0x00]) || head.starts_with(&[b'M', b'M', 0x00, 0x2a]) {
        return Some("tiff");
    }
    None
}

/// The source wall's format law: the accepted set is PNG and WebP (the two
/// image decoders this crate pins), and everything else refuses BY NAME. The
/// wall runs on a 64-byte head — the same window the sibling pixel law reads —
/// so the sniff and the header dims cost no decode.
pub(crate) fn check_source_format(head: &[u8]) -> Result<&'static str, String> {
    match sniff_format(head) {
        Some(word @ ("png" | "webp")) => Ok(word),
        Some(word) => Err(format!(
            "the source is a {word} image; this door's accepted source set is png|webp (the two image decoders the crate pins: png =0.17.16 and image-webp =0.2.4) — re-save the source as one of the two"
        )),
        None => Err(
            "the source is not a PNG or a WebP: this door's accepted source set is png|webp (the two image decoders the crate pins); a file whose magic names no decodable image refuses here"
                .to_owned(),
        ),
    }
}

/// Decodes the source bytes into RGB8. PNG rides the decoder's
/// `normalize_to_color8` (palette -> RGB, sub-8-bit -> 8-bit, 16-bit -> the
/// high byte) and every colour type folds to three channels; WebP rides its own
/// decoder and drops alpha the same way. The alpha drop is the law: the painted
/// output is RGB 8-bit by contract.
pub(crate) fn decode_source(bytes: &[u8]) -> Result<SourceImage, String> {
    let format = check_source_format(&bytes[..bytes.len().min(SOURCE_HEAD_BYTES)])?;
    if format == "png" {
        decode_png_source(bytes)
    } else {
        decode_webp_source(bytes)
    }
}
fn decode_png_source(bytes: &[u8]) -> Result<SourceImage, String> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder
        .read_info()
        .map_err(|problem| format!("the source PNG's header did not parse: {problem}"))?;
    let (width, height) = reader.info().size();
    let (_, depth) = reader.output_color_type();
    if depth != BitDepth::Eight {
        return Err(format!(
            "the source PNG decoded to {depth:?} samples; the door's own normalize_to_color8 transform must land 8-bit (a decoder that will not is refused by name)"
        ));
    }
    let mut raw = vec![0u8; reader.output_buffer_size()];
    reader
        .next_frame(&mut raw)
        .map_err(|problem| format!("the source PNG did not decode: {problem}"))?;
    let channels = match reader.output_color_type().0 {
        ColorType::GrayscaleAlpha | ColorType::Rgba => 4,
        ColorType::Grayscale => 1,
        ColorType::Rgb => 3,
        other => {
            return Err(format!(
                "the source PNG decoded to the {other:?} colour type; the accepted set after normalization is grayscale, grayscale+alpha, RGB or RGBA"
            ))
        }
    };
    Ok(fold_to_rgb(width as usize, height as usize, &raw, channels))
}

/// The WebP source leg. THE LAW (leg B, defect 3): a WebP is read with
/// [`image_webp::WebPDecoder::read_image`], which answers a STILL image and,
/// for an animated one, its FIRST frame — the painted output is a still canvas
/// either way.
///
/// `num_frames()` is NOT a liveness test and must never gate this door on it:
/// the pinned decoder counts `ANMF` chunks only, so it returns **zero for every
/// still WebP** (its own doc: "the number of frames of a single loop of the
/// animation, or zero if the image is not animated"). Leg A gated on it and so
/// refused every still WebP the crate can parse — including the plane's own
/// 768x768 RGB output, which is a `VP8X` + `VP8` + `EXIF` container with no
/// animation chunks at all. The failure it reported ("carries no frames") was
/// the check's own, not the file's. `read_frame` is worse than useless here: it
/// `assert`s that the image IS animated, so it would panic on a still one.
///
/// A refusal here therefore names the decoder's own reason plus the accepted
/// set, never a maintenance state: the file parses as WebP (the wall already
/// checked the magic) and then fails to DECODE, which is a property of those
/// bytes.
fn decode_webp_source(bytes: &[u8]) -> Result<SourceImage, String> {
    let mut decoder = image_webp::WebPDecoder::new(std::io::Cursor::new(bytes))
        .map_err(|problem| webp_refusal("did not parse", &problem.to_string()))?;
    decoder.set_memory_limit(MAX_SOURCE_BYTES as usize);
    let (width, height) = decoder.dimensions();
    if width == 0 || height == 0 {
        return Err("the source WebP declares an empty canvas".to_owned());
    }
    let channels = if decoder.has_alpha() { 4 } else { 3 };
    let size = decoder
        .output_buffer_size()
        .ok_or_else(|| "the source WebP's buffer size overflows usize".to_owned())?;
    let mut raw = vec![0u8; size];
    decoder.read_image(&mut raw).map_err(|problem| {
        webp_refusal("does not decode to a still frame", &problem.to_string())
    })?;
    Ok(fold_to_rgb(width as usize, height as usize, &raw, channels))
}

/// The law EVERY WebP-leg refusal carries: the decoder's own reason, then the
/// accepted set and what is actually readable. The door maps a raster-stage
/// refusal to `maintenanceActive`, so the text is the only place the real cause
/// can live — and the cause is always the BYTES, never a maintenance state
/// (leg B, defect 3: "carries no frames" described the door's own check, not
/// the file).
fn webp_refusal(stage: &str, problem: &str) -> String {
    format!(
        "the source WebP {stage} ({problem}); the decoder reports no pixel data for those bytes. A still WebP — VP8 (lossy) or VP8L (lossless) — and the FIRST frame of an animated one are all readable, so this file is truncated, carries a chunk its container disagrees about, or is not the image its header claims; the accepted source set is png|webp"
    )
}

/// Folds an N-channel row-major buffer into three channels per pixel, dropping
/// any alpha (the output is RGB 8-bit by contract).
fn fold_to_rgb(width: usize, height: usize, raw: &[u8], channels: usize) -> SourceImage {
    let count = width.saturating_mul(height);
    let mut pixels = Vec::with_capacity(count.saturating_mul(3));
    for index in 0..count {
        let at = index.saturating_mul(channels);
        match channels {
            1 => {
                let gray = *raw.get(at).unwrap_or(&0);
                pixels.extend_from_slice(&[gray, gray, gray]);
            }
            3 => pixels.extend_from_slice(raw.get(at..at + 3).unwrap_or(&[0, 0, 0])),
            _ => pixels.extend_from_slice(raw.get(at..at + 3).unwrap_or(&[0, 0, 0])),
        }
    }
    SourceImage {
        width,
        height,
        pixels,
    }
}

/// The head window the source wall reads: 64 bytes, the same window the sibling
/// pixel law reads, so the magic sniff and the header dims cost no decode.
pub(crate) fn read_source_head(path: &Path) -> Result<Vec<u8>, String> {
    use std::io::Read as _;
    let mut file = std::fs::File::open(path)
        .map_err(|problem| format!("the source cannot be opened: {problem}"))?;
    let mut head = Vec::new();
    file.by_ref()
        .take(SOURCE_HEAD_BYTES as u64)
        .read_to_end(&mut head)
        .map_err(|problem| format!("the source's head cannot be read: {problem}"))?;
    Ok(head)
}

/// The full source read, BOUNDED by [`MAX_SOURCE_BYTES`]: the decode is CPU and
/// the canvas law bounds the pixels, so a file far larger than any image the
/// canvas law admits refuses here rather than being read into memory at all.
pub(crate) fn read_source(path: &Path) -> Result<Vec<u8>, String> {
    use std::io::Read as _;
    let mut file = std::fs::File::open(path)
        .map_err(|problem| format!("the source cannot be opened: {problem}"))?;
    let mut buffer = Vec::new();
    file.by_ref()
        .take(MAX_SOURCE_BYTES + 1)
        .read_to_end(&mut buffer)
        .map_err(|problem| format!("the source cannot be read: {problem}"))?;
    if buffer.len() as u64 > MAX_SOURCE_BYTES {
        return Err(format!(
            "the source exceeds the {}-byte read ceiling; the canvas law admits 16,777,216 px, so a file far larger than that is not an image this door can paint",
            MAX_SOURCE_BYTES
        ));
    }
    Ok(buffer)
}

/// THE GUARDED WRITE, one home: the walk wall, then the content-address law.
///
/// The walk is [`files::symlink_free_under`] verbatim — no component under the
/// input root may be a link, so a symlinked `paints/` folder or a symlinked
/// placement file can never receive the paint. The content-address law is the
/// sibling buffer door's collision rule restated for a placement with no ledger:
/// the name IS the hash, so an existing file at that name is either this exact
/// paint (DEDUP — nothing is written, the answer reports the bytes that are
/// already there) or a squat (REPLACE — the correct content is the only thing
/// that may live at its own hash). A length prefilter keeps the dedup check off
/// the read path for the common case: a different length cannot be the same
/// bytes, and the hash only runs on a length match.
///
/// # Errors
///
/// `maintenanceActive` for a symlinked component, an unpreparable folder, an
/// unreadable squatter or an unwritable placement.
pub(crate) fn write_placed(
    root: &Path,
    placement: &str,
    painted: &[u8],
    sha: &str,
) -> Result<u64, ApiError> {
    let segments: Vec<&str> = placement.split('/').collect();
    if !files::symlink_free_under(root, &segments) {
        return Err(ApiError::new(ErrorKind::MaintenanceActive).with_hint(
            "a component of the paint placement is a symlink; the plane never writes through a link under a served root",
        ));
    }
    let mut target = root.to_path_buf();
    for segment in &segments {
        target.push(segment);
    }
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent).map_err(|problem| {
            ApiError::new(ErrorKind::MaintenanceActive).with_hint(format!(
                "the paint placement folder cannot be prepared: {problem}"
            ))
        })?;
    }
    let length = painted.len() as u64;
    if let Ok(metadata) = std::fs::metadata(&target) {
        if metadata.is_file() && metadata.len() == length {
            let existing = std::fs::read(&target).map_err(|problem| {
                ApiError::new(ErrorKind::MaintenanceActive).with_hint(format!(
                    "a file already sits at the paint placement but cannot be read, and the door will not overwrite what it cannot check: {problem}"
                ))
            })?;
            use sha2::{Digest, Sha256};
            if format!("{:x}", Sha256::digest(&existing)) == sha {
                // The dedup path: the same content already lives at its own
                // hash. Nothing is written and nothing is moved.
                return Ok(length);
            }
        }
    }
    std::fs::write(&target, painted).map_err(|problem| {
        ApiError::new(ErrorKind::MaintenanceActive).with_hint(format!(
            "the painted PNG cannot be written to its placement: {problem}"
        ))
    })?;
    Ok(length)
}

/// The rasterizer: the ops composited over the source IN ORDER, then the PNG
/// encode. Runs under `spawn_blocking` — the door never rasterizes on the lane
/// thread. The error text names the cause (the door maps it to
/// `maintenanceActive`; a law-validated spec cannot fail these paths by grammar).
pub(crate) fn rasterize(source: &SourceImage, req: &ColorPaintRequest) -> Result<Vec<u8>, String> {
    // The geometry wall against the TRUTH: the door's wall already measured the
    // header, and a lying header lands here rather than painting a wrong canvas.
    for (field, edge, actual) in [
        ("width", req.width, source.width as i64),
        ("height", req.height, source.height as i64),
    ] {
        if let Some(edge) = edge {
            if edge != actual {
                return Err(format!(
                    "the body's canvas {field} is {edge} but the source image is {actual} px on that axis: the geometry wall requires an absent width/height (the canvas IS the source's own pixel size) or one that EQUALS it"
                ));
            }
        }
    }
    let width = source.width;
    let height = source.height;
    let mut canvas = source.pixels.clone();
    for op in &req.colors {
        paint_op(&mut canvas, width, height, op, &source.pixels);
    }
    encode_png_rgb(&canvas, width, height)
}

/// The whole paint in one blocking task: decode, composite, encode.
pub(crate) fn paint(source: &[u8], req: &ColorPaintRequest) -> Result<Vec<u8>, String> {
    let decoded = decode_source(source)?;
    rasterize(&decoded, req)
}

/// One op: build its coverage (and colour) field over the feather window,
/// feather it, composite the in-canvas part over the result. Every stage is
/// integer.
fn paint_op(canvas: &mut [u8], width: usize, height: usize, op: &ColorOp, source: &[u8]) {
    if width == 0 || height == 0 {
        return;
    }
    let blur = op.blur.unwrap_or(0).max(0);
    let (bbox_x0, bbox_y0, bbox_x1, bbox_y1) = op.bounding_box();
    // The O(1) clip (the sibling's law): the coverage is zero outside the
    // bbox, so a bbox that misses the canvas paints NOTHING and is skipped
    // before a single byte is allocated.
    if bbox_x1 <= 0 || bbox_y1 <= 0 || bbox_x0 >= width as i64 || bbox_y0 >= height as i64 {
        return;
    }
    // The window: the bbox grown by the feather, then clipped to the reach of
    // an in-canvas pixel (a tap further than the radius from the window cannot
    // reach one). The clip keeps an op sitting far off the canvas from
    // allocating a window the size of its own bbox.
    let reach = blur;
    let x0 = (bbox_x0 - reach).max(-reach).min(width as i64 + reach);
    let x1 = (bbox_x1 + reach).max(-reach).min(width as i64 + reach);
    let y0 = (bbox_y0 - reach).max(-reach).min(height as i64 + reach);
    let y1 = (bbox_y1 + reach).max(-reach).min(height as i64 + reach);
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let win_width = (x1 - x0) as usize;
    let win_height = (y1 - y0) as usize;
    let count = win_width * win_height;
    // The coverage field (Q8, 0..=256) and the colour field (three bytes).
    let mut coverage = vec![0u16; count];
    let mut colour = vec![0u8; count * 3];
    let shape = op.resolved_shape();
    let clip = op.resolved_clip();
    let (first, second) = split_shade_colours(&op.color);
    let alpha = op.resolved_opacity_q8();
    let erase = op.resolved_erase();
    let (extent_width, extent_height) = op.resolved_dims();
    // The polyline collapses ONCE per op (the sibling's law); rebuilding it per
    // pixel would make a 1000-point line O(pixels x points).
    let points = op
        .points
        .as_deref()
        .map(collapse_duplicates)
        .unwrap_or_default();
    for row in 0..win_height {
        let py = y0 + row as i64;
        for column in 0..win_width {
            let px = x0 + column as i64;
            let index = row * win_width + column;
            let (amount, rgb) = coverage_at(
                shape,
                clip,
                op,
                px,
                py,
                &points,
                first,
                second,
                extent_width,
                extent_height,
            );
            // The ERASER: restore the source's own pixel inside the shape's
            // coverage instead of the op's colour. An off-canvas window tap has
            // no source pixel; the composite's own canvas clip skips it.
            let rgb = if erase {
                source_rgb_at(source, width, height, px, py)
            } else {
                rgb
            };
            coverage[index] = amount;
            colour[index * 3] = rgb.0;
            colour[index * 3 + 1] = rgb.1;
            colour[index * 3 + 2] = rgb.2;
        }
    }
    // The feather: this op's coverage only, over the window's own support.
    if blur > 0 {
        gaussian_blur_u16(&mut coverage, win_width, win_height, blur as usize);
    }
    // The composite: source-over in fixed point, exact at alpha 256, over the
    // in-canvas slice of the window only.
    for row in 0..win_height {
        let py = y0 + row as i64;
        if py < 0 || py >= height as i64 {
            continue;
        }
        let base_row = py as usize * width;
        for column in 0..win_width {
            let px = x0 + column as i64;
            if px < 0 || px >= width as i64 {
                continue;
            }
            let index = row * win_width + column;
            let amount = ((alpha as u32) * u32::from(coverage[index]) + 128) >> 8;
            if amount == 0 {
                continue;
            }
            let at = (base_row + px as usize) * 3;
            for channel in 0..3usize {
                let base = i32::from(canvas[at + channel]);
                let target = i32::from(colour[index * 3 + channel]);
                #[allow(clippy::cast_possible_truncation)]
                let mixed = base + (((target - base) * amount as i32 + 128) >> 8);
                canvas[at + channel] = mixed.clamp(0, 255) as u8;
            }
        }
    }
}

/// The source's own RGB at integer pixel (px, py), clipped to the canvas (an
/// off-canvas tap reads black — the composite's own canvas clip skips it).
fn source_rgb_at(source: &[u8], width: usize, height: usize, px: i64, py: i64) -> Rgb {
    if px < 0 || py < 0 || px >= width as i64 || py >= height as i64 {
        return Rgb(0, 0, 0);
    }
    let at = ((py as usize) * width + (px as usize)) * 3;
    Rgb(source[at], source[at + 1], source[at + 2])
}

/// Splits a `color` value into its one or two `#rrggbb` triples. The grammar
/// wall has already validated the shape of the string; this only reads it.
fn split_shade_colours(text: &str) -> (Rgb, Option<Rgb>) {
    match text.split_once('-') {
        None => (Rgb::parse(text).unwrap_or(Rgb(0, 0, 0)), None),
        Some((head, tail)) => (
            Rgb::parse(head).unwrap_or(Rgb(0, 0, 0)),
            Rgb::parse(tail).ok(),
        ),
    }
}

/// One pixel's coverage (Q8 0..=256) and colour under `shape`. The colour of a
/// pixel OUTSIDE the shape is the op's own first colour (for `shade`, the ramp
/// clamped to its nearest endpoint) — that is what a feathered bleed carries.
#[allow(clippy::too_many_arguments)]
fn coverage_at(
    shape: PaintShape,
    clip: PaintClip,
    op: &ColorOp,
    px: i64,
    py: i64,
    points: &[[i64; 2]],
    first: Rgb,
    second: Option<Rgb>,
    extent_width: i64,
    extent_height: i64,
) -> (u16, Rgb) {
    let dx = px - op.x;
    let dy = py - op.y;
    match shape {
        PaintShape::Rect | PaintShape::Shade => {
            // THE CLIP LAW (defect 1): the box test is the `rect` clip; the
            // `ellipse` clip is the ellipse INSCRIBED in the same box, and it
            // can only REMOVE coverage. Nothing else in the op reads the clip:
            // round/ellipse/glow are already ellipse-clipped by their own
            // geometry and `line` refuses the key.
            let inside = dx >= 0
                && dy >= 0
                && dx < extent_width
                && dy < extent_height
                && clip_covers(clip, shape, op, px, py, extent_width, extent_height);
            let rgb = match second {
                None => first,
                Some(end) => {
                    // The ramp: the clamped projection onto the anchor ->
                    // opposite-corner vector, quantized to Q8.
                    let length_sq = (extent_width as i128) * (extent_width as i128)
                        + (extent_height as i128) * (extent_height as i128);
                    if length_sq == 0 {
                        return (256, first);
                    }
                    let projection = (dx as i128) * (extent_width as i128)
                        + (dy as i128) * (extent_height as i128);
                    let t = (projection * 256 / length_sq).clamp(0, 256);
                    Rgb(
                        ramp_channel(first.0, end.0, t),
                        ramp_channel(first.1, end.1, t),
                        ramp_channel(first.2, end.2, t),
                    )
                }
            };
            (if inside { 256 } else { 0 }, rgb)
        }
        PaintShape::Round => {
            let size = op.resolved_size();
            let inside = 4 * (dx * dx + dy * dy) <= size * size;
            (if inside { 256 } else { 0 }, first)
        }
        PaintShape::Ellipse => {
            // (2dx)^2 * B^2 + (2dy)^2 * A^2 <= (A*B)^2, the inclusive
            // boundary, in exact integers (i128: the extents are 8192-bounded).
            let a = extent_width;
            let b = extent_height;
            let inside = 4 * (dx * dx * b * b + dy * dy * a * a) <= a * a * b * b;
            (if inside { 256 } else { 0 }, first)
        }
        PaintShape::Glow => {
            // The falloff box: the two floor radii.
            let rx = extent_width / 2;
            let ry = extent_height / 2;
            if rx <= 0 || ry <= 0 {
                return (0, first);
            }
            let radius_sq = (rx as i128) * (rx as i128) * (ry as i128) * (ry as i128);
            let distance_sq = (dx as i128) * (dx as i128) * (ry as i128) * (ry as i128)
                + (dy as i128) * (dy as i128) * (rx as i128) * (rx as i128);
            if distance_sq > radius_sq {
                return (0, first);
            }
            // coverage = 256 * (1 - t)^2 with t = d^2 / r^2, in integers.
            let remaining = 256 - ((distance_sq as i64) * 256 / (radius_sq as i64));
            let remaining = remaining.clamp(0, 256);
            let amount = (remaining * remaining) / 256;
            (amount.clamp(0, 256) as u16, first)
        }
        PaintShape::Line => {
            let size = op.resolved_size();
            let inside = line_covers(points, px, py, size);
            (if inside { 256 } else { 0 }, first)
        }
    }
}

/// THE CLIP PREDICATE (leg B, defect 1): whether one pixel survives the op's
/// declared clip. `Rect` keeps every pixel of the extent box (today's law);
/// `Ellipse` keeps only the pixels inside the ellipse INSCRIBED in that box.
///
/// The box-anchored types (`rect`, `shade`) own the box `[x, x+w) x [y, y+h)`,
/// so the ellipse's real centre is `(x + w/2, y + h/2)` and its semi-axes are
/// `(w/2, h/2)`. Doubling every term to stay in integers gives
/// `((2dx - (w-1))/w)^2 + ((2dy - (h-1))/h)^2 <= 1`, i.e.
/// `(2dx-(w-1))^2 * h^2 + (2dy-(h-1))^2 * w^2 <= w^2 * h^2` — EXACT, no float,
/// and it is the pixel-centre convention the box's own `[x, x+w)` law implies
/// (the box's w columns have their centres at x+0.5 .. x+w-0.5).
///
/// Every other type's own geometry already IS its clip, so the predicate is
/// total here and the callers only invoke it for the box-anchored pair:
/// `round`/`ellipse` are the inscribed ellipse of their own extent box, `glow`
/// fades to zero outside it, and `line` refuses the key.
fn clip_covers(
    clip: PaintClip,
    shape: PaintShape,
    op: &ColorOp,
    px: i64,
    py: i64,
    extent_width: i64,
    extent_height: i64,
) -> bool {
    match clip {
        PaintClip::Rect => true,
        PaintClip::Ellipse => match shape {
            PaintShape::Rect | PaintShape::Shade => {
                let dx = 2 * (px - op.x) - (extent_width - 1);
                let dy = 2 * (py - op.y) - (extent_height - 1);
                let width = extent_width as i128;
                let height = extent_height as i128;
                let dx = dx as i128;
                let dy = dy as i128;
                dx * dx * height * height + dy * dy * width * width
                    <= width * width * height * height
            }
            // The centred types: the ellipse inscribed in the box centred at
            // (x, y) with full extents w x h — the same inclusive boundary law
            // the `ellipse` type rides, so the two doors cannot drift.
            _ => {
                let width = extent_width as i128;
                let height = extent_height as i128;
                let dx = (px - op.x) as i128;
                let dy = (py - op.y) as i128;
                4 * (dx * dx * height * height + dy * dy * width * width)
                    <= width * width * height * height
            }
        },
    }
}

/// One ramp channel at Q8 parameter `t` (0..=256).
fn ramp_channel(start: u8, end: u8, t: i128) -> u8 {
    let delta = i64::from(end) - i64::from(start);
    let value = i64::from(start) + ((delta * t as i64 + 128) >> 8);
    value.clamp(0, 255) as u8
}

/// The `line` capsule's coverage test: the distance from the pixel to the
/// polyline (already collapsed by the caller), f64 for the projection — the
/// sibling's law, deterministic IEEE 754, and the boundary is deterministic
/// either way which is what the golden pins need.
fn line_covers(points: &[[i64; 2]], px: i64, py: i64, size: i64) -> bool {
    if points.is_empty() {
        return false;
    }
    if points.len() == 1 {
        let dx = px - points[0][0];
        let dy = py - points[0][1];
        return 4 * (dx * dx + dy * dy) <= size * size;
    }
    let half = size as f64 / 2.0;
    let half_sq = half * half;
    for window in points.windows(2) {
        let from = window[0];
        let seg_dx = (window[1][0] - from[0]) as f64;
        let seg_dy = (window[1][1] - from[1]) as f64;
        let length_sq = seg_dx * seg_dx + seg_dy * seg_dy;
        let offset_x = px as f64 - from[0] as f64;
        let offset_y = py as f64 - from[1] as f64;
        let inside = if length_sq > 0.0 {
            let t = ((offset_x * seg_dx + offset_y * seg_dy) / length_sq).clamp(0.0, 1.0);
            let dx = offset_x - t * seg_dx;
            let dy = offset_y - t * seg_dy;
            dx * dx + dy * dy <= half_sq
        } else {
            offset_x * offset_x + offset_y * offset_y <= half_sq
        };
        if inside {
            return true;
        }
    }
    false
}

/// The separable fixed-point Gaussian blur over a Q8 coverage field: the
/// sibling door's KERNEL exactly (normalized Gaussian over a +/-n window, the
/// effective sigma IS n, u16 weights summing EXACTLY 65536 with the residual on
/// the centre, round-to-nearest, pure integer convolution) and ZERO padding at
/// the window's edge — the field is the shape's own coverage and is zero
/// outside it, so zero is the exact value there (a reflect would mirror the
/// shape's own edge back into its feather; see the module's blur law).
fn gaussian_blur_u16(field: &mut [u16], width: usize, height: usize, radius: usize) {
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
    let sum: u32 = weights.iter().map(|weight| u32::from(*weight)).sum();
    let residual = 65536i64 - i64::from(sum);
    weights[radius] = (i64::from(weights[radius]) + residual) as u16;
    debug_assert_eq!(
        weights.iter().map(|weight| u32::from(*weight)).sum::<u32>(),
        65536
    );
    // Pass 1: horizontal, zero padding at the window's edge.
    let mut scratch = vec![0u16; width * height];
    for (y, row) in field.chunks_exact(width).enumerate() {
        let out = &mut scratch[y * width..(y + 1) * width];
        for (x, slot) in out.iter_mut().enumerate() {
            let mut acc = 0u64;
            for (offset, weight) in weights.iter().enumerate() {
                let source = x as i64 + offset as i64 - radius as i64;
                if let Ok(index) = usize::try_from(source) {
                    if let Some(value) = row.get(index) {
                        acc += u64::from(*value) * u64::from(*weight);
                    }
                }
            }
            *slot = ((acc + 32768) >> 16) as u16;
        }
    }
    // Pass 2: vertical, from the scratch back into the field.
    for y in 0..height {
        for x in 0..width {
            let mut acc = 0u64;
            for (offset, weight) in weights.iter().enumerate() {
                let source = y as i64 + offset as i64 - radius as i64;
                if let Ok(index) = usize::try_from(source) {
                    let at = index * width + x;
                    if let Some(value) = scratch.get(at) {
                        acc += u64::from(*value) * u64::from(*weight);
                    }
                }
            }
            field[y * width + x] = ((acc + 32768) >> 16) as u16;
        }
    }
}

/// The PNG encode: RGB, 8-bit depth, one byte per channel per pixel row-major.
/// The `png` crate is exact-pinned `=0.17.16` and writes no timestamp chunks:
/// same pixels in, same bytes out.
fn encode_png_rgb(pixels: &[u8], width: usize, height: usize) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    let mut encoder = Encoder::new(&mut bytes, width as u32, height as u32);
    encoder.set_color(ColorType::Rgb);
    encoder.set_depth(BitDepth::Eight);
    encoder
        .write_header()
        .and_then(|mut writer| writer.write_image_data(pixels))
        .map_err(|problem| format!("the painted PNG encode failed: {problem}"))?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn request(value: serde_json::Value) -> ColorPaintRequest {
        serde_json::from_value(value).expect("the fixture parses")
    }

    /// A minimal legal body: one round op.
    fn minimal() -> serde_json::Value {
        json!({"source": "deas-inputs/base.png",
               "colors": [{"color": "#c85a2a", "x": 32, "y": 32, "size": 16}]})
    }

    /// A legal body over a `width` x `height` canvas (the geometry wall).
    fn on_canvas(width: i64, height: i64, colors: serde_json::Value) -> serde_json::Value {
        json!({"source": "deas-inputs/base.png", "width": width, "height": height,
               "colors": colors})
    }

    // ── grammar: the closed key set, the required keys, the vocabularies ──

    #[test]
    fn the_grammar_is_closed_and_unknown_keys_refuse_by_name() {
        let mut body = minimal();
        body["blend"] = json!("multiply");
        let problem = serde_json::from_value::<ColorPaintRequest>(body)
            .unwrap_err()
            .to_string();
        assert!(problem.contains("blend"), "names the key: {problem}");
        // A nested unknown key refuses the same way.
        let mut body = minimal();
        body["colors"][0]["softness"] = json!(0.5);
        let problem = serde_json::from_value::<ColorPaintRequest>(body)
            .unwrap_err()
            .to_string();
        assert!(problem.contains("softness"), "names the key: {problem}");
        // `colors` and `source` are REQUIRED.
        let mut body = minimal();
        body.as_object_mut().unwrap().remove("colors");
        let problem = serde_json::from_value::<ColorPaintRequest>(body)
            .unwrap_err()
            .to_string();
        assert!(
            problem.contains("colors"),
            "names the missing key: {problem}"
        );
        let mut body = minimal();
        body.as_object_mut().unwrap().remove("source");
        let problem = serde_json::from_value::<ColorPaintRequest>(body)
            .unwrap_err()
            .to_string();
        assert!(
            problem.contains("source"),
            "names the missing key: {problem}"
        );
        // An op missing its anchor refuses by name too.
        let mut body = minimal();
        body["colors"][0].as_object_mut().unwrap().remove("x");
        let problem = serde_json::from_value::<ColorPaintRequest>(body)
            .unwrap_err()
            .to_string();
        assert!(problem.contains('x'), "names the missing key: {problem}");
    }

    #[test]
    fn floats_refuse_by_shape_on_every_integer_field() {
        // Every integer field refuses a float by SHAPE (the serde type law).
        let op = json!({"color": "#000000", "x": 0, "y": 0, "size": 16,
                        "width": 8, "height": 8, "blur": 4});
        for field in ["size", "x", "y", "width", "height", "blur"] {
            let mut mutated = op.clone();
            mutated[field] = json!(8.5);
            let body = json!({"source": "s", "colors": [mutated]});
            assert!(
                serde_json::from_value::<ColorPaintRequest>(body).is_err(),
                "colors[].{field}: a float refuses"
            );
        }
        for field in ["width", "height"] {
            let mut body = minimal();
            body[field] = json!(64.5);
            assert!(
                serde_json::from_value::<ColorPaintRequest>(body).is_err(),
                "{field}: a float refuses"
            );
        }
        // A point coordinate carrying a float refuses by shape too.
        let problem = serde_json::from_value::<ColorPaintRequest>(json!({
            "source": "s",
            "colors": [{"color": "#000000", "type": "line", "x": 0, "y": 0,
                        "points": [[1.5, 2]]}]
        }))
        .unwrap_err()
        .to_string();
        assert!(!problem.is_empty(), "the point refuses: {problem}");
        // And `opacity` is the ONE float field: 0.5 parses, "0.5" does not.
        let mut body = minimal();
        body["colors"][0]["opacity"] = json!(0.5);
        assert!(serde_json::from_value::<ColorPaintRequest>(body).is_ok());
        let mut body = minimal();
        body["colors"][0]["opacity"] = json!("0.5");
        assert!(serde_json::from_value::<ColorPaintRequest>(body).is_err());
    }

    #[test]
    fn the_colour_vocabulary_is_hex_only_and_shade_carries_two() {
        // The accepted forms.
        for text in ["#000000", "#ffffff", "#C85A2A", "#0a0b0c"] {
            let mut body = minimal();
            body["colors"][0]["color"] = json!(text);
            assert!(validate(&request(body)).is_ok(), "{text}");
        }
        // The refusals name the law.
        for (text, needle) in [
            ("c85a2a", "must start with '#'"),
            ("#c85a2", "six hex digits"),
            ("#c85a2aab", "six hex digits"),
            ("#c85a2z", "six hex digits"),
            ("rgb(1,2,3)", "must start with '#'"),
        ] {
            let mut body = minimal();
            body["colors"][0]["color"] = json!(text);
            let problem = validate(&request(body)).unwrap_err();
            assert!(problem.contains(needle), "{text}: {problem}");
        }
        // The object form the design floated is NOT carried: it refuses by shape.
        let problem = serde_json::from_value::<ColorPaintRequest>(json!({
            "source": "s",
            "colors": [{"color": {"r": 1, "g": 2, "b": 3}, "x": 0, "y": 0}]
        }))
        .unwrap_err()
        .to_string();
        assert!(problem.contains("color") || problem.contains("invalid type"));
        // A second colour outside `shade` refuses.
        let mut body = minimal();
        body["colors"][0]["color"] = json!("#c85a2a-#ddeeff");
        assert!(validate(&request(body)).unwrap_err().contains("shade"));
        // `shade` needs BOTH ends.
        let body = on_canvas(
            64,
            64,
            json!([{"color": "#c85a2a", "type": "shade", "x": 0, "y": 0,
                    "width": 32, "height": 32}]),
        );
        assert!(validate(&request(body)).unwrap_err().contains("both ends"));
        // A legal shade.
        let body = on_canvas(
            64,
            64,
            json!([{"color": "#c85a2a-#ddeeff", "type": "shade", "x": 0, "y": 0,
                    "width": 32, "height": 32}]),
        );
        assert!(validate(&request(body)).is_ok());
        // A shade whose second end is malformed refuses and says which.
        let body = on_canvas(
            64,
            64,
            json!([{"color": "#c85a2a-nope", "type": "shade", "x": 0, "y": 0}]),
        );
        assert!(validate(&request(body))
            .unwrap_err()
            .contains("second colour"));
    }

    #[test]
    fn the_shape_vocabulary_is_closed_and_defaults_to_round() {
        for word in ["round", "rect", "ellipse", "line", "glow", "shade"] {
            // `shade` is the one type whose colour vocabulary needs both ends.
            let color = if word == "shade" {
                "#000000-#ffffff"
            } else {
                "#000000"
            };
            let mut op = serde_json::Map::new();
            op.insert("color".to_owned(), json!(color));
            op.insert("type".to_owned(), json!(word));
            op.insert("x".to_owned(), json!(32));
            op.insert("y".to_owned(), json!(32));
            op.insert("size".to_owned(), json!(8));
            // `line` is the only type that reads points.
            if word == "line" {
                op.insert("points".to_owned(), json!([[8, 8], [40, 40]]));
            }
            let body = json!({"source": "deas-inputs/base.png",
                              "colors": [serde_json::Value::Object(op)]});
            assert!(validate(&request(body)).is_ok(), "{word}");
        }
        let problem = serde_json::from_value::<ColorPaintRequest>(json!({
            "source": "s",
            "colors": [{"color": "#000000", "type": "circle", "x": 0, "y": 0}]
        }))
        .unwrap_err()
        .to_string();
        assert!(problem.contains("circle"), "names the word: {problem}");
        // The surfaced word list IS the serde vocabulary, pinned word for word
        // (the constant exists so a refusal hint and the grammar can never drift).
        let surfaced: Vec<&str> = PaintShape::VOCABULARY.split('|').collect();
        assert_eq!(surfaced.len(), 6);
        for (shape, word) in [
            (PaintShape::Round, "round"),
            (PaintShape::Rect, "rect"),
            (PaintShape::Ellipse, "ellipse"),
            (PaintShape::Line, "line"),
            (PaintShape::Glow, "glow"),
            (PaintShape::Shade, "shade"),
        ] {
            assert_eq!(shape.word(), word);
            assert!(surfaced.contains(&word), "{word} rides the surfaced list");
        }
        // Absent type resolves to round.
        let op: ColorOp =
            serde_json::from_value(json!({"color": "#000000", "x": 0, "y": 0})).expect("parses");
        assert_eq!(op.resolved_shape(), PaintShape::Round);
        assert_eq!(op.resolved_size(), DEFAULT_OP_SIZE);
        assert_eq!(op.resolved_opacity_q8(), 256, "absent opacity is opaque");
        // The extent law: round/line carry one axis, everything else two.
        let round: ColorOp =
            serde_json::from_value(json!({"color": "#000000", "x": 0, "y": 0, "size": 16}))
                .expect("parses");
        assert_eq!(round.resolved_dims(), (16, 16));
        let ellipse: ColorOp = serde_json::from_value(
            json!({"color": "#000000", "type": "ellipse", "x": 0, "y": 0, "size": 16,
                   "width": 24, "height": 8}),
        )
        .expect("parses");
        assert_eq!(ellipse.resolved_dims(), (24, 8));
        let defaulted: ColorOp =
            serde_json::from_value(json!({"color": "#000000", "type": "rect", "x": 0, "y": 0}))
                .expect("parses");
        assert_eq!(
            defaulted.resolved_dims(),
            (DEFAULT_OP_SIZE, DEFAULT_OP_SIZE),
            "an absent size falls back to the one constant"
        );
    }

    #[test]
    fn the_owner_cap_is_twenty_and_the_bounds_name_their_laws() {
        // The cap: 1..=20, named.
        let ops: Vec<serde_json::Value> = (0..20)
            .map(|index| json!({"color": "#000000", "x": index, "y": 0, "size": 8}))
            .collect();
        let body = on_canvas(64, 64, json!(ops));
        assert!(validate(&request(body)).is_ok(), "20 is the cap, legal");
        let mut too_many = ops.clone();
        too_many.push(json!({"color": "#000000", "x": 0, "y": 0, "size": 8}));
        let body = on_canvas(64, 64, json!(too_many));
        let problem = validate(&request(body)).unwrap_err();
        assert!(problem.contains("1..=20"), "names the cap: {problem}");
        assert!(problem.contains("IN ORDER"), "names the order law");
        // Empty refuses.
        let body = on_canvas(64, 64, json!([]));
        assert!(validate(&request(body)).unwrap_err().contains("1..=20"));
        // The extents.
        let mut body = minimal();
        body["colors"][0]["size"] = json!(0);
        assert!(validate(&request(body)).unwrap_err().contains("1..=8192"));
        let mut body = minimal();
        body["colors"][0]["size"] = json!(8193);
        assert!(validate(&request(body)).unwrap_err().contains("1..=8192"));
        let mut body = minimal();
        body["colors"][0]["size"] = json!(8192);
        assert!(validate(&request(body)).is_ok(), "the ceiling is legal");
        // The opacity and the blur.
        let mut body = minimal();
        body["colors"][0]["opacity"] = json!(1.5);
        assert!(validate(&request(body)).unwrap_err().contains("0..=1"));
        let mut body = minimal();
        body["colors"][0]["opacity"] = json!(-0.1);
        assert!(validate(&request(body)).is_err());
        let mut body = minimal();
        body["colors"][0]["opacity"] = json!(0.0);
        assert!(
            validate(&request(body)).is_ok(),
            "0 is legal (paints nothing)"
        );
        let mut body = minimal();
        body["colors"][0]["blur"] = json!(32);
        assert!(validate(&request(body)).unwrap_err().contains("0..=31"));
        let mut body = minimal();
        body["colors"][0]["blur"] = json!(31);
        assert!(validate(&request(body)).is_ok());
        // The points law per type.
        let body = on_canvas(
            64,
            64,
            json!([{"color": "#000000", "type": "line", "x": 0, "y": 0, "size": 8}]),
        );
        assert!(validate(&request(body)).unwrap_err().contains("no points"));
        let many: Vec<serde_json::Value> = (0..1001)
            .map(|index| json!([index % 64, index % 64]))
            .collect();
        let body = on_canvas(
            64,
            64,
            json!([{"color": "#000000", "type": "line", "x": 0, "y": 0,
                    "size": 8, "points": many}]),
        );
        assert!(validate(&request(body)).unwrap_err().contains("1..=1000"));
        let empty_points = on_canvas(
            64,
            64,
            json!([{"color": "#000000", "type": "line", "x": 0, "y": 0,
                    "size": 8, "points": []}]),
        );
        assert!(validate(&request(empty_points))
            .unwrap_err()
            .contains("1..=1000"));
        // Points under a non-line type refuse by name.
        let mut body = minimal();
        body["colors"][0]["points"] = json!([[1, 1]]);
        assert!(validate(&request(body))
            .unwrap_err()
            .contains("'line' ONLY"));
        // Out-of-range coordinates refuse.
        let body = on_canvas(
            64,
            64,
            json!([{"color": "#000000", "type": "line", "x": 0, "y": 0,
                    "size": 8, "points": [[i64::from(i32::MIN) - 1, 0]]}]),
        );
        assert!(validate(&request(body)).unwrap_err().contains("i32"));
        // The geometry wall's own half: a canvas edge must equal the source.
        let mut body = minimal();
        body["width"] = json!(0);
        assert!(validate(&request(body))
            .unwrap_err()
            .contains("geometry wall"));
    }

    // ── the work bound ──

    #[test]
    fn the_work_estimate_bounds_the_raster_and_counts_the_window() {
        // A small spec is far under the cap.
        assert!(work_estimate(&request(minimal())) <= MAX_COLOR_WORK);
        // The cap is the owner's: 20 full-canvas ops on a 4096x4096 canvas
        // cross 2^28 even at blur 0 (each op alone is 16.7M px x 3 channels).
        let ops: Vec<serde_json::Value> = (0..20)
            .map(|_| {
                json!({"color": "#000000", "type": "rect", "x": 0, "y": 0,
                       "width": 4096, "height": 4096})
            })
            .collect();
        let body = on_canvas(4096, 4096, json!(ops));
        assert!(work_estimate(&request(body)) > MAX_COLOR_WORK);
        // Two full-canvas ops fit (2 x 16.7M x 3 = 100M < 2^28).
        let two: Vec<serde_json::Value> = (0..2)
            .map(|_| {
                json!({"color": "#000000", "type": "rect", "x": 0, "y": 0,
                       "width": 4096, "height": 4096})
            })
            .collect();
        let body = on_canvas(4096, 4096, json!(two));
        assert!(work_estimate(&request(body)) <= MAX_COLOR_WORK);
        // The blur multiplies: the same two ops at blur 16 cross the cap
        // (window (4096+32)^2 x (3 + 33*2) each).
        let blurred: Vec<serde_json::Value> = (0..2)
            .map(|_| {
                json!({"color": "#000000", "type": "rect", "x": 0, "y": 0,
                       "width": 4096, "height": 4096, "blur": 16})
            })
            .collect();
        let body = on_canvas(4096, 4096, json!(blurred));
        assert!(work_estimate(&request(body)) > MAX_COLOR_WORK);
        // The unclipped bbox law: an op entirely OUTSIDE the canvas still
        // counts its full box (a clipped-area-only count would let a 20-op
        // spec pass the cap while iterating billions of clipped-out pixels).
        let outside: Vec<serde_json::Value> = (0..20)
            .map(|index| {
                json!({"color": "#000000", "type": "rect",
                       "x": 1_000_000 + index, "y": 1_000_000,
                       "width": 8192, "height": 8192})
            })
            .collect();
        let body = on_canvas(64, 64, json!(outside));
        assert!(work_estimate(&request(body)) > MAX_COLOR_WORK);
        // The line type counts the capsule box per segment.
        let line = on_canvas(
            64,
            64,
            json!([{"color": "#000000", "type": "line", "x": 0, "y": 0,
                    "size": 8, "points": [[0, 0], [32, 0]]}]),
        );
        // (32 + 8) x (0 + 8) x 3 channels = 960.
        assert_eq!(work_estimate(&request(line)), 960);
        // The saturating sum never wraps.
        let wild: Vec<serde_json::Value> = (0..20)
            .map(|_| {
                json!({"color": "#000000", "type": "line", "x": 0, "y": 0,
                       "size": 8192, "blur": 31,
                       "points": [[-2000000000, -2000000000],
                                  [2000000000, 2000000000]]})
            })
            .collect();
        let body = on_canvas(8192, 8192, json!(wild));
        assert!(work_estimate(&request(body)) > MAX_COLOR_WORK);
    }

    // ── the source law ──

    #[test]
    fn the_source_format_law_accepts_png_and_webp_and_names_the_rest() {
        let png_head = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR".to_vec();
        assert_eq!(check_source_format(&png_head).expect("png"), "png");
        let mut webp = b"RIFF".to_vec();
        webp.extend_from_slice(&0u32.to_le_bytes());
        webp.extend_from_slice(b"WEBPVP8 ");
        assert_eq!(check_source_format(&webp).expect("webp"), "webp");
        for (head, word) in [
            (vec![0xff, 0xd8, 0xff, 0xe0], "jpeg"),
            (b"GIF89a".to_vec(), "gif"),
            (b"BM6\x00\x00\x00".to_vec(), "bmp"),
            (vec![b'I', b'I', 0x2a, 0x00], "tiff"),
        ] {
            let problem = check_source_format(&head).unwrap_err();
            assert!(problem.contains(word), "{word}: {problem}");
            assert!(problem.contains("png|webp"), "names the set: {problem}");
        }
        let problem = check_source_format(b"not an image").unwrap_err();
        assert!(problem.contains("not a PNG or a WebP"));
    }

    /// Encodes a PNG of `channels`-wide RGB8 pixels through the same pinned
    /// crate the door uses, so the fixture is a real file.
    fn png_fixture(width: u32, height: u32, pixels: &[u8]) -> Vec<u8> {
        let mut bytes = Vec::new();
        let mut encoder = Encoder::new(&mut bytes, width, height);
        encoder.set_color(ColorType::Rgb);
        encoder.set_depth(BitDepth::Eight);
        encoder
            .write_header()
            .and_then(|mut writer| writer.write_image_data(pixels))
            .expect("the fixture encodes");
        bytes
    }

    #[test]
    fn the_decoder_folds_every_png_colour_type_to_rgb_and_drops_alpha() {
        // RGB in, RGB out, byte-exact.
        let pixels = vec![10u8, 20, 30, 200, 100, 50];
        let decoded = decode_source(&png_fixture(2, 1, &pixels)).expect("decodes");
        assert_eq!((decoded.width, decoded.height), (2, 1));
        assert_eq!(decoded.pixels, pixels);
        // Grayscale replicates to three channels.
        let mut bytes = Vec::new();
        let mut encoder = Encoder::new(&mut bytes, 2, 1);
        encoder.set_color(ColorType::Grayscale);
        encoder.set_depth(BitDepth::Eight);
        encoder
            .write_header()
            .and_then(|mut writer| writer.write_image_data(&[70u8, 80]))
            .expect("gray encodes");
        let decoded = decode_source(&bytes).expect("grayscale decodes");
        assert_eq!(decoded.pixels, vec![70, 70, 70, 80, 80, 80]);
        // RGBA in, RGB out: the alpha is DROPPED (the output is RGB by contract).
        let mut bytes = Vec::new();
        let mut encoder = Encoder::new(&mut bytes, 1, 1);
        encoder.set_color(ColorType::Rgba);
        encoder.set_depth(BitDepth::Eight);
        encoder
            .write_header()
            .and_then(|mut writer| writer.write_image_data(&[1, 2, 3, 200]))
            .expect("rgba encodes");
        let decoded = decode_source(&bytes).expect("rgba decodes");
        assert_eq!(decoded.pixels, vec![1, 2, 3]);
        // 16-bit strips to the high byte (normalize_to_color8).
        let mut bytes = Vec::new();
        let mut encoder = Encoder::new(&mut bytes, 1, 1);
        encoder.set_color(ColorType::Rgb);
        encoder.set_depth(BitDepth::Sixteen);
        encoder
            .write_header()
            .and_then(|mut writer| writer.write_image_data(&[0xff, 0x00, 0x80, 0x00, 0x00, 0x00]))
            .expect("16-bit encodes");
        let decoded = decode_source(&bytes).expect("16-bit decodes");
        assert_eq!(decoded.pixels, vec![255, 128, 0]);
    }

    // ── the rasterizer: the clip law, the geometry, the blend, determinism ──

    /// A solid source: every pixel `colour`.
    #[test]
    fn the_erase_op_restores_the_source_inside_its_shape() {
        // A red source; paint a blue disc, then erase a smaller disc over its
        // centre: the erased part returns to the source red, the blue ring stays.
        let decoded = source(64, 64, Rgb(255, 0, 0));
        let body = json!({"source": "x", "colors": [
            {"color": "#0000ff", "type": "round", "x": 32, "y": 32, "size": 40},
            {"color": "#000000", "type": "round", "x": 32, "y": 32, "size": 16, "erase": true}
        ]});
        let (_, _, pixels) = decode(&rasterize(&decoded, &request(body)).expect("legal"));
        assert_eq!(
            at(&pixels, 32, 32),
            [255, 0, 0],
            "the erase restored the source red"
        );
        assert_eq!(
            at(&pixels, 32, 48),
            [0, 0, 255],
            "the untouched blue ring stays blue"
        );
    }

    fn source(width: usize, height: usize, colour: Rgb) -> SourceImage {
        let mut pixels = Vec::with_capacity(width * height * 3);
        for _ in 0..width * height {
            pixels.extend_from_slice(&[colour.0, colour.1, colour.2]);
        }
        SourceImage {
            width,
            height,
            pixels,
        }
    }
    fn raster(body: serde_json::Value) -> Vec<u8> {
        let decoded = source(64, 64, Rgb(0, 0, 0));
        rasterize(&decoded, &request(body)).expect("the rasterizer accepts the legal spec")
    }

    fn decode(bytes: &[u8]) -> (usize, usize, Vec<u8>) {
        let mut reader = png::Decoder::new(bytes)
            .read_info()
            .expect("the PNG parses");
        let mut buffer = vec![0u8; reader.output_buffer_size()];
        reader.next_frame(&mut buffer).expect("the frame decodes");
        (
            reader.info().width as usize,
            reader.info().height as usize,
            buffer,
        )
    }

    /// The pixel at (x, y) of a 64-wide raster.
    fn at(pixels: &[u8], x: usize, y: usize) -> [u8; 3] {
        [
            pixels[(y * 64 + x) * 3],
            pixels[(y * 64 + x) * 3 + 1],
            pixels[(y * 64 + x) * 3 + 2],
        ]
    }

    #[test]
    fn every_shape_clips_its_own_field_and_nothing_lands_outside() {
        // THE measured law (§7/§8.1): a shape paints its colour and NOT ONE
        // PIXEL outside itself. The rectangular fill under an elliptical mask
        // leaked 5.80; the clipped version leaked 0.31.
        let body = on_canvas(
            64,
            64,
            json!([{"color": "#ff0000", "type": "round", "x": 32, "y": 32,
                    "size": 16}]),
        );
        let (_, _, pixels) = decode(&raster(body));
        assert_eq!(at(&pixels, 32, 32), [255, 0, 0], "the centre is painted");
        assert_eq!(at(&pixels, 40, 32), [255, 0, 0], "offset 8 is inside");
        assert_eq!(at(&pixels, 41, 32), [0, 0, 0], "offset 9 is OUTSIDE");
        // The corner of the bounding box is NOT painted (a box fill would be).
        assert_eq!(at(&pixels, 24, 24), [0, 0, 0]);
        // The size-16 disc covers exactly 197 lattice points — the same count
        // the sibling door's pin measures, so the two doors cannot drift.
        let red = pixels
            .chunks(3)
            .filter(|pixel| pixel[0] == 255 && pixel[1] == 0 && pixel[2] == 0)
            .count();
        assert_eq!(red, 197, "the disc's own pixel count");
        // The ellipse: major horizontal, minor vertical, clipped to itself.
        let body = on_canvas(
            64,
            64,
            json!([{"color": "#00ff00", "type": "ellipse", "x": 32, "y": 32,
                    "width": 24, "height": 8}]),
        );
        let (_, _, pixels) = decode(&raster(body));
        assert_eq!(
            at(&pixels, 44, 32),
            [0, 255, 0],
            "the major axis reaches 12"
        );
        assert_eq!(at(&pixels, 45, 32), [0, 0, 0], "13 is outside");
        assert_eq!(at(&pixels, 32, 36), [0, 255, 0], "the minor axis reaches 4");
        assert_eq!(at(&pixels, 32, 37), [0, 0, 0], "5 is outside");
        assert_eq!(
            at(&pixels, 24, 24),
            [0, 0, 0],
            "the box corner is NOT painted"
        );
        // The rect: the top-left corner law, extent width x height.
        let body = on_canvas(
            64,
            64,
            json!([{"color": "#0000ff", "type": "rect", "x": 8, "y": 8,
                    "width": 16, "height": 4}]),
        );
        let (_, _, pixels) = decode(&raster(body));
        assert_eq!(at(&pixels, 8, 8), [0, 0, 255], "the anchor IS the corner");
        assert_eq!(at(&pixels, 23, 11), [0, 0, 255], "the far corner is inside");
        assert_eq!(at(&pixels, 24, 8), [0, 0, 0], "one past the width is out");
        assert_eq!(at(&pixels, 8, 12), [0, 0, 0], "one past the height is out");
        // An op entirely outside the canvas paints NOTHING (legal, no-op).
        let body = on_canvas(
            64,
            64,
            json!([{"color": "#ff0000", "type": "round", "x": 5000, "y": 5000,
                    "size": 64}]),
        );
        let (_, _, pixels) = decode(&raster(body));
        assert!(
            pixels.chunks(3).all(|pixel| pixel == [0, 0, 0]),
            "an all-outside op is legal and paints nothing"
        );
    }

    #[test]
    fn the_glow_falls_off_radially_and_the_shade_ramps_between_its_ends() {
        // The glow: opaque at the centre, fading to nothing at the radius.
        let body = on_canvas(
            64,
            64,
            json!([{"color": "#ffffff", "type": "glow", "x": 32, "y": 32,
                    "size": 16}]),
        );
        let (_, _, pixels) = decode(&raster(body));
        assert_eq!(at(&pixels, 32, 32), [255, 255, 255], "the centre is full");
        let mid = at(&pixels, 36, 32);
        assert!(mid[0] > 0 && mid[0] < 255, "the middle fades: {mid:?}");
        assert_eq!(at(&pixels, 41, 32), [0, 0, 0], "past the radius: nothing");
        // The falloff is monotonic outward along the axis.
        let mut previous = 255;
        for offset in 0..=8 {
            let value = at(&pixels, 32 + offset, 32)[0] as i64;
            assert!(
                value <= previous,
                "offset {offset}: {value} must not exceed {previous}"
            );
            previous = value;
        }
        // The shade: the two ends land at the box's opposite corners. The ramp
        // parameter is the CLAMPED PROJECTION onto the anchor -> opposite-corner
        // vector, and a pixel is sampled at its CENTRE, so the last pixel of a
        // 64-px box sits at t = 63*64*2/(64^2+64^2) * 256 = 252 and the channel
        // lands at (255*252 + 128) >> 8 = 251 — the extreme colour belongs to
        // the box's EDGE, one sample past its last pixel.
        let body = on_canvas(
            64,
            64,
            json!([{"color": "#000000-#ffffff", "type": "shade", "x": 0, "y": 0,
                    "width": 64, "height": 64}]),
        );
        let (_, _, pixels) = decode(&raster(body));
        assert_eq!(at(&pixels, 0, 0), [0, 0, 0], "the anchor end");
        assert_eq!(at(&pixels, 63, 63), [251, 251, 251], "the far end");
        // A wide flat box ramps almost horizontally (the projection law):
        // (32,0) is t = 32*64/(64^2+1) * 256 = 127 -> (255*127+128)>>8 = 127,
        // and (63,0) is t = 251 -> 250.
        let body = on_canvas(
            64,
            64,
            json!([{"color": "#000000-#ffffff", "type": "shade", "x": 0, "y": 0,
                    "width": 64, "height": 1}]),
        );
        let (_, _, pixels) = decode(&raster(body));
        assert_eq!(at(&pixels, 0, 0), [0, 0, 0]);
        assert_eq!(at(&pixels, 32, 0), [127, 127, 127], "the midpoint");
        assert_eq!(at(&pixels, 63, 0), [250, 250, 250], "the far end");
        let mut previous = 0;
        for x in 0..64 {
            let value = at(&pixels, x, 0)[0] as i64;
            assert!(value >= previous, "x={x}: the ramp never runs backwards");
            previous = value;
        }
        // The shade clips to its own box.
        let body = on_canvas(
            64,
            64,
            json!([{"color": "#000000-#ffffff", "type": "shade", "x": 0, "y": 0,
                    "width": 32, "height": 32}]),
        );
        let (_, _, pixels) = decode(&raster(body));
        assert_eq!(at(&pixels, 40, 0), [0, 0, 0], "outside the box: untouched");
    }

    #[test]
    fn the_line_capsule_follows_its_polyline_with_round_caps() {
        let body = on_canvas(
            64,
            64,
            json!([{"color": "#ff0000", "type": "line", "x": 0, "y": 0,
                    "size": 8, "points": [[8, 32], [56, 32]]}]),
        );
        let (_, _, pixels) = decode(&raster(body));
        assert_eq!(at(&pixels, 32, 32), [255, 0, 0], "the segment's body");
        assert_eq!(at(&pixels, 32, 36), [255, 0, 0], "4 below is inside");
        assert_eq!(at(&pixels, 32, 37), [0, 0, 0], "5 below is outside");
        assert_eq!(
            at(&pixels, 4, 32),
            [255, 0, 0],
            "the round cap reaches 4 past"
        );
        assert_eq!(at(&pixels, 3, 32), [0, 0, 0], "5 past is outside");
        // A single point is a disc (the zero-length segment).
        let body = on_canvas(
            64,
            64,
            json!([{"color": "#ff0000", "type": "line", "x": 0, "y": 0,
                    "size": 8, "points": [[32, 32]]}]),
        );
        let (_, _, pixels) = decode(&raster(body));
        assert_eq!(at(&pixels, 36, 32), [255, 0, 0]);
        assert_eq!(at(&pixels, 37, 32), [0, 0, 0]);
        // Consecutive duplicate points collapse: [A, A, B] == [A, B] byte for byte.
        let plain = on_canvas(
            64,
            64,
            json!([{"color": "#ff0000", "type": "line", "x": 0, "y": 0,
                    "size": 8, "points": [[8, 32], [56, 32]]}]),
        );
        let mut repeated = plain.clone();
        repeated["colors"][0]["points"] = json!([[8, 32], [8, 32], [56, 32]]);
        assert_eq!(raster(plain), raster(repeated), "duplicates collapse");
    }

    #[test]
    fn the_ops_apply_in_order_later_over_earlier() {
        // Three opaque thirds: the LAST one wins where they overlap.
        let body = on_canvas(
            64,
            64,
            json!([
                {"color": "#ff0000", "type": "rect", "x": 0, "y": 0,
                 "width": 32, "height": 32},
                {"color": "#00ff00", "type": "rect", "x": 16, "y": 16,
                 "width": 32, "height": 32},
                {"color": "#0000ff", "type": "rect", "x": 24, "y": 24,
                 "width": 8, "height": 8}
            ]),
        );
        let (_, _, pixels) = decode(&raster(body));
        assert_eq!(at(&pixels, 8, 8), [255, 0, 0], "only the first op");
        assert_eq!(
            at(&pixels, 20, 20),
            [0, 255, 0],
            "the second over the first"
        );
        assert_eq!(at(&pixels, 28, 28), [0, 0, 255], "the third over both");
        assert_eq!(at(&pixels, 56, 56), [0, 0, 0], "nothing painted there");
    }

    #[test]
    fn the_blend_is_fixed_point_zero_is_a_no_op_and_one_replaces() {
        // opacity 0 paints nothing, byte for byte.
        let body = on_canvas(
            64,
            64,
            json!([{"color": "#ff0000", "type": "rect", "x": 0, "y": 0,
                    "width": 64, "height": 64, "opacity": 0.0}]),
        );
        let decoded = source(64, 64, Rgb(10, 20, 30));
        let (_, _, pixels) = decode(&rasterize(&decoded, &request(body)).expect("legal"));
        assert!(
            pixels.chunks(3).all(|pixel| pixel == [10, 20, 30]),
            "opacity 0 is a no-op"
        );
        // opacity 1 replaces exactly.
        let body = on_canvas(
            64,
            64,
            json!([{"color": "#ff0000", "type": "rect", "x": 0, "y": 0,
                    "width": 64, "height": 64, "opacity": 1.0}]),
        );
        let (_, _, pixels) = decode(&raster(body));
        assert!(pixels.chunks(3).all(|pixel| pixel == [255, 0, 0]));
        // opacity 0.5 halves the distance to the target, in integers.
        let body = on_canvas(
            64,
            64,
            json!([{"color": "#ff0000", "type": "rect", "x": 0, "y": 0,
                    "width": 64, "height": 64, "opacity": 0.5}]),
        );
        let decoded = source(64, 64, Rgb(0, 0, 0));
        let (_, _, pixels) = decode(&rasterize(&decoded, &request(body)).expect("legal"));
        assert_eq!(at(&pixels, 0, 0), [128, 0, 0], "half of 255 rounds to 128");
        // The midpoint of a non-trivial pair: base 100 -> target 0 at 0.5.
        let body = on_canvas(
            64,
            64,
            json!([{"color": "#000000", "type": "rect", "x": 0, "y": 0,
                    "width": 64, "height": 64, "opacity": 0.5}]),
        );
        let decoded = source(64, 64, Rgb(100, 100, 100));
        let (_, _, pixels) = decode(&rasterize(&decoded, &request(body)).expect("legal"));
        assert_eq!(at(&pixels, 0, 0), [50, 50, 50]);
    }

    #[test]
    fn the_blur_feathers_one_ops_coverage_and_leaves_the_rest_crisp() {
        // A blurred disc: the interior stays opaque, the edge ramps, and the
        // pixels FAR outside stay untouched (the feather is local).
        let body = on_canvas(
            64,
            64,
            json!([{"color": "#ffffff", "type": "round", "x": 32, "y": 32,
                    "size": 16, "blur": 4}]),
        );
        let (_, _, pixels) = decode(&raster(body));
        assert_eq!(at(&pixels, 32, 32), [255, 255, 255], "the interior is full");
        let edge = at(&pixels, 42, 32);
        assert!(edge[0] > 0 && edge[0] < 255, "the edge ramps: {edge:?}");
        assert_eq!(at(&pixels, 8, 8), [0, 0, 0], "the far field is untouched");
        // blur 0 and absent blur are both crisp and byte-identical.
        let crisp = on_canvas(
            64,
            64,
            json!([{"color": "#ffffff", "type": "round", "x": 32, "y": 32,
                    "size": 16}]),
        );
        let mut zeroed = crisp.clone();
        zeroed["colors"][0]["blur"] = json!(0);
        assert_eq!(raster(crisp), raster(zeroed), "blur 0 = absent = crisp");
        // The blur does not leak past the window: an op at the canvas edge
        // feathers INTO the canvas and stops at its border.
        let body = on_canvas(
            64,
            64,
            json!([{"color": "#ffffff", "type": "rect", "x": 0, "y": 0,
                    "width": 8, "height": 64, "blur": 8}]),
        );
        let (_, _, pixels) = decode(&raster(body));
        assert!(
            at(&pixels, 0, 32)[0] > 0,
            "the feather survives at the edge"
        );
        assert_eq!(at(&pixels, 40, 32), [0, 0, 0], "and stops well inside");
    }

    #[test]
    fn the_encode_is_rgb_8_bit_and_the_geometry_wall_holds() {
        let body = on_canvas(
            64,
            64,
            json!([{"color": "#ff0000", "type": "round", "x": 32, "y": 32,
                    "size": 16}]),
        );
        let bytes = raster(body);
        let reader = png::Decoder::new(bytes.as_slice())
            .read_info()
            .expect("parses");
        assert_eq!(reader.info().color_type, ColorType::Rgb);
        assert_eq!(reader.info().bit_depth, BitDepth::Eight);
        assert_eq!((reader.info().width, reader.info().height), (64, 64));
        // The geometry wall against the truth: a lying canvas refuses.
        let decoded = source(32, 32, Rgb(0, 0, 0));
        let lying = on_canvas(
            64,
            64,
            json!([{"color": "#ff0000", "x": 4, "y": 4, "size": 8}]),
        );
        let problem = rasterize(&decoded, &request(lying)).unwrap_err();
        assert!(problem.contains("geometry wall"), "{problem}");
        // And an absent width/height takes the source's own size.
        let bare = json!({"source": "deas-inputs/base.png",
                          "colors": [{"color": "#ff0000", "x": 4, "y": 4, "size": 8}]});
        let (_, _, pixels) = decode(&rasterize(&decoded, &request(bare)).expect("legal"));
        assert_eq!(pixels.len(), 32 * 32 * 3);
    }

    #[test]
    fn the_raster_is_deterministic_across_independent_runs() {
        // The golden-byte law: a multi-op, blurred, ramped spec rasterizes to
        // the SAME bytes every time — the fixed-point integer path carries no
        // float nondeterminism.
        let body = on_canvas(
            64,
            64,
            json!([
                {"color": "#c85a2a", "type": "ellipse", "x": 20, "y": 20,
                 "width": 24, "height": 16, "opacity": 0.85, "blur": 5},
                {"color": "#2a5ac8-#c8e0ff", "type": "shade", "x": 32, "y": 8,
                 "width": 24, "height": 48, "opacity": 0.6},
                {"color": "#ffffff", "type": "glow", "x": 48, "y": 48,
                 "size": 20, "blur": 3},
                {"color": "#10ff80", "type": "line", "x": 0, "y": 0, "size": 6,
                 "points": [[4, 60], [30, 44], [60, 58]]}
            ]),
        );
        let decoded = source(64, 64, Rgb(37, 41, 53));
        let first = rasterize(&decoded, &request(body.clone())).expect("legal");
        let second = rasterize(&decoded, &request(body)).expect("legal");
        assert_eq!(first, second, "golden bytes: same spec -> same bytes");
        // And the sha256 of the bytes is the placement (the content-address
        // law the door rides — mirrored here so the pin is self-contained).
        use sha2::{Digest, Sha256};
        let sha = format!("{:x}", Sha256::digest(&first));
        assert_eq!(sha.len(), 64);
    }

    #[test]
    fn the_blur_weights_sum_to_exactly_65536_for_every_radius() {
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
            weights[radius] = (i64::from(weights[radius]) + residual) as u16;
            assert_eq!(
                weights.iter().map(|weight| u32::from(*weight)).sum::<u32>(),
                65536,
                "radius {radius}"
            );
        }
    }

    #[test]
    fn the_hand_computed_feather_matches_the_fixed_point_kernel() {
        // ONE opaque pixel at (3,3) in a 8x8 window with blur 1 — the same
        // hand-computed case the sibling door pins. The 1D kernel is
        // [17963, 29610, 17963]/65536; the centre answers 52, the 4
        // neighbours 32, the 4 diagonals 19, everything else in reach 0.
        let body = on_canvas(
            64,
            64,
            json!([{"color": "#ffffff", "type": "rect", "x": 3, "y": 3,
                    "width": 1, "height": 1, "blur": 1}]),
        );
        let (_, _, pixels) = decode(&raster(body));
        assert_eq!(at(&pixels, 3, 3), [52, 52, 52], "the centre");
        assert_eq!(at(&pixels, 4, 3), [32, 32, 32], "the +x neighbour");
        assert_eq!(at(&pixels, 2, 3), [32, 32, 32], "the -x neighbour");
        assert_eq!(at(&pixels, 3, 4), [32, 32, 32], "the +y neighbour");
        assert_eq!(at(&pixels, 4, 4), [19, 19, 19], "the diagonal");
        assert_eq!(at(&pixels, 5, 3), [0, 0, 0], "beyond the kernel");
        assert_eq!(at(&pixels, 0, 0), [0, 0, 0], "the far field");
    }

    // ── leg B defect 1: the CLIP law ──

    #[test]
    fn the_clip_vocabulary_is_two_words_and_resolves_per_type() {
        // The closed vocabulary, surfaced verbatim in the refusal hint.
        let words: Vec<&str> = PaintClip::VOCABULARY.split('|').collect();
        assert_eq!(words, vec!["rect", "ellipse"]);
        assert_eq!(PaintClip::Rect.word(), "rect");
        assert_eq!(PaintClip::Ellipse.word(), "ellipse");
        // An unknown word refuses BY NAME at the parse wall.
        let mut body = minimal();
        body["colors"][0]["shape"] = json!("circle");
        let problem = serde_json::from_value::<ColorPaintRequest>(body)
            .unwrap_err()
            .to_string();
        assert!(problem.contains("circle"), "names the word: {problem}");
        // Both legal words parse under both box types and under the inert ones.
        for word in ["rect", "ellipse"] {
            for kind in ["rect", "shade", "round", "ellipse", "glow"] {
                let mut body = minimal();
                body["colors"][0]["type"] = json!(kind);
                body["colors"][0]["shape"] = json!(word);
                if kind == "shade" {
                    body["colors"][0]["color"] = json!("#000000-#ffffff");
                }
                assert!(validate(&request(body)).is_ok(), "{kind} + {word} is legal");
            }
        }
        // THE ONE REFUSAL: a `line` has no extent box to clip, so the clip key
        // refuses there BY NAME and carries the law (and both vocabularies).
        let body = on_canvas(
            64,
            64,
            json!([{"color": "#ff0000", "type": "line", "x": 0, "y": 0,
                    "size": 8, "shape": "ellipse", "points": [[8, 8], [40, 40]]}]),
        );
        let problem = validate(&request(body)).unwrap_err();
        assert!(
            problem.contains("rect|ellipse"),
            "names the clip set: {problem}"
        );
        assert!(
            problem.contains("round|rect|ellipse|line|glow|shade"),
            "names the type set: {problem}"
        );
        assert!(
            problem.contains("no op paints one pixel outside"),
            "states the law: {problem}"
        );
        // The per-type DEFAULT (the additive law: a spec predating the key keeps
        // its bytes because the default IS today's clip).
        let resolved = |value: serde_json::Value| -> ColorOp {
            serde_json::from_value::<ColorOp>(value).expect("parses")
        };
        let cases = [
            (
                json!({"color": "#000000", "x": 0, "y": 0}),
                PaintClip::Ellipse,
                "round",
            ),
            (
                json!({"color": "#000000", "type": "rect", "x": 0, "y": 0}),
                PaintClip::Rect,
                "rect",
            ),
            (
                json!({"color": "#000000", "type": "ellipse", "x": 0, "y": 0}),
                PaintClip::Ellipse,
                "ellipse",
            ),
            (
                json!({"color": "#000000", "type": "glow", "x": 0, "y": 0}),
                PaintClip::Ellipse,
                "glow",
            ),
            (
                json!({"color": "#000000-#ffffff", "type": "shade", "x": 0, "y": 0}),
                PaintClip::Rect,
                "shade",
            ),
        ];
        for (op, expected, word) in cases {
            assert_eq!(
                resolved(op.clone()).resolved_clip(),
                expected,
                "{word} absent"
            );
            let other = if expected == PaintClip::Rect {
                PaintClip::Ellipse
            } else {
                PaintClip::Rect
            };
            let mut given = op;
            given["shape"] = json!(other.word());
            assert_eq!(
                resolved(given).resolved_clip(),
                other,
                "{word}: a given word wins over the default"
            );
        }
    }

    /// The clip law's own pin (leg B, defect 1): a `shade` under `shape:
    /// "ellipse"` ramps INSIDE its ellipse and leaves EVERY pixel outside it
    /// byte-identical to the source — the box corners included, which is exactly
    /// what the live drive measured (24-109 of change onto the background).
    /// The expected mask is recomputed here from the GEOMETRIC definition in f64
    /// (a pixel's centre against the ellipse's real centre and semi-axes), so
    /// the pin is independent of the integer predicate it checks.
    #[test]
    fn the_ellipse_clip_paints_nothing_outside_the_ellipse() {
        let (x, y, width, height) = (8i64, 8i64, 32i64, 16i64);
        let body = on_canvas(
            64,
            64,
            json!([{"color": "#000000-#ffffff", "type": "shade",
                    "shape": "ellipse", "x": x, "y": y,
                    "width": width, "height": height}]),
        );
        let decoded = source(64, 64, Rgb(10, 20, 30));
        let (_, _, pixels) =
            decode(&rasterize(&decoded, &request(body)).expect("the legal spec rasters"));
        // The four box CORNERS are untouched — the measured worst variant.
        for (cx, cy) in [
            (x, y),
            (x + width - 1, y),
            (x, y + height - 1),
            (x + width - 1, y + height - 1),
        ] {
            assert_eq!(
                at(&pixels, cx as usize, cy as usize),
                [10, 20, 30],
                "the box corner ({cx},{cy}) is NOT painted"
            );
        }
        // The centre IS painted (the clip removes, it never empties).
        assert_ne!(
            at(&pixels, 24, 16),
            [10, 20, 30],
            "the ellipse's own centre is painted"
        );
        // THE WHOLE MASK: inside the geometric ellipse == painted, outside ==
        // untouched, over the box AND over everything around it.
        let centre_x = x as f64 + width as f64 / 2.0;
        let centre_y = y as f64 + height as f64 / 2.0;
        let semi_x = width as f64 / 2.0;
        let semi_y = height as f64 / 2.0;
        let mut painted = 0usize;
        for py in 0..64i64 {
            for px in 0..64i64 {
                let inside_box = px >= x && px < x + width && py >= y && py < y + height;
                let inside_ellipse = if inside_box {
                    let dx = (px as f64 + 0.5 - centre_x) / semi_x;
                    let dy = (py as f64 + 0.5 - centre_y) / semi_y;
                    dx * dx + dy * dy <= 1.0 + 1e-9
                } else {
                    false
                };
                let actual = at(&pixels, px as usize, py as usize);
                let changed = actual != [10, 20, 30];
                assert_eq!(
                    changed, inside_ellipse,
                    "pixel ({px},{py}) is {actual:?}: the clip and the geometric ellipse disagree"
                );
                painted += usize::from(changed);
            }
        }
        // The ellipse's own pixel count, stated once so a drift in the predicate
        // cannot hide behind a mask that shrank to nothing.
        assert!(painted > 200, "the ellipse carries a real field: {painted}");
        let expected = ((width * height) as f64 * std::f64::consts::PI / 4.0).round() as usize;
        assert!(
            (painted as i64 - expected as i64).abs() <= 8,
            "the lattice count {painted} sits on the ellipse's own area {expected} (+/- a rim)"
        );
        // The integer boundary, stated by hand. The inscribed ellipse is TANGENT
        // to its box, so the box's own edge pixels on the centre row/col ARE
        // inside (a pixel's centre sits half a pixel off the tangent point):
        //   (8,16):  t = (0*32 + 8*16)*256 / (32^2+16^2) = 25   -> (255*25+128)>>8 = 25
        //   (39,16): t = (31*32 + 8*16)*256 / 1280   = 224  -> (255*224+128)>>8 = 223
        //   (24,8):  t = (16*32)*256 / 1280         = 102  -> 102
        //   (24,23): t = (16*32 + 15*16)*256 / 1280 = 150  -> 149
        assert_eq!(
            at(&pixels, x as usize, 16),
            [25, 25, 25],
            "the left edge, centre row"
        );
        assert_eq!(
            at(&pixels, (x + width - 1) as usize, 16),
            [223, 223, 223],
            "the right edge, centre row"
        );
        assert_eq!(
            at(&pixels, 24, y as usize),
            [102, 102, 102],
            "the centre column, top row"
        );
        assert_eq!(
            at(&pixels, 24, (y + height - 1) as usize),
            [149, 149, 149],
            "the centre column, last row"
        );
        // And the corners of the SAME box are the background: the clip removes
        // exactly what the ellipse does not cover.
        assert_eq!(
            at(&pixels, x as usize, (y + 1) as usize),
            [10, 20, 30],
            "one in from the left edge, one down"
        );
        // The clip never pushes past the extent box.
        assert_eq!(
            at(&pixels, (x + width) as usize, 16),
            [10, 20, 30],
            "one past the box"
        );
        assert_eq!(
            at(&pixels, 24, (y + height) as usize),
            [10, 20, 30],
            "one past the box below"
        );
    }

    #[test]
    fn the_ellipse_clip_is_the_same_law_under_rect_and_under_shade() {
        // The same box, the same ellipse, two types: the CLIPPED RECT of one op
        // is the full-colour twin of the clipped SHADE of the other, so the
        // law is a property of the clip and not of the ramp.
        let flat = on_canvas(
            64,
            64,
            json!([{"color": "#00ff00", "type": "rect", "shape": "ellipse",
                    "x": 8, "y": 8, "width": 32, "height": 16}]),
        );
        let (_, _, clipped) = decode(&raster(flat));
        let mut painted = 0usize;
        let mut outside = 0usize;
        for py in 0..64usize {
            for px in 0..64usize {
                let pixel = at(&clipped, px, py);
                if pixel == [0, 255, 0] {
                    painted += 1;
                } else {
                    assert_eq!(
                        pixel,
                        [0, 0, 0],
                        "({px},{py}): only the clip's own field is green"
                    );
                }
                let inside_box = (8..40).contains(&px) && (8..24).contains(&py);
                if !inside_box {
                    outside += 1;
                }
            }
        }
        assert!(
            painted > 200 && painted < 64 * 64,
            "a real clipped field: {painted}"
        );
        // The inscribed ellipse of a 32x16 box covers pi/4 of it, not all of it:
        // a box fill would answer 512.
        assert!(painted < 512, "the clip is not a box: {painted}");
        assert_eq!(
            outside,
            64 * 64 - 512,
            "everything off the box is untouched"
        );
        // And an explicit `shape: "rect"` is byte-identical to an absent one —
        // the additive law, pinned on the type that changed.
        let rect = on_canvas(
            64,
            64,
            json!([{"color": "#00ff00", "type": "rect", "x": 8, "y": 8,
                    "width": 32, "height": 16}]),
        );
        let mut spelled = rect.clone();
        spelled["colors"][0]["shape"] = json!("rect");
        assert_eq!(
            raster(rect),
            raster(spelled.clone()),
            "absent shape == shape rect"
        );
        // The box fill still fills its corners (today's behaviour, unchanged).
        let (_, _, boxy) = decode(&raster(spelled));
        assert_eq!(
            at(&boxy, 8, 8),
            [0, 255, 0],
            "the corner IS painted under rect"
        );
        assert_eq!(at(&boxy, 39, 23), [0, 255, 0]);
    }

    #[test]
    fn the_pre_shape_specs_keep_their_bytes_and_the_other_types_ignore_the_clip() {
        // The additive law on the two types whose geometry is already a clip:
        // `glow` keeps its radial falloff and `round` keeps its disc whether the
        // key is absent, `rect` or `ellipse` — the clip cannot reach a field
        // that is already zero outside its own shape.
        let glow = on_canvas(
            64,
            64,
            json!([{"color": "#ffffff", "type": "glow", "x": 32, "y": 32,
                    "width": 20, "height": 20}]),
        );
        let bare = raster(glow.clone());
        let mut spelled = glow.clone();
        spelled["colors"][0]["shape"] = json!("ellipse");
        assert_eq!(
            bare,
            raster(spelled),
            "glow ignores the clip (its falloff is the clip)"
        );
        let mut boxed = glow;
        boxed["colors"][0]["shape"] = json!("rect");
        assert_eq!(bare, raster(boxed), "glow ignores the clip either way");
        let disc = on_canvas(
            64,
            64,
            json!([{"color": "#ff0000", "type": "round", "x": 32, "y": 32,
                    "size": 16}]),
        );
        let bare = raster(disc.clone());
        let mut spelled = disc;
        spelled["colors"][0]["shape"] = json!("ellipse");
        assert_eq!(
            bare,
            raster(spelled),
            "round's own disc IS the inscribed ellipse"
        );
        // The golden determinism pin still holds with the clip key present.
        let decoded = source(64, 64, Rgb(37, 41, 53));
        let spec = on_canvas(
            64,
            64,
            json!([{"color": "#c85a2a-#2a5ac8", "type": "shade",
                    "shape": "ellipse", "x": 8, "y": 8, "width": 48, "height": 48,
                    "opacity": 0.6, "blur": 5}]),
        );
        let first = rasterize(&decoded, &request(spec.clone())).expect("legal");
        assert_eq!(
            first,
            rasterize(&decoded, &request(spec)).expect("legal"),
            "golden bytes"
        );
    }

    // ── leg B defect 3: the WebP source law ──

    /// A REAL still lossy WebP — a `RIFF/WEBP` + `VP8 ` container the crate's own
    /// decoder reports as NOT animated, which is the shape the plane's output
    /// carries and the shape leg A refused with "carries no frames".
    const STILL_WEBP: &[u8] = include_bytes!("../../test-data/paint/still-lossy-vp8.webp");
    /// A REAL animated WebP (`VP8X` + `ANIM` + three `ANMF` frames), the other
    /// side of the same law.
    const ANIMATED_WEBP: &[u8] = include_bytes!("../../test-data/preview/h3.webp");

    /// The decoder's own view of a WebP: (width, height, frames, animated, alpha).
    fn webp_facts(bytes: &[u8]) -> (u32, u32, u32, bool, bool) {
        let decoder = image_webp::WebPDecoder::new(std::io::Cursor::new(bytes))
            .expect("the container parses");
        let (width, height) = decoder.dimensions();
        (
            width,
            height,
            decoder.num_frames(),
            decoder.is_animated(),
            decoder.has_alpha(),
        )
    }

    #[test]
    fn the_still_webp_decodes_and_the_frame_count_is_not_a_liveness_test() {
        // THE DEFECT, stated as a fact about the file: a still WebP reports ZERO
        // frames, because `num_frames()` counts ANMF chunks and a still has none.
        // Leg A gated on it and so refused every still WebP the crate can parse.
        let (width, height, frames, animated, alpha) = webp_facts(STILL_WEBP);
        assert_eq!((width, height), (1280, 720), "the real file's canvas");
        assert_eq!(frames, 0, "a still WebP reports ZERO frames");
        assert!(!animated, "and it is not animated");
        assert!(!alpha, "no alpha channel");
        // ... and it DECODES, which is the fix: `read_image`, not `read_frame`.
        let decoded = decode_source(STILL_WEBP).expect("the still WebP decodes");
        assert_eq!((decoded.width, decoded.height), (1280, 720));
        assert_eq!(decoded.pixels.len(), 1280 * 720 * 3, "RGB, alpha dropped");
        assert!(
            decoded.pixels.windows(3).any(|window| window != [0, 0, 0]),
            "the frame carries real pixels, not a blank canvas"
        );
        // The raster rides on top of it (the live drive's whole claim).
        let spec = on_canvas(
            1280,
            720,
            json!([{"color": "#ff0000", "type": "round", "shape": "ellipse",
                    "x": 640, "y": 360, "size": 64}]),
        );
        let painted = rasterize(&decoded, &request(spec)).expect("the legal spec rasters");
        assert!(painted.starts_with(b"\x89PNG\r\n\x1a\n"), "a real PNG out");
        // The animated twin answers its FIRST frame, and its frame count is the
        // only thing `num_frames()` was ever for.
        let (aw, ah, aframes, aanimated, _) = webp_facts(ANIMATED_WEBP);
        assert_eq!((aw, ah), (32, 32));
        assert_eq!(aframes, 3, "three ANMF frames");
        assert!(aanimated);
        let first = decode_source(ANIMATED_WEBP).expect("the animated WebP decodes");
        assert_eq!((first.width, first.height), (32, 32));
        assert_eq!(first.pixels.len(), 32 * 32 * 3);
    }

    #[test]
    fn the_webp_decoder_drops_alpha_and_refuses_a_broken_container_by_its_own_reason() {
        // A lossless (VP8L) still WebP with alpha rides the same law and the
        // alpha is DROPPED (the painted output is RGB 8-bit by contract) — the
        // encoder the crate pins writes VP8L, so the fixture is real.
        let mut lossless = Vec::new();
        let pixels: Vec<u8> = (0..64u32 * 64)
            .flat_map(|index| {
                let value = (index % 251) as u8;
                [value, value.wrapping_add(7), value.wrapping_add(129), 200]
            })
            .collect();
        image_webp::WebPEncoder::new(&mut lossless)
            .encode(&pixels, 64, 64, image_webp::ColorType::Rgba8)
            .expect("the lossless fixture encodes");
        assert!(
            lossless.starts_with(b"RIFF") && &lossless[8..12] == b"WEBP",
            "a real WebP container"
        );
        let (width, height, frames, _, alpha) = webp_facts(&lossless);
        assert_eq!((width, height), (64, 64));
        assert_eq!(frames, 0, "a VP8L still is still too");
        assert!(alpha, "the fixture carries alpha");
        let decoded = decode_source(&lossless).expect("the lossless WebP decodes");
        assert_eq!((decoded.width, decoded.height), (64, 64));
        assert_eq!(decoded.pixels.len(), 64 * 64 * 3, "alpha dropped");
        assert_eq!(
            &decoded.pixels[..3],
            &[pixels[0], pixels[1], pixels[2]],
            "the RGB triple survives byte-exact"
        );
        // THE HONEST REFUSAL: a container that does not decode names the
        // decoder's OWN reason and the accepted set. It must never say "no
        // frames" again — that word described the check, not the file.
        let truncated: Vec<u8> = STILL_WEBP[..20].to_vec();
        let problem = decode_source(&truncated).unwrap_err();
        assert!(
            !problem.contains("no frames"),
            "the old refusal word is gone: {problem}"
        );
        assert!(
            problem.contains("png|webp"),
            "names the accepted set: {problem}"
        );
        assert!(
            problem.contains("did not parse")
                || problem.contains("does not decode to a still frame"),
            "names the real stage: {problem}"
        );
        // The same law on the DECODE stage, on the animated twin cut short: it
        // parses (its chunk table is intact) and then fails to produce pixels.
        let short: Vec<u8> = ANIMATED_WEBP[..200].to_vec();
        let problem = decode_source(&short).unwrap_err();
        assert!(
            !problem.contains("no frames"),
            "still not the check's word: {problem}"
        );
        assert!(
            problem.contains("does not decode to a still frame") && problem.contains("png|webp"),
            "the decode refusal names the stage and the set: {problem}"
        );
        // A WebP whose magic is not WebP refuses at the format wall, by name.
        let mut not_webp = b"RIFF".to_vec();
        not_webp.extend_from_slice(&0u32.to_le_bytes());
        not_webp.extend_from_slice(b"WAVEfmt ");
        assert!(check_source_format(&not_webp).is_err());
    }
}
