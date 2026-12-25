import { describe, expect, it } from 'vitest';
import { imageIntent, musicIntent, videoIntent, type ImageSettings, type MusicSettingsSnapshot, type VideoSettings } from './workbenchIntents';
import { defaultVideoOutput } from '../../lib/videoIntent';
import { defaultPlan } from '../../lib/continuity';
import { defaultAbc, defaultAceSettings, defaultMusicGeneration, isAceMusicIntent } from '../../lib/musicIntent';
import { defaultLyingSigma } from '../../lib/lyingSigma';
import { defaultWildcard } from '../../lib/wildcard';
import { defaultVideo } from './workbenchPrefs';
import { families } from './workbenchFamilies';
import { defaultComponentOverrides } from '../../lib/modelComponents';
import type { MediaItem } from '../../lib/media';
import type { VideoRef, RefMod } from './ReferencesPanel';
import type { Size } from '../../lib/resolution';
import type { H3FaceRefineBlock } from '../../lib/sam3';
import type { AudioEnhanceIntent } from '../../lib/audioEnhance';
import type { JobIntent } from '../../lib/jobs';
import { historyRestore, type RestoreContext } from './history';

const item = (name: string, media: MediaItem['media']): MediaItem => ({ name, media, src: `asset://${name}`, path: `/in/${name}` });
const ref = (name: string, media: MediaItem['media'], over: Partial<VideoRef> = {}): VideoRef => ({ item: item(name, media), second: 0, strength: 1, mediaMode: 'video', ...over });

const image = (over: Partial<ImageSettings> = {}): ImageSettings => ({
  activeLoras: [],
  componentOverrides: { ...defaultComponentOverrides },
  checkpoint: 'ckpt.safetensors',
  seed: 42,
  steps: 20,
  cfg: 7,
  sampler: 'euler',
  scheduler: 'simple',
  pipeline: 't2i',
  textEncoder: 'enc.safetensors',
  vae: 'vae.safetensors',
  submittedPrompts: { positive: 'a cat', negative: 'blurry' },
  positive: 'a cat',
  negative: 'blurry',
  wildcard: { ...defaultWildcard },
  wildcardEnabled: false,
  variables: {},
  split: false,
  dualClip: false,
  textEncoder2: '',
  audioVae: '',
  outputSize: { width: 512, height: 512 },
  up: (size: Size) => size,
  upscaleModel: '',
  refineDenoise: 0.5,
  post: false,
  tiled: null,
  layers: [],
  inputImage: '',
  strength: 0.75,
  scaled: null,
  media: null,
  comfyName: (entry: MediaItem | null) => entry?.name ?? '',
  imageRefs: [],
  refVision: '',
  imageRefmods: [],
  h3Image: false,
  h3Director: false,
  h3Denoise: 0.5,
  denoisePinned: false,
  video: { ...defaultVideo },
  lyingSigma: { ...defaultLyingSigma },
  lyingSigmaActive: false,
  animaLoraRequested: false,
  mossSkip: '',
  dials: [],
  regions: [],
  ...over,
});

const music = (over: Partial<MusicSettingsSnapshot> = {}): MusicSettingsSnapshot => ({
  activeLoras: [],
  componentOverrides: { ...defaultComponentOverrides },
  checkpoint: 'music.safetensors',
  seed: 42,
  steps: 20,
  cfg: 7,
  sampler: 'euler',
  scheduler: 'simple',
  pipeline: 't2m',
  textEncoder: 'enc.safetensors',
  vae: 'vae.safetensors',
  textEncoder2: '',
  style: 'rock',
  lyrics: 'la la',
  planning: 'off',
  duration: { t2m: 60, cover: 120 },
  generation: { ...defaultMusicGeneration },
  abc: { ...defaultAbc },
  audioEncoder: 'audio-enc.safetensors',
  ...over,
});

