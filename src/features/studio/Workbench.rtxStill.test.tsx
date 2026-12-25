// Image runs carry the RTX post stage as `rtxPost`, driven by the SAME remembered TVE controls
// the video page uses (owner ruling 2026-12-13: any image family, any image mode); untouched prefs
// never carry the key, and a pack without the refiner node never carries it either.
import { adopt, choosePipe, dock, h3VideoFiles, heldJob, mediaEntries, openHistoryRecord, pipe, recentHistoryRecord, videoEvidence } from './Workbench.testHarness';
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { expect, test, vi } from 'vitest';
import { Workbench } from './Workbench';
import { I18nProvider } from '../../i18n/I18nProvider';
import { checkRecipePrerequisites } from '../../lib/recipePrerequisites';
import { invoke } from '@tauri-apps/api/core';
import { scanModels } from '../../lib/models';
import { runWorkbenchJob, uploadInput } from '../../lib/jobs';
import { captureStudioSettings } from '../../lib/preferences';
import { defaultTve, type TvePref } from './TvePostControls';

const rtxNode='DaSiWa_RTX_UpscalerRefiner';

async function rtxStillFixture(opts:{tve?:Partial<TvePref>;checkpoint?:string;nodes?:boolean}={}){
 const {tve={},checkpoint='h3.safetensors',nodes=true}=opts;
 localStorage.setItem('deas.pref.studio.run.pipeline',JSON.stringify('i2i'));
 localStorage.setItem('deas.pref.studio.run.checkpoint',JSON.stringify(checkpoint));
 localStorage.setItem('deas.pref.studio.run.tve',JSON.stringify({...defaultTve,...tve}));
 vi.mocked(scanModels).mockResolvedValue([...h3VideoFiles(),{category:'checkpoints',name:'a.safetensors',family:'sdxl',path:'/m/a',size:1,info:null}]);
 vi.mocked(checkRecipePrerequisites).mockResolvedValue({...videoEvidence,allowlist:{...videoEvidence.allowlist,
  nodes:[...videoEvidence.allowlist.nodes,'LoadImage','MiniMaxH3ReferenceToVideo','DEAS_ImagePostprocessGate',...(nodes?[rtxNode]:[])],
  checkpoints:[...videoEvidence.allowlist.checkpoints??[],'a.safetensors']}});
 vi.mocked(invoke).mockImplementation(async(_c,args)=>({path:(args as {path:string})?.path,parent:'/env',entries:mediaEntries,truncated:false}));
 vi.mocked(uploadInput).mockImplementation(async(_url,path)=>'deas-inputs/'+path.split('/').at(-1));
 vi.mocked(runWorkbenchJob).mockResolvedValue(heldJob('rtx-still','failed',videoEvidence.baseUrl));
 render(<I18nProvider><Workbench endpoint={videoEvidence.baseUrl} roots={{models:'/m',input:'/env/ComfyUI/input',output:'/out'}}/></I18nProvider>);
 await waitFor(()=>expect(pipe('Image → Image').disabled).toBe(false));
 choosePipe('Image → Image');
 fireEvent.click(within(screen.getByRole('group',{name:'Environment folders'})).getByRole('button',{name:'Input'}));
 fireEvent.click(await screen.findByRole('button',{name:'ref.png'}));adopt();
 const img=(await screen.findAllByRole('img',{name:'ref.png'})).find(e=>e.classList.contains('wb-zoomable'))!;
 Object.defineProperties(img,{naturalWidth:{value:1024},naturalHeight:{value:768}});fireEvent.load(img);
}
const runButton=async()=>{await waitFor(()=>expect(screen.getByRole('button',{name:'Run'})).toHaveProperty('disabled',false));fireEvent.click(screen.getByRole('button',{name:'Run'}));await waitFor(()=>expect(runWorkbenchJob).toHaveBeenCalledTimes(1));};

