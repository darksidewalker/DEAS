import { boundDirector, directorBindings, directorSpeech, directorText, prepareBoundPrompt, type MovieDirectorTake } from './movieDirector';
import { editItem, hasAuthoredDialogue, reviseItem } from './movieManifest.ts';
const protectsScene = (scene: MovieItem) => !!scene.locked || hasAuthoredDialogue(scene);
/**
 * Movie Maker scene prompts through Prompt Forge (UX-22d7c): the planner decides the story, the scenes and which media go where; the
 * prompt each scene is generated with is then written by the scene model's own Prompt Forge writer — for MiniMax H3 the Director
 * (`/dasiwa/h3/forge`) with the scene's real mode (REF2VA / I2VA / FL2VA / L2VA / T2VA), its references with their labels, people and
 * "what to take", its length, the movie canvas and Cast cards from the media notes — exactly the request the Prompt Forge tab and the
 * hammer send for a Generate run. An LTX scene is written by the node pack's LTX writer (`/dasiwa/llm/write`), the one Generate's
 * hammer uses for LTX. Other scene families get their writer here as they are added (`sceneWriter`).
 */
import families from '../families/builtin.json' with { type: 'json' };
import { dialectOf, forgeH3, forgePicture, H3, labelCharacters, stageReferences, writePrompt, type H3Reference, type H3Request, type H3Result, type WriteRequest } from './forge';
import type { MediaItem } from './media';
import { isSceneFamily, sceneFamily, type MovieItem, type MovieManifest, type SceneMedia, type SceneRef } from './movieManifest';
import { singsIn, songSpan, sungIn, sungLines } from './movieSong';
import { songMode } from './movieManifest';
import { fingerprint } from './movieOutlineRewrite';
import { approvedBoundPrompt, boundContext, directorSeal, songTag, takeRefmods } from './movieSegments';
import { forgeLabels, forgeReferences, h3ForgeContext, type VideoRef } from '../features/studio/ReferencesPanel';

/** The writer a scene family's prompts come from (`null`: none yet; the planner's text is used). */
export const sceneWriter = (family: string): 'h3' | 'ltx' | null => dialectOf(family) === H3 ? 'h3' : isSceneFamily(family) ? 'ltx' : null;

export interface SceneForgeSettings {
  /** Prompt Forge model id (the Forge tab's own list) and the Director's Detail / Creativity preset / Shots / See pictures. */
  model: string; detail: number; creativity: string; /** Creativity as its 1–10 step (the LTX writer takes the number). */ creativityStep?: number; shots: string | number; seePictures: boolean;
  /** The canvas every shot is made at (the movie's resolution on its aspect; the model's default for *Auto*). */
  canvas: { width: number; height: number };
  inputRoot?: string; outputRoot?: string;
  toSrc: (path: string) => string;
}
const fileName = (p: string) => p.split(/[\\/]/).pop() ?? p;
const item = (x: SceneMedia, toSrc: (p: string) => string): MediaItem => ({ name: fileName(x.path), path: x.path, src: toSrc(x.path), media: x.media });
const asRef = (r: SceneRef, toSrc: (p: string) => string): VideoRef => ({
  item: item(r, toSrc), second: r.second, strength: r.strength, mediaMode: r.mediaMode,
  ...(r.trimStart !== undefined ? { trimStart: r.trimStart } : {}), ...(r.trimEnd !== undefined ? { trimEnd: r.trimEnd } : {}), ...(r.sourceDuration !== undefined ? { sourceDuration: r.sourceDuration } : {}),
  ...(r.videoRole ? { videoRole: r.videoRole } : {}),
  ...(r.label ? { label: r.label } : {}), ...(r.instructions ? { instructions: r.instructions } : {}), ...(r.who ? { who: r.who } : {}), ...(r.whoAxis ? { whoAxis: r.whoAxis } : {}),
  ...(r.boxes ? { boxes: r.boxes } : {}), ...(r.keep ? { keep: r.keep } : {}), ...(r.drop ? { drop: r.drop } : {}), ...(r.description ? { description: r.description } : {}),
});

/** Bound Movie Maker uses the compiled aliases, never the independent picture picker’s auto numbering.
 * Keep physical lane order and durations identical to the handoff; avoid offering another identity for a setting.
 * A seamless native take can share slots across scenes. Its inactive slots stay in place but are not subjects for this scene. */
