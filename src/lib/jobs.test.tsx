import { afterEach, expect, test, vi } from 'vitest';
import { invoke, isTauri } from '@tauri-apps/api/core';
import { autoRefine, waitForWorkbenchJob, isImageIntent, stopWorkbench, runWorkbenchJob, readCurrentWorkbench, pollWorkbench, prepareDiagnosticJob, submitDiagnosticJob, readDiagnosticJobStatus, readCurrentDiagnosticJob, loadDiagnosticJobOutput, exportDiagnosticJobOutput } from './jobs';
import { areaPixels, compileRecipe, RecipeCompileError, type DiagnosticImageIntentV1 } from './execution';
vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(), isTauri: vi.fn(() => true) }));
afterEach(() => { vi.resetAllMocks(); vi.unstubAllGlobals(); });
const intent: DiagnosticImageIntentV1 = {
  recipeId: 'checkpoint-text-to-image-diagnostic', version: 1, positivePrompt: 'test', negativePrompt: '',
  checkpoint: 'observed.safetensors', seed: 0, width: 512, height: 512, steps: 20, cfg: 7,
  sampler: 'euler', scheduler: 'normal', outputPrefix: 'DEAS_diagnostic',
};
test('auto-refine forwards explicit consent, immutable settings, target order and the admission fence',async()=>{
 vi.mocked(isTauri).mockReturnValue(true);vi.mocked(invoke).mockResolvedValue({job:null,skipped:2});
 const settings={checkpoint:'SAM3/sam3.1.safetensors',targets:['eyes','feet','hands'],denoise:0.3,margin:32,maskBlur:8,threshold:0.5};
 expect(await autoRefine('http://127.0.0.1:9',intent,settings,7,'source-job')).toEqual({job:null,skipped:2});
 expect(invoke).toHaveBeenCalledWith('native_auto_refine',{baseUrl:'http://127.0.0.1:9',intent,settings,confirmed:true,admissionEpoch:7,sourceJobId:'source-job',masks:[]});
 vi.mocked(invoke).mockResolvedValue({state:'running'});await expect(autoRefine('http://127.0.0.1:9',intent,settings,7)).rejects.toThrow('Invalid native auto-refine result');
});
test.each([false,true])('SAM video analysis submits the exact separate recipe through Workbench IPC with consent and epoch (cuts=%s)',async cuts=>{
 vi.mocked(isTauri).mockReturnValue(true);vi.mocked(invoke).mockResolvedValue({id:'face-mask-job'});
 const analysis={recipeId:'sam3-video-mask',version:1,checkpoint:'SAM3/sam3.1.safetensors',sourceVideo:'source.mp4',outputPrefix:'DEAS/SAM3/face-mask',threshold:0.5,maxObjects:4,detectInterval:1,startSeconds:0,durationSeconds:2,...(cuts?{sceneThreshold:0.3}:{})} as const;
 expect(isImageIntent(analysis)).toBe(false);
 await runWorkbenchJob('http://127.0.0.1:9',analysis,7);
 expect(invoke).toHaveBeenCalledExactlyOnceWith('native_workbench_run',{baseUrl:'http://127.0.0.1:9',intent:analysis,confirmed:true,admissionEpoch:7});
 expect(Object.hasOwn(analysis,'sceneThreshold')).toBe(cuts);
});
test('SAM jobs cannot be mistaken for image-generation intents or retried on unknown status',async()=>{
 const sam={recipeId:'sam3-mask',version:1,checkpoint:'sam.safetensors',inputImage:'in.png',width:512,height:512,outputPrefix:'mask',threshold:0.5,prompt:'eyes'} as const;
 expect(isImageIntent(sam)).toBe(false);expect(isImageIntent(intent)).toBe(true);
 const job={id:'sam-job',baseUrl:'http://127.0.0.1:9',promptId:'p',state:'unknown' as const,outputs:[],error:null,generationReady:false as const,intent:sam};
 await expect(waitForWorkbenchJob(job,()=>true)).rejects.toThrow('unknown');expect(invoke).not.toHaveBeenCalled();
});
test.each(['cancelled','failed','unknown'] as const)('terminal waiter preserves structured %s identity without retry',async state=>{
 const job={id:'terminal-job',baseUrl:'http://127.0.0.1:9',promptId:'p',state,outputs:[],error:'native outcome',generationReady:false as const,intent};
 await expect(waitForWorkbenchJob(job,()=>true)).rejects.toMatchObject({message:'native outcome',jobState:state,jobId:job.id});
 expect(invoke).not.toHaveBeenCalled();
});
test('one unclear answer does not end the wait, lasting ones do',async()=>{
 vi.useFakeTimers();
 try{
  vi.mocked(isTauri).mockReturnValue(true);
  const job={id:'waited',baseUrl:'http://127.0.0.1:9',promptId:'p',state:'running' as const,outputs:[],error:null,generationReady:false as const,intent};
  const answer=(...states:string[])=>vi.mocked(invoke).mockImplementation(async()=>({admissionEpoch:0,jobs:[{...job,state:states.length>1?states.shift():states[0]}]}));
  answer('unknown','running','unknown','succeeded');
  const done=waitForWorkbenchJob(job,()=>true);await vi.advanceTimersByTimeAsync(5000);
  expect((await done).state).toBe('succeeded');
  answer('unknown');
  const lost=expect(waitForWorkbenchJob(job,()=>true)).rejects.toMatchObject({jobState:'unknown'});
  await vi.advanceTimersByTimeAsync(60_000);await lost;
 }finally{vi.useRealTimers();}
});
// Mage-Flow: one encode node carries prompt, negative and latent (no EmptyLatentImage, no separate negative node).
test('Mage-Flow compiles the combined encode node', () => {
  const nodes = ['UNETLoader', 'CLIPLoader', 'VAELoader', 'KSampler', 'VAEDecode', 'SaveImage', 'TextEncodeMageFlowEdit'];
  const allow = { nodes, checkpoints: [intent.checkpoint], diffusionModels: ['mage_flow_int8_convrot.safetensors'], textEncoders: ['qwen3vl_4b_bf16.safetensors'], clipTypes: ['mage'], vaes: ['mage_flow_vae_bf16.safetensors'], samplers: ['euler'], schedulers: ['simple'] };
  const g = compileRecipe({ ...intent, checkpoint: 'mage_flow_int8_convrot.safetensors', steps: 30, cfg: 5, sampler: 'euler', scheduler: 'simple', diffusion: { textEncoder: 'qwen3vl_4b_bf16.safetensors', clipType: 'mage', vae: 'mage_flow_vae_bf16.safetensors', family: 'mage' } }, allow).graph;
  expect(g['2']).toEqual({ class_type: 'TextEncodeMageFlowEdit', inputs: { clip: ['C', 0], prompt: intent.positivePrompt, negative_prompt: intent.negativePrompt, width: 512, height: 512, batch_size: 1 } });
  expect(g['3']).toBeUndefined();
  expect(g['4']).toBeUndefined();
  expect(g['5'].inputs.positive).toEqual(['2', 0]);
  expect(g['5'].inputs.negative).toEqual(['2', 1]);
  expect(g['5'].inputs.latent_image).toEqual(['2', 2]);
});
// MD-10 slice B: the H3-Image cond node takes reference pictures itself - image_1 is the picture
// to edit, the rest are <Picture n> references; the graph shape matches jobs.rs's cond-node arm.
test('H3-Image references wire into the cond node autogrow inputs', () => {
  const nodes = ['UNETLoader', 'CLIPLoader', 'VAELoader', 'KSampler', 'VAEDecode', 'SaveImage', 'ConditioningZeroOut', 'MiniMaxH3ImageConditioning', 'LoadImage'];
  const allow = { nodes, checkpoints: ['minimax_h3_image_pruned_bf16.safetensors'], diffusionModels: ['minimax_h3_image_pruned_bf16.safetensors'], textEncoders: ['qwen3vl_32b_minimax_h3_int8_convrot.safetensors'], clipTypes: ['minimax'], vaes: ['minimax_h3_image_vae_fp16.safetensors'], images: ['edit.png', 'ref_one.png', 'ref_two.png'], samplers: ['euler'], schedulers: ['simple'] };
  const g = compileRecipe({ ...intent, checkpoint: 'minimax_h3_image_pruned_bf16.safetensors', width: 2048, height: 2048, steps: 6, cfg: 1, sampler: 'euler', scheduler: 'simple', diffusion: { textEncoder: 'qwen3vl_32b_minimax_h3_int8_convrot.safetensors', clipType: 'minimax', vae: 'minimax_h3_image_vae_fp16.safetensors', family: 'minimax-h3-image' }, nativeImageReference: { method: 'minimax-h3', images: ['edit.png', 'ref_one.png', 'ref_two.png'] } }, allow).graph;
  expect(g['2'].class_type).toBe('MiniMaxH3ImageConditioning');
  expect(g['2'].inputs.image_1).toEqual(['RI0', 0]);
  expect(g['2'].inputs.image_2).toEqual(['RI1', 0]);
  expect(g['2'].inputs.image_3).toEqual(['RI2', 0]);
  expect(g.RI0).toEqual({ class_type: 'LoadImage', inputs: { image: 'edit.png' } });
  expect(g.RI2.inputs.image).toBe('ref_two.png');
  expect(g['2'].inputs.width).toBe(2048);
  expect(g['3'].class_type).toBe('ConditioningZeroOut');
  expect(g['5'].inputs.latent_image).toEqual(['2', 1]);
});
// MD-12: the resolution knob rides the qwen encoder node when set; unset keeps the zero law
// (resolution 0 + the QR scale pinning the first reference to the canvas) - the graph shape
// mirrors jobs.rs's qwen arm exactly.
test('qwen references pass the resolution knob and keep the zero law when unset', () => {
  const nodes = ['UNETLoader', 'CLIPLoader', 'VAELoader', 'KSampler', 'VAEDecode', 'SaveImage', 'CLIPTextEncode', 'TextEncodeQwenImage21', 'LoadImage', 'ImageScale'];
  const allow = { nodes, checkpoints: ['qwen.safetensors'], diffusionModels: ['qwen.safetensors'], textEncoders: ['qwen.safetensors'], clipTypes: ['qwen_image'], vaes: ['qwen-vae.safetensors'], images: ['first.png', 'second.png'], samplers: ['euler'], schedulers: ['normal'] };
  const row = { ...intent, checkpoint: 'qwen.safetensors', diffusion: { textEncoder: 'qwen.safetensors', clipType: 'qwen_image', vae: 'qwen-vae.safetensors' }, nativeImageReference: { method: 'qwen-image-2.1' as const, images: ['first.png', 'second.png'] } };
  const unset = compileRecipe(row, allow).graph;
  expect(unset['QI'].inputs.resolution).toBe(0);
  expect(unset['QI'].inputs['images.image_1']).toEqual(['QR', 0]);
  expect(unset.QR).toBeDefined();
  const set = compileRecipe({ ...row, nativeImageReference: { ...row.nativeImageReference, resolution: 1024 } }, allow).graph;
  expect(set['QI'].inputs.resolution).toBe(1024);
  expect(set['QI'].inputs['images.image_1']).toEqual(['RI0', 0]);
  expect(set.QR).toBeUndefined();
});
// Flux.2: the family declares Flux2Scheduler, so the graph is the sigma path, not KSampler.
test('Flux.2 compiles Flux2Scheduler instead of KSampler', () => {
  const nodes = ['UNETLoader', 'CLIPLoader', 'VAELoader', 'CLIPTextEncode', 'VAEDecode', 'SaveImage', 'EmptyFlux2LatentImage', 'RandomNoise', 'CFGGuider', 'KSamplerSelect', 'Flux2Scheduler', 'SamplerCustomAdvanced'];
  const allow = { nodes, checkpoints: [intent.checkpoint], diffusionModels: ['flux-2-klein-base-4b-fp8.safetensors'], textEncoders: ['qwen_3_4b.safetensors'], clipTypes: ['flux2'], vaes: ['flux2-vae.safetensors'], samplers: ['euler'], schedulers: ['simple', 'normal'] };
  const g = compileRecipe({ ...intent, checkpoint: 'flux-2-klein-base-4b-fp8.safetensors', cfg: 5, diffusion: { textEncoder: 'qwen_3_4b.safetensors', clipType: 'flux2', vae: 'flux2-vae.safetensors', family: 'flux2' } }, allow).graph;
  expect(g['4'].class_type).toBe('EmptyFlux2LatentImage');
  expect(g.Z).toEqual({ class_type: 'Flux2Scheduler', inputs: { steps: 20, width: 512, height: 512 } });
  expect(g['5'].class_type).toBe('SamplerCustomAdvanced');
  expect(g['5'].inputs.sigmas).toEqual(['Z', 0]);
  expect(g.G.inputs.cfg).toBe(5);
});
test('Flux.2 refine runs only the schedule tail its denoise asks for, tiled too',()=>{
 const nodes=['UNETLoader','CLIPLoader','VAELoader','CLIPTextEncode','VAEDecode','VAEEncode','SaveImage','EmptyFlux2LatentImage','RandomNoise','CFGGuider','KSamplerSelect','Flux2Scheduler','SamplerCustomAdvanced','SplitSigmas','ImageScale','DEAS_ImagePostprocessGate','DaSiWaTiledDiffusion'];
 const allow={nodes,imagePostprocessGate:true,checkpoints:[],diffusionModels:['flux.safetensors'],textEncoders:['qwen.safetensors'],clipTypes:['flux2'],vaes:['ae.safetensors'],samplers:['euler'],schedulers:['normal']};
 const row={...intent,checkpoint:'flux.safetensors',diffusion:{textEncoder:'qwen.safetensors',clipType:'flux2',vae:'ae.safetensors',family:'flux2'},refine:{width:1024,height:1024,denoise:0.4,tiled:{tileWidth:768,tileHeight:768,overlap:64}}};
 const g=compileRecipe(row,allow).graph;
 expect(g.RZ).toEqual({class_type:'Flux2Scheduler',inputs:{steps:50,width:1024,height:1024}});
 expect(g.RZD.inputs).toEqual({sigmas:['RZ',0],step:30});
 expect(g.R5).toEqual({class_type:'SamplerCustomAdvanced',inputs:{noise:['N',0],guider:['RG',0],sampler:['Q',0],sigmas:['RZD',1],latent_image:['RE',0]}});
 expect(g.RT.inputs.model).toEqual(g.G.inputs.model);
});
test('Flux.2 masked refinement keeps sampler step count and derives denoise at the cropped canvas',()=>{
 const mask='deas-masks/00000000-0000-0000-0000-000000000001.png';
 const nodes=['UNETLoader','CLIPLoader','VAELoader','CLIPTextEncode','VAEDecode','SaveImage','EmptyFlux2LatentImage','RandomNoise','CFGGuider','KSamplerSelect','Flux2Scheduler','SamplerCustomAdvanced','SplitSigmas','LoadImage','VAEEncode','LoadImageMask','SetLatentNoiseMask','ImageCompositeMasked','ImageCrop','ImageScale','CropMask','MaskToImage','ImageToMask'];
 const allow={nodes,checkpoints:[],diffusionModels:['flux.safetensors'],textEncoders:['qwen.safetensors'],clipTypes:['flux2'],vaes:['ae.safetensors'],samplers:['euler'],schedulers:['normal']};
 const graph=compileRecipe({...intent,checkpoint:'flux.safetensors',diffusion:{textEncoder:'qwen.safetensors',clipType:'flux2',vae:'ae.safetensors',family:'flux2'},inputImage:mask,inputMask:mask,denoise:0.25,inpaintCrop:{x:0,y:0,width:256,height:256,targetWidth:1024,targetHeight:1024}},allow).graph;
 expect(graph.Z.inputs).toEqual({steps:80,width:1024,height:1024});
 expect(graph.ZD).toEqual({class_type:'SplitSigmas',inputs:{sigmas:['Z',0],step:60}});
 expect(graph['5'].inputs.sigmas).toEqual(['ZD',1]);
});
// Lumina2 is a checkpoint family: the top-level family id supplies the SD3 latent and the AuraFlow shift.
test('Lumina2 compiles the checkpoint recipe points by family id', () => {
  const nodes = ['CheckpointLoaderSimple', 'CLIPTextEncode', 'KSampler', 'VAEDecode', 'SaveImage', 'EmptySD3LatentImage', 'ModelSamplingAuraFlow'];
  const allow = { nodes, checkpoints: [intent.checkpoint], samplers: ['res_multistep'], schedulers: ['simple'] };
  const g = compileRecipe({ ...intent, steps: 30, cfg: 4, sampler: 'res_multistep', scheduler: 'simple', family: 'lumina2' }, allow).graph;
  expect(g['1'].class_type).toBe('CheckpointLoaderSimple');
  expect(g['4'].class_type).toBe('EmptySD3LatentImage');
  expect(g.M).toEqual({ class_type: 'ModelSamplingAuraFlow', inputs: { shift: 4, model: ['1', 0] } });
  expect(g['5'].inputs.model).toEqual(['M', 0]);
  expect(g['3'].class_type).toBe('CLIPTextEncode');
});
// HiDream: dual llama3 + t5, Flux latent, no sampling patch, encoded negative.
test('HiDream compiles dual encoders without a sampling patch', () => {
  const nodes = ['UNETLoader', 'DualCLIPLoader', 'VAELoader', 'CLIPTextEncode', 'KSampler', 'VAEDecode', 'SaveImage', 'EmptySD3LatentImage'];
  const allow = { nodes, checkpoints: [intent.checkpoint], diffusionModels: ['hidream_i1_full.safetensors'], textEncoders: ['llama_3_8b.safetensors', 't5xxl_fp16.safetensors'], dualTextEncoders: ['llama_3_8b.safetensors', 't5xxl_fp16.safetensors'], dualClipTypes: ['hidream'], clipTypes: ['hidream'], vaes: ['ae.safetensors'], samplers: ['euler'], schedulers: ['normal'] };
  const g = compileRecipe({ ...intent, checkpoint: 'hidream_i1_full.safetensors', diffusion: { textEncoder: 'llama_3_8b.safetensors', textEncoder2: 't5xxl_fp16.safetensors', clipType: 'hidream', vae: 'ae.safetensors', family: 'hidream' } }, allow).graph;
  expect(g.C.class_type).toBe('DualCLIPLoader');
  expect(g['4'].class_type).toBe('EmptySD3LatentImage');
  expect(g.M).toBeUndefined();
  expect(g['3'].class_type).toBe('CLIPTextEncode');
});
// SD3 and Chroma: the family id disambiguates families that share a CLIP type; SD3 adds ModelSamplingSD3(3).
test('SD3 and Chroma compile their family-declared recipe points', () => {
  const nodes = ['UNETLoader', 'DualCLIPLoader', 'CLIPLoader', 'VAELoader', 'CLIPTextEncode', 'KSampler', 'VAEDecode', 'SaveImage', 'EmptySD3LatentImage', 'EmptyChromaRadianceLatentImage', 'ModelSamplingSD3'];
  const allow = { nodes, checkpoints: [intent.checkpoint], diffusionModels: ['sd3.safetensors', 'chroma.safetensors', 'chroma-radiance.safetensors'], textEncoders: ['clip_l.safetensors', 't5xxl_fp16.safetensors'], dualTextEncoders: ['clip_l.safetensors', 't5xxl_fp16.safetensors'], dualClipTypes: ['sd3'], clipTypes: ['sd3', 'chroma'], vaes: ['ae.safetensors'], samplers: ['dpmpp_2m', 'euler'], schedulers: ['karras', 'simple', 'normal'] };
  const sd3 = compileRecipe({ ...intent, checkpoint: 'sd3.safetensors', steps: 28, cfg: 4.5, sampler: 'dpmpp_2m', scheduler: 'karras', diffusion: { textEncoder: 'clip_l.safetensors', textEncoder2: 't5xxl_fp16.safetensors', clipType: 'sd3', vae: 'ae.safetensors', family: 'sd3' } }, allow).graph;
  expect(sd3['4'].class_type).toBe('EmptySD3LatentImage');
  expect(sd3.M).toEqual({ class_type: 'ModelSamplingSD3', inputs: { shift: 3, model: ['1', 0] } });
  expect(sd3['3'].class_type).toBe('CLIPTextEncode');
  const radiance = compileRecipe({ ...intent, checkpoint: 'chroma-radiance.safetensors', diffusion: { textEncoder: 't5xxl_fp16.safetensors', clipType: 'chroma', vae: 'ae.safetensors', family: 'chroma-radiance' } }, allow).graph;
  expect(radiance['4'].class_type).toBe('EmptyChromaRadianceLatentImage');
  expect(radiance.M).toBeUndefined();
  // Without the family id the shared CLIP type falls back to the first family's latent.
  const shared = compileRecipe({ ...intent, checkpoint: 'chroma.safetensors', diffusion: { textEncoder: 't5xxl_fp16.safetensors', clipType: 'chroma', vae: 'ae.safetensors' } }, allow).graph;
  expect(shared['4'].class_type).toBe('EmptySD3LatentImage');
});
// Flux.1: dual encoders (clip_l + t5xxl), SD3 latent, zeroed negative — the family data plus the dual loader.
test('Flux.1 compiles the dual CLIP loader and family recipe points', () => {
  const nodes = ['UNETLoader', 'DualCLIPLoader', 'VAELoader', 'CLIPTextEncode', 'KSampler', 'VAEDecode', 'SaveImage', 'EmptySD3LatentImage', 'ConditioningZeroOut'];
  const allow = { nodes, checkpoints: [intent.checkpoint], diffusionModels: ['flux1-dev.safetensors'], textEncoders: ['clip_l.safetensors', 't5xxl_fp16.safetensors'], dualTextEncoders: ['clip_l.safetensors', 't5xxl_fp16.safetensors'], dualClipTypes: ['flux'], clipTypes: ['flux'], vaes: ['ae.safetensors'], samplers: ['euler'], schedulers: ['simple'] };
  const flux = { ...intent, checkpoint: 'flux1-dev.safetensors', steps: 20, cfg: 1, sampler: 'euler', scheduler: 'simple', diffusion: { textEncoder: 'clip_l.safetensors', textEncoder2: 't5xxl_fp16.safetensors', clipType: 'flux', vae: 'ae.safetensors' } };
  const g = compileRecipe(flux, allow).graph;
  expect(g.C).toEqual({ class_type: 'DualCLIPLoader', inputs: { clip_name1: 'clip_l.safetensors', clip_name2: 't5xxl_fp16.safetensors', type: 'flux' } });
  expect(g['4'].class_type).toBe('EmptySD3LatentImage');
  expect(g['3']).toEqual({ class_type: 'ConditioningZeroOut', inputs: { conditioning: ['2', 0] } });
  expect(g['2'].inputs.clip).toEqual(['C', 0]);
  expect(() => compileRecipe(flux, { ...allow, dualClipTypes: [] })).toThrow(/textEncoder2/);
  expect(() => compileRecipe({ ...flux, diffusion: { ...flux.diffusion, textEncoder2: 'clip_l.safetensors' } }, allow)).toThrow(/diffusion/);
});
// Z-Image Turbo: the family declares EmptySD3LatentImage, a zeroed negative and ModelSamplingAuraFlow(3) — same graph as jobs.rs.
test('Z-Image compiles the family-declared latent, negative and sampling patch', () => {
  const nodes = ['UNETLoader', 'CLIPLoader', 'VAELoader', 'CLIPTextEncode', 'KSampler', 'VAEDecode', 'SaveImage', 'EmptySD3LatentImage', 'EmptyFlux2LatentImage', 'ModelSamplingAuraFlow', 'ConditioningZeroOut'];
  const allow = { nodes, checkpoints: [intent.checkpoint, 'z_image_turbo_bf16.safetensors'], diffusionModels: ['z_image_turbo_bf16.safetensors'], textEncoders: ['qwen_3_4b.safetensors'], clipTypes: ['lumina2'], vaes: ['ae.safetensors'], samplers: ['res_multistep'], schedulers: ['simple'] };
  const turbo = { ...intent, checkpoint: 'z_image_turbo_bf16.safetensors', steps: 8, cfg: 1, sampler: 'res_multistep', scheduler: 'simple', diffusion: { textEncoder: 'qwen_3_4b.safetensors', clipType: 'lumina2', vae: 'ae.safetensors' } };
  const g = compileRecipe(turbo, allow).graph;
  expect(g['4'].class_type).toBe('EmptySD3LatentImage');
  expect(g['3']).toEqual({ class_type: 'ConditioningZeroOut', inputs: { conditioning: ['2', 0] } });
  expect(g.M).toEqual({ class_type: 'ModelSamplingAuraFlow', inputs: { shift: 3, model: ['1', 0] } });
  expect(g['5'].inputs.model).toEqual(['M', 0]);
  expect(() => compileRecipe(turbo, { ...allow, nodes: nodes.filter(n => n !== 'ModelSamplingAuraFlow') })).toThrow(/ModelSamplingAuraFlow/);
  // MOSS keeps its Flux2 latent through the same family data instead of a compiler branch.
  const moss = compileRecipe({ ...intent, diffusion: { textEncoder: 'moss.safetensors', clipType: 'moss_image', vae: 'flux2.safetensors' } },
    { ...allow, diffusionModels: [intent.checkpoint], textEncoders: ['moss.safetensors'], clipTypes: ['moss_image'], vaes: ['flux2.safetensors'], samplers: ['euler'], schedulers: ['normal'] }).graph;
  expect(moss['4'].class_type).toBe('EmptyFlux2LatentImage');
});
// Qwen Image 2.1 Turbo: the checkpoint's saved 8-step schedule (official ComfyUI template) replaces KSampler — same graph as jobs.rs.
test('fixed sigmas compile to ManualSigmas → SamplerCustomAdvanced in place of KSampler', () => {
  const nodes = ['CheckpointLoaderSimple', 'CLIPTextEncode', 'EmptyLatentImage', 'KSampler', 'VAEDecode', 'SaveImage', 'LoadImage', 'VAEEncode', 'RandomNoise', 'CFGGuider', 'KSamplerSelect', 'ManualSigmas', 'SamplerCustomAdvanced'];
  const allow = { nodes, checkpoints: [intent.checkpoint], images: ['in.png'], samplers: ['euler'], schedulers: ['normal'] };
  const sigmas = [1.0, 0.978453, 0.95418, 0.926626, 0.89508, 0.845148, 0.704534, 0.414568, 0];
  const g = compileRecipe({ ...intent, steps: 8, sigmas }, allow).graph;
  expect(g.Z.inputs.sigmas).toBe('1, 0.978453, 0.95418, 0.926626, 0.89508, 0.845148, 0.704534, 0.414568, 0');
  expect(g['5']).toEqual({ class_type: 'SamplerCustomAdvanced', inputs: { noise: ['N', 0], guider: ['G', 0], sampler: ['Q', 0], sigmas: ['Z', 0], latent_image: ['4', 0] } });
  expect(g.G.inputs).toEqual({ model: ['1', 0], positive: ['2', 0], negative: ['3', 0], cfg: 7 });
  expect(g.Q.inputs).toEqual({ sampler_name: 'euler' });
  const i2i = compileRecipe({ ...intent, steps: 4, sigmas: sigmas.slice(-5), inputImage: 'in.png', denoise: 0.5 }, allow).graph;
  expect(i2i['5'].inputs).toEqual({ noise: ['N', 0], guider: ['G', 0], sampler: ['Q', 0], sigmas: ['Z', 0], latent_image: ['9', 0] });
  expect(() => compileRecipe({ ...intent, steps: 8, sigmas }, { ...allow, nodes: nodes.filter(n => n !== 'ManualSigmas') })).toThrow(/ManualSigmas/);
  for (const bad of [[1, 0.5], [1, 0.5, 0.5, 0.2, 0], [1, 0.8, 0.6, 0.4, 0.2], [1, 0.8, 0.6, '0.4', 0], '1, 0']) {
    expect(() => compileRecipe({ ...intent, steps: 4, sigmas: bad }, allow)).toThrow(/sigmas/);
  }
});
test('native-only commands preserve exact intent, explicit consent and job identity', async () => {
  vi.mocked(isTauri).mockReturnValue(true);
  const response = { id: 'native-id' };
  vi.mocked(invoke).mockResolvedValue(response);
  expect(await prepareDiagnosticJob('http://127.0.0.1:7801/prefix/', intent)).toBe(response);
  expect(invoke).toHaveBeenLastCalledWith('native_job_prepare', { baseUrl: 'http://127.0.0.1:7801/prefix/', intent });
  expect(await submitDiagnosticJob('plan-id')).toBe(response);
  expect(invoke).toHaveBeenLastCalledWith('native_job_submit', { planId: 'plan-id', confirmed: true });
  expect(await readDiagnosticJobStatus('job-id')).toBe(response);
  expect(invoke).toHaveBeenLastCalledWith('native_job_status', { jobId: 'job-id' });
  expect(await readCurrentDiagnosticJob()).toBe(response);
  expect(invoke).toHaveBeenLastCalledWith('native_job_current', {});
  vi.mocked(invoke).mockResolvedValue(null);
  expect(await readCurrentDiagnosticJob()).toBeNull();
});
test('Studio uses independent native collection commands with consent and no diagnostic calls', async () => {
  vi.mocked(isTauri).mockReturnValue(true);
  const snapshot = {jobs: [], preparing: 2, capacity: 20, stopAvailable: true, admissionEpoch:0, stopping:false};
  vi.mocked(invoke).mockResolvedValue(snapshot);
  expect(await readCurrentWorkbench()).toEqual({...snapshot,frontendAdmitting:false});
  expect(invoke).toHaveBeenLastCalledWith('native_workbench_current', {});
  expect(await pollWorkbench()).toEqual({...snapshot,frontendAdmitting:false});
  expect(invoke).toHaveBeenLastCalledWith('native_workbench_poll', {});
  await runWorkbenchJob('http://localhost:7801/prefix/', intent, 0);
  expect(invoke).toHaveBeenLastCalledWith('native_workbench_run', {baseUrl:'http://localhost:7801/prefix/', intent, confirmed:true, admissionEpoch:0});
  expect(invoke).toHaveBeenCalledTimes(3);
});
test.each([readCurrentWorkbench, pollWorkbench])('collection reads bracket pending Run IPC without changing native counts (%s)', async read => {
  vi.mocked(isTauri).mockReturnValue(true);
  const snapshot = {jobs: [], preparing: 0, capacity: 20, stopAvailable: true, admissionEpoch:0, stopping:false};
  let finish!: (value: never) => void;
  let finishRead!: (value: typeof snapshot) => void;
  vi.mocked(invoke).mockImplementation(command => command === 'native_workbench_run'
    ? new Promise(resolve => { finish = resolve; }) : Promise.resolve(snapshot));
  const run = runWorkbenchJob('http://original/', intent, 0);
  expect(await read()).toEqual({...snapshot,frontendAdmitting:true});
  vi.mocked(invoke).mockImplementation(() => new Promise(resolve => { finishRead = resolve; }));
  const staleRead = read();
  finish({id:'admitted'} as never); await run;
  finishRead(snapshot);
  expect(await staleRead).toEqual({...snapshot,frontendAdmitting:true});
  vi.mocked(invoke).mockResolvedValue(snapshot);
  expect(await read()).toEqual({...snapshot,frontendAdmitting:false});

  vi.mocked(invoke).mockImplementation(command => command === 'native_workbench_run'
    ? new Promise(resolve => { finish = resolve; }) : new Promise(resolve => { finishRead = resolve; }));
  const earlierRead = read();
  const laterRun = runWorkbenchJob('http://original/', intent, 0);
  finishRead(snapshot);
  expect(await earlierRead).toEqual({...snapshot,frontendAdmitting:true});
  finish({id:'later'} as never); await laterRun;
});
test('Run registers before invoke and clears only settled calls, including a lost reply', async () => {
  vi.mocked(isTauri).mockReturnValue(true);
  const snapshot = {jobs: [], preparing: 0, capacity: 20, stopAvailable: true, admissionEpoch:0, stopping:false};
  let nestedRead!: ReturnType<typeof readCurrentWorkbench>;
  let finishNested!: (value: typeof snapshot) => void;
  const pending: {resolve:(value:never)=>void;reject:(reason:unknown)=>void}[] = [];
  vi.mocked(invoke).mockImplementation(command => {
    if(command !== 'native_workbench_run') return new Promise(resolve => { finishNested = resolve; });
    nestedRead = readCurrentWorkbench();
    return new Promise((resolve,reject) => { pending.push({resolve,reject}); });
  });
  const immediate = runWorkbenchJob('http://original/', intent, 0);
  pending[0].resolve({id:'immediate'} as never); await immediate;
  finishNested(snapshot);
  expect((await nestedRead).frontendAdmitting).toBe(true);
  vi.mocked(invoke).mockImplementation(command => command === 'native_workbench_run'
    ? new Promise((resolve,reject) => { pending.push({resolve,reject}); }) : Promise.resolve(snapshot));
  const first = runWorkbenchJob('http://original/', intent, 0);
  const second = runWorkbenchJob('http://original/', intent, 0);
  const rejected = expect(second).rejects.toThrow('IPC response lost');
  pending[2].reject(new Error('IPC response lost')); await rejected;
  expect((await readCurrentWorkbench()).frontendAdmitting).toBe(true);
  pending[1].resolve({id:'first'} as never); await first;
  expect(await readCurrentWorkbench()).toEqual({...snapshot,frontendAdmitting:false});
  await expect(runWorkbenchJob(' ', intent, 0)).rejects.toThrow('explicit backend endpoint');
  expect((await readCurrentWorkbench()).frontendAdmitting).toBe(false);
});
test('browser fails closed for all job commands without IPC or browser fetch', async () => {
  vi.mocked(isTauri).mockReturnValue(false);
  const fetch = vi.fn(); vi.stubGlobal('fetch', fetch);
  for (const request of [runWorkbenchJob('http://127.0.0.1:7801', intent, 0), readCurrentWorkbench(), pollWorkbench(), stopWorkbench(), prepareDiagnosticJob('http://127.0.0.1:7801', intent), submitDiagnosticJob('plan'), readDiagnosticJobStatus('job'), readCurrentDiagnosticJob(), loadDiagnosticJobOutput('job', 0), exportDiagnosticJobOutput('job', 0, 'Save')]) {
    await expect(request).rejects.toThrow('desktop app');
  }
  expect(invoke).not.toHaveBeenCalled(); expect(fetch).not.toHaveBeenCalled();
});
test('output transfer and Save As are explicit native commands', async () => {
  vi.mocked(isTauri).mockReturnValue(true);
  const output = { jobId: 'job', index: 0, mimeType: 'image/png', width: 512, height: 512, sha256: 'a'.repeat(64), bytes: [137, 80, 78, 71] };
  vi.mocked(invoke).mockResolvedValue(output);
  expect(await loadDiagnosticJobOutput('job', 0)).toEqual(output);
  expect(invoke).toHaveBeenLastCalledWith('native_job_output', { jobId: 'job', index: 0 });
  vi.mocked(invoke).mockResolvedValue(null);
  expect(await exportDiagnosticJobOutput('job', 0, 'Save PNG')).toBeNull();
  expect(invoke).toHaveBeenLastCalledWith('native_job_export', { jobId: 'job', index: 0, title: 'Save PNG' });
});
test.each([{ mimeType: 'image/jpeg' }, { mimeType: 'audio/flac' }, { mimeType: 'audio/flac', width: 0 }, { jobId: 'foreign' }, { index: 1 }, { bytes: [] }, { bytes: [256] }, { bytes: [-1] }, { bytes: [0.5] }, { width: 8193 }, { width: 8192, height: 8192 }, { height: 0 }, { sha256: 'A'.repeat(64) }])('rejects malformed output before Blob allocation: %s', async invalid => {
  vi.mocked(isTauri).mockReturnValue(true);
  vi.mocked(invoke).mockResolvedValue({ jobId: 'job', index: 0, mimeType: 'image/png', width: 512, height: 512, sha256: 'a'.repeat(64), bytes: [137], ...invalid });
  await expect(loadDiagnosticJobOutput('job', 0)).rejects.toThrow('Invalid native output');
});
test('FLAC outputs carry no dimensions', async () => {
  vi.mocked(isTauri).mockReturnValue(true);
  const output = { jobId: 'job', index: 1, mimeType: 'audio/flac', width: 0, height: 0, sha256: 'a'.repeat(64), bytes: [102, 76, 97, 67] };
  vi.mocked(invoke).mockResolvedValue(output);
  expect(await loadDiagnosticJobOutput('job', 1)).toEqual(output);
});
test('rejects oversized and sparse byte arrays before allocating a typed buffer', async () => {
  vi.mocked(isTauri).mockReturnValue(true);
  for (const bytes of [new Array(144 * 1024 * 1024 + 1), new Array(1)]) {
    vi.mocked(invoke).mockResolvedValue({ jobId: 'job', index: 0, mimeType: 'image/png', width: 1, height: 1, sha256: 'a'.repeat(64), bytes });
    await expect(loadDiagnosticJobOutput('job', 0)).rejects.toThrow('Invalid native output');
  }
});
test('4K PNG metadata passes the same dimension and pixel bounds as native output',async()=>{
 vi.mocked(isTauri).mockReturnValue(true);
 const output={jobId:'job',index:0,mimeType:'image/png',width:3840,height:2160,sha256:'a'.repeat(64),bytes:[137,80,78,71]};
 vi.mocked(invoke).mockResolvedValue(output);
 expect(await loadDiagnosticJobOutput('job',0)).toEqual(output);
});
test('empty endpoints are rejected before IPC, native errors retain code and message', async () => {
  vi.mocked(isTauri).mockReturnValue(true);
  await expect(runWorkbenchJob('  ', intent, 0)).rejects.toThrow('explicit backend endpoint');
  await expect(prepareDiagnosticJob('  ', intent)).rejects.toThrow('explicit backend endpoint');
  expect(invoke).not.toHaveBeenCalled();
  vi.mocked(invoke).mockRejectedValue({ code: 'MODEL_ERROR', message: 'Checkpoint failed to load' });
  await expect(submitDiagnosticJob('plan')).rejects.toThrow('MODEL_ERROR: Checkpoint failed to load');
});
test('Stop coalesces confirmed native calls and closes cross-mount admission until settled', async () => {
 vi.mocked(isTauri).mockReturnValue(true);
 let finish!: (value: never)=>void;
 const snapshot={jobs:[],preparing:0,capacity:20,stopAvailable:true,admissionEpoch:1,stopping:false};
 vi.mocked(invoke).mockImplementation(command=>command==='native_workbench_stop'?new Promise(resolve=>{finish=resolve;}):Promise.resolve(snapshot));
 const first=stopWorkbench();const second=stopWorkbench();
 expect(invoke).toHaveBeenCalledTimes(1);
 expect(invoke).toHaveBeenCalledWith('native_workbench_stop',{confirmed:true});
 expect((await readCurrentWorkbench()).stopping).toBe(true);
 finish({...snapshot,outcome:'empty',discarded:0,issues:[]} as never);
 expect(await first).toEqual(await second);
 expect((await readCurrentWorkbench()).stopping).toBe(false);
});

