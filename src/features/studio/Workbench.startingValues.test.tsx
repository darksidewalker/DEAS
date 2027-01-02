import { evidence, h3VideoFiles, videoEvidence } from './Workbench.testHarness';
import { render, waitFor } from '@testing-library/react';
import { expect, test, vi } from 'vitest';
import { Workbench } from './Workbench';
import { I18nProvider } from '../../i18n/I18nProvider';
import { checkRecipePrerequisites } from '../../lib/recipePrerequisites';
import { scanModels } from '../../lib/models';

const pref = (key: string, value: unknown) => localStorage.setItem(`deas.pref.studio.run.${key}`, JSON.stringify(value));
const planned = () => JSON.parse(document.querySelector('[data-plan-intent]')!.textContent!);
const mount = (files = h3VideoFiles()) => {
  pref('positive', 'a forest'); pref('pipeline', 't2v');
  vi.mocked(scanModels).mockResolvedValue(files); vi.mocked(checkRecipePrerequisites).mockResolvedValue(videoEvidence);
  render(<I18nProvider><Workbench endpoint={evidence.baseUrl} roots={{ models: '/m', input: '/env/ComfyUI/input' }} planVisible/></I18nProvider>);
};
const turbo = () => h3VideoFiles().map(f => f.category === 'diffusion_models' ? { ...f, name: 'h3_ref2v_turbo.safetensors', path: '/m/turbo' } : f);

test('a new profile runs the preselected model at its own starting values, a turbo merge at those of turbo', async () => {
  mount(turbo());
  await waitFor(() => expect(planned()).toMatchObject({ model: 'h3_ref2v_turbo.safetensors', steps: 8, cfg: 1, sampler: 'euler', scheduler: 'simple' }));
});
test.each([['steps', 12], ['scheduler', 'karras']] as const)('a value somebody has set is never replaced (%s)', async (key, value) => {
  pref(key, value); mount(turbo());
  await waitFor(() => expect(planned()).toMatchObject({ model: 'h3_ref2v_turbo.safetensors', [key]: value }));
  expect(planned()).toMatchObject(key === 'steps' ? { scheduler: 'normal' } : { steps: 20 });
});
test('a canvas somebody has set stays', async () => {
  pref('resolution', 'fixed'); pref('width', 832); pref('height', 480); mount(turbo());
  await waitFor(() => expect(planned()).toMatchObject({ steps: 8, scheduler: 'simple', width: 832, height: 480 }));
});