export function boundForgeReferences(take: MovieDirectorTake, refs: VideoRef[], s: Pick<SceneForgeSettings, 'inputRoot' | 'outputRoot' | 'seePictures'>): H3Reference[] {
  const bindings = new Map(directorBindings(take).map(binding => [binding.alias, binding]));
  const byPath = new Map(refs.map(ref => [ref.item.path, ref]));
  const tags = { image: 'Picture', video: 'Video', audio: 'Audio' } as const;
  const clean = take.media.map(media => {
    const ref = byPath.get(media.path);
    if (!ref || ref.item.media !== media.type) throw new Error('The Forge reference lanes no longer match the prepared scene.');
    // These are picker annotations, not ownership. The permanent identity is the authority for bound movies.
    const { label: _label, boxes: _boxes, who: _who, whoAxis: _axis, videoRole: _role, instructions: _notes, ...rest } = ref;
    return { ...rest, label: 'custom', trimStart: media.trimStart, trimEnd: media.trimEnd };
  });
  const rows = forgeReferences(clean, 'REF2VA', s.inputRoot, s.outputRoot);
  return take.media.map((media, i) => {
    const alias = `<${tags[media.type]} ${media.slot + 1}>`;
    const binding = bindings.get(alias), ref = byPath.get(media.path)!;
    const { role: _role, subject_group: _group, easy_role: _easy, path, local, ...row } = rows[i];
    if (row.kind !== media.type) throw new Error('The Forge reference lanes no longer match the prepared scene.');
    const note = binding && directorText(ref.instructions ?? '') ? ref.instructions?.trim() : '';
    const instruction = (text: string) => [text, note].filter(Boolean).join(' ');
    const visibility = s.seePictures && row.kind === 'image' && binding ? { path, local } : {};
    if (!binding) return { ...row, ...(row.kind === 'image' ? { role: 'custom', easy_role: 'custom' } : row.kind === 'video' ? { role: 'motion' } : {}),
      instructions: 'Shared native take slot, inactive in this scene. Do not use as a subject or voice.' };
    if (binding.role === 'identity') {
      const n = Number(binding.subject?.match(/^<Subject (\d+)>$/)?.[1]);
      if (!Number.isInteger(n) || n < 1) throw new Error(`Missing a permanent Subject for ${alias}.`);
      const identity = instruction(`Identity reference for ${binding.subject} (${binding.identity ?? 'the assigned character'}). Keep their likeness.`);
      return { ...row, ...visibility, ...(row.kind === 'image' ? { role: 'subject', easy_role: `character-${n}`, subject_group: 'ABCDEFGHIJKLMNOPQRSTUVWXYZ'[n - 1] ?? `character-${n}` } : { role: 'identity' }), instructions: identity };
    }
    if (binding.role === 'voice') return { ...row, instructions: instruction(`Voice timbre for ${binding.subject ?? binding.identity}. Follow only the scripted dialogue.`) };
    if (binding.role === 'setting') return { ...row, ...visibility, role: 'custom', easy_role: 'place', instructions: instruction(`Location reference for ${binding.subject ?? alias}; setting only.`) };
    return { ...row, ...visibility, role: 'motion', instructions: instruction('Background motion reference only.') };
  });
}

