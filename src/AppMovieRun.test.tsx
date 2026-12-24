import {cleanup,fireEvent,render,screen,waitFor} from '@testing-library/react';
import {afterEach,expect,test,vi} from 'vitest';
import App from './App';
import {I18nProvider,LOCALE_STORAGE_KEY} from './i18n/I18nProvider';
import type {WorkbenchProps} from './features/studio/Workbench';
import type {MovieMakerProps} from './features/wizards/MovieMaker';
vi.mock('@tauri-apps/api/core',()=>({invoke:vi.fn(),isTauri:()=>false,convertFileSrc:(p:string)=>p}));
vi.mock('./lib/downloads',async original=>({...await original<typeof import('./lib/downloads')>(),readAuthStatus:async()=>[]}));
// Generate reports a running movie scene; between two scenes it reports nothing.
vi.mock('./features/studio/Workbench',()=>({Workbench:({onWizardBusy}:WorkbenchProps)=> <><button data-scene-on onClick={()=>onWizardBusy?.('movie')}/><button data-scene-off onClick={()=>onWizardBusy?.('')}/></>}));
vi.mock('./features/wizards/MovieMaker',()=>({MovieMaker:({onRunning}:MovieMakerProps)=> <><button data-run-on onClick={()=>onRunning?.(true)}/><button data-run-off onClick={()=>onRunning?.(false)}/></>}));
afterEach(()=>{cleanup();localStorage.clear();});

test('the Beginner/Advanced switch stays held for the whole movie run, also between two scenes',async()=>{
 localStorage.setItem(LOCALE_STORAGE_KEY,'en');localStorage.setItem('deas.pref.interface.experience',JSON.stringify('advanced'));
 render(<I18nProvider><App/></I18nProvider>);
 const click=(selector:string)=>fireEvent.click(document.querySelector(selector)!);
 click('[data-studio-tab="wizards"]');
 await waitFor(()=>expect(document.querySelector('[data-wizard="movie"]')).toBeTruthy());click('[data-wizard="movie"]');
 fireEvent.click(screen.getByRole('button',{name:'Quick Settings'}));
 const held=()=>(screen.getByRole('switch',{name:'Advanced'}) as HTMLButtonElement).disabled;
 expect(held()).toBe(false);
 click('[data-run-on]');click('[data-scene-on]');expect(held()).toBe(true);
 click('[data-scene-off]');expect(held()).toBe(true);
 // Stopped during a scene: held until that scene is finished.
 click('[data-scene-on]');click('[data-run-off]');expect(held()).toBe(true);
 click('[data-scene-off]');expect(held()).toBe(false);
});
