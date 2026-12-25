import test from 'node:test';
import assert from 'node:assert/strict';
import { addMedia, addScene, newItem, newMovie, setBrief, setSceneInputs, setWanted, type MovieManifest, type SegmentLimits } from '../src/lib/movieManifest.ts';
import { applyPlan, promptLimit } from '../src/lib/movieStory.ts';
import { answerTokens, bibleText, checkScene, composePlan, existingSceneContext, inputChars, outlineMusicRequest, outlineRequest, outlineSceneContext, parseBible, parseOutline, parseReview, reviewRequest, reviewWindows, sceneRequest, sentences, textSize, scenePromptMax, withStyle, type Outline, type WrittenScene } from '../src/lib/moviePlanSteps.ts';

const limits: SegmentLimits = { min: 2, max: 15, step: 0.5 };
const base = (): MovieManifest => setBrief(newMovie('m1', 'Chase', 30, '16:9'), { story: 'Anna chases Ben through the city.' });
const outlineAnswer = JSON.stringify({
  lore: 'A rainy city at night.',
  cast: [{ name: 'Anna', look: 'tall, red coat, short dark hair' }, { name: 'Ben', look: 'thin, green hat' }, { name: 'Anna', look: 'duplicate' }, { name: '', look: 'x' }],
  segments: [
    { title: 'Start', beat: 'Anna sees Ben run off.', seconds: 5, continuous: false },
    { title: 'Alley', beat: 'Ben hides in an alley.', seconds: 4, continuous: true },
    { title: 'Roof', beat: 'Anna climbs onto a roof.', seconds: 6, continuous: false },
  ],
});
/** The movie the outline answer was planned for: 15 s wanted, so its 5 + 4 + 6 s stay as they are. */
const planned = (): MovieManifest => setWanted(base(), { seconds: 15 });
const outline = (): Outline => { const o = parseOutline(outlineAnswer, planned(), limits, 'suggest'); assert.ok(o.outline, o.errors.join()); return o.outline!; };

test('H3 prompt length comes from family data and is marked unverified', () => {
  assert.deepEqual(promptLimit('minimax-h3'), { maxChars: 7000, unverified: true });
  assert.deepEqual(promptLimit('no-such-family'), { maxChars: 4000, unverified: true });
});

test('the outline request asks for short beats only and carries short media notes, never files', () => {
  let m = addMedia(base(), [{ path: '/in/anna.png', media: 'image', note: 'A'.repeat(1000) }]);
  m = addScene(m, 5);
  const r = outlineRequest(m, limits, 'suggest');
  assert.match(r.system, /first of several steps/);
  assert.match(r.system, /"beat": string/);
  assert.match(r.system, /"cast"/);
  assert.match(r.user, /Story:\nAnna chases Ben/);
  assert.match(r.user, /m1\. picture — A{200,}…/);
  assert.ok(!r.user.includes('A'.repeat(400)), 'notes are cut short for the outline');
  assert.doesNotMatch(r.user + r.system, /anna\.png/);
  const w = outlineRequest(addScene(base(), 6), limits, 'write');
  assert.match(w.system, /exactly 1 segments/);
  assert.doesNotMatch(w.system, /"seconds"/);
});

test('an outline is checked like a plan, with the beats as prompts and a de-duplicated cast sheet', () => {
  const o = outline();
  assert.deepEqual(o.plan.segments.map(s => [s.title, s.prompt, s.seconds, s.continuous]), [['Start', 'Anna sees Ben run off.', 5, false], ['Alley', 'Ben hides in an alley.', 4, true], ['Roof', 'Anna climbs onto a roof.', 6, false]]);
  assert.deepEqual(o.cast, [{ name: 'Anna', look: 'tall, red coat, short dark hair' }, { name: 'Ben', look: 'thin, green hat' }]);
  assert.equal(bibleText(o), 'A rainy city at night.\n\nCast:\n- Anna: tall, red coat, short dark hair\n- Ben: thin, green hat');
  const bad = parseOutline(JSON.stringify({ lore: 'x', segments: [{ title: 'A', beat: 'b', seconds: 40, continuous: false }] }), base(), limits, 'suggest');
  assert.equal(bad.outline!.plan.segments[0].seconds, 15);
  assert.match(bad.warnings.join(), /The scenes make 15 s; 30 s cannot be reached with 1 scene\(s\) of 2–15 s/);
});

