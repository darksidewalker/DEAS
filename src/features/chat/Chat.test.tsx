import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { I18nProvider } from '../../i18n/I18nProvider';
import { PreferencePersistenceContext, isString, usePref } from '../../lib/preferences';
import { Chat } from './Chat';

function StudioControls() {
  const [positive, setPositive] = usePref('studio.run.positive', '', isString);
  const [checkpoint] = usePref('studio.run.checkpoint', '', isString);
  return <><input aria-label="Studio draft" value={positive} onChange={e => setPositive(e.target.value)}/><span>{checkpoint}</span></>;
}

vi.mock('@tauri-apps/api/core', () => ({
  invoke: vi.fn(),
  isTauri: vi.fn(() => true),
  convertFileSrc: (p: string) => p,
  Channel: class { onmessage: (e: unknown) => void = () => {}; },
}));

const ID = 'a0000000-0000-4000-8000-000000000001';
const old = { id: ID, title: 'how does LTX prompting work?', model: 'qwen', created: 1, updated: 2, messages: [
  { role: 'user', content: 'how does LTX prompting work?', pictures: 0, prompts: [], citations: [], tools: [], at: 1 },
  { role: 'assistant', content: 'One **flowing paragraph**:\n\n1. Shot\n2. Scene', pictures: 0, prompts: [], citations: [], tools: ['read_guide: ltx'], at: 2 },
] };
let settings = { search: 'off', searxngUrl: '' };
const sends = () => vi.mocked(invoke).mock.calls.filter(([c]) => c === 'native_chat_send').map(([, a]) => (a as { request: Record<string, unknown> }).request);

beforeEach(() => {
  localStorage.clear(); localStorage.setItem('deas.locale.v1', 'en');
  Object.defineProperty(HTMLDialogElement.prototype, 'showModal', { configurable: true, value() { this.open = true; } });
  settings = { search: 'off', searxngUrl: '' };
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    const a = args as Record<string, any>;
    if (command === 'native_llm_read') return { provider: 'openai', baseUrl: 'http://127.0.0.1:8080' };
    if (command === 'native_llm_models') return { models: [{ provider: 'openai', id: 'qwen', name: 'qwen' }], warnings: [] };
    if (command === 'native_forge') return { models: [{ id: 'openai:qwen', label: 'qwen' }], errors: {}, creativity: [], shot_counts: ['Auto'], default_shots: 'Auto' };
    if (command === 'native_chat_list') return [{ id: ID, title: old.title, updated: 2, count: 2 }];
    if (command === 'native_chat_get') return old;
    if (command === 'native_chat_settings') return settings;
    if (command === 'native_chat_settings_write') { settings = a.settings; return settings; }
    if (command === 'native_chat_delete' || command === 'native_chat_rename') return undefined;
    if (command === 'native_chat_send') {
      const emit = (e: unknown) => a.onEvent.onmessage(e);
      const prompt = { target: 'illustrious', label: 'Illustrious XL', prompt: 'frieren, reading, under tree', negative: null };
      emit({ event: 'chat', id: ID, title: 't' });
      emit({ event: 'status', state: 'writing_prompt', detail: 'Illustrious XL' });
      emit({ event: 'prompt', prompt });
      emit({ event: 'text', text: 'Here it is.' });
      return { role: 'assistant', content: 'Here it is.\n\nIllustrious XL prompt, written by the Illustrious XL prompt writer:\n\nfrieren, reading, under tree', pictures: 0, prompts: [prompt], citations: [], tools: ['write_prompt: illustrious'], at: 3 };
    }
    throw new Error(`Unexpected ${command}`);
  });
});
afterEach(() => { cleanup(); vi.resetAllMocks(); });

it('lists local GGUFs like Prompt Forge and sends them with their local: prefix', async () => {
  const base = vi.mocked(invoke).getMockImplementation()!;
  vi.mocked(invoke).mockImplementation(async (command, args) => command === 'native_llm_read' ? { provider: 'local', baseUrl: '' }
    : command === 'native_llm_models' ? { models: [{ provider: 'local', id: 'gemma.gguf', name: 'gemma.gguf' }], warnings: [] } : base(command, args));
  render(<I18nProvider><Chat endpoint="http://127.0.0.1:8188" root="/env" onSend={vi.fn()}/></I18nProvider>);
  const option = await screen.findByRole('option', { name: 'gemma.gguf' }) as HTMLOptionElement;
  expect(option.disabled).toBe(false);
  fireEvent.change(screen.getByRole('textbox', { name: 'Message' }), { target: { value: 'hi' } });
  await waitFor(() => expect((screen.getByRole('button', { name: 'Send' }) as HTMLButtonElement).disabled).toBe(false));
  fireEvent.click(screen.getByRole('button', { name: 'Send' }));
  await waitFor(() => expect(sends()[0]).toMatchObject({ model: 'local:gemma.gguf' }));
});