test('H3 still Run carries the remembered RTX stages as rtxPost, flipped through the rendered TVE controls',async()=>{
 await rtxStillFixture();
 dock('Post-Processing');
 fireEvent.click(document.querySelector('[data-post-card="tve-rtx"]')!);
 const up=document.querySelector<HTMLInputElement>('[data-tve-post="rtxUpscale"]')!;
 const den=document.querySelector<HTMLInputElement>('[data-tve-post="denoise"]')!;
 await waitFor(()=>expect(up.disabled).toBe(false));
 // W6: the image card hides the memory-tier block - the image arm sends neither diskOutput nor
 // chunkFrames (they are `videoPost` consumers), so the controls never render on an image pipeline.
 expect(document.querySelector('[data-post-category="tve-rtx"] [data-tve-post="rtxMemory"]')).toBeNull();
 expect(document.querySelector('[data-post-category="tve-rtx"] [data-tve-post="chunkFrames"]')).toBeNull();
 expect(up.checked).toBe(false);expect(den.checked).toBe(false);
 fireEvent.click(den);fireEvent.click(up);
 await runButton();
 expect(vi.mocked(runWorkbenchJob).mock.calls[0][1]).toMatchObject({recipeId:'checkpoint-text-to-image-diagnostic',family:'minimax-h3',h3Edit:expect.any(Object),inputImage:'ref.png',rtxPost:{denoise:'Ultra',upscale:{mode:'VSR',quality:'Ultra',scale:2}}});
});

test('an untouched H3 still keeps the intent byte-clean: no rtxPost',async()=>{
 await rtxStillFixture();
 await runButton();
 expect(vi.mocked(runWorkbenchJob).mock.calls[0][1]).not.toHaveProperty('rtxPost');
});

test('a non-H3 image run carries rtxPost when the TVE prefs are set (owner ruling 2026-12-13)',async()=>{
 await rtxStillFixture({checkpoint:'a.safetensors',tve:{rtxUpscale:true,denoise:true,deblur:true}});
 dock('Post-Processing');
 expect(document.querySelector('[data-post-card="tve-rtx"]')).toHaveProperty('disabled',false);
 await runButton();
 const intent=vi.mocked(runWorkbenchJob).mock.calls[0][1];
 expect(intent).toMatchObject({checkpoint:'a.safetensors',rtxPost:{denoise:'Ultra',deblur:'Ultra',upscale:{mode:'VSR',quality:'Ultra',scale:2}}});
});

test('the composed image Run strips rtxPost when a refused leg is active; the plain Run still carries it (W1 leg law)',async()=>{
 // The engine refuses `rtxPost` beside refine / inputResize / inpaintCrop / a reshaping latentUpscale at
 // BOTH walls (`jobs_video_post::rtx_post_leg_refusal`, mirrored in `rtxPostRefusedLeg`); the composed
 // run strips the stage instead of sending a row that fails deterministically at submit.
 await rtxStillFixture({checkpoint:'a.safetensors',tve:{denoise:true}});
 dock('Post-Processing');
 fireEvent.click(document.querySelector('[data-post-card="refine"]')!);
 fireEvent.click(screen.getByRole('checkbox',{name:'Refine / Upscale after every run'}));
 fireEvent.click(screen.getByRole('button',{name:'Close'}));
 await waitFor(()=>expect(screen.getByRole('button',{name:'Run'})).toHaveProperty('disabled',false));
 fireEvent.click(screen.getByRole('button',{name:'Run'}));
 await waitFor(()=>expect(runWorkbenchJob).toHaveBeenCalledTimes(1));
 const composed=vi.mocked(runWorkbenchJob).mock.calls[0][1];
 expect(composed).toMatchObject({refine:{denoise:expect.any(Number)}});
 expect(composed).not.toHaveProperty('rtxPost');
 // The same remembered prefs with the refused leg switched off: the plain run still carries the stage.
 fireEvent.click(document.querySelector('[data-post-card="refine"]')!);
 fireEvent.click(screen.getByRole('checkbox',{name:'Refine / Upscale after every run'}));
 fireEvent.click(screen.getByRole('button',{name:'Close'}));
 await waitFor(()=>expect(screen.getByRole('button',{name:'Run'})).toHaveProperty('disabled',false));
 fireEvent.click(screen.getByRole('button',{name:'Run'}));
 await waitFor(()=>expect(runWorkbenchJob).toHaveBeenCalledTimes(2));
 const plain=vi.mocked(runWorkbenchJob).mock.calls[1][1];
 expect(plain).toMatchObject({rtxPost:{denoise:'Ultra'}});
 expect(plain).not.toHaveProperty('refine');
});