/** A scene as it was before Prompt Forge wrote its prompt. */
const beforeForge = (scene: MovieItem): MovieItem => scene.draft === undefined ? scene : { ...scene, text: scene.draft, forged: undefined };
/** A text that is a finished MiniMax H3 prompt already, whoever wrote it. */
export const isH3Prompt = (text: string): boolean => /^[ \t]*(subject_definitions|detailed_description|integrated_multimodal_description):/m.test(text);
/** Everything the Director is told about a scene, as a fingerprint: another length, medium, neighbour or sung word gives another one. */
export function forgePrint(m: MovieManifest, sceneId: string): string | undefined {
  if (m.items.some(scene => scene.id === sceneId && boundDirector(m, scene))) return boundContext(m, sceneId)?.basis;
  const r = sceneForgeRequest(m, sceneId, { model: '', detail: 0, creativity: '', shots: '', seePictures: false, canvas: { width: 0, height: 0 }, toSrc: p => p });
  if ('blocked' in r) return undefined;
  const { mode, brief, references, cast } = r.request;
  return fingerprint(JSON.stringify([mode, brief, Math.round((r.request.duration ?? 0) * 100), references, cast ?? null]));
}
/** Whether a MiniMax H3 scene still has to go through Prompt Forge before it is made: never written, or written from something that changed. */
export function needsForge(m: MovieManifest, sceneId: string): boolean {
  const scene = m.items.find(i => i.id === sceneId && i.kind === 'segment');
  if (!scene || protectsScene(scene) || sceneFamily(m, scene) || !scene.text.trim()) return false;
  if (boundDirector(m, scene)) {
    try { approvedBoundPrompt(scene, boundContext(m, sceneId)!); return false; }
    catch { return true; }
  }
  if (scene.forged) return scene.draft !== undefined && forgePrint(m, sceneId) !== scene.forgedFrom;
  return !isH3Prompt(scene.text);
}
/** What a prompt from the Forge changes on its scene. */
export function forgedPatch(m: MovieManifest, sceneId: string, prompt: string): Pick<MovieItem, 'text' | 'forged' | 'draft' | 'forgedFrom' | 'directorIssue'> {
  const scene = m.items.find(i => i.id === sceneId);
  if (scene && boundDirector(m, scene)) {
    const bound = boundContext(m, sceneId)!;
    const approved = prepareBoundPrompt(prompt, bound.take, bound.seconds);
    return { text: approved, forged: true, draft: beforeForge(scene).text, forgedFrom: directorSeal(bound.basis, approved), directorIssue: undefined };
  }
  const print = scene && !sceneFamily(m, scene) ? forgePrint(m, sceneId) : undefined;
  return { text: prompt, forged: true, ...(scene && print ? { draft: beforeForge(scene).text, forgedFrom: print } : { draft: undefined, forgedFrom: undefined }) };
}
// An unapproved manual edit retains its planner source, but this value can
// never equal a directorSeal. The existing manifest fields remain saveable.
const MANUAL_PENDING = 'director-manual-pending';
/** Keep a completed native answer that only the local checker refused. */
export class BoundPromptRejected extends Error {
  constructor(readonly prompt: string, readonly basis: string, message: string) { super(message); }
}
export function rejectedBoundPatch(scene: MovieItem, refusal: BoundPromptRejected, detail: string): Pick<MovieItem, 'text' | 'forged' | 'draft' | 'forgedFrom' | 'directorIssue'> {
  return { text: refusal.prompt, draft: beforeForge(scene).text, forged: true, forgedFrom: MANUAL_PENDING, directorIssue: detail.slice(0, 1000) };
}

const structuredEdit = (text: string) => isH3Prompt(text) ||
  /^[ \t]*(?:summary|retention_analysis|overall_soundscape|non_diegetic_music):/m.test(text) ||
  /<\/?d>|<(?:Subject|Picture|Video|Audio|RefMod) \d+>|\[Shot \d+\]/i.test(text);

/** Textarea typing keeps the original story and does not consult the provider. */
export function editScenePrompt(m: MovieManifest, id: string, text: string): MovieManifest {
  const scene = m.items.find(item => item.id === id);
  if (!scene || !boundDirector(m, scene) || (scene.draft === undefined && !structuredEdit(text) && !structuredEdit(scene.text))) {
    return editItem(m, id, text);
  }
  if (text === scene.text) return m;
  const draft = scene.draft ?? (!structuredEdit(scene.text) ? scene.text :
    [...scene.revisions].reverse().find(revision => revision.text.trim() && !structuredEdit(revision.text))?.text ?? '');
  return reviseItem(m, id, { text, draft, forged: true, forgedFrom: MANUAL_PENDING, directorIssue: undefined });
}

/** Approval of manual changes uses the exact same local contract as Forge's
 * response. On refusal retain the artist's draft, with the reason. */
