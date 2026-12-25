import { evidence, mediaEntries, musicJob } from './Workbench.testHarness';
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { beforeEach, expect, test, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { I18nProvider } from '../../i18n/I18nProvider';
import { checkRecipePrerequisites } from '../../lib/recipePrerequisites';
import { runWorkbenchJob, type JobStatus } from '../../lib/jobs';
import { scanModels, writeModelFamily, type LocalModel } from '../../lib/models';
import { Workbench } from './Workbench';

const file=(category:string,name:string,extra:Partial<LocalModel>={}):LocalModel=>({category,name,path:`/m/${category}/${name}`,size:1,info:null,...extra});
const odd=file('diffusion_models','odd.safetensors'),te=file('text_encoders','strange-te.safetensors'),vae=file('vae','strange-vae.safetensors');
let stamp:Record<string,string>,saved:string|undefined,offered:string|null,declared:{path:string;family:string|null}[],job:JobStatus;
beforeEach(()=>{
 stamp={};saved=undefined;offered=null;declared=[];
 vi.mocked(scanModels).mockResolvedValue([file('checkpoints','a.safetensors',{family:'sdxl'}),odd,te,vae]);
 vi.mocked(checkRecipePrerequisites).mockResolvedValue({...evidence,allowlist:{...evidence.allowlist,nodes:[...evidence.allowlist.nodes,'UNETLoader','CLIPLoader','VAELoader'],samplers:['euler','er_sde'],schedulers:['simple','normal'],diffusionModels:[odd.name],textEncoders:[te.name],clipTypes:['stable_diffusion'],vaes:[vae.name]}});
 vi.mocked(invoke).mockImplementation(async(command,args)=>{
  const a=args as Record<string,unknown>;
  if(command==='native_model_stamps')return (a.paths as string[]).map(p=>stamp[p]??'1');
  if(command==='native_recipe_profile_export'){saved=a.text as string;return true;}
  if(command==='native_recipe_profile_import')return offered;
  if(command==='native_media_star_status')return {starred:false,unavailable:null};
  if(command==='native_jobs_history')return {schemaVersion:1,records:[],readOnly:false,error:null};
  return {path:a?.path??'/env/ComfyUI/input',parent:'/env',entries:mediaEntries,truncated:false};
 });
 vi.mocked(writeModelFamily).mockImplementation(async(path,family)=>{declared.push({path,family});return {...odd,family:family!,familyOverride:family!};});
 vi.mocked(runWorkbenchJob).mockImplementation(async(_url,intent)=>job={...musicJob('job-p'),state:'queued',intent:intent as never});
});
const mount=async()=>{render(<I18nProvider><Workbench endpoint="http://127.0.0.1:7801" root="/env" roots={{models:'/m',input:'/env/ComfyUI/input',output:'/env/ComfyUI/output'}}/></I18nProvider>);await waitFor(()=>expect((screen.getByRole('combobox',{name:'Checkpoint'}) as HTMLSelectElement).value).toBe('a.safetensors'));};
const open=()=>{fireEvent.click(document.querySelector('[data-open-recipe-profiles]')!);return within(screen.getByRole('dialog',{name:'Recipe profiles'}));};
const field=(id:string)=>document.querySelector<HTMLSelectElement>(`[data-profile-field="${id}"]`)!;
const set=(id:string,value:string)=>fireEvent.change(field(id),{target:{value}});
const state=()=>document.querySelector('[data-recipe-profile]')?.getAttribute('data-profile-state');

test('an unknown model runs through a profile with exact files, and the evidence follows the files',async()=>{
 await mount();
 let dialog=open();
 set('model','diffusion_models\nodd.safetensors');
 expect((field('name') as unknown as HTMLInputElement).value).toBe('odd');
 set('family','anima');
 expect(document.querySelector('[data-profile-modes]')?.textContent).toContain('Text → Image');
 // Nothing matches by header or name, so the user states every file; the profile cannot be saved half done.
 const save=dialog.getByRole('button',{name:'Save profile'}) as HTMLButtonElement;
 expect(save.disabled).toBe(true);
 set('textEncoders',te.name);set('vaes',vae.name);
 fireEvent.change(field('steps'),{target:{value:'12'}});fireEvent.change(field('cfg'),{target:{value:'2'}});set('sampler','euler');
 expect(save.disabled).toBe(false);fireEvent.click(save);
 expect(state()).toBe('configured');expect(declared).toEqual([]);
 fireEvent.click(dialog.getByRole('button',{name:'Use: odd'}));
 await waitFor(()=>expect(screen.queryByRole('dialog',{name:'Recipe profiles'})).toBeNull());
 expect(declared).toEqual([{path:odd.path,family:'anima'}]);
 await waitFor(()=>expect(document.querySelector('[data-open-recipe-profiles]')?.textContent).toBe('Recipe profiles · odd'));
 expect(screen.getByLabelText('Steps')).toHaveProperty('value','12');expect(screen.getByLabelText('CFG')).toHaveProperty('value','2');
 // Every Run gate is green with the profile's files: that is what "checked" states.
 await waitFor(()=>expect(JSON.parse(localStorage.getItem('deas.pref.studio.recipeProfiles')!)[0].checked).toBeTruthy());
 fireEvent.change(screen.getByRole('textbox',{name:'Prompt'}),{target:{value:'a cat'}});
 const run=screen.getByRole('button',{name:'Run'}) as HTMLButtonElement;await waitFor(()=>expect(run.disabled).toBe(false));
 fireEvent.click(run);await waitFor(()=>expect(runWorkbenchJob).toHaveBeenCalledTimes(1));
 expect(job.intent).toMatchObject({checkpoint:odd.name,family:'anima',steps:12,cfg:2,sampler:'euler',diffusion:{textEncoder:te.name,vae:vae.name},componentOverrides:{textEncoders:true,vaes:true}});
 dialog=open();expect(state()).toBe('checked');
 stamp[vae.path]='2';fireEvent.click(dialog.getByRole('button',{name:'Close'}));
 dialog=open();await waitFor(()=>expect(state()).toBe('configured'));expect(document.querySelector('[data-recipe-profile]')?.textContent).toContain('files changed since then');
});

test('profiles export without evidence, import checked text only and stay unused until chosen',async()=>{
 const profile={version:1,id:'abc',name:'Shared',family:'anima',model:{category:'diffusion_models',name:'gone.safetensors'},files:{textEncoders:te.name,vaes:vae.name},settings:{steps:9,cfg:1,sampler:'euler',scheduler:'simple'}};
 await mount();const dialog=open();
 offered='{"format":"something"}';fireEvent.click(dialog.getByRole('button',{name:'Import profile…'}));
 expect((await dialog.findByRole('alert')).textContent).toBe('This file is not a valid recipe profile.');
 offered=JSON.stringify({format:'deas-recipe-profile',...profile});fireEvent.click(dialog.getByRole('button',{name:'Import profile…'}));
 await waitFor(()=>expect(state()).toBe('missing'));
 expect(document.querySelector('[data-recipe-profile]')?.textContent).toContain('Missing files: gone.safetensors');
 expect((dialog.getByRole('button',{name:'Use: Shared'}) as HTMLButtonElement).disabled).toBe(true);expect(declared).toEqual([]);
 fireEvent.click(dialog.getByRole('button',{name:'Export…: Shared'}));await waitFor(()=>expect(saved).toBeTruthy());
 expect(JSON.parse(saved!)).toEqual({format:'deas-recipe-profile',...profile});
 fireEvent.click(dialog.getByRole('button',{name:'Delete: Shared'}));expect(state()).toBeUndefined();
});
