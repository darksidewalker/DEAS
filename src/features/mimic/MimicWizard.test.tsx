import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { I18nProvider } from '../../i18n/I18nProvider';
import { mimicAspect, mimicError, mimicPart, mimicPartFrom, mimicVideoModels, validMimicName } from '../../lib/mimic';
import { isMotionRefMod } from '../../lib/h3Prompt';
import { MimicWizard, type MimicWizardProps } from './MimicWizard';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(), isTauri: () => true, convertFileSrc: (p: string) => `asset://${p}` }));
vi.mock('@tauri-apps/api/webview', () => ({ getCurrentWebview: () => ({ onDragDropEvent: async () => () => {} }) }));

const h3 = { category: 'diffusion_models', name: 'h3_ref2va_turbo_int8.safetensors', path: '/m/h3r', family: 'minimax-h3' }, frames = { ...h3, name: 'h3_fl2va_turbo.safetensors', path: '/m/h3f' };
const all = { nodes: [], models: { body: 'b.safetensors', surface: 'm.safetensors', people: 's.safetensors', cutout: 'c.safetensors' }, files: { cutout: 'birefnet.safetensors', body: 'sam_3d_body_dinov3_bf16.safetensors', surface: 'moge_2_vitl_normal_fp16.safetensors', people: 'sam3.1_multiplex_fp16.safetensors' } };
let told: unknown, seen: unknown, ready: unknown, figureStates: unknown[], saveStates: unknown[];
const calls = (name: string) => vi.mocked(invoke).mock.calls.filter(([c]) => c === name).map(([, a]) => a as Record<string, any>);
const get = <T extends HTMLElement = HTMLButtonElement>(name: string) => document.querySelector<T>(`[data-mimic-${name}]`)!;

beforeEach(() => {
  localStorage.clear(); localStorage.setItem('deas.locale.v1', 'en');
  told = { movers: [{ name: 'the man', parts: ['arms', 'hips'], movement: 'He spins her.' }], summary: 'The man spins the woman.' };
  seen = { state: 'done', files: [{ path: '/tmp/marks.png', name: 'marks.png', media: 'image' }] }; ready = all; figureStates = [{ state: 'running' }, { state: 'done', files: [{ path: '/tmp/figures.mp4', name: 'figures.mp4', media: 'video' }] }];
  saveStates = [{ state: 'done', result: { name: 'dance_mimic_clay_refmod', members: 1, counts: { image: 0, video: 1, audio: 0 }, warnings: [] } }];
  vi.mocked(invoke).mockReset(); vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === 'native_mimic_check') return ready;
    if (command === 'native_analysis_pick') return '/clips/my dance!.mp4';
    if (command === 'native_analysis_frames_open') return { name: 'my dance!.mp4', width: 1920, height: 1080, fps: 30, count: 600, duration: 20, stride: 1, thumbs: [] };
    if (command === 'native_analysis_frame') return '/tmp/frame.png';
    if (command === 'native_mimic_marks') return { promptId: 'm1' };
    if (command === 'native_mimic_figures') return { promptId: 'p1', frames: 107, seconds: 4.458 };
    if (command === 'native_h3_refmod_decode_status' && (args as { promptId: string }).promptId === 'm1') return seen;
    if (command === 'native_h3_refmod_decode_status') return figureStates.length > 1 ? figureStates.shift() : figureStates[0];
    if (command === 'native_h3_refmod_keep') return '/out/raw/refmods/dance_clay_figures.mp4';
    if (command === 'native_llm_models') return { models: [{ id: 'g', provider: 'local', name: 'G' }, { id: 'eyes', provider: 'openai', name: 'Eyes' }], warnings: [] };
    if (command === 'native_mimic_describe') { if (told instanceof Error) throw told; return told; }
    if (command === 'native_mimic_save') return { promptId: 'p2' };
    if (command === 'native_h3_refmod_status') return saveStates[0];
    if (command === 'native_h3_refmods') return [{ name: 'dance_mimic_clay_refmod', kinds: ['video'], description: 'Motion reference, dance. Copy only this movement.', concept: 'motion' }];
    if (command === 'native_h3_refmod_cancel') return { cancelled: 'running' };
    return null;
  });
});
afterEach(cleanup);
const mount = (extra: Partial<MimicWizardProps> = {}) => {
  const props: MimicWizardProps = { active: true, endpoint: 'http://b', roots: { models: '/m' }, models: [frames, h3], onPrepare: vi.fn(), onOpenGenerate: vi.fn(), onWorking: vi.fn(), ...extra };
  render(<I18nProvider><MimicWizard {...props}/></I18nProvider>);
  return props;
};
const choose = async (style = 'clay') => {
  fireEvent.click(get('choose')); await waitFor(() => expect(get('start')).toBeTruthy());
  if (style) fireEvent.click(document.querySelector(`[data-mimic-style="${style}"]`)!);
};

