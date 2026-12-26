# Credits and upstream references

[Documentation index](README.md) · [Plan](PLAN.md)

## Project

DEAS — Dark Engine AI Studio is maintained under the [darksidewalker GitHub project](https://github.com/darksidewalker/DEAS). The [contributor history](https://github.com/darksidewalker/DEAS/graphs/contributors) and Git history identify individual contributions; this document does not invent contributor names or confer rights to upstream works.

The Windows output-publication adapter uses the documented no-overwrite behavior
of Python's [os.rename](https://docs.python.org/3/library/os.html#os.rename); the
POSIX hard-link path remains separate.

The local prompt notebook, stacked LoRA details and confirmed Media deletion reuse DEAS's React/Tauri
components, native filesystem guards and existing Windows/Linux platform bindings;
no third-party notebook service, deletion worker or new dependency is bundled.
Compact declaration/folder controls and the advisory LoRA-label policy reuse the
same components and native source/integrity validators.

## Contributors

- [AzuliarTHP](https://github.com/AzuliarTHP) contributed shared Library/Studio Favorites, explicit inventory/cover updates, compact bulk organization and confirmed clean-export replacement in [PR #37](https://github.com/darksidewalker/DEAS/pull/37).

- [AzuliarTHP](https://github.com/AzuliarTHP) contributed the Library/Studio expansion in [PR #33](https://github.com/darksidewalker/DEAS/pull/33): LoRA selection/set controls, prompt notes, media deletion and related browsing/output improvements. The 0.2.37 integration adapts that contribution to retain current model-switch behavior and adds maintainer security/regression fixes.
- [pr0dukt](https://github.com/pr0dukt) reported the cross-pipeline retained-LoRA blocker in [issue #35](https://github.com/darksidewalker/DEAS/issues/35).

## Current runtime and development foundations

The bundled image Lying Sigma adapter adapts the sampler algorithm from
[Jonseed/ComfyUI-Detail-Daemon](https://github.com/Jonseed/ComfyUI-Detail-Daemon)
(MIT), credited there to [blepping](https://github.com/blepping). Detail Daemon's
original concept is credited to [muerrilla](https://github.com/muerrilla/sd-webui-detail-daemon).
The port includes only this sampler, registers `DEAS_LyingSigmaSampler` and retains
the MIT license/copyright notice in its source. It does not require the full
extension or Matplotlib and does not replace third-party registrations.

The native Library gallery, horizontal categories, scoped Fetch, folder controls and detail popup take visual/interaction inspiration from
[ComfyUI LoRA Manager by willmiao and contributors](https://github.com/willmiao/ComfyUI-Lora-Manager)
(GPL-3.0). Its public README and interface screenshot were reviewed as design references;
no upstream application code, model previews, service or custom nodes are bundled by
this patch. The implementation uses DEAS's native model, download and metadata services.

| Project | Role | Source / notices |
| --- | --- | --- |
| Tauri and Rust ecosystem | Native shell, IPC and native services | [Tauri](https://tauri.app/), [Rust](https://www.rust-lang.org/), exact crates in `src-tauri/Cargo.lock` |
| zip-rs (`zip`) | Bounded native draft ZIP import/export; Stored/Deflate only | [zip-rs](https://github.com/zip-rs/zip2), MIT; exact dependency in `src-tauri/Cargo.lock` |
| rusqlite (bundled SQLite) | Read-only access to Prompt Forge's tag and character databases | [rusqlite](https://github.com/rusqlite/rusqlite), MIT; [SQLite](https://sqlite.org/) is public domain |
| PromptForge | The native image-model Prompt Forge: prompt files, tool definitions and guidance documents (exported verbatim into `forge-data/forge-pack.json`, which records the source commit) the ported canon, tool-loop, revision, randomizer and clean-up logic in `src-tauri/src/forge/`, and the builder's layout and camera/light tile drawings in `src/features/forge/`; the Randomizer vocabulary (`forge-data/randomizer.json`) comes from the owner's Total Chaos Randomizer workflow via PromptForge | [PromptForge-Public](https://github.com/yoimtrashgaming-prog/PromptForge-Public) |
| PromptForge Chat | Studio → Chat ports PromptForge's chat: the context ring, compacting and continuing a long chat, its system prompt (exported into `forge-data/forge-pack.json`), the `write_prompt` and `render_picture` tool designs (including its lenient size reading and same-prompt rule), picture handling and the DuckDuckGo/SearXNG web search (`src-tauri/src/forge/assistant.rs`, `search.rs`) | [PromptForge-Public](https://github.com/yoimtrashgaming-prog/PromptForge-Public) |
| PromptForge Media Analysis | Studio → Media Analysis ports PromptForge's Media Analysis: the tagger thresholds and merge, the Describe instructions (`prompts/analysis/describe.md`, bundled as `forge-data/analysis-describe.md`), the series cast list (`server/charcast.mjs`; data `forge-data/character_series.json`), the suggested-tag check and the frame picker's design (`src-tauri/src/analysis*.rs`, `src/features/analysis/`) | [PromptForge-Public](https://github.com/yoimtrashgaming-prog/PromptForge-Public) |
| Qwen3-ForcedAligner 0.6B and Qwen3-ASR 0.6B by the Qwen team, Alibaba | Optional download for song lyrics in Movie Maker (pinned revisions and SHA-256, only when the button is pressed) | [Qwen/Qwen3-ForcedAligner-0.6B-hf](https://huggingface.co/Qwen/Qwen3-ForcedAligner-0.6B-hf), [Qwen/Qwen3-ASR-0.6B-hf](https://huggingface.co/Qwen/Qwen3-ASR-0.6B-hf), Apache 2.0 |
| Whisper by OpenAI | Not downloaded by DEAS; a Whisper folder already in the models folder is used for song lyrics while the Qwen models are missing | [openai/whisper-large-v3-turbo](https://huggingface.co/openai/whisper-large-v3-turbo), MIT |
| WD v3 taggers by SmilingWolf | Optional Media Analysis download (WD v3 EVA02-Large, pinned revision and SHA-256), offered only when no tagger is found; any WD tagger already on disk is used in place | [SmilingWolf/wd-eva02-large-tagger-v3](https://huggingface.co/SmilingWolf/wd-eva02-large-tagger-v3), Apache-2.0 |
| PyTorch, timm, onnx | Only while Media Analysis converts an animetimm checkpoint to ONNX: installed hash-locked in a throwaway environment; the downloads are removed after the last checkpoint is converted. The exporter is PromptForge's `export-animetimm-onnx.py` | [PyTorch](https://pytorch.org/) BSD-3-Clause, [timm](https://github.com/huggingface/pytorch-image-models) Apache-2.0, [onnx](https://github.com/onnx/onnx) Apache-2.0; exact versions in `src-tauri/src/analysis_convert_requirements*.txt` |
| ONNX Runtime, NumPy, Pillow | The Media Analysis tagger runtime, installed hash-locked in its own venv on first use | [onnxruntime](https://github.com/microsoft/onnxruntime) MIT, [NumPy](https://numpy.org/) BSD-3-Clause, [Pillow](https://python-pillow.org/) MIT-CMU; exact versions in `src-tauri/src/analysis_runtime_requirements*.txt` |
| MOSS Layout Studio | The MOSS layout editor in the Prompt Forge tab (`src/features/forge/LayoutStudio.tsx`) is a fresh implementation of Azmagane's MOSS Layout Studio as PromptForge embeds it: boxes on a canvas written out as MOSS's centred `yxyx` Layout JSON, the two-step generate and the Rewrite instruction | Azmagane, via PromptForge |
| Darksidewalker's OCs | The colour schemes (Liiti Pink, VOID, Slimy Teal, Clawy Grey, Android White, Dragon's Hoard) take their palettes from Darksidewalker's original characters | Darksidewalker |
| React, TypeScript and Vite | Web presentation and build tooling | [React](https://react.dev/), [TypeScript](https://www.typescriptlang.org/), [Vite](https://vite.dev/), exact packages in `package-lock.json` |
| ComfyUI | Managed model/graph execution and the original Comfy editor | [ComfyUI](https://github.com/Comfy-Org/ComfyUI); preserve upstream licensing/notices |
| ComfyUI-GGUF by city96 | Quantized diffusion and single/dual text-encoder computation, provisioned separately from the app and model weights | [ComfyUI-GGUF](https://github.com/city96/ComfyUI-GGUF/tree/6ea2651e7df66d7585f6ffee804b20e92fb38b8a), Apache-2.0; preserve upstream notices. No GGUF LoRA or full-checkpoint loader is advertised. |
| ComfyUI-HyperFlow-Flash by Video-Rebirth | HyperFlow H3 Flash loaders (`HyperFlowLoader`/`HyperFlowGGUFLoader`, `HyperFlowSigmas`) for the `minimax-h3-hyperflow` family, provisioned with the ComfyUI-GGUF step into an owned environment | [ComfyUI-HyperFlow-Flash](https://github.com/Video-Rebirth/ComfyUI-HyperFlow-Flash/tree/356649c32dca9a1dd46608d530ccb5e025fb338d), pinned revision `356649c32dca9a1dd46608d530ccb5e025fb338d` (`HYPERFLOW_REVISION` in `src-tauri/src/install.rs`); its sole pip requirement (`gguf`) comes from ComfyUI-GGUF. Checkpoints are separate downloads. |
| ComfyUI-DaSiWa-Nodes | Selected prompt, Director/continuity, metadata/output, wildcard computation and the `YuE2 Song Style`/`YuE2 Lyrics` writer presets | [DaSiWa nodes](https://github.com/darksidewalker/ComfyUI-DaSiWa-Nodes) |
| YuE2 and SheetSage2 | Music generation and melody transcription through ComfyUI core nodes; checkpoint and audio-encoder weights are separate downloads, not bundled — the inspected checkpoint header declares CC-BY-NC-4.0, review the model card and encoder terms before redistribution | [YuE2 in ComfyUI core](https://github.com/Comfy-Org/ComfyUI/blob/master/comfy_extras/nodes_yue2.py); see [Music](MUSIC.md) |
| ACE-Step | Music generation through ComfyUI core nodes; model weights are separate downloads, not bundled | [ACE-Step 1.0 tutorial](https://docs.comfy.org/tutorials/audio/ace-step/ace-step-v1), [ACE-Step 1.5 tutorial](https://docs.comfy.org/tutorials/audio/ace-step/ace-step-v1-5), [ACE-Step 1.5 repository](https://github.com/ace-step/ACE-Step-1.5); review model/repository terms before redistribution. |
| MiniMax H3 official prompt-writing guides | **Not shipped.** MiniMax's official guides are MiniMax H3 Documentation under the MiniMax H3 Community License (absent from the PromptForge git history); neither DEAS nor the DaSiWa node pack it installs carries their text, and DEAS never downloads them. Chat's H3 guide is DEAS's own `h3-generic-guide.md` unless the user supplies their own `h3-guide.md` in `<environment>/forge-data` (see `src-tauri/forge-data/README.md`); the node pack's H3 Prompt Forge writes with DaSiWa-authored syntax notes since node pack 0.5.87. Fingerprint tests in both repositories (`tests/fixtures/h3_vendor_fingerprints.json`, hashes only) keep the guide text out | [MiniMax H3 licence](https://huggingface.co/MiniMaxAI/MiniMax-H3/blob/main/LICENSE); guides at `MiniMaxAI/MiniMax-H3` `docs/VIDEO_PROMPT_WRITING_GUIDE_{base,ref}_en.md` |
| H3 and LTX learned latent upscalers | Optional Library model offers for ComfyUI latent post-processing; weights are separate downloads, not bundled | [LBH-123-AI MiniMax H3 latent upscaler](https://huggingface.co/LBH-123-AI/Minimax_h3_latent_Upscaler), consumed through the DaSiWa nodepack; [Lightricks LTX-2.3](https://huggingface.co/Lightricks/LTX-2.3), consumed through ComfyUI core. Review the respective model/repository terms before use or redistribution. |
| ComfyUI-KJNodes | Enhanced Tiny-VAE video preview producer plus optional model/attention/chunking capabilities; installed by explicitly approved setup/ComfyUI updates, separately from weights | [KJNodes at `01cec8f4519e35fdbd4f3e40c8e72bcf3fe692db`](https://github.com/kijai/ComfyUI-KJNodes/tree/01cec8f4519e35fdbd4f3e40c8e72bcf3fe692db), GPL-3.0; preserve upstream notices. Presence is not inference/platform acceptance. |
| ComfyUI-Dials / ComfyUI-MAINodes by MATLOWAI | Experimental MiniMax H3 dials: DEAS references the `MAIDialRack` and `MAIDialHoldMap` node ids and calls the pack's rack preset routes (`/mainodes/dials/presets`) and its read-only dial catalog route (`/mainodes/dials/catalog`); the preset files and the dial info shown on the rows are the pack's own formats, and the info texts are the dial makers'. No code or dial file is copied or bundled, and Backend → Upgrade fetches ComfyUI-Dials at one pinned revision into an owned environment (`DIALS_REVISION` in `src-tauri/src/install.rs`) | [ComfyUI-Dials](https://github.com/matlowai/ComfyUI-Dials) (AGPL-3.0 license file) and [ComfyUI-MAINodes](https://github.com/matlowai/ComfyUI-MAINodes) (GPL-3.0-or-later); pinned ComfyUI-Dials revision `5984e0865fa1e989c4791012042fb8a9d0b720b7` (v0.3.1), whose `MAIDialRack`/`MAIDialHoldMap` inputs, preset format and routes match the previous pin. See [Dials](DIALS.md). |
| Smule Labs Windowed RoFormer | Optional Stems vocal/instrumental extraction; Rust-owned overlapping-window assembly around the unmodified upstream CLI | [Source commit `cc43c280518ee5ebab7826d8efe3b5a342df8857`](https://github.com/smulelabs/windowed-roformer/tree/cc43c280518ee5ebab7826d8efe3b5a342df8857), [checkpoint revision `d9642ed592120dca935ebb783c77f2faa1e6c32b`](https://huggingface.co/smulelabs/windowed-roformer/tree/d9642ed592120dca935ebb783c77f2faa1e6c32b); MIT code and checkpoint declaration, source LICENSE retained with the explicitly installed optional runtime. No weights in the app binary. |
| DeepFilterNet | Optional native CPU speech restoration with the upstream embedded model | [DeepFilterNet v0.5.6](https://github.com/Rikorose/DeepFilterNet/releases/tag/v0.5.6), MIT OR Apache-2.0 code; optional pinned executable acquired only after confirmation. |
| FFmpeg / FFprobe | Audio filters, controlled decoding, stream-copy muxing and output validation | [FFmpeg](https://ffmpeg.org/legal.html); external tools, license depends on the selected build (LGPL/GPL and enabled components). Not newly bundled by audio enhancement. On Windows DEAS can download the [gyan.dev build](https://github.com/GyanD/codexffmpeg/releases/tag/9.1) (GPL) on request. |
| Git / MinGit | DEAS's own source checkouts | [Git for Windows](https://github.com/git-for-windows/git) (GPL-2.0); downloaded on Windows only when the PC has no Git, not bundled. |
| uv, Python and PyTorch | Managed runtime/bootstrap and tensor/model computation | [uv](https://github.com/astral-sh/uv), [Python](https://www.python.org/), [PyTorch](https://pytorch.org/) |
| libmpv (mpv) | Linux native video playback, loaded at runtime from the system (`libmpv.so.2`); not bundled | [mpv](https://github.com/mpv-player/mpv); LGPL-2.1-or-later or GPL-2.0-or-later depending on how the system library was built |
| claxon and ruzstd | Bounded FLAC decoding of YuE2 results; decoding the compressed bundled Forge data | [claxon](https://github.com/ruuda/claxon), Apache-2.0; [ruzstd](https://github.com/KillingSpark/zstd-rs), MIT; exact versions in `src-tauri/Cargo.lock` |
| sevenz-rust2 and lzma-rust2 | Unpacking the `.7z` release asset during a Windows self-update (decoder only) | [sevenz-rust2](https://github.com/hasenbanck/sevenz-rust2) and [lzma-rust2](https://github.com/hasenbanck/lzma-rust2), Apache-2.0; exact versions in `src-tauri/Cargo.lock` |
| GStreamer | Linux webview media support and bundled fallback plugins | [Bundled plugin provenance, LGPL-2.1-or-later and corresponding source](../src-tauri/gstreamer/README.md) |
| DM Sans and Manrope via Fontsource | Bundled UI fonts | [DM Sans](https://fontsource.org/fonts/dm-sans), [Manrope](https://fontsource.org/fonts/manrope); preserve packaged font licenses |
| SwarmUI | Controls/sizing/editing references and the Krea/MOSS text-vision prompt adapter behavior (picture markers, placeholders and template); Qwen uses the public ComfyUI node instead of copying Swarm’s custom encoder | [Pinned reference d74f8ce](https://github.com/mcmonkeyprojects/SwarmUI/tree/d74f8ce40d1e49161da61ddb74f87e6ebf11f7ad), Alex "mcmonkey" Goodwin; [MIT notice](../licenses/SwarmUI-MIT.txt). No Swarm server/dependency is bundled; behavior/quality need not be identical. |
| Theme packs and offline editor | Data-only local colour/image packs under `theme-packs/` | No external upstream resource is credited here; any separately supplied artwork retains its own publisher notices. |
| Theme pack WebP decoder | Static WebP validation | [image-webp 0.2.4](https://crates.io/crates/image-webp/0.2.4) (MIT OR Apache-2.0), [byteorder-lite 0.1.0](https://crates.io/crates/byteorder-lite/0.1.0) (Unlicense OR MIT), [quick-error 2.0.1](https://crates.io/crates/quick-error/2.0.1) (MIT OR Apache-2.0); notices in `theme-decoder-licenses/`, versions in `Cargo.lock`. PNG uses the existing decoder. |
| Beginner model guides | Editorial model summaries and publisher links | Publisher pages and revisions are listed in [Beginner model sources](BEGINNER-MODEL-SOURCES.md); no publisher illustrations or model weights are bundled. |

Tests/builds also rely on Node/npm, Vitest/Testing Library, Playwright and their dependencies. Manifests/lockfiles identify packages and versions; this credits list is not an exhaustive legal notice inventory. Model weights, vendor SDKs and gated assets carry separate terms.

## SAM segmentation integration (0.2.19)

Meta's [Segment Anything Model 3](https://github.com/facebookresearch/sam3) provides the SAM 3/3.1 segmentation model; ComfyUI exposes the core `SAM3_Detect` integration used by the in-progress DEAS adapter. Check the upstream [SAM License](https://github.com/facebookresearch/sam3/blob/main/LICENSE) and applicable checkpoint terms before obtaining or using weights. `sam3.1_multiplex_fp16.safetensors` is manually installed by the user after license acceptance; DEAS does not bundle or automatically download SAM weights. This attribution does not imply real-model or target-platform acceptance.

## Behavioral and planned integration references

These are sources inspected for architecture/behavior, **not claims that their full implementations are bundled or ported into DEAS**:

- DaSiWa ComfyUI Installer: behavioral/compatibility reference for native Rust provisioning, not a bundled Go installer.
- DaSiWa-TrueVideoEnhancer: composable video enhancement, streaming and render contracts.
- DaSiWa-simple-video-compare (GPL-3.0-or-later): reference for **Compare videos**. DEAS took over its idea of one libmpv player that decodes both files into one packed picture; the player, shader and interface are DEAS's own. Its Windows libmpv download is not used: Windows compares in the web view.
- DaSiWa-simple-rtx-video-assambler (MIT): behavior reference for **Assemble videos** (layouts, fit, labels, sound choice); no code was copied.
- DaSiWa-TrainFlow: trainer profiles, datasets, runtime and sd-scripts/Musubi orchestration behavior.
- PromptForge and the DaSiWa node pack: prompting/reference-authoring behavior; standalone deployment is not DEAS architecture. The image-model writer is now ported (see the table above); PromptForge's server, accounts and online lookups are not.
- Prompt Forge data: bundled from PromptForge-Public commit `3786629c534f490acedebc0d8a3867952aeab778`. The maintainer confirmed redistribution permission for the optional databases. Danbooru tag data and the Apache-2.0/MIT character sources retain their own terms; see [file provenance, licenses and digests](../src-tauri/forge-data/README.md).
- [genvault by fatberg-slim](https://github.com/fatberg-slim/genvault) (MIT, Python/FastAPI): the reference for DEAS's Library **Media** view and its planned media management (PLAN L-06) — inbox/review workflow, project folders with rename/merge, trash with restore, 1–5 rating and favourites, metadata reading and copy helpers, full-text search with facets, keyboard player, bulk actions, release module (trim/watermark/join) and privacy blur. Its README and repository layout were studied as design and behaviour references; no genvault code, database, thumbnails or dependencies are bundled, and DEAS implements the ideas with its own native Rust commands and React components. genvault's own contributing policy accepts no feature PRs; forks and adaptation under MIT are welcome, which this reference follows.

Exact local source identities, capabilities and planned acceptance are recorded in [the consolidated plan](PLAN.md). Check each source’s current license and vendored dependencies before copying/distributing it; TrainFlow wrapper licensing does not clear its trainers, and GPL/libmpv/FFmpeg/SDK obligations need their own review. DEAS is licensed under [GPL-3.0-or-later](../LICENSE), adopted with maintainer approval for the PromptForge integration. This does not relicense third-party datasets, models or dependencies.

## Documentation assets and rules

Screenshots under `assets/` document the project; fixture screenshots are labelled as fixtures, not real model outputs or target-native acceptance. The [ComfyUI rules](COMFYUI-RULES.md) are a project-local adaptation of the author's `comfyui-dev` workflow. Preserve required source/author/license attribution when adding future code, models, screenshots or other assets.
