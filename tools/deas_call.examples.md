# deas_call.py — one worked command pair for every legal job shape

Every combination of **model family x mode** that this plane will accept as a queue row,
in two commands each: **Minimal** (the smallest legal job — required keys only, one dial,
everything else resolved from the defaults sheet and the family defaults) and **Full**
(every knob that combination legally carries: the ladder, the LoRA bag, the family block,
the Dial Rack, the encode dials, and the post-legs that combination allows). Copy either
one; substitute your own prompt, model name and placement names (§"Before you copy").

The grammar authority is `docs/AGENT-API.md` (mode table §2, add-ons §3, composed
workflows §5, dial creation §5.1b) and the walls in
`src-tauri/src/agent_api/fill_plane.rs` (`MODE_SPECS`, `fill_at`). Every refusal quoted
below is the server's own sentence, copied from the code that answers it.

## MODEL SEATS ARE ALIASES

The `model` seat — the `--model` flag on `still`/`film` and the `"model"` key of a
`queue @file` row — takes EITHER a 12-lowercase-hex handle from `GET /v1/models`
(passed through untouched) OR an alias from the `"models"` map in your local
`tools/deas_call.json`: alias → `{handle, family}` (the template ships `anima`, `krea2`,
`sdxl`, `moss`, `qwen21`, `h3`, `h3-hybrid`, `yue2`). The queue door resolves a row
file's seat through the same map; the raw HTTP API knows only handles — the alias is
this script's own law. Handles are per-machine library facts: never commit yours, and
re-read them from `GET /v1/models` after any library re-scan. `--dry-run` echoes the
resolution before anything queues, in this form:
`model seat: 'anima' -> <handle> (alias from CONFIG, family anima)`. Anything that is
neither a 12-hex handle nor a config alias is a hard refusal — the tool's own sentence,
verbatim:

> `"nosuchmodel" is not a 12-hex model handle and the config carries no models."nosuchmodel" alias - list handles with GET /v1/models, then either paste a handle or add the alias to your local deas_call.json ("models": {"nosuchmodel": "<handle>"})`

## ROWS ARE YOURS TO WRITE

Every `@rows/<file>` name in this file is a file **YOU** create in the repo root's `rows/`
folder — the folder does not ship with the tool or the repo. `mkdir -p rows`, then paste the
JSON blocks this file shows into the named file before the command that reads it runs. A
command naming a missing row file answers
`@file 'rows/<name>.json' is unreadable: [Errno 2] No such file or directory` — that is the
placeholder working as designed, not a broken door. Two more laws: `--steps` and `--base`
(the story door) take INLINE JSON (`--base '<inline json>'`) as an alternative to `@file`,
and every job command below can be rehearsed with `--dry-run` — it prints the exact row plus
the wall notes and queues nothing — including `refmod create`.

## Before you copy anything

- Run from the DEAS repo root, so `tools/deas_call.py` resolves. In `git bash` either
  `export MSYS_NO_PATHCONV=1` or run from `cmd`/PowerShell (path-mangling on `/v1/...`).
- Plane and key come from `tools/deas_call.json` (copy `tools/deas_call.example.json`
  and set `api_key`; a fresh install serves on `8790`, the port lives in DEAS's
  Agent API panel). No command below repeats a port or a key.
- `--model <alias>` reads the `models` map in that same file (the template ships these
  alias names: `anima`, `krea2`, `sdxl`, `moss`, `qwen21`, `h3`, `h3-hybrid`, `yue2`). A
  raw 12-lowercase-hex handle from `GET /v1/models` passes straight through; anything
  else is the hard refusal in §MODEL SEATS ARE ALIASES (the one exemption is `dialmake`
  `--model`, which takes the backend's combo name, not a seat).
- **Names are YOURS, not ours.** The model seat itself is an alias resolved from your
  config (§MODEL SEATS ARE ALIASES); every LoRA name, VAE name, upscaler name, RefMod
  bundle name and dial path in this file is a real value from one tested DEAS library.
  The grammar is universal, the names are not: re-read them from
  `python tools/deas_call.py models find <query>` (and `inputs`, `outputs`) on your box. A handle
  that 422s answers `LIBRARY_SCAN_REQUIRED` — re-discover, never retry. Where a family has
  no model on the tested library the `model` seat ships as `null` and the section is
  labelled **UNTESTED (no model)**.
- **Placements are YOURS too.** Every `deas-inputs/…`, `deas-masks/…` and `deas-input-…`
  value in the rows below is a `<your-…>` placeholder. Run `GET /v1/inputs`
  (`python tools/deas_call.py inputs`) and paste a placement you can see into the
  `inputImage` / `inputMask` / `images` / `audio` seats — a name that is not on your
  shelf answers `INPUT_MISSING` at the door.
- **Drain law** (docs §1, §2): every command below only QUEUES. Queue as many rows as you
  like, then issue ONE `python tools/deas_call.py gen` — the blocking
  `POST /v1/generate {"wait":"cycle"}` that renders the whole spool, releases VRAM and
  answers when the cycle ends. Never poll it, never time it out mid-cycle, and there is no
  `wait:"none"` any more (`WAIT_RETIRED`).
- **Prompts ride verbatim** (docs §3.3 law): the tool never authors text. `prompt` accepts
  the text or `@file`; `--@` escapes a value that starts with `@` or `--`.
- Row shapes the flags do not cover go through the sanctioned escape hatch:
  `python tools/deas_call.py queue @rows/<name>.json` (the file is one row object or an
  array of them; every value rides byte-for-byte). Sections that need it say so.
- `--dry-run` on any command prints the exact row JSON plus the wall checklist and queues
  nothing — run it before you spend a cycle.
- **RTX rides silently from your config:** a minimal row may carry an `rtxPost` you never
  wrote, because YOUR local `tools/deas_call.json` has `rtx.enabled` true (the shipped
  default is `false`); `--no-rtx` opts that single row out (§The image post-legs).

## Two shared blocks

**The H3 family blocks.** H3 *video* rows require `h3 {audioVae, shiftVideo, shiftAudio}`
at the door (`'h3.audioVae' is required: a listed ComfyUI model name`,
`'h3.{shiftVideo|shiftAudio}' is required: a number 0.01..=100`); `h3.mode` is required on
`t2v`/`i2v`/`v2v` (`'h3.mode' is required for this family: T2VA|I2VA|L2VA|FL2VA (REF2VA
runs under mode ref2va)`) and refused on `ref2va`. `film` auto-fills that whole block from
`h3` in `tools/deas_call.json`; the `queue @file` rows below spell it out so the row is
self-contained. H3 *picture* rows carry `h3Edit {shiftVideo, shiftAudio}` instead — never
both blocks.

**The Dial Rack** (`docs §3.6b`) — `dials` as an ARRAY, MiniMax H3 video rows and the H3
Director still arm only (`'dials' is the experimental Dial Rack; it rides MiniMax H3 video
rows or the MiniMax H3 still-image Director arm (h3Edit.ref2img); family '<f>' has no
rack`). Row shape is stock's, nothing else: `{ "dial": "dials/<name>.safetensors",
"strength": -20..=20, "on"?: bool, "time"?: curve }` — the `dials/` prefix with FORWARD
slashes is part of the shape law (`Invalid dials: dial must be a .safetensors file inside
dials/ (forward slashes, no traversal)`), at most 8 rows, negative strength steers toward
the dial's first prompt and positive toward its second, and `time` keys curves need a clip
clock (`Invalid dials: time curves need a video clip clock; the still-image arm has no
clip to sample them against - drop the time curves, or run the rack on a MiniMax H3 video
row`). The ARRAY shape forbids the ladder OBJECT on the same row: a rack row's
width/height/steps/cfg resolve from the defaults sheet and the family only. Dial files are
stat-ed at the queue (`422 MODEL_MISSING` naming the row, file and folder) so a bad name
never buys the card. `film --dial NAME[:STRENGTH]` (repeatable) builds the array for you.

## Support files the commands reference

Four one-line arrays the `--loras` flag reads, plus the pairs/subjects/keeper files that
appear inline in their own sections. Names come from one tested library — substitute your
own (`models find <query>`); the shape is the point. `rows/anima-loras.json`:

```json
[ { "name": "Anima\\anima-turbo-lora-v0.2.safetensors", "strength": 0.6 },
  { "name": "Anima\\anima-highres-aesthetic-boost.safetensors", "strength": 0.3 } ]
```

`rows/krea2-loras.json`:

```json
[ { "name": "Krea2\\refusal_reduction_v2.safetensors", "strength": 0.4 } ]
```

`rows/sdxl-loras.json`:

```json
[ { "name": "Illust\\Characters\\citlaliV4IL.safetensors", "strength": 0.7 } ]
```

`rows/h3-loras.json`:

```json
[ { "name": "Minimax\\VBVR_H3_attn_only.safetensors", "strength": 0.3 } ]
```

Every `@rows/<file>` the commands below reference is shown either here or inline in its own
section — a `--loras`/`--pairs`/`--images` value must be `@`-prefixed (`--loras rows/x.json`
without the `@` is read as literal text and answers `--loras: not valid JSON`), and the same
is true of `queue` (`queue @rows/x.json`).

## Coverage — every family x mode the engine admits

Modes are the closed 14-word set (`t2i i2i inpaint refine upscale refmod ref2va video
music t2v i2v v2v t2m dialmake`). A family queues only what its declared pipelines and its
compile arm support; the sentence in the box is what the door answers when it does not.

| family (or family class) | admitted modes | refused — the door's own words |
| --- | --- | --- |
| `sdxl sd15 anima moss-image ideogram4 fibo2 ernie omnigen2 boogu kandinsky5-image pixart hunyuan-dit hidream pixeldit flux2 flux3 sd3 chroma chroma-radiance flux lumina2 z-image krea-2 qwen-image-2.1 qwen-image-2.1-turbo` | `t2i i2i inpaint refine upscale` | `mode '<m>' does not run key '<k>'; it would trip the stock compiler's pairing laws` for the mode-forbids wall (per-mode keys in §2 mode table) |
| `mage` | `t2i refine` | `family 'mage' declares pipelines [t2i]; mode 'i2i' needs one of i2i` |
| `minimax-h3` | `i2i inpaint refine upscale ref2va video t2v i2v v2v refmod dialmake` | `family 'minimax-h3' declares pipelines [i2i,t2v,i2v,v2v,ref2v]; mode 't2i' needs one of t2i` — and NOTE the table admits the WORD `refine` while the compiler's H3 law refuses the shape at submit (`MiniMax H3 edits an inputImage; custom sigmas and the refine pass are not supported`); see the H3 refine section |
| `minimax-h3-hyperflow` | `t2v i2v ref2va video` (+ `refmod dialmake` are minimax-h3-only export rows) | `family 'minimax-h3-hyperflow' declares no image pipeline ([t2v,i2v,ref2v]); it exists only as a video recipe` |
| `minimax-h3-image` | `t2i refine` | `family 'minimax-h3-image' declares pipelines [t2i]; mode 'i2i' needs one of i2i` |
| `ltx-2` | `t2v i2v v2v video ref2va` | image modes: `family 'ltx-2' declares no image pipeline (...)`; also the only family besides H3 that runs `latentUpscale` — and there only `{model, scale}` at scale exactly 2 |
| `wan` | `i2v video` | `family 'wan' declares pipelines [i2v]; mode 't2v' needs one of t2v`; `mode 'video' compiles through the video recipe (recipeId 'video-generation'); its families are ltx-2|wan|minimax-h3|minimax-h3-hyperflow, '<f>' is not one` names the video-arm families |
| `yue2` | `music t2m` (cover = `music`/`t2m` + an audio reference) | `'<k>' is not an intent key the '<mode>' door accepts; the closed set is the music recipe's optional keys abc, sourceAudio, audioEncoder, …` |
| `ace-step-1-0 ace-step-1-5-sft ace-step-1-5-turbo ace-step-1-5-xl-base ace-step-1-5-xl-sft ace-step-1-5-xl-turbo` | `music t2m` | the ACE-Step arm's own closed-set sentence (the `ace{}` block is required, `generation` is refused) |
| `ace-music-flash` | `music t2m` | `'…' is not an intent key the flash door accepts: the stock flash Intent counts the two text keys, the bool abc, the grid maxDuration, the seed and the slots — the ACE block, the YuE2 generation block, the cover keys and the planning word belong to the other music arms` |
| `sam3`, `ace-step`, `ace-step-1-5`, `ace-step-1-5-xl`, `ace-step-1-5-base`, `ltx-2.5` | none — no mode compiles for them | `sam3` is design-excluded from the vocabulary; the bare `ace-step*` rows declare no pipelines; `ltx-2.5` declares video pipelines but has no compile arm, so `mode 't2v' compiles through the video recipe … 'ltx-2.5' is not one` |
| any family, `refmod` / `dialmake` | minimax-h3 only | `mode 'refmod' is the MiniMax H3 RefMod export row: family '<f>' cannot run it (…)` / `mode 'dialmake' is the MiniMax H3 dial-creation row: family '<f>' cannot run it (…)` |

