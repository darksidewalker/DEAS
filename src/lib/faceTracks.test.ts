import { expect, test } from 'vitest';
import { facePreviewOf, faceSkip, type FacePreview } from './faceTracks';

const face = (shot: number, x: number) => ({ shot, first: 0, last: 24, seen: 25, height: 80, boxes: [[0, x, 10, x + 60, 90], [24, x, 10, x + 60, 90]] });
const sheet = { version: 1, fps: 24, frames: 96, width: 1152, height: 672, tile: 160, samples: 3, columns: 3, found: 3, shots: [[0, 48], [48, 96]], faces: [face(0, 100), face(0, 500), face(1, 300)] };
const read = (v: unknown) => facePreviewOf([['deas_face_tracks', JSON.stringify(v)]]);

test('a contact sheet gives its faces back, anything else is no preview', () => {
  expect(read(sheet)?.faces).toHaveLength(3);
  expect(facePreviewOf([['prompt', '{}']])).toBeNull();
  expect(facePreviewOf([['deas_face_tracks', '{']])).toBeNull();
  for (const bad of [{ ...sheet, version: 2 }, { ...sheet, fps: 0 }, { ...sheet, tile: 0 }, { ...sheet, shots: [[5, 5]] }, { ...sheet, faces: [face(2, 1)] },
    { ...sheet, faces: [{ ...face(0, 1), boxes: [] }] }, { ...sheet, faces: [{ ...face(0, 1), boxes: [[0, 1, 2, 3]] }] }]) expect(read(bad)).toBeNull();
});
test('left-out faces are sent by their boxes, and a shot without any face left as a whole', () => {
  const p = read(sheet) as FacePreview;
  expect(faceSkip(p, new Set())).toBeUndefined();
  expect(faceSkip(p, new Set([1]))).toEqual({ tracks: [p.faces[1].boxes] });
  expect(faceSkip(p, new Set([2]))).toEqual({ shots: [[48, 96]] });
  expect(faceSkip(p, new Set([0, 1]))).toEqual({ shots: [[0, 48]] });
  expect(faceSkip(p, new Set([0, 2]))).toEqual({ shots: [[48, 96]], tracks: [p.faces[0].boxes] });
});
