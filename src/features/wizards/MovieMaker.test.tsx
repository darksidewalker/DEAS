import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { I18nProvider } from '../../i18n/I18nProvider';
import { MovieMaker } from './MovieMaker';
import { addMedia, addScene, completeItem, failItem, newMovie, setRemake, setBrief, setMix, setMusicFile, setSceneInputs } from '../../lib/movieManifest';
import { setMusicOn, setMusicPrompt } from '../../lib/movieMusic';
import { movieSize } from '../../lib/movieRender';
import { applyPlan } from '../../lib/movieStory';
import * as assembleRun from '../../lib/movieAssembleRun';
import { revealTarget } from '../../lib/search';

vi.mock('@tauri-apps/api/webview', () => ({ getCurrentWebview: () => ({ onDragDropEvent: async () => () => {} }) }));
vi.mock('../../lib/movieAssembleRun', () => ({ realAssembleDeps: vi.fn(), stopAssemblyJob: vi.fn() }));
vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(), isTauri: () => true, convertFileSrc: (p: string) => `asset://${p}`, Channel: class { onmessage: (e: unknown) => void = () => undefined; } }));

let stored: Record<string, string>;
let picks: string[];
let checkReply: { id: string; kind: string; path: string }[] = [];
const calls = (name: string) => vi.mocked(invoke).mock.calls.filter(([c]) => c === name).map(([, a]) => a as Record<string, unknown>);
const view = () => render(<I18nProvider><MovieMaker/></I18nProvider>);
const q = (sel: string) => document.querySelector(sel) as HTMLElement;
/** Selects a scene card on the timeline; its editor then shows below the cards. */
const pick = (id: string) => fireEvent.click(q(`[data-movie-scene-card="${id}"]`));
/** An element of a scene's editor (selecting that scene first). */
const inScene = (id: string, sel: string) => { pick(id); return document.querySelector(`[data-movie-segment="${id}"] ${sel}`) as HTMLButtonElement; };
/** Opens the music or film card's settings panel. */
const openCard = (kind: 'music' | 'film') => fireEvent.click(q(`[data-movie-${kind}-card]`));
const stateOf = (id: string) => document.querySelector(`[data-movie-scene-card="${id}"] [data-movie-scene-state]`)!.textContent;

beforeEach(() => {
  localStorage.clear(); localStorage.setItem('deas.locale.v1', 'en'); stored = {}; picks = []; checkReply = []; reviewIssues = [];
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    const a = args as Record<string, any>;
    if (command === 'native_movie_list') return { movies: Object.entries(stored).map(([id, text]) => { const m = JSON.parse(text); return { id, title: m.title, items: m.items.length, targetSeconds: m.targetSeconds, updated: 1 }; }), damaged: 0 };
    if (command === 'native_movie_save') { const m = JSON.parse(a.manifest); stored[m.id] = a.manifest; return m.id; }
    if (command === 'native_movie_open') return stored[a.id];
    if (command === 'native_movie_check') return { missing: checkReply, checked: 1, truncated: false };
    if (command === 'native_analysis_pick') return picks.shift() ?? null;
    throw new Error('unexpected ' + String(command));
  });
});
afterEach(() => { cleanup(); vi.clearAllMocks(); });

it('edits the brief and the scenes timeline (+, −, lengths), saves, and reopens without starting anything', async () => {
  view();
  await waitFor(() => expect(q('[data-movie-none]')).toBeTruthy());
  fireEvent.change(q('[data-movie-title]'), { target: { value: 'Chase' } });
  expect(q('[data-movie-seconds]')).toBeNull(); // no total-length input: the length is the sum of the scenes
  // The aspect list is Generate's (Settings → resolution), with auto and without custom.
  const choices = [...q('[data-movie-aspect]').querySelectorAll('option')].map(o => (o as HTMLOptionElement).value);
  expect(choices).toContain('21:9'); expect(choices).toContain('auto'); expect(choices).not.toContain('custom');
  fireEvent.change(q('[data-movie-aspect]'), { target: { value: 'auto' } });
  expect(q('[data-movie-aspect-auto]')).toBeTruthy();
  fireEvent.change(q('[data-movie-aspect]'), { target: { value: '9:16' } });
  fireEvent.change(q('[data-movie-story]'), { target: { value: 'Anna runs.' } });
  expect(q('[data-movie-scenes-empty]')).toBeTruthy();
  expect(q('[data-movie-scene-remove]')).toBeNull(); // no − button: each card has its own ×
  fireEvent.click(q('[data-movie-scene-add]'));
  fireEvent.click(q('[data-movie-scene-add]'));
  expect([...document.querySelectorAll('[data-movie-scene-card]')].map(c => c.getAttribute('data-movie-scene-card'))).toEqual(['seg-1', 'seg-2']);
  expect(q('[data-movie-scene-card="seg-2"]').getAttribute('aria-pressed')).toBe('true'); // the new scene is selected
  expect(q('[data-movie-length]').textContent).toContain('Length 10 s');
  fireEvent.change(inScene('seg-2', '[data-movie-seg-seconds]'), { target: { value: '7' } });
  fireEvent.change(inScene('seg-2', '[data-movie-seg-prompt]'), { target: { value: 'Anna in a red coat runs' } });
  expect(q('[data-movie-length]').textContent).toContain('Length 12 s');
  expect(q('[data-movie-scene-card="seg-1"] [data-scene-no-inputs]')).toBeTruthy();
  // + inserts after the selected scene; the × on a card removes that card (the open panel moves to its neighbour).
  pick('seg-1'); fireEvent.click(q('[data-movie-scene-add]'));
  expect([...document.querySelectorAll('[data-movie-scene-card]')].map(c => c.getAttribute('data-movie-scene-card'))).toEqual(['seg-1', 'seg-3', 'seg-2']);
  expect(document.querySelectorAll('[data-movie-scene-remove]')).toHaveLength(3);
  expect(q('[data-movie-scene-remove="seg-3"]').getAttribute('aria-label')).toBe('Remove Scene 2');
  fireEvent.click(q('[data-movie-scene-remove="seg-3"]'));
  expect(q('[data-movie-scene-card="seg-2"]').getAttribute('aria-pressed')).toBe('true');
  expect([...document.querySelectorAll('[data-movie-scene-card]')].map(c => c.getAttribute('data-movie-scene-card'))).toEqual(['seg-1', 'seg-2']);
  fireEvent.click(q('[data-movie-save]'));
  await waitFor(() => expect(calls('native_movie_save')).toHaveLength(1));
  const saved = JSON.parse(calls('native_movie_save')[0].manifest as string);
  expect([saved.title, saved.targetSeconds, saved.aspect, saved.items[0].text]).toEqual(['Chase', 12, '9:16', 'Anna runs.']);
  expect(saved.items.filter((i: any) => i.kind === 'segment').map((i: any) => [i.id, i.seconds, i.text])).toEqual([['seg-1', 5, ''], ['seg-2', 7, 'Anna in a red coat runs']]);
  await waitFor(() => expect(q('[data-movie-note]')).toBeTruthy());
  // Fresh movie, then reopen the saved one: only list/open/save/check commands ran, no job command.
  fireEvent.click(q('[data-movie-new]'));
  await waitFor(() => expect((q('[data-movie-title]') as HTMLInputElement).value).toBe(''));
  fireEvent.click(await waitFor(() => { const b = q(`[data-movie-open="${saved.id}"]`); expect(b).toBeTruthy(); return b; }));
  await waitFor(() => expect((q('[data-movie-title]') as HTMLInputElement).value).toBe('Chase'));
  expect(document.querySelectorAll('[data-movie-scene-card]')).toHaveLength(2);
  const used = new Set(vi.mocked(invoke).mock.calls.map(([c]) => c));
  expect([...used].sort()).toEqual(['native_movie_check', 'native_movie_list', 'native_movie_open', 'native_movie_save']);
});

it('there is no lock switch and no continue checkbox: the transition into a scene is chosen on the chip between two cards', async () => {
  view();
  fireEvent.click(q('[data-movie-scene-add]')); fireEvent.click(q('[data-movie-scene-add]'));
  pick('seg-1');
  expect(q('[data-movie-seg-lock]')).toBeNull();
  expect(q('[data-movie-seg-continuous]')).toBeNull();
  expect(q('[data-movie-transition="seg-1"]')).toBeNull(); // the first scene has no transition
  const chip = q('[data-movie-transition="seg-2"]') as HTMLSelectElement;
  expect([chip.value, [...chip.options].map(o => o.value)]).toEqual(['cut', ['seamless', 'cut', 'blend:0.5', 'blend:1', 'blend:2']]);
  fireEvent.change(chip, { target: { value: 'blend:1' } });
  expect(q('[data-movie-boundary="seg-2"]').className).toContain('is-blend');
  fireEvent.change(chip, { target: { value: 'seamless' } });
  expect(q('[data-movie-boundary="seg-2"]').className).toContain('is-seamless');
  fireEvent.click(q('[data-movie-save]'));
  await waitFor(() => expect(calls('native_movie_save')).toHaveLength(1));
  const saved = JSON.parse(calls('native_movie_save')[0].manifest as string);
  expect(saved.items.find((i: any) => i.id === 'seg-2')).toMatchObject({ continuous: true });
  expect(saved.items.find((i: any) => i.id === 'seg-2').blend).toBeUndefined();
});

it('scene inputs come from Generate\'s own media panel and role bar, limited by the H3 capabilities, each marked by kind', async () => {
  const entries = [{ name: 'anna.png', path: '/in/anna.png', kind: 'file', media: 'image', symlink: false, size: 1, modified: 2 },
    { name: 'song.wav', path: '/in/song.wav', kind: 'file', media: 'audio', symlink: false, size: 1, modified: 1 }];
  const previous = vi.mocked(invoke).getMockImplementation()!;
  vi.mocked(invoke).mockImplementation(async (command, args) => command === 'native_media_list' ? { path: '/in', parent: '/', entries, truncated: false }
    : command === 'native_media_thumbnail' ? (args as any).path : previous(command, args));
  Object.defineProperty(HTMLDialogElement.prototype, 'showModal', { configurable: true, value: function (this: HTMLDialogElement) { this.open = true; } });
  Object.defineProperty(HTMLDialogElement.prototype, 'close', { configurable: true, value: function (this: HTMLDialogElement) { this.open = false; } });
  render(<I18nProvider><MovieMaker mediaRoots={{ input: '/in', output: '/out' }}/></I18nProvider>);
  fireEvent.click(q('[data-movie-scene-add]'));
  fireEvent.click(inScene('seg-1', '[data-movie-scene-inputs-open]'));
  const dialog = await waitFor(() => { const d = document.querySelector('dialog[open]') as HTMLElement; expect(d).toBeTruthy(); return d; });
  fireEvent.click(await waitFor(() => { const b = dialog.querySelector('[title="anna.png"], [aria-label="anna.png"]') ?? [...dialog.querySelectorAll('button')].find(x => x.textContent?.includes('anna.png')); expect(b).toBeTruthy(); return b as HTMLElement; }));
  // H3: a picture can be a reference or a frame; assign it as a reference.
  const role = dialog.querySelector('[data-video-roles] select') as HTMLSelectElement;
  expect([...role.options].map(o => o.value)).toEqual(['first', 'last', 'both', 'reference']);
  fireEvent.change(role, { target: { value: 'reference' } });
  fireEvent.click(dialog.querySelector('[data-video-role="reference"]')!);
  // H3 does not mix frames with references (family.video.mixReferences): with a reference set, a frame role is refused with the reason.
  fireEvent.change(role, { target: { value: 'first' } });
  expect((dialog.querySelector('[data-video-role="first"]') as HTMLButtonElement).disabled).toBe(true);
  // A sound file can only be a reference on H3.
  fireEvent.click(await waitFor(() => { const b = [...dialog.querySelectorAll('button')].find(x => x.textContent?.includes('song.wav') || x.getAttribute('title') === 'song.wav' || x.getAttribute('aria-label') === 'song.wav'); expect(b).toBeTruthy(); return b as HTMLElement; }));
  const role2 = dialog.querySelector('[data-video-roles] select') as HTMLSelectElement;
  expect([...role2.options].map(o => o.value)).toEqual(['reference']);
  fireEvent.click(dialog.querySelector('[data-video-role="reference"]')!);
  fireEvent.click(within(dialog).getByRole('button', { name: 'Close' }));
  expect(q('[data-movie-scene-card="seg-1"] [data-scene-mark="image"]')).toBeTruthy();
  expect(q('[data-movie-scene-card="seg-1"] [data-scene-mark="audio"]')).toBeTruthy();
  fireEvent.click(q('[data-movie-save]'));
  await waitFor(() => expect(calls('native_movie_save')).toHaveLength(1));
  const saved = JSON.parse(calls('native_movie_save')[0].manifest as string);
  expect(saved.items.find((i: any) => i.id === 'seg-1').inputs).toEqual({ refs: [{ path: '/in/anna.png', media: 'image', mediaMode: 'video', second: 0, strength: 1 }, { path: '/in/song.wav', media: 'audio', mediaMode: 'video', second: 0, strength: 1 }] });
});

it('a damaged or newer movie file is reported and the current movie stays', async () => {
  const bad = JSON.stringify({ ...newMovie('movie-x', 'Old'), version: 2 });
  stored['movie-x'] = bad;
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === 'native_movie_list') return { movies: [{ id: 'movie-x', title: 'Old', items: 1, targetSeconds: 30, updated: 1 }], damaged: 2 };
    if (command === 'native_movie_open') return stored[(args as any).id];
    return null;
  });
  view();
  fireEvent.change(q('[data-movie-title]'), { target: { value: 'Keep' } });
  vi.spyOn(window, 'confirm').mockReturnValue(true);
  await waitFor(() => expect(q('[data-movie-damaged]')).toBeTruthy());
  fireEvent.click(q('[data-movie-open="movie-x"]'));
  await waitFor(() => expect(q('[data-movie-error]')).toBeTruthy());
  expect((q('[data-movie-title]') as HTMLInputElement).value).toBe('Keep');
});

const answer = JSON.stringify({ lore: 'A chase at dusk.', segments: [
  { title: 'Start', prompt: 'Wide shot, Anna runs', seconds: 10, continuous: false, dialogue: [{ speaker: 'Anna', line: 'Stop!' }] },
  { title: 'Catch', prompt: 'Close up of Anna', seconds: 5, continuous: true },
] });
let llmReply: string, llmBase: string, generated: Record<string, any>[];
/** What the fake continuity review reports (scene numbers are 1-based). */
let reviewIssues: { scene: number; problem: string }[] = [];
const planMock = (models: unknown[]) => vi.mocked(invoke).mockImplementation(async (command, args) => {
  const a = args as Record<string, any>;
  if (command === 'native_movie_list') return { movies: [], damaged: 0 };
  // Prompt Forge's LLM configuration lives under the environment root, never the models folder.
  if (command.startsWith('native_llm_') && a.root !== '/env') throw new Error(`LLM asked under ${a.root}`);
  if (command === 'native_llm_models') return { models, warnings: [] };
  if (command === 'native_llm_read') return { provider: 'ollama', baseUrl: llmBase };
  if (command === 'native_llm_generate') { generated.push(a); return { text: stepReply(a.request), backend: a.request.model.provider }; }
  if (command === 'native_logs_movie_notice') return null;
  throw new Error('unexpected ' + String(command));
});
/**
 * A fake planner: `llmReply` is the whole plan, and each step of the stepped planner gets its part of it — the outline (beats from the
 * prompts), one scene at a time (by "Scene n of m"), the music. A reply that is not a plan is returned as it is to every step.
 */
const stepReply = (req: { system: string; prompt: string }): string => {
  let whole: any;
  try { whole = JSON.parse(llmReply.slice(llmReply.indexOf('{'), llmReply.lastIndexOf('}') + 1)); } catch { return llmReply; }
  if (!whole || !Array.isArray(whole.segments)) return llmReply;
  if (req.system.includes('first of several steps')) return JSON.stringify({ lore: whole.lore, ...(whole.style ? { style: whole.style } : {}), cast: whole.cast ?? [], segments: whole.segments.map(({ prompt, entry: _e, exit: _x, dialogue: _d, ...rest }: any) => ({ ...rest, beat: prompt })) });
  const n = /THIS SCENE (\d+) of \d+/.exec(req.prompt);
  if (req.system.includes('continuity supervisor')) return JSON.stringify({ issues: reviewIssues });
  if (req.system.includes('You write one scene') && n) { const x = whole.segments[Number(n[1]) - 1]; return JSON.stringify({ prompt: x.prompt, ...(x.entry ? { entry: x.entry } : {}), ...(x.exit ? { exit: x.exit } : {}), dialogue: x.dialogue ?? [] }); }
  if (req.system.includes('film composer')) return JSON.stringify({ music: whole.music ?? {} });
  return llmReply;
};
/** Runs a stepped plan to its proposal: the outline appears, Approve outline · write the scenes asks for every scene, then the proposal is shown. */
/** Sets *Film length* to what the fake plan adds up to, so the planner's lengths are kept as they are (no fitting). */
const wantReply = () => {
  let whole: any; try { whole = JSON.parse(llmReply.slice(llmReply.indexOf('{'), llmReply.lastIndexOf('}') + 1)); } catch { return; }
  const sum = (whole?.segments ?? []).reduce((a: number, x: any) => a + (x.seconds ?? 0), 0);
  if (sum > 0 && q('[data-movie-wanted-seconds]')) fireEvent.change(q('[data-movie-wanted-seconds]'), { target: { value: String(sum) } });
};
const planAll = async (button: string) => {
  if (button === '[data-movie-plan-run]') wantReply();
  fireEvent.click(q(button));
  await waitFor(() => expect(q('[data-movie-outline-write]')).toBeTruthy());
  fireEvent.click(q('[data-movie-outline-write]'));
  await waitFor(() => expect(q('[data-movie-plan-apply]')).toBeTruthy());
};
const prepare = async (music = true) => {
  render(<I18nProvider><MovieMaker root="/env"/></I18nProvider>);
  fireEvent.change(q('[data-movie-story]'), { target: { value: 'Anna runs.' } });
  if (music) fireEvent.click(q('[data-movie-music-on]'));
  await waitFor(() => expect(q('[data-movie-llm]')).toBeTruthy());
};

it('plans locally, shows the diff, applies it and shows the real H3 durations without any confirmation', async () => {
  llmReply = 'Sure!\n```json\n' + answer + '\n```'; llmBase = 'http://127.0.0.1:11434'; generated = [];
  planMock([{ id: 'qwen.gguf', provider: 'local', name: 'qwen' }]);
  await prepare();
  wantReply();
  fireEvent.click(q('[data-movie-plan-run]'));
  // Step 1, the outline: one request with the idea; it is shown for approval before any scene is written.
  await waitFor(() => expect(q('[data-movie-outline]')).toBeTruthy());
  expect(q('[data-movie-remote]')).toBeNull();
  // More scenes than the length needs: asked once more, then kept.
  expect(generated).toHaveLength(2);
  expect(generated[1].request.prompt).toContain('would be enough');
  expect(generated[0].request.model).toEqual({ id: 'qwen.gguf', provider: 'local' });
  expect(generated[0].request.prompt).toContain('Story:\nAnna runs.');
  expect(generated[0].request.system).toContain('"beat"');
  expect(generated[0].request.contextTokens).toBe(8192);
  expect(generated[0].request.json).toBe(true); // Ollama/local constrain the answer to JSON
  expect(q('[data-movie-outline-scenes]').textContent).toContain('Wide shot, Anna runs');
  // The two write buttons say what they do: plan from your own scenes vs. approve this outline and write it out.
  expect(q('[data-movie-plan-write]').textContent).toBe('Plan from my scenes');
  expect(q('[data-movie-outline-write]').textContent).toBe('Approve outline · write the scenes (2)');
  expect(q('[data-movie-plan-diff]')).toBeNull();
  // Step 2 and 3: every scene on its own (the next scene's beat and the cast come along), then the music; then the full proposal.
  fireEvent.click(q('[data-movie-outline-write]'));
  await waitFor(() => expect(q('[data-movie-plan-diff]')).toBeTruthy());
  const step = (g: Record<string, any>) => /THIS SCENE (\d+) of/.exec(g.request.prompt)?.[1] ?? (g.request.system.includes('composer') ? 'music' : g.request.system.includes('continuity supervisor') ? 'review' : 'outline');
  expect(generated.map(step)).toEqual(['outline', 'outline', '1', '2', 'review', 'music']);
  generated = generated.slice(1);
  expect(generated[1].request.system).toContain('which makes picture and sound');
  expect(generated[1].request.system).toContain('one ongoing cinematic story');
  expect(generated[1].request.prompt).toContain('This is the opening shot');
  // The next scene is seamless: scene 1 must end on a state scene 2 can continue.
  expect(generated[1].request.prompt).toContain('Next scene "Catch" (seamless (the same take continues, no cut)): Close up of Anna');
  expect(generated[1].request.prompt).toContain('The next scene continues this shot SEAMLESSLY');
  // Scene 2 knows how scene 1 was written and that it starts on its last frame.
  expect(generated[2].request.prompt).toContain('The transition into this scene is SEAMLESS');
  expect(generated[2].request.prompt).toContain('As it was written: Wide shot, Anna runs');
  expect(generated[2].request.prompt).toContain('This is the last scene: resolve the story.');
  expect(generated[3].request.prompt).toContain('2. "Catch" (seamless (the same take continues, no cut))');
  expect(q('[data-movie-outline]')).toBeNull();
  expect(q('[data-movie-plan-diff]').textContent).toContain('2 new');
  fireEvent.click(q('[data-movie-plan-apply]'));
  expect(document.querySelectorAll('[data-movie-scene-card]')).toHaveLength(2);
  expect(inScene('seg-1', '[data-movie-seg-line]').textContent).toBe('Anna: Stop!');
  expect(q('[data-movie-lore]')).toBeTruthy();
  // 10 s new take → 243 frames = 10.13 s; 5 s continued → 119 frames = 4.96 s; the length is the sum of the scenes.
  expect(inScene('seg-1', '[data-movie-seg-actual]').textContent).toContain('10.13');
  expect(q('[data-movie-length]').textContent).toContain('Length 15 s');
  expect(q('[data-movie-transition="seg-1"]')).toBeNull();
  expect((q('[data-movie-transition="seg-2"]') as HTMLSelectElement).value).toBe('seamless');
  fireEvent.change(inScene('seg-2', '[data-movie-seg-seconds]'), { target: { value: '4' } });
  expect(q('[data-movie-length]').textContent).toContain('Length 14 s');
});

it('writes my own scenes: keeps their number, lengths and inputs and only fills the text', async () => {
  llmReply = JSON.stringify({ lore: 'Dusk.', segments: [{ title: 'Run', prompt: 'Anna in a red coat runs' }, { title: 'Hide', prompt: 'Ben hides', dialogue: [{ speaker: 'Ben', line: 'Here!' }] }] });
  llmBase = 'http://127.0.0.1:11434'; generated = [];
  planMock([{ id: 'qwen.gguf', provider: 'local', name: 'qwen' }]);
  await prepare();
  expect((q('[data-movie-plan-write]') as HTMLButtonElement).disabled).toBe(true); // needs scenes
  fireEvent.click(q('[data-movie-scene-add]')); fireEvent.click(q('[data-movie-scene-add]'));
  fireEvent.change(inScene('seg-1', '[data-movie-seg-seconds]'), { target: { value: '6' } });
  await planAll('[data-movie-plan-write]');
  expect(generated[0].request.system).toContain('exactly 2 segments');
  expect(generated).toHaveLength(4); // outline + two scenes + the continuity review; writing the user's scenes asks for no music
  expect(generated[0].request.prompt).toContain('1. 6s');
  fireEvent.click(q('[data-movie-plan-apply]'));
  expect([...document.querySelectorAll('[data-movie-scene-card]')].map(c => c.getAttribute('data-movie-scene-card'))).toEqual(['seg-1', 'seg-2']);
  expect((inScene('seg-1', '[data-movie-seg-seconds]') as unknown as HTMLInputElement).value).toBe('6');
  expect((inScene('seg-1', '[data-movie-seg-prompt]') as unknown as HTMLTextAreaElement).value).toBe('Anna in a red coat runs');
  expect(inScene('seg-2', '[data-movie-seg-line]').textContent).toBe('Ben: Here!');
});

it('an external server only gets the brief after the destination is confirmed; cancel sends nothing', async () => {
  llmReply = answer; llmBase = 'https://llm.example.org:8443/v1'; generated = [];
  planMock([{ id: 'gpt', provider: 'openai', name: 'gpt' }]);
  await prepare();
  fireEvent.click(q('[data-movie-plan-run]'));
  await waitFor(() => expect(q('[data-movie-remote]')).toBeTruthy());
  expect(q('[data-movie-remote]').textContent).toContain('llm.example.org:8443');
  expect(q('[data-movie-remote]').textContent).toContain('Your input files are not sent');
  expect(generated).toHaveLength(0);
  fireEvent.click(q('[data-movie-remote-cancel]'));
  expect(q('[data-movie-remote]')).toBeNull();
  expect(generated).toHaveLength(0);
  fireEvent.click(q('[data-movie-plan-run]'));
  await waitFor(() => expect(q('[data-movie-remote-send]')).toBeTruthy());
  fireEvent.click(q('[data-movie-remote-send]'));
  await waitFor(() => expect(q('[data-movie-outline-write]')).toBeTruthy());
  expect(generated).toHaveLength(1);
  fireEvent.click(q('[data-movie-outline-write]'));
  await waitFor(() => expect(q('[data-movie-plan-diff]')).toBeTruthy());
  expect(generated).toHaveLength(5);
  expect(calls('native_logs_movie_notice').map(c => c.operation)).toContain('plan-remote');
});

it('a loopback endpoint of an external provider needs no confirmation, and an unusable answer changes nothing', async () => {
  llmReply = 'I cannot do that.'; llmBase = 'http://localhost:11434'; generated = [];
  planMock([{ id: 'llama', provider: 'ollama', name: 'llama' }]);
  await prepare();
  fireEvent.click(q('[data-movie-plan-run]'));
  await waitFor(() => expect(q('[data-movie-plan-invalid]')).toBeTruthy());
  expect(q('[data-movie-remote]')).toBeNull();
  expect(q('[data-movie-story-stage]')).toBeNull();
  expect(calls('native_logs_movie_notice').map(c => c.operation)).toContain('plan-invalid');
});

it('planning is blocked with a reason when there is no model, no story or the brief is too long', async () => {
  llmReply = ''; llmBase = ''; generated = [];
  planMock([]);
  render(<I18nProvider><MovieMaker root="/env"/></I18nProvider>);
  await waitFor(() => expect(q('[data-movie-no-model]')).toBeTruthy());
  expect((q('[data-movie-plan-run]') as HTMLButtonElement).disabled).toBe(true);
  cleanup(); planMock([{ id: 'x', provider: 'local', name: 'x' }]);
  render(<I18nProvider><MovieMaker root="/env"/></I18nProvider>);
  await waitFor(() => expect(q('[data-movie-llm]')).toBeTruthy());
  expect(q('[data-movie-plan-blocked]').textContent).toContain('Write the story first');
  fireEvent.change(q('[data-movie-story]'), { target: { value: 'x'.repeat(7000) } });
  // The bound follows the chosen context window: too long for 4096 tokens, fine for the default 8192.
  expect(q('[data-movie-plan-blocked]')).toBeNull();
  fireEvent.change(q('[data-movie-llm-context]'), { target: { value: '4096' } });
  expect(q('[data-movie-plan-blocked]').textContent).toContain('longer than the planner can read with this context window');
  fireEvent.change(q('[data-movie-llm-context]'), { target: { value: '16384' } });
  expect(q('[data-movie-plan-blocked]')).toBeNull();
  expect(generated).toHaveLength(0);
});

const h3 = { category: 'diffusion_models', name: 'h3_turbo.safetensors', path: '/m/h3_turbo', size: 1, info: null, family: 'minimax-h3' };
const h3Base = { ...h3, name: 'h3_base.safetensors', path: '/m/h3_base' };
it('makes a cut shot through Generate, records the finished video, and blocks continued shots', async () => {
  llmReply = JSON.stringify({ lore: 'L', segments: [
    { title: 'Start', prompt: 'Anna runs', seconds: 10, continuous: false },
    { title: 'Catch', prompt: 'Close up', seconds: 4, continuous: true },
  ] }); llmBase = 'http://127.0.0.1:11434'; generated = [];
  planMock([{ id: 'q', provider: 'local', name: 'q' }]);
  const onPrepare = vi.fn();
  const ui = (outcome?: any, handoff?: number) => <I18nProvider><MovieMaker root="/env" models={[h3Base, h3] as any} onPrepare={onPrepare} outcome={outcome} handoff={handoff}/></I18nProvider>;
  const view = render(ui());
  fireEvent.change(q('[data-movie-story]'), { target: { value: 'Anna runs.' } });
  await waitFor(() => expect(q('[data-movie-llm]')).toBeTruthy());
  await planAll('[data-movie-plan-run]');
  fireEvent.click(q('[data-movie-plan-apply]'));
  expect([inScene('seg-1', '[data-movie-shot-make]').disabled, inScene('seg-2', '[data-movie-shot-make]').disabled]).toEqual([false, true]);
  expect((q('[data-movie-shot-model]') as HTMLSelectElement).value).toBe('h3_turbo.safetensors'); // the Turbo file is the default
  fireEvent.click(inScene('seg-1', '[data-movie-shot-make]'));
  expect(onPrepare).toHaveBeenCalledTimes(1);
  // The movie's own settings: the exact 16:9 H3 canvas Generate computes at the model's resolution, and the Turbo file's starting sampling.
  expect(onPrepare.mock.calls[0][0]).toMatchObject({ wizard: 'movie', strategy: 'seg-1', pipeline: 't2v', source: 'movie', run: true, seconds: 10, model: { path: '/m/h3_turbo' },
    size: { width: 1152, height: 672 }, sampling: { steps: 8, cfg: 1, sampler: 'euler', scheduler: 'simple' } });
  // Generate reports the run: first running, then the finished video becomes the shot's result.
  view.rerender(ui({ n: 1, run: { state: 'running', job: { id: 'j1' } } }, 1));
  await waitFor(() => expect(stateOf('seg-1')).toBe('making …'));
  view.rerender(ui({ n: 1, run: { state: 'succeeded', job: { id: 'j1' }, picture: { path: '/out/seg1.mp4', video: true, width: 1, height: 1, seed: 1, checkpoint: 'h3' } } }, 1));
  await waitFor(() => expect(document.querySelector('[data-movie-shot-video]')).toBeTruthy());
  expect(stateOf('seg-1')).toBe('made');
  expect(q('[data-movie-dirty]')).toBeTruthy();
  // A failed run marks the shot failed and shows the reason.
  fireEvent.click(inScene('seg-1', '[data-movie-shot-make]'));
  view.rerender(ui({ n: 2, run: { state: 'failed', error: 'out of memory' } }, 2));
  await waitFor(() => expect(q('[data-movie-shot-error]').textContent).toBe('out of memory'));
  expect(stateOf('seg-1')).toBe('failed');
});

it('without an H3 model the shot buttons are disabled with the reason', async () => {
  llmReply = ''; llmBase = ''; generated = [];
  planMock([]);
  const { container } = render(<I18nProvider><MovieMaker root="/env" models={[]} onPrepare={vi.fn()}/></I18nProvider>);
  expect(container.querySelector('[data-movie-shot-nomodel]')).toBeNull(); // no shots yet, so nothing to explain
});

const filmMovie = (done: boolean) => {
  let m = setBrief(newMovie('movie-f', 'Film'), { story: 's' });
  m = applyPlan(m, { lore: 'l', segments: [
    { title: 'A', prompt: 'a', seconds: 5, continuous: false, dialogue: [] },
    { title: 'B', prompt: 'b', seconds: 5, continuous: false, dialogue: [] },
  ] });
  return done ? ['seg-1', 'seg-2'].reduce((x, id) => completeItem(x, id, { outputId: `/out/${id}.mp4`, jobId: id, seconds: 5 }), m) : m;
};
const openFilm = async (m: ReturnType<typeof filmMovie>, endpoint = 'http://backend') => {
  stored[m.id] = JSON.stringify(m);
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === 'native_movie_list') return { movies: [{ id: m.id, title: m.title, items: m.items.length, targetSeconds: m.targetSeconds, updated: 1 }], damaged: 0 };
    if (command === 'native_movie_open') return stored[(args as any).id];
    if (command === 'native_movie_check') return { missing: checkReply, checked: 2, truncated: false };
    if (command === 'native_logs_movie_notice') return null;
    if (command === 'native_llm_models') return { models: [], warnings: [] };
    return null;
  });
  render(<I18nProvider><MovieMaker root="/env" endpoint={endpoint} models={[]} onPrepare={vi.fn()}/></I18nProvider>);
  fireEvent.click(await waitFor(() => { const b = q(`[data-movie-open="${m.id}"]`); expect(b).toBeTruthy(); return b; }));
  await waitFor(() => expect(q('[data-movie-film-card]')).toBeTruthy());
  openCard('film');
  await waitFor(() => expect(q('[data-movie-film]')).toBeTruthy());
};

it('names the shots that keep the film from being joined and disables the join', async () => {
  await openFilm(filmMovie(false));
  expect((q('[data-movie-film-run]') as HTMLButtonElement).disabled).toBe(true);
  expect(document.querySelectorAll('[data-movie-film-missing] li')).toHaveLength(2);
  expect(q('[data-movie-film-missing]').textContent).toContain('A: not made yet');
  expect(q('[data-movie-film-blocked]').textContent).toBe('Make every shot first.');
});

it('joins the finished shots through the Join recipe deps, records and plays the film, and logs it', async () => {
  const steps: string[] = [];
  vi.mocked(assembleRun.realAssembleDeps).mockReturnValue({
    inspect: async p => { steps.push('inspect ' + p); return { sourceId: 'id', blockers: [], durationSeconds: 5 }; },
    upload: async () => 'in.mp4', preflight: async () => ({ ok: true, issues: [], seconds: 9 }),
    epoch: async () => ({ epoch: 1, stopping: false }),
    run: async () => ({ id: 'jf', state: 'running', outputs: [] }),
    wait: async j => ({ ...j, state: 'succeeded', outputRoot: '/out', outputs: [{ filename: 'film.mp4', subfolder: 'video' }] }), stitch: async () => { throw new Error('no blend'); },
  });
  await openFilm(filmMovie(true));
  expect((q('[data-movie-film-run]') as HTMLButtonElement).disabled).toBe(false);
  fireEvent.click(q('[data-movie-film-run]'));
  await waitFor(() => expect(q('[data-movie-film-video]')).toBeTruthy());
  expect(steps).toEqual(['inspect /out/seg-1.mp4', 'inspect /out/seg-2.mp4']);
  expect(q('[data-movie-film-video] video').getAttribute('src')).toBe('asset:///out/video/film.mp4'); // Generate's preview player (HTML off Linux)
  expect(q('[data-movie-film-mismatch]').textContent).toContain('9 s but the shots add up to 10 s');
  expect(q('[data-movie-dirty]')).toBeTruthy();
  expect(calls('native_logs_movie_notice').map(c => c.operation)).toContain('join-done');
  expect(vi.mocked(assembleRun.realAssembleDeps).mock.calls[0][0]).toBe('http://backend');
});

