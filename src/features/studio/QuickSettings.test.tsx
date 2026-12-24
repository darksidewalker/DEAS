import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { beforeEach, expect, test, vi } from 'vitest';
import { invoke, isTauri } from '@tauri-apps/api/core';
import { I18nProvider } from '../../i18n/I18nProvider';
import { QuickSettings } from './QuickSettings';
import { applySavedScheme, refreshThemePacks } from '../../lib/theme';
import { revealTarget, searchIndex } from '../../lib/search';

vi.mock('@tauri-apps/api/core',()=>({invoke:vi.fn(),isTauri:vi.fn(()=>false),convertFileSrc:(path:string)=>`asset://localhost/${path}`}));
beforeEach(async()=>{vi.mocked(invoke).mockReset();vi.mocked(isTauri).mockReturnValue(false);await refreshThemePacks();});

test('Quick Settings exposes separate layout and authoring reset requests and closes with Escape',()=>{
 localStorage.setItem('deas.locale.v1','en');
 const layout=vi.fn(),defaults=vi.fn();window.addEventListener('deas:reset-studio-layout',layout);window.addEventListener('deas:request-studio-defaults',defaults);
 const target=document.createElement('div');target.setAttribute('data-workbench','');document.body.append(target);
 const view=render(<I18nProvider><QuickSettings/></I18nProvider>);
 const trigger=screen.getByRole('button',{name:'Quick Settings'});
 fireEvent.click(trigger);fireEvent.click(screen.getByRole('button',{name:'Reset layout'}));
 expect(layout).toHaveBeenCalledOnce();expect(defaults).not.toHaveBeenCalled();expect(trigger.getAttribute('aria-expanded')).toBe('false');
 fireEvent.click(trigger);fireEvent.click(screen.getByRole('button',{name:'Reset to defaults…'}));expect(defaults).toHaveBeenCalledOnce();
 fireEvent.click(trigger);fireEvent.keyDown(window,{key:'Escape'});expect(trigger.getAttribute('aria-expanded')).toBe('false');expect(document.activeElement).toBe(trigger);
 view.unmount();target.remove();window.removeEventListener('deas:reset-studio-layout',layout);window.removeEventListener('deas:request-studio-defaults',defaults);
});

test.each(['beginner','advanced'] as const)('experience switch sits directly above Reset layout and forwards changes from %s',experience=>{
 localStorage.setItem('deas.locale.v1','en');
 const onExperience=vi.fn();
 const view=render(<I18nProvider><QuickSettings experience={experience} onExperience={onExperience}/></I18nProvider>);
 expect(document.querySelector('.experience-switch')).toBeNull();
 fireEvent.click(screen.getByRole('button',{name:'Quick Settings'}));
 const group=document.querySelector('.experience-switch')!;
 expect(group.nextElementSibling).toBe(screen.getByRole('button',{name:'Reset layout'}));
 const toggle=screen.getByRole('switch',{name:'Advanced'});
 expect(toggle.getAttribute('aria-checked')).toBe(String(experience==='advanced'));
 fireEvent.click(toggle);expect(onExperience).toHaveBeenLastCalledWith(experience==='advanced'?'beginner':'advanced');
 view.unmount();
});

test('experience search opens closed Quick Settings and reveals the switch',()=>{
 localStorage.setItem('deas.locale.v1','en');
 const view=render(<I18nProvider><QuickSettings experience="advanced" onExperience={vi.fn()}/></I18nProvider>);
 const entry=searchIndex.find(e=>e.label==='beginner.experience')!;
 expect(entry).toBeTruthy();
 expect(document.querySelector(entry.target)).toBeNull();
 act(()=>{revealTarget(entry.target);});
 expect(screen.getByRole('button',{name:'Quick Settings'}).getAttribute('aria-expanded')).toBe('true');
 expect(revealTarget(entry.target).state).toBe('revealed');
 expect(document.querySelector(entry.target)?.classList.contains('search-flash')).toBe(true);
 view.unmount();
});

test('reset actions explain why they are unavailable before Studio mounts',()=>{
 localStorage.setItem('deas.locale.v1','en');
 const request=vi.fn();window.addEventListener('deas:reset-studio-layout',request);window.addEventListener('deas:request-studio-defaults',request);
 const view=render(<I18nProvider><QuickSettings/></I18nProvider>);
 fireEvent.click(screen.getByRole('button',{name:'Quick Settings'}));
 for(const name of ['Reset layout','Reset to defaults…']){
  const action=screen.getByRole('button',{name});
  expect(action.hasAttribute('disabled')).toBe(true);
  expect(document.getElementById(action.getAttribute('aria-describedby')!)?.textContent).toBe('Open Studio first to enable reset actions.');
  fireEvent.click(action);
 }
 expect(request).not.toHaveBeenCalled();
 view.unmount();window.removeEventListener('deas:reset-studio-layout',request);window.removeEventListener('deas:request-studio-defaults',request);
});