it('opens a saved conversation, streams a reply with a prompt card and sends that prompt to Generate', async () => {
  const onSend = vi.fn();
  localStorage.setItem('deas.pref.studio.run.positive', JSON.stringify('1girl, rain'));
  localStorage.setItem('deas.pref.studio.run.checkpoint', JSON.stringify('waiIllustrious.safetensors'));
  render(<I18nProvider><StudioControls/><Chat endpoint="http://127.0.0.1:8188" root="/env" onSend={onSend}/></I18nProvider>);
  fireEvent.click(await screen.findByRole('button', { name: old.title }));
  await screen.findByText('flowing paragraph');
  expect(screen.getByText('read_guide: ltx')).toBeTruthy();
  // Search stays hidden while it is switched off.
  expect(screen.queryByRole('button', { name: 'Search' })).toBeNull();
  await waitFor(() => expect((screen.getByRole('button', { name: 'Send' }) as HTMLButtonElement).disabled).toBe(true));
  fireEvent.click(screen.getByRole('checkbox', { name: "Include what I'm working on" }));
  fireEvent.change(screen.getByRole('textbox', { name: 'Message' }), { target: { value: 'write me an illustrious prompt: frieren reading' } });
  fireEvent.keyDown(screen.getByRole('textbox', { name: 'Message' }), { key: 'Enter' });
  await screen.findByText('Here it is.');
  expect(sends()[0]).toMatchObject({ id: ID, message: 'write me an illustrious prompt: frieren reading', model: 'qwen', pictures: [], search: false });
  expect(sends()[0].context).toContain('Studio positive prompt:\n1girl, rain');
  expect(sends()[0].context).toContain('Model / checkpoint: waiIllustrious.safetensors');
  // The prompt shows once, as a card, not again in the reply text.
  expect(screen.getAllByText('frieren, reading, under tree')).toHaveLength(1);
  fireEvent.click(screen.getByRole('button', { name: 'Send to Generate' }));
  expect(onSend).toHaveBeenCalledWith('frieren, reading, under tree', '');
  expect((screen.getByRole('textbox', { name: 'Message' }) as HTMLTextAreaElement).value).toBe('');
});

it('includes live project controls rather than the global Studio defaults', async () => {
  localStorage.setItem('deas.pref.studio.run.positive', JSON.stringify('global default'));
  render(<I18nProvider><PreferencePersistenceContext.Provider value={false}><StudioControls/></PreferencePersistenceContext.Provider><Chat endpoint="http://127.0.0.1:8188" root="/env" onSend={vi.fn()}/></I18nProvider>);
  fireEvent.change(screen.getByRole('textbox', { name: 'Studio draft' }), { target: { value: 'unsaved project prompt' } });
  expect(JSON.parse(localStorage.getItem('deas.pref.studio.run.positive')!)).toBe('global default');
  fireEvent.click(screen.getByRole('checkbox', { name: "Include what I'm working on" }));
  fireEvent.change(screen.getByRole('textbox', { name: 'Message' }), { target: { value: 'help me with this' } });
  await waitFor(() => expect((screen.getByRole('button', { name: 'Send' }) as HTMLButtonElement).disabled).toBe(false));
  fireEvent.click(screen.getByRole('button', { name: 'Send' }));
  expect(sends()[0].context).toContain('Studio positive prompt:\nunsaved project prompt');
  expect(sends()[0].context).not.toContain('global default');
  await screen.findByText('Here it is.');
});

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason: unknown) => void;
  const promise = new Promise<T>((yes, no) => { resolve = yes; reject = no; });
  return { promise, resolve, reject };
}

it('does not send while opening history and ignores an older open after New', async () => {
  const pending = deferred<typeof old>();
  const original = vi.mocked(invoke).getMockImplementation()!;
  vi.mocked(invoke).mockImplementation((command, args) => command === 'native_chat_get' ? pending.promise as any : original(command, args));
  render(<I18nProvider><Chat endpoint="http://127.0.0.1:8188" root="/env" onSend={vi.fn()}/></I18nProvider>);
  await screen.findByRole('button', { name: old.title });
  fireEvent.change(screen.getByRole('textbox', { name: 'Message' }), { target: { value: 'new question' } });
  await waitFor(() => expect((screen.getByRole('button', { name: 'Send' }) as HTMLButtonElement).disabled).toBe(false));
  fireEvent.click(screen.getByRole('button', { name: old.title }));
  fireEvent.keyDown(screen.getByRole('textbox', { name: 'Message' }), { key: 'Enter' });
  expect(sends()).toHaveLength(0);
  fireEvent.click(screen.getByRole('button', { name: 'New chat' }));
  await act(async () => pending.resolve(old));
  expect(screen.queryByText('flowing paragraph')).toBeNull();
  fireEvent.click(screen.getByRole('button', { name: 'Send' }));
  await waitFor(() => expect(sends()).toHaveLength(1));
  expect(sends()[0].id).toBeUndefined();
});

it.each(['older open', 'root change'])('ignores a pending history result after %s', async reason => {
  const pending = deferred<typeof old>();
  const other = { ...old, id: 'other', title: 'Other conversation', messages: [{ ...old.messages[0], content: 'Other question' }] };
  const original = vi.mocked(invoke).getMockImplementation()!;
  vi.mocked(invoke).mockImplementation((command, args) => {
    if (command === 'native_chat_list') return Promise.resolve([{ id: ID, title: old.title }, { id: other.id, title: other.title }]) as any;
    if (command === 'native_chat_get') return ((args as { id: string }).id === ID ? pending.promise : Promise.resolve(other)) as any;
    return original(command, args);
  });
  const view = render(<I18nProvider><Chat endpoint="http://127.0.0.1:8188" root="/env" onSend={vi.fn()}/></I18nProvider>);
  fireEvent.click(await screen.findByRole('button', { name: old.title }));
  if (reason === 'older open') {
    fireEvent.click(screen.getByRole('button', { name: other.title }));
    await screen.findByText('Other question');
  } else {
    view.rerender(<I18nProvider><Chat endpoint="http://127.0.0.1:8188" root="/other" onSend={vi.fn()}/></I18nProvider>);
  }
  await act(async () => pending.resolve(old));
  expect(screen.queryByText('flowing paragraph')).toBeNull();
  fireEvent.change(screen.getByRole('textbox', { name: 'Message' }), { target: { value: 'new question' } });
  await waitFor(() => expect((screen.getByRole('button', { name: 'Send' }) as HTMLButtonElement).disabled).toBe(false));
  fireEvent.click(screen.getByRole('button', { name: 'Send' }));
  await waitFor(() => expect(sends()).toHaveLength(1));
  expect(sends()[0].id).toBe(reason === 'older open' ? other.id : undefined);
});

