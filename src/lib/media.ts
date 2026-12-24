import { convertFileSrc, invoke, isTauri } from '@tauri-apps/api/core';
import type { JobStatus } from './jobs';
export type MediaKind = 'image'|'video'|'audio';
export interface MediaEntry {name:string;path:string;kind:'directory'|'file';symlink:boolean;media:MediaKind|null;size:number;modified:number}
export interface MediaListing {path:string;parent:string|null;entries:MediaEntry[];truncated:boolean}
/** What a tab can show: a browsable URL plus its kind. Browser drops use revocable blob URLs. */
export interface MediaItem {name:string;src:string;media:MediaKind;path?:string}
export interface MediaDeletion {deleted:string[];failed:string[];errors?:string[];deletedVideoSourceIds?:string[]}
/** Explicit confirmation is owned by the caller. Native code authorizes every path. */
/** Windows keeps a played file's name blocked (even after a successful native delete)
 * while a live <video>/<audio> still holds its stream; release matching previews first. */
function releasePreviews(paths:string[]){
 const urls=paths.map(p=>convertFileSrc(p));
 for(const el of document.querySelectorAll<HTMLMediaElement>('video,audio')){
  const src=el.getAttribute('src');
  if(src&&urls.some(url=>src===url||src.startsWith(`${url}?`))){el.pause();el.removeAttribute('src');el.load();}
 }
}
const strings=(v:unknown)=>Array.isArray(v)&&v.every(x=>typeof x==='string');
export interface MediaTrashReport {trashed:string[];failed:string[];unavailable:string[];errors:string[];deletedVideoSourceIds:string[]}
/** Move confirmed owned files to the OS trash. `unavailable` files (no trash on that drive) are untouched. */
export async function trashMedia(paths:string[]):Promise<MediaTrashReport> {
 releasePreviews(paths);
 const report=await invoke<MediaTrashReport>('native_media_trash',{paths});
 const known=new Set(paths);
 if(!report||![report.trashed,report.failed,report.unavailable,report.errors,report.deletedVideoSourceIds].every(strings)||
  [...report.trashed,...report.failed,...report.unavailable].some(p=>!known.has(p))||
  report.trashed.length+report.failed.length+report.unavailable.length!==paths.length)throw new Error('Invalid native trash response');
 if(report.trashed.length)window.dispatchEvent(new CustomEvent<MediaDeletion>('deas-media-deleted',{detail:{deleted:report.trashed,failed:report.failed,errors:report.errors,deletedVideoSourceIds:report.deletedVideoSourceIds}}));
 return report;
}
export interface TrashEntry {id:string;original:string;deleted:string;size:number;media:MediaKind}
export async function listTrash():Promise<{supported:boolean;entries:TrashEntry[]}> {
 const listing=await invoke<{supported:boolean;entries:TrashEntry[]}>('native_media_trash_list');
 if(!listing||typeof listing.supported!=='boolean'||!Array.isArray(listing.entries)||listing.entries.some(e=>typeof e?.id!=='string'||typeof e.original!=='string'||typeof e.deleted!=='string'))throw new Error('Invalid native trash listing');
 return listing;
}
/** Restored files reappear; browsers listen for `deas-media-restored` to re-list. */
export async function restoreTrash(ids:string[]):Promise<{restored:string[];failed:string[];errors:string[]}> {
 const report=await invoke<{restored:string[];failed:string[];errors:string[]}>('native_media_trash_restore',{ids});
 if(!report||![report.restored,report.failed,report.errors].every(strings))throw new Error('Invalid native restore response');
 if(report.restored.length)window.dispatchEvent(new CustomEvent<{paths:string[]}>('deas-media-restored',{detail:{paths:report.restored}}));
 return report;
}
export const openTrash=()=>invoke('native_media_trash_open');
/** Permanent deletion (explicit opt-in or trash-unavailable fallback). */
export async function deleteMedia(paths:string[]):Promise<MediaDeletion> {
 releasePreviews(paths);
 const report=await invoke<MediaDeletion>('native_media_delete',{paths});
 if(!report||!Array.isArray(report.deleted)||!Array.isArray(report.failed)||
  (report.deletedVideoSourceIds!==undefined&&(!Array.isArray(report.deletedVideoSourceIds)||report.deletedVideoSourceIds.length>report.deleted.length||report.deletedVideoSourceIds.some(id=>typeof id!=='string'||!/^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/.test(id))))||
  (report.errors!==undefined&&(!Array.isArray(report.errors)||report.errors.length>report.failed.length||report.errors.some(error=>typeof error!=='string'||error.length>131072)))||
  [...report.deleted,...report.failed].length!==paths.length||
  new Set([...report.deleted,...report.failed]).size!==paths.length||
  [...report.deleted,...report.failed].some(path=>typeof path!=='string'||!paths.includes(path)))throw new Error('Invalid native media deletion response');
 if(report.deleted.length)window.dispatchEvent(new CustomEvent<MediaDeletion>('deas-media-deleted',{detail:report}));
 return report;
}
export interface MediaRelocation {oldPath:string;path:string;starred?:boolean}
/** Fired only after native move/reference repair succeeds; hosts repair their retained selections/jobs. */
export async function starMedia(path:string,unstar=false):Promise<MediaRelocation> {
 const result=await invoke<MediaRelocation>(unstar?'native_media_unstar':'native_media_star',{path});
 if(!result||result.oldPath!==path||typeof result.path!=='string')throw new Error('Invalid native media relocation');
 window.dispatchEvent(new CustomEvent<MediaRelocation>('deas-media-relocated',{detail:{...result,starred:!unstar}}));
 return result;
}
export interface CleanExport {path:string;size:number}
/** Native Save As strips metadata; replacing an existing file (including the source) needs separate confirmation. Null means cancelled. */
export const exportWithoutMetadata=(path:string,title:string,replace?:{title:string;message:string})=>invoke<CleanExport|null>('native_media_export_clean',{path,title,...(replace?{replaceTitle:replace.title,replaceMessage:replace.message}:{})});
export interface MediaMove {oldPath:string;path:string;starred:boolean}
export interface MediaMoveReport {moved:MediaMove[];failed:{path:string;error:string}[]}
export interface MediaFolderRename extends MediaMoveReport {path:string;left:boolean}
const validMoves=(value:unknown,known?:(path:string)=>boolean):value is MediaMoveReport=>{
 const r=value as MediaMoveReport;
 return !!r&&Array.isArray(r.moved)&&Array.isArray(r.failed)&&
  r.moved.every(m=>typeof m?.oldPath==='string'&&typeof m.path==='string'&&typeof m.starred==='boolean'&&(!known||known(m.oldPath)))&&
  r.failed.every(f=>typeof f?.path==='string'&&typeof f.error==='string'&&(!known||known(f.path)));
};
/** Every moved file fires the usual relocation event, so queues, history, stars and selections follow it. */
const announce=(moves:MediaMove[])=>{for(const move of moves)if(move.oldPath!==move.path)window.dispatchEvent(new CustomEvent<MediaRelocation>('deas-media-relocated',{detail:move}));};
/** Move owned Output files into a folder below raw/ or starred/ (native no-clobber, per-file report). */
export async function moveMedia(paths:string[],folder:string):Promise<MediaMoveReport> {
 const report=await invoke<MediaMoveReport>('native_media_move',{paths,folder});
 const known=new Set(paths);
 if(!validMoves(report,p=>known.has(p))||report.moved.length+report.failed.length>paths.length)throw new Error('Invalid native media move response');
 announce(report.moved);
 return report;
}
export const createMediaFolder=async(parent:string,name:string)=>{const path=await invoke<string>('native_media_folder_create',{parent,name});if(typeof path!=='string')throw new Error('Invalid native folder response');return path;};
/** Rename a user folder; an existing name merges into it. Files move one by one with the usual guarantees. */
export async function renameMediaFolder(path:string,name:string):Promise<MediaFolderRename> {
 const report=await invoke<MediaFolderRename>('native_media_folder_rename',{path,name});
 if(!validMoves(report)||typeof report.path!=='string'||typeof report.left!=='boolean')throw new Error('Invalid native folder rename response');
 announce(report.moved);
 return report;
}
/** Library/Studio → TVE hand-over: the shell opens Studio → TVE and TVE inspects this local video like a picked tile. */
export const SEND_TO_TVE='deas:send-to-tve';
/** TVE Finish → Library → Media: open a file's release editor (L-07 F5b). The request is kept until Library → Media takes it, so it works whether or not that view is mounted yet. */
export const OPEN_RELEASE='deas:open-release';
let pendingRelease:string|null=null;
export function openRelease(path:string){pendingRelease=path;window.dispatchEvent(new CustomEvent<string>(OPEN_RELEASE,{detail:path}));}
export function takePendingRelease():string|null{const path=pendingRelease;pendingRelease=null;return path;}
export function sendToTve(item:MediaItem):boolean {
 if(item.media!=='video'||!item.path)return false;
 window.dispatchEvent(new CustomEvent<MediaItem>(SEND_TO_TVE,{detail:{name:item.name,src:item.src,media:item.media,path:item.path}}));
 return true;
}
export interface CleanExportBatch {folder:string;exported:{source:string;path:string;size:number}[];failed:{source:string;error:string}[]}
/** Native folder dialog, then one clean copy per owned output under a fresh name (never replacing). Null means cancelled. */
export async function exportManyWithoutMetadata(paths:string[],title:string):Promise<CleanExportBatch|null> {
 const batch=await invoke<CleanExportBatch|null>('native_media_export_clean_many',{paths,title});
 if(batch===null)return null;
 const known=new Set(paths);
 if(!batch||typeof batch.folder!=='string'||!Array.isArray(batch.exported)||!Array.isArray(batch.failed)||
  batch.exported.some(e=>!known.has(e?.source)||typeof e.path!=='string'||typeof e.size!=='number')||
  batch.failed.some(f=>!known.has(f?.source)||typeof f.error!=='string')||
  batch.exported.length+batch.failed.length>paths.length)throw new Error('Invalid native batch export response');
 return batch;
}
export function relocatedMediaItem(item:MediaItem,move:MediaRelocation):MediaItem {
 return sameMediaPath(item.path,move.oldPath)?{...item,path:move.path,name:move.path.split(/[\\/]/).at(-1)??item.name,src:isTauri()?convertFileSrc(move.path):move.path}:item;
}
/** Lexical display/matching only; native code owns canonical identity and containment. */
export const normalizedMediaPath=(path:string)=>(/^(?:[A-Za-z]:[\\/]|\\\\|\/\/)/.test(path)?path.replace(/\\/g,'/'):path).replace(/\/+$/,'');
/** Windows: one file can reach the page as `C:\out/raw/a.png` and `C:\out\raw\a.png`; both name it. */
export const sameMediaPath=(a:string|null|undefined,b:string|null|undefined)=>!!a&&!!b&&normalizedMediaPath(a)===normalizedMediaPath(b);
const normalizedMediaSrc=(src:string)=>/\/(?:[A-Za-z](?::|%3A)|%5C)(?:%5C|%2F|[\\/])/i.test(src)?src.replace(/%5C|%2F|\\/gi,'/'):src;
/** The same rule for the display URLs made from those paths. */
export const sameMediaSrc=(a:string|null|undefined,b:string|null|undefined)=>!!a&&!!b&&(a===b||normalizedMediaSrc(a)===normalizedMediaSrc(b));
/** Convert a native location to a ComfyUI-relative name, never a sibling or traversal. */
export function relativeMediaPath(path:string,root:string):string {
 const prefix=normalizedMediaPath(root)+'/';const value=normalizedMediaPath(path);
 const relative=root&&value.startsWith(prefix)?value.slice(prefix.length):'';
 return relative&&!/[\\\x00-\x1f]/.test(relative)&&relative.split('/').every(p=>p&&p!=='.'&&p!=='..')?relative:'';
}
/** Repair location handles only; submitted intent/provenance stays immutable. */
export function relocatedJob(job:JobStatus,root:string,move:MediaRelocation):JobStatus {
 const relative=relativeMediaPath(move.path,root);
 if(!relative)return job;
 const oldRelative=relativeMediaPath(move.oldPath,root);
 const outputs=job.outputs.map(output=>oldRelative&&relativeMediaPath(normalizedMediaPath(root)+'/'+[output.subfolder,output.filename].filter(Boolean).join('/'),root)===oldRelative?{...output,filename:relative.split('/').at(-1)!,subfolder:relative.split('/').slice(0,-1).join('/')}:output);
 return outputs.some((output,index)=>output!==job.outputs[index])?{...job,outputs}:job;
}
/** `depth` 1 = this folder only; deeper levels add files from subfolders with relative names. */
export async function listMedia(path:string,depth=1):Promise<MediaListing> {
 const listing=await invoke<MediaListing>('native_media_list',{path,depth});
 if(typeof listing?.path!=='string'||!Array.isArray(listing.entries))throw new Error('Invalid native media listing');
 return listing;
}
export const describeMedia=(paths:string[])=>invoke<MediaEntry[]>('native_media_describe',{paths});
/** Pasted pictures (clipboard content has no path) saved as new files in the owned Input folder; returns their paths. */
export async function pasteToInput(pictures:Blob[]):Promise<string[]> {
 const d=new Date(),p=(n:number)=>String(n).padStart(2,'0');
 const stamp=`${d.getFullYear()}${p(d.getMonth()+1)}${p(d.getDate())}-${p(d.getHours())}${p(d.getMinutes())}${p(d.getSeconds())}`;
 const paths:string[]=[];
 for(const picture of pictures)paths.push(await invoke<string>('native_media_paste',{bytes:Array.from(new Uint8Array(await picture.arrayBuffer())),stamp}));
 return paths;
}
/** A picture DEAS derived from another one (PNG bytes) is saved as a new file in Input; the native side never overwrites. */
export const saveDerived=async(picture:Blob,name:string)=>invoke<string>('native_media_save_derived',{bytes:Array.from(new Uint8Array(await picture.arrayBuffer())),name});
/** Picture files of a paste event; text fields keep their own paste. */
export const pastedPictures=(event:ClipboardEvent)=>event.target instanceof Element&&event.target.closest('input, textarea, [contenteditable="true"]')?[]:[...(event.clipboardData?.files??[])].filter(f=>f.type.startsWith('image/'));
/** Local paths of files copied in a file manager: `text/uri-list` (file:// URIs) or a plain-text list made only of absolute paths. Ordinary text yields []. */
export function pastedPaths(data:DataTransfer|null|undefined):string[] {
 if(!data)return [];
 const fromUri=(uri:string)=>{try{const u=new URL(uri);if(u.protocol!=='file:')return null;const p=decodeURIComponent(u.pathname);return u.host&&u.host!=='localhost'?`//${u.host}${p}`:/^\/[A-Za-z]:\//.test(p)?p.slice(1):p;}catch{return null;}};
 for(const type of ['text/uri-list','text/plain']){
  let raw='';try{raw=data.getData(type)??'';}catch{/* unavailable type */}
  const lines=raw.split(/\r?\n/).map(l=>l.trim()).filter(l=>l&&!l.startsWith('#'));
  if(!lines.length)continue;
  const paths=lines.map(l=>/^file:/i.test(l)?fromUri(l):/^(?:\/|[A-Za-z]:[\\/]|\\\\)/.test(l)&&!/[\x00-\x1f]/.test(l)?l:null);
  if(paths.every(Boolean))return paths as string[];
 }
 return [];
}
export function itemFromEntry(entry:MediaEntry):MediaItem|null {
 if(entry.kind!=='file'||!entry.media)return null;
 return {name:entry.name,path:entry.path,media:entry.media,src:isTauri()?convertFileSrc(entry.path):entry.path};
}
/** In-app drag of a dock tile (HTML5 DnD); external file drops carry no such entry. */
export const MEDIA_DRAG='application/x-deas-media';
// wry reports OS drop positions in physical pixels on Windows WebView2 but already-logical pixels on Linux WebKitGTK; scaling both by devicePixelRatio misses targets on Linux.
export const dropCssPoint=(p:{x:number;y:number})=>/Windows/i.test(navigator.userAgent)?{x:p.x/window.devicePixelRatio,y:p.y/window.devicePixelRatio}:p;
export const MEDIA_IMAGE_DRAG='application/x-deas-image';
export function dragItem(dt:DataTransfer,item:MediaItem){
 // Default image URIs are intercepted as native file drops by WebKitGTK/Wry.
 dt.clearData();
 dt.setData(MEDIA_DRAG,JSON.stringify(item));
 // Payloads are protected during dragover; the MIME marker keeps image eligibility readable.
 if(item.media==='image'&&item.path)dt.setData(MEDIA_IMAGE_DRAG,'1');
 dt.effectAllowed='copy';
}
export function draggedItem(dt:DataTransfer):MediaItem|null {
 try{const v=JSON.parse(dt.getData(MEDIA_DRAG)||'null');return v&&typeof v.src==='string'&&typeof v.name==='string'&&['image','video','audio'].includes(v.media)?v:null;}catch{return null;}
}
export function itemFromFile(file:File):MediaItem|null {
 const media=file.type.split('/')[0];
 if(media!=='image'&&media!=='video'&&media!=='audio')return null;
 return {name:file.name,media,src:URL.createObjectURL(file)};
}