export function checkManualScenePrompt(m: MovieManifest, id: string): MovieManifest {
  const scene = m.items.find(item => item.id === id);
  if (!scene || scene.locked || !boundDirector(m, scene) || scene.forgedFrom !== MANUAL_PENDING || scene.directorIssue) return m;
  if (!structuredEdit(scene.text)) {
    return reviseItem(m, id, { forged: undefined, draft: undefined, forgedFrom: undefined, directorIssue: undefined });
  }
  try {
    if (!scene.draft?.trim()) throw new Error('The original scene brief is missing. Restore the brief before validating a manually edited Director prompt.');
    const bound = boundContext(m, id)!;
    const before = directorSpeech(bound.take.prompt), after = directorSpeech(scene.text, bound.take.prompt);
    // Creative edits need no dialogue change. If only the approved words or
    // valid language tag changed, update the corresponding unlocked line
    // atomically before sealing the current text. Never infer a new cast.
    let candidate = m;
    if (before.length === after.length && before.every((line, n) => line.subject === after[n].subject && line.speaker === after[n].speaker)) {
      const lines = [...scene.dialogue ?? []];
      const shotIds = scene.scriptShots?.map(shot => shot.id) ?? ['opening'];
      const ordered = shotIds.flatMap(shotId => lines.map((line, i) => ({ line, i })).filter(({ line }) => (line.shotId ?? shotIds[0]) === shotId));
      if (ordered.length === before.length && ordered.every(({ line }, n) => line.line === before[n].words && (line.language ?? 'English') === before[n].language)) {
        let changed = false;
        for (const [n, { line, i }] of ordered.entries()) {
          if (before[n].words === after[n].words && before[n].language === after[n].language) continue;
          if (line.locked) throw new Error('Unlock the dialogue before changing or removing it.');
          lines[i] = { ...line, line: after[n].words, ...(before[n].language === after[n].language ? {} : { language: after[n].language }) };
          changed = true;
        }
        if (changed) candidate = reviseItem(m, id, { dialogue: lines });
      }
    }
    return reviseItem(candidate, id, forgedPatch(candidate, id, scene.text));
  } catch (error) {
    return reviseItem(m, id, { directorIssue: (error instanceof Error ? error.message : String(error)).slice(0, 1000) });
  }
}

/** What the writer is told about the song in a scene of a music video. */
function songBrief(m: MovieManifest, scene: MovieItem): string {
  const words = sungIn(m, scene.id);
  if (!singsIn(m, scene)) return `This is a scene of a music video in which nobody sings or speaks${words ? `; what is seen follows the words heard over it: "${words}"` : '; what is seen follows the music'}.`;
  const tag = songTag(scene);
  const span = songSpan(m, scene.id), length = span ? Math.round((span.to - span.from) * 10) / 10 : scene.seconds ?? 0, lines = sungLines(m, scene.id);
  // `fully_copy` is H3's word for a track that is the clip's own soundtrack; with `reference` it only borrows from it and sings at other times.
  return [
    `This is a scene of a music video. ${tag} is the song itself: exactly the ${length} s that play in this clip, from its first frame to its last. It is reused, not imitated: the summary's task type includes \`audio reuse\`, and its line in retention_analysis is \`${tag}: fully_copy\`, the whole track is the clip's whole final soundtrack, at the same times.`,
    `${tag} is also the voice of the singer (S1), who sings it on camera, the face towards the camera and the mouth clearly visible in every shot. The lips form every word at the moment it is heard in ${tag}, and rest where nobody sings.`,
    ...(lines.length ? [`What is sung when, in seconds of this clip; the words go inside <d></d>, unchanged and in this order, with these times: ${lines.map(l => `${l.from.toFixed(1)}-${l.to.toFixed(1)} "${l.text.replace(/["“”„]/g, '')}"`).join('; ')}. What is seen fits these words.`] : []),
    ...(scene.inputs?.refs?.some(r => r.media !== 'audio') ? ['The singer is the person in the reference picture, with exactly that face, hair and clothing in every shot; a look the lyrics or the text above mention belongs to somebody else and never to the singer.'] : []),
    `Movements and cuts follow the beat of ${tag}. Nothing else is heard: overall_soundscape says that ${tag} is the only sound of the clip, without ambience, steps or effects, and non_diegetic_music is N/A.`,
  ].join(' ');
}
/**
 * The brief the Director writes the scene from: what happens (the planner's or your scene text), how it joins the previous scene, the
 * state it starts from and ends in, and the spoken lines. Pictures are not described here — the Director reads them as references.
 */
