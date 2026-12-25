import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { invoke, isTauri } from '@tauri-apps/api/core';
import AiOSetup from './AiOSetup';
import { I18nProvider } from '../../i18n/I18nProvider';
import { defaultLlmConfig } from '../../lib/llm';
import type { NativeEnvironmentInfo, NativeInstallRequest, NativeSpace } from '../../lib/setup';

vi.mock('@tauri-apps/api/webview',()=>({getCurrentWebview:()=>({onDragDropEvent:async()=>()=>{}})}));
vi.mock('../../lib/downloads',async original=>({...await original<typeof import('../../lib/downloads')>(),readAuthStatus:vi.fn(async()=>[])}));
vi.mock('@tauri-apps/api/core',()=>({invoke:vi.fn(),isTauri:vi.fn(()=>true)}));
const request:NativeInstallRequest={storagePath:'/env/deas',backend:'cpu',features:['director','forge','refmods','continuity'],options:{sage:false,radial:false,flash:false,ffmpeg:false},comfyRef:'master'};
const plan=(r:NativeInstallRequest,extra:object={})=>({id:'plan',request:r,steps:[],warnings:[],unsupportedOptions:[],canExecute:true,...extra});
const space=(level:NativeSpace['level'],free=50e9):NativeSpace=>({free,needed:12e9,level});
const info=(extra:Partial<NativeEnvironmentInfo>={}):NativeEnvironmentInfo=>({nodepack:{reference:'main',revision:'1e2a4a472b1593c0fa9be37ea80da498cff15ac4'},tools:[{id:'git',source:'system',missing:[],installable:false,hint:null},{id:'ffmpeg',source:'missing',missing:['ffprobe'],installable:true,hint:null}],interrupted:null,space:{comfy:space('ok'),torch:space('ok'),reinstall:space('ok')},...extra});
type Answer=(command:string,args:Record<string,unknown>)=>unknown;
let answer:Answer=()=>undefined;
const calls=(name:string)=>vi.mocked(invoke).mock.calls.filter(([c])=>c===name).map(([,a])=>a);
beforeEach(()=>{
 localStorage.clear();localStorage.setItem('deas.pref.backend.autostart','false');localStorage.setItem('deas.locale','en');
 vi.mocked(isTauri).mockReturnValue(true);
 vi.mocked(invoke).mockImplementation(async(command,args)=>{
  const own=answer(command,(args??{}) as Record<string,unknown>);if(own!==undefined)return own;
  if(command==='native_theme_packs')return {directory:'/t',packs:[],warnings:[]};
  if(command==='native_llm_read')return defaultLlmConfig;if(command==='native_llm_models')return {models:[],warnings:[]};
  if(command==='native_install_defaults')return {storagePath:'/env/deas',backend:'cpu',hardware:null,warnings:[]};
  if(command==='native_install_plan')return plan((args as {request:NativeInstallRequest}).request);
  if(command==='native_install_unfinished')return null;
  if(command==='native_settings_read')return {};
  if(command==='native_torch_update_check')return {from:['torch==2'],to:null,blocked:null};
  return {state:'stopped',endpoint:null,error:null,generationReady:false};
 });
});
afterEach(()=>{cleanup();vi.resetAllMocks();answer=()=>undefined;});
const mount=()=>{render(<I18nProvider><AiOSetup onConnectExisting={vi.fn()}/></I18nProvider>);fireEvent.click(screen.getByRole('tab',{name:'Backend'}));};
/** An installed environment, reopened from the remembered folder. */
const installed=(value:NativeEnvironmentInfo,more:Answer=()=>undefined)=>{
 localStorage.setItem('deas.pref.install.root','"/env/deas"');
 answer=(command,args)=>{const own=more(command,args);if(own!==undefined)return own;
  if(command==='native_files_present')return [true];
  if(command==='native_install_plan')return plan(request,{reopenId:'open'});
  if(command==='native_install_open')return {state:'succeeded',stepId:null,logs:[],error:null};
  if(command==='native_environment_info')return value;};
 mount();
};
const openBackend=async()=>{await screen.findByRole('tab',{name:'Studio',selected:true});fireEvent.click(screen.getByRole('tab',{name:'Backend'}));};

