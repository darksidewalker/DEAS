import { expect, test } from 'vitest';
import families from '../families/builtin.json' with { type: 'json' };
import { componentFiles, defaultComponentOverrides, isComponentOverrides } from './modelComponents';
import type { LocalModel } from './models';
const model=(category:string,name:string,component?:string):LocalModel=>({category,name,component,path:'/models/'+category+'/'+name,size:1,info:null});
const family={textEncoders:['qwen_3_600m'],vaes:['wan_2.1_vae'],components:{textEncoders:['qwen3-0.6b'],vaes:['wan-2.1-vae']}};
test('header compatibility survives renaming and rejects a misleading name with a different architecture',()=>{
 const files=[model('text_encoders','dasiwaAnima_luminousLabyrinthV1_txt.safetensors','qwen3-0.6b'),model('clip','qwen_3_600m-wrong.safetensors','qwen3-vl-8b'),model('vae','vae.safetensors','wan-2.1-vae')];
 expect(componentFiles(files,family,'textEncoders')).toEqual(['dasiwaAnima_luminousLabyrinthV1_txt.safetensors']);
 expect(componentFiles(files,family,'vaes')).toEqual(['vae.safetensors']);
 expect(componentFiles(files,family,'textEncoders',true)).toHaveLength(2);
 expect(componentFiles(files,family,'vaes',true)).toEqual(['vae.safetensors']);
});
test('unknown formats keep filename hints, while All files is bounded to the slot category',()=>{
 const files=[model('text_encoders','qwen_3_600m.gguf'),model('clip','renamed.safetensors'),model('checkpoints','not-an-encoder.safetensors'),model('vae','wan_2.1_vae.safetensors')];
 expect(componentFiles(files,family,'textEncoders')).toEqual(['qwen_3_600m.gguf']);
 expect(componentFiles(files,family,'textEncoders',true)).toEqual(['qwen_3_600m.gguf','renamed.safetensors']);
 expect(componentFiles(files,family,'audioVaes',true)).toEqual(['wan_2.1_vae.safetensors']);
});
test('MOSS maps only matching companion identities and leaves renamed packed encoders to an explicit category override',()=>{
 const moss=families.find(f=>f.id==='moss-image')!;
 expect(moss).toMatchObject({multiple:16,clipType:'moss_image',pipelines:['t2i','i2i']});
 expect(moss.lora.length).toBeGreaterThan(0);
 const files=[model('text_encoders','renamed.safetensors','qwen3.5-9b'),model('text_encoders','mossImage_sft_txt_int4.safetensors'),model('clip','qwen3.5_9b_wrong.safetensors','qwen3-vl-8b'),model('vae','renamed-vae.safetensors','flux2-vae'),model('vae','flux2-vae-wrong.safetensors','wan-2.1-vae')];
 expect(componentFiles(files,moss,'textEncoders')).toEqual(['renamed.safetensors']);
 expect(componentFiles(files,moss,'vaes')).toEqual(['renamed-vae.safetensors']);
 expect(componentFiles(files,moss,'textEncoders',true)).toContain('mossImage_sft_txt_int4.safetensors');
 expect(componentFiles(files,moss,'vaes',true)).not.toContain('mossImage_sft_txt_int4.safetensors');
});

test('Windows model subfolders do not satisfy filename hints and exact model identifiers survive selection',()=>{
 const files=[model('text_encoders','qwen_3_600m\\unrelated.gguf'),model('text_encoders','folder\\qwen_3_600m.gguf')];
 expect(componentFiles(files,family,'textEncoders')).toEqual(['folder\\qwen_3_600m.gguf']);
});

test('a truncated safetensors is never offered for automatic selection', () => {
  const files=[{...model('text_encoders','minimax_h3_text_encoder (1).safetensors'),integrity:'truncated'},model('text_encoders','minimax_h3_text_encoder.safetensors')];
  expect(componentFiles(files,{textEncoders:['minimax_h3']},'textEncoders')).toEqual(['minimax_h3_text_encoder.safetensors']);
});

