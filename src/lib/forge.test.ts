import { beforeEach, expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { forgeH3, readCast, type H3Reference } from './forge';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));

beforeEach(() => {
  vi.mocked(invoke).mockReset().mockImplementation(async (c, a) => c === 'native_input_upload' ? `deas-inputs/${String((a as { path: string }).path).split('/').pop()}` : { text: 'ok', simple_prompt: 'ok', warnings: [] });
});

const refs: H3Reference[] = [
  { kind: 'image', path: 'in.png', easy_role: 'character-1' },
  { kind: 'image', local: '/home/me/Downloads/four.png', easy_role: 'character-4', picture_kinds: ['character'], who: [4] },
  { kind: 'image', local: '/home/me/Downloads/four.png', easy_role: 'character-4' },
  { kind: 'video', role: 'motion' },
];
const sent = (route: string) => (vi.mocked(invoke).mock.calls.find(([c, a]) => c === 'native_forge' && (a as { route: string }).route === route)![1] as { body: { references: H3Reference[] } }).body;

it('a Cast read uploads pictures outside the backend folders once and sends their input names, never the local path', async () => {
  await readCast('http://127.0.0.1:8188', '/env', { model: 'm', mode: 'REF2VA', character: 4, references: refs, brief: '', shots: 'Auto', shot_briefs: [] });
  expect(vi.mocked(invoke).mock.calls.filter(([c]) => c === 'native_input_upload')).toEqual([['native_input_upload', { baseUrl: 'http://127.0.0.1:8188', path: '/home/me/Downloads/four.png' }]]);
  expect(sent('cast').references.map(r => r.path)).toEqual(['in.png', 'deas-inputs/four.png', 'deas-inputs/four.png', undefined]);
  expect(JSON.stringify(sent('cast'))).not.toContain('Downloads');
});

it('Write uploads the same way, and a failed upload stops the call before the node pack', async () => {
  await forgeH3('http://127.0.0.1:8188', '/env', { model: 'm', mode: 'REF2VA', brief: 'b', duration: 5, shots: 'Auto', detail: 5, creativity: '', references: refs, easy: true, see_pictures: true });
  expect(sent('h3').references[1]).toEqual({ kind: 'image', path: 'deas-inputs/four.png', easy_role: 'character-4', picture_kinds: ['character'], who: [4] });
  vi.mocked(invoke).mockReset().mockImplementation(async c => { if (c === 'native_input_upload') throw new Error('Reference file unreadable'); return {}; });
  await expect(readCast('http://127.0.0.1:8188', '/env', { model: 'm', mode: 'REF2VA', character: 4, references: refs, brief: '', shots: 'Auto', shot_briefs: [] })).rejects.toThrow('Reference file unreadable');
  expect(vi.mocked(invoke).mock.calls.some(([c]) => c === 'native_forge')).toBe(false);
});