it('a video becomes figures, the figures a Mimic, and the Mimic a draft that takes the movement and not the look', async () => {
  const props = mount();
  await choose();
  fireEvent.change(get<HTMLSelectElement>('people'), { target: { value: '2' } });
  expect(document.querySelector('[data-mimic-style="clay"]')?.getAttribute('aria-pressed')).toBe('true');
  fireEvent.change(get('start'), { target: { value: '18' } }); fireEvent.blur(get('start'));
  // The part stays inside the clip: it gets shorter, the start stays as typed.
  expect([get<HTMLInputElement>('start').value, get<HTMLInputElement>('seconds').value]).toEqual(['18', '2']);
  fireEvent.change(get('start'), { target: { value: '15' } }); fireEvent.blur(get('start')); fireEvent.change(get('seconds'), { target: { value: '5' } }); fireEvent.blur(get('seconds'));
  await waitFor(() => expect(get('draw').disabled).toBe(false));
  fireEvent.click(get('draw'));
  await waitFor(() => expect(get('figures')).toBeTruthy(), { timeout: 4000 });
  expect(calls('native_mimic_figures')).toEqual([{ baseUrl: 'http://b', request: { path: '/clips/my dance!.mp4', start: 15, seconds: 5, people: 2, style: 'clay', marks: [], detail: 'fine' } }]);
  expect(get<HTMLInputElement>('name').value).toBe('my dance');
  fireEvent.change(get('name'), { target: { value: '../x' } });
  expect(get('save').disabled).toBe(true);
  fireEvent.change(get('name'), { target: { value: 'dance' } });
  fireEvent.click(get('keep'));
  await waitFor(() => expect(get('kept').textContent).toBe('Saved: raw/refmods/dance_clay_figures.mp4'));
  expect(calls('native_h3_refmod_keep')).toEqual([{ promptId: 'p1', index: 0, name: 'dance_clay_figures' }]);
  fireEvent.change(get('size'), { target: { value: 'Light' } });
  fireEvent.change(get('movement'), { target: { value: ' They turn. ' } });
  fireEvent.click(get('save'));
  await waitFor(() => expect(get('saved').textContent).toContain('“dance · clay” is saved'));
  expect(calls('native_mimic_save')).toEqual([{ baseUrl: 'http://b', modelsDir: '/m', request: { figures: 'p1', name: 'dance', movement: 'They turn.', size: 'Light', people: 2, style: 'clay' } }]);
  await act(async () => { fireEvent.click(get('use')); });
  await waitFor(() => expect(props.onPrepare).toHaveBeenCalledTimes(1));
  const draft = vi.mocked(props.onPrepare).mock.calls[0][0];
  expect(draft).toMatchObject({ wizard: 'mimic', source: 'movie', pipeline: 'ref2v', model: { path: '/m/h3r' }, seconds: 4.5, refmods: [{ name: 'dance_mimic_clay_refmod', strength: 1, kinds: ['video'], forgeRole: 'motion' }] });
  expect(draft.run).toBeUndefined();
  expect(draft.positive).toContain('<Video 1> is a motion reference (RefMod 1). Motion reference, dance. Copy only this movement.');
  expect(draft.positive).toContain('attribute_transfer');
  expect(props.onOpenGenerate).toHaveBeenCalled();
});

