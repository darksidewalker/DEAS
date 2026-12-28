# DEAS masks, inpainting and regional prompting — the feature guide

One feature set, three doors and two mode laws: the `inpaint` mode, the mask buffer and its
two painters, and `regions` (regional prompting). The universal row grammar, the mode table,
the refusal vocabulary and the drain law live in `docs/AGENT-API.md`; this guide carries
everything specific to masks, inpainting and regional prompting and points back there for
the rest. Scoping tags are AGENT-API's: **[IMG]** image rows · **[ALL]** every row.

Worked command pairs for every shape below live in `tools/deas_call.examples.md`
(§The mask buffer, §The colour painter, §img x inpaint, §img x regions).

## 1. The `inpaint` mode — repaint a masked region [IMG]

Names in the tested block below are REAL values from one tested install — the grammar is
universal, the names are not (AGENT-API §1 carries the law).

`inputImage` + `inputMask` + `denoise` travel together; the mask is a `kind=mask` upload
OR a BUFFER SLOT — the slot form `mask:inpaint/<1-10>` (§2 below: `POST /v1/masks`
places raw PNG bytes once, every row references the slot). Both land under `deas-masks/`,
a DIFFERENT shelf from `kind=image`'s `deas-inputs/` — same size as the input, white =
repaint.
`maskBlur` (top-level, int 0..31) softens the edge.
`inpaintCrop` (top-level) is a crop OBJECT
`{"x":…,"y":…,"width":…,"height":…,"targetWidth":…,"targetHeight":…}` — a boolean is
refused naming those six keys; the target is canvas-gated. A source off the model's grid (1920×1080
on a 16-grid) needs it: crop the whole picture with the next grid size as target
(`x:0, y:0, width:1920, height:1080, targetWidth:1920, targetHeight:1088`) and keep the source's own
size in `dials`. The result is saved at 1920×1080. Tested:

```json
POST /v1/queue
{ "model": "<handle from GET /v1/models>", "mode": "inpaint",
  "positivePrompt": "a red paper umbrella resting on the basin's edge",
  "outputPrefix": "docG1-11-inpaint",
  "inputImage": "deas-inputs/fa95111a-5838-4f3a-9cb3-3a128bbf269b.png",
  "inputMask": "deas-masks/5b1c19b9-aa5e-4722-ac1d-3fdfd657ec5f.png",
  "maskBlur": 6,
  "inpaintCrop": { "x": 0, "y": 0, "width": 512, "height": 512,
                   "targetWidth": 512, "targetHeight": 512 },
  "dials": { "width": 512, "height": 512, "denoise": 0.6 } }
```

TIP: content outside the mask comes back pixel-identical (modulo the encode dial's noise
on a lossy format). Pre-blurring the mask file itself works everywhere.
RULE: an H3 inpaint row still carries `h3Edit {shiftVideo, shiftAudio}` — the door does not
require it, but without it the row fails at submit and the poison guard aborts the drain.


## 2. The mask buffer — 10 slots per lane [ALL]

The no-file-per-job path for inpaint/regional masks: place bytes ONCE, reference them by
slot. Three closed doors:

- `POST /v1/masks?lane=inpaint|regional[&slot=1..=10]` — raw PNG bytes in the body (the
  uploads door's OWN chain reused: the caps block's `uploadSingleMiB` wall, PNG-only, the
  canvas law). The bytes land CONTENT-ADDRESSED at `deas-masks/<sha256>.png` and the slot
  ledger records them. No `slot`: the LOWEST FREE slot, else the OLDEST record's slot.
  `slot` occupied: a LIVE (queued/draining) row that still references the slot refuses
  409 `MASK_SLOT_BUSY` — check and write ride one gate, so wait for the row or pick
  another slot; a slot whose file a bench sweep MOVED refuses fail-closed, naming the
  placement and the `.bench` law (un-benching is an owner action — the door never re-mints
  at the old path). The answer: `{ok, lane, slot, placement, bytes, sha256}` — the door's
  own resolved values. The same bytes again are the same file: content addressing dedupes
  (ten jobs reusing three masks are three files).
- `GET /v1/masks[?lane=…]` — the full 20-slot table, FREE SLOTS INCLUDED (the cap IS the
  slot count — never truncated like the listings). Every row is `{lane, slot, state}` —
  `state` the closed pair `free|held`; a held row carries `placement`, `bytes`, `sha256`,
  `createdAt` and `lastUsedBy` (the row that last used the slot).