test('a completed Stop fence releases obsolete pending Run ownership without clearing newer calls',async()=>{
 vi.mocked(isTauri).mockReturnValue(true);
 let finish!:(job:never)=>void;
 const snapshot={jobs:[],preparing:0,capacity:20,stopAvailable:true,admissionEpoch:4,stopping:false};
 vi.mocked(invoke).mockImplementation(command=>command==='native_workbench_run'?new Promise(resolve=>{finish=resolve;}):Promise.resolve({...snapshot,outcome:'settled',discarded:1,issues:[]}));
 const old=runWorkbenchJob('http://original/',intent,3);
 await stopWorkbench();
 expect((await readCurrentWorkbench()).frontendAdmitting).toBe(false);
 const finishOld=finish;const newer=runWorkbenchJob('http://original/',intent,4);
 finishOld({id:'obsolete'} as never);await old;
 expect((await readCurrentWorkbench()).frontendAdmitting).toBe(true);
 finish({id:'new'} as never);await newer;
 expect((await readCurrentWorkbench()).frontendAdmitting).toBe(false);
});

test('a failed Stop can be explicitly retried; a pending Stop refuses Run without IPC',async()=>{
 vi.mocked(isTauri).mockReturnValue(true);
 vi.mocked(invoke).mockRejectedValueOnce(new Error('IPC unreachable'));
 await expect(stopWorkbench()).rejects.toThrow('IPC unreachable');
 let finish!:(value:never)=>void;vi.mocked(invoke).mockImplementation(()=>new Promise(resolve=>{finish=resolve;}));
 const stop=stopWorkbench();await expect(runWorkbenchJob('http://original/',intent,0)).rejects.toThrow('Stop is in progress');
 expect(invoke).toHaveBeenCalledTimes(2);
 finish({jobs:[],preparing:0,capacity:20,stopAvailable:true,admissionEpoch:1,stopping:false,outcome:'empty',discarded:0,issues:[]} as never);await stop;
});