export function sceneBrief(m: MovieManifest, scene: MovieItem): string {
  const scenes = m.items.filter(i => i.kind === 'segment'), at = scenes.findIndex(i => i.id === scene.id), prev = at > 0 ? scenes[at - 1] : undefined;
  const parts = [scene.text.trim()];
  if (prev && scene.continuous) parts.push(`This shot continues the previous shot seamlessly, in the same take${prev.exit?.trim() ? `, from: ${prev.exit.trim()}` : ''}.`);
  if (scene.entry?.trim()) parts.push(`At the start: ${scene.entry.trim()}`);
  for (const d of boundDirector(m, scene) ? [] : scene.dialogue ?? []) parts.push(`${d.speaker} says: "${d.line}"${d.delivery ? ` (${d.delivery})` : ''}.`);
  if (scene.exit?.trim()) parts.push(`At the end: ${scene.exit.trim()}`);
  (boundDirector(m, scene) ? [] : takeRefmods(m, [scene])).forEach((r, n) => parts.push(`<RefMod ${n + 1}> is a further reference${r.kinds?.length ? ` (${r.kinds.join(' and ')})` : ''} that is given to the video model besides the listed ones${r.description.trim() ? `: ${r.description.trim()}` : ''}. ${r.kinds?.length && !r.kinds.includes('image') ? 'Give it its own line in subject_definitions and retention_analysis' : 'It shows what a subject looks like: cite it inside that subject\'s definition ("<Subject 1> is ..., whose look comes from <RefMod ' + (n + 1) + '>"), and say in retention_analysis that this look is kept in every shot'}. Name it by exactly this tag, never by another number.`));
  if (songMode(m)) parts.push(songBrief(m, scene));
  return parts.filter(Boolean).join('\n');
}

/**
 * The Director request for one scene, or why there is none. Pictures outside Generate's input/output folders are uploaded
 * into the backend's input folder when the request is sent (`forgeH3`), as Run does.
 */