it('a backend join that does not make the film falls back to the FFmpeg stitch; the finished film is shown in step 4 and can be opened or found', async () => {
  const stitched: unknown[] = [];
  vi.mocked(assembleRun.realAssembleDeps).mockReturnValue({
    inspect: async () => ({ sourceId: 'id', blockers: [], durationSeconds: 5 }), upload: async () => 'in.mp4', preflight: async () => ({ ok: true, issues: [], seconds: 10 }),
    epoch: async () => ({ epoch: 1, stopping: false }), run: async () => { throw new Error('Stale Workbench admission epoch'); }, wait: async j => j,
    stitch: async req => { stitched.push(req); return { path: '/out/video/film.mp4', seconds: 10 }; },
  });
  await openFilm(filmMovie(true));
  expect(q('[data-movie-result]')).toBeNull();
  fireEvent.click(q('[data-movie-film-run]'));
  await waitFor(() => expect(q('[data-movie-film-video]')).toBeTruthy());
  expect(stitched).toEqual([{ clips: ['/out/seg-1.mp4', '/out/seg-2.mp4'], blends: [null] }]);
  expect(q('[data-movie-note]').textContent).toBe('The film is ready. The backend join did not work (Stale Workbench admission epoch), so it was stitched with FFmpeg instead.');
  expect(calls('native_logs_movie_notice').map(c => c.operation)).toContain('join-fallback');
  // Step 4 shows the finished film; its player stays out of the way while the film panel shows the same film.
  expect(q('[data-movie-result]').textContent).toContain('The finished film');
  expect(q('[data-movie-result-video]')).toBeNull();
  fireEvent.click(q('[data-movie-panel-close]'));
  expect(q('[data-movie-result-video] video').getAttribute('src')).toBe('asset:///out/video/film.mp4');
  fireEvent.click(q('[data-movie-main="reveal"]'));
  expect(calls('native_media_reveal')).toEqual([{ path: '/out/video/film.mp4' }]);
  fireEvent.click(q('[data-movie-result-open]'));
  expect(q('[data-movie-film]')).toBeTruthy();
});

it('a refused join shows the reason, logs it, and records nothing', async () => {
  vi.mocked(assembleRun.realAssembleDeps).mockReturnValue({
    inspect: async () => ({ sourceId: 'id', blockers: [], durationSeconds: 5 }), upload: async () => 'in.mp4',
    preflight: async () => ({ ok: false, issues: ['audio rate differs'], seconds: 0 }),
    epoch: async () => ({ epoch: 1, stopping: false }), run: async () => { throw new Error('must not run'); }, wait: async j => j, stitch: async () => { throw new Error('no blend'); },
  });
  await openFilm(filmMovie(true));
  fireEvent.click(q('[data-movie-film-run]'));
  // The backend refused, so the FFmpeg stitch was tried too; both reasons are shown.
  await waitFor(() => expect(q('[data-movie-error]').textContent).toBe('audio rate differs (The FFmpeg stitch also failed: no blend)'));
  expect(q('[data-movie-film-video]')).toBeNull();
  expect(calls('native_logs_movie_notice').map(c => c.operation)).toContain('join-blocked');
});

it('reopening reports the clips and pictures that are gone and can mark the missing clips as not made', async () => {
  checkReply = [{ id: 'seg-1', kind: 'result', path: '/out/seg-1.mp4' }, { id: 'seg-2', kind: 'reference', path: '/pics/anna.png' }];
  await openFilm(filmMovie(true));
  await waitFor(() => expect(q('[data-movie-gone]')).toBeTruthy());
  const items = [...document.querySelectorAll('[data-movie-gone] li')].map(x => x.textContent);
  expect(items).toEqual(['A: the made clip “seg-1.mp4” is missing', 'B: the reference picture “anna.png” is missing']);
  expect(q('[data-movie-film-missing]')).toBeNull(); // both shots still look made until the user decides
  fireEvent.click(q('[data-movie-gone-mark]'));
  expect(q('[data-movie-film-missing]').textContent).toContain('A: not made yet');
  expect(q('[data-movie-gone-mark]')).toBeNull();
  expect(q('[data-movie-dirty]')).toBeTruthy();
  fireEvent.click(q('[data-movie-gone-dismiss]'));
  expect(q('[data-movie-gone]')).toBeNull();
});

it('nothing is reported when every referenced file is there', async () => {
  await openFilm(filmMovie(true));
  expect(q('[data-movie-gone]')).toBeNull();
});

const chainReply = JSON.stringify({ lore: 'L', segments: [
  { title: 'Start', prompt: 'Anna runs', seconds: 5, continuous: false },
  { title: 'Alley', prompt: 'Ben hides', seconds: 4, continuous: true },
  { title: 'Cut', prompt: 'Street', seconds: 5, continuous: false },
] });
const chainUi = async () => {
  llmReply = chainReply; llmBase = 'http://127.0.0.1:11434'; generated = [];
  planMock([{ id: 'q', provider: 'local', name: 'q' }]);
  const onPrepare = vi.fn();
  const ui = (outcome?: any, handoff?: number, busyReason?: string) => <I18nProvider><MovieMaker root="/env" models={[h3] as any} onPrepare={onPrepare} outcome={outcome} handoff={handoff} busyReason={busyReason}/></I18nProvider>;
  const view = render(ui());
  fireEvent.change(q('[data-movie-story]'), { target: { value: 'Anna runs.' } });
  await waitFor(() => expect(q('[data-movie-llm]')).toBeTruthy());
  await planAll('[data-movie-plan-run]');
  fireEvent.click(q('[data-movie-plan-apply]'));
  return { onPrepare, ui, view };
};
const vid = (path: string) => ({ path, video: true, width: 1, height: 1, seed: 1, checkpoint: 'h3' });

it('a chain is made from its first shot: one hand-over with the plan, each shot recorded as it finishes, busy until the last one', async () => {
  const { onPrepare, ui, view } = await chainUi();
  const make = (id: string) => inScene(id, '[data-movie-shot-make]');
  expect(['seg-1', 'seg-2', 'seg-3'].map(id => [make(id).textContent, make(id).disabled])).toEqual([['Make the chain (2 shots)', false], ['Make this shot', true], ['Make this shot', false]]);
  expect(make('seg-2').title).toBe('Made together with the first shot of its chain.');
  fireEvent.click(make('seg-1'));
  const h = onPrepare.mock.calls[0][0];
  expect(h).toMatchObject({ wizard: 'movie', strategy: 'seg-1', run: true, continuity: { shotIds: ['seg-1', 'seg-2'], plan: { outputMode: 'segment', steps: [{ id: 'seg-1' }, { id: 'seg-2' }] } } });
  view.rerender(ui({ n: 1, run: { state: 'running', step: { index: 0, shotId: 'seg-1', total: 2 } } }, 1));
  await waitFor(() => expect(stateOf('seg-1')).toBe('making …'));
  view.rerender(ui({ n: 1, run: { state: 'succeeded', job: { id: 'j1' }, picture: vid('/out/s1.mp4'), step: { index: 0, shotId: 'seg-1', total: 2 } } }, 1));
  await waitFor(() => expect(stateOf('seg-1')).toBe('made'));
  expect(stateOf('seg-2')).toBe('not made');
  expect(['seg-1', 'seg-2', 'seg-3'].every(id => make(id).disabled)).toBe(true); // still busy between the steps
  view.rerender(ui({ n: 1, run: { state: 'succeeded', job: { id: 'j2' }, picture: vid('/out/s2.mp4'), step: { index: 1, shotId: 'seg-2', total: 2 } } }, 1));
  await waitFor(() => expect(stateOf('seg-2')).toBe('made'));
  expect(make('seg-1').disabled).toBe(false);
  expect(['seg-1', 'seg-2'].map(id => { pick(id); return !!q('[data-movie-shot-video]'); })).toEqual([true, true]);
  expect(['seg-1', 'seg-2', 'seg-3'].map(id => inScene(id, '[data-movie-seg-actual]').textContent)).toEqual(['Will be made as 5.17 s', 'Will be made as 4.25 s', 'Will be made as 5.17 s']);
});

it('a failing step marks that shot failed, leaves the rest of the chain not made, and frees the buttons', async () => {
  const { ui, view } = await chainUi();
  fireEvent.click(inScene('seg-1', '[data-movie-shot-make]'));
  view.rerender(ui({ n: 1, run: { state: 'succeeded', picture: vid('/out/s1.mp4'), step: { index: 0, shotId: 'seg-1', total: 2 } } }, 1));
  await waitFor(() => expect(stateOf('seg-1')).toBe('made'));
  view.rerender(ui({ n: 1, run: { state: 'failed', error: 'out of memory', step: { index: 1, shotId: 'seg-2', total: 2 } } }, 1));
  await waitFor(() => expect(stateOf('seg-2')).toBe('failed'));
  expect(inScene('seg-2', '[data-movie-shot-error]').textContent).toBe('out of memory');
  expect(inScene('seg-1', '[data-movie-shot-make]').disabled).toBe(false);
  expect(stateOf('seg-3')).toBe('not made');
});

const scoredMovie = (filmDone: boolean) => {
  const m = filmMovie(true);
  return filmDone ? completeItem(m, 'final', { outputId: '/out/video/film.mp4', seconds: 10 }) : m;
};
let pickedMusic: string | null, mixed: Record<string, any>[], mixFail: boolean;
const openScored = async (m: ReturnType<typeof scoredMovie>) => {
  pickedMusic = '/music/bed.wav'; mixed = []; mixFail = false;
  stored[m.id] = JSON.stringify(m);
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    const a = args as Record<string, any>;
    if (command === 'native_movie_list') return { movies: [{ id: m.id, title: m.title, items: m.items.length, targetSeconds: m.targetSeconds, updated: 1 }], damaged: 0 };
    if (command === 'native_movie_open') return stored[a.id];
    if (command === 'native_movie_check') return { missing: [], checked: 1, truncated: false };
    if (command === 'native_llm_models') return { models: [], warnings: [] };
    if (command === 'native_movie_pick_music') return pickedMusic;
    if (command === 'native_movie_mix') { mixed.push(a.request); if (mixFail) throw new Error('MOVIE_MIX_FFMPEG'); return { path: '/out/video/film-scored.mp4', seconds: 10, ducked: true }; }
    return null;
  });
  render(<I18nProvider><MovieMaker root="/env" endpoint="http://backend" models={[]} onPrepare={vi.fn()}/></I18nProvider>);
  fireEvent.click(await waitFor(() => { const b = q(`[data-movie-open="${m.id}"]`); expect(b).toBeTruthy(); return b; }));
  await waitFor(() => expect(q('[data-movie-music-card]')).toBeTruthy());
  openCard('music');
  await waitFor(() => expect(q('[data-movie-music]')).toBeTruthy());
};

it('music bed: choose a track, adjust the mix, mix it onto the film, play the scored film', async () => {
  await openScored(scoredMovie(true));
  expect((q('[data-movie-music-run]') as HTMLButtonElement).disabled).toBe(true);
  expect(q('[data-movie-music-blocked]').textContent).toBe('Choose a music file first.');
  expect(q('[data-movie-mix="levelDb"]')).toBeNull(); // no settings before a track exists
  fireEvent.click(q('[data-movie-music-pick]'));
  await waitFor(() => expect(q('[data-movie-music-file]').textContent).toBe('bed.wav'));
  expect((q('[data-movie-mix="duckDb"]') as HTMLInputElement).value).toBe('12');
  fireEvent.change(q('[data-movie-mix="levelDb"]'), { target: { value: '-20' } });
  fireEvent.change(q('[data-movie-mix="duckDb"]'), { target: { value: '99' } });
  expect((q('[data-movie-mix="duckDb"]') as HTMLInputElement).value).toBe('30'); // clamped to the limit
  expect((q('[data-movie-music-run]') as HTMLButtonElement).disabled).toBe(false);
  fireEvent.click(q('[data-movie-music-run]'));
  await waitFor(() => expect(q('[data-movie-scored-video]')).toBeTruthy());
  expect(mixed).toEqual([{ film: '/out/video/film.mp4', music: '/music/bed.wav', levelDb: -20, duckDb: 30, fadeSeconds: 2 }]);
  expect(q('[data-movie-scored-video] video').getAttribute('src')).toBe('asset:///out/video/film-scored.mp4');
  expect(q('[data-movie-dirty]')).toBeTruthy();
  // Changing the level afterwards makes the scored film outdated and hides nothing silently.
  fireEvent.change(q('[data-movie-mix="levelDb"]'), { target: { value: '-18' } });
  expect(q('[data-movie-music-stale]')).toBeTruthy();
  expect(q('[data-movie-scored-video]')).toBeNull();
  fireEvent.click(q('[data-movie-music-clear]'));
  expect(q('[data-movie-music-file]')).toBeNull();
});

it('cancelling the chooser changes nothing; the mix says what is missing when the film is not joined yet', async () => {
  await openScored(scoredMovie(false));
  pickedMusic = null;
  fireEvent.click(q('[data-movie-music-pick]'));
  await waitFor(() => expect(calls('native_movie_pick_music')).toHaveLength(1));
  expect(q('[data-movie-music-file]')).toBeNull();
  pickedMusic = '/music/bed.wav';
  fireEvent.click(q('[data-movie-music-pick]'));
  await waitFor(() => expect(q('[data-movie-music-file]')).toBeTruthy());
  expect(q('[data-movie-music-blocked]').textContent).toBe('Join the shots into one film first.');
  expect((q('[data-movie-music-run]') as HTMLButtonElement).disabled).toBe(true);
});

it('a failed mix shows the error and records nothing', async () => {
  await openScored(scoredMovie(true));
  fireEvent.click(q('[data-movie-music-pick]'));
  await waitFor(() => expect(q('[data-movie-music-file]')).toBeTruthy());
  mixFail = true;
  fireEvent.click(q('[data-movie-music-run]'));
  await waitFor(() => expect(q('[data-movie-error]').textContent).toBe('MOVIE_MIX_FFMPEG'));
  expect(q('[data-movie-scored-video]')).toBeNull();
});

const ace = { category: 'checkpoints', name: 'ace-step-1-5-turbo.safetensors', path: '/m/ace_turbo', size: 1, info: null, family: 'ace-step-1-5-turbo' };
const yue = { category: 'checkpoints', name: 'yue2_3b.safetensors', path: '/m/yue2', size: 1, info: null, family: 'yue2' };
const openMusic = async (models: unknown[]) => {
  const m = scoredMovie(true);
  stored[m.id] = JSON.stringify(m);
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === 'native_movie_list') return { movies: [{ id: m.id, title: m.title, items: m.items.length, targetSeconds: m.targetSeconds, updated: 1 }], damaged: 0 };
    if (command === 'native_movie_open') return stored[(args as any).id];
    if (command === 'native_movie_check') return { missing: [], checked: 1, truncated: false };
    return null;
  });
  const onPrepare = vi.fn();
  const ui = (outcome?: any, handoff?: number) => <I18nProvider><MovieMaker root="/env" endpoint="http://backend" models={models as any} onPrepare={onPrepare} outcome={outcome} handoff={handoff}/></I18nProvider>;
  const view = render(ui());
  fireEvent.click(await waitFor(() => { const b = q(`[data-movie-open="${m.id}"]`); expect(b).toBeTruthy(); return b; }));
  await waitFor(() => expect(q('[data-movie-music-card]')).toBeTruthy());
  fireEvent.click(q('[data-movie-music-on]'));
  openCard('music');
  await waitFor(() => expect(q('[data-movie-music]')).toBeTruthy());
  return { onPrepare, ui, view };
};

it('music bed generation: needs a prompt, hands an instrumental ACE-Step draft of the film\'s length to Generate, and keeps the finished track as the music file', async () => {
  const { onPrepare, ui, view } = await openMusic([ace, yue]);
  expect(q('[data-movie-music-licence]')).toBeNull(); // ACE-Step first: no restriction note
  fireEvent.click(q('[data-movie-music-generate]'));
  expect(q('[data-movie-error]').textContent).toBe('Describe the music first.');
  expect(onPrepare).not.toHaveBeenCalled();
  fireEvent.change(q('[data-movie-music-prompt]'), { target: { value: 'calm piano' } });
  fireEvent.click(q('[data-movie-music-generate]'));
  expect(onPrepare.mock.calls[0][0]).toMatchObject({ wizard: 'movie', pipeline: 't2m', run: true, model: { path: '/m/ace_turbo' }, music: { style: 'instrumental, calm piano', lyrics: '', seconds: 10 } }); // no lyrics: the model is told that no voice is wanted
  expect(q('[data-movie-music-generate]').textContent).toBe('Generating …');
  view.rerender(ui({ n: 1, run: { state: 'running' } }, 1));
  expect((q('[data-movie-music-generate]') as HTMLButtonElement).disabled).toBe(true);
  view.rerender(ui({ n: 1, run: { state: 'succeeded', job: { id: 'jm' }, picture: { path: '/out/audio/bed.flac', audio: true, width: 0, height: 0, seed: 1, checkpoint: 'ace' } } }, 1));
  await waitFor(() => expect(q('[data-movie-music-file]').textContent).toBe('bed.flac'));
  expect((q('[data-movie-music-generate]') as HTMLButtonElement).disabled).toBe(false);
  expect(q('[data-movie-dirty]')).toBeTruthy();
  // The choose button still works and replaces the generated track.
  fireEvent.click(q('[data-movie-music-prepare]'));
  expect(onPrepare.mock.calls[1][0]).toMatchObject({ run: false });
});

it('a failed generation shows the reason; YuE2 comes with its licence note; no music model says so', async () => {
  const { ui, view } = await openMusic([yue]);
  expect(q('[data-movie-music-licence]').textContent).toContain('CC-BY-NC');
  fireEvent.change(q('[data-movie-music-prompt]'), { target: { value: 'x' } });
  fireEvent.click(q('[data-movie-music-generate]'));
  view.rerender(ui({ n: 1, run: { state: 'failed', error: 'out of memory' } }, 1));
  await waitFor(() => expect(q('[data-movie-music-error]').textContent).toBe('out of memory'));
  expect(q('[data-movie-music-file]')).toBeNull();
  cleanup();
  await openMusic([]);
  expect(q('[data-movie-music-nomodel]').textContent).toBe('No ACE-Step or YuE2 music model is installed.');
  expect((q('[data-movie-music-generate]') as HTMLButtonElement).disabled).toBe(true);
});

it('the music bed has its own LoRAs: only the chosen ACE-Step model\'s LoRA family is offered, they ride the hand-over, and YuE2 offers none', async () => {
  const lofi = { category: 'loras', name: 'ace/lofi.safetensors', path: '/m/loras/lofi', size: 1, info: null, family: 'ace-step-1-5' };
  const xlOnly = { category: 'loras', name: 'ace/xl.safetensors', path: '/m/loras/xl', size: 1, info: null, family: 'ace-step-1-5-xl' };
  const picture = { category: 'loras', name: 'sdxl/other.safetensors', path: '/m/loras/o', size: 1, info: null, family: 'sdxl' };
  const { onPrepare } = await openMusic([ace, yue, lofi, xlOnly, picture]);
  fireEvent.click(q('[data-movie-music-lora-add]'));
  expect(q('[data-movie-music-lora]').getAttribute('data-movie-music-lora')).toBe('ace/lofi.safetensors');
  expect([...q('[data-movie-music-lora-name]').querySelectorAll('option')].map(o => o.value)).toEqual(['ace/lofi.safetensors']); // not the XL or picture LoRA
  expect((q('[data-movie-music-lora-add]') as HTMLButtonElement).disabled).toBe(true); // nothing else of that family
  fireEvent.change(q('[data-movie-music-lora-strength]'), { target: { value: '0.6' } });
  fireEvent.change(q('[data-movie-music-prompt]'), { target: { value: 'lofi' } });
  // YuE2 has no LoRA path: the picked LoRA stays visible but the run is refused with the reason.
  fireEvent.change(q('[data-movie-music-model]'), { target: { value: '/m/yue2' } });
  expect(q('[data-movie-music-lora-add]')).toBeTruthy();
  fireEvent.click(q('[data-movie-music-generate]'));
  expect(q('[data-movie-error]').textContent).toBe('YuE2 cannot use LoRAs. Remove the music LoRAs or choose an ACE-Step model.');
  expect(onPrepare).not.toHaveBeenCalled();
  fireEvent.change(q('[data-movie-music-model]'), { target: { value: '/m/ace_turbo' } });
  fireEvent.click(q('[data-movie-music-generate]'));
  expect(onPrepare.mock.calls[0][0]).toMatchObject({ pipeline: 't2m', loras: [{ name: 'ace/lofi.safetensors', strength: 0.6 }] });
});

it('removing the last music LoRA on YuE2 hides the LoRA list again', async () => {
  const lofi = { category: 'loras', name: 'ace/lofi.safetensors', path: '/m/loras/lofi', size: 1, info: null, family: 'ace-step-1-5' };
  await openMusic([ace, yue, lofi]);
  fireEvent.click(q('[data-movie-music-lora-add]'));
  fireEvent.change(q('[data-movie-music-model]'), { target: { value: '/m/yue2' } });
  fireEvent.click(q('[data-movie-music-lora-remove]'));
  expect(q('[data-movie-music-loras]')).toBeNull();
});

const h3b = { ...h3, name: 'h3_other.safetensors', path: '/m/h3_other' };
const loraA = { category: 'loras', name: 'MiniMaxH3/style-a.safetensors', path: '/m/loras/a', size: 1, info: null, family: 'minimax-h3' };
const loraB = { category: 'loras', name: 'MiniMaxH3/style-b.safetensors', path: '/m/loras/b', size: 1, info: null, family: 'minimax-h3' };
const loraOther = { category: 'loras', name: 'sdxl/other.safetensors', path: '/m/loras/o', size: 1, info: null, family: 'sdxl' };

it('every shot can have its own model and LoRAs; continued shots inherit; the hand-over carries them', async () => {
  llmReply = chainReply; llmBase = 'http://127.0.0.1:11434'; generated = [];
  planMock([{ id: 'q', provider: 'local', name: 'q' }]);
  const onPrepare = vi.fn();
  render(<I18nProvider><MovieMaker root="/env" models={[h3, h3b, loraA, loraB, loraOther] as any} onPrepare={onPrepare}/></I18nProvider>);
  fireEvent.change(q('[data-movie-story]'), { target: { value: 'Anna runs.' } });
  await waitFor(() => expect(q('[data-movie-llm]')).toBeTruthy());
  await planAll('[data-movie-plan-run]');
  fireEvent.click(q('[data-movie-plan-apply]'));
  const box = (id: string) => { if (!document.querySelector(`[data-movie-shot-settings="${id}"]`)) pick(id); return document.querySelector(`[data-movie-shot-settings="${id}"]`)!; };
  expect(box('seg-2').querySelector('[data-movie-shot-inherits]')).toBeTruthy(); // continued: no controls of its own
  expect(box('seg-2').querySelector('[data-movie-shot-own-model]')).toBeNull();
  const own = box('seg-3').querySelector('[data-movie-shot-own-model]') as HTMLSelectElement;
  expect([...own.options].map(o => o.textContent)).toEqual(['Default (h3_turbo.safetensors)', 'h3_turbo.safetensors', 'h3_other.safetensors']);
  fireEvent.change(own, { target: { value: 'h3_other.safetensors' } });
  fireEvent.change(box('seg-3').querySelector('[data-movie-lora-add]')!, { target: { value: 'MiniMaxH3/style-a.safetensors' } });
  const row = () => box('seg-3').querySelector('[data-movie-lora]')!;
  expect(row().getAttribute('data-movie-lora')).toBe('MiniMaxH3/style-a.safetensors'); // only LoRAs of this model's family are offered
  const names = [...(row().querySelector('[data-movie-lora-name]') as HTMLSelectElement).options].map(o => o.value);
  expect(names).toEqual(['MiniMaxH3/style-a.safetensors', 'MiniMaxH3/style-b.safetensors']);
  fireEvent.change(row().querySelector('[data-movie-lora-strength]')!, { target: { value: '0.6' } });
  fireEvent.change(row().querySelector('[data-movie-lora-name]')!, { target: { value: 'MiniMaxH3/style-b.safetensors' } });
  expect(box('seg-3').querySelector('summary')!.textContent).toBe('Model and LoRAs (1 LoRAs)');
  // The third shot is a single cut shot: its hand-over carries its own model and LoRA.
  fireEvent.click(inScene('seg-3', '[data-movie-shot-prepare]'));
  expect(onPrepare.mock.calls[0][0]).toMatchObject({ strategy: 'seg-3', model: { name: 'h3_other.safetensors', path: '/m/h3_other' }, loras: [{ name: 'MiniMaxH3/style-b.safetensors', strength: 0.6 }] });
  // The chain's first shot defines its chain; a shot without settings uses the default model and no LoRAs.
  fireEvent.click(inScene('seg-1', '[data-movie-shot-prepare]'));
  expect(onPrepare.mock.calls[1][0].model.name).toBe('h3_turbo.safetensors');
  expect(onPrepare.mock.calls[1][0].loras).toBeUndefined();
  pick('seg-3'); fireEvent.click(box('seg-3').querySelector('[data-movie-lora-remove]')!);
  expect(box('seg-3').querySelector('[data-movie-lora]')).toBeNull();
});

it('a scene can use an LTX model: its own LoRAs and inputs, no seamless join, handed over at 24 fps and its clip recorded', async () => {
  let m = applyPlan(setBrief(newMovie('movie-ltx', 'Film'), { story: 's' }), { lore: 'L', segments: ['A', 'B', 'C'].map((title, n) => ({ title, prompt: title, seconds: 5, continuous: n > 0, dialogue: [] })) });
  stored[m.id] = JSON.stringify(m);
  const ltx = { category: 'diffusion_models', name: 'LTX2/ltx-2.5-distilled.safetensors', path: '/m/ltx', family: 'ltx-2.5' };
  const loras = [{ category: 'loras', name: 'h3-style.safetensors', path: '/l/h', family: 'minimax-h3' }, { category: 'loras', name: 'ltx-style.safetensors', path: '/l/l', family: 'ltx-2' }];
  const onPrepare = vi.fn();
  const ui = (outcome?: any, handoff?: number) => <I18nProvider><MovieMaker root="/env" endpoint="http://backend" models={[h3, ltx, ...loras] as any} onPrepare={onPrepare} outcome={outcome} handoff={handoff}/></I18nProvider>;
  const view = render(ui());
  fireEvent.click(await waitFor(() => { const b = q(`[data-movie-open="${m.id}"]`); expect(b).toBeTruthy(); return b; }));
  await waitFor(() => expect(q('[data-movie-timeline]')).toBeTruthy());
  fireEvent.change(q('[data-movie-transition="seg-2"]'), { target: { value: 'cut' } }); // a chain's own scenes inherit its model
  fireEvent.change(inScene('seg-2', '[data-movie-shot-own-model]'), { target: { value: ltx.name } });
  expect(inScene('seg-2', '[data-movie-shot-own-model] optgroup').getAttribute('label')).toBe('LTX 2.5');
  expect(inScene('seg-2', '[data-movie-shot-ltx]').textContent).toContain('LTX scene');
  expect(inScene('seg-2', '[data-movie-shot-sampling-note]').textContent).toContain('8');
  expect(inScene('seg-2', '[data-movie-seg-actual]').textContent).toContain('5.04');
  // The seam behind it became a cut, and neither side offers a seamless join.
  for (const id of ['seg-2', 'seg-3']) {
    const sel = q(`[data-movie-transition="${id}"]`) as HTMLSelectElement;
    expect([sel.value, (sel.querySelector('option[value="seamless"]') as HTMLOptionElement).disabled]).toEqual(['cut', true]);
  }
  fireEvent.change(inScene('seg-2', '[data-movie-lora-add]'), { target: { value: 'ltx-style.safetensors' } });
  expect([...(inScene('seg-2', '[data-movie-lora-name]') as unknown as HTMLSelectElement).options].map(o => o.value)).toEqual(['ltx-style.safetensors']);
  // Its inputs offer every LTX role; the source clip brings its strength.
  fireEvent.click(inScene('seg-2', '[data-movie-scene-inputs-open]'));
  await waitFor(() => expect(q('[data-video-roles]')).toBeTruthy());
  expect([...(q('[data-video-roles] select') as HTMLSelectElement).options].map(o => o.value)).toEqual(['first', 'last', 'both', 'reference', 'source']);
  fireEvent.keyDown(window, { key: 'Escape' });
  fireEvent.click(inScene('seg-2', '[data-movie-shot-make]'));
  expect(onPrepare.mock.calls[0][0]).toMatchObject({ strategy: 'seg-2', pipeline: 't2v', model: { name: ltx.name, path: '/m/ltx' }, fps: 24, seconds: 5, loras: [{ name: 'ltx-style.safetensors', strength: 1 }], sampling: { steps: 8, cfg: 1 }, run: true });
  view.rerender(ui({ n: 1, run: { state: 'succeeded', job: { id: 'j1' }, picture: vid('/out/b.mp4') } }, 1));
  await waitFor(() => expect(stateOf('seg-2')).toBe('made'));
});

it('with only LTX installed a new movie is an LTX movie: scenes are made, joined by cuts, and media are frames', async () => {
  const ltx = { category: 'diffusion_models', name: 'LTX2/ltx-2.5-distilled.safetensors', path: '/m/ltx', family: 'ltx-2.5' };
  const onPrepare = vi.fn();
  const ui = (models: any[]) => <I18nProvider><MovieMaker root="/env" endpoint="http://backend" models={models as any} onPrepare={onPrepare}/></I18nProvider>;
  const view = render(ui([ltx]));
  await waitFor(() => expect(q('[data-movie-render-note]').textContent).toContain('1248×704'));
  fireEvent.click(q('[data-movie-scene-add]')); fireEvent.click(q('[data-movie-scene-add]'));
  expect(q('[data-movie-shot-nomodel]')).toBeNull();
  expect((q('[data-movie-transition="seg-2"] option[value="seamless"]') as HTMLOptionElement).disabled).toBe(true);
  expect(q('[data-movie-run-preview]').textContent).toContain('1248 × 704 · 5.04 s');
  fireEvent.change(inScene('seg-1', '[data-movie-seg-prompt]'), { target: { value: 'Rain falls' } });
  expect(inScene('seg-1', '[data-movie-shot-own-model] option').textContent).toBe('Default (LTX2/ltx-2.5-distilled.safetensors)');
  fireEvent.click(inScene('seg-1', '[data-movie-shot-make]'));
  expect(onPrepare.mock.calls[0][0]).toMatchObject({ strategy: 'seg-1', positive: 'Rain falls', model: { name: ltx.name, path: '/m/ltx' }, fps: 24, mixed: true, size: { width: 1248, height: 704 } });
  // Without any LTX model the movie says so and offers what is there; it does not turn into an H3 movie by itself.
  view.rerender(ui([h3]));
  expect(q('[data-movie-shot-nomodel]').textContent).toContain('choose another one');
  expect((q('[data-movie-shot-model]') as HTMLSelectElement).value).toBe('');
});

it('the movie model switches between H3 and LTX after a question when scenes lose references', async () => {
  let m = applyPlan(setBrief(newMovie('movie-sw', 'Film'), { story: 's' }), { lore: 'L', segments: [{ title: 'A', prompt: 'a', seconds: 5, continuous: false, dialogue: [] }] });
  m = setSceneInputs(m, 'seg-1', { refs: [{ path: '/in/a.png', media: 'image', mediaMode: 'video', second: 0, strength: 1 }] });
  stored[m.id] = JSON.stringify(m);
  const ltx = { category: 'diffusion_models', name: 'ltx.safetensors', path: '/m/ltx', family: 'ltx-2' };
  render(<I18nProvider><MovieMaker root="/env" endpoint="http://backend" models={[h3, ltx] as any} onPrepare={vi.fn()}/></I18nProvider>);
  fireEvent.click(await waitFor(() => { const b = q(`[data-movie-open="${m.id}"]`); expect(b).toBeTruthy(); return b; }));
  const model = () => q('[data-movie-shot-model]') as HTMLSelectElement;
  await waitFor(() => expect(model()).toBeTruthy());
  const ask = vi.spyOn(window, 'confirm').mockReturnValueOnce(false).mockReturnValue(true);
  fireEvent.change(model(), { target: { value: ltx.name } });
  expect(ask.mock.calls[0][0]).toContain('1 scene(s) lose their references');
  expect(model().value).toBe(h3.name);
  fireEvent.change(model(), { target: { value: ltx.name } });
  expect(model().value).toBe(ltx.name);
  expect(inScene('seg-1', '[data-movie-shot-ltx]')).toBeTruthy();
  expect(q('[data-movie-scene-inputs="seg-1"] [data-scene-no-inputs]')).toBeTruthy();
  fireEvent.change(model(), { target: { value: h3.name } }); // nothing left to lose: no question
  expect([ask.mock.calls.length, model().value]).toEqual([2, h3.name]);
  ask.mockRestore();
});

it('a LoRA or model that is no longer installed blocks that shot with its name', async () => {
  llmReply = chainReply; llmBase = 'http://127.0.0.1:11434'; generated = [];
  planMock([{ id: 'q', provider: 'local', name: 'q' }]);
  const onPrepare = vi.fn();
  const ui = (models: unknown[]) => <I18nProvider><MovieMaker root="/env" models={models as any} onPrepare={onPrepare}/></I18nProvider>;
  const view = render(ui([h3, loraA]));
  fireEvent.change(q('[data-movie-story]'), { target: { value: 'Anna runs.' } });
  await waitFor(() => expect(q('[data-movie-llm]')).toBeTruthy());
  await planAll('[data-movie-plan-run]');
  fireEvent.click(q('[data-movie-plan-apply]'));
  fireEvent.change(inScene('seg-3', '[data-movie-lora-add]'), { target: { value: 'MiniMaxH3/style-a.safetensors' } });
  view.rerender(ui([h3]));
  fireEvent.click(inScene('seg-3', '[data-movie-shot-make]'));
  expect(q('[data-movie-error]').textContent).toBe('A LoRA chosen for this shot is not installed: MiniMaxH3/style-a.safetensors');
  expect(document.querySelector('[data-movie-shot-settings="seg-3"] [data-movie-lora-name] option')!.textContent).toContain('not installed');
  expect(onPrepare).not.toHaveBeenCalled();
});

