import families from '../families/builtin.json' with { type: 'json' };

/**
 * Grid wizard (PLAN UX-22 Grid Generator): renders the Cartesian product of override lines on top of a snapshot of
 * Generate's current draft. This module is pure data: parsing the SwarmUI-style value lists, expanding cells, ordering
 * them for execution and describing what each cell overrides. Generate applies a cell through its own Run path.
 */

export type GridMedia = 'image' | 'video';
export type GridKind = 'model' | 'lora' | 'preset' | 'steps' | 'cfg' | 'sampler' | 'scheduler' | 'seed' | 'size' | 'prompt' | 'negative' | 'wildcardSeed' | 'seconds' | 'denoise';
export const gridKinds: readonly GridKind[] = ['model', 'lora', 'preset', 'steps', 'cfg', 'sampler', 'scheduler', 'seed', 'size', 'prompt', 'negative', 'wildcardSeed', 'seconds', 'denoise'];
/** Kinds whose values are numbers and accept `a..b` / `a..b..step` ranges. */
const numeric = new Set<GridKind>(['steps', 'cfg', 'seed', 'wildcardSeed', 'seconds', 'denoise']);
export const GRID_MAX_LINES = 6;
export const GRID_MAX_VALUES = 100;
/** Grids above this need an explicit confirmation (owner decision); above the hard cap they cannot run. */
export const GRID_CONFIRM_CELLS = 64;
export const GRID_MAX_CELLS = 1024;
export const GRID_MAX_SEED = Number.MAX_SAFE_INTEGER;

export interface GridModel { name: string; path: string; family?: string | null }
export interface GridLora { name: string; strength: number }
/** A Generate preset: the overrides it stores (see lib/presetSettings). */
export interface GridPreset { name: string; settings: Record<string, unknown> }
/** Generate's current draft as the grid sees it: every cell starts from these values. */
export interface GridBase {
  pipeline: string;
  /** `null`: the pipeline has no grid support (music). */
  media: GridMedia | null;
  model: GridModel | null;
  /** Models Generate accepts for this pipeline (same rules as its own model picker). */
  models: GridModel[];
  positive: string; negative: string;
  seed: number; wildcardSeed: number;
  steps: number; cfg: number; sampler: string; scheduler: string;
  /** The rendered canvas. */ width: number; height: number;
  /** The draft's saved size when the savers cut it from the canvas (*1080p exact*). */ exactSize?: { width: number; height: number };
  seconds?: number; denoise?: number;
  loras: GridLora[];
  /** The backend's sampler/scheduler lists (empty while unknown). */
  samplers: string[]; schedulers: string[];
  /** Installed LoRA file names. */
  loraNames: string[];
  /** Why Generate cannot take a grid right now (empty when it can). */
  blocked?: string;
  /** Generate presets (the wizard reads them; Generate does not report them). */
  presets?: GridPreset[];
}
export interface GridLine { id: string; kind: GridKind; values: string; /** `prompt` / `negative`: the text each value replaces. */ find?: string }

/** One parsed value of a line. `error` is an i18n key (with `param`), `skip` a Swarm `SKIP:` placeholder. */
export interface GridValue { raw: string; label: string; skip: boolean; error?: string; param?: string; set: GridOverride }
/** What a value (or a whole cell) changes in Generate's draft. Unset fields keep the base value. */
export interface GridOverride {
  model?: GridModel; loras?: GridLora[]; preset?: GridPreset; steps?: number; cfg?: number; sampler?: string; scheduler?: string;
  seed?: number; width?: number; height?: number; positive?: [string, string][]; negative?: [string, string][];
  wildcardSeed?: number; seconds?: number; denoise?: number;
}
export interface GridAxis { line: GridLine; values: GridValue[]; error?: string }
export interface GridCell {
  /** Index into each axis' values, in line order. */
  coords: number[];
  key: string; labels: string[];
  skip: boolean; error?: string; param?: string;
  /** The hand-over for this cell: the model and every override, the prompts already replaced, the seed pinned. */
  handoff: GridCellHandoff;
}
export interface GridCellHandoff {
  model: GridModel; loras: GridLora[]; positive: string; negative: string; seed: number;
  /** Applied on the draft before the model and the other overrides: only the keys the preset stores. */
  preset?: GridPreset;
  steps?: number; cfg?: number; sampler?: string; scheduler?: string; width?: number; height?: number;
  /** The size is not on the model's grid: Generate renders the next larger canvas and saves exactly this. */ exact?: true;
  /** Pinned like the seed, so every cell expands the wildcards the same way unless a line varies it. */
  wildcardSeed: number; seconds?: number; denoise?: number;
}
export interface GridPlan { axes: GridAxis[]; cells: GridCell[]; runnable: number; skipped: number; invalid: number; error?: string }

