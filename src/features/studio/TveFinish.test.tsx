import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { invoke, isTauri } from '@tauri-apps/api/core';
import { I18nProvider } from '../../i18n/I18nProvider';
import { TveFinish } from './TveFinish';
import { takePendingRelease, type MediaItem } from '../../lib/media';
vi.mock('@tauri-apps/api/core',()=>({invoke:vi.fn(),isTauri:vi.fn(()=>true),convertFileSrc:(p:string)=>`asset://localhost/${p}`}));

const video=(path:string):MediaItem=>({name:path.split('/').at(-1)!,path,src:`asset://${path}`,media:'video'});
const info=(path:string,seconds:number,hasAudio=true)=>({path,name:path.split('/').at(-1),seconds,width:1216,height:704,fpsNumerator:24,fpsDenominator:1,hasAudio,videoCodec:'h264',pixelFormat:'yuv420p',audioCodec:hasAudio?'aac':null,sampleRate:hasAudio?48000:null,channels:hasAudio?2:null});
const SECONDS:Record<string,[number,boolean]>={'/out/a.mp4':[8,true],'/out/b.mp4':[5,false],'/out/c.mp4':[3,true]};
let status:Record<string,unknown>|null=null;
beforeEach(()=>{
 localStorage.clear();localStorage.setItem('deas.locale.v1','en');vi.mocked(isTauri).mockReturnValue(true);status=null;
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
const mount=(items:MediaItem[]=[],picked:MediaItem|null=null)=>render(<I18nProvider><TveFinish picked={picked} incoming={items.length?{items,n:1}:undefined}/></I18nProvider>);
const clips=()=>within(screen.getByRole('list',{name:'Clips'}));

it('builds the clip list from Media, trims, reorders, silences and asks for the verdict; nothing exports before Export…',async()=>{
 mount([video('/out/a.mp4'),video('/out/b.mp4'),{...video('/out/pic.png'),media:'image'}]);
 await waitFor(()=>expect(clips().getAllByRole('spinbutton',{name:'End (s)'})).toHaveLength(2));
 expect(calls('native_tve_finish_inspect')).toEqual([{paths:['/out/a.mp4']},{paths:['/out/b.mp4']}]);
 await waitFor(()=>expect(screen.getByText('Lossless join: the clips are copied as they are (13.00 s), nothing is re-encoded.')).toBeTruthy());
 // A clip without sound cannot keep it.
 const sound=clips().getAllByRole('checkbox',{name:'Sound'});
 expect((sound[1] as HTMLInputElement).disabled).toBe(true);
 fireEvent.change(clips().getAllByRole('spinbutton',{name:'Start (s)'})[0],{target:{value:'1.5'}});
 fireEvent.change(clips().getAllByRole('spinbutton',{name:'End (s)'})[0],{target:{value:'6'}});
 fireEvent.click(sound[0]);
 fireEvent.click(clips().getByRole('button',{name:'Move b.mp4 up'}));
 await waitFor(()=>expect(screen.getByText('Re-encode to 1216 × 704, 9.50 s, because a clip is trimmed.')).toBeTruthy());
 expect(calls('native_tve_finish_plan').at(-1)).toEqual({request:{clips:[{path:'/out/b.mp4',start:0,end:5,audio:false},{path:'/out/a.mp4',start:1.5,end:6,audio:false}],quality:'balanced'}});
 fireEvent.click(clips().getByRole('button',{name:'Remove b.mp4'}));
 await waitFor(()=>expect(clips().getAllByRole('listitem')).toHaveLength(1));
 expect(calls('native_tve_finish_start')).toEqual([]);
});

it('an unreadable clip blocks export with a readable reason',async()=>{
 mount([video('/out/broken.mp4')]);
 expect(await screen.findByText('Cannot use this clip: This file cannot be read as a video clip (MP4, MOV, MKV, WebM or M4V, up to one hour).')).toBeTruthy();
 expect(screen.getByRole('button',{name:'Export…'})).toHaveProperty('disabled',true);
});

it('the watermark is off by default; a chosen PNG joins the request and the preview frame renders it',async()=>{
 mount([video('/out/c.mp4')]);
 const toggle=await screen.findByRole('checkbox',{name:'Watermark'});
 expect((toggle as HTMLInputElement).checked).toBe(false);
 await waitFor(()=>expect(calls('native_tve_finish_plan')).toHaveLength(1));
 expect(calls('native_tve_finish_plan')[0]).toEqual({request:{clips:[{path:'/out/c.mp4',start:0,end:3,audio:true}],quality:'balanced'}});
 // The watermark controls render only while the switch is on (density: an empty Finish stays compact).
 expect(screen.queryByRole('button',{name:'Choose PNG…'})).toBeNull();
 fireEvent.click(toggle);
 fireEvent.click(screen.getByRole('button',{name:'Choose PNG…'}));
 await waitFor(()=>expect((toggle as HTMLInputElement).checked).toBe(true));
 fireEvent.change(screen.getByRole('combobox',{name:'Position'}),{target:{value:'top-left'}});
 const watermark={path:'/logos/mark.png',position:'top-left',size:12,opacity:80,margin:3};
 await waitFor(()=>expect(calls('native_tve_finish_plan').at(-1)).toEqual({request:{clips:[{path:'/out/c.mp4',start:0,end:3,audio:true}],quality:'balanced',watermark}}));
 fireEvent.click(screen.getByRole('button',{name:'Preview frame'}));
 expect(await screen.findByRole('img',{name:'Preview of the finished frame'})).toHaveProperty('src','asset://localhost//cache/tve-finish/preview-1.png');
 expect(calls('native_tve_finish_preview')).toEqual([{request:{clips:[{path:'/out/c.mp4',start:0,end:3,audio:true}],quality:'balanced',watermark},index:0,at:0}]);
 expect(localStorage.getItem('deas.pref.tve.finish.watermark')).toBe('true');
});

it('Export… starts one job, polls its progress and Stop cancels exactly that job',async()=>{
 mount([video('/out/a.mp4')]);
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
 fireEvent.click(screen.getByRole('button',{name:'Add picked video'}));
 await waitFor(()=>expect(clips().getAllByRole('listitem')).toHaveLength(1));
 const base=vi.mocked(invoke).getMockImplementation()!;
 vi.mocked(invoke).mockImplementation(async(c,a)=>{if(c==='native_tve_finish_start')throw 'TVE_FINISH_BUSY';return base(c,a);});
 const run=screen.getByRole('button',{name:'Export…'});
 await waitFor(()=>expect(run).toHaveProperty('disabled',false));
 await act(async()=>{fireEvent.click(run);});
 expect(await screen.findByText('Another Finish export is still running.')).toBeTruthy();
});

it('Set start/end here cut on the frame on screen (half-frame rule, ms precision) in the web player',async()=>{
 // nativeVideo() is isTauri() && /Linux/ on the UA: force the web <video> path on any host.
 const agent=vi.spyOn(navigator,'userAgent','get').mockReturnValue('Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Safari/537.36');
 try{
  mount([video('/out/a.mp4')]);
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
  await waitFor(()=>expect((clips().getAllByRole('spinbutton',{name:'Start (s)'})[0] as HTMLInputElement).value).toBe('2.479'));
  // 4 s shows frame 96: end (96+0.5)/24 = 4.021.
  player.currentTime=4;
  fireEvent.timeUpdate(player);
  fireEvent.click(screen.getByRole('button',{name:'End here'}));
  await waitFor(()=>expect((clips().getAllByRole('spinbutton',{name:'End (s)'})[0] as HTMLInputElement).value).toBe('4.021'));
  // The plan request follows the new cut points.
  await waitFor(()=>expect(calls('native_tve_finish_plan').at(-1)).toMatchObject({request:{clips:[{path:'/out/a.mp4',start:2.479,end:4.021}]}}));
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