it('does not show an old root stream or reply in a new root', async () => {
  const pending = deferred<typeof old.messages[number]>();
  let emit!: (event: unknown) => void;
  const original = vi.mocked(invoke).getMockImplementation()!;
  vi.mocked(invoke).mockImplementation((command, args) => {
    if (command === 'native_chat_send') { emit = (args as any).onEvent.onmessage; return pending.promise as any; }
    return original(command, args);
  });
  const view = render(<I18nProvider><Chat endpoint="http://127.0.0.1:8188" root="/env" onSend={vi.fn()}/></I18nProvider>);
  fireEvent.change(screen.getByRole('textbox', { name: 'Message' }), { target: { value: 'old root question' } });
  await waitFor(() => expect((screen.getByRole('button', { name: 'Send' }) as HTMLButtonElement).disabled).toBe(false));
  fireEvent.click(screen.getByRole('button', { name: 'Send' }));
  view.rerender(<I18nProvider><Chat endpoint="http://127.0.0.1:8188" root="/other" onSend={vi.fn()}/></I18nProvider>);
  await act(async () => {
    emit({ event: 'chat', id: ID, title: old.title });
    emit({ event: 'text', text: 'stale streamed answer' });
    pending.resolve(old.messages[1]);
  });
  expect(screen.queryByText('old root question')).toBeNull();
  expect(screen.queryByText('stale streamed answer')).toBeNull();
  expect(screen.queryByText('flowing paragraph')).toBeNull();
  fireEvent.change(screen.getByRole('textbox', { name: 'Message' }), { target: { value: 'new root question' } });
  await waitFor(() => expect((screen.getByRole('button', { name: 'Send' }) as HTMLButtonElement).disabled).toBe(false));
  fireEvent.click(screen.getByRole('button', { name: 'Send' }));
  expect(sends()[1].id).toBeUndefined();
});

it('web search is chosen in settings, then offered as a toggle; deleting asks once more', async () => {
  render(<I18nProvider><Chat endpoint="http://127.0.0.1:8188" root="/env" onSend={vi.fn()}/></I18nProvider>);
  fireEvent.click(await screen.findByRole('button', { name: 'Web search' }));
  fireEvent.click(screen.getByRole('radio', { name: 'DuckDuckGo (nothing to install)' }));
  expect(screen.getByText(/the query leaves this PC/)).toBeTruthy();
  fireEvent.click(screen.getByRole('button', { name: 'Save' }));
  await waitFor(() => expect(screen.getByRole('button', { name: 'Search' })).toBeTruthy());
  expect(vi.mocked(invoke)).toHaveBeenCalledWith('native_chat_settings_write', { root: '/env', settings: { search: 'duckduckgo', searxngUrl: '' } });
  fireEvent.click(screen.getByRole('button', { name: 'Search' }));
  fireEvent.change(screen.getByRole('textbox', { name: 'Message' }), { target: { value: 'latest illustrious checkpoints?' } });
  fireEvent.click(screen.getByRole('button', { name: 'Send' }));
  await waitFor(() => expect(sends()[0]).toMatchObject({ search: true, message: 'latest illustrious checkpoints?' }));
  expect(sends()[0].id).toBeUndefined();
  fireEvent.click(screen.getAllByRole('button', { name: 'Delete' })[0]);
  expect(vi.mocked(invoke).mock.calls.some(([c]) => c === 'native_chat_delete')).toBe(false);
  fireEvent.click(screen.getByRole('button', { name: 'Delete?' }));
  await waitFor(() => expect(vi.mocked(invoke)).toHaveBeenCalledWith('native_chat_delete', { root: '/env', id: ID }));
});

