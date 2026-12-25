import { invoke } from '@tauri-apps/api/core';
import builtinFamilies from '../families/builtin.json' with { type: 'json' };
import { checkModel } from './modelCheck';
import { componentFiles, componentFilesNamed, type ComponentFamily, type ComponentSlot } from './modelComponents';
import type { LocalModel } from './models';
import { resolveSplit } from './splitFamily';

/**
 * Recipe profiles (PLAN MD-06): data that binds one model file to the recipe of a family DEAS already has, with exact companion files
 * and starting values. A profile adds no graph and no loader: using it declares the family on the file (the source-bound *Edit meta…*
 * declaration) and fills Generate's ordinary controls, so every Run gate and native check stays in force.
 */
export type ProfileSlot=ComponentSlot|'textEncoders2'|'low';
export interface ProfileFamily extends ComponentFamily {id:string;name:string;loader:string;pipelines:string[];split?:object;clip?:{loader:string;encoders?:string[]};fixedSampler?:string;stepChoices?:number[];defaults?:{steps:number;cfg:number;sampler:string;scheduler:string};music?:{steps?:number;cfg?:number;sampler?:string;scheduler?:string};video?:{modelSlots?:{id:string;primary?:boolean}[]}}
export interface ProfileSettings {steps:number;cfg:number;sampler:string;scheduler:string}
export interface RecipeProfile {
 version:1;id:string;name:string;family:string;
 model:{category:string;name:string};
 files:Partial<Record<ProfileSlot,string>>;
 settings:ProfileSettings;
 /** The files (`profileStamp`) and backend whose Run gates were all green with this profile in Generate. */
 checked?:{files:string;endpoint:string};
 /** The files of the last run that finished with this profile. */
 ran?:{files:string;at:number};
}
export const profileFamilies=builtinFamilies as unknown as ProfileFamily[];
const modelCategories=['checkpoints','diffusion_models','unet'];
export const profileSlots:readonly ProfileSlot[]=['textEncoders','textEncoders2','textProjections','vaes','audioVaes','low'];
const slotCategories=(slot:ProfileSlot)=>slot==='vaes'||slot==='audioVaes'?['vae']:slot==='low'?['diffusion_models','unet']:['text_encoders','clip'];
export const MAX_PROFILES=100;
export const PROFILE_TEXT_LIMIT=64*1024;

const text=(v:unknown,max:number):v is string=>typeof v==='string'&&!!v.trim()&&v.length<=max&&!/[\p{Cc}]/u.test(v);
/** A name inside a model folder as ComfyUI lists it: no absolute path, drive, stream or parent step. */
const fileName=(v:unknown):v is string=>text(v,1024)&&!v.includes(':')&&v.split(/[\\/]/).every(p=>!!p&&p!=='.'&&p!=='..');
const keys=(v:object,allowed:readonly string[])=>Object.keys(v).every(k=>allowed.includes(k));
const isObject=(v:unknown):v is Record<string,unknown>=>!!v&&typeof v==='object'&&!Array.isArray(v);
export function isProfileSettings(v:unknown,family?:ProfileFamily):v is ProfileSettings {
 return isObject(v)&&Object.keys(v).length===4&&Number.isInteger(v.steps)&&(v.steps as number)>=1&&(v.steps as number)<=150&&typeof v.cfg==='number'&&Number.isFinite(v.cfg)&&v.cfg>=0&&v.cfg<=30
  &&[v.sampler,v.scheduler].every(x=>typeof x==='string'&&/^[A-Za-z0-9_.+-]{1,80}$/.test(x))
  &&(!family?.fixedSampler||v.sampler===family.fixedSampler)&&(!family?.stepChoices||family.stepChoices.includes(v.steps as number));
}
export function isRecipeProfile(v:unknown):v is RecipeProfile {
 if(!isObject(v)||v.version!==1||!keys(v,['version','id','name','family','model','files','settings','checked','ran']))return false;
 const {model,files,checked,ran}=v;
 const family=profileFamilies.find(f=>f.id===v.family);
 return !!family&&typeof v.id==='string'&&/^[A-Za-z0-9-]{1,80}$/.test(v.id)&&text(v.name,80)
  &&isObject(model)&&Object.keys(model).length===2&&modelCategories.includes(model.category as string)&&fileName(model.name)
  &&isObject(files)&&keys(files,profileSlots)&&Object.values(files).every(fileName)&&isProfileSettings(v.settings,family)
  &&(checked===undefined||isObject(checked)&&typeof checked.files==='string'&&typeof checked.endpoint==='string')
  &&(ran===undefined||isObject(ran)&&typeof ran.files==='string'&&Number.isFinite(ran.at));
}
export const areRecipeProfiles=(v:unknown):v is RecipeProfile[]=>Array.isArray(v)&&v.length<=MAX_PROFILES&&v.every(isRecipeProfile)&&new Set(v.map(p=>p.id)).size===v.length;