- `GET /v1/masks/{lane}/{slot}` — the slot's bytes (Range supported; a file over
  `caps.downloadSingleMiB` answers the 409 `CAP_EXCEEDED` restate). A free slot, or a
  record whose file a sweep moved, answers `ROUTE_NOT_FOUND` — the swept hint names the
  `.bench` law; the door never re-mints.

ROW ADDRESSING: `inputMask` keeps taking a placement, and the slot form
`mask:inpaint/<1-10>` / `mask:regional/<1-10>` resolves server-side at the queue door,
before the existence law — every wall downstream sees only the legal placement. A `regions[].mask` takes the SAME two forms in the SAME resolver (one home, one grammar);
the `regional` lane hosts those region masks. An
unknown lane word, an out-of-range slot or a malformed form refuse `BODY_INVALID`; a free
slot refuses `INPUT_MISSING` naming the write door. The receipt echoes the resolved
placement.

TIP: place a mask once with `POST /v1/masks`, then reference `mask:<lane>/<slot>` from
every inpaint row — the buffer is the bounded path (10 slots per lane).
RULE: the buffer has NO delete door — uploads accumulate (the bench sweeps are the only
reach, and they MOVE mask files too: a swept slot refuses fail-closed until the owner
un-benches). ⚠ HAZARD: `POST /v1/inputs/bench` sweeps `deas-masks/` like every other
file under the input root (AGENT-API §4, the bench hazard).


## 3. The brush mask painter — `POST /v1/masks/paint` [ALL]

The rasterizer door: the plane paints the mask FOR you. The body is the closed
JSON grammar `{lane, slot?, width, height, brush, rects?, strokes?, blur?, eraser?,
eraseRects?, eraseStrokes?, base?, opacity?}` — 13 keys; unknown keys
refuse BY NAME; the query string is ignored:

- `lane` (REQUIRED): `inpaint` | `regional` — the same closed pair as the byte door.
- `slot`: a JSON integer `1..=10` (absent = the ledger's auto law: lowest free, else the
  oldest record's slot — the same inherited law as `POST /v1/masks`).
- `width` + `height`: the paint canvas — the FULL canvas law on the requested dims
  (an integer `8..=8192` aligned to 8, product ≤ 16,777,216 — the stock canvas law, the
  same one the uploads door runs on masks).
- `brush` (REQUIRED): `{type?, size, width?, height?, ratio?}` — `size` an integer
  `8..=8192`; `type` the closed pair-plus `round` (default) | `rect` | `ellipse` | `line`;
  `width`/`height` shape the `rect` stamp (default `size` × `size`); `ratio` `0.05..=1.0`
  shapes the `ellipse` stamp (minor = `size` × ratio, default 0.5 — `1.0` is a circle).
  The type applies to STROKES only; the rects are ALWAYS solid hard-edged fills regardless
  of type (`line` with rects-only is legal and inert).
- `rects`: `0..=10` solid fills `{x, y, width, height}` — integer pixels, FULLY INSIDE
  the canvas (`0 <= x`, `x+width <= width`, same for y; edges ≥ 1). The stroke stamps are
  the clipping case (a brush at the edge legitimately paints a partial arc); the rects are
  not.
- `strokes`: `1..=10` polylines `{points: [[x, y], …]}` — `1..=1000` integer points per
  stroke, each coordinate in i32 range (floats refuse by shape). The brush rides each
  segment at spacing `max(1, minor/4)`; `line` is an exact per-segment capsule (round
  caps). A stroke whose stamps all fall outside the canvas is legal and paints nothing.
- `blur`: an integer `0..=31` AND smaller than the canvas's min edge — the `maskBlur` row
  law reused. The baked blur mirrors the row chain's `ImageBlur` convention exactly
  (separable Gaussian over a ±n window, effective pixel sigma = n, reflect padding,
  fixed-point integer — deterministic). `0` and absent are both crisp.
- `eraser`: a SECOND brush — the same laws as the add brush (`{type?, size, width?,
  height?, ratio?}`, size `8..=8192`) — whose stamps and rects SUBTRACT (set to
  preserve/black) instead of adding. Applied after the add stamps and BEFORE the blur, so
  an erased edge feathers with the added one. Absent = no erase.
- `eraseRects`: `0..=10` solid fills — the add rects' law, FULLY INSIDE (edges ≥ 1).
- `eraseStrokes`: `1..=10` polylines — the add strokes' point law. They RIDE the eraser
  brush's geometry: a body carrying `eraseStrokes` with NO `eraser` block refuses BY NAME
  (the strokes would be a silent no-op); `eraseRects` needs no eraser.
- `base`: an existing mask placement (`deas-masks/<sha256>.png`) the raster starts FROM
  instead of a black canvas — so an eraser can cut a previously-minted mask. It must pass
  the mask NAME law (traversal, absolute form and foreign names refuse by name — the
  containment walk), and its PNG must be **grayscale 8-bit** with dims EQUAL to the canvas
  (an RGB/RGBA/palette base or a 16-bit strip refuses BY NAME, never misreads). Absent = a
  fresh black canvas.
- `opacity`: a finite `0..=1`; it scales the final white toward gray so the inpaint
  applies a proportionally WEAKER edit (the mask chain's float blend honors a partial
  mask). Absent = 1.0 (full).
- At least one NON-EMPTY of `rects`/`strokes`/`eraseRects`/`eraseStrokes`, OR a `base`, is
  required (an empty `rects` array is legal only beside a non-empty `strokes`; a `base`-only
  call is legal — it re-mints the base under the erase/opacity laws).

THE LAW PACK (the same pack `deas_call.examples.md` carries):

- **Polarity: WHITE = EDIT, black = preserve, no invert.** The raster is encoded as an
  **opaque 8-bit grayscale PNG** (no alpha; the row chain reads it through
  `LoadImageMask` `channel=red` — the grayscale value IS the mask value).
- **Paint the canvas at the SOURCE's dimensions.** The plane NEVER compares a mask's pixel
  size with its input image's — the mask-vs-input geometry wall is CLIENT-SIDE only
  (`deas_call.py`); a raw-HTTP caller gets no geometry wall at all. A mismatched mask is
  discovered by the backend AFTER the queue drains and the cycle is paid for.
- **The baked blur and the row's `maskBlur` dial are the caller's choice** — callers
  typically use one or the other (double blur is allowed; it is their choice).
- **The door rides the CONTROL lane**: the raster runs off the lane thread, but the
  permit lives until the handler returns — two concurrent paints hold BOTH Control permits
  (cap 2) for up to ~3-4 s worst case. Plan around it, don't fight it.
- **All-white and all-black rasters are ACCEPTED** with no special law — ⚠ but an
  **all-black mask's row-time behavior is UNMEASURED** : the geometry
  wall / reader QC are the caller's guards.
- The bytes land CONTENT-ADDRESSED exactly like the byte door's (`deas-masks/<sha256>.png`;
  the same painted spec twice is the same file). The buffer laws all inherit: the live-row
  guard (409 `maskSlotBusy` — the guard fires BEFORE the dedup skip: re-posting identical
  bytes to a busy slot still 409s), the swept-slot rule, the slot law (`1..=10` per lane,
  no cross-slot eviction).
