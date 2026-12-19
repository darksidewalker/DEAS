import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { invoke, isTauri } from '@tauri-apps/api/core';
import { I18nProvider } from '../../i18n/I18nProvider';
import { createRef } from 'react';
import { NativeVideo, nativeVideo, type NativeVideoControl } from './NativeVideo';
vi.mock('@tauri-apps/api/core',()=>({invoke:vi.fn(),isTauri:vi.fn(()=>true)}));
const state={position:1,duration:5,width:768,height:992,paused:true,muted:false,volume:100};
beforeEach(()=>{
 localStorage.setItem('deas.locale.v1','en');
 vi.mocked(invoke).mockImplementation(async(cmd,args)=>cmd==='native_video_update'&&(args as {action:{kind:string}}).action.kind==='status'?state:undefined);
});
afterEach(()=>{cleanup();vi.restoreAllMocks();vi.clearAllMocks();});
const view=(path='/clip.webm',active=true)=><I18nProvider><NativeVideo source={{path}} label="Clip" active={active}/></I18nProvider>;
test('localized accessible typed controls and cleanup',async()=>{
 const ui=render(view());
 await waitFor(()=>expect(screen.getByRole('slider',{name:'Seek video'}).getAttribute('max')).toBe('5'));
 fireEvent.click(screen.getByRole('button',{name:'Play'}));
 // Clicking the picture toggles like the Play button.
 fireEvent.click(ui.container.querySelector('.native-video-surface')!);
 expect(vi.mocked(invoke).mock.calls.filter(([c,a])=>c==='native_video_update'&&(a as {action:{kind:string}}).action.kind==='pause')).toHaveLength(2);
 fireEvent.change(screen.getByRole('slider',{name:'Seek video'}),{target:{value:'2'}});
 fireEvent.click(screen.getByRole('button',{name:'Mute'}));
 fireEvent.change(screen.getByRole('slider',{name:'Video volume'}),{target:{value:'25'}});
 const actions=vi.mocked(invoke).mock.calls.filter(([c])=>c==='native_video_update').map(([,a])=>(a as {action:object}).action);
 expect(actions).toContainEqual({kind:'pause',paused:false});expect(actions).toContainEqual({kind:'seek',seconds:2});
 expect(actions).toContainEqual({kind:'mute',muted:true});expect(actions).toContainEqual({kind:'volume',volume:25});
 ui.unmount();expect(invoke).toHaveBeenCalledWith('native_video_update',expect.objectContaining({action:{kind:'close'}}));
});
test('timeline and volume fill follow native status, including both endpoints',async()=>{
 let current={...state,position:65,duration:125,volume:25};
 vi.mocked(invoke).mockImplementation(async(cmd,args)=>cmd==='native_video_update'&&(args as {action:{kind:string}}).action.kind==='status'?current:undefined);
 const ui=render(view());
 const seek=screen.getByRole('slider',{name:'Seek video'}),volume=screen.getByRole('slider',{name:'Video volume'});
 await waitFor(()=>expect(screen.getByText('1:05 / 2:05')).toBeTruthy());
 expect((seek as HTMLElement).style.getPropertyValue('--progress')).toBe(`${65/125*100}%`);
 expect((volume as HTMLElement).style.getPropertyValue('--progress')).toBe('25%');
 expect(screen.getByText('25%')).toBeTruthy();
 expect(seek.getAttribute('aria-valuetext')).toBe('1:05 / 2:05');
 for(const end of [0,100]){
  current={...current,position:125*end/100,volume:end};
  await act(async()=>{window.dispatchEvent(new Event('resize'));});
  await waitFor(()=>expect((seek as HTMLElement).style.getPropertyValue('--progress')).toBe(`${end}%`));
  expect((volume as HTMLElement).style.getPropertyValue('--progress')).toBe(`${end}%`);
  expect(screen.getByText(`${end}%`)).toBeTruthy();
 }
 current={...current,position:0,duration:0};
 await act(async()=>{window.dispatchEvent(new Event('resize'));});
 await waitFor(()=>expect(screen.getByText('0:00 / 0:00')).toBeTruthy());
 expect((seek as HTMLInputElement).disabled).toBe(true);
 expect((seek as HTMLElement).style.getPropertyValue('--progress')).toBe('0%');
 ui.unmount();
});
test('late open completion closes only its old UUID after replacement',async()=>{
 let finish!:()=>void;
 vi.mocked(invoke).mockImplementation(async(cmd,args)=>{
  if(cmd==='native_video_open'&&(args as {source:{path:string}}).source.path==='/old.webm')await new Promise<void>(r=>{finish=r;});
  if(cmd==='native_video_update'&&(args as {action:{kind:string}}).action.kind==='status')return state;
 });
 const ui=render(view('/old.webm'));const old=(vi.mocked(invoke).mock.calls[0][1] as {id:string}).id;
 ui.rerender(view('/new.webm'));
 await waitFor(()=>expect(screen.getByRole('slider',{name:'Seek video'}).getAttribute('max')).toBe('5'));
 await act(async()=>finish());
 expect(invoke).toHaveBeenCalledWith('native_video_update',{id:old,action:{kind:'close'}});
 expect(vi.mocked(invoke).mock.calls.filter(([c])=>c==='native_video_open')).toHaveLength(2);
});
test('optional status and transport refs expose native actions and clean up',async()=>{
 const onStatus=vi.fn(),controlRef=createRef<NativeVideoControl>();
 const ui=render(<I18nProvider><NativeVideo source={{path:'/clip.webm'}} label="Clip" onStatus={onStatus} controlRef={controlRef}/></I18nProvider>);
 await waitFor(()=>expect(onStatus).toHaveBeenCalledWith(state));
 act(()=>{controlRef.current!.seek(2);controlRef.current!.setRate(3);controlRef.current!.pause();controlRef.current!.play();controlRef.current!.playCrop(1,3);});
 for(const action of [{kind:'seek',seconds:2},{kind:'rate',rate:3},{kind:'pause',paused:true},{kind:'pause',paused:false},{kind:'crop',start:1,end:3}])expect(invoke).toHaveBeenCalledWith('native_video_update',expect.objectContaining({action}));
 ui.unmount();expect(controlRef.current).toBeNull();
});
test('control failures are reported through status without losing the visible error',async()=>{
 const onStatus=vi.fn(),controlRef=createRef<NativeVideoControl>();
 render(<I18nProvider><NativeVideo source={{path:'/clip.webm'}} label="Clip" onStatus={onStatus} controlRef={controlRef}/></I18nProvider>);
 await waitFor(()=>expect(onStatus).toHaveBeenCalledWith(state));
 vi.mocked(invoke).mockRejectedValueOnce('crop failed');
 act(()=>controlRef.current!.playCrop(1,3));
 expect(await screen.findByRole('alert')).toHaveProperty('textContent','Video playback unavailable. crop failed');
 await waitFor(()=>expect(onStatus).toHaveBeenCalledWith({...state,error:'crop failed'}));
});
test('an optional resume seeks the reopened preview once at the remembered position',async()=>{
 const ui=render(<I18nProvider><NativeVideo source={{previewJobId:'job',previewRevision:1}} label="Preview" autoPlay resume={12}/></I18nProvider>);
 await waitFor(()=>expect(screen.getByRole('slider',{name:'Seek video'}).getAttribute('max')).toBe('5'));
 const seeks=vi.mocked(invoke).mock.calls.filter(([c,a])=>c==='native_video_update'&&(a as {action:{kind:string}}).action.kind==='seek').map(([,a])=>(a as {action:{seconds:number}}).action.seconds);
 expect(seeks).toEqual([12]);
 ui.rerender(<I18nProvider><NativeVideo source={{previewJobId:'job',previewRevision:2}} label="Preview" autoPlay resume={12}/></I18nProvider>);
 await waitFor(()=>expect(vi.mocked(invoke).mock.calls.filter(([c])=>c==='native_video_open')).toHaveLength(2));
 const resumed=vi.mocked(invoke).mock.calls.filter(([c,a])=>c==='native_video_update'&&(a as {action:{kind:string}}).action.kind==='seek').map(([,a])=>(a as {action:{seconds:number}}).action.seconds);
 expect(resumed).toEqual([12,12]);
});
test('forced mute cannot be overridden and audio-only keeps visible transport bounds',async()=>{
 const onStatus=vi.fn();
 vi.spyOn(HTMLElement.prototype,'getBoundingClientRect').mockReturnValue({left:10,top:10,right:210,bottom:50,width:200,height:40,x:10,y:10,toJSON:()=>({})});
 Object.defineProperty(document,'elementFromPoint',{configurable:true,value:vi.fn(()=>screen.getByRole('slider',{name:'Seek video'}))});
 const ui=render(<I18nProvider><NativeVideo source={{path:'/clip.webm'}} label="Clip" muted audioOnly onStatus={onStatus}/></I18nProvider>);
 await waitFor(()=>expect(onStatus).toHaveBeenCalledWith({...state,muted:true}));
 expect((screen.getByRole('button',{name:'Unmute'}) as HTMLButtonElement).disabled).toBe(true);
 expect(invoke).toHaveBeenCalledWith('native_video_open',expect.objectContaining({muted:true}));
 expect(document.querySelector<HTMLElement>('.native-video-surface')!.style.display).toBe('none');
 expect(invoke).toHaveBeenCalledWith('native_video_update',expect.objectContaining({action:expect.objectContaining({kind:'bounds',visible:true,audioOnly:true})}));
 expect(onStatus).toHaveBeenCalledWith(expect.objectContaining({muted:true}));
 fireEvent.click(screen.getByRole('button',{name:'Unmute'}));
 expect(invoke).not.toHaveBeenCalledWith('native_video_update',expect.objectContaining({action:{kind:'mute',muted:false}}));
 ui.rerender(<I18nProvider><NativeVideo source={{path:'/clip.webm'}} label="Clip" muted={false} audioOnly/></I18nProvider>);
 await waitFor(()=>expect(invoke).toHaveBeenCalledWith('native_video_update',expect.objectContaining({action:{kind:'mute',muted:false}})));
 expect(vi.mocked(invoke).mock.calls.filter(([cmd])=>cmd==='native_video_open')).toHaveLength(1);
});
test('own modal is allowed while background or occluded native surfaces stay hidden',async()=>{
 vi.spyOn(HTMLElement.prototype,'getBoundingClientRect').mockReturnValue({left:10,top:10,right:210,bottom:110,width:200,height:100,x:10,y:10,toJSON:()=>({})});
 const hit=vi.fn(()=>document.querySelector('.native-video-surface'));
 Object.defineProperty(document,'elementFromPoint',{configurable:true,value:hit});
 const ui=render(<I18nProvider><div role="dialog" aria-modal="true"><NativeVideo source={{path:'/clip.webm'}} label="Clip"/></div></I18nProvider>);
 const bounds=(visible:boolean)=>expect(invoke).toHaveBeenCalledWith('native_video_update',expect.objectContaining({action:expect.objectContaining({kind:'bounds',visible})}));
 await waitFor(()=>bounds(true));
 vi.mocked(invoke).mockClear();
 const covering=document.createElement('dialog');covering.open=true;document.body.append(covering);
 await waitFor(()=>bounds(false));
 covering.remove();await waitFor(()=>bounds(true));
 vi.mocked(invoke).mockClear();hit.mockReturnValue(document.body);
 await act(async()=>{window.dispatchEvent(new Event('resize'));});await waitFor(()=>bounds(false));
 ui.unmount();
});
test('a floating non-modal panel over only an edge of the surface hides it until it moves away',async()=>{
 const surfaceRect={left:10,top:10,right:210,bottom:110,width:200,height:100,x:10,y:10,toJSON:()=>({})};
 const panel=document.createElement('div');panel.setAttribute('role','dialog');document.body.append(panel);
 let panelRect={...surfaceRect,left:190,right:400,width:210}; // covers the right edge, misses every probe point
 vi.spyOn(HTMLElement.prototype,'getBoundingClientRect').mockImplementation(function(this:HTMLElement){return (this===panel?panelRect:surfaceRect) as DOMRect;});
 Object.defineProperty(document,'elementFromPoint',{configurable:true,value:vi.fn(()=>document.querySelector('.native-video-surface'))});
 const ui=render(view());
 const bounds=(visible:boolean)=>expect(invoke).toHaveBeenCalledWith('native_video_update',expect.objectContaining({action:expect.objectContaining({kind:'bounds',visible})}));
 await waitFor(()=>bounds(false));
 vi.mocked(invoke).mockClear();panelRect={...surfaceRect,left:300,right:500};
 panel.setAttribute('style','left:300px');await waitFor(()=>bounds(true));
 ui.unmount();panel.remove();
});
test('inactive preview does not open; failures remain visible',async()=>{
 const ui=render(view('/clip.webm',false));expect(invoke).not.toHaveBeenCalled();
 vi.mocked(invoke).mockRejectedValueOnce('Install libmpv.so.2');ui.rerender(view());
 expect(await screen.findByRole('alert')).toHaveProperty('textContent','Video playback unavailable. Install libmpv.so.2');
 expect((screen.getByRole('button',{name:'Play'}) as HTMLButtonElement).disabled).toBe(true);
});
test('native path is Linux-only, never selected for browser or Windows',()=>{
 vi.spyOn(navigator,'userAgent','get').mockReturnValue('Windows');expect(nativeVideo()).toBe(false);
 vi.spyOn(navigator,'userAgent','get').mockReturnValue('Linux');vi.mocked(isTauri).mockReturnValue(false);expect(nativeVideo()).toBe(false);
 vi.mocked(isTauri).mockReturnValue(true);expect(nativeVideo()).toBe(true);
});
test('maximize moves the same player into a full-window layer without reopening it; Escape restores',async()=>{
 const ui=render(<I18nProvider><div data-host><NativeVideo source={{path:'/clip.webm'}} label="Clip"/></div></I18nProvider>);
 await waitFor(()=>expect(screen.getByRole('slider',{name:'Seek video'}).getAttribute('max')).toBe('5'));
 fireEvent.click(screen.getByRole('button',{name:'Maximize video'}));
 const group=screen.getByRole('group',{name:'Clip'});
 expect(group.dataset.maximized).toBe('true');expect(group.parentElement).toBe(document.body);
 expect(ui.container.querySelector('[data-host] [data-native-video]')).toBeNull();
 expect(screen.getByRole('button',{name:'Restore video size'}).getAttribute('aria-pressed')).toBe('true');
 fireEvent.keyDown(document,{key:'Escape'});
 expect(ui.container.querySelector('[data-host] [data-native-video]')?.hasAttribute('data-maximized')).toBe(false);
 expect(vi.mocked(invoke).mock.calls.filter(([c])=>c==='native_video_open')).toHaveLength(1);
 render(<I18nProvider><NativeVideo source={{path:'/a.flac'}} label="Audio" audioOnly/></I18nProvider>);
 expect(screen.getAllByRole('button',{name:'Maximize video'})).toHaveLength(1);
});
test('frame step buttons and counter follow status fps and send bounded step actions',async()=>{
 // Without fps the buttons exist but stay disabled and no counter is shown.
 const ui=render(<I18nProvider><NativeVideo source={{path:'/clip.webm'}} label="Clip" frameStep/></I18nProvider>);
 await waitFor(()=>expect(screen.getByRole('slider',{name:'Seek video'}).getAttribute('max')).toBe('5'));
 expect(screen.queryByText(/^Frame /)).toBeNull();
 const back=screen.getByRole('button',{name:'One frame back (, or Shift+←)'});
 const forward=screen.getByRole('button',{name:'One frame forward (. or Shift+→)'});
 expect(back.getAttribute('data-frame-step')).toBe('-1');
 expect(forward.getAttribute('data-frame-step')).toBe('1');
 expect((back as HTMLButtonElement).disabled).toBe(true);
 expect((forward as HTMLButtonElement).disabled).toBe(true);
 // Once the player reports fps the counter shows frame+1 and both buttons step.
 vi.mocked(invoke).mockImplementation(async(cmd,args)=>cmd==='native_video_update'&&(args as {action:{kind:string}}).action.kind==='status'?{...state,fps:24,frame:11}:undefined);
 await waitFor(()=>expect(screen.getByText('Frame 12')).toBeTruthy());
 expect(ui.container.querySelector('[data-frame-counter]')?.textContent).toBe('Frame 12');
 expect((screen.getByRole('button',{name:'One frame back (, or Shift+←)'}) as HTMLButtonElement).disabled).toBe(false);
 vi.mocked(invoke).mockClear();
 fireEvent.click(screen.getByRole('button',{name:'One frame back (, or Shift+←)'}));
 fireEvent.click(screen.getByRole('button',{name:'One frame forward (. or Shift+→)'}));
 const actions=vi.mocked(invoke).mock.calls.filter(([c])=>c==='native_video_update').map(([,a])=>(a as {action:object}).action);
 expect(actions).toContainEqual({kind:'step',frames:-1});
 expect(actions).toContainEqual({kind:'step',frames:1});
 expect(actions.filter(a=>(a as {kind:string}).kind==='step')).toHaveLength(2);
 ui.unmount();
});
test('frame step keys drive the player and text fields keep their keys',async()=>{
 // jsdom has no layout: give every element a client rect so the shared key handler sees the player as shown.
 vi.spyOn(HTMLElement.prototype,'getClientRects').mockReturnValue([{width:10,height:10}] as unknown as DOMRectList);
 vi.mocked(invoke).mockImplementation(async(cmd,args)=>cmd==='native_video_update'&&(args as {action:{kind:string}}).action.kind==='status'?{...state,fps:24,frame:11}:undefined);
 render(<I18nProvider><NativeVideo source={{path:'/clip.webm'}} label="Clip" frameStep/></I18nProvider>);
 await waitFor(()=>expect(screen.getByText('Frame 12')).toBeTruthy());
 const steps=()=>vi.mocked(invoke).mock.calls.filter(([c,a])=>c==='native_video_update'&&(a as {action:{kind:string}}).action.kind==='step').map(([,a])=>(a as {action:object}).action);
 fireEvent.keyDown(window,{key:'.'});
 fireEvent.keyDown(window,{key:','});
 fireEvent.keyDown(window,{key:'ArrowLeft',shiftKey:true});
 expect(steps()).toEqual([{kind:'step',frames:1},{kind:'step',frames:-1},{kind:'step',frames:-1}]);
 // A text input keeps its keys: no step action leaves the player.
 const input=document.createElement('input');input.type='text';document.body.append(input);input.focus();
 vi.mocked(invoke).mockClear();
 fireEvent.keyDown(input,{key:'.'});
 fireEvent.keyDown(input,{key:','});
 fireEvent.keyDown(input,{key:'ArrowLeft',shiftKey:true});
 expect(steps()).toHaveLength(0);
 input.remove();
});
test('without frameStep the player has no step buttons, counter or key handling',async()=>{
 vi.mocked(invoke).mockImplementation(async(cmd,args)=>cmd==='native_video_update'&&(args as {action:{kind:string}}).action.kind==='status'?{...state,fps:24,frame:11}:undefined);
 render(view());
 await waitFor(()=>expect(screen.getByRole('slider',{name:'Seek video'}).getAttribute('max')).toBe('5'));
 expect(document.querySelectorAll('[data-frame-step]')).toHaveLength(0);
 expect(document.querySelector('[data-frame-counter]')).toBeNull();
 expect(screen.queryByText(/^Frame /)).toBeNull();
 vi.mocked(invoke).mockClear();
 fireEvent.keyDown(window,{key:'.'});
 expect(vi.mocked(invoke).mock.calls.filter(([c,a])=>c==='native_video_update'&&(a as {action:{kind:string}}).action.kind==='step')).toHaveLength(0);
});
