import families from '../families/builtin.json' with {type:'json'};
import type {LocalModel} from './models';
import type {CatalogEntry} from './downloads';
import {resolveSplit} from './splitFamily';
import {componentFiles,componentFilesNamed,componentSlots,type ComponentSlot} from './modelComponents';

/** `download`: the family's recommended catalog entry and files for this slot (family data `componentDownloads`), recommended file first. */
export interface ModelCompanionSuggestion {slot:ComponentSlot|'textEncoders2';target:string;patterns:readonly string[];entries:CatalogEntry[];download?:{entry:string;files:readonly string[]}}
/** Recommendations only. Pass bundled/trusted entries, never provider search results or imported catalogs. */
export function modelCompanionAdvice(model:LocalModel,models:readonly LocalModel[],trustedEntries:readonly CatalogEntry[]=[]):ModelCompanionSuggestion[] {
 const family=resolveSplit(families.find(f=>f.id===model.family) as (typeof families)[number]&{split?:object}|undefined,model);
 if(!family||family.loader!=='diffusion'||!['diffusion_models','unet'].includes(model.category)||model.misplacedAllInOne||model.integrity||model.metadataError||model.familyEvidence==='conflict')return [];
 const slots:ModelCompanionSuggestion['slot'][]=[...componentSlots,...(family.clip?.loader==='dual'?['textEncoders2' as const]:[])];
 return slots.flatMap(slot=>{
  const patterns=slot==='textEncoders2'?(family.clip?.encoders?.slice(1,2)??[]):(family as Partial<Record<ComponentSlot,string[]>>)[slot]??[];
  const matching=(files:readonly LocalModel[])=>slot==='textEncoders2'?componentFilesNamed(files,patterns):componentFiles(files,family,slot);
  const identities=slot==='textEncoders2'?[]:(family as {components?:Partial<Record<ComponentSlot,string[]>>}).components?.[slot]??[];
  // A header-only family (no file name can prove its companion) is still named when the file is missing.
  if(!(patterns.length||identities.length)||matching(models).length)return [];
  const target=slot==='vaes'||slot==='audioVaes'?'vae':'text_encoders';
  // Catalog labels/repo names are not file identity; only direct file basenames provide a filename hint.
  const entries=trustedEntries.filter(entry=>{
   if(entry.target!==target||entry.kind!=='file'||entry.scope!=='index'||!entry.locator.startsWith('direct:https://'))return false;
   try {const name=decodeURIComponent(new URL(entry.locator.slice(7)).pathname.split('/').pop()??'');return matching([{category:target,name,path:'',size:0,info:null}]).length>0;}catch{return false;}
  });
  const download=slot==='textEncoders2'?undefined:(family as {componentDownloads?:Partial<Record<ComponentSlot,{entry:string;files:string[]}>>}).componentDownloads?.[slot];
  return [{slot,target,patterns:patterns.length?patterns:identities,entries,...(download?{download}:{})}];
 });
}
