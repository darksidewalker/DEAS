import { applyRefPrefill } from './h3Prompt.ts';
import { MOVIE_LIMITS, mediaRoleText, sceneLoras, sceneFamily, songMode, hasMovieCast, movieCast, mediaRef, type MovieDialogue, type MovieItem, type MovieManifest, type SceneRefMod } from './movieManifest.ts';
type ScriptedDialogue = MovieDialogue & { voiceover?: boolean };
import { scriptShotsOf } from './movieScript.ts';
import type { WizardHandoff } from './wizards.ts';

export interface MovieIdentity { id: string; name: string; refmods?: string[] }
export interface DirectorBinding {
  type: 'image' | 'video' | 'audio';
  path: string;
  slot: number;
  mediaMode?: 'video';
  trimStart?: number;
  trimEnd?: number;
}
export interface MovieDirectorTake {
  prompt: string;
  media: DirectorBinding[];
  refmodKinds: string[][];
  refmods: { slot: number; name: string; strength: number; description?: string }[];
}

export const directorLanguage = (text: string) => /^[A-Za-z][A-Za-z -]{0,39}$/.test(text);
export const directorText = (text: string) => !/[<>\[\]\x00-\x08\x0b-\x1f]|\b(?:Picture|Audio|Video|Subject|RefMod|Shot)\s*\d+\b|\bS\d+\b|\b(?:subject_definitions|summary|retention_analysis|detailed_description|overall_soundscape|non_diegetic_music)\s*:/i.test(text);

export function directorDialogue(label: string, speaker: string, voice: string, language: string, words: string): string {
  return `${label} (${speaker}) says in ${voice}: <d>[${language}] ${words}</d>`;
}

export function directorPrompt(description: string, definitions: string[], summary: string, retention: string[], soundscape: string): string {
  return applyRefPrefill(description, {
    subject_definitions: definitions.join('\n'), summary, retention_analysis: retention.join('\n'), overall_soundscape: soundscape,
  });
}

/** Stable speaker IDs are assigned in first-speaking order, independently of reference order. */
export function directorSpeakers(owners: Iterable<string>): Map<string, string> {
  const result = new Map<string, string>();
  for (const owner of owners) if (!result.has(owner)) result.set(owner, `S${result.size + 1}`);
  return result;
}

/** The bounded REF2VA compiler for a Movie Maker take. The engine receives the
 * chain's shared refs, while each step cites only its own active identities. */
