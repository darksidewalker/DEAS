import { useEffect } from 'react';
import { useI18n } from '../../i18n/I18nProvider';
import type { RecipeAllowlist } from '../../lib/execution';
import type { LocalModel } from '../../lib/models';
import { isBoolean, isString, usePref } from '../../lib/preferences';
import { samTargets } from './Sam3Controls';
import { isMaskBlur, isMaskGrow, isNumber, isUnit } from './studioGuards';

/**
 * Everything the user sets for SAM 3.1 and the mask edge, as one group: the image controls (`value`), the video/face controls
 * (`video`, which share the checkpoint and threshold with the image ones), the installed SAM models and why SAM cannot run now.
 */
export function useSamSettings({native,models,choices}:{native:boolean;models:LocalModel[]|null;choices:RecipeAllowlist|null}){
 const {t}=useI18n();
 const [maskGrow,setMaskGrow]=usePref('studio.run.maskGrow',32,isMaskGrow);
 const [maskBlur,setMaskBlur]=usePref('studio.run.maskBlur',4,isMaskBlur);
 const [checkpoint,setCheckpoint]=usePref('studio.run.samCheckpoint','',isString);
 const [text,setText]=usePref('studio.run.samTargets','',isString);
 const [enabled,setEnabled]=usePref('studio.run.samEnabled',false,isBoolean);
 const [denoise,setDenoise]=usePref('studio.run.samDenoise',0.25,(v):v is number=>isUnit(v)&&v>=0.05);
 const [threshold,setThreshold]=usePref('studio.run.samThreshold',0.5,isUnit);
 const [startSeconds,setStartSeconds]=usePref('studio.run.samVideoStart',0,isNumber);
 const [durationSeconds,setDurationSeconds]=usePref('studio.run.samVideoDuration',2,isNumber);
 const [maxObjects,setMaxObjects]=usePref('studio.run.samVideoMax',4,isNumber);
 const [detectInterval,setDetectInterval]=usePref('studio.run.samVideoInterval',1,isNumber);
 const [cuts,setCuts]=usePref('studio.run.samVideoCuts',false,isBoolean);
 const [sceneThreshold,setSceneThreshold]=usePref('studio.run.samVideoSceneThreshold',0.3,isNumber);
 const value={checkpoint,targets:text,enabled,denoise,threshold,maskBlur};
 const setValue=(v:typeof value)=>{setCheckpoint(v.checkpoint);setText(v.targets);setEnabled(v.enabled);setDenoise(v.denoise);setThreshold(v.threshold);setMaskBlur(v.maskBlur);};
 const video={cuts,sceneThreshold,checkpoint,threshold,maxObjects,detectInterval,startSeconds,durationSeconds};
 const setVideo=(v:Partial<typeof video>)=>{
  if(v.checkpoint!==undefined)setCheckpoint(v.checkpoint);if(v.threshold!==undefined)setThreshold(v.threshold);
  if(v.startSeconds!==undefined)setStartSeconds(v.startSeconds);if(v.durationSeconds!==undefined)setDurationSeconds(v.durationSeconds);
  if(v.maxObjects!==undefined)setMaxObjects(v.maxObjects);if(v.detectInterval!==undefined)setDetectInterval(v.detectInterval);
  if(v.cuts!==undefined)setCuts(v.cuts);if(v.sceneThreshold!==undefined)setSceneThreshold(v.sceneThreshold);
 };
 const files=[...new Set([...(models??[]).filter(m=>m.category==='checkpoints'&&m.family==='sam3').map(m=>m.name),...(choices?.checkpoints??[]).filter(name=>/sam3[._-]?1/i.test(name))])].filter(name=>!choices||choices.checkpoints.includes(name)).sort();
 useEffect(()=>{if(choices&&files.length&&!files.includes(checkpoint))setCheckpoint(files[0]);},[choices,files,checkpoint,setCheckpoint]);
 const unavailable=!native?t('studio.sam.native'):!choices?t('studio.sam.checking'):!choices.nodes.includes('SAM3_Detect')?t('studio.sam.missingNode'):!checkpoint||!files.includes(checkpoint)?t('studio.sam.missingModel'):'';
 const targets=samTargets(text);
 /** The settings one mask/Auto Refine pass runs with. */
 const settings=()=>({checkpoint,targets,denoise,margin:maskGrow,maskBlur,threshold});
 return {maskGrow,setMaskGrow,maskBlur,setMaskBlur,checkpoint,enabled,threshold,targets,value,setValue,video,setVideo,files,unavailable,settings};
}
