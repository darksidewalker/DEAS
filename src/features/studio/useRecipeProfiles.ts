import { useCallback, useEffect, useRef, useState } from 'react';
import type { JobStatus } from '../../lib/jobs';
import type { LocalModel } from '../../lib/models';
import { usePref } from '../../lib/preferences';
import { areRecipeProfiles, modelStamps, profileInUse, profileIntent, profilePaths, profileStamp, type ProfileSelection, type RecipeProfile } from '../../lib/recipeProfiles';

/**
 * Saved recipe profiles with the evidence Generate gives them: *requirements checked* when every Run gate is green with the profile's
 * own files selected, *ran* when a job made from it finished. Both are bound to the file stamps, so a replaced model or companion
 * drops the profile back to *configured* until it is checked again.
 */
export function useRecipeProfiles({native,endpoint,models,selection,ready,jobs}:{native:boolean;endpoint:string;models:readonly LocalModel[];selection:ProfileSelection;ready:boolean;jobs:readonly JobStatus[]}){
 const [profiles,setProfiles]=usePref<RecipeProfile[]>('studio.recipeProfiles',[],areRecipeProfiles);
 const [stamps,setStamps]=useState<ReadonlyMap<string,string|null>>(new Map());
 const inUse=profiles.find(p=>profileInUse(p,selection));
 const latest=useRef({models,profiles});latest.current={models,profiles};
 const turn=useRef(0);
 const readStamps=useCallback(async()=>{
  const {models,profiles}=latest.current;
  const paths=[...new Set(profiles.flatMap(p=>profilePaths(p,models).flatMap(f=>f.path?[f.path]:[])))];
  if(!native||!paths.length)return new Map<string,string|null>();
  const mine=++turn.current,values=await modelStamps(paths);
  const map=new Map(paths.map((path,i)=>[path,values[i]??null]));
  if(mine===turn.current)setStamps(map);
  return map;
 },[native]);
 const files=profiles.map(p=>JSON.stringify(profilePaths(p,models))).join('\n');
 useEffect(()=>{if(files)void readStamps().catch(()=>{/* Native reports it; the profile stays unchecked. */});},[files,readStamps]);
 const patch=useCallback((id:string,change:Partial<RecipeProfile>)=>setProfiles(old=>old.map(p=>p.id===id?{...p,...change}:p)),[setProfiles]);
 // Requirements: Generate's own gates decide, read against the files as they are now.
 useEffect(()=>{
  if(!ready||!inUse||!native)return;
  let live=true;
  void readStamps().then(map=>{
   const now=profileStamp(inUse,latest.current.models,map);
   if(live&&now&&(inUse.checked?.files!==now||inUse.checked.endpoint!==endpoint))patch(inUse.id,{checked:{files:now,endpoint}});
  }).catch(()=>{});
  return()=>{live=false;};
 },[ready,inUse?.id,files,endpoint,native]); // eslint-disable-line react-hooks/exhaustive-deps
 // Runs: the files are stamped when the job is first seen at work and again when it has finished; only the same files count.
 const running=useRef(new Map<string,Promise<[string,string][]>>());
 useEffect(()=>{
  const stampAll=async(list:readonly RecipeProfile[]):Promise<[string,string][]>=>{const map=await readStamps();return list.flatMap(p=>{const s=profileStamp(p,latest.current.models,map);return s?[[p.id,s] as [string,string]]:[];});};
  for(const job of jobs){
   const known=running.current.get(job.id);
   if(!known){
    if(!job.intent||!['queued','running'].includes(job.state))continue;
    const intent=job.intent,match=profiles.filter(p=>profileIntent(p,intent));
    if(match.length)running.current.set(job.id,stampAll(match).catch(()=>[]));
   }else if(job.state==='succeeded'){
    running.current.delete(job.id);
    void known.then(async before=>{
     const after=new Map(await stampAll(latest.current.profiles.filter(p=>before.some(b=>b[0]===p.id))));
     for(const [id,stamp] of before)if(after.get(id)===stamp)patch(id,{ran:{files:stamp,at:Date.now()}});
    }).catch(()=>{});
   }else if(['failed','cancelled'].includes(job.state))running.current.delete(job.id);
  }
 },[jobs]); // eslint-disable-line react-hooks/exhaustive-deps
 return {profiles,setProfiles,stamps,inUse,readStamps};
}
