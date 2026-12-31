import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import { directorBindings, directorInputs, directorSpeech, movieDirectorTake, prepareBoundPrompt, validateBoundPrompt } from '../src/lib/movieDirector.ts';
import type { WizardVideoRef } from '../src/lib/wizards.ts';
import { addScene, lockMovieLine, manifestProblem, newMovie, reviseItem, type MovieManifest, setMovieRefmods, setSceneInputs } from '../src/lib/movieManifest.ts';
import { chainHandoff, chainOf } from '../src/lib/movieChainRun.ts';
import { boundContext, boundReady, directorSeal, shotHandoff } from '../src/lib/movieSegments.ts';
import { migrateMovieScript } from '../src/lib/movieScript.ts';
import { applyPlan } from '../src/lib/movieStory.ts';
import { v4, v4Cast, v4ForgeText, v4Media } from '../src/features/studio/movieOutlineV4.fixture.ts';

const model = { name: 'h3.safetensors', path: '/models/h3.safetensors' };
const make = () => {
  const film = addScene(addScene(newMovie('director', 'Meeting'), 5), 4);
  const a = { id: 'mara', name: 'Mara', refmods: ['mara-identity'] }, b = { id: 'theo', name: 'Théo' };
  const media = [
    { path: '/fixture/mara.png', media: 'image' as const, characterId: a.id },
    { path: '/fixture/theo.png', media: 'image' as const, characterId: b.id },
    { path: '/fixture/mara.wav', media: 'audio' as const, characterId: a.id },
    { path: '/fixture/theo.wav', media: 'audio' as const, characterId: b.id },
  ];
  let movie = { ...film, cast: [a, b], media: [...media, { path: '/fixture/street.png', media: 'image' as const, everywhere: true as const }],
    refmods: [{ name: 'mara-identity', description: 'Mara', kinds: ['image'], strength: 1 }] };
  for (const [index, id] of ['seg-1', 'seg-2'].entries()) {
    const lines = [
      { id: 'm', characterId: a.id, speaker: 'Mara', line: 'On y va ?', language: 'French' },
      { id: 't', characterId: b.id, speaker: 'Théo', line: 'Oui.', language: 'French' },
    ];
    const next = reviseItem(movie, id, { scripted: true, text: 'They meet at a station.', continuous: index > 0, dialogue: index ? lines.reverse() : lines });
    movie = setSceneInputs(next, id, { refs: media.map(m => ({ path: m.path, media: m.media, mediaMode: 'video', second: 0, strength: 1,
      ...(m.media === 'audio' ? { trimStart: 0, trimEnd: 3 } : {}) })) }) as typeof movie;
  }
  return movie;
};

test('compiled raccord steps preserve physical lanes and renumber S1/S2 by first utterance', () => {
  const film = make();
  assert.equal(manifestProblem(film), undefined);
  const c = chainOf(film, 'seg-1')!;
  const result = chainHandoff(film, c.chain, c.index, model, true, path => path);
  assert.ok('handoff' in result, JSON.stringify(result));
  const [first, second] = result.handoff.directorTakes!;
  assert.deepEqual(first?.media, second?.media);
  assert.deepEqual(first?.refmods, second?.refmods);
  assert.match(first!.prompt, /<Audio 1> lends its timbre to <Subject 1>\./);
  assert.match(second!.prompt, /<Audio 1> lends its timbre to <Subject 1>\./);
  assert.match(first!.prompt, /<Subject 1> \(S1\).*<d>/);
  assert.match(second!.prompt, /<Subject 1> \(S2\).*<d>/);
  assert.match(second!.prompt, /<Picture 1> and <RefMod 1>/);
  assert.match(second!.prompt, /<d>\[French\] Oui\.<\/d>.*<d>\[French\] On y va \?<\/d>/);
});

test('changing reference order renumbers the lanes without changing identity or speech IDs', () => {
  const film = make();
  const inputs = film.items.find(item => item.id === 'seg-1')!.inputs!;
  const changed = setSceneInputs(film, 'seg-1', { ...inputs, refs: [...inputs.refs!].reverse() });
  const result = shotHandoff(changed, 'seg-1', model, true, path => path);
  assert.ok('handoff' in result, JSON.stringify(result));
  const take = result.handoff.directorTakes![0]!;
  assert.deepEqual(take.media.map(({ path, slot }) => [path, slot]), [
    ['/fixture/theo.wav', 0], ['/fixture/mara.wav', 1], ['/fixture/theo.png', 0], ['/fixture/mara.png', 1],
  ]);
  assert.match(take.prompt, /<Audio 2> lends its timbre to <Subject 1>\./);
  assert.match(take.prompt, /<Audio 1> lends its timbre to <Subject 2>\./);
  assert.match(take.prompt, /<Subject 1> \(S1\).*<d>/);
  assert.match(take.prompt, /<Subject 2> \(S2\).*<d>/);
});

test('plan replacement neither rewrites locked lines nor places extra media in an authored scene', () => {
  const movie = lockMovieLine(make(), 'seg-1', 'm', true);
  const old = movie.items.find(item => item.id === 'seg-1')!;
  const plan = { lore: 'Other story', segments: [{ title: 'Replace', prompt: 'Changed', seconds: 5, continuous: false, dialogue: [] }] };
  const after = applyPlan(movie, plan, { rewriteMade: true, replan: true, rePlaceMine: true });
  assert.deepEqual(after.items.find(item => item.id === 'seg-1'), old);
  assert.throws(() => reviseItem(after, 'seg-1', { dialogue: [] }), /Unlock the dialogue/);
  const unlocked = lockMovieLine(after, 'seg-1', 'm', false);
  assert.doesNotThrow(() => reviseItem(unlocked, 'seg-1', { dialogue: [] }));
});

