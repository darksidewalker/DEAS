import { beforeEach, expect, test, vi } from 'vitest';

vi.mock('@tauri-apps/api/core', () => ({ convertFileSrc: (path: string) => `asset://${path}`, invoke: vi.fn(), isTauri: vi.fn(() => true) }));

import { rememberH3ReferenceDraft, restoreH3ReferenceDraft } from './h3ReferenceDrafts';
import type { VideoRef } from './ReferencesPanel';

beforeEach(() => localStorage.clear());

const clip = (extra: Partial<VideoRef>): VideoRef => ({ item: { name: 'spin.mp4', path: '/in/spin.mp4', src: '', media: 'video' }, second: 0, strength: 1, mediaMode: 'video', who: [2, 1], keep: 'the spin', ...extra });

test('a One motion clip keeps its Forge role and performers in the saved H3 reference draft', () => {
  rememberH3ReferenceDraft('k', { kind: 'video', mode: 'ref2v', source: null, last: null, sourceVideo: null, lastOnly: false, mods: [],
    refs: [clip({ videoRole: 'one_motion' }), clip({ videoRole: 'motion' }), clip({ videoRole: 'dance' as 'motion' })] });
  const draft = restoreH3ReferenceDraft('k');
  expect(draft?.kind).toBe('video');
  // Motion is the default and is not stored; an unknown role falls back to it.
  expect(draft?.kind === 'video' && draft.refs.map(r => [r.videoRole, r.who, r.keep])).toEqual([
    ['one_motion', [2, 1], 'the spin'], [undefined, [2, 1], 'the spin'], [undefined, [2, 1], 'the spin'],
  ]);
});
