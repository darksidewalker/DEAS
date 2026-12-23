# DEAS Agent API — the usage guide

One HTTP plane for images, video, reference bundles, and the file shelves around them.
Examples marked *tested* were executed against a live DEAS and rendered — copy them
freely; where a section is documented from the door's grammar instead, it says so. Words
the server answers with are printed exactly as served.

Scoping tags used throughout: **[ALL]** every row · **[IMG]** image rows · **[VID]**
video rows · **[H3]** MiniMax H3 only · **[MUS]** music rows · **[FAM]** family-specific ·
**[OP]** operator-only.

How to use this guide: find your mode in §2–§3, copy its tested block, and substitute YOUR
values (§1). Sentences printed in quotes or code font are the server's own words — when a
refusal you got matches a sentence printed here, the doc is right and your body is wrong:
fix exactly what the hint names. Live machine authority: `GET /v1/routes` (every door),
`GET /v1/errors` (every error word), `GET /v1/families` (which modes your models run).

---

## 1. START HERE (2 minutes)

Connect: the port and the API key are OPERATOR settings — find both in DEAS's **Agent API
panel** before your first call (a fresh install serves on `8790` and shows the key there).
Base is `http://127.0.0.1:<port>`, and every door after `/v1` wants the header
`x-api-key: <your key>`.
Check the plane:
`GET /v1/health` → `{"ok":true,"version":…}`.

**Your library, not ours:** every `model` handle, LoRA/model name, and placement name
printed in this document is a REAL value from one tested DEAS install — the grammar is
universal, the names are not. Before copying an example, get your own values from
`GET /v1/models` (handles, family part names like `audioVae` — copy those verbatim),
`GET /v1/families`, and `GET /v1/inputs` (placement names). A handle is **content
identity**: the 12-hex prefix of the file's sha256, computed by the library fingerprint.
Scans, restarts, renames and duplicate copies never change it — only different bytes in
that file do. A handle that stops resolving means that file is no longer on the shelf as
named (removed, replaced, or never fingerprinted): `GET /v1/models` lists what is.

The whole API is one loop:

1. `POST /v1/queue` — one row per picture or video (as many rows as you like).
2. `POST /v1/generate {"wait":"cycle"}` — ONE blocking call renders the whole queue,
   releases VRAM, and restores the chat model. It answers when the cycle ends.
3. Read the files (see §4) or the receipts (`GET /v1/jobs`, `GET /v1/cycle`).

Worked commands for every family x mode combination this plane accepts - a
minimal job and one that exercises every knob the combination legally carries - live in
`tools/deas_call.examples.md` (alongside `tools/deas_call.py`).

Copy-me picture row (tested):

```json
POST /v1/queue
{ "model": "<handle from GET /v1/models>", "mode": "t2i",
  "positivePrompt": "a shrine maiden feeding koi at a stone basin",
  "outputPrefix": "docG1-01-minimal",
  "dials": { "width": 512, "height": 512 } }
```

Copy-me video row (tested):

```json
POST /v1/queue
{ "model": "<handle from GET /v1/models>", "family": "minimax-h3", "mode": "t2v",
  "positivePrompt": "a paper lantern drifting over a quiet harbor at dusk",
  "outputPrefix": "docG2-01-t2v", "frames": 73, "frameRate": 24,
  "dials": { "width": 512, "height": 512, "steps": 8, "cfg": 1,
             "sampler": "lcm", "scheduler": "beta" },
  "h3": { "mode": "T2VA",
          "audioVae": "Minimax\\minimax_h3_audio_vae_fp32.safetensors",
          "shiftVideo": 10, "shiftAudio": 3 } }
```

⚠ HAZARD: never restart or kill DEAS from the API; a render in flight is precious.
The `bench` doors (§4) sweep WHOLE folder roots — read that section before ever touching them.

JSON paths carry doubled backslashes (`Minimax\\…`); a single backslash is invalid JSON.
Every Windows combo name in a raw body must double them; a JSON parse refusal names a
line/column, never the offending key.
If your tooling collapses `\\` to `\`, write bodies with a serializer, not string literals.

---

## 2. ROWS — the universal grammar

### Row fields [ALL]

| field | meaning |
| --- | --- |
| `model` | a model reference from `GET /v1/models` — the 12-hex handle (the prefix of the file's sha256; yours come from YOUR `GET /v1/models`), the full 64-hex sha256 (the fingerprint bypass), a ComfyUI-relative model name or an absolute file path — every form resolves at the queue door (Model identity & the component slots) |
| `family` | optional family stamp (`"minimax-h3"`, `"anima"`, …) |
| `mode` | `t2i`, `i2i`, `inpaint`, `refine`, `upscale` **[IMG]**; `t2v`, `i2v`, `ref2va`, `video`, `v2v` **[VID]**; `music`, `t2m` **[MUS]**; `refmod` (bundle export), `dialmake` (dial creation, §5.1b) **[H3]** — the closed 14-word set — but a family queues only when the library actually holds a model of
it (`LIBRARY_SCAN_REQUIRED` otherwise; check `GET /v1/models?q=` first); which modes a family runs comes from `GET /v1/families`, AND the model's own declared pipelines — an undeclared mode answers `MODE_UNSUPPORTED` naming them |
| `positivePrompt` | what you want to see |
| `outputPrefix` | name stem for produced files |
| `seed` | optional; fixed seed = reproducible pixels |
| `dials` | the knobs — closed set in the next table; on H3 video rows the same word also carries the Dial Rack ARRAY (§3.6b) |
| `inputImage` | placement name of your input picture **[IMG i2i/inpaint/upscale/refine]** |
| `checkpoint`, `diffusion` | the two model-identity resolver slots a row MAY state itself — the model file and the split-loader component recipe `{textEncoder, clipType, vae}`; a stated slot WINS over library resolution (Model identity & the component slots) |

### Model identity & the component slots [ALL]

The `model` field takes the resolver's reference forms: the 12-hex library handle (or the
full 64-hex sha256 — the fingerprint bypass), a ComfyUI-relative model name, or an absolute
file path. One reference landing on several entries is `FAMILY_AMBIGUOUS` naming the
candidates; an unknown reference is `LIBRARY_SCAN_REQUIRED`.

Two resolver slots a row MAY state itself: `checkpoint` (the model file) and `diffusion`
(the split-loader component recipe — required for `loader:"diffusion"` families, the split
law of `builtin.json`: every video family plus most image families). The door law (§9):
**the resolved slots fill only what the request did not state itself** — a stated slot is
kept VERBATIM and outranks every resolution source, in this order:

1. the row's own `checkpoint` / `diffusion` — kept verbatim
2. the operator's `componentOverrides` pin in `deas-agent-settings.json` (family → slot →
   file name; accepted WITHOUT the header-verified architecture stamp — the operator asserts
   the pairing, the stock backend stays the last arbiter; an override naming an entry absent
   from the index keeps the honest `LIBRARY_SCAN_REQUIRED` posture)
3. the library index — the first entry in stable name order whose category can hold the
   slot and whose verified architecture the family accepts

(`positivePrompt` and `outputPrefix` are the other two resolver slots — the plain row fields
of §2; the same stated-wins law applies.)

`diffusion` shape: `{textEncoder, clipType, vae}` plus optional `textEncoder2`/`family` —
3..=5 keys, unknown keys refused BY NAME; `textEncoder`/`vae` must be safe ComfyUI model
identifiers (`textEncoder2` must differ from `textEncoder`), `clipType`/`family` safe choice
words (H3 rides `clipType:"minimax"`). The video arm's required `textEncoder` and `vae`
intent fields are filled FROM this slot, and top-level `vae`/`textEncoder` keys are refused
BY NAME on video rows (the closed key set, §3.6) — the slot is the only door. H3's
`audioVae` is NOT part of this slot: it is the `h3` block's own required key (§3.6), which
the resolver never fills — the row always states it.

Omit the slots and the resolver fills them from the library; a family whose required
component is missing answers `LIBRARY_SCAN_REQUIRED` naming the slot and the architecture
ids that would satisfy it. The door validates shape and identifier grammar, NOT existence
or family agreement — a file the backend refuses fails its row honestly at the drain.

Fragment (manual video VAE + text encoder on an H3 row; names verbatim from
`GET /v1/models`, the §3.6 `audioVae` rule):

```json
{ "model": "<handle from GET /v1/models>", "family": "minimax-h3", "mode": "i2v",
  "diffusion": { "textEncoder": "<listed text-encoder name>",
                 "clipType": "minimax",
                 "vae": "<listed video-VAE name>" },
  "h3": { "mode": "I2VA", "audioVae": "Minimax\\minimax_h3_audio_vae_fp32.safetensors",
          "shiftVideo": 10, "shiftAudio": 3 } }
```

A stated `checkpoint` names the model file directly; the `model` reference still resolves
the family when the row carries one. A row with neither a `model` reference nor an explicit
`family` is refused — "the body must carry a family word or a model reference".

### The mode table — requires & forbids [ALL]

One row per mode word; the door is the authority, this table is its mirror. The wall
sentence (422 `MODE_UNSUPPORTED`): `mode '<mode>' does not run key '<key>'; it would trip
the stock compiler's pairing laws`. This forbids wall fires BEFORE the `rtxPost` leg wall
(§3.5b) — see the refusal vocabulary.

| mode | family pipelines (any-of) | requires | forbids |
| --- | --- | --- | --- |
| `t2i` | `t2i` | — | `inputImage`, `inputMask`, `maskBlur`, `inpaintCrop`, `inputLayers`, `inputResize`, `upscaleModel`, `refine`, `latentUpscale`, `h3Edit`, `faceRefine` |
| `i2i` | `i2i` | `inputImage`, `denoise` | `inputMask`, `maskBlur`, `inpaintCrop`, `upscaleModel`, `refine` |
| `inpaint` | `i2i` | `inputImage`, `denoise`, `inputMask` | `inputResize`, `upscaleModel`, `refine`, `latentUpscale` |
| `refine` | `t2i`, `i2i` | `refine` + first-pass `denoise` in `dials` (hard pairing, §3.4) | `inputMask`, `maskBlur`, `inpaintCrop`, `upscaleModel`, `latentUpscale` |
| `upscale` | `i2i` | `inputImage`, `denoise`, `inputResize`, `upscaleModel` | `refine`, `inputMask`, `maskBlur`, `inpaintCrop`, `latentUpscale`, `regions` |
| `refmod` | (none — an export row) | — | — (the row wall names every forbiddance by name; §5.1) |
| `ref2va` | `ref2v` | at least ONE reference (an `images`/`videos`/`audio` entry, a `pictureN`/`videoN`/`audioN` alias, or a `refmods` bag) — the row wall refuses by name | — |
| `video` | `t2v`, `i2v`, `v2v` | — | — |
| `music` | `t2m` | — | — |
| `t2v` | `t2v` | — | — |
| `i2v` | `i2v` | — | — |
| `v2v` | `v2v` | — | — |
| `t2m` | `t2m` | — | — |
| `dialmake` | (none — a drainable row) | — | — (the row wall names every forbiddance by name; §5.1b) |

Note: `latentUpscale` is NOT mode-forbidden on `i2i` (stock accepts it there); on non-H3
families its pairing wall — `needs an unmasked MiniMax H3 edit on the minimax-h3 family`
(§3.4) — fires instead, also before the `rtxPost` leg wall.

### The dials — closed set [ALL]

`width`, `height`, `steps`, `cfg`, `sampler`, `scheduler`, `negativePrompt`,
`denoise` (i2i-family rows), `imageFormat` (`png`|`webp`, never jpg), `seedMode`
(`fixed`|`random`), `options`. Nothing else; there is no `batch` dial — queue several
rows instead. `imageCompression` is NOT a row dial: on a ROW it is a top-level control key
**[IMG]**, integer `0..=100` (see §3.3) — but it IS a defaults-sheet key (§5.4), together
with `videoCompression`, `refine`, `upscaleModel` and `latentUpscale`, so the knobs you
reuse every job are set once instead of stamped on every row.

### Canvas law [ALL]

RULE: `width`/`height` are 8..8192 aligned to 8 (8 is the latent-grid floor; 1216×836 is
refused naming the law), product at or under 16,777,216 pixels (inclusive).
On top of that generic wall sits
the **family grid**: the model family's own `multiple` from the family plugin (8 — sd15,
pixart, hunyuan-dit; 16 — anima, moss-image and 22 more; 32 — minimax-h3, ltx-2; 64 — sdxl)
must divide every canvas edge. A 24×24 picture on anima clears the generic wall and would be
padded inside the model, so it is refused naming that grid (`Invalid width 24: anima pictures
sit on a 16-pixel canvas grid…`). The same grid gates `refine`, `inputResize` and `inpaintCrop`
targets. On minimax-h3's 32-grid, 1280×720 is refused (720 is not 32-aligned); 1280×704
passes. A family declaring no grid (music, SAM) has no picture canvas, so only the generic
wall applies to it. The law guards every path —
uploads are measured (PNG/WebP headers) and refused oversize at the upload door; `i2i`
whose INPUT breaks it is refused at the queue door naming the input dims; `refine`,
`latentUpscale`, `inputResize`, `inpaintCrop` targets are gated the same way. A film adds
the **pixels-frames budget**: `width*height*frames ≤ 4294967296`, refusal names the
arithmetic.

### `i2i` size law [IMG]

RULE: an `i2i` render comes back at the INPUT image's dimensions even if you send
`width`/`height` (the answer echoes them as `"request"` — the echo records what you asked,
not what rendered). Want another size: promote at the size you want, or use an `upscale`
row. This holds through a `refine` second pass too (tested: refine 768² target on a 512²
input renders 512²).

### Reading the answer: dials, sources, seeds

The queue answer is the row: `{id, status:"queued", envelope}` (plus `ok`, `createdAt`, `seed`,
`modelHandle`). The envelope's dial echo
marks where every value came from — `valueSource` (and `source` in `envelope.fields[]`)
with words: `request` (you sent it) · `combo` (defaults sheet set it — see §5.4) ·
`stock` (family default) · `floor` (DEAS chose a safe value) · `pinned` (the plane pinned the
value itself — e.g. the Director's denoise, §3.5) · `family`/`global` (a wider sheet block than
the combo, §5.4b) · `none` (unset). The echo
also lists bookkeeping fields that are not dials (e.g. `batch:1 floor`) — read them as
information, don't try to set them. Tested
example: after patching the sheet (§5.4), a dial-free row echoes `steps:12 source:"combo"`
while `sampler` stays `stock`.

A fixed `seed` you sent always appears with `"valueSource":"request"`. A terminal row's
`seed` field can read `null` — recover the real seed from the queue answer or
`GET /v1/queue`. `seedMode:"fixed"` without a `seed` reuses one seed across rows of the
same batch; with a seed, two rows with identical payload render pixel-identical (PNG
metadata differs by `filename_prefix` only — pixels match).

### Etiquette & hazards [ALL]

