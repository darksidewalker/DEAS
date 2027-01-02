/** The aspect choices in menu order: Auto, square, then pairs from nearly square to wide (landscape first), Custom last. */
export const aspects=['auto','1:1','5:4','4:5','9:7','7:9','4:3','3:4','3:2','2:3','5:3','3:5','7:4','4:7','16:9','9:16','2:1','1:2','21:9','9:21','32:9','9:32','custom'] as const;
export const resolutions:Record<string,number>={
 '144p':.0352,'240p':.0977,'360p':.22,'480p':.391,'540p':.494,'576p':.5625,'720p':.879,'900p':1.373,'1024p':1,'1080p':1.978,'1152p':2.25,'1440p':3.516,'2160p':7.91,'2K':3.906,'4K':7.91,
 ...Object.fromEntries([.26,.36,.52,.65,.83,1,1.05,1.2,1.35,1.55,1.65,1.75,2.1,3.3,4.75,6.5,8.3].map(n=>[`${n.toFixed(2)} MP`,n])),
};
/** Saved lines (the shorter edge) of the exact sizes. The model renders the next larger canvas on its grid and the savers write its middle. */
const exactLines:Record<string,number>={'exact 720p':720,'exact 1080p':1080,'exact 1440p':1440,'exact 4K':2160};
/** `exact` = the typed width × height, exactly. */
export const exactResolutions:readonly string[]=[...Object.keys(exactLines),'exact'];
/** The choices that do not follow the family's native size, a typed size or typed megapixels. */
export const namedResolutions:readonly string[]=[...Object.keys(resolutions),...Object.keys(exactLines)];
export const scalingModes=['off','auto','target','fit','crop','pad'] as const;
export type ScalingMode=typeof scalingModes[number];
export type Size={width:number;height:number};
export type InputResize=Size&{crop:'disabled'|'center';pad?:{left:number;right:number;top:number;bottom:number}};
const snap=(n:number,grid:number)=>Math.max(grid,Math.round(n/grid)*grid);
/** SwarmUI reference sizes at a 512 side (params.js `aspectRatios`, mirrored by T2IParamInput.GetImageWidth): scaled by the model side they give the SDXL training buckets (3:2 → 1216×832, not the area-exact 1280×832). Other ratios use the exact area. */
const swarmRefs:Record<string,Size>={'1:1':{width:512,height:512},'4:3':{width:576,height:448},'3:2':{width:608,height:416},'16:9':{width:672,height:384},'21:9':{width:768,height:320}};
for(const [k,{width,height}] of Object.entries(swarmRefs))swarmRefs[k.split(':').reverse().join(':')]={width:height,height:width};
/** The aspect choice naming this exact canvas: a preset when the reduced ratio is one, else custom (inputs cap at 100). */
export function aspectOf(width:number,height:number):{aspect:(typeof aspects)[number];custom?:Size}{
 const gcd=(a:number,b:number):number=>b?gcd(b,a%b):a;
 const g=gcd(width,height),w=width/g,h=height/g,preset=aspects.find(a=>a===`${w}:${h}`);
 if(preset)return {aspect:preset};
 const k=Math.max(w,h)>100?100/Math.max(w,h):1,round=(n:number)=>Math.max(1,Math.round(n*k*10)/10);
 return {aspect:'custom',custom:{width:round(w),height:round(h)}};
}
const even=(n:number)=>Math.max(16,Math.round(n/2)*2);
/** The size an exact resolution choice saves; undefined for the other choices. */
export function exactTarget(aspect:string,resolution:string,customAspect:Size,fixed:Size,source?:Size):Size|undefined{
 if(resolution==='exact')return {width:even(fixed.width),height:even(fixed.height)};
 const lines=exactLines[resolution];
 if(!lines)return undefined;
 const own=aspect==='auto'?source:aspect==='custom'?customAspect:undefined;
 let r=own?own.width/own.height:aspect.includes(':')?Number(aspect.split(':')[0])/Number(aspect.split(':')[1]):1;
 if(!Number.isFinite(r)||r<=0)return undefined;
 // A source of a rendered size (1920×1088) means the ratio it was rendered for.
 if(aspect==='auto'){
  const off=(p:number)=>Math.abs(p/r-1),near=aspects.map(a=>Number(a.split(':')[0])/Number(a.split(':')[1])).filter(Number.isFinite).sort((a,b)=>off(a)-off(b))[0];
  if(off(near)<=.01)r=near;
 }
 return r>=1?{width:even(lines*r),height:lines}:{width:lines,height:even(lines/r)};
}
/** The saved size of a stage's picture: mirrors `exact_size.rs` and `exact_size` in h3_stream_video.py. */
export function savedSize(exact:Size|undefined,canvas:Size,actual:Size=canvas):Size{
 if(!exact)return actual;
 const {width:w,height:h}=actual;
 const [sw,sh]=w*canvas.height===h*canvas.width?[exact.width*w/canvas.width,exact.height*w/canvas.width]
  :w*exact.height<=h*exact.width?[w,w*exact.height/exact.width]:[h*exact.width/exact.height,h];
 const down=(n:number)=>Math.max(2,Math.floor(Math.floor(n)/2)*2);
 return {width:down(sw),height:down(sh)};
}
export function canvasSize(aspect:string,resolution:string,customAspect:Size,mp:number,fixed:Size,model:Size,source?:Size,grid=16):Size{
 if(resolution==='fixed')return fixed;
 const exact=exactTarget(aspect,resolution,customAspect,fixed,source??model);
 if(exact)return {width:Math.ceil(exact.width/grid)*grid,height:Math.ceil(exact.height/grid)*grid};
 const ratio=aspect==='auto'?(source??model):aspect==='custom'?customAspect:(()=>{const [width,height]=aspect.split(':').map(Number);return {width,height};})();
 const r=ratio.width/ratio.height;
 if(!Number.isFinite(r)||r<=0)return {width:0,height:0};
 const pixels=resolution==='model'?model.width*model.height:(resolution==='custom'?mp:resolutions[resolution])*1024*1024;
 if(!Number.isFinite(pixels)||pixels<=0)return {width:0,height:0};
 const side=Math.sqrt(pixels)/512,ref=swarmRefs[aspect]??{width:512*Math.sqrt(r),height:512/Math.sqrt(r)};
 return {width:snap(ref.width*side,grid),height:snap(ref.height*side,grid)};
}
// The generic canvas wall, mirrored from the native law (`jobs::CANVAS_MIN` = one
// latent-grid cell, 8; `%8`, the 8192 edge and the 16.7M product). The family's own grid
// (`family.multiple` in the family plugin) is a SEPARATE, stricter law — the Workbench
// applies it as `requiredCanvasGrid`, and `jobs::family_grid_refusal`/the Agent API door
// refuse off-grid edges naming the family grid. The floor used to be 64, which was one
// family's grid mistaken for a universal law.
export const validCanvas=({width,height}:Size)=>[width,height].every(n=>Number.isInteger(n)&&n>=8&&n<=8192&&n%8===0)&&width*height<=16_777_216;
/** A picture Inpaint can work on: any size within the limits, on a grid or not. */
export const validSource=({width,height}:Size)=>[width,height].every(n=>Number.isInteger(n)&&n>=8&&n<=8192)&&width*height<=16_777_216;
/** The canvas a whole picture is inpainted at: the next size on the model's grid, or the one below where that would pass the limits. */
export function inpaintCanvas(source:Size,grid:number):Size{
 const to=(round:(n:number)=>number)=>({width:Math.max(grid,round(source.width/grid)*grid),height:Math.max(grid,round(source.height/grid)*grid)});
 const above=to(Math.ceil);
 return validCanvas(above)?above:to(Math.floor);
}
/**
 * An unscaled edit of a picture that is not on the model's grid: the canvas it is padded to, when the picture can be saved at its own size
 * (`exact_size.rs` pads the same rim the savers cut off). Undefined = on the grid already, an odd edge, or beyond the limits.
 */