it('draws a render_picture answer with Generate, shows its progress and the picture, and records it on the message', async () => {
  const prompt = { target: 'anima', label: 'Anima', prompt: 'a fox in snow', negative: 'blurry', render: { aspect: '16:9' } };
  const job = { id: 'job1', baseUrl: 'http://127.0.0.1:8188', promptId: 'p', state: 'running', outputs: [], error: null, generationReady: false, progress: { value: 3, max: 20 } };
  let polls = 0;
  const base = vi.mocked(invoke).getMockImplementation()!;
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    const a = args as Record<string, any>;
    if (command === 'native_chat_send') {
      a.onEvent.onmessage({ event: 'chat', id: ID, title: 't' });
      return { role: 'assistant', content: 'Anima prompt, written by the Anima prompt writer:\n\na fox in snow\n\nDrawing it with anima.safetensors in Studio\'s Generate.', pictures: 0, prompts: [prompt], citations: [], tools: ['render_picture: Anima'], at: 7 };
    }
    if (command === 'native_workbench_poll') {
      polls++;
      return { jobs: [polls < 2 ? job : { ...job, state: 'succeeded', progress: undefined, outputRoot: 'C:\\env\\output\\', outputs: [{ filename: 'fox.png', subfolder: 'DEAS', type: 'output' }], metadata: { startedAt: 1, generationMs: 9100 } }], preparing: 0, capacity: 1, stopAvailable: true, admissionEpoch: 0, stopping: false };
    }
    if (command === 'native_chat_render_result') return { role: 'assistant', content: 'x', pictures: 0, prompts: [{ ...prompt, picture: a.result }], citations: [], tools: [], at: 7 };
    return base(command, args);
  });
  const onRender = vi.fn(async () => ({ job, width: 1344, height: 768, seed: 42, checkpoint: 'anima.safetensors' }));
  render(<I18nProvider><Chat endpoint="http://127.0.0.1:8188" root="/env" onSend={vi.fn()} studio={{ checkpoint: 'anima.safetensors', dialect: 'Anima' }} onRender={onRender as never}/></I18nProvider>);
  await waitFor(() => expect((screen.getByRole('button', { name: 'Send' }) as HTMLButtonElement).disabled).toBe(false), { timeout: 3000 }).catch(() => {});
  fireEvent.change(screen.getByRole('textbox', { name: 'Message' }), { target: { value: 'draw a fox in the snow, 16:9' } });
  fireEvent.keyDown(screen.getByRole('textbox', { name: 'Message' }), { key: 'Enter' });
  // Generate's settings travel with the message, so the LLM knows what draws.
  await waitFor(() => expect(sends()[0]?.studio).toMatchObject({ checkpoint: 'anima.safetensors', dialect: 'Anima', endpoint: 'http://127.0.0.1:8188', writerModel: 'openai:qwen' }));
  await waitFor(() => expect(onRender).toHaveBeenCalledWith(expect.objectContaining({ positive: 'a fox in snow', negative: 'blurry', aspect: '16:9' })));
  // The chat LLM is asked to step aside before the picture is handed over.
  const calls = vi.mocked(invoke).mock.calls.map(([c]) => c);
  expect(calls.indexOf('native_chat_free_llm')).toBeGreaterThan(calls.indexOf('native_chat_send'));
  await screen.findByText('Drawing… step 3 of 20');
  expect(screen.getByRole('button', { name: 'Stop' })).toBeTruthy();
  const img = await screen.findByRole('img', { name: 'a fox in snow' }, { timeout: 3000 });
  expect(img.getAttribute('src')).toBe('C:\\env\\output\\DEAS\\fox.png');
  expect(screen.getByText('1344×768 · anima · seed 42 · 9.1 s')).toBeTruthy();
  expect(vi.mocked(invoke)).toHaveBeenCalledWith('native_chat_render_result', { root: '/env', id: ID, at: 7, index: 0, result: { path: 'C:\\env\\output\\DEAS\\fox.png', width: 1344, height: 768, seed: 42, checkpoint: 'anima.safetensors', ms: 9100 } });
  await waitFor(() => expect(screen.getByRole('button', { name: 'Send' })).toBeTruthy());
});

/** A chat answer with one picture to draw; `polls` answers each look at the queue. */
const drawingChat = (prompt: Record<string, unknown>, at: number, poll: () => unknown[]) => {
  const base = vi.mocked(invoke).getMockImplementation()!;
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    const a = args as Record<string, any>;
    if (command === 'native_chat_send') { a.onEvent.onmessage({ event: 'chat', id: ID, title: 't' }); return { role: 'assistant', content: 'Anima prompt, written by the Anima prompt writer:\n\na fox', pictures: 0, prompts: [prompt], citations: [], tools: [], at }; }
    if (command === 'native_workbench_poll') return { jobs: poll(), preparing: 0, capacity: 1, stopAvailable: true, admissionEpoch: 0, stopping: false };
    if (command === 'native_workbench_interrupt_running') return { id: a.jobId, state: 'cancelled', outputs: [] };
    if (command === 'native_chat_render_result') return { role: 'assistant', content: 'x', pictures: 0, prompts: [{ ...prompt, picture: a.result }], citations: [], tools: [], at };
    return base(command, args);
  });
};
const askFor = async (onRender: unknown) => {
  render(<I18nProvider><Chat endpoint="http://127.0.0.1:8188" root="/env" onSend={vi.fn()} studio={{ checkpoint: 'anima.safetensors', dialect: 'Anima' }} onRender={onRender as never}/></I18nProvider>);
  fireEvent.change(screen.getByRole('textbox', { name: 'Message' }), { target: { value: 'draw a fox' } });
  await waitFor(() => expect((screen.getByRole('button', { name: 'Send' }) as HTMLButtonElement).disabled).toBe(false));
  fireEvent.keyDown(screen.getByRole('textbox', { name: 'Message' }), { key: 'Enter' });
};
const picture = (id: string, filename: string) => ({ id, baseUrl: 'http://127.0.0.1:8188', promptId: 'p', state: 'succeeded', outputs: [{ filename, subfolder: '', type: 'output' }], outputRoot: 'C:\\out', error: null, generationReady: false });

it('follows automatic SAM refine: shows its steps, then the refined picture', async () => {
  const pass = { ...picture('pass', 'x.png'), state: 'running', outputs: [], progress: { value: 2, max: 8 }, intent: { recipeId: 'checkpoint-text-to-image-diagnostic', seed: 42, inputMask: 'deas-masks/m.png' } };
  drawingChat({ target: 'anima', label: 'Anima', prompt: 'a fox', negative: null, render: {} }, 7, () => [picture('base', 'plain.png'), pass]);
  let refined!: (job: unknown) => void;
  await askFor(async () => ({ job: picture('base', 'plain.png'), width: 1024, height: 1024, seed: 42, checkpoint: 'anima.safetensors', refined: new Promise(r => { refined = r; }) }));
  await screen.findByText('Drawing… step 2 of 8');
  expect(screen.queryByRole('img', { name: 'a fox' })).toBeNull();
  await act(async () => refined(picture('pass', 'refined.png')));
  expect((await screen.findByRole('img', { name: 'a fox' }, { timeout: 3000 })).getAttribute('src')).toBe('C:\\out\\refined.png');
});