// PR13 stage 1: regional prompting — the ADDITIVE regions shape (the base entry untouched,
// one CLIPTextEncode + Set node + ConditioningCombine join per region), the order-stable
// sequence (DEAS-defined semantics), the stock strength default, and the closed grammar's refusals.
test('regions compile the additive conditioning shape in the order-stable sequence', () => {
  const nodes = ['CheckpointLoaderSimple', 'CLIPTextEncode', 'EmptyLatentImage', 'KSampler', 'VAEDecode', 'SaveImage',
    'LoadImageMask', 'ConditioningSetMask', 'ConditioningSetAreaPercentage', 'ConditioningCombine'];
  const allow = { nodes, checkpoints: [intent.checkpoint], samplers: ['euler'], schedulers: ['normal'] };
  const g = compileRecipe({ ...intent, regions: [
    { mask: 'deas-masks/2f4d9a1e-1c2b-4d3e-8f5a-6b7c8d9e0f11.png', prompt: 'a red umbrella', weight: 0.5 },
    { area: { x: 0, y: 0, width: 0.5, height: 0.5 }, prompt: 'a lake at dusk', order: 1 },
    { area: { x: 0.5, y: 0, width: 0.5, height: 0.5 }, prompt: 'warm rim light' },
  ] }, allow).graph;
  // Absent order defaults to 0 and sorts first, ties stable in row order: row 0, row 2, row 1.
  // Every region gets its OWN encode on the row's clip source and its OWN Set node — N
  // regions are N ADDITIONAL entries, never N overwrites of one entry.
  expect(g['RX0']).toEqual({ class_type: 'CLIPTextEncode', inputs: { text: 'a red umbrella', clip: ['1', 1] } });
  expect(g['RG0']).toEqual({ class_type: 'ConditioningSetMask', inputs: { conditioning: ['RX0', 0], mask: ['RM0', 0], strength: 0.5, set_cond_area: 'default' } });
  expect(g['RM0']).toEqual({ class_type: 'LoadImageMask', inputs: { image: 'deas-masks/2f4d9a1e-1c2b-4d3e-8f5a-6b7c8d9e0f11.png', channel: 'red' } });
  expect(g['RX1']).toEqual({ class_type: 'CLIPTextEncode', inputs: { text: 'warm rim light', clip: ['1', 1] } });
  expect(g['RG1']).toEqual({ class_type: 'ConditioningSetAreaPercentage', inputs: { conditioning: ['RX1', 0], width: 0.5, height: 0.5, x: 0.5, y: 0, strength: 1 } });
  expect(g['RX2']).toEqual({ class_type: 'CLIPTextEncode', inputs: { text: 'a lake at dusk', clip: ['1', 1] } });
  expect(g['RG2']).toEqual({ class_type: 'ConditioningSetAreaPercentage', inputs: { conditioning: ['RX2', 0], width: 0.5, height: 0.5, x: 0, y: 0, strength: 1 } });
  // The join: ConditioningCombine folds LEFT from the UNTOUCHED base entry (node "2"'s output).
  expect(g['RY0']).toEqual({ class_type: 'ConditioningCombine', inputs: { conditioning_1: ['2', 0], conditioning_2: ['RG0', 0] } });
  expect(g['RY1']).toEqual({ class_type: 'ConditioningCombine', inputs: { conditioning_1: ['RY0', 0], conditioning_2: ['RG1', 0] } });
  expect(g['RY2']).toEqual({ class_type: 'ConditioningCombine', inputs: { conditioning_1: ['RY1', 0], conditioning_2: ['RG2', 0] } });
  expect(g['5'].inputs.positive).toEqual(['RY2', 0]);
  expect(g['5'].inputs.negative).toEqual(['3', 0]);
  expect(g['2'].inputs.text).toEqual('test');
});

