import { expect, test } from 'vitest';
import { respelled } from './split';

test('a job names a model exactly like the machine that runs it', () => {
  const local = [{ name: 'H3\\a.safetensors', size: 1 }, { name: 'b.safetensors', size: 2 }, { name: 'mine/c.safetensors', size: 3 }];
  expect(respelled(local, ['H3/a.safetensors', 'b.safetensors']).map(m => m.name)).toEqual(['H3/a.safetensors', 'b.safetensors', 'mine/c.safetensors']);
  expect(respelled(local, [])).toEqual(local);
});
