import { beforeEach,expect,it,vi } from 'vitest';
import { scanModels,type LocalModel } from '../../lib/models';
import { claimDownloadRefresh,clearInstalledListing,downloadRefreshScope,loadInstalledListing,refreshAfterDownloads,refreshModelIndex,refreshModelIndexAtStart,reloadAfterFetch } from './installedListing';
import { MODEL_LIBRARY_UPDATED,applyLibraryUpdate,publishModelLibrary } from '../../lib/modelLibrary';
vi.mock('../../lib/models',()=>({scanModels:vi.fn()}));
const model:LocalModel={category:'loras',name:'style.pt',path:'/m/loras/style.pt',size:1,info:null};
beforeEach(()=>{clearInstalledListing();vi.mocked(scanModels).mockReset().mockResolvedValue([model]);});
it.each([false,true])('replays family updates received during a deferred scan (refresh=%s)',async refresh=>{
 if(refresh)await loadInstalledListing('/m');
 let finish!:(models:LocalModel[])=>void;
 vi.mocked(scanModels).mockImplementationOnce(()=>new Promise(resolve=>{finish=resolve;}));
 const pending=loadInstalledListing('/m',refresh);
 const receive=vi.fn();window.addEventListener(MODEL_LIBRARY_UPDATED,receive);
 try{
  publishModelLibrary({root:'/other',updates:[{...model,family:'wrong-root'}]});
  publishModelLibrary({root:'/m',updates:[{...model,family:'anima'}]});
  publishModelLibrary({root:'/m',updates:[{...model,family:'sdxl'}]});
  receive.mockClear();finish([model]);
  const result=await pending;
  expect(result[0].family).toBe('sdxl');
  expect(await loadInstalledListing('/m')).toBe(result);
  if(refresh){expect(receive).toHaveBeenCalledTimes(1);expect((receive.mock.calls[0][0] as CustomEvent).detail.models).toBe(result);}
  else expect(receive).not.toHaveBeenCalled();
 }finally{window.removeEventListener(MODEL_LIBRARY_UPDATED,receive);}
});
it('replays a metadata-editor family update received during a deferred refresh',async()=>{
 await loadInstalledListing('/m');
 let finish!:(models:LocalModel[])=>void;
 vi.mocked(scanModels).mockImplementationOnce(()=>new Promise(resolve=>{finish=resolve;}));
 const pending=loadInstalledListing('/m',true);
 window.dispatchEvent(new CustomEvent('deas:model-family-changed',{detail:{...model,family:'anima'}}));
 finish([model]);
 expect((await pending)[0].family).toBe('anima');
 expect((await loadInstalledListing('/m'))[0].family).toBe('anima');
});
it('does not broadcast a refresh invalidated by a newer listing',async()=>{
 await loadInstalledListing('/m');
 let finish!:(models:LocalModel[])=>void;
 vi.mocked(scanModels).mockImplementationOnce(()=>new Promise(resolve=>{finish=resolve;}));
 const pending=loadInstalledListing('/m',true);
 clearInstalledListing();
 const updated={...model,family:'anima'};
 vi.mocked(scanModels).mockResolvedValueOnce([updated]);
 const current=await loadInstalledListing('/m');
 const receive=vi.fn();window.addEventListener(MODEL_LIBRARY_UPDATED,receive);
 try{finish([model]);await pending;expect(receive).not.toHaveBeenCalled();expect(await loadInstalledListing('/m')).toBe(current);}
 finally{window.removeEventListener(MODEL_LIBRARY_UPDATED,receive);}
});
it('reuses tab snapshots and broadcasts explicit refresh/index reload without another scan',async()=>{
 const receive=vi.fn();window.addEventListener(MODEL_LIBRARY_UPDATED,receive);
 try{await loadInstalledListing('/m');await loadInstalledListing('/m');expect(scanModels).toHaveBeenCalledTimes(1);expect(receive).not.toHaveBeenCalled();const refreshed=await loadInstalledListing('/m',true);expect(refreshed[0].previewRevision).toBeGreaterThan(0);expect(receive).toHaveBeenCalledTimes(1);expect(scanModels).toHaveBeenLastCalledWith('/m',[],true);const reloaded=await reloadAfterFetch('/m','fixture-job');expect(reloaded[0].previewRevision).toBe(refreshed[0].previewRevision);expect(receive).toHaveBeenCalledTimes(2);
 expect(await reloadAfterFetch('/m','fixture-job')).toBe(reloaded);
 const updated={...model,family:'anima'};publishModelLibrary({root:'/m',updates:[updated]});expect((await loadInstalledListing('/m'))[0].family).toBe('anima');expect(scanModels).toHaveBeenCalledTimes(3);
 }finally{window.removeEventListener(MODEL_LIBRARY_UPDATED,receive);}
});