- ⚠ HAZARD: `sigmas` validates LATE. A malformed ladder queues fine and fails at prepare
  with `"expected steps + 1 finite values"`. RULE: ladder length = `steps + 1`
  (tested: 5 sigmas with `steps:4` renders; and delete bad queued rows before cycling —
  `DELETE /v1/queue/{id}` — or the poison guard eats the whole cycle).
- Read the hint once and fix exactly it — 400/422 hints name the valid grammar. Queue bodies are
  bounded at 128 KiB (`BODY_INVALID` beyond it); the prompt cap of 16,384 UTF-16 units (~66 KiB
  escaped) binds first.
- `GET /v1/queue` is the DURABLE JOURNAL — terminal rows included; there is no live/journal
  split. "Empty" means zero rows
  with status `queued`/`running`: filter by `status` (only those two words are live work;
  terminal history is noise, not work). `DELETE /v1/queue/{id}` REMOVES the journal entry
  (the count drops); `POST /v1/queue/clear` flips the still-queued rows to `cancelled` and
  LEAVES the record.
- One `POST /v1/generate {"wait":"cycle"}` per batch; never `wait:"none"` (push mode is
  retired — `none`/`no-wait` answer `WAIT_RETIRED`; any other word answers `WAIT_UNSUPPORTED`).
- If your connection drops mid-generate the cycle keeps running: poll nothing, call
  `GET /v1/cycle` (answer `{configured, phase, cycleId, report}`; `phase` is one of
  `idle|unloading|draining|freeing|restoring|severing`) later.
- **The cycle report's row shape** (`report.rows[]`, and the same rows the blocking
  `POST /v1/generate` answer carries): `{id, status, error, jobId, outputs?}` — `status`
  one of the spool words (`queued|draining|done|failed|cancelled|wedged`); `error` is the
  plain detail string, or for a classified failure `{kind, detail}` (a `prepareRefused`
  row also carries `hint`); `jobId` is the stock job id the row became, or `null`; and
  `outputs` — present ONLY when the row produced files — is the stock descriptors
  verbatim, `[{filename, subfolder, type}]`: the DELIVERED FILES live under `outputs[]`
  (`filename` + `subfolder`, `type` `output` for deliverables and `temp` for
  intermediates), which is where a script reads a row's files from. A row with nothing
  to show carries no `outputs` key at all.
- The **held** wait survives a dropped socket: the rows keep draining, and a re-POST with
  the same key answers the in-flight duplicate instead of starting twice. If the cycle
  itself ever dies inside the plane, the card hand-back (VRAM free, model restore) still
  runs on its own — the terminal cycle report carries `freed` and `handBack`.
- A row this plane **cannot see** is bounded, not waited out. While a row is polled the journal
  records each change of the engine's state word and, about a minute apart, the word it is still
  waiting on. A row that answers `unknown` — the plane cannot see its own job — fails at 180 s with
  `rowStalled` naming the word and the elapsed time, the row's own scoped-cancel runs, and the
  cycle moves on to the next row and to its free/restore legs. A row stuck **`queued`** for
  10 minutes is bounded too: the plane cancels the job and the row lands **`failed`** (never
  `cancelled`). A row at `running` is deliberately NOT bounded by that law — the row
  deadline (60 min) plus the watchdog govern a long render.
- A terminal failed row keeps its story at `GET /v1/cycle` → `report.rows[].error`
  (`kind`, `detail`, `hint`). `prepareRefused` naming DEAS-managed files is usually
  owner-class (repair from the DEAS UI) — EXCEPT a LoRA name miss (see §3.3).

### Refusal vocabulary

