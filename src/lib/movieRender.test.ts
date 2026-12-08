import { expect, test } from 'vitest';
import { modelVariant, startingSampling } from './movieRender';

test('MOSS declares labelled turbo variants with filename evidence', () => {
 expect(modelVariant('moss-image', 'moss_dmd_turbo_8step.safetensors')).toEqual({ id: 'dmd-turbo', evidence: 'filename' });
 expect(modelVariant('moss-image', 'rapid-moss-4step.safetensors')).toEqual({ id: 'rapid', evidence: 'filename' });
 expect(modelVariant('moss-image', 'moss_image_sft_bf16.safetensors')).toBeUndefined();
});

test('startingSampling overlays the variant defaults on the family defaults', () => {
 expect(startingSampling('moss-image', 'moss_dmd_turbo_8step.safetensors')).toMatchObject({ steps: 8, cfg: 1 });
 expect(startingSampling('moss-image', 'rapid-moss-4step.safetensors')).toMatchObject({ steps: 4, cfg: 1 });
 expect(startingSampling('moss-image', 'moss_image_sft_bf16.safetensors')).toMatchObject({ steps: 50, cfg: 3.0 });
});
