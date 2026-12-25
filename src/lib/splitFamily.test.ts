import { expect, test } from 'vitest';
import families from '../families/builtin.json';
import type { LocalModel } from './models';
import { modelCompanionAdvice } from './modelCompanionAdvice';
import { componentFiles, componentFilesNamed, type ComponentFamily } from './modelComponents';
import { compileRecipe, type DiagnosticImageIntentV1, type RecipeAllowlist } from './execution';
import { resolveSplit } from './splitFamily';

type Fields = ComponentFamily & { id: string; loader: string; clipType?: string; clip?: { encoders: string[] }; imagePrompting?: string | null; split?: object; defaults?: object };
const family = (id: string) => (families as Fields[]).find(f => f.id === id)!;
const file = (category: string, name: string, extra: Partial<LocalModel> = {}): LocalModel => ({ category, name, path: `/m/${category}/${name}`, size: 1, info: null, ...extra });
const check = (evidence: string[]): LocalModel['check'] => ({ identity: 'unverified', compatibility: 'unknown', availability: 'available', evidence, reasons: [] });

test('a checkpoint family takes its separate-files form only for a proven diffusion model outside checkpoints', () => {
  const yue = family('yue2');
  const split = resolveSplit(yue, file('diffusion_models', 'a.safetensors', { check: check(['header']) }))!;
  expect(split).toMatchObject({ id: 'yue2', loader: 'diffusion', clipType: 'yue2', defaults: yue.defaults });
  expect(resolveSplit(yue, file('unet', 'a.safetensors'))).toBe(split);
  for (const whole of [
    file('checkpoints', 'a.safetensors'), file('diffusion_models', 'a.gguf'), file('diffusion_models', 'a.safetensors', { misplacedAllInOne: true }),
    file('diffusion_models', 'a.safetensors', { check: check(['provider']) }),
  ]) expect(resolveSplit(yue, whole)).toBe(yue);
  expect(resolveSplit(yue, file('diffusion_models', 'a.safetensors', { check: check(['declaration']), familyOverride: 'yue2' }))).toBe(split);
  // Audited checkpoint-only families without a proven separate form stay whole.
  for (const id of ['sd15', 'lumina2', 'ace-step-1-0', 'ace-music-flash', 'sam3']) expect(resolveSplit(family(id), file('diffusion_models', 'a.safetensors'))).toBe(family(id));
});

test('YuE2 companions are matched by header and the missing ones are advised by identity', () => {
  const model = file('diffusion_models', 'dit.safetensors', { family: 'yue2' });
  const split = resolveSplit(family('yue2'), model)!;
  const files = [file('text_encoders', 'yue2_te.safetensors'), file('text_encoders', 'x.safetensors', { component: 'yue2-text-encoder' }), file('vae', 'yue2_vae.safetensors')];
  expect(componentFiles(files, split, 'textEncoders')).toEqual(['x.safetensors']);
  expect(componentFiles(files, split, 'vaes')).toEqual([]);
  expect(modelCompanionAdvice(model, files).map(s => [s.slot, s.patterns])).toEqual([['vaes', ['yue2-vae']]]);
  expect(modelCompanionAdvice({ ...model, category: 'checkpoints' }, files)).toEqual([]);
});

test('separate SDXL files compile to the core loaders and leave the checkpoint graph alone', () => {
  const split = resolveSplit(family('sdxl'), file('diffusion_models', 'unet.safetensors', { family: 'sdxl' }))!;
  expect(split.imagePrompting).toBeNull();
  const files = [file('text_encoders', 'clip_g.safetensors'), file('text_encoders', 'clip_l.safetensors'), file('vae', 'sdxl_vae.safetensors')];
  expect(componentFiles(files, split, 'textEncoders')).toEqual(['clip_l.safetensors', 'clip_g.safetensors']);
  expect(componentFilesNamed(files, [split.clip!.encoders[1]])).toEqual(['clip_g.safetensors']);
  const whole = { recipeId: 'checkpoint-text-to-image-diagnostic', version: 1, positivePrompt: 'a', negativePrompt: 'b', checkpoint: 'unet.safetensors', seed: 1, cfg: 3.5, steps: 4, width: 1024, height: 1024, sampler: 'euler', scheduler: 'normal', outputPrefix: 'x', family: 'sdxl' } as DiagnosticImageIntentV1;
  const encoders = ['clip_l.safetensors', 'clip_g.safetensors'];
  const allow = { nodes: ['CheckpointLoaderSimple', 'UNETLoader', 'DualCLIPLoader', 'VAELoader', 'CLIPTextEncode', 'EmptyLatentImage', 'KSampler', 'VAEDecode', 'SaveImage'], checkpoints: ['unet.safetensors'], samplers: ['euler'], schedulers: ['normal'], diffusionModels: ['unet.safetensors'], textEncoders: encoders, dualTextEncoders: encoders, dualClipTypes: ['sdxl'], clipTypes: ['stable_diffusion'], vaes: ['sdxl_vae.safetensors'] } as unknown as RecipeAllowlist;
  const base = compileRecipe(whole, allow).graph;
  const graph = compileRecipe({ ...whole, diffusion: { textEncoder: 'clip_l.safetensors', textEncoder2: 'clip_g.safetensors', clipType: split.clipType!, vae: 'sdxl_vae.safetensors', family: 'sdxl' } }, allow).graph;
  expect(base['1'].class_type).toBe('CheckpointLoaderSimple');
  expect(graph['1']).toEqual({ class_type: 'UNETLoader', inputs: { unet_name: 'unet.safetensors', weight_dtype: 'default' } });
  expect(Object.values(graph).find(n => n.class_type === 'DualCLIPLoader')?.inputs).toMatchObject({ clip_name1: 'clip_l.safetensors', clip_name2: 'clip_g.safetensors', type: 'sdxl' });
  // Same sampler, latent and saver: only the three sources differ.
  for (const type of ['KSampler', 'EmptyLatentImage', 'SaveImage']) expect(Object.values(graph).find(n => n.class_type === type)?.class_type).toBe(type);
});
