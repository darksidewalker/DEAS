import { invoke } from '@tauri-apps/api/core';
import type { MediaItem } from './media';

/** TVE Finish (PLAN L-06 M7): release export of trimmed, ordered clips with local FFmpeg. */
export type FinishPosition='top-left'|'top-right'|'bottom-left'|'bottom-right'|'center';
export const finishPositions:readonly FinishPosition[]=['top-left','top-right','bottom-left','bottom-right','center'];
export type FinishQuality='high'|'balanced'|'small';
export const finishQualities:readonly FinishQuality[]=['high','balanced','small'];
export interface FinishClip {path:string;start:number;end:number;audio:boolean}
export interface FinishWatermark {path:string;position:FinishPosition;size:number;opacity:number;margin:number}
export interface FinishRequest {clips:FinishClip[];watermark?:FinishWatermark;quality:FinishQuality}
export interface FinishClipInfo {path:string;name:string;seconds:number;width:number;height:number;fpsNumerator:number;fpsDenominator:number;hasAudio:boolean;videoCodec:string;pixelFormat:string;audioCodec:string|null;sampleRate:number|null;channels:number|null}
export interface FinishVerdict {mode:'copy'|'encode';reason:null|'watermark'|'trim'|'silence'|'mismatch'|'codec';seconds:number;width:number;height:number}
export interface FinishStatus {id:string;state:'running'|'succeeded'|'failed'|'cancelled';progress:number;mode:'copy'|'encode';seconds:number;path:string|null;error:string|null}

export async function inspectFinishClips(paths:string[]):Promise<FinishClipInfo[]> {
 const infos=await invoke<FinishClipInfo[]>('native_tve_finish_inspect',{paths});
 if(!Array.isArray(infos)||infos.length!==paths.length||infos.some(i=>typeof i?.seconds!=='number'||typeof i.width!=='number'||typeof i.hasAudio!=='boolean'))throw new Error('Invalid native Finish inspection');
 return infos;
}
export const planFinish=(request:FinishRequest)=>invoke<FinishVerdict>('native_tve_finish_plan',{request});
export const pickWatermark=(title:string)=>invoke<string|null>('native_tve_finish_pick_watermark',{title});
export const previewFinish=(request:FinishRequest,index:number,at:number)=>invoke<string>('native_tve_finish_preview',{request,index,at});
/** Native Save dialog, then the background job; null when the dialog was cancelled. */
export const startFinish=(request:FinishRequest,title:string)=>invoke<FinishStatus|null>('native_tve_finish_start',{request,title});
export const finishStatus=()=>invoke<FinishStatus|null>('native_tve_finish_status');
export const saveSound=(clips:FinishClip[],title:string)=>invoke<string|null>('native_tve_save_sound',{clips,title});
export const cancelFinish=(id:string)=>invoke<boolean>('native_tve_finish_cancel',{id});

/** Media → TVE Finish hand-over: the shell opens Studio → TVE and the Finish list appends these local videos. */
export const SEND_TO_TVE_FINISH='deas:send-to-tve-finish';
export function sendToTveFinish(items:MediaItem[]):number {
 const videos=items.filter(i=>i.media==='video'&&!!i.path).map(i=>({name:i.name,src:i.src,media:i.media,path:i.path}));
 if(videos.length)window.dispatchEvent(new CustomEvent<MediaItem[]>(SEND_TO_TVE_FINISH,{detail:videos}));
 return videos.length;
}