type FamilyData = { id: string; multiple?: number; pipelines?: string[] };
const familyData = new Map((families as FamilyData[]).map(f => [f.id, f]));
/** The pixel multiple a family's canvas must keep (8 when the family does not say). */
export const familyMultiple = (family?: string | null) => (family && familyData.get(family)?.multiple) || 8;

/** Kinds a pipeline offers: seconds for video, denoise for picture edits. */
export function gridKindsFor(base: Pick<GridBase, 'media' | 'pipeline'>): GridKind[] {
  return gridKinds.filter(k => (k !== 'seconds' || base.media === 'video') && (k !== 'denoise' || base.pipeline === 'i2i'));
}

const short = (name: string) => (name.split(/[\\/]/).pop() ?? name).replace(/\.(safetensors|sft|ckpt|pt|pth|gguf)$/i, '');
const same = (a: string, b: string) => a === b || short(a).toLowerCase() === short(b).toLowerCase();

/** Swarm list syntax: `||` separates values when present (so values may contain commas), otherwise commas do. */
export function splitValues(text: string): string[] {
  const parts = text.includes('||') ? text.split('||') : text.split(',');
  return parts.map(p => p.trim()).filter(Boolean);
}

const RANGE = /^(-?\d+(?:\.\d+)?)\s*\.\.\s*(-?\d+(?:\.\d+)?)(?:\s*\.\.\s*(\d+(?:\.\d+)?))?$/;
/** `a..b` (step 1) or `a..b..step`, inclusive, ascending or descending; undefined when `text` is not a range. */
export function expandRange(text: string): number[] | undefined {
  const m = RANGE.exec(text); if (!m) return undefined;
  const a = Number(m[1]), b = Number(m[2]), step = m[3] === undefined ? 1 : Number(m[3]);
  if (!(step > 0)) return [];
  const decimals = Math.max(...[m[1], m[2], m[3] ?? ''].map(s => (s.split('.')[1] ?? '').length));
  const round = (x: number) => Number(x.toFixed(decimals));
  const out: number[] = [], dir = b >= a ? 1 : -1;
  for (let i = 0; out.length <= GRID_MAX_VALUES; i++) {
    const x = round(a + dir * i * step);
    if (dir > 0 ? x > b + 1e-9 : x < b - 1e-9) break;
    out.push(x);
  }
  return out;
}

const num = (s: string) => /^-?\d+(?:\.\d+)?$/.test(s) ? Number(s) : NaN;
const bad = (raw: string, label: string, skip: boolean, error: string, param?: string): GridValue => ({ raw, label, skip, error, ...(param !== undefined ? { param } : {}), set: {} });

function parseLoras(text: string, base: GridBase): { loras?: GridLora[]; error?: string; param?: string } {
  if (/^none$/i.test(text)) return { loras: [] };
  const loras: GridLora[] = [];
  for (const part of text.split('+').map(s => s.trim()).filter(Boolean)) {
    const at = part.lastIndexOf(':');
    const strengthText = at > 0 ? part.slice(at + 1).trim() : '';
    const strength = strengthText ? num(strengthText) : 1;
    const name = (at > 0 && strengthText && Number.isFinite(strength) ? part.slice(0, at) : part).trim();
    if (!Number.isFinite(strength) || strength < -10 || strength > 10) return { error: 'grid.value.loraStrength', param: part };
    const found = base.loraNames.find(n => same(n, name));
    if (!found) return { error: 'grid.value.lora', param: name };
    loras.push({ name: found, strength });
  }
  return { loras };
}

