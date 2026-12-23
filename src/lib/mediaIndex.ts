import { invoke } from '@tauri-apps/api/core';
import type { MediaEntry } from './media';

/** Library media index (PLAN L-06 M5): rating, tags and notes per file plus a searchable metadata cache. */
/** `review` is `"keep"` once a review kept the file (L-06 M6). */
export interface IndexItem {path:string;rating:number|null;tags:string[];notes:string;review?:string|null;releases?:IndexRelease[];sources?:IndexLink[];uses?:IndexLink[];/** PLAN L-07 F9: user-edited metadata by key; wins in search, facets and filters. */overrides?:Partial<Record<OverrideKey,string>>}
/** Metadata a user may override in the index (native OVERRIDE_KEYS). */
export const overrideKeys=['prompt','model','family','seed','sampler'] as const;
export type OverrideKey=typeof overrideKeys[number];
export interface IndexRelease {platform:string;url:string;posted:string;note:string}
export interface IndexLink {path:string;kind:string}
export interface IndexChange {paths:string[];rating?:number;addTags?:string[];removeTags?:string[];notes?:string;/** 'keep' or '' (clear). */review?:''|'keep';release?:IndexRelease;removeRelease?:string;setOverride?:{key:OverrideKey;value:string};clearOverride?:OverrideKey}
export interface IndexFilters {media?:string;model?:string;lora?:string;family?:string;rating?:number;month?:string;tag?:string;review?:string;posted?:string}
export type IndexFacet=keyof IndexFilters;
export const indexFacets:readonly IndexFacet[]=['model','lora','family','rating','month','tag','review','posted'];
export const RELEASE_PLATFORMS=['Civitai'] as const;
export interface IndexBucket {value:string;count:number}
export interface IndexResult {entries:MediaEntry[];total:number;truncated:boolean;facets:Record<IndexFacet,IndexBucket[]>}
export interface IndexScanReport {scanned:number;indexed:number;unchanged:number;removed:number;reassociated:number;failed:number;truncated:boolean;cancelled:boolean}
export interface IndexStatus {files:number;items:number;scanning:boolean;backups:string}
export interface IndexRestoreReport {restored:number;unmatched:number;snapshot:string|null}
/** Fired after rating/tags/notes changed so every view re-reads them. */
export const INDEX_CHANGED='deas-media-index-changed';
export const INDEX_PROGRESS='deas-media-index-progress';

const isItem=(v:unknown):v is IndexItem=>{const i=v as IndexItem;return !!i&&typeof i.path==='string'&&(i.rating===null||Number.isInteger(i.rating))&&Array.isArray(i.tags)&&i.tags.every(t=>typeof t==='string')&&typeof i.notes==='string'&&(i.review==null||i.review==='keep')&&(i.releases===undefined||Array.isArray(i.releases))&&(i.sources===undefined||Array.isArray(i.sources))&&(i.uses===undefined||Array.isArray(i.uses));};
const items=(value:unknown,paths:string[])=>{
 if(!Array.isArray(value)||value.length!==paths.length||!value.every(isItem)||value.some((v,i)=>v.path!==paths[i]))throw new Error('Invalid native media index response');
 return value as IndexItem[];
};
export const getIndexItems=async(paths:string[])=>items(await invoke('native_media_index_get',{paths}),paths);
export async function setIndexItems(change:IndexChange):Promise<IndexItem[]> {
 const unique=[...new Set(change.paths)];
 const result=items(await invoke('native_media_index_set',{change}),unique);
 window.dispatchEvent(new CustomEvent<{paths:string[]}>(INDEX_CHANGED,{detail:{paths:unique}}));
 return result;
}
export async function queryIndex(scope:string,text:string,filters:IndexFilters):Promise<IndexResult> {
 const result=await invoke<IndexResult>('native_media_index_query',{query:{scope,text,...filters}});
 if(!result||!Array.isArray(result.entries)||typeof result.total!=='number'||!result.facets||![...indexFacets,'media'].every(f=>Array.isArray(result.facets[f as IndexFacet])))throw new Error('Invalid native media index response');
 return result;
}
export const scanIndex=(paths:string[],rebuild=false)=>invoke<IndexScanReport>('native_media_index_scan',{paths,rebuild});
export const cancelIndexScan=()=>invoke('native_media_index_cancel');
export const indexStatus=()=>invoke<IndexStatus>('native_media_index_status');
/** Native open dialog in the backup folder; null when cancelled. */
export async function restoreIndex(title:string):Promise<IndexRestoreReport|null> {
 const report=await invoke<IndexRestoreReport|null>('native_media_index_restore',{title});
 if(report)window.dispatchEvent(new CustomEvent<{paths:string[]}>(INDEX_CHANGED,{detail:{paths:[]}}));
 return report;
}
/** Mirrors the native tag rule: collapsed whitespace, 1–64 visible characters. */
export const cleanTag=(tag:string)=>{const v=tag.split(/\s+/).filter(Boolean).join(' ');return v&&[...v].length<=64&&!/[\x00-\x1f\x7f]/.test(v)?v:'';};
/** Comma-separated tag input → unique clean tags. */
export const parseTags=(text:string)=>[...new Map(text.split(',').map(cleanTag).filter(Boolean).map(t=>[t.toLowerCase(),t])).values()];
