import { webHost } from '../../lib/host';
import { useEffect, useRef, useState } from 'react';
import { convertFileSrc, invoke, isTauri } from '@tauri-apps/api/core';
import { useI18n } from '../../i18n/I18nProvider';
import { stopWorkbenchJob } from '../../lib/jobs';
import { clipFrame, openClip } from '../../lib/analysis';
import { GRID_CONFIRM_CELLS, GRID_MAX_LINES, cellSignature, gridFolderName, gridKindsFor, newLine, planGrid, runOrder, splitValues, type GridBase, type GridCell, type GridKind, type GridLine, type GridPlan, type GridPreset } from '../../lib/grid';
import { buildManifest, cellAt, cellFileName, compareAxes, compareCell, exportedManifest, gridCellWidth, gridHtml, gridImageLayout, gridPages, placeLabel, shareSafeManifest, videoJobs, type GridCellResult, type GridManifest, type GridVideo } from '../../lib/gridExport';
import { defaultVideoOptions, gridId, parseSavedGrid, type GridVideoOptions, type SavedGrid, type SavedGridEntry } from '../../lib/gridSaved';
import { ConfirmDialog } from '../../components/ConfirmDialog';
import type { WizardHandoff, WizardRun } from '../../lib/wizards';
import './grid.css';

export interface GridWizardProps {
  /** Generate's current draft: every cell starts from it. */
  base?: GridBase;
  onPrepare: (handoff: Omit<WizardHandoff, 'n'>) => void;
  outcome?: { n: number; error?: string; run?: WizardRun };
  /** Number of the last hand-over (App numbers them one after the other). */
  handoff?: number;
  onOpenGenerate?: () => void;
  /** Reports the running grid's progress line for the wizard list ('' when idle). */
  onWorking?: (text: string) => void;
  /** Why no hand-over may be sent right now ('' = free): Generate is running a Movie Maker chain or job. A running grid keeps going. */
  busyReason?: string;
}

type Phase = 'cells' | 'restore' | 'export' | 'done';
interface Running { plan: GridPlan; base: GridBase; order: GridCell[]; index: number; expect: number; phase: Phase; stopping: boolean; failed: boolean; name: string; createdAt: string }
const LISTED: GridKind[] = ['model', 'lora', 'preset', 'sampler', 'scheduler'];
const stamp = () => { const d = new Date(), p = (n: number) => String(n).padStart(2, '0'); return `grid-${d.getFullYear()}${p(d.getMonth() + 1)}${p(d.getDate())}-${p(d.getHours())}${p(d.getMinutes())}`; };
const short = (n: string) => (n.split(/[\\/]/).pop() ?? n).replace(/\.(safetensors|sft|ckpt|pt|pth|gguf)$/i, '');
const terminal = (s?: string) => s === 'succeeded' || s === 'failed' || s === 'cancelled' || s === 'unknown';

/** Loads a local file into an ImageBitmap through a blob, so the asset protocol never taints the canvas. */
async function bitmapOf(path: string): Promise<ImageBitmap> {
  const response = await fetch(convertFileSrc(path)); if (!response.ok) throw new Error(String(response.status));
  return createImageBitmap(await response.blob());
}
/** A video cell's picture in the grid image: its first frame, through Media Analysis' exact frame path. */
async function frameOf(path: string): Promise<ImageBitmap> {
  const clip = await openClip(path);
  return bitmapOf(await clipFrame(path, 0, Math.max(1, clip.count)));
}
const fit = (ctx: CanvasRenderingContext2D, text: string, width: number) => {
  if (ctx.measureText(text).width <= width) return text;
  let s = text; while (s.length > 1 && ctx.measureText(s + '…').width > width) s = s.slice(0, -1);
  return s + '…';
};

/** One labelled PNG per page: X values on top, Y values on the left, the page's other values in the title. */
async function gridPicture(m: GridManifest, page: number[], aspect: number, cellWidth: number, missing: string): Promise<Uint8Array> {
  const L = gridImageLayout(m, aspect, cellWidth);
  const canvas = document.createElement('canvas'); canvas.width = L.width; canvas.height = L.height;
  const ctx = canvas.getContext('2d'); if (!ctx) throw new Error('canvas');
  ctx.fillStyle = '#101116'; ctx.fillRect(0, 0, L.width, L.height);
  ctx.fillStyle = '#c9a45c'; ctx.font = '600 24px sans-serif'; ctx.textBaseline = 'middle';
  const pageText = page.map((v, i) => m.axes[i + 2]?.values[v]).filter(Boolean).join(' · ');
  ctx.fillText(fit(ctx, [m.name, pageText].filter(Boolean).join(' — '), L.width - 32), 16, L.title / 2);
  ctx.font = '16px sans-serif'; ctx.fillStyle = '#e6e6ea'; ctx.textAlign = 'center';
  for (let x = 0; x < L.columns; x++) ctx.fillText(fit(ctx, m.axes[0]?.values[x] ?? '', L.cell.width - 8), L.left + x * L.cell.width + L.cell.width / 2, L.title + 20);
  ctx.textAlign = 'right';
  for (let y = 0; y < L.rows; y++) ctx.fillText(fit(ctx, m.axes[1]?.values[y] ?? '', L.left - 16), L.left - 8, L.top + y * L.cell.height + L.cell.height / 2);
  ctx.textAlign = 'center';
  for (let y = 0; y < L.rows; y++) for (let x = 0; x < L.columns; x++) {
    const c = cellAt(m, x, y, page), left = L.left + x * L.cell.width, top = L.top + y * L.cell.height;
    let drawn = false;
    if (c?.state === 'done' && c.file) {
      try {
        const bmp = await (m.media === 'video' ? frameOf(c.file) : bitmapOf(c.file));
        const s = Math.min((L.cell.width - 4) / bmp.width, (L.cell.height - 4) / bmp.height), w = bmp.width * s, h = bmp.height * s;
        ctx.drawImage(bmp, left + (L.cell.width - w) / 2, top + (L.cell.height - h) / 2, w, h); bmp.close(); drawn = true;
      } catch { /* drawn below as missing */ }
    }
    if (!drawn) { ctx.fillStyle = '#6e7080'; ctx.fillText(fit(ctx, c ? c.state : missing, L.cell.width - 8), left + L.cell.width / 2, top + L.cell.height / 2); ctx.fillStyle = '#e6e6ea'; }
  }
  const blob = await new Promise<Blob | null>(done => canvas.toBlob(done, 'image/png')); if (!blob) throw new Error('canvas');
  return new Uint8Array(await bytesOf(blob));
}
const bytesOf = (blob: Blob): Promise<ArrayBuffer> => typeof blob.arrayBuffer === 'function' ? blob.arrayBuffer()
  : new Promise((done, fail) => { const r = new FileReader(); r.onload = () => done(r.result as ArrayBuffer); r.onerror = () => fail(r.error); r.readAsArrayBuffer(blob); });