/** One value of a line, checked against what Generate offers. Range values are expanded by `parseLine`. */
function parseValue(kind: GridKind, raw: string, line: GridLine, base: GridBase): GridValue {
  const skip = /^SKIP:/i.test(raw);
  const text = skip ? raw.slice(5).trim() : raw;
  const label = kind === 'model' || kind === 'lora' ? text.split('+').map(p => short(p.trim())).join(' + ') : text;
  const ok = (set: GridOverride, shown = label): GridValue => ({ raw, label: shown, skip, set });
  if (!text) return bad(raw, label, skip, 'grid.value.empty');
  switch (kind) {
    case 'model': {
      const m = base.models.find(x => same(x.name, text));
      return m ? ok({ model: m }, short(m.name)) : bad(raw, label, skip, 'grid.value.model', text);
    }
    case 'lora': {
      const r = parseLoras(text, base);
      return r.loras ? ok({ loras: r.loras }, r.loras.length ? r.loras.map(l => `${short(l.name)}${l.strength !== 1 ? `:${l.strength}` : ''}`).join(' + ') : 'none') : bad(raw, label, skip, r.error!, r.param);
    }
    case 'preset': {
      const found = (base.presets ?? []).find(x => x.name === text) ?? (base.presets ?? []).find(x => x.name.toLowerCase() === text.toLowerCase());
      return found ? ok({ preset: found }, found.name) : bad(raw, label, skip, 'grid.value.preset', text);
    }
    case 'steps': { const n = num(text); return Number.isInteger(n) && n >= 1 && n <= 150 ? ok({ steps: n }) : bad(raw, label, skip, 'grid.value.steps'); }
    case 'cfg': { const n = num(text); return n >= 0 && n <= 30 ? ok({ cfg: n }) : bad(raw, label, skip, 'grid.value.cfg'); }
    case 'denoise': { const n = num(text); return n > 0 && n <= 1 ? ok({ denoise: n }) : bad(raw, label, skip, 'grid.value.denoise'); }
    case 'seconds': { const n = num(text); return n >= 0.5 && n <= 60 ? ok({ seconds: n }) : bad(raw, label, skip, 'grid.value.seconds'); }
    case 'seed': case 'wildcardSeed': {
      const n = num(text), max = kind === 'seed' ? GRID_MAX_SEED : 0xffffffff;
      return Number.isInteger(n) && n >= 0 && n <= max ? ok(kind === 'seed' ? { seed: n } : { wildcardSeed: n }) : bad(raw, label, skip, 'grid.value.seed');
    }
    case 'sampler': case 'scheduler': {
      const list = kind === 'sampler' ? base.samplers : base.schedulers;
      return !list.length || list.includes(text) ? ok(kind === 'sampler' ? { sampler: text } : { scheduler: text }) : bad(raw, label, skip, `grid.value.${kind}`, text);
    }
    case 'size': {
      const m = /^(\d+)\s*[x×*]\s*(\d+)$/i.exec(text);
      const w = m ? Number(m[1]) : 0, h = m ? Number(m[2]) : 0;
      return m && w >= 64 && h >= 64 && w <= 8192 && h <= 8192 ? ok({ width: w, height: h }, `${w}×${h}`) : bad(raw, label, skip, 'grid.value.size');
    }
    case 'prompt': case 'negative': {
      const find = line.find ?? '';
      return ok(kind === 'prompt' ? { positive: [[find, text]] } : { negative: [[find, text]] });
    }
  }
}

/** Parses one line into its values; a line error (missing find text, too many values) makes every cell invalid. */
export function parseLine(line: GridLine, base: GridBase): GridAxis {
  const values: GridValue[] = [];
  for (const raw of splitValues(line.values)) {
    const skip = /^SKIP:/i.test(raw), inner = skip ? raw.slice(5).trim() : raw;
    const range = numeric.has(line.kind) ? expandRange(inner) : undefined;
    if (range) { for (const n of range) values.push(parseValue(line.kind, `${skip ? 'SKIP:' : ''}${n}`, line, base)); }
    else values.push(parseValue(line.kind, raw, line, base));
  }
  const error = !values.length ? 'grid.line.empty'
    : values.length > GRID_MAX_VALUES ? 'grid.line.tooMany'
      : (line.kind === 'prompt' || line.kind === 'negative') && !(line.find ?? '').trim() ? 'grid.line.find'
        : (line.kind === 'prompt' || line.kind === 'negative') && !(line.kind === 'prompt' ? base.positive : base.negative).includes(line.find ?? '') ? 'grid.line.findMissing'
          : undefined;
  return { line, values: values.slice(0, GRID_MAX_VALUES), ...(error ? { error } : {}) };
}

const replaceAll = (text: string, pairs: [string, string][] | undefined) => (pairs ?? []).reduce((t, [find, by]) => find ? t.split(find).join(by) : t, text);

/** Base LoRAs with the cell's LoRAs on top: the same file takes the cell's strength, new ones are appended. A model of another family starts without the base LoRAs. */
function mergeLoras(base: GridLora[], add: GridLora[] | undefined): GridLora[] {
  const out = base.map(l => ({ ...l }));
  for (const l of add ?? []) { const i = out.findIndex(x => x.name === l.name); if (i >= 0) out[i] = { ...l }; else out.push({ ...l }); }
  return out;
}