it('another part, count or style throws the shown figures away, so nothing is saved that was not seen', async () => {
  mount(); await choose('body');
  await waitFor(() => expect(get('draw').disabled).toBe(false));
  fireEvent.click(get('draw'));
  await waitFor(() => expect(get('figures')).toBeTruthy(), { timeout: 4000 });
  expect(get('detail')).toBeNull();
  fireEvent.click(document.querySelector('[data-mimic-style="clay"]')!);
  expect(get('figures')).toBeNull(); expect(get('save')).toBeNull();
  fireEvent.change(get('detail'), { target: { value: 'smooth' } });
  fireEvent.click(get('draw'));
  await waitFor(() => expect(calls('native_mimic_figures').at(-1)?.request).toMatchObject({ style: 'clay', detail: 'smooth' }));
});

it('a redraw keeps the unsaved figures until the new ones are done, so a failed redraw loses nothing', async () => {
  mount(); await choose();
  await waitFor(() => expect(get('draw').disabled).toBe(false));
  fireEvent.click(get('draw'));
  await waitFor(() => expect(get('figures')).toBeTruthy(), { timeout: 4000 });
  figureStates = [{ state: 'running' }, { state: 'failed', error: 'Nobody was found in this part of the video. Choose …' }];
  fireEvent.click(get('draw'));
  // While the new figures work, the first ones are still there to see and to finish.
  await waitFor(() => expect(get('stop').disabled).toBe(false));
  expect(get('figures')).toBeTruthy(); expect(get('save')).toBeTruthy();
  await waitFor(() => expect(get('error').textContent).toContain('people are clearly visible'));
  expect(get('figures')).toBeTruthy(); expect(get('save').disabled).toBe(false);
});

it('says what is missing and offers only the models of the chosen style', async () => {
  ready = { ...all, models: { body: null, surface: null, people: 's.safetensors' } };
  mount(); await choose('body');
  await waitFor(() => expect(get('blocked').textContent).toContain('Still needed: SAM 3D Body.'));
  expect(document.querySelector('[data-mimic-model="surface"]')).toBeNull();
  expect(get('draw').disabled).toBe(true);
  fireEvent.click(document.querySelector('[data-mimic-style="clay"]')!);
  expect(get('blocked').textContent).toContain('Still needed: MoGe 2.');
  ready = { ...all, nodes: ['DaSiWaMimicClay'] };
  fireEvent.click(get('check'));
  await waitFor(() => expect(get('blocked').textContent).toContain('DaSiWa node pack is too old'));
});

it('a failure is told in words, Stop cancels only this job, and without a backend nothing starts', async () => {
  figureStates = [{ state: 'failed', error: 'Nobody was found in this part of the video. Choose …' }];
  mount(); await choose();
  await waitFor(() => expect(get('draw').disabled).toBe(false));
  fireEvent.click(get('draw'));
  await waitFor(() => expect(get('error').textContent).toContain('people are clearly visible'));
  figureStates = [{ state: 'running' }];
  fireEvent.click(get('draw'));
  await waitFor(() => expect(get('stop').disabled).toBe(false));
  figureStates = [{ state: 'cancelled' }];
  fireEvent.click(get('stop'));
  await waitFor(() => expect(document.querySelector('[data-mimic-status="cancelled"]')).toBeTruthy(), { timeout: 4000 });
  expect(calls('native_h3_refmod_cancel')).toEqual([{ baseUrl: 'http://b', promptId: 'p1' }]);
  cleanup(); mount({ endpoint: '' });
  expect(get('blocked').textContent).toContain('Start the backend first');
});