- **There is NO delete door** (the buffer's standing rule — uploads accumulate; the bench
  sweeps are the only reach and they are hazards).

The walls, in order: the shelf law (`maintenanceActive` — no approved environment, refuse
before spending CPU) → the FIXED `4 MiB` body cap (`413 capExceeded` — NOT
guard-configurable, and there is no batch split: one raster = one mask) → parse + ALL
grammar laws (`400 bodyInvalid`, each refusal names its law; unknown keys BY NAME) → the
work bound (`400 bodyInvalid` over `2^28` estimated stamp-pixels — the canvas law alone is
not a work bound: stamping work scales with polyline length × brush size; the fix is
fewer/shorter strokes or a smaller brush) → raster → the guarded write. The answer:
`{ok, lane, slot, placement, bytes, sha256, paint}` — the door's OWN resolved values plus
the RESOLVED spec (`paint`: width, height, brush with the type filled `round` when absent
and `width`/`height`/`ratio` present only when given, rects/strokes as given, blur filled
`0` when absent, AND the erase arms — `eraser` in the brush's resolved form, `eraseRects`/
`eraseStrokes` as given, plus `base` and `opacity` — echoed when the body carried them;
`lane`/`slot` live top-level, never duplicated inside `paint`).

```bash
curl -s -X POST http://127.0.0.1:8790/v1/masks/paint \
  -H "x-api-key: $KEY" -H "content-type: application/json" \
  -d '{"lane":"inpaint","width":1024,"height":1024,
       "brush":{"type":"round","size":64},
       "strokes":[{"points":[[200,400],[300,420],[420,380]]}],"blur":8}'
# -> {"ok":true,"lane":"inpaint","slot":1,"placement":"deas-masks/<sha256>.png",
#     "bytes":<n>,"sha256":"<64-hex>","paint":{…the resolved spec…}}
# then reference it from every inpaint row: "inputMask": "mask:inpaint/1"
```