Commands are written out ONCE PER MODE for the image families: Part 1 works `t2i`, `i2i`,
`inpaint`, `refine` and `upscale` on `anima`, then shows the same row on `krea-2`, `sdxl`,
`moss-image` and `qwen-image-2.1`, because for those families only the model name changes (in
a row file: the `model` handle and the `family` word). The same pairs run for
every other family in the first matrix row, change `--model` only and keep your canvas on
that family's grid (§2 canvas law: 8 — `sd15 pixart hunyuan-dit`; 16 — `anima moss-image
krea-2 qwen-image-2.1` and the rest of the image rows; 32 — `minimax-h3 ltx-2`; 64 —
`sdxl`) — then both H3 still arms, every H3 video mode, the export rows (`refmod`,
`dialmake`), the two `yue2` music words, and the families with no model on the tested
library (`mage`, `minimax-h3-hyperflow`, `minimax-h3-image`, `ltx-2`, `wan`, `ace-step*`,
`ace-music-flash`) as dry-run shapes.

## The image post-legs, once

`rtxPost` (docs §3.5b) is legal on **any image family and any image mode**, but it refuses
BY NAME a row carrying a leg whose output canvas it cannot measure yet — `refine`,
`inputResize`, `inpaintCrop`, or a reshaping `latentUpscale`:

> `Invalid rtxPost: this row also carries <leg>, and the RTX stage cannot yet measure that
> leg's output canvas - the legs can be combined later; until then run rtxPost alone on a
> plain row`

Shape is closed and the two quality seats take WORDS, never numbers
(`upscale.scale` is the exception — a number `1.0..=4.0`, fractional legal):
`{ "denoise": "Low|Medium|High|Ultra", "deblur": "…", "upscale": { "mode":
"VSR|High Bitrate|Streaming Medium|Streaming Ultra", "quality": "Low|Medium|High|Ultra",
"scale": 1.5 }, "chunkFrames": 1..1024 }`; any violation answers the ONE generic sentence
`Invalid rtxPost: denoise/deblur quality Low|Medium|High|Ultra, upscale {mode, quality,
scale 1..4}, chunkFrames 1..1024`. The RESULT obeys the canvas law
(`Invalid rtxPost: scale 1.5 on a 768x768 canvas produces a 1152x1152 result; edges must
stay 8..=8192 aligned to 8 and the product at or under 16.7M pixels (the stock canvas
law)`), and it is NVIDIA-plan-gated before a card is spent. The tool attaches it when
`rtx.enabled` is set in `tools/deas_call.json` (shipped `false`); `--no-rtx` opts a single
row out, `--rtx-scale` overrides the scale. Where a section below needs the stage without
touching config, the Full row carries it explicitly through `queue @file`.

`refine` (the second diffusion pass, docs §3.4) is a MODE here: `mode:"refine"` with a
`refine {width,height,denoise}` block **and** a first-pass `denoise` in `dials` — the hard
pairing answers `'inputImage': the stock compiler requires inputImage and denoise together;
the ladder supplied one without the other`. Two files come back: your prefix, and the
first pass at `<prefix>_original`. `refine.tiled` is `{tileWidth,tileHeight,overlap}`, never
a boolean, and on a temporal-latent image recipe (`anima`, `krea-2`, `minimax-h3`,
`minimax-h3-hyperflow`) it is refused at the queue: `Invalid refine.tiled: tiled diffusion
does not support temporal latent families - this row resolves to a temporal-latent image
recipe; drop refine.tiled (the refine pass runs untiled) or pick a family whose image
recipe is not temporal`.

`upscale` (the model upscale, docs §3.4) needs `upscaleModel` **and** its own
`inputResize`: `mode 'upscale' cannot run without 'inputResize'; supply it in the request
(denoise may come from the defaults sheet)`, and `inputResize` is closed to
`{width, height, crop:"center"|"disabled", pad?}` —
`inputResize needs {width,height,crop,pad?}: crop is center|disabled, width/height integers
8..=8192 aligned to 8, pad is {left,right,top,bottom} each 0..=8192 aligned to 8` — with
dims plus padding equal to the canvas edge. The tool has no `--input-resize` flag, so every
`upscale` pair below runs through `queue @file`.

---

# PART 1 - image families: five families, one worked example per mode

`anima`, `krea-2`, `sdxl`, `moss-image` and `qwen-image-2.1` admit the same five modes, read
the same seats, and compose the row the same way. When you change family, the only fields
that move are the model you name (`--model` on the flags, `model` in a row file) and, in a
row file, the `family` word the door reads. So each mode is worked ONCE below, on `anima`,
and every section ends with the same row on a different family. Copy the pair, change the
name, keep the canvas on that family's grid.

### What changes with the family, and what never does

| | `anima` | `krea-2` | `sdxl` | `moss-image` | `qwen-image-2.1` |
| --- | --- | --- | --- | --- | --- |
| `--model` alias (the `models` map in `tools/deas_call.json`) | `anima` | `krea2` | `sdxl` | `moss` | `qwen21` |
| `family` word the door reads | `anima` | `krea-2` | `sdxl` | `moss-image` | `qwen-image-2.1` |
| canvas grid (docs §2) | 16 | 16 | **64** | 16 | 16 |
| keys only this family may send | - | - | - | `skipLayers` (top-level) | - |
| LoRA shelf spelling on the tested library | `Anima\...` | `Krea2\...` | `Illust\Characters\...` | `Moss\...` | `qwen21\...` |
| loras file carried below | `@rows/anima-loras.json` | `@rows/krea2-loras.json` | `@rows/sdxl-loras.json` | none on this shelf | none on this shelf |

Measured admission on the tested library (0.4.5): `anima`, `krea-2`, `sdxl` and
`qwen-image-2.1` run all five modes; `moss-image` runs `t2i`, `i2i` and `inpaint` ONLY - a
`refine` or `upscaleModel` on it is refused AT THE QUEUE by its own family wall:
`family 'moss-image' key 'refine': unverified on MOSS-Image stock-side (plain t2i, VAE i2i,
masked inpaint and LoRAs only)`, and the same sentence names `upscaleModel`. The model word
is interchangeable; the mode list is the family's to declare, so read it before swapping a
mode onto a family.

What never changes: the mode word, the seat names (`inputImage`, `inputMask`, `refine`,
`upscaleModel`, `inputResize`, `imageReference`, `rtxPost`, `loras`), the pairing walls under
each mode, and the drain law. What is NOT a family law: the ladder. `steps`/`cfg`/`sampler`/
`scheduler` in the worked rows are one library's starting point; a row that omits `dials`
takes that family's entry on the defaults sheet, and `GET /v1/defaults` shows it.

Two families add vocabulary of their own, and the door names it when you put it in the wrong
place. `moss-image` alone reads `skipLayers` (TOP-LEVEL, never inside `dials`): beside any
other family it answers `'skipLayers' is family-specific vocabulary for 'moss-image' rows on
this family (the stock compiler reads it as the layer-skip word)`, so `"skipLayers": "2,4"`
is a moss-only field. `minimax-h3` and `ltx-2` alone read `latentUpscale`, and each has its
own recipe (Part 2 quotes both). Every other image family takes the seats in the table and
nothing else.

## img x t2i

**Minimal** - one dial; family defaults carry steps/cfg/sampler/scheduler:

```bash
python tools/deas_call.py still --model anima --mode t2i --width 768 --height 768 \
  --out ex-img-anima-t2i-min "a narrow neon alley at night, a pink drinks machine glowing against the shutters"
python tools/deas_call.py gen
```

**Full** - every knob `t2i` legally runs, and the RTX stage carried explicitly (the tool has
no rtxPost flag: it comes from `rtx.enabled`, so the row file names it and needs no config).
Write `rows/img-t2i-full.json`:

```json
{ "model": "anima", "mode": "t2i",
  "positivePrompt": "a narrow alley at night under hanging cables, a pink drinks machine on the left wall, wet pavement catching its light",
  "outputPrefix": "ex-img-anima-t2i-full", "seed": 24681357,
  "imageCompression": 4,
  "loras": [ { "name": "Anima\\anima-turbo-lora-v0.2.safetensors", "strength": 0.7 } ],
  "rtxPost": { "denoise": "High", "deblur": "Medium",
               "upscale": { "mode": "VSR", "quality": "Ultra", "scale": 1.5 },
               "chunkFrames": 8 },
  "dials": { "width": 768, "height": 768, "steps": 28, "cfg": 4,
             "sampler": "euler", "scheduler": "normal",
             "negativePrompt": "blurry, watermark, lettering",
             "imageFormat": "webp", "seedMode": "fixed" } }
```

```bash
python tools/deas_call.py queue @rows/img-t2i-full.json
python tools/deas_call.py gen
```

(The `"model"` seat resolves here exactly as it does on the flags: a 12-hex handle from
`models find` passes through, and an alias from your `"models"` map is resolved at the
queue door (§MODEL SEATS ARE ALIASES) — the raw HTTP API itself takes the handle only.
The same row through the flags takes `--model anima` instead, and the LoRA bag through
`--loras @rows/anima-loras.json`.)

**Swap to another family** - one field changes, `--model`:

```bash
python tools/deas_call.py still --model krea2 --mode t2i --width 768 --height 768 \
  --out ex-img-krea2-t2i-min "a rain-slick alley corner at night, one figure walking past the drink machine"
python tools/deas_call.py gen
```

In a row file the swap is the model seat (an alias from your `"models"` map, e.g.
`"model": "krea2"`, or a 12-hex handle) plus `"family": "krea-2"` if you name
the family at all. `sdxl` needs its canvas on the 64-grid (768 passes, 760 does not).

**Refused here:** `inputImage`, `inputMask`, `inputResize`, `inpaintCrop`, `upscaleModel`,
`refine`, `latentUpscale`, `h3Edit`, `faceRefine`, `inputLayers` - each answers
`mode 't2i' does not run key '<key>'; it would trip the stock compiler's pairing laws`.
`negativePrompt` beside `dials` answers `'negativePrompt' is a dial; send it in the dials
block, not beside it`. `imageCompression` is the opposite way round from a quality knob:
`0` lossless, `100` maximum loss.

## img x i2i

**Minimal** (`inputImage` + `denoise` are the two required keys):

```bash
python tools/deas_call.py still --model anima --mode i2i --input "deas-inputs/<your-input-image>.png" \
  --denoise 0.55 --out ex-img-anima-i2i-min "the same alley restyled as a woodblock print, two ink plates"
python tools/deas_call.py gen
```

**Full** - `inputImage`, `denoise`, the LoRA bag, the encode dials, the ladder, and the RTX
stage:

```bash
python tools/deas_call.py still --model anima --mode i2i --input "deas-inputs/<your-input-image>.png" \
  --width 1024 --height 1024 --denoise 0.5 --steps 26 --cfg 4.5 \
  --sampler dpmpp_2m --scheduler karras \
  --negative "flat lighting, posterised wall" --image-format webp --image-compression 6 \
  --loras @rows/anima-loras.json --seed 135792468 --out ex-img-anima-i2i-full \
  "the same alley redrawn with hard cel shadows and thick keylines, the drinks machine kept as the only light source"
python tools/deas_call.py gen
```

with `rows/anima-loras.json` = `[ { "name": "Anima\\anima-turbo-lora-v0.2.safetensors",
"strength": 0.6 } ]` (the bag rides verbatim; `strength` is never optional).

**Swap to another family** - the same two lines on `sdxl`, canvas on its 64-grid:

```bash
python tools/deas_call.py still --model sdxl --mode i2i --input "deas-inputs/<your-input-image>.png" \
  --width 768 --height 768 --denoise 0.5 --out ex-img-sdxl-i2i-min \
  "the same alley repainted in clean cel colour, hard shadow shapes, no gradient noise"
python tools/deas_call.py gen
```

**Refused here:** `inputMask`, `maskBlur`, `inpaintCrop`, `upscaleModel`, `refine`
(`mode 'i2i' does not run key '<key>'; ...`). `latentUpscale` is NOT mode-forbidden on `i2i`
but the pairing wall fires on a non-H3 family: `'latentUpscale': needs an unmasked MiniMax
H3 edit on the minimax-h3 family`. The render comes back at the INPUT picture's dimensions
whatever `width`/`height` you send (docs §2 size law) - the receipt still echoes your numbers
with source `request`. The CLIP reference lane rides this mode (last section of Part 1).

## img x inpaint

**Minimal** (`inputImage` + `inputMask` + `denoise` travel together; the mask below selects
the left wall, so the text names what should stand there):

```bash
python tools/deas_call.py still --model anima --mode inpaint --input "deas-inputs/<your-input-image>.png" \
  --input-mask "deas-masks/<your-mask>.png" --denoise 0.6 --out ex-img-anima-inpaint-min \
  "a stainless drinks counter set into the wall, its machine lit from inside"
python tools/deas_call.py gen
```

**Full** - mask blur, the encode dials and the ladder (the mask is a `kind=mask` upload, a
different shelf from `kind=image`; white repaints):

```bash
python tools/deas_call.py still --model anima --mode inpaint --input "deas-inputs/<your-input-image>.png" \
  --input-mask "deas-masks/<your-mask>.png" --mask-blur 6 --width 1024 --height 1024 --denoise 0.62 \
  --steps 30 --cfg 5 --sampler euler --scheduler normal \
  --negative "hard seam, duplicated edge" --image-format webp --image-compression 4 \
  --out ex-img-anima-inpaint-full \
  "the drinks machine's glass front restocked, two rows of cans behind the glass, its pink light spilling onto the wet pavement"
python tools/deas_call.py gen
```

**Crop variant** - `inpaintCrop` is legal on this mode and rides as a 6-key object, but the
SAME row cannot also carry `rtxPost` (see §The image post-legs): with the stage present the
row answers `Invalid rtxPost: this row also carries inpaintCrop, and the RTX stage cannot yet
measure that leg's output canvas - the legs can be combined later; until then run rtxPost
alone on a plain row`. It needs `queue @file` (`rows/img-inpaint-crop.json`):

```json
{ "model": "anima", "mode": "inpaint",
  "positivePrompt": "the drinks machine set into a tiled alcove, a crate of bottles at its foot, cables overhead",
  "outputPrefix": "ex-img-anima-inpaint-crop", "inputImage": "deas-inputs/<your-input-image>.png", "inputMask": "deas-masks/<your-mask>.png",
  "maskBlur": 6,
  "inpaintCrop": { "x": 64, "y": 320, "width": 320, "height": 512,
                   "targetWidth": 512, "targetHeight": 512 },
  "dials": { "width": 1024, "height": 1024, "denoise": 0.6 } }
```

```bash
python tools/deas_call.py queue @rows/img-inpaint-crop.json && python tools/deas_call.py gen
```

**Swap to another family** - `moss-image`, same mask, same seat names:

```bash
python tools/deas_call.py still --model moss --mode inpaint --input "deas-inputs/<your-input-image>.png" \
  --input-mask "deas-masks/<your-mask>.png" --width 768 --height 768 --denoise 0.6 --out ex-img-moss-inpaint-min \
  "the drinks machine's coin panel and price strip freshly lit, a ring of stickers round its edge"
python tools/deas_call.py gen
```

**Refused here:** `inputResize`, `upscaleModel`, `refine`, `latentUpscale` (mode forbids). A
boolean `inpaintCrop` is refused naming the six keys, and a crop that runs off the canvas is
refused at the queue by its own arithmetic - `'inpaintCrop': its source rectangle (x+width,
y+height) must stay inside the intent's width and height` - so the rectangle is measured
against the row's `width`/`height`, not against the picture file; a mask sent as a
`kind=image` upload is
`INPUT_MISSING` - the mask shelf is `deas-masks/`. The mask must match the picture's pixel
size: `inputMask 'x' is 512x512 but inputImage is 1024x1024` names both. Probe the MASK's
pixel size against the chosen image BEFORE queueing — `GET /v1/inputs` does not report
sizes, so download the file and measure; the mismatch sentence above is exactly what that
probe is for.

## img x refine

**Minimal** - the mode plus the `refine` block plus the first-pass `denoise`, all three at
once (the pairing is hard):

```bash
python tools/deas_call.py still --model anima --mode refine --input "deas-inputs/<your-input-image>.png" \
  --refine '{"width":1024,"height":1024,"denoise":0.2}' --denoise 0.3 --no-rtx \
  --out ex-img-anima-refine-min "the same alley as a clean colour proof, outlines crisp, cel plates flat"
python tools/deas_call.py gen
```

**Full** - plus a `refine.upscaleModel` in the same block (the model upscale rides the refine
pass), the encode dials and the ladder:

```bash
python tools/deas_call.py still --model anima --mode refine --input "deas-inputs/<your-input-image>.png" \
  --refine '{"width":1152,"height":1152,"denoise":0.22,"upscaleModel":"RealESRGAN_x4plus.pth"}' \
  --denoise 0.35 --steps 26 --cfg 4 --sampler euler --scheduler normal \
  --negative "banding" --image-format webp --image-compression 3 --no-rtx \
  --out ex-img-anima-refine-full \
  "the same alley re-rendered: crisper keylines on the drinks machine, no banding in the dark walls"
python tools/deas_call.py gen
```