test('regions refuse the closed grammar by name', () => {
  const nodes = ['CheckpointLoaderSimple', 'CLIPTextEncode', 'EmptyLatentImage', 'KSampler', 'VAEDecode', 'SaveImage',
    'LoadImageMask', 'ConditioningSetMask', 'ConditioningSetAreaPercentage', 'ConditioningCombine'];
  const allow = { nodes, checkpoints: [intent.checkpoint], samplers: ['euler'], schedulers: ['normal'] };
  const area = { x: 0, y: 0, width: 0.5, height: 0.5 };
  const mask = 'deas-masks/2f4d9a1e-1c2b-4d3e-8f5a-6b7c8d9e0f11.png';
  const bad: unknown[] = [
    [],                                          // the empty array refuses by the 1..8 law
    Array.from({ length: 9 }, (_, n) => ({ area, prompt: `r${n}` })),
    'regions',
    {},
    [null],
    [{ area, prompt: 'x', extra: 1 }],          // unknown entry key
    [{ area, prompt: '' }],                     // empty prompt
    [{ area }],                                 // missing prompt
    [{ prompt: 'x' }],                          // neither locator
    [{ mask, area, prompt: 'x' }],              // both locators
    [{ mask: 'mask:inpaint/1', prompt: 'x' }],  // the slot form never reaches the compiler
    [{ mask: 'library/not-a-mask.png', prompt: 'x' }],
    [{ area: { x: 0, y: 0, width: 0 }, prompt: 'x' }],
    [{ area: { x: 0.6, y: 0, width: 0.5, height: 0.5 }, prompt: 'x' }],
    [{ area: { x: 0, y: 0, width: 1.5, height: 0.5 }, prompt: 'x' }],
    [{ area: { x: 0, y: 0, width: 0.5 }, prompt: 'x' }],
    [{ area, prompt: 'x', weight: -0.1 }],
    [{ area, prompt: 'x', weight: 10.1 }],
    [{ area, prompt: 'x', order: -1 }],
    [{ area, prompt: 'x', order: 1.5 }],
  ];
  for (const regions of bad) {
    expect(() => compileRecipe({ ...intent, regions }, allow)).toThrow('regions');
  }
  // The good shape compiles.
  const g = compileRecipe({ ...intent, regions: [{ mask, prompt: 'x' }] }, allow).graph;
  expect(g['5'].inputs.positive).toEqual(['RY0', 0]);
  // M2 (differential): the CONTENT-ADDRESSED sha256 mask form rides the same predicate as
  // the uuid form — the native mask_name accepts both, so the TS mirror must too.
  const sha = 'deas-masks/3f2b1c4d5e6f4a7b8c9d0e1f2a3b4c5d6e7f8a9b0c1d2e3f4a5b6c7d8e9f0a1b.png';
  const g2 = compileRecipe({ ...intent, regions: [{ mask: sha, prompt: 'x' }] }, allow).graph;
  expect(g2['RM0'].inputs.image).toEqual(sha);
  // An uppercase-hex stem or a 63/65-digit stem refuses (the minted form is lowercase).
  for (const badMask of [
    'deas-masks/3F2B1C4D5E6F4A7B8C9D0E1F2A3B4C5D6E7F8A9B0C1D2E3F4A5B6C7D8E9F0A1B.png',
    'deas-masks/3f2b1c4d5e6f4a7b8c9d0e1f2a3b4c5d6e7f8a9b0c1d2e3f4a5b6c7d8e9f0a1.png',
  ]) {
    expect(() => compileRecipe({ ...intent, regions: [{ mask: badMask, prompt: 'x' }] }, allow)).toThrow('regions');
  }
});