## 4. The colour painter — `POST /v1/images/paint` [IMG]

The painter door: the plane paints the COLOUR for you — composite your
colour ops over an EXISTING input image and get a NEW image. No model, no card,
no cycle. The body is the closed JSON grammar `{source, width?, height?,
colors[1..=20]}` — unknown keys refuse BY NAME; the query string is ignored:

- `source` (REQUIRED): an existing placement under the input root
  (`deas-inputs/...`) — PNG or WebP (the two image decoders the crate pins).
  The canvas IS the source's own pixel size.
- `width` + `height`: the canvas the caller expects; each MUST EQUAL the source's
  own pixel size on that axis (the geometry wall — the plane's inpaint chain never
  checks mask vs image size, so this door does). Absent = the source's size.
- `colors`: `1..=20` ops, applied IN ORDER (later over earlier, source-over),
  each one shape that clips its OWN field:
  - `color` (REQUIRED): `#rrggbb` — or for `shade` two of them joined by `-`
    (`#rrggbb-#rrggbb`, a two-colour linear ramp); exactly two ONLY for `shade`.
  - `type`: `round` (default) | `rect` | `ellipse` | `line` | `glow` | `shade`.
  - `x`, `y` (REQUIRED integers, **every type `line` included**): THE ANCHOR — and it
    means a DIFFERENT thing by type: **TOP-LEFT** for `rect`/`shade` (the box's corner),
    **CENTRE** for `round`/`ellipse`/`glow`. Under `line` the two integers are still
    REQUIRED by the grammar but UNUSED — its geometry is the `points` polyline, so the
    anchor is inert THERE (a `line` op that omits x/y still refuses by name). An example
    copied without this law paints in the wrong place.
  - `size`: integer `1..=8192` — the fallback extent for every type (the disc /
    capsule diameter, the rect default edge, the ellipse's axes, the glow's
    falloff box, the shade's ramp box); absent resolves to 64.
  - `width`/`height`: the shaped axis extents (`rect`/`ellipse`/`glow`/`shade`
    only) — each OVERRIDES `size` on its axis (measured trap: `size:40` with
    `width/height:300x200` paints the 300x200 box and `size` is ignored); INERT
    under `round`/`line` (the door never reads them there).
  - `shape`: `rect` | `ellipse` — THE CLIP: the region the op's field is clipped
    to inside its own extent frame. READ ONLY by the box-anchored types (`rect`,
    `shade`); refused under `line`; inert under `round`/`ellipse`/`glow` (their
    own geometry already IS the clip). Absent resolves per type (`rect` for
    rect/shade, `ellipse` for the rest), so a spec predating the key keeps its
    bytes.
  - `points`: for `line` ONLY (REQUIRED there): `1..=1000` integer pairs
    `[x, y]`, each coordinate i32 (the capsule rides the polyline; floats refuse
    by shape; coordinates are clipped to the canvas).
  - `opacity`: `0..=1` (absent = 1.0; 0 paints nothing, 1 replaces). Alpha
    blending is FIXED-POINT integer (Q8), so the same spec is always the same
    bytes.
  - `blur`: integer `0..=31` (this op's own feather, applied to its COVERAGE
    only — the colour field stays per-pixel exact; absent = 0 crisp).
  - `erase`: boolean (absent = false) — when `true` the op RESTORES the source's own
    pixels inside its shape's coverage instead of painting `color` (the "second brush"
    that deletes a section of the paint). It rides the op's own `shape`/clip geometry,
    `opacity` and `blur` like any other op (so a partial or feathered erase works);
    `color` is still REQUIRED by the grammar but is IGNORED under erase.

THE MEASURED LAW: **a shape must never paint one pixel outside itself** — an unclipped
rectangular fill leaked 5.80 mean change onto the background where every clipped arm sat at
0.31-0.78, and an unclipped `shade` filled its whole box at 24-109 of change onto the
background at its own corners. The clip is the door's headline guarantee, not a nicety: `shape:ellipse` is how a box-anchored op obeys it, and
the silhouette (not the box) is what buys believability. Shading is not optional
either — a flat fill lands the colour but reads as an edit; order of value:
shape > shading > opacity > interior glow. Low denoise CANNOT fix a bad pre-pass:
it refines what the paint gave it, so the paint must be right BEFORE the door runs
(reader-QC the paint alone first).

THE LAW PACK (the same pack `deas_call.examples.md` carries):

- **The painted placement is already an input**: the bytes land content-addressed
  at `deas-inputs/paints/<sha256>.png` (RGB 8-bit PNG, the `paints/` subfolder,
  through the uploads door's OWN placement grammar) — reference it from an
  `inputImage` seat directly; `POST /v1/inputs/promote` is NOT needed. The same
  spec twice is the same file (content addressing dedupes).
- **The door emits NO mask**: the coverage mask is the grayscale painter's job
  (`POST /v1/masks/paint`) and the two compose with the SAME shape and geometry —
  that pairing is the whole measured claim.
- **The door rides the CONTROL lane**: the raster runs under `spawn_blocking`, but
  the permit lives until the handler returns.
- **The work bound is real**: the canvas law alone is not a work bound — 20 ops
  over a full canvas with a feather crosses 2^28 easily; fewer ops, a smaller
  blur, or a smaller canvas is the remedy.
- The source's own container law is the decoder's: WebP is read with `read_image`
  (a still image; an animated one's FIRST frame — `num_frames()` is NOT a liveness
  test and is ZERO for every still WebP). PNG normalizes through the decoder
  (palette -> RGB, sub-8-bit -> 8-bit, 16-bit -> the high byte); an alpha channel
  is DROPPED — the painted output is RGB 8-bit by contract.

The walls, in order: the shelf law (`maintenanceActive` — refuse before spending
CPU) → the FIXED `2 MiB` body cap (`413 capExceeded` — NOT guard-configurable, no
batch split: one raster = one image) → parse + ALL grammar laws (`400 bodyInvalid`,
each refusal names its law; unknown keys BY NAME) → the source wall (the placement
must exist under the input root — a missing one answers `routeNotFound` from the
containment walk — be png|webp, satisfy the canvas law, and agree with any
width/height the body carries) → the work bound (`400 bodyInvalid` over `2^28`
estimated work units) → raster → sha256 + placement → the guarded write. The
answer: `{ok, placement, sha256, bytes, width, height, colors}` — the door's OWN
resolved values plus the RESOLVED spec (`type` filled `round` when absent, `shape`
filled per type and echoed ALWAYS, `opacity` filled `1.0`, `blur` filled `0`, the
optional extents echoed only when given).

```bash
curl -s -X POST http://127.0.0.1:8790/v1/images/paint \
  -H "x-api-key: $KEY" -H "content-type: application/json" \
  -d '{"source":"deas-inputs/<your-input-image>.png",
       "colors":[{"color":"#2f8f9f","type":"ellipse","x":384,"y":448,
                  "width":400,"height":200,"opacity":0.85,"blur":8}]}'
# -> {"ok":true,"placement":"deas-inputs/paints/<sha256>.png","bytes":<n>,
#     "sha256":"<64-hex>","width":<src w>,"height":<src h>,"colors":[…resolved…]}
# then feed the placement to an inpaint row at LOW denoise (the painted colour is
# already there - the model only refines): "inputImage": "deas-inputs/paints/…"
```


## 5. `regions` — regional prompting [IMG]

`regions` (top-level): 1..8 entries that apply DIFFERENT prompts inside different masks or
rectangles of the SAME picture simultaneously. Each entry carries **exactly one locator** —
`mask` OR `area` — plus a required `prompt` and the optional `weight`/`order`:

| key | law |
| --- | --- |
| `mask` | a mask placement (`deas-masks/…`, the same two grammars as `inputMask`) OR a BUFFER SLOT `mask:<lane>/<slot>` — the `regional` lane exists for exactly this (§2) |
| `area` | `{x, y, width, height}` as fractions `0..1` — all four required, `width`/`height` > 0, `x + width` and `y + height` within 1. On a temporal-latent family (`anima`, `krea-2`) the compiler draws the rectangle as a mask at the canvas size (see law 4) |
| `prompt` | required; non-empty, at most 16384 UTF-16 units, no NUL (the global prompts' own cap) |
| `weight` | finite `0..=10`, default 1 — compiles to the stock nodes' `strength`. **`style:"invoke"` caps it at 2.0** — measured law: the invoke arm rides the LLM adapter's output scaling (t5xxl_weights); above ~2 the scaled region conditioning pushes the model's fp16 activations past the overflow ceiling mid-denoise (NaN enters the residual stream, propagates, and the VAE decodes BLACK — measured: 2.5 black at step 2, 3.0 black at two seeds; 1.0/1.5/2.0 clean at BOTH 512×512/8 steps and the 1536×1024/30-step house canvas). The measurement is anima's; the cap stays UNIFORM across the three invoke families (anima, krea-2, sdxl) rather than family-specific. Refused BY NAME at the compile, the door and the script (rc 3) — never a silent clamp; the floor stays 0. The cap is **ROW-LEVEL**: when ANY entry says `style:"invoke"`, EVERY entry's weight must be ≤ 2.0 — the row's invoke arm routes every entry through the invoke node, so an UNSTYPED entry's weight over the cap refuses too (the hint names the entry and adds "the whole row must go stock to carry a heavier weight"). `"stock"` has no such limit (output-blend semantics, measured fine at 3.0; the 10 cap stands) |
| `order` | integer >= 0, a TIE-BREAK ONLY: entries apply in ascending `order`, stable on ties in row order; duplicates allowed. **DEAS defines this semantics itself** — neither stock ComfyUI nor InvokeAI carries an order/priority field for regional conditioning |
| `style` | `"stock"` (default) or `"invoke"` — which mechanism the row's regions compile to. `"invoke"` compiles the DaSiWa pack's per-family invoke node (anima → `DaSiWaRegionalAnimaPrompting`, krea-2 → `DaSiWaRegionalKrea2Prompting`, sdxl → `DaSiWaRegionalSdxlPrompting` — the ported InvokeAI boolean cross-attention mask for each family's own DiT) instead of the ConditioningSet* chain; it is **mask-shaped** (an `area` locator beside it refuses) and admitted on the **anima, krea-2 and sdxl families only** — the three ported families; any other family refuses. It also **caps `weight` at 2.0** — the measured fp16-overflow law above, in the `weight` row (measured on anima; the cap stays UNIFORM across the three invoke families). The row is ONE mechanism: an explicit `"stock"` beside an `"invoke"` refuses. The invoke arm carries two refine walls at the door (`modeUnsupported`): `refine.tiled` (invoke regional masking is FULL-FRAME; tiled slicing misaligns the mask) and a `refine` whose width/height aspect differs from the row canvas (the ported token grid derives from the mask's aspect). The region mask's OWN pixel aspect is wall-checked CLIENT-SIDE — see the aspect split below |

Semantics — the three laws that shape the compile:

1. **The global `positivePrompt` owns the BACKGROUND only.** The base entry (the row's
   positive conditioning, untouched) covers the WHOLE image; every region is an ADDITIONAL
   conditioning entry — its own `CLIPTextEncode` through its own
   `ConditioningSetAreaPercentage` / `ConditioningSetMask`, joined to the base by
   `ConditioningCombine` (list concatenation) — and the stock sampler weighs every entry
   per pixel. Regions never replace the base — and the negative stays image-wide, exactly
   as sent. (The additive shape is load-bearing: the stock Set nodes overwrite their keys
   on a copied entry and preserve list length, so a serial chain would keep only the LAST
   region per locator kind and leave the base entry masked — pixels outside a surviving
   mask would accumulate zero weight and the positive prediction would floor to zero.)
2. **Blend, not replacement.** At strength `s` a region blends with the base per pixel as
   `(base·1 + region·s) / (1 + s)` — a 50/50 blend at `s = 1.0`, not a swap; push `weight`
   up for a region that should dominate. Where no region covers a pixel, the base alone
   conditions it. A row can never be fully blocked: the base entry keeps every pixel's
   attention row alive.
3. **Mask locators ride the inpaint mask law** — red channel, `deas-masks/` placements, slot
   forms resolved at the queue door before anything else reads the row.
4. **A rectangle on a temporal-latent family uses the video area node.** The stock area node keeps four
   fractions, which a 3-D latent (`anima`, `krea-2`) cannot index; `ConditioningSetAreaPercentageVideo`
   keeps six. The model then draws the region *inside* its box. 0.4.32 and 0.4.33 drew the box as a
   mask instead: the model drew each region over the whole canvas and the box cut a piece out of it,
   so subjects were cut in half or missing. **A painted mask still works that way on every family**:
   draw it where the subject would stand anyway, or use a box.

**Mode `inpaint` ADMITS `regions`**: the inpaint
leg and the regions chain are ORTHOGONAL in the compile — the noise-mask chain (W/X/Y)
preserves the unmasked source while the regions chain re-homes only the positive/model
links — so ONE inpaint row preserves the rest of the image and pushes every regional prompt
into the edited sections at once (the single-render inpaint×regional combination, Invoke's
model). Both locators work on every admitted family.

Refusals (the door answers them, nothing queues):

| wall | the door's answer |
| --- | --- |
| `regions` on mode `upscale` | `modeUnsupported` — `mode 'upscale' does not run key 'regions'` (at the mode's denoise-0 floor a region can never be visible) |
| `regions` on a non-image mode, or on any H3 row | refused BY NAME — the video/music arms do not carry the key; the H3 arms route conditioning through their own nodes, where a region mask is a plausible SILENT NO-OP |
| unknown entry key; both locators or neither; area bounds out of law; empty array; >8 entries | `bodyInvalid` naming the law |
| `style:"invoke"` outside anima / krea-2 / sdxl | `modeUnsupported` naming the three ports (the clipType fallback cannot prove a family, so a row naming no family refuses too) |
| `area` beside `style:"invoke"` | `bodyInvalid` — `mask-shaped — area locators stay stock-only` |
| explicit `"stock"` entry beside an `"invoke"` entry | `bodyInvalid` — style is per-row in this build |
| style word outside the closed vocabulary | `bodyInvalid` |
| `refine.tiled` beside `style:"invoke"` | `modeUnsupported` — invoke regional masking is full-frame (answers BEFORE the temporal-latent tiled wall) |
| `refine` whose aspect differs from the row canvas | `modeUnsupported` — the ported token grid derives from the mask's aspect; the hint names both canvases |
| `weight` above 2.0 on any entry of a row carrying `style:"invoke"` | `bodyInvalid` naming the row-level cap law — above it the scaled conditioning overflows the model's fp16 activations and the row renders black; the stock arm keeps 0..=10; the companion script mirrors the cap locally (rc 3, nothing sent) | The backend dependency is honest: the node ships in the
DaSiWa pack (0.5.78+), so a plane whose owned backend predates it refuses the emitted node
at PREPARE against the backend's own object_info — no card is spent.

The `"invoke"` arm (the three ported families, leg B): the regions compile to ONE
per-family DaSiWa pack node — `DaSiWaRegionalAnimaPrompting`, `DaSiWaRegionalKrea2Prompting`
or `DaSiWaRegionalSdxlPrompting`, picked by the row's OWN family id (the explicit `family`
or the `diffusion.family` seat) — between the loaders and the sampler seam. All three nodes
carry the IDENTICAL input surface, so only the emitted `class_type` branches per family.
The node
merges the base entry + every region entry into a SINGLE conditioning (the entry's
`conditioning` input is the row's base anchor; `conditioning_1..8` + `mask_1..8` +
`strength_1..8` are the region pairs), patches the model clone's even-block cross-attention
with the boolean regional mask (the ported InvokeAI mechanism: region tokens attend only to
their region's context tokens, the global prompt owns the background, the negative stays
image-wide), and re-homes BOTH legs: every `positive` link at the anchor follows the node's
CONDITIONING output, every `model` link at the anchor follows the node's MODEL output. The
refine clones inherit both, so the second pass samples the regions like the first. The
stock arm (the default) is untouched; `"invoke"` is opt-in per row.

**The aspect split:** the node derives the image token grid from the mask's OWN aspect, so a
region mask whose aspect differs from the row canvas misaligns every region silently. The
door walls the two refine shapes that need no mask bytes (`refine.tiled`, an aspect-changing
`refine`); the mask's OWN aspect wall is CLIENT-SIDE — the mask ledger stores placements,
byte counts and hashes, never pixel resolutions — and `deas_call.py`'s geometry wall fetches
each region mask's IHDR head (slot forms resolving through the lane table first) and refuses
a mask whose aspect differs from the row's STAMPED canvas (rc 3, both sizes named). An
unstamped canvas or an unestablishable size SKIPs — the wall never changes an exit code on a
measurement it cannot make.

**Mask size is placement, not a constraint (owner ruling 2026-12-17).** A mask whose pixel
size differs from the canvas is INTENTIONALLY not size-walled: the backend resizes the mask
onto the canvas geometry and the region applies over the resized geometry, so the author's
drawn pixels land where they were drawn, proportionally. The only thing that matters is that
the correct pixels overlap; constraining size would fight the precision placement, and the
other guards are poison to it. This is ruled, not open — do not re-litigate, do not add a
wall, do not rank it in a battery.

```json
POST /v1/queue
{ "model": "<handle from GET /v1/models>", "mode": "t2i",
  "positivePrompt": "a festival at a stone shrine at dusk, ukiyo-e woodblock",
  "outputPrefix": "docG1-regional",
  "dials": { "width": 768, "height": 768 },
  "regions": [
    { "area": { "x": 0.0, "y": 0.0, "width": 0.5, "height": 0.5 },
      "prompt": "lanterns strung over the left courtyard", "weight": 1.5 },
    { "mask": "mask:regional/1", "prompt": "a koi pond in the painted region" },
    { "area": { "x": 0.5, "y": 0.5, "width": 0.5, "height": 0.5 },
      "prompt": "the torii gate on the right", "order": 1 }
  ] }
```

Tested shape: the base entry stays untouched and every region is joined to it by
`ConditioningCombine` before the sampler (the fold order follows `order`, and the refine
pass inherits the combined head); the global prompts, the negative and the H3 arms stay
untouched.


### Regions in Studio

Advanced Studio has the same regions as an editor, for **text to image**. **Regions…** in the
settings column opens an empty canvas with the shape of the output picture.

- **Draw** by dragging on the canvas, or press **Add region** (left half, right half, then a centred
  box). Drag a region to move it and its corner to resize it. With a region focused, the arrow keys
  move it by 1 %, Shift + arrow keys resize it and Delete removes it. **Left**, **Top**, **Width**
  and **Height** are number fields in percent. Up to eight regions.
- Each region has its **own prompt**, a **strength** and an on/off switch. The main prompt still
  covers the whole picture: use it for the scene, light and style. The negative prompt applies
  everywhere; a region has none of its own.
- **Strength** blends a region with the main prompt (law 2): 1 is half and half, 2 is two parts
  region. A new region starts at **2**, because on every measured model (two halves) the
  regions mixed at 1 and landed in place at 2. The slider goes to 4, the number field to 10.
- A region that is on without a prompt blocks **Run** and is named. Without an active region the
  graph is exactly the graph without the feature.
- The boxes are fractions of the canvas: they keep their layout when the size changes, and the
  refine pass uses them too.

**Models.** Every image family except MiniMax H3 and Mage-Flow, whose own nodes take the prompt.
Rendered and checked: SDXL, Krea 2, Anima, MOSS-Image and Qwen Image 2.1 Turbo, all in place at strength 2; at 1 the main prompt shows through. Boxes that touch can show a line between their backgrounds, more so at 4. For every other model the editor says that it is unchecked. **While a picture is being
edited** (resample or inpaint) the regions are kept and not sent, and the settings column says so.
They are never part of the inpaint mask. Beginner has no regions.

**Kept with your work:** remembered across restarts, part of Studio presets and of each model's draft,
listed in **Run Plan** and in the generation metadata. *Use these settings* on a saved picture and
*Recent generations* bring the boxes back (on Krea 2 and Anima to the nearest pixel); a picture
without regions clears them. Auto Refine, Chat pictures and wizard runs do not use them. A project
file does not store them.

**Not in Studio:** painted masks. A mask file lives in the backend's temporary folder and would be
gone after its next start, so a saved layout could not be restored. The Agent API takes masks; a
picture made with one gives back only its boxes and names `regions` as not carried over. Wildcards
and `{a|b}` choices are not filled in inside a region's prompt.

Contributor check: `tools/verify_regions.py` (Chromium, eight languages, five window sizes).


## 6. The chain — paint, mask, inpaint at low denoise

The three doors compose with ONE geometry: the colour painter's op shape, the mask painter's brush and the inpaint row's mask are the same ellipse at the same centre and extent, painted at the SOURCE's dimensions. The measured claim (the premise test, five families): paint the colour first, inpaint at 0.25-0.45, and the base structure survives at 0.94-0.98 while the painted arm reaches the target colour for a fraction of the alteration the unpainted arm paid — or never reached it at all. The painted placement is already an input (`deas-inputs/paints/<sha256>.png`); no promote, no cycle, no card.
```bash
python tools/deas_call.py paint --source "deas-inputs/<your-input-image>.png" \
  --op '{"color":"#2f8f9f","type":"ellipse","x":384,"y":448,"width":400,"height":200,"opacity":0.85,"blur":8}'
python tools/deas_call.py mask paint '{"lane":"inpaint","slot":3,"width":768,"height":768,"brush":{"type":"ellipse","size":400,"ratio":0.5},"strokes":[{"points":[[384,448]]}],"blur":8}'
python tools/deas_call.py still --model anima --mode inpaint \
  --input "deas-inputs/paints/<sha256-from-the-paint-answer>.png" \
  --input-mask "mask:inpaint/3" --denoise 0.25 --out ex-chain \
  "the glass body refracting teal light from within, a hard specular riding the shoulder"
python tools/deas_call.py gen
```

Low denoise REFINES the paint, it does not repair it: the pre-pass must be right before the row runs, and material cues (specular, rim, transparency) are the row's job, not the model's.
