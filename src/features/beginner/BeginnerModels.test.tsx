import {afterEach,beforeEach,expect,test,vi} from 'vitest';
import {cleanup,fireEvent,render,screen,waitFor,within} from '@testing-library/react';
import {invoke} from '@tauri-apps/api/core';
import {I18nProvider} from '../../i18n/I18nProvider';
import {readDownloadCatalog} from '../../lib/downloads';
import {BeginnerModels} from './BeginnerModels';
import {ExperienceWelcome,ExperienceSwitch} from './Experience';
import {filterInstalled,installedMedia,catalogModels} from './modelCatalog';
import {MODEL_GUIDES,baseGuide,matchesGuide} from './modelGuides';
import type {LocalModel} from '../../lib/models';
vi.mock('@tauri-apps/api/core',()=>({invoke:vi.fn(async()=>null),isTauri:()=>true,convertFileSrc:(path:string)=>'asset://'+path}));
vi.mock('../../lib/downloads',async original=>({...await original<typeof import('../../lib/downloads')>(),readDownloadCatalog:vi.fn()}));
const assignFile:LocalModel={name:'my_custom_encoder.safetensors',category:'text_encoders',path:'/m/te-custom',size:1,info:null};
vi.mock('../downloads/DownloadPluginPanel',()=>({DownloadPanel:({initialEntryId,initialCategory,assign}:{initialEntryId:string;initialCategory?:string;assign?:{modelName:string;categories:readonly string[];onAssign:(m:LocalModel)=>void}})=><div data-real-download-entry={initialEntryId} data-real-download-category={initialCategory} data-assign-for={assign?.modelName} data-assign-categories={assign?.categories.join(',')}>{assign&&<button type="button" onClick={()=>assign.onAssign(assignFile)}>mock assign</button>}</div> }));
const models:LocalModel[]=[{name:'Krea.safetensors',category:'diffusion_models',path:'/m/krea',size:10,info:null,family:'krea-2'},{name:'MOSS.safetensors',category:'diffusion_models',path:'/m/moss',size:10,info:null,family:'moss-image'},{name:'video.safetensors',category:'diffusion_models',path:'/m/video',size:10,info:null,family:'minimax-h3'},{name:'unknown.safetensors',category:'checkpoints',path:'/m/unknown',size:10,info:null}];
const entries=[{id:'moss',label:'MOSS',providerId:'hf',scope:'repo' as const,locator:'provider/model',kind:'model',target:'diffusion_models',media:'image' as const},{id:'video',label:'Video',providerId:'hf',scope:'repo' as const,locator:'provider/video',kind:'model',target:'diffusion_models',media:'video' as const}];
beforeEach(()=>{localStorage.clear();localStorage.setItem('deas.locale.v1','en');vi.mocked(readDownloadCatalog).mockResolvedValue({version:1,providers:[],entries});});
afterEach(()=>{cleanup();vi.clearAllMocks();});
test('image/video uses declared capabilities, with no style categories or filename guesses',()=>{
 expect(filterInstalled(models,'image').map(m=>m.family)).toEqual(['krea-2','moss-image']);
 expect(installedMedia(models[3])).toBeUndefined();expect(filterInstalled(models,'all')).toHaveLength(4);
 expect(catalogModels(entries,'video').map(e=>e.id)).toEqual(['video']);
});

test('Music filter uses declared YuE2 and resolved ACE capabilities, never unresolved variants or image guides',async()=>{
 const musicModels=['yue2','ace-step-1-5-turbo','ace-step-1-5'].map(family=>({...models[0],family,name:family+'.safetensors',path:'/m/'+family}));
 expect(filterInstalled(musicModels,'music').map(m=>m.family)).toEqual(['yue2','ace-step-1-5-turbo']);
 expect(installedMedia(musicModels[2])).toBeUndefined();
 const use=vi.fn();render(<I18nProvider><BeginnerModels models={[...models,...musicModels]} onUse={use} onRefresh={()=>{}} reason={()=>''} loading={false}/></I18nProvider>);
 fireEvent.click(screen.getByRole('button',{name:'Music'}));
 expect(screen.getAllByRole('button',{name:/Use this model/})).toHaveLength(2);
 fireEvent.click(screen.getAllByRole('button',{name:/Use this model/})[1]);expect(use).toHaveBeenCalledWith(musicModels[1]);
 fireEvent.click(screen.getByRole('tab',{name:'Explore'}));await waitFor(()=>expect(readDownloadCatalog).toHaveBeenCalled());
 expect(document.querySelectorAll('[data-guide]')).toHaveLength(0);expect(document.querySelectorAll('.beginner-model-card')).toHaveLength(0);
 expect(invoke).not.toHaveBeenCalled();
});

