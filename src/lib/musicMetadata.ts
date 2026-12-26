import { parseMetadataJson, type ImageMetadata } from './imageMetadata.ts';
import { aceMusicProfile, defaultAceSettings, type AceStepFamily, type MusicIntentV1 } from './musicIntent.ts';

type Inputs = Record<string, unknown>;
interface GraphNode { class_type: string; inputs: Inputs }
const object = (v: unknown): v is Record<string, unknown> => !!v && typeof v === 'object' && !Array.isArray(v);
const isNode = (v: unknown): v is GraphNode => object(v) && typeof v.class_type === 'string' && object(v.inputs);
/** The graph held something this recipe cannot be made of: a wired value, a second sampler, another node in between. */
class NotMusic extends Error {}

/** The ACE-Step variant a file name tells, for a model that is not installed here. */
function aceFamilyOf(name: string, version: '1.0' | '1.5'): AceStepFamily {
  if (version === '1.0') return 'ace-step-1-0';
  const n = name.toLowerCase(), kind = /turbo/.test(n) ? 'turbo' : /sft/.test(n) ? 'sft' : 'base';
  return `ace-step-1-5-${/(^|[^a-z])xl([^a-z]|$)/.test(n) ? 'xl-' : ''}${kind}`;
}
/**
 * The music settings of a sound file, rebuilt from the ComfyUI graph saved in it (`jobs_music*.rs` in reverse); null when it holds none
 * that DEAS can make. `familyOf` names the family of an installed model: the graph alone does not tell ACE-Step's variants apart.
 * Audio enhancement runs after the graph and is not part of it.
 */