it('another video takes the place of figures that are still being made, and their late result is ignored', async () => {
  figureStates = [{ state: 'running' }];
  mount(); await choose();
  await waitFor(() => expect(get('draw').disabled).toBe(false));
  fireEvent.click(get('draw'));
  await waitFor(() => expect(document.querySelector('[data-mimic-status="running"]')).toBeTruthy());
  fireEvent.click(get('choose'));
  // The old job is ended, or the next one would wait behind it.
  await waitFor(() => expect(calls('native_h3_refmod_cancel')).toEqual([{ baseUrl: 'http://b', promptId: 'p1' }]));
  await waitFor(() => expect(get('draw').disabled).toBe(false));
  figureStates = [{ state: 'done', files: [{ path: '/tmp/old.mp4', name: 'old.mp4', media: 'video' }] }];
  await act(async () => { await new Promise(done => setTimeout(done, 1200)); });
  expect(get('figures')).toBeNull(); expect(document.querySelector('[data-mimic-status]')).toBeNull();
  fireEvent.click(get('draw'));
  await waitFor(() => expect(get('figures')).toBeTruthy());
  // A Mimic that is being written is not given up.
  saveStates = [{ state: 'running' }];
  fireEvent.click(get('save'));
  await waitFor(() => expect(document.querySelector('[data-mimic-status="running"]')).toBeTruthy());
  expect(get('choose').disabled).toBe(true);
});

it('one lost answer does not give a running job up, and Stop works before the job has a number', async () => {
  const usual = vi.mocked(invoke).getMockImplementation()!;
  let lost = 0, sent: (v: unknown) => void = () => {};
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === 'native_h3_refmod_decode_status' && lost++ < 1) throw new Error('Native job request failed; execution may be unknown');
    return usual(command, args);
  });
  mount(); await choose();
  await waitFor(() => expect(get('draw').disabled).toBe(false));
  fireEvent.click(get('draw'));
  await waitFor(() => expect(get('figures')).toBeTruthy(), { timeout: 5000 });
  expect(get('error')).toBeNull(); expect(calls('native_h3_refmod_cancel')).toEqual([]);
  // The part is still being cut and sent.
  vi.mocked(invoke).mockImplementation(async (command, args) => command === 'native_mimic_figures' ? new Promise(done => { sent = done; }) : usual(command, args));
  figureStates = [{ state: 'cancelled' }];
  fireEvent.click(get('draw'));
  await waitFor(() => expect(get('stop')).toBeTruthy());
  fireEvent.click(get('stop'));
  expect(get('stop').disabled).toBe(true); expect(calls('native_h3_refmod_cancel')).toEqual([]);
  await act(async () => { sent({ promptId: 'p9', frames: 107, seconds: 4.458 }); });
  await waitFor(() => expect(document.querySelector('[data-mimic-status="cancelled"]')).toBeTruthy());
  expect(calls('native_h3_refmod_cancel')).toEqual([{ baseUrl: 'http://b', promptId: 'p9' }]);
});