test('onboarding choices and switch report the chosen experience',()=>{
 const choose=vi.fn();render(<I18nProvider><ExperienceWelcome onChoose={choose}/><ExperienceSwitch value="beginner" onChange={choose}/></I18nProvider>);
 fireEvent.click(screen.getByRole('button',{name:/A beginner/}));expect(choose).toHaveBeenCalledWith('beginner');
 fireEvent.click(screen.getByRole('switch',{name:'Advanced'}));expect(choose).toHaveBeenLastCalledWith('advanced');
});
test('installed selection uses exact model identity; Explorer hands off to the existing download panel only on click',async()=>{
 const use=vi.fn();render(<I18nProvider><BeginnerModels models={models} root="/env" onUse={use} onRefresh={()=>{}} reason={()=>''} loading={false}/></I18nProvider>);
 expect(readDownloadCatalog).not.toHaveBeenCalled();fireEvent.click(screen.getAllByRole('button',{name:/Use this model/})[0]);expect(use).toHaveBeenCalledWith(models[0]);
 fireEvent.click(screen.getByRole('tab',{name:'Explore'}));await waitFor(()=>expect(screen.getAllByRole('button',{name:/Download this model/})).toHaveLength(6));
 expect(document.querySelector('[data-real-download-entry]')).toBeNull();
 fireEvent.click(within(screen.getByRole('heading',{name:'MOSS'}).closest('article')!).getByRole('button',{name:/Download this model/}));expect(document.querySelector('[data-real-download-entry]')?.getAttribute('data-real-download-entry')).toBe('moss');
 expect(invoke).not.toHaveBeenCalled();
});

test('installed cards show contextual advice and companion links never select or download',async()=>{
 const use=vi.fn();render(<I18nProvider><BeginnerModels models={[models[0]]} onUse={use} onRefresh={()=>{}} reason={()=>''} loading={false}/></I18nProvider>);
 expect(document.querySelector('[data-model-companion="textEncoders"]')).toBeTruthy();
 fireEvent.click(screen.getByRole('button',{name:'Library · Text encoder'}));
 expect(document.querySelector('[data-real-download-category]')?.getAttribute('data-real-download-category')).toBe('text_encoders');
 expect(use).not.toHaveBeenCalled();expect(invoke).not.toHaveBeenCalled();
});

test('companion advice reads the whole library, not only the main-model cards',()=>{
 const encoder:LocalModel={name:'qwen3vl_4b_fp8_scaled.safetensors',category:'text_encoders',path:'/m/te',size:1,info:null,component:'qwen3-vl-4b'};
 const vae:LocalModel={name:'qwen_image_vae.safetensors',category:'vae',path:'/m/vae',size:1,info:null,component:'wan-2.1-vae'};
 render(<I18nProvider><BeginnerModels models={[models[0]]} library={[models[0],encoder,vae]} onUse={()=>{}} onRefresh={()=>{}} reason={()=>''} loading={false}/></I18nProvider>);
 expect(screen.getAllByRole('button',{name:/Use this model/})).toHaveLength(1);
 expect(document.querySelector('[data-model-companion]')).toBeNull();
});

test('Library opened from a card assigns the picked file to that card and the card remembers it',()=>{
 const library=[models[0],{...assignFile}];
 const view=()=>render(<I18nProvider><BeginnerModels models={[models[0]]} library={library} onUse={()=>{}} onRefresh={()=>{}} reason={()=>''} loading={false}/></I18nProvider>);
 view();
 fireEvent.click(screen.getByRole('button',{name:'Library · Text encoder'}));
 const panel=document.querySelector('[data-real-download-category]')!;
 expect(panel.getAttribute('data-assign-for')).toBe('Krea');expect(panel.getAttribute('data-assign-categories')).toBe('text_encoders,clip');
 fireEvent.click(screen.getByRole('button',{name:'mock assign'}));
 expect(document.querySelector('[data-real-download-category]')).toBeNull();
 expect(document.querySelector('[data-model-companion="textEncoders"]')).toBeNull();
 expect(document.querySelector('[data-model-assigned="textEncoders"]')?.textContent).toContain(assignFile.name);
 expect(document.querySelector('[data-model-companion="vaes"]')).toBeTruthy();
 cleanup();view();
 expect(document.querySelector('[data-model-assigned="textEncoders"]')?.textContent).toContain(assignFile.name);
 fireEvent.click(screen.getByRole('button',{name:'Clear assignment'}));
 expect(document.querySelector('[data-model-assigned]')).toBeNull();expect(document.querySelector('[data-model-companion="textEncoders"]')).toBeTruthy();
 expect(invoke).not.toHaveBeenCalled();
});

