import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { invoke, isTauri } from '@tauri-apps/api/core';
import { I18nProvider } from '../../i18n/I18nProvider';
import { TveQueue } from './TveQueue';
import { takePendingRelease, type MediaItem } from '../../lib/media';
import { checkRecipePrerequisites } from '../../lib/recipePrerequisites';
vi.mock('@tauri-apps/api/core',()=>({invoke:vi.fn(),isTauri:vi.fn(()=>true),convertFileSrc:(p:string)=>`asset://localhost/${p}`}));
vi.mock('../../lib/recipePrerequisites', () => ({ checkRecipePrerequisites: vi.fn() }));

const video=(path:string):MediaItem=>({name:path.split('/').at(-1)!,path,src:`asset://${path}`,media:'video'});
const info=(path:string,seconds:number,hasAudio=true)=>({path,name:path.split('/').at(-1),seconds,width:1216,height:704,fpsNumerator:24,fpsDenominator:1,hasAudio,videoCodec:'h264',pixelFormat:'yuv420p',audioCodec:hasAudio?'aac':null,sampleRate:hasAudio?48000:null,channels:hasAudio?2:null});
const SECONDS:Record<string,[number,boolean]>={'/out/a.mp4':[8,true],'/out/b.mp4':[5,false],'/out/c.mp4':[3,true]};
let status:Record<string,unknown>|null=null;
beforeEach(()=>{
 localStorage.clear();localStorage.setItem('deas.locale.v1','en');vi.mocked(isTauri).mockReturnValue(true);status=null;
 vi.mocked(checkRecipePrerequisites).mockResolvedValue({ baseUrl: 'http://127.0.0.1:7801/', recipeId: 'checkpoint-text-to-image-diagnostic', version: 1, allowlist: { nodes: ['RelayVSRConditioning', 'VSRDecode', 'DaSiWa_RTX_UpscalerRefiner', 'DaSiWa_RTX_FrameGeneration', 'FrameInterpolate', 'DaSiWa_SeamlessLoop', 'DaSiWa_RelayVSRMemorySaver'], checkpoints: [], samplers: [], schedulers: [] }, missingNodes: [], generationReady: false });
 vi.mocked(invoke).mockImplementation(async(command,args)=>{
  const a=args as Record<string,any>;
  if(command==='native_tve_finish_inspect')return (a.paths as string[]).map(p=>{if(!SECONDS[p])throw 'TVE_FINISH_CLIP';return info(p,...SECONDS[p]);});
  if(command==='native_tve_finish_plan'){const r=a.request;const trimmed=r.clips.some((c:any)=>c.start>0||c.end<SECONDS[c.path][0]);return {mode:r.watermark||trimmed?'encode':'copy',reason:r.watermark?'watermark':trimmed?'trim':null,seconds:r.clips.reduce((n:number,c:any)=>n+c.end-c.start,0),width:1216,height:704};}
  if(command==='native_tve_finish_pick_watermark')return '/logos/mark.png';
  if(command==='native_tve_finish_preview')return '/cache/tve-finish/preview-1.png';
  if(command==='native_tve_finish_start'){status={id:'job-1',state:'running',progress:0.25,mode:'encode',seconds:10,path:null,error:null};return status;}
  if(command==='native_tve_finish_status')return status;
  if(command==='native_tve_finish_cancel'){status={...status!,state:'cancelled'};return true;}
  if(command==='native_media_reference_thumbnail')return '/cache/t.png';
  return null;
 });
});
afterEach(()=>{cleanup();vi.resetAllMocks();vi.useRealTimers();});
const calls=(command:string)=>vi.mocked(invoke).mock.calls.filter(([c])=>c===command).map(([,a])=>a);
const mount=(items:MediaItem[]=[],picked:MediaItem|null=null)=>render(<I18nProvider><TveQueue picked={picked} {...(items.length?{incoming:{items,n:1}}:{})}/></I18nProvider>);
const queueItems=()=>within(screen.getByRole('list',{name:'Processing queue'}));
const itemEl=(name:string)=>document.querySelector<HTMLElement>(`[data-tve-queue-item="${name}"]`)!;
const openItem=(name:string)=>{fireEvent.click(itemEl(name).querySelector('[data-tve-queue-summary]')!);};
const openTrim=async(name:string)=>{openItem(name);fireEvent.click(await screen.findByRole('checkbox',{name:'Trim'}));};
const exportRun=()=>document.querySelector<HTMLElement>('[data-tve-finish-run]')!;

