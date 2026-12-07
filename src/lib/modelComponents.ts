import type { LocalModel } from './models';
import {checkModel} from './modelCheck.ts';

export const componentSlots=['textEncoders','vaes','audioVaes','textProjections'] as const;
export type ComponentSlot=typeof componentSlots[number];
export interface ComponentFamily {
 textEncoders?:string[]; vaes?:string[]; audioVaes?:string[]; textProjections?:string[];
 components?:Partial<Record<ComponentSlot,string[]>>;
}
export const defaultComponentOverrides={textEncoders:false,vaes:false,audioVaes:false,textProjections:false};
export const isComponentOverrides=(value:unknown):value is typeof defaultComponentOverrides=>!!value&&typeof value==='object'&&Object.keys(value).length===componentSlots.length&&componentSlots.every(key=>typeof (value as Record<string,unknown>)[key]==='boolean');

/** Header identities win over filename hints; explicit overrides only widen the current category. Broken files are never offered, so auto-selection cannot pick a truncated model. Matches rank by the family's declared pattern order, so the first listed pattern is the recommended default (e.g. H3 lists the video INT8 ConvRot first, then the video fp16, then Sol: owner decision 2026-12-07 after the Sol grid seams, builtin.json `vaesNote`). */
export function componentFiles(models:readonly LocalModel[],family:ComponentFamily,slot:ComponentSlot,all=false):string[] {
 const categories=slot==='vaes'||slot==='audioVaes'?['vae']:['text_encoders','clip'];
 const patterns=family[slot]??[],identities=family.components?.[slot]??[];
 const rank=(model:LocalModel)=>{const i=model.component?identities.indexOf(model.component):patterns.findIndex(pattern=>(model.name.split(/[\\/]/).pop()??'').toLowerCase().includes(pattern));return i===-1?patterns.length+identities.length+1:i;};
 const unique=new Map(models.filter(model=>categories.includes(model.category)&&checkModel(model).compatibility!=='blocked'&&(slot==='textEncoders'||!/\.gguf$/i.test(model.name))&&(all||(model.component
  ?identities.includes(model.component)
  :patterns.some(pattern=>(model.name.split(/[\\/]/).pop()??'').toLowerCase().includes(pattern)))))
  .map(model=>[model.name,model]as const));
 return [...unique.values()].sort((a,b)=>rank(a)-rank(b)||a.name.localeCompare(b.name)).map(model=>model.name);
}

/** Second encoder of a dual-loader family: a filename hint only, never a header-compatibility claim. */
export function componentFilesNamed(models:readonly LocalModel[],patterns:readonly string[],all=false):string[] {
 const wanted=(model:LocalModel)=>patterns.some(pattern=>(model.name.split(/[\\/]/).pop()??'').toLowerCase().includes(pattern));
 return [...new Set(models.filter(model=>['text_encoders','clip'].includes(model.category)&&checkModel(model).compatibility!=='blocked'&&!/\.gguf$/i.test(model.name)&&(all||wanted(model))).map(model=>model.name))].sort((a,b)=>a.localeCompare(b));
}

/** Why a slot offers no file (issues #72/#74): which folders were searched, what the family accepts, and why each file found there was passed over. Pure projection of the scanned listing; nothing is loaded. */
export interface ComponentMiss { folders:string[]; identities:string[]; patterns:string[]; candidates:{name:string;reason:'header'|'name'|'blocked'|'gguf';detail?:string}[]; total:number }
export function componentMiss(models:readonly LocalModel[],family:ComponentFamily,slot:ComponentSlot,limit=3):ComponentMiss {
 const folders=slot==='vaes'||slot==='audioVaes'?['vae']:['text_encoders','clip'];
 const patterns=family[slot]??[],identities=family.components?.[slot]??[];
 const candidates:ComponentMiss['candidates']=[];let total=0;
 for(const model of models){
  if(!folders.includes(model.category))continue;
  const base=(model.name.split(/[\\/]/).pop()??'').toLowerCase();
  const check=checkModel(model);
  const candidate:ComponentMiss['candidates'][number]|null=check.compatibility==='blocked'?{name:model.name,reason:'blocked',detail:check.reasons[0]?.code??'conflict'}
   :slot!=='textEncoders'&&/\.gguf$/i.test(model.name)?{name:model.name,reason:'gguf'}
   :model.component?(identities.includes(model.component)?null:{name:model.name,reason:'header',detail:model.component})
   :patterns.some(pattern=>base.includes(pattern))?null:{name:model.name,reason:'name'};
  if(!candidate)continue;
  total++;if(candidates.length<limit)candidates.push(candidate);
 }
 return {folders,identities:[...identities],patterns:[...patterns],candidates,total};
}