test('unknown voices and injected Director labels are blocked, legacy scenes still prepare', () => {
  const film = make(), bad = { ...film, media: film.media.map(file => file.path.endsWith('theo.wav') ? { ...file, characterId: undefined } : file) };
  assert.match(JSON.stringify(shotHandoff(bad, 'seg-1', model, true, path => path)), /Associate each voice file/);
  assert.match(JSON.stringify(shotHandoff(reviseItem(film, 'seg-1', { text: 'Use <Picture 8>.' }), 'seg-1', model, true, path => path)), /Remove technical labels/);
  const legacy = addScene(newMovie('legacy', 'Legacy'), 5);
  const handover = shotHandoff(legacy, 'seg-1', model, false, path => path);
  assert.ok('handoff' in handover);
  assert.equal(handover.handoff.directorTakes, undefined);
});

const prepare = (film: MovieManifest) => shotHandoff(film, 'seg-1', model, true, path => path);

test('authored shots keep exact cut times and put only their own lines after each cut', () => {
  const film = make(), original = film.items.find(item => item.id === 'seg-1')!;
  const changed = reviseItem(film, original.id, {
    scriptShots: [
      { id: 'wide', at: 0, action: 'Mara approaches the station.', characters: ['mara'] },
      { id: 'close', at: 1.375, action: 'The camera finds Théo.', characters: ['theo'] },
    ],
    dialogue: [
      { ...original.dialogue![1], shotId: 'close' },
      { ...original.dialogue![0], shotId: 'wide' },
      { id: 'n', speaker: 'Narrator', line: 'The last train arrived.', voiceover: true, shotId: 'close' },
    ],
  });
  assert.equal(manifestProblem(changed), undefined);
  const result = prepare(changed);
  assert.ok('handoff' in result, JSON.stringify(result));
  assert.match(result.handoff.positive, /\[Shot 1\][^\n]+On y va \?/);
  assert.match(result.handoff.positive, /\[Shot 2\] At 00:01\.375[^\n]+Oui\.[^\n]+Voice-over[^\n]+The last train arrived\./);
  assert.match(result.handoff.positive, /<Subject 1> \(S1\)/);
  assert.match(result.handoff.positive, /<Subject 2> \(S2\)/);
  assert.match(JSON.stringify(prepare(reviseItem(changed, original.id, {
    scriptShots: changed.items.find(item => item.id === original.id)!.scriptShots!.map((shot, n) => n ? { ...shot, at: 5.3 } : shot),
  }))), /Shot times must increase/);
});

test('screen dialogue needs permanent identity, a visual binding and a voice, while marked voice-over can be unbound', () => {
  const film = make(), scene = film.items.find(item => item.id === 'seg-1')!;
  const without = (path: string) => setSceneInputs(film, scene.id, { ...scene.inputs, refs: scene.inputs!.refs!.filter(ref => !ref.path.endsWith(path)) });
  assert.match(JSON.stringify(prepare(without('theo.png'))), /associated visual reference/);
  assert.match(JSON.stringify(prepare(without('theo.wav'))), /associated voice reference/);
  assert.match(JSON.stringify(prepare(reviseItem(film, scene.id, {
    dialogue: scene.dialogue!.map(line => line.id === 't' ? { ...line, characterId: undefined } : line),
  }))), /Assign every on-screen line/);
  const narration = reviseItem(without('theo.wav'), scene.id, {
    dialogue: scene.dialogue!.map(line => line.id === 't' ? { ...line, characterId: undefined, voiceover: true } : line),
  });
  const result = prepare(narration);
  assert.ok('handoff' in result, JSON.stringify(result));
  assert.match(result.handoff.positive, /Voice-over \(S2\) says/);
});

test('RefMod membership is scoped per take and expanded member budgets fail closed', () => {
  const film = make(), scene = film.items.find(item => item.id === 'seg-1')!;
  const mod = { name: 'theo-identity', description: 'Théo', strength: 1, kinds: ['image', 'image'] };
  const set = { ...film, cast: film.cast.map(person => person.id === 'theo' ? { ...person, refmods: [mod.name] } : person),
    refmods: [...film.refmods, mod] };
  const result = prepare(set);
  assert.ok('handoff' in result, JSON.stringify(result));
  assert.deepEqual(result.handoff.directorTakes![0]!.refmodKinds, [['image'], ['image', 'image']]);
  assert.match(result.handoff.positive, /Théo, with the appearance in <Picture 2> and <RefMod 2>/);
  const next = reviseItem(set, scene.id, { scriptShots: [{ id: 'one', at: 0, action: 'Mara waits alone.', characters: ['mara'] }], dialogue: [scene.dialogue![0]] });
  const c = chainOf(next, scene.id)!;
  const chain = chainHandoff(next, c.chain, c.index, model, true, path => path);
  assert.ok('handoff' in chain, JSON.stringify(chain));
  assert.deepEqual(chain.handoff.directorTakes!.map(take => take?.refmods.map(row => row.name)),
    [['mara-identity'], ['mara-identity', 'theo-identity']]);
  const incompatible = { ...set, refmods: [set.refmods[0], { ...mod, kinds: ['image', 'audio'] }] };
  assert.match(JSON.stringify(prepare(incompatible)), /require native image or video entries/);
  const over = { ...set, refmods: [set.refmods[0], { ...mod, kinds: Array(8).fill('image') }] };
  assert.match(JSON.stringify(prepare(over)), /reference budget including RefMods/);
  const mods = Array.from({ length: 9 }, (_, n) => ({ ...mod, name: `test-${n}` }));
  assert.throws(() => setMovieRefmods(film, mods), /at most eight distinct/);
  const legacy = setSceneInputs({ ...film, cast: undefined, media: undefined, refmods: mods.slice(0, 8), items: film.items.map(item => ({ ...item, scripted: undefined })) },
    scene.id, { ...scene.inputs, refmods: mods.slice(8) });
  assert.match(JSON.stringify(prepare(legacy)), /refmodLimit/);
});