it('builds the clip list from Media, trims, reorders, silences and asks for the verdict; nothing exports before Export…',async()=>{
 mount([video('/out/a.mp4'),video('/out/b.mp4'),{...video('/out/pic.png'),media:'image'}]);
 await waitFor(()=>expect(screen.getByText('Lossless join: the clips are copied as they are (13.00 s), nothing is re-encoded.')).toBeTruthy(),{timeout:2000});
 expect(calls('native_tve_finish_inspect')).toEqual([{paths:['/out/a.mp4']},{paths:['/out/b.mp4']}]);
 // The two videos sent together form one merge group, so there is a single export.
 expect((document.querySelector('[data-tve-queue-target]') as HTMLElement).textContent).toContain('group join 1 (2 videos)');
 // Trim the first clip.
 openItem('a.mp4');
 fireEvent.click(await screen.findByRole('checkbox',{name:'Trim'}));
 fireEvent.change(screen.getByRole('spinbutton',{name:'Start (s)'}),{target:{value:'1.5'}});
 fireEvent.change(screen.getByRole('spinbutton',{name:'End (s)'}),{target:{value:'6'}});
 // Silence it too.
 fireEvent.click(within(itemEl('a.mp4')).getByRole('checkbox',{name:'Sound'}));
 // A clip without sound cannot keep it.
 openItem('b.mp4');
 await waitFor(()=>expect(within(itemEl('b.mp4')).getByRole('checkbox',{name:'Sound'})).toHaveProperty('disabled',true));
 // Reorder: move a.mp4 down, so b.mp4 comes first.
 fireEvent.click(screen.getByRole('button',{name:'Move a.mp4 down'}));
 await waitFor(()=>expect(screen.getByText('Re-encode to 1216 × 704, 9.50 s, because a clip is trimmed.')).toBeTruthy(),{timeout:2000});
 await waitFor(()=>expect(calls('native_tve_finish_plan').at(-1)).toEqual({request:{clips:[{path:'/out/b.mp4',start:0,end:5,audio:false},{path:'/out/a.mp4',start:1.5,end:6,audio:false}],quality:'balanced'}}),{timeout:2000});
 expect(calls('native_tve_finish_start')).toEqual([]);
 fireEvent.click(screen.getByRole('button',{name:'Remove b.mp4'}));
 await waitFor(()=>expect(queueItems().getAllByRole('listitem')).toHaveLength(1));
});

it('an unreadable clip blocks export with a readable reason',async()=>{
 mount([video('/out/broken.mp4'),video('/out/a.mp4')]);
 expect((document.querySelector('[data-tve-queue-target]') as HTMLElement).textContent).toContain('group join 1 (2 videos)');
 openItem('broken.mp4');
 expect(await screen.findByText('This video cannot be read.')).toBeTruthy();
 await waitFor(()=>expect(exportRun()).toHaveProperty('disabled',true));
 expect(document.querySelector('[data-tve-finish-verdict]')).toBeNull();
 expect(calls('native_tve_finish_plan')).toEqual([]);
});

it('the watermark is off by default; a chosen PNG joins the request and the preview frame renders it',async()=>{
 mount([video('/out/c.mp4')]);
 const toggle=await screen.findByRole('checkbox',{name:'Watermark'});
 expect((toggle as HTMLInputElement).checked).toBe(false);
 // The watermark controls render only while the switch is on (density: an empty Finish stays compact).
 expect(screen.queryByRole('button',{name:'Choose PNG…'})).toBeNull();
 fireEvent.click(toggle);
 fireEvent.click(screen.getByRole('button',{name:'Choose PNG…'}));
 await waitFor(()=>expect((toggle as HTMLInputElement).checked).toBe(true));
 // Picking a PNG plans the (previously unplanned) video with the watermark in the request.
 await waitFor(()=>expect(calls('native_tve_finish_plan').at(-1)).toEqual({request:{clips:[{path:'/out/c.mp4',start:0,end:3,audio:true}],quality:'balanced',watermark:{path:'/logos/mark.png',position:'bottom-right',size:12,opacity:80,margin:3}}}),{timeout:2000});
 fireEvent.change(screen.getByRole('combobox',{name:'Position'}),{target:{value:'top-left'}});
 const watermark={path:'/logos/mark.png',position:'top-left',size:12,opacity:80,margin:3};
 await waitFor(()=>expect(calls('native_tve_finish_plan').at(-1)).toEqual({request:{clips:[{path:'/out/c.mp4',start:0,end:3,audio:true}],quality:'balanced',watermark}}),{timeout:2000});
 fireEvent.click(screen.getByRole('button',{name:'Preview frame'}));
 expect(await screen.findByRole('img',{name:'Preview of the finished frame'})).toHaveProperty('src','asset://localhost//cache/tve-finish/preview-1.png');
 expect(calls('native_tve_finish_preview')).toEqual([{request:{clips:[{path:'/out/c.mp4',start:0,end:3,audio:true}],quality:'balanced',watermark},index:0,at:0}]);
 expect(localStorage.getItem('deas.pref.tve.finish.watermark')).toBe('true');
});

