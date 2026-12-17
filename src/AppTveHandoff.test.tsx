import { cleanup, fireEvent, render, screen, act } from '@testing-library/react';
import { afterEach, expect, test, vi } from 'vitest';
import App from './App';
import { I18nProvider, LOCALE_STORAGE_KEY } from './i18n/I18nProvider';
import { sendToTve, type MediaItem } from './lib/media';

vi.mock('@tauri-apps/api/core',()=>({invoke:vi.fn(),isTauri:()=>false,convertFileSrc:(p:string)=>p}));
vi.mock('./lib/downloads',async original=>({...await original<typeof import('./lib/downloads')>(),readAuthStatus:async()=>[]}));
vi.mock('./features/studio/Workbench',()=>({Workbench:()=> <div data-fixture-workbench/>}));
vi.mock('./features/studio/TrueVideoEnhancer',()=>({TrueVideoEnhancer:({incoming}:{incoming?:{item:MediaItem;n:number}})=> <p data-fixture-tve>{incoming?`${incoming.n}:${incoming.item.path}`:'empty'}</p>}));
afterEach(()=>{cleanup();localStorage.clear();});

test('Send to TVE from any tab opens Studio → TVE with that video; pictures and Beginner are ignored',()=>{
 localStorage.setItem(LOCALE_STORAGE_KEY,'en');
 render(<I18nProvider><App/></I18nProvider>);
 fireEvent.click(screen.getByRole('tab',{name:'Library'}));
 expect(document.querySelector('[data-fixture-tve]')).toBeNull();
 act(()=>{expect(sendToTve({name:'p.png',src:'p',media:'image',path:'/out/p.png'})).toBe(false);});
 expect(screen.getByRole('tab',{name:'Library',selected:true})).toBeTruthy();
 act(()=>{expect(sendToTve({name:'a.mp4',src:'a',media:'video',path:'/out/a.mp4'})).toBe(true);});
 expect(screen.getByRole('tab',{name:'TVE',selected:true})).toBeTruthy();
 const tve=document.querySelector('[data-fixture-tve]')!;
 expect(tve.textContent).toBe('1:/out/a.mp4');expect(tve.closest('[hidden]')).toBeNull();
 fireEvent.click(screen.getByRole('tab',{name:'Library'}));
 act(()=>{sendToTve({name:'a.mp4',src:'a',media:'video',path:'/out/a.mp4'});});
 expect(document.querySelector('[data-fixture-tve]')!.textContent).toBe('2:/out/a.mp4');
 expect(screen.getByRole('tab',{name:'TVE',selected:true})).toBeTruthy();
});

test('Beginner has no TVE tab, so a stray hand-over leaves the page alone',()=>{
 localStorage.setItem(LOCALE_STORAGE_KEY,'en');localStorage.setItem('deas.pref.interface.experience',JSON.stringify('beginner'));
 render(<I18nProvider><App/></I18nProvider>);
 act(()=>{sendToTve({name:'a.mp4',src:'a',media:'video',path:'/out/a.mp4'});});
 expect(document.querySelector('[data-fixture-tve]')).toBeNull();
});