test('legacy migration keeps the timed cuts and imports each spoken line once', () => {
  const film = make(), old = film.items.find(item => item.id === 'seg-1')!;
  const legacy = { ...old, scripted: undefined, forged: true as const, draft: 'Mara says: "On y va ?".',
    text: 'subject_definitions:\n<Subject 1> is Mara.\n\ndetailed_description:\n[Shot 1] Mara looks down. <Subject 1> (S1) says: <d>[French] On y va ?</d>\n[Shot 2] At 00:01.375, the camera cuts. Théo nods. Théo says: "Oui.".\n\noverall_soundscape:\nQuiet rain.' };
  const migrated = migrateMovieScript(legacy, film.cast, () => 'shot-two');
  assert.deepEqual(migrated.scriptShots?.map(shot => [shot.at, shot.action]), [[0, 'Mara looks down.'], [1.375, 'Théo nods.']]);
  assert.deepEqual(migrated.dialogue?.map(line => [line.line, line.shotId]), [['On y va ?', 'opening'], ['Oui.', 'shot-two']]);
  const result = prepare(reviseItem(film, old.id, migrated));
  assert.ok('handoff' in result, JSON.stringify(result));
  assert.equal(result.handoff.positive!.match(/<d>/g)?.length, 2);
  assert.throws(() => migrateMovieScript({ ...legacy, text: legacy.text.replace('is Mara.', 'is Someone else.').replace('On y va ?', 'Other words') }, film.cast, () => 'new'), /scene was kept/);
  assert.throws(() => migrateMovieScript({ ...legacy, text: legacy.text.replace('At 00:01.375, ', '') }, film.cast, () => 'new'), /scene was kept/);
});

test('migration can retain text-only tagged dialogue when the legacy subject resolves to the cast', () => {
  const film = make(), scene = film.items.find(item => item.id === 'seg-1')!;
  const migrated = migrateMovieScript({ ...scene, dialogue: undefined, text: [
    'subject_definitions:', '<Subject 1> is Mara, by the station.', 'summary:', 'Mara waits.',
    'detailed_description:', '[Shot 1] <Subject 1> stands. <Subject 1> (S1) says: <d>[French] On y va ?</d>',
  ].join('\n') }, film.cast, () => 'new-dialogue');
  assert.equal(migrated.scriptShots?.[0].action, 'Mara stands.');
  assert.deepEqual(migrated.dialogue?.map(line => [line.characterId, line.line]), [['mara', 'On y va ?']]);
});

test('a seamless chain refuses conflicting trims of the same reference file', () => {
  const film = make(), second = film.items.find(item => item.id === 'seg-2')!;
  const changed = setSceneInputs(film, second.id, {
    ...second.inputs, refs: second.inputs!.refs!.map(ref => ref.path.endsWith('theo.wav') ? { ...ref, trimEnd: 4 } : ref),
  });
  const c = chainOf(changed, 'seg-1')!;
  assert.match(JSON.stringify(chainHandoff(changed, c.chain, c.index, model, true, path => path)), /same trim throughout a seamless chain/);
});

test('native visual RefMod count and kind cases agree with the shared Rust fixtures', () => {
  const cases: { case: string; media: number[]; bundles: string[][]; accepted: boolean }[] =
    JSON.parse(readFileSync(new URL('./fixtures/movie_refmod_budget.json', import.meta.url), 'utf8'));
  for (const fixture of cases) {
    const film = addScene(newMovie('budget', fixture.case), 5);
    const base = film.items.find(item => item.id === 'seg-1')!;
    const cast = fixture.bundles.map((_, n) => ({ id: `person-${n}`, name: `Cast ${n}`, refmods: [`fixture-${n}`] }));
    const mods = fixture.bundles.map((kinds, n) => ({ name: `fixture-${n}`, kinds, strength: 1, description: '' }));
    const kinds = ['image', 'video', 'audio'] as const;
    const refs: WizardVideoRef[] = kinds.flatMap((media, i) => Array.from({ length: fixture.media[i] }, (_, n) => ({
      path: `/fixture/${media}-${n}`, name: `${media}-${n}`, src: '', media, mediaMode: 'video' as const, second: 0, strength: 1,
      ...(media !== 'image' ? { trimStart: 0, trimEnd: media === 'video' ? 15 : 3 } : {}),
    })));
    const scene = { ...base, scripted: true as const, scriptShots: [
      { id: 'opening', at: 0, action: 'The performers wait.', characters: cast.map(person => person.id) },
    ] };
    const prepare = () => movieDirectorTake({ ...film, cast }, scene, [scene], refs, mods, 5);
    if (fixture.accepted) {
      const prepared = prepare()!;
      assert.deepEqual(prepared.refmodKinds, fixture.bundles, fixture.case);
      assert.equal(prepared.media.length, fixture.media.reduce((a, b) => a + b), fixture.case);
    } else assert.throws(prepare, /RefMod/, fixture.case);
  }
});