test('a colour scheme applies at once, is remembered and survives a reload; Default removes it',()=>{
 localStorage.setItem('deas.locale.v1','en');localStorage.setItem('deas.pref.appearance.scheme',JSON.stringify('voud'));applySavedScheme();
 const view=render(<I18nProvider><QuickSettings/></I18nProvider>);
 fireEvent.click(screen.getByRole('button',{name:'Quick Settings'}));
 const schemes=screen.getByRole('group',{name:'Colour scheme'});
 expect([...schemes.querySelectorAll('button')].map(b=>b.textContent)).toEqual(['Default','Liiti Pink','VOID','Alluring Abyss','Slimy Teal','Clawy Grey','Android White',"Dragon's Hoard"]);
 expect(screen.getByRole('button',{name:'VOID'}).getAttribute('aria-pressed')).toBe('true');
 fireEvent.click(screen.getByRole('button',{name:'VOID'}));
 expect(document.documentElement.dataset.theme).toBe('voud');
 expect(JSON.parse(localStorage.getItem('deas.pref.appearance.scheme')!)).toBe('voud');
 expect(screen.getByRole('button',{name:'VOID'}).getAttribute('aria-pressed')).toBe('true');
 delete document.documentElement.dataset.theme;applySavedScheme();expect(document.documentElement.dataset.theme).toBe('voud');
 fireEvent.click(screen.getByRole('button',{name:'Alluring Abyss'}));
 expect(document.documentElement.dataset.theme).toBe('alluring-abyss');
 expect(JSON.parse(localStorage.getItem('deas.pref.appearance.scheme')!)).toBe('alluring-abyss');
 expect(screen.getByRole('button',{name:'Alluring Abyss'}).getAttribute('aria-pressed')).toBe('true');
 delete document.documentElement.dataset.theme;applySavedScheme();expect(document.documentElement.dataset.theme).toBe('alluring-abyss');
 fireEvent.click(screen.getByRole('button',{name:'Default'}));
 expect(document.documentElement.dataset.theme).toBeUndefined();
 view.unmount();
});

test('theme controls are searchable before opening Quick Settings and unavailable without a native environment',async()=>{
 localStorage.setItem('deas.locale.v1','en');
 const view=render(<I18nProvider><QuickSettings/></I18nProvider>);
 for(const key of ['theme.ui.refresh','theme.ui.editThemes']){
  const entry=searchIndex.find(e=>e.label===key)!;expect(entry).toBeTruthy();
  act(()=>{revealTarget(entry.target);});
  expect(revealTarget(entry.target).state).toBe('disabled');
 }
 expect(screen.getByRole('button',{name:'Quick Settings'}).getAttribute('aria-expanded')).toBe('true');
 expect(invoke).not.toHaveBeenCalled();view.unmount();
});

test('refresh reloads the environment catalog and opening the editor reports failure without hiding it behind a scan',async()=>{
 localStorage.setItem('deas.locale.v1','en');vi.mocked(isTauri).mockReturnValue(true);
 vi.mocked(invoke).mockImplementation(async command=>{
  if(command==='native_theme_packs')return {directory:'/env/themes',packs:[],warnings:[]};
  if(command==='native_theme_editor')throw Error('editor unavailable');
  if(command==='native_spellcheck_status')return {available:true,installed:true};
  throw Error('Unexpected fixture IPC '+command);
 });
 const view=render(<I18nProvider><QuickSettings root="/env"/></I18nProvider>);
 fireEvent.click(screen.getByRole('button',{name:'Quick Settings'}));
 await waitFor(()=>expect(screen.getByRole('button',{name:'Refresh themes'}).matches(':disabled')).toBe(false));
 expect(invoke).toHaveBeenCalledWith('native_theme_packs',{root:'/env'});
 fireEvent.click(screen.getByRole('button',{name:'Refresh themes'}));
 await waitFor(()=>expect(vi.mocked(invoke).mock.calls.filter(([c])=>c==='native_theme_packs')).toHaveLength(2));
 fireEvent.click(screen.getByRole('button',{name:'Edit themes'}));
 await screen.findByText('Could not open the theme editor. See Logs.');
 expect(invoke).toHaveBeenCalledWith('native_theme_editor',{root:'/env'});
 expect(vi.mocked(invoke).mock.calls.filter(([c])=>c==='native_theme_packs')).toHaveLength(2);
 view.unmount();await refreshThemePacks();
});