/** Grid wizard: override lines on top of Generate's current draft, rendered cell by cell through Generate's own Run path. */
export function GridWizard({ base: reported, onPrepare, outcome, handoff, onOpenGenerate, onWorking, busyReason = '' }: GridWizardProps) {
  const { t } = useI18n();
  const native = isTauri();
  const [name, setName] = useState(stamp);
  const [lines, setLines] = useState<GridLine[]>(() => [newLine('model', 1)]);
  const next = useRef(2);
  const [confirmed, setConfirmed] = useState(false);
  const [keepGoing, setKeepGoing] = useState(true);
  const [video, setVideo] = useState<GridVideoOptions>(defaultVideoOptions);
  const [shareSafe, setShareSafe] = useState(false);
  const [run, setRun] = useState<Running | null>(null);
  const [results, setResults] = useState<Map<string, GridCellResult>>(new Map());
  // Finished cells of the last run or of a reopened saved grid: reused when their signature matches (Resume, Re-render selected).
  const [previous, setPrevious] = useState<GridCellResult[]>([]);
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [live, setLive] = useState<WizardRun>();
  const [page, setPage] = useState<number[]>([]);
  const [exported, setExported] = useState<{ folder?: string; error?: string; busy?: string; videos?: string }>({});
  const [error, setError] = useState('');
  const [wildBusy, setWildBusy] = useState('');
  const [presets, setPresets] = useState<GridPreset[]>([]);
  const [saved, setSaved] = useState<SavedGridEntry[]>([]);
  const [savedId, setSavedId] = useState('');
  const [savedNote, setSavedNote] = useState('');
  const [ask, setAsk] = useState<{ message: string; run: () => void } | null>(null);
  const [compareId, setCompareId] = useState('');
  const [compare, setCompare] = useState<SavedGrid['last'] | null>(null);
  const runRef = useRef(run); runRef.current = run;
  // Resume and Re-render first look for the finished files: a second click meanwhile is ignored, and the number of the last hand-over is read afterwards.
  const starting = useRef(false);
  const handoffRef = useRef(handoff); handoffRef.current = handoff;
  const createdAt = useRef(new Date().toISOString());
  // The record of the last run (or of the reopened saved grid), written into the saved grid on Save.
  const lastRun = useRef<SavedGrid['last']>(undefined);

  // Generate presets for the preset line, read the same way as the Presets dock.
  useEffect(() => { if (native) void invoke<GridPreset[]>('native_presets_read').then(p => setPresets(Array.isArray(p) ? p : []), () => setPresets([])); }, [native]);
  const listSaved = () => { if (native) void invoke<{ grids: SavedGridEntry[] }>('native_grid_list').then(l => setSaved(l?.grids ?? []), e => setError(String(e))); };
  useEffect(listSaved, [native]); // eslint-disable-line react-hooks/exhaustive-deps

  const base = reported ? { ...reported, presets } : undefined;
  const kinds = base ? gridKindsFor(base) : [];
  const busy = !!run && run.phase !== 'done';
  // While a grid runs, its frozen draft and plan are shown; afterwards the lines and Generate's draft are live again.
  const shownBase = (busy ? run?.base : undefined) ?? base;
  const plan = (busy ? run?.plan : undefined) ?? (base ? planGrid(base, lines) : null);
  const overCap = !!plan && plan.runnable > GRID_CONFIRM_CELLS;
  const blocked = !native ? t('wizards.run.native') : !base ? t('grid.waiting') : base.blocked ? t(base.blocked) : !base.media ? t('grid.noMedia') : !base.model ? t('grid.noModel') : '';
  const runBlocked = busyReason || blocked || (!plan || plan.error ? t(plan?.error ?? 'grid.noLines') : !plan.runnable ? t('grid.nothing') : overCap && !confirmed ? t('grid.confirmNeeded', { count: String(plan.runnable) }) : '');
  // Finished cells reusable for the current plan (same signature); their files are checked again when the run starts.
  const bySignature = new Map(previous.filter(c => c.state === 'done' && c.file && c.signature).map(c => [c.signature!, c]));
  // After a run, its results (failed ones too) are found by signature, so edited lines never show a result in the wrong place.
  const lastBySignature = new Map([...results.values()].filter(c => c.signature).map(c => [c.signature!, c]));
  const reusable = base && plan && !plan.error ? runOrder(plan).filter(c => bySignature.has(cellSignature(base, c))) : [];
  const runnableKeys = new Set(plan && !plan.error ? runOrder(plan).map(c => c.key) : []);
  const chosen = [...selected].filter(k => runnableKeys.has(k));

  const update = (id: string, patch: Partial<GridLine>) => setLines(ls => ls.map(l => l.id === id ? { ...l, ...patch } : l));
  const append = (id: string, value: string) => setLines(ls => ls.map(l => {
    if (l.id !== id) return l;
    const sep = l.values.includes('||') || value.includes(',') ? ' || ' : ', ';
    return { ...l, values: l.values.trim() ? `${l.values.trim()}${sep}${value}` : value };
  }));
  const move = (id: string, by: number) => setLines(ls => { const i = ls.findIndex(l => l.id === id), j = i + by; if (i < 0 || j < 0 || j >= ls.length) return ls; const out = [...ls]; [out[i], out[j]] = [out[j], out[i]]; return out; });
  const fillWildcard = async (line: GridLine) => {
    const token = /^__(.+)__$/.exec((line.find ?? '').trim())?.[1];
    if (!token) return;
    setWildBusy(line.id); setError('');
    try {
      const choices = await invoke<string[]>('native_wildcard_choices', { name: token, offset: 0 });
      if (!choices.length) setError(t('grid.wildcard.empty', { name: token }));
      else update(line.id, { values: choices.join(' || ') });
    } catch (e) { setError(e instanceof Error ? e.message : String(e)); }
    finally { setWildBusy(''); }
  };

  // ---- saved grids ----
  const snapshot = (id: string, last?: SavedGrid['last']): SavedGrid => ({ format: 'deas-grid-config', version: 1, id, name: name.trim().slice(0, 120) || stamp(), lines, keepGoing, video, shareSafe,
    createdAt: createdAt.current, updatedAt: new Date().toISOString(), ...(last ? { last } : {}) });
  const store = async (grid: SavedGrid) => { await invoke('native_grid_save', { grid: JSON.stringify(grid) }); setSavedId(grid.id); listSaved(); };
  const save = async (copy: boolean) => {
    setError(''); setSavedNote('');
    try {
      if (copy) createdAt.current = new Date().toISOString();
      await store(snapshot(copy || !savedId ? gridId() : savedId, lastRun.current));
      setSavedNote(t('grid.saved.done'));
    } catch (e) { setError(t('grid.saved.failed', { error: String(e) })); }
  };
  const load = async (id: string) => {
    setError(''); setSavedNote('');
    if (!id) { setSavedId(''); return; }
    try {
      const grid = parseSavedGrid(await invoke<string>('native_grid_open', { id }));
      if (!grid) { setError(t('grid.saved.unreadable')); return; }
      lastRun.current = grid.last;
      setSavedId(grid.id); setName(grid.name); setLines(grid.lines.length ? grid.lines : [newLine('model', 1)]); next.current = grid.lines.length + 2;
      setKeepGoing(grid.keepGoing); setVideo(grid.video); setShareSafe(grid.shareSafe); createdAt.current = grid.createdAt || new Date().toISOString();
      setPrevious(grid.last?.cells.filter(c => c.state === 'done') ?? []); setResults(new Map()); setSelected(new Set()); setExported(grid.last?.folder ? { folder: grid.last.folder } : {}); setRun(null);
      setSavedNote(t('grid.saved.loaded', { count: String(grid.last?.cells.filter(c => c.state === 'done').length ?? 0) }));
    } catch (e) { setError(t('grid.saved.failed', { error: String(e) })); }
  };
  const remove = () => {
    const entry = saved.find(g => g.id === savedId); if (!entry) return;
    setAsk({ message: t('grid.saved.deleteAsk', { name: entry.name }), run: () => void invoke('native_grid_delete', { id: entry.id }).then(() => { setSavedId(''); listSaved(); setSavedNote(t('grid.saved.deleted')); }, e => setError(String(e))) });
  };
  useEffect(() => {
    if (!compareId) { setCompare(null); return; }
    let alive = true;
    void invoke<string>('native_grid_open', { id: compareId }).then(text => { if (alive) setCompare(parseSavedGrid(text)?.last ?? null); }, e => { if (alive) { setCompare(null); setError(String(e)); } });
    return () => { alive = false; };
  }, [compareId]);

  // ---- running ----
  const send = (cell: GridCell, b: GridBase) => onPrepare({ wizard: 'grid', strategy: 'grid', pipeline: b.pipeline as WizardHandoff['pipeline'], source: 'grid',
    model: { name: cell.handoff.model.name, path: cell.handoff.model.path }, positive: cell.handoff.positive, grid: { cell: cell.handoff }, run: true });
  const restore = (r: Running) => {
    onPrepare({ wizard: 'grid', strategy: 'grid', pipeline: r.base.pipeline as WizardHandoff['pipeline'], source: 'grid', model: { name: r.base.model!.name, path: r.base.model!.path }, positive: r.base.positive, grid: { restore: true } });
    setRun({ ...r, expect: r.expect + 1, phase: 'restore' });
  };
  /** `all` renders every runnable cell; `resume` reuses finished matching cells; `selected` renders the selected cells and reuses the rest where it can. */
  const start = async (mode: 'all' | 'resume' | 'selected') => {
    if (!base || !plan || runBlocked || busy || starting.current) return;
    const order = runOrder(plan);
    const initial = new Map<string, GridCellResult>(plan.cells.map(c => [c.key, { key: c.key, coords: c.coords, labels: c.labels, state: c.skip ? 'skipped' : c.error ? 'invalid' : 'pending', ...(c.error ? { error: t(c.error, { value: c.param ?? '' }) } : {}) }]));
    let todo = order;
    if (mode !== 'all') {
      const wanted = mode === 'selected' ? new Set(chosen) : new Set<string>();
      const candidates = order.filter(c => !wanted.has(c.key) && bySignature.has(cellSignature(base, c)));
      const files = candidates.map(c => bySignature.get(cellSignature(base, c))!.file!);
      let present: boolean[] = files.map(() => false);
      starting.current = true;
      try { if (files.length) present = await invoke<boolean[]>('native_grid_check', { files }); } catch { /* treated as missing: those cells render again */ }
      finally { starting.current = false; }
      const kept = new Set<string>();
      candidates.forEach((c, i) => {
        if (!present[i]) return;
        const old = bySignature.get(cellSignature(base, c))!;
        initial.set(c.key, { ...old, key: c.key, coords: c.coords, labels: c.labels, reused: true });
        kept.add(c.key);
      });
      todo = mode === 'selected' ? order.filter(c => wanted.has(c.key)) : order.filter(c => !kept.has(c.key));
    }
    setResults(initial); setExported({}); setError(''); setLive(undefined); setPage(plan.axes.slice(2).map(() => 0)); setSelected(new Set());
    const r: Running = { plan, base, order: todo, index: 0, expect: (handoffRef.current ?? 0) + 1, phase: 'cells', stopping: false, failed: false, name: gridFolderName(name), createdAt: new Date().toISOString() };
    if (!todo.length) { setRun({ ...r, phase: 'export' }); return; }
    setRun(r); send(todo[0], base);
  };
  const stop = () => {
    const r = runRef.current; if (!r || r.phase !== 'cells') return;
    setRun({ ...r, stopping: true });
    const job = live?.job; if (job && (live?.state === 'queued' || live?.state === 'running')) void stopWorkbenchJob(job).catch(e => setError(e instanceof Error ? e.message : String(e)));
  };

  // Every hand-over's outcome: progress, the cell's result, then the next cell; the last one restores Generate's draft.
  useEffect(() => {
    const r = runRef.current;
    if (!r || !outcome || outcome.n !== r.expect) return;
    if (r.phase === 'restore') { setRun({ ...r, phase: 'export' }); return; }
    if (r.phase !== 'cells') return;
    const o = outcome.run, cell = r.order[r.index];
    if (o && !terminal(o.state)) { setLive(o); return; }
    if (!o && !outcome.error) return;
    const done = o?.state === 'succeeded' && !!o.picture;
    const result: GridCellResult = { key: cell.key, coords: cell.coords, labels: cell.labels, state: done ? 'done' : o?.state === 'cancelled' ? 'cancelled' : 'failed', signature: cellSignature(r.base, cell),
      ...(done ? { file: o!.picture!.path, ...(o!.picture!.ms ? { ms: o!.picture!.ms } : {}), ...(o!.picture!.settings ? { settings: o!.picture!.settings } : {}) } : { error: o?.error || outcome.error || t('wizards.run.failed') }) };
    setResults(m => new Map(m).set(cell.key, result)); setLive(undefined);
    const failed = !done, stopNow = r.stopping || o?.state === 'cancelled' || (failed && !keepGoing);
    const following = r.index + 1;
    if (stopNow || following >= r.order.length) { restore({ ...r, failed: r.failed || failed }); return; }
    setRun({ ...r, index: following, expect: r.expect + 1, failed: r.failed || failed }); send(r.order[following], r.base);
  }, [outcome]); // eslint-disable-line react-hooks/exhaustive-deps

  // After the restore: export whatever finished into one folder (owner decision: folder with HTML, grid pictures and cells).
  useEffect(() => {
    const r = run; if (!r || r.phase !== 'export') return;
    // Locked until the files and the saved grid are written: opening, saving or running another grid meanwhile would mix the two up.
    void exportGrid(r, results).catch(e => setExported({ error: t('grid.export.failed', { error: e instanceof Error ? e.message : String(e) }) }))
      .finally(() => setRun({ ...r, phase: 'done' }));
  }, [run?.phase]); // eslint-disable-line react-hooks/exhaustive-deps

  const viewerLabels = (r: Running): Record<string, string> => ({ xAxis: t('grid.axis.x'), yAxis: t('grid.axis.y'), none: t('grid.axis.none'), cellSize: t('grid.html.cellSize'), showLabels: t('grid.html.labels'), playPause: t('grid.html.play'), restart: t('grid.html.restart'), videos: t('grid.html.videos'), part: t('grid.html.part'),
    ...Object.fromEntries(['pending', 'running', 'done', 'failed', 'cancelled', 'skipped', 'invalid', 'missing'].map(s => [`state.${s}`, t(`grid.state.${s}`)])),
    ...Object.fromEntries(gridKindsFor({ media: r.base.media, pipeline: r.base.pipeline }).map(k => [`kind.${k}`, t(`grid.kind.${k}`)])),
    ...Object.fromEntries(['state', 'error', 'model', 'seed', 'steps', 'cfg', 'sampler', 'size', 'loras', 'frames', 'denoise', 'positive', 'negative', 'time', 'file'].map(f => [`field.${f}`, t(`grid.field.${f}`)])) });
  const exportGrid = async (r: Running, res: Map<string, GridCellResult>) => {
    const full = buildManifest(r.name, r.base, r.plan, res, r.createdAt);
    const files = full.cells.filter(c => c.state === 'done' && c.file).map(c => ({ source: c.file!, target: cellFileName(c.key, c.file!) }));
    setPrevious(full.cells.filter(c => c.state === 'done' && c.file && c.signature));
    if (!files.length) { setExported({ error: t('grid.export.nothing') }); await remember(full); return; }
    setExported({ busy: t('grid.export.busy') });
    let folder = '';
    try {
      const pages = gridPages(full).slice(0, 64);
      const aspect = r.base.width / Math.max(1, r.base.height), cellWidth = gridCellWidth(full, aspect);
      const pictures: { target: string; bytes: number[] }[] = [];
      for (const [i, p] of pages.entries()) pictures.push({ target: `grid-${i + 1}.png`, bytes: Array.from(await gridPicture(full, p, aspect, cellWidth, t('grid.state.missing'))) });
      folder = await invoke<string>('native_grid_export', { request: { name: r.name, files, texts: [], pictures, clean: shareSafe } });
    } catch (e) { setExported({ error: t('grid.export.failed', { error: e instanceof Error ? e.message : String(e) }) }); await remember(full); return; }
    // Comparison videos (video grids): stitched from the copied cells, one job after the other; a failed video does not stop the export.
    const videos: GridVideo[] = [];
    let videoErrors = 0;
    const out = exportedManifest(full);
    if (r.base.media === 'video' && video.enabled) {
      const jobs = videoJobs(out);
      for (const [i, job] of jobs.entries()) {
        setExported({ folder, busy: t('grid.export.video', { index: String(i + 1), total: String(jobs.length) }) });
        const audio = video.audio === 'none' ? -1 : job.places.findIndex(p => video.audio !== 'none' && p.x === video.audio.x && p.y === video.audio.y);
        try {
          const made = await invoke<{ path: string; encoder: string }>('native_grid_video', { request: { folder, output: job.output, columns: job.columns, rows: job.rows,
            cells: job.cells.map((c, k) => c?.file ? { file: c.file, label: placeLabel(out, job.places[k].x, job.places[k].y) } : null),
            emptyLabels: job.places.map(p => `${placeLabel(out, p.x, p.y)} — ${t(`grid.state.${cellAt(out, p.x, p.y, job.page)?.state ?? 'missing'}`)}`),
            audio: audio >= 0 ? audio : null } });
          videos.push({ file: job.output, page: job.page, part: job.part, columns: job.columns, rows: job.rows, cells: job.cells.map(c => c?.key ?? ''), encoder: made.encoder });
        } catch { videoErrors++; }
      }
    }
    const final = { ...(shareSafe ? shareSafeManifest(out) : out), ...(videos.length ? { videos } : {}) };
    try {
      await invoke('native_grid_finish', { request: { folder, texts: [{ target: 'index.html', content: gridHtml(final, viewerLabels(r)) }, { target: 'grid.json', content: JSON.stringify(final, null, 1) }] } });
      setExported({ folder, ...(videos.length || videoErrors ? { videos: t(videoErrors ? 'grid.export.videoFailed' : 'grid.export.videoDone', { count: String(videos.length), failed: String(videoErrors) }) } : {}) });
    } catch (e) { setExported({ folder, error: t('grid.export.failed', { error: e instanceof Error ? e.message : String(e) }) }); }
    // The saved grid remembers the exported copies (they outlive job folders), so a later Resume can reuse them.
    const sep = folder.includes('\\') ? '\\' : '/';
    await remember({ ...full, cells: full.cells.map(c => c.state === 'done' && c.file ? { ...c, file: folder + sep + cellFileName(c.key, c.file).replace('/', sep) } : c) }, folder);
  };
  const remember = async (m: GridManifest, folder?: string) => {
    lastRun.current = { ...m, ...(folder ? { folder } : {}) };
    setPrevious(m.cells.filter(c => c.state === 'done' && c.file && c.signature));
    if (!savedId) return;
    try { await store(snapshot(savedId, lastRun.current)); setSavedNote(t('grid.saved.updated')); }
    catch (e) { setError(t('grid.saved.failed', { error: String(e) })); }
  };

  const doneCount = [...results.values()].filter(c => c.state === 'done').length;
  const position = run && run.phase === 'cells' ? t('grid.progress', { index: String(run.index + 1), total: String(run.order.length), labels: run.order[run.index]?.labels.join(' · ') ?? '' }) : '';
  useEffect(() => { onWorking?.(busy ? position || t('grid.finishing') : ''); }, [busy, position]); // eslint-disable-line react-hooks/exhaustive-deps

  const axisRole = (i: number) => i === 0 ? t('grid.axis.x') : i === 1 ? t('grid.axis.y') : t('grid.axis.page', { n: String(i - 1) });
  const listed = (kind: GridKind) => !shownBase ? [] : kind === 'model' ? shownBase.models.map(m => m.name) : kind === 'lora' ? shownBase.loraNames : kind === 'sampler' ? shownBase.samplers : kind === 'scheduler' ? shownBase.schedulers : kind === 'preset' ? presets.map(p => p.name) : [];
  const view = plan;
  const viewPage = view ? view.axes.slice(2).map((_, i) => page[i] ?? 0) : [];
  const columns = view?.axes[0]?.values.length ?? 0, rows = Math.max(1, view?.axes[1]?.values.length ?? 1);
  // Shown cells: this run's results, else the finished cells a Resume would reuse.
  const shownResult = (c: GridCell | undefined): GridCellResult | undefined => {
    if (!c) return undefined;
    if (busy) return results.get(c.key);
    if (!base) return undefined;
    const signature = cellSignature(base, c);
    const r = lastBySignature.get(signature); if (r) return { ...r, key: c.key, coords: c.coords, labels: c.labels };
    const old = bySignature.get(signature);
    return old ? { ...old, key: c.key, coords: c.coords, labels: c.labels, reused: true } : undefined;
  };
  const viewManifest = view && shownBase && !view.error ? buildManifest(name, shownBase, view, new Map(view.cells.map(c => [c.key, shownResult(c)!]).filter(([, r]) => r) as [string, GridCellResult][]), '') : null;
  const comparison = compare && viewManifest ? compareAxes(viewManifest, compare) : null;
  const audioPlaces = view && !view.error && shownBase?.media === 'video' ? view.axes[0].values.flatMap((xv, x) => (view.axes[1]?.values ?? [{ label: '' }]).map((yv, y) => ({ x, y, label: [xv.label, yv.label].filter(Boolean).join(' · ') }))).slice(0, 64) : [];
  const mediaOf = (c: GridCellResult | undefined, media?: string | null) => c?.state === 'done' && c.file ? (media === 'video' ? <video src={convertFileSrc(c.file)} muted loop autoPlay playsInline/> : <img src={convertFileSrc(c.file)} alt={c.labels.join(' · ')}/>) : null;
  const table = (cellOf: (key: string, coords: number[]) => GridCellResult | undefined, media: string | null | undefined, selectable: boolean, mark: string) => view && columns > 0 && <div className="grid-results" style={{ gridTemplateColumns: `auto repeat(${columns}, minmax(96px, 1fr))` }} data-grid-results={mark}>
    <span/>{view.axes[0].values.map((v, x) => <span key={x} className="grid-results-head">{v.label}</span>)}
    {Array.from({ length: rows }, (_, y) => [<span key={`y${y}`} className="grid-results-head grid-results-y">{view.axes[1]?.values[y]?.label ?? ''}</span>,
      ...Array.from({ length: columns }, (_, x) => {
        const coords = [x, y, ...viewPage].slice(0, view.axes.length), key = coords.join('-'), c = cellOf(key, coords);
        const current = selectable && run?.phase === 'cells' && run.order[run.index]?.key === key;
        const pick = selectable && !busy && runnableKeys.has(key);
        const content = mediaOf(c, media) ?? <span className="forge-note">{t(`grid.state.${current ? 'running' : c?.state ?? (mark === 'compare' ? 'missing' : 'pending')}`)}</span>;
        return pick
          ? <button type="button" key={key} className={`grid-result${selected.has(key) ? ' is-selected' : ''}`} data-grid-cell={key} data-grid-cell-state={c?.state ?? 'pending'} aria-pressed={selected.has(key)} title={[c?.labels.join(' · '), c?.reused ? t('grid.reused') : '', c?.error].filter(Boolean).join(' — ') || t('grid.select')}
              onClick={() => setSelected(s => { const n = new Set(s); if (n.has(key)) n.delete(key); else n.add(key); return n; })}>{content}</button>
          : <div key={key} className={`grid-result${current ? ' is-current' : ''}`} data-grid-cell={mark === 'compare' ? `compare-${key}` : key} data-grid-cell-state={c?.state ?? 'pending'} title={c?.error ?? c?.labels.join(' · ')}>{content}</div>;
      })])}
  </div>;

  return <div className="forge-card wizards-form grid-wizard" data-grid-wizard>
    <div className="forge-card-head"><h3 className="forge-card-title">{t('grid.name')}</h3></div>
    <p className="forge-note">{t('grid.intro')}</p>
    <div className="wizards-row grid-saved" data-grid-saved>
      <label className="forge-field"><span>{t('grid.saved.title')}</span>
        <select data-grid-saved-pick value={savedId} disabled={busy || !native} onChange={e => void load(e.target.value)}>
          <option value="">{t('grid.saved.none')}</option>{saved.map(g => <option key={g.id} value={g.id}>{g.cells ? t('grid.saved.entry', { name: g.name, done: String(g.done), cells: String(g.cells) }) : g.name}</option>)}
        </select></label>
      <button type="button" className="forge-ghost" data-grid-save disabled={busy || !native} onClick={() => void save(false)}>{t(savedId ? 'grid.saved.save' : 'grid.saved.saveNew')}</button>
      <button type="button" className="forge-ghost" data-grid-save-copy disabled={busy || !native || !savedId} onClick={() => void save(true)}>{t('grid.saved.copy')}</button>
      <button type="button" className="forge-ghost" data-grid-delete disabled={busy || !native || !savedId} onClick={remove}>{t('grid.saved.delete')}</button>
      {savedNote && <span className="forge-note" role="status" data-grid-saved-note>{savedNote}</span>}
    </div>
    <div className="wizards-step grid-base" data-grid-base>
      <span className="forge-note">{t('grid.base.title')}</span>
      {shownBase?.model ? <p className="forge-note grid-base-line" data-grid-base-line>{[short(shownBase.model.name), t(`grid.pipeline.${shownBase.pipeline}`), `${shownBase.width}×${shownBase.height}`,
        t('grid.base.sampling', { steps: String(shownBase.steps), cfg: String(shownBase.cfg), sampler: shownBase.sampler, scheduler: shownBase.scheduler }), t('wizards.run.seed', { seed: String(shownBase.seed) }),
        shownBase.loras.length ? t('grid.base.loras', { names: shownBase.loras.map(l => `${short(l.name)} ${l.strength}`).join(', ') }) : ''].filter(Boolean).join(' · ')}</p>
        : <p className="forge-note">{blocked || t('grid.noModel')}</p>}
      <div className="wizards-row"><span className="forge-note">{t('grid.base.hint')}</span>{onOpenGenerate && <button type="button" className="forge-ghost" data-grid-open-generate disabled={busy} onClick={onOpenGenerate}>{t('grid.base.open')}</button>}</div>
    </div>
    <label className="forge-field grid-name"><span>{t('grid.title')}</span><input type="text" data-grid-name value={name} maxLength={60} disabled={busy} onChange={e => setName(e.target.value)}/></label>
    <div className="wizards-step" data-grid-lines>
      <span className="forge-note">{t('grid.lines.title')}</span>
      {lines.map((line, i) => {
        const axis = plan?.axes[i], invalid = axis?.values.filter(v => v.error) ?? [], options = listed(line.kind);
        const wildcardToken = (line.kind === 'prompt' || line.kind === 'negative') && /^__.+__$/.test((line.find ?? '').trim());
        return <div className="grid-line" key={line.id} data-grid-line={line.kind}>
          <span className="grid-line-role" data-grid-line-role>{axisRole(i)}</span>
          <select data-grid-line-kind aria-label={t('grid.lines.kind')} value={line.kind} disabled={busy} onChange={e => update(line.id, { kind: e.target.value as GridKind, values: '' })}>
            {(kinds.includes(line.kind) ? kinds : [...kinds, line.kind]).map(k => <option key={k} value={k}>{t(`grid.kind.${k}`)}</option>)}
          </select>
          {(line.kind === 'prompt' || line.kind === 'negative') && <input type="text" className="grid-line-find" data-grid-line-find aria-label={t('grid.lines.find')} placeholder={t('grid.lines.findPlaceholder')} value={line.find ?? ''} disabled={busy} onChange={e => update(line.id, { find: e.target.value })}/>}
          <input type="text" className="grid-line-values" data-grid-line-values aria-label={t('grid.lines.values')} placeholder={t(`grid.example.${line.kind}`)} value={line.values} disabled={busy} onChange={e => update(line.id, { values: e.target.value })}/>
          {LISTED.includes(line.kind) && options.length > 0 && <select data-grid-line-add aria-label={t('grid.lines.add')} value="" disabled={busy} onChange={e => { if (e.target.value) append(line.id, line.kind === 'model' || line.kind === 'lora' ? short(e.target.value) : e.target.value); }}>
            <option value="">{t('grid.lines.add')}</option>{options.map(o => <option key={o} value={o}>{line.kind === 'model' || line.kind === 'lora' ? short(o) : o}</option>)}</select>}
          {wildcardToken && <button type="button" className="forge-ghost" data-grid-wildcard disabled={busy || !native || wildBusy === line.id} title={t('grid.wildcard.hint')} onClick={() => void fillWildcard(line)}>{t('grid.wildcard.fill')}</button>}
          <span className="grid-line-tools">
            <button type="button" className="forge-ghost" data-grid-line-up aria-label={t('grid.lines.up')} title={t('grid.lines.up')} disabled={busy || i === 0} onClick={() => move(line.id, -1)}>↑</button>
            <button type="button" className="forge-ghost" data-grid-line-down aria-label={t('grid.lines.down')} title={t('grid.lines.down')} disabled={busy || i === lines.length - 1} onClick={() => move(line.id, 1)}>↓</button>
            <button type="button" className="forge-ghost" data-grid-line-remove aria-label={t('grid.lines.remove')} title={t('grid.lines.remove')} disabled={busy} onClick={() => setLines(ls => ls.filter(l => l.id !== line.id))}>×</button>
          </span>
          <span className="forge-note grid-line-count" data-grid-line-count>{t('grid.lines.count', { count: String(axis?.values.length ?? splitValues(line.values).length) })}</span>
          {axis?.error && <span className="error-message" data-grid-line-error>{t(axis.error)}</span>}
          {!axis?.error && invalid.length > 0 && <span className="error-message" data-grid-line-error>{t(invalid[0].error!, { value: invalid[0].param ?? invalid[0].label })}{invalid.length > 1 ? ` (+${invalid.length - 1})` : ''}</span>}
        </div>;
      })}
      <div className="wizards-row">
        <button type="button" className="forge-ghost" data-grid-line-new disabled={busy || lines.length >= GRID_MAX_LINES || !kinds.length} onClick={() => { const used = new Set(lines.map(l => l.kind)); setLines(ls => [...ls, newLine(kinds.find(k => !used.has(k)) ?? 'seed', next.current++)]); }}>{t('grid.lines.new')}</button>
        <span className="forge-note">{t('grid.lines.syntax')}</span>
      </div>
    </div>
    <div className="wizards-step" data-grid-preview>
      {plan && !plan.error && <p className="forge-note" data-grid-count>{t('grid.count', { total: String(plan.cells.length), runnable: String(plan.runnable), skipped: String(plan.skipped), invalid: String(plan.invalid) })}{reusable.length ? ' · ' + t('grid.reusable', { count: String(reusable.length) }) : ''}</p>}
      {overCap && !busy && <label className="forge-note grid-check" data-grid-confirm><input type="checkbox" checked={confirmed} onChange={e => setConfirmed(e.target.checked)}/>{t('grid.confirm', { count: String(plan!.runnable) })}</label>}
      <label className="forge-note grid-check"><input type="checkbox" data-grid-keep-going checked={keepGoing} disabled={busy} onChange={e => setKeepGoing(e.target.checked)}/>{t('grid.keepGoing')}</label>
      <label className="forge-note grid-check" title={t('grid.shareSafeHint')}><input type="checkbox" data-grid-share-safe checked={shareSafe} disabled={busy} onChange={e => setShareSafe(e.target.checked)}/>{t('grid.shareSafe')}</label>
      {shownBase?.media === 'video' && <div className="wizards-row" data-grid-video-options>
        <label className="forge-note grid-check"><input type="checkbox" data-grid-video checked={video.enabled} disabled={busy} onChange={e => setVideo(v => ({ ...v, enabled: e.target.checked }))}/>{t('grid.video.enabled')}</label>
        <label className="forge-field"><span>{t('grid.video.audio')}</span>
          <select data-grid-video-audio disabled={busy || !video.enabled} value={video.audio === 'none' ? 'none' : `${video.audio.x}-${video.audio.y}`} onChange={e => { const [x, y] = e.target.value.split('-').map(Number); setVideo(v => ({ ...v, audio: e.target.value === 'none' ? 'none' : { x, y } })); }}>
            <option value="none">{t('grid.video.silent')}</option>{audioPlaces.map(p => <option key={`${p.x}-${p.y}`} value={`${p.x}-${p.y}`}>{p.label}</option>)}
          </select></label>
        <span className="forge-note">{t('grid.video.note')}</span>
      </div>}
    </div>
    <div className="wizards-row wizards-actions">
      <button type="button" className="action-button" data-grid-run disabled={!!runBlocked || busy} title={runBlocked || undefined} onClick={() => void start('all')}>{t('grid.run')}</button>
      {reusable.length > 0 && <button type="button" className="action-button" data-grid-resume disabled={!!runBlocked || busy} title={t('grid.resumeHint')} onClick={() => void start('resume')}>{t('grid.resume', { count: String(Math.max(0, (plan?.runnable ?? 0) - reusable.length)) })}</button>}
      {chosen.length > 0 && <button type="button" className="action-button" data-grid-rerender disabled={!!runBlocked || busy} onClick={() => void start('selected')}>{t('grid.rerender', { count: String(chosen.length) })}</button>}
      {chosen.length > 0 && !busy && <button type="button" className="forge-ghost" data-grid-clear-selection onClick={() => setSelected(new Set())}>{t('grid.clearSelection')}</button>}
      {busy && run?.phase === 'cells' && <button type="button" className="forge-ghost" data-grid-stop disabled={run.stopping} onClick={stop}>{t(run.stopping ? 'grid.stopping' : 'grid.stop')}</button>}
      {!busy && runBlocked && <span className="forge-note" data-grid-blocked>{runBlocked}</span>}
    </div>
    {(busy || results.size > 0 || reusable.length > 0 || !!exported.folder) && <div className="wizards-run" role="status" data-grid-status={run?.phase ?? 'idle'}>
      <p className="forge-note" data-grid-progress>{run?.phase === 'cells' ? position + (live?.state === 'running' && live.max ? ` — ${t('wizards.run.running', { value: String(live.value ?? 0), max: String(live.max) })}` : '') : busy ? t('grid.finishing') : run ? t('grid.finished', { done: String(doneCount), total: String(run.plan.runnable) }) : t('grid.selectHint')}</p>
      {live?.preview && <img className="wizards-preview grid-live" src={live.preview} alt=""/>}
      {exported.busy && <p className="forge-note" data-grid-exporting>{exported.busy}</p>}
      {exported.folder && !exported.busy && <div className="wizards-row" data-grid-exported><span className="forge-note" title={exported.folder}>{t('grid.export.done', { folder: exported.folder })}</span>
        {!webHost && <button type="button" className="forge-ghost" data-grid-reveal onClick={() => void invoke('native_media_reveal', { path: exported.folder }).catch(e => setError(String(e)))}>{t('grid.export.open')}</button>}</div>}
      {exported.videos && <p className="forge-note" data-grid-videos>{exported.videos}</p>}
      {exported.error && <p className="error-message" role="alert" data-grid-export-error>{exported.error}</p>}
      {view && view.axes.length > 2 && <div className="wizards-row" data-grid-pages>{view.axes.slice(2).map((a, i) => <label key={a.line.id} className="forge-field"><span>{axisRole(i + 2)}</span>
        <select value={viewPage[i]} onChange={e => setPage(() => { const out = [...viewPage]; out[i] = Number(e.target.value); return out; })}>{a.values.map((v, j) => <option key={j} value={j}>{v.label}</option>)}</select></label>)}</div>}
      <div className={`grid-compare${compare ? ' is-pair' : ''}`}>
        <div className="grid-compare-side">{compare && <p className="forge-note">{t('grid.compare.this')}</p>}{table(key => { const c = view?.cells.find(x => x.key === key); return shownResult(c); }, shownBase?.media, true, 'this')}</div>
        {compare && viewManifest && <div className="grid-compare-side" data-grid-compare-side><p className="forge-note">{t('grid.compare.other', { name: saved.find(g => g.id === compareId)?.name ?? '' })}</p>
          {table((_, coords) => compareCell(viewManifest, compare, coords), compare.media, false, 'compare')}</div>}
      </div>
    </div>}
    {saved.some(g => g.done > 0 && g.id !== savedId) && <div className="wizards-row" data-grid-compare>
      <label className="forge-field"><span>{t('grid.compare.title')}</span>
        <select data-grid-compare-pick value={compareId} onChange={e => setCompareId(e.target.value)}>
          <option value="">{t('grid.compare.none')}</option>{saved.filter(g => g.done > 0 && g.id !== savedId).map(g => <option key={g.id} value={g.id}>{t('grid.saved.entry', { name: g.name, done: String(g.done), cells: String(g.cells) })}</option>)}
        </select></label>
      {comparison && (comparison.missing.length > 0 || comparison.fixed.length > 0) && <span className="forge-note" data-grid-compare-note>{[comparison.missing.length ? t('grid.compare.missing', { kinds: comparison.missing.map(k => t(`grid.kind.${k}`)).join(', ') }) : '', comparison.fixed.length ? t('grid.compare.fixed', { kinds: comparison.fixed.map(k => t(`grid.kind.${k}`)).join(', ') }) : ''].filter(Boolean).join(' ')}</span>}
    </div>}
    {error && <p className="error-message" role="alert">{error}</p>}
    {ask && <ConfirmDialog message={ask.message} onDone={accepted => { const go = ask.run; setAsk(null); if (accepted) go(); }}/>}
  </div>;
}
