import type { H3Clip, H3ImportedVideo } from './jobs';
import { isSegments } from './ltxTimeline.ts';
import { isH3OverlapFrames, isLtxOverlapFrames, type H3Continuity, type H3OverlapFrames, type LtxContinuity, type LtxOverlapFrames } from './videoIntent.ts';
/** DEAS-owned MiniMax H3 continuity plan: step 0 is a captured first take, later steps extend the clip the previous step produced. */
/** `segments` (LTX storyboard): consecutive prompt segments of this generation; `seconds` is their total and `action` the single segment's prompt. */
/** MiniMax H3 latent continuity keeps two conditioning families; a checkpoint can only continue inside its own (node pack `mode_family`). */
export type ModeFamily='fl2va'|'ref2va';
export const isModeFamily=(v:unknown):v is ModeFamily=>v==='fl2va'||v==='ref2va';
export interface ContinuityStep { id:string; seconds:number; action:string; /** The model family this step's checkpoint was captured in (`mode_family` from the node pack), when known. */ modeFamily?:ModeFamily; segments?:{id:string;seconds:number;prompt:string;/** A Reference image (by path) pinned at this segment's first or last frame. */guide?:{path:string;at:'start'|'end'}}[]; clipId?:string; jobId?:string; /** With `protect`: somebody changes the pose in this clip, so the picture held until now no longer fits. */ pose?:true }
/** Continuity is off unless `enabled:true`; switching it never touches session, source, steps or clips. */
/**
 * `source.frames` is the picked checkpoint clip's cumulative frame count as the session list gave it when the clip was picked (or when the
 * sources were read again): the one number the Dial Rack needs to lay time curves out over the whole piece. Optional: plans saved before it
 * existed, imported-video sources and a clip whose count is not a legal H3 length have none, and curves stay held for them. Native reads the
 * pinned clip's count again when it prepares the job and refuses a curve when it differs from the one the lanes were laid out with
 * (`jobs_video.rs::confirm_source_frames`).
 */
