import { dock, evidence, h3VideoFiles, heldJob, ltxModels, videoEvidence } from './Workbench.testHarness';
import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { expect, test, vi } from 'vitest';
import { Workbench } from './Workbench';
import { I18nProvider } from '../../i18n/I18nProvider';
import { checkRecipePrerequisites } from '../../lib/recipePrerequisites';
import { scanModels } from '../../lib/models';
import { runWorkbenchJob } from '../../lib/jobs';
import { applyStudioSettings, captureStudioSettings } from '../../lib/preferences';
import { defaultTve } from './TvePostControls';
import { defaultRegenerate } from './workbenchPrefs';
import { revealTarget, searchIndex } from '../../lib/search';

const upscaler='minimax_h3_latent_upscaler.safetensors';
async function mount(saved?:boolean,node=true){
 localStorage.setItem('deas.pref.studio.run.pipeline','"t2v"');
 localStorage.setItem('deas.pref.studio.run.latent.h3',JSON.stringify({enabled:true,model:upscaler,scale:2,steps:1,denoise:0.2}));
 if(saved!==undefined)localStorage.setItem('deas.pref.studio.run.streamDecode',JSON.stringify(saved));
 vi.mocked(scanModels).mockResolvedValue(h3VideoFiles());
 vi.mocked(checkRecipePrerequisites).mockResolvedValue({...videoEvidence,allowlist:{...videoEvidence.allowlist,nodes:[...videoEvidence.allowlist.nodes,'DEAS_VideoPostprocessGate','DaSiWaH3TiledUpscale',...(node?['DEAS_H3StreamVideoSave']:[])],h3LatentUpscaleModels:[upscaler]}});
 vi.mocked(runWorkbenchJob).mockResolvedValue(heldJob('stream','failed',evidence.baseUrl));
 const props={endpoint:evidence.baseUrl,roots:{models:'/m'}};
 const view=render(<I18nProvider><Workbench {...props} planVisible/></I18nProvider>);
 await waitFor(()=>expect(document.querySelector('[data-plan-intent]')?.textContent).toContain('video-generation'));
 const intent=JSON.parse(document.querySelector('[data-plan-intent]')!.textContent!);
 if(saved===true)expect(intent.streamDecode).toBe(true);else expect(intent).not.toHaveProperty('streamDecode');
 view.rerender(<I18nProvider><Workbench {...props}/></I18nProvider>);dock('Post-Processing');
 return view;
}

test.each([undefined,false,true])('H3 streaming restores %s, captures settings and emits only explicit true',async saved=>{
 await mount(saved);
 const toggle=document.querySelector<HTMLInputElement>('[data-stream-decode]');
 expect(toggle).not.toBeNull();
 expect(toggle!.checked).toBe(saved===true);
 expect(captureStudioSettings()['studio.run.streamDecode']).toBe(saved===true);
 act(()=>{expect(applyStudioSettings({'studio.run.streamDecode':true})).toBe(true);});
 expect(toggle!.checked).toBe(true);
 expect(document.querySelector('[data-post-card="latent"]')?.getAttribute('data-post-count')).toBe('1');
 expect(document.querySelector('[data-post-card="stream"]')?.getAttribute('data-post-count')).toBe('1');
 await waitFor(()=>expect(screen.getByRole('button',{name:'Run'})).toHaveProperty('disabled',false));
 fireEvent.click(screen.getByRole('button',{name:'Run'}));
 fireEvent.click(toggle!);
 await waitFor(()=>expect(runWorkbenchJob).toHaveBeenCalledTimes(1));
 expect(vi.mocked(runWorkbenchJob).mock.calls[0][1]).toMatchObject({streamDecode:true,latentUpscale:{model:upscaler}});
});

test('streaming stays explicit when a full-IMAGE option is enabled and search reveals its existing category',async()=>{
 await mount(true);
 const entry=searchIndex.find(e=>e.target==='[data-stream-decode]')!;
 expect(entry.dockTab).toBe('post');
 fireEvent.click(document.querySelector('[data-post-card="stream"]')!);
 expect(revealTarget(entry.target).state).toBe('revealed');
 expect(document.querySelector<HTMLInputElement>('[data-stream-decode]')!.checked).toBe(true);
 act(()=>{expect(applyStudioSettings({'studio.run.tve':{...defaultTve,denoise:true}})).toBe(true);});
 expect(document.querySelector('[data-stream-decode]')).toHaveProperty('checked',true);
 expect(screen.getByRole('button',{name:'Run'})).toHaveProperty('disabled',true);
 expect(document.body.textContent).toContain('whole IMAGE batch');
 fireEvent.click(document.querySelector('[data-stream-decode]')!);
 expect(captureStudioSettings()['studio.run.streamDecode']).toBe(false);
 expect(runWorkbenchJob).not.toHaveBeenCalled();
});

