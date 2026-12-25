import type { GridBase, GridKind, GridMedia, GridPlan } from './grid.ts';

/** What one cell became. `file` is the job's output (absolute) until export copies it into the grid folder. */
export type GridCellState = 'pending' | 'running' | 'done' | 'failed' | 'cancelled' | 'skipped' | 'invalid';
export interface GridCellSettings {
  model: string; positive: string; negative: string; seed: number; steps: number; cfg: number; sampler: string; scheduler: string;
  width: number; height: number; loras: { name: string; strength: number }[]; frames?: number; frameRate?: number; denoise?: number;
}
export interface GridCellResult { key: string; coords: number[]; labels: string[]; state: GridCellState; error?: string; file?: string; ms?: number; settings?: GridCellSettings; /** `cellSignature` of the render (resume reuses only equal ones). */ signature?: string; /** Reused from an earlier run instead of rendered again. */ reused?: boolean }
/** One stitched comparison video of the export folder. */
export interface GridVideo { file: string; page: number[]; part: number; columns: number; rows: number; cells: string[]; encoder?: string }
export interface GridManifest {
  format: 'deas-grid'; version: 1; name: string; createdAt: string; media: GridMedia; pipeline: string;
  base: Pick<GridBase, 'positive' | 'negative' | 'seed' | 'steps' | 'cfg' | 'sampler' | 'scheduler' | 'width' | 'height' | 'loras'> & { model: string };
  axes: { kind: GridKind; find?: string; values: string[] }[];
  cells: GridCellResult[];
  /** Stitched comparison videos written into the folder (video grids). */
  videos?: GridVideo[];
  /** Exported without prompts and settings; cell files without generation metadata. */
  shareSafe?: boolean;
}

/** Relative name of a cell's file inside the grid folder (`cells/x1-y0.png`). */
export const cellFileName = (key: string, source: string) => `cells/c${key}${(/\.[A-Za-z0-9]{2,5}$/.exec(source)?.[0] ?? '.bin').toLowerCase()}`;

export function buildManifest(name: string, base: GridBase, plan: GridPlan, results: Map<string, GridCellResult>, createdAt: string): GridManifest {
  return {
    format: 'deas-grid', version: 1, name, createdAt, media: base.media ?? 'image', pipeline: base.pipeline,
    base: { model: base.model?.name ?? '', positive: base.positive, negative: base.negative, seed: base.seed, steps: base.steps, cfg: base.cfg, sampler: base.sampler, scheduler: base.scheduler, width: base.width, height: base.height, loras: base.loras },
    axes: plan.axes.map(a => ({ kind: a.line.kind, ...(a.line.find !== undefined && (a.line.kind === 'prompt' || a.line.kind === 'negative') ? { find: a.line.find } : {}), values: a.values.map(v => v.label) })),
    cells: plan.cells.map(c => results.get(c.key) ?? { key: c.key, coords: c.coords, labels: c.labels, state: c.skip ? 'skipped' : c.error ? 'invalid' : 'pending', ...(c.error ? { error: c.error } : {}) }),
  };
}

/** The manifest with every finished cell's file renamed to its place inside the export folder. */
export function exportedManifest(m: GridManifest): GridManifest {
  return { ...m, cells: m.cells.map(c => c.file ? { ...c, file: cellFileName(c.key, c.file) } : c) };
}

/** Pages of a grid: every combination of the values of the axes beyond X (0) and Y (1). */
export function gridPages(m: Pick<GridManifest, 'axes'>): number[][] {
  const rest = m.axes.slice(2).map(a => Math.max(1, a.values.length));
  let pages: number[][] = [[]];
  for (const n of rest) pages = pages.flatMap(p => Array.from({ length: n }, (_, i) => [...p, i]));
  return pages;
}

/** Cell of the manifest at X index `x`, Y index `y` on page `page` (the values of the axes beyond the second). */
export function cellAt(m: GridManifest, x: number, y: number, page: number[]): GridCellResult | undefined {
  const coords = [x, y, ...page].slice(0, m.axes.length);
  return m.cells.find(c => c.coords.every((v, i) => v === coords[i]));
}

export interface GridImageLayout { width: number; height: number; cell: { width: number; height: number }; left: number; top: number; columns: number; rows: number; title: number }
/** Canvas layout of one labelled grid image: a title band, an X label row on top, a Y label column on the left. */
export function gridImageLayout(m: Pick<GridManifest, 'axes'>, aspect: number, cellWidth = 384): GridImageLayout {
  const columns = Math.max(1, m.axes[0]?.values.length ?? 1), rows = Math.max(1, m.axes[1]?.values.length ?? 1);
  const width = Math.round(cellWidth), height = Math.max(32, Math.round(cellWidth / (aspect > 0 ? aspect : 1)));
  const title = 56, top = title + 40, left = m.axes.length > 1 ? 200 : 0;
  return { width: left + columns * width, height: top + rows * height, cell: { width, height }, left, top, columns, rows, title };
}

