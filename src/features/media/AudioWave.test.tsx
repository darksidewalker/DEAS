import { cleanup, render, waitFor } from '@testing-library/react';
import { afterEach, expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { AudioWave } from './MediaLibrary';
import type { MediaEntry } from '../../lib/media';
vi.mock('@tauri-apps/api/core',()=>({invoke:vi.fn(),isTauri:vi.fn(()=>false),convertFileSrc:(p:string)=>`asset://localhost/${p}`}));
vi.mock('@tauri-apps/api/webview',()=>({getCurrentWebview:()=>({onDragDropEvent:vi.fn(async(_callback:unknown)=>()=>{})})}));
afterEach(()=>{cleanup();vi.restoreAllMocks();vi.resetAllMocks();});
// Distinct paths per test: the module-level wave cache must not leak between cases.
const entry=(name:string,path:string):MediaEntry=>({name,path,kind:'file',symlink:false,media:'audio',size:10,modified:1});
it('draws one bar per native peak and asks for 48 buckets',async()=>{
 vi.mocked(invoke).mockResolvedValue([0.2,0.9,0.5]);
 const {container}=render(<AudioWave entry={entry('a.flac','/m/a.flac')}/>);
 await waitFor(()=>expect(container.querySelectorAll('[data-wave] rect')).toHaveLength(3));
 expect(invoke).toHaveBeenCalledWith('native_media_audio_peaks',{path:'/m/a.flac',buckets:48});
});
it('keeps the glyph when the file has no audio track',async()=>{
 vi.mocked(invoke).mockResolvedValue([]);
 const {container}=render(<AudioWave entry={entry('b.flac','/m/b.flac')}/>);
 await waitFor(()=>expect(invoke).toHaveBeenCalledWith('native_media_audio_peaks',{path:'/m/b.flac',buckets:48}));
 expect(container.querySelector('[data-wave]')).toBeNull();
 expect(container.querySelector('.media-glyph')?.textContent).toBe('♪');
});
it('keeps the glyph when peak extraction fails',async()=>{
 vi.mocked(invoke).mockRejectedValue(new Error('no audio'));
 const {container}=render(<AudioWave entry={entry('c.flac','/m/c.flac')}/>);
 await waitFor(()=>expect(invoke).toHaveBeenCalledWith('native_media_audio_peaks',{path:'/m/c.flac',buckets:48}));
 expect(container.querySelector('[data-wave]')).toBeNull();
 expect(container.querySelector('.media-glyph')?.textContent).toBe('♪');
});
it('caches peaks per entry so a second mount does not invoke again',async()=>{
 vi.mocked(invoke).mockResolvedValue([0.5,0.5]);
 const audio=entry('d.flac','/m/d.flac');
 const first=render(<AudioWave entry={audio}/>);
 await waitFor(()=>expect(first.container.querySelectorAll('[data-wave] rect')).toHaveLength(2));
 first.unmount();
 render(<AudioWave entry={audio}/>);
 expect(invoke).toHaveBeenCalledTimes(1);
});
