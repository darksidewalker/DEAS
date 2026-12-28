# DEAS — Dark Engine AI Studio

A Rust/Tauri desktop workstation for ComfyUI and DaSiWa tools: generation, model-aware prompting, model/resource browsing and image editing in one interface. Studio, Library, Prompt Forge, Chat, TVE, Run Plan and the original Comfy editor share the same owned backend; installation, provider authorization and settings live in the Backend tab, diagnostics in Logs.

**0.4 — Feature phase.** DEAS puts the whole ComfyUI workflow in one desktop app — no JSON, no browser tabs:

| Tab | What you get |
| --- | --- |
| **Studio** | Images with the checkpoint you choose (Illustrious, Anima, Krea 2, MOSS, SDXL) at model-exact sizes, with ordered LoRA sets, personal prompt notes, imported wildcard folders and a Beginner mode; SAM 3.1 masking that understands words, points and boxes, plus opt-in Auto Refine against the original |
| **Video & Music** | MiniMax H3 with fast-motion de-rope, face refinement and adjustable Hi-Res Regenerate, also on clips you already saved; Wan and LTX pipelines; a **Fast** setting that saves 20 to 50 % of the time, real 1080p and 4K output; songs with YuE2 and ACE-Step |
| **Dark Wizards** | Guided helpers that prepare Generate for you: **Replace** swaps a person or object in a picture or video; **Movie Maker** turns an idea and your media into a planned film — scenes, transitions, per-scene models, music and mix — or a song into a music video with a singer in sync, step by step or with one button, made through Generate's own queue; **Grid** renders every combination of models, LoRAs, settings, prompts and wildcards from your Generate draft and saves a labelled grid, an HTML viewer and the cells for comparison; **Mood** gives a picture another light, world or art style |
| **Prompt Forge** | Prompts written in your exact model's own style — presets, wildcards and spellcheck included |
| **Chat** | Talks ideas through, searches the web, and on request *draws the picture* with your selected settings; on one GPU the chat model and ComfyUI step aside for each other |
| **Media Analysis** | Reads a picture's tags with local ONNX taggers, shows how it was made, describes it with your vision LLM, and picks exact frames from videos |
| **Library** | Finds and downloads models and LoRAs from Hugging Face and Civitai, with shared Studio Favorites, bulk family organization, model move/delete and editable LoRA trigger words, covers and Civitai prompt examples; [contextual checks](docs/STUDIO.md#contextual-model-checks) explain compatibility, missing components and backend availability |
| **TVE** | Upscales and remasters your videos on your own card — upscale model, NVIDIA RTX refine, frame generation; a **processing queue** trims, enhances, joins, watermarks and exports clips without generation metadata |
| **Backend** | Installs and runs the entire ComfyUI environment for you — CPU, NVIDIA, or AMD (Linux, Windows), with startup options, the start-window choice you can reach through `Ctrl+K` and a Memory pane that frees RAM/VRAM on demand |
| **Media & Monitoring** | Every result kept with its full generation metadata for one-click reuse — Library → Media adds ratings, tags, notes, index search, a review player, privacy blur, frame-exact stepping, posted tracking and clip provenance; live CPU/RAM/GPU telemetry |
| **Comfy** | The original workflow editor, one tab away when you need it |

Eight languages, themed throughout. See [current status, open acceptance gates and gaps](docs/PLAN.md) — most features ship as code, while real-GPU, native-Linux and Windows acceptance is still tracked per item, and a few features await prioritization.

[Documentation](docs/README.md) · [Getting started](docs/GETTING-STARTED.md) · [News](docs/NEWS.md) · [Changelog](docs/CHANGELOG.md) · [Credits](docs/CREDITS.md)

<a href="https://youtu.be/HiVhQfamCAI"><picture><source srcset="assets/deas-ad-readme.avif" type="image/avif"><img src="assets/deas-ad-readme.webp" alt="DEAS — Infinite Creation: a 44-second tour of Beginner and Advanced mode, Dark Wizards, every image, video and music pipeline, the one-click Backend and TVE remastering (click to watch on YouTube with sound)" width="1280"></picture></a>

*Silent preview — click it to [watch on YouTube with sound](https://youtu.be/HiVhQfamCAI), or [download the MP4](https://github.com/darksidewalker/DEAS/raw/main/assets/deas-ad-readme.mp4) (4.6 MB).*

## Install and start

Check [official releases](https://github.com/darksidewalker/DEAS/releases) for platform-specific downloads and instructions. GitHub's **Download ZIP** is source, not an installed application. Platform downloads are not a signed universal portable release.

To build from source, first install Git, Node.js 22/npm, Rust and the [Windows/Linux prerequisites](docs/GETTING-STARTED.md#before-you-start).

**Linux:**

```sh
git clone https://github.com/darksidewalker/DEAS.git
cd DEAS
bash build-linux.sh
./artifacts/deas-linux-amd64
```

`bash build-linux.sh --release` stages the release set under `artifacts/releases/v<version>/`: the Linux binary, deb/AppImage bundles (need `patchelf`), the Windows `deas.exe` when `cargo xwin` is installed, packed `.tar.gz`/`.7z` copies of both (NSIS/portable bundles come from `build-windows.cmd --release` on Windows), `SHA256SUMS` and `BUILD-MANIFEST.json`. The plain build always writes the development binary to `artifacts/deas-linux-amd64`. Details: [development and builds](docs/DEVELOPMENT.md#local-linux-executable).

**Windows — Command Prompt:**

```bat
git clone https://github.com/darksidewalker/DEAS.git
cd DEAS
build-windows.cmd
artifacts\deas-windows-x86_64.exe
```

`build-windows.cmd` auto-detects the host architecture: on Windows 11 ARM64 it builds `artifacts\deas-windows-arm64.exe` (Rust target `aarch64-pc-windows-msvc`), on x86_64 it builds `artifacts\deas-windows-x86_64.exe`. Pass `--arch x64` or `--arch arm64` to override, and `--bundle` / `--release` as before. Official releases ship the Linux `deas-linux-amd64`, the Windows x86_64 `deas.exe` and the Windows ARM64 `deas-windows-arm64.exe` raw executables with their NSIS installers.

In the app, open **Backend**, review the installation, choose a **new writable environment folder**, and authorize **Start install**. DEAS manages Python, PyTorch and ComfyUI; Git and a compatible graphics driver remain prerequisites. Model weights are installed separately through Library or configured model folders. Adopting an existing ComfyUI folder is a separate, explicit option that rebuilds its venv ([Backend](docs/BACKEND.md#adopting-a-foreign-installation)). Follow [first setup and troubleshooting](docs/GETTING-STARTED.md#first-setup-inside-deas).

## Documentation

| Task | Guide |
| --- | --- |
| Generate, choose models/LoRAs, edit images, configure output/video/continuity | [Studio](docs/STUDIO.md) |
| Use prompt image references with SDXL, Qwen 2.1/Turbo, Krea 2 or MOSS | [Image references](docs/STUDIO.md#image-references) |
| Write/enhance prompts, configure LLMs, use presets and wildcards | [Prompting](docs/PROMPTING.md) |
| Discuss prompts with the configured LLM and optional web search | [Chat](docs/CHAT.md) |
| Generate songs with YuE2 or ACE-Step; melody covers with YuE2 | [Music](docs/MUSIC.md) |
| Inspect and upscale a video in the TVE tab | [TVE workspace](docs/STUDIO.md#tve-workspace) |
| Review generation times and live CPU/RAM/GPU telemetry | [Monitoring tab](docs/STUDIO.md#monitoring-tab) |
| Use GGUF models or assign a model's architecture (**Edit meta…**) | [GGUF](docs/STUDIO.md#gguf-models-and-manual-architecture-assignment) |
| Save/reopen image drafts and import/export draft ZIP packages | [Projects](docs/PROJECTS.md) |
| Browse media, inspect metadata and preview results | [Media](docs/MEDIA.md) |
| Browse/download resources and authorize providers | [Library](docs/LIBRARY.md) |
| Manage the owned backend, startup settings, folders and language | [Backend](docs/BACKEND.md) |
| Update the DEAS application | [App updates](docs/APP-UPDATES.md) |
| Run DEAS as a server and use it in the browser (experimental) | [Server](docs/SERVER.md) |
| Use the original workflow editor or import embedded workflows | [Comfy](docs/COMFY.md) |
| Inspect/export diagnostic logs | [Logs](docs/LOGS.md) |
| Develop or extend DEAS | [Project rules](docs/PROJECT-RULES.md), [ComfyUI rules](docs/COMFYUI-RULES.md), [development](docs/DEVELOPMENT.md) |

Detailed contracts, screenshots, verification records and planning are indexed in **[docs/](docs/README.md)**. Source and issues: [darksidewalker/DEAS](https://github.com/darksidewalker/DEAS).

## License

DEAS is free software under [GNU GPL version 3 or later](LICENSE), without warranty. Third-party code, bundled data and model/runtime resources retain their own terms; see [Credits](docs/CREDITS.md) and [Forge data provenance](src-tauri/forge-data/README.md).

## AI-assisted development

DEAS is vibe-coded with help from various local and cloud AI models, guided by human direction and planning.