/** Expands the lines into cells (first line fastest-varying = X, second = Y, the rest pages) and checks each cell. */
export function planGrid(base: GridBase, lines: GridLine[]): GridPlan {
  const axes = lines.slice(0, GRID_MAX_LINES).map(l => parseLine(l, base));
  const empty: GridPlan = { axes, cells: [], runnable: 0, skipped: 0, invalid: 0 };
  if (!base.model || !base.media) return { ...empty, error: base.media ? 'grid.noModel' : 'grid.noMedia' };
  if (!axes.length) return { ...empty, error: 'grid.noLines' };
  let total = 1; for (const a of axes) total *= Math.max(1, a.values.length);
  if (total > GRID_MAX_CELLS) return { ...empty, error: 'grid.tooManyCells' };
  const cells: GridCell[] = [];
  const counts = axes.map(a => Math.max(1, a.values.length));
  for (let index = 0; index < total; index++) {
    const coords: number[] = []; let rest = index;
    for (const c of counts) { coords.push(rest % c); rest = Math.floor(rest / c); }
    const picked = coords.map((c, i) => axes[i].values[c]).filter(Boolean);
    const set: GridOverride = {};
    let skip = false, error: string | undefined, param: string | undefined;
    for (let i = 0; i < axes.length; i++) if (axes[i].error && !error) error = axes[i].error;
    for (const v of picked) {
      if (v.skip) skip = true;
      if (v.error && !error) { error = v.error; param = v.param; }
      for (const [k, x] of Object.entries(v.set) as [keyof GridOverride, unknown][]) {
        if (k === 'positive' || k === 'negative' || k === 'loras') (set[k] as unknown[]) = [...((set[k] as unknown[] | undefined) ?? []), ...(x as unknown[])];
        else (set as Record<string, unknown>)[k] = x;
      }
    }
    const model = set.model ?? base.model;
    const otherFamily = !!set.model && (set.model.family ?? null) !== (base.model.family ?? null);
    const width = set.width, height = set.height, multiple = familyMultiple(model.family);
    const exact = width !== undefined && height !== undefined && (width % multiple !== 0 || height % multiple !== 0);
    if (!error && exact && (width % 2 || height % 2)) error = 'grid.value.even';
    const handoff: GridCellHandoff = {
      model, loras: mergeLoras(otherFamily ? [] : base.loras, set.loras),
      positive: replaceAll(base.positive, set.positive), negative: replaceAll(base.negative, set.negative),
      seed: set.seed ?? base.seed,
      ...(set.preset ? { preset: set.preset } : {}),
      ...(set.steps !== undefined ? { steps: set.steps } : {}), ...(set.cfg !== undefined ? { cfg: set.cfg } : {}),
      ...(set.sampler !== undefined ? { sampler: set.sampler } : {}), ...(set.scheduler !== undefined ? { scheduler: set.scheduler } : {}),
      ...(width !== undefined && height !== undefined ? { width, height, ...(exact ? { exact: true as const } : {}) } : {}),
      wildcardSeed: set.wildcardSeed ?? base.wildcardSeed,
      ...(set.seconds !== undefined ? { seconds: set.seconds } : {}), ...(set.denoise !== undefined ? { denoise: set.denoise } : {}),
    };
    cells.push({ coords, key: coords.join('-'), labels: picked.map(v => v.label), skip, ...(error ? { error } : {}), ...(param !== undefined ? { param } : {}), handoff });
  }
  const runnable = cells.filter(c => !c.skip && !c.error).length;
  return { axes, cells, runnable, skipped: cells.filter(c => c.skip).length, invalid: cells.filter(c => !c.skip && c.error).length };
}

/** Execution order: cells of one model together (in the model line's order) so each model loads once; coordinates never change. */
export function runOrder(plan: GridPlan): GridCell[] {
  const runnable = plan.cells.filter(c => !c.skip && !c.error);
  const modelAxis = plan.axes.findIndex(a => a.line.kind === 'model');
  if (modelAxis < 0) return runnable;
  return runnable.map((c, i) => ({ c, i })).sort((a, b) => a.c.coords[modelAxis] - b.c.coords[modelAxis] || a.i - b.i).map(x => x.c);
}

/** Starting lines for a fresh grid: the models of this pipeline on X, nothing else. */
export const newLine = (kind: GridKind, n: number, values = ''): GridLine => ({ id: `line-${n}`, kind, values });

/** File-name-safe stem for a grid's export folder. */
export const gridFolderName = (name: string) => (name.normalize('NFKD').replace(/[^\w.-]+/g, '-').replace(/^[-.]+|[-.]+$/g, '').slice(0, 60) || 'grid');

/**
 * What makes two renders of a cell the same: the pipeline, the draft values the grid knows and the cell's hand-over. A finished
 * cell of an earlier run is reused only when its signature is equal (and its file still exists). Draft parts the grid does not see
 * (input media, references, post-processing) are not part of it.
 */
export function cellSignature(base: GridBase, cell: GridCell): string {
  const { model, steps, cfg, sampler, scheduler, width, height, exactSize, seconds, denoise, pipeline, media } = base;
  return JSON.stringify({ v: 1, pipeline, media, base: { model: model?.path || model?.name, steps, cfg, sampler, scheduler, width, height, ...(exactSize ? { exactSize } : {}), seconds, denoise }, cell: cell.handoff });
}
