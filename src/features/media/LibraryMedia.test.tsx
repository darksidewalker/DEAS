import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { invoke, isTauri } from '@tauri-apps/api/core';
import { I18nProvider } from '../../i18n/I18nProvider';
import { DownloadWorkspace } from '../downloads/DownloadWorkspace';
import { IndexBar, IndexDetails } from './MediaIndex';
import type { IndexResult } from '../../lib/mediaIndex';
import { clearInstalledListing } from '../downloads/installedListing';
import { OPEN_VIDEO_TOOL, type VideoToolRequest } from '../../lib/videoTools';
import { openRelease, SEND_TO_TVE, takePendingRelease, type MediaEntry } from '../../lib/media';
vi.mock('@tauri-apps/api/core',()=>({invoke:vi.fn(),isTauri:vi.fn(()=>true),convertFileSrc:(p:string)=>`asset://localhost/${p}`}));
vi.mock('@tauri-apps/api/webview',()=>({getCurrentWebview:()=>({onDragDropEvent:async()=>()=>{}})}));
vi.mock('@tauri-apps/api/event',()=>({listen:vi.fn(async()=>()=>{})}));

const file=(path:string):MediaEntry=>({name:path.split('/').at(-1)!,path,kind:'file',symlink:false,media:'image',size:1,modified:1});
const listing=(path:string)=>({path,parent:path.replace(/\/[^/]+$/,''),entries:path==='/env/in'?[file('/env/in/ref.png')]:[file(`${path}/shot.png`),{...file(`${path}/clip.mp4`),media:'video' as const}],truncated:false});
// Browsing-only commands; anything that moves, deletes, exports or runs is recorded and must be explicit.
const MUTATING=['native_media_trash','native_media_star','native_media_unstar','native_media_delete','native_media_export_clean','native_media_export_clean_many','native_media_copy_in','native_download_start','native_workbench_run','native_media_index_set','native_media_index_scan','native_media_index_restore'];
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