export function movieDirectorTake(
  movie: MovieManifest, scene: MovieItem, takes: readonly MovieItem[],
  refs: WizardHandoff['videoRefs'], mods: WizardHandoff['refmods'], effectiveSeconds: number, projectSubjects = false,
): MovieDirectorTake | undefined {
  if (!scene.scripted) return;
  const require = (condition: unknown, message: string) => {
    if (!condition) throw new Error(message);
  };
  const identities = movieCast(movie);
  const modOwners = new Map(identities.flatMap(person => (person.refmods ?? []).map(name => [name, person.id] as const)));
  const cast = new Map(identities.map(person => [person.id, person.name]));
  const pool = new Map(movie.media?.map(file => [file.path, file]));
  const owners = new Map(movie.media?.map(file => [file.path, file.characterId]));
  const shots = scriptShotsOf(scene), activeRefs = scene.inputs?.refs ?? [];
  const voiceKey = (id?: string) => id ?? '';
  const shotLines = shots.map(shot => ((scene.dialogue ?? []) as ScriptedDialogue[]).filter(line => (line.shotId ?? shots[0].id) === shot.id));
  const lines = shotLines.flat();
  require(lines.length === (scene.dialogue?.length ?? 0), 'Every dialogue line needs an existing shot.');
  const implicit = activeRefs.filter(ref => ref.media !== 'audio').flatMap(ref => owners.get(ref.path) ?? []);
  const visible = shots.map((shot, index) => new Set([...(shot.characters ?? (index === 0 ? implicit : [])),
    ...shotLines[index].flatMap(line => !line.voiceover && line.characterId ? [line.characterId] : [])]));
  const active = new Set(visible.flatMap(ids => [...ids]));
  require([...active].every(id => cast.has(id)), 'A scene association refers to an unknown identity.');
  for (const ref of activeRefs) {
    const file = pool.get(ref.path);
    require(owners.get(ref.path) || !((ref.who?.length || ref.boxes?.length || /^(?:character|group)-/.test(ref.label ?? ''))
      || (file && /^ \[characters? \d/.test(mediaRoleText(file)))), 'Associate each character reference with a permanent identity.');
  }
  require((mods ?? []).every(mod => modOwners.has(mod.name)), 'Associate each RefMod with a permanent character identity.');
  const selectedMods = (mods ?? []).filter(mod => active.has(modOwners.get(mod.name)!));
  require(selectedMods.length <= MOVIE_LIMITS.refmods, 'This take has more than eight applicable RefMods.');
  const latentCounts = { image: 0, video: 0 };
  const refmodKinds = selectedMods.map(mod => {
    require(mod.kinds?.length, 'Read the RefMod library to verify the entries in each selected bundle.');
    for (const kind of mod.kinds!) {
      if (kind !== 'image' && kind !== 'video') {
        throw new Error('Character RefMods require native image or video entries. Use separate voice files for dialogue.');
      }
      latentCounts[kind]++;
    }
    return [...mod.kinds!];
  });
  const refmods = selectedMods.map((mod, n) => {
    require(directorText(mod.description), 'Remove technical labels from RefMod descriptions.');
    const description = mod.description.trim();
    return { slot: n + 1, name: mod.name, strength: mod.strength, ...(description ? { description } : {}) };
  });
  const media: DirectorBinding[] = [];
  const labels = new Map<string, string>();
  const numbers = { image: 0, video: 0, audio: 0 };
  const totals = { video: 0, audio: 0 };
  for (const ref of refs ?? []) {
    const { media: type, path, trimStart, trimEnd } = ref;
    require(type !== 'video' || ref.mediaMode === 'video', 'Structured scenes use standalone voice files and video without an attached audio lane.');
    const slot = numbers[type]++;
    const label = `<${{ image: 'Picture', video: 'Video', audio: 'Audio' }[type]} ${slot + 1}>`;
    labels.set(path, label);
    if (type !== 'image') {
      const start = trimStart ?? 0, end = trimEnd ?? ref.sourceDuration;
      require(end !== undefined && end <= (ref.sourceDuration ?? 3600) && end <= 3600 && end - start >= 2 && end - start <= 15,
        'Set a valid 2–15 second trim on each voice or video in the scene inputs.');
      totals[type] += end! - start;
      media.push({ type, path, slot, ...(type === 'video' ? { mediaMode: 'video' } : {}), trimStart: start, trimEnd: end });
    } else media.push({ type, path, slot });
  }
  require(numbers.image <= 9 && numbers.video <= 3 && numbers.audio <= 3 && media.length <= 12, 'This take exceeds the H3 reference count.');
  // DaSiWa labels each pre-encoded member once in its native lane. File trim limits apply only to ordinary media.
  require(numbers.image + latentCounts.image <= 9 && numbers.video + latentCounts.video <= 3 &&
    media.length + latentCounts.image + latentCounts.video <= 12, 'This take exceeds the H3 reference budget including RefMods.');
  require(numbers.image + numbers.video + latentCounts.image + latentCounts.video > 0, 'Add a picture or video reference to this H3 take.');
  require(totals.audio <= 15 && totals.video <= 15, 'Each audio and video lane can carry up to 15 seconds of references.');
  const seconds = scene.seconds ?? 0;
  require(seconds >= 2 && seconds <= 15, 'The structured H3 take must fit the 2–15 second frame budget.');
  require(shots.every((shot, n) => Number.isFinite(shot.at) && Math.abs(shot.at * 1000 - Math.round(shot.at * 1000)) < 1e-8 &&
    (n === 0 ? shot.at === 0 : shot.at > shots[n - 1].at && shot.at < effectiveSeconds)),
    'Shot times must increase from zero and stay within the take, in whole milliseconds.');

  const actors = [...cast.keys()].filter(id => active.has(id));
  const numbering = projectSubjects ? [...cast.keys()] : actors;
  const subject = (id: string) => `<Subject ${numbering.indexOf(id) + 1}>`;
  const speakers = directorSpeakers(lines.map(line => voiceKey(line.characterId)));
  const triggers = sceneLoras(movie, takes[0]).flatMap(lora => lora.trigger?.trim() ? [lora.trigger.trim()] : []);
  const named = new Set([...actors, ...lines.flatMap(line => line.characterId ?? [])]);
  const prose = [...shots.map(shot => shot.action), ...triggers, scene.entry ?? '', scene.exit ?? '', ...[...named].map(id => cast.get(id) ?? '')];
  require(prose.every(directorText), 'Remove technical labels and prompt section markers from the scene description or identity names.');
  require(shots.every(shot => shot.action.trim()), 'Write an action for every shot.');
  const voices = new Set<string>();
  const definitions = actors.map(id => {
    const pictures = activeRefs.filter(ref => ref.media !== 'audio' && owners.get(ref.path) === id).map(ref => labels.get(ref.path));
    const aliases = refmods.filter(mod => modOwners.get(mod.name) === id).map(mod => `<RefMod ${mod.slot}>`);
    const appearance = [...pictures, ...aliases];
    require(appearance.length, 'Give every on-screen character an associated visual reference or visual RefMod.');
    return `${subject(id)} is ${cast.get(id)}, with the appearance in ${appearance.join(' and ')}.`;
  });
  const retention = actors.map(id => `${subject(id)}: partially_preserved - keep the character identity consistent.`);
  const offscreen = (id?: string) => id ? `Off-screen voice of ${cast.get(id)}` : 'Voice-over';
  let settingIndex = 0;
  for (const ref of activeRefs) {
    const label = labels.get(ref.path), id = owners.get(ref.path);
    require(label, 'A scene reference is missing from this take.');
    if (ref.media === 'audio') {
      require(id && cast.has(id), 'Associate each voice file with a permanent identity.');
      if (!id || !speakers.has(id)) continue;
      require(!voices.has(id), 'Use one voice file per speaking identity.');
      voices.add(id);
      definitions.push(`${label} lends its timbre to ${active.has(id) ? subject(id) : offscreen(id)}.`);
      retention.push(`${label}: reference - borrow the voice timbre and follow the scripted words.`);
    } else if (!id && projectSubjects && ref.media === 'image') {
      const setting = `<Subject ${numbering.length + ++settingIndex}>`;
      definitions.push(`${setting} is the setting shown in ${label}.`);
      retention.push(`${setting}: weak_reference - retain the scene guidance.`);
    } else if (!id) {
      definitions.push(`${label} guides ${ref.media === 'video' ? 'background motion' : 'the setting'}.`);
      retention.push(`${label}: weak_reference - retain the scene guidance.`);
    }
  }
  for (const line of lines) {
    const id = line.characterId;
    require(line.voiceover ? !id || cast.has(id) : id && cast.has(id), 'Assign every on-screen line to a permanent identity, or explicitly mark it as voice-over.');
    require(line.voiceover || (id && voices.has(id)), 'Every on-screen speaker needs one associated voice reference in this scene.');
  }
  const timestamp = (at: number) => `00:${at.toFixed(3).padStart(6, '0')}`;
  const description = shots.map((shot, n) => {
    const speech = shotLines[n].map(line => {
      const language = line.language ?? 'English';
      require(line.line.trim() && directorText(line.line) && directorText(line.delivery ?? '') && directorLanguage(language),
        'Use nonempty plain dialogue and plain delivery and language text.');
      return directorDialogue(line.voiceover ? offscreen(line.characterId) : subject(line.characterId!),
        speakers.get(voiceKey(line.characterId))!, line.delivery?.trim() || 'their own voice', language, line.line);
    });
    const onScreen = shot.characters?.length ? `On screen: ${[...visible[n]].map(subject).join(', ')}.` : '';
    return `[Shot ${n + 1}] ${[n ? `At ${timestamp(shot.at)}, the camera cuts.` : scene.entry?.trim(), onScreen,
      shot.action.trim(), ...(n === 0 ? triggers : []), ...speech, n === shots.length - 1 ? scene.exit?.trim() : ''].filter(Boolean).join(' ')}`;
  }).join('\n');
  const prompt = directorPrompt(description, definitions,
    `[reference generation${voices.size ? ' + audio reference' : ''}] ${shots[0].action.trim()}`, retention, 'Natural ambience and action sounds.');
  require(Array.from(prompt).length <= 7000, 'The compiled H3 prompt exceeds 7,000 characters.');
  return { prompt, media, refmods, refmodKinds };
}

/** Existing manually structured scenes retain their authored workflow. A cast opts an H3 film into bound Forge. */
export const boundDirector = (movie: MovieManifest, scene: MovieItem) =>
  scene.kind === 'segment' && !scene.scripted && !sceneFamily(movie, scene) && !songMode(movie) && hasMovieCast(movie);

export function directorInputs(movie: MovieManifest, scene: MovieItem): { scene: MovieItem; mods: SceneRefMod[] } {
  const people = movieCast(movie), pool = movie.media ?? [];
  if (scene.inputs?.first || scene.inputs?.last || scene.inputs?.source) {
    throw new Error('A cast-bound REF2VA scene needs references. Change the frame or source role on its media tile.');
  }
  const owner = new Map(pool.map(file => [file.path, file.characterId]));
  const names = new Map(people.map(person => [person.id, person.name]));
  const speakerKey = (name: string) => name.normalize('NFC').trim().toLowerCase();
  const lines = ((scene.dialogue ?? []) as ScriptedDialogue[]).map((line, n) => {
    const matches = people.filter(person => speakerKey(person.name) === speakerKey(line.speaker));
    const id = line.characterId ?? (matches.length === 1 ? matches[0].id : undefined);
    if ((!line.voiceover && !id) || (id && (!names.has(id) || speakerKey(names.get(id)!) !== speakerKey(line.speaker)))) {
      throw new Error(`Dialogue line ${n + 1} needs an unambiguous permanent speaker identity.`);
    }
    return { ...line, id: line.id ?? `line-${n + 1}`, characterId: id };
  });
  const selected = scene.inputs?.refs ?? [];
  for (const ref of selected) {
    const file = pool.find(file => file.path === ref.path);
    if (!file || file.media !== ref.media) throw new Error('A scene reference is missing from its media tiles or has changed kind.');
    if (file.characterId && file.label === 'place') {
      throw new Error('A setting reference cannot be owned by a character. Review its media tile.');
    }
    if (!file.characterId && ref.media !== 'audio' && (file.who?.length || file.boxes?.length || /^(?:character|group)-/.test(file.label ?? ''))) {
      throw new Error('Associate each character reference with a permanent identity.');
    }
  }
  const pictured = selected.filter(ref => ref.media !== 'audio').flatMap(ref => owner.get(ref.path) ?? []);
  const speakers = new Set(lines.flatMap(line => !line.voiceover && line.characterId ? [line.characterId] : []));
  const activeCast = (scene as { activeCast?: string[] }).activeCast;
  const active = new Set([...(activeCast ?? pictured), ...speakers]);
  if ([...active].some(id => !names.has(id)) || (activeCast && [...pictured, ...speakers].some(id => !activeCast.includes(id)))) {
    throw new Error('The active cast conflicts with a character reference tile.');
  }
  const speaking = new Set(lines.flatMap(line => line.characterId ?? []));
  const refs = selected.filter(ref => {
    if (ref.media !== 'audio') return true;
    const id = owner.get(ref.path);
    if (!id) throw new Error('Assign the selected voice reference to a character on its tile.');
    return speaking.has(id);
  });
  for (const person of people) {
    if (!active.has(person.id) || person.refmods?.length || pictured.includes(person.id)) continue;
    const visuals = pool.filter(file => file.characterId === person.id && file.media !== 'audio' && file.label !== 'place');
    if (visuals.length !== 1) throw new Error(`Choose one visual reference tile or a RefMod for ${person.name}.`);
    refs.push(mediaRef(visuals[0]));
  }
  for (const id of speaking) {
    const local = refs.filter(ref => ref.media === 'audio' && owner.get(ref.path) === id);
    if (local.length > 1) throw new Error(`Multiple voice tiles are selected for ${names.get(id)}.`);
    if (local.length) continue;
    const available = pool.filter(file => file.media === 'audio' && file.characterId === id && file.label !== 'place');
    if (available.length === 1) refs.push(mediaRef(available[0]));
    else if (speakers.has(id) || available.length > 1) throw new Error(`Choose one voice tile for ${names.get(id)}.`);
  }
  const stable = refs.map(ref => {
    const file = pool.find(file => file.path === ref.path)!;
    const duration = ref.media === 'image' ? undefined : file.sourceDuration ?? ref.sourceDuration;
    // The global tile owns identity and role. A previous picker selection can
    // have left stale scene-local labels or people boxes on the same path.
    const { label: _label, who: _who, whoAxis: _axis, boxes: _boxes, ...physical } = ref;
    const subject = file.characterId ? people.findIndex(person => person.id === file.characterId) + 1 : 0;
    const label = ref.media === 'audio' ? undefined : subject ? `character-${subject}`
      : ref.media === 'image' && (!file.label || /^(?:auto|automatic|place)$/i.test(file.label)) ? 'place' : file.label;
    // A one-person annotation explicitly on the global tile is legitimate
    // only if all of its numbered entries identify this permanent Subject.
    const compatible = subject > 0 && ref.media !== 'audio' &&
      (!file.who?.length || file.who.every(n => n === subject)) &&
      (!file.boxes?.length || file.boxes.every(box => box.n === subject));
    return { ...physical, ...(label ? { label } : {}),
      ...(compatible && file.who?.length ? { who: file.who } : {}),
      ...(compatible && file.boxes?.length ? { boxes: file.boxes } : {}),
      ...(compatible && (file.who?.length || file.boxes?.length) && file.whoAxis ? { whoAxis: file.whoAxis } : {}),
      ...(duration !== undefined ? { sourceDuration: duration } : {}) };
  }).sort((a, b) => ['image','video','audio'].indexOf(a.media) - ['image','video','audio'].indexOf(b.media));
  const known = movie.identityRefmods ?? [...scene.inputs?.refmods ?? [], ...movie.refmods ?? []];
  const owners = new Map(people.flatMap(person => (person.refmods ?? []).map(name => [name, person.id] as const)));
  for (const r of [...(scene.inputs?.refmods ?? []), ...(movie.refmods ?? [])]) {
    if (!owners.has(r.name)) throw new Error('Link the selected RefMod to a permanent character identity before forging.');
  }
  const mods = people.filter(person => active.has(person.id)).flatMap(person => (person.refmods ?? []).map(name => {
    const row = known.find(entry => entry.name === name);
    if (!row?.kinds?.length) throw new Error(`RefMod for ${person.name} is absent from the live library or has no readable kinds.`);
    const setting = scene.inputs?.refmods?.find(entry => entry.name === name) ?? movie.refmods?.find(entry => entry.name === name);
    return setting ? { ...setting, kinds: row.kinds } : row;
  }));
  return { scene: { ...scene, scripted: true, draft: undefined, text: scene.draft ?? scene.text,
    inputs: { refs: stable, refmods: mods }, dialogue: lines,
    scriptShots: scene.scriptShots ?? [{ id: 'opening', at: 0, characters: [...active], action: scene.draft ?? scene.text }] }, mods };
}

const h3Sections = ['subject_definitions', 'summary', 'retention_analysis', 'detailed_description', 'overall_soundscape', 'non_diegetic_music'];
function sections(text: string) {
  const matches = [...text.matchAll(/^([a-z_]+):[ \t]*(?:\r?\n)?/gm)].filter(match => h3Sections.includes(match[1]));
  if (matches[0]?.index !== 0 || matches.map(match => match[1]).join() !== h3Sections.join()) {
    throw new Error('Prompt Forge must return the six ordered Director sections.');
  }
  return matches.map((match, n) => text.slice(match.index + match[0].length, matches[n + 1]?.index ?? text.length).trim());
}
// The compiler's own clauses have one fixed syntax. Native Forge prose doesn't.
const compiledSpeech = (text: string) => [...text.matchAll(/(<Subject \d+>|Off-screen voice of [^<\n]+?|Voice-over) \((S\d+)\)[^<>\n]*?<d>([^<>]*)<\/d>/g)]
  .map(line => ({ subject: line[1], speaker: line[2], spoken: line[3] }));
interface NativeSpeech { subject: string; speaker: string; spoken: string; index: number; end: number; clauseStart: number }

/** Extract the actual native speech tags first, then resolve their local
 * attribution against the compiled permanent speaker map. */
function nativeSpeech(text: string, canonical: string, known: ReturnType<typeof compiledSpeech>): NativeSpeech[] {
  const spoken = [...text.matchAll(/<d>([^<>]*)<\/d>/g)];
  const speakers = new Map(known.map(line => [line.speaker, line.subject]));
  const names = namedSubjects(canonical);
  const knownNames = [...names.keys()].sort((a, b) => b.length - a.length).map(quoteRegex);
  const actorPattern = new RegExp('<Subject \\d+>|Voice-over|Off-screen voice of [^<>\\n]+?(?=\\s*\\(S\\d+\\)|\\s+(?:says|speaks|asks|answers|replies))' +
    (knownNames.length ? '|(?<![\\p{L}\\p{N}])(?:' + knownNames.join('|') + ')(?![\\p{L}\\p{N}])' : ''), 'giu');
  const voiceBindings = bindingsFromDefinitions(canonical).filter(row => row.role === 'voice');
  const declared = new Set<string>();
  const result: NativeSpeech[] = [];
  let previousEnd = 0;
  const resolveName = (label: string) => label.startsWith('<Subject ') ? label :
    label.toLowerCase() === 'voice-over' ? 'Voice-over' :
    [...names].find(([name]) => name.toLowerCase() === label.toLowerCase())?.[1] ??
    [...speakers.values()].find(subject => subject.toLowerCase() === label.toLowerCase());
  // Split prose at sentence boundaries, but not the common title Dr./Mr./Ms.
  const sentenceStarts = (value: string, until: number) => {
    let start = 0;
    for (const match of value.slice(0, until).matchAll(/[.!?;]\s+/g)) {
      if (/\b(?:Dr|Mr|Mrs|Ms|Prof)\.$/i.test(value.slice(0, match.index! + 1))) continue;
      start = match.index! + match[0].length;
    }
    return start;
  };
  for (const [n, tagged] of spoken.entries()) {
    const index = tagged.index!, end = index + tagged[0].length;
    const planned = known[n];
    if (!planned) throw new Error('Prompt Forge changed, duplicated or left a spoken line without its approved Subject and speech ID.');
    const interval = text.slice(previousEnd, index);
    const shot = [...interval.matchAll(/\[Shot\s+\d+\]/gi)].at(-1);
    const shotStart = shot ? shot.index! + shot[0].length : 0;
    if (/\bS\d+\b/.test(interval.slice(0, shotStart))) throw new Error('Prompt Forge used a speech ID outside its spoken clause.');
    const prefix = interval.slice(shotStart);
    const ids = [...prefix.matchAll(/\bS\d+\b/g)];
    if (ids.length > 1) {
      if (new Set(ids.map(id => id[0])).size > 1) throw new Error('Prompt Forge returned an ambiguous or simultaneous spoken clause; this was not planned.');
      throw new Error('Prompt Forge used multiple speech IDs for a spoken clause.');
    }
    const explicit = ids[0]?.[0];
    if (explicit && !speakers.has(explicit)) throw new Error('Prompt Forge used an unknown speech ID.');
    if (explicit && explicit !== planned.speaker) throw new Error('Prompt Forge changed a spoken line’s approved Subject and speech ID.');
    if (!explicit && !declared.has(planned.speaker)) throw new Error('Prompt Forge left a first spoken line without its approved speech ID.');
    const start = sentenceStarts(prefix, ids[0]?.index ?? prefix.length);
    // A final sentence-ending mark directly before a line does not erase its
    // attribution ("She answers emphatically:\n<d>…" and the like).
    const clauseStart = start === prefix.length ? sentenceStarts(prefix.trimEnd().replace(/[.!?;]$/, ''), prefix.trimEnd().length - 1) : start;
    const clause = prefix.slice(clauseStart);
    const actors = [...clause.matchAll(actorPattern)].map(match => ({ subject: resolveName(match[0]), at: match.index!, end: match.index! + match[0].length })).filter(row => !!row.subject);
    const idAt = explicit ? clause.indexOf(explicit) : -1;
    const direct = actors.filter(actor => idAt >= actor.end && /^[\s,:(\-–—]*$/.test(clause.slice(actor.end, idAt))).at(-1);
    const attribution = actors.filter(actor => /^\s*(?:\([^\n)]*\)\s*)?[,\s]*(?:(?:warmly|softly|dryly|brightly|then|now|finally|calmly|loudly)\s+)*(?:says|answers|replies|whispers|shouts|speaks|asks|utters|calls|remarks|exclaims|murmurs|continues|adds)\b/i.test(clause.slice(actor.end))).at(-1);
    if (direct?.subject && attribution?.subject && direct.subject !== attribution.subject) {
      throw new Error('Prompt Forge wrote contradictory explicit Subject and speech ID attributions.');
    }
    const sole = new Set(actors.map(actor => actor.subject));
    const owner = direct?.subject ?? attribution?.subject ?? (sole.size === 1 ? actors[0]?.subject : undefined);
    // An on-screen identity and the same person's off-screen label are one
    // permanent owner for voice binding, but explicit visual narration stays distinct.
    const expectedIdentity = [...names].find(([, subject]) => subject === planned.subject)?.[0];
    const sameOwner = (subject: string | undefined) => subject === planned.subject ||
      (!!subject && !!expectedIdentity && subject === 'Off-screen voice of ' + expectedIdentity);
    if (owner && !sameOwner(owner)) throw new Error('Prompt Forge changed a spoken line’s approved Subject and speech ID.');
    if (!explicit && !owner && result.at(-1)?.speaker !== planned.speaker) throw new Error('Prompt Forge returned an ambiguous repeated spoken line without its speaker.');
    if (!explicit && sole.size > 1 && !attribution) throw new Error('Prompt Forge returned an ambiguous repeated spoken line without its speaker.');
    for (const alias of clause.match(/<Audio \d+>/g) ?? []) {
      const voice = voiceBindings.find(binding => binding.alias === alias);
      if (!voice || (voice.subject !== planned.subject && planned.subject !== 'Off-screen voice of ' + voice.identity)) {
        throw new Error('Prompt Forge wrote a contradictory Director voice binding in the spoken clause.');
      }
    }
    result.push({ subject: planned.subject, speaker: planned.speaker, spoken: tagged[1], index, end, clauseStart: previousEnd + shotStart + clauseStart });
    declared.add(planned.speaker);
    previousEnd = end;
  }
  if (/\bS\d+\b/.test(text.slice(previousEnd))) throw new Error('Prompt Forge used a speech ID outside its spoken clause.');
  return result;
}

/** The same native clauses the shared validator reads, for local text edits. */
export function directorSpeech(prompt: string, reference = prompt): { subject: string; speaker: string; language: string; words: string }[] {
  const expected = sections(reference);
  const known = compiledSpeech(expected[3]);
  const spoken = reference === prompt ? known : nativeSpeech(sections(prompt)[3], expected[0], known);
  return spoken.map(line => {
    const content = /^\[([^\]]+)\]\s+([\s\S]+)$/.exec(line.spoken);
    if (!content || !directorLanguage(content[1]) || !directorText(content[2]) || !content[2].trim()) {
      throw new Error('Use a valid language tag and plain spoken words in each dialogue clause.');
    }
    return { subject: line.subject, speaker: line.speaker, language: content[1], words: content[2] };
  });
}
const cleanWords = (s: string) => s.normalize('NFC').replace(/\s+/g, ' ').trim();
const aliasPattern = /<(?:Subject|Picture|Video|Audio|RefMod) \d+>/g;
const mediaPattern = /<(?:Picture|Video|Audio|RefMod) \d+>/g;

