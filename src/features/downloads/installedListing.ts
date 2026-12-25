import { MODEL_LIBRARY_UPDATED,patchModels,modelPathKey,type ModelLibraryUpdate,publishModelLibrary,refreshModelPreviews } from '../../lib/modelLibrary';
import { scanModels, type LocalModel, type ModelRefreshScope } from '../../lib/models';
import { reportLibraryError } from './libraryDiagnostics';

// One folder's listing for this app session. Never persist model metadata or cache
// execution admission: generation continues to use the native validation paths.
let listing: {root:string; models:LocalModel[]|null; pending?:Promise<LocalModel[]>; quiet?:boolean; updates?:LocalModel[][]; completedFetch?:{id:string;reload:Promise<LocalModel[]>}}|undefined;

export function loadInstalledListing(root:string, refresh=false, reloadIndex=false, scope?:ModelRefreshScope, quiet=false):Promise<LocalModel[]> {
 if(listing?.root!==root)listing={root,models:null};
 const entry=listing;
 // A background check never holds back the list that is already known.
 if(entry.pending)return entry.quiet&&!refresh&&!reloadIndex&&entry.models?Promise.resolve(entry.models):entry.pending;
 if(!refresh&&!reloadIndex&&entry.models!==null)return Promise.resolve(entry.models);
 entry.updates=[];entry.quiet=quiet;
 entry.pending=(scope?scanModels(root,[],refresh,scope):scanModels(root,[],refresh)).then(value=>{
  const revisions=new Map(entry.models?.map(model=>[modelPathKey(model.path),model.previewRevision]));
  const previous=value.map(model=>({...model,previewRevision:revisions.get(modelPathKey(model.path))}));
  const patched=entry.updates!.reduce(patchModels,previous);
  const inScope=(model:LocalModel)=>!scope||
   (scope.category==='models'?['checkpoints','diffusion_models'].includes(model.category):model.category===scope.category)&&
   (!scope.folder||model.name.replace(/\\/g,'/').startsWith(scope.folder+'/'));
  const fresh=refresh&&!quiet?new Map(refreshModelPreviews(patched.filter(inScope)).map(model=>[model.path,model])):null;
  const models=fresh?patched.map(model=>fresh.get(model.path)??model):patched;
  const changed=!quiet||!entry.models||listingKey(entry.models)!==listingKey(models);
  entry.models=models;
  if(listing===entry&&(refresh||reloadIndex)&&changed)publishModelLibrary({root,models});
  return models;
 }).catch(error=>{reportLibraryError('listing');throw error;}).finally(()=>{entry.pending=undefined;entry.updates=undefined;entry.quiet=undefined;});
 return entry.pending;
}

export function reloadAfterFetch(root:string,id:string):Promise<LocalModel[]> {
 if(listing?.root!==root)return loadInstalledListing(root,false,true);
 const entry=listing;
 if(entry.completedFetch?.id===id)return entry.completedFetch.reload.then(models=>entry.models??models);
 const reload=Promise.resolve(entry.pending).catch(()=>{}).then(()=>
  listing===entry?loadInstalledListing(root,false,true):entry.models??[]);
 entry.completedFetch={id,reload};
 return reload.catch(error=>{
  if(entry.completedFetch?.id===id)entry.completedFetch=undefined;
  throw error;
 });
}

/** Where a finished download landed, relative to the models root: one category/folder,
 * the whole library ('all') or nothing to rescan ('outside', e.g. workflows or a custom folder). */
export function downloadRefreshScope(root:string,target:string):ModelRefreshScope|'all'|'outside' {
 const norm=(path:string)=>path.replace(/\\/g,'/').replace(/\/+$/,'');
 const base=norm(root),dest=norm(target);
 if(!base||!dest||dest.length<base.length||modelPathKey(dest.slice(0,base.length))!==modelPathKey(base))return 'outside';
 const rest=dest.slice(base.length);
 if(rest&&!rest.startsWith('/'))return 'outside';
 const parts=rest.split('/').filter(Boolean);
 if(!parts.length)return 'all';
 return {category:parts[0],...(parts.length>1?{folder:parts.slice(1).join('/')}:{})};
}

