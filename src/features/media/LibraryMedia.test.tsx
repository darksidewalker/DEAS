import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { invoke, isTauri } from '@tauri-apps/api/core';
import { I18nProvider } from '../../i18n/I18nProvider';
import { DownloadWorkspace } from '../downloads/DownloadWorkspace';
import { clearInstalledListing } from '../downloads/installedListing';
import { SEND_TO_TVE, type MediaEntry } from '../../lib/media';
vi.mock('@tauri-apps/api/core',()=>({invoke:vi.fn(),isTauri:vi.fn(()=>true),convertFileSrc:(p:string)=>`asset://localhost/${p}`}));
vi.mock('@tauri-apps/api/webview',()=>({getCurrentWebview:()=>({onDragDropEvent:async()=>()=>{}})}));

const file=(path:string):MediaEntry=>({name:path.split('/').at(-1)!,path,kind:'file',symlink:false,media:'image',size:1,modified:1});
const listing=(path:string)=>({path,parent:path.replace(/\/[^/]+$/,''),entries:path==='/env/in'?[file('/env/in/ref.png')]:[file(`${path}/shot.png`),{...file(`${path}/clip.mp4`),media:'video' as const}],truncated:false});
// Browsing-only commands; anything that moves, deletes, exports or runs is recorded and must be explicit.
const MUTATING=['native_media_star','native_media_unstar','native_media_delete','native_media_export_clean','native_media_export_clean_many','native_media_copy_in','native_download_start','native_workbench_run'];
beforeEach(()=>{
 clearInstalledListing();localStorage.clear();localStorage.setItem('deas.locale.v1','en');vi.mocked(isTauri).mockReturnValue(true);
 vi.mocked(invoke).mockImplementation(async(command,args)=>{
  if(command==='native_media_list')return listing((args as {path:string}).path);
  if(command==='native_media_thumbnail'||command==='native_media_reference_thumbnail')return '/cache/t.png';
  if(command==='native_media_star_status')return {starred:false,unavailable:null};
  if(command==='native_media_metadata')return [];
  if(command==='native_media_export_clean')return {path:'/exports/shot-clean.png',size:4};
  if(command==='native_download_status')return {state:'idle',completed:0,total:0,bytesDownloaded:0,error:null};
  if(command==='native_download_catalog')return {version:1,providers:[],entries:[]};
  if(command==='native_auth_status')return [];
  return null;
 });
});
afterEach(()=>{cleanup();vi.resetAllMocks();});
const mutations=()=>vi.mocked(invoke).mock.calls.filter(([c])=>MUTATING.includes(c as string));
const openMedia=async()=>{
 render(<I18nProvider><DownloadWorkspace view="downloads" authRevision={0} media={{output:'/env/out',input:'/env/in'}}/></I18nProvider>);
 const tabs=within(await screen.findByRole('tablist',{name:'Library view'}));
 expect(tabs.getAllByRole('tab').map(e=>e.textContent)).toEqual(['Installed','Catalog','Media']);
 fireEvent.click(tabs.getByRole('tab',{name:'Media'}));
 return screen.findByRole('button',{name:'shot.png'});
};

it('opens the Media view in the Library with Output first and a details pane; browsing changes nothing',async()=>{
 await openMedia();
 expect(document.querySelector('.download-module')?.classList.contains('is-media')).toBe(true);
 expect(screen.getByText('Select a file to preview it, read its metadata and star or export it.')).toBeTruthy();
 expect(vi.mocked(invoke).mock.calls.find(([c])=>c==='native_media_list')?.[1]).toEqual({path:'/env/out/raw',depth:3});
 fireEvent.click(screen.getByRole('button',{name:'shot.png'}));
 const details=within(screen.getByRole('complementary',{name:'Media details'}));
 expect(details.getByRole('heading',{name:'shot.png'})).toBeTruthy();
 expect(details.getByRole('button',{name:'Export without metadata…'})).toHaveProperty('disabled',false);
 await waitFor(()=>expect(details.getByRole('button',{name:'Star shot.png'})).toHaveProperty('disabled',false));
 expect(mutations()).toEqual([]);
});

