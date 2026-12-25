import { act, cleanup, render } from '@testing-library/react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import type { MediaEntry } from '../../lib/media';
import { AudioWave, Thumb, VideoStill } from './MediaLibrary';
vi.mock('@tauri-apps/api/core',()=>({invoke:vi.fn(),isTauri:vi.fn(()=>true),convertFileSrc:(p:string)=>`asset://localhost/${p}`}));
vi.mock('@tauri-apps/api/webview',()=>({getCurrentWebview:()=>({onDragDropEvent:async()=>()=>{}})}));
beforeEach(()=>{localStorage.clear();vi.useFakeTimers();});
afterEach(()=>{cleanup();vi.useRealTimers();vi.resetAllMocks();});
const entry=(name:string,media:MediaEntry['media']):MediaEntry=>({name,path:`/env/out/${name}`,kind:'file',symlink:false,media,size:1,modified:1});
const pass=(ms=5000)=>act(async()=>{await vi.advanceTimersByTimeAsync(ms);});
/** Native extraction gives up its place in the queue after 30 s; with many tiles that happens to good files. */
const busyFirst=(times:number,answer:unknown,error='Reference thumbnail extraction is busy; try again')=>{let n=0;vi.mocked(invoke).mockImplementation(async()=>{if(n++<times)throw error;return answer;});};

it('a video tile gets its picture after the extraction queue was busy',async()=>{
 busyFirst(2,'/cache/busy.png');
 render(<Thumb entry={entry('busy.mp4','video')}/>);
 await pass();
 expect(document.querySelector('img')?.getAttribute('src')).toBe('asset://localhost//cache/busy.png');
 expect(invoke).toHaveBeenCalledTimes(3);
});
it('a tile scrolled away while busy asks again when it returns, and does not keep asking meanwhile',async()=>{
 busyFirst(1,'/cache/away.png');
 const view=render(<Thumb entry={entry('away.mp4','video')}/>);
 await act(async()=>{});view.unmount();await pass();
 expect(invoke).toHaveBeenCalledTimes(1);
 render(<Thumb entry={entry('away.mp4','video')}/>);await pass();
 expect(document.querySelector('img')?.getAttribute('src')).toBe('asset://localhost//cache/away.png');
});
it('queue stills and waveforms wait for a busy queue too',async()=>{
 busyFirst(1,'/cache/still.png');
 render(<VideoStill path="/env/out/still.mp4" fallback="none"/>);await pass();
 expect(document.querySelector('img')).not.toBeNull();cleanup();
 busyFirst(1,[0.5,1],'Reference waveform extraction is busy; try again');
 render(<AudioWave entry={entry('busy.mp3','audio')}/>);await pass();
 expect(document.querySelectorAll('[data-wave] rect')).toHaveLength(2);
});
it('a file that cannot be read is asked for once',async()=>{
 busyFirst(9,'','Cannot read the video');
 const broken=entry('broken.mp4','video');
 const view=render(<Thumb entry={broken}/>);await pass();view.unmount();
 render(<Thumb entry={broken}/>);await pass();
 expect(invoke).toHaveBeenCalledTimes(1);
});