it('Stop during automatic SAM refine stops the refine pass only and keeps the first picture', async () => {
  const pass = { ...picture('pass', 'x.png'), state: 'running', outputs: [], intent: { recipeId: 'checkpoint-text-to-image-diagnostic', seed: 42, inputMask: 'deas-masks/m.png' } };
  const other = { ...pass, id: 'other', intent: { recipeId: 'checkpoint-text-to-image-diagnostic', seed: 5 } };
  drawingChat({ target: 'anima', label: 'Anima', prompt: 'a fox', negative: null, render: {} }, 7, () => [other, pass]);
  let refined!: (job: unknown) => void;
  await askFor(async () => ({ job: picture('base', 'plain.png'), width: 1024, height: 1024, seed: 42, checkpoint: 'anima.safetensors', refined: new Promise(r => { refined = r; }) }));
  await screen.findByText('Drawing…');
  fireEvent.click(screen.getByRole('button', { name: 'Stop' }));
  const stops = () => vi.mocked(invoke).mock.calls.filter(([c]) => c === 'native_workbench_interrupt_running').map(([, a]) => (a as { jobId: string }).jobId);
  await waitFor(() => expect(stops()).toContain('pass'), { timeout: 3000 });
  await act(async () => refined(null));
  expect((await screen.findByRole('img', { name: 'a fox' }, { timeout: 3000 })).getAttribute('src')).toBe('C:\\out\\plain.png');
  expect(new Set(stops())).toEqual(new Set(['pass']));
});

it('hands Generate the model the prompt was written for', async () => {
  drawingChat({ target: 'anima', label: 'Anima', prompt: 'a fox', negative: null, render: {} }, 7, () => []);
  const onRender = vi.fn(async () => ({ error: 'no' }));
  await askFor(onRender);
  await waitFor(() => expect(onRender).toHaveBeenCalledWith(expect.objectContaining({ target: 'anima', label: 'Anima' })));
});

it('says why a picture was not drawn when Generate refuses it', async () => {
  const prompt = { target: 'anima', label: 'Anima', prompt: 'a fox', negative: null, render: {} };
  const base = vi.mocked(invoke).getMockImplementation()!;
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    const a = args as Record<string, any>;
    if (command === 'native_chat_send') { a.onEvent.onmessage({ event: 'chat', id: ID, title: 't' }); return { role: 'assistant', content: 'Anima prompt, written by the Anima prompt writer:\n\na fox', pictures: 0, prompts: [prompt], citations: [], tools: [], at: 8 }; }
    if (command === 'native_chat_render_result') return { role: 'assistant', content: 'x', pictures: 0, prompts: [{ ...prompt, picture: a.result }], citations: [], tools: [], at: 8 };
    return base(command, args);
  });
  const onRender = vi.fn(async () => ({ error: 'The backend is not running. Start it under Backend, then ask again.' }));
  render(<I18nProvider><Chat endpoint="http://127.0.0.1:8188" root="/env" onSend={vi.fn()} studio={{ checkpoint: 'anima.safetensors', dialect: 'Anima' }} onRender={onRender as never}/></I18nProvider>);
  await waitFor(() => expect((screen.getByRole('button', { name: 'Send' }) as HTMLButtonElement).disabled).toBe(true));
  fireEvent.change(screen.getByRole('textbox', { name: 'Message' }), { target: { value: 'draw a fox' } });
  await waitFor(() => expect((screen.getByRole('button', { name: 'Send' }) as HTMLButtonElement).disabled).toBe(false));
  fireEvent.keyDown(screen.getByRole('textbox', { name: 'Message' }), { key: 'Enter' });
  await screen.findByText('Not drawn: The backend is not running. Start it under Backend, then ask again.');
  expect(screen.getByRole('button', { name: 'Draw again' })).toBeTruthy();
});

it('opens a web source in the system browser: the window itself opens no new pages', async () => {
  const base = vi.mocked(invoke).getMockImplementation()!;
  const url = 'https://example.org/a?b=1&c=2';
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === 'native_chat_get') return { ...old, messages: [old.messages[0], { ...old.messages[1], content: 'Snow is cold [1].', citations: [{ n: 1, title: 'Snow', url, domain: 'example.org', snippet: '' }] }] };
    if (command === 'native_open_web_page') return undefined;
    return base(command, args);
  });
  render(<I18nProvider><Chat endpoint="http://127.0.0.1:8188" root="/env" onSend={vi.fn()}/></I18nProvider>);
  fireEvent.click(await screen.findByRole('button', { name: old.title }));
  const opened = () => vi.mocked(invoke).mock.calls.filter(([c]) => c === 'native_open_web_page').map(([, a]) => a);
  // Not followed by the page itself: the click is handled.
  expect(fireEvent.click(await screen.findByRole('link', { name: '[1]' }))).toBe(false);
  expect(opened()).toEqual([{ url }]);
  expect(fireEvent.click(screen.getByRole('link', { name: 'Snow' }))).toBe(false);
  expect(opened()).toHaveLength(2);
});