it('dots mark people and objects, the preview shows what was understood, and exactly that is followed and named', async () => {
  mount(); await choose();
  fireEvent.change(get('start'), { target: { value: '2' } });
  fireEvent.click(get('mark'));
  await waitFor(() => expect(document.querySelector('[data-mimic-marks] img')).toBeTruthy());
  // The picture is the frame the part starts with.
  expect(calls('native_analysis_frame')).toEqual([{ path: '/clips/my dance!.mp4', index: 60, count: 600 }]);
  const area = get<HTMLDivElement>('mark-area');
  area.getBoundingClientRect = () => ({ left: 0, top: 0, width: 200, height: 100, right: 200, bottom: 100, x: 0, y: 0, toJSON: () => '' });
  // The first click marks a person without any button; the preview follows by itself.
  fireEvent.click(area, { clientX: 60, clientY: 50 });
  await waitFor(() => expect(get('mark-picture').getAttribute('src')).toBe('asset:///tmp/marks.png'), { timeout: 3000 });
  expect(calls('native_mimic_marks')).toEqual([{ baseUrl: 'http://b', frame: '/tmp/frame.png', marks: [{ kind: 'person', points: [[.3, .5, 1]] }], style: 'clay' }]);
  fireEvent.contextMenu(area, { clientX: 100, clientY: 10 });
  // A changed selection is no longer the shown one.
  expect(get('mark-picture').getAttribute('src')).toBe('asset:///tmp/frame.png');
  fireEvent.click(get('mark-add'));
  fireEvent.change(get('mark-kind'), { target: { value: 'person' } });
  fireEvent.change(document.querySelector('[data-mimic-mark-kind="2"]')!, { target: { value: 'object' } });
  // An entry without a dot is not followed.
  expect(get<HTMLSelectElement>('people').value).toBe('1'); expect(get('mark-add').disabled).toBe(true);
  fireEvent.click(area, { clientX: 150, clientY: 80 }); fireEvent.click(area, { clientX: 160, clientY: 80 });
  fireEvent.click(document.querySelector('[data-mimic-dot="2-2"]')!);
  fireEvent.change(document.querySelector('[data-mimic-mark-name="2"]')!, { target: { value: ' the ball ' } });
  expect(get<HTMLSelectElement>('people').value).toBe('2'); expect(get<HTMLSelectElement>('people').disabled).toBe(true);
  const marks = [{ kind: 'person', points: [[.3, .5, 1], [.5, .1, 0]] }, { kind: 'object', points: [[.75, .8, 1]] }];
  await waitFor(() => expect(calls('native_mimic_marks').at(-1)?.marks).toEqual(marks), { timeout: 3000 });
  await waitFor(() => expect(get('draw').disabled).toBe(false));
  fireEvent.click(get('draw'));
  await waitFor(() => expect(get('figures')).toBeTruthy(), { timeout: 4000 });
  expect(calls('native_mimic_figures')[0].request).toMatchObject({ people: 2, style: 'clay', marks });
  fireEvent.click(get('save'));
  await waitFor(() => expect(calls('native_mimic_save')).toHaveLength(1));
  expect(calls('native_mimic_save')[0].request.who).toEqual(['', 'the ball']);
  await waitFor(() => expect(get('saved')).toBeTruthy());
  fireEvent.change(get('start'), { target: { value: '3' } });
  expect(document.querySelectorAll('[data-mimic-dot]')).toHaveLength(0);
});

it('a preview that waits behind other work says so', async () => {
  seen = { state: 'queued' };
  mount(); await choose('');
  fireEvent.click(get('mark'));
  await waitFor(() => expect(get('understood')?.textContent).toBe('Waiting in the queue.'), { timeout: 3000 });
});

it('a mark that hits nothing says so at the picture', async () => {
  seen = { state: 'failed', error: 'Nothing was found at mark 1. Place …' };
  mount(); await choose();
  fireEvent.click(get('mark'));
  await waitFor(() => expect(document.querySelector('[data-mimic-marks] img')).toBeTruthy());
  const area = get<HTMLDivElement>('mark-area');
  area.getBoundingClientRect = () => ({ left: 0, top: 0, width: 200, height: 100, right: 200, bottom: 100, x: 0, y: 0, toJSON: () => '' });
  fireEvent.click(area, { clientX: 5, clientY: 5 });
  await waitFor(() => expect(get('understood').textContent).toContain('Nothing was found at mark 1'), { timeout: 3000 });
});

