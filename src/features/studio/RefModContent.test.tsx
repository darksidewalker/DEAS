import { useState } from 'react';
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { invoke, isTauri } from '@tauri-apps/api/core';
import { I18nProvider } from '../../i18n/I18nProvider';
import type { MediaItem } from '../../lib/media';
import { ImageReferencesManager } from './ImageReferencesManager';
import { ReferencesPanel, type RefAdd, type VideoRef } from './ReferencesPanel';

vi.mock('@tauri-apps/api/core',()=>({isTauri:vi.fn(()=>false),invoke:vi.fn(),convertFileSrc:(p:string)=>`asset://${p}`}));
vi.mock('@tauri-apps/api/webview',()=>({getCurrentWebview:()=>({onDragDropEvent:async()=>()=>{}})}));
vi.mock('./NativeVideo',()=>({nativeVideo:()=>true,NativeVideo:({label}:{label:string})=><div data-player={label}/>}));
beforeEach(()=>{localStorage.setItem('deas.locale.v1','en');Object.defineProperties(HTMLDialogElement.prototype,{showModal:{configurable:true,value:function(this:HTMLDialogElement){this.open=true;}},close:{configurable:true,value:function(this:HTMLDialogElement){this.open=false;}}});});
afterEach(()=>{cleanup();vi.mocked(invoke).mockReset();vi.mocked(isTauri).mockReturnValue(false);});

const contents={name:'chars/hero',identity:'17-90',description:'the hero',members:[
 {index:0,kind:'image',output:'image',description:'front',width:96,height:64,pictures:1},
 {index:1,kind:'video',output:'video',description:'walks',width:64,height:64,frames:22,seconds:.9166,sound:2},
 {index:2,kind:'audio',output:'audio',description:'',seconds:.925},
 {index:3,kind:'image',output:'image',description:'',problem:'layout'}]};
/** A backend that finishes each decode at once; `hold` keeps a member running until it is cancelled. */
const backend=(hold=-1,data:unknown=contents)=>{
 const cancelled=new Set<string>(),media=['image','video','audio'] as const,ext=['png','mp4','flac'];
 vi.mocked(isTauri).mockReturnValue(true);
 vi.mocked(invoke).mockImplementation(async(command,args)=>{
  const a=args as Record<string,any>;
  switch(command){
   case 'native_h3_refmod_contents':return data;
   case 'native_h3_refmod_decode':return {promptId:`p${a.request.member}`};
   case 'native_h3_refmod_decode_status':{const n=Number(a.promptId.slice(1));
    if(cancelled.has(a.promptId))return {state:'cancelled'};
    return n===hold?{state:'running'}:{state:'done',files:[{path:`/tmp/${n}.${ext[n]}`,name:`hero-${n+1}.${ext[n]}`,media:media[n]}]};}
   case 'native_h3_refmod_cancel':cancelled.add(a.promptId);return {cancelled:'running'};
   case 'native_h3_refmod_keep':{const n=Number(a.promptId.slice(1));return `/out/raw/refmods/hero-${n+1}.${ext[n]}`;}
   case 'native_media_describe':return a.paths.map((path:string)=>({name:path.split('/').pop(),path,kind:'file',symlink:false,media:media[ext.indexOf(path.split('.').pop()!)],size:1,modified:1}));
   default:return undefined;
  }
 });
};
const calls=(command:string)=>vi.mocked(invoke).mock.calls.filter(([c])=>c===command).map(([,a])=>a as Record<string,any>);
const upload=vi.fn();
function Panel({onAdd,vae='h3/video.safetensors',audioVae='h3/audio.safetensors',onKept}:{onAdd?:(adds:RefAdd[])=>void;vae?:string;audioVae?:string;onKept?:()=>void}){
 const [refs,setRefs]=useState<VideoRef[]>([]);
 return <I18nProvider><ReferencesPanel manager endpoint="http://127.0.0.1:7801" refs={refs} onChange={setRefs} family="minimax-h3" seconds={5} label={()=>''} onInsert={vi.fn()} refmods={[{name:'chars/hero',strength:1,description:''}]} onRefmods={vi.fn()}
  onAdd={adds=>{if(onAdd)onAdd(adds);else setRefs(r=>[...r,...adds.map(a=>({second:0,strength:1,mediaMode:'video' as const,...a}))]);}} refmodCreate={{vae,audioVae,modelsDir:'/models',upload,onKept}}/></I18nProvider>;
}
const show=async()=>{fireEvent.click(screen.getByRole('button',{name:'Contents of chars/hero'}));return within(await screen.findByRole('dialog',{name:'Contents of chars/hero'}));};
const member=(n:number)=>within(document.querySelector<HTMLElement>(`[data-refmod-member="${n}"]`)!);

