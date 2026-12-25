import { evidence, projectFixture, promptDrop, sessionSettings } from './Workbench.testHarness';
import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { expect, test, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { Workbench } from './Workbench';
import { I18nProvider } from '../../i18n/I18nProvider';
import { checkRecipePrerequisites } from '../../lib/recipePrerequisites';
import { scanModels } from '../../lib/models';
import { captureStudioSettings } from '../../lib/preferences';

const slow={timeout:8000}; // the whole Studio renders here
type Draft=Omit<typeof projectFixture.draft,'pipeline'>&{pipeline:'t2i'|'i2i'};
const wait=(ms:number)=>act(async()=>{await new Promise(r=>setTimeout(r,ms));});
const picture=(width:number,height:number,id='pic')=>({id,path:`/projects/one/assets/${id}.png`,sha256:'a'.repeat(64),width,height});
const promptValue=()=>(screen.getByLabelText('Prompt') as HTMLTextAreaElement).value;
const status=()=>document.querySelector('[data-project-status]')?.textContent;
const references=()=>document.querySelectorAll('[data-reference-controls]').length;
const action=(name:string)=>fireEvent.click(screen.getByRole('button',{name}));

/** A Studio with one installed SDXL model and a project on disk; `saves` collects what autosave writes. */
async function studio(draft:Partial<Draft>,input:ReturnType<typeof picture>|null=null,imported?:ReturnType<typeof picture>){
 let disk={...projectFixture,draft:{...projectFixture.draft,checkpoint:'folder/a.safetensors',...draft},input};
 const saves:Draft[]=[];
 vi.mocked(scanModels).mockResolvedValue([{category:'checkpoints',name:'folder/a.safetensors',family:'sdxl',path:'/m/a',size:1,info:null}]);
 vi.mocked(checkRecipePrerequisites).mockResolvedValue({...evidence,allowlist:{...evidence.allowlist,checkpoints:['folder/a.safetensors']}});
 vi.mocked(invoke).mockImplementation(async(command,args)=>{
  if(command==='native_project_open')return disk;
  if(command==='native_project_close')return null;
  if(command==='native_project_create')return disk={...disk,revision:disk.revision+1};
  if(command==='native_project_import_image')return disk={...disk,revision:disk.revision+1,input:imported!};
  if(command==='native_project_save'){const value=(args as {draft:Draft}).draft;saves.push(value);return disk={...disk,revision:disk.revision+1,draft:value};}
  if(command.startsWith('native_download_')||command==='native_auth_status')throw new Error('not part of this test');
  return {entries:[],truncated:false};
 });
 const view=(beginner=false)=><I18nProvider><Workbench endpoint={evidence.baseUrl} roots={{models:'/m'}} beginner={beginner}/></I18nProvider>;
 const {rerender}=render(view());
 await waitFor(()=>expect(screen.getByRole('button',{name:'Open project'}).hasAttribute('disabled')).toBe(false));
 await waitFor(()=>expect(document.querySelector<HTMLButtonElement>('[data-run]')!.disabled).toBe(false));
 return {saves,beginner:(on:boolean)=>rerender(view(on)),open:async()=>{action('Open project');await waitFor(()=>expect(promptValue()).toBe(projectFixture.draft.positivePrompt));}};
}
const settled=()=>{const restart=new Event('deas:before-update-restart',{cancelable:true});window.dispatchEvent(restart);
 return {status:status(),closeDisabled:document.querySelector<HTMLButtonElement>('[data-project-close]')!.disabled,windowCloseBlocked:restart.defaultPrevented};};

test.each([[1024,1024],[832,1216]])('a project whose picture is %i x %i opens, saves and can be closed',async(width,height)=>{
 const {open}=await studio({pipeline:'i2i'},picture(width,height));
 await open();
 await waitFor(()=>expect(settled()).toEqual({status:'Saved',closeDisabled:false,windowCloseBlocked:false}),slow);
});

test('a second imported picture of another size keeps the project usable and changes only the picture',async()=>{
 const {open,saves}=await studio({pipeline:'i2i'},picture(1024,1024),picture(832,1216,'second'));
 await open();await waitFor(()=>expect(status()).toBe('Saved'),slow);
 sessionSettings({loras:[{name:'style.safetensors',strength:0.7}],post:true});
 action('Import PNG');
 await waitFor(()=>expect(saves.at(-1)).toMatchObject({positivePrompt:'saved project prompt',width:832,height:1216,pipeline:'i2i'}),slow);
 expect(captureStudioSettings()).toMatchObject({'studio.run.loras':[{name:'style.safetensors',strength:0.7}],'studio.run.post':true});
 await waitFor(()=>expect(settled()).toEqual({status:'Saved',closeDisabled:false,windowCloseBlocked:false}),slow);
 fireEvent.change(screen.getByLabelText('Prompt'),{target:{value:'after the import'}});
 await waitFor(()=>expect(saves.at(-1)).toMatchObject({positivePrompt:'after the import'}),slow);
});

test('references of the session stay out of an opened project and return when it closes',async()=>{
 const {open}=await studio({pipeline:'t2i'});
 promptDrop();expect(references()).toBe(1);
 await open();expect(references()).toBe(0);
 await waitFor(()=>expect(settled().closeDisabled).toBe(false),slow);action('Close project');
 await waitFor(()=>expect(references()).toBe(1),slow);
});

test('saving the current work as a project keeps its references',async()=>{
 await studio({pipeline:'t2i'});
 promptDrop();expect(references()).toBe(1);
 action('Save as project…');await waitFor(()=>expect(status()).toBe('Saved'),slow);
 expect(references()).toBe(1);
});

// 832 x 1216 is one of the model's own sizes; 768 x 768 is not and only exists as a fixed size.
test.each([[832,1216],[768,768]])('Beginner leaves the technical settings of the open %i x %i project on disk alone and still saves the prompt',async(width,height)=>{
 const {open,saves,beginner}=await studio({pipeline:'t2i',width,height});
 await open();await waitFor(()=>expect(status()).toBe('Saved'),slow);const before=saves.length;
 beginner(true);await wait(1000);
 expect(saves.slice(before)).toEqual([]);
 fireEvent.change(document.querySelector('[data-run-positive]')!,{target:{value:'typed in Beginner'}});
 await waitFor(()=>expect(saves.at(-1)).toEqual({...projectFixture.draft,checkpoint:'folder/a.safetensors',pipeline:'t2i',width,height,positivePrompt:'typed in Beginner'}),slow);
 beginner(false);await wait(1000);
 expect(saves.at(-1)).toMatchObject({negativePrompt:'saved negative',width,height,positivePrompt:'typed in Beginner'});
 expect((screen.getByLabelText('Negative prompt') as HTMLTextAreaElement).value).toBe('saved negative');
});

test('a size chosen in Beginner goes into the open project and stays when Advanced returns',async()=>{
 const {open,saves,beginner}=await studio({pipeline:'t2i',width:768,height:768});
 await open();await waitFor(()=>expect(status()).toBe('Saved'),slow);
 beginner(true);await wait(500);
 fireEvent.change(document.querySelector('[data-beginner-aspect]')!,{target:{value:'16:9'}});
 await waitFor(()=>expect(saves.at(-1)!.width).toBeGreaterThan(saves.at(-1)!.height),slow);
 const {width,height}=saves.at(-1)!;
 beginner(false);await wait(1000);
 expect(saves.at(-1)).toMatchObject({negativePrompt:'saved negative',width,height});
});
