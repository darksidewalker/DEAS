import { dock, evidence } from './Workbench.testHarness';
import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { beforeEach, expect, test, vi } from 'vitest';
import { clearInstalledListing } from '../downloads/installedListing';
import { Workbench } from './Workbench';
import { I18nProvider } from '../../i18n/I18nProvider';
import { checkRecipePrerequisites } from '../../lib/recipePrerequisites';
import { scanModels } from '../../lib/models';
import { backendIndexGap } from '../../lib/modelLibrary';

beforeEach(clearInstalledListing);

test('backend names missing from the index form one stable key across path separators and folders',()=>{
 const models=[{category:'checkpoints',name:'Illustrious/a.safetensors'},{category:'unet',name:'wan/high.safetensors'},{category:'loras',name:'style.safetensors'}];
 expect(backendIndexGap(models,{checkpoints:['Illustrious\\a.safetensors'],loras:['style.safetensors'],diffusionModels:['wan\\high.safetensors']})).toBe('');
 expect(backendIndexGap(models,{checkpoints:['Illustrious\\B.safetensors','Illustrious\\a.safetensors'],loras:['new.safetensors']})).toBe('illustrious/b.safetensors\nnew.safetensors');
 // A LoRA file is not a checkpoint just because the name matches.
 expect(backendIndexGap([{category:'loras',name:'x.safetensors'}],{checkpoints:['x.safetensors']})).toBe('x.safetensors');
});

test('hand-placed files the backend lists are announced next to Reload without an implicit rescan',async()=>{
 const listed={category:'checkpoints',name:'sdxl/base.safetensors',path:'/m/checkpoints/sdxl/base.safetensors',size:1,info:null};
 vi.mocked(scanModels).mockResolvedValue([listed]);
 vi.mocked(checkRecipePrerequisites).mockResolvedValue({...evidence,allowlist:{...evidence.allowlist,checkpoints:['sdxl\\base.safetensors','Illustrious\\new.safetensors'],loras:[]}});
 render(<I18nProvider><Workbench endpoint={evidence.baseUrl} roots={{models:'/m'}}/></I18nProvider>);
 dock('Models');
 await waitFor(()=>expect(document.querySelector('[data-index-gap]')?.getAttribute('data-index-gap')).toBe('1'));
 const reload=document.querySelector<HTMLButtonElement>('[data-run-load]')!;
 expect(reload.getAttribute('aria-describedby')).toBe('studio-index-gap');
 expect(document.getElementById('studio-index-gap')?.textContent).toContain('1 model file');
 expect(scanModels).toHaveBeenCalledTimes(1);
 vi.mocked(scanModels).mockResolvedValue([listed,{...listed,name:'Illustrious/new.safetensors',path:'/m/checkpoints/Illustrious/new.safetensors'}]);
 fireEvent.click(reload);
 await waitFor(()=>expect(document.querySelector('[data-index-gap]')).toBeNull());
 expect(scanModels).toHaveBeenLastCalledWith('/m',[],true);
 expect(reload.hasAttribute('aria-describedby')).toBe(false);
});

test('shows a backend-only LoRA when Reload cannot index it and keeps its selection when it becomes local',async()=>{
 const backendName='styles\\backend.safetensors';
 const localName='styles/backend.safetensors';
 const listed={category:'loras',name:localName,path:'/m/loras/styles/backend.safetensors',size:1,info:null};
 vi.mocked(scanModels).mockResolvedValue([]);
 vi.mocked(checkRecipePrerequisites).mockResolvedValue({...evidence,allowlist:{...evidence.allowlist,loras:[backendName,'../invalid.safetensors','styles/unsupported.gguf']}});
 render(<I18nProvider><Workbench endpoint={evidence.baseUrl} roots={{models:'/m'}}/></I18nProvider>);
 dock('LoRAs');
 const filter=screen.getByRole<HTMLInputElement>('checkbox',{name:'Backend-only LoRAs'});
 expect(filter.checked).toBe(false);
 await waitFor(()=>expect(checkRecipePrerequisites).toHaveBeenCalled());
 expect(screen.queryByRole('button',{name:backendName})).toBeNull();
 fireEvent.click(filter);
 const tile=await screen.findByRole('button',{name:backendName});
 expect(tile.hasAttribute('data-backend-only')).toBe(true);
 expect(tile.getAttribute('aria-description')).toBe('Listed by ComfyUI. Local metadata is unavailable.');
 expect(document.getElementById('studio-index-gap')).toBeNull();
 expect(screen.queryByRole('button',{name:'../invalid.safetensors'})).toBeNull();
 expect(screen.queryByRole('button',{name:'styles/unsupported.gguf'})).toBeNull();
 fireEvent.click(tile);
 expect(tile.getAttribute('aria-pressed')).toBe('true');
 expect(document.querySelector('[data-index-gap]')).toBeNull();

 const reload=document.querySelector<HTMLButtonElement>('[data-run-load]')!;
 fireEvent.click(reload);
 await waitFor(()=>expect(scanModels).toHaveBeenLastCalledWith('/m',[],true));
 await waitFor(()=>expect(reload.disabled).toBe(false));
 expect(screen.getByRole('button',{name:backendName}).getAttribute('aria-pressed')).toBe('true');

 vi.mocked(scanModels).mockResolvedValue([listed]);
 fireEvent.click(reload);
 await waitFor(()=>expect(screen.queryByRole('button',{name:backendName})).toBeNull());
 expect(screen.queryByRole('button',{name:localName})).toBeNull();
 fireEvent.click(filter);
 const localTile=await screen.findByRole('button',{name:localName});
 expect(localTile.getAttribute('aria-pressed')).toBe('true');
 expect(localTile.hasAttribute('data-backend-only')).toBe(false);
 expect(localTile.hasAttribute('aria-description')).toBe(false);
 expect(screen.queryByRole('button',{name:backendName})).toBeNull();
});

