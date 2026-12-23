import test from 'node:test';
import assert from 'node:assert/strict';
import { builtinWizards, editGrid, lookDenoise, lookGroups, lookText, toggleLook, preferredChoice, strategyCfg, strategyPrompt, videoPrompt, quickVariant, videoSeconds, wizardVideoChoices, usesObject, validWizard, wizardCanvas, wizardChoices, wizardPrompt, wizardReady, type WizardModel } from '../src/lib/wizards.ts';

const replace = builtinWizards.find(w => w.id === 'replace')!;
const model = (name: string, family: string | null, category = 'diffusion_models'): WizardModel => ({ name, family, category, path: `/m/${name}` });

test('bundled Replace wizard is valid data: Qwen reference edit first, masked edit second on the same Qwen models before other families', () => {
  assert.ok(replace);
  assert.equal(replace.object, true);
  assert.deepEqual(replace.strategies[1].families.slice(0, 2), ['qwen-image-2.1', 'qwen-image-2.1-turbo']);
  assert.deepEqual(replace.strategies[0].objectFamilies, ['qwen-image-2.1', 'qwen-image-2.1-turbo']);
  // Owner decision: an object request on the masked method goes to the reference edit (a masked edit keeps the old object).
  assert.equal(replace.strategies[1].objectVia, 'reference');
  assert.equal(replace.strategies[1].objectPositive, undefined);
  // SAM masks of a masked one-click run grow 32 px and get a 4 px soft edge.
  assert.equal(replace.strategies[1].maskGrow, 32);
  assert.equal(replace.strategies[1].maskBlur, 4);
  assert.deepEqual(replace.strategies.map(s => s.id), ['reference', 'inpaint']);
  assert.deepEqual(replace.strategies[0].families, ['qwen-image-2.1', 'qwen-image-2.1-turbo']);
  assert.equal(replace.strategies[0].source, 'reference');
  assert.equal(replace.strategies[1].edit, 'inpaint');
  assert.equal(replace.strategies[1].needsMask, true);
  // A replacement redraws the masked area completely; the reference edit has no source strength.
  assert.equal(replace.strategies[1].denoise, 1);
  assert.equal(replace.strategies[0].denoise, undefined);
  // Measured: the full Qwen 2.1 model draws a masked replacement only at a raised CFG; Turbo and other families keep theirs.
  assert.equal(strategyCfg(replace.strategies[1], 'qwen-image-2.1'), 4);
  assert.equal(strategyCfg(replace.strategies[1], 'qwen-image-2.1-turbo'), undefined);
  assert.equal(strategyCfg(replace.strategies[1], 'sdxl'), undefined);
  assert.equal(strategyCfg(replace.strategies[0], 'qwen-image-2.1'), undefined);
  assert.equal(strategyCfg(replace.strategies[1], null), undefined);
});

test('descriptor validation refuses unknown families and mismatched pipeline/source/mask combinations', () => {
  const base = structuredClone(replace);
  assert.equal(validWizard(base), true);
  const broken = (patch: (w: typeof base) => void) => { const w = structuredClone(replace); patch(w); return validWizard(w); };
  assert.equal(broken(w => { w.strategies[0].families = ['not-a-family']; }), false);
  assert.equal(broken(w => { w.strategies[0].pipeline = 'i2i'; }), false);
  assert.equal(broken(w => { w.strategies[1].pipeline = 't2i'; }), false);
  assert.equal(broken(w => { w.strategies[1].needsMask = false; }), false);
  assert.equal(broken(w => { w.strategies[1].denoise = 0; }), false);
  assert.equal(broken(w => { w.strategies[1].denoise = 1.5; }), false);
  assert.equal(broken(w => { w.strategies[0].denoise = 1; }), false); // a reference edit has no picture to redraw
  assert.equal(broken(w => { w.strategies[1].id = 'reference'; }), false);
  assert.equal(broken(w => { w.library = ' '; }), false);
  assert.equal(broken(w => { delete w.strategies[0].objectFamilies; }), false); // an object template needs families that take references
  assert.equal(broken(w => { w.strategies[0].objectFamilies = ['sdxl']; }), false); // SDXL has no image 1/image 2 reference encoder
  assert.equal(broken(w => { w.strategies[1].objectVia = 'nowhere'; }), false);
  assert.equal(broken(w => { w.strategies[1].objectVia = 'inpaint'; }), false);
  assert.equal(broken(w => { delete w.strategies[0].objectPositive; delete w.strategies[0].objectFamilies; }), false); // the target needs an object template
  assert.equal(broken(w => { w.strategies[1].maskGrow = -1; }), false);
  assert.equal(broken(w => { w.strategies[1].maskBlur = 32; }), false);
  assert.equal(broken(w => { w.strategies[0].maskGrow = 8; }), false); // no mask on a reference edit
  assert.equal(broken(w => { w.strategies[0].objectFamilies = ['krea-2']; }), false); // not among the strategy's families
  assert.equal(broken(w => { w.strategies[1].cfg = { 'krea-2': 4 }; }), false); // CFG only for the strategy's own families
  assert.equal(broken(w => { w.strategies[1].cfg = { 'qwen-image-2.1': 0 }; }), false);
  assert.equal(broken(w => { w.strategies[1].cfg = { 'qwen-image-2.1': 31 }; }), false);
  assert.equal(broken(w => { w.strategies[1].cfg = {}; }), false);
  assert.equal(broken(w => { w.strategies[1].cfg = { 'qwen-image-2.1': 2.5, sdxl: 7 }; }), true);
});

