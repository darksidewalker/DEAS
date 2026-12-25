import { maxRegions, type DiagnosticImageIntentV1, type RegionSpec } from './execution.ts';

/**
 * Regional prompting in Studio (docs/MASKS-AND-REGIONS.md): boxes on the output canvas, each with its own prompt and strength.
 * A row is what the editor holds; `regionSpecs` turns the active ones into the intent's `regions`. The geometry is kept as fractions of
 * the canvas, so a new size, a refine pass or a preset on another model keeps the layout. Native `jobs.rs` stays authoritative.
 */
export interface RegionRow { on:boolean; prompt:string; weight:number; x:number; y:number; width:number; height:number }
export const REGION_ROWS=maxRegions;
export const REGION_WEIGHT=10;
/** Slider reach; the number field beside it takes the full 0..10. */
export const REGION_SLIDER=4;
/**
 * Strength of a new region. A region blends with the main prompt as (main + strength × region) / (1 + strength). In the one measured case
 * (SDXL, two halves) the left region leaked into the right one at 1 and both were placed correctly at 2.
 */
export const REGION_START=2;
/** Smallest edge as a fraction: below it a region is a handful of latent cells. */
export const REGION_MIN=0.05;
export const REGION_STEP=0.01;
export const REGION_PROMPT=16384;
export const noRegions:readonly RegionRow[]=[];

const r4=(v:number)=>Math.round(v*1e4)/1e4;
const inRange=(v:unknown,min:number,max:number)=>typeof v==='number'&&Number.isFinite(v)&&v>=min&&v<=max;
export function isRegionRow(v:unknown):v is RegionRow {
 const r=v as RegionRow;
 return !!r&&typeof r==='object'&&!Array.isArray(r)&&Object.keys(r).length===7&&typeof r.on==='boolean'&&typeof r.prompt==='string'&&r.prompt.length<=REGION_PROMPT&&!r.prompt.includes('\u0000')
  &&inRange(r.weight,0,REGION_WEIGHT)&&inRange(r.x,0,1)&&inRange(r.y,0,1)&&inRange(r.width,Number.MIN_VALUE,1)&&inRange(r.height,Number.MIN_VALUE,1)&&r.x+r.width<=1&&r.y+r.height<=1;
}
export const isRegionRows=(v:unknown):v is RegionRow[]=>Array.isArray(v)&&v.length<=REGION_ROWS&&v.every(isRegionRow);
/** Four decimals, inside the canvas, never below `REGION_MIN`. Moving keeps the size: the position gives way first. */
export function fitRegion<T extends Pick<RegionRow,'x'|'y'|'width'|'height'>>(r:T):T {
 const axis=(from:number,size:number)=>{
  const s=r4(Math.min(1,Math.max(REGION_MIN,size))),start=r4(Math.min(1-s,Math.max(0,from)));
  // Two rounded decimals can add up to a hair over 1, which native refuses.
  return start+s>1?[r4(start-1e-4),s]:[start,s];
 };
 const [x,width]=axis(r.x,r.width),[y,height]=axis(r.y,r.height);
 return {...r,x,y,width,height};
}
/** The box between two pointer positions (fractions), on the 1 % grid. */
export function regionBetween(a:{x:number;y:number},b:{x:number;y:number}) {
 const grid=(v:number)=>Math.round(Math.min(1,Math.max(0,v))/REGION_STEP)*REGION_STEP;
 const x=grid(Math.min(a.x,b.x)),y=grid(Math.min(a.y,b.y));
 return fitRegion({x,y,width:grid(Math.max(a.x,b.x))-x,height:grid(Math.max(a.y,b.y))-y});
}
/** Where a region added with the button goes: left half, right half, then a centred box. */
export function nextRegion(rows:readonly RegionRow[]):RegionRow {
 const spot=[{x:0,y:0,width:0.5,height:1},{x:0.5,y:0,width:0.5,height:1}].find(s=>!rows.some(r=>r.x===s.x&&r.y===s.y&&r.width===s.width&&r.height===s.height))??{x:0.25,y:0.25,width:0.5,height:0.5};
 return {on:true,prompt:'',weight:REGION_START,...spot};
}
/** Rows that take part: on, with a strength. An empty prompt still counts, so Run can name it instead of dropping the region. */
export const activeRegions=(rows:readonly RegionRow[])=>rows.filter(r=>r.on&&r.weight>0);
/** Numbers (1-based) of the active rows without a prompt. */
export const regionsWithoutPrompt=(rows:readonly RegionRow[])=>rows.flatMap((r,i)=>r.on&&r.weight>0&&!r.prompt.trim()?[i+1]:[]);
export const regionSpecs=(rows:readonly RegionRow[]):RegionSpec[]=>activeRegions(rows).map(({prompt,weight,x,y,width,height})=>({area:{x,y,width,height},prompt,weight}));
/** Intent regions back into rows. A painted mask names a file of the backend and has no box: it is counted in `dropped`. */
export function fromRegions(specs:DiagnosticImageIntentV1['regions']):{rows:RegionRow[];dropped:number} {
 const all=specs??[],rows=all.flatMap(s=>{const row={on:true,prompt:s.prompt,weight:s.weight??1,...s.area} as RegionRow;return s.area&&isRegionRow(row)?[row]:[];});
 return {rows,dropped:all.length-rows.length};
}

/** Models on which boxes were rendered and landed in place (docs/VERIFICATION.md); the editor warns on the others. */
export const regionsChecked=(family?:string)=>['sdxl','krea-2','anima','moss-image','qwen-image-2.1-turbo'].includes(family??'');
export type RegionGate=''|'family'|'mode'|'nodeMissing';
/** The nodes the compiler emits for boxes: the stock area node, or on a temporal-latent family its video twin. */
export const regionNodes=(temporalLatent:boolean)=>temporalLatent?['ConditioningSetAreaPercentageVideo','ConditioningCombine']:['ConditioningSetAreaPercentage','ConditioningCombine'];
/**
 * Why regions cannot run here (first match), '' = usable. The families that put prompt and picture into a node of their own (MiniMax H3,
 * Mage-Flow) are refused or have no plain prompt encoder a region could use; every other image family takes them. `editing` = a picture is
 * being edited: the editor draws on an empty output canvas, so it is for text to image.
 */
export function regionGate(p:{family?:{id:string;temporalLatent?:boolean;encodeNode?:string;condNode?:unknown};editing:boolean;nodes?:readonly string[]}):RegionGate {
 if(p.family&&(p.family.id.startsWith('minimax-h3')||p.family.encodeNode||p.family.condNode))return 'family';
 if(p.editing)return 'mode';
 return p.nodes&&regionNodes(!!p.family?.temporalLatent).some(n=>!p.nodes!.includes(n))?'nodeMissing':'';
}