it('reference mode: the music goes to H3 as each cut shot\'s slice of the track (no mix), chains are refused, the mix says why it is off', async () => {
  let m = applyPlan(setBrief(newMovie('movie-r', 'Film'), { story: 's' }), { lore: 'L', segments: JSON.parse(chainReply).segments.map((x: any) => ({ ...x, dialogue: [] })) });
  m = setSceneInputs(m, 'seg-3', { refs: [{ path: '/pics/anna.png', media: 'image', mediaMode: 'video', second: 0, strength: 1 }] });
  stored[m.id] = JSON.stringify(m);
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    const a = args as Record<string, any>;
    if (command === 'native_movie_list') return { movies: [{ id: m.id, title: m.title, items: m.items.length, targetSeconds: m.targetSeconds, updated: 1 }], damaged: 0 };
    if (command === 'native_movie_open') return stored[a.id];
    if (command === 'native_movie_check') return { missing: [], checked: 1, truncated: false };
    if (command === 'native_llm_models') return { models: [], warnings: [] };
    if (command === 'native_movie_pick_music') return '/music/bed.flac';
    if (command === 'native_movie_music_info') return { seconds: 40 };
    return null;
  });
  const onPrepare = vi.fn();
  render(<I18nProvider><MovieMaker root="/env" models={[h3] as any} onPrepare={onPrepare}/></I18nProvider>);
  fireEvent.click(await waitFor(() => { const b = q(`[data-movie-open="${m.id}"]`); expect(b).toBeTruthy(); return b; }));
  await waitFor(() => expect(q('[data-movie-music-card]')).toBeTruthy());
  openCard('music');
  await waitFor(() => expect(q('[data-movie-music]')).toBeTruthy());
  fireEvent.click(q('[data-movie-music-pick]'));
  await waitFor(() => expect(q('[data-movie-music-file]').textContent).toBe('bed.flac'));
  fireEvent.change(q('[data-movie-mix-mode]'), { target: { value: 'h3-reference' } });
  expect(q('[data-movie-mix="levelDb"]')).toBeNull(); // mix settings do not apply in this mode
  expect(q('[data-movie-music-hint]').textContent).toContain('audio reference');
  expect(q('[data-movie-music-blocked]').textContent).toBe('This movie uses the H3-reference mode, which does not mix.');
  await waitFor(() => expect(calls('native_movie_music_info')).toHaveLength(1));
  // The chain of seg-1 + seg-2 cannot take the music as a reference.
  fireEvent.click(inScene('seg-1', '[data-movie-shot-prepare]'));
  expect(q('[data-movie-error]').textContent).toContain('Chains of continued shots cannot take the music');
  expect(onPrepare).not.toHaveBeenCalled();
  // The cut scene seg-3 gets its slice: it starts where the chain ends (124 + 102 frames = 9.417 s).
  fireEvent.click(inScene('seg-3', '[data-movie-shot-prepare]'));
  const h = onPrepare.mock.calls[0][0];
  expect(h).toMatchObject({ strategy: 'seg-3', pipeline: 'ref2v', videoRefs: [{ path: '/pics/anna.png' }], audioRef: { name: 'bed.flac', path: '/music/bed.flac', trimStart: 9.417, trimEnd: 14.417 } });
  // Back to the mix: normal hand-over without an audio reference.
  openCard('music');
  fireEvent.change(q('[data-movie-mix-mode]'), { target: { value: 'mix' } });
  fireEvent.click(inScene('seg-3', '[data-movie-shot-prepare]'));
  expect(onPrepare.mock.calls[1][0].audioRef).toBeUndefined();
});

it('the low-effort path: throw media in, have pictures described, and the suggested plan places them on the scene cards', async () => {
  Object.defineProperty(HTMLDialogElement.prototype, 'showModal', { configurable: true, value: function (this: HTMLDialogElement) { this.open = true; } });
  Object.defineProperty(HTMLDialogElement.prototype, 'close', { configurable: true, value: function (this: HTMLDialogElement) { this.open = false; } });
  vi.stubGlobal('fetch', vi.fn(async () => new Response(new Blob(['x'], { type: 'image/png' }))));
  const entries = [{ name: 'anna.png', path: '/in/anna.png', kind: 'file', media: 'image', symlink: false, size: 1, modified: 2 }];
  const described: Record<string, any>[] = [];
  llmBase = 'http://127.0.0.1:11434'; generated = [];
  llmReply = JSON.stringify({ lore: 'L', segments: [
    { title: 'Arrival', prompt: 'Anna in a red coat arrives', seconds: 5, continuous: false, inputs: [{ media: 'm1', role: 'reference' }] },
    { title: 'Door', prompt: 'The door closes behind Anna', seconds: 4, continuous: true },
  ] });
  planMock([{ id: 'qwen-vl', provider: 'ollama', name: 'qwen-vl' }]);
  const previous = vi.mocked(invoke).getMockImplementation()!;
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === 'native_media_list') return { path: '/in', parent: '/', entries, truncated: false };
    if (command === 'native_media_thumbnail') return (args as any).path;
    if (command === 'native_analysis_describe') { described.push(args as any); return { text: 'x', description: 'A woman in a red coat', characters: [], suggested: [], unknown: [], doubtful: '', cast: [], stopped: false }; }
    return previous(command, args);
  });
  render(<I18nProvider><MovieMaker root="/env" mediaRoots={{ input: '/in', output: '/out' }} models={[h3] as any} onPrepare={vi.fn()}/></I18nProvider>);
  fireEvent.click(q('[data-movie-kind="film"]'));
  // One step is open, the others are one line each; the button at the bottom says what is missing.
  const steps = () => [...document.querySelectorAll('[data-movie-step]')].map(x => [x.getAttribute('data-movie-step'), x.className]);
  await waitFor(() => expect(q('[data-movie-need="planner"]').dataset.state).toBe('ok'));
  expect(steps()).toEqual([['idea', 'movie-step is-open'], ['plan', 'movie-step is-later'], ['scenes', 'movie-step is-later'], ['film', 'movie-step is-later']]);
  expect([q('[data-movie-bar-head]').textContent, (q('[data-movie-main]') as HTMLButtonElement).disabled]).toEqual(['Write what your film is about', true]);
  fireEvent.change(q('[data-movie-story]'), { target: { value: 'Anna comes home.' } });
  expect(steps()[0]).toEqual(['idea', 'movie-step is-open is-done']); // it stays open while it is being written in
  expect([q('[data-movie-bar-head]').textContent, q('[data-movie-main]').textContent, (q('[data-movie-main]') as HTMLButtonElement).disabled]).toEqual(['Everything is there.', 'Make the plan', false]);
  // Throw a picture in through Generate's media panel.
  fireEvent.click(q('[data-movie-media-add]'));
  const dialog = await waitFor(() => { const d = document.querySelector('dialog[open]') as HTMLElement; expect(d).toBeTruthy(); return d; });
  fireEvent.click(await waitFor(() => { const b = [...dialog.querySelectorAll('button')].find(x => x.textContent?.includes('anna.png') || x.getAttribute('title') === 'anna.png' || x.getAttribute('aria-label') === 'anna.png'); expect(b).toBeTruthy(); return b as HTMLElement; }));
  fireEvent.click(dialog.querySelector('[data-video-role="movie"]')!);
  fireEvent.click(within(dialog).getByRole('button', { name: 'Close' }));
  expect(q('[data-movie-media-item="/in/anna.png"]')).toBeTruthy();
  // No note written: the chosen model describes the picture (Media Analysis' describe command); only the text is kept.
  await waitFor(() => expect(q('[data-movie-media-describe]')).toBeTruthy());
  fireEvent.click(q('[data-movie-media-describe]'));
  await waitFor(() => expect(q('[data-movie-media-note-preview]').textContent).toBe('A woman in a red coat'));
  expect([described[0].root, described[0].model]).toEqual(['/env', 'qwen-vl']);
  // Suggest the plan: the request carries the description, never the file; applying places the picture on scene 1.
  await planAll('[data-movie-plan-run]');
  expect(generated[0].request.prompt).toContain('m1. picture — A woman in a red coat');
  expect(generated[0].request.prompt).not.toContain('anna.png');
  fireEvent.click(q('[data-movie-plan-apply]'));
  expect(q('[data-movie-scene-card="seg-1"] [data-scene-mark="image"]')).toBeTruthy();
  expect((q('[data-movie-transition="seg-2"]') as HTMLSelectElement).value).toBe('seamless');
  expect(q('[data-movie-scene-card="seg-1"] [data-movie-scene-name]').textContent).toBe('Arrival');
  // Rename on the card with a short field.
  fireEvent.click(q('[data-movie-scene-rename="seg-1"]'));
  const field = q('[data-movie-scene-rename-field]') as HTMLInputElement;
  expect(field.maxLength).toBe(40);
  fireEvent.change(field, { target: { value: 'Coming home' } });
  fireEvent.keyDown(field, { key: 'Enter' });
  expect(q('[data-movie-scene-card="seg-1"] [data-movie-scene-name]').textContent).toBe('Coming home');
  // A card opens its settings in a non-blocking panel: the page stays editable, Escape closes it.
  pick('seg-1');
  expect(q('[data-movie-panel="scene"]').getAttribute('aria-modal')).toBe('false');
  fireEvent.change(q('[data-movie-story]'), { target: { value: 'Anna comes home late.' } });
  expect((q('[data-movie-story]') as HTMLTextAreaElement).value).toBe('Anna comes home late.');
  fireEvent.change(inScene('seg-1', '[data-movie-seg-seconds]'), { target: { value: '6' } });
  fireEvent.keyDown(window, { key: 'Escape' });
  expect(q('[data-movie-panel]')).toBeNull();
  // Music is its own lane and card, distinct from the scenes.
  expect(q('[data-movie-lane="music"] [data-movie-music-card]')).toBeTruthy();
  vi.unstubAllGlobals();
});

it('Make the movie runs every scene one after another, stitches the film, and a scene remade later is stitched in again by itself', async () => {
  let m = applyPlan(setBrief(newMovie('movie-run', 'Film'), { story: 's' }), { lore: 'L', segments: [
    { title: 'A', prompt: 'a', seconds: 5, continuous: false, dialogue: [] }, { title: 'B', prompt: 'b', seconds: 4, continuous: false, dialogue: [] }] });
  stored[m.id] = JSON.stringify(m);
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === 'native_movie_list') return { movies: [{ id: m.id, title: m.title, items: m.items.length, targetSeconds: m.targetSeconds, updated: 1 }], damaged: 0 };
    if (command === 'native_movie_open') return stored[(args as any).id];
    if (command === 'native_movie_check') return { missing: [], checked: 1, truncated: false };
    if (command === 'native_llm_models') return { models: [], warnings: [] };
    if (command === 'native_logs_movie_notice') return null;
    return null;
  });
  const joins: string[][] = [];
  vi.mocked(assembleRun.realAssembleDeps).mockReturnValue({
    inspect: async p => ({ sourceId: p, blockers: [], durationSeconds: 5 }), upload: async id => id,
    preflight: async () => ({ ok: true, issues: [], seconds: 9 }), epoch: async () => ({ epoch: 1, stopping: false }),
    run: async intent => { joins.push((intent.h3.join as any).files.map((f: any) => f.filename)); return { id: `j${joins.length}`, state: 'running', outputs: [] }; },
    wait: async j => ({ ...j, state: 'succeeded', outputRoot: '/out', outputs: [{ filename: `film${joins.length}.mp4`, subfolder: 'video' }] }),
    stitch: async () => { throw new Error('no blend'); },
  });
  const onPrepare = vi.fn();
  const ui = (outcome?: any, handoff?: number) => <I18nProvider><MovieMaker root="/env" endpoint="http://backend" models={[h3] as any} onPrepare={onPrepare} outcome={outcome} handoff={handoff}/></I18nProvider>;
  const view = render(ui());
  fireEvent.click(await waitFor(() => { const b = q(`[data-movie-open="${m.id}"]`); expect(b).toBeTruthy(); return b; }));
  await waitFor(() => expect(q('[data-movie-run]')).toBeTruthy());
  // Before anything starts, the preview lists every step with its size and length; it starts nothing.
  const steps = () => [...document.querySelectorAll('[data-movie-run-preview-step]')].map(e => e.textContent);
  expect(steps()).toEqual([expect.stringMatching(/^Make A · \d+ × \d+ · 5\.17 s$/), expect.stringMatching(/^Make B · \d+ × \d+ · 4\.46 s$/), 'Stitch 2 clip(s) into the film · 9.63 s']);
  expect(q('[data-movie-run-preview-stop]')).toBeNull();
  expect(onPrepare).not.toHaveBeenCalled();
  fireEvent.click(q('[data-movie-run]'));
  await waitFor(() => expect(onPrepare).toHaveBeenCalledTimes(1));
  expect(q('[data-movie-run-preview]')).toBeNull(); // the running line takes over
  expect(onPrepare.mock.calls[0][0]).toMatchObject({ strategy: 'seg-1', run: true });
  expect(q('[data-movie-run-step]').textContent).toContain('A');
  // The bar says what Movie Maker is working on, and its button stops it.
  expect([q('[data-movie-bar-head]').textContent, q('[data-movie-main]').textContent]).toEqual(['Making A …', 'Stop after this step']);
  view.rerender(ui({ n: 1, run: { state: 'succeeded', job: { id: 'j1' }, picture: vid('/out/a.mp4') } }, 1));
  await waitFor(() => expect(onPrepare).toHaveBeenCalledTimes(2)); // the next scene starts by itself
  expect(onPrepare.mock.calls[1][0]).toMatchObject({ strategy: 'seg-2', run: true });
  view.rerender(ui({ n: 2, run: { state: 'succeeded', job: { id: 'j2' }, picture: vid('/out/b.mp4') } }, 2));
  await waitFor(() => expect(joins).toEqual([['/out/a.mp4', '/out/b.mp4']])); // then the film
  await waitFor(() => expect(q('[data-movie-note]')?.textContent).toBe('The movie is made.'));
  expect(q('[data-movie-main]').dataset.movieMain).toBe('reveal');
  expect(q('[data-movie-run-preview-nothing]')).toBeTruthy();
  expect(stateOf('seg-1')).toBe('made');
  // A made scene's own button says it starts right away.
  expect(inScene('seg-2', '[data-movie-shot-make]').textContent).toBe('Make it again now');
  expect(q('[data-movie-shot-again-note]').textContent).toContain('starts making this scene right away');
  expect(q('[data-movie-film-card]').textContent).toContain('made');
  // Remake one scene on its own: the film is stitched again without asking.
  fireEvent.click(inScene('seg-2', '[data-movie-shot-make]'));
  view.rerender(ui({ n: 3, run: { state: 'succeeded', job: { id: 'j3' }, picture: vid('/out/b2.mp4') } }, 3));
  await waitFor(() => expect(joins).toEqual([['/out/a.mp4', '/out/b.mp4'], ['/out/a.mp4', '/out/b2.mp4']]));
  expect(onPrepare).toHaveBeenCalledTimes(3);
  // The Keep / Remake switch under a made card: Remake marks it, Keep takes it back, and Make the movie remakes only marked scenes.
  const sw = (id: string) => q(`[data-movie-scene-remake="${id}"]`);
  expect(sw('seg-1').getAttribute('aria-checked')).toBe('false');
  fireEvent.click(sw('seg-2'));
  fireEvent.click(sw('seg-2'));
  expect([sw('seg-2').getAttribute('aria-checked'), stateOf('seg-2')]).toEqual(['false', 'made']);
  fireEvent.click(sw('seg-1'));
  expect([sw('seg-1').getAttribute('aria-checked'), stateOf('seg-1')]).toEqual(['true', 'to remake']);
  // The switch starts nothing; Make the movie says how many scenes it will make.
  expect(onPrepare).toHaveBeenCalledTimes(3);
  expect(q('[data-movie-working]')).toBeNull();
  expect(q('[data-movie-run]').textContent).toBe('Make the movie · 1 scene(s) to make');
  expect(q('[data-movie-film-card]').textContent).toContain('made'); // the film stays until the new clip exists
  fireEvent.click(q('[data-movie-run]'));
  await waitFor(() => expect(onPrepare).toHaveBeenCalledTimes(4));
  expect(onPrepare.mock.calls[3][0]).toMatchObject({ strategy: 'seg-1', run: true });
  view.rerender(ui({ n: 4, run: { state: 'succeeded', job: { id: 'j4' }, picture: vid('/out/a2.mp4') } }, 4));
  await waitFor(() => expect(joins.at(-1)).toEqual(['/out/a2.mp4', '/out/b2.mp4']));
  expect([stateOf('seg-1'), sw('seg-1').getAttribute('aria-checked')]).toEqual(['made', 'false']);
  expect(onPrepare).toHaveBeenCalledTimes(4);
});

it('a medium has its own movable panel: shown whole, full note, used in several scenes with a role and label, binding, and can be dragged onto a scene card', async () => {
  // jsdom has no PointerEvent; the WebViews do. Without it a pointer event carries no coordinates.
  if (!('PointerEvent' in window)) vi.stubGlobal('PointerEvent', class extends MouseEvent { isPrimary = true; });
  let m = applyPlan(setBrief(newMovie('movie-med', 'Film'), { story: 's' }), { lore: 'L', segments: [
    { title: 'A', prompt: 'a', seconds: 5, continuous: false, dialogue: [] }, { title: 'B', prompt: 'b', seconds: 5, continuous: false, dialogue: [] }, { title: 'C', prompt: 'c', seconds: 5, continuous: false, dialogue: [] }] });
  m = { ...m, media: [{ path: '/in/anna.png', media: 'image' }, { path: '/in/door.png', media: 'image' }] };
  m = setSceneInputs(m, 'seg-3', { first: { path: '/in/door.png', media: 'image' } });
  stored[m.id] = JSON.stringify(m);
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === 'native_movie_list') return { movies: [{ id: m.id, title: m.title, items: m.items.length, targetSeconds: m.targetSeconds, updated: 1 }], damaged: 0 };
    if (command === 'native_movie_open') return stored[(args as any).id];
    if (command === 'native_movie_check') return { missing: [], checked: 1, truncated: false };
    if (command === 'native_llm_models') return { models: [], warnings: [] };
    return null;
  });
  render(<I18nProvider><MovieMaker root="/env" models={[h3] as any} onPrepare={vi.fn()}/></I18nProvider>);
  fireEvent.click(await waitFor(() => { const b = q(`[data-movie-open="${m.id}"]`); expect(b).toBeTruthy(); return b; }));
  await waitFor(() => expect(q('[data-movie-media-item="/in/anna.png"]')).toBeTruthy());
  expect(q('[data-movie-media-item="/in/anna.png"] [data-movie-media-used]').textContent).toBe('Auto — the plan places it');
  expect(q('[data-movie-media-item="/in/door.png"] [data-movie-media-used]').textContent).toBe('In C · First frame');
  fireEvent.click(q('[data-movie-media-open="/in/anna.png"]'));
  const panel = q('[data-movie-panel="media"]');
  expect(panel.getAttribute('aria-modal')).toBe('false');
  expect(panel.getAttribute('style')).toBeNull(); // opens where the shared overlay style centers it
  // Shown whole in the preview player; clicking it opens the full-window viewer.
  fireEvent.click(panel.querySelector('[data-movie-media-player] .movie-player-picture')!);
  expect(document.querySelector('.wb-viewer')).toBeTruthy();
  fireEvent.keyDown(window, { key: 'Escape' });
  // A full note field.
  fireEvent.change(panel.querySelector('[data-movie-media-note]')!, { target: { value: 'Anna, red coat, short dark hair' } });
  expect(q('[data-movie-media-item="/in/anna.png"] [data-movie-media-note-preview]').textContent).toBe('Anna, red coat, short dark hair');
  // Use in several scenes, as a reference with a Director label.
  const role = () => q('[data-movie-media-role]') as HTMLSelectElement;
  expect([...role().options].map(o => o.value)).toEqual(['reference', 'first', 'last']);
  fireEvent.click(q('[data-movie-media-scene="seg-1"]'));
  fireEvent.click(q('[data-movie-media-scene="seg-2"]'));
  fireEvent.change(q('[data-movie-media-label]'), { target: { value: 'character-1' } });
  expect(q('[data-movie-scene-card="seg-1"] [data-scene-mark="image"]')).toBeTruthy();
  expect(q('[data-movie-scene-card="seg-2"] [data-scene-mark="image"]')).toBeTruthy();
  expect(q('[data-movie-media-item="/in/anna.png"] [data-movie-media-used]').textContent).toBe('In A, B · Reference');
  expect((q('[data-movie-media-auto]') as HTMLInputElement).checked).toBe(false);
  // H3 does not mix: scene C holds a first frame, so a reference is refused there with the reason.
  fireEvent.click(q('[data-movie-media-scene="seg-3"]'));
  expect(q('[data-movie-media-refused]').textContent).toContain('Not used in C');
  expect((q('[data-movie-media-scene="seg-3"]') as HTMLInputElement).checked).toBe(false);
  // The panel moves by its title bar.
  const bar = q('[data-movie-panel-bar]');
  fireEvent.pointerDown(bar, { button: 0, clientX: 100, clientY: 100 });
  window.dispatchEvent(new MouseEvent('pointermove', { clientX: 160, clientY: 140 }));
  window.dispatchEvent(new MouseEvent('pointerup'));
  await waitFor(() => expect(q('[data-movie-panel="media"]').getAttribute('style')).toContain('left'));
  // Back to Auto takes it out of every scene.
  fireEvent.click(q('[data-movie-media-auto]'));
  expect(q('[data-movie-scene-card="seg-1"] [data-scene-no-inputs]')).toBeTruthy();
  // Drag the medium onto scene B's card.
  const target = q('[data-movie-scene-card="seg-2"]');
  Object.defineProperty(document, 'elementFromPoint', { configurable: true, value: () => target }); // jsdom has no hit testing
  fireEvent.pointerDown(q('[data-movie-media-open="/in/anna.png"]'), { button: 0, clientX: 10, clientY: 10, isPrimary: true });
  window.dispatchEvent(new MouseEvent('pointermove', { clientX: 300, clientY: 300 }));
  window.dispatchEvent(new MouseEvent('pointerup', { clientX: 300, clientY: 300 }));
  await waitFor(() => expect(q('[data-movie-media-item="/in/anna.png"] [data-movie-media-used]').textContent).toBe('In B · Reference'));
  delete (document as { elementFromPoint?: unknown }).elementFromPoint;
  fireEvent.click(q('[data-movie-save]'));
  await waitFor(() => expect(calls('native_movie_save')).toHaveLength(1));
  const saved = JSON.parse(calls('native_movie_save')[0].manifest as string);
  expect(saved.items.find((i: any) => i.id === 'seg-2').inputs.refs[0]).toMatchObject({ path: '/in/anna.png', label: 'character-1', description: 'Anna, red coat, short dark hair' });
  expect(saved.media[0]).toMatchObject({ path: '/in/anna.png', label: 'character-1', note: 'Anna, red coat, short dark hair' });
  vi.unstubAllGlobals();
});

it('a reference medium takes Prompt Forge\'s Director options: Custom needs what to take from it, a character label picks people and order, and every scene reference gets them', async () => {
  let m = applyPlan(setBrief(newMovie('movie-dir', 'Film'), { story: 's' }), { lore: 'L', segments: [{ title: 'A', prompt: 'a', seconds: 5, continuous: false, dialogue: [] }] });
  m = { ...m, media: [{ path: '/in/pair.png', media: 'image' }] };
  stored[m.id] = JSON.stringify(m);
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === 'native_movie_list') return { movies: [{ id: m.id, title: m.title, items: m.items.length, targetSeconds: m.targetSeconds, updated: 1 }], damaged: 0 };
    if (command === 'native_movie_open') return stored[(args as any).id];
    if (command === 'native_movie_check') return { missing: [], checked: 1, truncated: false };
    if (command === 'native_llm_models') return { models: [], warnings: [] };
    return null;
  });
  render(<I18nProvider><MovieMaker root="/env" models={[h3] as any} onPrepare={vi.fn()}/></I18nProvider>);
  fireEvent.click(await waitFor(() => { const b = q(`[data-movie-open="${m.id}"]`); expect(b).toBeTruthy(); return b; }));
  await waitFor(() => expect(q('[data-movie-media-item="/in/pair.png"]')).toBeTruthy());
  fireEvent.click(q('[data-movie-media-open="/in/pair.png"]'));
  fireEvent.click(q('[data-movie-media-scene="seg-1"]'));
  const ref = () => JSON.parse(localStorage.getItem('deas.pref.wizards.movie.draft')!).movie.items.find((i: any) => i.id === 'seg-1').inputs.refs[0];
  // Prompt Forge's whole label list, groups included.
  const labels = [...(q('[data-movie-media-label]') as HTMLSelectElement).options].map(o => o.textContent);
  expect(labels).toContain('Subjects 1 + 2 (left → right)'); expect(labels).toContain('Custom'); expect(labels).toContain('Subject 32');
  // Custom: what to take from the picture is required, and goes into the scene's reference.
  fireEvent.change(q('[data-movie-media-label]'), { target: { value: 'custom' } });
  expect(q('[data-movie-media-custom-needed]').textContent).toBe('Custom: say what to take from it (required)');
  fireEvent.change(q('[data-movie-media-instructions]'), { target: { value: 'only the red coat' } });
  expect(q('[data-movie-media-custom-needed]')).toBeNull();
  await waitFor(() => expect(ref()).toMatchObject({ label: 'custom', instructions: 'only the red coat' }));
  // A character label: People & order as in Prompt Forge; picking person 2 as well makes it the left-to-right group 1 + 2.
  fireEvent.change(q('[data-movie-media-label]'), { target: { value: 'character-1' } });
  const people = q('[data-movie-media-director] [data-ref-people]');
  expect(people.textContent).toContain('People & order');
  fireEvent.click(within(people).getByRole('button', { name: 'Subject 2 in pair.png' }));
  expect((q('[data-movie-media-label]') as HTMLSelectElement).value).toBe('group-12');
  await waitFor(() => expect(ref()).toMatchObject({ label: 'group-12', who: [1, 2], instructions: 'only the red coat' }));
  // Only one reference, updated in place (not appended again).
  expect(JSON.parse(localStorage.getItem('deas.pref.wizards.movie.draft')!).movie.items.find((i: any) => i.id === 'seg-1').inputs.refs).toHaveLength(1);
});

it('a media card shows its label, characters and what to take; several media picked with their boxes or Ctrl/Shift+click take one setting', async () => {
  let m = applyPlan(setBrief(newMovie('movie-bulk', 'Film'), { story: 's' }), { lore: 'L', segments: [{ title: 'A', prompt: 'a', seconds: 5, continuous: false, dialogue: [] }, { title: 'B', prompt: 'b', seconds: 5, continuous: false, dialogue: [] }] });
  m = { ...m, media: [{ path: '/in/a.png', media: 'image', label: 'group-12', who: [1, 2] }, { path: '/in/b.png', media: 'image', label: 'custom' }, { path: '/in/c.png', media: 'image' }, { path: '/in/d.wav', media: 'audio' }] };
  stored[m.id] = JSON.stringify(m);
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === 'native_movie_list') return { movies: [{ id: m.id, title: m.title, items: m.items.length, targetSeconds: m.targetSeconds, updated: 1 }], damaged: 0 };
    if (command === 'native_movie_open') return stored[(args as any).id];
    if (command === 'native_movie_check') return { missing: [], checked: 1, truncated: false };
    if (command === 'native_llm_models') return { models: [], warnings: [] };
    return null;
  });
  render(<I18nProvider><MovieMaker root="/env" models={[h3] as any} onPrepare={vi.fn()}/></I18nProvider>);
  fireEvent.click(await waitFor(() => { const b = q(`[data-movie-open="${m.id}"]`); expect(b).toBeTruthy(); return b; }));
  await waitFor(() => expect(q('[data-movie-media-item="/in/a.png"]')).toBeTruthy());
  const chip = (p: string) => q(`[data-movie-media-item="${p}"] [data-movie-media-label-chip]`);
  expect(chip('/in/a.png').textContent).toBe('Subjects 1 + 2');
  expect(chip('/in/b.png').textContent).toBe('Custom — say what to take from it');
  expect(chip('/in/b.png').classList.contains('is-missing')).toBe(true);
  expect(chip('/in/c.png').textContent).toBe('Label: automatic');
  expect(chip('/in/d.wav')).toBeNull();
  // Pick: the box, Ctrl+click and Shift+click for a range; a plain click still opens the panel.
  expect(q('[data-movie-media-bulk]')).toBeNull();
  fireEvent.click(q('[data-movie-media-select="/in/a.png"]'));
  fireEvent.click(q('[data-movie-media-open="/in/c.png"]'), { shiftKey: true });
  expect(q('[data-movie-media-bulk]').textContent).toContain('3 selected');
  fireEvent.click(q('[data-movie-media-open="/in/d.wav"]'), { ctrlKey: true });
  expect(q('[data-movie-panel="media"]')).toBeNull();
  expect(q('[data-movie-media-bulk]').textContent).toContain('4 selected');
  // One label for all: the sound cannot take it and is named; the cards follow.
  fireEvent.change(q('[data-movie-media-bulk-label]'), { target: { value: 'custom' } });
  expect(q('[data-movie-media-bulk-note]').textContent).toContain('1 of 4 selected media could not take this setting');
  expect(chip('/in/a.png').textContent).toBe('Custom — say what to take from it');
  fireEvent.change(q('[data-movie-media-bulk-take]'), { target: { value: 'the coat' } });
  fireEvent.click(q('[data-movie-media-bulk-take-apply]'));
  expect(chip('/in/c.png').textContent).toBe('Custom: the coat');
  expect(chip('/in/d.wav').textContent).toBe('the coat');
  // Into a scene, all at once.
  fireEvent.change(q('[data-movie-media-bulk-scene]'), { target: { value: 'seg-2' } });
  expect(q('[data-movie-media-item="/in/a.png"] [data-movie-media-used]').textContent).toBe('In B · Reference');
  expect(q('[data-movie-media-item="/in/d.wav"] [data-movie-media-used]').textContent).toBe('In B · Reference');
  fireEvent.click(q('[data-movie-media-bulk-clear]'));
  expect(q('[data-movie-media-bulk]')).toBeNull();
});

it('the proposal shows every planned scene in full — text, length, lines, start/end, status — and the story bible, before anything changes', async () => {
  llmReply = JSON.stringify({ lore: 'A chase at dusk.', segments: [
    { title: 'Start', prompt: 'Wide shot, Anna runs', seconds: 10, continuous: false, entry: 'dusk street', exit: 'alley mouth', dialogue: [{ speaker: 'Anna', line: 'Stop!', delivery: 'shouted' }] },
    { title: 'Catch', prompt: 'Close up of Anna', seconds: 5, continuous: true },
  ] }); llmBase = 'http://127.0.0.1:11434'; generated = [];
  planMock([{ id: 'q', provider: 'local', name: 'q' }]);
  await prepare();
  await planAll('[data-movie-plan-run]');
  expect(q('[data-movie-plan-preview]')).toBeTruthy();
  expect(document.querySelectorAll('[data-movie-scene-card]')).toHaveLength(0); // nothing applied yet
  expect(q('[data-movie-plan-bible]').textContent).toContain('A chase at dusk.');
  const one = q('[data-movie-plan-scene="1"]');
  expect(one.getAttribute('data-movie-plan-status')).toBe('new');
  expect(one.textContent).toContain('Start');
  expect(one.querySelector('[data-movie-plan-prompt]')!.textContent).toBe('Wide shot, Anna runs');
  expect(one.textContent).toContain('10 s (H3 makes 10.13 s)');
  expect(one.textContent).toContain('At the start: dusk street');
  expect(one.textContent).toContain('At the end: alley mouth');
  expect(one.querySelector('[data-movie-plan-lines]')!.textContent).toBe('Anna: “Stop!” (shouted)');
  expect(q('[data-movie-plan-scene="2"]').textContent).toContain('Seamless');
  expect(q('[data-movie-plan-preview]').textContent).toContain('2 scenes · the film will be 15.08 s');
  fireEvent.click(q('[data-movie-plan-apply]'));
  expect(document.querySelectorAll('[data-movie-scene-card]')).toHaveLength(2);
  // Planning again: a changed scene says what it was.
  // (Scene 1 still ends at the alley mouth, so the seamless scene 2 starts there as before.)
  llmReply = JSON.stringify({ lore: 'A chase at dusk.', segments: [{ title: 'Start', prompt: 'Aerial shot, Anna runs', seconds: 10, continuous: false, exit: 'alley mouth' }, { title: 'Catch', prompt: 'Close up of Anna', seconds: 5, continuous: true }] });
  await planAll('[data-movie-plan-run]');
  expect(q('[data-movie-plan-scene="1"]')?.getAttribute('data-movie-plan-status')).toBe('changed');
  expect(q('[data-movie-plan-scene="1"] [data-movie-plan-before]').textContent).toContain('Wide shot, Anna runs');
  expect(q('[data-movie-plan-scene="2"]').getAttribute('data-movie-plan-status')).toBe('same');
});

it('generation settings sit beside the aspect: the movie\'s resolution, Steps and CFG at the model\'s starting values, always shown', async () => {
  const onPrepare = vi.fn();
  render(<I18nProvider><MovieMaker root="/env" models={[h3Base, h3] as any} onPrepare={onPrepare}/></I18nProvider>);
  // There is no Settings source dropdown: resolution, Steps, CFG and the aspect are always there.
  expect(q('[data-movie-render-source]')).toBeNull();
  expect([q('[data-movie-aspect]'), q('[data-movie-render-resolution]'), q('[data-movie-render-steps]'), q('[data-movie-render-cfg]')].every(Boolean)).toBe(true);
  const res = [...q('[data-movie-render-resolution]').querySelectorAll('option')].map(o => (o as HTMLOptionElement).value);
  expect(res.slice(0, 3)).toEqual(['model', '144p', '240p']); expect(res).toContain('720p'); expect(res).not.toContain('fixed'); expect(res).not.toContain('custom');
  // The Turbo file is the default model: its starting values, said so, at the exact 16:9 H3 canvas.
  expect([(q('[data-movie-render-steps]') as HTMLInputElement).value, (q('[data-movie-render-cfg]') as HTMLInputElement).value]).toEqual(['8', '1']);
  expect(q('[data-movie-render-note]').textContent).toBe('Each shot: 1152×672 · 8 steps · CFG 1 · euler / simple — default model: h3_turbo.safetensors. Starting values for a turbo model (recognised from the file name); a scene with another model uses that model\'s values.');
  fireEvent.change(q('[data-movie-render-resolution]'), { target: { value: '720p' } });
  fireEvent.change(q('[data-movie-render-steps]'), { target: { value: '12' } });
  expect(q('[data-movie-render-note]').textContent).toContain('1248×736 · 12 steps · CFG 1');
  fireEvent.click(q('[data-movie-render-reset]'));
  expect((q('[data-movie-render-steps]') as HTMLInputElement).value).toBe('8');
  expect(q('[data-movie-render-reset]')).toBeNull();
  // Another default model brings its own starting values.
  fireEvent.click(q('[data-movie-scene-add]'));
  fireEvent.change(q('[data-movie-shot-model]'), { target: { value: 'h3_base.safetensors' } });
  expect([(q('[data-movie-render-steps]') as HTMLInputElement).value, (q('[data-movie-render-cfg]') as HTMLInputElement).value]).toEqual(['30', '3']);
  // A scene with its own model shows that model's values as what an empty field means, and can set its own.
  fireEvent.change(inScene('seg-1', '[data-movie-shot-own-model]'), { target: { value: 'h3_turbo.safetensors' } });
  expect((inScene('seg-1', '[data-movie-shot-steps]') as unknown as HTMLInputElement).placeholder).toBe('8');
  fireEvent.change(inScene('seg-1', '[data-movie-shot-steps]'), { target: { value: '6' } });
  fireEvent.click(inScene('seg-1', '[data-movie-shot-prepare]'));
  expect(onPrepare.mock.calls[0][0]).toMatchObject({ model: { path: '/m/h3_turbo' }, size: { width: 1248, height: 736 }, sampling: { steps: 6, cfg: 1, sampler: 'euler', scheduler: 'simple' } });
});