it('exports the selected Output file explicitly; Input files cannot be exported or starred there',async()=>{
 await openMedia();
 fireEvent.click(screen.getByRole('button',{name:'shot.png'}));
 const details=()=>within(screen.getByRole('complementary',{name:'Media details'}));
 fireEvent.click(details().getByRole('button',{name:'Export without metadata…'}));
 await waitFor(()=>expect(details().getByRole('status').textContent).toBe('Saved a copy without metadata: /exports/shot-clean.png'));
 expect(mutations()).toEqual([['native_media_export_clean',{path:'/env/out/raw/shot.png',title:'Export without metadata',replaceTitle:'Replace existing file?',replaceMessage:'Replace the selected file with a copy without metadata? Choosing the original file replaces it too.'}]]);
 fireEvent.click(within(screen.getByRole('group',{name:'Environment folders'})).getByRole('button',{name:'Input'}));
 fireEvent.click(await screen.findByRole('button',{name:'ref.png'}));
 expect(details().getByRole('button',{name:'Export without metadata…'})).toHaveProperty('disabled',true);
 expect(details().queryByRole('button',{name:'Star ref.png'})).toBeNull();
});

it('follows star moves and forgets a deleted selection',async()=>{
 await openMedia();
 fireEvent.click(screen.getByRole('button',{name:'shot.png'}));
 window.dispatchEvent(new CustomEvent('deas-media-relocated',{detail:{oldPath:'/env/out/raw/shot.png',path:'/env/out/starred/shot-2.png',starred:true}}));
 const details=within(screen.getByRole('complementary',{name:'Media details'}));
 await waitFor(()=>expect(details.getByRole('heading',{name:'shot-2.png'})).toBeTruthy());
 window.dispatchEvent(new CustomEvent('deas-media-deleted',{detail:{deleted:['/env/out/starred/shot-2.png'],failed:[]}}));
 await waitFor(()=>expect(details.getByText('Select a file to preview it, read its metadata and star or export it.')).toBeTruthy());
});

it('Send to TVE is one action for videos in the details pane and the tile menu; pictures do not offer it',async()=>{
 await openMedia();
 const sent:unknown[]=[];const listen=(e:Event)=>sent.push((e as CustomEvent).detail);window.addEventListener(SEND_TO_TVE,listen);
 try{
  fireEvent.click(screen.getByRole('button',{name:'shot.png'}));
  const details=()=>within(screen.getByRole('complementary',{name:'Media details'}));
  expect(details().queryByRole('button',{name:'Send to TVE'})).toBeNull();
  fireEvent.click(screen.getByRole('button',{name:'clip.mp4'}));
  fireEvent.click(details().getByRole('button',{name:'Send to TVE'}));
  fireEvent.contextMenu(screen.getByRole('button',{name:'clip.mp4'}));
  fireEvent.click(screen.getByRole('menuitem',{name:'Send to TVE'}));
  const clip={name:'clip.mp4',src:'asset://localhost//env/out/raw/clip.mp4',media:'video',path:'/env/out/raw/clip.mp4'};
  expect(sent).toEqual([clip,clip]);
  expect(mutations()).toEqual([]);
 }finally{window.removeEventListener(SEND_TO_TVE,listen);}
});

it('Recently deleted lists trashed DEAS media, restores the picked ones and opens the OS trash',async()=>{
 Object.defineProperty(HTMLDialogElement.prototype,'showModal',{configurable:true,value(this:HTMLDialogElement){this.open=true;}});
 let entries=[{id:'/h/Trash/info/a.png.trashinfo',original:'/env/out/raw/a.png',deleted:'2026-12-17T10:00:00',size:1,media:'image'},{id:'/h/Trash/info/b.png.trashinfo',original:'/env/out/raw/b.png',deleted:'2026-12-16T09:00:00',size:1,media:'image'}];
 const base=vi.mocked(invoke).getMockImplementation()!;
 vi.mocked(invoke).mockImplementation(async(command,args)=>{
  if(command==='native_media_trash_list')return {supported:true,entries};
  if(command==='native_media_trash_restore'){entries=entries.filter(e=>e.id!=='/h/Trash/info/a.png.trashinfo');return {restored:['/env/out/raw/a.png'],failed:[],errors:[]};}
  if(command==='native_media_trash_open')return null;
  return base(command,args);
 });
 await openMedia();
 const restored:unknown[]=[];const listen=(e:Event)=>restored.push((e as CustomEvent).detail);window.addEventListener('deas-media-restored',listen);
 try{
  fireEvent.click(screen.getByRole('button',{name:'Recently deleted'}));
  const dialog=within(screen.getByRole('dialog',{name:'Recently deleted media'}));
  await dialog.findByText('a.png');
  expect(dialog.getByRole('button',{name:'Restore (0)'})).toHaveProperty('disabled',true);
  fireEvent.click(dialog.getByRole('checkbox',{name:'Restore a.png'}));
  fireEvent.click(dialog.getByRole('button',{name:'Restore (1)'}));
  await waitFor(()=>expect(dialog.getByRole('status').textContent).toBe('Restored 1 file(s).'));
  expect(vi.mocked(invoke).mock.calls.filter(([c])=>c==='native_media_trash_restore')).toEqual([['native_media_trash_restore',{ids:['/h/Trash/info/a.png.trashinfo']}]]);
  expect(restored).toEqual([{paths:['/env/out/raw/a.png']}]);
  await waitFor(()=>expect(dialog.queryByText('a.png')).toBeNull());
  fireEvent.click(dialog.getByRole('button',{name:'Open trash folder'}));
  expect(vi.mocked(invoke)).toHaveBeenCalledWith('native_media_trash_open');
  fireEvent.click(dialog.getByRole('button',{name:'Close'}));
  expect(screen.queryByRole('dialog',{name:'Recently deleted media'})).toBeNull();
  expect(mutations()).toEqual([]);
 }finally{window.removeEventListener('deas-media-restored',listen);}
});

