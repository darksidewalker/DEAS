import test from 'node:test';
import assert from 'node:assert/strict';
import fixture from './fixtures/multi-pass.json' with {type:'json'};
import {compileRecipe, type RecipeAllowlist} from '../src/lib/execution.ts';
import {autoSteps, defaultMultiPass, fromMultiPass, isMultiPassPref, multiPassBlock, tailSteps} from '../src/lib/multiPass.ts';

const all=(pick:(graph:Record<string,{class_type:string;inputs:Record<string,unknown>}>)=>string[])=>[...new Set(fixture.flatMap(c=>pick(c.graph as never)))];
const models=['sd/model.safetensors','split/model.safetensors'];
const allow:RecipeAllowlist={nodes:all(g=>Object.values(g).map(n=>n.class_type)),checkpoints:models,diffusionModels:models,textEncoders:['te.safetensors'],vaes:['vae.safetensors'],clipTypes:['qwen_image','flux2','krea2'],samplers:['euler'],schedulers:['normal'],images:['source.png','ref.png']};
for(const c of fixture)test(`the browser compiler reaches the native multi-pass graph: ${c.name}`,()=>{
 assert.deepEqual(compileRecipe(c.intent,allow).graph,c.graph);
});
test('a run without the block needs no gate and compiles as before',()=>{
 const {multiPass,...plain}=fixture[0].intent as Record<string,unknown>;
 const core={...allow,nodes:['CheckpointLoaderSimple','CLIPTextEncode','EmptyLatentImage','KSampler','VAEDecode','SaveImage']};
 assert.deepEqual(Object.keys(compileRecipe(plain,core).graph),['1','2','3','4','5','6','7']);
 assert.throws(()=>compileRecipe({...plain,multiPass},core),{code:'MISSING_CAPABILITY',field:'DEAS_ImagePostprocessGate'});
 for(const bad of [null,{},{passes:1,steps:4,denoise:0.2},{passes:7,steps:4,denoise:0.2},{passes:2,steps:0,denoise:0.2},{passes:2,steps:4,denoise:1},{passes:2,steps:2,denoise:0.2,sigmas:[0.5,0.2,0]}])
  assert.throws(()=>compileRecipe({...plain,multiPass:bad},allow),{code:'INVALID_INPUT',field:'multiPass'});
});
test('the automatic step count keeps the density of the first pass and never runs empty',()=>{
 assert.deepEqual([[20,0.2],[50,0.2],[30,0.2],[8,0.2],[4,0.2],[1,0.05],[150,0.95]].map(([s,d])=>autoSteps(s,d)),[4,10,6,2,2,2,143]);
 assert.deepEqual([[8,0.2],[4,0.2],[6,0.2],[4,0.95],[1,0.5]].map(([s,d])=>tailSteps(s,d)),[2,1,1,3,1]);
});
test('controls become a block and a block becomes the controls again',()=>{
 const on={...defaultMultiPass,enabled:true};
 assert.deepEqual(multiPassBlock(on,{steps:20}),{passes:2,steps:4,denoise:0.2});
 assert.deepEqual(multiPassBlock({...on,passes:3,steps:7},{steps:20}),{passes:3,steps:7,denoise:0.2});
 // A fixed or stored schedule decides the steps, whatever was typed.
 assert.deepEqual(multiPassBlock({...on,steps:7,denoise:0.4},{steps:4,schedule:[1,0.9,0.7,0.4,0]}),{passes:2,steps:2,denoise:0.4,sigmas:[0.7,0.4,0]});
 assert.deepEqual(multiPassBlock({...on,steps:7},{steps:6,stored:true}),{passes:2,steps:1,denoise:0.2});
 assert.deepEqual(fromMultiPass({passes:3,steps:7,denoise:0.35}),{enabled:true,passes:3,steps:7,denoise:0.35});
 assert.equal(fromMultiPass(undefined).enabled,false);
 for(const bad of [undefined,{...on,passes:1},{...on,passes:2.5},{...on,steps:-1},{...on,denoise:1},{...on,enabled:'yes'}])assert.equal(isMultiPassPref(bad),false);
});