test('choices list only installed models of declared families, in family order; unknown and LoRA files never count', () => {
  const models = [model('zz-sdxl.safetensors', 'sdxl', 'checkpoints'), model('turbo.safetensors', 'qwen-image-2.1-turbo'), model('base.safetensors', 'qwen-image-2.1'),
    model('mystery.safetensors', null), model('qwen-lora.safetensors', 'qwen-image-2.1', 'loras'), model('flux2.safetensors', 'flux2')];
  const choices = wizardChoices(replace, models);
  assert.deepEqual(choices[0].models.map(m => m.name), ['base.safetensors', 'turbo.safetensors']);
  assert.deepEqual(choices[1].models.map(m => m.name), ['base.safetensors', 'turbo.safetensors', 'flux2.safetensors', 'zz-sdxl.safetensors']);
  assert.equal(preferredChoice(choices)?.strategy.id, 'reference');
  assert.equal(preferredChoice(wizardChoices(replace, [model('flux2.safetensors', 'flux2')]))?.strategy.id, 'inpaint');
  assert.equal(preferredChoice(wizardChoices(replace, [model('mystery.safetensors', null)])), undefined);
});

test('prompt templates fill trimmed single-line fields; readiness requires every used field', () => {
  const [reference, inpaint] = replace.strategies;
  assert.equal(wizardPrompt(reference.positive, { target: '  the red\ncar ', replacement: 'a blue bicycle' }),
    'Replace the red car with a blue bicycle. Keep everything else in the picture unchanged.');
  assert.equal(wizardPrompt(inpaint.positive, { target: 'ignored', replacement: ' a cat ' }), 'a cat');
  assert.equal(wizardReady(reference, { replacement: 'x' }), false);
  assert.equal(wizardReady(inpaint, { replacement: 'x' }), true);
  assert.equal(wizardReady(inpaint, { replacement: '  ' }), false);
});

test('reference-edit canvas keeps the picture aspect at the family pixel budget on the Qwen 32-pixel grid', () => {
  const wide = wizardCanvas('qwen-image-2.1-turbo', { width: 1920, height: 1080 })!;
  assert.equal(wide.width % 32, 0); assert.equal(wide.height % 32, 0);
  assert.ok(Math.abs(wide.width / wide.height - 16 / 9) < 0.05, JSON.stringify(wide));
  assert.ok(Math.abs(wide.width * wide.height - 1024 * 1024) / (1024 * 1024) < 0.08, JSON.stringify(wide));
  assert.deepEqual(wizardCanvas('qwen-image-2.1-turbo', { width: 800, height: 800 }), { width: 1024, height: 1024 });
  assert.equal(wizardCanvas('qwen-image-2.1', { width: 0, height: 10 }), undefined);
  assert.equal(wizardCanvas('no-such-family', { width: 10, height: 10 }), undefined);
});

