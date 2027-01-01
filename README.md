<div align="center">

<img src="assets/readme/hero.webp" alt="DEAS, Infinite Creation: a rune-covered dragon around a portal, between four dream worlds" width="880">

# DEAS: Dark Engine AI Studio

**Images, video and music in one desktop app. ComfyUI does the work, DEAS does the wiring.<br>No JSON, no browser tabs.**

[![Release](https://img.shields.io/github/v/release/darksidewalker/DEAS?color=a31d25)](https://github.com/darksidewalker/DEAS/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/darksidewalker/DEAS/total?color=7a1a21)](https://github.com/darksidewalker/DEAS/releases)
[![Stars](https://img.shields.io/github/stars/darksidewalker/DEAS?style=flat&color=7a1a21)](https://github.com/darksidewalker/DEAS/stargazers)
![Platforms](https://img.shields.io/badge/platform-Linux%20%C2%B7%20Windows-7a1a21)
[![License](https://img.shields.io/badge/license-GPL--3.0--or--later-7a1a21)](LICENSE)

**[Download](https://github.com/darksidewalker/DEAS/releases/latest)** · **[What's inside](#whats-inside)** · **[Install](#install-and-start)** · **[Getting started](docs/GETTING-STARTED.md)** · **[Documentation](docs/README.md)** · **[News](docs/NEWS.md)** · **[Changelog](docs/CHANGELOG.md)**

</div>

---

<table>
<tr>
<td colspan="3"><a href="docs/STUDIO.md"><img src="assets/readme/studio.jpg" alt="Studio: settings on the left, the finished picture in the middle, the prompt below"></a></td>
</tr>
<tr>
<td width="33%"><a href="docs/LIBRARY.md"><img src="assets/readme/library.jpg" alt="Library: LoRA cards with covers and base models"></a></td>
<td width="33%"><a href="docs/DARK-WIZARDS.md"><img src="assets/readme/wizards.jpg" alt="Dark Wizards: Replace, Mood, Movie Maker and Grid"></a></td>
<td width="33%"><a href="docs/PROMPTING.md"><img src="assets/readme/forge.jpg" alt="Prompt Forge: an idea and the model it is written for"></a></td>
</tr>
<tr>
<td width="33%"><a href="docs/STUDIO.md#monitoring-tab"><img src="assets/readme/monitoring.jpg" alt="Monitoring: live graphs for CPU, RAM, GPU, VRAM and disk"></a></td>
<td width="33%"><a href="docs/BACKEND.md"><img src="assets/readme/backend.jpg" alt="Backend: the environment folder and its components"></a></td>
<td width="33%" valign="middle" align="center">

**[Watch the tour](https://youtu.be/HiVhQfamCAI)**<br>
44 seconds, with sound<br><br>
**[All features](docs/FEATURES.md)**<br>
every tab in detail

</td>
</tr>
<tr>
<td colspan="3"><a href="docs/THEME-PACKS.md"><img src="assets/readme/themes.jpg" alt="Themes: Studio in Default, VOID, Alluring Abyss, Slimy Teal, Dragon's Hoard, Clawy Grey, Liiti Pink and Android White"></a></td>
</tr>
</table>

<div align="center"><sub>The real interface with sample data. Each picture shows another built-in theme.</sub></div>

---

<div align="center">

## What's inside

</div>

<table>
<tr>
<td colspan="2" valign="top">

<img src="assets/readme/icons/studio.svg" width="56" align="left" hspace="10" alt="">

**[Studio](docs/STUDIO.md)**<br>
Images with Illustrious, Anima, Krea 2, MOSS or SDXL at sizes that are exact for the model. Ordered LoRA sets, wildcards, masks that understand words, points and boxes, and opt-in Auto Refine. A Beginner mode shows only what you need.<br>
<sub>[Guide](docs/STUDIO.md) · [Beginner mode](docs/BEGINNER-MODE.md) · [Image references](docs/STUDIO.md#image-references) · [Masks](docs/MASKS-AND-REGIONS.md)</sub>

</td>
</tr>
<tr></tr>
<tr>
<td width="50%" valign="top">

<img src="assets/readme/icons/video.svg" width="56" align="left" hspace="10" alt="">

**[Video and music](docs/STUDIO.md)**<br>
MiniMax H3, Wan and LTX video, up to real 1080p and 4K, with a Fast setting that saves 20 to 50 % of the time. Songs with YuE2 and ACE-Step.<br>
<sub>[Video](docs/STUDIO.md) · [Music](docs/MUSIC.md)</sub>

</td>
<td width="50%" valign="top">

<img src="assets/readme/icons/wizards.svg" width="56" align="left" hspace="10" alt="">

**[Dark Wizards](docs/DARK-WIZARDS.md)**<br>
Replace a person or object, turn an idea or a song into a film, copy a movement from a video to your own characters, compare models and settings in a grid, or give a picture a new mood.<br>
<sub>[Replace](docs/DARK-WIZARDS.md#replace) · [Movie Maker](docs/DARK-WIZARDS.md#movie-maker) · [Grid](docs/DARK-WIZARDS.md#grid) · [Mimic](docs/DARK-WIZARDS.md#mimic) · [Mood](docs/DARK-WIZARDS.md#mood)</sub>

</td>
</tr>
<tr></tr>
<tr>
<td width="50%" valign="top">

<img src="assets/readme/icons/forge.svg" width="56" align="left" hspace="10" alt="">

**[Prompt Forge](docs/PROMPTING.md)**<br>
Writes prompts in the style of your exact model, with presets, wildcards and spellcheck.<br>
<sub>[Guide](docs/PROMPTING.md)</sub>

</td>
<td width="50%" valign="top">

<img src="assets/readme/icons/chat.svg" width="56" align="left" hspace="10" alt="">

**[Chat](docs/CHAT.md)**<br>
Talks ideas through, searches the web and draws the picture with your settings when you ask.<br>
<sub>[Guide](docs/CHAT.md)</sub>

</td>
</tr>
<tr></tr>
<tr>
<td width="50%" valign="top">

<img src="assets/readme/icons/library.svg" width="56" align="left" hspace="10" alt="">

**[Library](docs/LIBRARY.md)**<br>
Finds, downloads and sorts models and LoRAs from Hugging Face and Civitai, with trigger words, covers and prompt examples.<br>
<sub>[Guide](docs/LIBRARY.md) · [Model checks](docs/STUDIO.md#contextual-model-checks)</sub>

</td>
<td width="50%" valign="top">

<img src="assets/readme/icons/analysis.svg" width="56" align="left" hspace="10" alt="">

**[Media Analysis](docs/MEDIA-ANALYSIS.md)**<br>
Reads tags from a picture, shows how it was made, describes it, and picks exact frames from videos.<br>
<sub>[Guide](docs/MEDIA-ANALYSIS.md)</sub>

</td>
</tr>
<tr></tr>
<tr>
<td width="50%" valign="top">

<img src="assets/readme/icons/tve.svg" width="56" align="left" hspace="10" alt="">

**[TVE video enhancer](docs/STUDIO.md#tve-workspace)**<br>
Upscales, refines, joins and exports your videos on your own card, one after another in a queue.<br>
<sub>[Guide](docs/STUDIO.md#tve-workspace) · [Audio](docs/AUDIO-ENHANCEMENT.md)</sub>

</td>
<td width="50%" valign="top">

<img src="assets/readme/icons/backend.svg" width="56" align="left" hspace="10" alt="">

**[Backend](docs/BACKEND.md)**<br>
Installs, starts and updates the whole ComfyUI environment for CPU, NVIDIA or AMD, on Linux and Windows. Or uses the graphics card of another PC.<br>
<sub>[Guide](docs/BACKEND.md) · [Another machine](docs/BACKEND.md#generate-on-another-machine) · [App updates](docs/APP-UPDATES.md)</sub>

</td>
</tr>
<tr></tr>
<tr>
<td width="50%" valign="top">

<img src="assets/readme/icons/monitoring.svg" width="56" align="left" hspace="10" alt="">

**[Media and Monitoring](docs/MEDIA.md)**<br>
Keeps every result with its settings for one-click reuse, and shows CPU, RAM and GPU live.<br>
<sub>[Media](docs/MEDIA.md) · [Monitoring](docs/STUDIO.md#monitoring-tab)</sub>

</td>
<td width="50%" valign="top">

<img src="assets/readme/icons/comfy.svg" width="56" align="left" hspace="10" alt="">

**[Comfy](docs/COMFY.md)**<br>
The original workflow editor is one tab away when you need it.<br>
<sub>[Guide](docs/COMFY.md)</sub>

</td>
</tr>
</table>

Every tab in detail: **[docs/FEATURES.md](docs/FEATURES.md)**.

---

## See it in motion

<a href="https://youtu.be/HiVhQfamCAI"><picture><source srcset="assets/deas-ad-readme.avif" type="image/avif"><img src="assets/deas-ad-readme.webp" alt="DEAS — Infinite Creation: a 44-second tour of Beginner and Advanced mode, Dark Wizards, every image, video and music pipeline, the one-click Backend and TVE remastering (click to watch on YouTube with sound)" width="1280"></picture></a>

*Silent preview — click it to [watch on YouTube with sound](https://youtu.be/HiVhQfamCAI), or [download the MP4](https://github.com/darksidewalker/DEAS/raw/main/assets/deas-ad-readme.mp4) (4.6 MB).*

---

## Why DEAS

<table>
<tr>
<td width="50%" valign="top">

### 🧩 No wiring
Pick a model, write a prompt, press Run. DEAS builds the ComfyUI workflow for you.

</td>
<td width="50%" valign="top">

### 🎯 Exact for your model
Sizes, frame counts, steps and samplers follow the values each model supports.

</td>
</tr>
<tr>
<td valign="top">

### 🔒 On your own machine
Your own backend makes your pictures and videos. Online services are only used for what you set up, such as downloads or a hosted language model.

</td>
<td valign="top">

### 🔁 Nothing gets lost
Results keep their full settings. Drop one back in and carry on from there.

</td>
</tr>
<tr>
<td valign="top">

### 🧭 Beginner and Advanced
Start with a handful of controls and switch to the full console whenever you like.

</td>
<td valign="top">

### 🎨 Yours to style
Eight languages, eight built-in themes and [theme packs](docs/THEME-PACKS.md) you can make yourself.

</td>
</tr>
</table>

> [!NOTE]
> **0.5, feature phase.** See [current status, open acceptance gates and gaps](docs/PLAN.md) — most features ship as code, while real-GPU, native-Linux and Windows acceptance is still tracked per item, and a few features await prioritization.

---

## Install and start

Check [official releases](https://github.com/darksidewalker/DEAS/releases) for platform-specific downloads and instructions. GitHub's **Download ZIP** is source, not an installed application. Platform downloads are not a signed universal portable release.

In the app, open **Backend**, review the installation, choose a **new writable environment folder**, and authorize **Start install**. DEAS manages Python, PyTorch and ComfyUI; Git and a compatible graphics driver remain prerequisites. Model weights are installed separately through Library or configured model folders. Adopting an existing ComfyUI folder is a separate, explicit option that rebuilds its venv ([Backend](docs/BACKEND.md#adopting-a-foreign-installation)). Follow [first setup and troubleshooting](docs/GETTING-STARTED.md#first-setup-inside-deas).

<details>
<summary><b>Build from source (Linux and Windows)</b></summary>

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

</details>

---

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
| Save only the sound of a MiniMax H3 run, for example a spoken line | [Audio only](docs/STUDIO.md#audio-only-minimax-h3) |
| Generate on the graphics card of another PC | [Another machine](docs/BACKEND.md#generate-on-another-machine) |
| Run DEAS as a server and use it in the browser | [Server](docs/SERVER.md) |
| Use the original workflow editor or import embedded workflows | [Comfy](docs/COMFY.md) |
| Inspect/export diagnostic logs | [Logs](docs/LOGS.md) |
| Develop or extend DEAS | [Project rules](docs/PROJECT-RULES.md), [ComfyUI rules](docs/COMFYUI-RULES.md), [development](docs/DEVELOPMENT.md) |

Detailed contracts, screenshots, verification records and planning are indexed in **[docs/](docs/README.md)**. Source and issues: [darksidewalker/DEAS](https://github.com/darksidewalker/DEAS).

## License

DEAS is free software under [GNU GPL version 3 or later](LICENSE), without warranty. Third-party code, bundled data and model/runtime resources retain their own terms; see [Credits](docs/CREDITS.md) and [Forge data provenance](src-tauri/forge-data/README.md).

## AI-assisted development

DEAS is vibe-coded with help from various local and cloud AI models, guided by human direction and planning.

Page icons: [Phosphor Icons](https://phosphoricons.com) (MIT).