it('music in step 1: instrumental presets in the model\'s dialect with their tempo, own lyrics, and the planner can write the music', async () => {
  llmReply = JSON.stringify({ music: { style: 'synthwave, female vocal, English', bpm: 110, lyrics: '[Verse]\nNeon rain' } }); llmBase = 'http://127.0.0.1:11434'; generated = [];
  planMock([{ id: 'q', provider: 'local', name: 'q' }]);
  render(<I18nProvider><MovieMaker root="/env" models={[yue] as any}/></I18nProvider>);
  fireEvent.change(q('[data-movie-story]'), { target: { value: 'Anna runs through neon rain.' } });
  await waitFor(() => expect(q('[data-movie-llm]')).toBeTruthy());
  // Music is optional: off, only the switch and what it means are shown.
  expect((q('[data-movie-music-on]') as HTMLInputElement).checked).toBe(false);
  expect(q('[data-movie-music-on-hint]').textContent).toContain('only the sound MiniMax H3 makes');
  expect(q('[data-movie-music-preset]')).toBeNull();
  fireEvent.click(q('[data-movie-music-on]'));
  expect(q('[data-movie-music-on-hint]').textContent).toContain('as long as the film');
  // Instrumental by default: no lyrics field, and it says so.
  expect((q('[data-movie-music-kind-option="instrumental"]') as HTMLInputElement).checked).toBe(true);
  expect(q('[data-movie-music-lyrics]')).toBeNull();
  expect(q('[data-movie-music-kind-hint]').textContent).toContain('no lyrics are sent');
  const names = [...q('[data-movie-music-preset]').querySelectorAll('option')].map(o => o.textContent);
  expect(names).toContain('Cinematic orchestral'); expect(names[0]).toBe('— own description —');
  fireEvent.change(q('[data-movie-music-preset]'), { target: { value: 'noir-jazz' } });
  // Only YuE2 is installed: the preset reads as a YuE2 Style line; YuE2 has no tempo control.
  expect((q('[data-movie-music-prompt]') as HTMLTextAreaElement).value).toBe('Instrumental, noir jazz, 85 BPM, smoky muted trumpet, upright bass, brushed drums, late night, moody, no vocals');
  expect(q('[data-movie-music-bpm]')).toBeNull();
  // Editing the text leaves the preset ("own description").
  fireEvent.change(q('[data-movie-music-prompt]'), { target: { value: 'noir jazz, slower' } });
  expect((q('[data-movie-music-preset]') as HTMLSelectElement).value).toBe('');
  fireEvent.change(q('[data-movie-music-prompt]'), { target: { value: '' } });
  fireEvent.click(q('[data-movie-music-kind-option="song"]'));
  expect(q('[data-movie-music-kind-hint]').textContent).toContain('Music with sung lyrics');
  fireEvent.click(q('[data-movie-music-write]'));
  await waitFor(() => expect(q('[data-movie-music-proposal]')).toBeTruthy());
  expect(generated[0].request.system).toContain('"lyrics": string');
  expect(generated[0].request.prompt).toContain('Anna runs through neon rain.');
  expect(q('[data-movie-music-proposal]').textContent).toContain('synthwave, female vocal, English');
  expect(q('[data-movie-music-proposal]').textContent).toContain('Neon rain');
  fireEvent.click(q('[data-movie-music-apply]'));
  expect((q('[data-movie-music-prompt]') as HTMLTextAreaElement).value).toBe('synthwave, female vocal, English');
  expect((q('[data-movie-music-lyrics]') as HTMLTextAreaElement).value).toBe('[Verse]\nNeon rain');
  expect(q('[data-movie-music-proposal]')).toBeNull();
});

it('ACE-Step music shows tempo and, for lyrics, the lyrics language; a preset sets its tempo', async () => {
  render(<I18nProvider><MovieMaker root="/env" models={[ace] as any}/></I18nProvider>);
  fireEvent.click(q('[data-movie-music-on]'));
  fireEvent.change(q('[data-movie-music-preset]'), { target: { value: 'ambient' } });
  expect((q('[data-movie-music-prompt]') as HTMLTextAreaElement).value).toBe('ambient, instrumental, warm synth pads, soft evolving textures, slow, calm, spacious reverb');
  expect((q('[data-movie-music-bpm]') as HTMLInputElement).value).toBe('70');
  expect(q('[data-movie-music-language]')).toBeNull();
  fireEvent.click(q('[data-movie-music-kind-option="song"]'));
  fireEvent.change(q('[data-movie-music-lyrics]'), { target: { value: '[Verse] la' } });
  fireEvent.change(q('[data-movie-music-language]'), { target: { value: 'de' } });
  expect((q('[data-movie-music-language]') as HTMLSelectElement).value).toBe('de');
});

it('the movie survives leaving the tab or restarting: the working draft is restored, and New clears it', async () => {
  const first = render(<I18nProvider><MovieMaker/></I18nProvider>);
  fireEvent.change(q('[data-movie-title]'), { target: { value: 'Keep me' } });
  fireEvent.click(q('[data-movie-scene-add]'));
  first.unmount();
  render(<I18nProvider><MovieMaker/></I18nProvider>);
  expect((q('[data-movie-title]') as HTMLInputElement).value).toBe('Keep me');
  expect(document.querySelectorAll('[data-movie-scene-card]')).toHaveLength(1);
  expect(q('[data-movie-note]').textContent).toBe('Your unsaved movie was restored.');
  expect(q('[data-movie-dirty]')).toBeTruthy();
  vi.spyOn(window, 'confirm').mockReturnValue(true);
  fireEvent.click(q('[data-movie-new]'));
  await waitFor(() => expect((q('[data-movie-title]') as HTMLInputElement).value).toBe(''));
  cleanup();
  render(<I18nProvider><MovieMaker/></I18nProvider>);
  expect((q('[data-movie-title]') as HTMLInputElement).value).toBe('');
});

it('a working draft that cannot be read is kept as a file, and stays in DEAS until that worked', async () => {
  const draft = 'deas.pref.wizards.movie.draft', held = 'deas.pref.wizards.movie.draftUnreadable', text = '{"movie":{"id":"old"},"dirty":true}';
  const usual = vi.mocked(invoke).getMockImplementation()!;
  let full = true; const kept: string[] = [];
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command !== 'native_movie_keep_draft') return usual(command, args);
    if (full) throw 'MOVIE_WRITE';
    kept.push((args as { text: string }).text); return '/data/movies/unreadable-drafts/draft-1.json';
  });
  localStorage.setItem(draft, text);
  const first = render(<I18nProvider><MovieMaker/></I18nProvider>);
  await screen.findByText(/A copy is kept inside DEAS/);
  first.unmount();
  expect(JSON.parse(localStorage.getItem(held)!)).toBe(text);
  // The next start tries again.
  full = false;
  render(<I18nProvider><MovieMaker/></I18nProvider>);
  await screen.findByText(/unreadable-drafts\/draft-1\.json/);
  expect(kept).toEqual([text]);
  expect(localStorage.getItem(held)).toBeNull();
});

it('removing a made scene asks first; cancelling keeps it, an unmade one goes without a question', async () => {
  let m = applyPlan(setBrief(newMovie('mm', 'F'), { story: 's' }), { lore: 'l', segments: [{ title: 'A', prompt: 'a', seconds: 5, continuous: false, dialogue: [] }, { title: 'B', prompt: 'b', seconds: 5, continuous: false, dialogue: [] }] });
  m = completeItem(m, 'seg-1', { outputId: '/out/a.mp4' });
  localStorage.setItem('deas.pref.wizards.movie.draft', JSON.stringify({ movie: m, dirty: true }));
  view();
  const ask = vi.spyOn(window, 'confirm').mockReturnValue(false);
  fireEvent.click(q('[data-movie-scene-remove="seg-1"]'));
  expect(ask).toHaveBeenCalledWith('A is already made. Remove it from the movie? Its clip file stays on disk.');
  expect(document.querySelectorAll('[data-movie-scene-card]')).toHaveLength(2);
  ask.mockClear();
  fireEvent.click(q('[data-movie-scene-remove="seg-2"]'));
  expect(ask).not.toHaveBeenCalled();
  expect([...document.querySelectorAll('[data-movie-scene-card]')].map(c => c.getAttribute('data-movie-scene-card'))).toEqual(['seg-1']);
  ask.mockReturnValue(true);
  fireEvent.click(q('[data-movie-scene-remove="seg-1"]'));
  expect(q('[data-movie-scenes-empty]')).toBeTruthy();
});

const deferred = <T,>() => {
  let resolve!: (value: T | PromiseLike<T>) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((res, rej) => { resolve = res; reject = rej; });
  return { promise, resolve, reject };
};

it('shares one generation slot across scene, chain and music handoffs, defers New/Open while a stage is active, and keeps stitch Stop reachable', async () => {
  let mA = applyPlan(setBrief(newMovie('movie-a', 'Movie A'), { story: 's' }), { lore: 'l', segments: [
    { title: 'A', prompt: 'a', seconds: 5, continuous: false, dialogue: [] },
    { title: 'B', prompt: 'b', seconds: 5, continuous: false, dialogue: [] },
  ] });
  mA = setMusicPrompt(completeItem(mA, 'seg-1', { outputId: '/out/a.mp4', seconds: 5 }), 'calm piano');
  const mB = applyPlan(setBrief(newMovie('movie-b', 'Movie B'), { story: 's' }), { lore: 'l', segments: [
    { title: 'One', prompt: 'one', seconds: 5, continuous: false, dialogue: [] },
  ] });
  stored[mA.id] = JSON.stringify(mA); stored[mB.id] = JSON.stringify(mB);
  const joinWait = deferred<void>();
  vi.mocked(assembleRun.realAssembleDeps).mockImplementation((_ep, onJob) => ({
    inspect: async p => ({ sourceId: p, blockers: [], durationSeconds: 5 }), upload: async id => id,
    preflight: async () => ({ ok: true, issues: [], seconds: 10 }), epoch: async () => ({ epoch: 1, stopping: false }),
    run: async () => { const job = { id: 'job-join', state: 'running', outputs: [] } as any; onJob(job); return job; },
    wait: async j => { await joinWait.promise; return { ...j, state: 'cancelled', outputs: [] }; },
    stitch: async () => { throw new Error('no blend'); },
  }));
  vi.mocked(assembleRun.stopAssemblyJob).mockResolvedValue(undefined as any);
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    const a = args as Record<string, any>;
    if (command === 'native_movie_list') return { movies: Object.entries(stored).map(([id, text]) => { const x = JSON.parse(text); return { id, title: x.title, items: x.items.length, targetSeconds: x.targetSeconds, updated: 1 }; }), damaged: 0 };
    if (command === 'native_movie_open') return stored[a.id];
    if (command === 'native_movie_check') return { missing: [], checked: 1, truncated: false };
    if (command === 'native_llm_models') return { models: [], warnings: [] };
    if (command === 'native_logs_movie_notice') return null;
    throw new Error('unexpected ' + String(command));
  });
  const onPrepare = vi.fn();
  const ui = (outcome?: any, handoff?: number) => <I18nProvider><MovieMaker root="/env" endpoint="http://backend" models={[h3, ace] as any} onPrepare={onPrepare} outcome={outcome} handoff={handoff}/></I18nProvider>;
  const view = render(ui());
  fireEvent.click(await waitFor(() => { const b = q('[data-movie-open="movie-a"]'); expect(b).toBeTruthy(); return b; }));
  await waitFor(() => expect((q('[data-movie-title]') as HTMLInputElement).value).toBe('Movie A'));

  // 1. Scene generation in flight blocks music Prepare/Generate, other scene Prepare/Make, and New/Open, while navigation stays usable.
  fireEvent.click(inScene('seg-2', '[data-movie-shot-make]'));
  expect(onPrepare).toHaveBeenCalledTimes(1);
  openCard('music');
  expect((q('[data-movie-music-prepare]') as HTMLButtonElement).disabled).toBe(true);
  expect((q('[data-movie-music-generate]') as HTMLButtonElement).disabled).toBe(true);
  fireEvent.click(q('[data-movie-music-generate]'));
  expect((inScene('seg-1', '[data-movie-shot-prepare]') as HTMLButtonElement).disabled).toBe(true);
  expect((inScene('seg-1', '[data-movie-shot-make]') as HTMLButtonElement).disabled).toBe(true);
  expect((q('[data-movie-new]') as HTMLButtonElement).disabled).toBe(true);
  expect((q('[data-movie-open="movie-b"]') as HTMLButtonElement).disabled).toBe(true);
  fireEvent.click(q('[data-movie-new]'));
  fireEvent.click(q('[data-movie-open="movie-b"]'));
  expect(onPrepare).toHaveBeenCalledTimes(1);
  expect((q('[data-movie-title]') as HTMLInputElement).value).toBe('Movie A');
  view.rerender(ui({ n: 1, run: { state: 'failed', error: 'stopped' } }, 1));
  await waitFor(() => expect((q('[data-movie-new]') as HTMLButtonElement).disabled).toBe(false));

  // 2. Music generation in flight likewise blocks scene Prepare/Make and New/Open until the music run settles.
  openCard('music');
  fireEvent.click(q('[data-movie-music-generate]'));
  expect(onPrepare).toHaveBeenCalledTimes(2);
  expect((inScene('seg-1', '[data-movie-shot-prepare]') as HTMLButtonElement).disabled).toBe(true);
  expect((inScene('seg-1', '[data-movie-shot-make]') as HTMLButtonElement).disabled).toBe(true);
  expect((q('[data-movie-new]') as HTMLButtonElement).disabled).toBe(true);
  fireEvent.click(inScene('seg-1', '[data-movie-shot-prepare]'));
  expect(onPrepare).toHaveBeenCalledTimes(2);
  view.rerender(ui({ n: 2, run: { state: 'succeeded', job: { id: 'jm' }, picture: { path: '/out/bed.flac', audio: true, width: 0, height: 0, seed: 1, checkpoint: 'ace' } } }, 2));
  await waitFor(() => expect((inScene('seg-2', '[data-movie-shot-make]') as HTMLButtonElement).disabled).toBe(false));

  // 3. Active stitch keeps its handle and Stop button reachable, defers New/Open until settled, then releases cleanly.
  fireEvent.click(inScene('seg-2', '[data-movie-shot-make]'));
  view.rerender(ui({ n: 3, run: { state: 'succeeded', job: { id: 'j2' }, picture: vid('/out/b.mp4') } }, 3));
  openCard('film');
  await waitFor(() => expect(q('[data-movie-film-stop]')).toBeTruthy());
  expect((q('[data-movie-new]') as HTMLButtonElement).disabled).toBe(true);
  expect((q('[data-movie-open="movie-b"]') as HTMLButtonElement).disabled).toBe(true);
  fireEvent.click(q('[data-movie-new]'));
  pick('seg-1'); openCard('film'); // navigation remains available and Stop stays reachable
  expect(q('[data-movie-film-stop]')).toBeTruthy();
  fireEvent.click(q('[data-movie-film-stop]'));
  expect(assembleRun.stopAssemblyJob).toHaveBeenCalledWith(expect.objectContaining({ id: 'job-join' }));
  await act(async () => { joinWait.resolve(); await joinWait.promise; });
  await waitFor(() => expect((q('[data-movie-open="movie-b"]') as HTMLButtonElement).disabled).toBe(false));
  vi.spyOn(window, 'confirm').mockReturnValue(true);
  fireEvent.click(q('[data-movie-open="movie-b"]'));
  await waitFor(() => expect((q('[data-movie-title]') as HTMLInputElement).value).toBe('Movie B'));
  expect(onPrepare).toHaveBeenCalledTimes(3);
});

it('deferred scene and chain completions reject revised/replaced scenes, changed later-scene chain references and changed H3 audio-reference inputs', async () => {
  let mA = applyPlan(setBrief(newMovie('movie-a', 'Movie A'), { story: 's' }), { lore: 'l', segments: [
    { title: 'A', prompt: 'v1', seconds: 5, continuous: false, dialogue: [] },
    { title: 'B', prompt: 'b', seconds: 5, continuous: false, dialogue: [] },
  ] });
  mA = addMedia(completeItem(mA, 'seg-1', { outputId: '/out/a-v1.mp4', jobId: 'job-v1', seconds: 5 }), [{ path: '/pics/ben.png', media: 'image', note: 'Ben' }]);
  let mRef = applyPlan(setBrief(newMovie('movie-ref', 'Ref Movie'), { story: 's' }), { lore: 'l', segments: [
    { title: 'One', prompt: 'one', seconds: 5, continuous: false, dialogue: [] },
    { title: 'Two', prompt: 'two', seconds: 5, continuous: false, dialogue: [] },
  ] });
  mRef = setSceneInputs(mRef, 'seg-2', { refs: [{ path: '/pics/anna.png', media: 'image', mediaMode: 'video', second: 0, strength: 1 }] });
  mRef = setMix(setMusicFile(mRef, '/music/bed.flac'), { mode: 'h3-reference' });
  stored[mA.id] = JSON.stringify(mA); stored[mRef.id] = JSON.stringify(mRef);
  const joins: string[][] = [];
  vi.mocked(assembleRun.realAssembleDeps).mockReturnValue({
    inspect: async p => ({ sourceId: p, blockers: [], durationSeconds: 5 }), upload: async id => id,
    preflight: async () => ({ ok: true, issues: [], seconds: 10 }), epoch: async () => ({ epoch: 1, stopping: false }),
    run: async intent => { joins.push((intent.h3.join as any).files.map((f: any) => f.filename)); return { id: 'jf', state: 'running', outputs: [] }; },
    wait: async j => ({ ...j, state: 'succeeded', outputRoot: '/out', outputs: [{ filename: 'film.mp4', subfolder: 'video' }] }),
    stitch: async () => { throw new Error('no blend'); },
  });
  const onPrepare = vi.fn();
  let musicPathPick = '/music/other.flac';
  const ui = (outcome?: any, handoff?: number) => <I18nProvider><MovieMaker root="/env" endpoint="http://backend" models={[h3] as any} onPrepare={onPrepare} outcome={outcome} handoff={handoff}/></I18nProvider>;
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    const a = args as Record<string, any>;
    if (command === 'native_movie_list') return { movies: Object.entries(stored).map(([id, text]) => { const x = JSON.parse(text); return { id, title: x.title, items: x.items.length, targetSeconds: x.targetSeconds, updated: 1 }; }), damaged: 0 };
    if (command === 'native_movie_save') { const x = JSON.parse(a.manifest); stored[x.id] = a.manifest; return x.id; }
    if (command === 'native_movie_open') return stored[a.id];
    if (command === 'native_movie_check') return { missing: [], checked: 1, truncated: false };
    if (command === 'native_llm_models') return { models: [], warnings: [] };
    if (command === 'native_logs_movie_notice') return null;
    if (command === 'native_movie_music_info') return { seconds: 40 };
    if (command === 'native_movie_pick_music') return musicPathPick;
    throw new Error('unexpected ' + String(command));
  });
  const view = render(ui());
  fireEvent.click(await waitFor(() => { const b = q('[data-movie-open="movie-a"]'); expect(b).toBeTruthy(); return b; }));
  await waitFor(() => expect((q('[data-movie-title]') as HTMLInputElement).value).toBe('Movie A'));

  // 1. Edited scene revision: rev 2 starts, user edits to rev 3 before rev 2 finishes -> stale rev 2 result is ignored, rev 1 history stays.
  fireEvent.change(inScene('seg-1', '[data-movie-seg-prompt]'), { target: { value: 'v2' } });
  fireEvent.click(inScene('seg-1', '[data-movie-shot-make]'));
  expect(onPrepare).toHaveBeenCalledTimes(1);
  view.rerender(ui({ n: 1, run: { state: 'running', job: { id: 'job-v2' } } }, 1));
  await waitFor(() => expect(stateOf('seg-1')).toBe('making …'));
  fireEvent.change(inScene('seg-1', '[data-movie-seg-prompt]'), { target: { value: 'v3' } });
  expect(stateOf('seg-1')).toBe('not made');
  view.rerender(ui({ n: 1, run: { state: 'succeeded', job: { id: 'job-v2' }, picture: vid('/out/a-v2.mp4') } }, 1));
  expect(stateOf('seg-1')).toBe('not made');
  fireEvent.click(q('[data-movie-save]'));
  await waitFor(() => expect(q('[data-movie-dirty]')).toBeNull());
  const savedSeg1 = JSON.parse(calls('native_movie_save')[0].manifest as string).items.find((i: any) => i.id === 'seg-1');
  expect([savedSeg1.state, savedSeg1.revision, savedSeg1.revisions.find((r: any) => r.n === 3)?.result]).toEqual(['planned', 3, undefined]);
  expect(savedSeg1.revisions.find((r: any) => r.n === 1)?.result).toEqual({ outputId: '/out/a-v1.mp4', jobId: 'job-v1', seconds: 5 });

  // 2. Replaced scene (same `seg-2` id and revision 1): late completion for the removed scene does not complete the new `seg-2`.
  fireEvent.click(inScene('seg-2', '[data-movie-shot-make]'));
  expect(onPrepare).toHaveBeenCalledTimes(2);
  fireEvent.change(inScene('seg-2', '[data-movie-seg-prompt]'), { target: { value: 'discarded' } });
  fireEvent.click(q('[data-movie-scene-remove="seg-2"]'));
  pick('seg-1'); fireEvent.click(q('[data-movie-scene-add]'));
  expect(q('[data-movie-scene-card="seg-2"]')).toBeTruthy();
  view.rerender(ui({ n: 2, run: { state: 'succeeded', job: { id: 'job-seg2-old' }, picture: vid('/out/seg2-old.mp4') } }, 2));
  expect(stateOf('seg-2')).toBe('not made');

  // 3. Continuity chain: removing a later scene's reference invalidates even step 0 (`seg-1`), while an unchanged chain completes per step.
  fireEvent.change(q('[data-movie-transition="seg-2"]'), { target: { value: 'seamless' } });
  fireEvent.click(q('[data-movie-media-open="/pics/ben.png"]'));
  fireEvent.click(q('[data-movie-media-scene="seg-2"]'));
  fireEvent.click(inScene('seg-1', '[data-movie-shot-make]'));
  expect(onPrepare).toHaveBeenCalledTimes(3);
  expect(onPrepare.mock.calls[2][0]).toMatchObject({ pipeline: 'ref2v', videoRefs: [expect.objectContaining({ path: '/pics/ben.png' })] });
  fireEvent.click(q('[data-movie-media-open="/pics/ben.png"]'));
  fireEvent.click(q('[data-movie-media-auto]')); // removes `/pics/ben.png` from `seg-2` while `seg-1` itself is untouched
  view.rerender(ui({ n: 3, run: { state: 'succeeded', job: { id: 'jc1' }, picture: vid('/out/c1.mp4'), step: { index: 0, shotId: 'seg-1', total: 2 } } }, 3));
  view.rerender(ui({ n: 3, run: { state: 'succeeded', job: { id: 'jc2' }, picture: vid('/out/c2.mp4'), step: { index: 1, shotId: 'seg-2', total: 2 } } }, 3));
  expect([stateOf('seg-1'), stateOf('seg-2'), joins.length]).toEqual(['not made', 'not made', 0]);

  fireEvent.click(q('[data-movie-media-open="/pics/ben.png"]'));
  fireEvent.click(q('[data-movie-media-scene="seg-2"]'));
  fireEvent.click(inScene('seg-1', '[data-movie-shot-make]'));
  expect(onPrepare).toHaveBeenCalledTimes(4);
  view.rerender(ui({ n: 4, run: { state: 'succeeded', job: { id: 'jc3' }, picture: vid('/out/c3.mp4'), step: { index: 0, shotId: 'seg-1', total: 2 } } }, 4));
  await waitFor(() => expect(stateOf('seg-1')).toBe('made'));
  view.rerender(ui({ n: 4, run: { state: 'succeeded', job: { id: 'jc4' }, picture: vid('/out/c4.mp4'), step: { index: 1, shotId: 'seg-2', total: 2 } } }, 4));
  await waitFor(() => expect(stateOf('seg-2')).toBe('made'));
  await waitFor(() => expect(joins).toEqual([['/out/c3.mp4', '/out/c4.mp4']]));
  await waitFor(() => expect((q('[data-movie-open="movie-ref"]') as HTMLButtonElement).disabled).toBe(false));

  // 4. H3 audio-reference mode: changing an earlier scene's length or the music file invalidates the in-flight shot's audio slice.
  vi.spyOn(window, 'confirm').mockReturnValue(true);
  fireEvent.click(q('[data-movie-open="movie-ref"]'));
  await waitFor(() => expect((q('[data-movie-title]') as HTMLInputElement).value).toBe('Ref Movie'));
  await waitFor(() => expect(calls('native_movie_music_info')).toHaveLength(1));
  fireEvent.click(inScene('seg-2', '[data-movie-shot-make]'));
  expect(onPrepare).toHaveBeenCalledTimes(5);
  expect(onPrepare.mock.calls[4][0]).toMatchObject({ audioRef: { path: '/music/bed.flac', trimStart: 5.167, trimEnd: 10.167 } });
  fireEvent.change(inScene('seg-1', '[data-movie-seg-seconds]'), { target: { value: '8' } });
  view.rerender(ui({ n: 5, run: { state: 'succeeded', job: { id: 'jr5' }, picture: vid('/out/ref-stale-trim.mp4') } }, 5));
  expect(stateOf('seg-2')).toBe('not made');

  fireEvent.click(inScene('seg-2', '[data-movie-shot-make]'));
  expect(onPrepare).toHaveBeenCalledTimes(6);
  openCard('music');
  fireEvent.click(q('[data-movie-music-pick]'));
  await waitFor(() => expect(q('[data-movie-music-file]')?.textContent).toBe('other.flac'));
  view.rerender(ui({ n: 6, run: { state: 'succeeded', job: { id: 'jr6' }, picture: vid('/out/ref-stale-track.mp4') } }, 6));
  expect(stateOf('seg-2')).toBe('not made');
});

it('deferred film and mix completions do not mark the draft complete after assembly inputs or mix settings changed, releasing the slot when settled', async () => {
  const mJoin = filmMovie(true);
  const mMix = setMusicFile(scoredMovie(true), '/music/bed.wav');
  const mMixId = 'movie-mix';
  stored[mJoin.id] = JSON.stringify(mJoin);
  stored[mMixId] = JSON.stringify({ ...mMix, id: mMixId, title: 'Mix Movie' });
  const joinWaits: ReturnType<typeof deferred<string>>[] = [];
  const mixWaits: ReturnType<typeof deferred<{ path: string; seconds: number; ducked: boolean }>>[] = [];
  vi.mocked(assembleRun.realAssembleDeps).mockReturnValue({
    inspect: async p => ({ sourceId: p, blockers: [], durationSeconds: 5 }), upload: async id => id,
    preflight: async () => ({ ok: true, issues: [], seconds: 10 }), epoch: async () => ({ epoch: 1, stopping: false }),
    run: async () => ({ id: `jf-${joinWaits.length + 1}`, state: 'running', outputs: [] }),
    wait: async j => { const d = deferred<string>(); joinWaits.push(d); const file = await d.promise; return { ...j, state: 'succeeded', outputRoot: '/out', outputs: [{ filename: file, subfolder: 'video' }] }; },
    stitch: async () => { throw new Error('no blend'); },
  });
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    const a = args as Record<string, any>;
    if (command === 'native_movie_list') return { movies: Object.entries(stored).map(([id, text]) => { const x = JSON.parse(text); return { id, title: x.title, items: x.items.length, targetSeconds: x.targetSeconds, updated: 1 }; }), damaged: 0 };
    if (command === 'native_movie_open') return stored[a.id];
    if (command === 'native_movie_check') return { missing: [], checked: 1, truncated: false };
    if (command === 'native_llm_models') return { models: [], warnings: [] };
    if (command === 'native_logs_movie_notice') return null;
    if (command === 'native_movie_mix') { const d = deferred<{ path: string; seconds: number; ducked: boolean }>(); mixWaits.push(d); return d.promise; }
    throw new Error('unexpected ' + String(command));
  });
  render(<I18nProvider><MovieMaker root="/env" endpoint="http://backend" models={[h3] as any} onPrepare={vi.fn()}/></I18nProvider>);
  fireEvent.click(await waitFor(() => { const b = q(`[data-movie-open="${mJoin.id}"]`); expect(b).toBeTruthy(); return b; }));
  await waitFor(() => expect(q('[data-movie-film-card]')).toBeTruthy());
  openCard('film');
  fireEvent.click(await waitFor(() => { const b = q('[data-movie-film-run]'); expect((b as HTMLButtonElement).disabled).toBe(false); return b; }));
  await waitFor(() => expect(joinWaits).toHaveLength(1));
  expect(q('[data-movie-film-progress]')).toBeTruthy();
  expect(q('[data-movie-film-stop]')).toBeTruthy();
  expect((q('[data-movie-new]') as HTMLButtonElement).disabled).toBe(true);
  // Editing a scene changes the assembly inputs while the join is in flight; its late completion must not mark the film made.
  fireEvent.change(inScene('seg-2', '[data-movie-seg-prompt]'), { target: { value: 'changed shot' } });
  joinWaits[0].resolve('stale-film.mp4');
  openCard('film');
  await waitFor(() => expect(q('[data-movie-film-progress]')).toBeNull());
  expect(q('[data-movie-film-video]')).toBeNull();
  expect(q('[data-movie-film-card]').textContent).toContain('not made');

  // Mix: changing levelDb while mixing keeps New/Open deferred until settled, ignores the stale mix, and then allows New movie cleanly.
  vi.spyOn(window, 'confirm').mockReturnValue(true);
  fireEvent.click(q(`[data-movie-open="${mMixId}"]`));
  await waitFor(() => expect((q('[data-movie-title]') as HTMLInputElement).value).toBe('Mix Movie'));
  openCard('music');
  fireEvent.click(await waitFor(() => { const b = q('[data-movie-music-run]'); expect((b as HTMLButtonElement).disabled).toBe(false); return b; }));
  await waitFor(() => expect(mixWaits).toHaveLength(1));
  expect((q('[data-movie-new]') as HTMLButtonElement).disabled).toBe(true);
  fireEvent.change(q('[data-movie-mix="levelDb"]'), { target: { value: '-20' } });
  await act(async () => {
    mixWaits[0].resolve({ path: '/out/video/stale-scored.mp4', seconds: 10, ducked: true });
    await mixWaits[0].promise;
  });
  await waitFor(() => expect((q('[data-movie-music-run]') as HTMLButtonElement).disabled).toBe(false));
  expect(q('[data-movie-scored-video]')).toBeNull();
  expect(q('[data-movie-note]').textContent).toContain('the movie changed in the meantime');
  expect((q('[data-movie-new]') as HTMLButtonElement).disabled).toBe(false);
  fireEvent.click(q('[data-movie-new]'));
  await waitFor(() => expect((q('[data-movie-title]') as HTMLInputElement).value).toBe(''));
  expect([q('[data-movie-dirty]'), q('[data-movie-note]')]).toEqual([null, null]);
});

it('Stop after this step lets the active scene or Continuity chain finish and keeps its clip without starting stitch, music or mix', async () => {
  let mStop = applyPlan(setBrief(newMovie('movie-stop', 'Stop Last'), { story: 's' }), { lore: 'l', segments: [
    { title: 'A', prompt: 'a', seconds: 5, continuous: false, dialogue: [] },
    { title: 'B', prompt: 'b', seconds: 4, continuous: false, dialogue: [] },
  ] });
  mStop = setMusicPrompt(completeItem(mStop, 'seg-1', { outputId: '/out/a.mp4', seconds: 5 }), 'calm piano');
  const mChain = applyPlan(setBrief(newMovie('movie-chain', 'Stop Chain'), { story: 's' }), { lore: 'l', segments: [
    { title: 'Start', prompt: 'a', seconds: 5, continuous: false, dialogue: [] },
    { title: 'Cont', prompt: 'b', seconds: 4, continuous: true, dialogue: [] },
  ] });
  stored[mStop.id] = JSON.stringify(mStop); stored[mChain.id] = JSON.stringify(mChain);
  const joins: string[][] = [];
  let mixes = 0;
  vi.mocked(assembleRun.realAssembleDeps).mockReturnValue({
    inspect: async p => ({ sourceId: p, blockers: [], durationSeconds: 5 }), upload: async id => id,
    preflight: async () => ({ ok: true, issues: [], seconds: 9 }), epoch: async () => ({ epoch: 1, stopping: false }),
    run: async intent => { joins.push((intent.h3.join as any).files.map((f: any) => f.filename)); return { id: 'jf', state: 'running', outputs: [] }; },
    wait: async j => ({ ...j, state: 'succeeded', outputRoot: '/out', outputs: [{ filename: 'film.mp4', subfolder: 'video' }] }),
    stitch: async () => { throw new Error('no blend'); },
  });
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    const a = args as Record<string, any>;
    if (command === 'native_movie_list') return { movies: Object.entries(stored).map(([id, text]) => { const x = JSON.parse(text); return { id, title: x.title, items: x.items.length, targetSeconds: x.targetSeconds, updated: 1 }; }), damaged: 0 };
    if (command === 'native_movie_save') { const x = JSON.parse(a.manifest); stored[x.id] = a.manifest; return x.id; }
    if (command === 'native_movie_open') return stored[a.id];
    if (command === 'native_movie_check') return { missing: [], checked: 1, truncated: false };
    if (command === 'native_llm_models') return { models: [], warnings: [] };
    if (command === 'native_logs_movie_notice') return null;
    if (command === 'native_movie_mix') { mixes++; return { path: '/out/video/scored.mp4', seconds: 9, ducked: true }; }
    throw new Error('unexpected ' + String(command));
  });
  const onPrepare = vi.fn();
  const ui = (outcome?: any, handoff?: number) => <I18nProvider><MovieMaker root="/env" endpoint="http://backend" models={[h3, ace] as any} onPrepare={onPrepare} outcome={outcome} handoff={handoff}/></I18nProvider>;
  const view = render(ui());
  fireEvent.click(await waitFor(() => { const b = q('[data-movie-open="movie-stop"]'); expect(b).toBeTruthy(); return b; }));
  await waitFor(() => expect(q('[data-movie-run]')).toBeTruthy());
  fireEvent.click(q('[data-movie-run]'));
  await waitFor(() => expect(onPrepare).toHaveBeenCalledTimes(1));
  expect(onPrepare.mock.calls[0][0]).toMatchObject({ strategy: 'seg-2', run: true });
  view.rerender(ui({ n: 1, run: { state: 'running', job: { id: 'j2' } } }, 1));
  await waitFor(() => expect(stateOf('seg-2')).toBe('making …'));
  fireEvent.click(q('[data-movie-run-stop]'));
  expect(q('[data-movie-run-stop]')).toBeNull();
  expect(stateOf('seg-2')).toBe('making …'); // current stage keeps running with progress
  view.rerender(ui({ n: 1, run: { state: 'succeeded', job: { id: 'j2' }, picture: vid('/out/b.mp4') } }, 1));
  await waitFor(() => expect(stateOf('seg-2')).toBe('made'));
  expect(inScene('seg-2', '[data-movie-shot-video]')).toBeTruthy();
  // The clip comes first in the panel, above the length and the prompt.
  expect(inScene('seg-2', '[data-movie-shot-video]').compareDocumentPosition(inScene('seg-2', '[data-movie-seg-prompt]')) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  expect([joins.length, onPrepare.mock.calls.length, mixes]).toEqual([0, 1, 0]);
  expect(q('[data-movie-film-card]').textContent).toContain('not made');
  // Saving and reopening a movie with all scenes made and an unmade film still starts nothing.
  fireEvent.click(q('[data-movie-save]'));
  await waitFor(() => expect(q('[data-movie-dirty]')).toBeNull());
  fireEvent.click(q('[data-movie-open="movie-stop"]'));
  await waitFor(() => expect(q('[data-movie-note]')?.textContent).toBe('Opened. Nothing was started.'));
  expect([joins.length, onPrepare.mock.calls.length, mixes]).toEqual([0, 1, 0]);

  // A Continuity chain remains one wizard stage: stopping during step 0 records both shots and stops before stitching.
  fireEvent.click(q('[data-movie-open="movie-chain"]'));
  await waitFor(() => expect((q('[data-movie-title]') as HTMLInputElement).value).toBe('Stop Chain'));
  fireEvent.click(q('[data-movie-run]'));
  await waitFor(() => expect(onPrepare).toHaveBeenCalledTimes(2));
  expect(onPrepare.mock.calls[1][0]).toMatchObject({ continuity: { shotIds: ['seg-1', 'seg-2'] }, run: true });
  view.rerender(ui({ n: 2, run: { state: 'running', step: { index: 0, shotId: 'seg-1', total: 2 } } }, 2));
  await waitFor(() => expect(stateOf('seg-1')).toBe('making …'));
  fireEvent.click(q('[data-movie-run-stop]'));
  view.rerender(ui({ n: 2, run: { state: 'succeeded', job: { id: 'jc1' }, picture: vid('/out/c1.mp4'), step: { index: 0, shotId: 'seg-1', total: 2 } } }, 2));
  await waitFor(() => expect(stateOf('seg-1')).toBe('made'));
  view.rerender(ui({ n: 2, run: { state: 'succeeded', job: { id: 'jc2' }, picture: vid('/out/c2.mp4'), step: { index: 1, shotId: 'seg-2', total: 2 } } }, 2));
  await waitFor(() => expect(stateOf('seg-2')).toBe('made'));
  expect([joins.length, onPrepare.mock.calls.length, mixes]).toEqual([0, 2, 0]);
});