/** What the overview picture may become: browsers refuse longer edges, and the native export takes at most 128 MiB per picture. */
const PICTURE_EDGE = 16_000, PICTURE_PIXELS = 32_000_000;
/** Cell width of the overview picture: 512 px, less when many columns, many rows or tall cells would make the picture too large to write. */
export function gridCellWidth(m: Pick<GridManifest, 'axes'>, aspect: number): number {
  let width = Math.max(128, Math.min(512, Math.floor(12000 / Math.max(1, m.axes[0]?.values.length ?? 1))));
  const fits = (w: number) => { const l = gridImageLayout(m, aspect, w); return l.width <= PICTURE_EDGE && l.height <= PICTURE_EDGE && l.width * l.height <= PICTURE_PIXELS; };
  while (width > 16 && !fits(width)) width = Math.max(16, Math.floor(width * 0.95));
  return width;
}

const esc = (s: string) => s.replace(/[&<>"']/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[c]!);

/** Self-contained offline viewer: the manifest is embedded, cells load from `cells/` beside the HTML file. */
export function gridHtml(m: GridManifest, labels: Record<string, string>): string {
  const data = JSON.stringify({ manifest: m, labels }).replace(/</g, '\\u003c');
  return `<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<meta name="generator" content="DEAS grid wizard">
<title>${esc(m.name)}</title>
<style>
:root{color-scheme:dark;--bg:#0f1014;--panel:#181a21;--line:#2a2d38;--text:#e6e6ea;--muted:#9a9cab;--accent:#c9a45c}
*{box-sizing:border-box}body{margin:0;background:var(--bg);color:var(--text);font:14px/1.4 system-ui,sans-serif}
header{position:sticky;top:0;z-index:2;background:var(--panel);border-bottom:1px solid var(--line);padding:10px 16px;display:flex;flex-wrap:wrap;gap:10px 18px;align-items:center}
h1{font-size:16px;margin:0 12px 0 0;color:var(--accent)}label{display:flex;gap:6px;align-items:center;color:var(--muted)}
select,button,input{background:#20232c;color:var(--text);border:1px solid var(--line);border-radius:6px;padding:4px 8px;font:inherit}
button{cursor:pointer}main{padding:16px;overflow:auto}
table{border-collapse:collapse}th{color:var(--accent);font-weight:600;padding:6px;text-align:center;vertical-align:bottom;max-width:var(--cell)}
th.y{text-align:right;vertical-align:middle;max-width:220px}td{padding:3px;vertical-align:top}
.cell{width:var(--cell);border:1px solid var(--line);border-radius:6px;overflow:hidden;background:#0b0c10;cursor:zoom-in;position:relative}
.cell img,.cell video{display:block;width:100%;height:auto}.cell .state{padding:24px 8px;text-align:center;color:var(--muted);font-size:12px}
.cell .state.failed{color:#e88}.hide-labels th{display:none}
#videos{padding:16px 16px 0;display:grid;gap:12px}#videos h2{font-size:14px;margin:0;color:var(--accent)}#videos figure{margin:0}#videos video{max-width:100%;max-height:70vh;display:block}#videos figcaption{color:var(--muted);font-size:12px}
#detail{position:fixed;inset:0;background:rgba(0,0,0,.85);display:none;z-index:5;padding:24px;overflow:auto}
#detail.open{display:grid;grid-template-columns:minmax(0,3fr) minmax(260px,1fr);gap:20px}
#detail img,#detail video{max-width:100%;max-height:90vh;justify-self:center}#detail dl{margin:0}#detail dt{color:var(--muted);margin-top:8px}#detail dd{margin:0;white-space:pre-wrap;word-break:break-word}
</style></head><body>
<header><h1 id="title"></h1><span id="axes"></span>
<label><span data-l="cellSize"></span><input id="size" type="range" min="96" max="1024" step="16" value="320"></label>
<label><input id="labels" type="checkbox" checked><span data-l="showLabels"></span></label>
<span id="videoTools" hidden><button id="play" type="button"></button> <button id="restart" type="button"></button></span></header>
<section id="videos" hidden></section>
<main id="main"></main>
<div id="detail" role="dialog" aria-modal="true"></div>
<script id="grid-data" type="application/json">${data}</script>
<script>
(()=>{const {manifest:m,labels:L}=JSON.parse(document.getElementById('grid-data').textContent);
const $=s=>document.querySelector(s),el=(t,a={},...k)=>{const e=document.createElement(t);for(const[n,v]of Object.entries(a))if(n==='text')e.textContent=v;else e.setAttribute(n,v);e.append(...k);return e;};
document.querySelectorAll('[data-l]').forEach(e=>e.textContent=L[e.dataset.l]||e.dataset.l);
$('#title').textContent=m.name;document.title=m.name;
const video=m.media==='video';$('#videoTools').hidden=!video;$('#play').textContent=L.playPause;$('#restart').textContent=L.restart;
const axisName=(a,i)=>(L['kind.'+a.kind]||a.kind)+(a.find?' “'+a.find+'”':'')+' #'+(i+1);
const st={x:0,y:m.axes.length>1?1:-1,fixed:m.axes.map(()=>0)};
const pick=(label,value,options,on)=>{const s=el('select');options.forEach(([v,t])=>s.append(el('option',{value:String(v),text:t})));s.value=String(value);s.onchange=()=>on(Number(s.value));return el('label',{},el('span',{text:label}),s);};
function controls(){const box=$('#axes');box.replaceChildren();const opts=m.axes.map((a,i)=>[i,axisName(a,i)]);
 box.append(pick(L.xAxis,st.x,opts,v=>{if(v===st.y)st.y=st.x;st.x=v;render();}));
 box.append(pick(L.yAxis,st.y,[[-1,L.none],...opts],v=>{if(v===st.x)st.x=st.y<0?st.x:st.y;st.y=v;render();}));
 m.axes.forEach((a,i)=>{if(i===st.x||i===st.y)return;box.append(pick(axisName(a,i),st.fixed[i],a.values.map((v,j)=>[j,v]),v=>{st.fixed[i]=v;render();}));});}
const find=c=>m.cells.find(x=>x.coords.every((v,i)=>v===c[i]));
const gone=x=>{x.onerror=()=>x.replaceWith(el('div',{class:'state failed',text:(L['state.missing']||'missing')+': '+x.getAttribute('src')}));return x;};
function media(c,big){if(c&&c.state==='done'&&c.file){if(video){const v=el('video',{src:c.file,muted:'',loop:'',playsinline:'',preload:'metadata'});v.muted=true;if(!big)v.autoplay=true;else v.controls=true;return gone(v);}return gone(el('img',{src:c.file,alt:c.labels.join(' · '),loading:'lazy'}));}
 return el('div',{class:'state'+(c&&c.state==='failed'?' failed':''),text:c?(L['state.'+c.state]||c.state)+(c.error?': '+c.error:''):L['state.missing']});}
function render(){controls();const xs=m.axes[st.x].values,ys=st.y>=0?m.axes[st.y].values:[''];
 const t=el('table'),head=el('tr',{},el('th'));xs.forEach(v=>head.append(el('th',{text:v})));t.append(head);
 ys.forEach((yv,yi)=>{const r=el('tr',{},el('th',{class:'y',text:yv}));xs.forEach((_,xi)=>{const c=st.fixed.slice();c[st.x]=xi;if(st.y>=0)c[st.y]=yi;const cell=find(c);
  const d=el('div',{class:'cell',title:cell?cell.labels.join(' · '):''},media(cell,false));d.onclick=()=>open(cell);r.append(el('td',{},d));});t.append(r);});
 $('#main').replaceChildren(t);}
function open(c){if(!c)return;const dl=el('dl');const add=(k,v)=>{if(v!==undefined&&v!=='')dl.append(el('dt',{text:L['field.'+k]||k}),el('dd',{text:String(v)}));};
 m.axes.forEach((a,i)=>add(axisName(a,i),c.labels[i]));const s=c.settings;add('state',L['state.'+c.state]||c.state);add('error',c.error);
 if(s){add('model',s.model);add('seed',s.seed);add('steps',s.steps);add('cfg',s.cfg);add('sampler',s.sampler+' / '+s.scheduler);add('size',s.width+'×'+s.height);
  add('loras',s.loras.map(l=>l.name+' @ '+l.strength).join('\\n'));if(s.frames)add('frames',s.frames+' @ '+s.frameRate+' fps');if(s.denoise!==undefined)add('denoise',s.denoise);add('positive',s.positive);add('negative',s.negative);}
 if(c.ms)add('time',(c.ms/1000).toFixed(1)+' s');add('file',c.file);
 const d=$('#detail');d.replaceChildren(media(c,true),dl);d.classList.add('open');}
$('#detail').onclick=e=>{if(e.target.id==='detail')e.currentTarget.classList.remove('open');};
addEventListener('keydown',e=>{if(e.key==='Escape')$('#detail').classList.remove('open');});
const size=()=>document.documentElement.style.setProperty('--cell',$('#size').value+'px');$('#size').oninput=size;size();
$('#labels').onchange=e=>$('#main').classList.toggle('hide-labels',!e.target.checked);
const vids=()=>[...document.querySelectorAll('#main video')];
$('#play').onclick=()=>{const v=vids(),p=v.some(x=>x.paused);v.forEach(x=>p?x.play():x.pause());};
$('#restart').onclick=()=>vids().forEach(x=>{x.currentTime=0;x.play();});
if(m.videos&&m.videos.length){const box=$('#videos');box.hidden=false;box.append(el('h2',{text:L.videos||'Comparison videos'}));
 m.videos.forEach(v=>{const p=v.page.map((x,i)=>m.axes[i+2]?m.axes[i+2].values[x]:'').filter(Boolean).join(' · ');const vid=el('video',{src:v.file,controls:'',preload:'metadata',playsinline:''});
  box.append(el('figure',{},gone(vid),el('figcaption',{text:[v.file,p,v.part>1||m.videos.some(o=>o!==v&&o.page.join()===v.page.join())?(L.part||'part')+' '+v.part:''].filter(Boolean).join(' · ')})));});}
render();})();
</script></body></html>
`;
}

/** The manifest without prompts and generation settings (share-safe export); axis labels the user chose stay. */
export function shareSafeManifest(m: GridManifest): GridManifest {
  return { ...m, shareSafe: true, base: { ...m.base, positive: '', negative: '', loras: [] }, cells: m.cells.map(({ settings: _settings, signature: _signature, ...c }) => c) };
}

export const GRID_VIDEO_CELLS = 16;
export interface GridVideoJob { output: string; page: number[]; part: number; columns: number; rows: number; cells: (GridCellResult | null)[]; places: { x: number; y: number }[] }
/**
 * Comparison videos of a video grid: one per page, split into tiles of at most 16 places (owner decision) — whole rows when the
 * X axis has at most 16 values, otherwise 4×4 tiles. Places without a finished cell stay in the layout as empty, labelled boxes.
 */
export function videoJobs(m: GridManifest): GridVideoJob[] {
  const columns = Math.max(1, m.axes[0]?.values.length ?? 1), rows = Math.max(1, m.axes[1]?.values.length ?? 1);
  const tileColumns = columns <= GRID_VIDEO_CELLS ? columns : 4;
  const tileRows = Math.max(1, Math.min(rows, Math.floor(GRID_VIDEO_CELLS / tileColumns)));
  const jobs: GridVideoJob[] = [];
  gridPages(m).forEach((page, pageIndex) => {
    let part = 0;
    for (let y0 = 0; y0 < rows; y0 += tileRows) for (let x0 = 0; x0 < columns; x0 += tileColumns) {
      const w = Math.min(tileColumns, columns - x0), h = Math.min(tileRows, rows - y0);
      const places: { x: number; y: number }[] = [];
      for (let y = y0; y < y0 + h; y++) for (let x = x0; x < x0 + w; x++) places.push({ x, y });
      const cells = places.map(({ x, y }) => { const c = cellAt(m, x, y, page); return c?.state === 'done' && c.file ? c : null; });
      if (!cells.some(Boolean)) continue;
      part++;
      jobs.push({ output: '', page, part, columns: w, rows: h, cells, places });
    }
    const mine = jobs.filter(j => j.page === page);
    for (const j of mine) j.output = `grid-video-${pageIndex + 1}${mine.length > 1 ? `-${j.part}` : ''}.mp4`;
  });
  return jobs;
}

/** Label of a place in a comparison video: its X and Y values. */
export const placeLabel = (m: GridManifest, x: number, y: number) => [m.axes[0]?.values[x], m.axes[1]?.values[y]].filter(v => v !== undefined && v !== '').join(' · ');

/**
 * Side-by-side comparison: the other grid's cell for this grid's cell, matched by axis (kind and find text) and value label.
 * An axis of this grid the other one lacks makes the comparison partial (`missing`); an axis only the other grid has is held at
 * its first value (`fixed`).
 */
export function compareAxes(a: Pick<GridManifest, 'axes'>, b: Pick<GridManifest, 'axes'>) {
  const same = (x: GridManifest['axes'][number], y: GridManifest['axes'][number]) => x.kind === y.kind && (x.find ?? '') === (y.find ?? '');
  const map = a.axes.map(x => b.axes.findIndex(y => same(x, y)));
  return { map, missing: a.axes.filter((_, i) => map[i] < 0).map(x => x.kind), fixed: b.axes.filter((y, j) => !map.includes(j)).map(y => y.kind) };
}
export function compareCell(a: GridManifest, b: GridManifest, coords: number[]): GridCellResult | undefined {
  const { map } = compareAxes(a, b);
  const target = b.axes.map(() => 0);
  for (let i = 0; i < a.axes.length; i++) {
    const j = map[i]; if (j < 0) continue;
    const k = b.axes[j].values.indexOf(a.axes[i].values[coords[i]] ?? '');
    if (k < 0) return undefined;
    target[j] = k;
  }
  return b.cells.find(c => c.coords.every((v, i) => v === target[i]));
}