// M3 (one-order parity): the TS regions arm sits AFTER the inputImage/inpaint arm exactly as
// the native compiler's does — an inpaint-form row carrying regions compiles with both legs.
test('regions compose with the inpaint legs after the inputImage arm', () => {
  const nodes = ['CheckpointLoaderSimple', 'CLIPTextEncode', 'EmptyLatentImage', 'KSampler', 'VAEDecode', 'SaveImage',
    'LoadImage', 'LoadImageMask', 'ConditioningSetMask', 'ConditioningSetAreaPercentage', 'ConditioningCombine',
    'VAEEncode', 'SetLatentNoiseMask', 'ImageCompositeMasked'];
  const allow = { nodes, checkpoints: [intent.checkpoint], samplers: ['euler'], schedulers: ['normal'],
    images: ['first.png'] };
  const mask = 'deas-masks/2f4d9a1e-1c2b-4d3e-8f5a-6b7c8d9e0f11.png';
  const g = compileRecipe({ ...intent, inputImage: 'first.png', denoise: 0.4, inputMask: mask,
    regions: [{ area: { x: 0, y: 0, width: 0.5, height: 0.5 }, prompt: 'x' }] }, allow).graph;
  // The inpaint legs built as usual...
  expect(g['W'].class_type).toEqual('LoadImageMask');
  expect(g['X'].class_type).toEqual('SetLatentNoiseMask');
  expect(g['5'].inputs.latent_image).toEqual(['X', 0]);
  // ...and the regions chain on top of them, base entry untouched.
  expect(g['RY0'].inputs.conditioning_1).toEqual(['2', 0]);
  expect(g['5'].inputs.positive).toEqual(['RY0', 0]);
});