test('each Ben, Elena and Testa stack contributes one video member only when its identity is present', () => {
  const names = ['Ben', 'Elena', 'Testa'];
  const cast = names.map(name => ({ id: name.toLowerCase(), name, refmods: [`fixture-${name.toLowerCase()}`] }));
  const refmods = cast.map(person => ({ name: person.refmods[0], kinds: ['video'], strength: 1, description: '' }));
  const media = cast.map(person => ({ path: `/fixture/${person.id}.wav`, media: 'audio' as const, characterId: person.id }));
  for (const active of [['Ben'], ['Elena'], ['Ben', 'Elena'], names]) {
    const base = { ...addScene(newMovie('stack-identity', 'Conversation'), 5), media, cast, refmods };
    const speakers = cast.filter(person => active.includes(person.name)).reverse();
    const lines = speakers.map(person => ({ id: `line-${person.id}`, characterId: person.id, speaker: person.name,
      line: `Bonjour de ${person.name}.`, language: 'French', locked: true as const }));
    const film = setSceneInputs(reviseItem(base, 'seg-1', { scripted: true, text: 'They greet each other.', dialogue: lines }), 'seg-1', {
      refs: media.filter(file => speakers.some(person => person.id === file.characterId)).map(file => ({
        ...file, characterId: undefined, mediaMode: 'video', second: 0, strength: 1, trimStart: 0, trimEnd: 3,
      })).map(({ characterId: _owner, ...ref }) => ref),
    });
    const result = prepare(film);
    assert.ok('handoff' in result, JSON.stringify(result));
    const take = result.handoff.directorTakes![0]!;
    assert.deepEqual(take.refmods.map(row => row.name), active.map(name => `fixture-${name.toLowerCase()}`));
    assert.deepEqual(take.refmodKinds, active.map(() => ['video']));
    assert.equal(take.media.length, active.length, 'only standalone voice files occupy timeline lanes');
    assert.ok(take.media.every(ref => ref.type === 'audio'));
    for (const [subject, name] of active.entries()) {
      assert.match(take.prompt, new RegExp(`<Subject ${subject+1}> is ${name}, with the appearance in <RefMod ${subject+1}>`));
      assert.ok(take.prompt.includes(`<Subject ${subject+1}> (S${active.length-subject}) says`));
    }
    for (const line of lines) assert.equal(take.prompt.split(line.line).length - 1, 1);
    for (const name of names.filter(name => !active.includes(name))) assert.ok(!take.prompt.includes(name));
  }
});

const plannedV4 = () => applyPlan({
  ...newMovie('fixture-v4', 'Coastal comedy'), cast: v4Cast,
  media: v4Media.map(file => file.media === 'audio' ? { ...file, sourceDuration: file.characterId === 'a' ? 5 : 6.45 } : file),
  identityRefmods: v4Cast.map(person => ({ name: person.refmods[0], kinds: ['video'], strength: 1, description: '' })),
}, { lore: 'A day on the coast.', segments: v4.map(scene => ({
  ...scene, continuous: false, inputs: scene.inputs.map(input => ({
    media: v4Media[Number(input.media.slice(1)) - 1].path, role: 'reference' as const,
  })),
})) });

test('automatic Forge rejects field mistakes reported in V4 before approval', () => {
  const film = plannedV4();
  const invalid = [
    { scene: 7, edit: (text: string) => '```\n' + text + '\n```', error: /formatting/ },
    { scene: 7, edit: (text: string) => text.replace('00:01.375', '00:09.000'), error: /internal shot times/ },
    { scene: 7, edit: (text: string) => text.replace('<Subject 2> (S1) says', 'Beryl says'), error: /spoken line/ },
    { scene: 9, edit: (text: string) => text.replace('<Picture 2>', '<Reference 1>'), error: /binding/ },
    { scene: 10, edit: (text: string) => text.replace('<Subject 3> is', '<Subject 2> is'), error: /binding/ },
    { scene: 11, edit: (text: string) => text.replace('A visual comedy with tight timing.', 'Réplique b numéro 12.'), error: /outside/ },
    { scene: 11, edit: (text: string) => text.replace('Natural ambience', 'A shout from (S99). Natural ambience'), error: /speech ID/ },
  ];
  for (const { scene, edit, error } of invalid) {
    const bound = boundContext(film, `seg-${scene + 1}`)!;
    const prompt = v4ForgeText(scene);
    assert.doesNotThrow(() => validateBoundPrompt(prompt, bound.take, bound.seconds));
    assert.throws(() => validateBoundPrompt(edit(prompt), bound.take, bound.seconds), error);
  }
  assert.throws(() => directorInputs(film, { ...film.items.find(i => i.id === 'seg-10')!, activeCast: ['a'] }), /conflicts/);
  const scene = film.items.find(i => i.id === 'seg-12')!;
  const ownedSetting = { ...film, media: film.media!.map(file => file.path === '/fixture/cabana.png' ? { ...file, characterId: 'b' } : file) };
  assert.throws(() => directorInputs(ownedSetting, scene), /setting reference/);
  const missing = { ...film, media: film.media!.filter(file => file.path !== '/fixture/b.wav') };
  assert.throws(() => directorInputs(missing, scene), /one voice tile for Beryl/);
  const ambiguous = { ...film, media: [...film.media!, { path: '/fixture/other.wav', media: 'audio' as const, characterId: 'b' }] };
  assert.throws(() => directorInputs(ambiguous, scene), /one voice tile for Beryl/);
});

