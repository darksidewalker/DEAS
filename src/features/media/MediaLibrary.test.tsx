import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { invoke, isTauri } from '@tauri-apps/api/core';
import { MediaLibrary } from './MediaLibrary';
import { I18nProvider } from '../../i18n/I18nProvider';
import type { MediaEntry } from '../../lib/media';
vi.mock('@tauri-apps/api/core',()=>({invoke:vi.fn(),isTauri:vi.fn(()=>false),convertFileSrc:(p:string)=>`asset://localhost/${p}`}));
const {nativeDrop}=vi.hoisted(()=>({nativeDrop:vi.fn(async(_callback:unknown)=>()=>{})}));
vi.mock('@tauri-apps/api/webview',()=>({getCurrentWebview:()=>({onDragDropEvent:nativeDrop})}));
beforeEach(()=>{localStorage.clear();localStorage.setItem('deas.locale.v1','en');});
afterEach(()=>{cleanup();vi.restoreAllMocks();vi.resetAllMocks();vi.unstubAllGlobals();});
const entry=(name:string,kind:MediaEntry['kind'],media:MediaEntry['media']=null,symlink=false,modified=1):MediaEntry=>({name,path:`/home/u/${name}`,kind,symlink,media,size:1,modified});
const home={path:'/home/u',parent:'/home',entries:[entry('shots','directory',null,true),entry('a.png','file','image'),entry('notes.txt','file')],truncated:false};
const shots={path:'/home/u/shots',parent:'/home/u',entries:[entry('clip.mp4','file','video')],truncated:true};
const mount=(onSelect=vi.fn())=>{render(<I18nProvider><MediaLibrary selected={null} onSelect={onSelect}/></I18nProvider>);return onSelect;};
/** Listing calls only: image tiles additionally ask `native_media_thumbnail`. */
const mockMediaInvoke=(implementation:(command:string,args?:unknown)=>Promise<unknown>)=>vi.mocked(invoke).mockImplementation(async(command,args)=>command==='native_media_star_status'?{starred:false,unavailable:'Fixture: unmanaged media'}:command==='native_media_star_notice'?null:implementation(command,args));
const rootButton=(name:string)=>within(screen.getByRole('group',{name:'Environment folders'})).getByRole('button',{name});
const rootListing=(path:string)=>({path,parent:path.replace(/[\\/][^\\/]+$/,''),entries:['raw','starred'].map(name=>({...entry(name,'directory'),path:path+'/'+name})),truncated:false});
const lists=()=>vi.mocked(invoke).mock.calls.filter(([c])=>c==='native_media_list').map(([,a])=>a);
const visibleDropBox=(box:Element)=>vi.spyOn(box,'getBoundingClientRect').mockReturnValue({left:10,top:10,right:110,bottom:110,width:100,height:100,x:10,y:10,toJSON:()=>({})});
// Delete goes to the OS trash by default; permanent deletion is checked separately below.
const deleteCalls=()=>vi.mocked(invoke).mock.calls.filter(([command])=>command==='native_media_trash');
const permanentCalls=()=>vi.mocked(invoke).mock.calls.filter(([command])=>command==='native_media_delete');
async function deletionFixture(result?:{deleted:string[];failed:string[];errors?:string[];unavailable?:string[]}|Error){
 vi.mocked(isTauri).mockReturnValue(true);
 Object.defineProperty(HTMLDialogElement.prototype,'showModal',{configurable:true,value(this:HTMLDialogElement){this.open=true;}});
 const files=['a.png','b.jpg'].map(name=>({...entry(name,'file','image'),path:'/owned/raw/'+name}));
 mockMediaInvoke(async(command,args)=>{
  if(command==='native_media_trash'){if(result instanceof Error)throw result;return result?{trashed:result.deleted,failed:result.failed,unavailable:result.unavailable??[],errors:result.errors??[],deletedVideoSourceIds:[]}:{trashed:(args as {paths:string[]}).paths,failed:[],unavailable:[],errors:[],deletedVideoSourceIds:[]};}
  if(command==='native_media_delete')return {deleted:(args as {paths:string[]}).paths,failed:[]};
  return command==='native_media_list'?{path:'/owned/raw',parent:'/owned',entries:files,truncated:false}:'/cache/t.png';
 });
 const select=vi.fn();render(<I18nProvider><MediaLibrary selected={null} onSelect={select} roots={{output:'/owned'}}/></I18nProvider>);
 await screen.findByRole('button',{name:'a.png'});return select;
}
it('right-click deletion requires confirmation, cancel is inert and success removes only that file',async()=>{
 await deletionFixture();
 const ask=()=>{fireEvent.contextMenu(screen.getByRole('button',{name:'a.png'}));fireEvent.click(screen.getByRole('menuitem',{name:'Delete…'}));};
 ask();expect(deleteCalls()).toHaveLength(0);expect(screen.getByRole('dialog').textContent).toContain('Move 1 file(s) to the trash?');
 fireEvent.click(screen.getByRole('button',{name:'Cancel'}));expect(deleteCalls()).toHaveLength(0);expect(screen.getByRole('button',{name:'a.png'})).toBeTruthy();
 ask();fireEvent.click(document.querySelector('[data-confirm-dialog]')!);
 await waitFor(()=>expect(screen.queryByRole('button',{name:'a.png'})).toBeNull());
 expect(screen.getByRole('button',{name:'b.jpg'})).toBeTruthy();expect(deleteCalls()).toEqual([['native_media_trash',{paths:['/owned/raw/a.png']}]]);expect(permanentCalls()).toEqual([]);
 expect(screen.getByRole('status').textContent).toContain('Moved 1 file(s) to the trash.');
});
it('bulk selection does not preview files and deletes the confirmed set in one request',async()=>{
 const select=await deletionFixture();fireEvent.click(screen.getByRole('button',{name:'Select files'}));
 fireEvent.click(screen.getByLabelText('Select a.png'));fireEvent.click(screen.getByRole('button',{name:'b.jpg'}));expect(select).not.toHaveBeenCalled();
 expect(screen.getByText('2 selected')).toBeTruthy();fireEvent.click(screen.getByRole('button',{name:'Delete selected…'}));expect(deleteCalls()).toHaveLength(0);
 expect(screen.getByRole('dialog').textContent).toContain('b.jpg');fireEvent.click(document.querySelector('[data-confirm-dialog]')!);
 await waitFor(()=>expect(deleteCalls()).toHaveLength(1));expect(deleteCalls()[0][1]).toEqual({paths:['/owned/raw/a.png','/owned/raw/b.jpg']});
 await waitFor(()=>expect(screen.queryByRole('button',{name:'a.png'})).toBeNull());expect(screen.queryByRole('button',{name:'b.jpg'})).toBeNull();
});
it('bulk partial failures retain unsuccessful selections and never hide files on rejected deletion',async()=>{
 await deletionFixture({deleted:['/owned/raw/a.png'],failed:['/owned/raw/b.jpg'],errors:['restore could not complete; recovery: /owned/raw/.deas-delete-fixture/media']});fireEvent.click(screen.getByRole('button',{name:'Select files'}));fireEvent.click(screen.getByRole('button',{name:'Select all'}));
 fireEvent.click(screen.getByRole('button',{name:'Delete selected…'}));fireEvent.click(document.querySelector('[data-confirm-dialog]')!);
 await waitFor(()=>expect(screen.getByRole('alert').textContent).toContain('1 file(s) could not be deleted'));
 expect(screen.getByRole('alert').textContent).toContain('recovery: /owned/raw/.deas-delete-fixture/media');
 expect(screen.getByLabelText('Select b.jpg')).toHaveProperty('checked',true);expect(screen.queryByRole('button',{name:'a.png'})).toBeNull();
 cleanup();await deletionFixture(new Error('Wait for native generation to finish before deleting media'));
 fireEvent.contextMenu(screen.getByRole('button',{name:'a.png'}));fireEvent.click(screen.getByRole('menuitem',{name:'Delete…'}));fireEvent.click(document.querySelector('[data-confirm-dialog]')!);
 await waitFor(()=>expect(screen.getByRole('alert').textContent).toContain('Wait for native generation'));expect(screen.getByRole('button',{name:'a.png'})).toBeTruthy();
});
it('permanent deletion is an explicit option, and files without a trash ask again before permanent deletion',async()=>{
 await deletionFixture({deleted:['/owned/raw/a.png'],failed:[],unavailable:['/owned/raw/b.jpg']});
 fireEvent.click(screen.getByRole('button',{name:'Select files'}));fireEvent.click(screen.getByRole('button',{name:'Select all'}));
 fireEvent.click(screen.getByRole('button',{name:'Delete selected…'}));
 fireEvent.click(document.querySelector('[data-confirm-dialog]')!);
 // b.jpg had no trash: a second, separate confirmation lists it; Cancel keeps it.
 await waitFor(()=>expect(screen.getByRole('dialog').textContent).toContain('There is no trash on the drive of 1 file(s)'));
 expect(screen.getByRole('dialog').textContent).toContain('b.jpg');expect(permanentCalls()).toEqual([]);
 fireEvent.click(screen.getByRole('button',{name:'Cancel'}));expect(permanentCalls()).toEqual([]);
 expect(screen.getByLabelText('Select b.jpg')).toHaveProperty('checked',true);
 // The permanent option starts unticked on every confirmation.
 fireEvent.click(screen.getByRole('button',{name:'Delete selected…'}));
 fireEvent.click(screen.getByRole('checkbox',{name:'Delete permanently instead (cannot be undone)'}));fireEvent.click(screen.getByRole('button',{name:'Cancel'}));
 fireEvent.click(screen.getByRole('button',{name:'Delete selected…'}));
 expect(screen.getByRole('checkbox',{name:'Delete permanently instead (cannot be undone)'})).toHaveProperty('checked',false);
 fireEvent.click(screen.getByRole('button',{name:'Cancel'}));
 // Ticking "Delete permanently instead" switches the confirmation and the command.
 fireEvent.click(screen.getByRole('button',{name:'Delete selected…'}));
 fireEvent.click(screen.getByRole('checkbox',{name:'Delete permanently instead (cannot be undone)'}));
 expect(screen.getByRole('dialog').textContent).toContain('Permanently delete 1 file(s)?');
 fireEvent.click(document.querySelector('[data-confirm-dialog]')!);
 await waitFor(()=>expect(permanentCalls()).toEqual([['native_media_delete',{paths:['/owned/raw/b.jpg']}]]));
 expect(deleteCalls()).toHaveLength(1);
});
it('bulk star moves each Output file, re-lists once, reports failures and keeps them selected',async()=>{
 vi.mocked(isTauri).mockReturnValue(true);
 const files=['a.png','b.jpg'].map(name=>({...entry(name,'file','image'),path:'/owned/raw/'+name}));
 const moves:unknown[]=[];window.addEventListener('deas-media-relocated',e=>moves.push((e as CustomEvent).detail));
 mockMediaInvoke(async(command,args)=>{
  if(command==='native_media_star'){const path=(args as {path:string}).path;if(path.endsWith('b.jpg'))throw new Error('Wait for native generation to finish before moving media');return {oldPath:path,path:path.replace('/raw/','/starred/')};}
  return command==='native_media_list'?{path:'/owned/raw',parent:'/owned',entries:files,truncated:false}:'/cache/t.png';
 });
 render(<I18nProvider><MediaLibrary selected={null} onSelect={vi.fn()} roots={{output:'/owned'}}/></I18nProvider>);
 await screen.findByRole('button',{name:'a.png'});
 const rawLists=()=>lists().filter(a=>(a as {path:string;depth:number}).path==='/owned/raw'&&(a as {depth:number}).depth===3).length;
 fireEvent.click(screen.getByRole('button',{name:'Select files'}));fireEvent.click(screen.getByRole('button',{name:'Select all'}));
 expect(screen.getByRole('button',{name:'Unstar (0)'})).toHaveProperty('disabled',true);
 const before=rawLists();fireEvent.click(screen.getByRole('button',{name:'Star (2)'}));
 await waitFor(()=>expect(screen.getByRole('status').textContent).toContain('Starred 1 file(s).'));
 expect(vi.mocked(invoke).mock.calls.filter(([c])=>c==='native_media_star').map(([,a])=>a)).toEqual([{path:'/owned/raw/a.png'},{path:'/owned/raw/b.jpg'}]);
 expect(moves).toEqual([{oldPath:'/owned/raw/a.png',path:'/owned/starred/a.png',starred:true}]);
 await waitFor(()=>expect(rawLists()).toBe(before+1));
 expect(screen.getByRole('alert').textContent).toContain('1 file(s) could not be processed');expect(screen.getByRole('alert').textContent).toContain('b.jpg: Error: Wait for native generation');
 expect(screen.getByLabelText('Select b.jpg')).toHaveProperty('checked',true);expect(screen.getByLabelText('Select a.png')).toHaveProperty('checked',false);
});
it('bulk export asks the native folder dialog once for Output files only; cancel reports nothing',async()=>{
 vi.mocked(isTauri).mockReturnValue(true);
 const files=['a.png','b.mp4'].map(name=>({...entry(name,'file',name.endsWith('mp4')?'video':'image'),path:'/owned/raw/'+name}));
 let reply:unknown={folder:'/exports',exported:[{source:'/owned/raw/a.png',path:'/exports/a-clean.png',size:5}],failed:[{source:'/owned/raw/b.mp4',error:'FFmpeg missing'}]};
 mockMediaInvoke(async command=>command==='native_media_export_clean_many'?reply:command==='native_media_list'?{path:'/owned/raw',parent:'/owned',entries:files,truncated:false}:'/cache/t.png');
 render(<I18nProvider><MediaLibrary selected={null} onSelect={vi.fn()} roots={{output:'/owned',input:'/in'}}/></I18nProvider>);
 await screen.findByRole('button',{name:'a.png'});
 fireEvent.click(screen.getByRole('button',{name:'Select files'}));fireEvent.click(screen.getByRole('button',{name:'Select all'}));
 fireEvent.click(screen.getByRole('button',{name:'Export without metadata (2)…'}));
 await waitFor(()=>expect(screen.getByRole('status').textContent).toContain('Exported 1 file(s) without metadata to /exports.'));
 expect(screen.getByRole('alert').textContent).toContain('b.mp4: FFmpeg missing');
 const calls=vi.mocked(invoke).mock.calls.filter(([c])=>c==='native_media_export_clean_many');
 expect(calls).toEqual([['native_media_export_clean_many',{paths:['/owned/raw/a.png','/owned/raw/b.mp4'],title:'Export without metadata into folder'}]]);
 expect(vi.mocked(invoke).mock.calls.some(([c])=>c==='native_media_star'||c==='native_media_delete')).toBe(false);
 reply=null;fireEvent.click(screen.getByRole('button',{name:'Export without metadata (2)…'}));
 await waitFor(()=>expect(vi.mocked(invoke).mock.calls.filter(([c])=>c==='native_media_export_clean_many')).toHaveLength(2));
 await waitFor(()=>expect(screen.queryByRole('status')).toBeNull());expect(screen.queryByRole('alert')).toBeNull();
});
const organizeFixture=async(reply:(command:string,args:Record<string,unknown>)=>unknown)=>{
 vi.mocked(isTauri).mockReturnValue(true);
 Object.defineProperty(HTMLDialogElement.prototype,'showModal',{configurable:true,value(this:HTMLDialogElement){this.open=true;}});
 const files=['a.png','b.jpg'].map(name=>({...entry(name,'file','image'),path:'/owned/raw/'+name}));
 const dirs=[{...entry('Portraits','directory'),path:'/owned/raw/Portraits'}];
 mockMediaInvoke(async(command,args)=>{
  const answer=reply(command,args as Record<string,unknown>);if(answer!==undefined)return answer;
  if(command==='native_media_list'){const path=(args as {path:string}).path;return path==='/owned'?{path,parent:'/',entries:['raw','starred'].map(n=>({...entry(n,'directory'),path:'/owned/'+n})),truncated:false}:{path,parent:'/owned',entries:path==='/owned/raw'?[...dirs,...files]:[],truncated:false};}
  return '/cache/t.png';
 });
 render(<I18nProvider><MediaLibrary selected={null} onSelect={vi.fn()} roots={{output:'/owned',input:'/in'}}/></I18nProvider>);
 await screen.findByRole('button',{name:'a.png'});
};
const calls=(name:string)=>vi.mocked(invoke).mock.calls.filter(([c])=>c===name).map(([,a])=>a);
it('bulk Move to… sends the selection to one folder, can create a subfolder first and reports failures',async()=>{
 const moves:unknown[]=[];const listen=(e:Event)=>moves.push((e as CustomEvent).detail);window.addEventListener('deas-media-relocated',listen);
 try{
  await organizeFixture(command=>command==='native_media_folder_create'?'/owned/raw/Portraits/Best':command==='native_media_move'?{moved:[{oldPath:'/owned/raw/a.png',path:'/owned/raw/Portraits/Best/a.png',starred:false}],failed:[{path:'/owned/raw/b.jpg',error:'sidecar'}]}:undefined);
  fireEvent.click(screen.getByRole('button',{name:'Select files'}));fireEvent.click(screen.getByRole('button',{name:'Select all'}));
  fireEvent.click(screen.getByRole('button',{name:'Move to… (2)'}));
  const dialog=screen.getByRole('dialog',{name:'Move 2 file(s)'});
  expect(within(dialog).getAllByRole('option').map(o=>o.textContent)).toEqual(['Output','Output / Portraits','Starred']);
  fireEvent.change(within(dialog).getByLabelText('Destination folder'),{target:{value:'/owned/raw/Portraits'}});
  fireEvent.change(within(dialog).getByLabelText('New subfolder inside it (optional)'),{target:{value:'.bad'}});
  expect(within(dialog).getByRole('button',{name:'Move'})).toHaveProperty('disabled',true);
  fireEvent.change(within(dialog).getByLabelText('New subfolder inside it (optional)'),{target:{value:'Best'}});
  fireEvent.click(within(dialog).getByRole('button',{name:'Move'}));
  await waitFor(()=>expect(screen.getByRole('status').textContent).toContain('Moved 1 file(s).'));
  expect(calls('native_media_folder_create')).toEqual([{parent:'/owned/raw/Portraits',name:'Best'}]);
  expect(calls('native_media_move')).toEqual([{paths:['/owned/raw/a.png','/owned/raw/b.jpg'],folder:'/owned/raw/Portraits/Best'}]);
  expect(moves).toEqual([{oldPath:'/owned/raw/a.png',path:'/owned/raw/Portraits/Best/a.png',starred:false}]);
  expect(screen.getByRole('alert').textContent).toContain('b.jpg: sidecar');
  expect(screen.getByLabelText('Select b.jpg')).toHaveProperty('checked',true);
 }finally{window.removeEventListener('deas-media-relocated',listen);}
});
it('dragging a picked tile onto a folder moves the whole selection; fixed bases only take drops',async()=>{
 await organizeFixture(command=>command==='native_media_move'?{moved:[],failed:[]}:undefined);
 fireEvent.click(screen.getByRole('button',{name:'Select files'}));fireEvent.click(screen.getByRole('button',{name:'Select all'}));
 const store=new Map<string,string>();
 const dataTransfer={types:[] as string[],setData:(k:string,v:string)=>{store.set(k,v);dataTransfer.types=[...store.keys()];},getData:(k:string)=>store.get(k)??'',clearData:()=>store.clear(),effectAllowed:'',dropEffect:''};
 fireEvent.dragStart(screen.getByRole('button',{name:'a.png'}),{dataTransfer});
 await screen.findByRole('button',{name:'Portraits'});
 const row=screen.getByRole('button',{name:'Portraits'}).closest('[data-media-folder-drop]')!;
 fireEvent.dragOver(row,{dataTransfer});fireEvent.drop(row,{dataTransfer});
 await waitFor(()=>expect(calls('native_media_move')).toEqual([{paths:['/owned/raw/a.png','/owned/raw/b.jpg'],folder:'/owned/raw/Portraits'}]));
 expect((await screen.findByRole('button',{name:'raw'})).closest('[data-media-folder-drop]')).not.toBeNull();
 expect(screen.getByRole('button',{name:'root'}).closest('[data-media-folder-drop]')).toBeNull();
 fireEvent.contextMenu(screen.getByRole('button',{name:'raw'}).closest('.media-folder-row')!);
 expect(screen.getByRole('menuitem',{name:'Rename folder…'})).toHaveProperty('disabled',true);
});
it('tile drag carries a small ghost card, highlights only the folder under the pointer and clears on leave and dragend',async()=>{
 await organizeFixture(command=>command==='native_media_move'?{moved:[],failed:[]}:undefined);
 const ghosts:Element[]=[];
 const store=new Map<string,string>();
 const dataTransfer={types:[] as string[],setData:(k:string,v:string)=>{store.set(k,v);dataTransfer.types=[...store.keys()];},getData:(k:string)=>store.get(k)??'',clearData:()=>store.clear(),effectAllowed:'',dropEffect:'',setDragImage:(el:Element)=>{ghosts.push(el);}};
 const tile=screen.getByRole('button',{name:'a.png'});
 fireEvent.dragStart(tile,{dataTransfer});
 expect(ghosts).toHaveLength(1);expect((ghosts[0] as HTMLElement).className).toContain('media-drag-ghost');expect(document.body.contains(ghosts[0])).toBe(true);
 await screen.findByRole('button',{name:'Portraits'});
 const row=screen.getByRole('button',{name:'Portraits'}).closest('[data-media-folder-drop]')!;
 fireEvent.dragOver(row,{dataTransfer});
 expect(row.getAttribute('data-drop-hover')).toBe('/owned/raw/Portraits');
 fireEvent.dragLeave(row,{dataTransfer});
 expect(row.hasAttribute('data-drop-hover')).toBe(false);
 // The section tint stays for foreign OS-file drags, never for internal media drags.
 const aside=document.querySelector('.media-library')!;
 fireEvent.dragOver(aside,{dataTransfer});
 expect(aside.className).not.toContain('is-dragging');
 fireEvent.dragOver(aside,{dataTransfer:{...dataTransfer,types:[] as string[]}});
 expect(aside.className).toContain('is-dragging');
 fireEvent.dragEnd(tile,{dataTransfer});
 expect(row.hasAttribute('data-drop-hover')).toBe(false);
 expect(aside.className).not.toContain('is-dragging');
 expect(document.body.contains(ghosts[0])).toBe(false);
});
it('folder menu creates and renames folders through name dialogs and reports what stayed behind',async()=>{
 await organizeFixture(command=>command==='native_media_folder_create'?'/owned/raw/New':command==='native_media_folder_rename'?{path:'/owned/raw/People',moved:[{oldPath:'/owned/raw/Portraits/x.png',path:'/owned/raw/People/x.png',starred:false}],failed:[],left:true}:undefined);
 await screen.findByRole('button',{name:'Portraits'});
 fireEvent.click(screen.getByRole('button',{name:'New folder…'}));
 let dialog=screen.getByRole('dialog',{name:'New folder in raw'});
 fireEvent.change(within(dialog).getByLabelText('Folder name'),{target:{value:'New'}});fireEvent.click(within(dialog).getByRole('button',{name:'Confirm'}));
 await waitFor(()=>expect(screen.getByRole('status').textContent).toContain('Created New.'));
 expect(calls('native_media_folder_create')).toEqual([{parent:'/owned/raw',name:'New'}]);
 fireEvent.contextMenu(screen.getByRole('button',{name:'Portraits'}).closest('.media-folder-row')!);
 fireEvent.click(screen.getByRole('menuitem',{name:'Rename folder…'}));
 dialog=screen.getByRole('dialog',{name:'Rename Portraits'});
 expect(within(dialog).getByRole('button',{name:'Confirm'})).toHaveProperty('disabled',true);
 fireEvent.change(within(dialog).getByLabelText('Folder name'),{target:{value:'People'}});fireEvent.click(within(dialog).getByRole('button',{name:'Confirm'}));
 await waitFor(()=>expect(screen.getByRole('status').textContent).toContain('Renamed to People: moved 1 file(s).'));
 expect(calls('native_media_folder_rename')).toEqual([{path:'/owned/raw/Portraits',name:'People'}]);
 expect(screen.getByRole('alert').textContent).toContain('Some files stayed in the old folder');
 expect(calls('native_media_delete')).toEqual([]);
});
it('unmanaged media cannot be selected for deletion',async()=>{
 vi.mocked(isTauri).mockReturnValue(true);mockMediaInvoke(async c=>c==='native_media_list'?home:'/cache/t.png');mount();await screen.findByRole('button',{name:'a.png'});
 fireEvent.contextMenu(screen.getByRole('button',{name:'a.png'}));expect(screen.getByRole('menuitem',{name:'Delete…'})).toHaveProperty('disabled',true);expect(deleteCalls()).toHaveLength(0);
});
it('native drops respect visible library bounds and scale hover/drop coordinates',async()=>{
 vi.mocked(isTauri).mockReturnValue(true);nativeDrop.mockImplementation(async()=>()=>{});
 vi.stubGlobal('devicePixelRatio',2);
 mockMediaInvoke(async(command,args)=>command==='native_media_describe'?[entry('c.mp4','file','video')]:{path:(args as {path:string})?.path??'/home/u',parent:null,entries:[],truncated:false});
 const onSelect=vi.fn();
 const {container}=render(<I18nProvider><div><MediaLibrary selected={null} onSelect={onSelect}/></div></I18nProvider>);
 await waitFor(()=>expect(nativeDrop).toHaveBeenCalledTimes(1));
 const box=container.querySelector('.media-library')!,bounds=visibleDropBox(box);
 const drop=nativeDrop.mock.calls[0][0] as (e:unknown)=>void;
 const send=async(type:string,x=40,y=40)=>act(async()=>drop({payload:type==='leave'?{type}:{type,paths:['/home/u/c.mp4'],position:{x,y}}}));
 const hovering=()=>box.classList.contains('is-dragging');
 await send('enter');expect(hovering()).toBe(true);
 await send('over',240);expect(hovering()).toBe(false);
 await send('drop',240);await send('drop',0);await send('drop',40,240);await send('drop',40,0);
 expect(onSelect).not.toHaveBeenCalled();
 expect(vi.mocked(invoke).mock.calls.some(([c])=>c==='native_media_describe')).toBe(false);
 await send('over');expect(hovering()).toBe(true);
 await send('leave');expect(hovering()).toBe(false);
 box.parentElement!.hidden=true;
 await send('enter');await send('drop');expect(hovering()).toBe(false);expect(onSelect).not.toHaveBeenCalled();
 box.parentElement!.hidden=false;
 bounds.mockReturnValue({left:0,top:0,right:0,bottom:0,width:0,height:0,x:0,y:0,toJSON:()=>({})});
 await send('drop',0,0);expect(onSelect).not.toHaveBeenCalled();
 bounds.mockRestore();visibleDropBox(box);
 await send('enter');await send('drop');expect(hovering()).toBe(false);
 expect(onSelect).toHaveBeenCalledExactlyOnceWith(expect.objectContaining({name:'c.mp4',path:'/home/u/c.mp4'}));
 expect(vi.mocked(invoke).mock.calls.filter(([c])=>c==='native_media_describe')).toEqual([['native_media_describe',{paths:['/home/u/c.mp4']}]]);
});
it('native drops use the latest selection callback after reference additions/trim edits',async()=>{
 vi.mocked(isTauri).mockReturnValue(true);
 nativeDrop.mockImplementation(async()=>()=>{});
 mockMediaInvoke(async(command,args)=>command==='native_media_describe'?[entry('c.mp4','file','video')]:{path:(args as {path:string})?.path??'/home/u',parent:null,entries:[],truncated:false});
 const old=vi.fn(),latest=vi.fn();
 const {rerender}=render(<I18nProvider><MediaLibrary selected={null} onSelect={old}/></I18nProvider>);
 await waitFor(()=>expect(nativeDrop).toHaveBeenCalledTimes(1));
 rerender(<I18nProvider><MediaLibrary selected={null} onSelect={latest}/></I18nProvider>);
 const drop=nativeDrop.mock.calls[0][0] as (e:unknown)=>void;
 visibleDropBox(screen.getByRole('complementary',{name:'Media'}));
 await act(async()=>drop({payload:{type:'drop',paths:['/home/u/c.mp4'],position:{x:20,y:20}}}));
 expect(latest).toHaveBeenCalledWith(expect.objectContaining({name:'c.mp4'}));
 expect(old).not.toHaveBeenCalled();
 expect(nativeDrop).toHaveBeenCalledTimes(1);
});
it('modal native drops go only to the picker, not retained background browsers or editor targets',async()=>{
 vi.mocked(isTauri).mockReturnValue(true);nativeDrop.mockImplementation(async()=>()=>{});
 mockMediaInvoke(async(command,args)=>command==='native_media_describe'?[entry('c.mp4','file','video')]:{path:(args as {path:string})?.path??'/home/u',parent:null,entries:[],truncated:false});
 const background=vi.fn(),picker=vi.fn();
 const {container}=render(<I18nProvider><MediaLibrary selected={null} onSelect={background}/><div role="dialog" aria-modal="true"><MediaLibrary selected={null} onSelect={picker}/></div></I18nProvider>);
 await waitFor(()=>expect(nativeDrop).toHaveBeenCalledTimes(2));
 container.querySelectorAll('.media-library').forEach(visibleDropBox);
 const event=(x:number)=>({payload:{type:'drop',paths:['/home/u/c.mp4'],position:{x,y:20}}});
 await act(async()=>{for(const [handler] of nativeDrop.mock.calls)(handler as (e:unknown)=>void)(event(20));});
 expect(picker).toHaveBeenCalledTimes(1);expect(background).not.toHaveBeenCalled();
 await act(async()=>{for(const [handler] of nativeDrop.mock.calls)(handler as (e:unknown)=>void)(event(120));});
 expect(picker).toHaveBeenCalledTimes(1);expect(background).not.toHaveBeenCalled();
});
it('copy-in field: pasted pictures and dropped files land in Input and get selected; text and other files are ignored',async()=>{
 vi.mocked(isTauri).mockReturnValue(true);nativeDrop.mockImplementation(async()=>()=>{});
 const input='/env/input';
 mockMediaInvoke(async(command,args)=>{
  const a=args as {path?:string;paths?:string[]};
  if(command==='native_media_paste')return `${input}/pasted-20261108-153000.png`;
  if(command==='native_media_copy_in')return `${input}/clip.mp4`;
  if(command==='native_media_describe')return a.paths!.map(p=>({...entry(p.split('/').at(-1)!,'file',p.endsWith('.mp4')?'video':'image'),path:p}));
  return {path:a.path??input,parent:null,entries:[],truncated:false};
 });
 const onSelect=vi.fn();
 render(<I18nProvider><MediaLibrary selected={null} onSelect={onSelect} roots={{input}}/></I18nProvider>);
 await waitFor(()=>expect(nativeDrop).toHaveBeenCalledTimes(1));
 const field=screen.getByRole('textbox',{name:'Paste or drop here'}) as HTMLInputElement;
 expect(field.readOnly).toBe(true);
 const paste=(target:Element,files:File[])=>{const e=new Event('paste',{bubbles:true,cancelable:true});Object.defineProperty(e,'clipboardData',{value:{files}});target.dispatchEvent(e);return e;};
 // A text field keeps its own paste; a non-picture clipboard file only reports a status.
 const text=document.createElement('textarea');document.body.append(text);
 expect(paste(text,[new File(['x'],'p.png',{type:'image/png'})]).defaultPrevented).toBe(false);
 paste(field,[new File(['x'],'a.txt',{type:'text/plain'})]);
 expect(await screen.findByRole('status')).toHaveProperty('textContent','Only pictures and videos can be copied in.');
 expect(vi.mocked(invoke).mock.calls.some(([c])=>c==='native_media_paste')).toBe(false);
 const pasted=await act(async()=>paste(field,[Object.assign(new File(['x'],'shot.png',{type:'image/png'}),{arrayBuffer:async()=>new Uint8Array([137,80]).buffer})]));
 expect(pasted.defaultPrevented).toBe(true);
 await waitFor(()=>expect(onSelect).toHaveBeenCalledWith(expect.objectContaining({name:'pasted-20261108-153000.png'})));
 const call=vi.mocked(invoke).mock.calls.find(([c])=>c==='native_media_paste')![1] as {bytes:number[];stamp:string};
 expect(call.bytes).toEqual([137,80]);expect(call.stamp).toMatch(/^\d{8}-\d{6}$/);
 expect(screen.getByRole('status').textContent).toBe('Copied to Input: pasted-20261108-153000.png');
 expect(lists().at(-1)).toMatchObject({path:input});
 // An OS drop onto the field copies; elsewhere in the panel it only browses.
 visibleDropBox(screen.getByRole('complementary',{name:'Media'}));
 vi.spyOn(field,'getBoundingClientRect').mockReturnValue({left:20,top:20,right:60,bottom:40,width:40,height:20,x:20,y:20,toJSON:()=>({})});
 const drop=nativeDrop.mock.calls[0][0] as (e:unknown)=>void;
 await act(async()=>drop({payload:{type:'drop',paths:['/home/u/clip.mp4'],position:{x:30,y:30}}}));
 await waitFor(()=>expect(onSelect).toHaveBeenCalledWith(expect.objectContaining({path:`${input}/clip.mp4`})));
 expect(vi.mocked(invoke).mock.calls.filter(([c])=>c==='native_media_copy_in')).toEqual([['native_media_copy_in',{path:'/home/u/clip.mp4'}]]);
 await act(async()=>drop({payload:{type:'drop',paths:['/home/u/other.mp4'],position:{x:90,y:90}}}));
 expect(vi.mocked(invoke).mock.calls.filter(([c])=>c==='native_media_copy_in')).toHaveLength(1);
 // A Media tile dragged onto the field is copied too, and does not land in the dropped list.
 fireEvent.drop(field,{dataTransfer:{types:['application/x-deas-media'],getData:(type:string)=>type==='application/x-deas-media'?JSON.stringify({name:'b.png',src:'asset://b',media:'image',path:'/home/u/b.png'}):''}});
 await waitFor(()=>expect(vi.mocked(invoke).mock.calls.filter(([c])=>c==='native_media_copy_in').at(-1)).toEqual(['native_media_copy_in',{path:'/home/u/b.png'}]));
 expect(within(screen.getByRole('list',{name:'Dropped media'})).queryByText('b.png')).toBeNull();
 text.remove();
});
it('a file description completing after unmount never mutates the authoring selection',async()=>{
 vi.mocked(isTauri).mockReturnValue(true);nativeDrop.mockImplementation(async()=>()=>{});
 let finish!:(entries:MediaEntry[])=>void;
 mockMediaInvoke(async(command,args)=>command==='native_media_describe'?new Promise<MediaEntry[]>(r=>{finish=r;}):{path:(args as {path:string})?.path??'/home/u',parent:null,entries:[],truncated:false});
 const onSelect=vi.fn();const ui=render(<I18nProvider><MediaLibrary selected={null} onSelect={onSelect}/></I18nProvider>);
 await waitFor(()=>expect(nativeDrop).toHaveBeenCalledTimes(1));
 visibleDropBox(screen.getByRole('complementary',{name:'Media'}));
 act(()=>(nativeDrop.mock.calls[0][0] as (e:unknown)=>void)({payload:{type:'drop',paths:['/home/u/c.mp4'],position:{x:20,y:20}}}));
 ui.unmount();await act(async()=>finish([entry('c.mp4','file','video')]));expect(onSelect).not.toHaveBeenCalled();
});
it.each(['/','C:\\','C:/'])('keeps the filesystem root as an absolute media tree anchor (%s)',async input=>{
 vi.mocked(isTauri).mockReturnValue(true);
 mockMediaInvoke(async()=>({path:input,parent:null,entries:[],truncated:false}));
 render(<I18nProvider><MediaLibrary selected={null} onSelect={vi.fn()} roots={{input}}/></I18nProvider>);
 await screen.findByRole('navigation',{name:'Folders'});
 expect(screen.getByRole('button',{name:'Parent folder'}).hasAttribute('disabled')).toBe(true);
 expect(screen.getByRole('button',{name:'Input',current:'location'}).getAttribute('title')).toBe(input);
 expect(lists().every(args=>(args as {path:string}).path===input)).toBe(true);
});
it('matches media badges across Windows separator spellings without changing native entry paths',async()=>{
 vi.mocked(isTauri).mockReturnValue(true);
 const path='C:\\media\\a.png',onSelect=vi.fn();
 mockMediaInvoke(async()=>({path:'C:\\media',parent:'C:\\',entries:[{...entry('a.png','file','image'),path}],truncated:false}));
 render(<I18nProvider><MediaLibrary selected={null} onSelect={onSelect} marks={new Map([['C:/media/a.png','Reference']])}/></I18nProvider>);
 const tile=await screen.findByRole('button',{name:'a.png'});
 expect(tile.closest('li')!.getAttribute('data-mark')).toBe('Reference');
 fireEvent.click(tile);expect(onSelect).toHaveBeenCalledWith(expect.objectContaining({path}));
});
describe('media library plugin — IPC fixtures, not real filesystem access',()=>{
 it.each(['/data/work/Output','C:\\data\\work\\Output'])('anchors raw at Output with relative children and bounded Up (%s)',async output=>{
  vi.mocked(isTauri).mockReturnValue(true);
  const raw=output+'/raw',starred=output+'/starred';
  mockMediaInvoke(async(_c,args)=>{
   const path=(args as {path:string}).path;
   if(path===output)return {path,parent:'/data/work',entries:[{...entry('raw','directory'),path:raw},{...entry('starred','directory'),path:starred}],truncated:false};
   if(path===raw||path===starred)return {path,parent:output,entries:[],truncated:false};
   throw new Error('Unexpected listing '+path);
  });
  render(<I18nProvider><MediaLibrary selected={null} onSelect={vi.fn()} roots={{output}}/></I18nProvider>);
  await screen.findByRole('button',{name:'raw',current:'location'});
  const nav=screen.getByRole('navigation',{name:'Folders'});
  expect(await within(nav).findByRole('button',{name:'root'})).toBeTruthy();
  expect(await within(nav).findByRole('button',{name:'starred'})).toBeTruthy();
  expect(nav.textContent).not.toMatch(/data|work|Output|C:/);
  expect(lists()).toContainEqual({path:output,depth:1});
  fireEvent.click(screen.getByRole('button',{name:'Starred'}));
  await waitFor(()=>expect(screen.getByRole('button',{name:'Starred'}).getAttribute('aria-pressed')).toBe('true'));
  expect(screen.getByRole('button',{name:'Output'}).getAttribute('aria-pressed')).toBe('false');
  fireEvent.click(screen.getByRole('button',{name:'Parent folder'}));
  await screen.findByRole('button',{name:'root',current:'location'});
  expect((screen.getByRole('button',{name:'Parent folder'}) as HTMLButtonElement).disabled).toBe(true);
  fireEvent.click(screen.getByRole('button',{name:'Parent folder'}));
  expect(lists().at(-1)).toEqual({path:output,depth:3});
 });

 it('reloads the Output anchor after relocation refreshes the same current folder',async()=>{
  vi.mocked(isTauri).mockReturnValue(true);
  mockMediaInvoke(async(_c,args)=>{const path=(args as {path:string}).path;return path==='/refresh/out'?rootListing(path):{path,parent:'/refresh/out',entries:[],truncated:false};});
  render(<I18nProvider><MediaLibrary selected={null} onSelect={vi.fn()} roots={{output:'/refresh/out'}}/></I18nProvider>);
  await screen.findByRole('button',{name:'raw',current:'location'});
  act(()=>window.dispatchEvent(new CustomEvent('deas-media-relocated',{detail:{oldPath:'/refresh/out/raw/a.png',path:'/refresh/out/starred/a.png'}})));
  // Relocation refreshes are coalesced per batch (microtask), so wait for the re-listed tree.
  await waitFor(()=>expect(vi.mocked(invoke).mock.calls.filter(([c,a])=>c==='native_media_list'&&(a as {path:string}).path==='/refresh/out/raw').length).toBeGreaterThan(1));
  await screen.findByRole('button',{name:'raw',current:'location'});
  expect(await screen.findByRole('button',{name:'starred'})).toBeTruthy();
 });
 it('reveals a picked Windows descendant beneath Output using canonical native paths',async()=>{
  vi.mocked(isTauri).mockReturnValue(true);
  const output='C:\\work\\Output',raw=output+'\\raw',starred=output+'\\starred',project=starred+'\\project';
  mockMediaInvoke(async(c,args)=>{
   if(c==='native_pick_directory')return project;
   const path=(args as {path:string}).path.replace(/\//g,'\\');
   if(path===output)return {path,parent:'C:\\work',entries:[{...entry('raw','directory'),path:raw},{...entry('starred','directory'),path:starred}],truncated:false};
   return {path,parent:path===project?starred:output,entries:path===starred?[{...entry('project','directory'),path:project}]:[],truncated:false};
  });
  render(<I18nProvider><MediaLibrary selected={null} onSelect={vi.fn()} roots={{output}}/></I18nProvider>);
  await screen.findByRole('button',{name:'raw',current:'location'});
  fireEvent.click(screen.getByRole('button',{name:'Open folder…'}));
  await screen.findByRole('button',{name:'project',current:'location'});
  expect(screen.getByRole('button',{name:'root'})).toBeTruthy();
  expect(screen.getByRole('navigation').textContent).not.toMatch(/C:|work|Output/);
 });
 it('refreshes an already loaded Output tree when native first creates starred',async()=>{
  vi.mocked(isTauri).mockReturnValue(true);
  let created=false;
  mockMediaInvoke(async(_c,args)=>{
   const path=(args as {path:string}).path;
   if(path==='/fresh/out')return {...rootListing(path),entries:rootListing(path).entries.filter(e=>created||e.name==='raw')};
   if(path==='/fresh/out/starred')created=true;
   return {path,parent:'/fresh/out',entries:[],truncated:false};
  });
  render(<I18nProvider><MediaLibrary selected={null} onSelect={vi.fn()} roots={{output:'/fresh/out'}}/></I18nProvider>);
  await screen.findByRole('button',{name:'raw',current:'location'});
  expect(within(screen.getByRole('navigation')).queryByRole('button',{name:'starred'})).toBeNull();
  fireEvent.click(rootButton('Starred'));
  await screen.findByRole('button',{name:'starred',current:'location'});
  expect(lists().filter(a=>(a as {path:string}).path==='/fresh/out')).toHaveLength(2);
 });
 it('anchors an explicit external pick without ancestors and bounds Up at that folder',async()=>{
  vi.mocked(isTauri).mockReturnValue(true);
  mockMediaInvoke(async(c,args)=>{
   if(c==='native_pick_directory')return '/outside/picked';
   const path=(args as {path:string}).path||'/home/u';
   return {path,parent:path==='/outside/picked/child'?'/outside/picked':'/outside',entries:path==='/outside/picked'?[{...entry('child','directory'),path:path+'/child'}]:[],truncated:false};
  });
  mount();await screen.findByRole('button',{name:'u',current:'location'});
  fireEvent.click(screen.getByRole('button',{name:'Open folder…'}));
  await screen.findByRole('button',{name:'picked',current:'location'});
  expect(screen.getByRole('navigation').textContent).not.toMatch(/outside|home/);
  expect((screen.getByRole('button',{name:'Parent folder'}) as HTMLButtonElement).disabled).toBe(true);
  fireEvent.click(screen.getByRole('button',{name:'child'}));
  await screen.findByRole('button',{name:'child',current:'location'});
  fireEvent.click(screen.getByRole('button',{name:'Parent folder'}));
  await screen.findByRole('button',{name:'picked',current:'location'});
 });
 it.each(['/env/input/a.png','/env/out-other/a.png','/outside/a.png'])('does not draw stars or query star status for unmanaged tile %s',async path=>{
  vi.mocked(isTauri).mockReturnValue(true);
  mockMediaInvoke(async(c,args)=>{
   if(c==='native_media_thumbnail')return '/cache/t.png';
   const folder=(args as {path:string}).path;
   return folder==='/env/out'?rootListing(folder):{path:folder,parent:'/env/out',entries:[{...entry('a.png','file','image'),path}],truncated:false};
  });
  render(<I18nProvider><MediaLibrary selected={null} onSelect={vi.fn()} roots={{input:'/env/input',output:'/env/out'}}/></I18nProvider>);
  await screen.findByRole('button',{name:'a.png'});
  expect(screen.queryByRole('button',{name:'Star a.png'})).toBeNull();
  expect(vi.mocked(invoke).mock.calls.some(([c])=>c==='native_media_star_status')).toBe(false);
 });
 it('removes per-tile stars when switching from Output to Input without querying input status',async()=>{
  vi.mocked(isTauri).mockReturnValue(true);
  mockMediaInvoke(async(c,args)=>{
   if(c==='native_media_thumbnail')return '/cache/t.png';
   const path=(args as {path:string}).path;
   if(path==='/chip/out')return rootListing(path);
   return {path,parent:null,entries:[{...entry('a.png','file','image'),path:path+'/a.png'}],truncated:false};
  });
  render(<I18nProvider><MediaLibrary selected={null} onSelect={vi.fn()} roots={{output:'/chip/out',input:'/chip/input'}}/></I18nProvider>);
  await screen.findByRole('button',{name:'Star a.png'});
  fireEvent.click(rootButton('Input'));
  await screen.findByRole('button',{name:'Input',current:'location'});
  expect(screen.getByRole('button',{name:'a.png'})).toBeTruthy();
  expect(screen.queryByRole('button',{name:'Star a.png'})).toBeNull();
  expect(vi.mocked(invoke).mock.calls.filter(([c])=>c==='native_media_star_status').map(([,a])=>a)).toEqual([{path:'/chip/out/raw/a.png'}]);
 });
 it.each(['/env/out/raw/a.png','C:\\env\\out\\raw\\a.png'])('retains native star checks for output tile %s',async path=>{
  vi.mocked(isTauri).mockReturnValue(true);
  mockMediaInvoke(async(c,args)=>{
   if(c==='native_media_thumbnail')return '/cache/t.png';
   const folder=(args as {path:string}).path;
   return folder.endsWith('/raw')?{path:folder,parent:folder.slice(0,-4),entries:[{...entry('a.png','file','image'),path}],truncated:false}:rootListing(folder);
  });
  render(<I18nProvider><MediaLibrary selected={null} onSelect={vi.fn()} roots={{output:path.startsWith('C:')?'C:/env/out/':'/env/out/'}}/></I18nProvider>);
  expect(await screen.findByRole('button',{name:'Star a.png'})).toBeTruthy();
  await waitFor(()=>expect(invoke).toHaveBeenCalledWith('native_media_star_status',{path}));
 });
 it.each(['/toggle/out','C:\\toggle\\out\\'])('browses raw and starred read-only from Input, preserving controls and selection (%s)',async output=>{
  vi.mocked(isTauri).mockReturnValue(true);
  const root=output.replace(/[\\/]+$/,'');
  const input='/toggle/input',onSelect=vi.fn();
  mockMediaInvoke(async(_c,args)=>{const path=(args as {path:string}).path;return path===root?rootListing(path):{path,parent:null,entries:[],truncated:false};});
  render(<I18nProvider><MediaLibrary selected={null} onSelect={onSelect} roots={{input,output}} filter="keep" sort="name" view="list" type="video"/></I18nProvider>);
  await waitFor(()=>expect(lists()[0]).toEqual({path:root+'/raw',depth:3}));
  const toggle=screen.getByRole('button',{name:'Starred'});
  expect(toggle.getAttribute('aria-pressed')).toBe('false');
  expect(within(screen.getByRole('group',{name:'Environment folders'})).getAllByRole('button').map(b=>b.textContent)).toEqual(['Output','Starred','Input']);
  expect(screen.queryByRole('switch')).toBeNull();
  fireEvent.change(screen.getByRole('combobox',{name:'Depth'}),{target:{value:'2'}});
  fireEvent.click(rootButton('Input'));
  await waitFor(()=>expect(rootButton('Input').getAttribute('aria-pressed')).toBe('true'));
  fireEvent.click(toggle);
  await waitFor(()=>expect(toggle.getAttribute('aria-pressed')).toBe('true'));
  expect(lists().at(-1)).toEqual({path:root+'/starred',depth:2});
  fireEvent.click(screen.getByRole('button',{name:'Output'}));
  await waitFor(()=>expect(toggle.getAttribute('aria-pressed')).toBe('false'));
  expect(lists().at(-1)).toEqual({path:root+'/raw',depth:2});
  fireEvent.click(toggle);
  await waitFor(()=>expect(toggle.getAttribute('aria-pressed')).toBe('true'));
  fireEvent.click(screen.getByRole('button',{name:'Output'}));
  await waitFor(()=>expect(toggle.getAttribute('aria-pressed')).toBe('false'));
  expect(lists().at(-1)).toEqual({path:root+'/raw',depth:2});
  expect((screen.getByRole('combobox',{name:'Depth'}) as HTMLSelectElement).value).toBe('2');
  expect(document.querySelector('.media-library')?.getAttribute('data-view')).toBe('list');
  expect(onSelect).not.toHaveBeenCalled();
  expect(vi.mocked(invoke).mock.calls.every(([c])=>c==='native_media_list')).toBe(true);
 });
 it('reports missing starred directories without switching, even after a cached successful visit',async()=>{
  vi.mocked(isTauri).mockReturnValue(true);
  let missing=false;
  mockMediaInvoke(async(_c,args)=>{const path=(args as {path:string}).path;if(missing&&path.endsWith('/starred'))throw new Error('Starred directory missing');if(path==='/failed/out')return rootListing(path);return {path,parent:null,entries:[],truncated:false};});
  render(<I18nProvider><MediaLibrary selected={null} onSelect={vi.fn()} roots={{output:'/failed/out'}}/></I18nProvider>);
  await screen.findByRole('button',{name:'raw',current:'location'});
  const toggle=screen.getByRole('button',{name:'Starred'});
  fireEvent.click(toggle);await waitFor(()=>expect(toggle.getAttribute('aria-pressed')).toBe('true'));
  fireEvent.click(screen.getByRole('button',{name:'Output'}));await waitFor(()=>expect(toggle.getAttribute('aria-pressed')).toBe('false'));
  missing=true;fireEvent.click(toggle);
  expect(toggle.getAttribute('aria-pressed')).toBe('false');
  expect((await screen.findByRole('alert')).textContent).toContain('Starred directory missing');
  expect(toggle.getAttribute('aria-pressed')).toBe('false');
  expect(screen.getByRole('button',{name:'raw',current:'location'})).toBeTruthy();
 });
 it('ignores stale root listings and derives pressed state from manually opened folders',async()=>{
  vi.mocked(isTauri).mockReturnValue(true);
  let resolveStarred!:(value:unknown)=>void;
  let picked='/manual/out/starred/named';
  mockMediaInvoke(async(c,args)=>{
   if(c==='native_pick_directory')return picked;
   const path=(args as {path:string}).path;
   if(path==='/manual/out')return rootListing(path);
   if(path==='/manual/out/starred')return new Promise(resolve=>{resolveStarred=resolve;});
   return {path,parent:null,entries:[],truncated:false};
  });
  render(<I18nProvider><MediaLibrary selected={null} onSelect={vi.fn()} roots={{input:'/manual/input',output:'/manual/out'}}/></I18nProvider>);
  await screen.findByRole('button',{name:'raw',current:'location'});
  const toggle=screen.getByRole('button',{name:'Starred'});
  fireEvent.click(toggle);expect(toggle.getAttribute('aria-pressed')).toBe('false');
  fireEvent.click(rootButton('Input'));
  await screen.findByRole('button',{name:'Input',current:'location'});
  await act(async()=>resolveStarred({path:'/manual/out/starred',parent:null,entries:[],truncated:false}));
  expect(toggle.getAttribute('aria-pressed')).toBe('false');
  expect(screen.getByRole('button',{name:'Input',current:'location'})).toBeTruthy();
  fireEvent.click(screen.getByRole('button',{name:'Open folder…'}));
  await waitFor(()=>expect(toggle.getAttribute('aria-pressed')).toBe('true'));
  picked='/manual/out/starred-other';
  fireEvent.click(screen.getByRole('button',{name:'Open folder…'}));
  await waitFor(()=>expect(toggle.getAttribute('aria-pressed')).toBe('false'));
 });
 it('omits starred without an output root',()=>{
  mount();expect(screen.queryByRole('switch')).toBeNull();expect(screen.queryByRole('button',{name:'Starred'})).toBeNull();
 });
 it('video tiles show a cached first-frame still with a ▶ badge and keep the glyph when extraction fails',async()=>{
 vi.mocked(isTauri).mockReturnValue(true);
 const listing={path:'/home/u',parent:null,entries:[{...entry('clip.mp4','file','video'),modified:7},{...entry('broken.mp4','file','video'),modified:7}],truncated:false};
 mockMediaInvoke(async(c,a)=>c==='native_media_reference_thumbnail'?((a as {path:string}).path.endsWith('clip.mp4')?'/cache/clip.png':Promise.reject(new Error('no frame'))):listing);
 mount();
 const clip=await screen.findByRole('button',{name:'clip.mp4'});
 await waitFor(()=>expect(clip.querySelector('img')?.getAttribute('src')).toBe('asset://localhost//cache/clip.png'));
 expect(clip.querySelector('.media-video-badge')?.textContent).toBe('▶');
 const broken=screen.getByRole('button',{name:'broken.mp4'});
 await waitFor(()=>expect(vi.mocked(invoke).mock.calls.filter(([c])=>c==='native_media_reference_thumbnail')).toHaveLength(2));
 expect(broken.querySelector('img')).toBeNull();expect(broken.querySelector('.media-glyph')?.textContent).toBe('▶');
 expect(vi.mocked(invoke).mock.calls.find(([c])=>c==='native_media_reference_thumbnail')![1]).toEqual({path:'/home/u/clip.mp4',seconds:0});
 expect(document.querySelector('video')).toBeNull();
 });
 it('keeps drop guidance inline after Depth instead of overlaying the file view',async()=>{
  vi.mocked(isTauri).mockReturnValue(true);
  mockMediaInvoke(async c=>c==='native_media_thumbnail'?'/cache/thumb.png':home);
  mount(); await screen.findByRole('button',{name:'a.png'});
  const hint=screen.getByText('Drop files or folders here, or browse. Nothing is copied or moved.');
  const depth=screen.getByRole('combobox',{name:'Depth'});
  expect(hint.closest('.media-header')).toBe(depth.closest('.media-header'));
  expect(depth.closest('label')?.nextElementSibling).toBe(hint);
  expect(document.querySelector('.media-files')?.contains(hint)).toBe(false);
  fireEvent.change(depth,{target:{value:'2'}});
  await waitFor(()=>expect(lists().at(-1)).toEqual({path:'/home/u',depth:2}));
 });
 it('right-click on a file offers Open in folder, which asks native to reveal that path; Escape closes the menu',async()=>{
  vi.mocked(isTauri).mockReturnValue(true);
  mockMediaInvoke(async c=>c==='native_media_thumbnail'?'/cache/thumb.png':c==='native_media_reveal'?null:home);
  mount();
  const tile=await screen.findByRole('button',{name:'a.png'});
  fireEvent.contextMenu(tile,{clientX:10,clientY:10});
  fireEvent.keyDown(window,{key:'Escape'});
  expect(screen.queryByRole('menu')).toBeNull();
  fireEvent.contextMenu(tile,{clientX:10,clientY:10});
  fireEvent.scroll(window); // focus scrolling the tile into view must not close the menu; the wheel does
  expect(screen.getByRole('menu')).toBeTruthy();
  fireEvent.wheel(window);
  expect(screen.queryByRole('menu')).toBeNull();
  fireEvent.contextMenu(tile,{clientX:10,clientY:10});
  fireEvent.click(within(screen.getByRole('menu')).getByRole('menuitem',{name:'Open in folder'}));
  await waitFor(()=>expect(invoke).toHaveBeenCalledWith('native_media_reveal',{path:'/home/u/a.png'}));
  expect(screen.queryByRole('menu')).toBeNull();
 });
 it('keeps folders in a separate expandable navigator, navigates by name and leaves tiles file-only',async()=>{
  vi.mocked(isTauri).mockReturnValue(true);
  const treeHome={...home,path:'/tree',parent:'/',entries:[{...entry('photos','directory'),path:'/tree/photos'}, {...entry('top.png','file','image'),path:'/tree/top.png'}]};
  const photos={path:'/tree/photos',parent:'/tree',entries:[{...entry('nested','directory'),path:'/tree/photos/nested'},{...entry('inside.png','file','image'),path:'/tree/photos/inside.png'}],truncated:false};
  mockMediaInvoke(async(c,args)=>c==='native_media_thumbnail'?'/cache/thumb.png':(args as {path:string}).path==='/tree/photos'?photos:treeHome);
  const onSelect=mount();
  const nav=await screen.findByRole('navigation',{name:'Folders'});
  expect(within(screen.getByRole('list',{name:'Folder contents'})).queryByRole('button',{name:'photos'})).toBeNull();
  expect(within(nav).getByRole('button',{name:'photos'})).toBeTruthy();
  expect(lists()).toEqual([{path:'',depth:3}]);
  fireEvent.click(within(nav).getByRole('button',{name:'Expand photos'}));
  await within(nav).findByRole('button',{name:'nested'});
  expect(lists().at(-1)).toEqual({path:'/tree/photos',depth:1});
  expect(screen.getByRole('button',{name:'tree',current:'location'})).toBeTruthy();
  expect(onSelect).not.toHaveBeenCalled();
  fireEvent.click(within(nav).getByRole('button',{name:'photos'}));
  await screen.findByRole('button',{name:'photos',current:'location'});
  expect(lists().at(-1)).toEqual({path:'/tree/photos',depth:3});
  expect(within(screen.getByRole('list',{name:'Folder contents'})).getByRole('button',{name:'inside.png'})).toBeTruthy();
  expect(within(nav).getByRole('button',{name:'tree'})).toBeTruthy();
  fireEvent.click(within(nav).getByRole('button',{name:'Collapse photos'}));
  expect(within(nav).queryByRole('button',{name:'nested'})).toBeNull();
 });
 it('preserves the expanded parent when navigating Windows folder paths',async()=>{
  vi.mocked(isTauri).mockReturnValue(true);
  const root='C:\\media',child=root+'\\shots';
  mockMediaInvoke(async(_c,args)=>(args as {path:string}).path===child?{path:child,parent:root,entries:[],truncated:false}:{path:root,parent:'C:\\',entries:[{...entry('shots','directory'),path:child}],truncated:false});
  mount();await screen.findByRole('button',{name:'media',current:'location'});
  fireEvent.click(screen.getByRole('button',{name:'shots'}));
  await screen.findByRole('button',{name:'shots',current:'location'});
  expect(screen.getByRole('button',{name:'Collapse media'})).toBeTruthy();
 });
 it('reports folder expansion errors locally and retries without changing the selected folder',async()=>{
  vi.mocked(isTauri).mockReturnValue(true);
  let attempts=0;
  mockMediaInvoke(async(c,args)=>{
   if(c==='native_media_thumbnail')return '/cache/thumb.png';
   if((args as {path:string}).path==='/home/u/shots'){if(++attempts===1)throw new Error('Folder permission denied');return shots;}
   return home;
  });
  mount();await screen.findByRole('button',{name:'u',current:'location'});
  fireEvent.click(screen.getByRole('button',{name:'Expand shots'}));
  expect((await screen.findByRole('alert')).textContent).toBe('Error: Folder permission denied');
  expect(screen.getByRole('button',{name:'u',current:'location'})).toBeTruthy();
  expect(screen.getByRole('button',{name:'a.png'})).toBeTruthy();
  fireEvent.click(screen.getByRole('button',{name:'Collapse shots'}));
  fireEvent.click(screen.getByRole('button',{name:'Expand shots'}));
  await waitFor(()=>expect(screen.queryByRole('alert')).toBeNull());
  expect(attempts).toBe(2);
 });
 it('starts in the environment output folder newest-first and offers input/output chips',async()=>{
  vi.mocked(isTauri).mockReturnValue(true);
  const out={path:'/env/ComfyUI/output/raw',parent:'/env/ComfyUI/output',entries:[entry('old.png','file','image',false,10),entry('new.png','file','image',false,20),entry('clip.webp','file','image',false,5)],truncated:false};
  mockMediaInvoke(async(c,args)=>{const path=(args as {path:string}).path;if(c==='native_media_thumbnail'){if(path.endsWith('new.png'))return '/cache/thumbs/abc.png';throw new Error('No thumbnail for this file');}return path==='/env/ComfyUI/output/raw'?out:path==='/env/ComfyUI/output'?rootListing(path):{...home,path:'/env/ComfyUI/input'};});
  render(<I18nProvider><MediaLibrary selected={null} onSelect={vi.fn()} roots={{input:'/env/ComfyUI/input',output:'/env/ComfyUI/output'}}/></I18nProvider>);
  await screen.findByRole('button',{name:'raw',current:'location'});
  expect(lists()).toEqual([{path:'/env/ComfyUI/output/raw',depth:3},{path:'/env/ComfyUI/output',depth:1}]);
  expect(screen.getAllByRole('button',{name:/\.(png|webp)$/}).filter(b=>b.hasAttribute('data-media')).map(b=>b.textContent)).toEqual(['new.png','old.png','clip.webp']);
  // Tiles show the native cached thumbnail; without one the original file is the fallback.
  await waitFor(()=>expect(screen.getByRole('button',{name:'new.png'}).querySelector('img')?.getAttribute('src')).toBe('asset://localhost//cache/thumbs/abc.png'));
  await waitFor(()=>expect(screen.getByRole('button',{name:'old.png'}).querySelector('img')?.getAttribute('src')).toBe('asset://localhost//home/u/old.png?v=1-10'));
  // A possibly animated original is painted once as a still frame, never shown as a live <img>.
  await waitFor(()=>expect(screen.getByRole('button',{name:'clip.webp'}).querySelector('canvas[data-still]')).toBeTruthy());
  expect(screen.getByRole('button',{name:'clip.webp'}).querySelector('img')).toBeNull();
  expect(screen.getByRole('button',{name:'Output'}).getAttribute('aria-pressed')).toBe('true');
  fireEvent.click(rootButton('Input'));
  expect(lists().at(-1)).toEqual({path:'/env/ComfyUI/input',depth:3});
 });
 it('lists the home folder read-only, hides non-media files and marks symlinked folders',async()=>{
  vi.mocked(isTauri).mockReturnValue(true);mockMediaInvoke(async()=>home);
  mount();await screen.findByRole('button',{name:'u',current:'location'});
  expect(lists()).toEqual([{path:'',depth:3}]);
  expect(screen.getByRole('button',{name:'shots'})).toBeTruthy();expect(screen.getByLabelText('Symbolic link')).toBeTruthy();
  expect(screen.getByRole('button',{name:'a.png'})).toBeTruthy();expect(screen.queryByText('notes.txt')).toBeNull();
 });
 it('opens folders, selects media as asset URLs and reports truncation',async()=>{
  vi.mocked(isTauri).mockReturnValue(true);
  mockMediaInvoke(async(_c,args)=>(args as {path:string}).path==='/home/u/shots'?shots:home);
  const onSelect=mount();await screen.findByRole('button',{name:'u',current:'location'});
  fireEvent.click(screen.getByRole('button',{name:'a.png'}));
  expect(onSelect).toHaveBeenCalledWith({name:'a.png',path:'/home/u/a.png',media:'image',src:'asset://localhost//home/u/a.png'});
  fireEvent.click(screen.getByRole('button',{name:'shots'}));await screen.findByRole('button',{name:'shots',current:'location'});
  expect(screen.getByText('Only the first 5000 entries are shown.')).toBeTruthy();
  expect(screen.queryByRole('button',{name:'home'})).toBeNull();
  fireEvent.click(screen.getByRole('button',{name:'Parent folder'}));await screen.findByRole('button',{name:'u',current:'location'});
  expect(lists().at(-1)).toEqual({path:'/home/u',depth:3});
  expect((screen.getByRole('button',{name:'Parent folder'}) as HTMLButtonElement).disabled).toBe(true);
 });
 it('refreshes a pending first output listing when generation finishes, without selecting anything',async()=>{
  vi.mocked(isTauri).mockReturnValue(true);
  const output='/pending-generation/out',path=output+'/raw';
  let release!:(value:unknown)=>void,calls=0;
  const old={path,parent:output,entries:[{...entry('old.png','file','image'),path:path+'/old.png'}],truncated:false};
  mockMediaInvoke(async(c,a)=>c==='native_media_list'?((a as {path:string}).path===path?(++calls===1?new Promise(resolve=>{release=resolve;}):{...old,entries:[...old.entries,{...entry('new.png','file','image',false,2),path:path+'/new.png'}]}):rootListing(output)):'/cache/pending.png');
  const onSelect=vi.fn(),props={selected:null,onSelect,roots:{output}};
  const ui=render(<I18nProvider><MediaLibrary {...props}/></I18nProvider>);
  await waitFor(()=>expect(calls).toBe(1));
  ui.rerender(<I18nProvider><MediaLibrary {...props} outputRevision={1}/></I18nProvider>);
  await act(async()=>release(old));
  await screen.findByRole('button',{name:'new.png'});
  expect(onSelect).not.toHaveBeenCalled();
  expect(calls).toBe(2);
 });
 it('never lets a superseded output response replace the refresh cache',async()=>{
  vi.mocked(isTauri).mockReturnValue(true);
  const output='/revision-cache/out',path=output+'/raw';let release!:(v:unknown)=>void,calls=0;
  const listing=(name:string)=>({path,parent:output,entries:[{...entry(name,'file','image'),path:path+'/'+name}],truncated:false});
  mockMediaInvoke(async(c,a)=>c==='native_media_list'?((a as {path:string}).path===path?(++calls===1?new Promise(r=>{release=r;}):calls===2?listing('fresh.png'):new Promise(()=>{})):rootListing(output)):'/cache/revision.png');
  const props={selected:null,onSelect:vi.fn(),roots:{output}};
  const ui=render(<I18nProvider><MediaLibrary {...props}/></I18nProvider>);
  ui.rerender(<I18nProvider><MediaLibrary {...props} outputRevision={1}/></I18nProvider>);
  await screen.findByRole('button',{name:'fresh.png'});
  await act(async()=>release(listing('stale.png')));
  ui.rerender(<I18nProvider><MediaLibrary {...props} outputRevision={2}/></I18nProvider>);
  expect(screen.queryByRole('button',{name:'stale.png'})).toBeNull();
  expect(screen.getByRole('button',{name:'fresh.png'})).toBeTruthy();
 });
 it('does not leave a pending Input navigation to refresh the previously displayed output',async()=>{
  vi.mocked(isTauri).mockReturnValue(true);
  const output='/revision-navigation/out',input='/revision-navigation/input';let release!:(v:unknown)=>void;
  mockMediaInvoke(async(c,a)=>c==='native_media_list'?((a as {path:string}).path===input?new Promise(r=>{release=r;}):rootListing((a as {path:string}).path)):'/cache/navigation.png');
  const props={selected:null,onSelect:vi.fn(),roots:{input,output}};
  const ui=render(<I18nProvider><MediaLibrary {...props}/></I18nProvider>);
  await screen.findByRole('button',{name:'raw',current:'location'});
  fireEvent.click(rootButton('Input'));
  const before=lists().length;
  ui.rerender(<I18nProvider><MediaLibrary {...props} outputRevision={1}/></I18nProvider>);
  expect(lists()).toHaveLength(before);
  await act(async()=>release({path:input,parent:null,entries:[],truncated:false}));
  expect(screen.getByRole('button',{name:'Input',current:'location'})).toBeTruthy();
 });
 it.each(['native','fallback','animated'] as const)('invalidates an overwritten original thumbnail URL (%s) and hides the old frame while loading',async mode=>{
  vi.mocked(isTauri).mockReturnValue(true);
  const output='/overwrite-'+mode+'/out',path=output+'/raw',name=mode==='animated'?'same.webp':'same.png';
  let modified=1,release!:(value:string)=>void;
  mockMediaInvoke(async(c,a)=>{
   if(c==='native_media_thumbnail'){if(mode!=='native')throw Error('No thumbnail');if(modified===2)return new Promise(resolve=>{release=resolve;});return path+'/'+name;}
   const p=(a as {path:string}).path;return p===path?{path,parent:output,entries:[{...entry(name,'file','image',false,modified),path:path+'/'+name}],truncated:false}:rootListing(output);
  });
  const props={selected:{name,path:path+'/'+name,media:'image' as const,src:'asset://selected'},onSelect:vi.fn(),roots:{output}};
  const ui=render(<I18nProvider><MediaLibrary {...props}/></I18nProvider>);
  const tile=await screen.findByRole('button',{name});
  if(mode==='animated')await waitFor(()=>expect(tile.querySelector('canvas')).not.toBeNull());
  else await waitFor(()=>expect(tile.querySelector('img')).not.toBeNull());
  const before=tile.querySelector('img')?.getAttribute('src');
  const canvas=tile.querySelector('canvas');
  modified=2;ui.rerender(<I18nProvider><MediaLibrary {...props} outputRevision={1}/></I18nProvider>);
  if(mode==='native'){
   await waitFor(()=>expect(release).toBeTypeOf('function'));
   expect(tile.querySelector('img')).toBeNull();
   await act(async()=>release(path+'/'+name));
  }
  if(mode==='animated')await waitFor(()=>expect(tile.querySelector('canvas')).not.toBe(canvas));
  else await waitFor(()=>expect(tile.querySelector('img')?.getAttribute('src')).not.toBe(before));
  expect(tile.getAttribute('aria-current')).toBe('true');expect(props.onSelect).not.toHaveBeenCalled();
 });
 it('filters by name and sorts files by newest, name or size with folders kept in the navigator',async()=>{
  vi.mocked(isTauri).mockReturnValue(true);
  const mixed={path:'/home/u',parent:'/home',entries:[{...entry('b.png','file','image',false,20),size:1},{...entry('a.png','file','image',false,10),size:9},entry('zdir','directory')],truncated:false};
  mockMediaInvoke(async c=>c==='native_media_list'?mixed:'/cache/t.png');
  const names=()=>within(screen.getByRole('list',{name:'Folder contents'})).getAllByRole('button').filter(b=>b.hasAttribute('data-media')).map(b=>b.title);
  const {rerender}=render(<I18nProvider><MediaLibrary selected={null} onSelect={vi.fn()} sort="date"/></I18nProvider>);
  await screen.findByRole('button',{name:'u',current:'location'});
  expect(names()).toEqual(['b.png','a.png']);
  rerender(<I18nProvider><MediaLibrary selected={null} onSelect={vi.fn()} sort="name"/></I18nProvider>);expect(names()).toEqual(['a.png','b.png']);
  rerender(<I18nProvider><MediaLibrary selected={null} onSelect={vi.fn()} sort="size"/></I18nProvider>);expect(names()).toEqual(['a.png','b.png']);
  rerender(<I18nProvider><MediaLibrary selected={null} onSelect={vi.fn()} filter="B."/></I18nProvider>);expect(names()).toEqual(['b.png']);
 });
 it('filters by media type, badges marked files beside their button and adds host menu entries (blocked ones say why)',async()=>{
  vi.mocked(isTauri).mockReturnValue(true);
  const mixed={path:'/home/u',parent:'/home',entries:[entry('a.png','file','image'),entry('c.mp4','file','video'),entry('s.wav','file','audio')],truncated:false};
  mockMediaInvoke(async c=>c==='native_media_list'?mixed:'/cache/t.png');
  const names=()=>within(screen.getByRole('list',{name:'Folder contents'})).getAllByRole('button').filter(b=>b.hasAttribute('data-media')).map(b=>b.title);
  const add=vi.fn();
  const props={selected:null,onSelect:vi.fn(),marks:new Map([['/home/u/c.mp4','Video 1']]),actions:(i:{name:string})=>[{label:'Add',onClick:add},{label:'Full',onClick:add,blocked:i.name==='a.png'?'limit reached':undefined}]};
  const {rerender}=render(<I18nProvider><MediaLibrary {...props}/></I18nProvider>);
  await screen.findByRole('button',{name:'u',current:'location'});
  expect(names()).toEqual(['a.png','c.mp4','s.wav']);
  expect(screen.getByRole('button',{name:'c.mp4'}).closest('li')!.dataset.mark).toBe('Video 1');
  expect(screen.getByText('Video 1').classList.contains('media-mark')).toBe(true);
  fireEvent.contextMenu(screen.getByRole('button',{name:'a.png'}),{clientX:5,clientY:5});
  const menu=within(screen.getByRole('menu',{name:'a.png'}));
  expect(menu.getAllByRole('menuitem').map(b=>b.textContent)).toEqual(['Add','Fulllimit reached','Open in folder','Delete…']);
  expect((menu.getByRole('menuitem',{name:/Full/}) as HTMLButtonElement).disabled).toBe(true);
  fireEvent.click(menu.getByRole('menuitem',{name:'Add'}));
  expect(add).toHaveBeenCalledTimes(1);expect(screen.queryByRole('menu')).toBeNull();
  rerender(<I18nProvider><MediaLibrary {...props} type="video"/></I18nProvider>);expect(names()).toEqual(['c.mp4']);
  rerender(<I18nProvider><MediaLibrary {...props} type="audio"/></I18nProvider>);expect(names()).toEqual(['s.wav']);
 });
 it('relocation refreshes files without treating a controlled selected source as a user pick',async()=>{
  vi.mocked(isTauri).mockReturnValue(true);
  let moved=false;
  mockMediaInvoke(async c=>c==='native_media_list'?{...home,entries:[{...entry('a.png','file','image'),path:moved?'/home/u/starred/a.png':'/home/u/a.png'}]}:'/cache/t.png');
  const onSelect=vi.fn();
  const item={name:'a.png',path:'/home/u/a.png',src:'asset://localhost//home/u/a.png',media:'image' as const};
  const view=render(<I18nProvider><MediaLibrary selected={item} onSelect={onSelect}/></I18nProvider>);
  await screen.findByRole('button',{name:'a.png'});
  moved=true;
  act(()=>window.dispatchEvent(new CustomEvent('deas-media-relocated',{detail:{oldPath:item.path,path:'/home/u/starred/a.png'}})));
  expect(onSelect).not.toHaveBeenCalled();
  view.rerender(<I18nProvider><MediaLibrary selected={{...item,path:'/home/u/starred/a.png',src:'asset://localhost//home/u/starred/a.png'}} onSelect={onSelect}/></I18nProvider>);
  await waitFor(()=>expect(screen.getByRole('button',{name:'a.png'}).getAttribute('aria-current')).toBe('true'));
 });
 it('shows native listing errors without inventing entries',async()=>{
  vi.mocked(isTauri).mockReturnValue(true);vi.mocked(invoke).mockRejectedValue('/home/u: permission denied');
  mount();expect((await screen.findByRole('alert')).textContent).toContain('permission denied');expect(screen.queryByRole('list')).toBeNull();
 });
 it('accepts browser drops as revocable blob URLs and selects the first media file',()=>{
  const onSelect=mount();expect(invoke).not.toHaveBeenCalled();
  const url=vi.spyOn(URL,'createObjectURL').mockReturnValue('blob:fixture');
  fireEvent.drop(screen.getByRole('complementary',{name:'Media'}),{dataTransfer:{files:[new File(['x'],'skip.txt',{type:'text/plain'}),new File(['x'],'drop.webm',{type:'video/webm'})]}});
  expect(onSelect).toHaveBeenCalledExactlyOnceWith({name:'drop.webm',media:'video',src:'blob:fixture'});
  expect(screen.getByRole('button',{name:'drop.webm'})).toBeTruthy();expect(screen.queryByText('skip.txt')).toBeNull();url.mockRestore();
  expect(screen.queryByRole('button',{name:'Star drop.webm'})).toBeNull();
  expect(invoke).not.toHaveBeenCalled();
 });
});
it('Ctrl-click starts selecting and Shift-click extends the range across the listing',async()=>{
 await deletionFixture();
 fireEvent.click(screen.getByRole('button',{name:'a.png'}),{ctrlKey:true});
 expect(screen.getByLabelText('Select a.png')).toHaveProperty('checked',true);
 fireEvent.click(screen.getByRole('button',{name:'b.jpg'}),{shiftKey:true});
 expect(screen.getByText('2 selected')).toBeTruthy();
 expect(screen.getByLabelText('Select b.jpg')).toHaveProperty('checked',true);
});
it('selection checkboxes are always visible top-right and picking without select mode shows the bulk bar',async()=>{
 await deletionFixture();
 expect(screen.getByLabelText('Select a.png')).toBeTruthy();
 expect(screen.getByLabelText('Select b.jpg')).toBeTruthy();
 expect(screen.queryByRole('group',{name:'Select media'})).toBeNull();
 fireEvent.click(screen.getByLabelText('Select a.png'));
 expect(screen.getByRole('group',{name:'Select media'})).toBeTruthy();
 expect(screen.getByRole('button',{name:'Star (1)'})).toBeTruthy();
 fireEvent.click(screen.getByRole('button',{name:'Clear selection'}));
 expect(screen.queryByRole('group',{name:'Select media'})).toBeNull();
});
it('sorts by rating descending with unrated files last by newest first',async()=>{
vi.mocked(isTauri).mockReturnValue(true);
const mixed={path:'/home/u',parent:'/home',entries:[entry('a.png','file','image',false,10),entry('b.png','file','image',false,5),entry('c.png','file','image',false,30),entry('d.png','file','image',false,20)],truncated:false};
mockMediaInvoke(async c=>c==='native_media_list'?mixed:'/cache/t.png');
const names=()=>within(screen.getByRole('list',{name:'Folder contents'})).getAllByRole('button').filter(b=>b.hasAttribute('data-media')).map(b=>b.title);
render(<I18nProvider><MediaLibrary selected={null} onSelect={vi.fn()} sort="rating" ratings={new Map([['/home/u/b.png',5],['/home/u/a.png',3]])} /></I18nProvider>);
await screen.findByRole('button',{name:'u',current:'location'});
expect(names()).toEqual(['b.png','a.png','c.png','d.png']);
});
