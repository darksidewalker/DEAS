import { invoke } from '@tauri-apps/api/core';
export interface Folders { models?:string; input?:string; output?:string; extraModels?:string[]; /** Split deployment (PLAN B-17b): LAN listen address; absent = loopback. */ listen?:string; /** Split deployment (PLAN B-17b): pairing token sent as X-DEAS-Token. */ pairToken?:string; /** Split deployment (PLAN B-17b): serve over TLS with the bundled self-signed certificate. */ tls?:boolean }
export const readFolders=(root:string)=>invoke<Folders>('native_settings_read',{root});
/** An empty `extraModels` list is the schema default; omit it so saved payloads stay byte-identical to the pre-extras shape. */
const payload=(folders:Folders)=>{const out:Partial<Folders>={models:folders.models,input:folders.input,output:folders.output};const extra=folders.extraModels?.filter(Boolean);if(extra&&extra.length)out.extraModels=extra;if(folders.listen&&folders.listen.trim())out.listen=folders.listen.trim();if(folders.pairToken&&folders.pairToken.trim())out.pairToken=folders.pairToken.trim();if(folders.tls)out.tls=true;return out;};
export const writeFolders=(root:string,folders:Folders)=>invoke<Folders>('native_settings_write',{root,folders:payload(folders)});
export interface FolderMoveReport { folders:Folders; movedFiles:number; warnings:string[] }
export const moveFolders=(root:string,folders:Folders)=>invoke<FolderMoveReport>('native_settings_move',{root,folders:payload(folders),confirmed:true});
/** Split deployment (PLAN B-17b): the token the interface machine sends to a remote backend. */
export const pairTokenFor=(folders:Folders)=>folders.pairToken?.trim()||null;
export const filesPresent=(paths:string[])=>invoke<boolean[]>('native_files_present',{paths});