export function musicFromMetadata(entries: ImageMetadata, familyOf: (model: string) => string | null | undefined = () => undefined): MusicIntentV1 | null {
  const saved = entries.find(([key]) => key.toLowerCase() === 'prompt');
  if (!saved) return null;
  let graph: unknown;
  try { graph = parseMetadataJson(saved[1]); } catch { return null; }
  if (!object(graph)) return null;
  const nodes = graph;
  try { return read(Object.values(nodes).filter(isNode), nodes, familyOf); } catch (e) { if (e instanceof NotMusic) return null; throw e; }
}
function read(list: GraphNode[], graph: Record<string, unknown>, familyOf: (model: string) => string | null | undefined): MusicIntentV1 | null {
  const all = (kind: string) => list.filter(n => n.class_type === kind);
  const find = (kind: string): Inputs | undefined => { const found = all(kind); if (found.length > 1) throw new NotMusic(); return found[0]?.inputs; };
  const need = (kind: string): Inputs => { const x = find(kind); if (!x) throw new NotMusic(); return x; };
  const text = (i: Inputs, key: string) => { const v = i[key]; if (typeof v !== 'string') throw new NotMusic(); return v; };
  const num = (i: Inputs, key: string) => { const v = i[key]; if (typeof v !== 'number' || !Number.isFinite(v)) throw new NotMusic(); return v; };
  const node = (link: unknown): GraphNode => { const n = Array.isArray(link) && typeof link[0] === 'string' ? graph[link[0]] : undefined; if (!isNode(n)) throw new NotMusic(); return n; };

  const flash = find('TextEncodeAceMusicFlash'), ace15 = find('TextEncodeAceStepAudio1.5'), ace1 = find('TextEncodeAceStepAudio'), yue = find('YuE2GenerateMusic');
  if ([flash, ace15, ace1, yue].filter(Boolean).length !== 1) return null;
  const prefix = [...all('SaveAudioAdvanced'), ...all('SaveAudio')][0]?.inputs.filename_prefix;
  const shared = { recipeId: 'music-generation' as const, version: 1 as const, outputPrefix: typeof prefix === 'string' && prefix ? prefix : 'raw/audio/restored' };
  const sampler = need('KSampler');
  if (flash) return { ...shared, family: 'ace-music-flash', mode: 't2m', style: text(flash, 'caption'), lyrics: text(flash, 'lyrics'), seed: num(flash, 'seed'), maxDuration: num(flash, 'duration'), abc: !!find('AceMusicFlashGenerateABC'), checkpoint: text(need('CheckpointLoaderSimple'), 'ckpt_name') };

  const split = find('UNETLoader'), checkpoint = split ? text(split, 'unet_name') : text(need('CheckpointLoaderSimple'), 'ckpt_name');
  const sampling = { seed: num(sampler, 'seed'), steps: num(sampler, 'steps'), cfg: num(sampler, 'cfg'), sampler: text(sampler, 'sampler_name'), scheduler: text(sampler, 'scheduler') };
  if (yue) {
    const abc = find('YuE2GenerateABC'), cover = find('SheetSage2AudioToABC');
    const base = {
      ...shared, ...sampling, family: 'yue2' as const, checkpoint, style: text(yue, 'style'), lyrics: text(yue, 'lyrics'), maxDuration: num(yue, 'max_duration'),
      generation: { temperature: num(yue, 'temperature'), topP: num(yue, 'top_p'), topK: num(yue, 'top_k'), repetitionPenalty: num(yue, 'repetition_penalty'), cfgScale: num(yue, 'cfg_scale') },
      ...(split ? { diffusion: { textEncoder: text(need('CLIPLoader'), 'clip_name'), vae: text(need('VAELoader'), 'vae_name') } } : {}),
    };
    if (cover) return { ...base, mode: 'cover', planning: 'melody', sourceAudio: text(need('LoadAudio'), 'audio'), audioEncoder: text(need('AudioEncoderLoader'), 'audio_encoder_name') };
    if (!abc) return { ...base, mode: 't2m', planning: 'off' };
    const planning = text(yue, 'mode');
    if (planning !== 'full' && planning !== 'melody') return null;
    return { ...base, mode: 't2m', planning, abc: { maxTokens: num(abc, 'max_abc_tokens'), temperature: num(abc, 'temperature'), topP: num(abc, 'top_p'), topK: num(abc, 'top_k'), repetitionPenalty: num(abc, 'repetition_penalty'), penaltyWindow: num(abc, 'penalty_window') } };
  }
  const version = ace15 ? '1.5' as const : '1.0' as const, encode = (ace15 ?? ace1)!;
  const patch = need(version === '1.5' ? 'ModelSamplingAuraFlow' : 'ModelSamplingSD3'), latent = need(version === '1.5' ? 'EmptyAceStep1.5LatentAudio' : 'EmptyAceStepLatentAudio');
  // LoRAs sit between the model loader and the sampling patch, the first one next to the loader.
  const loras: { name: string; strength: number }[] = [];
  for (let at = node(patch.model); at.class_type === 'LoraLoaderModelOnly'; at = node(at.inputs.model)) {
    loras.unshift({ name: text(at.inputs, 'lora_name'), strength: num(at.inputs, 'strength_model') });
    if (loras.length > list.length) return null;
  }
  const installed = familyOf(checkpoint), family = aceMusicProfile(installed ?? undefined)?.version === version ? installed as AceStepFamily : aceFamilyOf(checkpoint, version);
  const codes = encode.generate_audio_codes;
  if (version === '1.5' && typeof codes !== 'boolean') return null;
  const clips = split ? need('DualCLIPLoader') : undefined;
  return {
    ...shared, ...sampling, family, mode: 't2m', planning: 'off', checkpoint, style: text(encode, 'tags'), lyrics: text(encode, 'lyrics'), maxDuration: num(latent, 'seconds'),
    ace: version === '1.0' ? { ...defaultAceSettings, shift: num(patch, 'shift'), lyricsStrength: num(encode, 'lyrics_strength') } : {
      ...defaultAceSettings, shift: num(patch, 'shift'), bpm: num(encode, 'bpm'), timeSignature: text(encode, 'timesignature') as '4', language: text(encode, 'language'), keyScale: text(encode, 'keyscale'),
      generateAudioCodes: codes as boolean, lmCfg: num(encode, 'cfg_scale'), temperature: num(encode, 'temperature'), topP: num(encode, 'top_p'), topK: num(encode, 'top_k'), minP: num(encode, 'min_p'),
    },
    ...(clips ? { diffusion: { textEncoder: text(clips, 'clip_name1'), textEncoder2: text(clips, 'clip_name2'), vae: text(need('VAELoader'), 'vae_name') } } : {}),
    ...(loras.length ? { loras } : {}),
  };
}