export interface ContinuityPlan { enabled?:boolean; session:string; outputMode:'full'|'segment'; overlapFrames?:H3OverlapFrames; /** MiniMax H3: hold the chain's first picture, so that a long chain does not fall apart. */ protect?:boolean; /** LTX 2.x tail overlap (8k+1); kept apart from the H3 grid so switching family never invalidates the plan. */ ltxOverlapFrames?:LtxOverlapFrames; /** LTX storyboard Prompt Relay transition softness (default 0.001). */ ltxEpsilon?:number; useReferences?:boolean; source?:{clipId:string;endpoint:string;kind?:'video';frames?:number;modeFamily?:ModeFamily}; steps:ContinuityStep[] }
/** A session clip's cumulative frame count as native accepts `h3.continuity.sourceFrames`: 17k + 5. */
/** LTX clip lengths are 8k+1 pixel frames (a continuation needs at least the 9-frame minimum overlap). */
export const isLtxClipFrames=(n:unknown):n is number=>typeof n==='number'&&Number.isSafeInteger(n)&&n>=9&&(n-1)%8===0;
export const isClipFrames=(n:unknown):n is number=>typeof n==='number'&&Number.isSafeInteger(n)&&n>=5&&(n-5)%17===0;
const idOk=(s:unknown)=>typeof s==='string'&&/^[A-Za-z0-9_-]{1,80}$/.test(s);
export const isContinuitySession=(s:unknown):s is string=>idOk(s)&&s!=='_imports';
export const newSession=()=>`deas-${crypto.randomUUID().slice(0,8)}`;
export const newStep=(seconds=5):ContinuityStep=>({id:crypto.randomUUID(),seconds,action:''});
export const defaultPlan=():ContinuityPlan=>({session:newSession(),outputMode:'full',steps:[]});
export const isContinuityPlan=(v:unknown):v is ContinuityPlan=>{
 const p=v as ContinuityPlan;
 return !!p&&typeof p==='object'&&isContinuitySession(p.session)&&(p.outputMode==='full'||p.outputMode==='segment')&&Array.isArray(p.steps)&&p.steps.length<=50
  &&(p.overlapFrames===undefined||isH3OverlapFrames(p.overlapFrames))
  &&(p.ltxOverlapFrames===undefined||isLtxOverlapFrames(p.ltxOverlapFrames))
  &&(p.ltxEpsilon===undefined||typeof p.ltxEpsilon==='number'&&p.ltxEpsilon>=0.0001&&p.ltxEpsilon<=0.99)
  &&(p.enabled===undefined||typeof p.enabled==='boolean')
  &&(p.protect===undefined||typeof p.protect==='boolean')
  &&(p.useReferences===undefined||typeof p.useReferences==='boolean')
  &&(p.source===undefined||!!p.source&&typeof p.source==='object'&&idOk(p.source.clipId)&&(p.source.kind===undefined||p.source.kind==='video'&&/^[a-f0-9]{64}$/.test(p.source.clipId))&&typeof p.source.endpoint==='string'&&p.source.endpoint.length>0&&p.source.endpoint.length<=2048&&(p.source.modeFamily===undefined||isModeFamily(p.source.modeFamily))&&(p.source.frames===undefined||p.source.kind===undefined&&(isClipFrames(p.source.frames)||isLtxClipFrames(p.source.frames))))
  &&p.steps.every(s=>!!s&&typeof s.id==='string'&&typeof s.seconds==='number'&&s.seconds>0&&s.seconds<=(s.segments?60:15)&&typeof s.action==='string'&&(s.segments===undefined||isSegments(s.segments))&&(s.clipId===undefined||idOk(s.clipId))&&(s.modeFamily===undefined||isModeFamily(s.modeFamily))&&(s.jobId===undefined||typeof s.jobId==='string')&&(s.pose===undefined||s.pose===true));
};
export const continuitySource=(plan:ContinuityPlan,index:number):string|undefined=>index>0?plan.steps[index-1]?.clipId:plan.source?.clipId;
/**
 * What step `index` holds when the plan holds a picture. The clip with a new pose and the one after it run free: pulled back to the old
 * picture, the person stood up again in a real chain (docs/VERIFICATION.md, V-23). That second clip shows the new pose from its start
 * and is held from then on.
 */
function held(plan:ContinuityPlan,index:number):H3Continuity['degradationProtection']{
 const moves=(i:number)=>!!plan.steps[i]?.pose;
 if(moves(index)||moves(index-1))return undefined;
 for(let i=index-1;i>0;i--)if(!moves(i)&&moves(i-1)){const anchorId=plan.steps[i].clipId;return anchorId?{enabled:true,anchorId}:undefined;}
 return {enabled:true};
}
/** The first step without a clip, with the intent's continuity block: step 0 captures a new take; later steps pin the previous clip and send their action. Null when done or when the previous step has no clip yet. */
export function nextStep(plan:ContinuityPlan):{index:number;continuity:H3Continuity}|null{
 const index=plan.steps.findIndex(s=>!s.clipId);
 if(index<0)return null;
 const sourceId=continuitySource(plan,index);
 if(index>0&&!sourceId)return null;
 const hold=sourceId&&plan.protect&&!(index===0&&plan.source?.kind==='video')?held(plan,index):undefined;
 return {index,continuity:{session:plan.session,sourceId:sourceId??'',...(index===0&&plan.source?.kind==='video'?{sourceKind:'video' as const}:{}),capture:true,action:plan.steps[index].action,outputMode:plan.outputMode,...(sourceId&&plan.overlapFrames!==undefined?{overlapFrames:plan.overlapFrames}:{}),...(sourceId&&plan.useReferences!==undefined?{useReferences:plan.useReferences}:{}),...(hold?{degradationProtection:hold}:{})}};
}
/** The seed of clip `index` of a chain whose seed is fixed: repeatable, but never the same noise twice. */
export const chainSeed=(seed:number,index:number):number=>seed+index<=Number.MAX_SAFE_INTEGER?seed+index:seed+index-Number.MAX_SAFE_INTEGER;
/** Context the protection was measured with; less is raised to it when it is switched on, more stays. */
export const PROTECT_OVERLAP=39;
export const withProtection=(plan:ContinuityPlan,on:boolean):ContinuityPlan=>{const next={...plan};if(on){next.protect=true;if((plan.overlapFrames??22)<PROTECT_OVERLAP)next.overlapFrames=PROTECT_OVERLAP;}else delete next.protect;return next;};
export const protectNodes=['DaSiWaH3AnchorProtection','DaSiWaH3KeystoneAttention'] as const;
/** The LTX counterpart of `nextStep`: the same step order, but the intent's `ltx.continuity` block (no action, output mode or references). A picked imported video cannot seed LTX. */
export function nextLtxStep(plan:ContinuityPlan):{index:number;continuity:LtxContinuity}|null{
 if(plan.source?.kind==='video')return null;
 const next=nextStep(plan);
 if(!next)return null;
 const {sourceId}=next.continuity;
 return {index:next.index,continuity:{session:plan.session,sourceId,capture:true,...(sourceId?{overlapFrames:plan.ltxOverlapFrames??25}:{})}};
}
/**
 * The export files that together hold the timeline of a clip: the last file with the whole timeline up to its clip, then each later segment
 * file. Undefined when a part of the timeline is in no usable file.
 */
