import test from 'node:test';
import assert from 'node:assert/strict';
import { refPrefill } from '../src/lib/h3Prompt.ts';

test('a saved movement is taken as movement only; other RefMods are written as before', () => {
  const plain = refPrefill([], [{ slot: 1, kinds: ['video'], description: 'a walk' }])!;
  assert.match(plain.retention_analysis, /visual structure\): weak_reference/);
  const motion = refPrefill([{ type: 'image', slot: 0 }, { type: 'video', slot: 0, mediaMode: 'video' }], [{ slot: 1, kinds: ['video'], description: 'Motion reference, dance.', motion: true }])!;
  // It is numbered after the timeline media, as native H3 does.
  assert.match(motion.subject_definitions, /<Video 2> is a motion reference \(RefMod 1\)\. Motion reference, dance\./);
  assert.match(motion.retention_analysis, /<Video 2>: attribute_transfer - only movement[^]*The look, clothes, hair, colours, light and background of <Video 2> are not used/);
  assert.match(motion.retention_analysis, /<Video 1> \(visual structure\): weak_reference/);
  // A motion role on a file with pictures changes nothing for the pictures.
  assert.deepEqual(refPrefill([], [{ slot: 1, kinds: ['image'], description: 'x', motion: true }]), refPrefill([], [{ slot: 1, kinds: ['image'], description: 'x' }]));
});
