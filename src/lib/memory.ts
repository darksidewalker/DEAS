import { invoke, isTauri } from '@tauri-apps/api/core';

/** The memory words of the guard file (Backend → Memory); absent = the shipped posture. */
export interface MemoryWords { freeOnRenderComplete:boolean; freeOnQueueEnd:boolean; ramWatchdog:boolean }
/** Shipped defaults: free after each render OFF, free at Agent-API queue end ON, RAM watchdog ON (auto). */
export const memoryDefaults:MemoryWords={freeOnRenderComplete:false,freeOnQueueEnd:true,ramWatchdog:true};
export const memoryWordsOf=(raw:Partial<Record<keyof MemoryWords,unknown>>|null|undefined):MemoryWords=>({
 freeOnRenderComplete:typeof raw?.freeOnRenderComplete==='boolean'?raw.freeOnRenderComplete:memoryDefaults.freeOnRenderComplete,
 freeOnQueueEnd:typeof raw?.freeOnQueueEnd==='boolean'?raw.freeOnQueueEnd:memoryDefaults.freeOnQueueEnd,
 ramWatchdog:typeof raw?.ramWatchdog==='boolean'?raw.ramWatchdog:memoryDefaults.ramWatchdog,
});

/** "Free RAM/VRAM now": ComfyUI's /free with unload_models + free_memory on the running owned backend.
 * Resolves to an error text, or '' when the backend acknowledged. */
export async function freeMemoryNow():Promise<string>{
 if(!isTauri())return 'Native backend unavailable';
 try{await invoke('native_free_memory');return '';}
 catch(error){return error instanceof Error?error.message:String(error);}
}