test('the object picture is used only by models whose encoder takes references, with image 1 = picture to change and image 2 = object', () => {
  const [reference, inpaint] = replace.strategies;
  assert.equal(usesObject(reference, 'qwen-image-2.1-turbo', true), true);
  assert.equal(usesObject(reference, 'qwen-image-2.1-turbo', false), false);
  assert.equal(usesObject(inpaint, 'qwen-image-2.1', true), false); // the masked edit itself never reads the object picture: it routes to the reference edit
  assert.equal(usesObject(inpaint, 'sdxl', true), false);
  assert.equal(strategyPrompt(reference, { target: 'the red car' }, true),
    'Replace the red car in image 1 with the main object from image 2. Keep everything else in image 1 unchanged and match its lighting and perspective.');
  assert.equal(strategyPrompt(reference, { target: 'the red car', replacement: 'the dog' }, true).includes('with the dog from image 2'), true);
  assert.equal(wizardReady(reference, { target: 'the red car' }, true), true); // replacement has a fallback with an object picture
  assert.equal(wizardReady(reference, { target: 'the red car' }, false), false);
  assert.equal(strategyPrompt(inpaint, { replacement: 'a cat' }, false), 'a cat');
});

test('inpaint grid mirrors Generate: Qwen with references 32, otherwise the family grid', () => {
  assert.equal(editGrid('qwen-image-2.1', true), 32);
  assert.equal(editGrid('qwen-image-2.1', false), 16);
  assert.equal(editGrid('sdxl', true), 64);
  assert.equal(editGrid('unknown', false), 16);
});

test('Replace offers both measured video methods (owner decision): LTX edit at guide 0.2, H3 re-animate', () => {
  const [edit, reanimate] = replace.video!;
  assert.deepEqual([edit.id, edit.pipeline, edit.families, edit.sourceStrength, edit.maxSeconds], ['edit', 'v2v', ['ltx-2'], 0.2, 5]);
  assert.deepEqual([reanimate.id, reanimate.pipeline, reanimate.families, reanimate.sourceStrength], ['reanimate', 'i2v', ['minimax-h3'], undefined]);
  assert.equal(videoPrompt(edit, { target: 'the book', replacement: 'a cat' }), 'The same shot as the source video, with a cat instead of the book. Keep the camera, the motion and everything else unchanged.');
  assert.match(videoPrompt(reanimate, {}), /^The new object from the first frame stays in the scene/);
  const broken = (patch: (v: NonNullable<typeof replace.video>) => void) => { const w = structuredClone(replace); patch(w.video!); return validWizard(w); };
  assert.equal(broken(v => { delete v[0].sourceStrength; }), false); // v2v needs its guide strength
  assert.equal(broken(v => { v[1].sourceStrength = 0.5; }), false); // i2v has no clip guide
  assert.equal(broken(v => { v[0].families = ['nope']; }), false);
  assert.equal(broken(v => { v[0].maxSeconds = 0; }), false);
  assert.equal(broken(v => { v[1].id = 'edit'; }), false);
  assert.equal(broken(v => { (v[0] as { pipeline: string }).pipeline = 't2v'; }), false);
  assert.deepEqual(wizardVideoChoices(replace.video!, [model('ltx.safetensors', 'ltx-2'), model('lora.safetensors', 'ltx-2', 'loras'), model('h3.safetensors', 'minimax-h3', 'unet')]).map(c => c.models.map(m => m.name)),
    [['ltx.safetensors'], ['h3.safetensors']]);
  assert.equal(videoSeconds(8, 5), 5);
  assert.equal(videoSeconds(3.27, 5), 3.2);
  assert.equal(videoSeconds(0.4, 5), 1);
  assert.equal(videoSeconds(0, 5), undefined);
});

test('video step defaults to the Turbo/int8 variant of its family, then by name', () => {
  const m = (name: string, family: string): WizardModel => ({ name, path: '/m/' + name, category: 'diffusion_models', family }) as WizardModel;
  const method = builtinWizards[0].video!.find(v => v.id === 'reanimate')!;
  const out = wizardVideoChoices([method], [m('a_full_bf16.safetensors', 'minimax-h3'), m('z_h3_turbo_int8.safetensors', 'minimax-h3'), m('b_fp16.safetensors', 'minimax-h3')]);
  assert.equal(out[0].models[0].name, 'z_h3_turbo_int8.safetensors');
  assert.deepEqual(out[0].models.slice(1).map(x => x.name), ['a_full_bf16.safetensors', 'b_fp16.safetensors']);
  assert.equal(quickVariant('turbonado.safetensors'), false);
  assert.equal(quickVariant('ltx-2.3_distilled.safetensors'), true);
});