test('opening lists every member from metadata only; nothing is decoded',async()=>{
 backend();render(<Panel/>);
 const dialog=await show();
 await dialog.findByText('the hero');
 expect(dialog.getByRole('checkbox',{name:/Member 1 · Picture/})).toHaveProperty('checked',true);
 expect(member(1).getByText('64 × 64 · 22 frames · 0.92 s · with its sound (member 3)')).toBeTruthy();
 expect(member(2).getByText('0.93 s')).toBeTruthy();
 expect(member(3).getByText('The stored data of this member is missing or damaged.')).toBeTruthy();
 expect(member(3).getByRole('checkbox')).toHaveProperty('disabled',true);
 expect(vi.mocked(invoke).mock.calls.map(([c])=>c).filter(c=>c.includes('refmod'))).toEqual(['native_h3_refmod_contents']);
});

test('preview decodes the checked members one by one, then saves and reuses them on request',async()=>{
 backend();const onKept=vi.fn();render(<Panel onKept={onKept}/>);
 const dialog=await show();
 fireEvent.click(await dialog.findByRole('button',{name:'Preview checked (3)'}));
 await waitFor(()=>expect(dialog.getAllByRole('button',{name:/^Save hero-/})).toHaveLength(3));
 expect(calls('native_h3_refmod_decode').map(a=>[a.request,a.modelsDir])).toEqual([
  [{name:'chars/hero',identity:'17-90',member:0,vae:'h3/video.safetensors'},'/models'],
  [{name:'chars/hero',identity:'17-90',member:1,vae:'h3/video.safetensors',audioVae:'h3/audio.safetensors'},'/models'],
  [{name:'chars/hero',identity:'17-90',member:2,audioVae:'h3/audio.safetensors'},'/models']]);
 // The first result opens; another one replaces it, so only one player exists.
 expect(dialog.getAllByAltText('hero-1.png').length).toBe(2);
 fireEvent.click(dialog.getByRole('button',{name:/hero-2\.mp4$/,expanded:false}));
 expect(document.querySelector('[data-player="hero-2.mp4"]')).toBeTruthy();
 expect(dialog.getAllByAltText('hero-1.png').length).toBe(1);
 // Nothing was written to Media by previewing.
 expect(calls('native_h3_refmod_keep')).toEqual([]);
 fireEvent.click(dialog.getByRole('button',{name:'Use hero-2.mp4 as reference'}));
 await waitFor(()=>expect(document.querySelector('[data-reference-lane="video"] [data-ref="hero-2.mp4"]')).toBeTruthy());
 expect(document.querySelector('[data-ref="hero-2.mp4"]')!.textContent).toContain('Picture and sound');
 expect(calls('native_h3_refmod_keep')).toEqual([{promptId:'p1',index:0}]);
 expect(dialog.getByRole('button',{name:'Use hero-2.mp4 as reference'})).toHaveProperty('disabled',true);
 expect(dialog.getByRole('button',{name:'Save hero-2.mp4 to Media'}).textContent).toBe('Saved');
 fireEvent.click(dialog.getByRole('button',{name:'Save all to Media (2)'}));
 await waitFor(()=>expect(calls('native_h3_refmod_keep')).toHaveLength(3));
 await waitFor(()=>expect(onKept).toHaveBeenCalledTimes(3));
});

test('Cancel stops the running member and the ones after it',async()=>{
 backend(1);render(<Panel/>);
 const dialog=await show();
 fireEvent.click(await dialog.findByRole('button',{name:'Preview checked (3)'}));
 await waitFor(()=>expect(dialog.getByText('Decoding member 2 (2 of 3)…')).toBeTruthy());
 expect(dialog.getByRole('progressbar')).toHaveProperty('value',1);
 await waitFor(()=>expect(member(1).getByText('Decoding…')).toBeTruthy());
 fireEvent.click(dialog.getByRole('button',{name:'Cancel preview'}));
 await waitFor(()=>expect(member(1).getByText('Preview cancelled.')).toBeTruthy(),{timeout:3000});
 expect(calls('native_h3_refmod_cancel')).toEqual([{baseUrl:'http://127.0.0.1:7801',promptId:'p1'}]);
 expect(calls('native_h3_refmod_decode')).toHaveLength(2);
 expect(dialog.queryByRole('button',{name:'Cancel preview'})).toBeNull();
 expect(dialog.getByRole('button',{name:'Save hero-1.png to Media'})).toBeTruthy(); // finished members stay
});