export interface DirectorAliasBinding {
  alias: string;
  subject?: string;
  identity?: string;
  role: 'identity' | 'voice' | 'setting' | 'motion';
}

/** The deterministic lane associations, derived from compiler-only definitions;
 * do not add fields to the native media wire format. */
export function directorBindings(take: MovieDirectorTake): DirectorAliasBinding[] {
  return bindingsFromDefinitions(sections(take.prompt)[0]);
}
function bindingsFromDefinitions(canonical: string): DirectorAliasBinding[] {
  const result: DirectorAliasBinding[] = [];
  const names = new Map<string, string>();
  for (const line of canonical.split('\n')) {
    const character = /^(<Subject \d+>) is (.+?), with the appearance in (.+)\.$/.exec(line);
    if (character) {
      names.set(character[1], character[2]);
      for (const alias of character[3].match(mediaPattern) ?? [])
        result.push({ alias, subject: character[1], identity: character[2], role: 'identity' });
      continue;
    }
    const audio = /^(<Audio \d+>) lends its timbre to (.+)\.$/.exec(line);
    if (audio) result.push({ alias: audio[1], subject: audio[2], identity: names.get(audio[2]) ?? audio[2].replace(/^Off-screen voice of /, ''), role: 'voice' });
    const setting = /^(<Subject \d+>) is the setting shown in (<Picture \d+>)\.$/.exec(line);
    if (setting) result.push({ alias: setting[2], subject: setting[1], role: 'setting' });
    const guidance = /^(<(?:Picture|Video) \d+>) guides (the setting|background motion)\.$/.exec(line);
    if (guidance) result.push({ alias: guidance[1], role: guidance[2] === 'the setting' ? 'setting' : 'motion' });
  }
  return result;
}

