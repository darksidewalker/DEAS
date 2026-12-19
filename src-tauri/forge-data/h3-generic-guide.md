# MiniMax H3 — DEAS generic guide

This is a DEAS-authored generic guide to writing MiniMax H3 video prompts.
It is **not** MiniMax's official guide and does not reproduce it. It teaches
the prompt structure DEAS and the DaSiWa node pack use, from their own
segment, builder and Director handling. It gets base modes right in most
cases; for authoritative field-by-field rules, fetch the official guide
from Chat's H3 guide panel (licence-gated, stored only on this machine).

## The shape of every H3 prompt

H3 takes one prompt and returns 5–15 seconds of video with native stereo
audio. The prompt is a shooting script, not a description. Write it as
shots, then say what is heard, then what music plays.

### Base modes: three fields

T2VA (text to video), I2VA (first frame), FL2VA (first + last frame) and
L2VA (last frame) all use the same three fields, in this order:

```
integrated_multimodal_description: <shots, camera, dialogue, audio cues>
overall_soundscape: <ambient and diegetic sound only>
non_diegetic_music: <background score only, or none>
```

- `integrated_multimodal_description` carries everything visual and
  spoken: who, where, what happens, in what order, and how the camera
  moves. Anchor the timeline with `[Shot N]` markers and timestamps
  (for example `At 00:05.000, ...`). Say the camera move in words —
  push in, track, pan, tilt, orbit, static — and name the shot size
  (wide, medium, close-up).
- Reference pictures in endpoint modes are `<Picture 1>`, `<Picture 2>`,
  … in timeline order. I2VA: `<Picture 1>` is the first frame at
  0.00 seconds. FL2VA: `<Picture 1>` is the first frame and
  `<Picture 2>` the last, at the clip's final second. L2VA: `<Picture 1>`
  is the last frame.
- Dialogue goes inside the description, tagged by speaker. Give each
  speaker a stable label (`(S1)`, `(S2)`, …) the first time they speak
  and write lines as `<d>[English] The line.</d>`. Keep each line short
  and say who is speaking.
- `overall_soundscape` is sound from the scene: room tone, footsteps,
  weather, machinery, voices' ambience. No music here.
- `non_diegetic_music` is the score the viewer hears but nobody in the
  scene makes: genre, tempo, instruments, when it enters and resolves.
  If there is no music, say so plainly instead of inventing a score.

### REF2VA (full reference): six sections

REF2VA borrows identity, style, motion, composition or sound from up to
9 images, 3 videos and 3 audio clips (12 files total). It uses six
sections, in this order:

1. `subject_definitions` — who or what each subject is. Use
   `<Subject 1>`, `<Subject 2>`, … for people and things that recur.
   Say what is borrowed (appearance, motion, style) and from which
   reference.
2. `summary` — one or two sentences: what the target clip is and what
   it transfers from the references.
3. `retention_analysis` — for each subject and reference, how much is
   kept. Visual terms: `fully_preserved`, `partially_preserved`,
   `attribute_transfer`, `weak_reference`. Audio terms: `fully_copy`,
   `partially_copy`, `reference`, `weak_reference`. State explicitly
   what must *not* follow: a motion clip lends movement only, unless
   it also lends the performer, scene or camera.
4. `detailed_description` — the shots themselves, as in base modes.
   Cite references by label: `<Picture N>` for concrete frames,
   `<Video N>` for structural pacing and editing, `<Audio N>` for sound
   references. Times inside a reference are reference times; times in
   the target are target times — never mix them.
5. `overall_soundscape` — scene sound, as in base modes.
6. `non_diegetic_music` — the score, as in base modes.

## Rules that save rewrites

- One idea per shot. If a shot needs two camera moves or two subjects
  doing unrelated things, split it into two shots.
- Describe what is visible and audible, not the mood in the abstract.
  "Cold light through blinds, dust in a shaft of sun" beats "a melancholy
  atmosphere".
- Every human is an adult. Never use age-reducing words (girl, child,
  teen, youthful, innocent, petite) for a person.
- Keep the whole prompt within about 7,000 characters. A prompt that
  runs long loses its ending.
- Write in the language the brief uses; dialogue keeps its own language
  tag. Do not translate the brief's named details away.
- Say nothing about model settings, aspect ratio or duration inside the
  prompt — those are job settings, not prompt text.

## Example (base mode)

```
integrated_multimodal_description: [Shot 1] At 00:00.000, a wide shot of a night harbour, rain on the quay, a lone figure in a yellow coat walking toward the camera. [Shot 2] At 00:04.000, the camera pushes in to a medium shot as she stops under a street lamp and looks out at the water. The young woman with a low, tired voice (S1) says: <d>[English] Still here?</d>

overall_soundscape: Rain on wet stone and a distant harbour horn throughout. Footsteps on the quay in [Shot 1], then silence under the lamp in [Shot 2].

non_diegetic_music: Sparse piano, slow and quiet, entering under [Shot 2] and holding one note to the end.
```
