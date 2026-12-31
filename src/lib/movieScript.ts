import { MOVIE_LIMITS, MOVIE_SCRIPT_SHOTS, MOVIE_SCRIPT_END, type MovieDialogue, type MovieItem, type MovieScriptShot } from './movieManifest.ts';
import type { MovieIdentity } from './movieManifest.ts';

const MARKER = /\[Shot\s+(\d+)\]/gi;
const TIME = /^\s*At\s+(?:(\d+):)?(\d+(?:\.\d{1,3})?)(?:\s*(?:seconds?|s)\b)?\s*[,.:–—-]?\s*(?:(?:the camera cuts|cut)\s*[:.,-]\s*)?/i;
const TAGGED_LINE = /(?:<Subject\s+\d+>\s*(?:\(S\d+\)\s*)?[^<>\n]*?\bsays\b[^<>\n]*?:\s*)?<d>\s*(?:\[([A-Za-z][A-Za-z -]{0,39})\]\s*)?([^<>]*?)\s*<\/d>/gi;
const key = (s: string) => s.normalize('NFC').trim().replace(/\s+/g, ' ');
const escaped = (s: string) => s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
export const openingShot = (scene: MovieItem): MovieScriptShot => ({ id: 'opening', at: 0, action: scene.draft ?? scene.text });
export const scriptShotsOf = (scene: MovieItem): MovieScriptShot[] => scene.scriptShots ?? [openingShot(scene)];

const detailedDescription = (s: string) => s.match(/^\s*detailed_description\s*:\s*([\s\S]*?)(?=\n\s*(?:subject_definitions|summary|retention_analysis|overall_soundscape|non_diegetic_music)\s*:|(?![\s\S]))/im)?.[1];
const legacySubjects = (text: string, cast: readonly MovieIdentity[]) => {
  const subjects = new Map<string, MovieIdentity>();
  const definitions = text.match(/^\s*subject_definitions\s*:\s*([\s\S]*?)(?=\n\s*summary\s*:|(?![\s\S]))/im)?.[1] ?? '';
  for (const match of definitions.matchAll(/^\s*<Subject\s+(\d+)>\s+is\s+([^\n]+)/gim)) {
    const people = cast.filter(person => new RegExp(`^${escaped(person.name)}(?![\\p{L}\\p{N}])`, 'iu').test(match[2]));
    if (people.length === 1) subjects.set(match[1], people[0]);
  }
  return subjects;
};
const migrationBlocked = () => new Error('Review the legacy shot times or spoken text before enabling structured dialogue. The scene was kept.');

export function migrateMovieScript(scene: MovieItem, cast: readonly MovieIdentity[], nextId: () => string): Partial<MovieItem> {
  if (scene.scriptShots) return { scripted: true };
  const draft = scene.draft ?? scene.text;
  const forged = detailedDescription(scene.text) ?? scene.text;
  const useForgedShots = [...forged.matchAll(MARKER)].length > 1 || /<d>/i.test(forged);
  let source = (useForgedShots ? forged : detailedDescription(draft) ?? draft).trim();
  const matches = [...source.matchAll(MARKER)];
  if (matches.length > MOVIE_SCRIPT_SHOTS || matches.some((m, n) => Number(m[1]) !== n + 1)) throw migrationBlocked();
  const sourceLines = [...(scene.dialogue ?? [])];
  const subjects = legacySubjects(scene.text, cast);
  const placed = new Map<number, { shotId: string; language?: string; order: number }>();
  const shots: MovieScriptShot[] = [];
  let order = 0;
  const clean = (body: string, shotId: string) => {
    const found: { index: number; start: number; end: number; language?: string }[] = [];
    for (const match of body.matchAll(TAGGED_LINE)) {
      const subject = match[0].match(/<Subject\s+(\d+)>/i)?.[1];
      const person = subject ? subjects.get(subject) : undefined;
      const indices = sourceLines.flatMap((line, n) => key(line.line) === key(match[2]) &&
        (!person || line.characterId === person.id || key(line.speaker).toLowerCase() === key(person.name).toLowerCase()) ? [n] : []);
      if (indices.length > 1 || (!indices.length && (!person || sourceLines.length >= MOVIE_LIMITS.dialogue))) throw migrationBlocked();
      if (!indices.length) sourceLines.push({ speaker: person!.name, characterId: person!.id, line: match[2], language: match[1] });
      found.push({ index: indices[0] ?? sourceLines.length - 1, start: match.index, end: match.index + match[0].length, language: match[1] });
    }
    for (const [index, line] of sourceLines.entries()) {
      if (!line.line.trim()) continue;
      const quoted = new RegExp(`(?:${escaped(line.speaker)}\\s+says[^\\n.!?:"“]{0,80}:?\\s+)?["“]${escaped(line.line.trim())}["”](?:\\s*\\(${escaped(line.delivery ?? '')}\\))?[.]?`, 'giu');
      for (const match of body.matchAll(quoted)) {
        const start = match.index, end = start + match[0].length;
        if (!found.some(f => start < f.end && end > f.start)) found.push({ index, start, end });
      }
    }
    found.sort((a, b) => a.start - b.start);
    let at = 0, result = '';
    for (const match of found) {
      if (match.start < at) throw migrationBlocked();
      if (!placed.has(match.index)) placed.set(match.index, { shotId, language: match.language, order: order++ });
      result += body.slice(at, match.start);
      at = match.end;
    }
    result = (result + body.slice(at)).trim();
    if (/<\/?d\b/i.test(result)) throw migrationBlocked();
    return result.replace(/<Subject\s+(\d+)>/gi, (tag, id: string) => subjects.get(id)?.name ?? tag);
  };
  if (matches.length) {
    for (const [n, match] of matches.entries()) {
      const id = n === 0 ? 'opening' : nextId();
      const raw = source.slice(match.index + match[0].length, matches[n + 1]?.index ?? source.length);
      const time = raw.match(TIME);
      const at = time ? Number(time[1] ?? 0) * 60 + Number(time[2]) : 0;
      if ((n === 0 ? at !== 0 : !time || at <= shots[n - 1].at) || at > MOVIE_SCRIPT_END) throw migrationBlocked();
      const preamble = n === 0 ? source.slice(0, match.index) : '';
      const action = clean(preamble + raw.slice(time?.[0].length ?? 0), id);
      shots.push({ id, at, action });
    }
    source = shots[0].action;
  } else source = clean(source, 'opening');

  const dialogue: MovieDialogue[] = sourceLines.map((line, index) => {
    const assignment = placed.get(index);
    const candidates = cast.filter(person => key(person.name).toLowerCase() === key(line.speaker).toLowerCase());
    return { ...line, id: line.id ?? nextId(), characterId: line.characterId ?? (candidates.length === 1 ? candidates[0].id : undefined),
      language: line.language ?? assignment?.language, shotId: shots.length ? assignment?.shotId ?? shots[0].id : undefined };
  });
  const sortKey = (n: number) => placed.get(n)?.order ?? MOVIE_LIMITS.dialogue + n;
  return { scripted: true, text: source, forged: undefined, draft: undefined, forgedFrom: undefined,
    scriptShots: shots.length ? shots : undefined,
    dialogue: dialogue.map((line, n) => ({ line, n })).sort((a, b) => sortKey(a.n) - sortKey(b.n)).map(({ line }) => line) };
}