it('right-click opens Rename, Pin to top and Delete; pinned chats show a pin', async () => {
  let pinned = false;
  const base = vi.mocked(invoke).getMockImplementation()!;
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    const a = args as Record<string, any>;
    if (command === 'native_chat_list') return [{ id: ID, title: old.title, updated: 2, count: 2, pinned }];
    if (command === 'native_chat_pin') { pinned = a.pinned; return undefined; }
    return base(command, args);
  });
  render(<I18nProvider><Chat endpoint="http://127.0.0.1:8188" root="/env" onSend={vi.fn()}/></I18nProvider>);
  const row = await screen.findByRole('button', { name: old.title });
  fireEvent.contextMenu(row);
  const menu = await screen.findByRole('menu');
  expect([...menu.querySelectorAll('button')].map(b => b.textContent)).toEqual(['Rename', 'Pin to top', 'Delete']);
  fireEvent.click(screen.getByRole('menuitem', { name: 'Pin to top' }));
  await waitFor(() => expect(vi.mocked(invoke)).toHaveBeenCalledWith('native_chat_pin', { root: '/env', id: ID, pinned: true }));
  expect(screen.queryByRole('menu')).toBeNull();
  await screen.findByLabelText('Pinned');
  // Unpin is offered once pinned; Escape closes without acting.
  fireEvent.contextMenu(screen.getByRole('button', { name: /how does LTX/ }));
  expect(await screen.findByRole('menuitem', { name: 'Unpin' })).toBeTruthy();
  fireEvent.keyDown(window, { key: 'Escape' });
  await waitFor(() => expect(screen.queryByRole('menu')).toBeNull());
  // Rename puts the title in an edit box; Delete still asks first.
  fireEvent.contextMenu(screen.getByRole('button', { name: /how does LTX/ }));
  fireEvent.click(await screen.findByRole('menuitem', { name: 'Rename' }));
  expect((await screen.findByRole('textbox', { name: 'Rename' }) as HTMLInputElement).value).toBe(old.title);
  fireEvent.keyDown(screen.getByRole('textbox', { name: 'Rename' }), { key: 'Escape' });
  fireEvent.contextMenu(screen.getByRole('button', { name: /how does LTX/ }));
  fireEvent.click(await screen.findByRole('menuitem', { name: 'Delete' }));
  expect(screen.getByRole('button', { name: 'Delete?' })).toBeTruthy();
  expect(vi.mocked(invoke).mock.calls.some(([c]) => c === 'native_chat_delete')).toBe(false);
});

it('Retry asks the stored question again in place of the last answer, and answers a failed turn', async () => {
  const base = vi.mocked(invoke).getMockImplementation()!;
  let fail = true;
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    const a = args as Record<string, any>;
    if (command === 'native_chat_send' && !a.request.retry && fail) {
      a.onEvent.onmessage({ event: 'chat', id: ID, title: 't' });
      throw 'The model returned an empty answer.';
    }
    if (command === 'native_chat_get' && fail) return { ...old, messages: [...old.messages, { role: 'user', content: 'draw a fox', pictures: 1, prompts: [], citations: [], tools: [], at: 5 }] };
    if (command === 'native_chat_send' && a.request.retry) {
      a.onEvent.onmessage({ event: 'text', text: 'A fox.' });
      return { role: 'assistant', content: 'A fox.', pictures: 0, prompts: [], citations: [], tools: [], at: 9 };
    }
    return base(command, args);
  });
  render(<I18nProvider><Chat endpoint="http://127.0.0.1:8188" root="/env" onSend={vi.fn()}/></I18nProvider>);
  fireEvent.click(await screen.findByRole('button', { name: old.title }));
  await screen.findByText('flowing paragraph');
  const picture = new File([new Uint8Array([137, 80, 78, 71])], 'fox.png', { type: 'image/png' });
  fireEvent.change(document.querySelector('[data-chat-picture]')!, { target: { files: [picture] } });
  await waitFor(() => expect(document.querySelectorAll('.chat-pic')).toHaveLength(1));
  fireEvent.change(screen.getByRole('textbox', { name: 'Message' }), { target: { value: 'draw a fox' } });
  fireEvent.click(screen.getByRole('button', { name: 'Send' }));
  await screen.findByRole('alert');
  // The failed question stays; Retry re-asks it with the picture this session still holds.
  fireEvent.click(await screen.findByRole('button', { name: 'Retry' }));
  await screen.findByText('A fox.');
  expect(screen.queryByRole('alert')).toBeNull();
  expect(sends()[1]).toMatchObject({ id: ID, retry: true, message: 'draw a fox' });
  expect(sends()[1].pictures).toEqual(sends()[0].pictures);
  expect((sends()[1].pictures as string[])).toHaveLength(1);
  // Retrying a finished answer replaces it rather than adding a second one.
  fail = false;
  fireEvent.click(await screen.findByRole('button', { name: 'Retry' }));
  await waitFor(() => expect(sends()).toHaveLength(3));
  await screen.findByRole('button', { name: 'Retry' });
  expect(screen.getAllByText('A fox.')).toHaveLength(1);
  expect(document.querySelectorAll('[data-chat-msg="user"]')).toHaveLength(2);
  expect(sends()[2]).toMatchObject({ id: ID, retry: true });
});

it('Retry is hidden until a question exists and while an answer is written', async () => {
  const reply = deferred<unknown>();
  const base = vi.mocked(invoke).getMockImplementation()!;
  vi.mocked(invoke).mockImplementation((command, args) => command === 'native_chat_send' ? reply.promise as any : base(command, args));
  render(<I18nProvider><Chat endpoint="http://127.0.0.1:8188" root="/env" onSend={vi.fn()}/></I18nProvider>);
  await screen.findByRole('button', { name: old.title });
  expect(screen.queryByRole('button', { name: 'Retry' })).toBeNull();
  fireEvent.click(screen.getByRole('button', { name: old.title }));
  await screen.findByRole('button', { name: 'Retry' });
  fireEvent.change(screen.getByRole('textbox', { name: 'Message' }), { target: { value: 'hi' } });
  fireEvent.click(screen.getByRole('button', { name: 'Send' }));
  await screen.findByRole('button', { name: 'Stop' });
  expect(screen.queryByRole('button', { name: 'Retry' })).toBeNull();
  await act(async () => { reply.resolve({ role: 'assistant', content: 'hello', pictures: 0, prompts: [], citations: [], tools: [], at: 4 }); });
  await screen.findByRole('button', { name: 'Retry' });
});