// The stock area node keeps four fractions, which a temporal-latent family's 3-D latent cannot
// index (every anima/krea-2 area row died with `tuple index out of range`). The rectangle is drawn
// as a mask there, the locator that renders; non-temporal families keep the area node.
test('an area region on a temporal-latent family is drawn as a mask, elsewhere it stays an area', () => {
  const nodes = ['UNETLoader', 'CLIPLoader', 'VAELoader', 'CLIPTextEncode', 'EmptyLatentImage', 'KSampler', 'VAEDecode', 'SaveImage',
    'LoadImageMask', 'SolidMask', 'MaskComposite', 'ConditioningSetMask', 'ConditioningSetAreaPercentage', 'ConditioningCombine'];
  const allow = { nodes, checkpoints: [], diffusionModels: ['anima.safetensors', 'krea2.safetensors'], textEncoders: ['clip.safetensors'], clipTypes: ['stable_diffusion', 'krea2'], vaes: ['vae.safetensors'], samplers: ['euler'], schedulers: ['normal'] };
  const area = { x: 0.5, y: 0, width: 0.5, height: 0.25 };
  const anima = { ...intent, checkpoint: 'anima.safetensors', diffusion: { textEncoder: 'clip.safetensors', clipType: 'stable_diffusion', vae: 'vae.safetensors', family: 'anima' } };
  const krea = { ...intent, checkpoint: 'krea2.safetensors', diffusion: { textEncoder: 'clip.safetensors', clipType: 'krea2', vae: 'vae.safetensors' } };
  for (const row of [anima, krea]) {
    const g = compileRecipe({ ...row, regions: [{ area, prompt: 'x', weight: 2 }] }, allow).graph;
    const { width: W, height: H } = intent;
    expect(g['RB0']).toEqual({ class_type: 'SolidMask', inputs: { value: 0, width: W, height: H } });
    expect(g['RW0']).toEqual({ class_type: 'SolidMask', inputs: { value: 1, width: W / 2, height: H / 4 } });
    expect(g['RM0']).toEqual({ class_type: 'MaskComposite', inputs: { destination: ['RB0', 0], source: ['RW0', 0], x: W / 2, y: 0, operation: 'add' } });
    expect(g['RG0'].inputs).toEqual({ conditioning: ['RX0', 0], mask: ['RM0', 0], strength: 2, set_cond_area: 'default' });
    expect(g['5'].inputs.positive).toEqual(['RY0', 0]);
  }
  const mask = compileRecipe({ ...anima, regions: [{ mask: 'deas-masks/2f4d9a1e-1c2b-4d3e-8f5a-6b7c8d9e0f11.png', prompt: 'x' }] }, allow).graph;
  expect(mask['RM0'].class_type).toEqual('LoadImageMask');
  const plain = compileRecipe({ ...intent, regions: [{ area, prompt: 'x' }] }, { ...allow, nodes: [...allow.nodes, 'CheckpointLoaderSimple'], checkpoints: [intent.checkpoint] }).graph;
  expect(plain['RG0'].class_type).toEqual('ConditioningSetAreaPercentage');
  expect(plain['RB0']).toBeUndefined();
});
test('a region rectangle keeps at least one pixel inside the canvas', () => {
  expect(areaPixels({ x: 0, y: 0, width: 1, height: 1 }, 1024, 768)).toEqual({ x: 0, y: 0, width: 1024, height: 768 });
  expect(areaPixels({ x: 0.9999, y: 0.5, width: 0.0001, height: 0.0001 }, 1024, 768)).toEqual({ x: 1023, y: 384, width: 1, height: 1 });
});
// The Dial Rack on the image families: after the LoRAs, before every other model patch (jobs.rs::compile).
test('dial rows compile on MOSS-Image and Krea 2 only, without a time curve', () => {
  const nodes = ['UNETLoader', 'CLIPLoader', 'VAELoader', 'CLIPTextEncode', 'EmptyLatentImage', 'KSampler', 'VAEDecode', 'SaveImage', 'LoraLoader', 'MAIDialRack', 'ModelAttentionBackend'];
  const dial = 'dials/night.safetensors';
  const allow = { nodes, checkpoints: [intent.checkpoint], diffusionModels: ['krea2.safetensors'], textEncoders: ['clip.safetensors'], clipTypes: ['krea2'], vaes: ['vae.safetensors'], loras: ['l.safetensors', dial], attention: ['pytorch'], samplers: ['euler'], schedulers: ['normal'] };
  const krea = { ...intent, checkpoint: 'krea2.safetensors', family: 'krea-2', diffusion: { textEncoder: 'clip.safetensors', clipType: 'krea2', vae: 'vae.safetensors', family: 'krea-2' }, loras: [{ name: 'l.safetensors', strength: 1 }], options: { attention: 'pytorch' } };
  const plain = compileRecipe(krea, allow).graph;
  const g = compileRecipe({ ...krea, dials: [{ dial, strength: -3 }, { dial: 'dials/off.safetensors', strength: 1, on: false }] }, allow).graph;
  expect(g['DR']).toEqual({ class_type: 'MAIDialRack', inputs: { model: ['L1', 0], rack: `[{"dial":"${dial}","strength":-3}]` } });
  expect(g['A'].inputs.model).toEqual(['DR', 0]);
  // Rows that do nothing leave the graph as it was.
  expect(compileRecipe({ ...krea, dials: [{ dial, strength: 0 }] }, allow).graph).toEqual(plain);
  expect(() => compileRecipe({ ...krea, dials: [{ dial, strength: 1 }] }, { ...allow, loras: ['l.safetensors'] })).toThrow(/Dial file/);
  expect(() => compileRecipe({ ...krea, dials: [{ dial, strength: 1, time: { type: 'keys', points: [[0, 1], [1, 0]], unit: 'seconds' } }] }, allow)).toThrow(/Invalid dial rows/);
  expect(() => compileRecipe({ ...intent, family: 'sdxl', dials: [{ dial, strength: 1 }] }, allow)).toThrow(/MOSS-Image and Krea 2/);
});