/** The recipe a file would run as once the family is declared on it, or undefined when that family has no loader for its folder. */
export function profileRecipe(id:string,model:Pick<LocalModel,'category'|'name'>):ProfileFamily|undefined {
 const family=profileFamilies.find(f=>f.id===id);
 if(!family?.pipelines.length)return undefined;
 const form=resolveSplit(family,{...model,familyOverride:id})!;
 // ACE-Step 1.5 is the one split recipe that also takes its all-in-one file from `checkpoints`.
 if(model.category==='checkpoints')return form.loader==='checkpoint'||id.startsWith('ace-step-1-5')?{...form,loader:'checkpoint'}:undefined;
 return form.loader==='diffusion'?form:undefined;
}
/** Families a profile may bind: a header that names the architecture is not overruled, everything else is the user's statement. */
export function bindableFamilies(model:LocalModel):ProfileFamily[] {
 const known=model.familyEvidence==='unresolved'?undefined:model.detectedFamily;
 return profileFamilies.filter(f=>(!known||f.id===known)&&!!profileRecipe(f.id,model));
}
export function recipeSlots(recipe:ProfileFamily):ProfileSlot[] {
 if(recipe.loader!=='diffusion')return [];
 return profileSlots.filter(slot=>slot==='textEncoders2'?recipe.clip?.loader==='dual':slot==='low'?recipe.video?.modelSlots?.some(s=>s.id==='low'):slot==='textEncoders'||slot==='vaes'||!!recipe[slot]);
}
/** Files of a slot: the ones Generate would match first, then every other unbroken file of the folder. */
export function slotFiles(recipe:ProfileFamily,slot:ProfileSlot,models:readonly LocalModel[]):{matching:string[];others:string[]} {
 const all=[...new Set(models.filter(m=>slotCategories(slot).includes(m.category)&&checkModel(m).compatibility!=='blocked').map(m=>m.name))].sort((a,b)=>a.localeCompare(b));
 const matching=slot==='low'?all.filter(n=>models.some(m=>m.name===n&&m.family===recipe.id)):slot==='textEncoders2'?componentFilesNamed(models,recipe.clip?.encoders?.slice(1,2)??[]):componentFiles(models,recipe,slot);
 return {matching,others:all.filter(n=>!matching.includes(n))};
}
export function recipeSettings(recipe:ProfileFamily):ProfileSettings {
 const d=recipe.defaults??recipe.music;
 return {steps:d?.steps??20,cfg:d?.cfg??4,sampler:d?.sampler??'euler',scheduler:d?.scheduler??'simple'};
}