it('an intentional manual scene remake with deferred results still restitches the film once', async () => {
  const m = scoredMovie(true);
  stored[m.id] = JSON.stringify(m);
  const joins: string[][] = [];
  const joinDone = deferred<void>();
  vi.mocked(assembleRun.realAssembleDeps).mockReturnValue({
    inspect: async p => ({ sourceId: p, blockers: [], durationSeconds: 5 }), upload: async id => id,
    preflight: async () => ({ ok: true, issues: [], seconds: 10 }), epoch: async () => ({ epoch: 1, stopping: false }),
    run: async intent => { joins.push((intent.h3.join as any).files.map((f: any) => f.filename)); return { id: `jf-${joins.length}`, state: 'running', outputs: [] }; },
    wait: async j => { await joinDone.promise; return { ...j, state: 'succeeded', outputRoot: '/out', outputs: [{ filename: 'film-remade.mp4', subfolder: 'video' }] }; },
    stitch: async () => { throw new Error('no blend'); },
  });
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    const a = args as Record<string, any>;
    if (command === 'native_movie_list') return { movies: [{ id: m.id, title: m.title, items: m.items.length, targetSeconds: m.targetSeconds, updated: 1 }], damaged: 0 };
    if (command === 'native_movie_open') return stored[a.id];
    if (command === 'native_movie_check') return { missing: [], checked: 1, truncated: false };
    if (command === 'native_llm_models') return { models: [], warnings: [] };
    if (command === 'native_logs_movie_notice') return null;
    throw new Error('unexpected ' + String(command));
  });
  const onPrepare = vi.fn();
  const ui = (outcome?: any, handoff?: number) => <I18nProvider><MovieMaker root="/env" endpoint="http://backend" models={[h3] as any} onPrepare={onPrepare} outcome={outcome} handoff={handoff}/></I18nProvider>;
  const view = render(ui());
  fireEvent.click(await waitFor(() => { const b = q(`[data-movie-open="${m.id}"]`); expect(b).toBeTruthy(); return b; }));
  await waitFor(() => expect(q('[data-movie-film-card]')).toBeTruthy());
  expect(joins).toEqual([]);
  fireEvent.click(inScene('seg-2', '[data-movie-shot-make]'));
  expect(onPrepare).toHaveBeenCalledTimes(1);
  view.rerender(ui({ n: 1, run: { state: 'running', job: { id: 'jr1' } } }, 1));
  await waitFor(() => expect(stateOf('seg-2')).toBe('making …'));
  view.rerender(ui({ n: 1, run: { state: 'succeeded', job: { id: 'jr1' }, picture: vid('/out/seg-2-remade.mp4') } }, 1));
  await waitFor(() => expect(joins).toEqual([['/out/seg-1.mp4', '/out/seg-2-remade.mp4']]));
  joinDone.resolve();
  openCard('film');
  await waitFor(() => expect(q('[data-movie-film-video] video')?.getAttribute('src')).toBe('asset:///out/video/film-remade.mp4'));
  expect(joins).toHaveLength(1);
});

it('terminal Continuity chain aborts unlock only on the matching hand-over, stop Make the movie, and preserve completed intermediate clips', async () => {
  let mChain = applyPlan(setBrief(newMovie('movie-chain-abort', 'Chain Abort'), { story: 's' }), { lore: 'l', segments: [
    { title: 'Start', prompt: 'Anna runs', seconds: 5, continuous: false, dialogue: [] },
    { title: 'Cont', prompt: 'Anna turns', seconds: 4, continuous: true, dialogue: [] },
    { title: 'Cut', prompt: 'Street', seconds: 5, continuous: false, dialogue: [] },
  ] });
  mChain = setMusicPrompt(mChain, 'calm piano');
  const mOther = applyPlan(setBrief(newMovie('movie-other', 'Other Movie'), { story: 's' }), { lore: 'l', segments: [
    { title: 'One', prompt: 'one', seconds: 5, continuous: false, dialogue: [] },
  ] });
  stored[mChain.id] = JSON.stringify(mChain); stored[mOther.id] = JSON.stringify(mOther);
  const joins: string[][] = [];
  vi.mocked(assembleRun.realAssembleDeps).mockReturnValue({
    inspect: async p => ({ sourceId: p, blockers: [], durationSeconds: 5 }), upload: async id => id,
    preflight: async () => ({ ok: true, issues: [], seconds: 14 }), epoch: async () => ({ epoch: 1, stopping: false }),
    run: async intent => { joins.push((intent.h3.join as any).files.map((f: any) => f.filename)); return { id: 'jf', state: 'running', outputs: [] }; },
    wait: async j => ({ ...j, state: 'succeeded', outputRoot: '/out', outputs: [{ filename: 'film.mp4', subfolder: 'video' }] }),
    stitch: async () => { throw new Error('no blend'); },
  });
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    const a = args as Record<string, any>;
    if (command === 'native_movie_list') return { movies: Object.entries(stored).map(([id, text]) => { const x = JSON.parse(text); return { id, title: x.title, items: x.items.length, targetSeconds: x.targetSeconds, updated: 1 }; }), damaged: 0 };
    if (command === 'native_movie_open') return stored[a.id];
    if (command === 'native_movie_check') return { missing: [], checked: 1, truncated: false };
    if (command === 'native_llm_models') return { models: [], warnings: [] };
    if (command === 'native_logs_movie_notice') return null;
    throw new Error('unexpected ' + String(command));
  });
  const onPrepare = vi.fn();
  const ui = (outcome?: any, handoff?: number) => <I18nProvider><MovieMaker root="/env" endpoint="http://backend" models={[h3, ace] as any} onPrepare={onPrepare} outcome={outcome} handoff={handoff}/></I18nProvider>;
  const view = render(ui());
  fireEvent.click(await waitFor(() => { const b = q('[data-movie-open="movie-chain-abort"]'); expect(b).toBeTruthy(); return b; }));
  await waitFor(() => expect((q('[data-movie-title]') as HTMLInputElement).value).toBe('Chain Abort'));

  // 1. First shot cannot start: an unrelated hand-over report keeps Movie Maker locked; the matching report unlocks it and stops autoRun.
  fireEvent.click(q('[data-movie-run]'));
  await waitFor(() => expect(onPrepare).toHaveBeenCalledTimes(1));
  expect((q('[data-movie-new]') as HTMLButtonElement).disabled).toBe(true);
  expect((q('[data-movie-open="movie-other"]') as HTMLButtonElement).disabled).toBe(true);
  expect((inScene('seg-3', '[data-movie-shot-make]') as HTMLButtonElement).disabled).toBe(true);
  expect(q('[data-movie-run-stop]')).toBeTruthy();

  view.rerender(ui({ n: 99, run: { state: 'unknown', error: 'unrelated handoff', step: { index: 0, shotId: 'seg-1', total: 2 } } }, 1));
  expect((q('[data-movie-new]') as HTMLButtonElement).disabled).toBe(true);
  expect((q('[data-movie-open="movie-other"]') as HTMLButtonElement).disabled).toBe(true);
  expect((inScene('seg-3', '[data-movie-shot-make]') as HTMLButtonElement).disabled).toBe(true);
  expect(q('[data-movie-run-stop]')).toBeTruthy();

  view.rerender(ui({ n: 1, run: { state: 'unknown', error: 'queue rejected first take', step: { index: 0, shotId: 'seg-1', total: 2 } } }, 1));
  await waitFor(() => expect((q('[data-movie-new]') as HTMLButtonElement).disabled).toBe(false));
  expect((q('[data-movie-open="movie-other"]') as HTMLButtonElement).disabled).toBe(false);
  expect((inScene('seg-1', '[data-movie-shot-make]') as HTMLButtonElement).disabled).toBe(false);
  expect((inScene('seg-3', '[data-movie-shot-make]') as HTMLButtonElement).disabled).toBe(false);
  expect(q('[data-movie-run-stop]')).toBeNull();
  expect(q('[data-movie-error]')?.textContent).toBe('queue rejected first take');
  expect(inScene('seg-1', '[data-movie-shot-error]').textContent).toBe('queue rejected first take');
  expect(['seg-1', 'seg-2', 'seg-3'].map(stateOf)).toEqual(['not made', 'not made', 'not made']);
  expect([onPrepare.mock.calls.length, joins.length]).toEqual([1, 0]);

  // 2. `pinClip` fails after intermediate shot `seg-1` succeeded: unrelated report keeps lock; matching report unlocks, stops autoRun, and preserves `seg-1`'s clip.
  fireEvent.click(q('[data-movie-run]'));
  await waitFor(() => expect(onPrepare).toHaveBeenCalledTimes(2));
  view.rerender(ui({ n: 2, run: { state: 'succeeded', job: { id: 'jc1' }, picture: vid('/out/s1.mp4'), step: { index: 0, shotId: 'seg-1', total: 2 } } }, 2));
  await waitFor(() => expect(stateOf('seg-1')).toBe('made'));
  expect((q('[data-movie-new]') as HTMLButtonElement).disabled).toBe(true);
  expect((q('[data-movie-open="movie-other"]') as HTMLButtonElement).disabled).toBe(true);
  expect((inScene('seg-3', '[data-movie-shot-make]') as HTMLButtonElement).disabled).toBe(true);

  view.rerender(ui({ n: 98, run: { state: 'unknown', error: 'unrelated abort', step: { index: 1, shotId: 'seg-2', total: 2 } } }, 2));
  expect((q('[data-movie-new]') as HTMLButtonElement).disabled).toBe(true);
  expect((inScene('seg-3', '[data-movie-shot-make]') as HTMLButtonElement).disabled).toBe(true);
  expect(q('[data-movie-run-stop]')).toBeTruthy();

  view.rerender(ui({ n: 2, run: { state: 'unknown', error: 'H3 session clip missing', step: { index: 1, shotId: 'seg-2', total: 2 } } }, 2));
  await waitFor(() => expect((q('[data-movie-new]') as HTMLButtonElement).disabled).toBe(false));
  expect((q('[data-movie-open="movie-other"]') as HTMLButtonElement).disabled).toBe(false);
  expect((inScene('seg-1', '[data-movie-shot-make]') as HTMLButtonElement).disabled).toBe(false);
  expect((inScene('seg-3', '[data-movie-shot-make]') as HTMLButtonElement).disabled).toBe(false);
  openCard('music');
  expect((q('[data-movie-music-generate]') as HTMLButtonElement).disabled).toBe(false);
  expect(q('[data-movie-run-stop]')).toBeNull();
  expect(['seg-1', 'seg-2', 'seg-3'].map(stateOf)).toEqual(['made', 'not made', 'not made']);
  expect(inScene('seg-1', '[data-movie-shot-video] video').getAttribute('src')).toBe('asset:///out/s1.mp4');
  expect(inScene('seg-2', '[data-movie-shot-error]').textContent).toBe('H3 session clip missing');
  expect(q('[data-movie-error]')?.textContent).toBe('H3 session clip missing');
  expect([onPrepare.mock.calls.length, joins.length]).toEqual([2, 0]);

  vi.spyOn(window, 'confirm').mockReturnValue(true);
  fireEvent.click(q('[data-movie-open="movie-other"]'));
  await waitFor(() => expect((q('[data-movie-title]') as HTMLInputElement).value).toBe('Other Movie'));
});

it('Generate Stop after a reconciled intermediate chain shot keeps that clip and unlocks, and a stale succeeded music result stops Make the movie without mixing a newly picked track while valid music mixes', async () => {
  let mChain = applyPlan(setBrief(newMovie('movie-gen-stop', 'Gen Stop'), { story: 's' }), { lore: 'l', segments: [
    { title: 'Start', prompt: 'Anna runs', seconds: 5, continuous: false, dialogue: [] },
    { title: 'Cont', prompt: 'Anna turns', seconds: 4, continuous: true, dialogue: [] },
  ] });
  mChain = setMusicPrompt(mChain, 'calm piano');
  const mMusic = { ...setMusicOn(setMusicPrompt(scoredMovie(true), 'calm piano'), true), id: 'movie-music-stale', title: 'Music Auto' };
  stored[mChain.id] = JSON.stringify(mChain); stored[mMusic.id] = JSON.stringify(mMusic);
  const mixes: Record<string, any>[] = [];
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    const a = args as Record<string, any>;
    if (command === 'native_movie_list') return { movies: Object.entries(stored).map(([id, text]) => { const x = JSON.parse(text); return { id, title: x.title, items: x.items.length, targetSeconds: x.targetSeconds, updated: 1 }; }), damaged: 0 };
    if (command === 'native_movie_open') return stored[a.id];
    if (command === 'native_movie_check') return { missing: [], checked: 1, truncated: false };
    if (command === 'native_llm_models') return { models: [], warnings: [] };
    if (command === 'native_logs_movie_notice') return null;
    if (command === 'native_movie_pick_music') return '/music/picked.wav';
    if (command === 'native_movie_mix') { mixes.push(a.request); return { path: '/out/video/scored.mp4', seconds: 10, ducked: true }; }
    throw new Error('unexpected ' + String(command));
  });
  const onPrepare = vi.fn();
  const ui = (outcome?: any, handoff?: number) => <I18nProvider><MovieMaker root="/env" endpoint="http://backend" models={[h3, ace] as any} onPrepare={onPrepare} outcome={outcome} handoff={handoff}/></I18nProvider>;
  const view = render(ui());
  fireEvent.click(await waitFor(() => { const b = q('[data-movie-open="movie-gen-stop"]'); expect(b).toBeTruthy(); return b; }));
  await waitFor(() => expect((q('[data-movie-title]') as HTMLInputElement).value).toBe('Gen Stop'));

  // 1. Generate Stop during step 0 where step 0 reconciles as succeeded: step 0's clip is recorded, then the stop notice unlocks Movie Maker and keeps seg-2 runnable (`not made`, not `failed`).
  fireEvent.click(q('[data-movie-run]'));
  await waitFor(() => expect(onPrepare).toHaveBeenCalledTimes(1));
  view.rerender(ui({ n: 1, run: { state: 'succeeded', job: { id: 'jc1' }, picture: vid('/out/s1-reconciled.mp4'), step: { index: 0, shotId: 'seg-1', total: 2 } } }, 1));
  await waitFor(() => expect(stateOf('seg-1')).toBe('made'));
  expect((q('[data-movie-new]') as HTMLButtonElement).disabled).toBe(true);
  view.rerender(ui({ n: 1, run: { state: 'unknown', error: 'The run was stopped.', step: { index: 1, shotId: 'seg-2', total: 2 } } }, 1));
  await waitFor(() => expect((q('[data-movie-new]') as HTMLButtonElement).disabled).toBe(false));
  expect(q('[data-movie-run-stop]')).toBeNull();
  expect([stateOf('seg-1'), stateOf('seg-2')]).toEqual(['made', 'not made']);
  expect(inScene('seg-1', '[data-movie-shot-video] video').getAttribute('src')).toBe('asset:///out/s1-reconciled.mp4');
  expect((q('[data-movie-run]') as HTMLButtonElement).disabled).toBe(false);

  // 2. Stale succeeded music result after user picked a track during `Make the movie`: slot unlocks, `autoRun` stops, and no mix starts on `/music/picked.wav`.
  vi.spyOn(window, 'confirm').mockReturnValue(true);
  fireEvent.click(q('[data-movie-open="movie-music-stale"]'));
  await waitFor(() => expect((q('[data-movie-title]') as HTMLInputElement).value).toBe('Music Auto'));
  fireEvent.click(q('[data-movie-run]'));
  await waitFor(() => expect(onPrepare).toHaveBeenCalledTimes(2));
  expect(onPrepare.mock.calls[1][0]).toMatchObject({ pipeline: 't2m', run: true });
  expect(q('[data-movie-run-stop]')).toBeTruthy();
  expect((q('[data-movie-new]') as HTMLButtonElement).disabled).toBe(true);
  openCard('music');
  fireEvent.click(q('[data-movie-music-pick]'));
  await waitFor(() => expect(q('[data-movie-music-file]')?.textContent).toBe('picked.wav'));
  expect(mixes).toHaveLength(0);
  view.rerender(ui({ n: 2, run: { state: 'succeeded', job: { id: 'jm-stale' }, picture: { path: '/out/audio/stale.flac', audio: true, width: 0, height: 0, seed: 1, checkpoint: 'ace' } } }, 2));
  await waitFor(() => expect((q('[data-movie-new]') as HTMLButtonElement).disabled).toBe(false));
  expect((q('[data-movie-music-generate]') as HTMLButtonElement).disabled).toBe(false);
  expect(q('[data-movie-run-stop]')).toBeNull();
  expect(q('[data-movie-music-file]')?.textContent).toBe('picked.wav');
  expect(mixes).toHaveLength(0);
  expect(q('[data-movie-scored-video]')).toBeNull();

  // 3. Valid matching music result still advances `Make the movie` automatically into the mix.
  fireEvent.click(q('[data-movie-music-clear]'));
  expect(q('[data-movie-music-file]')).toBeNull();
  fireEvent.click(q('[data-movie-run]'));
  await waitFor(() => expect(onPrepare).toHaveBeenCalledTimes(3));
  view.rerender(ui({ n: 3, run: { state: 'succeeded', job: { id: 'jm-ok' }, picture: { path: '/out/audio/fresh.flac', audio: true, width: 0, height: 0, seed: 2, checkpoint: 'ace' } } }, 3));
  await waitFor(() => expect(mixes).toEqual([expect.objectContaining({ film: '/out/video/film.mp4', music: '/out/audio/fresh.flac' })]));
  openCard('music');
  await waitFor(() => expect(q('[data-movie-scored-video]')).toBeTruthy());
  expect(q('[data-movie-note]')?.textContent).toBe('The movie is made.');
});

it('media added through the overlay show inside it at once, and media and scenes can be put in another order', async () => {
  Object.defineProperty(HTMLDialogElement.prototype, 'showModal', { configurable: true, value: function (this: HTMLDialogElement) { this.open = true; } });
  Object.defineProperty(HTMLDialogElement.prototype, 'close', { configurable: true, value: function (this: HTMLDialogElement) { this.open = false; } });
  const entries = ['anna.png', 'ben.png'].map((name, k) => ({ name, path: `/in/${name}`, kind: 'file', media: 'image', symlink: false, size: 1, modified: 2 + k }));
  const previous = vi.mocked(invoke).getMockImplementation()!;
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === 'native_media_list') return { path: '/in', parent: '/', entries, truncated: false };
    if (command === 'native_media_thumbnail') return (args as any).path;
    return previous(command, args);
  });
  render(<I18nProvider><MovieMaker mediaRoots={{ input: '/in', output: '/out' }}/></I18nProvider>);
  fireEvent.click(q('[data-movie-media-add]'));
  const dialog = await waitFor(() => { const d = document.querySelector('dialog[open]') as HTMLElement; expect(d).toBeTruthy(); return d; });
  expect(dialog.querySelector('[data-movie-media-added-empty]')).toBeTruthy();
  for (const name of ['anna.png', 'ben.png']) {
    fireEvent.click(await waitFor(() => { const b = [...dialog.querySelectorAll('button')].find(x => x.textContent?.includes(name) || x.getAttribute('title') === name || x.getAttribute('aria-label') === name); expect(b).toBeTruthy(); return b as HTMLElement; }));
    fireEvent.click(dialog.querySelector('[data-video-role="movie"]')!);
    // Shown in the overlay right away, while it is still open.
    await waitFor(() => expect(dialog.querySelector(`[data-movie-media-added-item="/in/${name}"]`)).toBeTruthy());
  }
  const added = () => [...dialog.querySelectorAll('[data-movie-media-added-item]')].map(x => x.getAttribute('data-movie-media-added-item'));
  expect(added()).toEqual(['/in/anna.png', '/in/ben.png']);
  // Alt+← in the overlay list moves Ben first; × there removes.
  fireEvent.keyDown(dialog.querySelector('[data-movie-media-added-item="/in/ben.png"] button')!, { key: 'ArrowLeft', altKey: true });
  expect(added()).toEqual(['/in/ben.png', '/in/anna.png']);
  fireEvent.click(within(dialog).getByRole('button', { name: 'Close' }));
  const pool = () => [...document.querySelectorAll('[data-movie-media-item]')].map(x => x.getAttribute('data-movie-media-item'));
  expect(pool()).toEqual(['/in/ben.png', '/in/anna.png']);
  // Drag a card onto another medium: it takes that place (pointer events; the drop target is read under the pointer).
  const target = q('[data-movie-media-item="/in/ben.png"]');
  const from = document.elementFromPoint;
  document.elementFromPoint = () => target;
  fireEvent.pointerDown(q('[data-movie-media-open="/in/anna.png"]'), { clientX: 0, clientY: 0, button: 0, isPrimary: true });
  fireEvent.pointerMove(window, { clientX: 40, clientY: 0 });
  fireEvent.pointerUp(window, { clientX: 40, clientY: 0 });
  expect(pool()).toEqual(['/in/anna.png', '/in/ben.png']);
  // Scenes: Alt+→ moves a scene one place; a drag onto the right half of another card puts it after that card.
  for (let k = 0; k < 3; k++) fireEvent.click(q('[data-movie-scene-add]'));
  const order = () => [...document.querySelectorAll('[data-movie-scene-card]')].map(x => x.getAttribute('data-movie-scene-card'));
  expect(order()).toEqual(['seg-1', 'seg-2', 'seg-3']);
  fireEvent.keyDown(q('[data-movie-scene-card="seg-1"]'), { key: 'ArrowRight', altKey: true });
  expect(order()).toEqual(['seg-2', 'seg-1', 'seg-3']);
  const card = q('[data-movie-scene-card="seg-3"]');
  card.getBoundingClientRect = () => ({ left: 0, width: 100, top: 0, height: 50, right: 100, bottom: 50, x: 0, y: 0, toJSON: () => ({}) });
  document.elementFromPoint = () => card;
  fireEvent.pointerDown(q('[data-movie-scene-card="seg-2"]'), { clientX: 0, clientY: 0, button: 0, isPrimary: true });
  fireEvent.pointerMove(window, { clientX: 80, clientY: 10 });
  expect(card.closest('article')!.className).toContain('is-drop-after');
  fireEvent.pointerUp(window, { clientX: 80, clientY: 10 });
  expect(order()).toEqual(['seg-1', 'seg-3', 'seg-2']);
  // A seamless chain moves as a whole.
  fireEvent.change(q('[data-movie-transition="seg-2"]'), { target: { value: 'seamless' } });
  fireEvent.keyDown(q('[data-movie-scene-card="seg-2"]'), { key: 'ArrowLeft', altKey: true });
  expect(order()).toEqual(['seg-3', 'seg-2', 'seg-1']);
  document.elementFromPoint = from;
});

it('a stepped plan can stop after a scene, survives leaving the tab, continues where it stopped, and blocks moving scenes meanwhile', async () => {
  llmReply = JSON.stringify({ lore: 'Dusk.', segments: [
    { title: 'One', prompt: 'Anna runs', seconds: 5, continuous: false },
    { title: 'Two', prompt: 'Ben hides', seconds: 5, continuous: false },
    { title: 'Three', prompt: 'They meet', seconds: 5, continuous: false },
  ] }); llmBase = 'http://127.0.0.1:11434'; generated = [];
  planMock([{ id: 'q', provider: 'local', name: 'q' }]);
  await prepare();
  fireEvent.click(q('[data-movie-scene-add]'));
  wantReply();
  fireEvent.click(q('[data-movie-plan-run]'));
  await waitFor(() => expect(q('[data-movie-outline-write]')).toBeTruthy());
  // Stop as soon as scene 1 is being written: scene 1 finishes, nothing after it starts.
  const previous = vi.mocked(invoke).getMockImplementation()!;
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === 'native_llm_generate' && /THIS SCENE 1 of/.test((args as any).request.prompt)) { const r = await previous(command, args); fireEvent.click(q('[data-movie-outline-stop]')); return r; }
    return previous(command, args);
  });
  fireEvent.click(q('[data-movie-outline-write]'));
  await waitFor(() => expect(q('[data-movie-outline-write]')?.textContent).toBe('Continue writing (2 left)'));
  expect(q('[data-movie-outline-scene="1"]').className).toContain('is-done');
  expect(generated.filter(g => /THIS SCENE \d of/.test(g.request.prompt))).toHaveLength(1);
  expect(q('[data-movie-scene-card="seg-1"]').getAttribute('title')).toContain('stepped plan is in progress');
  // Leaving the tab (unmount) and coming back: the outline and the written scene are still there.
  cleanup();
  render(<I18nProvider><MovieMaker root="/env"/></I18nProvider>);
  await waitFor(() => expect(q('[data-movie-outline-write]')?.textContent).toBe('Continue writing (2 left)'));
  vi.mocked(invoke).mockImplementation(previous);
  fireEvent.click(q('[data-movie-outline-write]'));
  await waitFor(() => expect(q('[data-movie-plan-apply]')).toBeTruthy());
  expect(generated.filter(g => /THIS SCENE \d of/.test(g.request.prompt)).map(g => /THIS SCENE (\d)/.exec(g.request.prompt)![1])).toEqual(['1', '2', '3']);
  fireEvent.click(q('[data-movie-plan-apply]'));
  expect(document.querySelectorAll('[data-movie-scene-card]')).toHaveLength(3);
  expect(q('[data-movie-lore]')).toBeTruthy();
});

it('scenes cannot be added or removed while a stepped plan is in progress, with the reason shown', async () => {
  llmReply = threeBeats(); llmBase = 'http://127.0.0.1:11434'; generated = [];
  planMock([{ id: 'q', provider: 'local', name: 'q' }]);
  await prepare(false);
  fireEvent.click(q('[data-movie-scene-add]')); fireEvent.click(q('[data-movie-scene-add]'));
  wantReply();
  const add = () => q('[data-movie-scene-add]') as unknown as HTMLButtonElement;
  const remove = (id: string) => q(`[data-movie-scene-remove="${id}"]`) as unknown as HTMLButtonElement;
  const cards = () => document.querySelectorAll('[data-movie-scene-card]').length;
  const blocked = () => {
    expect([add().disabled, remove('seg-1').disabled, remove('seg-2').disabled]).toEqual([true, true, true]);
    const note = q('[data-movie-scene-blocked]');
    expect(note.textContent).toContain('stepped plan is in progress');
    for (const b of [add(), remove('seg-1')]) expect([b.title, b.getAttribute('aria-describedby')]).toEqual([note.textContent, note.id]);
    fireEvent.click(add()); fireEvent.click(remove('seg-1'));
    expect(cards()).toBe(2);
  };
  fireEvent.click(q('[data-movie-plan-run]'));
  await waitFor(() => expect(q('[data-movie-outline-write]')).toBeTruthy());
  blocked(); // the outline is shown
  const previous = vi.mocked(invoke).getMockImplementation()!;
  let during = false;
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === 'native_llm_generate' && /THIS SCENE 1 of/.test((args as any).request.prompt)) { const r = await previous(command, args); blocked(); during = true; fireEvent.click(q('[data-movie-outline-stop]')); return r; }
    return previous(command, args);
  });
  fireEvent.click(q('[data-movie-outline-write]'));
  await waitFor(() => expect(q('[data-movie-outline-write]')?.textContent).toBe('Continue writing (2 left)'));
  expect(during).toBe(true); // while a scene is being written
  blocked(); // stopped
  fireEvent.click(q('[data-movie-outline-discard]'));
  expect(q('[data-movie-scene-blocked]')).toBeNull();
  expect([add().disabled, remove('seg-1').disabled, add().title]).toEqual([false, false, 'Add a scene after the selected one']);
});

it('the outline is edited before its scenes are written, and they are written from the edited version', async () => {
  llmReply = JSON.stringify({ lore: 'Dusk.', style: 'warm film', cast: [{ name: 'Anna', look: 'red coat' }], segments: [
    { title: 'One', prompt: 'Anna runs', seconds: 5, transition: 'cut' }, { title: 'Two', prompt: 'Ben hides', seconds: 5, transition: 'cut' },
  ] }); llmBase = 'http://127.0.0.1:11434'; generated = [];
  planMock([{ id: 'q', provider: 'local', name: 'q' }]);
  await prepare(false);
  wantReply();
  fireEvent.click(q('[data-movie-plan-run]'));
  await waitFor(() => expect(q('[data-movie-outline-edit]')).toBeTruthy());
  const at = (n: number, sel: string) => q(`[data-movie-outline-scene="${n}"] ${sel}`) as unknown as HTMLInputElement;
  // A scene without a text cannot be written; the reason names it.
  fireEvent.change(at(2, '[data-movie-outline-beat]'), { target: { value: '' } });
  expect((q('[data-movie-outline-write]') as unknown as HTMLButtonElement).disabled).toBe(true);
  expect(q('[data-movie-outline-gaps]').textContent).toContain('2');
  fireEvent.change(at(2, '[data-movie-outline-beat]'), { target: { value: 'Ben hides in a tram' } });
  expect(q('[data-movie-outline-gaps]')).toBeNull();
  fireEvent.change(q('[data-movie-outline-look]'), { target: { value: 'blue coat' } });
  fireEvent.change(at(2, '[data-movie-outline-transition]'), { target: { value: 'blend' } });
  // A length can be typed freely; leaving the field puts it on the grid.
  fireEvent.change(at(2, '[data-movie-outline-seconds]'), { target: { value: '' } });
  fireEvent.change(at(2, '[data-movie-outline-seconds]'), { target: { value: '7.3' } });
  expect(at(2, '[data-movie-outline-seconds]').value).toBe('7.3');
  fireEvent.blur(at(2, '[data-movie-outline-seconds]'));
  expect(at(2, '[data-movie-outline-seconds]').value).toBe('7.5');
  expect(at(1, '[data-movie-outline-transition]')).toBeNull();
  // The edits survive leaving the tab.
  cleanup();
  render(<I18nProvider><MovieMaker root="/env"/></I18nProvider>);
  await waitFor(() => expect((q('[data-movie-outline-write]') as unknown as HTMLButtonElement)?.disabled).toBe(false));
  expect(at(2, '[data-movie-outline-beat]').value).toBe('Ben hides in a tram');
  // Stopped after scene 1: the fields stay (the edits after Stop are tested below).
  const previous = vi.mocked(invoke).getMockImplementation()!;
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === 'native_llm_generate' && /THIS SCENE 1 of/.test((args as any).request.prompt)) { const r = await previous(command, args); fireEvent.click(q('[data-movie-outline-stop]')); return r; }
    return previous(command, args);
  });
  fireEvent.click(q('[data-movie-outline-write]'));
  await waitFor(() => expect(q('[data-movie-outline-write]')?.textContent).toBe('Continue writing (1 left)'));
  expect([q('[data-movie-outline-edit]') !== null, q('[data-movie-outline-add]') !== null, marks()]).toEqual([true, true, 'written -']);
  const first = generated[generated.length - 1].request.prompt;
  expect(first).toContain('Next scene "Two" (crossfade): Ben hides in a tram');
  expect(first).toContain('- Anna: blue coat');
  vi.mocked(invoke).mockImplementation(previous);
  fireEvent.click(q('[data-movie-outline-write]'));
  await waitFor(() => expect(q('[data-movie-plan-apply]')).toBeTruthy());
  expect(generated.map(g => g.request.prompt).find(p => /THIS SCENE 2 of 2/.test(p))).toContain('"Two", 7.5 s.');
  fireEvent.click(q('[data-movie-plan-apply]'));
  expect((q('[data-movie-lore]') as unknown as HTMLTextAreaElement).value).toContain('- Anna: blue coat');
});

/** Outline row `n` (1-based) and one of its fields or buttons. */
const row = (n: number, sel: string) => q(`[data-movie-outline-scene="${n}"] ${sel}`) as unknown as HTMLInputElement;
const rowTitles = () => [...document.querySelectorAll('[data-movie-outline-title]')].map(x => (x as HTMLInputElement).value);
const threeBeats = () => JSON.stringify({ lore: 'Dusk.', segments: [
  { title: 'One', prompt: 'Anna runs', seconds: 5, transition: 'cut' }, { title: 'Two', prompt: 'Ben hides', seconds: 5, transition: 'seamless' }, { title: 'Three', prompt: 'Anna finds him', seconds: 5, transition: 'cut' },
] });