it('the LLM writes the movement, names the marks without a name, and the text can be extended and taken back', async () => {
  told = { movers: [{ name: 'the man', parts: ['arms', 'hips'], movement: 'He spins her.' }, { name: 'my dancer', parts: ['whole body'], movement: 'She turns.' }], summary: 'The man spins my dancer.' };
  mount({ root: '/env' }); await choose();
  fireEvent.click(get('mark'));
  await waitFor(() => expect(document.querySelector('[data-mimic-marks] img')).toBeTruthy());
  const area = get<HTMLDivElement>('mark-area');
  area.getBoundingClientRect = () => ({ left: 0, top: 0, width: 200, height: 100, right: 200, bottom: 100, x: 0, y: 0, toJSON: () => '' });
  fireEvent.click(area, { clientX: 60, clientY: 50 }); fireEvent.click(get('mark-add')); fireEvent.click(area, { clientX: 150, clientY: 50 });
  fireEvent.change(document.querySelector('[data-mimic-mark-name="2"]')!, { target: { value: 'my dancer' } });
  await waitFor(() => expect(get('mark-picture').getAttribute('src')).toBe('asset:///tmp/marks.png'), { timeout: 3000 });
  fireEvent.click(get('draw'));
  await waitFor(() => expect(get('figures')).toBeTruthy(), { timeout: 4000 });
  fireEvent.change(get('movement'), { target: { value: 'Mine.' } });
  await waitFor(() => expect(get('describe-run').disabled).toBe(false));
  // A server comes before a local model.
  expect(get<HTMLSelectElement>('describe-model').value).toBe('openai:eyes');
  fireEvent.click(get('describe-run'));
  await waitFor(() => expect(get('describe-found')).toBeTruthy());
  expect(calls('native_mimic_describe')).toEqual([{ root: '/env', model: 'eyes', path: '/clips/my dance!.mp4', start: 0, seconds: 5, names: ['', 'my dancer'], painted: '/tmp/marks.png', requestId: expect.any(String) }]);
  expect(get<HTMLTextAreaElement>('movement').value).toBe('The man spins my dancer.');
  expect(get('mover').textContent).toContain('arms, hips');
  // Names do not throw the figures away.
  expect(get('figures')).toBeTruthy();
  expect(document.querySelector<HTMLInputElement>('[data-mimic-mark-name="1"]')!.value).toBe('the man');
  fireEvent.click(get('mover-add'));
  expect(get<HTMLTextAreaElement>('movement').value).toBe('The man spins my dancer. The man: He spins her.');
  fireEvent.click(get('describe-undo'));
  expect(get<HTMLTextAreaElement>('movement').value).toBe('The man spins my dancer.');
  fireEvent.click(get('save'));
  await waitFor(() => expect(calls('native_mimic_save')).toHaveLength(1));
  expect(calls('native_mimic_save')[0].request).toMatchObject({ who: ['the man', 'my dancer'], movement: 'The man spins my dancer.' });
});

it('a model that cannot see says so, and the text stays', async () => {
  told = new Error('ANALYSIS_DESCRIBE: eyes cannot see pictures. Pick a model');
  mount({ root: '/env' }); await choose();
  await waitFor(() => expect(get('draw').disabled).toBe(false));
  fireEvent.click(get('draw'));
  await waitFor(() => expect(get('figures')).toBeTruthy(), { timeout: 4000 });
  fireEvent.change(get('movement'), { target: { value: 'Mine.' } });
  await waitFor(() => expect(get('describe-run').disabled).toBe(false));
  fireEvent.click(get('describe-run'));
  await waitFor(() => expect(get('describe-error').textContent).toContain('cannot see pictures'));
  expect(calls('native_mimic_describe')[0].names).toEqual([]);
  expect(get<HTMLTextAreaElement>('movement').value).toBe('Mine.');
});