test('closing the dialog cancels its decode and follows it to the end',async()=>{
 backend(0);render(<Panel/>);
 const dialog=await show();
 fireEvent.click(await dialog.findByRole('button',{name:'Preview checked (3)'}));
 await waitFor(()=>expect(calls('native_h3_refmod_decode_status')).toHaveLength(1));
 fireEvent.click(dialog.getByRole('button',{name:'Close'}));
 await waitFor(()=>expect(calls('native_h3_refmod_cancel')).toHaveLength(1));
 await waitFor(()=>expect(calls('native_h3_refmod_decode_status')).toHaveLength(2),{timeout:3000});
 expect(calls('native_h3_refmod_decode')).toHaveLength(1);
});

test('a missing VAE, a failed member and a full reference lane are explained',async()=>{
 backend();const refused=vi.fn();
 const view=render(<Panel audioVae="" onAdd={refused}/>);
 let dialog=await show();
 expect(await dialog.findByRole('button',{name:'Preview checked (3)'})).toHaveProperty('disabled',true);
 expect(dialog.getByText('Sound needs the MiniMax H3 audio VAE.')).toBeTruthy();
 // The picture alone needs only the video VAE.
 fireEvent.click(member(1).getByRole('checkbox'));fireEvent.click(member(2).getByRole('checkbox'));
 fireEvent.click(dialog.getByRole('button',{name:'Preview checked (1)'}));
 fireEvent.click(await dialog.findByRole('button',{name:'Use hero-1.png as reference'}));
 await dialog.findByText('Saved to Media, but not added: the reference lanes are full or do not take this file.');
 expect(refused).toHaveBeenCalledTimes(1);
 view.unmount();
 const held=vi.mocked(invoke).getMockImplementation()!;
 vi.mocked(invoke).mockImplementation(async(c,a)=>c==='native_h3_refmod_decode_status'?{state:'failed',error:'Choose the MiniMax H3 video VAE'}:held(c,a));
 render(<Panel/>);dialog=await show();
 fireEvent.click(await dialog.findByRole('button',{name:'Preview checked (3)'}));
 await waitFor(()=>expect(dialog.getAllByRole('alert')).toHaveLength(3)); // each member reports; the others still ran
});

test('an unreadable RefMod shows the reason and offers no decode',async()=>{
 vi.mocked(isTauri).mockReturnValue(true);
 vi.mocked(invoke).mockImplementation(async c=>{if(c==='native_h3_refmod_contents')throw new Error('This RefMod file cannot be read');return undefined;});
 render(<Panel/>);
 const dialog=await show();
 expect((await dialog.findByRole('alert')).textContent).toContain('cannot be read');
 expect(dialog.queryByRole('button',{name:/^Preview/})).toBeNull();
});

test('the picture edit offers contents too, and only pictures as references',async()=>{
 backend();const added=vi.fn();
 const library=vi.fn(async()=>[{name:'chars/hero',kinds:['image' as const],description:''}]);
 render(<I18nProvider><ImageReferencesManager source={null} refs={[]} selected={null} max={8} valid={(i:MediaItem|null)=>i?.media==='image'} onAdd={added} onSource={vi.fn()} onClearSource={vi.fn()} onChange={vi.fn()} onInsert={vi.fn()}
  refmods={[]} onRefmods={vi.fn()} ref2img onRef2Img={vi.fn()} library={library} endpoint="http://127.0.0.1:7801" refmodCreate={{vae:'h3/video.safetensors',audioVae:'h3/audio.safetensors',upload}}/></I18nProvider>);
 fireEvent.click(screen.getByRole('button',{name:'Read RefMod library'}));
 await screen.findByRole('option',{name:/chars\/hero/});
 const dialog=await show();
 fireEvent.click(await dialog.findByRole('button',{name:'Preview checked (3)'}));
 await waitFor(()=>expect(dialog.getAllByRole('button',{name:/^Save hero-/})).toHaveLength(3));
 expect(dialog.getAllByRole('button',{name:/as reference$/})).toHaveLength(1);
 fireEvent.click(dialog.getByRole('button',{name:'Use hero-1.png as reference'}));
 await waitFor(()=>expect(added).toHaveBeenCalledWith([expect.objectContaining({path:'/out/raw/refmods/hero-1.png',media:'image'})]));
});