test('REF2VA style preamble is compatible with locked takes and preserved verbatim in Studio', () => {
  for (const index of [1, 7]) { // one and two internal shots, both with dialogue and setting
    const film = plannedV4();
    const scene = film.items.find(i => i.id === `seg-${index + 1}`)!;
    const bound = boundContext(film, scene.id)!;
    const original = v4ForgeText(index);
    const prompt = original.replace('detailed_description:\n', 'detailed_description:\nNatural midday light, crisp tropical colours. Cinematic live action.\n\n');
    assert.doesNotThrow(() => validateBoundPrompt(original, bound.take, bound.seconds));
    assert.doesNotThrow(() => validateBoundPrompt(prompt, bound.take, bound.seconds));
    const line = prompt.match(/<Subject \d+> \(S\d+\)[^<>\n]*?<d>[^<>]*<\/d>/)![0];
    const moved = prompt.replace(line, '').replace('[Shot 1]', `${line}\n[Shot 1]`);
    assert.throws(() => validateBoundPrompt(moved, bound.take, bound.seconds), /dialogue or a speech ID before/);
    assert.throws(() => validateBoundPrompt(prompt.replace('[Shot 1]', '[Shot 2]'), bound.take, bound.seconds), /internal shot times/);
    assert.throws(() => validateBoundPrompt(prompt.replace('Cinematic live action.', '<Picture 99> is a scene reference.'), bound.take, bound.seconds), /unknown or inactive Director alias/);
    if (index === 7) {
      assert.throws(() => validateBoundPrompt(prompt.replace('At 00:01.375, ', ''), bound.take, bound.seconds), /internal shot times/);
      assert.throws(() => validateBoundPrompt(prompt.replace('00:01.375', '00:09.000'), bound.take, bound.seconds), /internal shot times/);
    }
    const approved = reviseItem(film, scene.id, { text: prompt, draft: scene.text, forged: true, forgedFrom: directorSeal(bound.basis, prompt) });
    const handoff = shotHandoff(approved, scene.id, model, false, path => path);
    assert.ok('handoff' in handoff, JSON.stringify(handoff));
    assert.equal(handoff.handoff.positive, prompt);
    assert.equal(handoff.handoff.directorTakes![0]!.prompt, prompt);
    assert.equal(handoff.handoff.run, false);
  }
});

test('REF2VA style does not weaken authored cut times or move dialogue between shots', () => {
  const film = make(), original = film.items.find(i => i.id === 'seg-1')!;
  const changed = reviseItem(film, original.id, {
    scriptShots: [
      { id: 'wide', at: 0, action: 'Mara approaches the station.', characters: ['mara'] },
      { id: 'close', at: 1.375, action: 'The camera finds Théo.', characters: ['theo'] },
    ],
    dialogue: [
      { ...original.dialogue![0], shotId: 'wide' },
      { ...original.dialogue![1], shotId: 'close' },
    ],
  });
  const result = prepare(changed);
  assert.ok('handoff' in result, JSON.stringify(result));
  const take = result.handoff.directorTakes![0]!;
  const prompt = take.prompt.replace('detailed_description:\n', 'detailed_description:\nSoft cinematic lighting.\n\n');
  assert.doesNotThrow(() => validateBoundPrompt(prompt, take, 5));
  assert.throws(() => validateBoundPrompt(prompt.replace('00:01.375', '00:02.375'), take, 5), /locked internal shot time/);
  const line = prompt.match(/<Subject 1> \(S1\)[^<>\n]*?<d>[^<>]*<\/d>/)![0];
  const moved = prompt.replace(line, '').replace('[Shot 2] At 00:01.375,', '[Shot 2] At 00:01.375, ' + line);
  assert.throws(() => validateBoundPrompt(moved, take, 5), /locked internal shot time or moved its dialogue/);
});

test('different plan choices control speech, shared seams and invalidation independently of the cast order', () => {
  let film = plannedV4();
  const a = film.items.find(i => i.id === 'seg-9')!;
  const b = film.items.find(i => i.id === 'seg-12')!;
  for (const [scene, index] of [[a, 8], [b, 11]] as const) {
    const prompt = v4ForgeText(index), bound = boundContext(film, scene.id)!;
    film = reviseItem(film, scene.id, { text: prompt, draft: scene.text, forged: true, forgedFrom: directorSeal(bound.basis, prompt) });
  }
  assert.ok(boundReady(film, film.items.find(i => i.id === a.id)!));
  assert.ok(boundReady(film, film.items.find(i => i.id === b.id)!));
  const noSpeech = reviseItem(film, b.id, { dialogue: [] });
  assert.equal(boundContext(noSpeech, b.id)?.take.media.filter(row => row.type === 'audio').length, 0);
  assert.ok(boundReady(noSpeech, noSpeech.items.find(i => i.id === a.id)!));
  assert.equal(boundReady(noSpeech, noSpeech.items.find(i => i.id === b.id)!), false);
  const joined = reviseItem(plannedV4(), 'seg-6', { continuous: true });
  const first = boundContext(joined, 'seg-5')!, second = boundContext(joined, 'seg-6')!;
  assert.deepEqual(first.take.media, second.take.media);
  assert.match(first.take.prompt, /<Subject 1> \(S1\).*<d>/);
  assert.match(second.take.prompt, /<Subject 2> \(S1\).*<d>/);
  assert.deepEqual(second.take.refmods.map(mod => mod.name), ['identity-a', 'identity-b']);
});


