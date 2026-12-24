import { expect, test } from 'vitest';
import type { LocalModel } from './models';
import { areRecipeProfiles, bindableFamilies, exportProfile, importProfile, profileInUse, profileIntent, profileRecipe, profileStamp, profileState, recipeSettings, recipeSlots, slotFiles, type RecipeProfile } from './recipeProfiles';

const file = (category: string, name: string, extra: Partial<LocalModel> = {}): LocalModel => ({ category, name, path: `/m/${category}/${name}`, size: 1, info: null, ...extra });
const profile: RecipeProfile = { version: 1, id: 'p-1', name: 'My mix', family: 'anima', model: { category: 'diffusion_models', name: 'sub/odd.safetensors' }, files: { textEncoders: 'te.safetensors', vaes: 'v.safetensors' }, settings: { steps: 12, cfg: 2, sampler: 'euler', scheduler: 'simple' } };
const models = [file('diffusion_models', 'sub/odd.safetensors'), file('text_encoders', 'te.safetensors'), file('vae', 'v.safetensors')];
const stamps = new Map<string, string | null>(models.map(m => [m.path, 'a']));

test('a profile binds only a recipe that loads from the file folder and never overrules a header', () => {
  const ids = (m: LocalModel) => bindableFamilies(m).map(f => f.id);
  const unknown = ids(models[0]);
  expect(unknown).toEqual(expect.arrayContaining(['anima', 'wan', 'yue2', 'sdxl', 'ace-step-1-5-turbo']));
  for (const id of ['sd15', 'sam3', 'ace-step', 'ace-step-1-0', 'ace-music-flash']) expect(unknown).not.toContain(id);
  expect(ids(file('checkpoints', 'x.safetensors'))).toEqual(expect.arrayContaining(['sdxl', 'yue2', 'sd15']));
  expect(ids(file('checkpoints', 'x.safetensors'))).not.toContain('anima');
  expect(ids(file('diffusion_models', 'x.gguf'))).not.toContain('yue2');
  expect(ids({ ...models[0], detectedFamily: 'krea-2' })).toEqual(['krea-2']);
  expect(ids({ ...models[0], detectedFamily: 'ace-step-1-5', familyEvidence: 'unresolved' })).toContain('ace-step-1-5-sft');
});

test('slots, matching files and starting values come from the recipe', () => {
  const slots = (id: string) => recipeSlots(profileRecipe(id, models[0])!);
  expect(slots('anima')).toEqual(['textEncoders', 'vaes']);
  expect(slots('flux')).toEqual(['textEncoders', 'textEncoders2', 'vaes']);
  expect(slots('ltx-2')).toEqual(['textEncoders', 'textProjections', 'vaes', 'audioVaes']);
  expect(slots('wan')).toEqual(['textEncoders', 'vaes', 'low']);
  expect(recipeSlots(profileRecipe('sdxl', file('checkpoints', 'x.safetensors'))!)).toEqual([]);
  const known = file('text_encoders', 'named.safetensors', { component: 'qwen3-0.6b' }), broken = file('text_encoders', 'cut.safetensors', { integrity: 'truncated' });
  expect(slotFiles(profileRecipe('anima', models[0])!, 'textEncoders', [...models, known, broken])).toEqual({ matching: ['named.safetensors'], others: ['te.safetensors'] });
  expect(recipeSettings(profileRecipe('anima', models[0])!)).toEqual({ steps: 30, cfg: 4, sampler: 'er_sde', scheduler: 'simple' });
  expect(recipeSettings(profileRecipe('ace-step-1-5-turbo', models[0])!)).toMatchObject({ steps: 8, cfg: 1 });
});

test('the evidence is bound to the exact files and the backend', () => {
  const now = profileStamp(profile, models, stamps)!, here = 'http://a';
  expect(profileState(profile, now, here)).toEqual({ state: 'configured', changed: false });
  const checked = { ...profile, checked: { files: now, endpoint: here } };
  expect(profileState(checked, now, here).state).toBe('checked');
  expect(profileState(checked, now, 'http://b')).toEqual({ state: 'configured', changed: false });
  const ran = { ...checked, ran: { files: now, at: 1 } };
  expect(profileState(ran, now, 'http://b').state).toBe('ran');
  // A replaced companion takes both back.
  const later = profileStamp(profile, models, new Map([...stamps, ['/m/vae/v.safetensors', 'b']]))!;
  expect(profileState(ran, later, here)).toEqual({ state: 'configured', changed: true });
  expect(profileStamp(profile, models.slice(0, 2), stamps)).toBeUndefined();
  expect(profileState(ran, undefined, here).state).toBe('missing');
});

test('a selection or an intent counts only with every file of the profile', () => {
  const selection = { family: 'anima', model: profile.model, files: { textEncoders: 'te.safetensors', vaes: 'v.safetensors' } };
  expect(profileInUse(profile, selection)).toBe(true);
  expect(profileInUse(profile, { ...selection, files: { ...selection.files, vaes: 'other.safetensors' } })).toBe(false);
  expect(profileInUse(profile, { ...selection, family: 'krea-2' })).toBe(false);
  expect(profileIntent(profile, { checkpoint: profile.model.name, diffusion: { textEncoder: 'te.safetensors', vae: 'v.safetensors' } })).toBe(true);
  expect(profileIntent(profile, { checkpoint: profile.model.name, diffusion: { textEncoder: 'te.safetensors', vae: 'x.safetensors' } })).toBe(false);
  const wan: RecipeProfile = { ...profile, family: 'wan', files: { ...profile.files, low: 'low.safetensors' } };
  const video = { model: profile.model.name, textEncoder: 'te.safetensors', vae: 'v.safetensors' };
  expect(profileIntent(wan, { ...video, wan: { lowModel: 'low.safetensors' } })).toBe(true);
  expect(profileIntent(wan, { ...video, wan: { lowModel: 'other.safetensors' } })).toBe(false);
});

test('export carries names and values only, and import takes nothing else', () => {
  const text = exportProfile({ ...profile, checked: { files: 'secret-stamp', endpoint: 'http://a' }, ran: { files: 'secret-stamp', at: 1 } });
  expect(text).not.toMatch(/secret-stamp|http|\/m\//);
  expect(importProfile(text, [])).toEqual(profile);
  const second = importProfile(text, [profile])!;
  expect(second.id).not.toBe(profile.id);
  expect(areRecipeProfiles([profile, second])).toBe(true);
  expect(areRecipeProfiles([profile, profile])).toBe(false);
  const bad = (change: object) => JSON.stringify({ ...JSON.parse(text), ...change });
  for (const source of ['', '[]', 'x'.repeat(70000), bad({ version: 2 }), bad({ format: 'other' }), bad({ family: 'unknown' }), bad({ extra: 1 }), bad({ ran: { files: 'x', at: 1 } }),
    bad({ model: { category: 'loras', name: 'a' } }), bad({ model: { category: 'unet', name: '../a.safetensors' } }), bad({ files: { vaes: '/etc/passwd' } }), bad({ files: { vaes: 'C:\\a' } }), bad({ files: { graph: 'a' } }),
    bad({ settings: { ...profile.settings, steps: 0 } }), bad({ settings: { ...profile.settings, sampler: 'a b' } }), bad({ family: 'minimax-h3-hyperflow' })]) expect(importProfile(source, []), source.slice(0, 200)).toBeUndefined();
});