test('default-off streaming is omitted from the submitted intent',async()=>{
 await mount();
 await waitFor(()=>expect(screen.getByRole('button',{name:'Run'})).toHaveProperty('disabled',false));
 fireEvent.click(screen.getByRole('button',{name:'Run'}));
 await waitFor(()=>expect(runWorkbenchJob).toHaveBeenCalledTimes(1));
 expect(vi.mocked(runWorkbenchJob).mock.calls[0][1]).not.toHaveProperty('streamDecode');
});

test('saved explicit streaming cannot silently fall back when its capability is unavailable',async()=>{
 await mount(true,false);
 expect(screen.getByRole('button',{name:'Run'})).toHaveProperty('disabled',true);
 expect(document.body.textContent).toContain('DEAS_H3StreamVideoSave');
 expect(runWorkbenchJob).not.toHaveBeenCalled();
});

// P-02b2/P-02c2 follow-up: LTX rows expose the same explicit switch (the Stream category is their home);
// the reason chain names the family's own stream node, and the H3 latent-upscale prerequisite never gates LTX.
async function mountLtx(saved?:boolean,node:boolean|'2.5'=true,models=ltxModels){
 localStorage.setItem('deas.pref.studio.run.pipeline','"t2v"');
 if(saved!==undefined)localStorage.setItem('deas.pref.studio.run.streamDecode',JSON.stringify(saved));
 vi.mocked(scanModels).mockResolvedValue([...models]);
 vi.mocked(checkRecipePrerequisites).mockResolvedValue({...videoEvidence,allowlist:{...videoEvidence.allowlist,nodes:[...videoEvidence.allowlist.nodes,'UNETLoader','CLIPLoader','DualCLIPLoader','VAELoader',...(node?['DEAS_LTXStreamVideoSave',...(node==='2.5'?['DEAS_LTX25StreamVideoSave']:[])]:[])]}});
 vi.mocked(runWorkbenchJob).mockResolvedValue(heldJob('stream-ltx','failed',evidence.baseUrl));
 const props={endpoint:evidence.baseUrl,roots:{models:'/m'}};
 const view=render(<I18nProvider><Workbench {...props} planVisible/></I18nProvider>);
 await waitFor(()=>expect(document.querySelector('[data-plan-intent]')?.textContent).toContain('video-generation'));
 const intent=JSON.parse(document.querySelector('[data-plan-intent]')!.textContent!);
 view.rerender(<I18nProvider><Workbench {...props}/></I18nProvider>);dock('Post-Processing');
 return {view,intent};
}

test('LTX rows expose the stream toggle and emit only explicit true',async()=>{
 const {intent}=await mountLtx(true);
 expect(intent.streamDecode).toBe(true);
 const toggle=document.querySelector<HTMLInputElement>('[data-stream-decode]');
 expect(toggle).not.toBeNull();
 expect(toggle!.checked).toBe(true);
 expect(captureStudioSettings()['studio.run.streamDecode']).toBe(true);
});

test('LTX 2.5 streams through its own saver and names it when the backend is older',async()=>{
 const ltx25=ltxModels.map(m=>'family' in m?{...m,family:'ltx-2.5'}:m) as unknown as typeof ltxModels;
 const {view,intent}=await mountLtx(true,'2.5',ltx25);
 expect(intent.streamDecode).toBe(true);
 expect(document.querySelector('#wb-stream-help')?.textContent).not.toContain('DEAS_LTX25StreamVideoSave');
 view.unmount();
 await mountLtx(true,true,ltx25);
 expect(document.querySelector('#wb-stream-help')?.textContent).toContain('DEAS_LTX25StreamVideoSave');
 expect(screen.getByRole('button',{name:'Run'})).toHaveProperty('disabled',true);
});