test('Forge authors the H3 body while deterministic definitions bind each local lane', () => {
  const film = plannedV4(), scene = film.items.find(i => i.id === 'seg-8')!;
  const bound = boundContext(film, scene.id)!;
  const canonical = bound.take.prompt.split('\n\nsummary:')[0];
  const native = v4ForgeText(7).replace(/^subject_definitions:[\s\S]*?(?=^summary:)/m,
    'subject_definitions:\nBeryl has the sunglasses and Aster looks on. The pool is visible.\n\n')
    .replace('detailed_description:\n', 'detailed_description:\nGlossy tropical sunshine, crisp shadows.\n\n')
    .replace('<Subject 2> (S1) says in their own voice:', '<Subject 2>, grinning (S1), asks brightly, drawing her delivery from <Audio 1>:')
    .replace('</d>', '</d> <Subject 2> closes her lips. Other visible characters listen silently with closed lips.')
    .replace('Keep the referenced character identities and setting.', 'Keep the referenced character identities and setting; <Subject 2> (S1) has a bright delivery.');
  const prepared = prepareBoundPrompt(native, bound.take, bound.seconds);
  assert.equal(prepared.slice(prepared.indexOf('summary:')), native.slice(native.indexOf('summary:')));
  assert.equal(prepared.split('\n\nsummary:')[0], canonical);
  assert.match(prepared, /<Audio 1> lends its timbre to <Subject 2>\./);
  assert.doesNotMatch(canonical, /\bS\d+\b/);
  assert.match(canonical, /<Subject 4> is the setting shown in <Picture 3>/);
  assert.doesNotThrow(() => validateBoundPrompt(prepared, bound.take, bound.seconds));
  assert.equal(prepareBoundPrompt(prepared, bound.take, bound.seconds), prepared);
  assert.deepEqual(directorBindings(bound.take).find(row => row.alias === '<Audio 1>'), {
    alias: '<Audio 1>', subject: '<Subject 2>', identity: 'Beryl', role: 'voice',
  });
  assert.deepEqual(directorBindings(bound.take).find(row => row.alias === '<Picture 3>'), {
    alias: '<Picture 3>', subject: '<Subject 4>', role: 'setting',
  });
  const approved = reviseItem(film, scene.id, { text: prepared, draft: scene.text, forged: true, forgedFrom: directorSeal(bound.basis, prepared) });
  const handoff = shotHandoff(approved, scene.id, model, false, path => path);
  assert.ok('handoff' in handoff, JSON.stringify(handoff));
  assert.equal(handoff.handoff.positive, prepared);
  assert.equal(handoff.handoff.directorTakes![0]!.prompt, prepared);
});

test('reject explicit contradictory associations and unknown aliases even when definitions are to be replaced', () => {
  const film = plannedV4(), bound = boundContext(film, 'seg-8')!;
  const original = v4ForgeText(7);
  for (const [statement, expects] of [
    ['<Subject 1> is Beryl, elegant and composed.', /contradictory.*identity binding/],
    ['<Subject 1> has the face from <Picture 2>.', /contradictory.*reference binding/],
    ['<Audio 1> lends its voice to <Subject 1>.', /contradictory.*reference binding/],
    ['<Audio 1> lends its voice to Aster.', /contradictory.*reference binding/],
    ['<Subject 1> is <Subject 2>.', /contradictory.*identity binding/],
    ['<RefMod 2> is the identity reference for <Subject 1>.', /contradictory.*reference binding/],
    ['<Subject 2> uses the identity from <Picture 3>.', /contradictory.*reference binding/],
    ['Picture 99 supplies a landscape.', /unknown or inactive Director alias/],
    ['<Video 1> plays in the background.', /unknown or inactive Director alias/],
    ['The sound of S99 is heard.', /unknown speech ID/],
    ['<Subject 1> (S1) is heard.', /contradictory Subject and speech ID/],
  ] as const) {
    assert.throws(() => prepareBoundPrompt(original.replace('A visual comedy with tight timing.', statement), bound.take, bound.seconds), expects);
  }
  assert.doesNotThrow(() => prepareBoundPrompt(original.replace('A visual comedy with tight timing.',
    '<Subject 1> and <Subject 2> stand together beside <Subject 4>, with water visible in <Picture 3>.'), bound.take, bound.seconds));
  assert.throws(() => prepareBoundPrompt(original.replace('<Audio 1> lends its timbre to <Subject 2>', '<Audio 1> lends its timbre to <Subject 1>'), bound.take, bound.seconds), /contradictory/);
  assert.throws(() => prepareBoundPrompt(original.replace('<Subject 2> (S1)', '<Subject 2> (S2)'), bound.take, bound.seconds), /speech ID/);
  assert.throws(() => prepareBoundPrompt(original.replace('Réplique b numéro 8.', 'Rewritten words.'), bound.take, bound.seconds), /spoken line/);
});


test('dialogue delivery can cite its own audio reference but not another speaker’s', () => {
  const film = plannedV4(), bound = boundContext(film, 'seg-2')!;
  const original = v4ForgeText(1);
  const native = original.replace('<Subject 1> (S1) says in their own voice:', '<Subject 1> (S1) says with delivery drawn from <Audio 1>:');
  assert.doesNotThrow(() => prepareBoundPrompt(native, bound.take, bound.seconds));
  assert.throws(() => prepareBoundPrompt(native.replace('delivery drawn from <Audio 1>', 'delivery drawn from <Audio 2>'), bound.take, bound.seconds), /contradictory.*voice binding/);
});

test('short incidental words are not mistaken for duplicated speech; explicit repeats still fail', () => {
  const film = make();
  const result = prepare(film);
  assert.ok('handoff' in result, JSON.stringify(result));
  const take = result.handoff.directorTakes![0]!;
  assert.doesNotThrow(() => validateBoundPrompt(take.prompt.replace('Natural ambience', 'A written sign says oui. Natural ambience'), take, 5));
  assert.throws(() => validateBoundPrompt(take.prompt.replace('Natural ambience', 'Théo says: "Oui." Natural ambience'), take, 5), /outside/);
});