it('names what stopped on the next start, continues with the same choices and can start over',async()=>{
 const stopped={...request,storagePath:'/other/place',comfyRef:'v0.50.0',nodepackRef:'v0.5.70',features:[] as never[]};
 localStorage.setItem('deas.pref.install.unfinished','"/other/place"');
 answer=(command,args)=>{
  if(command==='native_install_unfinished')return (args.storagePath==='/other/place')?{run:'install',state:'running',step:'torch',error:null,at:1700000000,request:stopped}:null;
  if(command==='native_install_plan')return args.unfinished?plan(args.request as NativeInstallRequest,{unfinished:args.unfinished}):undefined;
  if(command==='native_install_start')return {state:'running',stepId:'uv',logs:['continued'],error:null};
  if(command==='native_install_status')return {state:'running',stepId:'uv',logs:['continued'],error:null};
 };
 mount();
 const card=await screen.findByRole('group',{name:'Unfinished installation'});
 expect(card.textContent).toContain('DEAS or the PC stopped');expect(card.textContent).toContain('It stopped at: Torch.');
 expect((screen.getByLabelText('Storage directory') as HTMLInputElement).value).toBe('/other/place');
 await screen.findByRole('button',{name:'Continue installation'});
 expect(calls('native_install_plan').at(-1)).toEqual({request:stopped,unfinished:'resume'});
 fireEvent.click(within(card).getByLabelText('Start over instead of continuing'));
 expect(card.textContent).toContain('your own files stay');
 fireEvent.click(await screen.findByRole('button',{name:'Start over'}));
 await screen.findByText('continued');
 expect(calls('native_install_plan').at(-1)).toEqual({request:stopped,unfinished:'clean'});
 expect(calls('native_install_start')).toEqual([{planId:'plan',confirmed:true}]);
});

it('offers the folder a failed run left instead of silently taking another, and can still take another',async()=>{
 answer=(command,args)=>{
  if(command==='native_install_plan'){const r=args.request as NativeInstallRequest;if(r.storagePath==='/env/deas'&&!args.unfinished)throw 'This folder holds an unfinished DEAS installation: …';return plan(r);}
  if(command==='native_install_unfinished')return {run:'install',state:'failed',step:'uv',error:'no route to host',at:1700000000,request};
 };
 mount();
 const card=await screen.findByRole('group',{name:'Unfinished installation'});
 expect(card.textContent).toContain('The last installation failed.');expect(card.textContent).toContain('no route to host');
 fireEvent.click(within(card).getByRole('button',{name:'Use another folder'}));
 expect((screen.getByLabelText('Storage directory') as HTMLInputElement).value).toBe('/env/deas-2');
 await screen.findByRole('button',{name:'Start install'});expect(screen.queryByRole('group',{name:'Unfinished installation'})).toBeNull();
 expect(calls('native_install_plan').at(-1)).toEqual({request:{...request,storagePath:'/env/deas-2'}});
});

it('refuses a drive that is too full and guides to Git, then checks again',async()=>{
 let ready=false;
 answer=(command,args)=>command==='native_install_plan'?plan(args.request as NativeInstallRequest,ready?{space:space('ok')}:{canExecute:false,space:space('short',3e9),unsupportedOptions:['git: Git is not installed. Install your distribution\'s package (`sudo pacman -S git`), then check again']}):undefined;
 mount();
 const start=await screen.findByRole('button',{name:'Start install'});expect((start as HTMLButtonElement).disabled).toBe(true);
 expect(document.querySelector('[data-space="short"]')!.textContent).toContain('about 12.0 GB are needed and 3.0 GB are free');
 expect(document.querySelector('[data-git-missing]')!.textContent).toContain('sudo pacman -S git');
 ready=true;fireEvent.click(screen.getByRole('button',{name:'Check again'}));
 await waitFor(()=>expect((screen.getByRole('button',{name:'Start install'}) as HTMLButtonElement).disabled).toBe(false));
 expect(document.querySelector('[data-install-space]')!.textContent).toContain('about 12.0 GB needed');
});

it('sends a chosen node pack version with the installation and leaves the default out',async()=>{
 mount();await screen.findByRole('button',{name:'Start install'});
 expect(calls('native_install_plan')).toEqual([{request}]);
 fireEvent.change(screen.getByLabelText('DaSiWa node pack version'),{target:{value:'bad ref'}});
 expect(screen.queryByRole('button',{name:'Start install'})).toBeNull();
 fireEvent.change(screen.getByLabelText('DaSiWa node pack version'),{target:{value:'v0.5.70'}});
 await screen.findByRole('button',{name:'Start install'});
 expect(calls('native_install_plan').at(-1)).toEqual({request:{...request,nodepackRef:'v0.5.70'}});
});