test('Reload reads the backend LoRA list even if the local index cannot be refreshed',async()=>{
 const choices=(name:string)=>({...evidence,allowlist:{...evidence.allowlist,loras:[name]}});
 vi.mocked(scanModels).mockResolvedValue([]);
 vi.mocked(checkRecipePrerequisites).mockResolvedValue(choices('old.safetensors'));
 render(<I18nProvider><Workbench endpoint={evidence.baseUrl} roots={{models:'/m'}}/></I18nProvider>);
 dock('LoRAs');
 fireEvent.click(screen.getByRole('checkbox',{name:'Backend-only LoRAs'}));
 await screen.findByRole('button',{name:'old.safetensors'});
 vi.mocked(scanModels).mockRejectedValueOnce(new Error('Fixture model folder is unavailable'));
 vi.mocked(checkRecipePrerequisites).mockResolvedValue(choices('updated.safetensors'));
 fireEvent.click(document.querySelector<HTMLButtonElement>('[data-run-load]')!);
 await screen.findByRole('button',{name:'updated.safetensors'});
 expect(screen.queryByRole('button',{name:'old.safetensors'})).toBeNull();
 expect(scanModels).toHaveBeenLastCalledWith('/m',[],true);
});

test.each(['checkpoint','LoRA'])('a selected %s deleted outside DEAS is reported as gone after one automatic re-read',async(kind)=>{
 const a={category:'checkpoints',name:'a.safetensors',family:'sdxl',path:'/m/checkpoints/a.safetensors',size:1,info:null};
 const gone=kind==='LoRA'?{...a,category:'loras',name:'gone.safetensors',path:'/m/loras/gone.safetensors'}:{...a,name:'gone.safetensors',path:'/m/checkpoints/gone.safetensors'};
 localStorage.setItem('deas.pref.studio.run.checkpoint',JSON.stringify(kind==='LoRA'?a.name:gone.name));
 if(kind==='LoRA')localStorage.setItem('deas.pref.studio.run.loras',JSON.stringify([{name:gone.name,strength:1}]));
 vi.mocked(scanModels).mockImplementation(async(_root,_extra,refresh)=>refresh?[a]:[a,gone]);
 vi.mocked(checkRecipePrerequisites).mockResolvedValue({...evidence,allowlist:{...evidence.allowlist,checkpoints:[a.name],loras:[]}});
 render(<I18nProvider><Workbench endpoint={evidence.baseUrl} roots={{models:'/m'}}/></I18nProvider>);
 await waitFor(()=>expect(document.body.textContent).toContain('gone.safetensors (file not found: it was deleted, moved or renamed. Choose another file)'));
 expect(document.body.textContent).not.toContain('not listed by this backend');
 expect(screen.getByRole('button',{name:'Run'})).toHaveProperty('disabled',true);
 expect(vi.mocked(scanModels).mock.calls.filter(call=>call[2])).toHaveLength(1);
});

test('a selected LoRA the backend does not list blocks Run without repeated re-reads',async()=>{
 const a={category:'checkpoints',name:'a.safetensors',family:'sdxl',path:'/m/checkpoints/a.safetensors',size:1,info:null};
 const lora={...a,category:'loras',name:'only-here.safetensors',path:'/m/loras/only-here.safetensors'};
 localStorage.setItem('deas.pref.studio.run.loras',JSON.stringify([{name:lora.name,strength:1}]));
 vi.mocked(scanModels).mockImplementation(async()=>[a,lora]);
 vi.mocked(checkRecipePrerequisites).mockResolvedValue({...evidence,allowlist:{...evidence.allowlist,checkpoints:[a.name],loras:[]}});
 render(<I18nProvider><Workbench endpoint={evidence.baseUrl} roots={{models:'/m'}}/></I18nProvider>);
 await waitFor(()=>expect(document.body.textContent).toContain('Selected file is not listed by this backend: LoRA: only-here.safetensors'));
 await waitFor(()=>expect(vi.mocked(scanModels).mock.calls.filter(call=>call[2])).toHaveLength(1));
 await act(async()=>{await new Promise(resolve=>setTimeout(resolve,50));});
 expect(vi.mocked(scanModels).mock.calls.filter(call=>call[2])).toHaveLength(1);
 expect(screen.getByRole('button',{name:'Run'})).toHaveProperty('disabled',true);
});