it('everything but the background counts and names nobody; marks only correct what stays', async () => {
  ready = { ...all, models: { ...all.models, people: null, body: null } };
  mount({ root: '/env' }); await choose('');
  // The default.
  expect(document.querySelector('[data-mimic-style="all"]')?.getAttribute('aria-pressed')).toBe('true');
  // SAM and the 3D body are not needed.
  await waitFor(() => expect(get('draw').disabled).toBe(false));
  expect(get('people')).toBeNull();
  fireEvent.click(get('mark'));
  // The preview comes without any mark.
  await waitFor(() => expect(get('mark-picture')?.getAttribute('src')).toBe('asset:///tmp/marks.png'), { timeout: 3000 });
  expect(calls('native_mimic_marks')).toEqual([{ baseUrl: 'http://b', frame: '/tmp/frame.png', marks: [], style: 'all' }]);
  fireEvent.click(get('draw'));
  await waitFor(() => expect(get('figures')).toBeTruthy(), { timeout: 4000 });
  expect(calls('native_mimic_figures')[0].request).toMatchObject({ people: 1, style: 'all', marks: [] });
  // The LLM describes freely: there is nobody to name.
  await waitFor(() => expect(get('describe-run').disabled).toBe(false));
  fireEvent.click(get('describe-run'));
  await waitFor(() => expect(get<HTMLTextAreaElement>('movement').value).toBe('The man spins the woman.'));
  expect(calls('native_mimic_describe')[0]).toMatchObject({ names: [] });
  fireEvent.click(get('save'));
  await waitFor(() => expect(calls('native_mimic_save')).toHaveLength(1));
  expect(calls('native_mimic_save')[0].request).toMatchObject({ style: 'all', people: 1 });
  expect(calls('native_mimic_save')[0].request.who).toBeUndefined();
  await waitFor(() => expect(get('saved')).toBeTruthy());
  const area = get<HTMLDivElement>('mark-area');
  area.getBoundingClientRect = () => ({ left: 0, top: 0, width: 200, height: 100, right: 200, bottom: 100, x: 0, y: 0, toJSON: () => '' });
  fireEvent.click(area, { clientX: 160, clientY: 20 });
  // A correction needs SAM, other dots need other figures.
  expect(get<HTMLSelectElement>('mark-kind').value).toBe('remove'); expect(get('mark-name')).toBeNull();
  expect(get('figures')).toBeNull(); expect(get('blocked').textContent).toContain('SAM 3.1');
  // Following somebody is another question: the corrections do not become people.
  fireEvent.click(document.querySelector('[data-mimic-style="clay"]')!);
  expect(document.querySelectorAll('[data-mimic-dot]')).toHaveLength(0);
});

it('small rules', () => {
  // A typed start stays; the part gets shorter instead of beginning earlier.
  expect(mimicPartFrom(6.6, 2.3, 5)).toEqual({ start: 2.3, seconds: 4.3 }); expect(mimicPartFrom(6.6, 99, 5)).toEqual({ start: 6.1, seconds: .5 });
  expect([mimicAspect(1152, 640), mimicAspect(640, 1152), mimicAspect(800, 800), mimicAspect(1920, 800)]).toEqual(['16:9', '9:16', '1:1', '21:9']);
  expect(mimicPart(3, 2, 10)).toEqual({ start: 0, seconds: 3 }); expect(mimicPart(60, 50, 40)).toEqual({ start: 45, seconds: 15 }); expect(mimicPart(60, Number.NaN, 0)).toEqual({ start: 0, seconds: .5 });
  expect(['a', 'Größe 2.1 (x)', 'ダンス'].every(validMimicName)).toBe(true); expect(['', ' a', '.a', 'a.', 'a/b'].some(validMimicName)).toBe(false);
  expect(mimicVideoModels([frames, h3, { ...h3, family: 'ltx-2' }]).map(m => m.path)).toEqual(['/m/h3r']);
  expect(mimicError('MIMIC_SHORT: x').key).toBe('mimic.error.short'); expect(mimicError('boom')).toEqual({ text: 'boom' });
  expect([isMotionRefMod({ kinds: ['video'], concept: 'motion' }), isMotionRefMod({ kinds: ['video', 'image'], concept: 'motion' }), isMotionRefMod({ kinds: ['video'], concept: 'identity' }), isMotionRefMod()]).toEqual([true, false, false, false]);
});
it('a missing FFmpeg leads to the place that installs it', async () => {
  const base = vi.mocked(invoke).getMockImplementation()!, opened = vi.fn(); window.addEventListener('deas:show-parts', opened);
  vi.mocked(invoke).mockImplementation(async (command, args) => { if (command === 'native_analysis_frames_open') throw 'ANALYSIS_FRAMES: FFmpeg is not installed. Install it under Backend, then try again.'; return base(command, args); });
  mount(); await waitFor(() => expect(get('choose').disabled).toBe(false)); fireEvent.click(get('choose'));
  await waitFor(() => expect(get('ffmpeg')).not.toBeNull()); fireEvent.click(get('ffmpeg'));
  expect((opened.mock.calls[0][0] as CustomEvent).detail).toBe('ffmpeg'); window.removeEventListener('deas:show-parts', opened);
  expect(mimicError("This needs DEAS's own running backend; start it from the Backend tab").key).toBe('mimic.backend');
});
