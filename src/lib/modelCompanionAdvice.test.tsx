import {expect,test} from 'vitest';
import type {LocalModel} from './models';
import type {CatalogEntry} from './downloads';
import {modelCompanionAdvice} from './modelCompanionAdvice';
const model:LocalModel={name:'renamed.safetensors',path:'/m/renamed',category:'diffusion_models',family:'anima',size:1,info:null};
const entry:CatalogEntry={id:'vae',label:'Wan VAE',providerId:'huggingface',scope:'index',locator:'direct:https://huggingface.co/Comfy-Org/models/resolve/main/wan_2.1_vae.safetensors',kind:'file',target:'vae'};
test('split models expose missing family slots, not filename-derived families or self-contained checkpoints',()=>{
 expect(modelCompanionAdvice(model,[]).map(s=>[s.slot,s.target])).toEqual([['textEncoders','text_encoders'],['vaes','vae']]);
 expect(modelCompanionAdvice({...model,family:undefined},[])).toEqual([]);
 expect(modelCompanionAdvice({...model,category:'checkpoints'},[])).toEqual([]);
 expect(modelCompanionAdvice({...model,integrity:'truncated'},[])).toEqual([]);
});
test('existing component matcher honors renamed identities, broken files and conflicting identities',()=>{
 const vae={...model,category:'vae',name:'renamed-vae.safetensors',component:'wan-2.1-vae'};
 expect(modelCompanionAdvice(model,[vae]).map(s=>s.slot)).toEqual(['textEncoders']);
 expect(modelCompanionAdvice(model,[{...vae,integrity:'truncated'}])).toHaveLength(2);
 expect(modelCompanionAdvice(model,[{...vae,name:'wan_2.1_vae.safetensors',component:'flux2-vae'}])).toHaveLength(2);
});
test('dual-loader families expose the missing second encoder using the existing named matcher',()=>{
 const flux={...model,family:'flux'};
 const first={...model,category:'text_encoders',name:'clip_l.safetensors',component:'clip-l'};
 const slots=modelCompanionAdvice(flux,[first]);
 expect(slots.find(s=>s.slot==='textEncoders2')?.patterns).toEqual(['t5xxl']);
 expect(modelCompanionAdvice(flux,[first,{...first,name:'t5xxl.safetensors',component:'t5xxl'}]).some(s=>s.slot==='textEncoders2')).toBe(false);
});

test('only caller-trusted exact file basenames associate; labels, repositories and wrong targets do not',()=>{
 const candidates=[entry,{...entry,id:'label',label:'wan_2.1_vae.safetensors',locator:'direct:https://huggingface.co/unrelated.bin'},{...entry,id:'repo',scope:'repo' as const,locator:'models:wan_2.1_vae'},{...entry,id:'wrong',target:'loras'}];
 expect(modelCompanionAdvice(model,[],candidates).find(s=>s.slot==='vaes')?.entries.map(e=>e.id)).toEqual(['vae']);
 expect(modelCompanionAdvice(model,[]).every(s=>s.entries.length===0)).toBe(true);
});

test('H3 suggests its Comfy-Org VAE files, the recommended video INT8 ConvRot first, from family data',()=>{
 const h3:LocalModel={...model,name:'h3.safetensors',family:'minimax-h3'};
 const vaes=modelCompanionAdvice(h3,[]).find(s=>s.slot==='vaes')!;
 expect(vaes.download).toEqual({entry:'comfy-org-minimax-h3',files:['minimax_h3_sol_vae_int8_convrot.safetensors','minimax_h3_video_vae_int8_convrot.safetensors','minimax_h3_video_vae_fp16.safetensors','minimax_h3_sol_vae_fp16.safetensors']});
 expect(vaes.patterns[0]).toBe('h3_video_vae_int8');
 expect(modelCompanionAdvice(h3,[]).find(s=>s.slot==='audioVaes')?.download?.files).toEqual(['minimax_h3_audio_vae_fp32.safetensors']);
 expect(modelCompanionAdvice(model,[]).every(s=>s.download===undefined)).toBe(true);
});

test('H3-Image suggests its Comfy-Org VAE and encoder files from family data; the PE enhancer never rides',()=>{
 const h3i:LocalModel={...model,name:'h3i.safetensors',family:'minimax-h3-image'};
 const vaes=modelCompanionAdvice(h3i,[]).find(s=>s.slot==='vaes')!;
 expect(vaes.download).toEqual({entry:'comfy-org-minimax-h3-image',files:['minimax_h3_image_vae_fp16.safetensors']});
 const encoders=modelCompanionAdvice(h3i,[]).find(s=>s.slot==='textEncoders')!;
 // The template's encoder first; the PE-enhancer file (qwen3.8-27B) and the non-family
 // qwen3.5_9b file stay out per the owner ruling 2026-12-15 and the family pattern.
 expect(encoders.download).toEqual({entry:'comfy-org-minimax-h3-image',files:['qwen3vl_32b_minimax_h3_int8_convrot.safetensors','qwen3vl_32b_minimax_h3_nvfp4_awq.safetensors']});
 expect(modelCompanionAdvice(h3i,[]).find(s=>s.slot==='audioVaes')?.download).toBeUndefined();
});
