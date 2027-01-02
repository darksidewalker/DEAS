import { expect, it } from 'vitest';
import film from '../../tests/fixtures/movie-cast.json';
import { type MovieManifest, reviseItem } from './movieManifest';
import { dialogueRoom } from './movieStory';

const movie = film as unknown as MovieManifest;
const room = (seconds: number, lines: string[], patch: object = {}) => {
  const m = reviseItem(movie, 'seg-2', { seconds, dialogue: lines.map((line, n) => ({ id: `l${n}`, speaker: 'Clara', line })), ...patch });
  return dialogueRoom(m, m.items.find(i => i.id === 'seg-2')!, false);
};
it('names a scene that is much longer than its lines, as measured on real takes', () => {
  const lines = ['Are you cold?', 'Not as long as you keep talking.'];
  expect(room(6, lines)).toEqual({ spoken: 4, fits: 4.5 });
  expect(room(5, lines)).toBeUndefined(); expect(room(4.5, lines)).toBeUndefined();
  expect(room(6, ['The last ferry left an hour ago.', 'Then we wait for the morning.'])).toEqual({ spoken: 5, fits: 5.5 });
  expect(room(5.5, ['The last ferry left an hour ago.', 'Then we wait for the morning.'])).toBeUndefined();
  expect(room(6, ['你冷吗？只要你一直说话就不冷，我们等到早上吧。'])?.spoken).toBe(4);
});
it('says nothing about a silent scene or another model', () => {
  expect(room(10, [])).toBeUndefined(); expect(room(10, [' '])).toBeUndefined();
  expect(room(10, ['Hi.'], { model: 'ltx.safetensors', family: 'ltx-2' })).toBeUndefined();
});