const video = (over: Partial<VideoSettings> = {}): VideoSettings => ({
  activeLoras: [],
  componentOverrides: { ...defaultComponentOverrides },
  checkpoint: 'video.safetensors',
  seed: 42,
  steps: 20,
  cfg: 7,
  sampler: 'euler',
  scheduler: 'simple',
  pipeline: 't2v',
  textEncoder: 'enc.safetensors',
  vae: 'vae.safetensors',
  submittedPrompts: { positive: 'a wave', negative: 'blurry' },
  audioVae: 'audio-vae.safetensors',
  textProjection: '',
  spatialUpscaler: '',
  lowModel: 'wan-low.safetensors',
  outputSize: { width: 640, height: 360 },
  fps: 24,
  video: { ...defaultVideo },
  plan: defaultPlan(),
  h3Scaling: 'Fill and crop',
  frameVideo: false,
  firstFrame: null,
  lastFrame: null,
  media: null,
  videoSource: null,
  sourceAudio: false,
  sourceStrength: 1,
  keepSourceAudio: false,
  refs: [],
  refmods: [],
  streamDecode: false,
  dials: [],
  dialSpan: { seconds: 5, frames: 121, edges: [], basis: 'clip' },
  ...over,
});

const nameOf = (calls: { item: MediaItem; force?: boolean }[]) => (entry: MediaItem, force?: boolean): string => {
  calls.push({ item: entry, force });
  return entry.name;
};

const faceRefine: H3FaceRefineBlock = { samCheckpoint: 'sam.safetensors', prompt: 'face', threshold: 0.5, maxObjects: 4, detectInterval: 1, denoise: 0.5, cropFactor: 2, feather: 0.1 };
const audioEnhance: AudioEnhanceIntent = { mode: 'clean', profile: 'mix' };

describe('imageIntent', () => {
  it('plain t2i takes size, steps, cfg, seed and prompts from the snapshot and adds no optional keys', () => {
    const result = imageIntent(image({ outputSize: { width: 640, height: 480 }, steps: 12, cfg: 3.5, seed: 99 }), 'test', defaultVideoOutput);
    expect(result.width).toBe(640);
    expect(result.height).toBe(480);
    expect(result.steps).toBe(12);
    expect(result.cfg).toBe(3.5);
    expect(result.seed).toBe(99);
    expect(result.positivePrompt).toBe('a cat');
    expect(result.negativePrompt).toBe('blurry');
    expect('inputImage' in result).toBe(false);
    expect('refine' in result).toBe(false);
    expect('wildcard' in result).toBe(false);
    expect('wildcardSeed' in result).toBe(false);
    expect(Object.isFrozen(result)).toBe(true);
  });

  it('only run uses refineTail sigmas and steps, and upscaleOnly zeroes denoise with no sigmas', () => {
    const tail = [0.9, 0.5, 0.1, 0];
    const result = imageIntent(image({ refineTail: tail, refineDenoise: 0.42 }), 'test', defaultVideoOutput, { image: 'src.png', size: { width: 256, height: 256 } });
    expect(result.inputImage).toBe('src.png');
    expect(result.denoise).toBe(0.42);
    expect(result.sigmas).toEqual(tail);
    expect(result.steps).toBe(tail.length - 1);
    expect('latentUpscale' in result).toBe(false);

    const upscaleOnly = imageIntent(image({ refineTail: tail, refineDenoise: 0.42 }), 'test', defaultVideoOutput, { image: 'src.png', size: { width: 256, height: 256 }, upscaleOnly: true });
    expect(upscaleOnly.denoise).toBe(0);
    expect('sigmas' in upscaleOnly).toBe(false);
    expect('latentUpscale' in upscaleOnly).toBe(false);
  });

  it('keeps wildcardSeed 0 and omits it when undefined', () => {
    const seeded = imageIntent(image({ wildcardSeed: 0 }), 'test', defaultVideoOutput);
    expect('wildcardSeed' in seeded).toBe(true);
    expect((seeded as unknown as Record<string, unknown>).wildcardSeed).toBe(0);
    expect('wildcardSeed' in imageIntent(image(), 'test', defaultVideoOutput)).toBe(false);
  });

  it('keeps rtxStill on a plain row and drops it on a refine (post) row', () => {
    const rtxStill = { denoise: 'Medium' as const };
    expect(imageIntent(image({ rtxStill }), 'test', defaultVideoOutput).rtxPost).toEqual(rtxStill);
    expect('rtxPost' in imageIntent(image({ rtxStill, post: true }), 'test', defaultVideoOutput)).toBe(false);
  });
});