const mood = builtinWizards.find(w => w.id === 'mood')!;
test('bundled Mood wizard: Qwen restyle first, a light redraw on other families as the fallback, and a look in every prompt', () => {
  assert.ok(mood);
  assert.deepEqual(mood.strategies.map(s => [s.id, s.pipeline, s.source, s.edit]), [['reference', 't2i', 'reference', undefined], ['resample', 'i2i', 'edit', 'resample']]);
  assert.equal(preferredChoice(wizardChoices(mood, [model('sdxl.safetensors', 'sdxl', 'checkpoints'), model('qwen.safetensors', 'qwen-image-2.1-turbo')]))?.strategy.id, 'reference');
  assert.equal(preferredChoice(wizardChoices(mood, [model('sdxl.safetensors', 'sdxl', 'checkpoints')]))?.strategy.id, 'resample');
  for (const group of lookGroups) assert.ok(mood.looks!.filter(l => l.group === group).length >= 8, group);
  // Changing the light must redraw less than changing the medium.
  const strongest = (g: string) => Math.max(...mood.looks!.filter(l => l.group === g).map(l => l.denoise)), weakest = (g: string) => Math.min(...mood.looks!.filter(l => l.group === g).map(l => l.denoise));
  assert.ok(strongest('light') < weakest('art'));
});

test('one or two looks fill the prompt; the subject is optional and a missing look blocks the hand-over', () => {
  const [reference, resample] = mood.strategies;
  assert.deepEqual(toggleLook([], 'noir'), ['noir']);
  assert.deepEqual(toggleLook(['noir'], 'horror'), ['noir', 'horror']);
  assert.deepEqual(toggleLook(['noir', 'horror'], 'anime'), ['noir', 'anime']);
  assert.deepEqual(toggleLook(['noir', 'horror'], 'noir'), ['horror']);
  assert.equal(wizardReady(reference, { look: lookText(mood, []) }), false);
  const ids = ['autumn', 'calligraphy'], look = lookText(mood, ids);
  assert.match(look, /^autumn mood.*, mixed with expressive brush calligraphy/);
  assert.equal(wizardReady(reference, { look }), true);
  assert.match(strategyPrompt(reference, { look }), /^Restyle the picture: autumn mood.* Keep the same people, faces, poses and objects recognisable/);
  assert.match(strategyPrompt(resample, { look, subject: 'an old lighthouse' }), /^an old lighthouse, autumn mood/);
  // A mix is redrawn as strongly as its stronger look; a reference edit has no strength at all.
  assert.equal(lookDenoise(mood, resample, ids), mood.looks!.find(l => l.id === 'calligraphy')!.denoise);
  assert.equal(lookDenoise(mood, reference, ids), undefined);
  // Krea 2 needs more than any look asks for (measured); other families keep the look's own strength.
  assert.equal(lookDenoise(mood, resample, ['noir'], 'krea-2'), 0.7);
  assert.equal(lookDenoise(mood, resample, ['noir'], 'sdxl'), 0.45);
  assert.equal(lookDenoise(mood, reference, ids, 'krea-2'), undefined);
  assert.equal(lookDenoise(replace, replace.strategies[1], []), 1);
});

test('look data is validated: unique ids, known groups, plain prompts, and looks exactly when the prompts use them', () => {
  const broken = (patch: (w: typeof mood) => void) => { const w = structuredClone(mood); patch(w); return validWizard(w); };
  assert.equal(broken(() => {}), true);
  assert.equal(broken(w => { w.looks![1].id = w.looks![0].id; }), false);
  assert.equal(broken(w => { (w.looks![0] as { group: string }).group = 'other'; }), false);
  assert.equal(broken(w => { w.looks![0].prompt = 'a {target}'; }), false);
  assert.equal(broken(w => { w.looks![0].denoise = 0; }), false);
  assert.equal(broken(w => { w.looks = []; }), false);
  assert.equal(broken(w => { delete w.looks; }), false);
  assert.equal(broken(w => { w.strategies[0].positive = 'no look here'; }), false);
  assert.equal(broken(w => { w.fields = ['look']; }), false); // the look comes from the picker, never from a text field
});
