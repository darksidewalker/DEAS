import { dock, evidence, h3VideoFiles, heldJob, ltxModels, videoEvidence } from './Workbench.testHarness';
import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { expect, test, vi } from 'vitest';
import { Workbench } from './Workbench';
import { I18nProvider } from '../../i18n/I18nProvider';
import { checkRecipePrerequisites } from '../../lib/recipePrerequisites';
import { scanModels, type LocalModel } from '../../lib/models';
import { runWorkbenchJob } from '../../lib/jobs';
import { applyStudioSettings } from '../../lib/preferences';
import { defaultPlan } from '../../lib/continuity';
import { h3PlanKey } from '../../lib/continuityPlans';
import { changedOptions } from './dockBadges';
import { defaultOptions, isOptionsPref } from './OptionsPanel';
import { historyRestore, type RestoreContext } from './history';
import { revealTarget, searchIndex } from '../../lib/search';

const nodes=['VAEDecodeAudio','SaveAudioAdvanced','DEAS_VideoPostprocessGate'];
const allow=(list=nodes)=>({...videoEvidence,allowlist:{...videoEvidence.allowlist,nodes:[...videoEvidence.allowlist.nodes.filter(n=>!nodes.includes(n)),...list]}});
const planned=()=>JSON.parse(document.querySelector('[data-plan-intent]')!.textContent!);
const pick=()=>document.querySelector<HTMLSelectElement>('[data-audio-only-size]')!;
const run=()=>screen.getByRole('button',{name:'Run'}) as HTMLButtonElement;
async function mount(models:LocalModel[],backend:object,prefs:Record<string,unknown>={}){
 for(const [k,v] of Object.entries({pipeline:'t2v',resolution:'fixed',width:1024,height:768,...prefs}))localStorage.setItem(`deas.pref.studio.run.${k}`,JSON.stringify(v));
 vi.mocked(scanModels).mockResolvedValue(models);
 vi.mocked(checkRecipePrerequisites).mockResolvedValue(backend as never);
 vi.mocked(runWorkbenchJob).mockResolvedValue({...heldJob('sound','failed'),error:'fixture'});
 const ui=(planVisible:boolean)=><I18nProvider><Workbench endpoint={evidence.baseUrl} roots={{models:'/m'}} planVisible={planVisible}/></I18nProvider>;
 const view=render(ui(true));
 await waitFor(()=>expect(document.querySelector('[data-plan-intent]')).not.toBeNull());
 await waitFor(()=>expect(screen.queryByText(/Checking|not been read/)).toBeNull());
 return {show:()=>{view.rerender(ui(false));dock('Options');},plan:()=>view.rerender(ui(true))};
}

test('off by default; a size sends a small run without picture stages and leaves the Settings size alone',async()=>{
 const options={...defaultOptions,speed:'fast',multiPass:{enabled:true,passes:2,steps:0,denoise:0.2}};
 const {show,plan}=await mount(h3VideoFiles(),allow(),{options,h3KeepLatent:true});
 expect(planned().h3).not.toHaveProperty('audioOnly');
 expect(planned().multiPass).toBeTruthy();
 show();
 expect([pick().value,pick().disabled]).toEqual(['',false]);
 fireEvent.change(pick(),{target:{value:'384'}});
 await waitFor(()=>expect(run().disabled).toBe(false)); // multi-pass beside a kept draft blocks a video run
 fireEvent.click(run());
 await waitFor(()=>expect(runWorkbenchJob).toHaveBeenCalledTimes(1));
 const sent=vi.mocked(runWorkbenchJob).mock.lastCall![1] as unknown as Record<string,unknown>&{h3:Record<string,unknown>;outputPrefix:string};
 expect(sent).toMatchObject({width:384,height:384,h3:{audioOnly:true}});
 for(const key of ['multiPass','videoPost','latentUpscale','faceRefine','streamDecode','enhancedPreview','exactSize','options'])expect(sent).not.toHaveProperty(key);
 expect(sent.h3).not.toHaveProperty('continuity');
 expect(sent.outputPrefix).toMatch(/^raw\/audio\//);
 plan();
 expect(document.querySelector('[data-plan-stage="output"]')!.textContent).toContain('FLAC');
 act(()=>{applyStudioSettings({'studio.run.options':{...options,audioOnly:'canvas'}});});
 expect(planned()).toMatchObject({width:1024,height:768,h3:{audioOnly:true}});
});
test('Continuity blocks Run with the reason on the card',async()=>{
 const problem=()=>document.querySelector('[data-option="audioOnly"] [role="alert"]')?.textContent;
 localStorage.setItem(`deas.pref.${h3PlanKey}`,JSON.stringify({...defaultPlan(),enabled:true}));
 const {show}=await mount(h3VideoFiles(),allow(),{options:{...defaultOptions,audioOnly:'256'}});
 show();
 expect(run().disabled).toBe(true);
 expect(problem()).toContain('does not work with Continuity');
 fireEvent.change(pick(),{target:{value:''}});
 expect([run().disabled,problem()]).toEqual([false,undefined]);
});
test('a backend without the audio nodes blocks Run',async()=>{
 const {show}=await mount(h3VideoFiles(),allow(['DEAS_VideoPostprocessGate']),{options:{...defaultOptions,audioOnly:'256'}});
 show();
 expect(run().disabled).toBe(true);
});
test('other video models ignore it and say why',async()=>{
 const {show}=await mount([...ltxModels],allow(),{options:{...defaultOptions,audioOnly:'256'}});
 await waitFor(()=>expect(planned().family).toBe('ltx-2'));
 expect(planned()).toMatchObject({width:1024,height:768});
 show();
 expect([pick().value,pick().disabled,pick().title]).toEqual(['',true,'Needs a MiniMax H3 video model.']);
});
test('older options stay valid, the badge counts it, search opens the card and history restores the size',async()=>{
 const {audioOnly,...older}=defaultOptions;
 expect(audioOnly).toBe('');
 expect(isOptionsPref(older)).toBe(true);
 expect(isOptionsPref({...older,audioOnly:'300'})).toBe(false);
 expect(changedOptions({...older,audioOnly:'256'})).toEqual(['audioOnly']);
 const {show}=await mount(h3VideoFiles(),allow(),{options:{...defaultOptions,audioOnly:'256'}});
 const intent=planned(),context={endpoint:evidence.baseUrl,models:h3VideoFiles(),allow:allow().allowlist} as unknown as RestoreContext;
 const restored=(size:number)=>historyRestore({intent:{...intent,height:size},backendOrigin:evidence.baseUrl} as never,context).options.audioOnly;
 expect([restored(256),restored(512)]).toEqual(['256','canvas']);
 show();
 expect(revealTarget(searchIndex.find(e=>e.label==='studio.run.opt.audioOnly')!.target!)).toBeTruthy();
});