test('bound picker labels are resolved from permanent tiles all the way to Studio', () => {
  const film = plannedV4(), scene = film.items.find(i => i.id === 'seg-2')!;
  const old = scene.inputs!.refs!;
  const stale = setSceneInputs(film, scene.id, { ...scene.inputs, refs: old.map(ref =>
    ref.path.endsWith('villa.png') ? { ...ref, label: 'character-3', who: [3], whoAxis: 'y', boxes: [{ n: 3, box: [0,0,1,1] }] }
      : ref.path.endsWith('/a.png') ? { ...ref, label: 'place', who: [2], boxes: [{ n: 2, box: [0,0,1,1] }] } : ref) });
  const bound = boundContext(stale, scene.id)!;
  const local = directorInputs(stale, stale.items.find(i => i.id === scene.id)!);
  const a = local.scene.inputs!.refs!.find(ref => ref.path.endsWith('/a.png'))!;
  const villa = local.scene.inputs!.refs!.find(ref => ref.path.endsWith('villa.png'))!;
  assert.equal(a.label, 'character-1');
  assert.equal(villa.label, 'place');
  for (const ref of [a, villa]) {
    assert.equal(ref.who, undefined);
    assert.equal(ref.boxes, undefined);
    assert.equal(ref.whoAxis, undefined);
  }
  assert.match(bound.take.prompt, /<Subject 4> is the setting shown in <Picture 3>/);
  const approvedPrompt = prepareBoundPrompt(v4ForgeText(1), bound.take, bound.seconds);
  const approved = reviseItem(stale, scene.id, { text: approvedPrompt, draft: scene.text, forged: true, forgedFrom: directorSeal(bound.basis, approvedPrompt) });
  const handoff = shotHandoff(approved, scene.id, model, false, path => path);
  assert.ok('handoff' in handoff, JSON.stringify(handoff));
  assert.deepEqual(handoff.handoff.videoRefs!.map(({ path, label, who, boxes }) => ({ path, label, who, boxes })),
    bound.refs!.map(({ path, label, who, boxes }) => ({ path, label, who, boxes })));
  assert.equal(handoff.handoff.positive, approvedPrompt);
  assert.equal(stale.items.find(i => i.id === scene.id)!.inputs!.refs!.find(ref => ref.path.endsWith('villa.png'))!.label, 'character-3');
  const conflict = { ...film, media: film.media!.map(file => file.path.endsWith('villa.png') ? { ...file, label: 'character-3' } : file) };
  assert.throws(() => boundContext(conflict, scene.id), /permanent identity/);
  const auto = { ...stale, media: stale.media!.map(file => file.path.endsWith('villa.png') ? { ...file, label: undefined } : file) };
  assert.equal(boundContext(auto, scene.id)!.refs!.find(ref => ref.path.endsWith('villa.png'))!.label, 'place');
});

test('visible speakers close their lips after each exact clause, without repeated action or voice-over lips', () => {
  const film = plannedV4(), bound = boundContext(film, 'seg-2')!;
  const native = v4ForgeText(1).replace('</d>', '</d> After the line, <Subject 1> keeps their lips gently closed.');
  const prepared = prepareBoundPrompt(native, bound.take, bound.seconds);
  assert.match(prepared, /<d>\[French\] Réplique a numéro 2\.<\/d> After the line, <Subject 1> keeps their lips gently closed\./);
  assert.match(prepared, /<d>\[French\] Réplique b numéro 2\.<\/d> <Subject 2> closes their lips and listens silently\./);
  assert.equal(prepared.match(/closes their lips and listens silently/g)?.length, 1);
  assert.equal(prepared.match(/other visible characters listen silently with closed lips/g)?.length, 1);
  assert.equal(prepareBoundPrompt(prepared, bound.take, bound.seconds), prepared);
  assert.equal(prepared.match(/<d>/g)?.length, 2);
  assert.doesNotThrow(() => validateBoundPrompt(prepared, bound.take, bound.seconds));
  const narration = reviseItem(film, 'seg-1', { dialogue: [{ speaker: 'Narrator', line: 'A new day begins.', voiceover: true }] });
  const narrated = boundContext(narration, 'seg-1')!;
  const narrationPrompt = prepareBoundPrompt(narrated.take.prompt, narrated.take, narrated.seconds);
  assert.match(narrationPrompt, /Voice-over \(S1\).*<d>\[English\] A new day begins\.<\/d>/);
  assert.doesNotMatch(narrationPrompt, /closes their lips/);
});


test('invented quoted dialogue outside native speech tags is refused, while signs and titles remain valid', () => {
  const film = plannedV4(), bound = boundContext(film, 'seg-2')!;
  const rename = (text: string) => text.replaceAll('Aster', 'Dr Stupalacci').replaceAll('Beryl', 'Elena');
  const take = { ...bound.take, prompt: rename(bound.take.prompt) };
  const native = rename(v4ForgeText(1));
  for (const speech of ['Elena says aloud: "I am happy."', 'Dr Stupalacci whispers: “Buy it now.”',
    '<Subject 2> answers: "New words."', 'The narrator says: "Buy it now."']) {
    assert.throws(() => prepareBoundPrompt(native.replace('Natural ambience and action sounds.', speech), take, bound.seconds), /spoken quotation outside/);
  }
  for (const prop of ['A sign says: "Welcome to the resort."', 'Elena holds a brochure titled "Holiday Hotline".',
    'The shop window displays the brand name "Elena".', 'Elena points to a billboard that says "I am happy."']) {
    assert.doesNotThrow(() => prepareBoundPrompt(native.replace('A visual comedy with tight timing.', prop), take, bound.seconds));
  }
});

