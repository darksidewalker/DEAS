# Music — Text to Music with YuE2, ACE-Step and ACE Music Flash

[Documentation index](README.md) · [Studio](STUDIO.md) · [Open work](PLAN.md#43-music-yue2-ace-step-and-ace-music-flash)

Studio → Generate offers one **Music** entry in both Beginner and Advanced for YuE2 and resolved ACE-Step models. Without a cover source it uses Text to Music; explicitly choosing **Use for music cover** on an audio/video file switches YuE2 to Cover. **Remove music source** returns to supported text generation. The current mode and source are shown in Settings. ACE-Step remains text-only; unsupported cover/source states block Run rather than silently ignoring the source. Recipes compile natively to ComfyUI core nodes; no custom node pack is required for generation.

## ACE-Step Text to Music

Select **Music** and an ACE-Step model in the existing model picker. There is no second required variant selector. Header/shape detection distinguishes original 1.0, 1.5 and XL, including the observed `ace-step-1_5` export alias when matching 1.5 tensor structure is present. Base/SFT/Turbo share tensor structures, so an explicit architecture declaration or a conservative filename fallback identifies the training variant. Unknown/conflicting identities stay blocked; **Edit meta…** shows header versus filename evidence and lets you declare the exact family or reset to automatic detection. A declaration does not upgrade filename evidence to header confirmation.

Original 1.0 uses an all-in-one checkpoint under `checkpoints`, its AceT5/MusicDCAE path, lyrics strength and its original sampling/tonemap nodes. ACE-Step 1.5 accepts an all-in-one checkpoint or split weights under `diffusion_models`/`unet`. Split models expose the existing Components controls: `ace_1.5_vae.safetensors`, `qwen_0.6b_ace15.safetensors`, and the code LM (`qwen_1.7b_ace15.safetensors` by default for regular models, `qwen_4b_ace15.safetensors` for XL). XL describes the diffusion model, not the code-LM size. Native preparation checks that local AIO checkpoints actually contain the embedded VAE/text-encoder namespaces and refuses bare split weights misplaced under `checkpoints`. All split components must be listed by the backend and the `ace` dual-encoder loader type must be available; missing actual graph nodes/components block Run. No download starts implicitly.

| Variant | Steps | Diffusion CFG | Shift |
| --- | --- | --- | --- |
| Original 1.0 | 50 | 5 | 5 |
| 1.5 Base / SFT | 50 | 7 | 1 |
| 1.5 Turbo | 8 | 1 | 3 |
| 1.5 XL Base | 50 | 6 | 3 |
| 1.5 XL SFT | 50 | 7 | 3 |
| 1.5 XL Turbo | 8 | 1 | 3 |

All use `euler` / `simple` as starting values. Regular Base/SFT's 50 steps is DEAS's starting choice inside the manufacturer's recommended 32–64 range, not a claimed single upstream default. Other rows follow the official Comfy templates; sources and distinctions are in [MODEL_DEFAULTS](MODEL_DEFAULTS.md#ace-step-variant-specific-reference-settings). First model selection applies the variant profile; returning to an edited model restores its overrides. A checkpoint-only change preserves current Style/Lyrics, including deliberately empty text. Queued jobs retain their submitted snapshot.

ACE-Step 1.5 provides BPM, time signature, language, key, optional audio-code generation and separate LM sampling controls. LM CFG starts at 2, temperature at 0.85, top-p at 0.9, top-k at 0 and min-p at 0; these are not diffusion CFG. Original 1.0 instead exposes lyrics strength (initially 1). The YuE2 ABC/SheetSage2 controls and YuE2-only writing hammers are not used for ACE-Step; ACE-Step 1.5 has its own Prompt Forge writer (below).

Duration is displayed and submitted on the model's latent clock: 1.5 uses 0.04 seconds (1920 samples at 48 kHz); original uses 4096 samples at 44.1 kHz. Editing duration snaps before display/submission; the compiler rejects off-grid values rather than silently changing them. Original's nominal 120-second starting request is shown as its representable latent-derived duration, not falsely labelled exactly 120. The joint latent-node bound is 1–1000 seconds. These checks establish graph timing, not measured decoder/output length without a model run.

**LoRAs (0.3.41).** ACE-Step takes LoRAs from the **LoRAs** dock (Advanced) and the Beginner LoRA list, each applied to the diffusion model with ComfyUI's `LoraLoaderModelOnly` before the sampling patch. DEAS recognises ACE-Step 1.5 LoRAs in the published PEFT form (`base_model.model.layers.N.….lora_A/B`, as `adapter_model.safetensors` from the ACE-Step trainer) from their header: width 2048 belongs to regular 1.5 (Base/SFT/Turbo), 2560 to 1.5 XL, and only LoRAs of the selected model's group are offered as matching. ComfyUI maps that form for ACE-Step 1.5; checked header-only against the DEAS ComfyUI revision (f08f28a): all 192 modules of a published 1.5 LoRA land on the model. Exports that nest the prefix several times (`base_model.model.base_model.model.…`) are not mapped by ComfyUI — they would load without effect — so DEAS leaves them unrecognised. ACE-Step 1.0 LoRAs can be selected but are not recognised by header (none was inspected); YuE2 takes no LoRAs. No song has been generated with a LoRA yet (no GPU run).

ACE-Step shares the native FLAC saver, job queue, optional audio post-processing, metadata and history/Run Plan. Cover/Repaint is not enabled for ACE-Step. Real ComfyUI CPU schema validation uses scratch filename fixtures without loading weights; it does not prove model inference or perceptual output quality. Real-model and native Windows runtime acceptance remain outstanding in [PLAN](PLAN.md).

## ACE Music V1 Flash

Select **Music** and an ACE Music Flash checkpoint — the Comfy-Org all-in-one `ace_music_v1_flash_int8_convrot.safetensors` (6.9 GB) under `checkpoints/`, also offered in **Library → Downloads** as *ACE Music V1 Flash all-in-one checkpoint (Comfy-Org)*. Header detection recognises the AIO file by the core's own two detection keys; a renamed file with the keys is listed, anything else is not. The official graph has no streaming, retake, repaint, stems or voice cloning — those live in the standalone ACE Music app, not in the ComfyUI nodes — and DEAS does not offer them.

Style is the song description (required; the caption must fit the lyrics); Lyrics is optional and may use `[Verse]`/`[Chorus]` tags; empty lyrics means instrumental. Both editors write with the native **ACE Music V1 Flash** Prompt Forge writer (Caption/Lyrics segments; the model plans key, metre, language and length itself, so no metadata is written or applied — below, *Style and Lyrics*). Advanced adds the **ABC score** toggle: on — the official template's default — a second node writes the score and plan and Generate Music consumes both (best structure); off runs without a score (fastest). **Maximum length** is a ceiling, not a target: the song can finish earlier, bounded to 0.08–600 s on the model's 0.04 s frame grid (one frame at 25 fps); the compiler rejects off-grid values instead of rounding them, and refuses style+lyrics whose formatted prompt would exceed the core's 4096-character truncation limit. The real length comes back from the encoder and sizes the latent; output is 48 kHz stereo FLAC.

The LM's stage sampling (music/ABC/plan temperatures, top-k/p, repetition penalties, penalty windows) and the loop depth keep their model defaults (see [MODEL_DEFAULTS](MODEL_DEFAULTS.md#ace-music-v1-flash-official-core-node-settings)); DEAS does not expose them yet. Recent history and a song's own file restore a Flash song ready to run (0.4.35); only records of the first, never released wrapper stay readable without it.

## Selecting a music pipeline

An ACE-Step **all-in-one** file (text encoders and VAE embedded) must sit in `checkpoints/`: ComfyUI loads all-in-one files only from there. If the scan finds one in `unet/` or `diffusion_models/`, Studio says to move it (Beginner adds a **Rescan models** button) instead of asking for separate text encoders.

In Beginner, choose **Music** under Creation mode or use a supported model from **Models → Music**. The same Style/Lyrics editors are available with only the basic music settings: length, the cover encoder when needed and, for ACE-Step, BPM, language, key/scale (1.5), Steps, CFG and Sampler. Planning, autoregressive/code-LM sampling and other tuning values stay in Advanced and keep their current values. Beginner **Media** exposes the existing cover-source actions in the preview and context menu. ACE-Step cover assignment stays disabled. Authored music text and edited music settings survive switching experiences; automatic Beginner technical defaults do not replace Advanced preferences.

- **Music** sits next to **Image** and **Video** in the Pipeline picker. The source role determines Text to Music or Cover; clicking a file to preview it does not adopt a source or upload anything. Existing saved `t2m`/`cover` modes and history remain readable; an unresolved saved cover stays blocked until explicitly reselected or cleared.
- The checkpoint picker lists only files whose safetensors header carries both YuE2 keys (`model.diffusion_model.llm2vae.weight` and `text_encoders.model.embed_tokens.weight`). Put the checkpoint under `models/checkpoints`. A file that only has the YuE2 name is not listed; a renamed file with the keys is.
- **Separate YuE2 files** run the same recipe in Text to Music and Cover: the diffusion model in `diffusion_models` (or `unet`), the text encoder in `text_encoders` and the VAE in `vae`. Pick the diffusion model as the checkpoint; DEAS finds the other two by their headers and shows them under **Model files** (Advanced). A file name is never enough, because the text encoder must carry its own tokenizer. Without a matching encoder or VAE, Run stays disabled and names what is missing. Limits: the diffusion file must keep its `model.diffusion_model.` tensor names (ComfyUI cannot recognize a YuE2 file without them, so DEAS does not list one), encoder and diffusion model must come from the same YuE2 checkpoint size (checked before the run), and there is no GGUF form. An all-in-one checkpoint found in `diffusion_models` is not offered: move it to `checkpoints`.
- Covers need a SheetSage2 audio encoder under `audio_encoders` in your configured models folder (or the backend's own `models/audio_encoders`). The picker shows the names the running backend reports for `AudioEncoderLoader`; nothing is downloaded automatically.
- Missing YuE2 or SheetSage2 nodes on the backend disable only the dependent pipeline. Run names the missing node or encoder in its tooltip and the Run Plan notices.

## Style and Lyrics

Music replaces the positive/negative prompt pair with two independent editors. **Style** is required (genre, mood, instruments, vocal description, language); **Lyrics** is optional and may use section tags such as `[Verse]` and `[Chorus]`; leave it empty for an instrumental. Each editor has its own expand, copy and clear buttons and its own Prompt Forge hammer: Style writes with the DaSiWa `YuE2 Song Style` dialect, Lyrics with `YuE2 Lyrics`. There is no negative prompt and no image reference.

Music texts are stored separately from image prompts (`studio.run.music.*`). Text to Music and Cover share one session draft per model, including source and settings. Explicit source changes preserve the exact on-screen Style/Lyrics (including empty fields); switching model preserves current texts and returning restores its other edited settings. Switching to Image or Video and back restores the Music draft; the Prompt Forge "Send to Generate" handoff is refused while a music pipeline is active because it carries image prompts. Projects (image drafts) never serialize music settings.

**ACE-Step 1.5 writer (0.3.68).** With an ACE-Step 1.5 model the hammers write with the native **ACE-Step 1.5** Prompt Forge writer, built on the ACE-Step developers' own guide (github.com/ace-step/ACE-Step-1.5, `docs/en/Tutorial.md`). It writes three things: a **Caption** (genre, mood, instruments, texture, vocal; English; no tempo or key words), the **Lyrics** (structure tags such as `[Verse]` and `[Chorus - anthemic]`, one modifier per tag, about 6–10 syllables per line, `[Instrumental]` for no vocals) and **Metadata** (BPM, key, time signature, language). The **Style** hammer applies the Caption and also sets BPM, key, time signature and language in the ACE-Step settings (only values the model accepts; shown under the result as *Also sets*). The **Lyrics** hammer applies the Lyrics. Each hammer is told the song length, the sung language and the other field, so caption and lyrics agree. The same writer is **ACE-Step 1.5** in Prompt Forge's *Write for* (Caption, Lyrics and Metadata as text to copy; no picture controls) and in Chat's `write_prompt`. ACE-Step 1.0 keeps no writer hammer. YuE2 keeps its node-pack writers.

**ACE Music V1 Flash writer (0.4.6).** With an ACE Music Flash model the hammers — and the Prompt Forge tab's `ACE Music V1 Flash` target — write with the native **ACE Music V1 Flash** Prompt Forge writer, built on the release's own skill guide (github.com/ACE-Music/ACE-Music-V1-Flash, `skills/acemusic/SKILL.md`) and the ComfyUI core encoder (`comfy/text_encoders/ace_music_flash.py`). The caption carries style, instruments, mood, voice and tempo — the release's own examples name the BPM in the caption ("96 BPM") — and a tempo, key or language the brief names is carried into it unchanged. The lyrics use section tags such as `[Verse]` and `[Chorus - anthemic]`, one modifier per tag, about 6–10 syllables per line; wordless lyrics are `[Instrumental]`, which the core enforces itself. There is **no metadata segment**: the model plans duration, key, time signature and language in its own plan stage, and Studio's length control sets the duration, so the writer never emits BPM/Key/Language lines. Both segments together stay under the core's 4096-character prompt budget, which DEAS refuses to exceed instead of truncating. Each hammer is told the song length and the sung language and the other field, so caption and lyrics agree. Chat's `write_prompt` routes the family to the same writer (caption and lyrics as text).

Without a configured LLM the hammers stay disabled and point to LLM setup, like the image hammers.

## ABC planning and generation settings

Text to Music chooses **ABC planning**:

| Planning | Graph | Extra settings |
| --- | --- | --- |
| Off | `YuE2GenerateMusic` only; the planning input is empty | AR settings only (the AR guidance control switches to 1.01 the first time you choose Off while it is still at 1) |
| Full | `YuE2GenerateABC` writes melody and chords, then `YuE2GenerateMusic` follows it | ABC settings: max tokens, temperature, top-p, top-k, repetition penalty, penalty window |
| Melody | same as Full in melody mode | same ABC settings |

Autoregressive (AR) settings apply in every mode: temperature, top-p, top-k, repetition penalty and AR guidance (`cfg_scale`). Seed, steps, CFG, sampler and scheduler are the usual sampling controls (defaults 32 / 1.0 / `dpm_2` / `sgm_uniform`, as in the core template). **Maximum duration** bounds the request in seconds (0.04 s steps, at most 900 s); the generated song may be shorter. All bounds mirror the native validation in `src-tauri/src/jobs_music.rs`; the UI rejects values outside them.

## Covers

```
selected audio or video ──LoadAudio──► SheetSage2AudioToABC ──melody ABC──► YuE2GenerateMusic ──► VAEDecodeAudio ──► FLAC
                                        (AudioEncoderLoader)        + Style + Lyrics
```

- Select the source in the Media dock with **Use for music cover** (context menu). Audio files and videos are accepted; images are not offered. Only one source is active; the Media dock marks it.
- Before anything is uploaded, Run checks the source locally with ffprobe (FFmpeg must be installed). A video without sound is refused with *“clip.mp4” has no audio stream … Choose an audio file or a video with sound.* Core `LoadAudio` decodes the whole first audio stream at once as 32-bit float, so the source may last at most 15 minutes and decode to at most 768 MiB (the same bounds as a returned FLAC; 15 minutes of 48 kHz stereo is about 330 MiB). A longer or very wide source (for example 10 minutes of 8-channel 96 kHz audio, about 1.7 GiB) is refused with its length and decoded size, so trim it or mix it down first. A file whose length, sample rate or channel count cannot be read is refused rather than guessed. There is no silent text-only fallback.
- The source is uploaded once when you press Run; the submitted intent carries the uploaded name and is frozen. Edits after Run belong to the next job.
- A cover is a melody reinterpretation: planning is always Melody, Lyrics come from you, and nothing copies the singer's voice, transcribes words, or preserves tempo, timbre or exact duration.

## Results

- Output is one FLAC under the output prefix (`raw/audio/…` with the default naming template). Native result handling decodes the whole file (pure-Rust `claxon`, CRC-checked) before it is cached, previewed or exported; a truncated or corrupt file is rejected as an invalid output rather than shown.
- The Workbench renders a standard audio player with controls and no autoplay; the queue shows ♪ for audio jobs. Generation metadata lists the music fields.
- **Settings from a song file** (0.4.35): every song DEAS makes carries its ComfyUI graph in the FLAC file. The same is read from MP3 and AAC (ID3), OGG, Opus, M4A, MKA and WebM, so songs from ComfyUI's own MP3 and Opus savers and most conversions keep their settings. **Metadata** shows its style, lyrics, model, seed, length and settings, in Generate, the Library and the media review, also for songs made with older versions. **More → Use these settings**, or dropping the song onto the preview, brings all of it back for ACE Music V1 Flash, ACE-Step and YuE2, with the seed fixed; **Reuse style and lyrics** fills only the texts. A cover's source song has to be chosen again. Audio enhancement runs after the graph and is not in the file, so it comes back only from Recent generation history. A file that lost the graph has nothing to show: exported without metadata, or converted by a program that drops it. FFmpeg keeps it for MP3, OGG and Opus, for M4A only with `-movflags use_metadata_tags`, and never for WAV; a WAV file is read when another program put an ID3 tag with the graph into it.
- Recent generation history restores a music record completely (pipeline, texts, planning, durations, encoder, sampling). The cover source must be re-selected explicitly; until then Run stays blocked and names the missing file.
- Save As follows the existing no-clobber output export; the decoded bytes are what was retained, never a re-fetch.

## What was verified, and what was not

Tested revisions: ComfyUI core `b1a247c9` (2026-10-19) for the YuE2/SheetSage2 node schemas and `SaveAudioAdvanced` history shape; ComfyUI-DaSiWa-Nodes `ab364c5` for the `YuE2 Song Style`/`YuE2 Lyrics` writer presets. The node schemas were captured in-process from a throwaway CPU-only ComfyUI (`--cpu`, port 8199, stopped afterwards): all compiled Full/Melody/Off/cover graphs pass `validate_prompt`; `LoadAudio` decodes a FLAC and an MP4 with audio and rejects a silent MP4 with the error above; `SaveAudioAdvanced` lists its FLAC under the `audio` history key.

Automated: Rust compiler/validation/prerequisite/FLAC-transport tests, header-detection test, Vitest suites for `MusicPrompts`, `MusicSettings`, Run Plan, metadata, history restore and the Workbench music flows, six-locale key parity.

**Separate YuE2 files (MD-07).** On ComfyUI core `4bfeebcfa` a local INT8 ConvRot checkpoint was split into its three files and both forms ran the whole recipe with the real weights on the CPU: ten music tokens, two sampling steps, 0.4 s of audio, bit-identical result (`tools/verify_split_yue2.py`). All Full/Off/Cover graphs of both forms pass the core's own validation (`tools/validate_ace_graphs.py`). A full-length song from separate files on a graphics card, and the SheetSage2 cover with them, are not yet run.

**Not verified:** the layout/screenshot gate does not switch Generate to the music pipelines, so narrow-width geometry of the music controls is unchecked; no song has been generated with real weights (GPU runs were not authorized in this slice), so music quality, ABC-mode behavior, cover melody relationship, scoped cancellation during generation and actual duration/sample-rate/VRAM are unmeasured. FLAC playback was exercised in the Chromium test runtime only — Linux WebKitGTK and Windows WebView2 playback and the Windows runtime are not verified. SheetSage2 list multiplicity on a live backend was not observed.

**ACE Music Flash (0.4.5).** The official-path slice is covered by the Rust compiler/detection tests, typecheck, test:core and the targeted vitest suites above. A real 30 s song ran on a throwaway Windows backend (16 GB test PC GPU, INT8 convrot, Dec 11 core code overlay): the official nodes accepted the DEAS-shaped graph, the prompt executed in 15.76 s and the FLAC verified as 30.000 s, 48 kHz stereo. Native DEAS click-through, Windows-app playback/export and audio post-pairing remain open in [PLAN](PLAN.md#m-03--ace-music-v1-flash-official-comfyui-core-nodes).

## License notice

The inspected YuE2 checkpoint header declares CC-BY-NC-4.0. The ACE Music V1 Flash weights are released under the ACE Music v1 Flash Community License Agreement (the code is Apache-2.0; the language model derives from the Apache-licensed Qwen3.5-2B-Base). Verify the model card, the SheetSage2 encoder terms, the community license agreement and the ComfyUI core license before adding either to a download catalog or redistributing outputs commercially. This page is a usage note, not legal advice.
