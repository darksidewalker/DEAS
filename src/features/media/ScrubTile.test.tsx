import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { FILMSTRIP_FRAMES, SCRUB_PREF, Thumb, scrubFrame } from './MediaLibrary';
import { MediaControls } from './MediaPanel';
import { I18nProvider } from '../../i18n/I18nProvider';
import type { MediaEntry } from '../../lib/media';
vi.mock('@tauri-apps/api/core',()=>({invoke:vi.fn(),isTauri:vi.fn(()=>true),convertFileSrc:(p:string)=>`asset://localhost/${p}`}));
vi.mock('@tauri-apps/api/webview',()=>({getCurrentWebview:()=>({onDragDropEvent:vi.fn(async(_callback:unknown)=>()=>{})})}));
// jsdom has no PointerEvent, so fireEvent.pointer* would drop clientX; a MouseEvent subclass carries it like a browser does.
if(typeof window.PointerEvent==='undefined')(window as unknown as {PointerEvent:typeof MouseEvent}).PointerEvent=class extends MouseEvent{};
afterEach(()=>{cleanup();localStorage.clear();vi.restoreAllMocks();vi.resetAllMocks();});
// Distinct paths per test: the module-level strip cache must not leak between cases.
const entry=(name:string,path:string):MediaEntry=>({name,path,kind:'file',symlink:false,media:'video',size:10,modified:1});
const stillOf=(container:HTMLElement)=>container.querySelector('.media-video-still') as HTMLElement;
const filmstripCalls=()=>vi.mocked(invoke).mock.calls.filter(c=>c[0]==='native_media_filmstrip');
// native_media_reference_thumbnail always answers so the still renders; the filmstrip resolves or rejects per test.
const answer=(strip:string|Error)=>vi.mocked(invoke).mockImplementation(async(command:string)=>{
 if(command==='native_media_filmstrip'){if(strip instanceof Error)throw strip;return strip;}
 return '/m/still.png';
});
const scrubOn=()=>localStorage.setItem('deas.pref.'+SCRUB_PREF,'true');
const measure=(el:HTMLElement)=>vi.spyOn(el,'getBoundingClientRect').mockReturnValue({left:0,top:0,width:100,height:56,right:100,bottom:56,x:0,y:0,toJSON:()=>({})} as DOMRect);
it('maps pointer positions to filmstrip frames',()=>{
 expect(FILMSTRIP_FRAMES).toBe(10);
 expect(scrubFrame(0,100)).toBe(0);
 expect(scrubFrame(50,100)).toBe(5);
 expect(scrubFrame(100,100)).toBe(9); // right edge clamps to the last frame
 expect(scrubFrame(250,100)).toBe(9); // beyond the tile clamps too
 expect(scrubFrame(-5,100)).toBe(0);
 expect(scrubFrame(50,0)).toBe(0); // unmeasured tile never divides by zero
});
it('never asks for a filmstrip while the preference is off',async()=>{
 answer('/m/strip.png');
 const {container}=render(<Thumb entry={entry('v.mp4','/m/v.mp4')}/>);
 await waitFor(()=>expect(stillOf(container)).not.toBeNull());
 const still=stillOf(container);
 fireEvent.pointerOver(still); // React synthesizes pointerenter from pointerover
 fireEvent.pointerMove(still,{clientX:75});
 fireEvent.pointerOut(still,{relatedTarget:document.body}); // ...and pointerleave from pointerout
 expect(filmstripCalls()).toHaveLength(0);
 expect(container.querySelector('.media-scrub')).toBeNull();
 expect(stillOf(container)).not.toBeNull();
});
it('shows the frame under the pointer and caches the strip per tile',async()=>{
 scrubOn();
 answer('/m/strip.png');
 const {container}=render(<Thumb entry={entry('v.mp4','/m/v.mp4')}/>);
 await waitFor(()=>expect(stillOf(container)).not.toBeNull());
 const still=stillOf(container);
 measure(still);
 fireEvent.pointerOver(still);
 await waitFor(()=>expect(filmstripCalls()).toHaveLength(1));
 expect(invoke).toHaveBeenCalledWith('native_media_filmstrip',{path:'/m/v.mp4'});
 fireEvent.pointerMove(still,{clientX:75}); // 75 % of 100 px -> frame 7
 await waitFor(()=>{
  const scrub=container.querySelector('.media-scrub') as HTMLElement|null;
  expect(scrub).not.toBeNull();
  expect(scrub!.getAttribute('data-scrub-frame')).toBe('7');
  expect(scrub!.style.backgroundPosition).toContain('77.77777777777777%'); // 7*100/9
  expect(scrub!.style.backgroundImage).toContain('strip.png');
 });
 fireEvent.pointerOut(still,{relatedTarget:document.body});
 await waitFor(()=>expect(container.querySelector('.media-scrub')).toBeNull());
 fireEvent.pointerOver(still); // cached strip: no second extraction
 expect(filmstripCalls()).toHaveLength(1);
});
it('keeps the plain still when filmstrip extraction fails',async()=>{
 scrubOn();
 answer(new Error('no ffmpeg'));
 const {container}=render(<Thumb entry={entry('fail.mp4','/m/fail.mp4')}/>);
 await waitFor(()=>expect(stillOf(container)).not.toBeNull());
 const still=stillOf(container);
 measure(still);
 fireEvent.pointerOver(still);
 await waitFor(()=>expect(filmstripCalls()).toHaveLength(1));
 fireEvent.pointerMove(still,{clientX:50});
 await waitFor(()=>expect(container.querySelector('.media-scrub')).toBeNull());
 expect(stillOf(container)).not.toBeNull(); // the plain still survives the failure
});
it('the toggle reaches tiles that are already on screen, without a remount',async()=>{
 answer('/cache/live.png');
 const {container}=render(<I18nProvider><MediaControls query="" onQuery={()=>{}} sort="date" onSort={()=>{}} view="tiles" onView={()=>{}}/><Thumb entry={entry('live.mp4','/m/live.mp4')}/></I18nProvider>);
 await waitFor(()=>expect(stillOf(container)).not.toBeNull());
 const still=stillOf(container);
 fireEvent.pointerOver(still);
 expect(filmstripCalls()).toHaveLength(0); // off by default
 fireEvent.pointerOut(still,{relatedTarget:document.body});
 await act(async()=>{fireEvent.click(screen.getByRole('checkbox',{name:'Scrub video tiles'}));});
 fireEvent.pointerOver(still);
 await waitFor(()=>expect(filmstripCalls()).toHaveLength(1));
 expect(localStorage.getItem('deas.pref.'+SCRUB_PREF)).toBe('true');
});