describe('musicIntent', () => {
  it('flash set selects ace-music-flash with its duration and abc flag', () => {
    const result = musicIntent(music({ flash: { duration: 30, abc: true } }), 'test', 7);
    expect(result.family).toBe('ace-music-flash');
    if (result.family === 'ace-music-flash') {
      expect(result.maxDuration).toBe(30);
      expect(result.abc).toBe(true);
      expect(result.seed).toBe(7);
    }
  });

  it('ace set uses the family id, ace settings, duration, and diffusion only when split', () => {
    const aceFamily = families.get('ace-step-1-5-base');
    if (!aceFamily) throw new Error('ace-step-1-5-base missing from families');
    const settings = { ...defaultAceSettings };
    const split = musicIntent(music({ family: aceFamily, ace: { settings, duration: 90, split: true } }), 'test', 7);
    expect(split.family).toBe('ace-step-1-5-base');
    if (isAceMusicIntent(split)) {
      expect(split.maxDuration).toBe(90);
      expect(split.ace).toEqual(settings);
      expect(split.ace).not.toBe(settings);
      expect(split.diffusion).toEqual({ textEncoder: 'enc.safetensors', textEncoder2: '', vae: 'vae.safetensors' });
    }
    const unsplit = musicIntent(music({ family: aceFamily, ace: { settings, duration: 90, split: false } }), 'test', 7);
    expect('diffusion' in unsplit).toBe(false);
  });

  it('neither flash nor ace falls back to yue2, with abc only for full planning', () => {
    const off = musicIntent(music({ planning: 'off' }), 'test', 7);
    expect(off.family).toBe('yue2');
    expect('abc' in off).toBe(false);
    const full = musicIntent(music({ planning: 'full' }), 'test', 7);
    expect(full.family).toBe('yue2');
    if (full.family === 'yue2' && full.planning === 'full') expect(full.abc).toEqual(defaultAbc);
  });

  it('cover pipeline carries sourceAudio and audioEncoder', () => {
    const result = musicIntent(music({ pipeline: 'cover' }), 'test', 7, 'song.mp3');
    expect(result.family).toBe('yue2');
    if (result.family === 'yue2' && result.mode === 'cover') {
      expect(result.sourceAudio).toBe('song.mp3');
      expect(result.audioEncoder).toBe('audio-enc.safetensors');
      expect(result.maxDuration).toBe(120);
    }
  });

  it('returned generation and abc are copies, not the snapshot objects', () => {
    const snapshot = music({ planning: 'full' });
    const result = musicIntent(snapshot, 'test', 7);
    if (result.family === 'yue2' && result.planning === 'full') {
      expect(result.generation).toEqual(snapshot.generation);
      expect(result.generation).not.toBe(snapshot.generation);
      expect(result.abc).toEqual(snapshot.abc);
      expect(result.abc).not.toBe(snapshot.abc);
    } else {
      throw new Error('expected yue2 full planning');
    }
  });
});

