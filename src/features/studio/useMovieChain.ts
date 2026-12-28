import { useEffect, useRef, useState } from 'react';
import type { useI18n } from '../../i18n/I18nProvider';
import type { ContinuityPlan } from '../../lib/continuity';
import type { JobStatus } from '../../lib/jobs';
import type { VideoIntentV1 } from '../../lib/videoIntent';
import { jobOutputPath, type WizardRun } from '../../lib/wizards';
import type { RunQueue } from './useRunQueue';

/** The in-memory Continuity plan a Movie Maker hand-over brought along. */
export interface MoviePlan { n:number; plan:ContinuityPlan; shotIds:string[] }
interface MovieChain { n:number; shotIds:string[]; completed:number; stopped?:boolean }
interface MovieShotJob { n:number; index:number; shotId:string; total:number; intent:VideoIntentV1; last?:JobStatus }
interface MovieChainAbort { n:number; index:number; shotId:string; total:number; error:string; ready?:boolean }
interface MovieChainHost { t:ReturnType<typeof useI18n>['t']; onWizardApplied?:(n:number,error?:string,run?:WizardRun)=>void }

/**
 * Movie Maker's Continuity chain on top of the run queue: the held plan, the running chain, its shots' jobs and the notice for a chain
 * that cannot go on. It has no effects of its own; `useMovieChainObserver` reports to the wizard.
 */
export function useMovieChain(queue:RunQueue,{t,onWizardApplied}:MovieChainHost){
 // Movie Maker chains run on their own in-memory plan: while it is held, the planner, Run all and clip pinning work on it and the user's saved plan is untouched.
 const [moviePlan,setMoviePlan]=useState<MoviePlan|null>(null);
 const moviePlanRef=useRef<MoviePlan|null>(null);
 moviePlanRef.current=moviePlan;
 // Active Movie Maker–owned Continuity chain run (`wizard.run && wizard.continuity`), cleared once the chain finishes or reports why it cannot continue.
 const chain=useRef<MovieChain|null>(null);
 const [abortNotice,setAbortNotice]=useState<MovieChainAbort|null>(null);
 // Jobs of the chain's steps, so each shot's progress and finished clip are reported to Movie Maker (the wizard's own single-job tracking cannot follow a chain).
 const shots=useRef(new Map<string,MovieShotJob>());
 const abort=(n:number,index:number,shotIds:readonly string[],error:string)=>{if(chain.current?.n!==n)return;chain.current=null;setAbortNotice({n,index,shotId:shotIds[index]??shotIds[0]??'',total:shotIds.length,error});};

 /** A hand-over's plan replaces the held one; a hand-over without one releases it. */
 const hold=(n:number,continuity?:{plan:ContinuityPlan;shotIds:readonly string[]})=>{
  const next=continuity?{n,plan:structuredClone(continuity.plan),shotIds:[...continuity.shotIds]}:null;
  moviePlanRef.current=next;setMoviePlan(next);return next;
 };
 /** With `of`, only that hand-over's plan is written; one that replaced it is left alone. */
 const updatePlan=(v:ContinuityPlan|((p:ContinuityPlan)=>ContinuityPlan),of?:number)=>setMoviePlan(m=>m&&(of===undefined||m.n===of)?{...m,plan:typeof v==='function'?v(m.plan):v}:m);
 /** The held plan of hand-over `n`, if it was not replaced or released. Reads the ref, so it is current after an await. */
 const planOf=(n:number)=>moviePlanRef.current?.n===n?moviePlanRef.current.plan:undefined;
 /** The user's release: the chain ends without a notice and the user's own plan is back. */
 const release=()=>{chain.current=null;moviePlanRef.current=null;setMoviePlan(null);};
 /** A new hand-over forgets the previous chain and a notice not yet sent. */
 const reset=()=>{chain.current=null;setAbortNotice(null);};
 /** Starts the held chain at its first shot without a clip: a chain that goes on brings the clips of the shots before it. */
 const start=(n:number,shotIds:readonly string[])=>{
  const from=Math.max(0,moviePlanRef.current?.plan.steps.findIndex(s=>!s.clipId)??0);
  chain.current={n,shotIds:[...shotIds],completed:from};queue.setAutoPlan(true);onWizardApplied?.(n,undefined,{state:'queued',step:{index:from,shotId:shotIds[from]??'',total:shotIds.length}});
 };
 /** The running chain, if the held plan is its own. Reads refs, so it is current after an await. */
 const activeChain=()=>chain.current&&moviePlanRef.current?.n===chain.current.n?chain.current:null;
 const owns=(n:number)=>chain.current?.n===n;
 /** Every shot has its clip. */
 const finish=()=>{chain.current=null;};
 /** A submitted plan step: if it is a movie shot, its job is followed by the observer. */
 const trackShot=(job:JobStatus,intent:VideoIntentV1,index:number)=>{
  if(!moviePlan||!moviePlan.shotIds[index])return;
  const info={n:moviePlan.n,index,shotId:moviePlan.shotIds[index],total:moviePlan.shotIds.length};
  if(job.state==='queued'||job.state==='running'){shots.current.set(job.id,{...info,intent,last:job});onWizardApplied?.(info.n,undefined,{state:job.state,job,step:{index:info.index,shotId:info.shotId,total:info.total}});}else shots.current.set(job.id,{...info,intent});
 };
 /**
  * Stop all, first half (before the native Stop): a chain with a shot job is only marked, so a finished clip is still delivered.
  * The returned second half takes the native reply's jobs and ends a chain none of whose shot jobs is left in it.
  */
 const stopAll=()=>{
  const active=chain.current;
  if(active){
   if([...shots.current.values()].some(m=>m.n===active.n))active.stopped=true;
   else abort(active.n,active.completed,active.shotIds,t('wizards.run.cancelled'));
  }
  return (jobs:readonly JobStatus[])=>{
   if(active&&chain.current?.n===active.n&&![...shots.current.entries()].some(([id,m])=>m.n===active.n&&jobs.some(j=>j.id===id))){
    for(const [id,m] of shots.current)if(m.n===active.n)shots.current.delete(id);
    abort(active.n,active.completed,active.shotIds,t('wizards.run.cancelled'));
   }
  };
 };
 /** Stop on one job: a shot of the running chain ends the planned step and the chain after it. */
 const stopShot=(jobId:string)=>{
  const shot=shots.current.get(jobId);
  if(shot&&chain.current?.n===shot.n){queue.endPlanRun();chain.current.stopped=true;}
 };
 // `of` is the hand-over whose plan the step is, absent for the user's own. A chain of another hand-over is running (it took over
 // while this step was in flight): the step's failure must not switch off Run all, or that chain would wait for ever.
 const overtaken=(of:number|undefined)=>{const other=activeChain();return !!other&&other.n!==of;};
 /** A planned step could not be submitted: Run all stops with it. */
 const stopRunAll=(of:number|undefined)=>{if(!overtaken(of))queue.setAutoPlan(false);};
 /** The job of the planned step in flight ended without a clip to pin. */
 const endStep=()=>{if(overtaken(queue.planRun.current?.movie))queue.planRun.current=null;else queue.endPlanRun();};
 return {moviePlan,hold,updatePlan,planOf,release,reset,start,activeChain,owns,finish,abort,trackShot,stopAll,stopShot,stopRunAll,endStep,
  /** For `useMovieChainObserver` only. */
  observed:{chain,shots,abortNotice,setAbortNotice}};
}
export type MovieChainState=ReturnType<typeof useMovieChain>;