it('scenes are added, removed and moved in the outline, and the scene requests and the movie follow the new structure', async () => {
  llmReply = threeBeats(); llmBase = 'http://127.0.0.1:11434'; generated = [];
  planMock([{ id: 'q', provider: 'local', name: 'q' }]);
  await prepare(false);
  wantReply();
  fireEvent.click(q('[data-movie-plan-run]'));
  await waitFor(() => expect(q('[data-movie-outline-edit]')).toBeTruthy());
  expect(row(1, '[data-movie-outline-up]').disabled).toBe(true);
  expect(row(3, '[data-movie-outline-down]').disabled).toBe(true);
  expect(row(2, '[data-movie-outline-up]').getAttribute('aria-label')).toBe('Move scene 2 up');
  // Moving the seamless scene to the opening removes its transition, says so, and the focus goes with the scene.
  row(2, '[data-movie-outline-up]').focus();
  fireEvent.click(row(2, '[data-movie-outline-up]'));
  expect(rowTitles()).toEqual(['Two', 'One', 'Three']);
  expect(q('[data-movie-outline-notice]').textContent).toContain('The scene is now scene 1.');
  expect(q('[data-movie-outline-notice]').textContent).toContain('its seamless join or blend was removed');
  expect(document.activeElement).toBe(row(1, '[data-movie-outline-down]')); // up is disabled at the top
  fireEvent.click(row(1, '[data-movie-outline-down]'));
  expect(rowTitles()).toEqual(['One', 'Two', 'Three']);
  expect(document.activeElement).toBe(row(2, '[data-movie-outline-down]'));
  expect(row(2, '[data-movie-outline-transition]').value).toBe('cut');
  // A new scene has to be filled in before anything is written.
  fireEvent.click(row(3, '[data-movie-outline-add]'));
  expect(rowTitles()).toEqual(['One', 'Two', 'Three', '']);
  expect(document.activeElement).toBe(row(4, '[data-movie-outline-title]'));
  expect(q('[data-movie-outline]').textContent).toContain('Outline: 4 scenes · 20 s');
  expect((q('[data-movie-outline-write]') as unknown as HTMLButtonElement).disabled).toBe(true);
  expect(q('[data-movie-outline-gaps]').textContent).toContain('4');
  fireEvent.change(row(4, '[data-movie-outline-title]'), { target: { value: 'Tram' } });
  fireEvent.change(row(4, '[data-movie-outline-beat]'), { target: { value: 'Ben takes a tram' } });
  expect(q('[data-movie-outline-notice]').textContent).toBe('');
  fireEvent.click(row(4, '[data-movie-outline-up]'));
  fireEvent.click(row(1, '[data-movie-outline-remove]'));
  expect(rowTitles()).toEqual(['Two', 'Tram', 'Three']);
  expect(document.activeElement).toBe(row(1, '[data-movie-outline-title]'));
  // The new structure survives leaving the tab, with the scene bookkeeping sized to it.
  cleanup();
  render(<I18nProvider><MovieMaker root="/env"/></I18nProvider>);
  await waitFor(() => expect((q('[data-movie-outline-write]') as unknown as HTMLButtonElement)?.disabled).toBe(false));
  expect(rowTitles()).toEqual(['Two', 'Tram', 'Three']);
  expect(JSON.parse(localStorage.getItem('deas.pref.wizards.movie.planJob')!).written).toEqual([null, null, null]);
  llmReply = JSON.stringify({ lore: 'Dusk.', segments: [{ title: 'Two', prompt: 'Ben hides', seconds: 5 }, { title: 'Tram', prompt: 'Ben takes a tram', seconds: 5 }, { title: 'Three', prompt: 'Anna finds him', seconds: 5 }] });
  generated = [];
  fireEvent.click(q('[data-movie-outline-write]'));
  await waitFor(() => expect(q('[data-movie-plan-apply]')).toBeTruthy());
  const asked = generated.map(g => g.request.prompt).filter(p => /THIS SCENE/.test(p));
  expect(asked.map(p => /THIS SCENE (\d+ of \d+): "(\w+)"/.exec(p)!.slice(1).join(' '))).toEqual(['1 of 3 Two', '2 of 3 Tram', '3 of 3 Three']);
  expect(asked[1]).toContain('Previous scene 1 "Two": Ben hides');
  fireEvent.click(q('[data-movie-plan-apply]'));
  expect(document.querySelectorAll('[data-movie-scene-card]')).toHaveLength(3);
  expect((inScene('seg-2', '[data-movie-seg-prompt]') as unknown as HTMLTextAreaElement).value).toBe('Ben takes a tram');
});

it('a scene of the movie with something of its own goes with its outline scene, named before it is removed', async () => {
  let m = setBrief(newMovie('movie-bound', 'Chase'), { story: 'Anna runs.' });
  m = addScene(addScene(addScene(m, 5), 5), 5);
  m = completeItem(setSceneInputs(m, 'seg-2', { first: { path: '/in/anna.png', media: 'image' } }), 'seg-2', { outputId: '/out/two.mp4' });
  localStorage.setItem('deas.pref.wizards.movie.draft', JSON.stringify({ movie: m, dirty: true }));
  llmReply = threeBeats(); llmBase = 'http://127.0.0.1:11434'; generated = [];
  planMock([{ id: 'q', provider: 'local', name: 'q' }]);
  render(<I18nProvider><MovieMaker root="/env"/></I18nProvider>);
  await waitFor(() => expect(q('[data-movie-llm]')).toBeTruthy());
  fireEvent.click(q('[data-movie-plan-run]'));
  await waitFor(() => expect(q('[data-movie-outline-edit]')).toBeTruthy());
  expect(q('[data-movie-outline-order-note]').textContent).toContain('move and go with their scene');
  const confirm = vi.spyOn(window, 'confirm').mockReturnValue(false);
  fireEvent.click(row(2, '[data-movie-outline-remove]'));
  expect(confirm).toHaveBeenLastCalledWith('Remove scene 2 “Two”? This goes with it: its made clip (the file stays on disk), your own inputs.');
  expect(rowTitles()).toEqual(['One', 'Two', 'Three']);
  // Moved to the end: the made scene stays fixed there, the movie itself has not changed.
  fireEvent.click(row(2, '[data-movie-outline-down]'));
  expect(rowTitles()).toEqual(['One', 'Three', 'Two']);
  expect([2, 3].map(n => row(n, '[data-movie-outline-seconds]').disabled)).toEqual([false, true]);
  const cards = () => [...document.querySelectorAll('[data-movie-scene-card]')].map(c => c.getAttribute('data-movie-scene-card'));
  expect(cards()).toEqual(['seg-1', 'seg-2', 'seg-3']);
  fireEvent.click(row(1, '[data-movie-outline-remove]')); // nothing of its own: no question
  expect([confirm.mock.calls.length, rowTitles()]).toEqual([1, ['Three', 'Two']]);
  // The order survives leaving the tab.
  cleanup();
  render(<I18nProvider><MovieMaker root="/env"/></I18nProvider>);
  await waitFor(() => expect((q('[data-movie-outline-write]') as unknown as HTMLButtonElement)?.disabled).toBe(false));
  fireEvent.click(q('[data-movie-outline-write]'));
  await waitFor(() => expect(q('[data-movie-plan-apply]')).toBeTruthy());
  expect([...document.querySelectorAll('[data-movie-plan-status]')].map(x => x.getAttribute('data-movie-plan-status'))).toEqual(['changed', 'kept']);
  expect(cards()).toEqual(['seg-1', 'seg-2', 'seg-3']);
  fireEvent.click(q('[data-movie-plan-apply]'));
  expect(cards()).toEqual(['seg-3', 'seg-2']);
  expect(stateOf('seg-2')).toBe('made');
  confirm.mockRestore();
});

it('outline warnings follow added, removed, moved and resized scenes: no wrong scene number or total length, on screen or in the proposal', async () => {
  const m = addMedia(setBrief(newMovie('movie-warn', 'Chase'), { story: 'Anna runs.' }), [{ path: '/in/run.mp4', media: 'video' }]);
  localStorage.setItem('deas.pref.wizards.movie.draft', JSON.stringify({ movie: m, dirty: true }));
  // Scene 2 gets a clip as its first frame (not possible) and the lengths have to be fitted to the film length.
  llmReply = JSON.stringify({ lore: 'Dusk.', segments: [
    { title: 'One', prompt: 'Anna runs', seconds: 5, transition: 'cut' }, { title: 'Two', prompt: 'Ben hides', seconds: 5, transition: 'cut', inputs: [{ media: 'm1', role: 'first' }] }, { title: 'Three', prompt: 'Anna finds him', seconds: 5, transition: 'cut' },
  ] }); llmBase = 'http://127.0.0.1:11434'; generated = [];
  planMock([{ id: 'q', provider: 'local', name: 'q' }]);
  render(<I18nProvider><MovieMaker root="/env"/></I18nProvider>);
  await waitFor(() => expect(q('[data-movie-llm]')).toBeTruthy());
  fireEvent.change(q('[data-movie-wanted-seconds]'), { target: { value: '18' } });
  fireEvent.click(q('[data-movie-plan-run]'));
  await waitFor(() => expect(q('[data-movie-outline-edit]')).toBeTruthy());
  const warnings = () => [...document.querySelectorAll('[data-movie-plan-warning]')].map(x => x.textContent!).filter(w => !w.startsWith('Prompt Forge') && !w.startsWith('The planner made 3'));
  const clip = (n: number) => `Segment ${n}: run.mp4 is not a picture, so it is used as a reference instead of a frame.`;
  const fitted = 'Scene lengths adjusted to 18 s in total (the planner gave 15 s).';
  expect(warnings()).toEqual([clip(2), fitted]);
  fireEvent.click(row(2, '[data-movie-outline-up]')); // same scenes, same total: the note moves with its scene
  expect(warnings()).toEqual([clip(1), fitted]);
  fireEvent.click(row(1, '[data-movie-outline-add]'));
  expect(q('[data-movie-outline] strong').textContent).toBe('Outline: 4 scenes · 23 s');
  expect(warnings()).toEqual([clip(1)]);
  fireEvent.click(row(2, '[data-movie-outline-remove]'));
  fireEvent.click(row(1, '[data-movie-outline-down]'));
  expect(warnings()).toEqual([clip(2)]);
  fireEvent.click(row(2, '[data-movie-outline-remove]'));
  expect(warnings()).toEqual([]);
  llmReply = JSON.stringify({ lore: 'Dusk.', segments: [{ title: 'One', prompt: 'Anna runs', seconds: 5 }, { title: 'Three', prompt: 'Anna finds him', seconds: 5 }] });
  fireEvent.click(q('[data-movie-outline-write]'));
  await waitFor(() => expect(q('[data-movie-plan-apply]')).toBeTruthy());
  expect(warnings().filter(w => /Segment \d|in total/.test(w))).toEqual([]);
});

it('writing my own scenes offers no adding, removing or moving in the outline, and says why', async () => {
  llmReply = JSON.stringify({ lore: 'Dusk.', segments: [{ title: 'Run', prompt: 'Anna runs' }, { title: 'Hide', prompt: 'Ben hides' }] });
  llmBase = 'http://127.0.0.1:11434'; generated = [];
  planMock([{ id: 'q', provider: 'local', name: 'q' }]);
  await prepare();
  fireEvent.click(q('[data-movie-scene-add]')); fireEvent.click(q('[data-movie-scene-add]'));
  fireEvent.click(q('[data-movie-plan-write]'));
  await waitFor(() => expect(q('[data-movie-outline-edit]')).toBeTruthy());
  expect(q('[data-movie-outline-order-note]').textContent).toContain('their number and order stay');
  for (const what of ['up', 'down', 'add', 'remove']) expect(q(`[data-movie-outline-${what}]`)).toBeNull();
});

/** A planner whose every scene answer is a new take, as a real model's is; `during(request)` runs while that request is answered. */
const takes = (during: (req: { system: string; prompt: string }) => void = () => undefined) => {
  const previous = vi.mocked(invoke).getMockImplementation()!;
  let take = 0;
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command !== 'native_llm_generate') return previous(command, args);
    const reply = await previous(command, args) as { text: string };
    const req = (args as any).request, n = /THIS SCENE (\d+) of/.exec(req.prompt);
    during(req);
    return n && req.system.includes('You write one scene') ? { ...reply, text: JSON.stringify({ prompt: `Take ${++take} of scene ${n[1]}.`, dialogue: [] }) } : reply;
  });
};
const scenesAsked = () => generated.map(g => /THIS SCENE (\d+) of/.exec(g.request.prompt)?.[1]).filter(Boolean).map(Number);
const marks = () => [...document.querySelectorAll('[data-movie-outline-scene]')].map(x => x.querySelector('[data-movie-outline-mark]')?.getAttribute('data-movie-outline-mark') ?? '-').join(' ');
const rewriteNote = () => q('[data-movie-outline-rewrite]')?.textContent ?? '';
const writeButton = () => q('[data-movie-outline-write]')?.textContent;
const type = (el: Element, value: string) => fireEvent.change(el, { target: { value } });

/** The next planner request for which `held` is true waits until it is cancelled. */
const holds = (held: (req: { system: string; prompt: string }) => boolean) => {
  const previous = vi.mocked(invoke).getMockImplementation()!, waiting = new Map<string, (e: unknown) => void>(), cancelled: string[] = [];
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    const a = args as Record<string, any>;
    if (command === 'native_llm_cancel') { cancelled.push(a.requestId); const end = waiting.get(a.requestId); waiting.delete(a.requestId); end?.('LLM generation cancelled'); return !!end; }
    if (command === 'native_llm_generate' && held(a.request)) return new Promise((_, reject) => waiting.set(a.requestId, reject));
    return previous(command, args);
  });
  return { waiting, cancelled };
};
it('Cancel ends an outline request, and Stop pressed twice ends the scene being written; neither counts as a failure', async () => {
  llmReply = JSON.stringify({ lore: 'Dusk.', segments: ['One', 'Two'].map(title => ({ title, prompt: `${title} happens`, seconds: 5, transition: 'cut' })) });
  llmBase = 'http://127.0.0.1:11434'; generated = [];
  planMock([{ id: 'q', provider: 'local', name: 'q' }]);
  await prepare(false);
  wantReply();
  let outline = true, second = true;
  const { waiting, cancelled } = holds(req => outline && req.system.includes('first of several steps') || second && /THIS SCENE 2 of/.test(req.prompt));
  fireEvent.click(q('[data-movie-plan-run]'));
  await waitFor(() => expect(waiting.size).toBe(1));
  fireEvent.click(q('[data-movie-plan-cancel]'));
  await waitFor(() => expect(q('[data-movie-plan-cancel]')).toBeNull());
  expect([q('[data-movie-outline]'), document.querySelector('.error-message'), cancelled.length]).toEqual([null, null, 1]);
  outline = false;
  fireEvent.click(q('[data-movie-plan-run]'));
  await waitFor(() => expect(q('[data-movie-outline-write]')).toBeTruthy());
  fireEvent.click(q('[data-movie-outline-write]'));
  await waitFor(() => expect(waiting.size).toBe(1));
  fireEvent.click(q('[data-movie-outline-stop]'));
  expect([cancelled.length, q('[data-movie-outline-stop]').textContent]).toEqual([1, 'Stop now']);
  fireEvent.click(q('[data-movie-outline-stop]'));
  await waitFor(() => expect(writeButton()).toBe('Continue writing (1 left)'));
  expect([marks(), q('[data-movie-outline-failed]'), cancelled.length]).toEqual(['written -', null, 2]);
  second = false;
  fireEvent.click(q('[data-movie-outline-write]'));
  await waitFor(() => expect(q('[data-movie-plan-apply]')).toBeTruthy());
  expect(vi.mocked(invoke).mock.calls.filter(c => c[0] === 'native_logs_movie_notice' && (c[1] as any).operation === 'plan-failed')).toEqual([]);
});

it('after Stop the outline stays editable: only scenes whose request changed are written again, and undo keeps the written one', async () => {
  llmReply = JSON.stringify({ lore: 'Dusk.', style: 'warm film', segments: ['One', 'Two', 'Three', 'Four'].map(title => ({ title, prompt: `${title} happens`, seconds: 5, transition: 'cut' })) });
  llmBase = 'http://127.0.0.1:11434'; generated = [];
  planMock([{ id: 'q', provider: 'local', name: 'q' }]);
  await prepare(false);
  wantReply();
  let stopped = false;
  takes(req => { if (!stopped && /THIS SCENE 3 of/.test(req.prompt)) { stopped = true; fireEvent.click(q('[data-movie-outline-stop]')); } });
  fireEvent.click(q('[data-movie-plan-run]'));
  await waitFor(() => expect(q('[data-movie-outline-write]')).toBeTruthy());
  fireEvent.click(q('[data-movie-outline-write]'));
  await waitFor(() => expect(writeButton()).toBe('Continue writing (1 left)'));
  // The fields are back, with adding, removing and moving.
  expect(q('[data-movie-outline-edit]')).toBeTruthy();
  for (const what of ['up', 'down', 'add', 'remove']) expect(q(`[data-movie-outline-${what}]`)).toBeTruthy();
  expect(marks()).toBe('written written written -');
  expect(rewriteNote()).toBe('');
  // A length is only in its own request; the next scene was written from that scene's text.
  type(row(2, '[data-movie-outline-seconds]'), '7');
  expect(marks()).toBe('written again again -');
  expect(rewriteNote()).toContain('2 written scene(s) will be written again');
  expect(rewriteNote()).toContain('Scenes 2: their own title, text, length or transition changed.');
  expect(rewriteNote()).toContain('Scenes 3: they follow a scene that is written again.');
  expect(writeButton()).toBe('Continue writing (3 left)');
  expect(q('[data-movie-outline]').textContent).toContain('1 of 4 scenes written');
  type(row(2, '[data-movie-outline-seconds]'), '5');
  expect([marks(), rewriteNote(), writeButton()]).toEqual(['written written written -', '', 'Continue writing (1 left)']);
  type(row(1, '[data-movie-outline-title]'), 'One ');
  expect(rewriteNote()).toBe('');
  // The transition into scene 4 is in the request of scene 3 only; a beat is in every request that tells of it.
  type(row(4, '[data-movie-outline-transition]'), 'blend');
  expect(marks()).toBe('written written again -');
  expect(rewriteNote()).toContain('Scenes 3: what they are told about other scenes changed');
  type(row(4, '[data-movie-outline-transition]'), 'cut');
  type(row(3, '[data-movie-outline-beat]'), 'Three changes');
  expect(marks()).toBe('again again again -');
  expect(rewriteNote()).toContain('Scenes 1, 2: what they are told');
  type(row(3, '[data-movie-outline-beat]'), 'Three happens');
  expect(rewriteNote()).toBe('');
  type(q('[data-movie-outline-style]'), 'noir');
  expect(marks()).toBe('again again again -');
  expect(rewriteNote()).toContain("Scenes 1, 2, 3: the film's story bible, visual style, cast, title or aspect changed.");
  type(q('[data-movie-outline-style]'), 'warm film');
  expect(rewriteNote()).toBe('');
  // The edit and its consequences survive leaving the tab.
  type(row(2, '[data-movie-outline-seconds]'), '7');
  cleanup();
  render(<I18nProvider><MovieMaker root="/env"/></I18nProvider>);
  await waitFor(() => expect((q('[data-movie-outline-write]') as unknown as HTMLButtonElement)?.disabled).toBe(false));
  expect([marks(), writeButton()]).toEqual(['written again again -', 'Continue writing (3 left)']);
  generated = [];
  fireEvent.click(q('[data-movie-outline-write]'));
  await waitFor(() => expect(q('[data-movie-plan-apply]')).toBeTruthy());
  expect(scenesAsked()).toEqual([2, 3, 4]);
  const second = generated.find(g => /THIS SCENE 2 of/.test(g.request.prompt))!.request.prompt;
  expect(second).toContain('As it was written: Take 1 of scene 1.');
  expect(second).not.toContain('It is written as:'); // scene 3's old text is being replaced and must not steer the rewrite
  expect(generated.some(g => g.request.system.includes('continuity supervisor'))).toBe(true);
  expect(q('[data-movie-plan-diff]').textContent).toContain('Take 1 of scene 1.');
});

/** Four cut scenes, stopped while scene `at` is written (that one is still finished). */
const stoppedAt = async (at: number, button = '[data-movie-plan-run]') => {
  let stopped = false;
  takes(req => { if (!stopped && new RegExp(`THIS SCENE ${at} of`).test(req.prompt)) { stopped = true; fireEvent.click(q('[data-movie-outline-stop]')); } });
  fireEvent.click(q(button));
  await waitFor(() => expect(q('[data-movie-outline-write]')).toBeTruthy());
  fireEvent.click(q('[data-movie-outline-write]'));
  await waitFor(() => expect(writeButton()).toMatch(/^Continue writing/));
};
const fourScenes = async () => {
  llmReply = JSON.stringify({ lore: 'Dusk.', style: 'warm film', segments: ['One', 'Two', 'Three', 'Four'].map(title => ({ title, prompt: `${title} happens`, seconds: 5, transition: 'cut' })) });
  llmBase = 'http://127.0.0.1:11434'; generated = [];
  planMock([{ id: 'q', provider: 'local', name: 'q' }]);
  await prepare(false);
  wantReply();
};
const kept = () => JSON.parse(localStorage.getItem('deas.pref.wizards.movie.planJob')!).written.map((w: { prompt: string } | null) => w?.prompt ?? null);

it('after Stop scenes are added, removed and moved: written texts follow their scene, only reached scenes are written again', async () => {
  await fourScenes();
  await stoppedAt(2);
  expect(marks()).toBe('written written - -');
  // Moved and moved back: every text is where it was and nothing is written again.
  fireEvent.click(row(1, '[data-movie-outline-down]'));
  expect([rowTitles(), kept()]).toEqual([['Two', 'One', 'Three', 'Four'], ['Take 2 of scene 2.', 'Take 1 of scene 1.', null, null]]);
  expect(marks()).toBe('again again - -');
  expect(rewriteNote()).toContain('2 written scene(s) will be written again');
  expect(rewriteNote()).toContain('Scenes 1, 2: their own title, text, length or transition changed.'); // one opens the film now, the other no longer does
  fireEvent.click(row(2, '[data-movie-outline-up]'));
  expect([rowTitles(), marks(), rewriteNote()]).toEqual([['One', 'Two', 'Three', 'Four'], 'written written - -', '']);
  // Scene 2 is told about the three scenes after it, scene 1 only up to scene 4: the new scene 5 reaches scene 2 alone.
  fireEvent.click(row(4, '[data-movie-outline-add]'));
  type(row(5, '[data-movie-outline-title]'), 'Five'); type(row(5, '[data-movie-outline-beat]'), 'Five happens');
  expect(marks()).toBe('written again - - -');
  // Removing a written scene names its text first.
  const confirm = vi.spyOn(window, 'confirm').mockReturnValue(true);
  fireEvent.click(row(1, '[data-movie-outline-remove]'));
  expect(confirm).toHaveBeenLastCalledWith('Remove scene 1 “One”? This goes with it: its written text.');
  expect([rowTitles(), kept(), marks()]).toEqual([['Two', 'Three', 'Four', 'Five'], ['Take 2 of scene 2.', null, null, null], 'again - - -']);
  confirm.mockRestore();
  llmReply = JSON.stringify({ lore: 'Dusk.', segments: ['Two', 'Three', 'Four', 'Five'].map(title => ({ title, prompt: `${title} happens`, seconds: 5 })) });
  generated = [];
  fireEvent.click(q('[data-movie-outline-write]'));
  await waitFor(() => expect(q('[data-movie-plan-apply]')).toBeTruthy());
  expect(scenesAsked()).toEqual([1, 2, 3, 4]);
  fireEvent.click(q('[data-movie-plan-apply]'));
  expect(document.querySelectorAll('[data-movie-scene-card]')).toHaveLength(4);
});

it('Plan from my scenes: a length changed on the timeline after Stop marks that scene, and it is written for the new length', async () => {
  llmReply = JSON.stringify({ lore: 'Dusk.', segments: ['One', 'Two', 'Three'].map(title => ({ title, prompt: `${title} happens` })) });
  llmBase = 'http://127.0.0.1:11434'; generated = [];
  planMock([{ id: 'q', provider: 'local', name: 'q' }]);
  await prepare(false);
  for (let n = 0; n < 3; n++) fireEvent.click(q('[data-movie-scene-add]'));
  await stoppedAt(2, '[data-movie-plan-write]');
  expect([marks(), rewriteNote()]).toEqual(['written written -', '']);
  type(inScene('seg-2', '[data-movie-seg-seconds]'), '8');
  expect(marks()).toBe('written again -');
  expect(rewriteNote()).toContain('Scenes 2: their own title, text, length or transition changed.');
  expect(row(2, '[data-movie-outline-seconds]').value).toBe('8');
  expect(q('[data-movie-outline]').textContent).toContain('Outline: 3 scenes · 18 s');
  type(inScene('seg-2', '[data-movie-seg-seconds]'), '5');
  expect(marks()).toBe('written written -');
  type(inScene('seg-2', '[data-movie-seg-seconds]'), '8');
  // A length changed while the rest is written is not passed over either: the run stops there and says so.
  generated = [];
  const previous = vi.mocked(invoke).getMockImplementation()!;
  let changed = false;
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    const answer = await previous(command, args);
    if (command === 'native_llm_generate' && !changed && /THIS SCENE 3 of/.test((args as any).request.prompt)) { changed = true; type(inScene('seg-1', '[data-movie-seg-seconds]'), '6'); }
    return answer;
  });
  fireEvent.click(q('[data-movie-outline-write]'));
  await waitFor(() => expect(marks()).toBe('again again again'));
  expect(scenesAsked()).toEqual([2, 3]);
  expect(generated.find(g => /THIS SCENE 2 of/.test(g.request.prompt))!.request.prompt).toContain('"Two", 8 s.');
  await waitFor(() => expect(writeButton()).toBe('Continue writing (3 left)'));
  fireEvent.click(q('[data-movie-outline-write]'));
  await waitFor(() => expect(q('[data-movie-plan-apply]')).toBeTruthy());
  expect(generated.filter(g => /THIS SCENE 1 of/.test(g.request.prompt)).pop()!.request.prompt).toContain('"One", 6 s.');
});

it('scenes cannot be added, removed or moved on the timeline while the outline request runs', async () => {
  llmReply = threeBeats(); llmBase = 'http://127.0.0.1:11434'; generated = [];
  planMock([{ id: 'q', provider: 'local', name: 'q' }]);
  await prepare(false);
  fireEvent.click(q('[data-movie-scene-add]')); fireEvent.click(q('[data-movie-scene-add]'));
  const previous = vi.mocked(invoke).getMockImplementation()!;
  let release: () => void = () => undefined;
  vi.mocked(invoke).mockImplementation(async (command, args) => { if (command === 'native_llm_generate') await new Promise<void>(done => { release = done; }); return previous(command, args); });
  fireEvent.click(q('[data-movie-plan-run]'));
  await waitFor(() => expect(q('[data-movie-scene-blocked]')?.textContent).toBe('Scenes cannot be added, removed or moved while the outline is being planned.'));
  fireEvent.click(q('[data-movie-scene-add]')); fireEvent.click(q('[data-movie-scene-remove="seg-1"]'));
  fireEvent.keyDown(q('[data-movie-scene-card="seg-2"]'), { key: 'ArrowLeft', altKey: true });
  expect([...document.querySelectorAll('[data-movie-scene-card]')].map(c => c.getAttribute('data-movie-scene-card'))).toEqual(['seg-1', 'seg-2']);
  await waitFor(() => { release(); expect(q('[data-movie-outline-edit]')).toBeTruthy(); });
});

it('the outline is changed by an instruction: a proposal with every change, taken only when accepted', async () => {
  await fourScenes();
  await stoppedAt(2);
  const previous = vi.mocked(invoke).getMockImplementation()!;
  let reply: object = {};
  const asked: any[] = [];
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    const req = (args as any)?.request;
    if (command === 'native_llm_generate' && req.system.includes('one instruction from the user')) { asked.push(req); return { text: JSON.stringify(reply), backend: 'local' }; }
    return previous(command, args);
  });
  const propose = async (raw: object) => { reply = raw; type(q('[data-movie-revise-instruction]'), 'make the ending happier'); fireEvent.click(q('[data-movie-revise-run]')); await waitFor(() => expect(q('[data-movie-revising]')).toBeNull()); };
  expect((q('[data-movie-revise-run]') as HTMLButtonElement).disabled).toBe(true); // no instruction yet
  // An answer that changes nothing, or none that can be used, leaves everything as it is and says so.
  await propose({ segments: [{ from: 1 }, { from: 2 }, { from: 3 }, { from: 4 }] });
  expect(q('[data-movie-note]').textContent).toContain('changed nothing in the outline');
  await propose({ segments: [{ from: 7 }] });
  expect(q('[data-movie-error]').textContent).toContain('names no scene');
  expect([q('[data-movie-revision]'), marks()]).toEqual([null, 'written written - -']);
  const change = { segments: [{ from: 2 }, { from: 3 }, { from: 4, beat: 'They laugh together' }] };
  await propose(change);
  expect(asked[0].prompt).toContain('Instruction: make the ending happier');
  const status = () => [...document.querySelectorAll('[data-movie-revision-status]')].map(x => x.getAttribute('data-movie-revision-status'));
  expect(status()).toEqual(['same', 'same', 'changed']);
  expect(q('[data-movie-revision-scene="3"]').textContent).toContain('They laugh together');
  expect(q('[data-movie-revision-before]').textContent).toContain('Four happens');
  expect(q('[data-movie-revision-removed="1"]').textContent).toBe('Removed: scene 1 “One”. This goes with it: its written text.');
  expect(q('[data-movie-revision-again]').textContent).toMatch(/: 1$/);
  expect([q('[data-movie-outline-edit]'), q('[data-movie-outline-write]')]).toEqual([null, null]); // decided first
  // The proposal survives leaving the tab; rejecting it brings the outline back as it was.
  cleanup();
  render(<I18nProvider><MovieMaker root="/env"/></I18nProvider>);
  fireEvent.click(await waitFor(() => { const b = q('[data-movie-revision-reject]'); expect(b).toBeTruthy(); return b; }));
  expect([rowTitles(), marks(), row(4, '[data-movie-outline-beat]').value]).toEqual([['One', 'Two', 'Three', 'Four'], 'written written - -', 'Four happens']);
  await waitFor(() => expect((q('[data-movie-outline-write]') as HTMLButtonElement).disabled).toBe(false));
  await propose(change);
  fireEvent.click(q('[data-movie-revision-accept]'));
  expect([rowTitles(), kept(), marks()]).toEqual([['Two', 'Three', 'Four'], ['Take 2 of scene 2.', null, null], 'again - -']);
  expect(row(3, '[data-movie-outline-beat]').value).toBe('They laugh together');
  expect((q('[data-movie-revise-instruction]') as HTMLTextAreaElement).value).toBe('');
});

it('an instruction goes to another machine only after confirmation, and a cancelled request changes nothing', async () => {
  await fourScenes();
  fireEvent.click(q('[data-movie-plan-run]'));
  await waitFor(() => expect(q('[data-movie-revise-run]')).toBeTruthy());
  llmBase = 'https://llm.example.org/v1';
  planMock([{ id: 'q', provider: 'openai', name: 'q' }]);
  cleanup();
  render(<I18nProvider><MovieMaker root="/env"/></I18nProvider>);
  await waitFor(() => expect((q('[data-movie-outline-write]') as HTMLButtonElement)?.disabled).toBe(false));
  generated = [];
  const confirm = vi.spyOn(window, 'confirm').mockReturnValue(false);
  type(q('[data-movie-revise-instruction]'), 'shorter');
  fireEvent.click(q('[data-movie-revise-run]'));
  await waitFor(() => expect(confirm).toHaveBeenCalledWith(expect.stringContaining('llm.example.org')));
  await waitFor(() => expect(q('[data-movie-outline-edit]')).toBeTruthy());
  expect(generated).toHaveLength(0);
  confirm.mockReturnValue(true);
  const previous = vi.mocked(invoke).getMockImplementation()!;
  let release: (() => void) | undefined;
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command !== 'native_llm_generate') return previous(command, args);
    await new Promise<void>(done => { release = done; });
    return { text: JSON.stringify({ lore: 'Day.' }), backend: 'openai' };
  });
  fireEvent.click(q('[data-movie-revise-run]'));
  await waitFor(() => expect(release).toBeTruthy());
  fireEvent.click(q('[data-movie-revise-cancel]'));
  await act(async () => { release!(); });
  expect([q('[data-movie-revision]'), (q('[data-movie-outline-lore]') as HTMLTextAreaElement).value]).toEqual([null, 'Dusk.']);
  confirm.mockRestore();
});

it('an edit after the continuity review runs the review again, rewrites only what changed and writes the music again', async () => {
  llmReply = JSON.stringify({ lore: 'Dusk.', music: { style: 'warm strings' }, segments: ['One', 'Two', 'Three'].map(title => ({ title, prompt: `${title} happens`, seconds: 5, transition: 'cut' })) });
  llmBase = 'http://127.0.0.1:11434'; generated = [];
  // The review has scene 2 rewritten: scene 3 is not written again for that (the review is what checks the seam).
  reviewIssues = [{ scene: 2, problem: 'Wrong coat.' }];
  planMock([{ id: 'q', provider: 'local', name: 'q' }]);
  const base = vi.mocked(invoke).getMockImplementation()!;
  let stopInForge = true;
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    const a = args as Record<string, any>;
    if (command === 'native_forge' && a.route === 'models') return { models: [{ id: 'ollama:director', label: 'director' }], errors: {}, creativity: ['balanced'], shot_counts: [], default_shots: 'Auto' };
    if (command === 'native_forge' && a.route === 'h3') { if (stopInForge) { stopInForge = false; fireEvent.click(q('[data-movie-outline-stop]')); } return { simple_prompt: 'Director prompt.', warnings: [] }; }
    if (command === 'native_forge') return {};
    return base(command, args);
  });
  takes();
  render(<I18nProvider><MovieMaker root="/env" endpoint="http://backend" mediaRoots={{ input: '/in', output: '/out' }}/></I18nProvider>);
  fireEvent.change(q('[data-movie-story]'), { target: { value: 'Anna runs.' } });
  fireEvent.click(q('[data-movie-music-on]'));
  await waitFor(() => expect((q('[data-movie-forge-model]') as HTMLSelectElement)?.value).toBe('ollama:director'));
  await waitFor(() => expect(q('[data-movie-llm]')).toBeTruthy());
  wantReply();
  fireEvent.click(q('[data-movie-plan-run]'));
  await waitFor(() => expect(q('[data-movie-outline-write]')).toBeTruthy());
  fireEvent.click(q('[data-movie-outline-write]'));
  await waitFor(() => expect(writeButton()).toBe('Continue writing (0 left)'));
  const composed = () => generated.filter(g => g.request.system.includes('film composer')).length;
  const reviews = () => generated.filter(g => g.request.system.includes('continuity supervisor')).length;
  expect([scenesAsked(), reviews(), composed()]).toEqual([[1, 2, 3, 2], 1, 1]);
  expect([marks(), rewriteNote()]).toEqual(['written written written', '']);
  type(row(3, '[data-movie-outline-seconds]'), '6');
  expect(marks()).toBe('written written again');
  expect(rewriteNote()).toContain('The music is written again too.');
  generated = []; reviewIssues = [];
  fireEvent.click(q('[data-movie-outline-write]'));
  await waitFor(() => expect(q('[data-movie-plan-apply]')).toBeTruthy());
  expect([scenesAsked(), reviews(), composed()]).toEqual([[3], 1, 1]);
  // The earlier finding was about scene 2, which was kept: it is still true and still listed.
  expect([...document.querySelectorAll('[data-movie-plan-continuity] li')].map(x => x.textContent)).toEqual(['Scene 2 rewritten: Wrong coat.']);
});