test('Edit themes renders the offline editor inside DEAS and its bridge serves the environment themes',async()=>{
 localStorage.setItem('deas.locale.v1','en');vi.mocked(isTauri).mockReturnValue(true);
 vi.mocked(invoke).mockImplementation(async command=>{
  if(command==='native_theme_packs')return {directory:'/env/themes',packs:[],warnings:[]};
  if(command==='native_theme_editor')return '/env/theme-packs/EDIT-THEMES.html';
  if(command==='native_theme_folders')return {folders:['new-theme'],misnamed:[]};
  if(command==='native_theme_read')return btoa('{"schemaVersion":1}');
  if(command==='native_theme_write')return null;
  if(command==='native_spellcheck_status')return {available:true,installed:true};
  throw Error('Unexpected fixture IPC '+command);
 });
 const view=render(<I18nProvider><QuickSettings root="/env"/></I18nProvider>);
 fireEvent.click(screen.getByRole('button',{name:'Quick Settings'}));
 await waitFor(()=>expect(screen.getByRole('button',{name:'Edit themes'}).matches(':disabled')).toBe(false));
 fireEvent.click(screen.getByRole('button',{name:'Edit themes'}));
 const dialog=await screen.findByRole('dialog',{name:'Edit themes'});
 const frame=dialog.querySelector('iframe')!;
 expect(frame.getAttribute('src')).toContain('EDIT-THEMES.html');
 // Requests from any other window are ignored; only the editor frame's own messages are served.
 const replies:Record<string,unknown>[]=[];
 frame.contentWindow!.postMessage=(body)=>{replies.push(body);};
 window.dispatchEvent(new MessageEvent('message',{data:{source:'deas-theme-editor',id:'x',op:'folders'},source:window}));
 await waitFor(()=>expect(vi.mocked(invoke).mock.calls.filter(([c])=>c==='native_theme_folders')).toHaveLength(0));
 window.dispatchEvent(new MessageEvent('message',{data:{source:'deas-theme-editor',id:'1',op:'folders'},source:frame.contentWindow}));
 await waitFor(()=>expect(replies).toContainEqual({source:'deas-theme-host',id:'1',folders:['new-theme'],misnamed:[]}));
 window.dispatchEvent(new MessageEvent('message',{data:{source:'deas-theme-editor',id:'2',op:'write',folder:'new-theme',path:'theme.json',base64:btoa('{}')},source:frame.contentWindow}));
 await waitFor(()=>expect(invoke).toHaveBeenCalledWith('native_theme_write',{root:'/env',folder:'new-theme',path:'theme.json',base64:btoa('{}')}));
 await waitFor(()=>expect(vi.mocked(invoke).mock.calls.filter(([c])=>c==='native_theme_packs')).toHaveLength(2));
 fireEvent.keyDown(window,{key:'Escape'});
 await waitFor(()=>expect(screen.queryByRole('dialog')).toBeNull());
 view.unmount();await refreshThemePacks();
});

test('the Free RAM/VRAM now button frees through the native bridge and is greyed without one',async()=>{
 localStorage.setItem('deas.locale.v1','en');
 vi.mocked(isTauri).mockReturnValue(true);
 vi.mocked(invoke).mockImplementation(async(command:string)=>{
  if(command==='native_spellcheck_status')return {available:true,installed:true};
  return undefined;
 });
 const view=render(<I18nProvider><QuickSettings/></I18nProvider>);
 fireEvent.click(screen.getByRole('button',{name:'Quick Settings'}));
 const free=document.querySelector('[data-quick-free-memory]') as HTMLButtonElement;
 expect(free.textContent).toBe('Free RAM/VRAM now');
 expect(free.disabled).toBe(false);
 fireEvent.click(free);
 await waitFor(()=>expect(invoke).toHaveBeenCalledWith('native_free_memory'));
 await screen.findByText('Models unloaded and caches freed.');
 expect(document.querySelector('[data-quick-free-note]')?.textContent).toBe('Models unloaded and caches freed.');
 view.unmount();
 // Without a native environment the same button is disabled and no free request can leave.
 vi.mocked(isTauri).mockReturnValue(false);
 const offline=render(<I18nProvider><QuickSettings/></I18nProvider>);
 fireEvent.click(screen.getByRole('button',{name:'Quick Settings'}));
 const offlineFree=document.querySelector('[data-quick-free-memory]') as HTMLButtonElement;
 expect(offlineFree.disabled).toBe(true);
 fireEvent.click(offlineFree);
 expect(vi.mocked(invoke).mock.calls.filter(([c])=>c==='native_free_memory')).toHaveLength(1);
 offline.unmount();
});

test('holds the Beginner/Advanced switch while a movie is being made, and says why',()=>{
 localStorage.setItem('deas.locale.v1','en');const onExperience=vi.fn();
 const at=(locked:boolean)=><I18nProvider><QuickSettings experience="advanced" onExperience={onExperience} experienceLocked={locked}/></I18nProvider>;
 const view=render(at(true));fireEvent.click(screen.getByRole('button',{name:'Quick Settings'}));
 const control=screen.getByRole('switch',{name:'Advanced'}) as HTMLButtonElement;
 expect(control.disabled).toBe(true);
 expect(document.getElementById(control.getAttribute('aria-describedby')!)!.textContent).toBe('Available again when “Make the movie” is finished or stopped and no movie scene is running.');
 view.rerender(at(false));fireEvent.click(screen.getByRole('switch',{name:'Advanced'}));
 expect(onExperience).toHaveBeenCalledWith('beginner');
});