test('metadata and evidence conflicts exclude components even from explicit All files',()=>{
 const files=[{...model('vae','wan_2.1_vae.safetensors','wan-2.1-vae'),metadataError:'stale'}, {...model('vae','wan_2.1_vae_conflict.safetensors','wan-2.1-vae'),familyEvidence:'conflict' as const}];
 expect(componentFiles(files,family,'vaes',true)).toEqual([]);
});

test('component overrides default off and restored values require every boolean flag', () => {
 expect(Object.values(defaultComponentOverrides).every(value=>value===false)).toBe(true);
 expect(isComponentOverrides({...defaultComponentOverrides,textEncoders:true})).toBe(true);
 for(const value of [null,{},[],{...defaultComponentOverrides,textEncoders:'true'},{...defaultComponentOverrides,other:true}])expect(isComponentOverrides(value)).toBe(false);
});

test.each(['minimax-h3','minimax-h3-hyperflow'])('auto-selection ranks by family pattern order: %s defaults to the video INT8 ConvRot VAE, then the video fp16, then Sol (owner decision 2026-12-07: Sol grid seams)',id=>{
 const h3=families.find(f=>f.id===id)!;
 const vae=(name:string,component?:string)=>model('vae','MiniMaxH3/'+name,component);
 const files=[vae('minimax_h3_audio_vae_fp32.safetensors','h3_audio_vae'),vae('minimax_h3_video_vae_fp16.safetensors','h3_video_vae'),vae('minimax_h3_video_vae_int8_convrot.safetensors','h3_video_vae_int8'),vae('minimax_h3_sol_vae_fp16.safetensors'),vae('minimax_h3_sol_vae_int8_convrot.safetensors')];
 // Header-identified video VAEs rank first (int8 before fp16); name-matched Sol files follow (vaesNote).
 expect(componentFiles(files,h3,'vaes').map(n=>n.split('/').pop())).toEqual(['minimax_h3_video_vae_int8_convrot.safetensors','minimax_h3_video_vae_fp16.safetensors','minimax_h3_sol_vae_int8_convrot.safetensors','minimax_h3_sol_vae_fp16.safetensors']);
 // Without Sol files the video INT8 ConvRot stays the pick, header identity or filename alone.
 expect(componentFiles(files.slice(0,3),h3,'vaes')[0]).toContain('minimax_h3_video_vae_int8_convrot.safetensors');
 expect(componentFiles([vae('minimax_h3_video_vae_fp16.safetensors')],h3,'vaes')).toEqual(['MiniMaxH3/minimax_h3_video_vae_fp16.safetensors']);
 expect(componentFiles(files,h3,'audioVaes')).toEqual(['MiniMaxH3/minimax_h3_audio_vae_fp32.safetensors']);
});
test('componentMiss names the searched folders, the accepted identities and why each found file was passed over (#72/#74)',async()=>{
 const {componentMiss}=await import('./modelComponents');
 const files=[model('vae','sdxl_vae.safetensors','sdxl-vae'),model('vae','renamed.safetensors'),model('vae','wan_2.1_vae.gguf'),model('vae','wan_2.1_vae.safetensors','wan-2.1-vae'),model('text_encoders','t5.safetensors','t5-xxl'),{...model('vae','broken.safetensors'),integrity:'truncated'}];
 const miss=componentMiss(files,family,'vaes');
 expect(miss).toMatchObject({folders:['vae'],identities:['wan-2.1-vae'],patterns:['wan_2.1_vae'],total:4});
 expect(miss.candidates).toEqual([{name:'sdxl_vae.safetensors',reason:'header',detail:'sdxl-vae'},{name:'renamed.safetensors',reason:'name'},{name:'wan_2.1_vae.gguf',reason:'gguf'}]);
 expect(componentMiss(files,family,'vaes',10).candidates.at(-1)).toEqual({name:'broken.safetensors',reason:'blocked',detail:'integrity'});
 expect(componentMiss(files,family,'textEncoders')).toMatchObject({folders:['text_encoders','clip'],total:1,candidates:[{name:'t5.safetensors',reason:'header',detail:'t5-xxl'}]});
 expect(componentMiss([],family,'textEncoders')).toMatchObject({total:0,candidates:[]});
});
test('LTX 2.5 and LTX 2.3 each pick their own encoder, projection and video VAE from a shared folder (header ids as detected on the real files)',()=>{
 const ltx25=families.find(f=>f.id==='ltx-2.5')!,ltx23=families.find(f=>f.id==='ltx-2')!;
 const files=[model('text_encoders','gemma_3_12B_it_fp8_e4m3fn.safetensors'),model('text_encoders','gemma-3-12b-it-heretic-v2_int8.safetensors'),model('text_encoders','gemma4_12b_ltx25-int8.safetensors','ltx-2.5-gemma-4'),model('text_encoders','ltx-2.3_text_projection_bf16.safetensors','ltx-2.3-text-projection'),
  model('vae','LTX2/LTX23_video_vae_bf16.safetensors'),model('vae','LTX2/LTX25_video_vae.safetensors','ltx-2.5-video-vae'),model('vae','LTX2/LTX23_audio_vae_bf16.safetensors','ltx-2.3-audio-vae'),model('vae','LTX2/LTX25_audio_vae.safetensors','ltx-2.3-audio-vae')];
 expect(componentFiles(files,ltx25,'textEncoders')).toEqual(['gemma4_12b_ltx25-int8.safetensors']);
 expect(componentFiles(files,ltx25,'vaes')).toEqual(['LTX2/LTX25_video_vae.safetensors']);
 expect(componentFiles(files,ltx25,'textProjections')).toEqual([]);
 expect(componentFiles(files,ltx23,'textEncoders')).toEqual(['gemma_3_12B_it_fp8_e4m3fn.safetensors','gemma-3-12b-it-heretic-v2_int8.safetensors']);
 expect(componentFiles(files,ltx23,'textProjections')).toEqual(['ltx-2.3_text_projection_bf16.safetensors']);
 expect(componentFiles(files,ltx23,'vaes')).toEqual(['LTX2/LTX23_video_vae_bf16.safetensors']);
 // Same audio weights in both generations: both files stay offered to both families.
 expect(componentFiles(files,ltx25,'audioVaes')).toHaveLength(2);
 // A GGUF Gemma 4 (no header id) still reaches LTX 2.5 by name.
 expect(componentFiles([model('text_encoders','gemma-4-12b-Q8_0.gguf')],ltx25,'textEncoders')).toEqual(['gemma-4-12b-Q8_0.gguf']);
});
test('H3 video VAE slot ranks the INT8 ConvRot decoder first (owner decision 2026-12-07)',()=>{
 const h3=families.find(f=>f.id==='minimax-h3')!;
 expect(h3.vaes?.[0]).toBe('h3_video_vae_int8');
 const files=[model('vae','minimax_h3_video_vae_fp16.safetensors','h3_video_vae'),model('vae','minimax_h3_video_vae_int8_convrot.safetensors','h3_video_vae_int8'),model('vae','minimax_h3_sol_vae.safetensors','h3_sol_vae')];
 expect(componentFiles(files,h3,'vaes')).toEqual(['minimax_h3_video_vae_int8_convrot.safetensors','minimax_h3_video_vae_fp16.safetensors','minimax_h3_sol_vae.safetensors']);
 const noInt8=files.filter(f=>f.name!=='minimax_h3_video_vae_int8_convrot.safetensors');
 expect(componentFiles(noInt8,h3,'vaes')).toEqual(['minimax_h3_video_vae_fp16.safetensors','minimax_h3_sol_vae.safetensors']);
 // A Sol INT8 header identity is not in the family's accepted identities: it stays out of the slot.
 expect(componentFiles([...files,model('vae','minimax_h3_sol_vae_int8_convrot.safetensors','h3_sol_vae_int8')],h3,'vaes')).not.toContain('minimax_h3_sol_vae_int8_convrot.safetensors');
});