it('a failed rewrite keeps the scene to be written again and does not go on to the review', async () => {
  llmReply = JSON.stringify({ lore: 'Dusk.', segments: ['One', 'Two'].map(title => ({ title, prompt: `${title} happens`, seconds: 5, transition: 'cut' })) });
  llmBase = 'http://127.0.0.1:11434'; generated = [];
  planMock([{ id: 'q', provider: 'local', name: 'q' }]);
  await prepare(false);
  wantReply();
  let stopped = false;
  takes(req => { if (!stopped && /THIS SCENE 2 of/.test(req.prompt)) { stopped = true; fireEvent.click(q('[data-movie-outline-stop]')); } });
  fireEvent.click(q('[data-movie-plan-run]'));
  await waitFor(() => expect(q('[data-movie-outline-write]')).toBeTruthy());
  fireEvent.click(q('[data-movie-outline-write]'));
  await waitFor(() => expect(writeButton()).toBe('Continue writing (0 left)'));
  type(row(1, '[data-movie-outline-seconds]'), '7');
  const working = vi.mocked(invoke).getMockImplementation()!;
  vi.mocked(invoke).mockImplementation(async (command, args) => command === 'native_llm_generate' && /THIS SCENE 1 of/.test((args as any).request.prompt) ? { text: 'no' } : working(command, args));
  generated = [];
  fireEvent.click(q('[data-movie-outline-write]'));
  await waitFor(() => expect(q('[data-movie-outline-failed]')).toBeTruthy());
  await waitFor(() => expect(writeButton()).toBe('Continue writing (2 left)'));
  expect([q('[data-movie-plan-apply]'), marks(), scenesAsked()]).toEqual([null, 'again again', []]);
  // Undoing the edit still brings the written scene back.
  type(row(1, '[data-movie-outline-seconds]'), '5');
  expect([marks(), writeButton()]).toEqual(['written written', 'Continue writing (0 left)']);
});

it('a plan stopped by the released version (no edit information) is editable the same way', async () => {
  const m = addMedia(setBrief(newMovie('movie-old', 'Chase'), { story: 'Anna runs.' }), [{ path: '/in/anna.png', media: 'image' }]);
  localStorage.setItem('deas.pref.wizards.movie.draft', JSON.stringify({ movie: m, dirty: true }));
  const scene = (title: string) => ({ title, prompt: `${title} happens`, seconds: 5, continuous: false, dialogue: [], ...(title === 'Two' ? { inputs: [{ media: 0, role: 'reference' }] } : {}) });
  localStorage.setItem('deas.pref.wizards.movie.planJob', JSON.stringify({ movieId: 'movie-old', mode: 'suggest', outline: { plan: { lore: 'Dusk.', segments: ['One', 'Two', 'Three'].map(scene) }, cast: [] }, warnings: [], approved: true,
    written: [{ prompt: 'Text one', dialogue: [] }, { prompt: 'Text two', dialogue: [] }, null], failed: [], musicDone: true }));
  llmBase = 'http://127.0.0.1:11434'; generated = [];
  planMock([{ id: 'q', provider: 'local', name: 'q' }]);
  render(<I18nProvider><MovieMaker root="/env"/></I18nProvider>);
  await waitFor(() => expect(q('[data-movie-outline-edit]')).toBeTruthy());
  expect([marks(), rewriteNote(), writeButton()]).toEqual(['written written -', '', 'Continue writing (1 left)']);
  type(row(1, '[data-movie-outline-seconds]'), '7');
  expect(marks()).toBe('again again -');
  cleanup();
  render(<I18nProvider><MovieMaker root="/env"/></I18nProvider>);
  await waitFor(() => expect(q('[data-movie-outline-edit]')).toBeTruthy());
  expect(marks()).toBe('again again -'); // the edit is not forgotten
  type(row(1, '[data-movie-outline-seconds]'), '5');
  expect(marks()).toBe('written written -');
  // A medium's note is part of the request of the scene that shows it.
  fireEvent.click(q('[data-movie-media-open="/in/anna.png"]'));
  type(await waitFor(() => { const el = q('[data-movie-media-note]'); expect(el).toBeTruthy(); return el; }), 'Anna in a red coat');
  expect(marks()).toBe('written again -');
  expect(rewriteNote()).toContain('Scenes 2: their media, inputs or video model changed.');
});

it('plans stored by 0.4.32 with media positions still open; a removed medium is named and no other file takes its place', async () => {
  const m = addMedia(setBrief(newMovie('movie-pos', 'Chase'), { story: 'Anna runs.' }), [{ path: '/in/anna.png', media: 'image' }, { path: '/in/castle.png', media: 'image' }]);
  const segments = ['One', 'Two'].map((title, n) => ({ title, prompt: `${title} happens`, seconds: 5, continuous: false, dialogue: [], inputs: [{ media: n, role: 'reference' }] }));
  const store = (key: string, value: unknown) => localStorage.setItem(`deas.pref.wizards.movie.${key}`, JSON.stringify(value));
  const removeAnna = () => fireEvent.click(q('[data-movie-media-remove][aria-label*="anna.png"]'));
  planMock([{ id: 'q', provider: 'local', name: 'q' }]);
  // The outline being written.
  store('draft', { movie: m, dirty: true });
  store('planJob', { movieId: 'movie-pos', mode: 'suggest', outline: { plan: { lore: 'Dusk.', segments }, cast: [] }, warnings: [], approved: true, written: [{ prompt: 'Text one', dialogue: [] }, null], failed: [], musicDone: true });
  render(<I18nProvider><MovieMaker root="/env"/></I18nProvider>);
  await waitFor(() => expect(q('[data-movie-outline-edit]')).toBeTruthy());
  const media = (n: number) => row(n, '[data-movie-outline-media]').textContent;
  expect([media(1), media(2), q('[data-movie-plan-gone]')]).toEqual(['Media: anna.png (Reference)', 'Media: castle.png (Reference)', null]);
  removeAnna();
  expect([media(1), media(2)]).toEqual(['Media: no media (text to video)', 'Media: castle.png (Reference)']);
  expect(q('[data-movie-plan-gone]').textContent).toContain('anna.png (1)');
  expect(marks()).toBe('again -'); // scene 1 was written with the picture
  cleanup(); localStorage.clear();
  // The finished plan waiting to be applied.
  store('draft', { movie: m, dirty: true });
  store('planCheck', { movieId: 'movie-pos', mode: 'suggest', check: { plan: { lore: 'Dusk.', segments }, errors: [], warnings: [] }, opts: { replan: true }, continuity: null });
  render(<I18nProvider><MovieMaker root="/env"/></I18nProvider>);
  await waitFor(() => expect(q('[data-movie-plan-apply]')).toBeTruthy());
  removeAnna();
  expect(q('[data-movie-plan-gone]').textContent).toContain('anna.png (1)');
  fireEvent.click(q('[data-movie-plan-apply]'));
  await waitFor(() => expect(JSON.parse(localStorage.getItem('deas.pref.wizards.movie.draft')!).movie.items.filter((i: any) => i.kind === 'segment').map((i: any) => i.inputs?.refs?.map((r: any) => r.path))).toEqual([undefined, ['/in/castle.png']]));
});

it('one scene can be rewritten by the planner; the suggestion replaces the text only when applied', async () => {
  llmReply = JSON.stringify({ lore: 'Dusk.', segments: [{ title: 'One', prompt: 'Anna runs', seconds: 5, continuous: false }, { title: 'Two', prompt: 'Ben hides', seconds: 5, continuous: false }] });
  llmBase = 'http://127.0.0.1:11434'; generated = [];
  planMock([{ id: 'q', provider: 'local', name: 'q' }]);
  await prepare();
  await planAll('[data-movie-plan-run]');
  fireEvent.click(q('[data-movie-plan-apply]'));
  llmReply = JSON.stringify({ prompt: 'Ben crouches behind wet bins, breathing hard.', exit: 'Ben looks up', dialogue: [{ speaker: 'Ben', line: 'Not here.' }] });
  fireEvent.click(inScene('seg-2', '[data-movie-scene-rewrite]'));
  await waitFor(() => expect(q('[data-movie-scene-proposal]')).toBeTruthy());
  const asked = generated[generated.length - 1].request;
  expect(asked.prompt).toContain('THIS SCENE 2 of 2');
  expect(asked.prompt).toContain('Previous scene 1 "One": Anna runs');
  expect(asked.prompt).toContain('The transition into this scene is a HARD CUT');
  expect(asked.prompt).toContain('Story bible: Dusk.');
  expect((inScene('seg-2', '[data-movie-seg-prompt]') as unknown as HTMLTextAreaElement).value).toBe('Ben hides');
  fireEvent.click(q('[data-movie-scene-proposal-apply]'));
  expect((inScene('seg-2', '[data-movie-seg-prompt]') as unknown as HTMLTextAreaElement).value).toBe('Ben crouches behind wet bins, breathing hard.');
  expect(inScene('seg-2', '[data-movie-seg-line]').textContent).toBe('Ben: Not here.');
  expect(q('[data-movie-scene-proposal]')).toBeNull();
});

it('the outline chooses each transition, the continuity review has a broken scene rewritten with the problem, and blends arrive on the timeline', async () => {
  llmReply = JSON.stringify({ lore: 'A day in the city.', music: { style: 'warm strings' }, style: 'warm 35 mm film, soft dusk light', cast: [{ name: 'Anna', look: 'tall, red coat' }], segments: [
    { title: 'Morning', prompt: 'Anna leaves home', seconds: 5, transition: 'cut' },
    { title: 'Evening', prompt: 'Anna comes back at dusk', seconds: 5, transition: 'blend' },
    { title: 'Door', prompt: 'Anna opens the door', seconds: 4, transition: 'seamless' },
  ] }); llmBase = 'http://127.0.0.1:11434'; generated = [];
  reviewIssues = [{ scene: 3, problem: 'Anna wears a blue coat here but a red coat in scene 2.' }];
  planMock([{ id: 'q', provider: 'local', name: 'q' }]);
  await prepare();
  wantReply();
  fireEvent.click(q('[data-movie-plan-run]'));
  await waitFor(() => expect(q('[data-movie-outline-write]')).toBeTruthy());
  expect(generated[0].request.system).toContain('"transition": "cut" | "seamless" | "blend"');
  expect(q('[data-movie-outline-style]').textContent).toContain('warm 35 mm film');
  expect(q('[data-movie-outline-scene="2"]').textContent).toContain('Blend 1 s');
  fireEvent.click(q('[data-movie-outline-write]'));
  await waitFor(() => expect(q('[data-movie-plan-apply]')).toBeTruthy());
  const scenes = generated.filter(g => /THIS SCENE/.test(g.request.prompt));
  // Scene 2 comes in with a crossfade; scene 3 seamlessly; scene 3 is written again with the reviewer's problem.
  expect(scenes[1].request.prompt).toContain('The transition into this scene is a CROSSFADE');
  expect(scenes[2].request.prompt).toContain('The transition into this scene is SEAMLESS');
  expect(scenes.map(g => /THIS SCENE (\d)/.exec(g.request.prompt)![1])).toEqual(['1', '2', '3', '3']);
  expect(scenes[3].request.prompt).toContain('fix it: Anna wears a blue coat here but a red coat in scene 2.');
  expect(scenes[0].request.prompt).toContain('- Anna: tall, red coat');
  expect(q('[data-movie-plan-continuity] summary').textContent).toBe('Continuity review: 1 scene(s) rewritten, 0 still with a problem');
  expect(q('[data-movie-plan-continuity] li').textContent).toBe('Scene 3 rewritten: Anna wears a blue coat here but a red coat in scene 2.');
  // Without a running backend Prompt Forge cannot write the prompts, and the proposal says so (the planner's text is used).
  expect([...document.querySelectorAll('[data-movie-plan-warning]')].map(x => x.textContent)).toEqual(['The planner made 3 scenes; 1 would be enough for 14 s.', "Prompt Forge did not write the scene prompts: Prompt Forge needs the desktop app and a running backend. The scene prompts are the planner's text."]);
  fireEvent.click(q('[data-movie-plan-apply]'));
  expect((q('[data-movie-transition="seg-2"]') as HTMLSelectElement).value).toBe('blend:1');
  expect((q('[data-movie-transition="seg-3"]') as HTMLSelectElement).value).toBe('seamless');
  // Every shot starts with the film's style; the bible keeps style and cast.
  expect((inScene('seg-1', '[data-movie-seg-prompt]') as unknown as HTMLTextAreaElement).value).toBe('warm 35 mm film, soft dusk light. Anna leaves home');
  expect((q('[data-movie-lore]') as HTMLTextAreaElement).value).toContain('Style: warm 35 mm film, soft dusk light');
});

it('pictures with a note can be described again — all of them or one from its panel — after a warning that the note is replaced', async () => {
  const described: Record<string, any>[] = [];
  let reply = 'A woman in a red coat';
  vi.stubGlobal('fetch', vi.fn(async () => new Response(new Blob(['x'], { type: 'image/png' }))));
  planMock([{ id: 'qwen-vl', provider: 'ollama', name: 'qwen-vl' }]); llmBase = 'http://127.0.0.1:11434';
  const previous = vi.mocked(invoke).getMockImplementation()!;
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === 'native_analysis_describe') { described.push(args as any); return { text: reply, description: reply, characters: [], suggested: [], unknown: [], doubtful: '', cast: [], stopped: false }; }
    return previous(command, args);
  });
  const m = addMedia(newMovie('movie-d', 'D'), [{ path: '/in/anna.png', media: 'image', note: 'Anna' }, { path: '/in/ben.png', media: 'image' }, { path: '/in/song.wav', media: 'audio', note: 'song' }]);
  localStorage.setItem('deas.pref.wizards.movie.draft', JSON.stringify({ movie: m, dirty: true }));
  render(<I18nProvider><MovieMaker root="/env"/></I18nProvider>);
  await waitFor(() => expect((q('[data-movie-media-describe]') as HTMLButtonElement)?.disabled).toBe(false));
  expect(q('[data-movie-media-describe]').textContent).toBe('Describe pictures and clips (2)');
  const confirm = vi.spyOn(window, 'confirm').mockReturnValue(false);
  fireEvent.click(q('[data-movie-media-describe]'));
  expect(confirm).toHaveBeenCalledWith('1 of 2 files already have a note. Describing replaces those notes. Continue?');
  expect(described).toHaveLength(0);
  confirm.mockReturnValue(true);
  fireEvent.click(q('[data-movie-media-describe]'));
  await waitFor(() => expect(described).toHaveLength(2));
  expect(described.every(d => d.brief === true)).toBe(true);
  await waitFor(() => expect([...document.querySelectorAll('[data-movie-media-note-preview]')].map(x => x.textContent)).toEqual(['A woman in a red coat', 'A woman in a red coat', 'song']));
  // One picture again from its panel, e.g. after picking another model.
  reply = 'Anna, tall, red coat, short dark hair';
  fireEvent.click(q('[data-movie-media-open="/in/anna.png"]'));
  expect(q('[data-movie-media-describe-one]').textContent).toBe('Describe again (replaces the note)');
  fireEvent.click(q('[data-movie-media-describe-one]'));
  expect(confirm).toHaveBeenLastCalledWith('This file already has a note. Describing replaces it. Continue?');
  await waitFor(() => expect((q('[data-movie-media-note]') as HTMLTextAreaElement).value).toBe('Anna, tall, red coat, short dark hair'));
  expect(described).toHaveLength(3);
  expect((q('[data-movie-media-item="/in/ben.png"] [data-movie-media-note-preview]')).textContent).toBe('A woman in a red coat');
  vi.unstubAllGlobals();
});

it('names what was still being made when DEAS was closed, and starts nothing again', async () => {
  const m = addScene(addScene(setBrief(newMovie('movie-cut', 'Chase'), { story: 'Anna runs.' }), 5), 5);
  localStorage.setItem('deas.pref.wizards.movie.draft', JSON.stringify({ movie: { ...m, items: m.items.map(i => i.id === 'seg-2' ? { ...i, text: 'Ben hides.', title: 'Hide' } : i) }, dirty: true }));
  const onPrepare = vi.fn(), inFlight = () => localStorage.getItem('deas.pref.wizards.movie.inFlight');
  const ui = (outcome?: any, handoff?: number) => <I18nProvider><MovieMaker root="/env" models={[h3] as any} onPrepare={onPrepare} outcome={outcome} handoff={handoff}/></I18nProvider>;
  const first = render(ui());
  fireEvent.click(inScene('seg-2', '[data-movie-shot-make]'));
  expect(onPrepare).toHaveBeenCalledTimes(1);
  first.rerender(ui({ n: 1, run: { state: 'running' } }, 1));
  await waitFor(() => expect(JSON.parse(inFlight()!)).toEqual({ movieId: 'movie-cut', ids: ['seg-2'] }));
  cleanup();
  const again = render(ui());
  expect(q('[data-movie-cut-off]').textContent).toContain('being made: Hide.');
  expect(onPrepare).toHaveBeenCalledTimes(1);
  // Making it again takes the note away; a job that ended normally leaves no mark.
  fireEvent.click(inScene('seg-2', '[data-movie-shot-make]'));
  await waitFor(() => expect(q('[data-movie-cut-off]')).toBeNull());
  again.rerender(ui({ n: 1, run: { state: 'failed', error: 'boom' } }, 1));
  await waitFor(() => expect(inFlight()).toBeNull());
  cleanup();
  render(ui());
  expect(q('[data-movie-cut-off]')).toBeNull();
});

it('a clip in the media is described from its middle frame, a sound is not', async () => {
  const frames: unknown[] = [], fetched: string[] = [];
  vi.stubGlobal('fetch', vi.fn(async (src: string) => { fetched.push(src); return new Response(new Blob(['x'], { type: 'image/png' })); }));
  planMock([{ id: 'qwen-vl', provider: 'ollama', name: 'qwen-vl' }]); llmBase = 'http://127.0.0.1:11434';
  const previous = vi.mocked(invoke).getMockImplementation()!;
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === 'native_analysis_frames_open') return { name: 'run', width: 640, height: 360, fps: 24, count: 101, duration: 4.2, stride: 1, thumbs: [] };
    if (command === 'native_analysis_frame') { frames.push(args); return '/runtime/frames/50.png'; }
    if (command === 'native_analysis_describe') return { text: '', description: 'A man runs through the rain', characters: [], suggested: [], unknown: [], doubtful: '', cast: [], stopped: false };
    return previous(command, args);
  });
  const m = addMedia(newMovie('movie-c', 'C'), [{ path: '/in/run.mp4', media: 'video' }, { path: '/in/song.wav', media: 'audio' }]);
  localStorage.setItem('deas.pref.wizards.movie.draft', JSON.stringify({ movie: m, dirty: true }));
  render(<I18nProvider><MovieMaker root="/env"/></I18nProvider>);
  await waitFor(() => expect((q('[data-movie-media-describe]') as HTMLButtonElement)?.disabled).toBe(false));
  expect(q('[data-movie-media-describe]').textContent).toBe('Describe pictures and clips (1)');
  fireEvent.click(q('[data-movie-media-open="/in/song.wav"]'));
  expect(q('[data-movie-media-describe-one]')).toBeNull();
  fireEvent.click(q('[data-movie-media-open="/in/run.mp4"]'));
  expect(q('[data-movie-media-describe-one]').textContent).toBe('Describe this clip');
  fireEvent.click(q('[data-movie-media-describe-one]'));
  await waitFor(() => expect((q('[data-movie-media-note]') as HTMLTextAreaElement).value).toBe('A man runs through the rain'));
  expect(frames).toEqual([{ path: '/in/run.mp4', index: 50, count: 101 }]);
  expect(fetched.filter(x => x.includes('frames'))).toHaveLength(1);
  vi.unstubAllGlobals();
});

it('film length and scene count steer Suggest the plan; a count that cannot fit is refused before anything is sent', async () => {
  llmReply = JSON.stringify({ lore: 'L', segments: [{ title: 'A', prompt: 'a', seconds: 5, transition: 'cut' }, { title: 'B', prompt: 'b', seconds: 5, transition: 'cut' }] });
  llmBase = 'http://127.0.0.1:11434'; generated = [];
  planMock([{ id: 'q', provider: 'local', name: 'q' }]);
  await prepare();
  expect((q('[data-movie-wanted-seconds]') as HTMLInputElement).placeholder).toBe('30');
  expect((q('[data-movie-wanted-scenes]') as HTMLInputElement).placeholder).toBe('Auto (2)');
  fireEvent.change(q('[data-movie-wanted-seconds]'), { target: { value: '40' } });
  fireEvent.change(q('[data-movie-wanted-scenes]'), { target: { value: '2' } });
  expect(q('[data-movie-plan-blocked]').textContent).toBe('That many scenes make at most 30 s: add scenes or shorten the film.');
  expect((q('[data-movie-plan-run]') as HTMLButtonElement).disabled).toBe(true);
  fireEvent.change(q('[data-movie-wanted-seconds]'), { target: { value: '24' } });
  expect(q('[data-movie-plan-blocked]')).toBeNull();
  fireEvent.click(q('[data-movie-plan-run]'));
  await waitFor(() => expect(q('[data-movie-outline-write]')).toBeTruthy());
  fireEvent.click(q('[data-movie-outline-write]'));
  await waitFor(() => expect(q('[data-movie-plan-apply]')).toBeTruthy());
  expect(generated[0].request.prompt).toContain('Film length: 24 s in total\nScenes: exactly 2');
  expect(q('[data-movie-plan-diff]').textContent).toContain('Scene lengths adjusted to 24 s in total (the planner gave 10 s).');
  fireEvent.click(q('[data-movie-plan-apply]'));
  expect(q('[data-movie-length]').textContent).toContain('Length 24 s');
});

it('a picture kept in every scene rides into every scene and the planner is told to write the story around it', async () => {
  llmReply = JSON.stringify({ lore: 'L', segments: [{ title: 'A', prompt: 'a', seconds: 5, transition: 'cut' }, { title: 'B', prompt: 'b', seconds: 5, transition: 'cut' }] });
  llmBase = 'http://127.0.0.1:11434'; generated = [];
  planMock([{ id: 'q', provider: 'local', name: 'q' }]);
  let m = setBrief(addMedia(newMovie('mm-consistency', 'Vampire Alley'), [{ path: '/p/hero.png', media: 'image', note: 'a pale woman' }]), { story: 'A pale woman hunts a man in a wet alley.' });
  m = addScene(addScene(m, 5), 5);
  localStorage.setItem('deas.pref.wizards.movie.draft', JSON.stringify({ movie: m, dirty: true }));
  render(<I18nProvider><MovieMaker root="/env"/></I18nProvider>);
  await waitFor(() => expect(q('[data-movie-llm]')).toBeTruthy());
  fireEvent.click(q('[data-movie-media-open="/p/hero.png"]'));
  fireEvent.click(q('[data-movie-media-everywhere-check]'));
  expect(q('[data-movie-media-item="/p/hero.png"]')?.querySelector('[data-movie-media-used]')?.textContent).toBe('in every scene');
  // Both scenes take it as a reference, without the user placing it anywhere.
  const placedIn = (id: string) => { pick(id); const row = q('[data-movie-scene-inputs]'); return [...row.querySelectorAll('[data-scene-mark]')].map(x => x.getAttribute('title')); };
  for (const id of ['seg-1', 'seg-2']) expect(placedIn(id)).toEqual(['Reference: hero.png · character-1']);
  // The planner sees the mark and writes scenes around it: no frames, references only.
  wantReply();
  fireEvent.click(q('[data-movie-plan-run]'));
  await waitFor(() => expect(q('[data-movie-outline-write]')).toBeTruthy());
  expect(generated[0].request.system).toContain('IN EVERY SCENE');
  expect(generated[0].request.system).toContain('no scene uses "first"/"last" frames');
  fireEvent.click(q('[data-movie-outline-write]'));
  await waitFor(() => expect(q('[data-movie-plan-apply]')).toBeTruthy());
  fireEvent.click(q('[data-movie-plan-apply]'));
  for (const id of ['seg-1', 'seg-2']) expect(placedIn(id)).toEqual(['Reference: hero.png · character-1']);
  // Turning it off leaves the placements where they are.
  fireEvent.click(q('[data-movie-media-open="/p/hero.png"]'));
  fireEvent.click(q('[data-movie-media-everywhere-check]'));
  expect(q('[data-movie-media-item="/p/hero.png"] [data-movie-media-used]').textContent).toBe('In A, B · Reference');
});

it('the music card shows the style as it is sent right under its field, and the track is always as long as the film', async () => {
  planMock([{ id: 'q', provider: 'local', name: 'q' }]);
  await prepare();
  expect(q('[data-movie-music-seconds]')).toBeNull(); // no separate track length
  fireEvent.change(q('[data-movie-music-prompt]'), { target: { value: 'epic trailer music, instrumental, big drums' } });
  expect(q('[data-movie-music-fit]')).toBeNull();
  fireEvent.click(q('[data-movie-music-kind-option="song"]'));
  fireEvent.change(q('[data-movie-music-lyrics]'), { target: { value: '[Verse]\nShe whispers low, a promise sweet' } });
  expect((q('[data-movie-music-prompt]') as HTMLTextAreaElement).value).toBe('epic trailer music, instrumental, big drums'); // the user's text is never rewritten
  expect(q('[data-movie-music-style-note]').textContent).toBe('Sent to the model as: epic trailer music, big drums');
  // The note belongs to the style box: it sits under it, not beside it.
  expect(q('[data-movie-music-style-note]').parentElement).toBe(q('[data-movie-music-prompt]').closest('.movie-field-with-note'));
  // The film length decides the track length (no scenes yet: the length asked for).
  fireEvent.change(q('[data-movie-wanted-seconds]'), { target: { value: '30' } });
  expect(q('[data-movie-music-fit]').textContent).toContain('mostly instrumental');
  expect(q('[data-movie-music-on-hint]').textContent).toContain('30 s');
  fireEvent.change(q('[data-movie-wanted-seconds]'), { target: { value: '3' } });
  expect(q('[data-movie-music-fit]').textContent).toMatch(/7 sung words/);
  // Instrumental again: the lyrics are kept but not sung, so nothing is said about fitting them.
  fireEvent.click(q('[data-movie-music-kind-option="instrumental"]'));
  expect(q('[data-movie-music-fit]')).toBeNull();
  expect(q('[data-movie-music-style-note]')).toBeNull(); // sent exactly as written
});

it('the scenes\' real prompts are written by Prompt Forge\'s MiniMax H3 Director with each scene\'s media, labels, people, notes and length, and go to Generate as they are', async () => {
  const m = { ...setBrief(newMovie('movie-forge', 'Forge'), { story: 'Anna runs through the rain.' }), media: [{ path: '/in/anna.png', media: 'image' as const, label: 'character-1', note: 'Anna, tall, red coat', instructions: 'her face and coat' }] };
  localStorage.setItem('deas.pref.wizards.movie.draft', JSON.stringify({ movie: m, dirty: false }));
  llmReply = JSON.stringify({ lore: 'Rain.', segments: [{ title: 'Run', prompt: 'Anna runs through the rain.', seconds: 5, continuous: false, dialogue: [{ speaker: 'Anna', line: 'Wait!' }], exit: 'Anna stops at the door.', inputs: [{ media: 'm1', role: 'reference' }] }] });
  llmBase = 'http://127.0.0.1:11434'; generated = []; reviewIssues = [];
  const forged: Record<string, any>[] = [];
  const base = planMock([{ id: 'q', provider: 'local', name: 'q' }]).getMockImplementation()!;
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    const a = args as Record<string, any>;
    if (command === 'native_forge' && a.route === 'models') return { models: [{ id: 'ollama:director', label: 'director' }], errors: {}, creativity: ['literal', 'faithful', 'balanced', 'free', 'vivid'], shot_counts: [], default_shots: 'Auto' };
    if (command === 'native_forge' && a.route === 'h3') { forged.push(a); return { simple_prompt: 'REF2VA director prompt: Character 1 <Picture 1> runs; she shouts "Wait!" and stops at the door.', warnings: [] }; }
    return base(command, args);
  });
  const onPrepare = vi.fn();
  render(<I18nProvider><MovieMaker root="/env" endpoint="http://backend" mediaRoots={{ input: '/in', output: '/out' }} models={[h3] as any} onPrepare={onPrepare}/></I18nProvider>);
  await waitFor(() => expect((q('[data-movie-forge-model]') as HTMLSelectElement)?.value).toBe('ollama:director'));
  expect(q('[data-movie-forge]').textContent).toContain('Scene prompts: Prompt Forge (MiniMax H3)');
  await waitFor(() => expect(q('[data-movie-llm]')).toBeTruthy());
  await planAll('[data-movie-plan-run]');
  // One Director request per scene, with the scene's real mode, its labelled picture, the medium's note as the Cast card and its length.
  expect(forged).toHaveLength(1);
  const body = forged[0].body;
  expect(forged[0]).toMatchObject({ baseUrl: 'http://backend', root: '/env', route: 'h3' });
  expect(body).toMatchObject({ model: 'ollama:director', mode: 'REF2VA', duration: 5, easy: true, cast: { 1: 'Anna, tall, red coat' }, creativity: 'vivid', shots: 'Auto', detail: 5 });
  expect(body.references).toEqual([expect.objectContaining({ kind: 'image', path: 'anna.png', easy_role: 'character-1', instructions: 'her face and coat' })]);
  expect(body.brief).toContain('Anna runs through the rain.');
  expect(body.brief).toContain('Anna says: "Wait!"');
  expect(body.brief).toContain('At the end: Anna stops at the door.');
  expect(body).not.toHaveProperty('output_canvas');
  expect(q('[data-movie-plan-diff]').textContent).toContain('REF2VA director prompt');
  fireEvent.click(q('[data-movie-plan-apply]'));
  pick('seg-1');
  expect((q('[data-movie-seg-prompt]') as HTMLTextAreaElement).value).toBe('REF2VA director prompt: Character 1 <Picture 1> runs; she shouts "Wait!" and stops at the door.');
  expect(q('[data-movie-scene-forged]').textContent).toContain('Written by Prompt Forge');
  // Handed to Generate as written: the lines and the end state are not added a second time.
  fireEvent.click(q('[data-movie-shot-prepare]'));
  expect(onPrepare.mock.calls[0][0].positive).toBe('REF2VA director prompt: Character 1 <Picture 1> runs; she shouts "Wait!" and stops at the door.');
  // One scene can be written again by Prompt Forge from its current text and media; it is shown first.
  fireEvent.click(q('[data-movie-scene-forge]'));
  await waitFor(() => expect(q('[data-movie-scene-proposal]')).toBeTruthy());
  expect(q('[data-movie-scene-proposal]').textContent).toContain('Prompt Forge suggests');
  expect(forged).toHaveLength(2);
  // Always from the scene's own text, never from the last prompt.
  expect(forged[1].body.brief).toBe('Anna runs through the rain.\nAnna says: "Wait!".\nAt the end: Anna stops at the door.');
  fireEvent.click(q('[data-movie-scene-proposal-discard]'));
  // Another length: the prompt no longer fits, so it is written again before the scene is handed over.
  fireEvent.change(q('[data-movie-seg-seconds]'), { target: { value: '8' } });
  fireEvent.click(q('[data-movie-shot-prepare]'));
  await waitFor(() => expect(onPrepare).toHaveBeenCalledTimes(2));
  expect(forged).toHaveLength(3); expect(forged[2].body).toMatchObject({ duration: 8, brief: forged[1].body.brief });
  // A prompt the user edited is theirs.
  fireEvent.change(q('[data-movie-seg-prompt]'), { target: { value: 'my own words' } });
  fireEvent.change(q('[data-movie-seg-seconds]'), { target: { value: '6' } });
  fireEvent.click(q('[data-movie-shot-prepare]'));
  await waitFor(() => expect(onPrepare).toHaveBeenCalledTimes(3));
  expect(forged).toHaveLength(3); expect(onPrepare.mock.calls[2][0].positive).toBe('my own words');
});

it('a scene nobody has forged goes through Prompt Forge before it is made; if that fails it is laid out for H3 by DEAS and says so', async () => {
  let m = addScene(addScene(newMovie('movie-first', 'First'), 5), 5);
  m = setSceneInputs({ ...m, items: m.items.map(i => i.kind === 'segment' ? { ...i, text: `Scene ${i.id}.` } : i) }, 'seg-2', { refs: [{ path: '/in/a.png', media: 'image', mediaMode: 'video', second: 0, strength: 1 }] });
  localStorage.setItem('deas.pref.wizards.movie.draft', JSON.stringify({ movie: m, dirty: false }));
  let calls = 0;
  const base = planMock([]).getMockImplementation()!;
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    const a = args as Record<string, any>;
    if (command === 'native_forge' && a.route === 'models') return { models: [{ id: 'ollama:director', label: 'director' }], errors: {}, creativity: [], shot_counts: [], default_shots: 'Auto' };
    if (command === 'native_forge' && a.route === 'h3') { calls++; if (a.body.brief.includes('seg-2')) throw new Error('The model lost the thread in Detailed description. Regenerate, or pick a different model.'); return { simple_prompt: 'integrated_multimodal_description: written', warnings: [] }; }
    return base(command, args);
  });
  const onPrepare = vi.fn();
  render(<I18nProvider><MovieMaker root="/env" endpoint="http://backend" mediaRoots={{ input: '/in', output: '/out' }} models={[h3] as any} onPrepare={onPrepare}/></I18nProvider>);
  await waitFor(() => expect((q('[data-movie-forge-model]') as HTMLSelectElement)?.value).toBe('ollama:director'));
  pick('seg-1'); fireEvent.click(q('[data-movie-shot-prepare]'));
  await waitFor(() => expect(onPrepare).toHaveBeenCalledTimes(1));
  expect(onPrepare.mock.calls[0][0].positive).toBe('integrated_multimodal_description: written');
  pick('seg-2'); fireEvent.click(q('[data-movie-shot-prepare]'));
  await waitFor(() => expect(onPrepare).toHaveBeenCalledTimes(2));
  expect(calls).toBe(3); // the failed one was asked for twice
  expect(onPrepare.mock.calls[1][0].positive).toMatch(/^subject_definitions:\n<Picture 1>[^]*detailed_description:\nScene seg-2\./);
  expect(q('[data-movie-note]').textContent).toContain('Prompt Forge could not write Scene 2');
});

it('closes its hand-over buttons while Generate runs a movie plan of its own accord, with the reason', async () => {
  const { ui, view } = await chainUi();
  const make = () => inScene('seg-1', '[data-movie-shot-make]');
  const prepare = () => inScene('seg-1', '[data-movie-shot-prepare]');
  view.rerender(ui(undefined, undefined, 'Making the movie …'));
  for (const button of [make, prepare]) expect([button().disabled, button().getAttribute('title')]).toEqual([true, 'Making the movie …']);
  expect((q('[data-movie-run]') as HTMLButtonElement).disabled).toBe(true);
  view.rerender(ui());
  expect([make().disabled, prepare().disabled, (q('[data-movie-run]') as HTMLButtonElement).disabled]).toEqual([false, false, false]);
});