/** Reports the chain to Movie Maker. A separate hook, so Workbench decides where in its effect order it runs. */
export function useMovieChainObserver(queue:RunQueue,movie:MovieChainState,{t,onWizardApplied}:MovieChainHost){
 const {jobs,stopped,setAutoPlan}=queue;
 const {abort,observed:{chain,shots,abortNotice,setAbortNotice}}=movie;
 // Movie Maker chain: report every step's job (progress, then the finished clip) with the shot it belongs to.
 useEffect(()=>{
  for(const [id,m] of shots.current){
   const found=jobs.find(j=>j.id===id);if(!found||found===m.last)continue;m.last=found;
   const step={index:m.index,shotId:m.shotId,total:m.total};
   if(found.state==='unknown'&&!stopped.current.has(found.id))continue; // Not final: wait for native polling to settle it (issue #84).
   if(found.state==='queued'||found.state==='running'){onWizardApplied?.(m.n,undefined,{state:found.state,job:found,step,...(found.progress?{value:found.progress.value,max:found.progress.max}:{}),...(found.preview?{preview:found.preview}:{})});continue;}
   shots.current.delete(id);
   const output=found.outputs.find(o=>o.format?.startsWith('video/')||/\.(mp4|webm|mkv|mov)$/i.test(o.filename));
   const path=output&&found.state==='succeeded'?jobOutputPath(found,output):undefined;
   const problem=found.state!=='succeeded'?(found.error||t(found.state==='cancelled'?'wizards.run.cancelled':'wizards.run.failed')):(path?undefined:t('wizards.run.noFile'));
   const active=chain.current?.n===m.n?chain.current:null;
   if(active){
    if(found.state==='succeeded'&&path)active.completed=Math.max(active.completed,m.index+1);
    if(m.index>=m.total-1||found.state!=='succeeded'||!path){chain.current=null;if(found.state!=='succeeded'||!path)setAutoPlan(false);}
    else if(active.stopped)abort(active.n,m.index+1,active.shotIds,t('wizards.run.cancelled'));
   }
   onWizardApplied?.(m.n,undefined,{state:found.state,job:found,step,...(path?{picture:{path,width:m.intent.width,height:m.intent.height,seed:m.intent.seed,checkpoint:m.intent.model,video:true}}:{}),...(problem?{error:problem}:{})});
  }
 },[jobs]); // eslint-disable-line react-hooks/exhaustive-deps
 // Report a Movie Maker chain that cannot start or continue (after any settled step job has been delivered in its own commit).
 useEffect(()=>{
  if(!abortNotice)return;
  for(const m of shots.current.values())if(m.n===abortNotice.n)return;
  if(!abortNotice.ready){setAbortNotice(a=>a&&{...a,ready:true});return;}
  setAbortNotice(null);
  onWizardApplied?.(abortNotice.n,undefined,{state:'unknown',error:abortNotice.error,step:{index:abortNotice.index,shotId:abortNotice.shotId,total:abortNotice.total}});
 },[abortNotice,jobs]); // eslint-disable-line react-hooks/exhaustive-deps
}