describe('videoIntent', () => {
  it.each([
    ['none', {}, 'T2VA', []],
    ['first only', { firstFrame: item('first.png', 'image') }, 'I2VA', [0]],
    ['last only', { lastFrame: item('last.png', 'image') }, 'L2VA', [1]],
    ['both', { firstFrame: item('first.png', 'image'), lastFrame: item('last.png', 'image') }, 'FL2VA', [0, 1]],
  ] as const)('H3 mode for %s frames', (_label, over, mode, slots) => {
    const calls: { item: MediaItem; force?: boolean }[] = [];
    const result = videoIntent(video(over), 'minimax-h3', 'test', defaultVideoOutput, nameOf(calls));
    expect(result.family).toBe('minimax-h3');
    if (result.family === 'minimax-h3') {
      expect(result.h3.mode).toBe(mode);
      expect(result.h3.references.map((r) => r.slot)).toEqual(slots);
    }
    expect(calls.every((c) => c.force === true)).toBe(true);
  });

  it('wan omits audioEnhance but keeps lowModel; H3 emits audioEnhance', () => {
    const wan = videoIntent(video({ audioEnhance }), 'wan', 'test', defaultVideoOutput, nameOf([]));
    expect('audioEnhance' in wan).toBe(false);
    if (wan.family === 'wan') expect(wan.wan.lowModel).toBe('wan-low.safetensors');

    const h3 = videoIntent(video({ audioEnhance }), 'minimax-h3', 'test', defaultVideoOutput, nameOf([]));
    expect(h3.audioEnhance).toEqual(audioEnhance);
  });

  it('latentUpscale only on minimax-h3, and ltxLatentModel gives ltx-2 scale 2', () => {
    const upscale = { model: 'up.safetensors', scale: 2, steps: 1, denoise: 0.2 };
    const h3 = videoIntent(video({ latentUpscale: upscale }), 'minimax-h3', 'test', defaultVideoOutput, nameOf([]));
    expect(h3.latentUpscale).toEqual(upscale);
    const wan = videoIntent(video({ latentUpscale: upscale }), 'wan', 'test', defaultVideoOutput, nameOf([]));
    expect('latentUpscale' in wan).toBe(false);

    const ltx = videoIntent(video({ ltxLatentModel: 'ltx-up.safetensors' }), 'ltx-2', 'test', defaultVideoOutput, nameOf([]));
    expect(ltx.latentUpscale).toEqual({ model: 'ltx-up.safetensors', scale: 2 });
    const plain = videoIntent(video(), 'ltx-2', 'test', defaultVideoOutput, nameOf([]));
    expect('latentUpscale' in plain).toBe(false);
  });

  it('LTX keeps the source sound only with a source clip, and a continuation has none', () => {
    const over = { keepSourceAudio: true, sourceStrength: 0.7 };
    const run = (extra: object, cont?: Parameters<typeof videoIntent>[5]) => {
      const result = videoIntent(video({ ...over, ...extra }), 'ltx-2', 'test', defaultVideoOutput, nameOf([]), cont);
      if (result.family !== 'ltx-2') throw new Error('expected ltx-2');
      return result.ltx;
    };
    const videoSource = item('clip.mp4', 'video');
    expect(run({ videoSource })).toMatchObject({ sourceStrength: 0.7, keepSourceAudio: true });
    expect(run({ videoSource, keepSourceAudio: false })).not.toHaveProperty('keepSourceAudio');
    expect(run({})).not.toHaveProperty('keepSourceAudio');
    const step = { index: 0, continuity: { session: 's', sourceId: 'clip_1', capture: true, action: '', outputMode: 'full' as const } };
    expect(run({ videoSource }, step)).not.toHaveProperty('keepSourceAudio');
  });

  it('faceRefine and streamDecode only when set', () => {
    const plain = videoIntent(video(), 'minimax-h3', 'test', defaultVideoOutput, nameOf([]));
    expect('faceRefine' in plain).toBe(false);
    expect('streamDecode' in plain).toBe(false);
    const set = videoIntent(video({ faceRefine, streamDecode: true }), 'minimax-h3', 'test', defaultVideoOutput, nameOf([]));
    expect(set.faceRefine).toEqual(faceRefine);
    expect(set.streamDecode).toBe(true);
  });

  it('ref2v H3 uses REF2VA, media in refs order, and refmods numbered from slot 1', () => {
    const refs = [ref('a.png', 'image'), ref('b.png', 'image')];
    const refmods: RefMod[] = [{ name: 'hero', strength: 0.8, description: ' main ' }];
    const result = videoIntent(video({ pipeline: 'ref2v', refs, refmods }), 'minimax-h3', 'test', defaultVideoOutput, nameOf([]));
    expect(result.family).toBe('minimax-h3');
    if (result.family === 'minimax-h3') {
      expect(result.h3.mode).toBe('REF2VA');
      expect(result.h3.media?.map((m) => m.file)).toEqual(['a.png', 'b.png']);
      expect(result.h3.media?.map((m) => m.slot)).toEqual([0, 1]);
      expect(result.h3.refmods).toEqual([{ slot: 1, name: 'hero', strength: 0.8, description: 'main' }]);
    }
  });

  it('does not mutate the snapshot', () => {
    const dropFunctions = (value: unknown): unknown => {
      if (Array.isArray(value)) return value.map(dropFunctions);
      if (value && typeof value === 'object') {
        return Object.fromEntries(Object.entries(value).filter(([, v]) => typeof v !== 'function').map(([k, v]) => [k, dropFunctions(v)]));
      }
      return value;
    };
    const snapshot = video({ firstFrame: item('first.png', 'image'), audioEnhance });
    const before = structuredClone(dropFunctions(snapshot));
    videoIntent(snapshot, 'minimax-h3', 'test', defaultVideoOutput, nameOf([]));
    expect(structuredClone(dropFunctions(snapshot))).toEqual(before);
  });
});