const find=(models:readonly LocalModel[],categories:readonly string[],name:string)=>models.find(m=>categories.includes(m.category)&&m.name===name&&!!m.path);
export const profileModel=(p:RecipeProfile,models:readonly LocalModel[])=>find(models,[p.model.category],p.model.name);
/** The profile's files on this machine, model first; `path` is missing for a file that is not there. */
export function profilePaths(p:RecipeProfile,models:readonly LocalModel[]):{name:string;path?:string}[] {
 return [{name:p.model.name,path:profileModel(p,models)?.path},...profileSlots.flatMap(slot=>{const name=p.files[slot];return name?[{name,path:find(models,slotCategories(slot),name)?.path}]:[];})];
}
/** One string for the exact files behind a profile, or undefined while a file is missing: any replaced file changes it. */
export function profileStamp(p:RecipeProfile,models:readonly LocalModel[],stamps:ReadonlyMap<string,string|null>):string|undefined {
 const files=profilePaths(p,models).map(f=>[f.name,f.path?stamps.get(f.path):undefined]);
 return files.every(f=>f[1])?JSON.stringify([p.family,...files]):undefined;
}
export type ProfileState='missing'|'configured'|'checked'|'ran';
/** `changed`: there is an older check or run, but not with the files that are there now. */
export function profileState(p:RecipeProfile,stamp:string|undefined,endpoint:string):{state:ProfileState;changed:boolean} {
 if(!stamp)return {state:'missing',changed:false};
 if(p.ran?.files===stamp)return {state:'ran',changed:false};
 if(p.checked?.files===stamp&&p.checked.endpoint===endpoint)return {state:'checked',changed:false};
 return {state:'configured',changed:!!p.ran||!!p.checked&&p.checked.files!==stamp};
}

export interface ProfileSelection {family?:string;model?:Pick<LocalModel,'category'|'name'>;files:Partial<Record<ProfileSlot,string>>}
/** True while Generate holds exactly the profile's model, recipe and files. Settings may differ: they are starting values. */
export const profileInUse=(p:RecipeProfile,s:ProfileSelection)=>s.family===p.family&&s.model?.name===p.model.name&&s.model.category===p.model.category&&profileSlots.every(slot=>!p.files[slot]||p.files[slot]===s.files[slot]);
/** True when a submitted intent loads the profile's model and files with its recipe. */
export function profileIntent(p:RecipeProfile,intent:object):boolean {
 const i=intent as Record<string,unknown>,at=(o:unknown,k:string)=>isObject(o)?o[k]:undefined;
 const parts=isObject(i.diffusion)?i.diffusion:i;
 const used:Record<ProfileSlot,unknown>={textEncoders:parts.textEncoder,textEncoders2:parts.textEncoder2,vaes:parts.vae,audioVaes:at(i.h3,'audioVae')??at(i.ltx,'audioVae')??at(i.h3Edit,'audioVae'),textProjections:at(i.ltx,'textProjection'),low:at(i.wan,'lowModel')};
 // LTX 2.5 runs as an `ltx-2` intent, so the graph family alone does not refuse a profile whose files all match.
 return (i.checkpoint??i.model)===p.model.name&&profileSlots.every(slot=>!p.files[slot]||used[slot]===undefined&&slot==='audioVaes'||p.files[slot]===used[slot]);
}

const FORMAT='deas-recipe-profile';
/** Names and values only: no path, stamp, weight or run record leaves this machine. */
export const exportProfile=({version,id,name,family,model,files,settings}:RecipeProfile)=>JSON.stringify({format:FORMAT,version,id,name,family,model,files,settings},null,2)+'\n';
/** A valid profile from a file's text, never overwriting one that is there; `undefined` when the text is no profile this version knows. */
export function importProfile(source:string,existing:readonly RecipeProfile[]):RecipeProfile|undefined {
 if(source.length>PROFILE_TEXT_LIMIT)return undefined;
 let value:unknown;try{value=JSON.parse(source);}catch{return undefined;}
 if(!isObject(value)||value.format!==FORMAT||'checked' in value||'ran' in value)return undefined;
 const {format:_,...profile}=value;
 if(!isRecipeProfile(profile))return undefined;
 return existing.some(p=>p.id===profile.id)?{...profile,id:crypto.randomUUID()}:profile;
}

export const modelStamps=(paths:string[])=>invoke<(string|null)[]>('native_model_stamps',{paths});
export const saveProfileFile=(title:string,profile:RecipeProfile)=>invoke<boolean>('native_recipe_profile_export',{title,name:profile.name,text:exportProfile(profile)});
export const openProfileFile=(title:string)=>invoke<string|null>('native_recipe_profile_import',{title});