it('switches the details pane to the clicked file instead of stacking it below the previous one',async()=>{
 await openMedia();
 const pane=()=>screen.getByRole('complementary',{name:'Media details'});
 fireEvent.click(screen.getByRole('button',{name:'shot.png'}));
 await waitFor(()=>expect(within(pane()).getByRole('heading',{name:'shot.png'})).toBeTruthy());
 fireEvent.click(screen.getByRole('button',{name:'clip.mp4'}));
 await waitFor(()=>expect(within(pane()).getByRole('heading',{name:'clip.mp4'})).toBeTruthy());
 // The player and the index details were keyed by the same path as siblings; duplicate keys left the old player mounted.
 expect(pane().querySelectorAll('.movie-player').length).toBe(1);
 expect(pane().querySelectorAll('[data-media-index-details]').length).toBe(1);
 expect(pane().querySelectorAll('img, video, audio').length).toBeLessThanOrEqual(1);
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
  // The restore checkbox sits at the right end of its row, at a compact size (owner click-through).
  const restoreBox=dialog.getByRole('checkbox',{name:'Restore a.png'});
  expect(restoreBox.parentElement?.lastElementChild).toBe(restoreBox);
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

// ── Media index (L-06 M5) ────────────────────────────────────────────────
const deep={...file('/env/out/raw/sub/deep.png'),name:'sub/deep.png'};
const facets=(model='MOSS/moss.safetensors')=>({media:[{value:'image',count:1}],model:[{value:model,count:1}],lora:[],family:[{value:'',count:1}],rating:[{value:'0',count:1}],month:[{value:'2026-12',count:1}],tag:[],review:[{value:'',count:1}],posted:[{value:'',count:1},{value:'Civitai',count:1}]});
const indexed=()=>{
 const items=new Map<string,{path:string;rating:number|null;tags:string[];notes:string}>();
 const item=(path:string)=>items.get(path)??{path,rating:null,tags:[],notes:''};
 const base=vi.mocked(invoke).getMockImplementation()!;
 vi.mocked(invoke).mockImplementation(async(command,args)=>{
  const a=args as Record<string,unknown>;
  if(command==='native_media_index_get')return (a.paths as string[]).map(item);
  if(command==='native_media_index_set'){const c=a.change as {paths:string[];rating?:number;addTags?:string[];removeTags?:string[];notes?:string};
   return [...new Set(c.paths)].map(path=>{const i={...item(path)};if(c.rating!==undefined)i.rating=c.rating||null;i.tags=[...i.tags.filter(t=>!c.removeTags?.includes(t)),...(c.addTags??[])];if(c.notes!==undefined)i.notes=c.notes.trim();if((c as {review?:string}).review!==undefined)(i as {review?:string|null}).review=(c as {review?:string}).review||null;items.set(path,i);return i;});}
  if(command==='native_media_index_scan')return {scanned:3,indexed:3,unchanged:0,removed:0,reassociated:0,failed:0,truncated:false,cancelled:false};
  if(command==='native_media_index_query')return {entries:[deep],total:1,truncated:false,facets:facets()};
  if(command==='native_media_index_restore')return {restored:2,unmatched:1,snapshot:'/data/before.json'};
  return base(command,args);
 });
};
const calls=(command:string)=>vi.mocked(invoke).mock.calls.filter(([c])=>c===command).map(([,a])=>a);
it('opening another folder while the index scan runs also scans that folder',async()=>{
 indexed();const base=vi.mocked(invoke).getMockImplementation()!;
 let go!:()=>void;const slow=new Promise<void>(r=>{go=r;});
 vi.mocked(invoke).mockImplementation(async(c,a)=>{if(c==='native_media_index_scan')await slow;return base(c,a);});
 await openMedia();
 fireEvent.change(screen.getByRole('searchbox',{name:'Search'}),{target:{value:'dragon'}});
 await waitFor(()=>expect(calls('native_media_index_scan')).toHaveLength(1));
 fireEvent.click(screen.getAllByRole('button',{name:'Input'})[0]);
 await waitFor(()=>expect(calls('native_media_list').some(a=>(a as {path:string}).path==='/env/in')).toBe(true));
 await act(async()=>{await new Promise(r=>setTimeout(r,500));});expect(calls('native_media_index_scan')).toHaveLength(1);
 await act(async()=>{await new Promise(r=>setTimeout(r,100));go();await new Promise(r=>setTimeout(r,300));});
 expect(calls('native_media_index_scan').map(a=>(a as {paths:string[]}).paths[0])).toContain('/env/in');
});

it('rating, tags and notes are explicit writes from the details pane; opening Media never scans',async()=>{
 indexed();
 await openMedia();
 expect(calls('native_media_index_scan')).toEqual([]);
 fireEvent.click(screen.getByRole('button',{name:'shot.png'}));
 const details=within(await screen.findByRole('region',{name:'Rating, tags and notes'}));
 await waitFor(()=>expect(details.getByRole('button',{name:'Rate 4 of 5 stars'})).toHaveProperty('disabled',false));
 expect(calls('native_media_index_set')).toEqual([]);
 fireEvent.click(details.getByRole('button',{name:'Rate 4 of 5 stars'}));
 await waitFor(()=>expect(details.getByText('4 of 5')).toBeTruthy());
 expect(details.getByRole('button',{name:'Rate 3 of 5 stars'}).getAttribute('aria-pressed')).toBe('true');
 fireEvent.change(details.getByRole('textbox',{name:'Add tags'}),{target:{value:' keeper ,  release  v1,keeper'}});
 fireEvent.click(details.getByRole('button',{name:'Add'}));
 await waitFor(()=>expect(details.getByRole('button',{name:'Remove tag release v1'})).toBeTruthy());
 fireEvent.click(details.getByRole('button',{name:'Remove tag keeper'}));
 await waitFor(()=>expect(details.queryByRole('button',{name:'Remove tag keeper'})).toBeNull());
 fireEvent.change(details.getByRole('textbox',{name:'Notes'}),{target:{value:'scales look right'}});
 // A rating change keeps unsaved notes.
 fireEvent.click(details.getByRole('button',{name:'Rate 2 of 5 stars'}));
 await waitFor(()=>expect(details.getByText('2 of 5')).toBeTruthy());
 expect(details.getByRole('textbox',{name:'Notes'})).toHaveProperty('value','scales look right');
 fireEvent.click(details.getByRole('button',{name:'Save notes'}));
 await waitFor(()=>expect(details.queryByRole('button',{name:'Save notes'})).toBeNull());
 // Clicking the current rating clears it.
 fireEvent.click(details.getByRole('button',{name:'Clear the rating (2 of 5 stars)'}));
 await waitFor(()=>expect(details.getByText('Unrated')).toBeTruthy());
 const path=['/env/out/raw/shot.png'];
 expect(calls('native_media_index_set')).toEqual([{change:{paths:path,rating:4}},{change:{paths:path,addTags:['keeper','release v1']}},{change:{paths:path,removeTags:['keeper']}},{change:{paths:path,rating:2}},{change:{paths:path,notes:'scales look right'}},{change:{paths:path,rating:0}}]);
 expect(calls('native_media_index_scan')).toEqual([]);
});

it('the search field and facet filters search the current folder and below through the index',async()=>{
 indexed();
 await openMedia();
 expect(calls('native_media_index_query')).toEqual([]);
 fireEvent.change(screen.getByRole('searchbox',{name:'Search'}),{target:{value:'dragon'}});
 // An incremental scan of the listed folder, then the indexed results replace the folder's files.
 expect(await screen.findByRole('button',{name:'sub/deep.png'})).toBeTruthy();
 expect(screen.queryByRole('button',{name:'shot.png'})).toBeNull();
 expect(calls('native_media_index_scan')).toEqual([{paths:['/env/out/raw'],rebuild:false}]);
 expect(calls('native_media_index_query').at(-1)).toEqual({query:{scope:'/env/out/raw',text:'dragon'}});
 const bar=within(screen.getByRole('group',{name:'Search & filter'}));
 fireEvent.change(bar.getByRole('combobox',{name:'Model'}),{target:{value:'MOSS/moss.safetensors'}});
 await waitFor(()=>expect(calls('native_media_index_query').at(-1)).toEqual({query:{scope:'/env/out/raw',text:'dragon',model:'MOSS/moss.safetensors'}}));
 expect(bar.getByRole('option',{name:'moss (1)'})).toBeTruthy();
 fireEvent.change(bar.getByRole('combobox',{name:'Rating'}),{target:{value:'0'}});
 await waitFor(()=>expect(calls('native_media_index_query').at(-1)).toEqual({query:{scope:'/env/out/raw',text:'dragon',model:'MOSS/moss.safetensors',rating:0}}));
 fireEvent.click(bar.getByRole('button',{name:'Clear filters'}));
 await waitFor(()=>expect(calls('native_media_index_query').at(-1)).toEqual({query:{scope:'/env/out/raw',text:'dragon'}}));
 fireEvent.click(bar.getByRole('button',{name:'Rebuild index'}));
 await waitFor(()=>expect(calls('native_media_index_scan').at(-1)).toEqual({paths:['/env/out/raw','/env/out','/env/in'],rebuild:true}));
 // Leaving the search returns to the folder listing.
 fireEvent.change(screen.getByRole('searchbox',{name:'Search'}),{target:{value:''}});
 expect(await screen.findByRole('button',{name:'shot.png'})).toBeTruthy();
 expect(mutations().filter(([c])=>c!=='native_media_index_scan')).toEqual([]);
});

it('Search & filter is off by default and shows facets without search text; restore asks first',async()=>{
 Object.defineProperty(HTMLDialogElement.prototype,'showModal',{configurable:true,value(this:HTMLDialogElement){this.open=true;}});
 indexed();
 await openMedia();
 const toggle=screen.getByRole('button',{name:'Search & filter'});
 expect(toggle.getAttribute('aria-pressed')).toBe('false');
 fireEvent.click(toggle);
 const bar=within(await screen.findByRole('group',{name:'Search & filter'}));
 await waitFor(()=>expect(bar.getByText('1 file(s)')).toBeTruthy());
 expect(calls('native_media_index_query').at(-1)).toEqual({query:{scope:'/env/out/raw',text:''}});
 fireEvent.click(bar.getByRole('button',{name:'Restore backup…'}));
 fireEvent.click(screen.getByRole('button',{name:'Cancel'}));
 expect(calls('native_media_index_restore')).toEqual([]);
 fireEvent.click(bar.getByRole('button',{name:'Restore backup…'}));
 fireEvent.click(screen.getByRole('button',{name:'Confirm'}));
 await waitFor(()=>expect(bar.getByRole('status').textContent).toBe('Restored 2 entries; 1 point to files that are missing.'));
 expect(calls('native_media_index_restore')).toEqual([{title:'Restore ratings, tags and notes'}]);
});

it('Rate & tag applies one change to every picked file',async()=>{
 Object.defineProperty(HTMLDialogElement.prototype,'showModal',{configurable:true,value(this:HTMLDialogElement){this.open=true;}});
 indexed();
 await openMedia();
 fireEvent.click(screen.getByRole('checkbox',{name:'Select shot.png'}));
 fireEvent.click(screen.getByRole('checkbox',{name:'Select clip.mp4'}));
 fireEvent.click(screen.getByRole('button',{name:'Rate & tag… (2)'}));
 const dialog=within(screen.getByRole('dialog',{name:'Rating and tags for 2 file(s)'}));
 expect(dialog.getByRole('button',{name:'Apply'})).toHaveProperty('disabled',true);
 fireEvent.change(dialog.getByRole('combobox',{name:'Rating'}),{target:{value:'5'}});
 fireEvent.change(dialog.getByRole('textbox',{name:'Add tags'}),{target:{value:'release'}});
 fireEvent.click(dialog.getByRole('button',{name:'Apply'}));
 await waitFor(()=>expect(screen.queryByRole('dialog',{name:'Rating and tags for 2 file(s)'})).toBeNull());
 expect(calls('native_media_index_set')).toEqual([{change:{paths:['/env/out/raw/shot.png','/env/out/raw/clip.mp4'],rating:5,addTags:['release']}}]);
 expect(screen.getByText('Updated 2 file(s).')).toBeTruthy();
});

// ── Review (L-06 M6) ─────────────────────────────────────────────────────
it('a slow rating reply for one file never shows its notes under the next file',async()=>{
 indexed();const base=vi.mocked(invoke).getMockImplementation()!;
 await base('native_media_index_set',{change:{paths:['/env/out/raw/shot.png'],notes:'notes of shot'}} as never);
 await base('native_media_index_set',{change:{paths:['/env/out/raw/clip.mp4'],notes:'notes of clip'}} as never);
 let go!:()=>void;const slow=new Promise<void>(r=>{go=r;});
 vi.mocked(invoke).mockImplementation(async(c,a)=>{if(c==='native_media_index_set'&&!(a as {change:{notes?:string}}).change.notes)await slow;return base(c,a);});
 await openMedia();fireEvent.click(screen.getByRole('button',{name:'shot.png'}));
 const region=async()=>within(await screen.findByRole('region',{name:'Rating, tags and notes'}));
 await waitFor(async()=>expect((await region()).getByRole('textbox',{name:'Notes'})).toHaveProperty('value','notes of shot'));
 fireEvent.click((await region()).getByRole('button',{name:'Rate 4 of 5 stars'}));
 fireEvent.click(screen.getByRole('button',{name:'clip.mp4'}));
 await act(async()=>{await new Promise(r=>setTimeout(r,50));go();await new Promise(r=>setTimeout(r,50));});
 expect((await region()).getByRole('textbox',{name:'Notes'})).toHaveProperty('value','notes of clip');
 expect((await region()).queryByText('4 of 5')).toBeNull(); // the rating belongs to shot.png
});
it('with the native order (a read waits for the write) the notes shown are the right file\'s',async()=>{
 indexed();const base=vi.mocked(invoke).getMockImplementation()!;
 await base('native_media_index_set',{change:{paths:['/env/out/raw/shot.png'],notes:'notes of shot'}} as never);
 await base('native_media_index_set',{change:{paths:['/env/out/raw/clip.mp4'],notes:'notes of clip'}} as never);
 // One native mutex: a set in progress makes the next get wait.
 let lock:Promise<unknown>=Promise.resolve();let go!:()=>void;const slow=new Promise<void>(r=>{go=r;});
 vi.mocked(invoke).mockImplementation((c,a)=>{
  if(c!=='native_media_index_set'&&c!=='native_media_index_get')return base(c,a);
  const before=lock;const mine=(async()=>{await before;if(c==='native_media_index_set')await slow;return base(c,a);})();lock=mine.then(()=>undefined,()=>undefined);return mine;
 });
 await openMedia();fireEvent.click(screen.getByRole('button',{name:'shot.png'}));
 const region=async()=>within(await screen.findByRole('region',{name:'Rating, tags and notes'}));
 await waitFor(async()=>expect((await region()).getByRole('textbox',{name:'Notes'})).toHaveProperty('value','notes of shot'));
 fireEvent.click((await region()).getByRole('button',{name:'Rate 4 of 5 stars'}));
 fireEvent.click(screen.getByRole('button',{name:'clip.mp4'}));
 await act(async()=>{await new Promise(r=>setTimeout(r,50));go();await new Promise(r=>setTimeout(r,200));});
 expect(document.querySelector('.library-media-name')?.textContent).toBe('clip.mp4');
 expect((await region()).getByRole('textbox',{name:'Notes'})).toHaveProperty('value','notes of clip');
});
const reviewMocks=()=>{
 indexed();
 const base=vi.mocked(invoke).getMockImplementation()!;
 let trashed:string[]=[];
 vi.mocked(invoke).mockImplementation(async(command,args)=>{
  const a=args as Record<string,unknown>;
  if(command==='native_media_trash'){trashed=[...trashed,...(a.paths as string[])];return {trashed:a.paths,failed:[],unavailable:[],errors:[],deletedVideoSourceIds:[]};}
  if(command==='native_media_trash_list')return {supported:true,entries:trashed.map((original,i)=>({id:`t${i}`,original,deleted:`2026-12-17T10:0${i}:00`,size:1,media:'image'}))};
  if(command==='native_media_trash_restore')return {restored:(a.ids as string[]).map(id=>trashed[Number(id.slice(1))]),failed:[],errors:[]};
  if(command==='native_media_star')return {oldPath:a.path,path:(a.path as string).replace('/raw/','/starred/')};
  if(command==='native_media_unstar')return {oldPath:a.path,path:(a.path as string).replace('/starred/','/raw/')};
  return base(command,args);
 });
};
const key=(k:string,init:KeyboardEventInit={})=>fireEvent.keyDown(document.activeElement??window,{key:k,...init});
const viewerName=()=>document.querySelector('.wb-viewer-name')!.textContent;

it('Review steps through the current view; keys keep, rate, star, trash and undo; nothing happens before a key',async()=>{
 reviewMocks();
 await openMedia();
 fireEvent.click(screen.getByRole('button',{name:'clip.mp4'}));
 fireEvent.click(screen.getByRole('button',{name:'Review'}));
 const dialog=await screen.findByRole('dialog',{name:'Review'});
 expect(viewerName()).toContain('2 / 2 · clip.mp4');
 expect(dialog.querySelector('video')?.muted).toBe(true);
 key('ArrowLeft');
 await waitFor(()=>expect(viewerName()).toContain('1 / 2 · shot.png'));
 expect(mutations()).toEqual([]);
 // Enter on the focused ✕ keeps instead of closing, then moves on.
 expect(document.activeElement?.getAttribute('aria-label')).toBe('Close preview');
 key('Enter');
 await waitFor(()=>expect(viewerName()).toContain('2 / 2 · clip.mp4'));
 expect(screen.getByRole('dialog',{name:'Review'})).toBeTruthy();
 key('ArrowLeft');
 await waitFor(()=>expect(within(screen.getByRole('group',{name:'Review controls'})).getByText(/Kept/)).toBeTruthy());
 key('4');
 await waitFor(()=>expect(document.querySelector('[data-review-state]')!.textContent).toContain('★★★★'));
 key('z');
 await waitFor(()=>expect(document.querySelector('[data-review-state]')!.textContent).toContain('Unrated'));
 key('f');
 await waitFor(()=>expect(screen.getByRole('status').textContent).toBe('Starred.'));
 key('z');
 await waitFor(()=>expect(screen.getByRole('status').textContent).toBe('Undone.'));
 key('Delete');
 await waitFor(()=>expect(viewerName()).toContain('1 / 1 · clip.mp4'));
 key('z');
 await waitFor(()=>expect(viewerName()).toContain('1 / 2 · shot.png'));
 const shot='/env/out/raw/shot.png';
 expect(mutations()).toEqual([
  ['native_media_index_set',{change:{paths:[shot],review:'keep'}}],
  ['native_media_index_set',{change:{paths:[shot],rating:4}}],
  ['native_media_index_set',{change:{paths:[shot],rating:0}}],
  ['native_media_star',{path:shot}],
  ['native_media_unstar',{path:'/env/out/starred/shot.png'}],
  ['native_media_trash',{paths:[shot]}],
 ]);
 expect(vi.mocked(invoke).mock.calls.filter(([c])=>c==='native_media_trash_restore')).toEqual([['native_media_trash_restore',{ids:['t0']}]]);
 key('Escape');
 await waitFor(()=>expect(screen.queryByRole('dialog',{name:'Review'})).toBeNull());
 expect(within(screen.getByRole('complementary',{name:'Media details'})).getByRole('heading',{name:'shot.png'})).toBeTruthy();
});

it('Review toggles are off by default and remembered; Videos only and Info; typing in notes does not trigger keys',async()=>{
 reviewMocks();
 await openMedia();
 const open=screen.getByRole('button',{name:'Review'});
 await waitFor(()=>expect(open).toHaveProperty('disabled',false));
 fireEvent.click(open);
 await screen.findByRole('dialog',{name:'Review'});
 const controls=within(screen.getByRole('group',{name:'Review controls'}));
 for(const name of ['Loop','Sound','Videos only','Info'])expect(controls.getByRole('button',{name}).getAttribute('aria-pressed')).toBe('false');
 fireEvent.click(controls.getByRole('button',{name:'Videos only'}));
 await waitFor(()=>expect(viewerName()).toContain('1 / 1 · clip.mp4'));
 fireEvent.click(controls.getByRole('button',{name:'Loop'}));
 expect(document.querySelector('.wb-viewer video')?.hasAttribute('loop')).toBe(true);
 key('i');
 const info=within(await screen.findByRole('region',{name:'Rating, tags and notes'}));
 const notes=info.getByRole('textbox',{name:'Notes'});
 fireEvent.keyDown(notes,{key:'4'});fireEvent.keyDown(notes,{key:'Delete'});
 expect(mutations()).toEqual([]);
 expect(localStorage.getItem('deas.pref.media.review.videosOnly')).toBe('true');
 expect(localStorage.getItem('deas.pref.media.review.loop')).toBe('true');
 expect(localStorage.getItem('deas.pref.media.review.info')).toBe('true');
});

it('Review selected covers only the picked files; trash with no drive trash deletes nothing',async()=>{
 reviewMocks();
 const base=vi.mocked(invoke).getMockImplementation()!;
 vi.mocked(invoke).mockImplementation(async(command,args)=>command==='native_media_trash'?{trashed:[],failed:[],unavailable:(args as {paths:string[]}).paths,errors:[],deletedVideoSourceIds:[]}:base(command,args));
 await openMedia();
 fireEvent.click(screen.getByRole('checkbox',{name:'Select clip.mp4'}));
 fireEvent.click(screen.getByRole('button',{name:'Review selected (1)'}));
 await screen.findByRole('dialog',{name:'Review'});
 expect(viewerName()).toContain('1 / 1 · clip.mp4');
 key('Delete');
 await waitFor(()=>expect(screen.getByRole('alert').textContent).toBe('This drive has no trash, so nothing was deleted. Use Delete… in the browser to delete permanently.'));
 expect(viewerName()).toContain('1 / 1 · clip.mp4');
 expect(vi.mocked(invoke).mock.calls.filter(([c])=>c==='native_media_delete')).toEqual([]);
});

it('privacy blur is off by default, shared and remembered',async()=>{
 indexed();
 await openMedia();
 const library=document.querySelector('[data-library-media] .media-library')!;
 const toggle=screen.getByRole('button',{name:'Privacy blur'});
 expect(toggle.getAttribute('aria-pressed')).toBe('false');
 expect(library.classList.contains('is-blurred')).toBe(false);
 fireEvent.click(toggle);
 expect(library.classList.contains('is-blurred')).toBe(true);
 expect(document.querySelector('[data-library-media-details]')!.classList.contains('is-blurred')).toBe(true);
 expect(localStorage.getItem('deas.pref.media.privacyBlur')).toBe('true');
});

it('Send to TVE Finish hands only the picked videos over, from the selection bar and the tile menu',async()=>{
 indexed();
 await openMedia();
 const sent:unknown[]=[];const listen=(e:Event)=>sent.push((e as CustomEvent).detail);window.addEventListener('deas:send-to-tve-finish',listen);
 try{
  fireEvent.click(screen.getByRole('checkbox',{name:'Select shot.png'}));
  expect(screen.getByRole('button',{name:'Send to TVE Finish (0)'})).toHaveProperty('disabled',true);
  fireEvent.click(screen.getByRole('checkbox',{name:'Select clip.mp4'}));
  fireEvent.click(screen.getByRole('button',{name:'Send to TVE Finish (1)'}));
  fireEvent.contextMenu(screen.getByRole('button',{name:'clip.mp4'}));
  fireEvent.click(screen.getByRole('menuitem',{name:'Send to TVE Finish'}));
  const clip={name:'clip.mp4',src:'asset://localhost//env/out/raw/clip.mp4',media:'video',path:'/env/out/raw/clip.mp4'};
  expect(sent).toEqual([[clip],[clip]]);
  expect(mutations()).toEqual([]);
 }finally{window.removeEventListener('deas:send-to-tve-finish',listen);}
});
it('offers Top rated sort in the native app and loads ratings for the visible paths',async()=>{
const base=vi.mocked(invoke).getMockImplementation()!;
vi.mocked(invoke).mockImplementation(async(command,args)=>{
if(command==='native_media_index_get')return (args as {paths:string[]}).paths.map(p=>({path:p,rating:p.endsWith('b.png')?5:null,tags:[],notes:''}));
return base(command,args);
});
await openMedia();
const select=document.querySelector('[data-dock-sort]') as HTMLSelectElement;
expect(select).toBeTruthy();
expect([...select.querySelectorAll('option')].map(o=>o.value)).toContain('rating');
fireEvent.change(select,{target:{value:'rating'}});
await waitFor(()=>expect(calls('native_media_index_get').length).toBeGreaterThan(0));
expect(calls('native_media_index_get')[0]).toEqual({paths:['/env/out/raw/shot.png','/env/out/raw/clip.mp4']});
});

// ── Release records and provenance (PLAN L-07 F5/F6) ─────────────────────
const releasePath='/env/out/raw/shot.png';
const mockReleaseIndex=(item:Record<string,unknown>)=>{
 const base=vi.mocked(invoke).getMockImplementation()!;
 vi.mocked(invoke).mockImplementation(async(command,args)=>{
  if(command==='native_media_index_get')return (args as {paths:string[]}).paths.map(p=>p===releasePath?item:{path:p,rating:null,tags:[],notes:''});
  if(command==='native_media_index_set')return (args as {paths:string[]}).paths.map(p=>({path:p,rating:null,tags:[],notes:'',releases:[],sources:[],uses:[]}));
  return base(command,args);
 });
};

it('details pane shows a release and removing it sends removeRelease',async()=>{
 mockReleaseIndex({path:releasePath,rating:null,tags:[],notes:'',releases:[{platform:'Civitai',url:'https://civitai.com/models/1',posted:'2026-12-01',note:'first'}],sources:[],uses:[]});
 render(<I18nProvider><IndexDetails path={releasePath}/></I18nProvider>);
 const release=within(await screen.findByRole('region',{name:'Posted on'}));
 expect(release.getByText('Civitai')).toBeTruthy();
 expect(release.getByText('2026-12-01')).toBeTruthy();
 expect(release.getByText('first')).toBeTruthy();
 // The link is shown and copyable, never opened inside the app window.
 expect(release.getByText('https://civitai.com/models/1')).toBeTruthy();
 expect(release.queryByRole('link')).toBeNull();
 fireEvent.click(release.getByRole('button',{name:'Remove the Civitai record'}));
 await waitFor(()=>expect(calls('native_media_index_set')).toEqual([{change:{paths:[releasePath],removeRelease:'Civitai'}}]));
});

it('submitting the release form sends change.release with the typed url',async()=>{
 mockReleaseIndex({path:releasePath,rating:null,tags:[],notes:'',releases:[],sources:[],uses:[]});
 render(<I18nProvider><IndexDetails path={releasePath}/></I18nProvider>);
 await screen.findByRole('region',{name:'Posted on'});
 const formEl=(document.querySelector('[data-media-release-form]') as HTMLFormElement)!;
 expect(formEl).toBeTruthy();
 await waitFor(()=>expect(within(formEl).getByRole('button',{name:'Record post'})).toHaveProperty('disabled',false));
 fireEvent.change(within(formEl).getByRole('textbox',{name:'Post link'}),{target:{value:'https://example.com/post/42'}});
 fireEvent.click(within(formEl).getByRole('button',{name:'Record post'}));
 await waitFor(()=>expect(calls('native_media_index_set')).toHaveLength(1));
 const change=(calls('native_media_index_set')[0] as {change:{release:{platform:string;url:string;posted:string;note:string}}}).change;
 expect(change.release.platform).toBe('Civitai');
 expect(change.release.url).toBe('https://example.com/post/42');
 expect(change.release.posted).toMatch(/^\d{4}-\d{2}-\d{2}$/);
});

// ── Metadata overrides (PLAN L-07 F9) ─────────────────────────────────────
it('details pane marks an edited value and removing it sends clearOverride',async()=>{
 mockReleaseIndex({path:releasePath,rating:null,tags:[],notes:'',releases:[],sources:[],uses:[],overrides:{model:'suno-v4'}});
 render(<I18nProvider><IndexDetails path={releasePath}/></I18nProvider>);
 const box=within(await screen.findByRole('region',{name:'Edited metadata'}));
 expect(box.getByText('suno-v4')).toBeTruthy();
 expect(box.getByText('edited')).toBeTruthy();
 fireEvent.click(box.getByRole('button',{name:'Remove the edited Model'}));
 await waitFor(()=>expect(calls('native_media_index_set')).toEqual([{change:{paths:[releasePath],clearOverride:'model'}}]));
});

it('the edit form sends setOverride for the chosen field and prefills an existing value',async()=>{
 mockReleaseIndex({path:releasePath,rating:null,tags:[],notes:'',releases:[],sources:[],uses:[],overrides:{family:'suno'}});
 render(<I18nProvider><IndexDetails path={releasePath}/></I18nProvider>);
 await screen.findByRole('region',{name:'Edited metadata'});
 const formEl=document.querySelector('[data-media-override-form]') as HTMLFormElement;
 const form=within(formEl);
 const save=()=>form.getByRole('button',{name:'Save'}) as HTMLButtonElement;
 expect(save().disabled).toBe(true);
 fireEvent.change(form.getByRole('combobox',{name:'Field'}),{target:{value:'family'}});
 expect((form.getByRole('textbox',{name:'Value'}) as HTMLInputElement).value).toBe('suno');
 fireEvent.change(form.getByRole('combobox',{name:'Field'}),{target:{value:'prompt'}});
 fireEvent.change(form.getByRole('textbox',{name:'Value'}),{target:{value:'late night synthwave'}});
 await waitFor(()=>expect(save().disabled).toBe(false));
 fireEvent.click(save());
 await waitFor(()=>expect(calls('native_media_index_set')).toEqual([{change:{paths:[releasePath],setOverride:{key:'prompt',value:'late night synthwave'}}}]));
});

it('Made from lists a source and clicking it calls onOpen with its path',async()=>{
 mockReleaseIndex({path:releasePath,rating:null,tags:[],notes:'',releases:[],sources:[{path:'/env/in/base.png',kind:'finish'}],uses:[]});
 const onOpen=vi.fn();
 render(<I18nProvider><IndexDetails path={releasePath} onOpen={onOpen}/></I18nProvider>);
 const sources=await screen.findByText('Made from');
 expect(sources).toBeTruthy();
 const box=document.querySelector('[data-media-sources]')!;
 expect(within(box as HTMLElement).getByText('TVE Finish')).toBeTruthy();
 fireEvent.click(within(box as HTMLElement).getByRole('button',{name:/base\.png/}));
 expect(onOpen).toHaveBeenCalledWith('/env/in/base.png');
});

it('IndexBar posted facet: Not posted keeps posted:"" and Any removes it',async()=>{
 const onFilters=vi.fn();
 const result={entries:[],total:0,truncated:false,facets:facets()} as unknown as IndexResult;
 const {container,rerender}=render(<I18nProvider><IndexBar result={result} filters={{}} onFilters={onFilters} progress={null} busy={false} onRescan={vi.fn()} onRebuild={vi.fn()} onRestore={vi.fn()} onCancel={vi.fn()} note={null}/></I18nProvider>);
 const select=()=>container.querySelector('[data-media-facet="posted"]') as HTMLSelectElement;
 expect(select()).toBeTruthy();
 expect([...select().querySelectorAll('option')].map(o=>o.value)).toEqual(['','\u2205none','Civitai']);
 expect([...select().querySelectorAll('option')].map(o=>o.textContent)).toEqual(['Any','Not posted (1)','Civitai (1)']);
 fireEvent.change(select(),{target:{value:'\u2205none'}});
 expect(onFilters).toHaveBeenCalledWith({posted:''});
 onFilters.mockClear();
 rerender(<I18nProvider><IndexBar result={result} filters={{posted:''}} onFilters={onFilters} progress={null} busy={false} onRescan={vi.fn()} onRebuild={vi.fn()} onRestore={vi.fn()} onCancel={vi.fn()} note={null}/></I18nProvider>);
 expect(select().value).toBe('\u2205none');
 fireEvent.change(select(),{target:{value:''}});
 expect(onFilters).toHaveBeenCalledWith({});
});

it('a release request made before Library → Media mounts selects the file on mount',async()=>{
 mockReleaseIndex({path:releasePath,rating:null,tags:[],notes:'',releases:[],sources:[],uses:[]});
 openRelease(releasePath);
 await openMedia();
 await waitFor(()=>expect(document.querySelector('[data-media-release]')).toBeTruthy());
 const details=within(screen.getByRole('complementary',{name:'Media details'}));
 expect(details.getByRole('heading',{name:'shot.png'})).toBeTruthy();
 expect(takePendingRelease()).toBeNull();
});

it('a release request while Library → Media is open selects the file',async()=>{
 mockReleaseIndex({path:releasePath,rating:null,tags:[],notes:'',releases:[],sources:[],uses:[]});
 await openMedia();
 expect(screen.getByText('Select a file to preview it, read its metadata and star or export it.')).toBeTruthy();
 act(()=>{openRelease(releasePath);});
 await waitFor(()=>expect(document.querySelector('[data-media-release]')).toBeTruthy());
 const details=within(screen.getByRole('complementary',{name:'Media details'}));
 expect(details.getByRole('heading',{name:'shot.png'})).toBeTruthy();
 expect(takePendingRelease()).toBeNull();
});

it('Compare and Assemble take the picked videos: exactly two to compare, two or more to assemble',async()=>{
 const base=vi.mocked(invoke).getMockImplementation()!;
 vi.mocked(invoke).mockImplementation(async(command,args)=>command==='native_media_list'?{...listing((args as {path:string}).path),entries:[file('/env/out/raw/shot.png'),...['a','b','c'].map(n=>({...file(`/env/out/raw/${n}.mp4`),media:'video' as const}))]}:base(command,args));
 const asked:VideoToolRequest[]=[];const hear=(e:Event)=>{asked.push((e as CustomEvent<VideoToolRequest>).detail);};
 window.addEventListener(OPEN_VIDEO_TOOL,hear);
 try{
  await openMedia();
  const pick=(name:string)=>fireEvent.click(screen.getByRole('checkbox',{name:`Select ${name}`}));
  const button=(name:string)=>screen.getByRole('button',{name}) as HTMLButtonElement;
  pick('shot.png');pick('a.mp4');
  expect(button('Compare the two').disabled).toBe(true);expect(button('Assemble (1)').disabled).toBe(true);
  pick('b.mp4');
  fireEvent.click(button('Compare the two'));
  expect(asked.at(-1)).toMatchObject({tool:'compare',items:[{path:'/env/out/raw/a.mp4'},{path:'/env/out/raw/b.mp4'}]});
  pick('c.mp4');
  expect(button('Compare the two').disabled).toBe(true);
  fireEvent.click(button('Assemble (3)'));
  expect(asked.at(-1)?.tool).toBe('assemble');expect(asked.at(-1)?.items).toHaveLength(3);
  // One video from its menu opens as A; the other one is chosen in the window.
  fireEvent.contextMenu(screen.getByRole('button',{name:'c.mp4'}));
  fireEvent.click(screen.getByRole('menuitem',{name:'Compare videos…'}));
  expect(asked.at(-1)).toMatchObject({tool:'compare',items:[{path:'/env/out/raw/c.mp4'}]});
  expect(mutations()).toEqual([]);
 }finally{window.removeEventListener(OPEN_VIDEO_TOOL,hear);}
});
it.each([false,true])('on Windows, undo after a delete skips the deleted file and reaches the file before it (starred first: %s)',async starred=>{
 reviewMocks();const base=vi.mocked(invoke).getMockImplementation()!;const gone=new Set<string>();
 vi.mocked(invoke).mockImplementation(async(c,a)=>{
  if(c==='native_media_trash_list')return {supported:false,entries:[]};
  if(c==='native_media_trash')for(const path of (a as {paths:string[]}).paths)gone.add(path);
  // Native refuses a file that is not there.
  if(c==='native_media_index_set'&&(a as {change:{paths:string[]}}).change.paths.some(path=>gone.has(path)||(starred&&path==='/env/out/raw/shot.png')&&gone.size))throw 'Not a readable file';
  return base(c,a);
 });
 await openMedia();fireEvent.click(screen.getByRole('button',{name:'clip.mp4'}));fireEvent.click(screen.getByRole('button',{name:'Review'}));
 await screen.findByRole('dialog',{name:'Review'});
 const settle=()=>act(async()=>{await new Promise(r=>setTimeout(r,120));});
 const written=()=>calls('native_media_index_set').map(a=>(a as {change:{paths:string[];rating?:number}}).change);
 // Rate one file, go to the other one, rate it, maybe star it, delete it.
 expect(viewerName()).toContain('clip.mp4');key('3');await settle();
 key('ArrowLeft');await settle();
 expect(viewerName()).toContain('shot.png');key('4');await settle();
 if(starred){key('f');await settle();}
 key('Delete');await settle();expect(calls('native_media_trash')).toHaveLength(1);expect(written()).toHaveLength(2);
 key('z');await settle(); // the note: restore it from the Recycle Bin
 key('z');await settle();
 expect(written().slice(2)).toEqual([{paths:['/env/out/raw/clip.mp4'],rating:0}]);
 expect(calls('native_media_unstar')).toHaveLength(0);
 key('z');await settle();expect(document.body.textContent).toContain('Nothing to undo');
});
