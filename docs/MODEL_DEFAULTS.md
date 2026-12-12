# Model Defaults Matrix — DEAS vs researched recommendations

Research date: 3 November 2026 (web research; source per row). Current column is the verbatim
`defaults` block of `src/families/builtin.json` (steps / CFG / sampler / scheduler / size).
Recommendation column prefers the official model card / official docs, then the official Comfy-Org
workflow template; community canon is listed only where no official source exists.
Verdicts drive the PLAN.md §4.5 checklist ("Verify every family default against real suggested
defaults"); nothing in Studio changes because of this file.

| Family (builtin.json id) | DEAS current | Researched recommendation | Verdict | Source |
|---|---|---|---|---|
| sd15 | 512², 20, CFG 7, dpmpp_2m, karras | Community canon 20 / 7 / dpmpp_2m / karras; ComfyUI default graph 20 / 8 / euler / normal | keep (community canon) | [Comfy-Org default graph](https://github.com/Comfy-Org/workflow_templates/blob/main/archived/default.json), [community sampler chart](https://www.reddit.com/r/StableDiffusion/comments/1fooj3x/choosing_a_sampler_and_scheduler_for_your_image/) |
| sdxl | 1024², 28, CFG 3.5, euler, normal | Template 25 / 8 / euler / normal; community 20–28 / 5–7.5 / dpmpp_2m / karras | user preference: euler + CFG 3.5 (Illustrious canon) | [sdxl_simple_example.json](https://github.com/Comfy-Org/workflow_templates/blob/main/templates/sdxl_simple_example.json) |
| pony (SDXL sub-family) | sdxl values | Card: 25 steps, euler_a, quality tags (`score_9, score_8_up, source_anime`) in the positive prompt, CFG ~7 (community) | keep; prompt-style note | [Pony Diffusion V6 XL](https://huggingface.co/LyliaEngine/Pony_Diffusion_V6_XL) |
| illustrious (SDXL sub-family) | sdxl values (CFG 3.5 default by user preference) | Card: 20–28 steps, CFG 5–7.5, euler_a; negative example on card | adopt card negative; DEAS CFG 3.5 = community Illustrious practice | [Illustrious-XL v0](https://huggingface.co/OnomaAIResearch/Illustrious-xl-early-release-v0) |
| sd3 (SD3.5) | 1024², 28, CFG 4.5, dpmpp_2m, karras | Official template 20 / 4.01 / euler / sgm_uniform (SD3 shift 3.0); community canon 28 / 4.5 / dpmpp_2m / karras | keep (community canon); shift 3.0 already declared | [sd3.5_simple_example.json](https://github.com/Comfy-Org/workflow_templates/blob/main/templates/sd3.5_simple_example.json), [ComfyUI_examples SD3](https://comfyanonymous.github.io/ComfyUI_examples/sd3/) |
| anima | 1024², 30, CFG 4, er_sde, simple | Official 30 / 4 / euler (template ships er_sde) / simple; negative `worst quality, low quality, score_1, score_2, score_3, blurry, jpeg artifacts, sepia`; turbo branch 8 / CFG 1 | keep; adopt recommended negative | [Comfy Anima docs](https://docs.comfy.org/tutorials/image/anima/anima), [image_anima_base_v1.json](https://github.com/Comfy-Org/workflow_templates/blob/main/templates/image_anima_base_v1.json) |
| moss-image | 1024², 50, CFG 3.0, euler, sgm_uniform; SLG **Skip layers** field default 22 (empty = off); card negative prefilled | **Official card: 50+ steps, CFG 3.0 (3.0–6.0), euler + sgm_uniform, shift 5.0, SLG `uncond_skip_layers=[22]`, negative `nsfw, worst quality, bad anatomy, watermark, jpeg artifact`; 8-step DMD LoRA / 4-step rapid at CFG 1.** Comfy-Org template ships 25 / 2.5 / er_sde / simple + SLG layer 22 scale 0.5 | **landed card canonical (card defaults, SLG field and negative prefill 2026-11-16 CPU slice, PLAN §4.5); turbo variants open** | [MOSS-Image USERGUIDE](https://github.com/OpenMOSS/MOSS-Image/blob/main/USERGUIDE.md), [comfyui/README](https://github.com/OpenMOSS/MOSS-Image/blob/main/comfyui/README.md) |
| ideogram4 | 1024², 20, CFG 4, euler, simple | Official: Default preset 20 steps (Quality 48 / Turbo 12), CFG 7 via DualModelGuider, Ideogram4Scheduler (mu 0.0 / std 1.75), dims multiples of 16 | **fix CFG 4→7**; scheduler is a dedicated node, not KSampler simple | [Comfy Ideogram docs](https://docs.comfy.org/tutorials/image/ideogram/ideogram-v4), [ComfyUI-Ideogram4 README](https://github.com/ideogram-oss/ComfyUI-Ideogram4/blob/main/README.md) |
| fibo2 | 1024², 20, CFG 4, euler, simple | Official dev 50 / CFG 5 / euler / simple; edit-turbo 4 / CFG 1 | **fix 20→50, 4→5 (dev)** | [image_fibo2_edit_dev_pe.json](https://github.com/Comfy-Org/workflow_templates/blob/main/templates/image_fibo2_edit_dev_pe.json), [briaai/Fibo-2.0-dev](https://huggingface.co/briaai/Fibo-2.0-dev) |
| ernie | 1024², 20, CFG 4, euler, simple | Official 20 / 4 / euler / simple; turbo 8 / CFG 1 | keep | [image_ernie_image.json](https://github.com/Comfy-Org/workflow_templates/blob/main/templates/image_ernie_image.json) |
| omnigen2 | 1024², 20, CFG 4, euler, simple | Official usage tips 50 steps, CFG 4.0, euler (dpmsolver++ for fewer steps), negative `blurry, low quality, text, watermark` | **fix 20→50**; adopt negative | [BAAI/OmniGen2](https://huggingface.co/BAAI/OmniGen2), [example_t2i.sh](https://github.com/VectorSpaceLab/OmniGen2/blob/main/example_t2i.sh) |
| boogu | 1024², 20, CFG 4, euler, simple | Official turbo: 4 steps, CFG 1, lcm, sgm_uniform; Base variant unverified | **fix to turbo defaults (4 / 1 / lcm / sgm_uniform)** | [Comfy Boogu docs](https://docs.comfy.org/tutorials/image/boogu/boogu-image-0.1), [turbo template](https://github.com/Comfy-Org/workflow_templates/blob/main/templates/image_boogu_image_0_1_turbo_t2i.json) |
| kandinsky5-image | 1024², 20, CFG 4, euler, simple | Official 50 / CFG 3.5 / euler / simple, shift 3.0 (ModelSamplingSD3) | **fix 20→50, 4→3.5; shift 3.0** | [image_kandinsky5_t2i.json](https://github.com/Comfy-Org/workflow_templates/blob/main/templates/image_kandinsky5_t2i.json) |
| pixart | 1024², 20, CFG 4.5, dpmpp_2m, normal | Community 20–30 / 4.5–6 / dpmpp_2m / karras (no official sampling published) | keep (community) | [PixArt-Sigma card](https://huggingface.co/PixArt-alpha/PixArt-Sigma-XL-2-1024-MS) (resolution only) |
| hunyuan-dit | 1024², 30, CFG 5, dpmpp_2m, normal | Official app 100 / CFG 6 / ddpm; distilled 25; Comfy community 20–30 / 4.5–5.5 | keep (community; matches distilled band) | [Tencent/HunyuanDiT](https://github.com/Tencent/HunyuanDiT) |
| hidream | 1024², 50, CFG 5, euler, normal | Official Full 50 / 5 / **uni_pc** / **simple** / **shift 3.0**; Dev 28 / CFG 1 / shift 6; Fast 16 / CFG 1 | **fix sampler+scheduler+shift (Full)**; Dev/Fast need CFG 1 path | [Comfy HiDream docs](https://docs.comfy.org/tutorials/image/hidream/hidream-i1) |
| pixeldit | 1024², 20, CFG 4, euler, simple | Official 30 / CFG 4 / **er_sde** / simple, negative `low quality, worst quality, over-saturated, blurry, deformed, watermark` | **fix 20→30, euler→er_sde**; adopt negative | [image_pixeldit_t2i.json](https://github.com/Comfy-Org/workflow_templates/blob/main/templates/image_pixeldit_t2i.json) |
| mage (Mage-Flow) | 1024², 30, CFG 5, euler, simple | Official 30 / 5 / euler / simple; turbo 4 / CFG 1 | keep (already the blueprint) | [image_mage_flow_t2i_int8.json](https://github.com/Comfy-Org/workflow_templates/blob/main/templates/image_mage_flow_t2i_int8.json) |
| flux | 1024², 20, CFG 1, euler, simple | Official 20 / CFG 1 / euler / simple, ModelSamplingFlux shift 1.15 + FluxGuidance 3.5 (the "shift 3.0" lore is SD3-era) | keep; shift 1.15 | [flux_dev_full_text_to_image.json](https://github.com/Comfy-Org/workflow_templates/blob/main/templates/flux_dev_full_text_to_image.json) |
| flux2 | 1024², 20, CFG 5, euler, simple | Official Klein base 20 / CFG 5 / euler + Flux2Scheduler (built-in shift, no ModelSampling node); distilled 4 / CFG 1; Dev 20 / CFG 1 + FluxGuidance 4 | keep | [image_flux2_klein_text_to_image.json](https://github.com/Comfy-Org/workflow_templates/blob/main/templates/image_flux2_klein_text_to_image.json) |
| flux3 | 1024², 15, CFG 1, er_sde, simple | Official Comfy-Org Klein t2i template: 15 / CFG 1 / **er_sde** / simple, UNETLoader flux3-image-klein + CLIPLoader qwen3vl_4b (type flux3) + flux2-vae + EmptyFlux2LatentImage; BFL card adds per-variant values (distilled 16 no-CFG, Base 50 / CFG 4) | **fix applied (15/er_sde)**; TE pattern `qwen3vl_4b` added for the BFL/Comfy file names; variant values are owner guidance, not the family default | [image_flux3_klein_t2i.json](https://github.com/Comfy-Org/workflow_templates/blob/main/templates/image_flux3_klein_t2i.json), [BFL card](https://bfl.ai/blog/flux-3-image-klein) |
| chroma | 1024², 26, CFG 4, euler, simple | Official 26 / **CFG 3.5** / euler / **beta** / Flow-Shift 1.0 | **fix CFG 4→3.5, simple→beta, shift 1.0** | [image_chroma_text_to_image.json](https://github.com/Comfy-Org/workflow_templates/blob/main/templates/image_chroma_text_to_image.json), [Chroma1-HD card](https://huggingface.co/lodestones/Chroma1-HD) |
| lumina2 (NetaYume) | 1024², 30, CFG 4, res_multistep, simple | Official 30 / 4 / res_multistep / simple, shift 4.0 (ModelSamplingAuraFlow) | keep; shift 4.0 | [image_netayume_lumina_t2i.json](https://github.com/Comfy-Org/workflow_templates/blob/main/templates/image_netayume_lumina_t2i.json) |
| z-image | 1024², 8, CFG 1, res_multistep, simple | Official Turbo 8 / 1 / res_multistep / simple, shift 3.0 (base 25 / CFG 4) | keep; shift 3.0 | [image_z_image_turbo.json](https://github.com/Comfy-Org/workflow_templates/blob/main/templates/image_z_image_turbo.json) |
| krea-2 | 1024², 8, CFG 1, euler, simple | Official turbo 8 / 1 / euler / simple; RAW 52 steps (CFG community 2–3, unverified) | keep (turbo default) | [Comfy Krea 2 docs](https://docs.comfy.org/tutorials/image/krea/krea-2), [image_krea2_turbo_t2i.json](https://github.com/Comfy-Org/workflow_templates/blob/main/templates/image_krea2_turbo_t2i.json) |
| qwen-image-2.1 | 2048², 20, CFG 4, euler, simple | Official 25 steps, CFG 1 (raise only when a negative prompt is used), euler / simple, native 2048; Turbo 8 with fixed ManualSigmas. Exception: the Dark Wizards masked Replace sets CFG 4 (measured: CFG 1 drew the replacement in 0 of 6 seeded masked runs, CFG 4 in 6 of 6) | **fix CFG 4→1, steps 20→25** | [Qwen-Image 2.1 docs](https://docs.comfy.org/tutorials/image/qwen/qwen-image-2-1), [image_qwen_image_2_1_t2i.json](https://github.com/Comfy-Org/workflow_templates/blob/main/templates/image_qwen_image_2_1_t2i.json) |
| qwen-image-2.1-turbo | 1024², 8, CFG 1, euler, simple | Official turbo 8 / CFG 1 (fixed schedule) | keep | [Qwen-Image-2.1-Turbo](https://huggingface.co/Qwen/Qwen-Image-2.1-Turbo) |
| minimax-h3-hyperflow | 1024×768, 6, CFG 1, euler, simple | Upstream README step grids: 4 (speed) / 6 (default) / 8 (quality) unshifted sigmas (`video_shift 12`, `audio_shift 3`), euler, **CFG 1 with no negative prompt** (two-time `(t,r)` conditioning); GGUF checkpoints via the ComfyUI-HyperFlow-Flash pack loader + `HyperFlowSigmas` | **variant: fixed 4/6/8-step schedule, euler enforced; sigma shift and learned latent upscale are not offered.** INT8 convrot hub partition is Python-runtime only and rejected | [VideoRebirthAI/hyperflow-h3-flash README](https://huggingface.co/VideoRebirthAI/hyperflow-h3-flash), [ComfyUI-HyperFlow-Flash](https://github.com/Video-Rebirth/ComfyUI-HyperFlow-Flash) |
| minimax-h3 | 1024×768, 30, CFG 3, euler, simple | Official template base 30 steps (**8-step turbo LoRA** per template note; community lightning LoRAs run 4), shift 1, CFG via BasicGuider (CFG-1 path with the LoRA). Sampler: the reference `MiniMaxH3Scheduler` (diffusers) is rectified-flow **Euler**; the Comfy templates ship `res_multistep` / simple; community test: euler/simple, euler/beta, er_sde/beta safe on every few-step setup, res_multistep/beta and dpmpp_2m_sde/karras broke (see [H3 sampler](#minimax-h3-sampler-default-0369)) | **euler / simple since 0.3.69** for base and turbo; base 30 / CFG 3, turbo-named file 8 / CFG 1 | [image_minimax_h3_t2i.json](https://github.com/Comfy-Org/workflow_templates/blob/main/templates/image_minimax_h3_t2i.json), [MiniMaxAI/MiniMax-H3](https://huggingface.co/MiniMaxAI/MiniMax-H3), [MiniMaxH3Scheduler](https://huggingface.co/docs/diffusers/en/api/schedulers/minimax_h3) |
| minimax-h3-image | 2048², 6, CFG 1, euler, simple | Official Comfy-Org H3-Image t2i/edit templates: 6 / CFG 1 / euler / simple with a `ConditioningZeroOut` negative; the shipped pruned checkpoint declares `pdd_steps 6` (bounded header read). Canvas: the core node steps by 16 and defaults to 2048² ("tuned for 2048x2048 pixels of area"); templates pick 16 MP via ResolutionSelector — DEAS starts conservative | **landed 0.4.2 (t2i)**; edit references and a real GPU run stay open | [image_minimax_h3_image_t2i.json](https://github.com/Comfy-Org/workflow_templates/blob/main/templates/image_minimax_h3_image_t2i.json), [Comfy-Org/MiniMax-H3-Image](https://huggingface.co/Comfy-Org/MiniMax-H3-Image) |
| wan | 720×1280, 4, CFG 1, euler, linear_quadratic | Official 14B lightning 4 steps (2+2 stages) / CFG 1 / euler, ModelSamplingSD3 shift 5.0, scheduler simple; 5B 20 / CFG 5 / uni_pc / shift 8 | keep steps; **scheduler simple, shift 5.0 (14B)** | [video_wan2_2_14B_t2v.json](https://github.com/Comfy-Org/workflow_templates/blob/main/templates/video_wan2_2_14B_t2v.json) |
| ltx-2 | 1280×704, 8, CFG 1, euler_cfg_pp, linear_quadratic | Not covered by official Comfy-Org templates in this research pass | unverified | — |
| ltx-2.5 | 1280×704, 8, CFG 1, euler, linear_quadratic | Not covered by official templates here. 8 steps / CFG 1 / euler are the values of the V-19 GPU runs (768×512, a distilled community FP8 merge); unverified for the official dev checkpoint. Frame grid 8k+1, canvas multiple 32, 128-channel latent as 2.3 (measured). Gemma 4 text encoder as one file (projection baked in) | unverified | — |
| sam3 | (no sampling defaults) | Segmentation model, no KSampler path | n/a | — |
| ace-step | (variant-specific music profiles) | Variant-specific; see ACE-Step table below. Turbo values are not valid generic defaults. | **applied per resolved variant; unresolved identities blocked** | [Comfy ACE-Step 1.0](https://docs.comfy.org/tutorials/audio/ace-step/ace-step-v1), [Comfy ACE-Step 1.5](https://docs.comfy.org/tutorials/audio/ace-step/ace-step-v1-5) |
| yue2 | 1024², 32, CFG 1, dpm_2, sgm_uniform | Official template identical (music model; the 32/1/dpm_2/sgm_uniform is its KSampler leg) | keep | [audio_yue2_text2music.json](https://github.com/Comfy-Org/workflow_templates/blob/main/templates/audio_yue2_text2music.json) |
| ace-music-flash | 15 steps, CFG 1, ab3, simple, denoise 1 | Official template (audio_ace_music_flash.json, inspected 2026-12-12): the KSampler leg is 15 / CFG 1 / ab3 / simple with a ConditioningZeroOut negative; the model declares a sampling multiplier of 1.0 (no shift patch). LM stage defaults per the core (see section below); duration is a 0.08–600 s ceiling on the 0.04 s frame grid | keep; LM widgets not exposed yet | [audio_ace_music_flash.json](https://github.com/Comfy-Org/workflow_templates/blob/main/templates/audio_ace_music_flash.json), [Comfy-Org/ACE-Music-V1-Flash](https://huggingface.co/Comfy-Org/ACE-Music-V1-Flash) |

## MiniMax H3: turbo-merge variant (filename evidence)

`builtin.json` → `minimax-h3.variants` declares one variant: a file whose name contains the whole word *turbo* or *lightning* is treated as a merge of the 8-step turbo LoRA. Its starting values are **8 steps, CFG 1**; the sampler/scheduler stay the family's euler / simple. This follows the official template note that the 8-step turbo LoRA runs at 8 steps and CFG 1, and the DaSiWa merge recipes (`*.txt` beside the model: *H3 Turbo complete*, `pika_h3_flex_turbo_8step`). The evidence is the filename only: a merged LoRA leaves no header marker. Since 0.3.47 Movie Maker uses these values as starting Steps/CFG. Generate's own starting settings still use the family defaults (30 / CFG 3).

## MiniMax H3: sampler default (0.3.69)

Researched 1 December 2026. DEAS starts MiniMax H3 base and turbo models on **euler / simple** (previously `res_multistep` / simple). Steps and CFG are unchanged: base 30 / CFG 3, a turbo/lightning-named file 8 / CFG 1. Users can still pick any sampler the backend lists, and saved per-model drafts keep their own values.

| Setup | What the source ships or recommends | Source |
|---|---|---|
| Reference implementation | `MiniMaxH3Scheduler` = rectified-flow Euler (eta 0) with exponential sigma shift | [diffusers MiniMaxH3Scheduler](https://huggingface.co/docs/diffusers/en/api/schedulers/minimax_h3) |
| Base model + LightX2V turbo LoRAs (fl2v 4-step 768p, fl2v 8-step, ref2v 4-step) | `res_multistep` / simple in every Comfy-Org H3 video and t2i template (t2v/i2v 4 steps with the 8-step LoRA loaded, r2v/ControlNet 20) | Comfy-Org `video_minimax_h3_{t2v,i2v,i2v_continuation,r2v,multiframe_reference,fun_controlnet_union}.json`, `image_minimax_h3_t2i.json` |
| larryvrh turbo LoRA (v4 step 600 EMA) | its own *MiniMax-H3 Turbo Sampler* node, scheduler **simple**, 4–8 steps (6–8 best), strength 1.0 | [larryvrh/MiniMax-H3-Turbo-Lora](https://huggingface.co/larryvrh/MiniMax-H3-Turbo-Lora) |
| FastH3 8-step distilled checkpoints | `res_multistep` / simple, `MiniMaxH3SigmaShift` 10 / 3; FastH3 OmniRef: **euler** / simple, shift 12 / 3 | Comfy-Org `video_fastvideo_fasth3_{t2v,i2v}.json`, `video_fasth3_ominiref_r2v.json` |
| MiniMax H3 Image (CFG-distilled image checkpoint) | **euler** / simple, 6 steps, CFG 1 | Comfy-Org `image_minimax_h3_image_{t2i,edit,character_swap}.json` |
| HyperFlow H3 Flash | **euler** enforced (own family `minimax-h3-hyperflow`) | [VideoRebirthAI/hyperflow-h3-flash](https://huggingface.co/VideoRebirthAI/hyperflow-h3-flash) |
| Pika H3 Flex LoRA | `lcm` + fixed `ManualSigmas` (6 steps) | Comfy-Org `video_pika_h3_flex_*.json` |
| P-Image OSS LoRA | `er_sde` + fixed `ManualSigmas` (8 steps) | Comfy-Org `image_p_h3_*.json` |
| Community workflows (Civitai) | er_sde/beta57, er_sde/beta, euler/simple, res_multistep/simple, euler/beta57 | [stuubzzz sampler test](https://stuubzzz.studio/blog/minimax-h3-sampler-scheduler-settings/) |

Community A/B (one shot, one seed, five public turbo/few-step workflows at 6–14 steps, RTX 5090): **euler/simple, euler/beta and er_sde/beta** rendered without gross failure on all five; `res_multistep/beta` gave speckle or pink/magenta casts on three, `dpmpp_2m_sde/karras` gave noise on four. `res_multistep` itself was fine on `simple`. `er_sde/beta` cost 2.2× wall time in one workflow (158.8 s vs 72.7 s for euler/simple) and nothing extra in the other two.

Why euler rather than er_sde: euler is the model's reference sampler, deterministic (same seed → same result, which Continuity and Regenerate rely on), it holds with both `simple` and `beta`, and it is what the distilled H3 variants (H3 Image, OmniRef, HyperFlow) ship. `er_sde` is stochastic (fresh noise every step); it was equally safe on turbo LoRAs in the community test but not better, sometimes slower, and only the P-Image LoRA ships it — on its own fixed sigmas. Pika Flex and P-Image ship fixed `ManualSigmas` in their templates; whether those beat euler/simple is untested. Owner run: the turbo merge of `pika_h3_flex_turbo_8step_hd_ref2va` (1.0) works with euler / simple at 8 steps.

Not measured by DEAS: no owned GPU A/B of euler vs res_multistep vs er_sde on H3 yet; the community test is one seed per setting.

## MiniMax H3: VAE and Hi-Res Regenerate defaults (0.3.88, owner preference)

| Setting | DEAS default | Reference | Verdict |
|---|---|---|---|
| Video VAE auto-pick | **Video INT8 ConvRot** (`minimax_h3_video_vae_int8_convrot`), then video fp16, then Sol INT8, then Sol fp16 | Comfy-Org template workflows load `minimax_h3_video_vae_fp16` | **owner decision 2026-12-07**: the Sol decoder leaves faint seams on its 128-px attention-window grid on smooth skin ([Comfy-Org/ComfyUI#17429](https://github.com/Comfy-Org/ComfyUI/issues/17429), open; Sol fp16 and int8 identically, the video VAE not at all - measured row-edge at the grid borders 1.62 vs 1.40 on a same-latent round-trip; horizontal grid lines cross the eyes / the lower-third face). The video VAE is seam-free at both precisions (int8 decodes like fp16, 43.6 dB, -31 % time, smaller file). Sol stays the fallback: ~10 s faster per draft, 30-40 s at 2K, a third of the size, slightly softer at draft size (Laplacian variance 81-90 %), equal after Regenerate 2K. The earlier "Sol INT8 first" preference came from a measured A/B (2026-12-05, GXS turbo INT8, 544×704, 124 frames: identical audio, same speeds) whose "seamless" reading missed the faint grid seams. |
| Hi-Res Regenerate refine strength | **start noise 0.6**, two steps on the reference two-step shape (node pack 0.5.68 `refine_start`) | Open-H3-Regenerate-2K recipe: 3 steps from 0.909; its lighter two-step schedule starts at 0.70 | **user preference** (0.1 under the measured sweet spot 0.70): on three clips the composition held to 0.70 and moved from 0.75; the full recipe invented a figure inside a lightning flash |

Measured 2026-12-05 on the owner's 5090 with DaSiWa GXS turbo INT8, 8 steps euler/simple, shift 10/3, CFG 1: the VAE A/B on one I2VA clip (544×704, 124 frames, seed 2389412198), the Regenerate sweep on three clips (that one plus a T2VA photoreal close-up and a T2VA night street, one seed each). Comparative numbers, not a general quality claim.

## ACE-Step: variant-specific reference settings

These are the shipped per-variant music starting settings; template-backed rows follow official Comfy-Org graphs. Regular Base/SFT uses a documented DEAS step choice within the manufacturer’s recommendation. Training variants cannot be established from shared tensor shapes alone. AIO/split is a loader form, not a different training variant; the XL DiT and code-LM size are independent.

| Variant | Steps / diffusion CFG | Sampler / scheduler | Sampling patch | Source |
| --- | --- | --- | --- | --- |
| Original 1.0 | 50 / 5 | euler / simple | ModelSamplingSD3, shift 5 | [original song template](https://github.com/Comfy-Org/workflow_templates/blob/main/templates/audio_ace_step_1_t2a_song.json) |
| 1.5 Base / SFT | 50 / 7 | euler / simple | ModelSamplingAuraFlow, shift 1 | [manufacturer inference parameters](https://github.com/ace-step/ACE-Step-1.5/blob/main/docs/en/INFERENCE.md#diffusion-parameters): CFG 7 / shift 1 for Base/SFT; DEAS chooses 50 within recommended 32–64 steps |
| 1.5 Turbo | 8 / 1 | euler / simple | ModelSamplingAuraFlow, shift 3 | [split Turbo template](https://github.com/Comfy-Org/workflow_templates/blob/main/templates/audio_ace_step_1_5_split.json) |
| 1.5 XL Base | 50 / 6 | euler / simple | ModelSamplingAuraFlow, shift 3 | [XL Base template](https://github.com/Comfy-Org/workflow_templates/blob/main/templates/audio_ace_step1_5_xl_base.json) |
| 1.5 XL SFT | 50 / 7 | euler / simple | ModelSamplingAuraFlow, shift 3 | [XL SFT template](https://github.com/Comfy-Org/workflow_templates/blob/main/templates/audio_ace_step1_5_xl_sft.json) |
| 1.5 XL Turbo | 8 / 1 | euler / simple | ModelSamplingAuraFlow, shift 3 | [XL Turbo template](https://github.com/Comfy-Org/workflow_templates/blob/main/templates/audio_ace_step1_5_xl_turbo.json) |

Regular Base/SFT follows the manufacturer’s explicit Base/SFT parameter guidance, while XL rows follow their exact Comfy templates. Additional shift/continuous distilled forms remain unresolved rather than guessed Turbo. Do not copy the XL Base CFG into regular Base or SFT. The 1.5 encoder's LM CFG (node default 2), temperature (0.85), top-p (0.9), top-k (0) and min-p (0) are separate from diffusion CFG; the installed core declares them in `TextEncodeAceStepAudio1.5`. Preserve per-model user overrides when revisiting a model.

## ACE Music V1 Flash: official core-node settings

The official ComfyUI graph (template `audio_ace_music_flash.json`, inspected 2026-12-12) samples the DiT with **ab3 / 15 steps / CFG 1 / simple / denoise 1** and a `ConditioningZeroOut` negative; the model declares a sampling multiplier of 1.0 (no shift patch). The language model's stages keep the core's `SAMPLING_DEFAULTS` (comfy/text_encoders/ace_music_flash.py); DEAS does not expose them yet:

| LM stage | top-k | top-p | temperature | penalty window | repetition penalty |
| --- | --- | --- | --- --- | --- | --- |
| plan | 30 | 0.9 | 1.0 | 0 | 1.0 |
| abc | 30 | 0.9 | 0.7 | 100 | 1.005 |
| music | 100 | 0.95 | 1.0 | 50 | 1.2 |

Loop depth defaults to 2 (the core allows 1–20 since PR 18386). Duration is a ceiling of 0.08–600 s on the 0.04 s frame grid (25 fps); the encoder returns the real length. The formatted caption+lyrics prompt is truncated by the core at 4096 characters — DEAS refuses instead of letting it truncate. Reference cost runs about 15 s of compute per 31 s of audio; the owned Windows card (RTX 4070 Ti SUPER, INT8 convrot) executed a 30 s song in 15.76 s (2026-12-12).

## Fix list (feeds PLAN.md §4.5 checklist)

moss-image (card canonical, incl. SLG + negative), ideogram4 (CFG 7), fibo2 (50/5), omnigen2
(50), boogu (turbo 4/1/lcm/sgm_uniform), kandinsky5 (50/3.5 + shift 3), pixeldit (30/er_sde +
negative), hidream (uni_pc/simple/shift 3), flux3 (15/er_sde, Klein-template canonical), chroma (3.5/beta/shift 1),
qwen-image-2.1 (CFG 1, 25 steps), minimax-h3 (30, euler/simple since 0.3.69), wan (simple + shift 5),
ace-step music profiles are applied per resolved variant; remaining real-model acceptance is in PLAN F3. Recommended negatives to adopt: anima, omnigen2,
pixeldit, illustrious, moss.

## Caveats

- Comfy-Org templates and model cards conflict for MOSS (template 25/2.5/er_sde vs card
  50+/3/euler/sgm_uniform) and SD3.5 (template 20/4.01/euler/sgm_uniform vs community
  28/4.5/dpmpp_2m/karras). The matrix treats model cards as canonical and records the template
  value where DEAS already mirrors it.
- Flux "shift 3.0" is SD3-era lore; official Flux workflows use ModelSamplingFlux shift 1.15
  with FluxGuidance.
- Video/audio families beyond wan/ace-step/yue2 (ltx-2) and the H3 video paths were not audited.
- Pony/Illustrious are SDXL sub-families in DEAS, not separate default blocks.