/**
 * UX-02: the Image / Video / Music pipelines and the media roles are presentation only. Every family of the family data is run through
 * every internal mode it declares: the whole intent is written out here, so nothing else may appear in it, and History reads the same
 * mode back from it (an intent carries no pipeline id).
 */
describe('every internal mode of every family', () => {
  const first = item('first.png', 'image'), last = item('last.png', 'image'), clip = item('clip.mp4', 'video');
  const context: RestoreContext = { endpoint: 'http://127.0.0.1:7801/', models: [], allow: { nodes: [], checkpoints: [], samplers: [], schedulers: [], images: [], loras: [], visionModels: [], attention: [], compile: [], textEncoders: [], vaes: [] } } as unknown as RestoreContext;
  const restored = (intent: JobIntent) => historyRestore({ id: 'h', clientId: 'c', promptId: 'p', origin: 'studio', appVersion: '0', admittedAt: 1, observedAt: 2, revision: 1, state: 'succeeded', intent, outputs: [], outputRoot: null, backendOrigin: 'http://127.0.0.1:7801', error: null }, context).pipeline;
  const { imageFormat: _format, imageCompression: _compression, ...output } = defaultVideoOutput;
  const common = { recipeId: 'video-generation', version: 1, positivePrompt: 'a wave', negativePrompt: 'blurry', model: 'video.safetensors', textEncoder: 'enc.safetensors', vae: 'vae.safetensors', seed: 42, width: 640, height: 360, steps: 20, cfg: 7, sampler: 'euler', scheduler: 'simple', outputPrefix: 'test', output };
  const h3 = { audioVae: 'audio-vae.safetensors', shiftVideo: defaultVideo.shiftVideo, shiftAudio: defaultVideo.shiftAudio }, scaling = { inputScaling: 'Fill and crop' };
  const ltx = { passes: defaultVideo.passes, audioVae: 'audio-vae.safetensors' };
  const wan = { lowModel: 'wan-low.safetensors', shiftHigh: defaultVideo.shiftHigh, shiftLow: defaultVideo.shiftLow, refinerStep: defaultVideo.refinerStep };
  /** What a mode adds: [mode, the media in their roles, the family's part of the intent, the mode History shows when it is another one]. */
  type Row = [Pipeline: VideoSettings['pipeline'], media: Partial<VideoSettings>, part: Record<string, unknown>, history?: string];
  const h3Rows: Row[] = [
    ['t2v', {}, { h3: { mode: 'T2VA', ...h3, references: [] } }],
    ['i2v', { firstFrame: first }, { h3: { mode: 'I2VA', ...h3, references: [{ slot: 0, image: 'first.png' }], ...scaling } }],
    ['i2v', { firstFrame: first, lastFrame: last }, { h3: { mode: 'FL2VA', ...h3, references: [{ slot: 0, image: 'first.png' }, { slot: 1, image: 'last.png' }], ...scaling } }],
    // Only a last frame runs inside text to video.
    ['t2v', { lastFrame: last }, { h3: { mode: 'L2VA', ...h3, references: [{ slot: 1, image: 'last.png' }], ...scaling } }],
    ['ref2v', { refs: [ref('a.png', 'image')] }, { h3: { mode: 'REF2VA', ...h3, references: [], media: [{ type: 'image', file: 'a.png', slot: 0 }], ...scaling } }],
    // H3 has no video to video of its own: the clip is a reference.
    ['v2v', { media: clip }, { h3: { mode: 'REF2VA', ...h3, references: [], media: [{ type: 'video', file: 'clip.mp4', slot: 0, mediaMode: 'video' }], ...scaling } }, 'ref2v'],
  ];
  const ltxRows = (ltx: Record<string, unknown>): Row[] => [
    ['t2v', {}, { ltx }],
    ['i2v', { firstFrame: first }, { firstFrame: 'first.png', ltx }],
    ['i2v', { firstFrame: first, lastFrame: last, frameVideo: true }, { firstFrame: 'first.png', lastFrame: 'last.png', ltx }],
    ['ref2v', { refs: [ref('a.png', 'image', { second: 1, strength: 0.6 })] }, { ltx: { ...ltx, keyframes: [{ image: 'a.png', frame: 24, strength: 0.6 }] } }],
    ['v2v', { videoSource: clip, sourceStrength: 0.4 }, { sourceVideo: 'clip.mp4', ltx: { ...ltx, sourceStrength: 0.4 } }],
  ];
  const wanRows: Row[] = [
    ['i2v', { firstFrame: first }, { firstFrame: 'first.png', wan }],
    ['i2v', { firstFrame: first, lastFrame: last, frameVideo: true }, { firstFrame: 'first.png', lastFrame: 'last.png', wan }],
  ];
  const rowsOf: Record<string, Row[]> = { 'minimax-h3': h3Rows, 'minimax-h3-hyperflow': h3Rows, // LTX 2.5's text encoder brings its projection along.
    'ltx-2': ltxRows({ ...ltx, textProjection: 'projection.safetensors' }), 'ltx-2.5': ltxRows(ltx), wan: wanRows };
  const all = [...families.values()];
  const videoFamilies = all.filter((f) => f.pipelines?.some((p) => ['t2v', 'i2v', 'v2v', 'ref2v'].includes(p)));
  const cases = videoFamilies.flatMap((f) => {
    const id = (f.video as { intentFamily?: string } | undefined)?.intentFamily ?? f.id;
    return (rowsOf[f.id] ?? []).filter(([p]) => f.pipelines!.includes(p)).map((row) => ({ family: f, id, row, name: `${f.id} ${row[0]}${Object.keys(row[1]).length ? ` with ${Object.keys(row[1]).join(', ')}` : ''}` }));
  });
  it('covers every video family and every mode it declares', () => {
    for (const f of videoFamilies) for (const p of f.pipelines!.filter((x) => x.endsWith('2v'))) expect(cases.some((c) => c.family.id === f.id && c.row[0] === p), `${f.id} ${p}`).toBe(true);
  });
  it.each(cases)('$name', ({ family, id, row: [pipeline, media, part, history] }) => {
    const build = () => videoIntent(video({ family, pipeline, textProjection: 'projection.safetensors', ...media }), id as never, 'test', defaultVideoOutput, (entry) => entry.name);
    const intent = build();
    expect(intent).toEqual({ ...common, family: id, frames: intent.frames, frameRate: 24, ...part });
    expect(JSON.stringify(build())).toBe(JSON.stringify(intent));
    expect(restored(intent)).toBe(history ?? pipeline);
  });
  it.each(all.filter((f) => f.pipelines?.includes('t2i') && f.pipelines.includes('i2i') && !f.condNode).map((f) => [f.id, f] as const))('%s: a picture to edit is what makes an image run an edit', (_id, family) => {
    const text = imageIntent(image({ family }), 'test', defaultVideoOutput), edit = imageIntent(image({ family, pipeline: 'i2i', inputImage: 'src.png' }), 'test', defaultVideoOutput);
    expect([text.inputImage, text.denoise, restored(text)]).toEqual([undefined, undefined, 't2i']);
    expect([edit.inputImage, edit.denoise, restored(edit)]).toEqual(['src.png', 0.75, 'i2i']);
    const { inputImage: _i, denoise: _d, ...rest } = edit;
    expect(rest).toEqual(text);
  });
  it.each([['t2m'], ['cover']] as const)('YuE2 %s', (pipeline) => {
    expect(restored(musicIntent(music({ pipeline }), 'test', 42, pipeline === 'cover' ? 'song.flac' : undefined))).toBe(pipeline);
  });
});