const quoteRegex = (value: string) => value.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
function namedSubjects(canonical: string): Map<string, string> {
  const identities = new Map(bindingsFromDefinitions(canonical).filter(row => row.subject && row.identity).map(row => [row.subject!, row.identity!]));
  const names = new Map<string, string>();
  for (const [subject, identity] of identities) names.set(identity, subject);
  // A distinct first or last name is safe; titles and short honorifics aren't.
  for (const [subject, identity] of identities) {
    const words = identity.match(/[\p{L}\p{M}'’-]+/gu) ?? [];
    for (const word of [words[0], words.at(-1)]) {
      if (!word || word.length < 3 || /^(doctor|professor|mister|madam|sir|miss)$/i.test(word)) continue;
      const owners = [...identities].filter(([, name]) => (name.match(/[\p{L}\p{M}'’-]+/gu) ?? []).some(part => part.toLowerCase() === word.toLowerCase()));
      if (owners.length === 1 && !names.has(word)) names.set(word, subject);
    }
  }
  return names;
}

/** Clear quotation by a cast member, voice or speaker isn't silent ambience or
 * signage. Block a second, untagged dialogue path without banning quoted props. */
function hasUntaggedSpeech(text: string, canonical: string): boolean {
  const names = [...namedSubjects(canonical).keys()].sort((a, b) => b.length - a.length).map(quoteRegex);
  const speakers = ['<Subject \\d+>', '(?:the )?(?:off-screen voice|voice[- ]over|narrator|voice|speaker(?: \\d+)?|announcer|character|man|woman)', 'he|she|they', ...names].join('|');
  const verbs = 'says|answers|replies|whispers|shouts|speaks|asks|utters|calls|remarks|exclaims|murmurs';
  const delivery = '(?:\\s+[^<>\\n"“”‘’:\\.!?]{1,60})?\\s*[:,]?\\s*';
  const quote = '["“‘][^"”’\\n]+["”’]';
  const pattern = '(?<![\\p{L}\\p{N}])(?:' + speakers + ')\\s+(?:' + verbs + ')\\b' + delivery + quote;
  return new RegExp(pattern, 'iu').test(text);
}

/** Catch explicit, mechanically contradictory claims, not interpretations of free prose.
 * This intentionally isn't a second LLM or a general English grammar checker. */
function checkBindingClaims(prose: string, canonical: string): void {
  const bindings = bindingsFromDefinitions(canonical);
  const owners = new Map(bindings.map(binding => [binding.alias, binding.subject ?? '']));
  const names = new Map(bindings.filter(binding => binding.role === 'identity').map(binding => [binding.subject!, binding.identity!]));
  const namedOwners = new Map(bindings.filter(binding => binding.subject && binding.identity).map(binding => [binding.subject!, binding.identity!]));
  const check = (subject: string, ref: string) => {
    if (owners.has(ref) && owners.get(ref) !== subject) {
      throw new Error('Prompt Forge wrote a contradictory Director reference binding: ' + ref + ' for ' + subject + '.');
    }
  };
  // Only obvious ownership statements. Stop at a new subject/sentence to avoid
  // confusing a two-person shot, a spatial relation or a shared setting.
  const clauses = prose.replace(/<d>[^<>]*<\/d>/g, '').split(/\n|[.!?;](?:\s+|$)/);
  for (const clause of clauses) {
    for (const name of names) {
      const explicitName = clause.includes(name[0] + ' is ');
      if (explicitName) {
        const following = clause.slice(clause.indexOf(name[0] + ' is ') + name[0].length + 4).trimStart();
        if (names.has(name[0]) && [...names.keys()].some(other => other !== name[0] && following.startsWith(other))) {
          throw new Error('Prompt Forge wrote a contradictory Director Subject identity binding.');
        }
        if (following === name[1] || following.startsWith(name[1] + ',') || following.startsWith(name[1] + ' ')) continue;
        for (const other of names) {
          if (other[0] !== name[0] && following !== name[1] &&
              (following === other[1] || following.startsWith(other[1] + ',') || following.startsWith(other[1] + ' '))) {
            throw new Error('Prompt Forge wrote a contradictory Director Subject identity binding.');
          }
        }
      }
    }
    for (const claim of clause.matchAll(/(<Subject \d+>)(?:(?!<Subject \d+>)[^<>])*?(?:appearance (?:comes )?(?:from|in)|look (?:comes )?(?:from|in)|face (?:comes )?(?:from|in)|identity (?:comes )?(?:from|in)|voice (?:comes )?(?:from|in)|timbre (?:comes )?(?:from|in)|is (?:identified|voiced) by|is the setting shown in)\s*((?:<(?:Picture|Video|Audio|RefMod) \d+>(?:\s*(?:,|and)\s*)?)+)/gi)) {
      for (const ref of claim[2].match(mediaPattern) ?? []) check(claim[1], ref);
    }
    for (const claim of clause.matchAll(/(<(?:Picture|Video|Audio|RefMod) \d+>)\s*(?:lends (?:its )?(?:voice|timbre) to|is (?:the |an? )?(?:identity|appearance|face|voice|timbre|visual) reference (?:for|of)|supplies (?:the |its )?(?:voice|timbre|identity|appearance|face) (?:to|for|of)|belongs to)\s*(<Subject \d+>|[^<>]+)/gi)) {
      const explicit = claim[2].trim();
      const subject = /^(<Subject \d+>)/.exec(explicit)?.[1];
      if (subject) check(subject, claim[1]);
      else {
        const name = [...namedOwners].sort((a, b) => b[1].length - a[1].length).find(([, actor]) =>
          explicit === actor || explicit.startsWith(actor + ' ') || explicit.startsWith(actor + ','));
        if (name) check(name[0], claim[1]);
      }
    }
  }
}

/** A single contract checks both authored Forge responses and stored approved prompts.
 * Only before approval may subject_definitions be compiled deterministically. */
function checkedBoundPrompt(prompt: string, take: MovieDirectorTake, seconds: number, prepare: boolean): string {
  const invalidFormat = (text: string) => Array.from(text).length > 7000 || /(?:```|~~~|===SEGMENT:)/i.test(text);
  if (invalidFormat(prompt)) throw new Error('Prompt Forge returned an oversized prompt or leftover formatting markers.');
  const fields = sections(prompt), expected = sections(take.prompt);
  if (fields.slice(prepare ? 1 : 0).some(value => !value)) throw new Error('Prompt Forge left a Director section empty.');
  if (!prepare && fields[0] !== expected[0]) {
    throw new Error('Prompt Forge changed a Subject, reference or speaker binding in subject_definitions.');
  }
  const allowed = new Set(take.prompt.match(aliasPattern) ?? []);
  for (const tag of prompt.match(/<[^<>\n]*>/g) ?? []) {
    if (tag !== '<d>' && tag !== '</d>' && !allowed.has(tag)) throw new Error('Prompt Forge used an unknown or inactive Director alias ' + tag.slice(0, 60) + '.');
  }
  for (const alias of prompt.match(/\b(?:Subject|Picture|Video|Audio|RefMod)\s+\d+\b/gi) ?? []) {
    if (![...allowed].some(tag => tag.slice(1, -1).toLowerCase() === alias.toLowerCase().replace(/\s+/g, ' '))) {
      throw new Error('Prompt Forge used an unknown or inactive Director alias ' + alias + '.');
    }
  }
  checkBindingClaims(prompt, expected[0]);
  const known = compiledSpeech(expected[3]);
  const speakerIds = new Set(known.map(line => line.speaker));
  if (fields.slice(1).some(field => (field.match(/\bS\d+\b/g) ?? []).some(id => !speakerIds.has(id)))) {
    throw new Error('Prompt Forge used an unknown speech ID.');
  }
  const written = nativeSpeech(fields[3], expected[0], known);
  for (const field of [fields[1], fields[2], fields[4], fields[5]]) {
    for (const pair of field.matchAll(/(<Subject \d+>)\s*\(\s*(S\d+)\s*\)/g)) {
      if (!known.some(line => line.subject === pair[1] && line.speaker === pair[2])) {
        throw new Error('Prompt Forge wrote a contradictory Subject and speech ID association.');
      }
    }
  }
  const tags = prompt.match(/<\/?d>/g)?.length ?? 0;
  if (tags !== known.length * 2 || written.length !== known.length || known.some((line, n) => line.subject !== written[n].subject ||
    line.speaker !== written[n].speaker || line.spoken !== written[n].spoken)) throw new Error('Prompt Forge changed, duplicated or left a spoken line without its approved Subject and speech ID.');
  const outside = cleanWords(prompt.replace(/<d>[^<>]*<\/d>/g, ''));
  for (const line of known) {
    const words = cleanWords(line.spoken.replace(/^\[[^\]]+\]\s*/, ''));
    const escaped = words.replace(/[.*+?^\$\{\}()|[\]\\]/g, '\\$&');
    const shortLine = (words.match(/[\p{L}\p{N}]+/gu) ?? []).length <= 2;
    const pattern = shortLine
      ? '(?:["“‘]' + escaped + '["”’]|\\b(?:says|answers|replies|whispers|shouts|speaks|asks|utters|calls|remarks|exclaims)\\s*:\\s*["“‘]?' + escaped + ')'
      : '(?<![\\p{L}\\p{N}])' + escaped + '(?![\\p{L}\\p{N}])';
    if (new RegExp(pattern, 'iu').test(outside)) {
      throw new Error('Prompt Forge repeated a spoken line outside its dialogue tag.');
    }
  }
  if (hasUntaggedSpeech(prompt.replace(/<d>[^<>]*<\/d>/g, '\n'), expected[0])) {
    throw new Error('Prompt Forge wrote a spoken quotation outside its dialogue tag.');
  }
  const cuts = (text: string) => [...text.matchAll(/\[Shot\s+(\d+)\]\s*(?:At\s+(\d+):(\d+(?:\.\d+)?))?/gi)];
  const shots = cuts(fields[3]), lockedCuts = cuts(expected[3]);
  let previous = 0;
  if (!shots.length || shots.some((shot, n) => {
    const time = shot[2] === undefined ? 0 : Number(shot[2]) * 60 + Number(shot[3]);
    const invalid = Number(shot[1]) !== n + 1 || (n ? time <= previous || time >= seconds : time !== 0);
    previous = time;
    return invalid;
  })) throw new Error('Prompt Forge returned missing, unordered or out-of-range internal shot times.');
  const preamble = fields[3].slice(0, shots[0].index);
  if (/<\/?d>|\bS\d+\b/i.test(preamble)) {
    throw new Error('Prompt Forge put dialogue or a speech ID before [Shot 1].');
  }
  if (lockedCuts.length > 1 && (shots.length !== lockedCuts.length || lockedCuts.some((shot, n) => {
    const expectedTags = [...expected[3].matchAll(/<d>[^<>]*<\/d>/g)].map((tag, i) => ({ index: tag.index!, ...known[i] }));
    const dialogueAt = (tags: { index: number; subject: string; speaker: string; spoken: string }[], marks: typeof shots) =>
      tags.filter(line => line.index >= marks[n].index! && line.index < (marks[n + 1]?.index ?? Infinity)).map(line => [line.subject, line.speaker, line.spoken]);
    return shot[2] !== shots[n][2] || shot[3] !== shots[n][3] ||
      JSON.stringify(dialogueAt(expectedTags, lockedCuts)) !== JSON.stringify(dialogueAt(written, shots));
  }))) throw new Error('Prompt Forge changed a locked internal shot time or moved its dialogue.');
  if (!prepare) return prompt;
  const assembled = 'subject_definitions:\n' + expected[0] + '\n\n' + prompt.slice(prompt.search(/^summary:/m));
  if (invalidFormat(assembled)) throw new Error('The assembled Director prompt exceeds 7,000 characters.');
  return assembled;
}

/** Complete the speaker's action, not the dialogue. H3 receives explicit closed
 * lips after each visible spoken line; leave already-authored closure intact. */
function closeVisibleSpeakers(prompt: string, reference: string): string {
  const opening = /^detailed_description:[ \t]*(?:\r?\n)?/m.exec(prompt);
  const end = prompt.search(/^overall_soundscape:/m);
  if (!opening || end < 0) return prompt; // six sections already checked
  const start = opening.index + opening[0].length;
  const body = prompt.slice(start, end);
  const expected = sections(reference);
  const known = compiledSpeech(expected[3]);
  const spoken = nativeSpeech(body, expected[0], known);
  const names = namedSubjects(sections(prompt)[0]);
  const namedTags = [...names.keys()].sort((a, b) => b.length - a.length).map(quoteRegex);
  const nameMatcher = namedTags.length ? new RegExp('(?<![\\p{L}\\p{N}])(?:' + namedTags.join('|') + ')(?![\\p{L}\\p{N}])', 'giu') : undefined;
  const closures: { at: number; line: string }[] = [];
  for (const [n, speech] of spoken.entries()) {
    if (!speech.subject.startsWith('<Subject ')) continue;
    const finish = speech.end;
    // Do not mistake the next speaker's expression for this speaker's closure.
    const next = body.slice(finish, spoken[n + 1]?.clauseStart ?? body.length).split(/\[Shot\s+\d+\]/i)[0].slice(0, 180);
    const firstBeat = next.replace(/^[\s.,;:]+/, '').split(/(?<=[.!?])\s+/)[0];
    const closure = /\b(?:closes?|seals?|shuts?)\b[^.!?]{0,40}\b(?:lips|mouth)\b|\b(?:lips|mouth)\b[^.!?]{0,30}\b(?:closed|sealed|shut)\b|\b(?:closed|sealed|shut)\s+(?:lips|mouth)\b|\bstops speaking\b/i.exec(firstBeat);
    if (closure) {
      const prefix = firstBeat.slice(0, closure.index);
      const explicit = [
        ...[...prefix.matchAll(/<Subject \d+>/g)].map(tag => ({ at: tag.index!, subject: tag[0] })),
        ...(nameMatcher ? [...prefix.matchAll(nameMatcher)].map(name => ({
          at: name.index!, subject: [...names].find(([known]) => known.toLowerCase() === name[0].toLowerCase())?.[1],
        })) : []),
      ].sort((a, b) => a.at - b.at).at(-1);
      // If the phrase names someone else directly (even a nickname unknown to
      // the cast), do not mistake their lip closure for this speaker's.
      const apparent = /(?:^|,\s*)([A-Z][\p{L}\p{M}'’-]+(?: [A-Z][\p{L}\p{M}'’-]+)*)\s*(?:(?:keeps?|rests?|remains?)\s+(?:his|her|their)\s*)?$/u.exec(prefix.trim())?.[1];
      const unknownActor = apparent && !/^(?:He|She|They|It|Then|After|Now|The)$/i.test(apparent);
      if (explicit ? explicit.subject === speech.subject : !unknownActor) continue;
    }
    const punctuation = /^[.,;:!?]/.exec(body.slice(finish))?.[0] ?? '';
    const at = finish + punctuation.length;
    closures.push({ at, line: ' ' + speech.subject + ' closes their lips and listens silently.' + (/^\S/.test(body.slice(at)) ? ' ' : '') });
  }
  let amended = body;
  for (const closure of closures.reverse()) amended = amended.slice(0, closure.at) + closure.line + amended.slice(closure.at);
  const visibleCount = new Set(bindingsFromDefinitions(sections(prompt)[0]).filter(row => row.role === 'identity').map(row => row.subject)).size;
  const prose = body.replace(/<d>[^<>]*<\/d>/g, '');
  const alreadyListening = /\b(?:other(?: visible)? (?:characters?|subjects?|actors?|people|person)|listeners?|non[- ]speakers?|while|as the other)\b[^.!?\n]{0,100}\b(?:listen(?:s|ing)? silently|listen(?:s|ing)? with closed lips|remain(?:s|ing)? silent|silent(?:ly)?|lips closed|mouth closed|closed lips|closed mouth)\b/i.test(prose);
  if (visibleCount > 1 && spoken.length && !alreadyListening) {
    // Place this after the first visible speaker's completed action, so the
    // native closure stays adjacent to its line and a repeat approval is stable.
    const amendedSpeech = nativeSpeech(amended, expected[0], known);
    const firstIndex = amendedSpeech.findIndex(line => line.subject.startsWith('<Subject '));
    if (firstIndex >= 0) {
      const first = amendedSpeech[firstIndex];
      const finish = first.end;
      const after = amended.slice(finish, amendedSpeech[firstIndex + 1]?.clauseStart ?? amended.length).split(/\[Shot\s+\d+\]/i)[0];
      // Never move into the next dialogue or cut if native prose omitted punctuation.
      const firstAction = /^[\s.,;:]*[^.!?\n]+[.!?]/.exec(after)?.[0] ?? after.trimEnd();
      const at = finish + firstAction.length;
      const instruction = ' During each spoken line, other visible characters listen silently with closed lips.';
      amended = amended.slice(0, at) + instruction + (/^\S/.test(amended.slice(at)) ? ' ' : '') + amended.slice(at);
    }
  }
  if (visibleCount && !spoken.some(line => line.subject.startsWith('<Subject '))) {
    const silentLips = /\b(?:lips|mouths?)\b[^.!?\n]{0,40}\b(?:closed|sealed|shut)\b|\b(?:closed|sealed|shut)\s+(?:lips|mouths?)\b/i.test(prose);
    if (!silentLips) amended = amended.replace(/(\[Shot\s+1\](?:\s*At\s+00:00(?:\.000)?,)?)/i, '$1 Visible characters remain silent, with lips gently closed.');
  }
  return prompt.slice(0, start) + amended + prompt.slice(end);
}

/** Assemble canonical bindings before displaying/approving Forge's original body. */
export function prepareBoundPrompt(prompt: string, take: MovieDirectorTake, seconds: number): string {
  const prepared = closeVisibleSpeakers(checkedBoundPrompt(prompt, take, seconds, true), take.prompt);
  // Recheck the exact final text after this deterministic addition.
  checkedBoundPrompt(prepared, take, seconds, false);
  return prepared;
}

/** Revalidate stored approved text; never change the text in the Studio handoff. */
export function validateBoundPrompt(prompt: string, take: MovieDirectorTake, seconds: number): void {
  checkedBoundPrompt(prompt, take, seconds, false);
}