Two files land: `ex-img-anima-refine-full-NNNNNN.webp` (the refined pass) and
`ex-img-anima-refine-full_original-NNNNNN.webp` (the first pass). `--no-rtx` matters on a box
that sets `rtx.enabled`: a refine row plus the RTX stage is refused by the leg law.

**Swap to another family** - `qwen-image-2.1`, whose native canvas is 1024:

```bash
python tools/deas_call.py still --model qwen21 --mode refine --input "deas-inputs/<your-input-image>.png" \
  --refine '{"width":1024,"height":1024,"denoise":0.2}' --width 1024 --height 1024 \
  --denoise 0.3 --no-rtx --out ex-img-qwen21-refine-min \
  "the same alley sharpened, the neon edges clean and the shop signs intact"
python tools/deas_call.py gen
```

**Refused here:** `inputMask`, `maskBlur`, `inpaintCrop`, `upscaleModel` (as a top-level key -
the seat inside the `refine` block is the legal one), `latentUpscale` (mode forbids);
`refine.tiled` on a temporal-latent image recipe (`anima`, `krea-2`, `minimax-h3`) is
`MODE_UNSUPPORTED` with the sentence quoted in §The image post-legs; a `refine` block without
a first-pass `denoise` answers `'inputImage': the stock compiler requires inputImage and
denoise together; the ladder supplied one without the other`.

## img x upscale

MEASURED: `dials.width` / `dials.height` are the OUTPUT canvas, and a target smaller than the
source silently DOWNSCALES — a 768 target on this 1024 square delivered a 768 px webp, which is
not an upscale example. The rows below ask for 1536 (1.5x). Watch the frame edge as the target
grows: a full-pass upscale at a modest target was read as leaving a grey pad band at one
side, and MEASURED: `inputResize` padding RIDES INTO THE DELIVERED FRAME on this leg — a
128-pad pair left a grey band roughly 127 px wide on every side of both the anima and the H3
full-pass outputs. So an upscale example resizes by `crop`, never by `pad`. `inputResize` is
still bound to the same arithmetic as `inpaintCrop` — `'inputResize': its width/height plus
padding must equal the intent's width and height'` (measured refusal) — so if you do pad, raise
the pair with the canvas or the row is refused at the queue.

Both pairs run through `queue @file` (no `--input-resize` flag; the row owes its own resize
because it names its own `upscaleModel`). Write `rows/img-upscale-min.json`:

```json
{ "model": "anima", "mode": "upscale",
  "positivePrompt": "the same alley upscaled, keylines and signage steady",
  "outputPrefix": "ex-img-anima-upscale-min", "inputImage": "deas-inputs/<your-input-image>.png",
  "upscaleModel": "RealESRGAN_x4plus.pth",
  "inputResize": { "width": 1536, "height": 1536, "crop": "center" },
  "dials": { "width": 1536, "height": 1536, "denoise": 0.1 } }
```

```bash
python tools/deas_call.py queue @rows/img-upscale-min.json
python tools/deas_call.py gen
```

**Full** - `crop:"disabled"` plus the pad law (dims plus padding must equal the canvas), the
encode dial, the ladder and a LoRA. Write `rows/img-upscale-full.json`:

```json
{ "model": "anima", "mode": "upscale",
  "positivePrompt": "the same alley upscaled: flat cel colour holding its edges, no invented lettering",
  "outputPrefix": "ex-img-anima-upscale-full", "seed": 987654321,
  "imageCompression": 3, "inputImage": "deas-inputs/<your-input-image>.png",
  "upscaleModel": "RealESRGAN_x4plus.pth",
  "inputResize": { "width": 1536, "height": 1536, "crop": "center" },
  "loras": [ { "name": "Anima\\anima-highres-aesthetic-boost.safetensors", "strength": 0.4 } ],
  "dials": { "width": 1536, "height": 1536, "steps": 20, "cfg": 4, "sampler": "euler",
             "scheduler": "simple", "imageFormat": "webp",
             "negativePrompt": "hallucinated detail in the corners", "denoise": 0.12 } }
```

```bash
python tools/deas_call.py queue @rows/img-upscale-full.json
python tools/deas_call.py gen
```

**Swap to another family** - in the row file change two values (`sdxl` shown; keep its canvas
on the 64-grid) and nothing else moves. Write `rows/img-upscale-sdxl.json`:

```json
{ "model": "sdxl", "family": "sdxl", "mode": "upscale",
  "positivePrompt": "the same alley enlarged, the pavement reflections kept smooth",
  "outputPrefix": "ex-img-sdxl-upscale-min", "inputImage": "deas-inputs/<your-input-image>.png",
  "upscaleModel": "RealESRGAN_x4plus.pth",
  "inputResize": { "width": 1536, "height": 1536, "crop": "center" },
  "dials": { "width": 1536, "height": 1536, "denoise": 0.1 } }
```

```bash
python tools/deas_call.py queue @rows/img-upscale-sdxl.json && python tools/deas_call.py gen
```

**Refused here:** `refine`, `inputMask`, `maskBlur`, `inpaintCrop`, `latentUpscale` (mode
forbids) and `rtxPost` by the leg wall (`inputResize`). A missing resize answers
`mode 'upscale' cannot run without 'inputResize'; supply it in the request (denoise may come
from the defaults sheet)`; a wrong resize shape answers the closed-shape sentence; an
`upscaleModel` that is not a file on the shelf is `MODEL_MISSING` (422) naming the seat and
`<models root>/upscale_models/` - at the queue, so the cycle is never bought.

## The CLIP reference lane (`imageReference`) - legacy upstream ReVision; reference work on this box is H3's

**READ THE LAW FIRST:** on this box reference capability belongs to the **MiniMax H3** family -
it rides `nativeImageReference {method: "minimax-h3", images}` and the RefMod latents inside the
H3 nodes (`h3Edit.ref2img` + `h3Edit.refmods`). Every other family here is a **picture-edit**
family: it does `i2i`/`inpaint`, it has NO reference mode, and `imageReference` on it is legacy
upstream vocabulary, not a supported path. The pair below is kept for exactly one reason: to show
what the legacy lane asks for and to record, verbatim, the two walls it hits so nobody spends a
cycle finding them again.

Not inside the mode sections above because it needs a companion model AND a family that loads
one checkpoint. The lane is the SDXL-class path: it is refused by name on any family whose
image recipe carries a separate diffusion slot (the split-loader families - `anima`, `krea-2`,
`moss-image`, `qwen-image-2.1`, the DiT rows) with
`'imageReference': is a checkpoint-family (SDXL) path; split-loader families use their native
reference keys`. The worked pair below therefore runs on `sdxl`, and `inputLayers` /
`nativeImageReference` are the reference keys the split-loader families read instead.
`visionModel` must be a CLIP-Vision checkpoint on your shelf, and a missing one lands at
PREPARE as `Diagnostic ... not available on this backend: <name>` (owner-class), the same
shape of failure `faceRefine` hits without a SAM checkpoint. The other half of the pairing is
the CHECKPOINT itself: the lane feeds CLIP-vision features into the sampler as an ADM-style
extra conditioning, so the model you run must carry that input head (see below).

**THE LAW, stated plainly:** reference work on this plane belongs to **MiniMax H3** — the
identity-reference machinery is `refmods` / the Director's own encoded references
(`h3Edit.ref2img`, `<RefMod N>` recall). Every other family here edits a picture
(`inputImage`, `i2i`, `inpaint`); it has **no reference mode**, and `imageReference` on it is a
stock-ComfyUI ReVision lane that nothing on this shelf can run. This section exists to say that
in one place and to show the refusal sentences so no one spends a cycle rediscovering them.

MEASURED ON THIS LIBRARY, end to end, so the answer is on the record: a `sdxl` `i2i` row with
`imageReference` queues (`extras` echoes `imageReference`) and the lane is legal at the door, but
on stock 0.4.5 the reference leg builds `CLIPVisionEncode` with only `{clip_vision, image}` while
this backend's node has **`crop` in its required list**, so the graph is refused before sampling:
`Backend rejected diagnostic: ... Prompt outputs failed validation ... node_errors
{"class_type":"CLIPVisionEncode", ... "input_name":"crop", "message":"Required input is
missing"}`. Passing `"crop":"center"` clears that wall (verified on a scratch build: the row then
reaches the sampler), and it makes no row deliver, because the lane then dies one node later —
the model has no ReVision head to receive the features. Read the header instead of guessing:
both probed `sdxl` checkpoints here answer `unet_config.adm_in_channels: None`, and the sampler
then reports a **fixed** clash — `node 5 (KSampler): RuntimeError: The size of tensor a (1024)
must match the size of tensor b (1280) at non-singleton dimension 1`. "Fixed" is the tell: the
numbers do not move with your shapes. Five probes with the same sentence at 512x512 and
1024x1024 canvases, with a 336x336 and a 1024x1024 reference, on two different checkpoints
(`amanatsuV2`, `hassakuXLIllustrious_v34`). The library's only CLIP-vision file is
`clip_vision_h.safetensors` (1280-wide ViT-H from the Wan Video 2.1 pack).

**Use instead, on the families that actually have references:** `refmods` on H3 (see the refmod
section and the H3 Director arm), `nativeImageReference {method, images}` for the split-loader
checkpoint families that support it, and `inputLayers` for pasted picture layers on
`i2i`/`inpaint`. Both rows below are SHAPE specimens only — run neither on this box.

WHAT THE LANE WOULD ADDITIONALLY NEED, if you ever install a checkpoint that carries the
ReVision head: that head is in the CHECKPOINT, not in the dial. On this box it is absent, so the
lane is dead here whatever the graph looks like.

**Shape specimen 1** - the lane alone on an `i2i` row (`rows/img-imageref-min.json`; the lane has
no flag, so it goes through the row file). NOT RUNNABLE HERE — see the law above:

```json
{ "model": "sdxl", "family": "sdxl", "mode": "i2i",
  "positivePrompt": "the same alley at dawn, the drinks machine switched off",
  "outputPrefix": "ex-img-sdxl-imageref-min", "inputImage": "deas-inputs/<your-input-image>.png",
  "imageReference": { "visionModel": "clip_vision_h.safetensors",
                      "images": [ { "image": "deas-inputs/<your-input-image>.png", "strength": 0.8 } ] },
  "dials": { "width": 1024, "height": 1024, "denoise": 0.5 } }
```

```bash
python tools/deas_call.py queue @rows/img-imageref-min.json && python tools/deas_call.py gen
```