// PR13 stage 2 leg A — the invoke-style regions arm: the anima row with style:"invoke"
// entries compiles the DaSiWa pack's DaSiWaRegionalAnimaPrompting node instead of the
// ConditioningSet* chain; the node's MODEL output re-homes the sampler's model input and
// its CONDITIONING output the positive link. Byte-parity with the native compiler is pinned
// by the differential harness (jobs_tests.rs rides these shapes through both compilers).
test('invoke-style regions compile the pack node and re-home both legs', () => {
  const nodes = ['UNETLoader', 'CLIPLoader', 'VAELoader', 'CLIPTextEncode', 'EmptyLatentImage', 'KSampler', 'VAEDecode', 'SaveImage',
    'LoadImageMask', 'DaSiWaRegionalAnimaPrompting'];
  const allow = { nodes, checkpoints: [], diffusionModels: ['anima.safetensors'], textEncoders: ['clip.safetensors'], clipTypes: ['stable_diffusion'], vaes: ['vae.safetensors'], samplers: ['euler'], schedulers: ['normal'] };
  const anima = { ...intent, checkpoint: 'anima.safetensors', diffusion: { textEncoder: 'clip.safetensors', clipType: 'stable_diffusion', vae: 'vae.safetensors', family: 'anima' } };
  const g = compileRecipe({ ...anima, regions: [
    { mask: 'deas-masks/2f4d9a1e-1c2b-4d3e-8f5a-6b7c8d9e0f11.png', prompt: 'a red umbrella', style: 'invoke', weight: 0.5 },
    { mask: 'deas-masks/9f2c6b1d4e7a8053c1b9d6f0e2a4c7891b3d5f0a2c4e6b8d0f1a3c5e7b9d1f3a.png', prompt: 'warm rim light', style: 'invoke' },
  ] }, allow).graph;
  // The node: model + the base anchor + one (conditioning, mask, strength) pair per region.
  expect(g['RN0'].class_type).toEqual('DaSiWaRegionalAnimaPrompting');
  expect(g['RN0'].inputs.model).toEqual(['1', 0] as const);
  expect(g['RN0'].inputs.conditioning).toEqual(['2', 0] as const);
  expect(g['RN0'].inputs.conditioning_1).toEqual(['RX0', 0] as const);
  expect(g['RN0'].inputs.mask_1).toEqual(['RM0', 0] as const);
  expect(g['RN0'].inputs.strength_1).toEqual(0.5);
  expect(g['RN0'].inputs.conditioning_2).toEqual(['RX1', 0] as const);
  expect(g['RN0'].inputs.mask_2).toEqual(['RM1', 0] as const);
  expect(g['RN0'].inputs.strength_2).toEqual(1); // an absent weight is the stock integer 1
  // The region encodes ride the row's clip source; the masks the inpaint law (red).
  expect(g['RX0']).toEqual({ class_type: 'CLIPTextEncode', inputs: { text: 'a red umbrella', clip: ['C', 0] } });
  expect(g['RM0']).toEqual({ class_type: 'LoadImageMask', inputs: { image: 'deas-masks/2f4d9a1e-1c2b-4d3e-8f5a-6b7c8d9e0f11.png', channel: 'red' } });
  // The re-home: the sampler's model AND positive follow the node; the negative stays.
  expect(g['5'].inputs.model).toEqual(['RN0', 0] as const);
  expect(g['5'].inputs.positive).toEqual(['RN0', 1] as const);
  expect(g['5'].inputs.negative).toEqual(['3', 0] as const);
  // The stock arm's namespace is never minted by an invoke row.
  expect(g['RG0']).toBeUndefined();
  expect(g['RY0']).toBeUndefined();
});

test('invoke-style regions refuse by name: vocabulary, mask-shape, per-row, family', () => {
  const nodes = ['UNETLoader', 'CLIPLoader', 'VAELoader', 'CLIPTextEncode', 'EmptyLatentImage', 'KSampler', 'VAEDecode', 'SaveImage',
    'LoadImageMask', 'DaSiWaRegionalAnimaPrompting', 'ConditioningSetAreaPercentage', 'ConditioningSetMask', 'ConditioningCombine'];
  const allow = { nodes, checkpoints: [], diffusionModels: ['anima.safetensors', 'krea2.safetensors'], textEncoders: ['clip.safetensors'], clipTypes: ['stable_diffusion', 'krea2'], vaes: ['vae.safetensors'], samplers: ['euler'], schedulers: ['normal'] };
  const anima = { ...intent, checkpoint: 'anima.safetensors', diffusion: { textEncoder: 'clip.safetensors', clipType: 'stable_diffusion', vae: 'vae.safetensors', family: 'anima' } };
  const mask = 'deas-masks/2f4d9a1e-1c2b-4d3e-8f5a-6b7c8d9e0f11.png';
  const refuse = (row: unknown, needle: RegExp) => {
    let caught: unknown;
    try {
      compileRecipe(row, allow);
    } catch (e) { caught = e; }
    expect(caught).toBeInstanceOf(RecipeCompileError);
    expect(caught).toMatchObject({ code: 'INVALID_INPUT', field: 'regions' });
    expect((caught as Error).message).toMatch(needle);
  };
  // the closed vocabulary
  refuse({ ...anima, regions: [{ mask, prompt: 'x', style: 'turbo' }] }, /style/);
  // the mask-shaped law
  refuse({ ...anima, regions: [{ area: { x: 0, y: 0, width: 0.5, height: 0.5 }, prompt: 'x', style: 'invoke' }] }, /mask-shaped/);
  // the per-row mechanism law
  refuse({ ...anima, regions: [{ mask, prompt: 'x', style: 'invoke' }, { mask, prompt: 'y', style: 'stock' }] }, /per-row/);
  // the family law: a row that names no family cannot prove one…
  refuse({ ...intent, regions: [{ mask, prompt: 'x', style: 'invoke' }] }, /families only/);
  // …and neither can a clipType-only selection (a clip type is not a family seat)
  refuse({ ...intent, checkpoint: 'krea2.safetensors', diffusion: { textEncoder: 'clip.safetensors', clipType: 'krea2', vae: 'vae.safetensors' }, regions: [{ mask, prompt: 'x', style: 'invoke' }] }, /families only/);
  // …and a family OUTSIDE the three admitted ports refuses too
  refuse({ ...intent, family: 'flux2', regions: [{ mask, prompt: 'x', style: 'invoke' }] }, /families only/);
  // the diffusion.family seat names the family the same way — a named krea-2 row compiles
  // to ITS OWN port node (leg B), with the same invoke surface the anima row pins
  const kreaAllow = { ...allow, nodes: [...allow.nodes, 'DaSiWaRegionalKrea2Prompting'], diffusionModels: ['anima.safetensors', 'krea2.safetensors'], clipTypes: ['stable_diffusion', 'krea2'] };
  const krea = compileRecipe({ ...intent, checkpoint: 'krea2.safetensors', diffusion: { textEncoder: 'clip.safetensors', clipType: 'krea2', vae: 'vae.safetensors', family: 'krea-2' }, regions: [{ mask, prompt: 'x', style: 'invoke' }] }, kreaAllow).graph;
  expect(krea['RN0'].class_type).toEqual('DaSiWaRegionalKrea2Prompting');
  expect(krea['RN0'].inputs.conditioning_1).toEqual(['RX0', 0] as const);
  expect(krea['5'].inputs.model).toEqual(['RN0', 0] as const);
  expect(krea['5'].inputs.positive).toEqual(['RN0', 1] as const);
  expect(krea['RG0']).toBeUndefined();
  // the diffusion.family seat names anima too — admitted
  const g = compileRecipe({ ...anima, regions: [{ mask, prompt: 'x', style: 'invoke' }] }, allow).graph;
  expect(g['RN0'].class_type).toEqual('DaSiWaRegionalAnimaPrompting');
  // "stock" is the unchanged default on every family
  const stock = compileRecipe({ ...anima, regions: [{ mask, prompt: 'x', style: 'stock' }] }, allow).graph;
  expect(stock['RG0'].class_type).toEqual('ConditioningSetMask');
  expect(stock['RN0']).toBeUndefined();
});

// PR13 stage 2 leg B — the invoke arm branches the emitted node per family: an sdxl row
// (the checkpoint-loader shape) compiles DaSiWaRegionalSdxlPrompting with the SAME invoke
// input surface the anima row pins above; the differential harness in jobs_tests.rs rides
// all three families through both compilers byte for byte.
test('invoke-style regions on sdxl emit the sdxl port node', () => {
  const nodes = ['CheckpointLoaderSimple', 'CLIPTextEncode', 'EmptyLatentImage', 'KSampler', 'VAEDecode', 'SaveImage',
    'LoadImageMask', 'DaSiWaRegionalSdxlPrompting'];
  const allow = { nodes, checkpoints: [intent.checkpoint], diffusionModels: [], textEncoders: [], clipTypes: [], vaes: [], samplers: ['euler'], schedulers: ['normal'] };
  const mask = 'deas-masks/2f4d9a1e-1c2b-4d3e-8f5a-6b7c8d9e0f11.png';
  const g = compileRecipe({ ...intent, family: 'sdxl', regions: [
    { mask, prompt: 'a red umbrella', style: 'invoke', weight: 1.5 },
    { mask, prompt: 'warm rim light', style: 'invoke' },
  ] }, allow).graph;
  expect(g['RN0'].class_type).toEqual('DaSiWaRegionalSdxlPrompting');
  // The same invoke surface: model + the base anchor + one (conditioning, mask, strength) pair per region.
  expect(g['RN0'].inputs.conditioning_1).toEqual(['RX0', 0] as const);
  expect(g['RN0'].inputs.mask_1).toEqual(['RM0', 0] as const);
  expect(g['RN0'].inputs.strength_1).toEqual(1.5);
  expect(g['RN0'].inputs.conditioning_2).toEqual(['RX1', 0] as const);
  expect(g['RN0'].inputs.strength_2).toEqual(1); // an absent weight is the stock integer 1
  // The re-home: the sampler's model AND positive follow the node; the negative stays.
  expect(g['5'].inputs.positive).toEqual(['RN0', 1] as const);
  expect(g['5'].inputs.negative).toEqual(['3', 0] as const);
  // The stock arm's namespace is never minted by an invoke row.
  expect(g['RG0']).toBeUndefined();
  expect(g['RY0']).toBeUndefined();
  // ...and the cap stays UNIFORM: the measured 2.0 ceiling refuses on sdxl too (leg B's
  // judgment call — the fp16-overflow measurement was anima's; the cap is family-uniform).
  let caught: unknown;
  try {
    compileRecipe({ ...intent, family: 'sdxl', regions: [{ mask, prompt: 'x', style: 'invoke', weight: 2.5 }] }, allow);
  } catch (e) { caught = e; }
  expect(caught).toBeInstanceOf(RecipeCompileError);
  expect((caught as Error).message).toMatch(/caps weight at 2\.0/);
});