test('a scene request carries the story so far, the previous scene as written and how it ends, the transitions and the next scene', () => {
  const o = outline();
  const written: (WrittenScene | null)[] = [{ prompt: 'Wide shot: Anna sees Ben run off into the rain.', exit: 'Ben vanishes into the dark', dialogue: [] }, null, null];
  const c = outlineSceneContext(base(), o, 1, written);
  const r = sceneRequest(c, 8192);
  assert.match(r.system, /one ongoing cinematic story/);
  assert.match(r.user, /THIS SCENE 2 of 3: "Alley", 4 s\./);
  assert.match(r.user, /The transition into this scene is SEAMLESS/);
  assert.match(r.user, /Previous scene 1 "Start": Anna sees Ben run off\./);
  assert.match(r.user, /As it was written: Wide shot: Anna sees Ben run off into the rain\./);
  assert.match(r.user, /It ends with: Ben vanishes into the dark/);
  assert.match(r.user, /Next scene "Roof" \(hard cut\): Anna climbs onto a roof\./);
  assert.match(r.user, /The next scene follows after a HARD CUT/);
  assert.match(r.user, /Cast sheet \(write each look exactly/);
  assert.match(r.user, /- Anna: tall, red coat/);
  assert.equal(r.maxTokens, Math.min(4095, Math.ceil(7000 / 3) + 600));
  assert.equal(r.promptMax, 7000);
  // The last scene: the story so far lists scene 1, the previous scene is 2, and it must resolve the story.
  const last = sceneRequest(outlineSceneContext(base(), o, 2, [written[0], { prompt: 'Ben hides.', dialogue: [] }, null]), 8192);
  assert.match(last.user, /Story so far:\n1\. "Start": Anna sees Ben run off\./);
  assert.match(last.user, /Previous scene 2 "Alley" \(seamless \(the same take continues, no cut\)\)/);
  assert.match(last.user, /HARD CUT: a new camera setup/);
  assert.match(last.user, /This is the last scene: resolve the story\./);
  // A big cast in a small window: only the people this scene and its neighbours name are sent.
  const crowd: Outline = { ...o, cast: [...o.cast, ...Array.from({ length: 60 }, (_, k) => ({ name: `Extra${k}`, look: 'x'.repeat(80) }))] };
  const small = sceneRequest(outlineSceneContext(base(), crowd, 1, written), 4096);
  assert.ok(small.chars <= inputChars(4096, small.maxTokens) + 80, `${small.chars}`);
  assert.match(small.user, /- Ben: thin, green hat/);
  assert.doesNotMatch(small.user, /Extra7/);
  assert.ok(small.promptMax < 7000 && small.promptMax === scenePromptMax(small.maxTokens));
  assert.equal(answerTokens(4096, 9999), 2048);
});

test('the outline picks a transition per scene; blends get a length, the first scene has none', () => {
  const answer = JSON.stringify({ lore: 'L', style: 'grainy 16 mm, cold blue night', cast: [], segments: [
    { title: 'A', beat: 'a', seconds: 5, transition: 'blend' },
    { title: 'B', beat: 'b', seconds: 5, transition: 'blend' },
    { title: 'C', beat: 'c', seconds: 5, transition: 'seamless' },
    { title: 'D', beat: 'd', seconds: 5, transition: 'cut' },
  ] });
  const res = parseOutline(answer, base(), limits, 'suggest');
  assert.ok(res.outline, res.errors.join());
  assert.deepEqual(res.outline!.plan.segments.map(s => [s.continuous, s.blend]), [[false, undefined], [false, 1], [true, undefined], [false, undefined]]);
  assert.equal(res.outline!.style, 'grainy 16 mm, cold blue night');
  assert.doesNotMatch(res.warnings.join(), /first scene/, 'a transition on the first scene is ignored silently');
  assert.match(parseOutline(JSON.stringify({ lore: 'L', segments: [{ title: 'A', beat: 'a', seconds: 5, transition: 'wipe' }] }), base(), limits, 'suggest').errors.join(), /seamless, cut or blend/);
  // Writing the user's scenes tells the planner their transitions.
  let m = addScene(addScene(base(), 5), 5);
  m = { ...m, items: m.items.map(i => i.id === 'seg-2' ? { ...i, blend: 2 } : i) };
  assert.match(outlineRequest(m, limits, 'write').user, /2\. 5s, crossfade/);
});

test('the continuity review reads neighbouring scenes in overlapping windows and returns issues for its own scenes only', () => {
  const o: Outline = { ...outline(), plan: { ...outline().plan, segments: Array.from({ length: 12 }, (_, k) => ({ title: `S${k + 1}`, prompt: `beat ${k + 1}`, seconds: 5, continuous: k % 3 === 1, dialogue: [] })) } };
  const written = o.plan.segments.map((s, k) => ({ prompt: `Scene ${k + 1} text`, exit: `end ${k + 1}`, dialogue: [] }));
  const windows = reviewWindows(o, written, 8192);
  assert.deepEqual(windows, [[0, 7], [7, 11]]);
  const r = reviewRequest(o, written, 7, 11);
  assert.match(r.system, /continuity supervisor/);
  assert.match(r.user, /Scenes 8–12 of 12:/);
  assert.match(r.user, /8\. "S8" \(seamless \(the same take continues, no cut\)\), 5 s\n   What happens: Scene 8 text\n   Ends: end 8/);
  assert.match(r.user, /- Anna: tall, red coat/);
  const parsed = parseReview(JSON.stringify({ issues: [{ scene: 9, problem: 'Coat colour changes.' }, { scene: 9, problem: 'It is suddenly day.' }, { scene: 2, problem: 'outside the window' }, { scene: '10', problem: 'Ben vanishes.' }, { scene: 11 }] }), 7, 11);
  assert.deepEqual(parsed.issues, [{ scene: 9, problem: 'Coat colour changes. It is suddenly day.' }, { scene: 10, problem: 'Ben vanishes.' }]);
  assert.deepEqual(parseReview('{"issues": []}', 0, 7), { issues: [], errors: [] });
  assert.equal(parseReview('no idea', 0, 7).errors.length, 1);
  // A rewrite after the review carries the problem and the next scene as already written.
  const c = outlineSceneContext(base(), o, 8, written, () => undefined, 'Coat colour changes.');
  const fix = sceneRequest(c, 8192);
  assert.match(fix.user, /fix it: Coat colour changes\./);
  assert.match(fix.user, /It is written as: Scene 10 text/);
});

test('a scene answer must stay within the prompt length H3 receives (prompt, entry, lines and exit together)', () => {
  const ok = checkScene({ prompt: 'Anna runs.', entry: 'dusk', exit: 'alley', dialogue: [{ speaker: 'Anna', line: 'Stop!' }] }, 200);
  assert.deepEqual(ok.scene, { prompt: 'Anna runs.', entry: 'dusk', exit: 'alley', dialogue: [{ speaker: 'Anna', line: 'Stop!' }] });
  assert.match(checkScene({ prompt: 'x'.repeat(150), exit: 'y'.repeat(60) }, 200).errors.join(), /must stay under 200/);
  assert.match(checkScene({ prompt: '' }, 200).errors.join(), /"prompt" must be text/);
  assert.match(checkScene({ prompt: 'a', dialogue: [{ speaker: '', line: 'x' }] }, 200).errors.join(), /speaker/);
});

test('the finished plan joins the outline and the written scenes, is checked again, and carries the bible and the music', () => {
  const o = outline();
  const written: WrittenScene[] = [
    { prompt: 'Wide shot: Anna, tall in a red coat, sees Ben run off.', exit: 'Ben gone', dialogue: [{ speaker: 'Anna', line: 'Ben!' }] },
    { prompt: 'Ben hides in a wet alley.', dialogue: [] },
    { prompt: 'Anna climbs a fire escape onto a roof.', dialogue: [] },
  ];
  assert.match(composePlan(base(), o, [written[0], null, written[2]], limits, 'suggest').errors.join(), /not written yet: 2/);
  const on: MovieManifest = { ...base(), items: [...base().items, { ...newItem('music', 'music', 'Music', ['brief']), enabled: true }] };
  assert.equal(composePlan(base(), o, written, limits, 'suggest', { music: 'dark synth' }).plan!.music, undefined, 'no music without Add music to the film');
  const res = composePlan(on, o, written, limits, 'suggest', { music: 'dark synth', musicBpm: 90 });
  assert.ok(res.plan, res.errors.join());
  assert.equal(res.plan!.lore, bibleText(o));
  assert.deepEqual(res.plan!.segments.map(s => s.prompt), written.map(w => w.prompt));
  assert.deepEqual(res.plan!.segments.map(s => s.seconds), [5, 4, 6]);
  assert.equal(res.plan!.music, 'dark synth');
  assert.equal(res.plan!.musicBpm, 90);
  const m = applyPlan(base(), res.plan!);
  assert.match(m.items.find(i => i.kind === 'story')!.text, /Cast:\n- Anna/);
  // A scene text longer than the old 4000-character bound is accepted up to H3's 7000.
  const long = composePlan(base(), o, [{ prompt: 'x'.repeat(6500), dialogue: [] }, written[1], written[2]], limits, 'suggest');
  assert.ok(long.plan, long.errors.join());
});

test('the music step reads the bible and the scene beats with their times, so lyrics can follow the scenes', () => {
  const r = outlineMusicRequest(base(), outline());
  assert.match(r.system, /film composer/);
  assert.match(r.system, /follow the scenes/);
  assert.match(r.user, /1\. 0–5 s — Anna sees Ben run off\./);
  assert.match(r.user, /3\. 9–15 s — Anna climbs onto a roof\./);
});

test('a single scene rewrite reads the story bible back (lore, style, cast) with its transitions and neighbours', () => {
  let m = addScene(addScene(addScene(base(), 5), 4), 6);
  m = setSceneInputs(m, 'seg-2', { refs: [{ path: '/p/ben.png', media: 'image', mediaMode: 'video', second: 0, strength: 1 }] });
  const story = bibleText({ plan: { lore: 'A rainy city.' }, style: 'neon noir', cast: [{ name: 'Ben', look: 'green hat' }] });
  assert.deepEqual(parseBible(story), { lore: 'A rainy city.', style: 'neon noir', cast: [{ name: 'Ben', look: 'green hat' }] });
  m = applyPlan(m, { lore: story, segments: [
    { title: 'One', prompt: 'Anna sees Ben.', seconds: 5, continuous: false, exit: 'Ben gone', dialogue: [] },
    { title: 'Two', prompt: 'Ben hides.', seconds: 4, continuous: true, dialogue: [] },
    { title: 'Three', prompt: 'A roof.', seconds: 6, continuous: false, blend: 2, dialogue: [] },
  ] });
  assert.equal(m.items.find(i => i.id === 'seg-3')!.blend, 2);
  const c = existingSceneContext(m, 'seg-2', 'reference picture');
  assert.ok(c);
  assert.equal(c!.style, 'neon noir');
  assert.deepEqual(c!.cast, [{ name: 'Ben', look: 'green hat' }]);
  const r = sceneRequest(c!, 8192);
  assert.match(r.user, /Story bible: A rainy city\.\n/);
  assert.match(r.user, /Visual style of the whole film: neon noir/);
  assert.match(r.user, /THIS SCENE 2 of 3/);
  assert.match(r.user, /SEAMLESS/);
  assert.match(r.user, /Previous scene 1 "One": Anna sees Ben\.\nAs it was written: Anna sees Ben\.\nIt ends with: Ben gone/);
  assert.match(r.user, /Next scene "Three" \(crossfade\): A roof\./);
  assert.match(r.user, /Inputs: reference picture/);
  assert.equal(r.promptMax, 7000 - 'neon noir'.length - 2);
  assert.equal(existingSceneContext(m, 'nope', ''), undefined);
});

test('every shot starts with the film style once, and a seamless scene without its own start begins where the previous one ended', () => {
  assert.equal(withStyle('Anna runs.', 'neon noir.'), 'neon noir. Anna runs.');
  assert.equal(withStyle('Neon noir: Anna runs.', 'neon noir'), 'Neon noir: Anna runs.');
  assert.equal(withStyle('Anna runs.'), 'Anna runs.');
  const o: Outline = { ...outline(), style: 'neon noir' };
  const res = composePlan(base(), o, [
    { prompt: 'Anna sees Ben.', exit: 'Ben at the alley mouth', dialogue: [] },
    { prompt: 'Ben hides.', dialogue: [] },
    { prompt: 'Anna climbs.', dialogue: [] },
  ], limits, 'suggest');
  assert.ok(res.plan, res.errors.join());
  assert.deepEqual(res.plan!.segments.map(s => s.prompt), ['neon noir. Anna sees Ben.', 'neon noir. Ben hides.', 'neon noir. Anna climbs.']);
  assert.equal(res.plan!.segments[1].entry, 'Ben at the alley mouth');
  assert.equal(res.plan!.segments[2].entry, undefined);
  assert.match(res.plan!.lore, /\n\nStyle: neon noir/);
});

test('the review never shows a text cut mid-sentence and drops complaints about shortened texts', () => {
  const long = Array.from({ length: 40 }, (_, k) => `Sentence number ${k + 1} goes here.`).join(' ');
  const short = sentences(long, 200);
  assert.match(short, /here\. \[shortened for this review\]$/);
  assert.equal(sentences('Short.', 200), 'Short.');
  const r = parseReview(JSON.stringify({ issues: [{ scene: 1, problem: 'The scene description is incomplete, ending mid-sentence.' }, { scene: 2, problem: 'Anna\'s coat turns blue.' }] }), 0, 3);
  assert.deepEqual(r.issues, [{ scene: 2, problem: 'Anna\'s coat turns blue.' }]);
  assert.match(reviewRequest(outline(), [null, null, null], 0, 2).system, /never a problem/);
});

test('the wanted length and scene count: defaults, feasibility, a required count and lengths fitted as closely as the grid allows', async () => {
  const { fitLengths, wantedFit, wantedFor, outlineRequest: req, parseOutline: parse } = await import('../src/lib/moviePlanSteps.ts');
  const { setWanted, completeItem } = await import('../src/lib/movieManifest.ts');
  const lim = { min: 2, max: 15, step: 0.5 };
  // Default: the scenes' current total, 30 s for none; an old stale targetSeconds is not used.
  assert.deepEqual(wantedFor({ ...base(), targetSeconds: 3.5 }), { seconds: 30 });
  assert.deepEqual(wantedFor(addScene(addScene(base(), 5), 4)), { seconds: 9 });
  const m = setWanted(base(), { seconds: 60, scenes: 6 });
  assert.deepEqual(wantedFor(m), { seconds: 60, scenes: 6 });
  assert.deepEqual(setWanted(m, { scenes: undefined }).wanted, { seconds: 60 });
  assert.throws(() => setWanted(m, { scenes: 61 }));
  assert.equal(wantedFit({ seconds: 60, scenes: 6 }, lim), undefined);
  assert.equal(wantedFit({ seconds: 60, scenes: 3 }, lim)!.why, 'fewScenes');
  assert.equal(wantedFit({ seconds: 10, scenes: 6 }, lim)!.why, 'manyScenes');
  assert.equal(wantedFit({ seconds: 1 }, lim)!.why, 'short');
  // Fitting: proportional, on the 0.5 s grid, within 2–15 s, the total exact when possible, fixed (made) scenes untouched.
  const sum = (a: number[]) => a.reduce((x, v) => x + v, 0);
  assert.equal(sum(fitLengths([3, 2.5, 2], 60, lim)), 45, 'three scenes cannot exceed 45 s: as close as possible');
  const f = fitLengths([5, 10, 5, 7, 3, 4], 60, lim);
  assert.equal(sum(f), 60);
  assert.ok(f.every(v => v >= 2 && v <= 15 && Number.isInteger(v * 2)), String(f));
  assert.ok(f[1] > f[0] && f[4] < f[3], 'proportions are kept');
  const g = fitLengths([5, 5, 5], 20, lim, [undefined, 6, undefined]);
  assert.equal(g[1], 6); assert.equal(sum(g), 20);
  // The request states the requirement; a wrong count is refused (asked again); lengths are fitted with one note.
  const r = req(m, lim, 'suggest');
  assert.match(r.user, /Film length: 60 s in total\nScenes: exactly 6/);
  assert.match(r.system, /must add up to the film's length given below, in exactly 6 segments/);
  assert.match(req(setWanted(base(), { seconds: 30 }), lim, 'suggest').user, /Scenes: as many as the story needs \(each 2–15 s; about 5 for 30 s\)/);
  const seg = (k: number, s: number) => ({ title: `S${k}`, beat: 'b', seconds: s, transition: 'cut' });
  assert.match(parse(JSON.stringify({ lore: 'L', segments: [seg(1, 5), seg(2, 5)] }), m, lim, 'suggest').errors.join(), /exactly 6 were asked for/);
  const ok = parse(JSON.stringify({ lore: 'L', segments: [1, 2, 3, 4, 5, 6].map(k => seg(k, k === 3 ? 1.5 : 4)) }), m, lim, 'suggest');
  assert.ok(ok.outline, ok.errors.join());
  assert.equal(sum(ok.outline!.plan.segments.map(s => s.seconds)), 60);
  assert.deepEqual(ok.warnings, ['Scene lengths adjusted to 60 s in total (the planner gave 22 s).']);
  // A made scene keeps its length; the rest make up the difference.
  let made = addScene(setWanted(base(), { seconds: 20, scenes: 2 }), 8);
  made = completeItem(made, 'seg-1', { outputId: '/o/1.mp4' });
  const kept = parse(JSON.stringify({ lore: 'L', segments: [seg(1, 5), seg(2, 5)] }), made, lim, 'suggest');
  assert.deepEqual(kept.outline!.plan.segments.map(s => s.seconds), [8, 12]);
});

test('Chinese, Japanese and Korean text counts as about one token a character, so requests still fit the window', () => {
  assert.deepEqual([textSize('Anna runs'), textSize('アンナ'), textSize('한국어 a')], [9, 9, 11]);
  const budget = (context: number, answer: number) => (context - answer - 256) * 3;
  const o = outline(), long = '安娜在雨中奔跑。'.repeat(600);
  o.plan.lore = long;
  o.plan.segments = Array.from({ length: 30 }, (_, n) => ({ ...o.plan.segments[0], title: `場面${n}`, prompt: '安娜跑过街道，本在后面追。'.repeat(8) }));
  const r = sceneRequest(outlineSceneContext(base(), o, 20, []), 4096);
  assert.ok(textSize(r.system) + textSize(r.user) <= budget(4096, r.maxTokens), `${textSize(r.system) + textSize(r.user)}`);
  assert.ok(r.user.includes('Story bible: 安娜') && r.user.includes('THIS SCENE 21 of 30'));
  // The same request by plain length would have been taken for one that fits.
  const m = setBrief(newMovie('m2', 'F', 30, '16:9'), { story: '雨'.repeat(6000) }), out = outlineRequest(m, limits, 'suggest');
  assert.equal(out.size - out.chars, 12000);
});