**Shape specimen 2** - the lane plus the LoRA bag and the RTX stage (`rows/img-imageref-full.json`;
the lane is legal beside the stage on a checkpoint family, and refused on the Director still arm by
that arm's own plan law and on a split-loader family by the sentence above). NOT RUNNABLE HERE:

```json
{ "model": "sdxl", "family": "sdxl", "mode": "i2i",
  "positivePrompt": "the same alley in flat daylight, shopfront details recovered, no night glow",
  "outputPrefix": "ex-img-sdxl-imageref-full", "imageCompression": 4, "inputImage": "deas-inputs/<your-input-image>.png",
  "imageReference": { "visionModel": "clip_vision_h.safetensors",
                      "images": [ { "image": "deas-inputs/<your-input-image>.png", "strength": 0.85 } ] },
  "rtxPost": { "denoise": "Medium", "upscale": { "mode": "High Bitrate", "quality": "High", "scale": 1.25 } },
  "loras": [ { "name": "Illust\\Characters\\citlaliV4IL.safetensors", "strength": 0.4 } ],
  "dials": { "width": 1024, "height": 1024, "denoise": 0.5, "steps": 26, "cfg": 5.5,
             "sampler": "euler", "scheduler": "karras", "imageFormat": "webp" } }
```

```bash
python tools/deas_call.py queue @rows/img-imageref-full.json && python tools/deas_call.py gen
```

`nativeImageReference {method, images}` is the native-model lane (the `clipType` pairing law
applies); `inputLayers` (1..4 `{image,x,y,width,height}`) rides `i2i`/`inpaint`, not `t2i`.
Both are documented in docs §2 row fields and §B; they are not carried in the mode sections
above because they need their own companion material.


# PART 2 — MiniMax H3: both still arms, every video mode, the two export rows

H3 picture rows carry `h3Edit`; H3 video rows carry `h3`. Never both. `still --model h3`
attaches `h3Edit {shiftVideo, shiftAudio}` from `h3_edit` in `tools/deas_call.json` on
`i2i`/`inpaint`; `film` attaches the whole `h3` block from `h3` in the same file. A row
file names both blocks itself — every `queue @file` row below is self-contained.

The edit bag is not optional on a still: the compiler's own H3 law reads the family, not the
mode, and a `minimax-h3` still row that carries no `h3Edit` dies at SUBMIT with
`Invalid h3Edit: {shiftVideo, shiftAudio} for the MiniMax H3 encoder, plus {ref2img,
audioVae, refmods} for a Director still`. That wall sits BEHIND the queue, so the row looks
healthy, then fails in the drain — and two such failures trip the poison-row guard. So an
H3 `upscale` row names `h3Edit` in the row file even though the tool's `still` will not
attach it there.

Canvas: H3 sits on a **32**-pixel grid (`On minimax-h3's 32-grid, 1280x720 is refused (720 is
not 32-aligned); 1280x704 passes`). Frames: MiniMax counts ride the latent grid — 5, 22, 39,
56, 73, 90… (`frames 120 must be 17k+5 for family 'minimax-h3' (the latent grid law)`), and
a row that omits `frames` floors at the smallest such count over `seconds x fps`.

## minimax-h3 x i2i (the stock picture-edit arm)

**DENOISE LAW (read from the door's own code, then measured on the 0.4.6 plane):** the
`i2i` / `upscale` / `inpaint` mode walls REQUIRE `denoise` — supply it at the top level or in
`dials` (the rows below put it in `dials`), or carry it on the defaults sheet for that
family×mode; a row that names it nowhere answers `mode 'i2i' cannot run without 'denoise';
supply it in the request (denoise may come from the defaults sheet)`. The ONE arm that writes it
for you is the Director still arm `h3Edit.ref2img: true`: the door pins `denoise` to 1.0 for the
whole arm (its scheduler is built at denoise 1) and the dial preview reports the tier `pinned`.
The tool's `--dry-run` wall mirrors exactly that: it counts a `denoise` at either seat, and for a
`ref2img` row it says the value is pinned rather than demanding one.

**Minimal**

```bash
python tools/deas_call.py still --model h3 --mode i2i \
  --input "deas-inputs/<your-input-image>.png" \
  --denoise 0.6 --width 1024 --height 1024 --out ex-h3-i2i-min \
  "the same alley cut as a woodblock, block-print grain"
python tools/deas_call.py gen
```

**Full** — the RTX stage on an H3 still (`--rtx-scale` sets `upscale.scale`), the ladder,
a LoRA and the negative dial:

```bash
python tools/deas_call.py still --model h3 --mode i2i \
  --input "deas-inputs/<your-input-image>.png" \
  --denoise 0.6 --width 1024 --height 1024 --steps 8 --cfg 1 --sampler lcm --scheduler beta \
  --negative "soft edges, extra limbs" --image-format webp --image-compression 3 \
  --loras @rows/h3-loras-regen.json --rtx-scale 1.5 --seed 7070707 \
  --out ex-h3-i2i-full "the same alley redrawn as a woodcut: block-print grain, keyline cuts, two ink plates"
python tools/deas_call.py gen
```

with `rows/h3-loras-regen.json`:

```json
[ { "name": "Minimax\\open_h3_regenerate_2k_native_svd_e0999_comfyui.safetensors",
  "strength": 0.3 } ]
```

(A DIFFERENT bag from the support-file `rows/h3-loras.json` on purpose — a LoRA bag is per
row, not one global file.)

**Refused here:** `inputMask`/`maskBlur`/`inpaintCrop`/`upscaleModel`/`refine` (mode
forbids), `sigmas` (the H3 edit pairing law: `'h3Edit': belongs to a diffusion recipe with
clipType minimax on an inputImage, without sigmas or refine`), and the `h3` block. A row
that carries BOTH `rtxPost` and a reshaping `latentUpscale` is refused by the leg wall:
`Invalid rtxPost: this row also carries latentUpscale (scale 1.5), and the RTX stage cannot
yet measure that leg's output canvas - …`. `latentUpscale` on a NON-H3 family answers
`'latentUpscale': needs an unmasked MiniMax H3 edit on the minimax-h3 family`.

## minimax-h3 x i2i with `latentUpscale` (both shapes)

**Minimal** — the tiled learned upscaler (`rows/h3-i2i-lu-min.json`):

```json
{ "model": "h3", "mode": "i2i",
  "positivePrompt": "the same alley as a woodcut, deep grain in the paper",
  "outputPrefix": "ex-h3-i2i-lu-min",
  "inputImage": "deas-inputs/<your-input-image>.png",
  "h3Edit": { "shiftVideo": 10, "shiftAudio": 3 },
  "latentUpscale": { "model": "minimax_h3_latent_upscaler_3d_conv_v1_bf16.safetensors",
                     "scale": 2.0, "steps": 4, "denoise": 0.5 },
  "dials": { "width": 512, "height": 512, "denoise": 0.6 } }
```

```bash
python tools/deas_call.py queue @rows/h3-i2i-lu-min.json && python tools/deas_call.py gen
```

**Full** — Hi-Res Regenerate (the pinned 2K recipe; `scale`/`steps`/`denoise` do NOT ride
it) with the encode dials (`rows/h3-i2i-lu-full.json`):

```json
{ "model": "h3", "mode": "i2i",
  "positivePrompt": "the same alley as a two-plate woodcut, ink steady, no doubled keylines",
  "outputPrefix": "ex-h3-i2i-lu-full", "seed": 81818181, "imageCompression": 3,
  "inputImage": "deas-inputs/<your-input-image>.png",
  "h3Edit": { "shiftVideo": 10, "shiftAudio": 3 },
  "latentUpscale": { "model": "minimax_h3_latent_upscaler_3d_conv_v1_bf16.safetensors",
                     "regenerate": { "lora": "Minimax\\open_h3_regenerate_2k_native_svd_e0999_comfyui.safetensors",
                                     "target": "2K", "start": 0.6 } },
  "loras": [ { "name": "Minimax\\minimax_h3_hyperflow_EMA600_pruned_r128_fro0995_turbo_lora.safetensors",
               "strength": 0.25 } ],
  "dials": { "width": 512, "height": 512, "denoise": 0.6, "steps": 8, "cfg": 1,
             "sampler": "lcm", "scheduler": "beta", "imageFormat": "webp",
             "negativePrompt": "muddy grain, doubled keylines" } }
```

```bash
python tools/deas_call.py queue @rows/h3-i2i-lu-full.json && python tools/deas_call.py gen
```

**Refused here:** a half block answers the recipe law — `latentUpscale: the stock compiler
owns this key's recipe per family - minimax-h3 runs either {model, regenerate{...}}
(Hi-Res Regenerate) or {model, scale, steps, denoise}, ltx-2 runs {model, scale} at exactly
2`; `regenerate` is closed to `{lora, target, model?, spatialTiling?, temporalChunking?,
strength?, denoise?, sharpness?, start?}` and `lora` must already carry native H3 keys; a
model name with no file is `MODEL_MISSING` naming `<models root>/latent_upscale_models/`.

## minimax-h3 x i2i — the Director still arm (`h3Edit.ref2img`, the only still arm that runs the Dial Rack)

**Minimal** (`rows/h3-ref2img-min.json`): the switch is a JSON boolean, and `audioVae`
pairs with the switch in either direction. `denoise` is PINNED to 1 when the arm engages —
the Director builds its own scheduler, so the value you send is written over with source
`pinned`.

```json
{ "model": "h3", "mode": "i2i",
  "positivePrompt": "the same girl in the same alley recarved as a marble bust, veins of grey in the stone",
  "outputPrefix": "ex-h3-ref2img-min",
  "inputImage": "deas-inputs/<your-input-image>.png",
  "h3Edit": { "shiftVideo": 10, "shiftAudio": 3, "ref2img": true,
              "audioVae": "Minimax\\minimax_h3_audio_vae_fp32.safetensors" },
  "dials": { "width": 704, "height": 1024, "denoise": 1.0 } }
```

```bash
python tools/deas_call.py queue @rows/h3-ref2img-min.json && python tools/deas_call.py gen
```

**Full** — the RefMod bag and a two-row Dial Rack with strengths, on a free canvas the
stock arm cannot take (`rows/h3-ref2img-full.json`):

```json
{ "model": "h3", "mode": "i2i",
  "positivePrompt": "the same standing pose in the same alley, recarved as a marble bust, <RefMod 1> holding the face",
  "outputPrefix": "ex-h3-ref2img-full", "seed": 102030405060, "imageCompression": 2,
  "inputImage": "deas-inputs/<your-input-image>.png",
  "h3Edit": { "shiftVideo": 10, "shiftAudio": 3, "ref2img": true,
              "audioVae": "Minimax\\minimax_h3_audio_vae_fp32.safetensors",
              "refmods": [ { "slot": 1, "name": "docG2-keeper", "strength": 1.0,
                             "description": "keeper identity" } ] },
  "dials": [ { "dial": "dials/golden_light.safetensors", "strength": 2.0 },
             { "dial": "dials/rainstorm.safetensors", "strength": -1.5, "on": true } ],
  "loras": [ { "name": "Minimax\\H3_VBVR_Pro_attn_only.safetensors", "strength": 0.3 } ] }
```

```bash
python tools/deas_call.py queue @rows/h3-ref2img-full.json && python tools/deas_call.py gen
```

**Refused here:** `refmods` without `"ref2img": true` (`modeUnsupported` naming
`h3Edit.ref2img`); `ref2img: true` without `audioVae` (`modeUnsupported` naming
`h3Edit.audioVae`); `"ref2img": "true"` (a string is `bodyInvalid`, never read as false);
`inputMask`, `imageReference`, `inputResize` on this arm (each refused BY NAME); a `time`
curve on a still rack row (`Invalid dials: time curves need a video clip clock; the
still-image arm has no clip to sample them against - drop the time curves, or run the rack
on a MiniMax H3 video row`); a rack on a row that never engages the arm (`'dials': the rack
rides the h3Edit.ref2img Director still arm on image rows (or a MiniMax H3 video row); this
row engages neither`). POSE LAW: at the pinned schedule the arm HOLDS the source picture's
pose and composition — ask it for a LOOK, never for a new pose.

MEASURED ON THIS LIBRARY (0.4.5): the rack is admitted exactly as written — `dials` as an
ARRAY of `{dial, strength, on?}` rows with FORWARD-slash paths (`dials/golden_light.safetensors`
rides the graph; the shelf scan spells the same file with a backslash, the rack wants the
slash), the bag and the ladder never mix, `denoise` is PINNED to 1.0 on this arm, and when the
rack owns `dials` the canvas comes from the defaults sheet (measured resolved intent:
1024x768, denoise 1.0). `rtxPost` on this arm is the one combination that does not survive
the card: the row passes every wall, generates, then dies in the RTX node — `node PR
(DaSiWa_RTX_UpscalerRefiner): RuntimeError: Insufficient CUDA memory for estimated RTX
working reserve. Free GPU memory or reduce source/target resolution or enabled passes.` at
`scale: 1.5` and again at `1.25`. Put the RTX stage on the stock arm (the `i2i` Full row
renders it), or give this arm a smaller canvas before asking it for VSR.

## minimax-h3 x inpaint

**Minimal** (the tool attaches `h3Edit`; an H3 inpaint row needs it at COMPILE time even
though the door does not require it — without it the row fails at submit and the poison
guard aborts the drain)

```bash
python tools/deas_call.py still --model h3 --mode inpaint \
  --input "deas-inputs/<your-input-image>.png" \
  --input-mask "deas-masks/<your-mask>.png" \
  --denoise 0.6 --out ex-h3-inpaint-min "the drinks machine's side panel in the same light, a small brass lamp above it glowing on the wet ground"
python tools/deas_call.py gen
```

**Full** — `inpaintCrop` plus mask blur through a row file (the crop is legal here; it is
only illegal beside `rtxPost`) (`rows/h3-inpaint-full.json`):

```json
{ "model": "h3", "mode": "inpaint",
  "positivePrompt": "a brass storm lamp bolted to the wall, its glass lit from within and the bracket in shadow",
  "outputPrefix": "ex-h3-inpaint-full", "seed": 44556677,
  "inputImage": "deas-inputs/<your-input-image>.png",
  "inputMask": "deas-masks/<your-mask>.png",
  "maskBlur": 6,
  "inpaintCrop": { "x": 64, "y": 320, "width": 320, "height": 512,
                   "targetWidth": 512, "targetHeight": 768 },
  "h3Edit": { "shiftVideo": 10, "shiftAudio": 3 },
  "dials": { "width": 1024, "height": 1024, "denoise": 0.62, "steps": 8, "cfg": 1,
             "sampler": "lcm", "scheduler": "beta", "imageFormat": "webp",
             "negativePrompt": "hard seam at the mask edge" } }
```

```bash
python tools/deas_call.py queue @rows/h3-inpaint-full.json && python tools/deas_call.py gen
```

**Refused here:** `latentUpscale` (mode forbids; and the pairing wall adds its own clause —
an H3 edit WITH a mask is refused the latent pass even in a mode that allows the key),
`inputResize`, `upscaleModel`, `refine`.

## minimax-h3 x refine — there is no H3 refine pass (the mode table admits the word; the compiler refuses the shape)

`refine` is IMAGE vocabulary: the plane builds refine only on the image pipelines
(`fill_plane.rs`, `t2i`/`i2i`), and an H3 row has no refine seat at all. The mode table lets
`minimax-h3` carry the word, so these rows queue — and the compiler's own H3 law then refuses
them at submit: `MiniMax H3 edits an inputImage; custom sigmas and the refine pass are not
supported`. The queue-side pairing law says the same thing from the front: an `h3Edit` beside
`refine` answers `422 MODE_UNSUPPORTED 'h3Edit': belongs to a diffusion recipe with clipType
minimax on an inputImage, without sigmas or refine`, and the row without the bag dies at
submit (`Invalid h3Edit: {shiftVideo, shiftAudio} for the MiniMax H3 encoder, plus
{ref2img, audioVae, refmods} for a Director still`). MEASURED on 0.4.5: both specimens below
queued and then failed, and each failure counts against the poison-row guard. This is not a
gap waiting to be closed — an H3 still simply has no refine.

WHAT AN H3 STILL CAN DO INSTEAD: the post-legs on an unmasked H3 edit are `latentUpscale`
(`minimax-h3 x i2i with latentUpscale`), `faceRefine` (its own section below) and `rtxPost`
(carried by `minimax-h3 x upscale` and the still arms); a refine pass proper belongs to the
checkpoint families — see `img x refine`.

**Refusal specimen 1 — the door-legal shape** (`rows/h3-refine-min.json`; queues, dies at submit)

```json
{ "model": "h3", "mode": "refine",
  "positivePrompt": "the same alley re-rendered with harder grain and steadier ink",
  "outputPrefix": "ex-h3-refine-min",
  "inputImage": "deas-inputs/<your-input-image>.png",
  "refine": { "width": 1024, "height": 1024, "denoise": 0.2 },
  "dials": { "width": 1024, "height": 1024, "denoise": 0.3, "steps": 8, "cfg": 1,
             "sampler": "lcm", "scheduler": "beta" } }
```

**Drain 1** — the queue answer looks fine; the failure arrives at submit.

```bash
python tools/deas_call.py queue @rows/h3-refine-min.json && python tools/deas_call.py gen
```

**Refusal specimen 2 — the full block, upscale and all** (`rows/h3-refine-full.json`; same fate)

```json
{ "model": "h3", "mode": "refine",
  "positivePrompt": "the same alley re-rendered: harder grain, steadier ink, no halftone shift",
  "outputPrefix": "ex-h3-refine-full", "seed": 123123123, "imageCompression": 3,
  "inputImage": "deas-inputs/<your-input-image>.png",
  "refine": { "width": 1152, "height": 1152, "denoise": 0.22,
              "upscaleModel": "2x-AnimeSharpV4_RCAN.safetensors" },
  "loras": [ { "name": "Minimax\\VBVR_H3_attn_only.safetensors", "strength": 0.25 } ],
  "dials": { "width": 1152, "height": 1152, "denoise": 0.35, "steps": 8, "cfg": 1,
             "sampler": "lcm", "scheduler": "beta", "imageFormat": "webp",
             "negativePrompt": "banding, smeared keylines" } }
```

**Drain 2** — same submit wall, one poison-row charge.

```bash
python tools/deas_call.py queue @rows/h3-refine-full.json && python tools/deas_call.py gen
```

**Refused here (measured):** `h3Edit` beside `refine` (the pairing sentence quoted above), and
the no-`h3Edit` row at submit (the H3 law sentence quoted above) — that is the whole story on
H3 `refine`. Adjacent refusals on the way: `sigmas` paired against `refine.sigmas`
(`refine.sigmas` is `present exactly when the first pass carries sigmas`),
`latentUpscale`/`upscaleModel` as top-level keys (mode forbids),
`inputMask`/`maskBlur`/`inpaintCrop`, `rtxPost` by the leg wall (`refine`), and
`refine.tiled` on H3 answers the temporal-latent sentence.

## minimax-h3 x upscale

**DENOISE LAW:** as on the `i2i` arm, `upscale` REQUIRES a `denoise` — these rows carry it in
`dials` (0.05 / 0.08), and the only arm that pins it is `h3Edit.ref2img: true`, which cannot be
an `upscale` row at all. Omit it from both seats and the door answers `mode 'upscale' cannot run
without 'denoise'; supply it in the request (denoise may come from the defaults sheet)`.

**Minimal** (`rows/h3-upscale-min.json`)

```json
{ "model": "h3", "mode": "upscale",
  "positivePrompt": "the same alley upscaled, woodcut edges clean",
  "outputPrefix": "ex-h3-upscale-min",
  "inputImage": "deas-inputs/<your-input-image>.png",
  "h3Edit": { "shiftVideo": 10, "shiftAudio": 3 },
  "upscaleModel": "RealESRGAN_x4plus.pth",
  "inputResize": { "width": 1536, "height": 1536, "crop": "center" },
  "dials": { "width": 1536, "height": 1536, "denoise": 0.05 } }
```

```bash
python tools/deas_call.py queue @rows/h3-upscale-min.json && python tools/deas_call.py gen
```

**Full** — pad law, encode dial, ladder, LoRA (`rows/h3-upscale-full.json`)

```json
{ "model": "h3", "mode": "upscale",
  "positivePrompt": "the same alley upscaled: crisp cuts, flat colour steady, no invented grain",
  "outputPrefix": "ex-h3-upscale-full", "seed": 60606060, "imageCompression": 2,
  "inputImage": "deas-inputs/<your-input-image>.png",
  "h3Edit": { "shiftVideo": 10, "shiftAudio": 3 },
  "upscaleModel": "RealESRGAN_x4plus.pth",
  "inputResize": { "width": 1536, "height": 1536, "crop": "center" },
  "loras": [ { "name": "Minimax\\VBVR_H3_attn_only.safetensors", "strength": 0.2 } ],
  "dials": { "width": 1536, "height": 1536, "denoise": 0.08, "steps": 8, "cfg": 1,
             "sampler": "lcm", "scheduler": "beta", "imageFormat": "webp" } }
```

```bash
python tools/deas_call.py queue @rows/h3-upscale-full.json && python tools/deas_call.py gen
```

**Note (measured):** the tool's `still` attaches `h3Edit` on `i2i`/`inpaint` only, so an H3
`upscale` row written through the flags arrives without the bag and dies at submit; named in
the row file, as above, the same row passes the queue (`extras` echo `h3Edit`,
`inputResize`, `upscaleModel`) and renders. `refine` has no such fix — H3 has no refine pass
at all; see the section above.

## faceRefine on minimax-h3 x i2i (needs a SAM checkpoint on your shelf)

**Minimal** — the block on an unmasked H3 edit (`rows/h3-face-min.json`):

```json
{ "model": "h3", "mode": "i2i",
  "positivePrompt": "the same face, detail recovered, hair and ear texture intact",
  "outputPrefix": "ex-h3-face-min",
  "inputImage": "deas-inputs/<your-input-image>.png",
  "h3Edit": { "shiftVideo": 10, "shiftAudio": 3 },
  "faceRefine": { "samCheckpoint": "SAM3/sam3.1_multiplex_fp16.safetensors", "prompt": "face", "threshold": 0.3,
                  "maxObjects": 8, "detectInterval": 1, "denoise": 0.35,
                  "cropFactor": 2.0, "feather": 24 },
  "dials": { "width": 1024, "height": 1024, "denoise": 0.6 } }
```

```bash
python tools/deas_call.py queue @rows/h3-face-min.json && python tools/deas_call.py gen
```

**Full** — the whole 11-key block, and the RTX stage after it (`rows/h3-face-full.json`;
with `faceRefine` present the order is face pass then RTX, and the `_original` leaf stays
the pre-post frame):

```json
{ "model": "h3", "mode": "i2i",
  "positivePrompt": "the same face, detail recovered: catchlight in the eyes, clean eyelash lines, ear tips kept",
  "outputPrefix": "ex-h3-face-full", "seed": 51505150, "imageCompression": 2,
  "inputImage": "deas-inputs/<your-input-image>.png",
  "h3Edit": { "shiftVideo": 10, "shiftAudio": 3 },
  "faceRefine": { "samCheckpoint": "SAM3/sam3.1_multiplex_fp16.safetensors", "prompt": "face", "threshold": 0.32,
                  "maxObjects": 12, "detectInterval": 1, "denoise": 0.4, "cropFactor": 2.2,
                  "feather": 32, "sceneThreshold": 0.45, "minFace": 96, "subjects": "primary" },
  "rtxPost": { "denoise": "High", "upscale": { "mode": "VSR", "quality": "Ultra", "scale": 1.5 } },
  "dials": { "width": 1024, "height": 1024, "denoise": 0.6, "steps": 8, "cfg": 1,
             "sampler": "lcm", "scheduler": "beta", "imageFormat": "webp" } }
```

```bash
python tools/deas_call.py queue @rows/h3-face-full.json && python tools/deas_call.py gen
```

**The law:** `faceRefine` runs on an UNMASKED MiniMax H3 edit on `minimax-h3` — on any other
family, or beside a mask, `'faceRefine': needs an unmasked MiniMax H3 edit on the
minimax-h3 family`; on a family with no face pass at all `'faceRefine' runs on MiniMax H3;
family '<f>' has no face pass`; on `t2i` the mode table refuses the key outright. The queue
grammar-checks the block but does NOT shelf-check `samCheckpoint`, and `samCheckpoint` sits in
a `CheckpointLoaderSimple` seat — so the name must be a **`checkpoints/`-relative path in the
loader's own form**, subfolder and extension included (`"SAM3/sam3.1_multiplex_fp16.safetensors"`,
backslash separators on Windows). A name that resolves to nothing is a PREPARE failure, not a
queue failure: `Diagnostic checkpoints are not available on this backend: sam3.pt` (measured
with the old placeholder spelling). MEASURED on the tested library: there is no SAM checkpoint
anywhere on the shelf — `sams/` is empty and `checkpoints/` holds only `AceV1Flash`,
`Illustrious` and `yue2 3B` — so the two rows above are SHELF-blocked, not shape-blocked; put a
SAM checkpoint under `checkpoints/` and they run as written. On H3 **video** rows the only wall
is the family wall (HyperFlow included), no mask law.

## minimax-h3 x ref2va — video from references (the flagship)

MEASURED on this library: a `time` curve and the TILED latent upscale do not share a row —
`Invalid dials: time curves cannot run with the tiled latent upscale (it samples the
generation model on chunks with their own clip clock); use rows without a time curve` (the
same home refuses them beside `faceRefine` and beside an `h3.transition` window). The row
below therefore carries the curves and no `latentUpscale`; the tiled leg is shown in the
`i2i` sections.

**Minimal** — the `film` command fills the whole `h3` block from config; one reference
satisfies the row wall (`mode ref2va needs at least one reference (images/videos/audio, or
pictureN/videoN/audioN aliases) or a refmods bag`):

```bash
python tools/deas_call.py film --model h3 --frames 22 --fps 24 --width 512 --height 512 \
  --input "deas-inputs/<your-input-image>.png" \
  --out ex-h3-ref2va-min "the girl turns her head toward the camera and the neon flickers once"
python tools/deas_call.py gen
```

**Full** — the Dial Rack with a keys curve, a RefMod bag, a trimmed voice reference, the
video post stages, the encode block and a fast preview (`rows/h3-ref2va-full.json`; trim
seconds ride 2-15 s after the cut — `REF2VA clips must last 2-15 seconds`):

```json
{ "model": "h3", "family": "minimax-h3", "mode": "ref2va",
  "positivePrompt": "cinematic film shot, the girl in the neon alley takes one step forward, the drinks-machine light rippling on the wet ground",
  "outputPrefix": "ex-h3-ref2va-full", "seed": 20261213, "frames": 39, "frameRate": 24,
  "images": [ "deas-inputs/<your-input-image>.png" ],
  "audio": [ { "file": "deas-inputs/<your-audio-reference>.mp3",
               "trimStart": 1.0, "trimEnd": 9.0 } ],
  "refmods": [ { "slot": 1, "name": "docG2-keeper", "strength": 1.0,
                 "description": "keeper identity" } ],
  "dials": [ { "dial": "dials/golden_light.safetensors", "strength": 2.0 },
             { "dial": "dials/sword_swing_zoom_v2.safetensors", "strength": 1.5,
               "time": { "type": "keys", "unit": "seconds", "interp": "linear",
                         "points": [ [0.0, 0.0], [1.2, 1.5], [1.6, 1.5], [2.4, 0.0] ] } } ],
  "loras": [ { "name": "Minimax\\H3_VBVR_Pro_attn_only.safetensors", "strength": 0.25 } ],
  "videoPost": { "upscaleModel": "RealESRGAN_x4plus.pth",
                 "rtx": { "denoise": "High", "deblur": "Medium" },
                 "useMmap": true },
  "output": { "codec": "Auto", "container": "Auto", "bitDepth": "Auto", "quality": 19,
              "audioCodec": "Auto", "audioBitrate": "192k",
              "saveFirstFrame": false, "saveLastFrame": false },
  "enhancedPreview": { "model": "taeh3.safetensors", "decoder": "tiny" },
  "h3": { "audioVae": "Minimax\\minimax_h3_audio_vae_fp32.safetensors",
          "shiftVideo": 10, "shiftAudio": 3, "inputScaling": "Fill and crop" } }
```

```bash
python tools/deas_call.py queue @rows/h3-ref2va-full.json && python tools/deas_call.py gen
```

A rack row carries no ladder OBJECT: width/height/steps/cfg come from the defaults sheet and
the family (`docs §5.4`). A rack file the shelf does not hold answers `MODEL_MISSING` naming
the row, the file and `<models root>/loras/dials/<file>` — before the card is bought. A
bundle the engine does not have answers `REFMOD_MISSING` naming the folder and both
spellings.

## minimax-h3 x t2v

**Minimal** (`rows/h3-t2v-min.json` — `h3.mode` is required on `t2v`):

```json
{ "model": "h3", "family": "minimax-h3", "mode": "t2v",
  "positivePrompt": "a paper lantern drifting over a quiet harbour at dusk, single slow camera",
  "outputPrefix": "ex-h3-t2v-min", "frames": 22, "frameRate": 24,
  "dials": { "width": 512, "height": 512, "steps": 8, "cfg": 1, "sampler": "lcm", "scheduler": "beta" },
  "h3": { "mode": "T2VA", "audioVae": "Minimax\\minimax_h3_audio_vae_fp32.safetensors",
          "shiftVideo": 10, "shiftAudio": 3 } }
```

```bash
python tools/deas_call.py queue @rows/h3-t2v-min.json && python tools/deas_call.py gen
```

**Full** — LoRA bag, the latent upscale, a video post stage, the encode block, the fast
preview (`rows/h3-t2v-full.json`):

```json
{ "model": "h3", "family": "minimax-h3", "mode": "t2v",
  "positivePrompt": "a paper lantern drifting over a quiet harbour at dusk, one slow push-in, water rippling",
  "outputPrefix": "ex-h3-t2v-full", "seed": 777001, "frames": 39, "frameRate": 24,
  "loras": [ { "name": "Minimax\\DaSiWa-MMH3-Motion-Combat-Reasoning_r128.safetensors",
               "strength": 0.4 } ],
  "latentUpscale": { "model": "minimax_h3_latent_upscaler_3d_conv_v1_bf16.safetensors",
                     "scale": 2, "steps": 8, "denoise": 0.5 },
  "videoPost": { "rtx": { "denoise": "High", "upscale": { "mode": "VSR", "quality": "Ultra", "scale": 1.5 } },
                 "derope": { "preset": "balanced", "inject": 0.48 } },
  "output": { "codec": "Auto", "container": "Auto", "bitDepth": "Auto", "quality": 18,
              "audioCodec": "Auto", "audioBitrate": "192k",
              "saveFirstFrame": true, "saveLastFrame": false },
  "enhancedPreview": { "model": "taeh3.safetensors", "decoder": "tiny" },
  "dials": { "width": 512, "height": 512, "steps": 8, "cfg": 1, "sampler": "lcm",
             "scheduler": "beta", "negativePrompt": "morphing hands, warped horizon" },
  "h3": { "mode": "T2VA", "audioVae": "Minimax\\minimax_h3_audio_vae_fp32.safetensors",
          "shiftVideo": 10, "shiftAudio": 3 } }
```

```bash
python tools/deas_call.py queue @rows/h3-t2v-full.json && python tools/deas_call.py gen
```

MEASURED: `imageCompression` (even written `null`) is refused on a video row AT THE QUEUE —
`'imageCompression' is not an intent key the 't2v' door accepts; the closed set is the video
recipe's optional keys dials, streamDecode, faceRefine, enhancedPreview, latentUpscale,
videoPost, sourceVideo, output, loras, options, firstFrame, lastFrame, chunks, audioEnhance,
the slots [...], the control keys seed/frames/frameRate, the reference arrays
images/videos/audio, the 'refmods' bag and the 'h3' block`. The encode seat on a video row is
`output.quality` (or the sheet's `videoCompression`).`

**Refused here:** `rtxPost` (`'rtxPost' is not an intent key the 't2v' door accepts; the
closed set is the video recipe's optional keys dials, streamDecode, faceRefine,
enhancedPreview, latentUpscale, videoPost, sourceVideo, output, loras, options, firstFrame,
lastFrame, chunks, audioEnhance, …`) — the video seat is `videoPost.rtx`; `images`/`pictureN`
on T2VA (`T2VA carries no image references; drop images/pictureN or run I2VA/L2VA/FL2VA`);
a `videos` or `audio` lane in any H3 mode but `ref2va` (`the 'videos' lane belongs to mode
ref2va only on the MiniMax H3 families (stock: the REF2VA media bag is their only reader);
mode 't2v' drops them - use mode ref2va or remove the lane`); `sourceVideo`
(`'sourceVideo' is a top-level LTX input; family 'minimax-h3' has no source-video leg`);
`streamDecode` without the H3 latent pass; off-grid `frames`; a missing `h3.mode`
(`'h3.mode' is required for this family: T2VA|I2VA|L2VA|FL2VA (REF2VA runs under mode
ref2va)`).

## minimax-h3 x i2v

**Minimal** (`rows/h3-i2v-min.json` — I2VA takes ONE picture, slot 0):

```json
{ "model": "h3", "family": "minimax-h3", "mode": "i2v",
  "positivePrompt": "the girl in the alley reaches for the machine and its light brightens on her sleeves",
  "outputPrefix": "ex-h3-i2v-min", "frames": 22, "frameRate": 24,
  "images": [ "deas-inputs/<your-input-image>.png" ],
  "dials": { "width": 1024, "height": 1024, "steps": 8, "cfg": 1, "sampler": "lcm", "scheduler": "beta" },
  "h3": { "mode": "I2VA", "audioVae": "Minimax\\minimax_h3_audio_vae_fp32.safetensors",
          "shiftVideo": 10, "shiftAudio": 3 } }
```

```bash
python tools/deas_call.py queue @rows/h3-i2v-min.json && python tools/deas_call.py gen
```

**Full** — the same seats as the t2v Full, on the I2VA slot law
(`rows/h3-i2v-full.json`):

```json
{ "model": "h3", "family": "minimax-h3", "mode": "i2v",
  "positivePrompt": "the girl takes a drink from the tray, the neon hums, the camera holds steady on her face",
  "outputPrefix": "ex-h3-i2v-full", "seed": 909090, "frames": 39, "frameRate": 24,
  "images": [ "deas-inputs/<your-input-image>.png" ],
  "loras": [ { "name": "Minimax\\h3_Better_NSFW_Motion_V1.safetensors", "strength": 0.3 } ],
  "latentUpscale": { "model": "minimax_h3_latent_upscaler_3d_conv_v1_bf16.safetensors",
                     "scale": 2, "steps": 8, "denoise": 0.5 },
  "videoPost": { "upscaleModel": "RealESRGAN_x4plus.pth", "rtx": { "deblur": "High" },
                 "frameGeneration": { "engine": "rtx", "multiplier": 2, "mode": "MEDIUM" } },
  "output": { "codec": "Auto", "container": "Auto", "bitDepth": "Auto", "quality": 19,
              "audioCodec": "Auto", "audioBitrate": "192k",
              "saveFirstFrame": false, "saveLastFrame": true },
  "dials": { "width": 512, "height": 512, "steps": 8, "cfg": 1, "sampler": "lcm",
             "scheduler": "beta", "negativePrompt": "flicker, warped rail" },
  "h3": { "mode": "I2VA", "audioVae": "Minimax\\minimax_h3_audio_vae_fp32.safetensors",
          "shiftVideo": 10, "shiftAudio": 3 } }
```

```bash
python tools/deas_call.py queue @rows/h3-i2v-full.json && python tools/deas_call.py gen
```

**Refused here:** a second `images` entry (`mode I2VA carries at most 1 image reference(s)
(the Director slot law)` — slots: T2VA none, I2VA slot 0, L2VA slot 1, FL2VA slots 0 and 1).

## minimax-h3 x v2v (L2VA — one `images` entry, never the `videos` lane)

**Minimal** (`rows/h3-v2v-min.json`)

```json
{ "model": "h3", "family": "minimax-h3", "mode": "v2v",
  "positivePrompt": "the same alley at a slower hour, the neon pulsing once",
  "outputPrefix": "ex-h3-v2v-min", "frames": 22, "frameRate": 24,
  "images": [ "deas-inputs/<your-input-image>.png" ],
  "dials": { "width": 512, "height": 512, "steps": 8, "cfg": 1, "sampler": "lcm", "scheduler": "beta" },
  "h3": { "mode": "L2VA", "audioVae": "Minimax\\minimax_h3_audio_vae_fp32.safetensors",
          "shiftVideo": 10, "shiftAudio": 3 } }
```

```bash
python tools/deas_call.py queue @rows/h3-v2v-min.json && python tools/deas_call.py gen
```

**Full** — rack plus the stage plus the loop stage (`rows/h3-v2v-full.json`)

```json
{ "model": "h3", "family": "minimax-h3", "mode": "v2v",
  "positivePrompt": "the same alley with the neon pulsing twice, the girl's tail swaying once and settling",
  "outputPrefix": "ex-h3-v2v-full", "seed": 313131, "frames": 39, "frameRate": 24,
  "images": [ "deas-inputs/<your-input-image>.png" ],
  "dials": [ { "dial": "dials/pan_left.safetensors", "strength": -1.0 },
             { "dial": "dials/rainstorm.safetensors", "strength": 2.0 } ],
  "videoPost": { "rtx": { "denoise": "Medium" },
                 "loop": { "backend": "rtx", "audio": "crossfade" } },
  "output": { "codec": "Auto", "container": "Auto", "bitDepth": "Auto", "quality": 20,
              "audioCodec": "Auto", "audioBitrate": "192k",
              "saveFirstFrame": false, "saveLastFrame": false },
  "loras": [ { "name": "Minimax\\DaSiWa-MMH3-Motion-Combat-Reasoning_r128.safetensors",
               "strength": 0.3 } ],
  "h3": { "mode": "L2VA", "audioVae": "Minimax\\minimax_h3_audio_vae_fp32.safetensors",
          "shiftVideo": 10, "shiftAudio": 3 } }
```

```bash
python tools/deas_call.py queue @rows/h3-v2v-full.json && python tools/deas_call.py gen
```

**Note:** a rack row takes no ladder, so the canvas and steps on this row ride the defaults
sheet. A `videos` entry does NOT feed v2v (the L2VA target is the one `images[]` entry).

## minimax-h3 x video (the generic word — gates any of t2v / i2v / v2v)

**Minimal** (`rows/h3-video-min.json`)

```json
{ "model": "h3", "family": "minimax-h3", "mode": "video",
  "positivePrompt": "steam rising past the drinks machine in the neon alley, the camera static",
  "outputPrefix": "ex-h3-video-min", "frames": 22, "frameRate": 24,
  "dials": { "width": 512, "height": 512, "steps": 8, "cfg": 1, "sampler": "lcm", "scheduler": "beta" },
  "h3": { "mode": "T2VA", "audioVae": "Minimax\\minimax_h3_audio_vae_fp32.safetensors",
          "shiftVideo": 10, "shiftAudio": 3 } }
```

```bash
python tools/deas_call.py queue @rows/h3-video-min.json && python tools/deas_call.py gen
```

**Full** — the same seats with an I2VA reference (`rows/h3-video-full.json`):

```json
{ "model": "h3", "family": "minimax-h3", "mode": "video",
  "positivePrompt": "the girl steps back from the machine and the camera holds on the glowing sign",
  "outputPrefix": "ex-h3-video-full", "seed": 4242424, "frames": 39, "frameRate": 24,
  "images": [ "deas-inputs/<your-input-image>.png" ],
  "loras": [ { "name": "Minimax\\h3_Better_NSFW_Motion_V1.safetensors", "strength": 0.25 } ],
  "videoPost": { "rtx": { "denoise": "High" }, "diskOutput": "auto" },
  "output": { "codec": "Auto", "container": "Auto", "bitDepth": "Auto", "quality": 19,
              "audioCodec": "Auto", "audioBitrate": "192k",
              "saveFirstFrame": false, "saveLastFrame": false },
  "chunks": 2,
  "dials": { "width": 512, "height": 512, "steps": 8, "cfg": 1, "sampler": "lcm",
             "scheduler": "beta", "negativePrompt": "camera jitter" },
  "h3": { "mode": "I2VA", "audioVae": "Minimax\\minimax_h3_audio_vae_fp32.safetensors",
          "shiftVideo": 10, "shiftAudio": 3 } }
```

```bash
python tools/deas_call.py queue @rows/h3-video-full.json && python tools/deas_call.py gen
```

**Note:** the generic word admits any of the three video recipes, so the `h3.mode` word is
what decides which one runs; on `wan` it is the only way to ask for i2v (`wan` declares
`i2v` alone). `chunks` is an integer 2..=16.

## minimax-h3 continuity — a prepared clip, a chained story, and the film the cycle joins for you (MEASURED END TO END ON 0.4.6)

Continuity is a chain of two doors, not a dial: `videos/prepare` gives a clip a **sourceId**,
and `videos/story` mints one H3 video row per step where every step after the first refers to
`@story` (the previous step's clip, resolved at drain time). **The drain now assembles the film
itself** — when every story row of a batch finishes, the SAME cycle appends one model-free
`h3-join` row and its answer names the one joined film. One command, one cycle, no second door to
ride (measured on this library, both `outputMode` arms):

```bash
python tools/deas_call.py video story --session cont-1 \
  --video /path/to/your/base-clip.mp4 \
  --steps @rows/story-steps.json --base @rows/story-base.json --go
```

`--video` is the whole opening: it uploads the file (a **video** upload lands at the input ROOT as
`deas-input-<uuid>.<ext>`; an image upload lands in `deas-inputs/` — different laws), calls
`videos/prepare`, and feeds the answered `sourceId` to the story door. Pass `--source-id <64-hex>`
instead if you already prepared the clip. The two are mutually exclusive. `prepare` takes an
input-**ROOT** placement only and a `deas-inputs/…` name is refused by name:
`'<name>' is not an input-ROOT placement: this door prepares ROOT names only (the uploads law
lands videos at the input root as deas-input-<uuid>.<ext>; 'deas-inputs/' is the images
subfolder); use the placement name the upload answer reports`.

`prepare` answers the clip's identity —
`{"prepared":{"sourceId":"6a810f3f…","sha256":"2802e0a9…","seconds":5.1667,"fps":24.0,"width":512,"height":512,"hasAudio":true}}`.
The story door answers `{"ok":true,"storyId":"4f018e71-…","session":"cont-1","rows":[…]}` and its
`nextMove` states the whole contract: one `gen` drains the story and auto-joins it into ONE film.

**SESSION LAW (measured, 0.4.6):** the `session` id appears ONLY in the story door's answer
and in `GET /v1/jobs` — there is no session-list door, so keep the id the answer carries;
nothing else on the plane will hand it back.

`rows/story-steps.json` — the closed seven-key step (`seconds` 1..=15; `overlapFrames` only ever
one of `73|56|39|22|5`; `outputMode` `full|segment`; `capture` defaults true on every step but the
last, which has nothing to hand on):

```json
[ { "seconds": 4,
    "action": "she pushes off the rail and takes two steps along the pier planks",
    "prompt": "weight shifting into the walk, sandals slapping the wet planks, her shadow stretching ahead of her across the wood",
    "overlapFrames": 5, "outputMode": "segment", "capture": true },
  { "seconds": 4,
    "action": "she kneels down to the waterline and trails her fingers along the surface",
    "prompt": "kneeling at the pier edge, fingertips grazing the ripple, small rings spreading, the sun flaring through her ears",
    "overlapFrames": 5, "outputMode": "segment", "capture": false } ]
```

`rows/story-base.json` — the ordinary `ref2va` row each step is built from, with **no
`h3.continuity`**: the story door mints that per step, and hand-writing it into the base row only
fights the door (the `model` seat is an ALIAS: `--base @file` resolves it to its handle BEFORE
the POST — see the alias law at the top of this file; `--steps` and `--base` each also take
inline JSON as an alternative to `@file`):

```json
{ "model": "h3", "family": "minimax-h3", "mode": "ref2va",
  "positivePrompt": "the cat-eared girl in the white dress stands at the rail of the sunset pier, one palm flat on the wood, the harbour behind her going amber, gentle handheld camera, warm key light, fine film grain",
  "outputPrefix": "story-film", "frameRate": 24,
  "images": [ "deas-inputs/<your-start-frame>.png" ],
  "dials": { "width": 512, "height": 512, "steps": 8, "cfg": 1, "sampler": "lcm", "scheduler": "beta" },
  "h3": { "audioVae": "Minimax\\minimax_h3_audio_vae_fp32.safetensors",
          "shiftVideo": 10, "shiftAudio": 3 } }
```

**WHAT ONE CYCLE RETURNS** (measured, three-step `full` story and two-step `segment` story):
the segment rows in step order, then the join row — and the join row's `outputs` carry the film:

```
row a77e8e78 done ['story-film-00004-audio.mp4']
row 91fcc9d6 done ['story-film-00005-audio.mp4']
row 44bd206a done ['story-film-00006-audio.mp4']
row afbc7091 done ['H3_Joined_4f018e71-1e6d-4605-930f-3e418ed00a1d_2abd05f3….mp4']
```

Story clips deliver as `<outputPrefix>-NNNNN-audio.mp4`; the joined film is named after the
`filenamePrefix` the post-leg builds — `H3_Joined_<storyId>` — plus the assembler's own id.
`session <id>` reads the chain back with its parent links and `latestId`: the prepared source as
an `import_<sha>` clip, then one clip per step, each parented to the one before.

**THE AUTO-JOIN LAW** (the cycle post-leg, in `agent_api/cycle.rs`):
* it fires only when EVERY row of that story reached `done` in that drain, and only when the story
  made **two or more** clips — a one-step story gets no join row, because its single segment *is*
  the film;
* a cycle that faulted (the poison guard) or took a watchdog sever runs no join leg at all;
* the join is built with the stock join law paid BEFORE it is queued (`validate_join`), so the
  post-leg can never submit a malformed row;
* a join failure rides the JOIN row alone: the segment rows keep their `done` posture and the
  poison counters are untouched. The tool then says so plainly instead of inventing a film:
  `auto-join: no joined film in this cycle's answer - an incomplete story … re-drain, or join
  manually with 'video join' once the clips are there`;
* `--no-join` is accepted on the story command and reports honestly — there is no server-side
  switch to suppress a leg that the cycle already decided to run.

**THE CHAIN LAW the assembler enforces** (`DaSiWaH3ClipAssemble`, pack-side, measured twice on
purpose): the chain is a continuation chain in CHRONOLOGICAL parent→child order, and it must
**lead with the session's root (import) clip**. Hand it the newest clip first and it answers
`ValueError: Alternative takes or wrong order; not a continuation chain.` Leave the root out of a
`segment`-export story and it answers `ValueError: Incomplete export coverage; select the missing
prefix/segments.` The post-leg reads the session once and builds the chain that way, so both arms
join;
`video join`'s `--file` form is the **files** arm and takes INPUT-side placements only — an
output-side name queues and then dies at the assembler.

**`outputMode` decides what one step exports, and it changes the arithmetic** (measured at 512×512,
24 fps, `seconds: 4` per step):
* `full` — the step's export carries the whole timeline so far, so the last clip already contains
  the story; the joined film matched it exactly (3 steps → 430 frames / 17.92 s, and every sampled
  frame of the film sat within re-encode noise of the last clip: mean absolute pixel difference
  0.75-1.4). A `full` story's step still EXTENDS the chain by ~102 frames (4.25 s), so `seconds` is
  not a literal frame count.
* `segment` — the step exports only its own span: two `seconds: 4` steps gave 102 frames (4.25 s)
  each, and the joined film was the root clip plus both segments, `124 + 102 + 102 = 328` frames /
  13.67 s. `overlapFrames` blends the seam; it does not trim frames away.
* Seam, measured rather than eyeballed: frame-to-frame mean absolute difference across the joined
  `segment` film (median 3.4, whole-film max 7.7) at the two joins (5.2-6.5) sits inside the
  film's own motion range — no jump cut at the seam. A reader looked at frames of both films and
  found the beats in the requested order, the same subject/wardrobe/location throughout, and both
  films deliverable.

**Refused here:** a `deas-inputs/…` placement on `prepare` (quote above); an output-side name on
`join --file`; `overlapFrames` outside `73|56|39|22|5`; a `sourceId` that was never prepared (the
door wants the 64-hex id `prepare` handed back); hand-written `h3.continuity` in the base row; and
the two chain refusals quoted above. `undo <row>` cancels a story row while it is still queued;
once the cycle has it, it runs.

## minimax-h3 x dialmake — create a dial (the row form)

LAW: a dial make is a **queue row** (`mode:"dialmake"`), never a direct backend post — the
maker loads the full H3 text encoder, so it only ever runs inside the cycle's unload leg.
The tool's `dialmake` command queues the row and never drains it.

**Minimal** — `subjects` is REQUIRED and non-blank at the door; `pairs` is one `A ||| B`
line per dial axis, `A` the NEGATIVE pole, `B` the POSITIVE pole (the vector is B−A):

```bash
python tools/deas_call.py dialmake --name "calm gaze" \
  --pairs @rows/pairs-min.txt \
  --subjects "one face, front view"
python tools/deas_call.py gen
```

`rows/pairs-min.txt`:

```
a tense, tight face ||| a calm, relaxed face
```

**Full** — every optional key except `folder` (see the folder law below), a multi-pair file
with comments, and an explicit H3-stack model in the BACKEND'S OWN COMBO FORM (backslashes on
Windows; a forward-slash spelling is refused by the loader):

```bash
python tools/deas_call.py dialmake --name "storm light v3" \
  --pairs @rows/pairs-full.txt \
  --subjects @rows/subjects-full.txt \
  --model "Minimax\\dasiwa_minimax_h3_ref2va_v5xs_pruned_graviton_turbo_int8_row-wise_convrot_runtime_mixed.safetensors" \
  --inject "post_refiner (hook)" --debias --nuisance-dims 4
python tools/deas_call.py gen
```

`rows/pairs-full.txt` (one axis per line, unwanted LEFT, wanted RIGHT; `#` starts a comment
and the whole file rides as ONE string, verbatim):

```
flat grey overcast light ||| low golden light with long shadows
a still, locked-off camera ||| a fast sweeping camera move
```

`rows/subjects-full.txt`:

```
one face, front view
one face, three-quarter view
```

**The folder law (measured):** `folder` is the SAVE FOLDER and it is pinned — send the
engine's library root combo or send nothing. The refusal quotes YOUR box's own library root
(the folder name is box-specific — read it from the door's answer on your machine). Anything
else is refused AT THE QUEUE, before a single second of cycle is spent: `Invalid dial make:
 folder 'dials' is
not the pinned save folder 'Comfy Models/loras'; the dial is pinned to the models library
root, so send that folder or none`. Omitting the flag does not change where the dial lands:
the maker still writes the `dials` subfolder of that root. The maker scans the
`diffusion_models` and `unet` shelves for the model seat.

Then `python tools/deas_call.py dial status <rowId>` (the id the create answer carries)
reads `queued -> running -> done`, and a saved `done` names the file:
`"dial": "dials/storm_light_v3.safetensors"`. MEASURED on this library (0.4.5): the minimal
pair above trained and saved — `calm gaze` became `dials/calm_gaze.safetensors` under the
models root, about twenty minutes of cycle for one pair and one subject; the FULL command
above (no `--folder`) trained and saved `storm_light_v3.safetensors` (11,616 bytes) in about
two minutes for two pairs and two subjects. Re-check the shelf before calling a miss: the
cycle's own stability leg reported `output 'dials/storm_light_v3.safetensors' … is not on
disk … a row's outputs descriptor is not filesystem authority` for a file that WAS sitting on
the shelf a beat later — the maker writes the file slightly after the row flips to `done`.
An empty `--name` computes WITHOUT saving (`saved:false`, no `dial` key). The shelf list
`GET /v1/models?q=dials` is startup-cached — a dial made a minute ago is invisible there
until the operator door `POST /v1/models/refresh` republishes the shelf, while the rack-row
file check stats the disk per request.

`pairs` and `subjects` are LITERAL text: the maker takes the subject list as its own lines and
there is no `{subject}` substitution anywhere in the request grammar, so a pair that carries
the brace fails in the drain with no API-side detail (the queue row says only `failed`;
`GET /v1/history` says `The backend rejected or failed this attempt; see its session
diagnostics`) — bisect a maker row in the DEAS studio, not over the wire.

**Refused here:** a missing or blank `subjects` — `Invalid dial make: subjects is required
as a non-blank string - the maker node validates it, so a missing or blank subjects row
would spend the whole cycle and die at backend validation`; an unknown key —
`Invalid dial make: unknown field(s) […]; the closed set is model, pairs, name, subjects,
inject, debias, nuisance_dims, folder`; an empty `folder` (`bodyInvalid`); any other family
(`mode 'dialmake' is the MiniMax H3 dial-creation row: family '<f>' cannot run it (…)`); and
`turbo`, `dials`, the slots and a prompt — the row's closed grammar refuses them. A dial
create is also refused while a cycle is live (`CYCLE_IN_FLIGHT`) — at the door, not at the
queue.

## minimax-h3 x refmod — export an identity bundle

**Minimal** — the tool's door form (this one does NOT need a cycle; it trains while other
rows wait):

```bash
python tools/deas_call.py refmod create --name "storm-keeper-v1" \
  --images @rows/keeper-images.json
```

Rehearse first: `refmod create --dry-run` prints the exact body it would POST (plus the wall
notes) and posts nothing.

Then `python tools/deas_call.py refmod status <refmodId>` (the id the create answer carries)
reads the export: the answer is `{"ok":true,"refmod":{"state":"queued|running|done|failed+error|cancelled|missing",
"error":null}}` — the closed state set is `queued|running|done|failed+error|cancelled|missing`,
the field is `refmod.state`, not a top-level `status`, and a failed export names the cause there
(a bad placement reads `"media file does not exist: <name>"`).

Cancel with `python tools/deas_call.py refmod cancel <refmodId>`; the answer is closed to
`{"cancelled":"running"|"queued"|"none"}` — `running` cancels an export in flight, `queued`
pulls a not-yet-started one, `none` means there was nothing to cancel.

`rows/keeper-images.json` is an array of placement names, one per reference sheet:

```json
[ "deas-inputs/<placement-1>.png", "deas-inputs/<placement-2>.png",
  "deas-inputs/<placement-3>.png" ]
```

**Full** — description, concept type, the two companion models, and the reference lanes
through the row form (`rows/h3-refmod-full.json`; the export row's closed set is
`name, description, conceptType, vae, audioVae, images, videos, audio, refmods`):

```json
{ "mode": "refmod", "name": "storm-keeper-v2",
  "description": "weathered lighthouse keeper, oilskin coat, grey beard",
  "conceptType": "identity",
  "vae": "Minimax\\minimax_h3_video_vae_fp16.safetensors",
  "audioVae": "Minimax\\minimax_h3_audio_vae_fp32.safetensors",
  "images": [ "deas-inputs/<your-input-image>.png" ],
  "audio": [ "deas-inputs/<your-audio-reference>.mp3" ] }
```

```bash
python tools/deas_call.py queue @rows/h3-refmod-full.json && python tools/deas_call.py gen
```

Use the bundle afterwards by its BARE library name (`docG2-keeper`) or its file spelling
(`docG2-keeper.safetensors`) — both reach the same bundle; either spelling must exist on
disk or the row answers `REFMOD_MISSING` (422) at the queue.

**Refused here:** `model`, the slots, `seed`, `frames`, `dials` and the family blocks —
`'<k>' is not an intent key the 'refmod' door accepts; the closed set is the export scalars
name/description/conceptType/vae/audioVae, the reference arrays images/videos/audio and the
'refmods' bag — this mode runs no render ladder, so model, the slots […], seed, frames,
dials and the family blocks are all refused`; and any family but minimax-h3 —
`mode 'refmod' is the MiniMax H3 RefMod export row: family '<f>' cannot run it (the stock
export verbs are the minimax-h3 natives; no export arm is proven for any other family —
hyperflow included)`; a `conceptType` outside the five words — `conceptType must be one of
generic|identity|style|motion|audio` (measured: `person` is not one of them). MEASURED: the
minimal door form exports in seconds and the bundle lands in `<models root>/refmods/` (a
3-sheet identity set wrote a 126 KB `.safetensors`); the status door answers `refmod.state`. A row can report `done` a beat
before its bundle appears, and the cycle's stability leg then prints `output
'refmods/<name>.safetensors' … is not on disk … a row's outputs descriptor is not filesystem
authority` — re-read the shelf before believing it. LIFECYCLE LAW: there is NO list door and
NO delete door — `refmod list` is refused, and `DELETE
/v1/refmods/<name>` answers `ROUTE_NOT_FOUND … is a registered path served by GET; DELETE is
not one of its methods`; an unreferenced bundle is retired BY HAND on the shelf (the
operator's own file operation), and the creation answer's promptId is the only way in.
**NAME-COLLISION WALL (measured 0.4.6):** a bundle name that already sits on the shelf is refused
at the WRITE leg of the export, not at the door — the answer you get is the row's own error naming
the rename:
`[WinError 183] Cannot create a file when that file already exists: '<models root>/refmods/.<random>.tmp' -> '<models root>/refmods/<name>.safetensors'`,
and the drain then reports `JOB_UNKNOWN … 1 live RefMod export(s) submitted by this process are not
correlated to any agent row` with `nextMove` pointing at `POST /v1/refmods/{id}/cancel`. Pick a
fresh name (measured: a fresh `pr9-keeper-v9` trained over 3 image references and answered
`state:"done"` with `counts {image:3}` while the collided name died above) or cancel the stranded
export — cancelling is not a deletion, and no door deletes a bundle.

## yue2 x music

MEASURED: both music sub-blocks are closed AND complete — every key of the set must be
present, and the door names the first one it misses. `generation` is `{temperature, topP,
topK, repetitionPenalty, cfgScale}` (omit one: `generation.repetitionPenalty must be a
finite number (0.01..10)`); `abc` is `{maxTokens, temperature, topP, topK, repetitionPenalty,
penaltyWindow}` (a stray key: `'abc' carries an unknown key; the stock abc block is
{maxTokens, temperature, topP, topK, repetitionPenalty, penaltyWindow}`). `topK`, `maxTokens`
and `penaltyWindow` must be written as INTEGERS — the stock field is a `u64` and the door
refuses a fraction (`Invalid generation.topK: an integer is required`). On the flash arm the
same word `abc` is a BOOLEAN toggle, not a block.

**Minimal** (`rows/yue2-music-min.json` — the prompt slot is the conditioning text; an
absent `lyrics` is the instrumental posture the compiler accepts, and planning floors to
`off`):

```json
{ "model": "yue2", "family": "yue2", "mode": "music",
  "positivePrompt": "a slow 6/8 folk ballad, fingerpicked nylon guitar, low male voice, room reverb",
  "outputPrefix": "ex-yue2-music-min" }
```

```bash
python tools/deas_call.py queue @rows/yue2-music-min.json && python tools/deas_call.py gen
```

**Full** — real lyrics, a duration, the planning word with its required `abc{}` block, the
generation sub-dials and the ladder (`rows/yue2-music-full.json`):

```json
{ "model": "yue2", "family": "yue2", "mode": "music",
  "positivePrompt": "a slow 6/8 folk ballad, fingerpicked nylon guitar, low male voice, room reverb",
  "outputPrefix": "ex-yue2-music-full", "seed": 24680,
  "style": "slow 6/8 folk ballad, fingerpicked nylon guitar, low close-mic male voice",
  "lyrics": "[verse]\nthe lamp keeps watch while the town is asleep\n[chorus]\nand the tide takes back what the morning gives",
  "planning": "full",
  "abc": { "maxTokens": 2048, "temperature": 1.0, "topP": 0.9, "topK": 100,
           "repetitionPenalty": 1.05, "penaltyWindow": 256 },
  "maxDuration": 24,
  "generation": { "temperature": 1.0, "topP": 0.9, "topK": 100,
                  "repetitionPenalty": 1.05, "cfgScale": 1.0 },
  "dials": { "steps": 32, "cfg": 1, "sampler": "dpm_2", "scheduler": "sgm_uniform" } }
```

```bash
python tools/deas_call.py queue @rows/yue2-music-full.json && python tools/deas_call.py gen
```

**Refused here:** `loras` — `family 'yue2' carries no LoRAs on a music recipe: the stock
music Intent is deny_unknown_fields with no loras field, so --lora has nothing to fold
into`; an `images` or `videos` reference — `the music recipe has no image or video lane:
only an audio reference (audio[]/audioN) reaches an intent field, as the cover row's
sourceAudio`; `planning:"full"` without an `abc` block — `planning 'full' demands an 'abc'
block (the stock combination law); this door never seeds it`; `abc` beside
`planning:"off"`; a key from another arm — `'<k>' is not an intent key the 'music' door
accepts; the closed set is the music recipe's optional keys abc, sourceAudio, audioEncoder,
the slots […], the control keys seed/style/lyrics/planning/maxDuration/generation and the
reference arrays images/videos/audio`. A dial sent beside `dials` answers the usual
`'…' is a dial; send it in the dials block, not beside it`.

## yue2 x t2m — including the cover row

**Minimal** (`rows/yue2-t2m-min.json`)

```json
{ "model": "yue2", "family": "yue2", "mode": "t2m",
  "positivePrompt": "an instrumental post-rock swell, two clean guitars, no vocal",
  "outputPrefix": "ex-yue2-t2m-min" }
```

```bash
python tools/deas_call.py queue @rows/yue2-t2m-min.json && python tools/deas_call.py gen
```

**Full** — the COVER row: `cover` is not a door word, it is reached by SENDING an audio
reference, and then `audioEncoder` is mandatory and `abc` is forbidden
(`rows/yue2-t2m-full.json`):

```json
{ "model": "yue2", "family": "yue2", "mode": "t2m",
  "positivePrompt": "the same song re-played as a sparse piano-and-cello arrangement",
  "outputPrefix": "ex-yue2-t2m-full", "seed": 13579,
  "audio": [ "deas-inputs/<your-audio-reference>.wav" ],
  "audioEncoder": "sheetsage2_bf16.safetensors",
  "planning": "melody",
  "lyrics": "[verse]\nthe lamp keeps watch while the town is asleep",
  "maxDuration": 20,
  "style": "sparse piano and cello arrangement, close-mic, no drums",
  "dials": { "steps": 32, "cfg": 1, "sampler": "dpm_2", "scheduler": "sgm_uniform" } }
```

```bash
python tools/deas_call.py queue @rows/yue2-t2m-full.json && python tools/deas_call.py gen
```

**Refused here:** a cover without the encoder — `a cover needs 'audioEncoder': the stock
AudioEncoderLoader name that transcribes sourceAudio into a melody`; a cover with planning
other than `melody` — `an audio reference runs the stock cover row: mode cover with planning
melody; the request says planning '<word>'`; `sourceAudio` or `audioEncoder` with no audio
reference — `'audioEncoder' belongs to the cover row: without an audio reference there is
nothing to encode`; more than one audio reference.

# PART 3 — families with no model on the tested library (shapes, not renders)

Every row below is **UNTESTED (no model)** — **door-unverified as well as
render-unverified**: the grammar is read from the same
`MODE_SPECS` / compile arms as everything above, but the tested library holds no file of
that family, so the example could not be rendered, and the `--dry-run` wall proves the SHAPE
only — no door on a shelf that holds no model for the family has ever accepted one of these
rows. Put your own handle or alias in the
`model` slot — the specimens ship it as `null`, because a placeholder string is a hard
refusal under the alias law (§MODEL SEATS ARE ALIASES).

## minimax-h3-hyperflow x t2v / i2v / ref2va / video

**Minimal** — HyperFlow Flash runs the same H3 video rows; `audioVae` and both shifts stay
required, and the rack is legal on it:

```json
{ "model": null, "family": "minimax-h3-hyperflow",
  "mode": "t2v", "positivePrompt": "a dusty road unspooling under a low sun, one steady tracking shot",
  "outputPrefix": "ex-hf-t2v-min", "frames": 22, "frameRate": 24,
  "dials": { "width": 1024, "height": 768, "steps": 6, "cfg": 1, "sampler": "euler", "scheduler": "simple" },
  "h3": { "mode": "T2VA", "audioVae": "Minimax\\minimax_h3_audio_vae_fp32.safetensors",
          "shiftVideo": 10, "shiftAudio": 3 } }
```

```bash
python tools/deas_call.py queue @rows/hf-t2v-min.json && python tools/deas_call.py gen
```

**Full** — rack + LoRA + encode block + preview (`rows/hf-t2v-full.json`):

```json
{ "model": null, "family": "minimax-h3-hyperflow",
  "mode": "t2v", "positivePrompt": "a dusty road unspooling under a low sun, one steady tracking shot, heat shimmer",
  "outputPrefix": "ex-hf-t2v-full", "seed": 889900, "frames": 39, "frameRate": 24,
  "loras": [ { "name": "Minimax\\minimax_h3_hyperflow_EMA600_pruned_r128_fro0995_turbo_lora.safetensors",
               "strength": 0.6 } ],
  "dials": [ { "dial": "dials/pan_left.safetensors", "strength": 1.5 },
             { "dial": "dials/golden_light.safetensors", "strength": 2.0,
               "time": { "type": "keys", "unit": "seconds",
                         "points": [ [0.0, 0.0], [1.6, 2.0] ] } } ],
  "videoPost": { "rtx": { "denoise": "High" } },
  "output": { "codec": "Auto", "container": "Auto", "bitDepth": "Auto", "quality": 19,
              "audioCodec": "Auto", "audioBitrate": "192k",
              "saveFirstFrame": false, "saveLastFrame": false },
  "enhancedPreview": { "model": "taeh3.safetensors", "decoder": "tiny" },
  "h3": { "mode": "T2VA", "audioVae": "Minimax\\minimax_h3_audio_vae_fp32.safetensors",
          "shiftVideo": 10, "shiftAudio": 3 } }
```

```bash
python tools/deas_call.py queue @rows/hf-t2v-full.json && python tools/deas_call.py gen
```

**Refused here:** every image mode — `family 'minimax-h3-hyperflow' declares no image
pipeline ([t2v,i2v,ref2v]); it exists only as a video recipe`; `v2v` (no `v2v` pipeline);
`refmod`/`dialmake` (minimax-h3 only); video or audio references on `ref2va` — `family
'minimax-h3-hyperflow': HyperFlow Flash GGUF accepts image references only (the stock
compiler's law); the request carries video or audio references`. `refine.tiled` also
answers the temporal-latent sentence.

## minimax-h3-image x t2i / refine

**Minimal** (`rows/h3img-t2i-min.json`):

```json
{ "model": null, "family": "minimax-h3-image",
  "mode": "t2i", "positivePrompt": "a harbour master's desk under a single bare bulb",
  "outputPrefix": "ex-h3img-t2i-min",
  "dials": { "width": 1024, "height": 768, "steps": 6, "cfg": 1, "sampler": "euler", "scheduler": "simple" } }
```

```bash
python tools/deas_call.py queue @rows/h3img-t2i-min.json && python tools/deas_call.py gen
```

**Full** (`rows/h3img-refine-full.json` — this family declares `t2i` only, so `refine` is
its second legal word and `i2i` is not):

```json
{ "model": null, "family": "minimax-h3-image",
  "mode": "refine", "positivePrompt": "the same desk re-rendered with crisper metal edges",
  "outputPrefix": "ex-h3img-refine-full", "seed": 171717, "imageCompression": 3,
  "inputImage": "deas-inputs/<your-input-image>.png",
  "refine": { "width": 1024, "height": 768, "denoise": 0.25 },
  "loras": [ { "name": "Minimax\\VBVR_H3_attn_only.safetensors", "strength": 0.3 } ],
  "dials": { "width": 1024, "height": 768, "denoise": 0.3, "steps": 6, "cfg": 1,
             "sampler": "euler", "scheduler": "simple", "imageFormat": "webp" } }
```

```bash
python tools/deas_call.py queue @rows/h3img-refine-full.json && python tools/deas_call.py gen
```

**Refused here:** `i2i`, `inpaint`, `upscale` — `family 'minimax-h3-image' declares
pipelines [t2i]; mode 'i2i' needs one of t2i`; `h3Edit` (no picture-edit pipeline);
`rtxPost` on the refine row by the leg wall.

## mage x t2i / refine

**Minimal** — a ladder on the flags, no family block (`rows/mage-t2i-min.json`):

```json
{ "model": null, "family": "mage",
  "mode": "t2i", "positivePrompt": "a lighthouse seen through rain on a window pane",
  "outputPrefix": "ex-mage-t2i-min",
  "dials": { "width": 768, "height": 768, "steps": 6, "cfg": 1, "sampler": "euler", "scheduler": "simple" } }
```

```bash
python tools/deas_call.py queue @rows/mage-t2i-min.json && python tools/deas_call.py gen
```

**Full** — the refine pair: the block owns the canvas and its own denoise, the ladder's
`denoise` becomes the sampler's strength, and no post leg rides it
(`rows/mage-refine-full.json`):

```json
{ "model": null, "family": "mage",
  "mode": "refine", "positivePrompt": "the same window re-rendered with crisper droplet edges",
  "outputPrefix": "ex-mage-refine-full", "seed": 606060, "imageCompression": 3,
  "inputImage": "deas-inputs/<placement>.png",
  "refine": { "width": 1024, "height": 1024, "denoise": 0.22,
              "upscaleModel": "<your upscaler name>" },
  "dials": { "width": 1024, "height": 1024, "denoise": 0.3, "steps": 6, "cfg": 1,
             "sampler": "euler", "scheduler": "simple", "imageFormat": "webp" } }
```

```bash
python tools/deas_call.py queue @rows/mage-refine-full.json && python tools/deas_call.py gen
```

**Refused here:** `i2i`, `inpaint`, `upscale` (`family 'mage' declares pipelines [t2i]; mode
'i2i' needs one of t2i`) and `rtxPost` on the refine row (the leg law above).

## ltx-2 x t2v / i2v / v2v / video / ref2va

**Minimal** (`rows/ltx-t2v-min.json` — the ltx family block is its own closed shape, sent
verbatim):

```json
{ "model": null, "family": "ltx-2", "mode": "t2v",
  "positivePrompt": "a heron lifting out of shallow water in slow motion",
  "outputPrefix": "ex-ltx-t2v-min", "frames": 81, "frameRate": 24,
  "dials": { "width": 1280, "height": 704, "steps": 8, "cfg": 1,
             "sampler": "euler_cfg_pp", "scheduler": "linear_quadratic" } }
```

```bash
python tools/deas_call.py queue @rows/ltx-t2v-min.json && python tools/deas_call.py gen
```

**Full** — the LTX source-video leg, the latent recipe at scale exactly 2, the encode block
(`rows/ltx-i2v-full.json`):

```json
{ "model": null, "family": "ltx-2", "mode": "i2v",
  "positivePrompt": "the same quay at dawn, fog rolling in over the water",
  "outputPrefix": "ex-ltx-i2v-full", "seed": 515151, "frames": 97, "frameRate": 24,
  "images": [ "deas-inputs/<your-input-image>.png" ],
  "sourceVideo": "deas-input-<uuid>.mp4",
  "latentUpscale": { "model": "<your ltx latent upscaler>", "scale": 2 },
  "videoPost": { "rtx": { "denoise": "High" } },
  "output": { "codec": "Auto", "container": "Auto", "bitDepth": "Auto", "quality": 20,
              "audioCodec": "Auto", "audioBitrate": "192k",
              "saveFirstFrame": false, "saveLastFrame": false },
  "loras": [ { "name": "<your ltx LoRA name>", "strength": 0.6 } ],
  "dials": { "width": 1280, "height": 704, "steps": 8, "cfg": 1,
             "sampler": "euler_cfg_pp", "scheduler": "linear_quadratic",
             "negativePrompt": "warping geometry" } }
```

```bash
python tools/deas_call.py queue @rows/ltx-i2v-full.json && python tools/deas_call.py gen
```

**Refused here:** every image mode (video-only family); a `videos`/`audio` lane on any ltx
mode — `the 'videos' lane dropped by this recipe: the stock video compiler reads them only
into the MiniMax H3 families' REF2VA media bag, and family 'ltx-2' mode 'i2v' consumes
neither lane - remove the lane(s) or run the row on a MiniMax H3 family in mode ref2va`;
`{model, scale}` at any scale but exactly 2 (`latentUpscale: the stock compiler owns this
key's recipe per family …`); frames off ltx-2's own grid (32-grid, 8k+1). Note
`ltx-2.5`: it declares video pipelines but has no compile arm, so it answers the
video-family wall and is not a runnable family.

## wan x i2v / video

**Minimal** (`rows/wan-i2v-min.json`):

```json
{ "model": null, "family": "wan", "mode": "i2v",
  "positivePrompt": "the same street in light rain, umbrella handles turning",
  "outputPrefix": "ex-wan-i2v-min", "frames": 33, "frameRate": 16,
  "images": [ "deas-inputs/<your-input-image>.png" ],
  "dials": { "width": 768, "height": 1280, "steps": 4, "cfg": 1, "sampler": "euler", "scheduler": "simple" } }
```

```bash
python tools/deas_call.py queue @rows/wan-i2v-min.json && python tools/deas_call.py gen
```

**Full** — the generic `video` word on the same single pipeline, with the encode block and
the LoRA bag (`rows/wan-video-full.json`):

```json
{ "model": null, "family": "wan", "mode": "video",
  "positivePrompt": "the same street in steady rain, umbrella handles turning under the lamps",
  "outputPrefix": "ex-wan-video-full", "seed": 121212, "frames": 49, "frameRate": 16,
  "images": [ "deas-inputs/<placement>.png" ],
  "loras": [ { "name": "<your wan LoRA name>", "strength": 0.5 } ],
  "videoPost": { "rtx": { "denoise": "High" } },
  "output": { "codec": "Auto", "container": "Auto", "bitDepth": "Auto", "quality": 20,
              "audioCodec": "Auto", "audioBitrate": "192k",
              "saveFirstFrame": false, "saveLastFrame": false },
  "dials": { "width": 768, "height": 1280, "steps": 4, "cfg": 1, "sampler": "euler",
             "scheduler": "simple", "negativePrompt": "warped faces" } }
```

```bash
python tools/deas_call.py queue @rows/wan-video-full.json && python tools/deas_call.py gen
```
 **Refused here:** `t2v`, `v2v`, `ref2va` and
every image mode — `family 'wan' declares pipelines [i2v]; mode 't2v' needs one of t2v`;
and `sourceVideo` (LTX-only).

## ace-step-1-5-turbo (and the five other ACE-Step rows) x music / t2m

**Minimal** (`rows/ace-music-min.json` — the ACE arm requires its own `ace{}` block and
refuses the YuE2 `generation` word):

```json
{ "model": null, "family": "ace-step-1-5-turbo",
  "mode": "music", "positivePrompt": "a bright synth-pop two-minute single, four-on-the-floor",
  "outputPrefix": "ex-ace-music-min" }
```

```bash
python tools/deas_call.py queue @rows/ace-music-min.json && python tools/deas_call.py gen
```

**Full** (`rows/ace-music-full.json` — `ace{}`, lyrics, duration, planning):

```json
{ "model": null, "family": "ace-step-1-5-turbo",
  "mode": "music", "positivePrompt": "a bright synth-pop single, four-on-the-floor, bright brass stabs",
  "outputPrefix": "ex-ace-music-full", "seed": 112233,
  "style": "bright synth-pop, four-on-the-floor, bright brass stabs",
  "lyrics": "[verse]\ncity windows stacking up the night\n[chorus]\nwe drive until the signal fades",
  "planning": "full", "maxDuration": 60,
  "abc": { "maxTokens": 4096, "temperature": 0.9, "topP": 0.9, "topK": 40,
          "repetitionPenalty": 1.02, "penaltyWindow": 256 },
  "ace": { "steps": 8, "cfg": 1, "inferMode": "default" },
  "dials": { "steps": 8, "cfg": 1, "sampler": "euler", "scheduler": "simple" } }
```

```bash
python tools/deas_call.py queue @rows/ace-music-full.json && python tools/deas_call.py gen
```

**Refused here:** the other arms' words — the ACE closed-set sentence names the keys that
live on the YuE2 arm (`generation`) and the same `'<k>' is not an intent key the 'music'
door accepts …` shape; the bare `ace-step`, `ace-step-1-5`, `ace-step-1-5-xl` rows declare
no pipelines at all, so no mode compiles for them.

## ace-music-flash x music / t2m

**Minimal** (`rows/flash-music-min.json` — the flash Intent counts two text keys, the bool
`abc`, the grid duration, the seed and the slots; the sampling constants are compiler homes):

```json
{ "model": null, "family": "ace-music-flash", "mode": "music",
  "positivePrompt": "a clean two-minute surf-rock instrumental, reverb guitar, no vocal",
  "outputPrefix": "ex-flash-music-min" }
```

```bash
python tools/deas_call.py queue @rows/flash-music-min.json && python tools/deas_call.py gen
```

**Full** — the bool toggle and the duration grid (`rows/flash-music-full.json`; duration
0.08-600 s on the node's 0.04 s frame grid, and an off-grid value is REFUSED, not rounded):

```json
{ "model": null, "family": "ace-music-flash", "mode": "music",
  "positivePrompt": "a clean two-minute surf-rock instrumental, reverb guitar, no vocal",
  "outputPrefix": "ex-flash-music-full", "seed": 447700,
  "style": "surf rock, wet reverb guitar, walking bass, no vocal",
  "lyrics": "", "abc": true, "maxDuration": 90 }
```

```bash
python tools/deas_call.py queue @rows/flash-music-full.json && python tools/deas_call.py gen
```

**Refused here:** `'<k>' is not an intent key the flash door accepts: the stock flash Intent
counts the two text keys, the bool abc, the grid maxDuration, the seed and the slots — the
ACE block, the YuE2 generation block, the cover keys and the planning word belong to the
other music arms`; `"abc": {…}` (on this arm `abc` is a BOOLEAN — `'abc' must be a boolean:
the stock flash Intent counts the bool toggle, not a block (jobs_music_flash.rs)`); any
`dials.sampler`/`dials.scheduler` seat of the other arms.

---

# How to check an example before you spend a cycle

Append `--dry-run` to any command: it prints the exact row JSON and the wall checklist
(the tool mirrors the door's walls from source — the mode-key forbids wall, the RTX leg
wall, the requires wall, the frames grid, the rack shape, the `subjects` law, the closed
video key set) and queues nothing. A `FAIL` line quoting an engine sentence means the door
would answer that sentence; fix exactly what it names. Then queue the batch and drain it
once with `python tools/deas_call.py gen`.