const report = (used: number, more = {}) => ({ limit: 10_000, used, askAt: 0.7, fullAt: 0.95, parts: { conversation: used - 3000, pictures: 0, summary: 0, instructions: 3000, work: 0, search: 0 }, canCompact: true, canContinue: true, ...more });
const NEW = 'a0000000-0000-4000-8000-000000000002';
const compacted = { upto: 0, summary: 'They want a fox.', fromTitle: old.title };
/** Rust's side of a long chat: held back until a choice is sent, then answered. */
function longChat(share: ReturnType<typeof report>, answer?: (request: any) => Promise<unknown>) {
  const base = vi.mocked(invoke).getMockImplementation()!;
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    const a = args as Record<string, any>;
    if (command === 'native_chat_context') return share;
    if (command === 'native_chat_send') {
      if (!a.request.longChat) { a.onEvent.onmessage({ event: 'long', report: share }); throw 'The chat is long'; }
      if (answer) return answer(a.request);
      a.onEvent.onmessage({ event: 'chat', id: a.request.longChat === 'new' ? NEW : ID, title: 't', compacted: a.request.longChat === 'new' ? compacted : a.request.longChat === 'compact' ? { upto: 1, summary: 'Asked about LTX.' } : null });
      return { role: 'assistant', content: 'A fox.', pictures: 0, prompts: [], citations: [], tools: [], at: 3 };
    }
    return base(command, args);
  });
}
async function sendIntoOldChat(picture = false) {
  render(<I18nProvider><Chat endpoint="http://127.0.0.1:8188" root="/env" onSend={vi.fn()}/></I18nProvider>);
  fireEvent.click(await screen.findByRole('button', { name: old.title }));
  await screen.findByText('flowing paragraph');
  if (picture) {
    fireEvent.change(document.querySelector('[data-chat-picture]')!, { target: { files: [new File([new Uint8Array([137, 80, 78, 71])], 'fox.png', { type: 'image/png' })] } });
    await waitFor(() => expect(document.querySelectorAll('.chat-pic')).toHaveLength(1));
  }
  fireEvent.change(screen.getByRole('textbox', { name: 'Message' }), { target: { value: 'draw a fox' } });
  fireEvent.click(screen.getByRole('button', { name: 'Send' }));
}
const choices = () => [...document.querySelectorAll('[data-chat-long-choice]')].map(b => b.getAttribute('data-chat-long-choice'));
const box = () => screen.getByRole('textbox', { name: 'Message' }) as HTMLTextAreaElement;

it.each([[6_999, 'ok', '69'], [7_000, 'high', '70'], [9_499, 'high', '94'], [9_500, 'full', '95']])('the ring at %i of 10000 tokens is %s', async (used, level, percent) => {
  longChat(report(used));
  render(<I18nProvider><Chat endpoint="http://127.0.0.1:8188" root="/env" onSend={vi.fn()}/></I18nProvider>);
  const ring = await waitFor(() => { const r = document.querySelector('[data-chat-ring]'); expect(r).not.toBeNull(); return r!; });
  expect(ring.getAttribute('data-chat-ring')).toBe(level);
  expect(ring.getAttribute('aria-label')).toContain(percent);
  expect(ring.getAttribute('tabindex')).toBe('0');
  expect(ring.querySelector('[role="tooltip"]')!.textContent).toMatch(/estimate/i);
});

it('the ring says so when the server has not told the context size', async () => {
  longChat(report(9_900, { limit: null, canCompact: false, canContinue: false }));
  render(<I18nProvider><Chat endpoint="http://127.0.0.1:8188" root="/env" onSend={vi.fn()}/></I18nProvider>);
  await waitFor(() => expect(document.querySelector('[data-chat-ring]')?.getAttribute('data-chat-ring')).toBe('unknown'));
  expect(document.querySelector('.chat-ring-fill')).toBeNull();
  expect(document.querySelector('[data-chat-ring]')!.textContent).not.toContain('%');
});

it('Cancel on the long-chat question gives the message and picture back', async () => {
  longChat(report(7_200));
  await sendIntoOldChat(true);
  await waitFor(() => expect(choices()).toEqual(['keep', 'compact', 'new']));
  fireEvent.click(document.querySelector('[data-chat-long-cancel]')!);
  await waitFor(() => expect(document.querySelector('[data-chat-long]')).toBeNull());
  expect(box().value).toBe('draw a fox');
  expect(document.querySelectorAll('.chat-pic')).toHaveLength(1);
  expect(document.querySelectorAll('[data-chat-msg="user"]')).toHaveLength(1);
  expect(sends()).toHaveLength(1);
  expect(screen.queryByRole('alert')).toBeNull();
});

it('Keep going sends the same message and is not asked again below the full mark', async () => {
  longChat(report(7_200));
  await sendIntoOldChat(true);
  await waitFor(() => expect(choices()).toHaveLength(3));
  fireEvent.click(document.querySelector('[data-chat-long-choice="keep"]')!);
  await screen.findByText('A fox.');
  expect(sends()[1]).toMatchObject({ id: ID, message: 'draw a fox', longChat: 'keep' });
  expect(sends()[1].pictures).toEqual(sends()[0].pictures);
  expect(box().value).toBe('');
  fireEvent.change(box(), { target: { value: 'and a hat' } });
  fireEvent.click(screen.getByRole('button', { name: 'Send' }));
  await waitFor(() => expect(sends()).toHaveLength(3));
  expect(sends()[2]).toMatchObject({ message: 'and a hat', longChat: 'keep' });
});