it('only invalidates preview URLs within a scoped refresh',async()=>{
 const selected={...model,name:'style/a.pt',path:'/m/loras/style/a.pt'};
 const outside={...model,name:'other/b.pt',path:'/m/loras/other/b.pt'};
 vi.mocked(scanModels).mockResolvedValue([selected,outside]);
 const full=await loadInstalledListing('/m',true);
 const scope={category:'loras',folder:'style'};
 const result=await loadInstalledListing('/m',true,false,scope);
 expect(scanModels).toHaveBeenLastCalledWith('/m',[],true,scope);
 expect(result[0].previewRevision).toBeGreaterThan(full[0].previewRevision!);
 expect(result[1].previewRevision).toBe(full[1].previewRevision);
});
it('maps a finished download folder to a refresh scope under the models root',()=>{
 expect(downloadRefreshScope('/m','/m/loras')).toEqual({category:'loras'});
 expect(downloadRefreshScope('/m/','/m/loras/Krea2/style/')).toEqual({category:'loras',folder:'Krea2/style'});
 expect(downloadRefreshScope('/m','/m')).toBe('all');
 expect(downloadRefreshScope('/m','/models/loras')).toBe('outside');
 expect(downloadRefreshScope('/m','/env/ComfyUI/user/default/workflows')).toBe('outside');
 expect(downloadRefreshScope('/m','')).toBe('outside');
 expect(downloadRefreshScope('C:\\AI\\models','c:/ai/MODELS/loras\\Style')).toEqual({category:'loras',folder:'Style'});
});
it('refreshes each finished download folder once, scoped, and publishes the new listing',async()=>{
 await loadInstalledListing('/m');
 const added={...model,name:'new.pt',path:'/m/loras/new.pt'};
 vi.mocked(scanModels).mockResolvedValue([model,added]);
 const receive=vi.fn();window.addEventListener(MODEL_LIBRARY_UPDATED,receive);
 try{
  expect(claimDownloadRefresh('job-1',1)).toBe(true);expect(claimDownloadRefresh('job-1',1)).toBe(false);
  expect(refreshAfterDownloads('/m',['/elsewhere/workflows'])).toBeNull();
  const models=await refreshAfterDownloads('/m',['/m/loras','/m/loras','/elsewhere'])!;
  expect(vi.mocked(scanModels).mock.calls.at(-1)).toEqual(['/m',[],true,{category:'loras'}]);
  expect(vi.mocked(scanModels).mock.calls.filter(call=>call[2])).toHaveLength(1);
  expect(models.map(m=>m.path)).toEqual(['/m/loras/style.pt','/m/loras/new.pt']);
  expect((receive.mock.calls.at(-1)![0] as CustomEvent).detail.models.map((m:LocalModel)=>m.path)).toContain('/m/loras/new.pt');
  expect(await loadInstalledListing('/m')).toBe(models);
 }finally{window.removeEventListener(MODEL_LIBRARY_UPDATED,receive);}
});
it('falls back to one full refresh when the index cannot serve the scoped refresh',async()=>{
 vi.mocked(scanModels).mockImplementation(async(_root,_extra,_refresh,scope)=>{if(scope)throw new Error('Refresh all models once');return [model];});
 const models=await refreshAfterDownloads('/m',['/m/loras/new'])!;
 expect(models).toEqual([expect.objectContaining({path:model.path})]);
 expect(vi.mocked(scanModels).mock.calls.map(call=>call[3]??'full')).toEqual([{category:'loras',folder:'new'},'full']);
});

it('the start check keeps the saved list usable and reports only real changes, once per folder set',async()=>{
 const deleted={...model,category:'loras',name:'gone.safetensors',path:'/m/loras/gone.safetensors'};
 let finish!:(models:LocalModel[])=>void;const receive=vi.fn();
 vi.mocked(scanModels).mockImplementation((_root,_extra,refresh)=>refresh?new Promise(resolve=>{finish=resolve;}):Promise.resolve([model,deleted]));
 window.addEventListener(MODEL_LIBRARY_UPDATED,receive);
 try{
  refreshModelIndexAtStart('/m');refreshModelIndexAtStart('/m');
  await vi.waitFor(()=>expect(scanModels).toHaveBeenLastCalledWith('/m',[],true));
  // Library opened during the check: the saved list, no waiting.
  expect(await loadInstalledListing('/m')).toHaveLength(2);
  finish([model]);
  await vi.waitFor(()=>expect(receive).toHaveBeenCalledTimes(1));
  expect((receive.mock.calls[0][0] as CustomEvent).detail.models.map((m:LocalModel)=>m.path)).toEqual([model.path]);
  expect(await loadInstalledListing('/m')).toHaveLength(1);
  expect(vi.mocked(scanModels).mock.calls.filter(call=>call[2])).toHaveLength(1);
  // Nothing changed: no event, no cover reload.
  vi.mocked(scanModels).mockResolvedValue([model]);await refreshModelIndex('/m');
  expect(receive).toHaveBeenCalledTimes(1);
  expect((await loadInstalledListing('/m'))[0].previewRevision).toBeUndefined();
 }finally{window.removeEventListener(MODEL_LIBRARY_UPDATED,receive);}
});

it('extra model folders are checked too and replace the whole Studio list',async()=>{
 const extra={...model,name:'extra.safetensors',path:'/x/loras/extra.safetensors'};let refreshed=false;const receive=vi.fn();
 vi.mocked(scanModels).mockImplementation(async(_root,extraRoots,refresh)=>{if(!extraRoots?.length)return [model];if(refresh)refreshed=true;return refreshed?[model]:[model,extra];});
 window.addEventListener(MODEL_LIBRARY_UPDATED,receive);
 try{
  await refreshModelIndex('/m',['/x']);
  expect(receive).toHaveBeenCalledTimes(1);
  const change=(receive.mock.calls[0][0] as CustomEvent).detail;
  expect(change.models).toBeUndefined();
  expect(applyLibraryUpdate([model,extra],change)).toEqual([model]);
 }finally{window.removeEventListener(MODEL_LIBRARY_UPDATED,receive);}
});
