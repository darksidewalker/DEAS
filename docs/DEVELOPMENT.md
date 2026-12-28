# Development, architecture and verification

[Documentation index](README.md) · [Plan](PLAN.md)

## Development

Requires Node/npm, Rust/Cargo and Tauri's platform build dependencies. On Linux the desktop runtime uses WebKitGTK, so browser tests alone do not prove native media support.

```sh
npm install
npm run typecheck
npm test
npm run build
npm run dev
```

Desktop development and packaging:

```sh
npm run tauri dev
npm run tauri build
```

The frontend development server uses port 1420. Engine discovery is an explicit read-only action; the initial local endpoint is `http://127.0.0.1:7801`. Connect to a compatible ComfyUI API, not an authenticated HTML login page. Browser mode may require backend CORS configuration; the native shell uses bounded Rust HTTP requests.

## Local Linux executable

The locally built executable is `artifacts/deas-linux-amd64`. Launch it directly:

```sh
./artifacts/deas-linux-amd64
```

Before initializing GTK/WebKit on Linux, DEAS keeps WebKit's GPU renderer usable on NVIDIA Wayland (`__NV_DISABLE_EXPLICIT_SYNC=1`) and tries Wayland, then X11. No launcher or environment variable is required. Explicit `__NV_DISABLE_EXPLICIT_SYNC`, `WEBKIT_DISABLE_DMABUF_RENDERER` and `GDK_BACKEND` overrides are preserved, so users can fall back to CPU rendering (`WEBKIT_DISABLE_DMABUF_RENDERER=1`) or select a specific display backend. On NVIDIA hosts one bounded `nvidia-smi` free-VRAM probe at startup additionally disables the DMA-BUF renderer by itself when the least-free GPU sits below a 512 MiB floor — the 2026-12-13 reproduction froze the whole desktop when external load exhausted VRAM underneath it — and logs the decision; `WEBKIT_DISABLE_DMABUF_RENDERER=0` forces GPU rendering back. These defaults affect only DEAS and its children, not desktop/system settings. Linux video plays through embedded libmpv, loaded at runtime (`libmpv.so.2`, override with `DEAS_LIBMPV`), so libmpv is a Linux runtime requirement. Audio still plays in WebKit, which aborts the page on media when the host lacks the GStreamer `good` plugins; DEAS compiles in the ones it needs and enables only those the host does not provide ([details](../src-tauri/gstreamer/README.md)).

It embeds the frontend and does not require a Vite server. It still requires compatible Linux system/webview libraries; this is not yet a signed portable AiO release. See [verification and limitations](VERIFICATION.md).