export function sceneForgeRequest(m: MovieManifest, sceneId: string, s: SceneForgeSettings): { request: H3Request } | { blocked: 'noScene' | 'noText' | 'noWriter' } {
  const own = m.items.find(i => i.id === sceneId && i.kind === 'segment');
  if (!own) return { blocked: 'noScene' };
  // Written again, a prompt starts from the scene's own text, not from the last prompt.
  const scene = beforeForge(own), family = sceneFamily(m, scene) ?? 'minimax-h3';
  if (sceneWriter(family) !== 'h3') return { blocked: 'noWriter' };
  let brief = sceneBrief(m, scene);
  if (!scene.text.trim()) return { blocked: 'noText' };
  if (boundDirector(m, scene)) {
    const bound = boundContext(m, sceneId)!;
    const refs = (bound.refs ?? []).map(ref => asRef(ref, s.toSrc));
    const references = boundForgeReferences(bound.take, refs, s);
    const definitions = bound.take.prompt.split('\n\nsummary:')[0].replace(/^subject_definitions:\n/, '');
    const lines = [...bound.take.prompt.matchAll(/(?:<Subject \d+>|Off-screen voice of [^<\n]+?|Voice-over) \(S\d+\)[^<>\n]*<d>[^<>]*<\/d>/g)].map(match => match[0]);
    const authoredShots = bound.take.prompt.match(/detailed_description:\n([\s\S]*?)\n\noverall_soundscape:/)?.[1].split(/(?=^\[Shot \d+\])/m).map(shot => shot.trim()).filter(Boolean) ?? [];
    const lockedCuts = authoredShots.length > 1;
    brief += [
      '', 'Follow the native H3 REF2VA structure. The supplied Subject and media definitions are the fixed cast and reference mapping; DEAS keeps these bindings. Develop appearance, wardrobe, actions, camera, environment and sound in the creative sections. Use the existing Subject and media tags, including gaps, and only the active scene references. Preserve the planned events, props and continuity.',
      'Open detailed_description with optional visual style then [Shot 1]. Number later cuts in order and give their times within the clip. Respect any authored cut times.',
      ...(lines.length ? ['Keep each scripted speaker, language and line once, in chronological order, inside <d> tags in detailed_description. A speaking character closes their lips after their line; the others listen silently and react naturally.'] : ['Silent characters keep their lips closed and react naturally. No dialogue.']),
      ...(lockedCuts ? ['Authored internal shots and dialogue placement:', ...authoredShots] : lines),
    ].join('\n');
    return { request: { model: s.model, mode: 'REF2VA', brief, existing_definitions: definitions, duration: bound.seconds, shots: lockedCuts ? authoredShots.length : s.shots,
      detail: s.detail, creativity: s.creativity, references, easy: false, see_pictures: s.seePictures } };
  }
  const v = scene.inputs ?? {};
  const refs = (v.refs ?? []).map(r => asRef(r, s.toSrc));
  // The scene's part of the song goes with the references, as it will when the scene is made.
  const mods = takeRefmods(m, [scene]).length, span = (refs.length || mods) && singsIn(m, scene) ? songSpan(m, scene.id) : undefined;
  if (span) refs.push({ item: item({ path: m.items.find(i => i.kind === 'music')!.file!, media: 'audio' }, s.toSrc), second: 0, strength: 1, mediaMode: 'audio', trimStart: span.from, trimEnd: span.to, instructions: 'the song itself, copied whole as the soundtrack of the clip (fully_copy); the singer\'s voice' });
  const pipeline = v.source ? 'v2v' : refs.length || mods ? 'ref2v' : v.first || v.last ? 'i2v' : 't2v';
  const ctx = h3ForgeContext({
    pipeline, media: v.source ? item(v.source, s.toSrc) : v.first ? item(v.first, s.toSrc) : null, lastFrame: v.last ? item(v.last, s.toSrc) : null,
    refs, sourceAudio: false, seconds: scene.seconds ?? 5, canvas: s.canvas, inputRoot: s.inputRoot, outputRoot: s.outputRoot,
  });
  // Cast cards: a reference holding one character gets that medium's note as the character's look (the Director keeps it consistent).
  const notes = new Map((m.media ?? []).map(x => [x.path, x.note?.trim() ?? '']));
  const labels = forgeLabels(refs);
  const cast: Record<string, string> = {};
  if (ctx.mode === 'REF2VA' && ctx.easy) refs.forEach((r, i) => {
    const who = r.boxes?.length ? r.boxes.map(b => b.n) : r.who ?? labelCharacters(labels[i]).map(Number);
    const note = notes.get(r.item.path ?? '');
    if (who.length === 1 && note) cast[String(who[0])] = note.slice(0, 600);
    else if (labels[i] === 'place' || labels[i] === 'style') { if (note) cast[labels[i]] = note.slice(0, 600); }
  });
  // With a sound among the references the Director takes no Cast cards: the notes go into the brief.
  if (span) refs.forEach((r, i) => { const note = notes.get(r.item.path ?? ''); if (note && r.item.media === 'image') brief += `\n${labels[i].replace(/-/g, ' ')}: ${note.slice(0, 600)}`; });
  const pictures = ctx.references.some(r => r.kind === 'image' && forgePicture(r));
  return {
    request: {
      model: s.model, mode: ctx.mode, brief, duration: ctx.duration, shots: s.shots, detail: s.detail, creativity: s.creativity,
      references: ctx.references, easy: ctx.easy, see_pictures: ctx.mode === 'REF2VA' && ctx.easy && pictures && s.seePictures,
      // No output_canvas: H3 prompts carry no aspect ratio or resolution, the shot's render settings set them.
      ...(Object.keys(cast).length ? { cast } : {}),
    },
  };
}

/** The canvas the Director is told about: the movie's exact canvas, else the scene family's default size. */
export function forgeCanvas(fixed: { width: number; height: number } | undefined, family = 'minimax-h3'): { width: number; height: number } {
  if (fixed) return fixed;
  const d = (families as { id: string; defaults?: { width?: number; height?: number } }[]).find(f => f.id === family)?.defaults;
  return { width: d?.width ?? 1024, height: d?.height ?? 768 };
}

/** The pictures of an LTX scene in the order they appear, with what their notes say they show. */
function ltxPictures(m: MovieManifest, scene: MovieItem): { path: string; media: 'image'; line: string; start: boolean }[] {
  const v = scene.inputs ?? {}, notes = new Map((m.media ?? []).map(x => [x.path, x.note?.trim() ?? '']));
  const shows = (path: string) => { const note = notes.get(path); return note ? `: ${note.slice(0, 600)}` : '.'; };
  const pic = (x: SceneMedia, line: string, start = false) => ({ path: x.path, media: 'image' as const, line: line + shows(x.path), start });
  return [
    ...(v.first ? [pic(v.first, 'It opens on a given picture', true)] : []),
    ...[...(v.refs ?? [])].sort((a, b) => a.second - b.second).map(r => pic(r, r.second > 0 ? `About ${r.second} s in, it reaches a given picture` : 'It opens on a given picture', r.second === 0)),
    ...(v.last ? [pic(v.last, 'It ends on a given picture')] : []),
  ];
}
/**
 * The LTX writer's request for one scene. Its guide reads the first attached picture as the opening one, so pictures are attached only
 * when the scene opens on one (and *See pictures* is on); otherwise they are described from their notes.
 */
