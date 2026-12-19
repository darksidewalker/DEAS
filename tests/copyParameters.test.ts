import test from 'node:test';
import assert from 'node:assert/strict';
import { composeParameters, savedParameters } from '../src/lib/copyParameters.ts';

test('savedParameters finds the parameters entry case-insensitively', () => {
 assert.equal(savedParameters([['prompt', 'x'], ['PARAMETERS', 'a cat\nSteps: 20, Sampler: euler']]), 'a cat\nSteps: 20, Sampler: euler');
});

test('savedParameters ignores parameters entries without a Steps line', () => {
 assert.equal(savedParameters([['parameters', 'a cat\nno steps here']]), null);
 assert.equal(savedParameters([['parameters', 'bad\nno steps'], ['parameters', 'good\nSteps: 5']]), 'good\nSteps: 5');
});

test('savedParameters is null when no parameters entry exists', () => {
 assert.equal(savedParameters([['prompt', 'x']]), null);
 assert.equal(savedParameters([]), null);
});

test('savedParameters returns the value verbatim except a trailing newline', () => {
 assert.equal(savedParameters([['parameters', 'a\nSteps: 1\n']]), 'a\nSteps: 1');
});

test('composeParameters composes the full A1111 example with LoRA and negative prompt', () => {
 assert.equal(composeParameters({
  positive: 'a cat',
  negative: 'blur',
  steps: 30,
  sampler: 'euler',
  scheduler: 'normal',
  cfg: 5,
  seed: 1,
  width: 1024,
  height: 1024,
  model: 'MiniMaxH3/h3_turbo.safetensors',
  loras: [{ name: 'loras/style.safetensors', strength: 0.7 }],
 }), 'a cat <lora:style:0.7>\nNegative prompt: blur\nSteps: 30, Sampler: euler, Schedule type: normal, CFG scale: 5, Seed: 1, Size: 1024x1024, Model: h3_turbo');
});

test('composeParameters omits the negative line when there is no negative prompt', () => {
 assert.equal(composeParameters({ positive: 'forest', steps: 20, sampler: 'euler' }), 'forest\nSteps: 20, Sampler: euler');
});

test('composeParameters omits the last line when no field is defined', () => {
 assert.equal(composeParameters({ positive: 'forest' }), 'forest');
});

test('composeParameters is null without a positive prompt', () => {
 assert.equal(composeParameters({}), null);
 assert.equal(composeParameters({ positive: '' }), null);
 assert.equal(composeParameters({ positive: undefined, steps: 1 }), null);
});

test('composeParameters quotes a model name containing a comma', () => {
 assert.equal(composeParameters({ positive: 'a cat', model: 'a, b.safetensors' }), 'a cat\nModel: "a, b"');
 assert.equal(composeParameters({ positive: 'a cat', model: 'a"b.safetensors' }), 'a cat\nModel: "a\\"b"');
});

test('composeParameters uses base names without directory or extension', () => {
 assert.equal(composeParameters({
  positive: 'a cat',
  model: 'C:\\m\\x.gguf',
  loras: [{ name: 'MiniMaxH3/h3_turbo.safetensors', strength: 1 }],
 }), 'a cat <lora:h3_turbo:1>\nModel: x');
});
