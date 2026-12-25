import { useEffect, useState, useMemo } from 'react';
import { readPref } from './preferences';
import type { ModelFileChange } from './models';
import { modelPathKey } from './modelLibrary';
import { reportLibraryError } from '../features/downloads/libraryDiagnostics';
export type ModelAnnotation={favorite?:boolean;notes?:string;tags?:string[]};
export type ModelOrganization=Record<string,ModelAnnotation>;
const organizationPreferenceKeys=['library.local.organization','library.catalog.organization'];
export const validOrganization=(v:unknown):v is ModelOrganization=>!!v&&typeof v==='object'&&!Array.isArray(v)&&Object.entries(v).length<=10000&&Object.entries(v).every(([path,a])=>path.length<=32768&&a&&typeof a==='object'&&(a.favorite===undefined||typeof a.favorite==='boolean')&&(a.notes===undefined||typeof a.notes==='string'&&a.notes.length<=4000)&&(a.tags===undefined||Array.isArray(a.tags)&&a.tags.length<=20&&a.tags.every((tag:unknown)=>typeof tag==='string'&&tag.length<=50)));
/** The environment was moved: what is stored below `from` belongs to the same file below `to`. Unreadable data stays as it is. */
export function moveModelOrganization(from:string,to:string){
 const key=organizationPreferenceKeys[0],plain=(path:string)=>path.replace(/^[\\/]{2}\?[\\/]UNC[\\/]/i,'\\\\').replace(/^[\\/]{2}\?[\\/]/,'').replace(/[\\/]+$/,'');
 const root=plain(from),target=plain(to),current=readPref<ModelOrganization>(key,{},validOrganization);
 const moved=(path:string)=>{const full=plain(path),rest=full.slice(root.length);return /^[\\/]/.test(rest)&&modelPathKey(full.slice(0,root.length))===modelPathKey(root)?target+rest:null;};
 const entries=Object.entries(current).map(([path,value])=>({path:moved(path),old:path,value}));
 if(!root||!entries.some(e=>e.path))return;
 // A file may already have an entry at the new place: it keeps what the moved one does not say.
 const next:ModelOrganization=Object.fromEntries(entries.filter(e=>!e.path).map(e=>[e.old,e.value]));
 const there=new Map(Object.keys(next).map(path=>[modelPathKey(path),path]));
 for(const {path,value} of entries)if(path){const at=there.get(modelPathKey(path))??path;next[at]={...next[at],...value};there.set(modelPathKey(path),at);}
 try{localStorage.setItem('deas.pref.'+key,JSON.stringify(next));}catch{reportLibraryError('organization');}
 window.dispatchEvent(new Event('deas:model-organization'));
}
export function useModelOrganization(scope:'local'|'catalog'='local'){
 const key=organizationPreferenceKeys[scope==='catalog'?1:0],changed=scope==='catalog'?'deas:catalog-organization':'deas:model-organization';
 const identityKey=scope==='catalog'?(identity:string)=>identity:modelPathKey;
 const [organization,setOrganization]=useState(()=>readPref(key,{},validOrganization));const [error,setError]=useState(false);
 useEffect(()=>{setOrganization(readPref(key,{},validOrganization));setError(false);const receive=(event:Event)=>{if(event instanceof StorageEvent&&event.key!=='deas.pref.'+key)return;setOrganization(readPref(key,{},validOrganization));};window.addEventListener(changed,receive);window.addEventListener('storage',receive);return()=>{window.removeEventListener(changed,receive);window.removeEventListener('storage',receive);};},[key,changed]);
 const save=(next:ModelOrganization)=>{try{if(!validOrganization(next))throw new Error('Invalid organization');localStorage.setItem('deas.pref.'+key,JSON.stringify(next));setOrganization(next);setError(false);window.dispatchEvent(new Event(changed));return true;}catch{setError(true);reportLibraryError('organization');return false;}};
 const annotate=(path:string,patch:ModelAnnotation)=>{if(!path)return false;const current=readPref(key,organization,validOrganization);const existing=Object.keys(current).find(p=>identityKey(p)===identityKey(path))??path;return save({...current,[existing]:{...current[existing],...patch}});};
 // Explicit set/unset makes mixed selections predictable and uses one preference write.
 const setFavorites=(paths:string[],favorite:boolean)=>{const current=readPref(key,organization,validOrganization),next={...current};const existing=new Map(Object.keys(current).map(path=>[identityKey(path),path]));for(const path of paths.filter(Boolean)){const normalized=identityKey(path),target=existing.get(normalized)??path;next[target]={...next[target],favorite};existing.set(normalized,target);}return paths.some(Boolean)?save(next):true;};
 const applyFileChanges=(changes:ModelFileChange[])=>{
  const current=readPref(key,organization,validOrganization),next={...current};
  const existing=new Map(Object.keys(current).map(path=>[identityKey(path),path]));
  let changed=false;
  for(const {old,path} of changes){
   const previous=existing.get(identityKey(old));
   if(!previous)continue;
   if(path)next[path]=current[previous];
   delete next[previous];changed=true;
  }
  if(changed)save(next);
 };
 const byPath=useMemo(()=>new Map(Object.entries(organization).map(([p,v])=>[identityKey(p),v])),[organization,scope]);
 const annotation=(path:string)=>byPath.get(identityKey(path));
 const isFavorite=(path:string)=>!!path&&!!annotation(path)?.favorite;
 const toggleFavorite=(path:string)=>annotate(path,{favorite:!isFavorite(path)});
 return {organization,annotation,annotate,isFavorite,toggleFavorite,setFavorites,applyFileChanges,error};
}
