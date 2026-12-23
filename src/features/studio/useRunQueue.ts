import { useEffect, useRef, useState } from 'react';
import { pollWorkbench, readCurrentWorkbench, type H3ImportedVideo, type JobStatus, type WorkbenchSnapshot } from '../../lib/jobs';
import { WORKBENCH_ADMITTED } from '../../lib/workbenchEvents';
import type { MediaItem } from '../../lib/media';

/** One local preparation (uploads, snapshot, submit). A Stop invalidates every ticket handed out before it. */
export interface RunTicket { generation:number; admissionEpoch:number }
/** The Continuity step whose job is running; its clip is pinned when the job succeeds. `movie` is the hand-over whose plan it is, absent for the user's own. */
export interface PlanRun { jobId:string; index:number; all:boolean; ltx:boolean; movie?:number; imported?:H3ImportedVideo }

/**
 * Studio's run queue: the jobs, what is being prepared, stopped or planned right now, and whether the next Run may start. The native
 * side owns the real queue; this mirrors it. Refs hold what async code must see at once, state holds what the screen shows.
 */
export function useRunQueue({native,scanning,setError}:{native:boolean;scanning:boolean;setError:(message:string)=>void}){
 const [jobs,setJobs]=useState<JobStatus[]>([]);
 const [working,setWorking]=useState(false);const busy=working||scanning;
 const [nativeRefining,setNativeRefining]=useState(false);
 const [stopping,setStopping]=useState(false);const [stopAvailable,setStopAvailable]=useState(false);const [stopStatus,setStopStatus]=useState('');
 const [recovered,setRecovered]=useState(!native);const [preparing,setPreparing]=useState(0);const [frontendAdmitting,setFrontendAdmitting]=useState(false);
 const [observationRetry,setObservationRetry]=useState(0);
 const [autoPlan,setAutoPlan]=useState(false);const [resolving,setResolving]=useState(false);
 const live=useRef(false),lock=useRef(false),stopLock=useRef(false);
 const preparationGeneration=useRef(0),localPreparations=useRef(0),admissionEpoch=useRef(0),observation=useRef(0);
 const stopped=useRef(new Set<string>()),planRun=useRef<PlanRun|null>(null);
 useEffect(()=>{live.current=true;return()=>{live.current=false;preparationGeneration.current++;};},[]);

 // Unknown jobs the user already stopped must not hold the next generation back.
 const current=jobs.find(j=>j.state==='queued'||j.state==='running'||(j.state==='unknown'&&!stopped.current.has(j.id)));
 const admissionBlocked=stopping||(!recovered&&!localPreparations.current)||(frontendAdmitting&&!localPreparations.current);
 const serialBlocked=!!current||busy||nativeRefining||preparing>0||frontendAdmitting||!!planRun.current;

 /** Drops replies already on their way and reads the native queue again. */
 const reobserve=()=>{observation.current++;setObservationRetry(n=>n+1);};
 const beginRun=():RunTicket=>{reobserve();localPreparations.current++;lock.current=true;setWorking(true);setError('');return {generation:preparationGeneration.current,admissionEpoch:admissionEpoch.current};};
 const activeRun=(ticket:Pick<RunTicket,'generation'>)=>live.current&&ticket.generation===preparationGeneration.current;
 // Press revisions must not delay reconciliation after the last Run reply settles.
 const finishRun=(ticket:Pick<RunTicket,'generation'>,admitted:boolean)=>{if(!activeRun(ticket))return;localPreparations.current--;lock.current=localPreparations.current>0;setWorking(lock.current);if(admitted&&!lock.current){setObservationRetry(0);setRecovered(false);}};
 const addJob=(job:JobStatus)=>setJobs(list=>[job,...list.filter(j=>j.id!==job.id)]);
 /** The planned step ended without a clip to pin: Run all stops with it. */
 const endPlanRun=()=>{planRun.current=null;setAutoPlan(false);};
 const adoptSnapshot=(next:WorkbenchSnapshot)=>{
  admissionEpoch.current=next.admissionEpoch;setNativeRefining(!!next.autoRefining);setPreparing(next.preparing);setFrontendAdmitting(!!next.frontendAdmitting);setRecovered(true);
  // Native order is oldest first; the queue displays newest first without truncating active peers.
  setJobs([...next.jobs].reverse());
 };
 /** Stop: every ticket and pending reply from before this moment is void. `endStop` must follow. */
 const beginStop=()=>{
  stopLock.current=true;setStopping(true);endPlanRun();
  preparationGeneration.current++;observation.current++;localPreparations.current=0;lock.current=false;setWorking(false);setResolving(false);setError('');setStopStatus('');
 };
 const endStop=()=>{stopLock.current=false;if(live.current)setStopping(false);};
 return {jobs,setJobs,working,busy,nativeRefining,stopping,setStopping,stopAvailable,setStopAvailable,stopStatus,setStopStatus,recovered,setRecovered,preparing,frontendAdmitting,observationRetry,setObservationRetry,autoPlan,setAutoPlan,resolving,setResolving,
  live,lock,stopLock,preparationGeneration,admissionEpoch,observation,stopped,planRun,current,admissionBlocked,serialBlocked,
  reobserve,beginRun,activeRun,finishRun,addJob,endPlanRun,adoptSnapshot,beginStop,endStop};
}
export type RunQueue=ReturnType<typeof useRunQueue>;