it('shows the installed node pack version and changes it only through a confirmed ComfyUI update',async()=>{
 installed(info(),command=>command==='native_install_update'?{state:'running',stepId:'comfy',logs:[],error:null}:undefined);
 await openBackend();
 const parts=await screen.findByRole('region',{name:'Components'});
 expect(parts.querySelector('[data-part="nodepack"]')!.textContent).toContain('main1e2a4a47');
 fireEvent.click(within(parts).getByRole('button',{name:'Change…'}));
 const dialog=screen.getByRole('alertdialog');
 expect((within(dialog).getByRole('radio',{name:/ComfyUI and node packs/}) as HTMLInputElement).checked).toBe(true);
 fireEvent.change(within(dialog).getByLabelText('DaSiWa node pack version'),{target:{value:'v0.5.70'}});
 expect(calls('native_install_update')).toEqual([]);
 fireEvent.click(within(dialog).getByRole('button',{name:'Update now'}));
 await waitFor(()=>expect(calls('native_install_update')).toEqual([{reinstall:false,confirmed:true,nodepackRef:'v0.5.70'}]));
});

it('a fixed ComfyUI version is named in the update and kept until the user lets go of it',async()=>{
 installed(info({comfyPin:'v0.48.0'}),command=>command==='native_install_update'?{state:'succeeded',stepId:null,logs:[],error:null}:undefined);
 await openBackend();await screen.findByRole('region',{name:'Components'});
 const open=()=>{fireEvent.click(screen.getByRole('button',{name:'Upgrade'}));const dialog=screen.getByRole('alertdialog');fireEvent.click(within(dialog).getByRole('radio',{name:/ComfyUI and node packs/}));return dialog;};
 let dialog=open();expect(dialog.textContent).toContain('ComfyUI stays on v0.48.0.');
 fireEvent.click(within(dialog).getByRole('button',{name:'Update now'}));
 await waitFor(()=>expect(calls('native_install_update')).toEqual([{reinstall:false,confirmed:true}]));
 await waitFor(()=>expect(screen.getByRole('button',{name:'Upgrade'})).toHaveProperty('disabled',false));
 dialog=open();fireEvent.click(within(dialog).getByRole('checkbox',{name:'Move ComfyUI to the latest version'}));
 fireEvent.click(within(dialog).getByRole('button',{name:'Update now'}));
 await waitFor(()=>expect(calls('native_install_update').at(-1)).toEqual({reinstall:false,confirmed:true,comfyLatest:true}));
});

it('an unchanged version keeps the plain update request; a full drive blocks it',async()=>{
 installed(info({space:{comfy:space('short',1e9),torch:space('ok'),reinstall:space('short',1e9)}}));
 await openBackend();await screen.findByRole('region',{name:'Components'});
 fireEvent.click(screen.getByRole('button',{name:'Upgrade'}));
 const dialog=screen.getByRole('alertdialog');
 expect(within(dialog).getByRole('alert').textContent).toContain('Not enough free space');
 expect((within(dialog).getByRole('button',{name:'Update now'}) as HTMLButtonElement).disabled).toBe(true);
 fireEvent.click(within(dialog).getByRole('radio',{name:/DEAS app only/}));
 expect((within(dialog).getByRole('button',{name:'Update now'}) as HTMLButtonElement).disabled).toBe(false);
 fireEvent.click(within(dialog).getByRole('button',{name:'Cancel'}));
 fireEvent.click(screen.getByRole('button',{name:'Re-run installation'}));
 expect((within(screen.getByRole('alertdialog')).getByRole('button',{name:'Overwrite and reinstall'}) as HTMLButtonElement).disabled).toBe(true);
});

it('installs missing FFmpeg on request and names an update that did not finish',async()=>{
 installed(info({interrupted:{run:'update',state:'running',step:'requirements',error:null,at:0}}),command=>command==='native_tool_install'?{state:'running',stepId:'ffmpeg',logs:[],error:null}:command==='native_install_status'?{state:'running',stepId:'ffmpeg',logs:[],error:null}:undefined);
 await openBackend();
 const parts=await screen.findByRole('region',{name:'Components'});
 expect(parts.querySelector('[data-interrupted-update]')!.textContent).toContain('It stopped at: Requirements.');
 expect(parts.querySelector('[data-part="ffmpeg"]')!.textContent).toContain('Not found: ffprobe');
 fireEvent.click(within(parts).getByRole('button',{name:'Install FFmpeg'}));
 await waitFor(()=>expect(calls('native_tool_install')).toEqual([{tool:'ffmpeg',confirmed:true}]));
 // Still the open environment, not a new installation.
 expect(screen.queryByLabelText('Storage directory')).toBeNull();
});
