import { useEffect } from 'react';
import type { useI18n } from '../../i18n/I18nProvider';
import { continuitySource, nextStep, pinStep, resolveClip, type ContinuityPlan } from '../../lib/continuity';
import { readH3Session, readLtxSession, type JobStatus } from '../../lib/jobs';
import type { MovieChainState } from './useMovieChain';
import type { RunQueue } from './useRunQueue';

type PlanUpdate = ContinuityPlan | ((plan: ContinuityPlan) => ContinuityPlan);

/** The Continuity plan in force: the movie chain's while one is held, else the user's plan of the family. */
export interface ContinuityInForce {
 plan:ContinuityPlan;
 /** The plan is enabled and the model can continue clips. */
 on:boolean;
 /** The plan a started step belongs to (`movie`: that hand-over's, null: the user's own); nothing once a movie plan is gone. */
 planOf:(ltx:boolean,movie:number|null)=>ContinuityPlan|undefined;
 setPlanOf:(ltx:boolean,value:PlanUpdate,movie:number|null)=>void;
}
export interface PlanStepHost {
 /** Studio's Run for one planned step; resolves to nothing when Run refused it. */
 run:(step:{index:number;all:boolean})=>Promise<unknown>;
 /** A movie chain waits for SAM before its next step. */
 samBusy:boolean;
 wildcards:{pending:boolean;error:string};
 /** History problems or missing prerequisites: a step is not started by hand. */
 unready:boolean;
 /** Called before a chain's step, so that `startError` speaks about this attempt. */
 forgetError:()=>void;
 /** Why the step could not start, as shown to the movie chain. */
 startError:()=>string;
 setError:(message:string)=>void;
 t:ReturnType<typeof useI18n>['t'];
}

/**
 * Runs a Continuity plan on top of the run queue: after a step's job it pins the produced clip, and under Run all it starts the next
 * step. Workbench's Run submits the step and registers it in `queue.planRun`. Call it where Run all belongs in the effect order.
 */
export function useContinuityRunner(queue:RunQueue,movie:MovieChainState,{plan,on,planOf,setPlanOf}:ContinuityInForce,{run,samBusy,wildcards,unready,forgetError,startError,setError,t}:PlanStepHost){
 const {autoPlan,setAutoPlan,resolving,setResolving,busy,current,admissionBlocked,serialBlocked,live,stopLock,preparationGeneration,planRun}=queue;
 // Planner: after a step's job succeeded, read the session once and pin the newest clip that continues the previous one.
 async function pinClip(job:JobStatus){
  const generation=preparationGeneration.current;const step=planRun.current;
  if(!step||step.jobId!==job.id)return;
  planRun.current=null;
  // The pin belongs to the plan the step was started for: that plan of the family that ran the job, even if the model
  // changed or a movie chain was handed over meanwhile.
  const of=step.movie??null;const owner=planOf(step.ltx,of);
  if(!owner)return;
  const running=movie.activeChain();const activeChain=running&&running.n===step.movie?running:null;
  setResolving(true);
  try{
   const session=await (step.ltx?readLtxSession:readH3Session)(job.baseUrl,owner.session);
   const clipId=resolveClip(session.clips,continuitySource(owner,step.index),step.imported);
   if(!live.current||generation!==preparationGeneration.current||!planOf(step.ltx,of))return;
   if(!clipId)throw new Error(t('studio.run.cont.noClip'));
   // The clip's own family is what the next step must continue in; recorded with the pin (issue #87).
   const family=session.clips.find(c=>c.clipId===clipId)?.modeFamily;
   setPlanOf(step.ltx,pinStep(owner,step.index,clipId,job.id,family),of);
  }catch(e){if(live.current&&generation===preparationGeneration.current&&planOf(step.ltx,of)){
   const message=e instanceof Error?e.message:String(e);setError(message);
   // Another plan's failure does not stop a chain that is running.
   if(activeChain||!movie.activeChain())setAutoPlan(false);
   if(activeChain&&step.index<activeChain.shotIds.length-1)movie.abort(activeChain.n,step.index+1,activeChain.shotIds,message);
  }}
  finally{if(live.current&&generation===preparationGeneration.current)setResolving(false);}
 }
 // Run all: start the next planned step once the previous clip is pinned and nothing is in flight.
 useEffect(()=>{
  const activeChain=movie.activeChain();
  if(!autoPlan||stopLock.current||current||admissionBlocked||serialBlocked||(activeChain&&samBusy)||resolving)return;
  if(wildcards.pending)return;
  if(wildcards.error){
   setAutoPlan(false);
   // A movie chain cannot go on: end it with the reason. With every shot made there is nothing left to end.
   if(activeChain){const index=plan.steps.findIndex(s=>!s.clipId);if(index<0)movie.finish();else movie.abort(activeChain.n,index,activeChain.shotIds,wildcards.error);}
   return;
  }
  const next=nextStep(plan);
  if(!next||!on){
   setAutoPlan(false);
   if(activeChain){
    if(plan.steps.length>0&&plan.steps.every(s=>!!s.clipId))movie.finish();
    else movie.abort(activeChain.n,Math.max(0,plan.steps.findIndex(s=>!s.clipId)),activeChain.shotIds,startError());
   }
   return;
  }
  if(!activeChain){void run({index:next.index,all:true});return;}
  forgetError();
  const targetN=activeChain.n,stepIndex=next.index,shotIds=activeChain.shotIds;
  void run({index:stepIndex,all:true}).then(started=>{
   if(started||!movie.owns(targetN))return;
   setAutoPlan(false);
   movie.abort(targetN,stepIndex,shotIds,startError());
  },e=>{
   if(!movie.owns(targetN))return;
   setAutoPlan(false);
   movie.abort(targetN,stepIndex,shotIds,e instanceof Error?e.message:String(e));
  });
 },[autoPlan,current,admissionBlocked,serialBlocked,samBusy,busy,resolving,plan,on,wildcards.pending,wildcards.error]); // eslint-disable-line react-hooks/exhaustive-deps
 /** The planner's Run buttons: one step, or all of them. */
 const runPlan=(all:boolean)=>{if(stopLock.current||admissionBlocked||serialBlocked||resolving||wildcards.pending||unready)return;const next=nextStep(plan);if(!next||!on)return;if(all)setAutoPlan(true);else void run({index:next.index,all:false});};
 return {pinClip,runPlan};
}
