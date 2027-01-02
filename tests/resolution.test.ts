import test from 'node:test';
import assert from 'node:assert/strict';
import { aspects, resolutions, canvasSize, exactResolutions, exactTarget, namedResolutions, paddedCanvas, savedSize, scaleInput, validCanvas } from '../src/lib/resolution.ts';
const square={width:1024,height:1024},wide={width:1920,height:1080};
test('Director ratios, added ultrawide/portrait ratios and every resolution snap to a bounded canvas',()=>{
 for(const aspect of aspects.filter(a=>a!=='custom'))for(const resolution of ['model',...namedResolutions]){
  const size=canvasSize(aspect,resolution,wide,1,square,square,wide);
  assert.ok(validCanvas(size),`${aspect} ${resolution}: ${JSON.stringify(size)}`);
 }
 assert.deepEqual(canvasSize('1:1','model',wide,1,square,{width:2048,height:2048}),{width:2048,height:2048});
 assert.deepEqual(canvasSize('1:1','model',wide,1,square,{width:512,height:512}),{width:512,height:512});
 assert.deepEqual(canvasSize('auto','fixed',wide,1,{width:768,height:512},square,wide),{width:768,height:512});
 const portrait=canvasSize('custom','custom',{width:2,height:3},1,square,square);
 assert.ok(portrait.height>portrait.width);
 // SwarmUI reference table scaled to the 1024 side = SDXL training buckets at every grid; area-exact rounding alone gave 1280×832 (3:2) and 880×1184 (3:4).
 for(const grid of [64,32,16]){
  assert.deepEqual(canvasSize('3:4','1024p',wide,1,square,square,undefined,grid),{width:896,height:1152});
  assert.deepEqual(canvasSize('3:2','1024p',wide,1,square,square,undefined,grid),{width:1216,height:832});
  assert.deepEqual(canvasSize('16:9','1024p',wide,1,square,square,undefined,grid),{width:1344,height:768});
  assert.deepEqual(canvasSize('21:9','1024p',wide,1,square,square,undefined,grid),{width:1536,height:640});
 }
 // Non-square model size uses its area side (SwarmUI sqrt(w*h)); ratios outside the table stay area-exact on the grid.
 assert.deepEqual(canvasSize('16:9','model',wide,1,square,{width:1280,height:720}),{width:1264,height:720});
 assert.deepEqual(canvasSize('2:1','1024p',wide,1,square,square),{width:1456,height:720});
 assert.equal(validCanvas({width:8192,height:8192}),false);
 assert.equal(validCanvas({width:1023,height:1024}),false);
});
test('7:9 and 9:7 use area-exact sizing on each pipeline grid, not a shared bucket',()=>{
 for(const aspect of ['7:9','9:7']){
  assert.ok((aspects as readonly string[]).includes(aspect));
  for(const [grid,w,h] of [[8,904,1160],[16,896,1168],[32,896,1152],[64,896,1152]]){
   const expected=aspect==='7:9'?{width:w,height:h}:{width:h,height:w};
   assert.deepEqual(canvasSize(aspect,'1024p',wide,1,square,square,undefined,grid),expected,`${aspect} /${grid}`);
   assert.deepEqual(canvasSize('custom','custom',aspect==='7:9'?{width:7,height:9}:{width:9,height:7},1,square,square,undefined,grid),expected);
  }
 }
});
test('input scaling resolves concrete resize/crop/pad and actual downstream dimensions',()=>{
 assert.deepEqual(scaleInput('off',wide,square),{size:{width:1920,height:1072}});
 assert.deepEqual(scaleInput('off',wide,square,8),{size:{width:1920,height:1080}});
 assert.deepEqual(scaleInput('auto',wide,square),scaleInput('off',wide,square));
 assert.deepEqual(scaleInput('auto',{width:6000,height:3000},square),{size:{width:4096,height:2048},resize:{width:4096,height:2048,crop:'disabled'}});
 assert.deepEqual(scaleInput('target',wide,square),{size:square,resize:{...square,crop:'disabled'}});
 assert.deepEqual(scaleInput('crop',wide,square),{size:square,resize:{...square,crop:'center'}});
 assert.deepEqual(scaleInput('fit',wide,square),{size:{width:1024,height:576},resize:{width:1024,height:576,crop:'disabled'}});
 assert.deepEqual(scaleInput('pad',wide,square),{size:square,resize:{width:1024,height:576,crop:'disabled',pad:{left:0,right:0,top:224,bottom:224}}});
});
test('the generic canvas wall floors at one latent cell; the family grid is a separate law (PLAN D-15)',()=>{
 // 8 is one latent-grid cell (`VAEEncode`/`EmptyLatentImage` divide by 8); the old 64 floor
 // was SDXL's grid mistaken for a universal law. What bounds an edge now is the family's own
 // `multiple`, applied by the Workbench (`requiredCanvasGrid`) and natively
 // (`jobs::family_grid_refusal`) - this wall cannot see the family, so it stays generic.
 assert.ok(validCanvas({width:8,height:8}));
 assert.ok(validCanvas({width:56,height:56}));
 assert.ok(validCanvas({width:24,height:24}));
 assert.equal(validCanvas({width:7,height:8}),false);
 assert.equal(validCanvas({width:8200,height:64}),false);
 // Input scaling floors at the model grid, not a hardcoded 64: an 8-grid family keeps a
 // small input's own size instead of having it inflated to another family's grid.
 assert.deepEqual(scaleInput('off',{width:60,height:24},{width:1024,height:1024},8),{size:{width:56,height:24}});
 // An edit that keeps its pixels: padded up instead, unless nothing is missing or the saved size could not be cut.
 assert.deepEqual(paddedCanvas({width:1080,height:1350},16),{width:1088,height:1360});
 for(const [size,grid] of [[{width:1088,height:1360},16],[{width:1081,height:1350},16],[{width:8190,height:8190},16],[{width:8,height:1350},8]] as const)assert.equal(paddedCanvas(size,grid),undefined);
 assert.deepEqual(scaleInput('off',{width:60,height:24},{width:1024,height:1024},16),{size:{width:48,height:16}});
});
test('The aspect menu runs Auto, square, then wider pairs with landscape first, and Custom last',()=>{
 assert.equal(aspects[0],'auto');assert.equal(aspects.at(-1),'custom');
 const ratios=aspects.slice(1,-1).map(a=>a.split(':').map(Number));
 assert.deepEqual(ratios[0],[1,1]);
 const pairs=ratios.slice(1);
 for(let i=0;i<pairs.length;i+=2){
  const [w,h]=pairs[i];
  assert.ok(w>h,`${w}:${h} is landscape`);assert.deepEqual(pairs[i+1],[h,w]);
  if(i)assert.ok(w/h>pairs[i-2][0]/pairs[i-2][1],`${w}:${h} is wider than the pair before it`);
 }
});
test('Exact sizes save the wanted lines and render the next larger canvas of the grid',()=>{
 const at=(aspect:string,resolution:string,grid:number,fixed=square,source?:typeof wide)=>[exactTarget(aspect,resolution,wide,fixed,source),canvasSize(aspect,resolution,wide,1,fixed,square,source,grid)];
 const size=(width:number,height:number)=>({width,height});
 assert.deepEqual(at('16:9','exact 720p',16),[size(1280,720),size(1280,720)]);
 assert.deepEqual(at('16:9','exact 720p',32),[size(1280,720),size(1280,736)]);
 for(const grid of [16,32,64])assert.deepEqual(at('16:9','exact 1080p',grid),[size(1920,1080),size(1920,1088)]);
 assert.deepEqual(at('9:16','exact 1080p',32),[size(1080,1920),size(1088,1920)]);
 assert.deepEqual(at('16:9','exact 1440p',32),[size(2560,1440),size(2560,1440)]);
 assert.deepEqual(at('16:9','exact 4K',32),[size(3840,2160),size(3840,2176)]);
 assert.deepEqual(at('1:1','exact',32,size(1000,601)),[size(1000,602),size(1024,608)]);
 assert.deepEqual(at('auto','exact 1080p',32,square,size(1920,1088)),[size(1920,1080),size(1920,1088)],'a rendered source means its own ratio');
 assert.equal(exactTarget('16:9','1080p',wide,square),undefined);
 for(const resolution of exactResolutions)for(const aspect of aspects.filter(a=>a!=='auto'&&a!=='custom'))for(const grid of [8,16,32,64]){
  const [saved,canvas]=at(aspect,resolution,grid);
  assert.ok(saved!.width%2===0&&saved!.height%2===0&&canvas!.width%grid===0&&canvas!.height%grid===0,`${aspect} ${resolution}`);
  assert.ok(canvas!.width-saved!.width>=0&&canvas!.width-saved!.width<grid&&canvas!.height-saved!.height>=0&&canvas!.height-saved!.height<grid,`${aspect} ${resolution}`);
 }
});
test('Later stages keep the exact size',()=>{
 // The same cases are in exact_size.rs and test_h3_stream_video.py.
 for(const [exact,canvas,actual,wanted] of [
  [[1920,1080],[1920,1088],[1920,1088],[1920,1080]],[[1920,1080],[1920,1088],[3840,2176],[3840,2160]],[[1920,1080],[1920,1088],[2880,1632],[2880,1620]],
  [[1280,720],[1280,736],[1920,1088],[1920,1080]],[[1280,720],[1280,736],[3840,2176],[3840,2160]],[[1080,1920],[1088,1920],[1088,1920],[1080,1920]],
  [[1890,1080],[1904,1088],[1904,1088],[1890,1080]],[[1000,600],[1024,608],[1536,912],[1500,900]]]){
  const size=([width,height]:number[])=>({width,height});
  assert.deepEqual(savedSize(size(exact),size(canvas),size(actual)),size(wanted));
 }
 assert.deepEqual(savedSize(undefined,square,wide),wide);
});
