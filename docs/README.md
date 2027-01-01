# DEAS documentation

**Current version: 0.4.38 (unreleased) — Feature phase.** The basic beta milestone is complete; platform/model limitations and open acceptance gates still apply. See [the plan](PLAN.md).

## Current gaps (2026-12-28)

What is *not* finished, summarized from [the plan](PLAN.md) — the plan stays the single source of truth:

- **Server mode is experimental.** B-01a–e are implemented and merged locally (2026-12-28): `deas-server` runs the same services and interface in the browser, also as a container prepared for RunPod. The independent security review (B-01f) is open; RunPod itself, Windows and Docker Desktop are not tried yet. See [Server](SERVER.md) and [the plan](PLAN.md#b-01--host-owned-remote-browser-interface-and-deas-api).
- **Acceptance gates are the largest open block.** Most features ship as code, but formal acceptance — real GPU runs on an isolated backend, native Linux (WebKitGTK/libmpv) and Windows (WebView2) click-throughs — is still tracked per item. Measured evidence that exists lives in the [verification journal](VERIFICATION.md); everything else is fixture-verified only.
- **Windows acceptance is partly blocked by hardware.** The Windows test PC (16 GB VRAM / 32 GB RAM) cannot hold the models several H3/image acceptance items need (Hi-Res Regenerate, paired-video, Stop-selected/all, model checks); those halves are deferred, not dropped. GGUF-on-Windows additionally has a known loader shape mismatch under investigation (pinned ComfyUI-GGUF interaction).
- **Not implemented, waiting for owner priority:** user-defined recipe profiles (MD-06), split diffusion models (MD-07), Ctrl+F find (UX-14), deferred refine from saved drafts (V-20 — designed 2026-12-08; first slice requested in [issue #96](https://github.com/darksidewalker/DEAS/issues/96)), plugin platform (PL-03), and the ported-tool proposals R-03…R-05.
- **Open defects (3):** the owner-reported incompatible-settings warning awaiting samples (D-10), the audio-model install freeze (A-02), and the H3 de-rope defect half (P-04). The Linux WebView freeze under external VRAM exhaustion (B-12) is fixed in 0.4.8 — the renderer degrades to CPU presentation instead of freezing — with the native click-through and the owner Strata-headroom recommendation still open.
- **Deferred by owner decision:** persistent-project recovery and managed PNG adoption (UX-23); AMD/Intel runtime acceptance is not runnable on the owned hosts (Linux RTX / Windows RTX only — the paths stay reference-proven and fail-closed).

[Documentation index](README.md) · [Plan](PLAN.md)

## Start and use DEAS

Top-level tabs: Studio · Library · Prompt Forge · Chat · TVE · Comfy on the left; Monitoring · Run Plan · Backend · Logs on the right.

| Feature, tab or action | Guide |
| --- | --- |
| Every tab and what it offers, in one table | [Features by tab](FEATURES.md) |
| Sample a finished result again, default Off | [Multi-pass](MULTI-PASS.md) |
| Optional image sampling detail control, default 0 = Off | [Lying Sigma](LYING-SIGMA.md) |
| Clean/Deep/Smule audio enhancement, automatic post-processing and TVE audio-only | [Audio enhancement](AUDIO-ENHANCEMENT.md) |
| Installation, Windows/Linux build, launch and first setup | [Getting started](GETTING-STARTED.md) |
| Backend tab: install review, foreign-installation takeover, lifecycle, startup settings, folders and language | [Backend and settings](BACKEND.md) |
| DEAS as a server: in the browser, in a container, on a rented GPU (experimental) | [Server](SERVER.md) |
| Confirmed application-binary updates, manual restart and platform limitations | [Application updates](APP-UPDATES.md) |
| Studio → Generate, model/LoRA docks, Options, image editing, post-processing, metadata and H3 Continuity | [Studio](STUDIO.md) |
| Image prompt references (SDXL ReVision, Qwen, Krea/MOSS) | [Image references](STUDIO.md#image-references) |
| Multi-reference → Video references overlay and media crops | [Multi-reference overlay](STUDIO.md#multi-reference-overlay) |
| GGUF models and **Edit meta…** architecture assignment | [GGUF and manual architecture](STUDIO.md#gguf-models-and-manual-architecture-assignment) |
| Per-pipeline session drafts, prompt counts, spellcheck and tag completion | [Session drafts](STUDIO.md#session-only-pipeline-and-model-drafts-0164-shipped-in-0166) · [Writing aids](STUDIO.md#prompt-writing-aids-0163-shipped-in-0166) |
| Quick Settings, layout reset and colour schemes | [Layout and Quick Settings](STUDIO.md#layout-last-used-state-and-quick-settings) |
| Create and edit local colour/image theme packs | [Make and edit themes](THEME-PACKS.md) |
| Beginner experience: generation, model guides and Media page without technical settings | [Beginner mode](BEGINNER-MODE.md) |
| Music: Text to Music with YuE2 or ACE-Step; Cover Music with YuE2 | [Music](MUSIC.md) |
| Regional prompting: boxes with their own prompt and strength in text to image | [Regions in Studio](MASKS-AND-REGIONS.md#regions-in-studio) |
| Experimental Dials for MiniMax H3 video, MOSS-Image and Krea 2 (Studio settings, strength and time curves, shared rack presets, file metadata, and Library downloads) | [Dials](DIALS.md) |
| Contributor tooling: driving the running Linux app from a script or an agent through the web view's inspector | [Piloting the running app](AGENT-PILOTING.md) |
| Agent API: the opt-in loopback `/v1` plane that lets scripts and agents queue generations ([#53](https://github.com/darksidewalker/DEAS/pull/53)) | [Agent API](AGENT-API.md) |
| TVE tab: video source inspection and backend video-enhance recipes with paired outputs | [TVE workspace](STUDIO.md#tve-workspace) |
| Monitoring tab: last ten generations with timing, live host/GPU telemetry | [Monitoring tab](STUDIO.md#monitoring-tab) |
| Native image-draft projects, autosave and managed PNG input (not job/result recovery) | [Projects](PROJECTS.md) |
| Prompt Forge, hammer, MOSS Layout Studio, presets/wildcards and shared LLM settings | [Prompting](PROMPTING.md) · [Presets](PROMPTING.md#presets) · [Wildcards](PROMPTING.md#wildcards) |
| Chat: conversation, prompt writing, model guides, tag lookups and optional web search | [Chat](CHAT.md) |
| Media Analysis: tags, Describe, Open in ComfyUI and the video frame picker | [Media Analysis](MEDIA-ANALYSIS.md) |
| Dark Wizards: guided helpers that prepare Generate — Replace, Movie Maker, Grid | [Dark Wizards](DARK-WIZARDS.md) |
| Run Plan (Ablaufplan) and legacy Engine diagnostics | [Run Plan](STUDIO.md#run-plan-and-engine-diagnostics) |
| Media dock, starred media, preview, playback and embedded metadata | [Media](MEDIA.md) |
| Library → Catalog / Installed, Scan Files; Backend → Provider authorization | [Library and authorization](LIBRARY.md) |
| Original Comfy editor and workflow import | [Comfy tab](COMFY.md) |
| Logs, source/level/search filters, copy/export | [Logs](LOGS.md) |
| Bug reports, feature requests, questions and documentation issues | [GitHub issue forms](LOGS.md#github-issue-forms) |

## News, history and attribution

[News](NEWS.md) · [Changelog](CHANGELOG.md) · [Credits and upstream notices](CREDITS.md)

## Architecture and contributor contracts

- [Plan](PLAN.md) — the single current status and open-work list
- [Product decisions](PRODUCT-DECISIONS.md) — owner-approved scope and architecture boundaries
- [Project rules, goals and dependencies](PROJECT-RULES.md)
- [ComfyUI integration/coexistence rules](COMFYUI-RULES.md)
- [Execution ownership and trust boundaries](EXECUTION-CONTRACT.md)
- [Development, builds and diagnostic API](DEVELOPMENT.md)
- [Windows/Linux path contracts, audit and tooling limits](PATH-COMPATIBILITY.md)
- [Installer integration ledger](INSTALLER-INTEGRATION.md) and [native IPC reference](../src-tauri/README.md)
- [Download catalogs and plugin contract](DOWNLOAD-PLUGINS.md), [authentication contract](AUTH-PLUGIN.md)
- [Localization contract](LOCALIZATION.md) and [neural primitives](NEURAL-PRIMITIVES.md)
- [Verification journal and known limitations](VERIFICATION.md)
