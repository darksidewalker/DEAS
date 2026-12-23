import test from 'node:test';
import assert from 'node:assert/strict';
import { postStreamable } from '../src/lib/videoIntent.ts';

// PLAN P-02d: the one TS mirror of `jobs_video_post.rs::post_streamable` (the Rust compile tests pin the native side).
test('postStreamable admits model upscale or RelayVSR with optional RIFE', () => {
  assert.equal(postStreamable({ upscaleModel: '2x.safetensors' }), true);
  assert.equal(postStreamable({ relayVsr: { scale: 2, model: 'r.safetensors', vae: 'f.safetensors' } }), true);
  assert.equal(postStreamable({ upscaleModel: '2x.safetensors', frameGeneration: { engine: 'rife', multiplier: 2, model: 'rife.safetensors' } }), true);
  assert.equal(postStreamable({ frameGeneration: { engine: 'rife', multiplier: 2, model: 'rife.safetensors' } }), true);
});

test('postStreamable refuses every whole-clip stage', () => {
  assert.equal(postStreamable({ upscaleModel: '2x.safetensors', rtx: { denoise: 'High' } }), false);
  assert.equal(postStreamable({ upscaleModel: '2x.safetensors', frameGeneration: { engine: 'rtx', multiplier: 2, mode: 'HIGH' } }), false);
  assert.equal(postStreamable({ upscaleModel: '2x.safetensors', loop: { backend: 'rtx', audio: 'crossfade' } }), false);
  assert.equal(postStreamable({ derope: { preset: 'balanced', inject: 0.48 } }), false);
});
