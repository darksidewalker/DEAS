import type { ApiLink, ApiNode } from './execution';

/** Multi-pass sampling (native `jobs_multi_pass.rs`): the finished first generation is sampled again `passes - 1` times. */
export interface MultiPassBlock { readonly passes: number; readonly steps: number; readonly denoise: number; /** Exactly when the first pass has its own fixed schedule. */ readonly sigmas?: readonly number[] }
/** Remembered controls; `steps` 0 = the automatic count. */
export interface MultiPassPref { enabled: boolean; passes: number; steps: number; denoise: number }
export const maxPasses = 6;
export const defaultMultiPass: MultiPassPref = { enabled: false, passes: 2, steps: 0, denoise: 0.2 };
const between = (v: unknown, min: number, max: number, whole = false): v is number => typeof v === 'number' && Number.isFinite(v) && v >= min && v <= max && (!whole || Number.isInteger(v));
export const isMultiPassPref = (v: unknown): v is MultiPassPref => {
 const p = v as MultiPassPref;
 return !!p && typeof p === 'object' && typeof p.enabled === 'boolean' && between(p.passes, 2, maxPasses, true) && between(p.steps, 0, 150, true) && between(p.denoise, 0.05, 0.95);
};
/** Same step density as the first pass over the part that is sampled again; two at least, one step alone only blurs. */
export const autoSteps = (steps: number, denoise: number) => Math.min(150, Math.max(2, Math.round(steps * denoise)));
/** Steps left of a stored schedule at this denoise; never none of them, never all. */
export const tailSteps = (steps: number, denoise: number) => Math.min(Math.max(1, steps - 1), Math.max(1, Math.round(steps * denoise)));
export interface FirstPass { steps: number; /** The whole fixed schedule of the first pass. */ schedule?: readonly number[]; /** A family that samples its own stored schedule (HyperFlow). */ stored?: boolean }
/** The block a run sends for these controls. A fixed schedule decides the steps itself. */
export function multiPassBlock(p: MultiPassPref, first: FirstPass): MultiPassBlock {
 if (first.schedule) {
  const steps = tailSteps(first.schedule.length - 1, p.denoise);
  return { passes: p.passes, steps, denoise: p.denoise, sigmas: first.schedule.slice(-(steps + 1)) };
 }
 return { passes: p.passes, steps: first.stored ? tailSteps(first.steps, p.denoise) : p.steps || autoSteps(first.steps, p.denoise), denoise: p.denoise };
}
export function isMultiPassBlock(v: unknown, firstSigmas: boolean): v is MultiPassBlock {
 const m = v as MultiPassBlock;
 if (!m || typeof m !== 'object' || Array.isArray(m) || Object.keys(m).some(k => !['passes', 'steps', 'denoise', 'sigmas'].includes(k)) || Object.hasOwn(m, 'sigmas') !== firstSigmas) return false;
 const s = m.sigmas;
 return between(m.passes, 2, maxPasses, true) && between(m.steps, 1, 150, true) && between(m.denoise, 0.05, 0.95)
  && (s === undefined || Array.isArray(s) && s.length === m.steps + 1 && s.every((x, n) => between(x, 0, 1000) && (n === 0 || x < s[n - 1])) && s[s.length - 1] === 0);
}
/** Controls of a submitted block. */
export const fromMultiPass = (m: MultiPassBlock | undefined): MultiPassPref => m ? { enabled: true, passes: m.passes, steps: m.steps, denoise: m.denoise } : { ...defaultMultiPass };

const passSeed = (seed: number, n: number) => { const room = Number.MAX_SAFE_INTEGER - seed; return n <= room ? seed + n : n - room - 1; };
/** Image mirror of `follow_ups` + `keep_original`: samplers `MP2`…, the Original's own decode path `MO…`, savers `B7`/`7`. */
export function applyMultiPass(graph: Record<string, ApiNode>, m: MultiPassBlock | undefined, seed: number, prefix: string): void {
 if (!m) return;
 const first = graph['5'], custom = first.class_type === 'SamplerCustomAdvanced';
 let sigmas: ApiLink = ['MPZ', 0];
 if (custom) {
  if (m.sigmas) graph.MPZ = { ...graph.Z, inputs: { ...graph.Z.inputs, sigmas: m.sigmas.join(', ') } };
  else {
   const total = Math.floor(m.steps / m.denoise);
   graph.MPZ = { ...graph.Z, inputs: { ...graph.Z.inputs, steps: total } };
   graph.MPS = { class_type: 'SplitSigmas', inputs: { sigmas: ['MPZ', 0], step: total - m.steps } };
   sigmas = ['MPS', 1];
  }
 }
 let last: ApiLink = ['5', 0];
 for (let n = 2; n <= m.passes; n++) {
  const noise = passSeed(seed, n - 1);
  if (custom) graph[`MPN${n}`] = { class_type: 'RandomNoise', inputs: { noise_seed: noise } };
  graph[`MP${n}`] = { ...first, inputs: { ...first.inputs, latent_image: last, ...(custom ? { noise: [`MPN${n}`, 0] as ApiLink, sigmas } : { seed: noise, steps: m.steps, denoise: m.denoise }) } };
  last = [`MP${n}`, 0];
 }
 const path = ['6', 'IR', 'Y'].filter(id => graph[id]);
 const original = (node: ApiNode): ApiNode => ({ ...node, inputs: Object.fromEntries(Object.entries(node.inputs).map(([k, v]) => [k, Array.isArray(v) && path.includes(v[0]) ? [`MO${v[0]}`, v[1]] as ApiLink : v])) });
 for (const id of path) graph[`MO${id}`] = original(graph[id]);
 graph.B7 = original({ ...graph['7'], inputs: { ...graph['7'].inputs, filename_prefix: `${prefix}_original` } });
 graph['6'] = { ...graph['6'], inputs: { ...graph['6'].inputs, samples: last } };
}
