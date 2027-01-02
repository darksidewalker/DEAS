import { collection, dock, evidence, h3VideoFiles, heldJob, ltxModels, videoEvidence } from './Workbench.testHarness';
import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { expect, test, vi } from 'vitest';
import { Workbench } from './Workbench';
import { I18nProvider } from '../../i18n/I18nProvider';
import { checkRecipePrerequisites } from '../../lib/recipePrerequisites';
import { scanModels, type LocalModel } from '../../lib/models';
import { pollWorkbench, readCurrentWorkbench, runWorkbenchJob } from '../../lib/jobs';
import { applyStudioSettings, captureStudioSettings } from '../../lib/preferences';
import { clock, observeState } from './queueElapsed';
import { changedOptions } from './dockBadges';
import { defaultOptions, isOptionsPref } from './OptionsPanel';
import { revealTarget, searchIndex } from '../../lib/search';

const sdxl:LocalModel={category:'checkpoints',name:'a.safetensors',family:'sdxl',path:'/m/a',size:1,info:null};
const field=(name:string)=>document.querySelector<HTMLInputElement>(`[data-multi-pass="${name}"]`);
const pick=(patch:object)=>localStorage.setItem('deas.pref.studio.run.options',JSON.stringify({...defaultOptions,multiPass:{enabled:true,passes:3,steps:0,denoise:0.2,...patch}}));
const problem=()=>document.querySelector('[data-option="multiPass"] [role="alert"]')?.textContent;
const planned=()=>JSON.parse(document.querySelector('[data-plan-intent]')!.textContent!);
async function mount(models:LocalModel[],allow:object,prefs:Record<string,unknown>={}){
 for(const [k,v] of Object.entries(prefs))localStorage.setItem(`deas.pref.studio.run.${k}`,JSON.stringify(v));
 vi.mocked(scanModels).mockResolvedValue(models);
 vi.mocked(checkRecipePrerequisites).mockResolvedValue(allow as never);
 vi.mocked(runWorkbenchJob).mockResolvedValue({...heldJob('multi','failed'),error:'fixture'});
 const ui=(planVisible:boolean)=><I18nProvider><Workbench endpoint={evidence.baseUrl} roots={{models:'/m'}} planVisible={planVisible}/></I18nProvider>;
 const view=render(ui(true));
 await waitFor(()=>expect(document.querySelector('[data-plan-intent]')).not.toBeNull());
 await waitFor(()=>expect(screen.queryByText(/Checking|not been read/)).toBeNull());
 return {show:()=>{view.rerender(ui(false));dock('Options');}};
}
const withNodes=(e:typeof evidence,...nodes:string[])=>({...e,allowlist:{...e.allowlist,nodes:[...e.allowlist.nodes,...nodes]}});
const image=withNodes(evidence,'DEAS_ImagePostprocessGate');
const run=()=>screen.getByRole('button',{name:'Run'}) as HTMLButtonElement;