// PR13 stage 2 leg B — the MEASURED invoke weight cap (mirror of jobs.rs INVOKE_WEIGHT_CAP
// and fill_plane's door arm): the invoke arm rides the LLM adapter's output scaling;
// above 2.0 the scaled region conditioning overflows the model's fp16 activations
// mid-denoise and the row renders BLACK (measured: 2.5 black at step 2, 3.0 black at two
// seeds; 1.0/1.5/2.0 clean at both canvases). Refusal names the law and the fix BY NAME;
// the stock style has no such limit (the 0..=10 range law stands).
test('invoke-style regions cap weight at the measured 2.0, stock is exempt', () => {
  const nodes = ['UNETLoader', 'CLIPLoader', 'VAELoader', 'CLIPTextEncode', 'EmptyLatentImage', 'KSampler', 'VAEDecode', 'SaveImage',
    'LoadImageMask', 'DaSiWaRegionalAnimaPrompting', 'ConditioningSetMask', 'ConditioningCombine'];
  const allow = { nodes, checkpoints: [], diffusionModels: ['anima.safetensors'], textEncoders: ['clip.safetensors'], clipTypes: ['stable_diffusion'], vaes: ['vae.safetensors'], samplers: ['euler'], schedulers: ['normal'] };
  const anima = { ...intent, checkpoint: 'anima.safetensors', diffusion: { textEncoder: 'clip.safetensors', clipType: 'stable_diffusion', vae: 'vae.safetensors', family: 'anima' } };
  const mask = 'deas-masks/2f4d9a1e-1c2b-4d3e-8f5a-6b7c8d9e0f11.png';
  const refuse = (row: unknown, needle: RegExp) => {
    let caught: unknown;
    try {
      compileRecipe(row, allow);
    } catch (e) { caught = e; }
    expect(caught).toBeInstanceOf(RecipeCompileError);
    expect(caught).toMatchObject({ code: 'INVALID_INPUT', field: 'regions' });
    expect((caught as Error).message).toMatch(needle);
  };
  // the measured band refuses: just over the ceiling, the measured black, the range cap
  for (const weight of [2.01, 3, 10]) {
    refuse({ ...anima, regions: [{ mask, prompt: 'x', style: 'invoke', weight }] }, /caps weight at 2\.0/);
  }
  // the refusal carries the measurement and the fix
  let caught: unknown;
  try {
    compileRecipe({ ...anima, regions: [{ mask, prompt: 'x', style: 'invoke', weight: 2.5 }] }, allow);
  } catch (e) { caught = e; }
  expect(caught).toBeInstanceOf(RecipeCompileError);
  expect((caught as Error).message).toMatch(/renders black/);
  expect((caught as Error).message).toMatch(/style "stock"/);
  // the boundary itself admits, and the floor stays 0
  const g = compileRecipe({ ...anima, regions: [{ mask, prompt: 'x', style: 'invoke', weight: 2 }] }, allow).graph;
  expect(g['RN0'].inputs.strength_1).toEqual(2);
  expect(compileRecipe({ ...anima, regions: [{ mask, prompt: 'x', style: 'invoke', weight: 0 }] }, allow).graph['RN0'].class_type)
    .toEqual('DaSiWaRegionalAnimaPrompting');
  // the cap is INVOKE-ONLY: stock weight 10 still compiles the Set chain
  const stock = compileRecipe({ ...anima, regions: [{ mask, prompt: 'x', style: 'stock', weight: 10 }] }, allow).graph;
  expect(stock['RG0'].class_type).toEqual('ConditioningSetMask');
  expect(stock['RN0']).toBeUndefined();
  // ...and an absent style rides the stock arm with the same exemption
  const bare = compileRecipe({ ...anima, regions: [{ mask, prompt: 'x', weight: 10 }] }, allow).graph;
  expect(bare['RG0'].class_type).toEqual('ConditioningSetMask');
});

// Red-team C1 — the invoke weight cap is ROW-LEVEL: the row's mechanism routes every
// entry through the invoke arm when any entry says "invoke", so an UNSTYPED entry's
// weight over the cap must refuse BY NAME (it used to slip past the per-entry wall and
// render black). The same row with every weight at the ceiling compiles.
test('invoke weight cap is row-level: unstyled entries over the cap refuse', () => {
  const nodes = ['UNETLoader', 'CLIPLoader', 'VAELoader', 'CLIPTextEncode', 'EmptyLatentImage', 'KSampler', 'VAEDecode', 'SaveImage',
    'LoadImageMask', 'DaSiWaRegionalAnimaPrompting', 'ConditioningSetMask', 'ConditioningCombine'];
  const allow = { nodes, checkpoints: [], diffusionModels: ['anima.safetensors'], textEncoders: ['clip.safetensors'], clipTypes: ['stable_diffusion'], vaes: ['vae.safetensors'], samplers: ['euler'], schedulers: ['normal'] };
  const anima = { ...intent, checkpoint: 'anima.safetensors', diffusion: { textEncoder: 'clip.safetensors', clipType: 'stable_diffusion', vae: 'vae.safetensors', family: 'anima' } };
  const mask = 'deas-masks/2f4d9a1e-1c2b-4d3e-8f5a-6b7c8d9e0f11.png';
  let caught: unknown;
  try {
    compileRecipe({ ...anima, regions: [
      { mask, prompt: 'x', style: 'invoke' },
      { mask, prompt: 'y', weight: 5 },
    ] }, allow);
  } catch (e) { caught = e; }
  expect(caught).toBeInstanceOf(RecipeCompileError);
  expect(caught).toMatchObject({ code: 'INVALID_INPUT', field: 'regions' });
  expect((caught as Error).message).toMatch(/regions\[1\]\.weight/);
  expect((caught as Error).message).toMatch(/caps weight at 2\.0/);
  // the same row with every weight at the ceiling compiles
  const g = compileRecipe({ ...anima, regions: [
    { mask, prompt: 'x', style: 'invoke' },
    { mask, prompt: 'y', weight: 2 },
  ] }, allow).graph;
  expect(g['RN0'].class_type).toEqual('DaSiWaRegionalAnimaPrompting');
});

// PR13 stage 2 leg A red-team — the invoke arm's refine walls (mirror of jobs.rs +
// fill_plane's door): invoke regional masking is FULL-FRAME, and the ported token grid
// derives from the mask's aspect — a refine that tiles the frame or changes the canvas
// aspect misaligns the mask layout silently. The tiled wall answers BEFORE the temporal
// recipe check (anima IS temporal-latent; the row's own style choice is the law it
// violated). The fixture canvas is 512x512.
test('invoke-style regions refuse a tiled or aspect-changing refine', () => {
  const nodes = ['UNETLoader', 'CLIPLoader', 'VAELoader', 'CLIPTextEncode', 'EmptyLatentImage', 'KSampler', 'VAEDecode', 'SaveImage',
    'LoadImageMask', 'DaSiWaRegionalAnimaPrompting', 'ConditioningSetMask', 'ConditioningCombine', 'VAEEncode', 'DEAS_ImagePostprocessGate'];
  const allow = { nodes, checkpoints: [], diffusionModels: ['anima.safetensors'], textEncoders: ['clip.safetensors'], clipTypes: ['stable_diffusion'], vaes: ['vae.safetensors'], samplers: ['euler'], schedulers: ['normal'] };
  const anima = { ...intent, checkpoint: 'anima.safetensors', diffusion: { textEncoder: 'clip.safetensors', clipType: 'stable_diffusion', vae: 'vae.safetensors', family: 'anima' } };
  const mask = 'deas-masks/2f4d9a1e-1c2b-4d3e-8f5a-6b7c8d9e0f11.png';
  const refuse = (row: unknown, needle: RegExp) => {
    let caught: unknown;
    try { compileRecipe(row, allow); } catch (e) { caught = e; }
    expect(caught).toBeInstanceOf(RecipeCompileError);
    expect(caught).toMatchObject({ code: 'INVALID_INPUT', field: 'regions' });
    expect((caught as Error).message).toMatch(needle);
  };
  const invokeRegions = [{ mask, prompt: 'x', style: 'invoke' as const }];
  // (1) invoke + tiled refine: the invoke law, named before the temporal recipe check.
  refuse({ ...anima, regions: invokeRegions, refine: { width: 512, height: 512, denoise: 0.4, tiled: { tileWidth: 256, tileHeight: 256, overlap: 32 } } }, /full-frame/);
  // (2) invoke + aspect-changing refine (2:3 against the square canvas): refuses.
  refuse({ ...anima, regions: invokeRegions, refine: { width: 512, height: 768, denoise: 0.4 } }, /aspect/);
  // A same-aspect refine is admitted (the fallback's pair class holds).
  const g = compileRecipe({ ...anima, regions: invokeRegions, refine: { width: 512, height: 512, denoise: 0.4 } }, allow).graph;
  expect(g['RN0'].class_type).toEqual('DaSiWaRegionalAnimaPrompting');
  // The stock arm is untouched: a stock row's same-size refine compiles the Set chain.
  const stock = compileRecipe({ ...anima, regions: [{ mask, prompt: 'x' }], refine: { width: 512, height: 512, denoise: 0.4 } }, allow).graph;
  expect(stock['RG0'].class_type).toEqual('ConditioningSetMask');
  expect(stock['RN0']).toBeUndefined();
});