export function ltxForgeRequest(m: MovieManifest, sceneId: string, s: SceneForgeSettings): { request: Omit<WriteRequest, 'images'>; pictures: H3Reference[] } | { blocked: 'noScene' | 'noText' | 'noWriter' } {
  const scene = m.items.find(i => i.id === sceneId && i.kind === 'segment');
  if (!scene) return { blocked: 'noScene' };
  const family = sceneFamily(m, scene), dialect = dialectOf(family);
  if (!family || !dialect) return { blocked: 'noWriter' };
  if (!scene.text.trim()) return { blocked: 'noText' };
  const list = ltxPictures(m, scene);
  const idea = [sceneBrief(m, scene), ...list.map(x => x.line), ...(scene.inputs?.source ? ['It follows the movement of a given source clip.'] : []), `It lasts ${scene.seconds ?? 5} seconds.`].join('\n');
  const pictures = s.seePictures && list[0]?.start ? forgeReferences(list.slice(0, 8).map(x => ({ item: item(x, s.toSrc), second: 0, strength: 1, mediaMode: 'video' as const })), 'I2VA', s.inputRoot, s.outputRoot).filter(forgePicture) : [];
  return { request: { model: s.model, write_for: dialect, idea: idea.slice(0, 16000), detail: s.detail, creativity: s.creativityStep ?? 5 }, pictures };
}

/** A scene's Prompt Forge write, whichever writer its model has; `run` does the call. */
export function sceneForgeJob(m: MovieManifest, sceneId: string, s: SceneForgeSettings): { run: (endpoint: string, root: string, requestId: string) => Promise<H3Result> } | { blocked: 'noScene' | 'noText' | 'noWriter' | 'binding'; detail?: string } {
  const scene = m.items.find(i => i.id === sceneId);
  if (scene && protectsScene(scene)) return { blocked: 'noWriter' };
  if (!scene || !sceneFamily(m, scene)) {
    try {
      const bound = scene && boundDirector(m, scene) ? boundContext(m, sceneId) : undefined;
      const r = sceneForgeRequest(m, sceneId, s);
      if ('blocked' in r) return r;
      if (!bound) return { run: (endpoint, root, id) => forgeScene(endpoint, root, r.request, id) };
      return { run: async (endpoint, root, id) => {
        const output = await forgeH3(endpoint, root, { ...r.request, request_id: id });
        // The native writer owns the creative sections. Apply the fixed bindings once before approval;
        // forgedPatch is idempotent and Studio receives the sealed string without rewriting it.
        const raw = output.simple_prompt ?? '';
        try {
          const simple_prompt = prepareBoundPrompt(raw, bound.take, bound.seconds);
          return { ...output, simple_prompt };
        } catch (error) {
          if (structuredEdit(raw) && raw.length <= 7000) {
            throw new BoundPromptRejected(raw, bound.basis, error instanceof Error ? error.message : String(error));
          }
          throw error;
        }
      } };
    } catch (e) { return { blocked: 'binding', detail: e instanceof Error ? e.message : String(e) }; }
  }
  const r = ltxForgeRequest(m, sceneId, s);
  if ('blocked' in r) return r;
  return { run: async (endpoint, root) => {
    const images = (await stageReferences(endpoint, r.pictures)).flatMap(x => x.path ? [x.path] : []);
    const out = await writePrompt(endpoint, root, { ...r.request, images });
    return { simple_prompt: out.prompt, warnings: images.length && !out.saw_images ? ['The model cannot read pictures; the prompt was written from the text only.'] : [] };
  } };
}

/**
 * Writes one scene's prompt with the Director; `request_id` lets Stop cancel it. An answer the Forge itself throws away (small models lose the
 * thread now and then) is asked for once more.
 */
export async function forgeScene(endpoint: string, root: string, request: H3Request, requestId: string): Promise<H3Result> {
  const ask = () => forgeH3(endpoint, root, { ...request, request_id: requestId });
  try { return await ask(); } catch (e) { if (!/lost the thread|runaway|bad_prompt|Regenerate/i.test(String(e instanceof Error ? e.message : e))) throw e; return ask(); }
}