test('LTX streaming without latent upscale is not gated by the H3 prerequisite and names its own node',async()=>{
 // LTX admits the control on any full-timeline row (no latent-upscale prerequisite); with the node
 // absent the reason names DEAS_LTXStreamVideoSave, never the H3 node.
 await mountLtx(true,false);
 expect(document.body.textContent).toContain('DEAS_LTXStreamVideoSave');
 expect(document.body.textContent).not.toContain('DEAS_H3StreamVideoSave');
});

// PLAN P-02d: on any stream family a streamable TVE chain (model upscale or RelayVSR, optional RIFE) makes the
// Stream control available without H3's latent upscale; the reason chain names the post saver, and a whole-clip
// chain (RTX) keeps it unavailable.
async function mountPost(node:boolean){
 localStorage.setItem('deas.pref.studio.run.pipeline','"t2v"');
 vi.mocked(scanModels).mockResolvedValue(h3VideoFiles());
 vi.mocked(checkRecipePrerequisites).mockResolvedValue({...videoEvidence,allowlist:{...videoEvidence.allowlist,nodes:[...videoEvidence.allowlist.nodes,'DEAS_VideoPostprocessGate','DEAS_H3StreamVideoSave',...(node?['DEAS_VideoPostStreamSave']:[])]}});
 const props={endpoint:evidence.baseUrl,roots:{models:'/m'}};
 render(<I18nProvider><Workbench {...props}/></I18nProvider>);
 await waitFor(()=>expect(screen.getByRole('button',{name:'Run'})).toBeTruthy());
 dock('Post-Processing');
 act(()=>{expect(applyStudioSettings({'studio.run.tve':{...defaultTve,upscaleModel:'2x.safetensors'}})).toBe(true);});
 fireEvent.click(document.querySelector('[data-post-card="stream"]')!);
 return document.querySelector<HTMLInputElement>('[data-stream-decode]')!;
}

test('a streamable TVE chain offers H3 streaming without latent upscale and names the post saver',async()=>{
 const toggle=await mountPost(true);
 await waitFor(()=>expect(toggle.disabled).toBe(false));
 expect(document.querySelector('#wb-stream-help')?.textContent).toContain('processed output');
 // A whole-clip chain on top makes it unavailable again: H3 without latent upscale names both ways in.
 act(()=>{expect(applyStudioSettings({'studio.run.tve':{...defaultTve,upscaleModel:'2x.safetensors',denoise:true}})).toBe(true);});
 await waitFor(()=>expect(toggle.disabled).toBe(true));
 expect(document.querySelector('#wb-stream-help')?.textContent).toContain('a TVE model upscale or RelayVSR');
});

test('a backend without the post stream saver names it instead of the fused H3 saver',async()=>{
 const toggle=await mountPost(false);
 await waitFor(()=>expect(document.querySelector('#wb-stream-help')?.textContent).toContain('DEAS_VideoPostStreamSave'));
 expect(toggle.disabled).toBe(true);
 expect(document.querySelector('#wb-stream-help')?.textContent).not.toContain('DEAS_H3StreamVideoSave');
});

test('Beginner turns off H3 options it does not show, so they cannot block Run, and Advanced gets them back',async()=>{
 const view=await mount(true);
 const hidden={'studio.run.regenerate.h3':{...defaultRegenerate,enabled:true},'studio.run.faceRefine':{auto:true,denoise:0.25,cropFactor:2.5,feather:6,prompt:'',minFace:24},'studio.run.imageFaceRefine':true};
 act(()=>{expect(applyStudioSettings(hidden)).toBe(true);});
 fireEvent.change(document.querySelector('[data-run-positive]')!,{target:{value:'a cat walks'}});
 const props={endpoint:evidence.baseUrl,roots:{models:'/m'}};
 view.rerender(<I18nProvider><Workbench {...props} beginner/></I18nProvider>);
 await waitFor(()=>expect(document.querySelector<HTMLButtonElement>('[data-run]')!.disabled).toBe(false));
 expect(document.querySelector('[data-stream-decode]')).toBeNull();
 expect(captureStudioSettings()).toMatchObject({'studio.run.streamDecode':false,'studio.run.regenerate.h3':{enabled:false},'studio.run.faceRefine':{auto:false},'studio.run.imageFaceRefine':false});
 view.rerender(<I18nProvider><Workbench {...props}/></I18nProvider>);
 await waitFor(()=>expect(captureStudioSettings()).toMatchObject({...hidden,'studio.run.streamDecode':true}));
});