/** Follows the native queue while anything is in flight. A separate hook, so Workbench decides where in its effect order it runs. */
export function useQueueObserver(queue:RunQueue,{native,samBusy,media,setError,onRecovered,onSucceeded,onPlanStepDone,onPlanStepEnded=queue.endPlanRun}:{
 native:boolean; samBusy:boolean; media:MediaItem|null; setError:(message:string)=>void;
 /** First successful read after a start, a settled Run or a failed Stop. */
 onRecovered:(next:WorkbenchSnapshot)=>void;
 /** A job turned succeeded since the last read. */
 onSucceeded:()=>void;
 onPlanStepDone:(job:JobStatus)=>void;
 /** The planned step's job ended without a clip to pin. */
 onPlanStepEnded?:()=>void;
}){
 const {jobs,working,stopping,preparing,frontendAdmitting,recovered,observationRetry,setObservationRetry,nativeRefining,current,stopLock,observation,live,admissionEpoch,planRun,stopped,adoptSnapshot,setStopping,setStopAvailable}=queue;
 // A job admitted from the TVE tab joins the shared session while this queue may be idle: observe it once, then follow it like any active job.
 const [externalAdmissions,setExternalAdmissions]=useState(0);const externalAdmission=useRef(false);
 useEffect(()=>{const admitted=()=>{externalAdmission.current=true;setExternalAdmissions(n=>n+1);};window.addEventListener(WORKBENCH_ADMITTED,admitted);return()=>window.removeEventListener(WORKBENCH_ADMITTED,admitted);},[]);
 useEffect(()=>{
  // samBusy: Auto Refine's SAM/refine passes are native held jobs; keep polling so they appear in the queue while the chain runs.
  if(!native||stopLock.current||(recovered&&!current&&!preparing&&!frontendAdmitting&&!stopping&&!nativeRefining&&!samBusy&&!externalAdmission.current))return;
  let cancelled=false;const version=observation.current;
  const observe=async()=>{
   try{
    const next=await (recovered&&!stopping&&(!frontendAdmitting||!!current)?pollWorkbench():readCurrentWorkbench());
    if(cancelled||!live.current||version!==observation.current||stopLock.current||next.admissionEpoch<admissionEpoch.current)return;
    externalAdmission.current=false;adoptSnapshot(next);setStopping(next.stopping);setStopAvailable(next.stopAvailable);
    if(!recovered)onRecovered(next);
    for(const job of next.jobs){
     if(job.state==='succeeded'&&jobs.find(j=>j.id===job.id)?.state!=='succeeded')onSucceeded();
     if(job.id!==planRun.current?.jobId)continue;
     if(job.state==='succeeded')onPlanStepDone(job);
     // Issue #84: `unknown` is not final (native keeps polling it and it usually turns `succeeded`); dropping the step here lost its clip.
     // Stop, or Stop on this job, clears the step; an unknown left over from a Stop no longer holds it.
     else if(job.state==='failed'||job.state==='cancelled'||(job.state==='unknown'&&stopped.current.has(job.id)))onPlanStepEnded();
    }
   }catch(e){
    if(cancelled||!live.current||version!==observation.current)return;
    setError(e instanceof Error?e.message:String(e));setObservationRetry(n=>n+1);
   }
  };
  const timer=recovered||observationRetry?window.setTimeout(()=>void observe(),1000):undefined;
  if(timer===undefined)void observe();
  return()=>{cancelled=true;window.clearTimeout(timer);};
 },[jobs,native,working,stopping,preparing,frontendAdmitting,recovered,observationRetry,nativeRefining,samBusy,media,externalAdmissions]); // eslint-disable-line react-hooks/exhaustive-deps
}