it('Stop before anything was saved gives the message and picture back', async () => {
  const base = vi.mocked(invoke).getMockImplementation()!;
  vi.mocked(invoke).mockImplementation(async (command, args) => { if (command === 'native_chat_send') throw 'Stopped. Nothing was changed.'; return base(command, args); });
  await sendIntoOldChat(true);
  expect((await screen.findByRole('alert')).textContent).toContain('Stopped');
  expect(box().value).toBe('draw a fox');
  expect(document.querySelectorAll('.chat-pic')).toHaveLength(1);
  expect(document.querySelectorAll('[data-chat-msg="user"]')).toHaveLength(1);
});

it('after compacting, a chat that was kept going is asked about again', async () => {
  let share = report(7_200);
  const base = vi.mocked(invoke).getMockImplementation()!;
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    const a = args as Record<string, any>;
    if (command === 'native_chat_context') return share;
    if (command === 'native_chat_send') {
      const choice = a.request.longChat;
      if (!choice || (choice === 'keep' && share.used >= 9_500)) { a.onEvent.onmessage({ event: 'long', report: share }); throw 'The chat is long'; }
      a.onEvent.onmessage({ event: 'chat', id: ID, title: 't' });
      return { role: 'assistant', content: 'A fox.', pictures: 0, prompts: [], citations: [], tools: [], at: 3 };
    }
    return base(command, args);
  });
  const say = (text: string) => { fireEvent.change(box(), { target: { value: text } }); fireEvent.click(screen.getByRole('button', { name: 'Send' })); };
  await sendIntoOldChat();
  await waitFor(() => expect(choices()).toHaveLength(3));
  fireEvent.click(document.querySelector('[data-chat-long-choice="keep"]')!);
  await screen.findByText('A fox.');
  share = report(9_600);
  say('more');
  await waitFor(() => expect(choices()).toEqual(['compact', 'new']));
  fireEvent.click(document.querySelector('[data-chat-long-choice="compact"]')!);
  await waitFor(() => expect(sends()).toHaveLength(4));
  await screen.findByRole('button', { name: 'Send' });
  share = report(7_200);
  say('later');
  await waitFor(() => expect(choices()).toHaveLength(3));
  expect(sends()[4].longChat).toBeUndefined();
});

it('a full chat does not offer Keep going; compacting marks where the summary starts', async () => {
  longChat(report(9_600));
  await sendIntoOldChat();
  await waitFor(() => expect(choices()).toEqual(['compact', 'new']));
  fireEvent.click(document.querySelector('[data-chat-long-choice="compact"]')!);
  await screen.findByText('A fox.');
  expect(document.querySelector('[data-chat-compacted]')!.textContent).toContain('Asked about LTX.');
  expect(document.querySelectorAll('[data-chat-msg]')).toHaveLength(4);
});

it('continuing in a new chat shows only the new message under the summary', async () => {
  longChat(report(9_600));
  await sendIntoOldChat();
  await waitFor(() => expect(choices()).toHaveLength(2));
  fireEvent.click(document.querySelector('[data-chat-long-choice="new"]')!);
  await screen.findByText('A fox.');
  expect(screen.queryByText('flowing paragraph')).toBeNull();
  expect(document.querySelectorAll('[data-chat-msg]')).toHaveLength(2);
  expect(document.querySelector('[data-chat-compacted]')!.textContent).toContain('They want a fox.');
  fireEvent.change(box(), { target: { value: 'more' } });
  fireEvent.click(screen.getByRole('button', { name: 'Send' }));
  await waitFor(() => expect(sends()).toHaveLength(3));
  expect(sends()[2].id).toBe(NEW);
});

it('a summary that fails gives the message back and says why', async () => {
  longChat(report(9_600), async () => { throw 'The summary could not be written'; });
  await sendIntoOldChat(true);
  await waitFor(() => expect(choices()).toHaveLength(2));
  fireEvent.click(document.querySelector('[data-chat-long-choice="compact"]')!);
  expect((await screen.findByRole('alert')).textContent).toContain('The summary could not be written');
  expect(box().value).toBe('draw a fox');
  expect(document.querySelectorAll('.chat-pic')).toHaveLength(1);
});

it('Retry in a long chat is asked too, and Cancel leaves the box alone', async () => {
  longChat(report(7_200));
  render(<I18nProvider><Chat endpoint="http://127.0.0.1:8188" root="/env" onSend={vi.fn()}/></I18nProvider>);
  fireEvent.click(await screen.findByRole('button', { name: old.title }));
  fireEvent.change(box(), { target: { value: 'half a thought' } });
  fireEvent.click(await screen.findByRole('button', { name: 'Retry' }));
  await waitFor(() => expect(choices()).toHaveLength(3));
  fireEvent.click(document.querySelector('[data-chat-long-cancel]')!);
  await waitFor(() => expect(document.querySelector('[data-chat-long]')).toBeNull());
  expect(box().value).toBe('half a thought');
  await screen.findByText('flowing paragraph');
  fireEvent.click(await screen.findByRole('button', { name: 'Retry' }));
  await waitFor(() => expect(choices()).toHaveLength(3));
  fireEvent.click(document.querySelector('[data-chat-long-choice="compact"]')!);
  await screen.findByText('A fox.');
  expect(sends()[2]).toMatchObject({ retry: true, longChat: 'compact' });
  expect(box().value).toBe('half a thought');
});
