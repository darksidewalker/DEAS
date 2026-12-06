import type { MediaItem } from '../../lib/media';
import type { ModeFamily } from '../../lib/continuity';

export const videoRoles=['first','last','both','reference','source'] as const;
export type VideoRole=typeof videoRoles[number];
/** Declared by the family recipe, not inferred from its name. */
export interface VideoRoles { roles:VideoRole[]; referenceMedia:('image'|'video'|'audio')[]; mixReferences:boolean; lastAlone:boolean; maxReferences:number }
export interface VideoRoleState { first:boolean; last:boolean; source:boolean; references:number }
export function videoRoleBlock(cap:VideoRoles|undefined,role:VideoRole,item:MediaItem|null,state:VideoRoleState):string {
 // A family without the role says so; one that reads video references points there instead of a missing recipe (issue #83).
 if(!cap?.roles.includes(role))return !cap?'studio.run.pipe.noRecipe':role==='source'&&cap.roles.includes('reference')&&cap.referenceMedia.includes('video')?'studio.run.video.roles.sourceAsReference':'studio.run.video.roles.noInput';
 if(!cap.mixReferences&&(role==='reference'?(state.first||state.last):(role!=='source'&&state.references>0)))return 'studio.run.video.roles.mixing';
 if(role==='reference'&&state.references>=cap.maxReferences)return 'studio.run.video.refFull';
 if(!item?.path)return 'studio.run.video.roles.pick';
 if(role==='source'?item.media!=='video':role!=='reference'&&item.media!=='image')return 'studio.run.video.roles.media';
 return '';
}
/**
 * The Continuity chain guard (issue #87): a checkpoint continues in the latent family it was made in (`mode_family` in
 * the node pack). `recorded` is the chain's family when the plan knows it — a source picked from a session listing, or a
 * finished step pinned with its clip; `prospective` is the family the pending edit would run in. Returns the block key
 * when the edit would switch the run to another family. Plans saved before the family was recorded keep the older
 * reference-versus-pipeline rule, so their behaviour is unchanged.
 */
export const continuityRoleBlock=(recorded:ModeFamily|undefined,role:VideoRole,prospective:ModeFamily,refPipeline:boolean):string=>
 recorded
  ?(recorded!==(role==='reference'?'ref2va':'fl2va')||recorded!==prospective?'studio.run.video.roles.continuity':'')
  :((role==='reference')!==refPipeline?'studio.run.video.roles.continuity':'');
/** Called on explicit role edits only: unresolved legacy/history modes keep their missing-input gates. */
export function videoRolePipeline(state:VideoRoleState):'t2v'|'i2v'|'v2v'|'ref2v' {
 return state.source?'v2v':state.references?'ref2v':state.first||state.last?'i2v':'t2v';
}