it('Export… starts one job, polls its progress and Stop cancels exactly that job',async()=>{
 mount([video('/out/a.mp4')]);
 // A single incoming video is unplanned until it is trimmed, so plan it first.
 await openTrim('a.mp4');
 const run=screen.getByRole('button',{name:'Export…'});
 await waitFor(()=>expect(run).toHaveProperty('disabled',false));
 fireEvent.change(screen.getByRole('combobox',{name:'Quality'}),{target:{value:'high'}});
 await waitFor(()=>expect(calls('native_tve_finish_plan').at(-1)).toMatchObject({request:{quality:'high'}}));
 await waitFor(()=>expect(run).toHaveProperty('disabled',false));
 fireEvent.click(run);
 expect(await screen.findByText('Exporting… 25 %')).toBeTruthy();
 expect(calls('native_tve_finish_start')).toEqual([{request:{clips:[{path:'/out/a.mp4',start:0,end:8,audio:true}],quality:'high'},title:'Save finished video'}]);
 status={...status!,progress:0.6};
 await waitFor(()=>expect(screen.getByText('Exporting… 60 %')).toBeTruthy(),{timeout:2000});
 fireEvent.click(screen.getByRole('button',{name:'Stop'}));
 expect(calls('native_tve_finish_cancel')).toEqual([{id:'job-1'}]);
 await waitFor(()=>expect(screen.getByText('Export stopped; nothing was saved.')).toBeTruthy(),{timeout:2000});
});

it('a finished job shows where the file went; the picked TVE video can be added; a busy native job reports in words',async()=>{
 status={id:'job-0',state:'succeeded',progress:1,mode:'copy',seconds:8,path:'/films/finish-2.mp4',error:null};
 mount([],video('/out/c.mp4'));
 expect(await screen.findByText(/Saved \/films\/finish-2\.mp4/)).toBeTruthy();
 fireEvent.click(screen.getByRole('button',{name:'Add to queue'}));
 await waitFor(()=>expect(queueItems().getAllByRole('listitem')).toHaveLength(1));
 // Plan the added video so it has an export.
 await openTrim('c.mp4');
 const base=vi.mocked(invoke).getMockImplementation()!;
 vi.mocked(invoke).mockImplementation(async(c,a)=>{if(c==='native_tve_finish_start')throw 'TVE_FINISH_BUSY';return base(c,a);});
 const run=screen.getByRole('button',{name:'Export…'});
 await waitFor(()=>expect(run).toHaveProperty('disabled',false));
 await act(async()=>{fireEvent.click(run);});
 expect(await screen.findByText('Another Finish export is still running.')).toBeTruthy();
});

it('Set start/end here cut on the frame on screen (half-frame rule, ms precision) in the web player',async()=>{
 // nativeVideo() is isTauri() && /Linux/ on the UA: force the web < video> path on any host.
 const agent=vi.spyOn(navigator,'userAgent','get').mockReturnValue('Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Safari/537.36');
 try{
  mount([video('/out/a.mp4')]);
  await openTrim('a.mp4');
  const player=await waitFor(()=>{
   const el=document.querySelector<HTMLVideoElement>('[data-tve-finish-player] video');
   expect(el).toBeTruthy();
   return el!;
  });
  expect(document.querySelector('[data-tve-finish-set-start]')).toBeTruthy();
  expect(document.querySelector('[data-tve-finish-set-end]')).toBeTruthy();
  // 2.5 s at 24 fps shows frame 60; the cut keeps it half a frame from each boundary: start (60-0.5)/24 = 2.479.
  player.currentTime=2.5;
  fireEvent.timeUpdate(player);
  fireEvent.click(screen.getByRole('button',{name:'Start here'}));
  await waitFor(()=>expect((screen.getByRole('spinbutton',{name:'Start (s)'}) as HTMLInputElement).value).toBe('2.479'));
  // 4 s shows frame 96: end (96+0.5)/24 = 4.021.
  player.currentTime=4;
  fireEvent.timeUpdate(player);
  fireEvent.click(screen.getByRole('button',{name:'End here'}));
  await waitFor(()=>expect((screen.getByRole('spinbutton',{name:'End (s)'}) as HTMLInputElement).value).toBe('4.021'));
  // The plan request follows the new cut points.
  await waitFor(()=>expect(calls('native_tve_finish_plan').at(-1)).toMatchObject({request:{clips:[{path:'/out/a.mp4',start:2.479,end:4.021}]}}),{timeout:2000});
 }finally{agent.mockRestore();}
});

it('a finished export offers Record release, which hands the file to Library → Media',async()=>{
 status={id:'job-0',state:'succeeded',progress:1,mode:'copy',seconds:8,path:'/films/finish-2.mp4',error:null};
 mount([],video('/out/c.mp4'));
 expect(await screen.findByText(/Saved \/films\/finish-2\.mp4/)).toBeTruthy();
 const heard=vi.fn();const listen=(e:Event)=>heard((e as CustomEvent).detail);
 window.addEventListener('deas:open-release',listen);
 try{
  fireEvent.click(screen.getByRole('button',{name:'Record release'}));
  expect(heard).toHaveBeenCalledTimes(1);
  expect(heard).toHaveBeenCalledWith('/films/finish-2.mp4');
  expect(takePendingRelease()).toBe('/films/finish-2.mp4');
  expect(takePendingRelease()).toBeNull();
 }finally{window.removeEventListener('deas:open-release',listen);}
});
