import { expect, it } from 'vitest';
import { compileRecipe, type DiagnosticImageIntentV1, type RecipeAllowlist } from './execution';

const intent: DiagnosticImageIntentV1 = {recipeId:'checkpoint-text-to-image-diagnostic',version:1,positivePrompt:'forest',negativePrompt:'',checkpoint:'base.safetensors',seed:42,width:512,height:768,steps:20,cfg:7,sampler:'euler',scheduler:'normal',outputPrefix:'raw/test'};
const allow: RecipeAllowlist = {nodes:['CheckpointLoaderSimple','CLIPTextEncode','EmptyLatentImage','KSampler','VAEDecode','SaveImage','LoadImage','VAEEncode','UNETLoader','CLIPLoader','VAELoader','LoraLoader','ImageScale','ImageUpscaleWithModel','UpscaleModelLoader','CLIPVisionLoader','CLIPVisionEncode','unCLIPConditioning'],checkpoints:['base.safetensors'],samplers:['euler'],schedulers:['normal'],images:['sub/ref.png']};
const id='映画\\My Model.safetensors';

it('preserves exact Windows checkpoint and LoRA IDs, including allowlist identity',()=>{
 const input={...intent,checkpoint:id,loras:[{name:id,strength:1}]};
 const graph=compileRecipe(input,{...allow,checkpoints:[id],loras:[id]}).graph;
 expect(graph['1'].inputs.ckpt_name).toBe(id);
 expect(Object.values(graph).find(n=>n.class_type==='LoraLoader')!.inputs.lora_name).toBe(id);
 expect(()=>compileRecipe(input,{...allow,checkpoints:[id.replace(/\\/g,'/')],loras:[id]})).toThrow(/not in/);
});

it('preserves Windows split-loader and upscale IDs',()=>{
 const graph=compileRecipe({...intent,checkpoint:id,diffusion:{textEncoder:id,vae:id,clipType:'sdxl'},inputImage:'sub/ref.png',denoise:0.5,inputResize:{width:512,height:768,crop:'disabled'},upscaleModel:id,refine:{width:512,height:768,denoise:0.3,upscaleModel:id}},{...allow,nodes:[...allow.nodes,'DEAS_ImagePostprocessGate'],diffusionModels:[id],textEncoders:[id],vaes:[id],clipTypes:['sdxl'],upscaleModels:[id]}).graph;
 for(const [type,key] of [['UNETLoader','unet_name'],['CLIPLoader','clip_name'],['VAELoader','vae_name'],['UpscaleModelLoader','model_name']])expect(Object.values(graph).find(n=>n.class_type===type)!.inputs[key]).toBe(id);
});

it('preserves Windows vision-model IDs but keeps image names slash-only',()=>{
 const imageReference={visionModel:id,images:[{image:'sub/ref.png',strength:1}]};
 const lists={...allow,visionModels:[id],images:['sub/ref.png']};
 const graph=compileRecipe({...intent,imageReference},lists).graph;
 expect(Object.values(graph).find(n=>n.class_type==='CLIPVisionLoader')!.inputs.clip_name).toBe(id);
 for(const input of [{...intent,inputImage:'sub\\ref.png',denoise:0.5},{...intent,imageReference:{...imageReference,images:[{image:'sub\\ref.png',strength:1}]}}])expect(()=>compileRecipe(input,lists)).toThrow();
});

it.each(['..\\model.safetensors','folder\\..\\model.safetensors','C:\\model.safetensors','\\\\server\\share\\model.safetensors','folder\\\\model.safetensors','folder\\.\\model.safetensors','folder\\model\0.safetensors'])('rejects unsafe Windows model identifiers (%j)',checkpoint=>{
 expect(()=>compileRecipe({...intent,checkpoint},{...allow,checkpoints:[checkpoint]})).toThrow(/Unsafe model identifier/);
});

it('compiles the MOSS refine/upscale post pass on the family grid and keeps the unverified legs refused',()=>{
 const moss={...intent,checkpoint:'moss.safetensors',width:1024,height:1024,diffusion:{textEncoder:'clip.safetensors',clipType:'moss_image',vae:'flux2.safetensors'},family:'moss-image'};
 const lists={...allow,nodes:[...allow.nodes,'DEAS_ImagePostprocessGate','EmptyFlux2LatentImage'],diffusionModels:['moss.safetensors'],textEncoders:['clip.safetensors'],vaes:['flux2.safetensors'],clipTypes:['moss_image'],upscaleModels:['2x.safetensors']};
 // The shared post chain: baseline clone, learned upscale, refine sampler, lazy gate.
 const graph=compileRecipe({...moss,refine:{width:2048,height:2048,denoise:0.3,upscaleModel:'2x.safetensors'}},lists).graph;
 expect(graph.B7.inputs.filename_prefix).toBe('raw/test_original');
 expect(graph.RU.class_type).toBe('ImageUpscaleWithModel');
 expect(graph.RE.class_type).toBe('VAEEncode');
 expect(graph.R5.class_type).toBe('KSampler');
 expect(graph.R5.inputs.denoise).toBe(0.3);
 expect(graph.PG.class_type).toBe('DEAS_ImagePostprocessGate');
 expect(graph['7'].inputs.images).toEqual(['PG',0]);
 // The refine target rides the family's /16 grid; the unverified legs stay refused.
 expect(()=>compileRecipe({...moss,refine:{width:1032,height:1024,denoise:0.3}},lists)).toThrow(/Invalid refine pass/);
 expect(()=>compileRecipe({...moss,inputImage:'sub/ref.png',denoise:0.5,inputLayers:[{image:'sub/ref.png',x:0,y:0,width:64,height:64}]},lists)).toThrow(/MOSS-Image supports plain generation/);
 expect(()=>compileRecipe({...moss,inputImage:'sub/ref.png',denoise:0.5,inputResize:{width:1024,height:1024,crop:'disabled',pad:{left:0,right:0,top:0,bottom:0}}},lists)).toThrow(/MOSS-Image supports plain generation/);
 for(const extra of [{sigmas:[1,0]},{options:{cache:{node:'EasyCache',threshold:0.25}}}])
  expect(()=>compileRecipe({...moss,...extra},lists)).toThrow(/MOSS-Image supports plain generation/);
 // The per-image upscale-pass shape: an input resize with the top-level model now rides MOSS too.
 const alone=compileRecipe({...moss,inputImage:'sub/ref.png',denoise:0,inputResize:{width:1024,height:1024,crop:'disabled'},upscaleModel:'2x.safetensors'},lists).graph;
 expect(alone.UL.class_type).toBe('UpscaleModelLoader');
 expect(alone.UM.class_type).toBe('ImageUpscaleWithModel');
 expect(alone.S.class_type).toBe('ImageScale');
});
