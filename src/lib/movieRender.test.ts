import { expect, test } from 'vitest';
import { modelVariant, startingSampling } from './movieRender';

test('MOSS declares labelled turbo variants with filename evidence', () => {
 expect(modelVariant('moss-image', 'moss_dmd_turbo_8step.safetensors')).toEqual({ id: 'dmd-turbo', evidence: 'filename' });
 expect(modelVariant('moss-image', 'rapid-moss-4step.safetensors')).toEqual({ id: 'rapid', evidence: 'filename' });
 expect(modelVariant('moss-image', 'moss_image_sft_bf16.safetensors')).toBeUndefined();
});

test('LTX 2.5 dev and distilled checkpoints are told apart by filename', () => {
 expect(modelVariant('ltx-2.5', 'ltx-2.5-22b-dev-transformer-bf16.safetensors')).toEqual({ id: 'dev', evidence: 'filename' });
 expect(modelVariant('ltx-2.5', 'ltx-2.5-22b-distilled-transformer-bf16.safetensors')).toEqual({ id: 'distilled', evidence: 'filename' });
 expect(modelVariant('ltx-2.5', 'ltx25_v1.1-fp8_scaled.safetensors')).toBeUndefined();
 expect(startingSampling('ltx-2.5', 'ltx-2.5-22b-dev-transformer-bf16.safetensors')).toEqual({ steps: 15, cfg: 3.0, sampler: 'euler_cfg_pp', scheduler: 'linear_quadratic' });
 expect(startingSampling('ltx-2.5', 'ltx-2.5-22b-distilled-transformer-bf16.safetensors')).toEqual({ steps: 8, cfg: 1, sampler: 'euler', scheduler: 'linear_quadratic' });
});

test('startingSampling overlays the variant defaults on the family defaults', () => {
 expect(startingSampling('moss-image', 'moss_dmd_turbo_8step.safetensors')).toMatchObject({ steps: 8, cfg: 1 });
 expect(startingSampling('moss-image', 'rapid-moss-4step.safetensors')).toMatchObject({ steps: 4, cfg: 1 });
 expect(startingSampling('moss-image', 'moss_image_sft_bf16.safetensors')).toMatchObject({ steps: 50, cfg: 3.0 });
});