test('one visible speaker’s closure cannot be supplied by a different named person', () => {
  const film = plannedV4(), bound = boundContext(film, 'seg-2')!;
  const rename = (text: string) => text.replaceAll('Aster', 'Dr Stupalacci').replaceAll('Beryl', 'Elena');
  const take = { ...bound.take, prompt: rename(bound.take.prompt) };
  const native = rename(v4ForgeText(1));
  for (const other of ['Ben closes his lips.', 'Dr Stupalacci closes his lips.', 'Stupalacci keeps his lips gently closed.']) {
    const prepared = prepareBoundPrompt(native.replace('Réplique b numéro 2.</d>', 'Réplique b numéro 2.</d> ' + other), take, bound.seconds);
    assert.ok(prepared.includes('Réplique b numéro 2.</d> <Subject 2> closes their lips and listens silently. ' + other));
    assert.equal(prepareBoundPrompt(prepared, take, bound.seconds), prepared);
  }
  const correct = prepareBoundPrompt(native.replace('Réplique b numéro 2.</d>', 'Réplique b numéro 2.</d> Elena closes her lips.'), take, bound.seconds);
  assert.ok(correct.includes('Réplique b numéro 2.</d> Elena closes her lips.'));
  assert.ok(!correct.includes('<Subject 2> closes their lips and listens silently.'));
});

test('silent on-screen cast and voice-over need closed lips, but empty aerials do not', () => {
  const film = plannedV4();
  const silent = reviseItem(film, 'seg-2', { dialogue: [] });
  const bound = boundContext(silent, 'seg-2')!;
  const prepared = prepareBoundPrompt(bound.take.prompt, bound.take, bound.seconds);
  assert.match(prepared, /\[Shot 1\] Visible characters remain silent, with lips gently closed\./);
  assert.equal(prepareBoundPrompt(prepared, bound.take, bound.seconds), prepared);
  const voiced = reviseItem(silent, 'seg-2', { dialogue: [{ speaker: 'Narrator', line: 'Morning at the resort.', voiceover: true }] });
  const voice = boundContext(voiced, 'seg-2')!;
  const voicedPrompt = prepareBoundPrompt(voice.take.prompt, voice.take, voice.seconds);
  assert.match(voicedPrompt, /Visible characters remain silent, with lips gently closed\./);
  assert.match(voicedPrompt, /Voice-over \(S1\).*<d>/);
  assert.doesNotMatch(voicedPrompt, /Voice-over closes/);
  const aerial = boundContext(film, 'seg-1')!;
  assert.doesNotMatch(prepareBoundPrompt(aerial.take.prompt, aerial.take, aerial.seconds), /lips gently closed/);
});


test('native H3 spoken tags tolerate descriptive attributions, audio before or after S, names, newlines and repeated speakers', () => {
  const film = make(), original = film.items.find(item => item.id === 'seg-1')!;
  const extended = reviseItem(film, original.id, { dialogue: [
    ...original.dialogue!, { ...original.dialogue![0], id: 'm2', line: 'Encore une fois.' },
    { ...original.dialogue![0], id: 'm3', line: 'Et voilà.' },
  ] });
  const result = prepare(extended);
  assert.ok('handoff' in result, JSON.stringify(result));
  const take = result.handoff.directorTakes![0]!;
  take.prompt = take.prompt.replaceAll('Mara', 'Dr Stupalacci').replaceAll('Théo', 'Elena');
  const native = take.prompt
    .replace('<Subject 1> (S1) says in their own voice:', 'Dr. Stupalacci turns to the camera, beaming with salesman enthusiasm, borrowing the delivery of <Audio 1> (S1). He says:')
    .replace('<Subject 2> (S2) says in their own voice:', 'Elena, with a dry little smile, (S2) uses <Audio 2> and responds:\n')
    .replace('<Subject 1> (S1) says in their own voice:', 'Dr. Stupalacci adds:')
    .replace('<Subject 1> (S1) says in their own voice:', 'Then, with a tiny smile, continues:');
  assert.doesNotThrow(() => validateBoundPrompt(native, take, 5));
  const prepared = prepareBoundPrompt(native, take, 5);
  assert.deepEqual(directorSpeech(prepared, take.prompt), directorSpeech(take.prompt));
  assert.equal(prepareBoundPrompt(prepared, take, 5), prepared);
  assert.equal(prepared.match(/closes their lips and listens silently/g)?.length, 4);
  assert.throws(() => prepareBoundPrompt(native.replace('<Audio 1> (S1)', '<Audio 2> (S1)'), take, 5), /contradictory.*voice binding/);
  assert.throws(() => prepareBoundPrompt(native.replace('Dr. Stupalacci adds:', 'Elena adds:'), take, 5), /approved Subject/);
  assert.throws(() => prepareBoundPrompt(native.replace('(S2)', '(S1, S2)'), take, 5), /ambiguous or simultaneous/);
  assert.throws(() => prepareBoundPrompt(native.replace('Dr. Stupalacci adds:', 'Back to the doorway:'), take, 5), /ambiguous repeated/);
  assert.throws(() => prepareBoundPrompt(native.replace('Encore une fois.', 'Autres mots.'), take, 5), /spoken line/);
});


test('a direct S marker must not contradict a different explicitly speaking Subject', () => {
  const film = plannedV4(), bound = boundContext(film, 'seg-8')!;
  const original = v4ForgeText(7);
  for (const phrase of ['<Subject 1> says to <Subject 2> (S1):', '<Subject 1> says while <Subject 2> (S1) listens:']) {
    assert.throws(() => prepareBoundPrompt(original.replace('<Subject 2> (S1) says in their own voice:', phrase), bound.take, bound.seconds),
      /contradictory explicit Subject and speech ID/);
  }
  for (const phrase of ['<Subject 2> (S1) says to <Subject 1>:', '<Subject 2> says while <Subject 1> listens (S1):']) {
    assert.doesNotThrow(() => prepareBoundPrompt(original.replace('<Subject 2> (S1) says in their own voice:', phrase), bound.take, bound.seconds));
  }
});