export function paddedCanvas(source:Size,grid:number):Size|undefined{
 const to=(n:number)=>Math.ceil(n/grid)*grid,canvas={width:to(source.width),height:to(source.height)};
 const even=[source.width,source.height].every(n=>n>=16&&n%2===0);
 return even&&validCanvas(canvas)&&(canvas.width!==source.width||canvas.height!==source.height)?canvas:undefined;
}
/** Fit can produce a smaller canvas; crop/pad fill it. Auto only downsizes inputs over the 2048px short-edge cap. Sizes snap down to the model grid. */
export function scaleInput(mode:ScalingMode,source:Size,target:Size,grid=16):{size:Size;resize?:InputResize}{
 const down=(n:number)=>Math.max(grid,Math.floor(n/grid)*grid);
 if(mode==='off')return {size:{width:down(source.width),height:down(source.height)}};
 let width=target.width,height=target.height;
 if(mode==='auto'){
  const scale=Math.min(1,2048/Math.min(source.width,source.height));
  if(scale===1)return scaleInput('off',source,target,grid);
  // The auto-downscale floor is one cell of the model's grid (PLAN D-15), not a hardcoded
  // 64: `down` already snaps to the grid, and 64 was one family's grid again.
  width=Math.max(grid,down(source.width*scale));height=Math.max(grid,down(source.height*scale));
 }else if(mode==='fit'||mode==='pad'){
  const scale=Math.min(width/source.width,height/source.height);
  width=Math.min(target.width,down(source.width*scale));height=Math.min(target.height,down(source.height*scale));
 }
 const resize:InputResize={width,height,crop:mode==='crop'?'center':'disabled'};
 if(mode==='pad'){
  const dx=target.width-width,dy=target.height-height;
  const left=Math.floor(dx/16)*8,top=Math.floor(dy/16)*8;
  resize.pad={left,right:dx-left,top,bottom:dy-top};return {size:target,resize};
 }
 return {size:{width,height},resize};
}