Live authority: `GET /v1/errors` (serves `{code, reason, status}` per word; who-fixs-it
is judgment: `BODY_INVALID` = you, missing-library words = owner). At `POST /v1/queue` the
walls fire in a fixed order: body grammar (mode/family/turbo/model/dials/sheet) BEFORE any
placement check — the mask slot form (`mask:<lane>/<slot>`) resolves with the reference
names there, an unknown lane or out-of-range slot refusing `BODY_INVALID` and a free slot
`INPUT_MISSING` — then shelf existence (`INPUT_MISSING` → `REFMOD_MISSING` →
`MODEL_MISSING`), then completeness, then the spool (`SPOOL_FULL`). Within body grammar the
mode-key FORBIDS wall (422 `MODE_UNSUPPORTED`) fires BEFORE the `rtxPost` leg wall and the
`latentUpscale` pairing wall (both 400 `BODY_INVALID`): a key that is illegal in that mode
is named as the mode problem, never the leg problem. `CYCLE_IN_FLIGHT` is never a refusal of the
queue door's POST — a row can queue beside a live cycle and drains in turn; it guards
generate, defaults writes, `/v1/free`, `/v1/scan`, the RefMod create door
(`POST /v1/refmods`) and the dial create door (`POST /v1/dials`). It DOES fire on
`DELETE /v1/queue/{id}`: a `draining` row answers it (the drain's property), and a
terminal row answers it while a cycle is live (an idle plane answers a terminal row
`ROUTE_NOT_FOUND` instead). Common ones:

| word | status | fix |
| --- | --- | --- |
| `BODY_INVALID` | 400 | your body broke the closed grammar — the hint names the key |
| `KEY_MISSING` / `KEY_INVALID` | 401 | send `x-api-key` |
| `LANE_FULL` | 429 | concurrency cap — the control lane admits 2, the render lane 4; even two parallel GETs can trip it. Retry after in-flight requests finish |
| `CYCLE_IN_FLIGHT` | 409 | a cycle is already running; wait |
| `LIBRARY_SCAN_REQUIRED` | 422 | handle/name/digest unknown — that file is not on the shelf as named (removed, replaced, or never fingerprinted; the handle itself never moves while the file's bytes are the same) — re-discover via `GET /v1/models` (there is no `MODEL_UNKNOWN` word) |
| `MODE_UNSUPPORTED` | 422 | mode not offered by that family — check `GET /v1/families` |
| `PREPARE_REFUSED` | 422 | compiled plan rejected at drain — read `detail` |
| `JOB_UNKNOWN` | 503 | that job id aged out of the recent window |
| `INPUT_MISSING` | 422 | placement name not on the shelf — see §4 uploads |
| `REFMOD_MISSING` | 422 | a `refmods` row names no bundle in the engine's `refmods` folder — place it or drop the row (see §3.7) |
| `MODEL_MISSING` | 422 | an `upscaleModel`, `refine.upscaleModel` or `latentUpscale.model` names no file in the engine's models library — the hint names the seat, the folder it must sit in and the name; `interpolation` (a regenerate-only take) is the only legal non-file value (see §5.4b) |
| `SPOOL_FULL` | 409 | the spool holds at most 512 live rows — drain the queue or `POST /v1/queue/clear` |
| `MASK_SLOT_BUSY` | 409 | a mask buffer slot is held by a LIVE (queued/draining) row that still references its placement — wait for the row (`GET /v1/cycle`) or pick another slot; `CYCLE_IN_FLIGHT` is never this word |
| `MAINTENANCE_ACTIVE` | 503 | the plane could not WRITE its own store (disk-write failure, unreadable models root) — owner-class. A CORRUPT defaults sheet is 400 `BODY_INVALID`, never this word. The same word carries the mask buffer's fail-closed shelf refusals (a swept slot — the `.bench` law; a file that does not match its content address) — the remedy is an owner action (un-bench, repair the file) |
| `FAMILY_AMBIGUOUS` | 422 | the family stamp disagrees with what the library detects for that model, the library cannot detect the model's family (name it explicitly or re-scan), or one reference matches several library entries (disambiguate with the 12-hex handle) — a model the shelf does NOT hold is `LIBRARY_SCAN_REQUIRED`, never this word |
| `MODE_AMBIGUOUS` | 422 | reserved — no door raises it today; the mode word is legal but the family/model pairing leaves it undecided — name the model that offers it |
| `CAP_EXCEEDED` | 409/413 | a byte door's cap bit — the mask-get door answers the 409 restate; the two painters' FIXED caps (4 MiB / 2 MiB) answer 413 |
| `ROUTE_NOT_FOUND` | 404 | the path is not a registered door, or an empty path on a files door |
| `WAIT_RETIRED` / `WAIT_UNSUPPORTED` | 400 | `wait:"none"` is retired; any word other than `cycle`/`poll` refuses |
| `TURBO_UNSUPPORTED` | 422 | a family with no turbo leg answers it for a `turbo` key |

---

## 3. ROWS — mode & family add-ons

Every option: one line what, one line `RULE:`, one tested block. Top-level = beside the
row, NOT inside `dials`.

### 3.1 `i2i` — edit a picture [IMG]

`inputImage` (top-level): placement name of your input. `denoise` (dial) REQUIRED.
Tested (renders at input dims):

```json
POST /v1/queue
{ "model": "<handle from GET /v1/models>", "mode": "i2i",
  "positivePrompt": "the same scene repainted as watercolor",
  "outputPrefix": "docG1-10-i2i",
  "inputImage": "deas-inputs/fa95111a-5838-4f3a-9cb3-3a128bbf269b.png",
  "dials": { "width": 512, "height": 512, "denoise": 0.55 } }
```

### 3.2 `inpaint` — repaint a masked region [IMG]

The full law of this mode — mask placement and the buffer slot form, `maskBlur`,
`inpaintCrop`, and the H3 `h3Edit` rule — lives in **`docs/MASKS-AND-REGIONS.md`** §1.
The mode table above carries the grammar; the tested block and the walls are there.

### 3.3 LoRAs, sigmas, layers, compression [ALL except H3-still]

`loras` (top-level): any number of `{name, strength}` pairs — **`strength` is not optional**.
RULE: `name` = the FULL index name exactly as `GET /v1/models` prints it (subfolder and
backslashes included), or the 12-hex handle, or the full 64-hex sha256. A bare filename
queues and dies at prepare with `"Diagnostic loras are not available on this backend:
<name>"` — that is a name miss (agent-fixable: use the full name/handle), not a missing
file. Digest handles bypass family stamps: a file's sha outranks its stamped family.
Tested all three forms (name / handle / sha all rendered):

```json
{ "model": "<handle from GET /v1/models>", "mode": "t2i",
  "positivePrompt": "a shrine maiden feeding koi at a stone basin",
  "outputPrefix": "docG1-05-sdxl-lora-name",
  "dials": { "width": 512, "height": 512 },
  "loras": [ { "name": "Illust\\Characters\\citlaliV4IL.safetensors", "strength": 1.0 } ] }
```

```json
{ "model": "<handle from GET /v1/models>", "mode": "t2i",
  "positivePrompt": "a paper moon over tiled roofs, ukiyo-e woodblock",
  "outputPrefix": "docG1-03-krea-lora",
  "dials": { "width": 512, "height": 512 },
  "loras": [ { "name": "bfb8914750d5", "strength": 0.8 } ] }
```

```json
{ "model": "<handle from GET /v1/models>", "mode": "t2i",
  "positivePrompt": "a fox spirit bowing at a torii gate at dawn",
  "outputPrefix": "docG1-06-anima-lora-sha",
  "dials": { "width": 512, "height": 512 },
  "loras": [ { "name": "1b55e40bdb1d0e5a78cb498f245fccfdaae97823265db957d2aabdcf4cd3caf1",
               "strength": 1.0 } ] }
```

`sigmas` (top-level): noise ladder. RULE: length = `steps + 1` (validated at PREPARE, see
§2 hazard). Tested: `"sigmas": [1.0, 0.9, 0.75, 0.5, 0.25]` with `"steps": 4`.

`skipLayers` (top-level): family-specific layer skips, e.g. `"2,4"`. RULE: the word must
belong to the family — a moss-family option on an sdxl row is refused. Tested on moss
(`<handle from GET /v1/models>`): `"skipLayers": "2,4"` renders.

`imageCompression` (top-level control key on a row; a defaults-sheet key too, §5.4): the
encode dial, integer `0..=100`, default floor 44. **The scale runs the opposite way from a
quality knob: 0 is lossless, 100 is maximum loss.** The node pack's own mapping is the one
home for it: webp `quality = 100 − imageCompression` (saved lossless only at 0), PNG
`compress_level = imageCompression / 11` (0 → no compression, 100 → level 9). So `2` is a
near-lossless webp (quality 98) and `44` is a middling one. The video encoder's dial runs the
same direction (`output.quality`, `0..=51`, stock 20 — "0 is no compression (largest files);
higher values increase compression and reduce quality"; on the sheet the key is
`videoCompression`). Tested: `imageFormat:"webp"` + `imageCompression: 10` → 9.7 KB file;
`imageCompression: 2` → 1024×1024 webp at 28.7 KB.

```json
{ "model": "<handle from GET /v1/models>", "mode": "t2i",
  "positivePrompt": "a fox spirit bowing at a torii gate at dawn",
  "outputPrefix": "docG1-13-compress", "imageCompression": 10,
  "dials": { "width": 512, "height": 512, "imageFormat": "webp" } }
```

### 3.3b `regions` — regional prompting [IMG]

The full law — the entry grammar, the three compile laws, the refusal wall table, the
`invoke` arm and the aspect split — lives in **`docs/MASKS-AND-REGIONS.md`** §5.

### 3.4 `upscale` / `refine` / `latentUpscale` / `faceRefine` [IMG]

`upscale` rows: `mode:"upscale"` + `upscaleModel` (name as the models door prints it) +
**required** `inputResize`, closed to `{width, height, crop:"center"|"disabled", pad?}` —
any other form (a `mode`/`factor` key) is refused. A row naming its own `upscaleModel` owes
its own resize (`mode 'upscale' cannot run without 'inputResize'; supply it in the request
(denoise may come from the defaults sheet)`); the door derives the resize only for a
SHEET-supplied model (§5.4). With `pad`, dims plus padding must equal the canvas edge. The
closed-shape wall answers at the queue: `inputResize needs {width,height,crop,pad?}: crop is
center|disabled, width/height integers 8..=8192 aligned to 8, pad is {left,right,top,bottom}
each 0..=8192 aligned to 8`. Tested (512² input → 768² out):

```json
POST /v1/queue
{ "model": "<handle from GET /v1/models>", "mode": "upscale",
  "positivePrompt": "crisp watercolor koi pond",
  "outputPrefix": "docG1-08-upscale",
  "inputImage": "deas-inputs/fa95111a-5838-4f3a-9cb3-3a128bbf269b.png",
  "upscaleModel": "RealESRGAN_x4plus.pth",
  "inputResize": { "width": 768, "height": 768, "crop": "center" },
  "dials": { "width": 768, "height": 768 } }
```

`refine` (top-level): `{width, height, denoise}` beside the row + first-pass `denoise` in
`dials` — both REQUIRED together (hard pairing; missing the pair refuses `'inputImage': the stock compiler requires inputImage and denoise together; the ladder supplied one without the other`). You get two files: the second pass at
your prefix, the first pass at `<prefix>_original`. For a true sharpen keep
`refine.denoise` small (~0.15); it is a re-render, not a kernel. Tested at 512²→512².

`latentUpscale` (top-level **[H3-still]**): two shapes — the tiled upscaler
`{model,scale,steps,denoise,advanced?}` and Hi-Res Regenerate `{model,regenerate}`; both in
§3.5. On ordinary families it belongs to `refine`'s machinery — the door answers
`needs an unmasked MiniMax H3 edit on the minimax-h3 family` (it is not mode-forbidden on
`i2i`; this pairing wall is what fires). H3 VIDEO rows carry it too (§3.6 closed set).
`faceRefine` (top level): runs on a MiniMax H3 edit on minimax-h3 — masked or unmasked: the
pairing wall (`needs an unmasked MiniMax H3 edit on the minimax-h3 family`) refuses it when
the row carries no `h3Edit` or the family is not minimax-h3, and that wall's mask clause
fires for `latentUpscale` alone, never for `faceRefine`. Elsewhere:
`'faceRefine' runs on MiniMax H3; family '<f>' has no face pass`. The block is closed to 11
keys — REQUIRED `{samCheckpoint, prompt <=16384, threshold 0..1, maxObjects 1..64,
detectInterval 1..2^31-1, denoise >0..=1, cropFactor 1.2..8, feather <=256}`, optional
`{sceneThreshold, minFace <=4096, subjects:"all"|"primary"}`. The queue grammar-checks the
block AND shelf-checks `samCheckpoint` at the queue (owner ruling 2026-12-17: the SAM seat joins the model-file gate, `<models root>/checkpoints/`): a missing checkpoint refuses at the queue as `MODEL_MISSING` naming the seat and the folder; the old PREPARE sentence `Diagnostic checkpoints are not available on this backend: <name>` is now unreachable for a missing file.

### 3.5 H3 still images — `h3Edit` [H3, image row]

RULE: `mode:"i2i"` on the H3 checkpoint + `h3Edit` block + `inputImage` + `denoise` in
`dials` (REQUIRED — the door refuses without it: `"mode 'i2i' cannot run without 'denoise'; supply it in the request (denoise may come from the defaults sheet)"`). Never the `h3` block (that's video-only); no `sigmas`, no `refine` here.
Optional on top: `latentUpscale: { "model":
"minimax_h3_latent_upscaler_3d_conv_v1_bf16.safetensors", "scale": 2.0, "steps": 4,
"denoise": 0.5 }` (tested 512²→1024²). Tested:

```json
POST /v1/queue
{ "model": "<handle from GET /v1/models>", "mode": "i2i",
  "positivePrompt": "the same keeper now carved as a woodblock print",
  "outputPrefix": "docG1-14-h3edit",
  "inputImage": "deas-inputs/fa95111a-5838-4f3a-9cb3-3a128bbf269b.png",
  "h3Edit": { "shiftVideo": 10, "shiftAudio": 3 },
  "dials": { "width": 512, "height": 512, "denoise": 0.6 } }
```

**Hi-Res Regenerate** (top-level `latentUpscale`; same node and requirement as the video path, node pack
0.5.50+ and 0.5.68 for `start`) replaces the tiled
upscaler with the pinned 2K recipe — a learned latent upscale to a target grid, then preset
Euler steps with the regenerate LoRA. `latentUpscale` then admits exactly `{model,regenerate}`;
`scale`/`steps`/`denoise` do NOT ride it, and the row's generation LoRAs stay off the refiner
chain (the merged regenerate LoRA already carries them). The row:

```json
POST /v1/queue
{ "model": "<handle from GET /v1/models>", "mode": "i2i",
  "positivePrompt": "the same keeper now carved as a woodblock print",
  "outputPrefix": "docG5-09-regenerate",
  "inputImage": "deas-inputs/fa95111a-5838-4f3a-9cb3-3a128bbf269b.png",
  "latentUpscale": { "model": "minimax_h3_latent_upscaler_3d_conv_v1_bf16.safetensors",
                     "regenerate": { "lora": "minimax_h3/open_h3_regenerate_native.safetensors",
                                     "target": "2K", "start": 0.6 } },
  "h3Edit": { "shiftVideo": 10, "shiftAudio": 3 },
  "dials": { "width": 512, "height": 512, "denoise": 0.6 } }
```

`regenerate` is closed: `{lora, target, model?, spatialTiling?, temporalChunking?, strength?,
denoise?, sharpness?, start?}`. `lora` is REQUIRED and must already carry native H3 keys (a
Diffusers-keyed file the node rejects — convert it first). `target` is `1080P|2K|4K|Original`;
for `Original` the upscaler is not loaded at all and `latentUpscale.model` is `"interpolation"`.
`start` is the noise the refinement opens at: 0 = upscale only, 0.909375 = the whole published
recipe, 0.6 = the default. The canvas law is the one §3.4 measures for the tiled pass.

**`ref2img` — the Director still arm is an EXPLICIT, NAMED opt-in.** By default an H3 picture edit runs
the stock DEAS picture-edit node (`MiniMaxH3ReferenceToVideo`, canvas matched to the input picture) and
nothing else. `h3Edit: { "ref2img": true }` switches the row onto the Director-based still arm, which
buys two things: the **RefMod lane** (RefMod latents load inside `MiniMaxH3Director`, the stock node has
no reference input at all) and a **free canvas** at the row's own `width`/`height`. The switch is legal
with NO `refmods` at all — that row is still worth sending for the canvas and the pinned schedule.
The pairing and shape laws:

- `refmods` (any non-empty bag) **without** `"ref2img": true` → `modeUnsupported`, the hint naming
  `h3Edit.ref2img`: the stock picture-edit node has no reference lane, so the switch must be `true`.
- `audioVae` pairs with the **switch**, not with the rows: `ref2img: true` without `audioVae` →
  `modeUnsupported` naming `h3Edit.audioVae` (both `MiniMaxH3DirectorGuide` and
  `DaSiWaH3ContinuitySegmentDecode` take an audio VAE), and an `audioVae` on a row that never engages
  the arm is refused as the Director's component orphaned on a stock still.
- `ref2img` is a JSON **boolean**; any other value is `bodyInvalid` (it is never interpreted as `false`).
- `denoise` is **PINNED to 1** whenever the arm engages — the Director builds its own scheduler, so the
  fill plane writes the value the graph uses (source `pinned`) whether or not the row carries RefMods. A
  row without the switch keeps its own denoise.
- POSE LAW: at its pinned schedule the Director arm HOLDS the source picture's pose and
  composition — no prompt wording moves it. What transfers is the LOOK (grade, lighting,
  medium treatment); identity holds. Ask this arm for a LOOK, never for a new pose.
- `plan.mode` must be `i2i`; `inputMask`, `imageReference`, `inputResize` (no stock resize lane on
  this path) and an `inputImage` promoted from `"[output]"` still refuse BY NAME. `latentUpscale`
  (both shapes) and `faceRefine` ride the arm.

**RefMods** — the trained identity bundles of §5.1 on a picture edit. They ride INSIDE `h3Edit`
(never top-level: top-level `refmods` stays the video arm's key, §3.7) and only on a switched row. The row:

```json
POST /v1/queue
{ "model": "<handle from GET /v1/models>", "mode": "i2i",
  "positivePrompt": "the keeper carved as a marble bust, <RefMod 1> holds the face",
  "outputPrefix": "docG5-10-refmod-still",
  "inputImage": "deas-inputs/fa95111a-5838-4f3a-9cb3-3a128bbf269b.png",
  "h3Edit": { "shiftVideo": 10, "shiftAudio": 3, "ref2img": true,
              "audioVae": "Minimax\\minimax_h3_audio_vae_fp32.safetensors",
              "refmods": [ { "slot": 1, "name": "docG2-keeper",
                             "strength": 1.0, "description": "keeper identity" } ] },
  "dials": { "width": 512, "height": 512, "denoise": 1.0 } }
```

The rows are §3.7's rows and their grammar has ONE home (`jobs_video::validate_refmods`): slots
1–8 unique, `strength` in `(0,1]`, ≤8 rows — a bad row answers with the video arm's words. Name
the bundle the way the library names it (bare, `docG2-keeper`); §3.7 states the both-spellings
law and the refusal that follows a bundle the engine does not have. `audioVae` travels with
`ref2img` in either direction (a plain H3
still has no audio VAE to load; a switched still cannot run without it). Your source picture sits
in timeline slot 0, the RefMods in slots 1–8, and `<RefMod N>` numbers by row order.
RULE (Director still arm — `ref2img: true`): the Director owns this path — its reference
lanes, its scheduler, its decode saved as ONE frame. Post-processing is NOT refused:
`latentUpscale` (the learned upscaler or Hi-Res Regenerate) and `faceRefine` ride the
Director's PREPARED latent exactly as they ride a film's — the upscale takes
`continuity_context` and the guide and the Director's decode follows it, and with a
refiner the unrefined frame stays the gate's baseline while the refined picture is what
gets upscaled.

### 3.5b `rtxPost` — the NVIDIA RTX stage on image rows [IMG]

The same `DaSiWa_RTX_UpscalerRefiner` node the video arm reaches through `videoPost.rtx`
(§3.9), as a top-level `rtxPost` object on an image row. Legal on ALL image families. It
composes AFTER the decode, so with `faceRefine` present the order is face pass → RTX; the
saver carries the RTX product and the `_original` leaf stays the pre-post frame.

Closed shape: `{denoise?, deblur?, upscale?{mode, quality, scale}, chunkFrames?}` —
`upscale` is OPTIONAL (a denoise-only stage is legal); `mode` is `"VSR"`, `"High Bitrate"`,
`"Streaming Medium"` or `"Streaming Ultra"`; quality words Low|Medium|High|Ultra; `scale` a
NUMBER `1.0..=4.0`, fractional legal; `chunkFrames` 1..1024. `denoise`/`deblur` take the
WORDS, not numbers (`"denoise":0.3` refused, `"denoise":"Ultra"` fine). Any shape violation
answers ONE generic sentence (400 `BODY_INVALID`), not a per-field hint: "Invalid rtxPost:
denoise/deblur quality Low|Medium|High|Ultra, upscale {mode, quality, scale 1..4},
chunkFrames 1..1024".

LEG LAW: the stage refuses BY NAME a row carrying a leg whose output canvas it cannot yet
measure — `refine`, `inputResize`, `inpaintCrop`, or a reshaping `latentUpscale` (`scale`
not 1, or the regenerate block). Queue door and compiler answer the same sentence verbatim:
"Invalid rtxPost: this row also carries <leg>, and the RTX stage cannot yet measure that
leg's output canvas - the legs can be combined later; until then run rtxPost alone on a
plain row". A plain t2i/i2i row keeps the stage; a `latentUpscale` at scale exactly 1 with
no `regenerate` does not reshape, so it rides.

NVIDIA-plan-gated — both refusals answer before a card is spent: a non-NVIDIA plan —
"Invalid rtxPost: the RTX refine/upscale leg runs on the NVIDIA NGX SDK and needs an owned
backend installed on an NVIDIA GPU; the installed plan reports backend '…'. Use
latentUpscale, refine or upscaleModel instead" — and a plan the plane cannot read —
"…this plane cannot read an installed plan's backend — open the owned DEAS environment, or
use latentUpscale, refine or upscaleModel".

The RESULT obeys the stock canvas law (the node's scale path multiplies the canvas):
"Invalid rtxPost: scale <s> on a <W>x<H> canvas produces a <Rw>x<Rh> result; edges must
stay 8..=8192 aligned to 8 and the product at or under 16.7M pixels (the stock canvas
law)". The row's own validated `width`/`height` is the measured extent; the input-header
canvas law (§2, §4) gates the source picture. A `h3Edit.ref2img: true` row carries
`rtxPost` like any other still.

### 3.6 Video rows — `t2v` / `i2v` [VID, H3]

Top-level extras: `frames`, `frameRate` (24 default), reference arrays `images`/`videos`,
and the family block `h3` — closed set, `mode` word: `t2v`→`"T2VA"`, `i2v`→`"I2VA"`
(+ `images:["<placement png>"]`, slot law: I2VA slot 0), `v2v`→`"L2VA"` (L2VA takes exactly ONE `images[]` entry — the FINAL frame the film must
reach, mapped to Director slot 1; the `videos` lane does NOT feed v2v), `ref2va`→ **no mode
word**. `h3.references` is built by the door — sending it refuses BY NAME
(`'h3.references' is built by the door from the reference arrays … do not send it`).
The mode word is REQUIRED on `t2v`/`i2v`/`v2v` rows (refusal: `'h3.mode' is required for this family: T2VA|I2VA|L2VA|FL2VA (REF2VA runs under mode ref2va)`).
`audioVae` name copied **verbatim** from `GET /v1/models` (backslashes doubled).
RULE (frames): MiniMax H3 counts must sit the latent grid: 5, 22, 39, 56, 73, 90, 107,
124, 141, 158, 175, 192… (each is 17k+5). A row that SENDS `frames` is gated on that grid
and the 5..=3600 range: off-grid refuses BY NAME (`frames 120 must be 17k+5 for family
'minimax-h3' (the latent grid law)`), out-of-range refuses `frames must be an integer
5..=3600; supply it in the request`. A row that OMITS it floors at the smallest such count
≥ `seconds × fps` or above, BOTH read from the bundled family plugin (minimax-h3: 24 fps and
5 seconds) — not from anything the row sends, which is why §5.2 states the frame math is NOT
derivable from the seconds you send: a bare 5-second H3 video floors at 124. There is NO seed-frame bump: the
engine's only 22 is the default continuation `overlapFrames`, never a count added to a
row's frames. For films the story door mints the counts (§5.2) — do not derive them.

Model identity: the video VAE and the text encoder of an H3 row ride the `diffusion` slot
(`{textEncoder, clipType:"minimax", vae}`, names verbatim from `GET /v1/models`) — a stated
slot wins over library resolution; omitted, the resolver fills the family's companions from
the library (Model identity & the component slots). Top-level `vae`/`textEncoder` keys are
refused BY NAME — the closed set is the one below.

`enhancedPreview` (top-level, optional): `{ "model": "taeh3.safetensors", "decoder":
"tiny" }` — fast decode preview.
⚠ HAZARD: the video row's top-level key set is CLOSED (`dials, streamDecode, faceRefine,
enhancedPreview, latentUpscale, videoPost, sourceVideo, output, loras, options,
firstFrame, lastFrame, chunks, audioEnhance` + reference arrays + `h3` + `frames`/
`frameRate` + slots/seed). Sending a key from outside it is refused BY NAME — that is why
`h3Edit` on a video row says `"…not an intent key the 'i2v' door accepts"`.

Tested `i2v`:

```json
POST /v1/queue
{ "model": "<handle from GET /v1/models>", "family": "minimax-h3", "mode": "i2v",
  "positivePrompt": "the keeper lights the lamp and the harbor glow stirs",
  "outputPrefix": "docG2-02-i2v", "frames": 73, "frameRate": 24,
  "dials": { "width": 512, "height": 512, "steps": 8, "cfg": 1,
             "sampler": "lcm", "scheduler": "beta" },
  "images": [ "deas-inputs/fa95111a-5838-4f3a-9cb3-3a128bbf269b.png" ],
  "h3": { "mode": "I2VA",
          "audioVae": "Minimax\\minimax_h3_audio_vae_fp32.safetensors",
          "shiftVideo": 10, "shiftAudio": 3 } }
```

#### `v2v` and the generic `video` word [VID]

The closed vocabulary carries THREE concrete video-recipe words — `t2v`, `i2v`, `v2v` — each
gating exactly one stock pipeline word, plus the generic `video` word that gates any of the
three. The concrete words exist so a queue can name the job the family actually declares (wan
answers `i2v`, never `t2v`); the arm is the same video recipe either way.

RULE (H3 `v2v`): the `h3` block REQUIRES a mode word from `T2VA | I2VA | L2VA | FL2VA`
(`ref2va` alone carries none). The film's target still is the ONE `images[]` entry, never
the `videos` lane. `sourceVideo` is a top-level LTX-2 key ONLY — refused BY NAME on every
other family (`'sourceVideo' is a top-level LTX input; family '<f>' has no source-video
leg`). The `videos`/`audio` lanes are read by NO recipe except ref2va on the MiniMax H3
families (stock builds them into the REF2VA media bag, their only reader), so carrying them
anywhere else is refused `MODE_UNSUPPORTED` at the queue, naming the lane(s) and the mode.
On an H3 family in another video mode: "the '<lane>' lane belongs to mode ref2va only on the
MiniMax H3 families (stock: the REF2VA media bag is their only reader); mode '<m>' drops
them - use mode ref2va or remove the lane(s)". On every NON-H3 family/mode (the ltx-2/wan
recipes read no reference lane at all): "the '<lane>' lane dropped by this recipe: the
stock video compiler reads them only into the MiniMax H3 families' REF2VA media bag, and
family '<f>' mode '<m>' consumes neither lane - remove the lane(s) or run the row on a
MiniMax H3 family in mode ref2va" (both sentences join the lane count:
lane/lanes - and, in the H3 sentence, belongs/belong - follow the number of lanes carried).

#### `h3.transition` — the bridge window [VID, H3]

`h3.transition` turns TWO clips into one bridged window: the pack's
`DaSiWaH3TransitionGuide` replaces the Director's Guide and only `TransitionRender` rides
after the sampler (the plain generation's decode/export/continuity nodes are dropped). The
closed key set is `{files, contextFrames, transitionFrames, prompt?, filenamePrefix?}`:

- `files` (REQUIRED): EXACTLY TWO clips, each a `media_row` placement (the §3.7 trim
  grammar; the first is the outgoing clip, the second the incoming one).
- `contextFrames` (REQUIRED): an integer `17k+5` ≥ 5 — `5, 22, 39, …` — the frames taken
  from EACH side as context.
- `transitionFrames` (REQUIRED): the bridge length, ≥ 12, and it must keep the whole
  window `2*contextFrames + transitionFrames` on the `17k+5` grid and ≤ 3600 (with context
  22: `12, 29, 46, …`).
- `prompt` (optional): ≤ 4000 characters, no NUL — the bridge's own prompt.
- `filenamePrefix` (optional): default `H3_Transition`.

The bridge lands in `input/h3_transitions/` (the job's status word is `transition`), NOT
as a job output — read it from the input plane. A dial time curve refuses on a transition
row (stock law: "time curves cannot run on an h3.transition window").

**The FL2VA link:** the same first/last-frame mechanism the transition bridges is what
mode `FL2VA` renders directly — an FL2VA row's two reference images are the FIRST frame
(Director slot 0) and the LAST frame (slot 1); the slot law is `FL2VA = {0,1}` (up to two
`images[]` entries, ordered). The top-level `firstFrame`/`lastFrame` keys are the WAN/LTX
arm's (no family gate at the door); on an H3 family the first/last frame rides the
`images[]` reference array under mode `FL2VA`.

### 3.6b The H3 Dial Rack — `dials` as rows [VID, H3]

The wire word `dials` has two shapes and the queue door tells them apart by JSON shape: an
OBJECT is the ladder / defaults-sheet knob block (§2); an ARRAY is the H3 **Dial Rack** —
training-free steering dials on the MiniMax H3 video model (the ComfyUI-Dials / MAINodes pack,
node `MAIDialRack`). Racks run on MiniMax H3 video rows only (HyperFlow Flash included; the
family wall answers `MODE_UNSUPPORTED`).

**Intent-parity law:** the API carries exactly what the studio's intent carries — a rack row
is `{dial, strength, on?, time?}`, nothing else. Rack features that live outside the intent
(hold rows, step envelopes, per-block strengths, solo, wired dial inputs, audio-driven
curves) are out of API scope and refused by name.

- `dial`: a saved dial file, `dials/<name>.safetensors` on the lora shelf — the shelf root is
  the backend's own loras folder (`GET /v1/models?q=dials` lists it; released dials ride there).
  The `dials/` prefix with forward slashes is the seat form; a BARE name is legal and
  resolves to it (owner ruling 2026-12-17 — the files stay in the loras folder for the dial
  designer's intent, the author does not fight the path). Anything else refuses
  `Invalid dials: dial must be a .safetensors file inside dials/ (forward slashes, no traversal) - a BARE name (no slash) is legal and resolves to dials/<name>`.
  That list is STARTUP-CACHED — a freshly made dial is invisible there until the operator
  door `POST /v1/models/refresh` republishes the shelf (the filesystem is the authority).
  `GET /v1/dials` lists the shelf (every `*.safetensors` under `<models root>/loras/dials/`,
  in the seat form a rack row names, sorted, with byte sizes — owner ruling 2026-12-17, so an
  agent never guesses a dial name); `GET /v1/dials/{id}` is the creation status, and
  `GET /v1/models` carries no category filter (`?kind=` is refused — the query grammar is
  `q` alone): `?q=` is a case-insensitive LITERAL substring match against the index
  snapshot (no regex, no fuzzy), the snapshot can lag the filesystem, so `count:0` is not
  proof — the unfiltered full list is the reliable view of what the shelf holds.
- `strength`: a finite number from -20 to 20 (the pack's own cap); negative steers every
  generation toward the dial's first prompt, positive toward the second.
- `on`: boolean, absent = on. An off row, or a row with strength 0, does nothing.
- `time`: a keys curve over clip seconds — `{"type":"keys","points":[[seconds,level],...],
  "unit":"seconds","interp"?:"linear"|"step","smooth"?:0..1,"steps"?:1..150,
  "audio"?:"follow"|"protect"}` — `type` and `unit` are the REQUIRED words; `interp`, `smooth`,
  `steps` and `audio` are OPTIONAL. Points: 1..64 `[seconds, level]` pairs, strictly increasing
  seconds, each within ±86400 s and ±20 (the refusal names the bounds: `time points are
  [seconds, level] numbers within ±86400 s and ±20`). `steps` is the
  blend count; absent = the compiler's law for the job's sampler steps (all of them at <= 8
  steps, a third of them above, at least 2).

The rack also rides the **H3 still-image Director arm**: a row whose `h3Edit.ref2img` is true
may carry an ARRAY `dials`, validated at the door by the same laws (family wall, row cap, per-row
shape); `MAIDialRack` splices between the model load and the Director on the still chain, and a
rack-free row compiles byte-identical to stock. TIME CURVES are refused by name on stills — the
still arm has no clip clock to sample them against. The ladder OBJECT shape on image rows is
unaffected and is lifted as a tier before the rack wall.
**RACK-VS-LADDER LAW:** the ARRAY shape FORBIDS the ladder OBJECT per row —
width/height/steps/cfg/sampler/scheduler (and `denoise` where the mode requires one: a rack row
takes it from the sheet or names it in its own `dials` — the ONLY arm that writes it for the row
is the MiniMax H3 Director still arm `h3Edit.ref2img: true`, whose `denoise` the door pins to 1.0
and the preview reports as `pinned`) on a rack row resolve from the DEFAULTS SHEET and the
family's stock ladder ONLY. To change the ladder of a rack row, change the sheet (§5.4), not the
row. Dial-file existence is checked at the QUEUE on both arms: a row naming a file
the `loras/dials` seat does not hold is refused 422 `MODEL_MISSING` naming the row, the file
and the folder — no cycle is spent on it. Only ACTIVE rows are stat-ed: an off or
zero-strength row never loads its file, so this wall never refuses it.

Curve refusals (stock law): no `h3.transition` window, `faceRefine`, the tiled latent upscale,
a continued segment with De-rope, or an imported-video continuation; blend steps cannot exceed
the job's sampler steps. The compiled graph grows one `MAIDialRack` node per rack, plus
`MAIDialHoldMap` on a De-rope pass that carries curves.

### 3.7 `ref2va` — video from references, with the TRIM law [VID, H3]

(The two placements below are from the tested library — put your own image/audio
placements here, each already uploaded per §4.)

The reference arrays: entries are a placement string OR — for `videos`/`audio` ONLY — a
decorated object `{ "file": …, "trimStart": …, "trimEnd": … }`. `images` stay strings.
RULE (trim): seconds, `0..=3600`, `trimStart < trimEnd`; each audio/video clip's TRIMMED
span must land **2–15 s** (`"REF2VA clips must last 2-15 seconds"`), so a long track rides
fine when you cut it. ⚠ TRIM FIRES AT PREPARE, not at the queue: the 2–15 s law is paid
when the row materialises, so a clip trimmed under 2 s (or over 15 s) queues fine and dies
at prepare with the stock sentence — the queue door never sees the trimmed span.
RULE (block): the `h3` block is REQUIRED on `ref2va` like every other H3 video mode —
`audioVae` (a listed model name), `shiftVideo` and `shiftAudio` (0.01..=100) are required in
all of them; without them a row refuses 422 `'h3.audioVae' is required: a listed ComfyUI
model name`. What differs per mode: `ref2va` carries NO `h3.mode` word (the door writes
REF2VA; sending `mode` refuses BY NAME), while `t2v`/`i2v`/`v2v` REQUIRE it
(`T2VA|I2VA|L2VA|FL2VA`); `inputScaling` is optional (`"Fill and crop"`). The companion
tool `tools/deas_call.py` auto-fills the whole `h3` block from its config, so rows it
queues never hit this wall.

⚠ NO NEGATIVE ON H3: the H3 video arms compile no negative node — `MiniMaxH3ImageToVideo` /
`MiniMaxH3ReferenceToVideo` encode the prompt only (jobs.rs: "no negative"). A `negativePrompt`
dial on an H3 row queues fine and is never compiled; do not send one.

THE flagship, tested end-to-end (image identity + trimmed voice → AV1+AAC film):

```json
POST /v1/queue
{ "model": "<handle from GET /v1/models>", "family": "minimax-h3", "mode": "ref2va",
  "positivePrompt": "cinematic film scene, the weathered lighthouse keeper climbs the spiral stairs, storm outside",
  "outputPrefix": "docG2-03-ref2va", "seed": 20261124, "frames": 73, "frameRate": 24,
  "dials": { "width": 512, "height": 512, "steps": 8, "cfg": 1,
             "sampler": "lcm", "scheduler": "beta" },
  "images": [ "deas-inputs/9d024645-162d-46f2-a027-7563ce089e6d.jpg" ],
  "audio": [ { "file": "deas-inputs/bda84db5-73d3-42bc-824e-5b82abb3c777.mp3",
               "trimStart": 3.43, "trimEnd": 15.14 } ],
  "h3": { "audioVae": "Minimax\\minimax_h3_audio_vae_fp32.safetensors",
          "shiftVideo": 10, "shiftAudio": 3, "inputScaling": "Fill and crop" } }
```

`refmods` (top-level): trained identity bundles — build one first (§5.1), then ride:

```json
"refmods": [ { "slot": 1, "name": "docG2-keeper",
               "strength": 1.0, "description": "keeper identity" } ]
```

Slots 1–8, unique per row, `strength` in `(0,1]`. `refmods` ride `ref2va` rows (and story
`base` blocks); an H3 picture row carries the same rows inside `h3Edit` instead (§3.5).
A bundle is named by its LIBRARY name — the bare name the Workbench's Read RefMod library shows
(`docG2-keeper`, `Lenna`), which is what the Director resolves inside the engine's `refmods`
folder. The file-name spelling (`docG2-keeper.safetensors`) is accepted too and normalized to
the bare name before the Director sees it, so both spellings reach the same bundle. Either
spelling must exist on disk: a row naming a bundle that is not in `refmods` is refused
`REFMOD_MISSING` (422) at the queue door, the hint naming the folder, the placement and both
spellings — a missing reference never renders blind.

---

### 3.8 Music rows — `music` / `t2m` [MUS]

Families: `yue2` and the `ace-step` variants. Both mode words gate the single stock pipeline
word `t2m`; the intent's own `mode` field carries `t2m`. `cover` is NOT a door word: it is
the stock intent's second mode word, reached by SENDING AN AUDIO REFERENCE — a music row with
an audio reference is a cover of it, one without is text-to-music.

Music keys (the closed music set, beside the dials): `abc`, `sourceAudio`, `audioEncoder`,
`audioFormat`, the per-model slots, the control keys `seed`/`style`/`lyrics`/`planning`/`maxDuration`/`generation`,
and the reference arrays `images`/`videos`/`audio` — that is the door's own sentence when you send
a key it does not accept, and it is closed AND complete: the two sub-blocks refuse a key each
(`'abc' carries an unknown key; the stock abc block is {maxTokens, temperature, topP, topK,
repetitionPenalty, penaltyWindow}`; `generation` is {temperature, topP, topK, repetitionPenalty,
cfgScale}) and `topK`/`maxTokens`/`penaltyWindow` must be integers. The family's own defaults ride
dial-free rows as ever. (Measured on the plane: yue2 `music` and `t2m` rows both rendered files,
and every refusal above was provoked and quoted in `tools/deas_call.examples.md`.)

`audioFormat` (all three arms — YuE2, ACE-Step, ACE Music Flash) selects the saver's output
format: `{format, quality?}` where `format` is one of `flac` (the stock default, no quality),
`mp3` (quality `V0`|`128k`|`320k`, node default `V0`) or `opus` (quality `64k`|`96k`|`128k`|
`192k`|`320k`, node default `128k`). The block rides the intent verbatim into the saver node
(`SaveAudioAdvanced`); a quality beside `flac`, an unknown format or an off-ladder quality is
refused at the door by the same sentence the compiler gives.

ACE-Step music rows also admit `loras`: the video arm's
shape law — `{name, strength}` pairs, name = the FULL index name, the 12-hex handle or the
64-hex sha256, strength required, at most the run cap — plus the ACE struct's own facts,
named at the door: no `target` slot (its Lora counts `{name, strength}` only) and an empty
bag is invalid (the stock gate's word). The YuE2/stock music rows and the ACE Music Flash
rows keep refusing: their stock intents count no loras field.

---

### 3.9 Video post — the `videoPost` stages and the encode block [VID]

`videoPost` is a closed block carrying up to one of each stage — an EMPTY block is LEGAL (no
stage is enforced; `{"useMmap":true}` queues), and the refusal word answers an UNKNOWN key
(`videoPost needs upscaleModel, relayVsr, rtx, frameGeneration, loop or derope` — it names the
closed set; it does not demand a stage):

| stage | shape | notes |
|---|---|---|
| `upscaleModel` | a listed upscale model name | the spatial upscale seat |
| `rtx` | `{denoise?, deblur?, upscale?{mode,quality,scale 1..4 numeric, fractional legal}, chunkFrames?}` | quality words Low\|Medium\|High\|Ultra; `upscale` OPTIONAL (a denoise-only stage is legal); the NGX vendor wall — an NVIDIA plan, refused by its word before a card is spent |
| `relayVsr` | `{scale 2\|4, model, vae, detail? 0..1, memorySaver? bool}` | the generative upscale; REPLACES the model upscale and `rtx.upscale` (RTX denoise/deblur stay) |
| `frameGeneration` | `{engine rtx, multiplier 2..16, mode LOW\|MEDIUM\|HIGH}` or `{engine rife, multiplier 2..16, model}` | |
| `loop` | `{backend rife, model, audio}` or `{backend rtx, audio}` — audio `crossfade\|beat` | the seamless loop; the rife model must be a native `.safetensors` |
| `derope` | `{preset balanced\|max quality\|economy, inject 0.48\|0.7, lora?, keepBackground?, distilled?}` | `distilled: true` only without a `lora` |
| `useMmap` / `diskOutput` | boolean / `off\|auto\|always` | the whole-batch disk tier; `auto` falls back to disk when RAM cannot hold the batch |

The encode block `output` is stock's all-keys-or-absent combine row:
`{codec, container, bitDepth Auto|8-bit|10-bit, quality 0..51, audioCodec, audioBitrate,
saveFirstFrame, saveLastFrame}` with the defaults `{Auto, Auto, Auto, 20, Auto, 192k,
false, false}` — `quality` is the `videoCompression` dial's seat (0 = no compression), and
the defaults sheet writes this same complete block when an operator stores only the quality.
`enhancedPreview {model, decoder:"tiny"}` and `streamDecode` ride beside the stages (§3.6).

---

## 4. MATERIAL — inputs, outputs, and the shelves

### Uploads [ALL]

`POST /v1/uploads?kind=image|video|audio|mask` — body is raw bytes
(`Content-Type: application/octet-stream`). Optional query params: `?batch=<label>`, and the
`?subfolder=<path>&name=<file>` pair places the bytes at a CHOSEN shelf name (the answer's
`placement` echoes it). The answer:
`{placement, actual, kind, bytes}`. **Use the `placement` name the answer returns — never
guess the folder.** `kind=image/audio` land under `deas-inputs/`, `kind=mask` under
`deas-masks/`, `kind=video` at the input root (`deas-input-<uuid>.mp4`). Uploads ride the
canvas law (oversize images refused at the door). THERE IS NO DELETE DOOR: uploads (and
promoted copies) ACCUMULATE — the input shelf only grows; cleanup is an owner action (the
bench sweeps are the only reach, and they are hazards, below).

### The mask buffer, the mask painter and the colour painter — `docs/MASKS-AND-REGIONS.md`

The three doors of the mask/colour feature set — `POST /v1/masks` (the 10-slot buffer),
`POST /v1/masks/paint` (the server-side brush rasterizer) and `POST /v1/images/paint`
(the colour painter) — and their law packs live in **`docs/MASKS-AND-REGIONS.md`** §2-§4.
The bench hazard below still sweeps `deas-masks/` like every other file under the
input root.

### Listings & the files doors [ALL]

- `GET /v1/inputs` / `GET /v1/outputs` — the shelves (cap 500; `unlisted` counts folder
  shells, not missing files). Caveat: a root-placed `kind=video` upload may not appear in
  `GET /v1/inputs` — trust the upload answer's `placement`.
- `GET /v1/files/outputs/{*path}` and `GET /v1/files/inputs/{*path}` — the bytes (Range
  supported; the 200 carries content-type/length only — there is NO sha256 header; the
  bytes match disk by construction). BOTH are `{*path}` catch-alls: outputs takes an
  output-root-relative path of at most 8 `/` segments; inputs takes an
  input-root-relative placement of at most **10** segments (`MAX_INPUT_PATH_SEGMENTS`,
  derived from the placement grammar's own deepest form: `deas-inputs/` + 8 subfolder
  segments + one file name — so a painted image at `deas-inputs/paints/<sha256>.png` is
  servable). Each raw segment decodes ONCE, and a decoded segment carrying slashes splits
  like the literal form (the percent form `deas-inputs%2Fhero.png` still lands). The
  `{*path}` form is the ONLY files door on either shelf — `/v1/outputs/file?path=` does
  not exist (`ROUTE_NOT_FOUND` 404), and an empty path answers `ROUTE_NOT_FOUND` ("takes
  an input-root-relative path of one to ten segments" / "…one to eight segments"). An
  over-ceiling path and any traversal segment (encoded or literal) are refused (400
  `BODY_INVALID`): "the named path is refused (it spans 9 segments); the closed grammar
  allows at most 8 forward-slash-separated segments under the served root" (the inputs
  twin names 10 and adds "(the placement grammar's own deepest form is deas-inputs/ +
  8 subfolder segments + one file name)") / "contains an empty or traversal segment".
- Filenames follow your `outputPrefix`: `my-picture-00001.png`; re-using a prefix
  increments the counter (`-00002`, `-00003`, never overwrite); video outputs get a
  `-audio` suffix (`my-clip-00001-audio.mp4`). A `/` in `outputPrefix` nests:
  `"keeper/act1"` → `keeper/act1-00001.png`, and the files door serves that same path.

### Promote an output into an input [ALL]

`POST /v1/inputs/promote {"name":"<filename>","subfolder":"<optional, output-root-relative>"}`
— the closed grammar is `{name, subfolder?}`: bare `name` reads the OUTPUTS root, `subfolder`
reaches a NESTED output (the `outputPrefix` nesting above — those files can come back too). A
`placement` form is refused. The answer carries `name`; it then appears in `GET /v1/inputs`.

### ⚠ HAZARD: the `bench` doors

`POST /v1/inputs/bench` / `POST /v1/outputs/bench` (zero-key body) **sweep the WHOLE
root** — every file, other users' included — into `.bench/<YYYYMMDDTHHMMSSZ>/…`. Nothing
is ever deleted; rows still ACTIVE in the queue protect their files (`claimedByQueue`
refuses the sweep); terminal history never blocks it. Undo by moving the folder back.
Agents should not call these unless explicitly told.

---

## 5. COMPOSED WORKFLOWS

### 5.1 RefMods — trained identity bundles [H3]

1. `POST /v1/refmods { "name": "docG2-keeper", "description": "keeper identity",
   "images": [ "<placement>", "<placement>", "<placement>" ] }` → answer carries
   **`refmodId`** + `status:"queued"` (one id keys create, status, cancel).
2. `GET /v1/refmods/<refmodId>` → state at `refmod.state` (NOT a top-level `status`):
   `queued → running → done` (or `failed` + `error`, `cancelled`, `missing` for an id that is not
   a known bundle). No generate cycle needed — it trains while
   you queue other things.
3. Use it in `ref2va` rows / story `base`: `refmods:[{slot, name:"<name>" (the bare name
   this door took, or `"<name>.safetensors"` — both reach the same bundle), strength,
   description}]` (tested §3.7 — bundle rode a ref2va film fine).
4. `POST /v1/refmods/<refmodId>/cancel` → `{"cancelled":"running"}`, `{"cancelled":"queued"}` or
   `{"cancelled":"none"}` (normal when the bundle already finished). Terminal state reads
   `cancelled`. There is no list door for bundles — keep your `refmodId`; if it is lost the only
   read left is the filesystem (`<models root>/refmods/`). There is no delete door either: `DELETE
   /v1/refmods/<name>` answers `ROUTE_NOT_FOUND` (the path is served by GET), so retiring a bundle
   is a shelf-side action the operator takes by hand.

### 5.1b Dials — create a dial [H3]

LAW: a dial make is a **queue row** (`mode: "dialmake"`, H3-only, exactly like `refmod`) —
never post the maker graph to the backend outside the cycle. The maker loads the full H3
text encoder; outside the cycle's unload leg it starves the machine. The door validates and
ENQUEUES, and nothing is posted at enqueue time; the maker graph posts INSIDE the VRAM
cycle. No cancel door (the job is one encoder pass).

1. `POST /v1/dials` (or the queue row below) → the answer carries **`rowId`** (a
   queue row id) + `status:"queued"`. Keep the id; there is no list door.
2. `POST /v1/generate {"wait":"cycle"}` — the blocking call you MUST issue: it frees
   the model, drains the row (the maker graph posts then, under the cycle), and
   returns when the dial file exists.
3. `GET /v1/dials/<rowId>` → `dialMake.state`: `queued → running → done` (or
   `failed` + `error`, `cancelled`, `missing` for an id that is not a queue row). A
   saved `done` also carries **`dial`** — the `dials/<name>.safetensors` reference a
   rack row names (§3.6b). An empty `name` computes WITHOUT saving: `saved:false` and
   no `dial` key.

| key | law |
| --- | --- |
| `model` | required; the DIFFUSION MODEL the maker graph loads — one H3-stack model the backend lists, as a combo name folder-relative in the BACKEND'S OWN COMBO FORM: the on-disk separator, backslashes on Windows (`Minimax\\<file>.safetensors` in JSON). A forward-slash spelling is not that form and the loader's combo validation refuses it; a DIAL file path (`MiniMaxH3/h3_motion.safetensors`) is a different seat entirely |
| `pairs` | required; one pair per line `A \|\|\| B` — the DIRECTION LAW: `A` (left of `\|\|\|`) is the NEGATIVE pole, `B` (right) the POSITIVE pole; the vector is B−A, so positive strength moves the render toward the RIGHT side, negative strength toward the LEFT. Write the unwanted/counter state LEFT and the effect you want RIGHT, then run positive strength. (The studio dialog lays its boxes out negative-left and its composer emits `neg \|\|\| pos` — the wire's own order.) `#` starts a comment; at least one live pair |
| `name` | optional; letters/digits/`_`/`-`/spaces, max 80 (spaces are saved as `_`); empty name computes WITHOUT saving |
| `subjects` | **REQUIRED at the door — non-blank**: a row WITHOUT it, or carrying a blank one, is refused at the door with `Invalid dial make: subjects is required as a non-blank string - the maker node validates it, so a missing or blank subjects row would spend the whole cycle and die at backend validation`. One subject per line. **LAW (measured): there is NO `{subject}` substitution anywhere in the request grammar** — `pairs` and `subjects` ride VERBATIM to the maker node, so a pair carrying the brace sends the brace and the maker trains on the literal text. A literal `(subject)` or `[subject]` carries no special meaning either — plain text. |
| `inject` | optional; `post_refiner (hook)` (default) or `pre_refiner (LoRA file)` |
| `debias` | optional boolean (default `true`) |
| `nuisance_dims` | optional whole number 1–12 (default `3`) |
| `folder` | optional; an empty value is refused (`bodyInvalid`). **LAW (measured): the maker is pinned to one save folder — the models-library root** (`loras`), so the value that passes is that root or nothing at all; any other name refuses at the QUEUE: `Invalid dial make: folder 'dials' is not the pinned save folder 'Comfy Models/loras'; the dial is pinned to the models library root, so send that folder or none` (the folder name in the sentence is your library root, so quote it from your own box). Omitting the key is the portable form. The saved file lands in the `dials/` seat under that root (`loras/dials/<name>.safetensors`) |

Unknown keys are refused (closed set, the same validator the studio dialog rides —
`bodyInvalid` names the key). The mid-cycle wall stands: a dial create is refused
while a cycle is live (`CYCLE_IN_FLIGHT`) — a second drain must never start. The
same grammar takes the queue door directly — `POST /v1/queue
{"mode":"dialmake","model":…,"pairs":…,…}` (family omitted = H3; a foreign family is
refused) — and a `dialmake` row queues beside a live cycle like a `refmod` row,
draining inside the NEXT cycle. The row carries no render ladder: `turbo`, the model
resolver, `dials` and the slots are all refused by the row's closed grammar.

Seat law: the save is pinned to ONE root — the configured engine library root — which is
also the root the rack-row law reads from (`<models root>/loras/dials/<file>`, that same
`<models root>`); `GET /v1/scan` prints that root.

Cache law: `GET /v1/models?q=dials` is startup-cached — a dial this row makes is invisible
there until the operator door `POST /v1/models/refresh` republishes the shelf. There is no
`GET /v1/dials` lists the shelf (§3.6b); `GET /v1/dials/{rowId}` (the creation answer's id)
is the creation status.

Example:

```json
POST /v1/dials
{"model":"Minimax\\dasiwa_minimax_h3_ref2va_v5xs_pruned_graviton_turbo_int8_row-wise_convrot_runtime_mixed.safetensors","pairs":"a tense, tight face ||| a calm, relaxed face","subjects":"one face, front view","name":"calm dial"}
```

→ `{"ok":true,"rowId":"0f9e8d7c-1234-4abc-9def-0123456789ab","status":"queued"}`

then `POST /v1/generate {"wait":"cycle"}` → the row drains inside the cycle;
`GET /v1/dials/<rowId>` → `{"ok":true,"dialMake":{"state":"done","name":"calm
dial","saved":true,"dial":"dials/calm_dial.safetensors"}}`.

### 5.2 Continuity film — base + segments, ONE cycle, auto-joined [H3]

The whole film renders in ONE generate cycle, and the cycle assembles it: at the end of a
complete story drain the engine appends one model-free `h3-join` row (§5.3's recipe) so the
answer carries a single joined film — no extra call, and no separate join leg to ride. A
`full`-mode story's LAST clip already spans the whole timeline (§5.2 step 4), so both files
exist and the `H3_Joined_*` file is the canonical one.

1. Opening clip: any video mode (tested: a 73-frame `t2v`), its own cheap cycle.
2. `POST /v1/uploads?kind=video` (raw bytes) → lands at the input ROOT — `videos/prepare`
   reads ONLY root placements; a PROMOTED video sits under `deas-inputs/` and prepare
   refuses it, so for this chain upload it, do not promote it;
   `POST /v1/videos/prepare {"file":"deas-input-<uuid>.mp4"}` → the answer nests `prepared`:
   a FLAT FFmpeg probe (fps, hasAudio, dimensions, seconds, `sha256`) plus the 64-hex
   `sourceId` — nothing else (no chunk, segment or fingerprint fields). The answer's
   `nextMove` names the RAW continuation form — an `h3.continuity` block on a queued row.
   Do not hand-build it: the story door in step 3 is the documented path and mints exactly
   that continuity per step.
3. `POST /v1/videos/story` — `base` is the row template every step rides and
   **`base.mode` must be `"ref2va"`** (other base modes refused naming the
   `h3.continuity.durationSeconds` interlock). Each step is closed to SEVEN keys: `seconds`
   (int 1..=15), `action` (what happens, ≤50,000 chars), `prompt` (optional — when present it
   **replaces** `base.positivePrompt` for that step, it does not append: steps without one ride
   the base prompt, which stays REQUIRED), `overlapFrames` (one of 73|56|39|22|5),
   `useReferences` (bool), `outputMode` (`full`|`segment`, default `full`), `capture` (bool,
   default true for every step but the last). 1..=16 steps per story; unknown keys refuse BY
   NAME at body AND step level; `session` is a continuity id (alphanumeric `-` `_`, ≤80, never
   `_imports` EXACTLY (that name is the imports folder — `my_imports` is legal); `sourceId` is the
   exact 64-lowercase-hex the prepare answer returned. The base row must carry at least ONE
   reference (`images`/`videos`/`audio` or a `refmods` bag) — ref2va without one refuses at the
   row wall. Tested body:

```json
POST /v1/videos/story
{ "session": "docG2-film",
  "sourceId": "13395a87075b485da0fdfbdd14e2cdba6bed94d21d19590afed1172a722266c5",
  "steps": [
    { "seconds": 4, "action": "the keeper raises the lantern toward the rain-streaked window" },
    { "seconds": 4, "action": "the great lamp sweeps its beam across the black sea",
      "prompt": "the great lamp rotates, beam sweeping storm waves, wide shot" },
    { "seconds": 3, "action": "the keeper sits down beside the lamp, at rest" } ],
  "base": { "model": "<handle from GET /v1/models>", "family": "minimax-h3", "mode": "ref2va",
            "positivePrompt": "cinematic film scene, the weathered lighthouse keeper tends the great lamp",
            "refmods": [{ "slot": 1, "name": "keeper-identity", "strength": 1 }],
            "outputPrefix": "docG2-film", "frameRate": 24,
            "dials": { "width": 512, "height": 512, "steps": 8, "cfg": 1,
                       "sampler": "lcm", "scheduler": "beta" },
            "h3": { "audioVae": "Minimax\\minimax_h3_audio_vae_fp32.safetensors",
                    "shiftVideo": 10, "shiftAudio": 3 } } }
```

The story door answers `{ok, storyId, session, rows, nextMove}` (`rows` = the queue rows it
staged, in drain order; `nextMove` names the exact generate call to run and states that the same
drain auto-joins the segments into ONE film — scripts may match on it; the film still needs its
ONE generate call). **A session id appears ONLY in this answer (and in `GET /v1/jobs`): there is
no session-list door, so keep it.**

**SIBLING-CHAIN LAW:** every story-door call mints its rows at step_index 0 FROM THE
PREPARED SOURCE — separate calls on the same session make SIBLING continuations off the
source clip, NOT a chained A→B pair. There is no resume verb: the closed body grammar
`{session, sourceId, steps, base}` has no "continue where the last clip ended" form.

4. ONE `POST /v1/generate {"wait":"cycle"}` → chained renders; on disk:
   `docG2-film-00001-audio.mp4` (7.30 s) → `-00002` (11.55 s) → **`-00003` (14.375 s =
   the full film)**, and then the auto-join row, whose file is the film:
   `H3_Joined_<storyId>_<hex32>.mp4` (a 3-step `full` story answered four
   `done` rows — three clips plus the join — the joined film at 430 frames / 17.92 s; a
   2-step `segment` story's film at 328 frames = the root clip 124 + 102 + 102).
   **AUTO-JOIN LAW:** the join leg runs only when EVERY row of that story reached `done` in that
   drain AND the story made TWO OR MORE clips — a one-step story gets no join row, because its
   single segment is the film; a cycle that faulted (poison guard) or took a watchdog sever runs
   no join leg; a join failure rides the JOIN row alone (the segment rows keep their `done`
   posture, the poison counters are untouched), so an incomplete answer simply carries no film.
   `GET /v1/sessions/<session>` (case-sensitive id) shows
   `session.clips[]`; full-mode stories keep clip dirs even when `clips:[]` reads empty.
   Step length math: the door's frame math is NOT derivable from the seconds you send (a
   `seconds:1` step rendered 124 frames); clips overlap ~22 frames at the seams. Don't
   re-derive counts yourself, and don't promise a duration from the `seconds` field — the
   story door mints them.

### 5.3 Plain join (only if you have separate clips)

`POST /v1/videos/join {"kind":"files","files":[{"filename":"<INPUT-side placement name>"}, …]}`
(or `{"kind":"segments","session":"<id>","chain":[<clip ids>]}`). **SEGMENTS-ARM CHAIN LAW**
(measured, both refusals quoted): the chain is a continuation chain in CHRONOLOGICAL
parent→child order and it must LEAD WITH THE SESSION'S ROOT (`import_…`) clip — newest-first
answers `ValueError: Alternative takes or wrong order; not a continuation chain.`, and a
`segment`-export story joined without its root answers `ValueError: Incomplete export coverage;
select the missing prefix/segments.` Read `GET /v1/sessions/<id>` for the clips and their
`parent` links before you build a chain. — model-free assemble row
(tested: ~41 s for two clips). LAW: `files` rows name INPUT-side placements (a
`deas-input-*.mp4` from uploads); an output-side name queues but ends `failed` at the
assembler (`Media file is missing or outside its allowed directory`). The assembler
ACCEPTS input-root placements AND promoted `deas-inputs/` placements — its allowed
directory is WIDER than `videos/prepare`'s. Output: `H3_Joined_<filenamePrefix>_<hex32>.mp4` on
the output shelf — `filenamePrefix` defaults to `H3_Joined_<sha of the join body>` on this door
and is `H3_Joined_<storyId>` on the §5.2 auto-join leg. The join door answers the ordinary row
receipt — the assembled row rides the queue, so close it with one
`POST /v1/generate {"wait":"cycle"}`. APPLICABILITY: use this door only for separate clips a
story did NOT produce, or to re-join an existing session after a join row failed — a §5.2 film
auto-joins at the end of its own drain (§5.2 step 4).
**CODEC LAW (expected, now documented):** the assembler's re-encode path writes **H.264**
(`libx264`, assembly.py `_write_reencode`) even when the source clips are **AV1** — the H3
export default — so a joined film is NOT a bit-identical remux of its clips; the join is a
transcode. The lossless `copyVideo` arm copies packets only when every clip carries the
SAME copyable codec (h264/hevc/av1/vp9) and identical encoder settings; mixed or
non-copyable clips fall back to the h264 re-encode. Audio is re-encoded to AAC once so the
seams stay gap-free. Nothing about this is a fault — it is the assembler's shipped physics.

### 5.4 Family+mode defaults — save, overwrite, reset [ALL]

- `GET /v1/defaults` — `{ok, stock, configurable, preview}`: the stock seed view, the
  configured sheet (`{combos,families,global,version}`, `null` when none stored) and the
  resolved preview (`{scope, family, mode, fields}`). A CORRUPT stored sheet does NOT
  refuse the GET: the same shape answers with `configurable: null` plus `configurableError`
  naming the fault.
- Preview resolution: `GET /v1/defaults?family=krea-2&mode=t2i` — per-field values +
  source words.
- **SAVE/SET:** `POST /v1/defaults {"confirm":true,"key":"krea-2:t2i","dials":
  {"steps":12,"cfg":1.0,"width":768,"height":768}}`. Three-state merge: a value SETS,
  `null` CLEARS (falls back to stock), an **absent field KEEPS**. The answer carries the
  configured sheet after the merge. Writes are range-checked AT THE WRITE (`width:30000`
  → 400 there, never in a render). Writes also REFUSE mid-cycle (409 `CYCLE_IN_FLIGHT`) and are
  capped at 64 KiB; the load-merge-validate fails CLOSED — a CORRUPT existing sheet (or a merge
  that breaks the law) answers 400 `BODY_INVALID` naming the file and the fault, and ONLY a
  plane-side disk-WRITE failure answers 503 `MAINTENANCE_ACTIVE` (owner-class).
- **OVERWRITE:** POST the same `key` again with `{"steps":20}` — `steps` changes,
  `cfg/width/height` survive (proven).
- **USE:** queue a row of that family with NO dials at all — e.g. `{"model":
  "<handle from GET /v1/models>", "mode": "t2i", "positivePrompt": "…", "outputPrefix": "…"}` — every
  sheet value rides with `source:"combo"`; tested render: 768×768 from the sheet alone.
- **RIDE LAW:** a row that OMITS a dial or knob the sheet sets — e.g. an image row with no
  `imageCompression` — RIDES the stored sheet value; a row overrides only what it names.
  §5.4 + §5.4b are the canonical home of every defaults-sheet key.
- **RESET to baseline:** `null` every field you set —
  `{"confirm":true,"key":"krea-2:t2i","dials":{"steps":null,"cfg":null,"width":null,"height":null}}`
  → the next dial-free row resolves all `stock` again (proven). Caveat: there is no
  key-removal verb — the emptied `"krea-2:t2i":{}` entry stays in the sheet, behaviorally
  identical to absent.

### 5.4b Sheet knobs — encode dials and post-leg switches [ALL]

Besides the eleven dials, `POST /v1/defaults` stores five KNOBS. They ride the same ladder
(combo → family → global), obey the same three-state merge, are range- and shape-checked AT
THE WRITE, and appear in the preview with the tier word that supplied them. The RIDE LAW
itself — a row omitting a stored knob RIDES the sheet value — is §5.4:

| key | arm | value | what it does |
|---|---|---|---|
| `imageCompression` | [IMG] | int `0..=100` (floor 44) | the webp encode dial; **0 lossless, 100 maximum loss** |
| `videoCompression` | [VID] | int `0..=51` (stock 20) | the video combine block's `quality`; same direction |
| `refine` | [IMG] | object `{width,height,denoise,upscaleModel?,sigmas?,tiled?}`; `tiled` is `{tileWidth,tileHeight,overlap}`, not a boolean | storing it ENABLES the refine pass, `null` disables it |
| `upscaleModel` | [IMG `upscale` mode] | a listed upscale model name | the model the `upscale` mode REQUIRES, so a dial-free upscale row becomes possible |
| `latentUpscale` | [H3 still + VID] | the family's own recipe: `{model, scale, steps, denoise}` on minimax-h3, or `{model, regenerate{…}}` for Hi-Res Regenerate (`ltx-2`: `{model, scale}` at exactly 2) | storing it ENABLES the latent pass, `null` disables it |

```json
{"confirm":true,"key":"minimax-h3:t2v",
 "dials":{"imageFormat":"webp","videoCompression":19,
          "latentUpscale":{"model":"minimax_h3_latent_upscaler_3d_conv_v1_bf16.safetensors","scale":2,"steps":8,"denoise":0.5}}}
```

The walls, in the door's own words (all answered at the write, never in a render):

- a knob the combo cannot run is refused naming the arm: `dials.imageCompression is
  image-arm vocabulary; 'minimax-h3:t2v' runs the video-arm recipe, so the key has no
  meaning in this combo`;
- a knob the mode forbids is refused naming the key: `mode 't2i' does not run key
  'upscaleModel'; it would trip the stock compiler's pairing laws`;
- a stored block is held to the SAME shape law a row's block answers (`refine keys are
  width, height, denoise, upscaleModel, sigmas, tiled`);
- a latent pass that is not the family's recipe is refused naming the recipe: `dials.latentUpscale
  cannot be stored for 'minimax-h3:i2i': latentUpscale: the stock compiler owns this key's recipe
  per family - minimax-h3 runs either {model, regenerate{...}} (Hi-Res Regenerate) or {model,
  scale, steps, denoise}, ltx-2 runs {model, scale} at exactly 2`. This is the compiler's OWN
  predicate, shared with the row path; a value a sheet stored before the law is dropped from
  the row with its reason named rather than turned into a doomed render;
- an out-of-range encode dial is refused naming the direction: `dials.imageCompression must
  be an integer 0..=100 (0 lossless, 100 maximum loss)`, `dials.videoCompression must be an
  integer 0..=51 (the video combine block's quality: 0 best, 51 worst)`;
- a refine block is held to the compiler's whole VALUE law, not just its key set: `Invalid refine:
  aligned size, denoise in (0, 1], optional listed upscale model, sigmas exactly with the first
  pass, tiled {tileWidth, tileHeight, overlap} aligned to 8 with overlap below the tile`.
  The door's narrower sentences (edges, the 16.7M ceiling, `refine.denoise`, the listed model
  name) answer first when they are the fault. More walls answer at the QUEUE, before
  `generate` is ever called, and at the defaults write:
- a `refine.tiled` on a family whose **image recipe is temporal-latent** (`anima`, `krea-2`,
  `minimax-h3`, `minimax-h3-hyperflow`) is `MODE_UNSUPPORTED`: `Invalid refine.tiled: tiled diffusion
  does not support temporal latent families - this row resolves to a temporal-latent image recipe;
  drop refine.tiled (the refine pass runs untiled) or pick a family whose image recipe is not
  temporal`. The recipe is resolved by the compiler's own chain (`jobs::image_recipe_of`), so the door
  cannot disagree with PREPARE;
- a model **file** the models library does not have — the `upscale` leg's `upscaleModel`, a
  `refine.upscaleModel`, or a `latentUpscale.model` — is `MODEL_MISSING` (422), naming the seat,
  the folder (`<models root>/upscale_models`, `<models root>/latent_upscale_models`) and the name.
  `interpolation` is exempt (a regenerate-only take pins the kernel, not a file); when no models
  root is readable the row is refused as `MAINTENANCE_ACTIVE`, because the door cannot prove the
  file is there.
- the same shelf law also answers at the **defaults write**: storing an `upscaleModel`, a
  `refine.upscaleModel` or a `latentUpscale.model` the library provably does not have is refused where it
  is typed (`dials.upscaleModel: <name> … looked in \`<models root>/upscale_models/\``), because a stored
  default is the shape of every dial-free row of its scope. One deliberate asymmetry: at the write an
  unreadable models root is **not** a refusal — the settings surface must not require the owned
  environment to be open — while the queue wall keeps the strict posture;
- the queue **receipt** names what the row will actually run: a row that supplies its own `upscaleModel`,
  `refine` or `latentUpscale` is echoed with source `request`; a value that came from the sheet keeps
  `combo`.

Two laws worth knowing before you rely on a stored key. A stored `upscaleModel` makes the
`upscale` leg possible, and because stock demands `inputResize` whose dimensions plus
padding equal the canvas, the door WRITES that resize for a model that came from the sheet
(the resolved canvas, unpadded, `crop:"disabled"`); a row that names its own model still
owes its own resize. A stored `latentUpscale` rides only the rows that carry the `h3Edit`
partner stock pairs it with — on the others the door drops it and the row's `resolved`
envelope says so (`the sheet stores the H3 latent pass, but this row carries no h3Edit to
pair it with`).

**What is deliberately NOT on the sheet:** prompts, input images, masks, reference files,
RefMod bags, model identity and `outputPrefix`. Those are content, and content is sent
intentionally with each queue — a stored default would render a row against material nobody
sent it.

---

## 5.5 MOVIES — the Movie Maker surface [MOV]

The Movie Maker wizard edits a versioned movie manifest (story, media pool, scenes, music,
score) through the native movie store. Eleven doors expose that surface: the manifest's own
crud, the studio's three action cards (plan, music, mix) plus the film-plan read, and the
studio's whole editing surface (scene, media, render, check). Every bound is the studio's own
— `movie_store::problem` for the manifest schema, the family data for the segment limits,
`MUSIC_TEXT_LIMITS`/`MIX_LIMITS` for the music and score cards, `movieManifest.ts` for every
scene/media/render law — so the API and the studio can never disagree.

| door | verb | what it answers |
|---|---|---|
| `/v1/movies` | GET | the saved-movie listing: `{ok, count, movies:[{id,title,items,targetSeconds,updated}], damaged}` — damaged files counted, never listed |
| `/v1/movies` | POST | create/update: the body IS the manifest, validated by the store's own schema and written atomically; answers `{ok, id}` |
| `/v1/movies/{id}` | GET | the manifest verbatim plus `scenesSeconds`, `musicOn`, `filmClip`, `scoredClip`, and path-free identity rows for every model the manifest names (when the library index reads) |
| `/v1/movies/{id}/plan` | POST | without `plan`: the planner request facts; with `plan`: validated and applied; `wanted` sets/clears what the plan is asked for |
| `/v1/movies/{id}/music` | POST | the music card's settings: on/off, song/instrumental, preset, bpm, language, lyrics, style, LoRAs, file (`null` clears it) |
| `/v1/movies/{id}/assemble` | POST | the film plan: ordered clips (or the missing ones with why), `expectedSeconds`, and the exact `h3-join` intent |
| `/v1/movies/{id}/mix` | POST | the score card's mix: mode, levelDb, duckDb, fadeSeconds |
| `/v1/movies/{id}/scene` | POST | one scene's whole editing surface: patch fields + ops add/remove/move/missing |
| `/v1/movies/{id}/media` | POST | the media pool's ops: add/remove/note/assign/everywhere/move/bulk |
| `/v1/movies/{id}/render` | POST | the movie's render settings: source, model, resolution, steps, cfg |
| `/v1/movies/{id}/check` | GET | the store's file check: which files the movie points at are gone |

**The manifest** is the studio's schema verbatim: `version` 1, `id` (1–80 of
`[A-Za-z0-9_-]`), `title`, `targetSeconds` (>0), `aspect`, optional `media` pool (≤32, no
duplicate paths, each `{path, media:image|video|audio, note?, role?, label?, placedBy?|'plan', everywhere?, instructions?, who?, whoAxis?, boxes?}`), optional `render`
(`{source:'movie'|'generate', model?, resolution?, steps? 1..150, cfg? 0..30}`), optional
`wanted` (`{seconds? ≤900, scenes? 1..60}`) and `items` (≤400). An item is one of the seven
kinds `brief|story|voice|music|segment|assemble|score` with `deps` (≤32, no cycles), a
revision history (≤20), and the kind's own fields: a segment carries `seconds`,
`continuous`, `blend` (0.25–3, never with `continuous`), `inputs` (first/last/source + ≤16
references with the full Director options), `dialogue` (≤32), `model`, `loras` (strength
-4..4), `sampling`; a music item carries `lyrics` (≤4000), `bpm` (10–300), `language`
(2–8 lower-case letters), `preset`, `vocals`, `file`, `enabled`; a score item carries `mix`
(`{mode:'mix'|'h3-reference', levelDb -40..6, duckDb 0..30, fadeSeconds 0..10}`).

**Minimal — save a movie and read it back:**

```
POST /v1/movies
{"version":1,"id":"my-film","title":"My film","targetSeconds":10,"aspect":"16:9",
 "items":[{"id":"brief","kind":"brief","title":"My film","deps":[],"state":"planned",
           "text":"a story","revision":1,"revisions":[{"n":1,"text":"a story"}]}]}
→ {"ok":true,"id":"my-film"}
GET /v1/movies/my-film
```

**Full options — plan, music, assemble, mix:**

```
POST /v1/movies/my-film/plan
{"mode":"suggest"}                      → the request facts: segmentLimits (min 2, max 15,
                                          step 0.5, family minimax-h3), segmentMax 60,
                                          wanted, story, media pool with m-ids, scenes,
                                          musicOn, nextMove
POST /v1/movies/my-film/plan
{"mode":"suggest","plan":{"lore":"...","segments":[{"title":"...","prompt":"...",
  "seconds":5,"continuous":false,"dialogue":[],"inputs":[{"media":"m1","role":"reference"}]}]},
 "options":{"rewriteMade":false,"replan":true,"rePlaceMine":false}}
→ {"ok":true,"id":"my-film","mode":"suggest","segments":1,"targetSeconds":5}
POST /v1/movies/my-film/music
{"on":true,"vocals":false,"preset":"cinematic-orchestral","bpm":90,"language":"en",
 "lyrics":"","style":"","loras":[{"name":"x.safetensors","strength":1}],"file":"R:/m/t.wav"}
→ {"ok":true,"id":"my-film","musicOn":true,"music":{...},"score":{...}}
POST /v1/movies/my-film/assemble
→ {"ok":true,"clips":[...],"expectedSeconds":10,
   "nextMove":{"recipeId":"h3-join","version":1,"h3":{"join":{"kind":"files",...}}}}
POST /v1/movies/my-film/mix
{"mode":"mix","levelDb":-14,"duckDb":12,"fadeSeconds":2}
→ {"ok":true,"id":"my-film","mix":{...}}
```

**Full options — the editing doors (scene, media, render, check):**

```
POST /v1/movies/my-film/scene
{"id":"seg-1","patch":{"seconds":6,"text":"a new prompt","continuous":false,
  "blend":1,"dialogue":[{"speaker":"A","line":"hi"}],"entry":"","exit":"",
  "model":"h3.safetensors","loras":[{"name":"x.safetensors","strength":1}],
  "sampling":{"steps":20,"cfg":4},"remake":false,"forged":false,"locked":false,
  "inputs":{"first":{"path":"R:/a/hero.png","media":"image"}}},"force":false}
→ {"ok":true,"id":"my-film","scene":{...},"targetSeconds":6}
POST /v1/movies/my-film/scene
{"op":"add","after":"seg-1","seconds":5}
→ {"ok":true,"id":"my-film","scene":null,"targetSeconds":11}
POST /v1/movies/my-film/scene
{"op":"remove","id":"seg-2"}
POST /v1/movies/my-film/scene
{"op":"move","id":"seg-2","before":"seg-1"}
POST /v1/movies/my-film/scene
{"op":"missing","ids":["seg-1"]}
POST /v1/movies/my-film/media
{"op":"add","items":[{"path":"R:/a/new.png","media":"image","note":"a picture"}]}
POST /v1/movies/my-film/media
{"op":"assign","path":"R:/a/hero.png","scenes":["seg-1"],"role":"reference","label":"character-1"}
→ {"ok":true,"id":"my-film","refused":[]}
POST /v1/movies/my-film/media
{"op":"everywhere","path":"R:/a/hero.png","on":true}
→ {"ok":true,"id":"my-film","skipped":[]}
POST /v1/movies/my-film/media
{"op":"bulk","paths":["R:/a/hero.png"],"action":{"kind":"label","label":"character-2"}}
→ {"ok":true,"id":"my-film","skipped":[],"refused":[],"full":[]}
POST /v1/movies/my-film/media
{"op":"move","path":"R:/a/clip.mp4","to":0}
POST /v1/movies/my-film/media
{"op":"note","path":"R:/a/hero.png","note":"the hero's look"}
POST /v1/movies/my-film/media
{"op":"remove","path":"R:/a/new.png"}
POST /v1/movies/my-film/render
{"source":"movie","model":"h3.safetensors","resolution":"720p","steps":20,"cfg":4}
→ {"ok":true,"id":"my-film","render":{...}}
GET /v1/movies/my-film/check
→ {"ok":true,"id":"my-film","missing":[...],"checked":3,"truncated":false}
```

**The scene door's law.** `patch` fields mirror the studio's item laws: `seconds` (>0, family
min–max), `text` (prompt, ≤ 4000), `continuous` (bool; the first scene never), `blend`
(0.25–3, never with `continuous`), `dialogue` (≤32 lines, speaker ≤80, line ≤1000, delivery
≤200), `entry`/`exit` (≤20000), `model` (1–300, no NUL), `loras` (unique names 1–300,
strength -4..4), `sampling` (steps 1–150, cfg 0–30), `remake` (only true, only a made,
unlocked scene), `forged` (only true), `locked` (bool), `inputs` (the full
`sceneInputsProblem` law: first/last/source exactly `{path, media}`; refs ≤ 16 with
mediaMode video/audio/video_audio, second 0–3600, strength 0–10, trims 0–36000, videoRole
motion/one_motion, label ≤40, instructions/keep/drop/description ≤4000, people bounds).
Every revise refuses a locked scene unless `force`. Ops: `add` (≤60 scenes, the new scene
takes the media kept in every scene), `remove` (never locked), `move` (the seamless chain
moves with it; the film goes outdated), `missing` (the named scenes go back to not made).

**The media door's law.** Ops mirror the studio's pool laws: `add` (≤32 unique paths,
note ≤2000), `remove`, `note` (≤2000), `assign` (first/last need a picture, source a clip;
a scene that would mix frames with references is refused and named), `everywhere` (a
reference kept in every scene; the scene's frames become references), `move` (the pool
order; the planner's m-ids follow it), `bulk` (role/label/instructions/scene/auto/
everywhere/remove with skipped/refused/full reports).

**The render and check doors.** `render` validates `renderProblem` (source movie|generate,
model 1–300 no NUL, resolution 1–20 chars) and clamps steps 1–150 / cfg 0–30. `check` runs
the store's own file check (metadata only, ≤2000 checks) and names the missing files.

**The plan door's law.** `mode` is `suggest` (the planner proposes the scene list) or
`write` (it writes the user's scenes, keeping their number, lengths and inputs — a count
mismatch is refused). A plan holds at most 60 segments; a suggested segment's `seconds`
must sit inside the family's own bounds (MiniMax H3: 2–15 s); `continuous` is false on the
first segment; a segment's `transition` word (`seamless|cut|blend`) wins over `continuous`,
and `blend` rides only a `blend` transition (0.25–3 s, default 1); dialogue lines carry a
speaker ≤80 and a line ≤1000. Pool media are named `m1…` and a role is `reference|first|last`
(a non-picture frame becomes a reference, as the studio's warning law says; media the user
placed are binding and never moved; a medium kept in every scene makes every scene a
reference scene). The body's `wanted` (`{"seconds": ≤900, "scenes": 1–60}`) sets or clears
what the plan is asked for — it steers the next suggestion and never goes stale. Applying
runs the studio's `applyPlan`: the lore rides the story item, scenes take the plan's text by
position (locked and made scenes are kept unless `rewriteMade`), the plan's placements
merge into the scene's own references within MiniMax H3's counts (≤12 items, ≤9 pictures,
≤3 clips, ≤3 sounds), surplus scenes without inputs go, the final film depends on every
scene, the music fills only empty fields, media kept in every scene go into every scene the
plan made (their frames become references), and `targetSeconds` re-sums. `options.replan`
(default true for `suggest`) lets the plan re-place media it placed before; `rePlaceMine`
also frees the user's own placements.

**The plane never runs the studio's LLM planner, its Prompt Forge pass or its FFmpeg
stitch.** Without a `plan` the plan door answers the request facts so the caller composes
the LLM call itself; `assemble` answers the join intent for `POST /v1/videos/join` — and its
`note` says the join's files are placement names: copy each clip into the backend Input
folder and upload it before the join runs, the raw paths are not runnable as-is; the music,
mix, scene, media, render and check doors mutate the manifest (or read it) only.

**Refusals** ride the closed taxonomy: an unknown id is `routeNotFound` 404, a schema-bad
manifest or plan is `bodyInvalid` 400 (each naming its law), an over-8-MiB body is
`capExceeded` 413, an unwritable store is `maintenanceActive` 503.

---

## 5.6 LLM — the LLM backend exposed [LLM]

The studio reaches its LLM through the native commands `native_llm_read`,
`native_llm_models` and `native_llm_generate`, which read the saved `deas-llm.json` from
the approved environment and call the configured provider (local GGUF, Ollama or
OpenAI-compatible). These two doors expose the SAME seam to an agent: the plane never
re-decides the provider — it reads the saved config and calls the studio's own
`llm::read` / `llm::models` / `llm::generate`, so the API and the studio can never
disagree. The LLM cycles with the box's engine automatically: the guard's VRAM handoff
unloads the serving engine before a render and restores it after, exactly as it does for
a queue row.

| door | verb | what it answers |
|---|---|---|
| `/v1/llm` | GET | the saved provider (`local`\|`ollama`\|`openai`), `baseUrl`, `apiKeySet`, the available `models` (`{id,name,provider}`) and `warnings` — read from the approved environment's `deas-llm.json` through `llm::read`/`llm::models`; read-only |
| `/v1/llm/generate` | POST | one completion through the configured backend: body `{model, provider?, system?, prompt, maxTokens?, temperature?, contextTokens?, json?}`; answers `{ok, text, backend}` |

**The request law is the studio's own `llm::validate_request`:** `prompt` nonempty;
`system`+`prompt` together ≤128 KiB and without NUL bytes; `maxTokens` 1–4095 (default
1024); `temperature` finite in [0,2] (default 0.7); `contextTokens` one of
4096/8192/16384/32768 (optional); `provider` one of `local|ollama|openai` (optional,
default `openai`); `json` a boolean (optional, default false — ask the backend for JSON
out). `model` is required — a model id from `GET /v1/llm`. The wire body is capped at
256 KiB (`capExceeded`), and a missing approved environment is `maintenanceActive` 503
("open an owned environment first").

**Minimal — list the backend, then one completion:**

```
GET /v1/llm
→ {"ok":true,"provider":"ollama","baseUrl":"http://127.0.0.1:11434","apiKeySet":false,
   "models":[{"id":"qwen2.5:7b","name":"qwen2.5:7b","provider":"ollama"}],"warnings":[]}
POST /v1/llm/generate
{"model":"qwen2.5:7b","prompt":"Say ok."}
→ {"ok":true,"text":"ok","backend":"ollama"}
```

**Full options — system, caps, context and JSON out:**

```
POST /v1/llm/generate
{"model":"llama-3-8b","provider":"local","system":"You are a planner.",
 "prompt":"Outline three scenes.","maxTokens":2048,"temperature":0.4,
 "contextTokens":8192,"json":true}
→ {"ok":true,"text":"{...}","backend":"local"}
```

**Refusals** ride the closed taxonomy: a bad body (missing `model`/`prompt`, an
off-law `maxTokens`/`temperature`/`contextTokens`, a >128 KiB or NUL-bearing text) is
`bodyInvalid` 400 naming its law; an over-256-KiB wire body is `capExceeded` 413; an
unreadable `deas-llm.json`, an unreadable model list or a refused generation is
`maintenanceActive` 503 with the reason.

---

## 6. APPENDICES

### A. Door cheat table

Live authority: `GET /v1/routes` (every door's method, path, lane and purpose — the body
grammar lives in this doc and in the 400/422 hints; the masks, the two painters and
`regions` in `MASKS-AND-REGIONS.md`). The everyday
ones: `GET /v1` (plane info) · `/v1/health` · `/v1/status` (lanes + embedded
`cycle.report`) · `/v1/families` · `/v1/models?q=` · `/v1/models/status` ·
`/v1/resolve/<handle|full-name|absolute-path-percent-encoded>` (the absolute-path form DOES
resolve when you know the path — and `GET /v1/scan` prints the models root) · `POST /v1/queue` · `GET /v1/queue` (the DURABLE JOURNAL —
terminal rows included; "empty" = zero queued/running rows; clean bad rows before cycling) · `DELETE /v1/queue/{id}` · `POST /v1/generate`
(`wait|key` only) · `GET /v1/cycle` · `GET /v1/jobs` (recent window; older ids answer
`JOB_UNKNOWN` 503 — not a server fault) · `GET /v1/jobs/{id}` · `POST /v1/jobs/{id}/cancel`
(scoped cancel of one live row's job; on a TERMINAL row it answers 200 `{"ok":true}` — a
NO-OP, not a refusal) · there is NO per-row resume
verb (`POST /v1/jobs/{id}/resume` = ROUTE_NOT_FOUND 404, "the /v1 surface is closed by the
route index") · `GET /v1/resume` (the ONLY resume door — restore-watch posture:
`notWatched|probing|settling|ready|failed|unconfigured|debtOutstanding`) ·
`GET /v1/outputs/{id}/{index}` (one output as a JSON preview, `bytesBase64`) · `GET /v1/history` (stock
job records, NOT cycles) · `/v1/inputs`,`/v1/outputs` · `/v1/files/*` ·
`POST /v1/uploads?kind=` · `/v1/masks` (POST `?lane=` slot write · GET the full 20-slot table · GET `/{lane}/{slot}` the bytes) · `/v1/masks/paint` (POST the server-side brush rasterizer — the closed JSON spec, WHITE=EDIT, the resolved spec in the answer) · `/v1/images/paint` (POST the server-side colour painter — composite agent colours over an existing input, no model/card/cycle, the painted placement is already an input at `deas-inputs/paints/<sha256>.png`, the resolved spec in the answer) · `POST /v1/inputs/promote` · `/v1/refmods*` · `/v1/dials` (POST create · GET `/{id}` status) ·
`POST /v1/videos/prepare|story|join` · `/v1/movies` (GET the saved listing · POST the manifest save · GET `/{id}` the manifest plus derived facts · POST `/{id}/plan|music|assemble|mix` the studio's action cards — §5.5) · `/v1/llm` (GET the saved provider/endpoint/models+warnings · POST `/v1/llm/generate` one completion through the configured backend — §5.6) · `GET /v1/sessions/{id}` (an UNKNOWN session id answers
200 with an EMPTY view `{ok, session:{clips:[],latestId:null}}` — not not-found; and NO
undo/revert door exists anywhere on /v1: the only "undo" is the manual bench restore, moving
the folder back — an owner action, §4 HAZARD) ·
`/v1/defaults` (GET/POST — companion-tool form: `python tools/deas_call.py defaults show` for the
whole sheet, `defaults show --key <family>:<mode>` for one combo's preview resolution) ·
`GET /v1/errors` (serves `{code,reason,status}` per word) · `GET /v1/openapi.json` (an OpenAPI 3.1 skeleton built from the route index and the error taxonomy) · `POST /v1/queue/clear` (flips every still-queued row to cancelled; draining and terminal rows stay the drain's. The RAW
DOOR HAS NO GATE — zero-key body, any phase; the confirm gate is CALLER-side: `deas_call.py
queue clear` refuses without `--yes`/`--confirm`). Operator/debug doors exist (`/v1/scan`, `/v1/fingerprint`,
`/v1/models/refresh`, `/v1/watchdog/sever`, `/v1/free`, `/v1/stop`) — read before use.

### B. Every dial & control key (superset)

| name | tag | where | range / words |
| --- | --- | --- | --- |
| `width`,`height` | [ALL] | dials | 8..8192 ×8-aligned, product ≤16,777,216 |
| `steps`,`cfg` | [ALL] | dials | finite; family defaults via `/v1/families` |
| `sampler`,`scheduler` | [ALL] | dials | must exist on the backend; `euler`/`simple` always safe |
| `negativePrompt` | [ALL] | dials | text (moss prefill exists in family defaults); the H3 video arms compile NO negative node — a negative on an H3 row queues and is never compiled |
| `denoise` | [IMG i2i-family, H3-still] | dials | [0,1]; REQUIRED on i2i/inpaint/h3Edit rows; PINNED to 1 on a `h3Edit.ref2img` row |
| `imageFormat` | [ALL] | dials | `png` \| `webp` |
| `seedMode` | [ALL] | dials | `fixed` \| `random` |
| `options` | — | dials | door-served grammar (`attention|sage|cache|compile|vaeTile`) is backend-patch vocabulary, not stable row API — leave unset |
| `imageCompression` | [IMG webp] | top-level on a row, **dials on the sheet** | int 0..=100 (floor 44); 0 lossless, 100 maximum loss |
| `videoCompression` | [VID] | **sheet only** | int 0..=51 (stock 20); the row's `output.quality`, same direction |
| `refine` | [IMG `refine` mode] | top-level on a row, **dials on the sheet** | `{width,height,denoise,upscaleModel?,sigmas?,tiled?}`; storing it enables the pass |
| `upscaleModel` | [IMG `upscale` mode] | top-level on a row, **dials on the sheet** | a listed upscale model; the door derives the paired `inputResize` for a sheet-supplied model |
| `latentUpscale` | [H3 still, VID] | top-level on a row, **dials on the sheet** | the family's recipe: `{model, scale 1..=8, steps, denoise}` or `{model, regenerate{…}}` (ltx-2: scale exactly 2); storing it enables the pass |
| `seed` | [ALL] | top-level | integer |
| `loras` | [ALL] | top-level | ≤1024 `{name FULL/handle/sha, strength}` — strength REQUIRED; ACE-Step music admits it (no `target`, non-empty bag — §3.8); YuE2 music + Flash refuse (no struct field) |
| `sigmas` | [IMG] | top-level | length = steps+1, validated at prepare |
| `skipLayers` | [FAM] | top-level | family-specific words |
| `inputImage`,`inputMask` | [IMG] | top-level | placement names |
| `maskBlur` | [IMG] | top-level | int 0..31 |
| `inpaintCrop` | [IMG] | top-level | 6-key object |
| `inputResize` | [IMG] | top-level | `{width,height,crop:"center"|"disabled",pad?}` (dims + pad = canvas edge); refused BY NAME on the Director still arm |
| `upscaleModel` | [IMG] | top-level | models-door name |
| `refine` | [IMG] | top-level | `{width,height,denoise}` + dials.denoise pairing |
| `h3Edit` | [H3 image] | top-level | `{shiftVideo,shiftAudio}`; denoise REQUIRED; `ref2img:true` opts into the Director still arm, which adds `{audioVae}` (paired with `ref2img`) and may carry `refmods` (`refmods` without `ref2img:true` is refused) |
| `rtxPost` | [IMG all] | top-level | `{denoise?, deblur?, upscale?{mode:"VSR"|"High Bitrate"|"Streaming Medium"|"Streaming Ultra", quality, scale 1..4 numeric, fractional legal}, chunkFrames?}`; any image family; refuses BY NAME rows carrying `refine`/`inputResize`/`inpaintCrop`/a reshaping `latentUpscale` (§3.5b); NVIDIA-plan-gated; the RESULT canvas obeys the stock law |
| `videoPost` | [VID] | top-level | the closed stage block (§3.9): `upscaleModel`, `rtx`, `relayVsr`, `frameGeneration`, `loop`, `derope`, `useMmap`/`diskOutput` |
| `output` | [VID] | top-level | the encode block, all-keys-or-absent: `{codec, container, bitDepth, quality 0..51, audioCodec, audioBitrate, saveFirstFrame, saveLastFrame}` |
| `abc` / `sourceAudio` / `audioEncoder` | [MUS] | top-level | the closed music set beside the dials |
| `inputLayers` | [IMG] | top-level | 1..4 `{image,x,y,width,height}` layer skips (x/y bounded by 8192) |
| `lyingSigma` | [H3 still] | top-level | the live H3 schedule dial (the family cards never listed it) |
| `wildcard` | [ALL] | top-level | the wildcard rule set (the pack's preset-prompt builder rules) |
| `componentOverrides` | [IMG] | top-level | the row-level stamp waiver: `{textEncoders, vaes, audioVaes, textProjections}` — exactly four slot BOOLEANS; a `true` slot accepts its selected component file without the family's verified architecture stamp (the owner panel's law, row-level; refused BY NAME on video/music rows). The SETTINGS-file lever of the same name (family → slot → file in `deas-agent-settings.json`) is the resolver's pin — see Model identity & the component slots |
| `latentUpscale` | [H3 image] | top-level | `{model,scale,steps,denoise,advanced?}` OR `{model,regenerate:{lora,target,start?…}}` |
| `frames`,`frameRate` | [VID] | top-level | frames on 17k+5 (H3); budget w×h×f ≤ 2^32 |
| `images`,`videos`,`audio` | [VID] | top-level | placement strings; videos/audio gain `{file,trimStart?,trimEnd?}` |
| `refmods` | [H3 ref2va/story; H3 image via `h3Edit`] | top-level | ≤8 `{slot,name bare (or `"<name>.safetensors"`),strength ≤1,description}` — the bundle must be in `refmods`, else `REFMOD_MISSING` |
| `h3` | [H3 VID] | top-level | `{mode (T2VA\|I2VA\|L2VA\|FL2VA — REQUIRED on t2v/i2v/v2v, never on `ref2va`; v2v=L2VA+one `images` entry),audioVae verbatim + shiftVideo + shiftAudio REQUIRED on EVERY H3 video mode incl. ref2va,inputScaling?,continuity?,transition?}` |
| `imageReference` | [IMG] | top-level | `{visionModel, images}` — the CLIP reference lane (refused BY NAME on the Director still arm) |
| `nativeImageReference` | [IMG] | top-level | `{method, images}` — the native reference lane (the clipType pairing law applies); qwen-image-2.1 rows may add `resolution` (integer 0..4096 — the core node's reference-resize knob; unset keeps the row's own-size law) |
| `regions` | [IMG] | top-level | 1..8 `{mask\|area (exactly one), prompt, weight?, order?, style?}` — regional prompting (MASKS-AND-REGIONS.md §5); the global positive owns the BACKGROUND, the negative stays image-wide; refused BY NAME on `upscale` mode and on H3 rows, and — for the `area` locator — on temporal-latent families (mask locators only there); `inpaint` ADMITS it (the inpaint leg and the regions chain are orthogonal; one inpaint row preserves the unmasked source and pushes every region); `style:"invoke"` is anima/krea-2/sdxl-only, mask-shaped, per-row, and caps EVERY entry's weight at 2.0 row-level (MASKS-AND-REGIONS.md §5) |
| `turbo` | [ALL] | top-level | the row-level turbo switch; a family with no turbo leg answers `TURBO_UNSUPPORTED` |
| `checkpoint`, `diffusion` | [ALL] | slots | the model-file slot and the split-loader component recipe `{textEncoder, clipType, vae}` (+ optional `textEncoder2`/`family`; 3..=5 keys, unknown BY NAME, safe ComfyUI ids; H3 clipType `minimax`) — the row MAY state them and a STATED SLOT WINS over library resolution (the resolver fills only what the request did not state); the video arm's required `textEncoder`/`vae` fields come from `diffusion` — top-level `vae`/`textEncoder` keys are refused BY NAME on video rows (Model identity & the component slots) |
| `sourceVideo` | [LTX-2 VID] | top-level | the LTX-2 source-video key ONLY — refused BY NAME on every other family |
| `firstFrame`,`lastFrame` | [VID] | top-level | uploaded input image names; NO family gate at the door |
| `chunks`,`audioEnhance` | [VID] | top-level | `chunks` an integer 2..=16; `audioEnhance` the stock audio wrapper block |
| `streamDecode` | [H3 VID, LTX VID, WAN VID] | top-level | `true` only; H3 REQUIRES latent upscale, LTX and WAN admit any full-timeline row — refused BY NAME on other families (e.g. image families: the closed key-set wall). ⚠ the H3 pairing is a PREPARE-side law, not a queue wall: an H3 row that rides `streamDecode` with NO `latentUpscale` queues fine and dies at prepare (the bounded path has no latent to stream without the upscale leg) |
| `enhancedPreview` | [VID] | top-level | `{model,decoder:"tiny"}` |

### C. Operator notes

Settings/guard files live under the DEAS data folder; `componentOverrides` pins a family's
companions when the stamp is wrong (owner panel). `install_repair` and environment
mutation stay UI-only by design — the API reports, never repairs.

**Sharing the card with a local model server.** `deas-agent-guard.json` is the lever: `unloadCommand`
and `restoreCommand` run verbatim around every generate cycle (budgets 120 s and 900 s), `readyUrl` is
polled until it answers 2xx, and `autoCycleVram: false` switches the legs off.
`freeOnRenderComplete: true` frees VRAM after EACH render instead of at queue end (default
false). `llmCycleUnload: true` unloads the chat LLM off this PC's card before EVERY
in-app generation, and `llmCycleReload: true` loads it back after the render completes
(both default false; reload is non-functional unless unload is on; remote, local-runner and
absent-LLM environments answer a skip and never block the render). `ramWatchdog: false` switches off the Linux RAM-pressure watchdog (default true). The two LLM-cycle words are edited only here; the other two, with `freeOnQueueEnd`, are also edited in **Backend → Memory** ([BACKEND.md](BACKEND.md#memory-pane-free-now-and-the-standing-memory-settings)). A validated shape for a
service that otherwise holds most of the VRAM:

```json
{
  "unloadCommand": "<service> runtime stop --profile <launch-profile>",
  "restoreCommand": "<service> runtime start --profile <launch-profile> --wait 600",
  "readyUrl": "http://127.0.0.1:8080/health",
  "autoCycleVram": true,
  "freeOnQueueEnd": true,
  "freeOnRenderComplete": false
}
```

Two things cost hours if you guess: the profile name usually carries a prefix the GUI adds (the tool's
own refusal names the profile it wants), and **the owned backend cannot be started while the other
service holds the card** - the cycle legs run around a generate cycle, not around Backend → Start, so
stop the service first. Run both commands by hand once before writing them: they are executed verbatim,
and the restore leg plus `readyUrl` is what guarantees the other service comes back on its own.