test('style tags are non-exclusive and search is accent-insensitive with multiple terms',()=>{
 expect(MODEL_GUIDES.filter(g=>matchesGuide('anime',g.name,g)).map(g=>g.id)).toEqual(['anima-base','moss-sft','krea2-raw','illustrious-base']);
 expect(MODEL_GUIDES.filter(g=>matchesGuide('anime photo',g.name,g)).map(g=>g.id)).toEqual(['moss-sft','krea2-raw']);
 expect(MODEL_GUIDES.filter(g=>matchesGuide('réaliste',g.name,g)).map(g=>g.id)).toEqual(['moss-sft','krea2-raw']);
 expect(baseGuide({...models[1],name:'moss_image_base_bf16.safetensors'})).toBeUndefined();
 expect(baseGuide({...models[1],name:'moss_image_sft_bf16.safetensors'})?.id).toBe('moss-sft');
 expect(baseGuide({...models[0],name:'custom_krea2_raw_bf16.safetensors'})).toBeUndefined();
 expect(baseGuide({...models[0],name:'krea2_turbo_bf16.safetensors'})).toBeUndefined();
 expect(baseGuide({...models[3],name:'Illustrious-XL-v0.1.safetensors'})).toBeUndefined();
});

test('Explore includes four text guides and clickable tags; Installed never invents files',async()=>{
 render(<I18nProvider><BeginnerModels models={models} onUse={()=>{}} onRefresh={()=>{}} reason={()=>''} loading={false}/></I18nProvider>);
 expect(document.querySelector('[data-featured-models]')).toBeNull();
 fireEvent.click(screen.getByRole('tab',{name:'Explore'}));
 expect(document.querySelectorAll('[data-guide]')).toHaveLength(4);
 const mossCard=document.querySelector('[data-guide="moss-sft"]')!;
 expect(mossCard.querySelector('h3')?.textContent).toBe('MOSS-Image SFT');
 expect(document.querySelector('[data-guide="moss-sft"] img')).toBeNull();
 expect(screen.queryByRole('heading',{name:'MOSS-Image Base'})).toBeNull();
 const card=document.querySelector('[data-guide="krea2-raw"]')!;
 expect(within(card as HTMLElement).getByText('How to prompt')).toBeTruthy();
 fireEvent.click(within(card as HTMLElement).getByRole('button',{name:'Search tag: photo'}));
 expect(document.querySelectorAll('[data-guide]')).toHaveLength(2);
 expect(document.querySelector('[data-guide="anima-base"]')).toBeNull();
 await waitFor(()=>expect(readDownloadCatalog).toHaveBeenCalled());
 expect(invoke).not.toHaveBeenCalled();
});
test('catalog failure is visible and forwarded to the central native log without error payloads',async()=>{
 vi.mocked(readDownloadCatalog).mockRejectedValue(new Error('private token must not cross logging boundary'));
 render(<I18nProvider><BeginnerModels models={[]} onUse={()=>{}} onRefresh={()=>{}} reason={()=>''} loading={false}/></I18nProvider>);
 fireEvent.click(screen.getByRole('tab',{name:'Explore'}));await waitFor(()=>expect(screen.getByRole('alert').textContent).toContain('could not be loaded'));
 expect(invoke).toHaveBeenCalledWith('native_logs_beginner_error',{operation:'catalog'});
 expect(screen.queryByText(/private token/)).toBeNull();
});

test('installed video models show their saved video cover, not a broken image',()=>{
 const civitai={modelId:1,versionId:2,name:'H3 video',preview:'https://image.civitai.com/x/original=true/1.mp4',previewKind:'video'};
 const clip:LocalModel={...models[2],name:'h3.safetensors',path:'/m/h3',localPreview:'/m/h3.mp4',info:{civitai} as unknown as LocalModel['info']};
 const remoteOnly:LocalModel={...clip,name:'h3b.safetensors',path:'/m/h3b',localPreview:undefined};
 const still:LocalModel={...models[0],path:'/m/still',localPreview:'/m/still.webp'};
 const view=render(<I18nProvider><BeginnerModels models={[clip,remoteOnly,still]} onUse={()=>{}} onRefresh={()=>{}} reason={()=>''} loading={false}/></I18nProvider>);
 const covers=[...view.container.querySelectorAll('.beginner-model-image')];
 expect(covers).toHaveLength(3);
 // No card may hand a video URL to an <img>.
 for(const img of view.container.querySelectorAll('.beginner-model-image img'))expect(img.getAttribute('src')).not.toMatch(/\.mp4/);
 expect(covers[0].querySelector('video')).not.toBeNull();
 expect(covers[1].querySelector('video')).not.toBeNull();
 expect(covers[2].querySelector('img')?.getAttribute('src')).toBe('asset:///m/still.webp');
 fireEvent.click(covers[0]);
 const dialog=document.querySelector('.beginner-preview-dialog') as HTMLElement;
 expect(dialog.querySelector('video')?.getAttribute('src')).toBe('asset:///m/h3.mp4');
 expect(dialog.querySelector('img')).toBeNull();
});