export function chainExports(chain:readonly H3Clip[]):NonNullable<H3Clip['export']>[]|undefined{
 let files:NonNullable<H3Clip['export']>[]=[],covered=0;
 for(const clip of chain){
  const file=clip.export,start=file?.startFrame??0,frames=file?.frames??clip.frames;
  if(!file||file.type!=='output'||!frames||(start!==0&&start!==covered)){files=[];covered=-1;continue;}
  files=start===0?[file]:[...files,file];covered=start+frames;
 }
 return files.length&&covered===chain[chain.length-1]?.frames?files:undefined;
}
/** After a step's job succeeded: the newest clip whose parent is the previous step's clip (roots for step 0). */
export function resolveClip(clips:readonly H3Clip[],previous:string|undefined,imported?:H3ImportedVideo):string|undefined{
 if(imported){
  // shortcut: parent must be in the bounded session listing; add targeted lookup if cached parents are omitted.
  // A chain continues inside one latent family, so a known family must match. A session clip or a plan from
  // before `mode_family` existed records no family: that stays unknown and still matches, exactly like the
  // role guard, instead of silently resolving nothing and losing the step's clip.
  const sameFamily=(clip?:ModeFamily)=>clip===undefined||imported.modeFamily===undefined||clip===imported.modeFamily;
  const parents=clips.filter(c=>c.importedVideo?.sourceId===imported.sourceId&&c.importedVideo.width===imported.width&&c.importedVideo.height===imported.height&&sameFamily(c.importedVideo?.modeFamily));
  if(parents.length!==1)return undefined;
  previous=parents[0].clipId;
 }
 return clips.filter(c=>(c.parent??'')===(previous??'')).sort((a,b)=>b.completed-a.completed)[0]?.clipId;
}
/** The plan after a step's job produced `clipId`: that step records the clip and the job that made it; nothing else changes. */
export const pinStep=(plan:ContinuityPlan,index:number,clipId:string,jobId:string,modeFamily?:ModeFamily):ContinuityPlan=>({...plan,steps:plan.steps.map((x,i)=>i===index?{...x,clipId,jobId,...(modeFamily===undefined?{}:{modeFamily})}:x)});
/**
 * The model family this plan's chain actually continues: the last step that produced a checkpoint, or the pinned source
 * when the chain has not run yet. Undefined for plans saved before the family was recorded, where the caller keeps its
 * own proxy for the mode (issue #87).
 */
export function chainModeFamily(plan:ContinuityPlan):ModeFamily|undefined{
 const last=[...plan.steps].reverse().find(s=>s.clipId);
 if(last?.modeFamily)return last.modeFamily;
 return plan.source?.modeFamily;
}