test('off by default: no intent field, then the switch sends the values shown',async()=>{
 const {show}=await mount([sdxl],image,{steps:20,checkpoint:sdxl.name});
 expect(planned()).not.toHaveProperty('multiPass');
 show();
 expect(field('enabled')!.checked).toBe(false);
 expect(field('passes')).toBeNull();
 fireEvent.click(screen.getByRole('switch',{name:'Multi-pass'}));
 expect([field('passes')!.value,field('steps')!.value,field('denoise')!.value]).toEqual(['2','4','0.2']);
 // The automatic count follows the generation until a number is typed.
 fireEvent.change(field('denoise')!,{target:{value:'0.4'}});expect(field('steps')!.value).toBe('8');
 fireEvent.change(field('steps')!,{target:{value:'5'}});fireEvent.change(field('passes')!,{target:{value:'3'}});
 fireEvent.change(field('passes')!,{target:{value:'9'}});expect(field('passes')!.value).toBe('3');
 await waitFor(()=>expect(run().disabled).toBe(false));
 fireEvent.click(run());
 await waitFor(()=>expect(runWorkbenchJob).toHaveBeenCalledTimes(1));
 expect(vi.mocked(runWorkbenchJob).mock.lastCall![1]).toHaveProperty('multiPass',{passes:3,steps:5,denoise:0.4});
 // Presets and drafts keep it with the other options.
 const saved=captureStudioSettings()['studio.run.options'] as typeof defaultOptions;
 expect(saved.multiPass).toEqual({enabled:true,passes:3,steps:5,denoise:0.4});
 act(()=>{applyStudioSettings({'studio.run.options':{...saved,multiPass:undefined}});});
 expect(field('enabled')!.checked).toBe(false);
});
test('the plan names the passes, and a backend without the gate blocks Run with the reason',async()=>{
 pick({});
 const {show}=await mount([sdxl],evidence,{steps:20,checkpoint:sdxl.name});
 expect(planned().multiPass).toEqual({passes:3,steps:4,denoise:0.2});
 expect(document.querySelector('[data-plan-stage="multiPass"]')!.textContent).toContain('saved as Original');
 show();
 expect(run().disabled).toBe(true);
 expect(problem()).toContain('post-processing gate');
});
test('LTX says it has passes of its own and sends none on top',async()=>{
 pick({});
 const {show}=await mount([...ltxModels],videoEvidence,{pipeline:'t2v'});
 await waitFor(()=>expect(planned().family).toBe('ltx-2'));
 expect(planned()).not.toHaveProperty('multiPass');
 expect(screen.getByText(/LTX samples in passes of its own/)).toBeTruthy();
 show();
 expect([field('enabled')!.checked,field('enabled')!.disabled]).toEqual([false,true]);
 expect(document.querySelector('[data-multi-pass="unsupported"]')!.textContent).toContain('use Video passes under Options');
});
test('MiniMax H3 sends it, unless a kept draft needs the first sampler alone',async()=>{
 pick({passes:2});
 const h3=withNodes(videoEvidence as typeof evidence,'DEAS_VideoPostprocessGate');
 const {show}=await mount(h3VideoFiles(),h3,{pipeline:'t2v',steps:8});
 await waitFor(()=>expect(planned().multiPass).toEqual({passes:2,steps:2,denoise:0.2}));
 show();
 expect(problem()).toBeUndefined();
 act(()=>{applyStudioSettings({'studio.run.h3KeepLatent':true});});
 expect(run().disabled).toBe(true);
 expect(problem()).toContain('Keep the draft');
});
test('Wan keeps follow-up passes on the low-noise model and names the largest denoise',async()=>{
 pick({passes:2,denoise:0.6});
 const file=(name:string,category='diffusion_models'):LocalModel=>({category,name,family:'wan',path:'/m/'+name,size:1,info:null});
 const {show}=await mount([file('wan_high_noise.safetensors'),file('wan_low_noise.safetensors'),file('umt5_xxl.safetensors','text_encoders'),file('wan_2.1_vae.safetensors','vae')],withNodes(videoEvidence as typeof evidence,'DEAS_VideoPostprocessGate'),{pipeline:'i2v',steps:4});
 await waitFor(()=>expect(planned().family).toBe('wan'));
 show();
 expect(problem()).toContain('0.5 or less');
 fireEvent.change(field('denoise')!,{target:{value:'0.5'}});
 expect(problem()).toBeUndefined();
});
test('older options stay valid, the badge counts it only while on, and search opens the card',async()=>{
 const {multiPass,...older}=defaultOptions;
 expect(multiPass!.enabled).toBe(false);
 expect(isOptionsPref(older)).toBe(true);
 expect(isOptionsPref({...older,multiPass:{enabled:true,passes:1,steps:0,denoise:0.2}})).toBe(false);
 expect(changedOptions({...older,multiPass:{enabled:false,passes:4,steps:3,denoise:0.5}})).toEqual([]);
 expect(changedOptions({...older,multiPass:{enabled:true,passes:2,steps:0,denoise:0.2}})).toEqual(['multiPass']);
 const {show}=await mount([sdxl],image);show();
 const entry=searchIndex.find(e=>e.label==='studio.run.opt.multiPass')!;
 expect(document.querySelector(entry.target!)).not.toBeNull();
 expect(revealTarget(entry.target!)).toBeTruthy();
});
test('a running queue row names its pass, the measured time, steps, seed and checkpoint',async()=>{
 const intent={recipeId:'checkpoint-text-to-image-diagnostic',version:1,positivePrompt:'p',negativePrompt:'',checkpoint:'sub/a.safetensors',seed:77,width:512,height:512,steps:20,cfg:5,sampler:'euler',scheduler:'normal',outputPrefix:'raw/x'} as never;
 const live={...heldJob('live-job','running'),intent,progress:{value:3,max:4},samplingPass:{pass:2,of:3}};
 vi.mocked(readCurrentWorkbench).mockResolvedValue(collection([live,{...heldJob('done-job','succeeded'),intent}]) as never);
 vi.mocked(pollWorkbench).mockResolvedValue(collection([live,{...heldJob('done-job','succeeded'),intent}]) as never);
 await mount([sdxl],image);
 const row=await waitFor(()=>{const e=document.querySelector('[data-job-id="live-job"]');expect(e).not.toBeNull();return e!;});
 expect(row.textContent).toContain('Pass 2/3 · 3/4');
 expect(row.querySelector('[data-queue-live]')!.textContent).toMatch(/^0:0\d · 20 Steps · Seed 77 · a\.safetensors$/);
 expect(row.querySelector('[data-queue-elapsed]')!.getAttribute('title')).toContain('Measured by this window');
 expect(document.querySelector('[data-job-id="done-job"] [data-queue-live]')).toBeNull();
});
test('elapsed time restarts with the state and reads like a clock',()=>{
 const queued=observeState(undefined,'queued',1000);
 expect(observeState(queued,'queued',9000)).toBe(queued);
 expect(observeState(queued,'running',9000)).toEqual({state:'running',since:9000});
 expect([0,7400,750_000,3_723_000,-5].map(clock)).toEqual(['0:00','0:07','12:30','1:02:03','0:00']);
});
