# MiniMax H3 — DEAS generic guide

This is DEAS's own guide to how MiniMax H3 video prompts are written. It is
**not** MiniMax's official guide and contains none of its text, so it carries
no MiniMax licence terms. It states the same syntax as the H3 syntax notes
that the DaSiWa node pack's H3 Prompt Forge writes with
(`data/h3_syntax_notes/` in ComfyUI-DaSiWa-Nodes). In DEAS, H3 prompts are
written in Studio → Prompt Forge → Write for → MiniMax H3; Chat explains, it
does not write them. Someone who obtained MiniMax's official guide under its
own licence can save it as `h3-guide.md` in `<environment>/forge-data`, and
DEAS then shows that file here instead of this guide.

## The shape of every H3 prompt

H3 turns one prompt into 5–15 seconds of video with native stereo audio. The
prompt is a shooting script, not a description: shots in playback order,
then the non-musical sound, then the score. Write it in English; only the
words inside `<d>` (speech, lyrics) and writing visible in the picture keep
their own language. The whole prompt stays under about 7,000 characters — a
prompt that runs long loses its ending.

### Base modes: three fields

T2VA (text only), I2VA (first frame), FL2VA (first and last frame) and L2VA
(last frame) all use the same three fields, in this order:

```
integrated_multimodal_description: [Shot 1] ...

overall_soundscape: ...

non_diegetic_music: ...
```

- `integrated_multimodal_description` is the script: what is seen, the shots
  and the camera, who speaks or sings, and the sounds tied to on-screen
  events.
- `[Shot 1]` opens with the medium and look of the whole clip, then the
  opening framing, and never carries a time. Every later shot opens with the
  moment it cuts in: `[Shot 2] At 00:04.500, the camera cuts to ...` —
  minutes, seconds, milliseconds, each later than the last and inside the
  clip. Cut only when the next shot brings something new; a closer view of
  the same action is a camera move.
- One camera move per shot, written as a sentence: push in / pull out, zoom
  in / out, pan, tilt, truck, pedestal, arc shot, tracking shot, static
  shot, a slight or strong shake, POV, roll. Add `with small amplitude` /
  `with large amplitude` and `at slow speed` / `at fast speed` only when it
  matters.
- Voices get a stable ID the first time they are heard — `(S1)`, `(S2)`,
  a shared `(S1,S2)` for speaking together — with who they are and how they
  sound. The words go inside `<d>[Language] …</d>`, exactly as given. Off-screen
  narration uses `says in an off-screen voiceover` and then says the on-screen
  person's lips stay closed. A line running over a cut is marked
  `<scenetrans>` on both sides; a line cut off by the end of the clip ends
  with `<cutoff>`.
- Visible writing goes in double quotes exactly as written.
- `overall_soundscape`: one to four sentences of ambience, action sounds,
  breath and laughter — no dialogue, no music. `N/A` only when the person
  asked for complete silence.
- `non_diegetic_music`: one to three sentences on the score only the
  audience hears — instruments, tempo, rhythm, level changes, not feelings.
  Music inside the scene (a radio, a band) belongs in the description.
  `N/A` when there is no score.

### Frame modes: what the pictures fix

- **I2VA** — `<Picture 1>` is the clip at 0.00 seconds, inside `[Shot 1]`:
  restate what it fixes, then write forward from it.
- **FL2VA** — `<Picture 1>` opens the clip and `<Picture 2>` closes it: write
  the route between them, one continuous shot unless several were asked for;
  the final shot ends on the last frame.
- **L2VA** — `<Picture 1>` is the final frame, in the last shot: start from a
  believable earlier moment and arrive at it.

The line that pins each picture to its second is written by the MiniMax H3
Director from the mode and the duration — a prompt must not write it again.

### REF2VA (full reference): six sections

REF2VA borrows identity, style, motion, composition or sound from up to 9
images, 3 videos and 3 audio clips (12 files in total). It uses six
sections, in this order, all in English:

1. `subject_definitions` — one line per tracked item. `<Subject N>` is
   content the clip really uses (a person, place, prop, style, movement);
   one subject may come from several files. A standalone `<Picture N>` line
   is only for a picture that is an actual frame or a storyboard anchor; a
   picture that only shows a look is cited inside its subject. `<Video N>`
   is a whole-clip role (the source being edited or continued, or its
   camera, cutting and rhythm); `<Audio N>` is a sound copied or borrowed
   from. Video and audio labels are numbered separately.
2. `summary` — one short paragraph opening with the task type in square
   brackets, combined with ` + `: `keyframe completion`, `reference
   generation`, `video editing`, `video continuation`, `audio reuse`,
   `audio reference` — for example `[keyframe completion + reference
   generation] ...`. Only labels already defined.
3. `retention_analysis` — one line per label. Visual labels:
   `fully_preserved`, `partially_preserved`, `attribute_transfer`,
   `weak_reference`. Audio labels: `fully_copy`, `partially_copy`,
   `reference`, `weak_reference`. A motion clip lends movement only unless
   its role says more; new events in the target are not a loss of fidelity.
4. `detailed_description` — the overall look in a sentence or two **before**
   `[Shot 1]`, then the shots as in the base modes, with each label where its
   content first shows. About 350–500 words for a generation task. Times
   inside a reference are reference times; times in the target are target
   times — never mix them.
5. `overall_soundscape` — as in the base modes.
6. `non_diegetic_music` — as in the base modes.

## How DEAS and the Director handle it

- Prompt Forge returns the finished prompt with the field names — and, in
  the frame modes, the picture-timing line — already in place.
- Mode, duration, aspect ratio, resolution and seed are job settings in
  Studio, and H3 takes the frame from them. Never write an aspect ratio,
  resolution or format word (16:9, widescreen, 1080p) into the prompt — not
  in the REF2VA summary or the style sentence either — and no sampler, steps
  or model names. DEAS's Prompt Forge, hammer and Movie Maker do not even
  tell the writer the canvas.

## Rules that save rewrites

- One idea per shot. Two camera moves or two unrelated actions mean two
  shots.
- Describe what is visible and audible, not mood in the abstract: "cold
  light through blinds, dust in a shaft of sun" beats "a melancholy
  atmosphere".
- Keep the characters the shot is about in focus unless the brief asks
  otherwise.

## Example (base mode, T2VA)

```
integrated_multimodal_description: [Shot 1] Live-action, cinematic, cold blue night light. A wide shot of a rain-soaked harbour quay, a lone woman in a yellow coat walking toward the camera between stacked crates. The camera holds a static shot as she passes under a flickering lamp. [Shot 2] At 00:04.000, the camera cuts to a medium shot as she stops at the edge of the quay and looks out at the water; the camera pushes in with small amplitude at slow speed. The woman with a low, tired voice (S1) says: <d>[English] Still here?</d>

overall_soundscape: Rain on wet stone and a distant ship's horn throughout, her heels on the quay in [Shot 1], then only rain and lapping water under the lamp in [Shot 2].

non_diegetic_music: Sparse solo piano at a slow tempo, entering under [Shot 2] and holding one quiet note to the end.
```
