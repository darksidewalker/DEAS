# Features by tab

A Rust/Tauri desktop workstation for ComfyUI and DaSiWa tools: generation, model-aware prompting, model/resource browsing and image editing in one interface. Studio, Library, Prompt Forge, Chat, TVE, Run Plan and the original Comfy editor share the same owned backend; installation, provider authorization and settings live in the Backend tab, diagnostics in Logs.

Each tab in detail. For a short overview see the [README](../README.md); guides are indexed in the [documentation](README.md).

| Tab | What you get |
| --- | --- |
| **Studio** | Images with the checkpoint you choose (Illustrious, Anima, Krea 2, MOSS, SDXL) at model-exact sizes, with ordered LoRA sets, personal prompt notes, imported wildcard folders and a Beginner mode; SAM 3.1 masking that understands words, points and boxes, plus opt-in Auto Refine against the original |
| **Video & Music** | MiniMax H3 with fast-motion de-rope, face refinement and adjustable Hi-Res Regenerate, also on clips you already saved; *Hold the first picture* for long chains of one scene and [Audio only](STUDIO.md#audio-only-minimax-h3) for a spoken line without a video; Wan and LTX pipelines; a **Fast** setting that saves 20 to 50 % of the time, real 1080p and 4K output; songs with YuE2 and ACE-Step |
| **Dark Wizards** | Guided helpers that prepare Generate for you: **Replace** swaps a person or object in a picture or video; **Movie Maker** turns an idea and your media into a planned film — scenes, transitions, per-scene models, music and mix — or a song into a music video with a singer in sync, step by step or with one button, made through Generate's own queue; **Grid** renders every combination of models, LoRAs, settings, prompts and wildcards from your Generate draft and saves a labelled grid, an HTML viewer and the cells for comparison; **Mimic** takes the movement out of a video, so that your own characters move the same way; **Mood** gives a picture another light, world or art style |
| **Prompt Forge** | Prompts written in your exact model's own style — presets, wildcards and spellcheck included |
| **Chat** | Talks ideas through, searches the web, and on request *draws the picture* with your selected settings; on one GPU the chat model and ComfyUI step aside for each other |
| **Media Analysis** | Reads a picture's tags with local ONNX taggers, shows how it was made, describes it with your vision LLM, and picks exact frames from videos |
| **Library** | Finds and downloads models and LoRAs from Hugging Face and Civitai, with shared Studio Favorites, bulk family organization, model move/delete and editable LoRA trigger words, covers and Civitai prompt examples; [contextual checks](STUDIO.md#contextual-model-checks) explain compatibility, missing components and backend availability |
| **TVE** | Upscales and remasters your videos on your own card — upscale model, NVIDIA RTX refine, frame generation; a **processing queue** trims, enhances, joins, watermarks and exports clips without generation metadata |
| **Backend** | Installs and runs the entire ComfyUI environment for you — CPU, NVIDIA, or AMD (Linux, Windows), with startup options, the start-window choice you can reach through `Ctrl+K` and a Memory pane that frees RAM/VRAM on demand; or [pairs with another PC](BACKEND.md#generate-on-another-machine) and uses its models and graphics card |
| **Media & Monitoring** | Every result kept with its full generation metadata for one-click reuse — Library → Media adds ratings, tags, notes, index search, a review player, privacy blur, frame-exact stepping, posted tracking and clip provenance; live CPU/RAM/GPU telemetry |
| **Comfy** | The original workflow editor, one tab away when you need it |