it('a finished plan survives leaving the tab, and New or Open ask before it is thrown away', async () => {
  llmReply = answer; llmBase = 'http://127.0.0.1:11434'; generated = [];
  planMock([{ id: 'qwen.gguf', provider: 'local', name: 'qwen' }]);
  const base = vi.mocked(invoke).getMockImplementation()!;
  vi.mocked(invoke).mockImplementation(async (command, args) => command === 'native_movie_save' ? JSON.parse((args as { manifest: string }).manifest).id : base(command, args));
  await prepare(false);
  await planAll('[data-movie-plan-run]');
  const warnings = document.querySelectorAll('[data-movie-plan-warning]').length;
  cleanup();
  view();
  expect(q('[data-movie-plan-apply]')).toBeTruthy();
  expect(document.querySelectorAll('[data-movie-plan-warning]')).toHaveLength(warnings);
  // Saved: only the plan is left to lose.
  fireEvent.click(q('[data-movie-save]'));
  await waitFor(() => expect(screen.queryByText('Unsaved changes')).toBeNull());
  const ask = vi.spyOn(window, 'confirm').mockReturnValue(false);
  fireEvent.click(screen.getByText('New movie'));
  await waitFor(() => expect(ask).toHaveBeenCalledTimes(1));
  expect(ask).toHaveBeenCalledTimes(1);
  expect(q('[data-movie-plan-apply]')).toBeTruthy();
  ask.mockRestore();
  fireEvent.click(q('[data-movie-plan-apply]'));
  expect(document.querySelectorAll('[data-movie-scene-card]').length).toBeGreaterThan(0);
  cleanup(); view();
  expect(q('[data-movie-plan-apply]')).toBeNull();
});

/** Two planned scenes and a planner whose next call to `command` waits until `answer()`. */
const slowPlanner = async (command: string, provider = 'local') => {
  llmReply = JSON.stringify({ lore: 'Dusk.', segments: [{ title: 'One', prompt: 'Anna runs', seconds: 5, continuous: false }, { title: 'Two', prompt: 'Ben hides', seconds: 5, continuous: false }] });
  llmBase = 'http://127.0.0.1:11434'; generated = [];
  planMock([{ id: 'q', provider, name: 'q' }]);
  await prepare();
  await planAll('[data-movie-plan-run]');
  fireEvent.click(q('[data-movie-plan-apply]'));
  llmReply = JSON.stringify({ prompt: 'Ben crouches behind wet bins.', dialogue: [] });
  let answer!: () => void, asked = 0; const slow = new Promise<void>(r => { answer = r; });
  const base = vi.mocked(invoke).getMockImplementation()!;
  vi.mocked(invoke).mockImplementation(async (c, a) => { if (c === command) { asked++; await slow; } return base(c, a); });
  return { answer: async () => { answer(); await act(async () => { await new Promise(r => setTimeout(r, 20)); }); }, asked: () => asked };
};

it('a rewrite that arrives late never lands on another scene that took the number', async () => {
  const planner = await slowPlanner('native_llm_generate');
  fireEvent.click(inScene('seg-2', '[data-movie-scene-rewrite]'));
  await waitFor(() => expect(planner.asked()).toBe(1));
  fireEvent.click(q('[data-movie-scene-remove="seg-2"]'));
  fireEvent.click(q('[data-movie-scene-add]'));
  await planner.answer();
  pick('seg-2');
  expect(q('[data-movie-scene-proposal]')).toBeNull();
});

it('starting a new movie while a rewrite is being prepared does not leave the planner busy', async () => {
  const planner = await slowPlanner('native_llm_read', 'ollama');
  const ask = vi.spyOn(window, 'confirm').mockReturnValue(true);
  fireEvent.click(inScene('seg-2', '[data-movie-scene-rewrite]'));
  await waitFor(() => expect(planner.asked()).toBe(1));
  const requests = generated.length;
  fireEvent.click(screen.getByText('New movie'));
  await planner.answer();
  fireEvent.click(q('[data-movie-scene-add]'));
  expect((inScene('seg-1', '[data-movie-scene-rewrite]') as HTMLButtonElement).disabled).toBe(false);
  expect(generated).toHaveLength(requests);
  ask.mockRestore();
});

it('an edit made while the movie is being saved still counts as unsaved', async () => {
  const base = vi.mocked(invoke).getMockImplementation()!;
  let answer!: () => void; const slow = new Promise<void>(r => { answer = r; });
  vi.mocked(invoke).mockImplementation(async (c, a) => { if (c === 'native_movie_save') await slow; return base(c, a); });
  view();
  const title = () => q('[data-movie-title]') as HTMLInputElement;
  fireEvent.change(title(), { target: { value: 'First' } });
  fireEvent.click(q('[data-movie-save]'));
  fireEvent.change(title(), { target: { value: 'Second' } });
  answer();
  await waitFor(() => expect(Object.keys(stored)).toHaveLength(1));
  await act(async () => { await new Promise(r => setTimeout(r, 20)); });
  // *New* saves the edit first and has nothing to ask; it asks when that fails.
  const ask = vi.spyOn(window, 'confirm').mockReturnValue(false), written = calls('native_movie_save').length;
  const saving = vi.mocked(invoke).getMockImplementation()!;
  vi.mocked(invoke).mockImplementation(async (command, args) => { if (command === 'native_movie_save') throw 'MOVIE_WRITE'; return saving(command, args); });
  fireEvent.click(screen.getByText('New movie'));
  await waitFor(() => expect(ask).toHaveBeenCalledTimes(1));
  expect(title().value).toBe('Second');
  expect([q('[data-movie-save]').hidden, q('[data-movie-error]').textContent]).toEqual([false, 'The movie could not be saved. MOVIE_WRITE']);
  vi.mocked(invoke).mockImplementation(async (command, args) => command === 'native_movie_save' ? 'x' : command === 'native_movie_list' ? { movies: [], damaged: 0 } : saving(command, args));
  fireEvent.click(screen.getByText('New movie'));
  await waitFor(() => expect(title().value).toBe(''));
  expect(ask).toHaveBeenCalledTimes(1);
  expect(JSON.parse(calls('native_movie_save').at(-1)!.manifest as string).title).toBe('Second');
  expect(calls('native_movie_save').length).toBeGreaterThan(written);
  ask.mockRestore();
});

it('keeps and saves a movie that grows past 32 scenes', async () => {
  let m = setBrief(newMovie('mm', 'Long film'), { story: 's' });
  for (let i = 0; i < 32; i++) m = addScene(m, 5);
  localStorage.setItem('deas.pref.wizards.movie.draft', JSON.stringify({ movie: m, dirty: true }));
  const first = view();
  fireEvent.click(q('[data-movie-scene-add]'));
  await waitFor(() => expect(JSON.parse(localStorage.getItem('deas.pref.wizards.movie.draft')!).movie.items.filter((i: { kind: string }) => i.kind === 'segment')).toHaveLength(33));
  fireEvent.click(q('[data-movie-save]'));
  await waitFor(() => expect(Object.keys(stored)).toEqual(['mm']));
  first.unmount(); view();
  expect(document.querySelectorAll('[data-movie-scene-card]')).toHaveLength(33);
});

it('typing a scene length over another value does not outdate the later scenes when the length ends up the same', () => {
  let m = setBrief(newMovie('mv', 'Order'), { story: 's' });
  for (const s of [10, 4]) m = addScene(m, s);
  m = setMix(setMusicFile(m, '/song.wav'), { mode: 'h3-reference' });
  for (const id of ['seg-1', 'seg-2']) m = completeItem(m, id, { outputId: `/out/${id}.mp4`, seconds: 4 });
  localStorage.setItem('deas.pref.wizards.movie.draft', JSON.stringify({ movie: m, dirty: false }));
  view();
  const field = inScene('seg-1', '[data-movie-seg-seconds]'), made = stateOf('seg-2');
  fireEvent.focus(field);
  fireEvent.change(field, { target: { value: '1' } });
  expect(stateOf('seg-2')).not.toBe(made);
  fireEvent.change(field, { target: { value: '10' } });
  expect(stateOf('seg-2')).toBe(made);
});

it('scenes take RefMods and dials of the movie or their own, and hand them to Generate', async () => {
  let m = addScene(addScene(newMovie('mm-refs', 'Refs'), 5), 5);
  localStorage.setItem('deas.pref.wizards.movie.draft', JSON.stringify({ movie: m, dirty: false }));
  const previous = vi.mocked(invoke).getMockImplementation()!;
  vi.mocked(invoke).mockImplementation(async (command, args) => command === 'native_h3_refmods' ? [{ name: 'Tria', kinds: ['image'], description: 'a red-haired woman' }] : previous(command, args));
  const sent = vi.fn(), models = [{ category: 'diffusion_models', name: 'h3.safetensors', path: '/m/h3', family: 'minimax-h3' }, ...['dials/h3_aura.safetensors', 'style.safetensors'].map(name => ({ category: 'loras', name, path: `/m/${name}`, family: 'minimax-h3' }))];
  render(<I18nProvider><MovieMaker endpoint="http://b" onPrepare={sent} models={models}/></I18nProvider>);
  fireEvent.click(q('[data-movie-refmods-read]'));
  await waitFor(() => expect(q('[data-movie-refmod-add]')).toBeTruthy());
  fireEvent.change(q('[data-movie-refmod-add]'), { target: { value: 'Tria' } });
  fireEvent.change(q('[data-movie-refmod-strength]'), { target: { value: '0.8' } });
  fireEvent.click(q('[data-movie-dials-open]'));
  await waitFor(() => expect((q('[data-dial-add]') as unknown as HTMLSelectElement).options.length).toBe(2)); // the ordinary LoRA is not offered
  expect(q('[data-dial-rack-open]')).toBeNull(); // time curves belong to one scene
  fireEvent.change(q('[data-dial-add]'), { target: { value: 'dials/h3_aura.safetensors' } });
  fireEvent.click(q('[data-scene-dials-close]'));
  expect(q('[data-movie-dials-now]').textContent).toContain('h3_aura');
  const open = (id: string) => fireEvent.click(q(`[data-movie-scene-card="${id}"] [data-movie-scene-open]`) ?? q(`[data-movie-scene-card="${id}"]`));
  open('seg-2');
  await waitFor(() => expect(q('[data-movie-scene-dials="seg-2"]')).toBeTruthy());
  expect(q('[data-movie-scene-dials-now]').textContent).toContain('as every scene');
  fireEvent.click(q('[data-movie-scene-dials-open]'));
  await waitFor(() => expect(q('[data-dial-rack-open]')).toBeTruthy());
  fireEvent.click(q('[data-scene-dials] [data-dial="remove"]'));
  fireEvent.click(q('[data-scene-dials-close]'));
  fireEvent.click(q('[data-movie-shot-prepare]'));
  expect(sent.mock.calls.at(-1)![0]).toMatchObject({ pipeline: 'ref2v', dials: [], refmods: [{ name: 'Tria', strength: 0.8 }] });
  fireEvent.click(q('[data-movie-scene-dials-reset]'));
  fireEvent.click(q('[data-movie-shot-prepare]'));
  expect(sent.mock.calls.at(-1)![0].dials).toMatchObject([{ dial: 'dials/h3_aura.safetensors' }]);
});

// --- the guided way ---
const shownStep = () => document.querySelector('[data-movie-step-open][aria-expanded="true"]')?.getAttribute('data-movie-step-open');
const mainButton = () => q('[data-movie-main]') as HTMLButtonElement;
const guided = async (props: Record<string, unknown> = {}, provider = 'local') => {
  llmReply = answer; llmBase = 'http://127.0.0.1:11434'; generated = [];
  planMock([{ id: 'qwen.gguf', provider, name: 'qwen' }]);
  const onPrepare = vi.fn();
  render(<I18nProvider><MovieMaker root="/env" endpoint="http://backend" models={[h3] as any} onPrepare={onPrepare} {...props}/></I18nProvider>);
  return onPrepare;
};

it('asks first what to make, and then only for what that needs', async () => {
  await guided();
  expect(q('[data-movie-guide]').hidden).toBe(true);
  fireEvent.click(q('[data-movie-kind="song"]'));
  expect([q('[data-movie-kinds]').hidden, q('[data-movie-guide]').hidden, shownStep()]).toEqual([true, false, 'idea']);
  const open = () => [...document.querySelectorAll('[data-movie-need][data-state="need"]')].map(x => x.getAttribute('data-movie-need'));
  await waitFor(() => expect(q('[data-movie-need="planner"]').dataset.state).toBe('ok'));
  expect(open()).toEqual(['song', 'singer']);
  // The song's own controls come with the song; the music of other films does not belong here.
  expect([q('[data-movie-only="song"]').hidden, q('[data-movie-only="film"]').hidden]).toEqual([true, true]);
  // Another kind can still be chosen as long as there are no scenes.
  fireEvent.click(q('[data-movie-kind-change]'));
  fireEvent.click(q('[data-movie-kind="media"]'));
  expect(open()).toEqual(['media', 'story']);
  // The button of a missing point leads to its control.
  fireEvent.click(q('[data-movie-need-do="story"]'));
  expect(document.activeElement).toBe(q('[data-movie-story]'));
});

it('one press goes from the idea to the plan and waits there; the next one makes the film', async () => {
  const onPrepare = await guided();
  fireEvent.click(q('[data-movie-kind="film"]'));
  fireEvent.change(q('[data-movie-story]'), { target: { value: 'Anna runs.' } });
  fireEvent.change(q('[data-movie-wanted-seconds]'), { target: { value: '15' } });
  await waitFor(() => expect(mainButton().disabled).toBe(false));
  expect(mainButton().textContent).toBe('Make the plan');
  fireEvent.click(mainButton());
  expect([shownStep(), mainButton().dataset.movieMain]).toEqual(['plan', 'stop']);
  await waitFor(() => expect(q('[data-movie-note]')?.textContent).toContain('The plan is ready.'));
  expect([...document.querySelectorAll('[data-movie-scene-name]')].map(x => x.textContent)).toEqual(['Start', 'Catch']);
  expect([shownStep(), q('[data-movie-plan-apply]'), onPrepare.mock.calls.length]).toEqual(['plan', null, 0]);
  expect(q('[data-movie-step="idea"]').className).toContain('is-done');
  // A finished step opens again on request, and stays open while something is changed in it.
  fireEvent.click(q('[data-movie-step-open="idea"]'));
  expect(shownStep()).toBe('idea');
  fireEvent.change(q('[data-movie-story]'), { target: { value: 'Anna runs far.' } });
  expect(shownStep()).toBe('idea');
  expect([mainButton().dataset.movieMain, mainButton().textContent]).toEqual(['run', 'Make the movie']);
  fireEvent.click(mainButton());
  await waitFor(() => expect(onPrepare).toHaveBeenCalledTimes(1));
  expect(onPrepare.mock.calls[0][0]).toMatchObject({ strategy: 'seg-1', run: true });
});

it('without a stop at the plan, the same press goes on to the first scene', async () => {
  const running = vi.fn(), onPrepare = await guided({ onRunning: running });
  fireEvent.click(q('[data-movie-kind="film"]'));
  fireEvent.change(q('[data-movie-story]'), { target: { value: 'Anna runs.' } });
  fireEvent.click(q('[data-movie-plan-first]'));
  await waitFor(() => expect(mainButton().disabled).toBe(false));
  expect(mainButton().textContent).toBe('Make my film');
  fireEvent.click(mainButton());
  await waitFor(() => expect(onPrepare).toHaveBeenCalledTimes(1), { timeout: 4000 });
  expect(shownStep()).toBe('scenes');
  // The other wizards were held back all the way, also while the plan was being written.
  expect(running.mock.calls.map(([x]) => x)).toEqual([false, true]);
});

it('a plan that would replace scenes of yours is shown first', async () => {
  const onPrepare = await guided();
  fireEvent.click(q('[data-movie-kind="film"]'));
  fireEvent.change(q('[data-movie-story]'), { target: { value: 'Anna runs.' } });
  fireEvent.click(q('[data-movie-scene-add]')); fireEvent.click(q('[data-movie-scene-add]'));
  fireEvent.change(inScene('seg-1', '[data-movie-seg-prompt]'), { target: { value: 'My own scene' } });
  fireEvent.click(q('[data-movie-plan-first]') ?? document.body);
  await waitFor(() => expect(mainButton().disabled).toBe(false));
  fireEvent.click(mainButton());
  await waitFor(() => expect(mainButton().dataset.movieMain).toBe('apply'), { timeout: 4000 });
  expect(inScene('seg-1', '[data-movie-seg-prompt]')).toHaveProperty('value', 'My own scene');
  expect(onPrepare).not.toHaveBeenCalled();
  fireEvent.click(mainButton());
  expect(inScene('seg-1', '[data-movie-seg-prompt]')).toHaveProperty('value', 'Wide shot, Anna runs');
});

it('an unusable plan stops the run with the reason, and Stop ends it at once', async () => {
  await guided();
  fireEvent.click(q('[data-movie-kind="film"]'));
  fireEvent.change(q('[data-movie-story]'), { target: { value: 'Anna runs.' } });
  await waitFor(() => expect(mainButton().disabled).toBe(false));
  llmReply = 'no plan';
  fireEvent.click(mainButton());
  await waitFor(() => expect(q('[data-movie-plan-invalid]')).toBeTruthy());
  await waitFor(() => expect(q('[data-movie-error]')?.textContent).toContain('could not go on'));
  const asked = generated.length;
  await act(async () => { await new Promise(r => setTimeout(r, 50)); });
  expect(generated).toHaveLength(asked); // not tried in a loop
  expect(mainButton().dataset.movieMain).toBe('plan');
  // Pressed again with a planner that answers slowly: Stop, and nothing follows.
  let release = () => undefined as void;
  const previous = vi.mocked(invoke).getMockImplementation()!;
  llmReply = answer;
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === 'native_llm_generate') await new Promise<void>(r => { release = () => r(); });
    if (command === 'native_llm_cancel') return null;
    return previous(command, args);
  });
  fireEvent.click(mainButton());
  await waitFor(() => expect(mainButton().dataset.movieMain).toBe('stop'));
  await act(async () => { await new Promise(r => setTimeout(r, 20)); });
  fireEvent.click(mainButton());
  await act(async () => { release(); await new Promise(r => setTimeout(r, 50)); });
  expect(generated.length).toBeLessThanOrEqual(asked + 1);
  expect(document.querySelectorAll('[data-movie-scene-card]')).toHaveLength(0);
});

it('a plan in use can still be changed by an instruction', async () => {
  await guided();
  fireEvent.click(q('[data-movie-kind="film"]'));
  fireEvent.change(q('[data-movie-story]'), { target: { value: 'Anna runs.' } });
  fireEvent.change(q('[data-movie-wanted-seconds]'), { target: { value: '15' } });
  await waitFor(() => expect(mainButton().disabled).toBe(false));
  fireEvent.click(mainButton());
  await waitFor(() => expect(q('[data-movie-revise-used]')).toBeTruthy(), { timeout: 4000 });
  fireEvent.change(q('[data-movie-revise-text]'), { target: { value: 'A happier end' } });
  const before = generated.length;
  fireEvent.click(q('[data-movie-revise-go]'));
  await waitFor(() => expect(generated.length).toBeGreaterThan(before));
  expect(generated[before].request.prompt).toContain('A happier end');
  await waitFor(() => expect(q('[data-movie-outline]')).toBeTruthy());
  // The scenes in the movie are untouched until the changed plan is used.
  expect(document.querySelectorAll('[data-movie-scene-card]')).toHaveLength(2);
});

it('a failed scene is offered again, and one that is not liked is made on its own', async () => {
  let m = applyPlan(setBrief(newMovie('movie-again', 'Film'), { story: 's' }), { lore: 'L', segments: [{ title: 'A', prompt: 'a', seconds: 5, continuous: false, dialogue: [] }, { title: 'B', prompt: 'b', seconds: 4, continuous: false, dialogue: [] }] });
  m = { ...m, items: m.items.map(i => i.id === 'seg-1' ? { ...i, state: 'failed' as const } : i) };
  localStorage.setItem('deas.pref.wizards.movie.draft', JSON.stringify({ movie: m, dirty: true }));
  const onPrepare = await guided();
  expect([shownStep(), mainButton().textContent, q('[data-movie-bar-head]').textContent]).toEqual(['scenes', 'Try again', 'A scene could not be made.']);
  fireEvent.click(mainButton());
  await waitFor(() => expect(onPrepare).toHaveBeenCalledTimes(1));
  expect(onPrepare.mock.calls[0][0]).toMatchObject({ strategy: 'seg-1', run: true });
});

/** Three finished seamless scenes with their checkpoints on the backend; `change` alters the movie, `clips` the session listing. */
const chainFilm = async (change: (m: ReturnType<typeof newMovie>) => ReturnType<typeof newMovie>, clips = 3) => {
  let m = applyPlan(setBrief(newMovie('movie-chain', 'Film'), { story: 's' }), { lore: 'L', segments: ['A', 'B', 'C'].map((title, n) => ({ title, prompt: title, seconds: 5, continuous: n > 0, dialogue: [] })) });
  for (const n of [1, 2, 3]) m = completeItem(m, `seg-${n}`, { outputId: `/out/raw/s${n}.mp4`, seconds: 5, session: 'mm-movie-chain-c1' });
  localStorage.setItem('deas.pref.wizards.movie.draft', JSON.stringify({ movie: change(m), dirty: true }));
  llmReply = answer; planMock([{ id: 'q', provider: 'local', name: 'q' }]);
  const rest = vi.mocked(invoke).getMockImplementation()!;
  const size = movieSize('16:9', 'model', 'minimax-h3')!;
  const store = { clips };
  vi.mocked(invoke).mockImplementation(async (command, args) => command === 'native_h3_session'
    ? { latestId: null, clips: [1, 2, 3].slice(0, store.clips).map(n => ({ clipId: `c${n}`, parent: n > 1 ? `c${n - 1}` : null, frames: 124, completed: n, modeFamily: 'fl2va', ...size, export: { filename: `s${n}.mp4`, subfolder: 'raw', type: 'output' } })) }
    : rest(command, args));
  const onPrepare = vi.fn();
  render(<I18nProvider><MovieMaker root="/env" endpoint="http://backend" models={[h3] as any} onPrepare={onPrepare}/></I18nProvider>);
  await waitFor(() => expect(calls('native_h3_session')).toContainEqual({ baseUrl: 'http://backend', session: 'mm-movie-chain-c1' }));
  return { onPrepare, store };
};
const pinned = (h: any) => h.continuity.plan.steps.map((s: { clipId?: string }) => s.clipId ?? null);

it('Make the movie goes on with a chain at its first changed scene and says beforehand that the others stay', async () => {
  const { onPrepare } = await chainFilm(m => setRemake(m, 'seg-2', true));
  await waitFor(() => expect(q('[data-movie-run-preview]').textContent).toContain('1 finished scene(s) before it stay as they are'));
  fireEvent.click(mainButton());
  await waitFor(() => expect(onPrepare).toHaveBeenCalledTimes(1));
  expect(onPrepare.mock.calls[0][0]).toMatchObject({ run: true, continuity: { shotIds: ['seg-1', 'seg-2', 'seg-3'], plan: { session: 'mm-movie-chain-c1' } } });
  expect(pinned(onPrepare.mock.calls[0][0])).toEqual(['c1', null, null]);
  expect([stateOf('seg-1'), stateOf('seg-2')]).toEqual(['made', 'making …']);
});

it('without the checkpoint the whole chain is made again, as the preview says', async () => {
  const { onPrepare } = await chainFilm(m => setRemake(m, 'seg-2', true), 0);
  await waitFor(() => expect(q('[data-movie-run-preview]').textContent).toContain('2 finished scene(s) made again with it'));
  fireEvent.click(mainButton());
  await waitFor(() => expect(onPrepare).toHaveBeenCalledTimes(1));
  expect(pinned(onPrepare.mock.calls[0][0])).toEqual([null, null, null]);
});

it('a continued scene is made from the clip before it on its own button; its first scene still makes the whole chain', async () => {
  const { onPrepare, store } = await chainFilm(m => m);
  const make = (id: string) => inScene(id, '[data-movie-shot-make]');
  await waitFor(() => expect(make('seg-2').disabled).toBe(false));
  expect([make('seg-1').textContent, make('seg-2').textContent, make('seg-3').textContent]).toEqual(['Make the chain again now (3 shots)', 'Make from here (2 scene(s))', 'Make from here (1 scene(s))']);
  // The checkpoint went away after the button was drawn: nothing else is made in its place.
  store.clips = 1;
  fireEvent.click(make('seg-3'));
  await waitFor(() => expect(document.body.textContent).toContain('can no longer be continued'));
  expect(onPrepare).not.toHaveBeenCalled();
  store.clips = 3;
  fireEvent.click(make('seg-3'));
  await waitFor(() => expect(onPrepare).toHaveBeenCalledTimes(1));
  expect(pinned(onPrepare.mock.calls[0][0])).toEqual(['c1', 'c2', null]);
});

it('Try again on a failed continued scene goes on from the clip before it', async () => {
  const { onPrepare } = await chainFilm(m => failItem(m, 'seg-2'));
  expect(mainButton().textContent).toBe('Try again');
  fireEvent.click(mainButton());
  await waitFor(() => expect(onPrepare).toHaveBeenCalledTimes(1));
  expect(pinned(onPrepare.mock.calls[0][0])).toEqual(['c1', null, null]);
});

it('Try again makes the whole chain when the clip before the failed scene cannot be continued', async () => {
  const { onPrepare } = await chainFilm(m => failItem(m, 'seg-2'), 0);
  fireEvent.click(mainButton());
  await waitFor(() => expect(onPrepare).toHaveBeenCalledTimes(1));
  expect(pinned(onPrepare.mock.calls[0][0])).toEqual([null, null, null]);
});

it('the app search opens the way to a control behind the first question, in a closed step or folded away', async () => {
  await guided();
  Element.prototype.scrollIntoView = vi.fn();
  expect(q('[data-movie-guide]').hidden).toBe(true);
  expect(revealTarget('[data-movie-render-cfg]').state).toBe('revealed');
  expect([q('[data-movie-guide]').hidden, shownStep(), (q('[data-movie-customise]') as HTMLDetailsElement).open]).toEqual([false, 'idea', true]);
  revealTarget('[data-movie-plan-run]');
  expect([shownStep(), (q('[data-movie-by-hand]') as HTMLDetailsElement).open]).toEqual(['plan', true]);
});

it('saves by itself under a name of its own, and a saved movie can be taken off the list', async () => {
  const removed: string[] = [], previous = vi.mocked(invoke).getMockImplementation()!;
  vi.mocked(invoke).mockImplementation(async (command, args) => { if (command === 'native_movie_remove') { const id = (args as any).id; removed.push(id); delete stored[id]; return null; } return previous(command, args); });
  view();
  await act(async () => { await new Promise(r => setTimeout(r, 1700)); });
  expect(calls('native_movie_save')).toEqual([]); // an empty movie is not worth a file
  fireEvent.click(q('[data-movie-kind="film"]'));
  fireEvent.change(q('[data-movie-story]'), { target: { value: 'A woman walks through a rainy city at night and finds a camera.' } });
  expect(q('[data-movie-dirty]').textContent).toBe('Saving …');
  await waitFor(() => expect(q('[data-movie-kept]')?.textContent).toBe('Saved automatically'), { timeout: 3000 });
  expect(calls('native_movie_save')).toHaveLength(1);
  const [id] = Object.keys(stored);
  expect(JSON.parse(stored[id]).title).toBe('A woman walks through a rainy city at …');
  // The open movie is not offered for removal, another one is; the file goes only after a yes.
  await waitFor(() => expect(q(`[data-movie-saved-item="${id}"]`)).toBeTruthy());
  expect(q('[data-movie-remove]')).toBeNull();
  fireEvent.click(q('[data-movie-new]'));
  await waitFor(() => expect(q(`[data-movie-remove="${id}"]`)).toBeTruthy());
  const ask = vi.spyOn(window, 'confirm').mockReturnValueOnce(false).mockReturnValueOnce(true);
  fireEvent.click(q('[data-movie-remove]')); expect(removed).toEqual([]);
  fireEvent.click(q('[data-movie-remove]'));
  await waitFor(() => expect(q('[data-movie-none]')).toBeTruthy());
  expect(removed).toEqual([id]);
  ask.mockRestore();
});

it('begins with a fitting planner and video model, and remembers the ones chosen', async () => {
  const video = [{ ...h3, name: 'a_plain.safetensors', path: '/m/a_plain.safetensors' }, { ...h3, name: 'b_turbo.safetensors', path: '/m/b_turbo.safetensors' }];
  llmBase = 'http://127.0.0.1:11434';
  planMock([{ id: 'PromptForge-H3-4B.gguf', provider: 'local', name: 'writer' }, { id: 'big', provider: 'ollama', name: 'big' }, { id: 'other', provider: 'ollama', name: 'other' }]);
  const show = () => { cleanup(); localStorage.removeItem('deas.pref.wizards.movie.draft'); render(<I18nProvider><MovieMaker root="/env" models={video as any} onPrepare={vi.fn()}/></I18nProvider>); };
  const chosen = () => [(q('[data-movie-llm]') as HTMLSelectElement).value, (q('[data-movie-shot-model]') as HTMLSelectElement).value];
  show();
  await waitFor(() => expect(chosen()).toEqual(['ollama:big', 'b_turbo.safetensors']));
  fireEvent.change(q('[data-movie-llm]'), { target: { value: 'ollama:other' } });
  fireEvent.change(q('[data-movie-shot-model]'), { target: { value: 'a_plain.safetensors' } });
  show();
  await waitFor(() => expect(chosen()).toEqual(['ollama:other', 'a_plain.safetensors']));
});

it('asks once at the press about a planner on another machine, pictures included, and not again when told so', async () => {
  const pressed = async () => {
    cleanup(); localStorage.setItem('deas.pref.wizards.movie.draft', JSON.stringify({ dirty: false, movie: addMedia(setBrief(newMovie('movie-far', 'Far'), { story: 'Anna runs.' }), [{ path: '/in/anna.png', media: 'image' }]) }));
    const onPrepare = await guided({}, 'ollama'); llmBase = 'https://llm.example.org:8443';
    const previous = vi.mocked(invoke).getMockImplementation()!;
    vi.mocked(invoke).mockImplementation(async (command, args) => command === 'native_analysis_describe' ? { text: 'x', description: 'Anna', characters: [], suggested: [], unknown: [], doubtful: '', cast: [], stopped: false } : previous(command, args));
    await waitFor(() => expect(mainButton().disabled).toBe(false));
    fireEvent.click(mainButton());
    return onPrepare;
  };
  vi.stubGlobal('fetch', vi.fn(async () => ({ ok: true, blob: async () => new Blob(['x'], { type: 'image/png' }), arrayBuffer: async () => new ArrayBuffer(1) })));
  const confirm = vi.spyOn(window, 'confirm').mockReturnValue(false);
  await pressed();
  await waitFor(() => expect(q('[data-movie-remote]')).toBeTruthy());
  expect(q('[data-movie-remote]').textContent).toContain('1 picture(s) or clip frame(s) go to llm.example.org:8443');
  expect([calls('native_analysis_describe').length, generated.length]).toEqual([0, 0]);
  fireEvent.click(q('[data-movie-remote-trust]')); fireEvent.click(q('[data-movie-remote-send]'));
  await waitFor(() => expect(q('[data-movie-note]')?.textContent).toContain('The plan is ready.'), { timeout: 4000 });
  await pressed();
  await waitFor(() => expect(q('[data-movie-note]')?.textContent).toContain('The plan is ready.'), { timeout: 4000 });
  expect(q('[data-movie-remote]')).toBeNull();
  expect(confirm).not.toHaveBeenCalled();
  confirm.mockRestore(); vi.unstubAllGlobals();
});

it('says that FFmpeg is missing before anything is started, leads to where it is installed, and notices when it is there', async () => {
  await guided();
  const previous = vi.mocked(invoke).getMockImplementation()!; let there = false;
  vi.mocked(invoke).mockImplementation(async (command, args) => command === 'native_environment_info' ? { tools: [{ id: 'ffmpeg', source: there ? 'managed' : 'missing', missing: there ? [] : ['ffmpeg', 'ffprobe'], installable: true }] } : previous(command, args));
  cleanup(); render(<I18nProvider><MovieMaker root="/env" endpoint="http://backend" models={[h3] as any} onPrepare={vi.fn()}/></I18nProvider>);
  fireEvent.click(q('[data-movie-kind="film"]'));
  fireEvent.change(q('[data-movie-story]'), { target: { value: 'Anna runs.' } });
  await waitFor(() => expect(q('[data-movie-bar-head]').textContent).toBe('FFmpeg is missing; it cuts the song and joins the film.'));
  expect(mainButton().disabled).toBe(true);
  const opened: string[] = []; const hear = (e: Event) => opened.push((e as CustomEvent).detail);
  window.addEventListener('deas:show-parts', hear);
  fireEvent.click(q('[data-movie-need-do="ffmpeg"]'));
  window.removeEventListener('deas:show-parts', hear);
  expect(opened).toEqual(['ffmpeg']);
  there = true;
  await waitFor(() => expect(mainButton().disabled).toBe(false), { timeout: 7000 });
}, 10000);

it('LoRAs for the whole film reach every scene, and a scene can add its own or change one', async () => {
  localStorage.setItem('deas.pref.wizards.movie.draft', JSON.stringify({ dirty: false, movie: applyPlan(setBrief(newMovie('movie-lora', 'Film'), { story: 's' }), { lore: 'L', segments: [{ title: 'A', prompt: 'a', seconds: 5, continuous: false, dialogue: [] }, { title: 'B', prompt: 'b', seconds: 4, continuous: false, dialogue: [] }] }) }));
  const words = { ...loraA, triggerWords: ['neon noir', 'rainy city'] }, onPrepare = await guided({ models: [h3, words, loraB] });
  const film = (sel: string) => q(`[data-movie-loras] ${sel}`);
  fireEvent.change(film('[data-movie-lora-add]'), { target: { value: loraA.name } });
  fireEvent.change(film('[data-movie-lora-strength]'), { target: { value: '0.7' } });
  // The first known word is filled in, the alternatives are only shown.
  expect([(film('[data-movie-lora-trigger]') as HTMLInputElement).value, film('[data-movie-lora-words]').textContent]).toEqual(['neon noir', 'Other known words: rainy city']);
  expect(inScene('seg-1', '[data-movie-lora-from-movie]').textContent).toBe('From the whole film: style-a.safetensors (0.7)');
  fireEvent.change(inScene('seg-1', '[data-movie-lora-add]'), { target: { value: loraB.name } });
  fireEvent.click(inScene('seg-1', '[data-movie-shot-prepare]'));
  await waitFor(() => expect(onPrepare).toHaveBeenCalledTimes(1));
  expect(onPrepare.mock.calls[0][0].loras).toEqual([{ name: loraA.name, strength: 0.7 }, { name: loraB.name, strength: 1 }]);
  expect(onPrepare.mock.calls[0][0].positive).toBe('neon noir. a');
});