// One refresh per stop of a download job for this app session, run one after another. A resumed
// job keeps its id and stops again with more files, so the number of placed files counts too.
const refreshedDownloads=new Set<string>();
let downloadRefresh:Promise<unknown>=Promise.resolve();
export function claimDownloadRefresh(jobId:string,completed:number){const key=`${jobId}:${completed}`;if(refreshedDownloads.has(key))return false;refreshedDownloads.add(key);return true;}
/** Re-reads the folders that finished downloads wrote to, so Library and Studio list the new files without a restart.
 * Scoped where possible; a scope the index cannot serve (first run, unknown category) falls back to one full refresh. */
export function refreshAfterDownloads(root:string,targets:string[]):Promise<LocalModel[]>|null {
 const plans=targets.map(target=>downloadRefreshScope(root,target)).filter(plan=>plan!=='outside');
 if(!root||!plans.length)return null;
 const scopes=[...new Map(plans.filter((plan):plan is ModelRefreshScope=>plan!=='all').map(scope=>[JSON.stringify(scope),scope])).values()];
 const full=plans.includes('all')||scopes.length>4;
 const run=async()=>{
  if(listing?.root===root&&listing.pending)await listing.pending.catch(()=>{});
  if(full)return loadInstalledListing(root,true);
  let models:LocalModel[]=[];
  for(const scope of scopes){
   try{models=await loadInstalledListing(root,true,false,scope);}
   catch{return loadInstalledListing(root,true);}
  }
  return models;
 };
 const next=downloadRefresh.then(run,run);
 downloadRefresh=next.catch(()=>{});
 return next;
}

/** One listing as a comparable value: file order and cover refresh marks are not changes. */
const listingKey=(models:LocalModel[])=>JSON.stringify(models.map(({previewRevision:_,...model})=>model).sort((a,b)=>a.path<b.path?-1:a.path>b.path?1:0));

/** Re-reads all model folders in the background. Library and Studio keep the saved list meanwhile and
 * hear about it only when files were added, changed, moved or deleted outside DEAS. */
export function refreshModelIndex(root:string,extraRoots:string[]=[]):Promise<void> {
 const run=async()=>{
  if(listing?.root===root&&listing.pending)await listing.pending.catch(()=>{});
  await loadInstalledListing(root);
  await loadInstalledListing(root,true,false,undefined,true);
  if(!extraRoots.length)return;
  // Studio's list with extra folders has its own saved index; the last read picks up edits made meanwhile.
  try{
   const before=await scanModels(root,extraRoots);
   await scanModels(root,extraRoots,true);
   const complete=await scanModels(root,extraRoots);
   if(listingKey(before)!==listingKey(complete))publishModelLibrary({root,complete});
  }catch(error){reportLibraryError('listing');throw error;}
 };
 const next=downloadRefresh.then(run,run);
 downloadRefresh=next.catch(()=>{});
 return next;
}
const checkedRoots=new Set<string>();
/** Once per app session and set of model folders. */
export function refreshModelIndexAtStart(root:string,extraRoots:string[]=[]) {
 const key=JSON.stringify([root,...extraRoots]);
 if(checkedRoots.has(key))return;
 checkedRoots.add(key);
 // The failure is already in Logs; the saved list stays usable.
 void refreshModelIndex(root,extraRoots).catch(()=>{});
}

export function rememberInstalledListing(root:string, models:LocalModel[]) {
 if(listing?.root===root)listing.models=models;
}

export function clearInstalledListing() { listing=undefined; refreshedDownloads.clear(); checkedRoots.clear(); downloadRefresh=Promise.resolve(); }

// Edit meta can be used from Studio while Library is unmounted.
if(typeof window!=='undefined')window.addEventListener('deas:model-family-changed',event=>{
 const model=(event as CustomEvent<LocalModel>).detail;
 listing?.updates?.push([model]);
 if(listing?.models)listing.models=listing.models.map(old=>old.path===model.path?{...model,addedAt:old.addedAt,localPreview:model.localPreview??old.localPreview}:old);
});

if(typeof window!=='undefined')window.addEventListener(MODEL_LIBRARY_UPDATED,event=>{const change=(event as CustomEvent<ModelLibraryUpdate>).detail;if(listing&&change.updates&&modelPathKey(listing.root)===modelPathKey(change.root)){listing.updates?.push(change.updates);if(listing.models)listing.models=patchModels(listing.models,change.updates);}});