test('history restore of a still rtxPost seeds the shared TVE memory, field by field',async()=>{
 await rtxStillFixture();
 const base={recipeId:'checkpoint-text-to-image-diagnostic' as const,version:1 as const,family:'minimax-h3',positivePrompt:'old portrait',negativePrompt:'',checkpoint:'h3.safetensors',seed:42,width:1024,height:768,steps:8,cfg:1,sampler:'euler',scheduler:'normal',outputPrefix:'raw/image/history',h3Edit:{shiftVideo:10,shiftAudio:3},inputImage:'ref.png',denoise:1,rtxPost:{denoise:'High' as const,upscale:{mode:'Streaming Ultra' as const,quality:'High' as const,scale:3}}};
 const saved=recentHistoryRecord(base);
 vi.mocked(invoke).mockImplementation(async(command,args)=>command==='native_jobs_history'?{schemaVersion:1,records:[saved],readOnly:false,error:null}:{path:(args as {path:string})?.path,parent:'/env',entries:mediaEntries,truncated:false});
 await openHistoryRecord();fireEvent.click(document.querySelector('[data-history-apply]')!);
 fireEvent.click(screen.getByRole('button',{name:'Close history'}));
 expect(captureStudioSettings()['studio.run.tve']).toMatchObject({denoise:true,denoiseQuality:'High',deblur:false,rtxUpscale:true,rtxMode:'Streaming Ultra',rtxQuality:'High',rtxScale:3});
 expect(runWorkbenchJob).not.toHaveBeenCalled();
});

test('a still whose node pack lacks the RTX refiner keeps the prefs but emits no rtxPost',async()=>{
 await rtxStillFixture({tve:{rtxUpscale:true},nodes:false});
 dock('Post-Processing');
 // W5: the badge is honest for what the pressed Run sends - the pack lacks the refiner node, the image
 // Run drops the stage, so the count excludes it while the pref stays remembered.
 expect(document.querySelector<HTMLButtonElement>('[data-post-card="tve-rtx"]')!.dataset.postCount).toBe('0');
 fireEvent.click(document.querySelector('[data-post-card="tve-rtx"]')!);
 await waitFor(()=>expect(document.querySelector<HTMLInputElement>('[data-tve-post="rtxUpscale"]')!.disabled).toBe(true));
 await runButton();
 expect(vi.mocked(runWorkbenchJob).mock.calls[0][1]).not.toHaveProperty('rtxPost');
});

test('the viewer refine-only path is EXCLUDED from the RTX stage even while the badge counts it (D10)',async()=>{
 // The dock badge counts the remembered RTX stages for the image pipeline (the full Run path carries
 // them), but the viewer's refine/upscale-only run drops `rtxPost` by design - the exclusion D10 pins.
 await rtxStillFixture({checkpoint:'a.safetensors',tve:{denoise:true,rtxUpscale:true}});
 dock('Post-Processing');
 const card=document.querySelector<HTMLButtonElement>('[data-post-card="tve-rtx"]')!;
 await waitFor(()=>expect(card.dataset.postCount).toBe('2'));
 fireEvent.click(document.querySelector('[data-more]')!);
 const refine=document.querySelector('[data-run-post]') as HTMLButtonElement;
 await waitFor(()=>expect(refine.disabled).toBe(false));
 fireEvent.click(refine);
 await waitFor(()=>expect(runWorkbenchJob).toHaveBeenCalledTimes(1));
 const intent=vi.mocked(runWorkbenchJob).mock.calls[0][1];
 expect(intent).not.toHaveProperty('rtxPost');
 expect(intent).toMatchObject({inputImage:'ref.png'});
});

test('"Use these settings" on a still made with Hi-Res Regenerate restores Regenerate, not the plain latent upscale',async()=>{
 await rtxStillFixture();
 const regenerate={lora:'H3/open_h3_regenerate_2k_h3.safetensors',target:'2K' as const,strength:0.8,start:0.6,spatialTiling:false};
 const saved=recentHistoryRecord({recipeId:'checkpoint-text-to-image-diagnostic' as const,version:1 as const,family:'minimax-h3',positivePrompt:'old portrait',negativePrompt:'',checkpoint:'h3.safetensors',seed:42,width:1024,height:768,steps:8,cfg:1,sampler:'euler',scheduler:'normal',outputPrefix:'raw/image/history',h3Edit:{shiftVideo:10,shiftAudio:3},inputImage:'ref.png',denoise:1,latentUpscale:{model:'minimax_h3_latent_upscaler_3d_conv_v1_bf16.safetensors',regenerate}});
 vi.mocked(invoke).mockImplementation(async(command,args)=>command==='native_jobs_history'?{schemaVersion:1,records:[saved],readOnly:false,error:null}:{path:(args as {path:string})?.path,parent:'/env',entries:mediaEntries,truncated:false});
 await openHistoryRecord();fireEvent.click(document.querySelector('[data-history-apply]')!);
 const settings=captureStudioSettings();
 expect(settings['studio.run.latent.h3']).toMatchObject({enabled:false});
 expect(settings['studio.run.regenerate.h3']).toMatchObject({enabled:true,model:'minimax_h3_latent_upscaler_3d_conv_v1_bf16.safetensors',...regenerate});
});