it('on platforms without in-app restore the panel points to the Recycle Bin',async()=>{
 Object.defineProperty(HTMLDialogElement.prototype,'showModal',{configurable:true,value(this:HTMLDialogElement){this.open=true;}});
 const base=vi.mocked(invoke).getMockImplementation()!;
 vi.mocked(invoke).mockImplementation(async(command,args)=>command==='native_media_trash_list'?{supported:false,entries:[]}:base(command,args));
 await openMedia();
 fireEvent.click(screen.getByRole('button',{name:'Recently deleted'}));
 const dialog=within(screen.getByRole('dialog',{name:'Recently deleted media'}));
 expect(await dialog.findByText('On Windows, restore files from the Recycle Bin.')).toBeTruthy();
 expect(dialog.queryByRole('button',{name:/Restore/})).toBeNull();
});

it('Move, folder-name and Recently deleted dialogs use the shared button skin',async()=>{
 Object.defineProperty(HTMLDialogElement.prototype,'showModal',{configurable:true,value(this:HTMLDialogElement){this.open=true;}});
 const base=vi.mocked(invoke).getMockImplementation()!;
 vi.mocked(invoke).mockImplementation(async(command,args)=>{
  if(command==='native_media_trash_list')return {supported:true,entries:[]};
  return base(command,args);
 });
 await openMedia();
 fireEvent.click(screen.getByRole('checkbox',{name:'Select shot.png'}));
 fireEvent.click(screen.getByRole('button',{name:'Move to… (1)'}));
 const move=within(screen.getByRole('dialog',{name:'Move 1 file(s)'}));
 expect(move.getByRole('button',{name:'Move'}).className).toContain('wb-dock-action');
 expect(move.getByRole('button',{name:'Cancel'}).className).toContain('wb-dock-action');
 fireEvent.click(move.getByRole('button',{name:'Cancel'}));
 fireEvent.click(screen.getByRole('button',{name:'New folder…'}));
 const name=within(screen.getByRole('dialog',{name:'New folder in raw'}));
 expect(name.getByRole('button',{name:'Confirm'}).className).toContain('wb-dock-action');
 fireEvent.click(name.getByRole('button',{name:'Cancel'}));
 fireEvent.click(screen.getByRole('button',{name:'Recently deleted'}));
 const trash=within(screen.getByRole('dialog',{name:'Recently deleted media'}));
 for(const label of ['Open trash folder','Close'])expect(trash.getByRole('button',{name:label}).className).toContain('wb-dock-action');
});

it('dialog buttons carry the shared skin in the computed style, not only the class',async()=>{
 Object.defineProperty(HTMLDialogElement.prototype,'showModal',{configurable:true,value(this:HTMLDialogElement){this.open=true;}});
 const base=vi.mocked(invoke).getMockImplementation()!;
 vi.mocked(invoke).mockImplementation(async(command,args)=>command==='native_media_trash_list'?{supported:true,entries:[]}:base(command,args));
 await openMedia();
 fireEvent.click(screen.getByRole('checkbox',{name:'Select shot.png'}));
 fireEvent.click(screen.getByRole('button',{name:'Move to… (1)'}));
 const move=screen.getByRole('dialog',{name:'Move 1 file(s)'});
 const style=(el:Element)=>getComputedStyle(el).borderRadius;
 expect(style(move.querySelector('[data-confirm-dialog]')!)).not.toBe('0px');
 expect(style(move.querySelectorAll('.confirm-actions button')[1])).toBe(style(move.querySelector('[data-confirm-dialog]')!));
});