For a publishable release folder, commit the reviewed sources first, then run `./build-linux.sh --release` from a clean checkout. The version destination must not already exist; existing release assets are preserved instead of being mixed into a new build. The manifest lists only targets built in that invocation. This command bundles deb/AppImage (when `patchelf` is installed), cross-builds the Windows `deas.exe` with `cargo xwin` when installed, and stages everything under `artifacts/releases/v<version>/`, with packed copies beside the raw files (`deas-linux-amd64.tar.gz`, and `deas-windows-amd64.7z` when `7z`, `7zz` or `7za` is installed; publish both, because older updaters read only the raw files), a generated `BUILD-MANIFEST.json` (including the binary's glibc floor) and `SHA256SUMS`. `DEAS_RELEASE_DIR=<folder> cargo test --lib -- --ignored staged_release_archives` checks that each staged archive unpacks to its raw file. NSIS and portable Windows bundles need Windows tooling and come from `build-windows.cmd --release`. `build-windows.cmd --release` stages a fresh Windows-only version folder and refuses an existing destination; complete provenance and publish notes separately before publishing.

Browser acceptance checks can be repeated with a Python environment containing Playwright and Pillow:

```sh
python tools/verify_api.py
python tools/verify_recipe_prerequisites.py http://127.0.0.1:1420
python tools/verify_automatic.py http://127.0.0.1:1420
python tools/verify_jobs.py http://127.0.0.1:1420
python tools/verify_downloads.py http://127.0.0.1:1420
python tools/verify_languages.py http://127.0.0.1:1420
python tools/verify_lora_strength_input.py
```

## Local Windows executable

`build-windows.cmd` builds the frontend, the release binary and the NSIS installer, then copies the raw executable to `artifacts\deas-windows-x86_64.exe` (x86_64) or `artifacts\deas-windows-arm64.exe` (ARM64). It auto-detects the host architecture from `PROCESSOR_ARCHITEW6432` and `PROCESSOR_ARCHITECTURE`, falling back to the Rust host triple (`rustc -vV`) and then `node -p "process.arch"`; pass `--arch x64`, `--arch x86_64`, `--arch arm64` or `--arch aarch64` to override. `--bundle` adds the NSIS installer and `--release` stages a fresh Windows-only version folder under `artifacts\releases\v<version>\` (raw executable, NSIS installer, portable ZIP and `SHA256SUMS`). The flags compose in any order and unknown flags are rejected with a usage error. A `--arch` triple different from the detected host cross-builds with `cargo --target` and reads artifacts from `target\<triple>\release\`; a native build reads from `target\release\`.

Windows 11 ARM64 (`aarch64-pc-windows-msvc`) needs the native ARM64 toolchain: the MSVC ARM64 build tools, the Windows 11 SDK, LLVM/Clang (Visual Studio's *C++ Clang Compiler for Windows* component or standalone LLVM — `ring` needs `clang` to assemble its `aarch64` objects, and `build-windows.cmd` automatically searches Visual Studio's LLVM directory when `clang` is not already on `PATH`), plus the Rust `aarch64-pc-windows-msvc` target (`rustup target add aarch64-pc-windows-msvc`). Build it with:

```bat
build-windows.cmd --arch arm64
```

or let the script auto-detect the ARM64 host and run `build-windows.cmd` with no arguments; the result is `artifacts\deas-windows-arm64.exe`. The Node.js, Rust and WebView2 prerequisites from [getting started](GETTING-STARTED.md#before-you-start) apply as on x86_64. The Linux `build-linux.sh --release` cross-builds only the x86_64 `deas.exe` with `cargo xwin`; the ARM64 executable comes from `build-windows.cmd` on Windows.

## Cross-platform paths

See [Windows/Linux path compatibility](PATH-COMPATIBILITY.md) for native paths versus exact ComfyUI identifiers, `CARGO_TARGET_DIR`, portable script arguments and Linux-only diagnostic exceptions.

## Build cache hygiene

The repository pins one default Cargo cache: `.cargo/config.toml` sets `build.target-dir = ".target"`
(relative to that file, so any cargo invocation anywhere inside the checkout lands in the same cache and
can no longer silently create a second multi-GB `src-tauri/target`). Release and packaging scripts keep
working because they export an absolute `CARGO_TARGET_DIR`, which always overrides the config default.
Debug/test profiles build with `debug = "line-tables-only"`: panic backtraces stay symbolized, but the
per-variable debuginfo that roughly doubles artifact size is gone. Even with that, a long-lived cache
accretes stale incremental units; run `tools/target_gc.sh [days]` (default 30) to delete cache files not
written for `days` — cargo regenerates on demand whatever a later build still needs.

## Architecture

- **React/TypeScript:** neural studio, local authoring state and feature manifests.
- **Rust/Tauri:** desktop integration, narrow native commands and native provisioning.
- **Go installer source:** read-only reference for the Rust port; no external installer process.
- **ComfyUI + DaSiWa nodes:** model execution and media processing.

Feature discovery does not guarantee a workflow is ready: recipe prerequisite discovery (nodes, models, loaders) is implemented, but GPU execution and model compatibility are separate acceptance checks. Built-in manifests are trusted code, not a sandbox for downloaded plugins.

## Execution-only backend

DEAS owns every feature selection, input/settings control, media reference, job view and output playback/export. ComfyUI receives dynamically compiled API-format jobs and executes them; internal computational nodes do not define or supply the studio UX. This remains the Studio contract. The separate **Comfy** tab is an explicit exception: it embeds the original ComfyUI frontend, including installed custom-node extensions, without translating its controls into DEAS features. A verified SDK/API adapter is preferred, with explicit endpoint binding and no automatic cloud fallback. See [execution contract and API roadmap](EXECUTION-CONTRACT.md).

### API discovery and diagnostic compilation

The Engine panel offers a separate read-only execution-API check. It probes the documented v2 proxy health and protected job listing; Classic queue inspection is selected only when the optional v2 health route returns 404. Authentication, redirects, malformed responses and incompatible contracts remain visible failures. Browser preview fails closed for this native-owned operation. A pure versioned diagnostic checkpoint text-to-image compiler validates explicit intent and supplied verified node/model/sampler/scheduler lists, then builds a deterministic immutable API graph. The Engine panel offers an explicit native prerequisite check and compile preview using the core `object_info` API. Exact observed checkpoint/sampler/scheduler choices feed DEAS-owned diagnostic controls; missing nodes/models block compilation, and changing the endpoint discards stale evidence. Defaults are 512×512, 20 steps, CFG 7 and seed 0. This is not a Director/video recipe or checkpoint-architecture guarantee. This diagnostic panel is narrower than Generate’s implemented image/video recipes; broad adapter/model acceptance remains unfinished.

### Diagnostic jobs and PNG outputs

- **Submission:** native intent validation, immutable plan preparation, separate unchecked consent and one-shot classic submission.
- **Tracking:** prompt/client/graph-correlated history and queue status, plus explicit current-session recovery after navigation.
- **Preview:** explicit native PNG retrieval, bounded CRC-checked decoding and a local Blob preview.
- **Export:** Save As writes the exact cached original with SHA-256; Linux refuses existing files and unsafe/symlink parents. Cancelling is not success.
- **Safety:** no global interruption or silent retry of uncertain submissions.

Studio jobs have scoped cancellation (see [native IPC](../src-tauri/README.md)); this diagnostic panel keeps its own one-shot flow. Broad model/native-webview acceptance remains open; individual real runs are recorded in the verification journal.

## Safety

Development does not install models, alter existing ComfyUI environments or stop running user services. Managed setup/updates require explicit plan authorization and must preserve projects, models and media. DEAS must only manage backend processes it owns.

## Local development notes

- Running the Vitest suites through the rtk wrapper writes its JSON report late; call `./node_modules/.bin/vitest run --reporter=dot` directly.
- On KDE Wayland, XTest fake input is ignored, so native click-through cannot be automated there; native evidence on that host is limited to screenshots of a separately launched instance.
- On Linux the running app can be driven without fake input through WebKitGTK's inspector: `tools/pilot_webview.py`, see [piloting the running app](AGENT-PILOTING.md). It is not a gate.
- Browser suites need an owned Vite server on an explicit free port and a Python environment with Playwright (`tools/verify_*.py`).
- A plain `./build-linux.sh` compiles with the `local` Cargo profile (thin LTO, 16 codegen units; about 4x faster rebuilds than `release`, binary about 16% larger). `--bundle`, `--release` or `DEAS_CARGO_PROFILE=release` use the fully optimised `release` profile that published assets ship with.
- `artifacts/deas-linux-amd64` is replaced atomically by `./build-linux.sh`; a running app keeps the old inode, so quit and relaunch to test a rebuild.
- `backend_tests.rs::invalid_owned_api_never_marks_running` was recorded (0.1.10) as failing on the owner's host independently of changes; recheck before treating it as a regression.

## Contributor contracts

Read [project rules](PROJECT-RULES.md), [ComfyUI rules](COMFYUI-RULES.md), [the plan](PLAN.md), [changelog](CHANGELOG.md) and [credits](CREDITS.md). Native changes need Cargo tests/fmt/strict Clippy/build alongside frontend gates. Browser fixtures are not native acceptance; costly model runs require explicit scope and must never restart user services.

## Server build without a window (in development)

`deas-server` runs the same Rust services as the desktop app without a display, GTK or WebView ([plan B-01](PLAN.md#b-01--host-owned-remote-browser-interface-and-deas-api)). It has a login and shows the same interface in the browser.

```bash
cd src-tauri
cargo build --no-default-features --features server --bin deas-server
cargo test --no-default-features --features server
```

- For use, add `--profile local` to `cargo build` or `cargo run`: a debug build makes thumbnails and reads models many times slower.
- `npm run build:web` builds the interface for it into `dist-web`. Start the server with `--web dist-web`, or put the content into a folder `web` beside the program.
- In that build the modules in `src/web` take the place of `@tauri-apps/api`. Components keep calling `invoke`, `listen` and `convertFileSrc`. Use `webHost` from `src/lib/host.ts` only to leave out what a browser cannot do.
- File dialogs work unchanged: `rfd` is replaced too and asks the page that started the command. A command whose file is written after it returned belongs in `WRITES_LATER` in `src/server/dialogs.rs`.
- A command that chooses a place itself when an argument is empty (home folder, working folder) escapes the check of the arguments. Fill the argument in `fill_in` in `src/server/paths.rs`.
- The features `desktop` (default) and `server` exclude each other. Run the tests of both after a change in shared Rust code.
- In the server build, `src-tauri/headless` takes the place of the `tauri` crate and offers only what the services use. Services keep writing `tauri::AppHandle`, `tauri::State` and `#[tauri::command]`. Put desktop-only code behind `#[cfg(feature = "desktop")]`.
- Add shared state and start or stop steps in `src/host.rs`, so that both hosts get them.
- Classify every new `#[tauri::command]` in `src/server/commands.rs`; a test fails until you do. Only `read`, `change` and `host` can be called from a browser. `src/server/paths.rs` refuses paths and addresses outside the approved folders in every argument. Check yourself what it cannot see: a name that the command turns into a path, an address DEAS stored earlier, text that a program runs. If `root` means a model folder instead of the environment, add the command to `MODEL_ROOT`.
- On Linux the program needs `libdbus-1`, which the shared keyring code links. The server does not use a keyring.
- The settings tests refuse a world-writable temporary folder; set `TMPDIR` to a private one if they name `/tmp`.

### Starting it

```bash
deas-server --data /srv/deas                    # http://127.0.0.1:8791, this machine only
ssh -L 8791:127.0.0.1:8791 user@host            # the safest way in from outside
deas-server --data /srv/deas --listen 0.0.0.0:8791 --public-origin https://deas.example.com --behind-proxy
deas-server --data /srv/deas --listen 0.0.0.0:443 --public-origin https://deas.example.com --tls-cert chain.pem --tls-key key.pem
```

- The first start shows a generated password once. `--password-file` or the variable `DEAS_PASSWORD` sets your own (at least 12 characters). The variable is removed before other programs start.
- Without HTTPS it listens on this machine only; other setups do not start. `--behind-proxy` is your statement that an HTTPS proxy is in front: DEAS cannot check it, so do not make the port reachable past the proxy.
- `--secrets` names a folder with read-only files `huggingface`, `civitai` and `github`. Other provider keys are kept in the data folder, unencrypted, readable by the server's user only.
- After five wrong passwords each further attempt waits, up to a minute. A browser that logged in before has its own count, so strangers cannot lock it out. Behind a proxy all unknown browsers share one count.
- A session ends after 12 hours without use, after 7 days, or when the server restarts. Installing, backend control and changing keys need the password again after 10 minutes.

### Folders

The browser reaches only these folders, links followed:

- Input, Output, Temp and the model folders of the open environment, as saved in its settings;
- folders given with `--folder` (repeatable), for models or media on another volume. They must not contain the data folder;
- `projects`, uploads and previews in the data folder. Uploads are removed after a day and at the next start.

New environments go into `environments` in the data folder, or into the folder given with `--environments`. To use an environment of the desktop app, name the folder that holds it, not the environment itself, close the desktop app, and choose **Use existing environment** under Backend. Its saved model, input and output folders come with it, so they need no `--folder`. `--folder` only allows a folder; it does not add models by itself. Programs, settings files, the login and the keys are never readable. Prompts, lyrics, notes and similar text fields are not searched for paths; other fields that begin with `/` or contain `..` are refused.

### Your keys

Hugging Face, CivitAI and GitHub keys are optional. The browser can set and delete them, but never read them. Node packs run as the same user as DEAS, here as in any ComfyUI, and could read them:

- use separate keys for the server, with read access only;
- set a spending limit on keys that cost money;
- install only node packs you trust.

### Settings and drafts

What the desktop app keeps in its window storage (`deas.*` in `localStorage`) is kept in `server-interface.json`, so every browser of the owner shows the same. If two open windows change the same entry, the slower one asks whether to reload or to keep its own.

Saved keys of the language model and the Agent API are shown as `********`. Sending that back keeps the key; with another address it has to be typed again. Language model and web search may use the own network, but not link-local addresses, where cloud hosts keep credentials.

### Not in the browser

The Comfy tab, the theme editor, the start window, app updates, the commands of the VRAM guard, own download catalogs and "show in folder" (it downloads the file instead).

### HTTP interface

Internal, for the coming browser interface; scripts should use the [Agent API](AGENT-API.md). Every request needs the right `Host`, every change the right `Origin`, and everything except `/login` and `/health` a session.

| Request | Answer |
| --- | --- |
| `POST /api/command/<name>` with the arguments as a JSON object | `200 {call, value}`; `422 {call, error, detail}` when the command failed; `202 {call}` after 40 ms, then the event `answered` when it is done |
| `POST /api/call/<call>` | The same answer again, or a further `202`. The command never runs twice |
| `GET /api/events` | Server-sent events `{event, payload}`; `ready` at the start, `missed` after a gap, `dialog` and `download` for the page that started a command |
| `GET /api/dialogs`, `POST /api/dialog/<id>` | Open questions of this page, and the answer |
| `GET`/`POST /api/shared` | Settings and drafts with their numbers |
| `GET /api/backend/view`, `POST /api/backend/join-check` | The only two requests passed on to ComfyUI |
| `POST /api/upload/<name>` with the file as the body, up to 8 GiB | `{path, size}`; the path goes into commands |
| `GET /api/file?path=…`, optional `&download=true` | The file, with ranges. Only pictures, video and sound are shown; everything else, such as SVG and HTML, is a download |
| `POST /api/folders` with `{}` or `{path}` | The approved folders, or what is in one |
| `GET /api/session`, `POST /api/confirm`, `/api/logout`, `/api/logout-all` | State, repeated password, end this or all sessions |
