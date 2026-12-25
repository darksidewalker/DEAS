# Multi-pass sampling

**Studio → Options → Multi-pass** samples the result of a generation again: few steps, little noise,
the same model, LoRAs, prompts, references and mask. Off by default. When it is off, jobs are
exactly the ones DEAS built before.

| Control | Meaning |
| --- | --- |
| Sample the result again | The switch |
| Passes | All passes together, the first generation included. 2 = the generation and one follow-up, up to 6 |
| Steps per follow-up pass | Shared by all follow-up passes. Until you type a number it is steps of the generation × denoise, at least 2 (20 steps at 0.2 = 4) |
| Follow-up denoise | How much each follow-up pass may change, 0.05 to 0.95. Default 0.2 |

The steps are steps that really run: 4 steps at 0.2 are the last 4 of a 20-step schedule. The noise
that a denoise value adds depends on the model. MiniMax H3 shifts its schedule strongly (Shift 10),
so 0.2 there starts at about 0.71 of full noise; on SDXL it is far milder. Lower the value if a
model redraws too much.

## What to expect

Measured on a 32 GB card, one prompt and seed per model:

- **0.2 keeps the picture.** People, pose, composition and cuts stay; textures, small objects and lettering are drawn anew. It does not repair lettering.
- **Each further pass moves further away** from the Original. Three passes change more than two.
- **MiniMax H3:** 0.2 is fine although it starts at 0.71 of full noise. 0.05 to 0.1 changes less and came out a little sharper. The sound is sampled again too: at 0.2 it kept its course but was 17 % louder, with three passes 29 %. Faces and lips move slightly differently.
- **Qwen Image 2.1 Turbo changes most**, because its schedule has few steps. The scene stays, branches and snow do not.
- **SDXL at 0.4** still keeps the figure and the scene.

## Two results, one job

1. The first generation is decoded and saved as **Original** (`…_original`).
2. Only then the follow-up passes start. Each one reads the latent of the pass before it, with new
   noise from the seed (seed + 1, + 2, …).
3. The last pass is saved as **Processed**.

If a follow-up pass fails or you press Stop, the Original stays. The queue shows which pass is at
work (*Pass 2/3 · 3/4*). Stop ends the whole chain.

Later stages work on the last pass, in this order: multi-pass → De-rope → Refine faces → Refine or
latent upscale / Hi-Res Regenerate → TVE. Lying Sigma changes the first pass only.

## What runs it

| Models | |
| --- | --- |
| All image models | Yes: text to image, image to image, inpaint (only the masked area changes, in both results), references, regional prompts, custom sigmas |
| Models with a fixed schedule (Qwen Image 2.1 Turbo, your own sigmas) | Yes. Denoise decides how many of the last steps run again; the steps field is locked |
| MiniMax H3 pictures (edit, references, Director) | Yes |
| MiniMax H3 video | Yes, picture and sound are sampled together. Not with Continuity or **Keep a draft of each clip**: the node pack accepts a saved take only straight from the Director's sampler |
| MiniMax H3 HyperFlow Flash | Yes, on the last steps of its stored schedule (one of 4 or 6 steps at 0.2) |
| Wan 2.2 | Yes, on the low-noise model alone. The denoise may not exceed its share of the steps (2 High of 4 steps: 0.5). Not with **Stream** alone, because that saver writes one result only |
| LTX 2.3 / 2.5 | No. LTX samples in passes of its own: use **Passes** in the video settings |
| Music, joined clips, transitions, refining a saved clip, TVE | No |

On LTX and music the switch is greyed out with this reason, and the Run Plan says it too when the
switch was left on. On the other models a combination that cannot run blocks **Run** and names the
reason; a pass is never left out silently.

The Run Plan lists the passes. The settings are kept with drafts, presets and history, and come back
from a picture or video DEAS saved. Upscale or Refine alone, and automatic SAM refine, do not repeat them.

Agents send the same block as `multiPass`: see [Agent API](AGENT-API.md).

## State

Graphs of every image family, Wan and H3 are tested, and the main ones validated against the real
nodes without loading a model. One SDXL picture (512 × 512, 3 passes) and one inpaint ran on the CPU: the
Original was written before the follow-up passes, and nothing outside the mask changed. 16 GPU runs
on six models are recorded in [Verification](VERIFICATION.md#multi-pass-on-a-gpu-0434-2026-12-25). Not run on
a GPU: Flux.2, Flux.3 and the other image families, HyperFlow Flash, inpaint, Windows.
