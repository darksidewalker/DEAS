import { readAuthStatus } from '../../lib/downloads';
import { StrictMode } from 'react';
import { fireEvent, render, screen, waitFor, cleanup, act, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { invoke, isTauri } from '@tauri-apps/api/core';
import { I18nProvider } from '../../i18n/I18nProvider';
import { OwnedBackendPanel } from './OwnedBackendPanel';
import AiOSetup from './AiOSetup';
import { defaultLlmConfig } from '../../lib/llm';
// Backend embeds auth now; lifecycle fixtures provide its real empty metadata schema.
vi.mock('../../lib/downloads',async original=>({...await original<typeof import('../../lib/downloads')>(),readAuthStatus:vi.fn(async()=>[])}));
vi.mock('@tauri-apps/api/core',()=>({invoke:vi.fn(),isTauri:vi.fn(()=>true)}));
beforeEach(()=>{vi.mocked(readAuthStatus).mockResolvedValue([]);localStorage.clear();localStorage.setItem('deas.pref.backend.autostart','false');localStorage.setItem('deas.locale.v1','en');vi.mocked(isTauri).mockReturnValue(true);});
afterEach(()=>{cleanup();vi.resetAllMocks();vi.useRealTimers();});
const fixture=(state:'starting'|'running'|'failed'|'stopped',endpoint:string|null=null)=>({state,endpoint,logs:['mock IPC fixture log'],error:null,generationReady:false});
const DEPS=[{id:'environment',ok:true},{id:'python',ok:true},{id:'comfyui',ok:true},{id:'nodes',ok:true},{id:'api',ok:true}];
const GPU_A={vendor:'NVIDIA',name:'test GPU A',uuid:'GPU-a',driverVersion:'615.71.09',computeCapability:'8.9',memoryTotalMib:8192};
const GPU_B={vendor:'NVIDIA',name:'test GPU B',uuid:'GPU-b',driverVersion:'615.71.09',computeCapability:'12.0',memoryTotalMib:16384};
const GPUS={planned:GPU_A,gpus:[GPU_A,GPU_B]};
const mount=(succeeded=false,connect=vi.fn())=>render(<I18nProvider><OwnedBackendPanel installSucceeded={succeeded} onConnectExisting={connect}/></I18nProvider>);
describe('owned backend lifecycle — mock IPC fixtures, not real ComfyUI/GPU verification',()=>{
 it.each(['failed','ipc-error'] as const)('revokes the embedded editor endpoint after %s and on unmount',async(state)=>{
  const endpoint=vi.fn();
  vi.mocked(invoke).mockImplementation(async (c:string)=>c==='native_backend_test'?DEPS:fixture('running','http://127.0.0.1:49312'));
  const view=render(<I18nProvider><OwnedBackendPanel installSucceeded onConnectExisting={vi.fn()} onStatusChange={endpoint}/></I18nProvider>);
  fireEvent.click(screen.getByRole('button',{name:'Test'}));
  await waitFor(()=>expect(endpoint).toHaveBeenLastCalledWith(expect.objectContaining({state:'running',endpoint:'http://127.0.0.1:49312'})));
  if(state==='ipc-error')vi.mocked(invoke).mockRejectedValue(Error('IPC unavailable'));
  else vi.mocked(invoke).mockImplementation(async (c:string)=>c==='native_backend_test'?DEPS:fixture('failed'));
  fireEvent.click(screen.getByRole('button',{name:'Test'}));
  await waitFor(()=>expect(endpoint).toHaveBeenLastCalledWith(state==='ipc-error'?null:expect.objectContaining({state:'failed'})));
  endpoint.mockClear();view.unmount();expect(endpoint).toHaveBeenCalledWith(null);
 });
 it('refreshes native maintenance status without starting or stopping the backend',async()=>{
  vi.mocked(invoke).mockImplementation(async command=>command==='native_backend_gpus'?GPUS:fixture('running','http://127.0.0.1:49312'));
  const view=render(<I18nProvider><OwnedBackendPanel installSucceeded onConnectExisting={vi.fn()} refreshSignal={0}/></I18nProvider>);
  await waitFor(()=>expect(invoke).toHaveBeenCalledExactlyOnceWith('native_backend_gpus'));
  view.rerender(<I18nProvider><OwnedBackendPanel installSucceeded onConnectExisting={vi.fn()} refreshSignal={1} locked/></I18nProvider>);
  await screen.findByRole('button',{name:'Stop'});
  expect(invoke).toHaveBeenLastCalledWith('native_backend_status');
  expect(screen.getByRole('button',{name:'Stop'})).toHaveProperty('disabled',true);
  expect(screen.getByRole('button',{name:'Test'})).toHaveProperty('disabled',true);
 });
 it('autostarts once after checking native status and never restarts after explicit stop',async()=>{
  vi.mocked(invoke).mockImplementation(async command=>command==='native_backend_test'?DEPS:command==='native_llm_read'?defaultLlmConfig:command==='native_llm_models'?{models:[],warnings:[]}:fixture(command==='native_backend_start'?'starting':'stopped'));
  const view=render(<StrictMode><I18nProvider><OwnedBackendPanel installSucceeded autoStart onConnectExisting={vi.fn()}/></I18nProvider></StrictMode>);
  await waitFor(()=>expect(invoke).toHaveBeenCalledWith('native_backend_start'));
  // StrictMode double-mount fires the read-only GPU enumeration twice before the autostart status check.
   expect(vi.mocked(invoke).mock.calls.slice(2,4)).toEqual([['native_backend_status'],['native_backend_start']]);
  fireEvent.click(screen.getByRole('button',{name:'Stop'}));await act(async()=>{});
  view.rerender(<StrictMode><I18nProvider><OwnedBackendPanel installSucceeded autoStart onConnectExisting={vi.fn()}/></I18nProvider></StrictMode>);
  await act(async()=>{});expect(vi.mocked(invoke).mock.calls.filter(([c])=>c==='native_backend_start')).toHaveLength(1);
 });
 it('background status polls do not toggle the buttons disabled (no flicker)',async()=>{
  vi.useFakeTimers();let release=()=>{};
  vi.mocked(invoke).mockImplementation(command=>command==='native_backend_test'?Promise.resolve(DEPS):command==='native_backend_status'?new Promise(r=>{release=()=>r(fixture('running','http://127.0.0.1:49188'));}):Promise.resolve(fixture('running','http://127.0.0.1:49188')));
  mount(true);fireEvent.click(screen.getByRole('button',{name:'Start'}));await act(async()=>{});
  await act(async()=>{vi.advanceTimersByTime(1000);});
  expect(vi.mocked(invoke).mock.calls.filter(([c])=>c==='native_backend_status')).toHaveLength(1);
  expect((screen.getByRole('button',{name:'Stop'}) as HTMLButtonElement).disabled).toBe(false);
  expect((screen.getByRole('button',{name:'Test'}) as HTMLButtonElement).disabled).toBe(false);
  await act(async()=>{release();});
 });
 it('does not duplicate an already running owned backend',async()=>{
  vi.mocked(invoke).mockImplementation(async (c:string)=>c==='native_backend_test'?DEPS:fixture('running','http://127.0.0.1:49312'));
  const connect=vi.fn();render(<I18nProvider><OwnedBackendPanel installSucceeded autoStart onConnectExisting={connect}/></I18nProvider>);
  await waitFor(()=>expect(connect).toHaveBeenCalledWith('http://127.0.0.1:49312'));
  expect(vi.mocked(invoke).mock.calls.some(([c])=>c==='native_backend_start')).toBe(false);
 });
 it('requires successful installation and explicit start, polls readiness and explicitly stops',async()=>{
  vi.useFakeTimers();const connect=vi.fn();
  vi.mocked(invoke).mockImplementation(async command=>command==='native_backend_test'?DEPS:command==='native_llm_read'?defaultLlmConfig:command==='native_llm_models'?{models:[],warnings:[]}:fixture(command==='native_backend_start'?'starting':command==='native_backend_stop'?'stopped':'running',command==='native_backend_status'?'http://127.0.0.1:49173':null));
  mount(true,connect);expect(invoke).toHaveBeenCalledExactlyOnceWith('native_backend_gpus');
  fireEvent.click(screen.getByRole('button',{name:'Start'}));
  await act(async()=>{});
  expect(screen.getByRole('status').textContent).toContain('Starting');
  await act(async()=>{await vi.advanceTimersByTimeAsync(1000);});
  expect(screen.getByRole('status').textContent).toContain('Running');
  expect(connect).toHaveBeenCalledExactlyOnceWith('http://127.0.0.1:49173');
  await act(async()=>{await vi.advanceTimersByTimeAsync(1000);});
  expect(connect).toHaveBeenCalledTimes(1);
  fireEvent.click(screen.getByRole('button',{name:'Connect'}));
  expect(connect).toHaveBeenCalledTimes(2);
  fireEvent.click(screen.getByRole('button',{name:'Stop'}));await act(async()=>{});
  expect(screen.getByRole('status').textContent).toContain('Stopped');
  expect(screen.queryByRole('button',{name:'Connect'})).toBeNull();
  expect(vi.mocked(invoke).mock.calls).toEqual([['native_backend_gpus'],['native_backend_start'],['native_backend_status'],['native_backend_status'],['native_backend_stop']]);
  await act(async()=>{await vi.advanceTimersByTimeAsync(5000);});expect(invoke).toHaveBeenCalledTimes(5);
  expect(screen.getByText(/Generation readiness is not verified/)).toBeTruthy();
 });
 it('rehydrates native session status without starting or adopting a draft environment',async()=>{
  vi.mocked(invoke).mockImplementation(async (c:string)=>c==='native_backend_test'?DEPS:fixture('running','http://127.0.0.1:49312'));
  mount(false);expect(invoke).not.toHaveBeenCalled();
  expect(screen.queryByRole('button',{name:'Start'})).toBeNull();
  fireEvent.click(screen.getByRole('button',{name:'Test'}));
  await screen.findByRole('button',{name:'Stop'});
  expect(vi.mocked(invoke).mock.calls).toEqual([['native_backend_test'],['native_backend_status']]);
 });
 it('shows failed-start native technical errors without inventing running',async()=>{
  vi.mocked(invoke).mockImplementation(async (c:string)=>c==='native_backend_test'?DEPS:{...fixture('failed'),error:'owned launch hash mismatch'});
  mount(true);fireEvent.click(screen.getByRole('button',{name:'Start'}));
  expect((await screen.findByRole('alert')).textContent).toContain('owned launch hash mismatch');
  expect(screen.getByRole('status').textContent).toBe('Failed');
  expect(screen.queryByRole('button',{name:'Connect'})).toBeNull();
  expect(screen.queryByRole('button',{name:'Stop'})).toBeNull();
 });
 it('shows rejected IPC errors and can explicitly refresh without claiming running',async()=>{
  vi.mocked(invoke).mockRejectedValue('fixture launch denied');mount(true);
  fireEvent.click(screen.getByRole('button',{name:'Start'}));
  expect((await screen.findByRole('alert')).textContent).toContain('fixture launch denied');
  expect(screen.queryByRole('status')).toBeNull();
  vi.mocked(invoke).mockImplementation(async (c:string)=>c==='native_backend_test'?DEPS:fixture('stopped'));
  fireEvent.click(screen.getByRole('button',{name:'Test'}));
  await screen.findByRole('status');expect(screen.queryByRole('alert')).toBeNull();
 });
 it('serializes double clicks and slow polls, and discards pending results after unmount',async()=>{
  vi.useFakeTimers();let resolve!: (value:ReturnType<typeof fixture>)=>void;
  vi.mocked(invoke).mockImplementation(()=>new Promise(r=>{resolve=r;}));
  const view=mount(true);const button=screen.getByRole('button',{name:'Start'});
  fireEvent.click(button);fireEvent.click(button);
  fireEvent.click(screen.getByRole('button',{name:'Test'}));
  // +1: the mount fires the read-only GPU enumeration before the first Start click.
   expect(invoke).toHaveBeenCalledTimes(2);
  await act(async()=>{resolve(fixture('starting'));});
  await act(async()=>{await vi.advanceTimersByTimeAsync(1000);});
  expect(invoke).toHaveBeenCalledTimes(3);
  await act(async()=>{await vi.advanceTimersByTimeAsync(10000);});
  expect(invoke).toHaveBeenCalledTimes(3);
  view.unmount();await act(async()=>{resolve(fixture('running','http://127.0.0.1:49423'));});
  await act(async()=>{await vi.advanceTimersByTimeAsync(5000);});
  expect(invoke).toHaveBeenCalledTimes(3);
  mount(false);expect(screen.queryByRole('button',{name:'Connect'})).toBeNull();
 });
 it('does not expose endpoint inspection for running without an endpoint',async()=>{
  vi.mocked(invoke).mockImplementation(async (c:string)=>c==='native_backend_test'?DEPS:fixture('running'));mount(false);
  fireEvent.click(screen.getByRole('button',{name:'Test'}));
  await screen.findByRole('button',{name:'Stop'});
  expect(screen.queryByRole('button',{name:'Connect'})).toBeNull();
 });
 it.each(['starting','failed','stopped'] as const)('does not hand off a %s backend even with endpoint metadata',async state=>{
  const connect=vi.fn();vi.mocked(invoke).mockImplementation(async (c:string)=>c==='native_backend_test'?DEPS:fixture(state,'http://127.0.0.1:49312'));
  mount(false,connect);fireEvent.click(screen.getByRole('button',{name:'Test'}));
  await screen.findByRole('status');expect(connect).not.toHaveBeenCalled();
 });
 it('hands off a restarted or changed native endpoint but not repeated running polls',async()=>{
  const connect=vi.fn();const view=mount(true,connect);
  for(const [state,endpoint,count] of [
   ['running','http://127.0.0.1:49312',1],['running','http://127.0.0.1:49312',1],
   ['stopped',null,1],['running','http://127.0.0.1:49312',2],['running','http://127.0.0.1:49313',3],
  ] as const){
   vi.mocked(invoke).mockImplementation(async (c:string)=>c==='native_backend_test'?DEPS:fixture(state,endpoint));
   const calls=vi.mocked(invoke).mock.calls.length;
   fireEvent.click(screen.getByRole('button',{name:'Test'}));
   await waitFor(()=>expect(vi.mocked(invoke).mock.calls.length).toBeGreaterThan(calls));
   await waitFor(()=>expect(screen.getByRole('button',{name:'Test'})).toHaveProperty('disabled',false));
   // The handoff runs in an effect after the status render; on slow CI it lands after the button re-enables.
   await waitFor(()=>expect(connect).toHaveBeenCalledTimes(count));
  }
  expect(connect).toHaveBeenLastCalledWith('http://127.0.0.1:49313');
  view.rerender(<I18nProvider><OwnedBackendPanel installSucceeded onConnectExisting={endpoint=>connect(endpoint)}/></I18nProvider>);
  expect(connect).toHaveBeenCalledTimes(3);
 });
 it('cannot invoke native lifecycle commands in browser preview',()=>{
  vi.mocked(isTauri).mockReturnValue(false);mount(true);
  expect(screen.queryByRole('button',{name:'Start'})).toBeNull();
  fireEvent.click(screen.getByRole('button',{name:'Test'}));
  expect(invoke).not.toHaveBeenCalled();expect(screen.getByText(/Browser preview cannot start/)).toBeTruthy();
 });
 it('Test lists backend dependencies with pass and fail marks',async()=>{
  vi.mocked(invoke).mockImplementation(async command=>command==='native_backend_test'?[{id:'environment',ok:true},{id:'python',ok:true},{id:'comfyui',ok:true},{id:'nodes',ok:false},{id:'api',ok:false}]:fixture('stopped'));
  mount(true);fireEvent.click(screen.getByRole('button',{name:'Test'}));
  const fail=await screen.findByText('Backend API');
  expect(fail.parentElement?.textContent).toContain('✗');
  expect(screen.getByText('Installed environment').parentElement?.textContent).toContain('✓');
  await screen.findByRole('status');
 });
 it('localizes lifecycle controls in German',()=>{
  localStorage.setItem('deas.locale.v1','de');mount(true);
  expect(screen.getByRole('button',{name:'Starten'})).toBeTruthy();
  expect(screen.getByRole('button',{name:'Test'})).toBeTruthy();
 });
 it('switches the GPU of a stopped backend and keeps the new card as planned',async()=>{
  vi.mocked(invoke).mockImplementation(async command=>command==='native_backend_gpus'?GPUS:command==='native_backend_set_gpu'?GPU_B:fixture('stopped'));
  mount(true);
  const select=await screen.findByRole('combobox',{name:'GPU'});
  expect((select as HTMLSelectElement).value).toBe('GPU-a');
   // Options show the card name plus its frame-buffer size, not the compute capability.
   expect(screen.getByRole('option',{name:'test GPU A (8 GB)'})).toBeTruthy();
   expect(screen.getByRole('option',{name:'test GPU B (16 GB)'})).toBeTruthy();
  fireEvent.change(select,{target:{value:'GPU-b'}});
  await waitFor(()=>expect(invoke).toHaveBeenCalledWith('native_backend_set_gpu',{uuid:'GPU-b'}));
  await screen.findByText('GPU selection applied.');
  expect((screen.getByRole('combobox',{name:'GPU'}) as HTMLSelectElement).value).toBe('GPU-b');
 });
 it('disables the GPU selector while the backend runs and asks to stop first',async()=>{
  vi.mocked(invoke).mockImplementation(async command=>command==='native_backend_gpus'?GPUS:command==='native_backend_test'?DEPS:fixture('running','http://127.0.0.1:49312'));
  mount(true);
  const select=await screen.findByRole('combobox',{name:'GPU'});
  fireEvent.click(screen.getByRole('button',{name:'Test'}));
  await screen.findByRole('button',{name:'Stop'});
  expect((select as HTMLSelectElement).disabled).toBe(true);
  expect(screen.getByText('Stop the backend to change its GPU.')).toBeTruthy();
 });
 it('hides the GPU selector on a single-GPU host',async()=>{
  vi.mocked(invoke).mockImplementation(async command=>command==='native_backend_gpus'?{planned:GPU_A,gpus:[GPU_A]}:fixture('stopped'));
  mount(true);
  await waitFor(()=>expect(invoke).toHaveBeenCalledExactlyOnceWith('native_backend_gpus'));
  await act(async()=>{});
  expect(screen.queryByRole('combobox',{name:'GPU'})).toBeNull();
 });
 it('offers the visible card as the recovery after a GPU swap on a single-GPU host',async()=>{
  // Owner report: RTX 4080 SUPER replaced by an RTX 5080; the plan still names the old card.
  vi.mocked(invoke).mockImplementation(async command=>command==='native_backend_gpus'?{planned:{...GPU_A,memoryTotalMib:0},gpus:[GPU_B]}:command==='native_backend_set_gpu'?GPU_B:fixture('stopped'));
  mount(true);
  const select=await screen.findByRole('combobox',{name:'GPU'});
  expect(document.querySelector('[data-gpu-missing]')?.textContent).toContain('The installed GPU test GPU A is no longer visible');
  const stale=screen.getByRole('option',{name:'test GPU A (no longer visible)'}) as HTMLOptionElement;
  expect(stale.disabled).toBe(true);
  expect((select as HTMLSelectElement).value).toBe('GPU-a');
  fireEvent.change(select,{target:{value:'GPU-b'}});
  await waitFor(()=>expect(invoke).toHaveBeenCalledWith('native_backend_set_gpu',{uuid:'GPU-b'}));
  await screen.findByText('GPU selection applied.');
  expect(document.querySelector('[data-gpu-missing]')).toBeNull();
  expect((screen.getByRole('combobox',{name:'GPU'}) as HTMLSelectElement).value).toBe('GPU-b');
 });
 it('names a driver update since installation as a read-only notice',async()=>{
  const live={...GPU_A,driverVersion:'625.10.01'};
  vi.mocked(invoke).mockImplementation(async command=>command==='native_backend_gpus'?{planned:GPU_A,gpus:[live]}:fixture('stopped'));
  mount(true);
  await screen.findByText('The NVIDIA driver changed since installation (615.71.09 → 625.10.01). The installed PyTorch profile still meets its driver minimum, so no reinstall is needed.');
  // Read-only: the notice never turns into an install/reinstall action or a GPU selector.
  expect(document.querySelector('[data-gpu-driver-changed]')).toBeTruthy();
  expect(screen.queryByRole('button',{name:'Re-run installation'})).toBeNull();
  expect(screen.queryByRole('combobox',{name:'GPU'})).toBeNull();
  expect(vi.mocked(invoke).mock.calls.map(([command])=>command)).toEqual(['native_backend_gpus']);
 });
 it('stays silent while the live driver matches the recorded one',async()=>{
  vi.mocked(invoke).mockImplementation(async command=>command==='native_backend_gpus'?{planned:GPU_A,gpus:[GPU_A]}:fixture('stopped'));
  mount(true);
  await waitFor(()=>expect(invoke).toHaveBeenCalledExactlyOnceWith('native_backend_gpus'));
  await act(async()=>{});
  expect(document.querySelector('[data-gpu-driver-changed]')).toBeNull();
 });
});

async function installFixture(result:'succeeded'|'failed',updateCheck?:()=>unknown) {
 vi.mocked(invoke).mockImplementation(async command=>{if(command==='native_backend_gpus')return GPUS;if(command==='native_update_check'&&updateCheck)return updateCheck();if(command==='native_llm_read')return defaultLlmConfig;if(command==='native_llm_models')return {models:[],warnings:[]};
  if(command==='native_install_defaults')return {storagePath:'/data/mock-DEAS',backend:'cpu',hardware:null,warnings:[]};
  if(command==='native_install_plan')return {id:'mock-plan',request:{storagePath:'/data/mock-DEAS',backend:'cpu',features:['director','forge','refmods','continuity'],options:{sage:false,radial:false,flash:false,ffmpeg:false},comfyRef:'master'},steps:[],warnings:[],unsupportedOptions:[],canExecute:true};
  if(command==='native_install_start')return {state:result,stepId:null,logs:['mock install fixture'],error:result==='failed'?'fixture install failed':null};
  return fixture('stopped');
 });
 render(<I18nProvider><AiOSetup onConnectExisting={vi.fn()}/></I18nProvider>);
 const click=(name:RegExp)=>fireEvent.click(screen.getByRole('button',{name}));
 fireEvent.click(screen.getByRole('tab',{name:'Backend'}));await screen.findByRole('button',{name:'Start install'});click(/^Start install$/);
 if(result==='failed')await screen.findByText('mock install fixture');
 // The success handoff switches to Studio in an effect; let it land before the test navigates, or it overrides the click.
 if(result==='succeeded')await waitFor(()=>expect(screen.getByRole('tab',{name:'Studio'}).getAttribute('aria-selected')).toBe('true'));
}
describe('AiO integration — mock installation/IPC fixtures only',()=>{
 it.each([false,true])('shows the installed environment and opens its exact folder (failure: %s)',async fail=>{
  await installFixture('succeeded');
  fireEvent.click(screen.getByRole('tab',{name:'Backend'}));
  expect(screen.getByLabelText('Environment folder').textContent).toContain('/data/mock-DEAS');
  const base=vi.mocked(invoke).getMockImplementation()!;
  vi.mocked(invoke).mockImplementation(async(command,args)=>{
   if(command==='native_media_reveal'){if(fail)throw Error('fixture file manager unavailable');return;}
   return base(command,args);
  });
  fireEvent.click(screen.getByRole('button',{name:'Open environment folder'}));
  await waitFor(()=>expect(invoke).toHaveBeenCalledWith('native_media_reveal',{path:'/data/mock-DEAS'}));
  if(fail)expect((await screen.findByRole('alert')).textContent).toContain('fixture file manager unavailable');
 });
 it('moves a stopped environment without remounting or starting the backend',async()=>{
  await installFixture('succeeded');
  fireEvent.click(screen.getByRole('tab',{name:'Backend'}));
  const base=vi.mocked(invoke).getMockImplementation()!;
  vi.mocked(invoke).mockImplementation(async(command,args)=>{
   if(command==='native_pick_directory')return '/mnt/fast';
   if(command==='native_environment_move')return {root:'/mnt/fast/mock-DEAS',warnings:[]};
   return base(command,args);
  });
  // Same element after the move = the backend panel was not remounted (a remount would rerun autostart).
  const startBefore=screen.getByRole('button',{name:'Start'});
  const organization='deas.pref.library.local.organization',root=screen.getByLabelText('Environment folder').querySelector('code')!.textContent!;
  localStorage.setItem(organization,JSON.stringify({[root+'/ComfyUI/models/loras/a.safetensors']:{favorite:true,notes:'mine'}}));
  fireEvent.click(screen.getByRole('button',{name:'Move environment…'}));
  const dialog=await screen.findByRole('alertdialog',{name:'Move the environment?'});
  expect(dialog.textContent).toContain('/mnt/fast/mock-DEAS');
  expect(vi.mocked(invoke).mock.calls.some(([c])=>c==='native_environment_move')).toBe(false);
  fireEvent.click(screen.getByRole('button',{name:'Move'}));
  await waitFor(()=>expect(invoke).toHaveBeenCalledWith('native_environment_move',{target:'/mnt/fast/mock-DEAS',confirmed:true}));
  await screen.findByText('Environment moved to /mnt/fast/mock-DEAS.');
  expect(JSON.parse(localStorage.getItem(organization)!)).toEqual({'/mnt/fast/mock-DEAS/ComfyUI/models/loras/a.safetensors':{favorite:true,notes:'mine'}});
  expect(screen.getByLabelText('Environment folder').textContent).toContain('/mnt/fast/mock-DEAS');
  expect(screen.getByRole('button',{name:'Start'})).toBe(startBefore);
  expect(vi.mocked(invoke).mock.calls.some(([c])=>c==='native_backend_start')).toBe(false);
 });
 it('allows moving a running backend and refreshes native state after maintenance',async()=>{
  await installFixture('succeeded');fireEvent.click(screen.getByRole('tab',{name:'Backend'}));
  const base=vi.mocked(invoke).getMockImplementation()!;
  vi.mocked(invoke).mockImplementation(async(command,args)=>{
   if(command==='native_backend_test')return DEPS;
   if(command==='native_backend_status')return fixture('running','http://127.0.0.1:49312');
   if(command==='native_pick_directory')return '/mnt/fast';
   if(command==='native_environment_move')return {root:'/mnt/fast/mock-DEAS',warnings:[]};
   return base(command,args);
  });
  fireEvent.click(screen.getByRole('button',{name:'Test'}));await screen.findByRole('button',{name:'Stop'});
  fireEvent.click(screen.getByRole('button',{name:'Move environment…'}));await screen.findByRole('alertdialog');
  vi.mocked(invoke).mockClear();fireEvent.click(screen.getByRole('button',{name:'Move'}));
  await screen.findByText('Environment moved to /mnt/fast/mock-DEAS.');
  await waitFor(()=>expect(invoke).toHaveBeenCalledWith('native_backend_status'));
  expect(invoke).not.toHaveBeenCalledWith('native_backend_start');
 });
 it('does not offer an environment folder before successful installation',async()=>{
  await installFixture('failed');
  expect(screen.queryByLabelText('Environment folder')).toBeNull();
  expect(screen.queryByRole('button',{name:'Open environment folder'})).toBeNull();
 });
 it('exposes a separate explicit backend start only after succeeded install',async()=>{
  await installFixture('succeeded');
  // Success moves to Studio; Backend exposes lifecycle/update actions without an installer submenu.
  const installer=()=>{fireEvent.click(screen.getByRole('tab',{name:'Backend'}));};
  await screen.findByRole('tab',{name:'Studio',selected:true});
  installer();expect(screen.getByRole('button',{name:'Start'})).toBeTruthy();installer();expect(screen.queryByRole('button',{name:'Start install'})).toBeNull();
  expect(vi.mocked(invoke).mock.calls.some(([command])=>command==='native_backend_start')).toBe(false);
  vi.mocked(invoke).mockImplementation(async command=>command==='native_backend_test'?DEPS:command==='native_llm_read'?defaultLlmConfig:command==='native_llm_models'?{models:[],warnings:[]}:fixture(command==='native_backend_start'?'starting':command==='native_backend_stop'?'stopped':'running',command==='native_backend_status'?'http://127.0.0.1:49517':null));
  fireEvent.click(screen.getByRole('button',{name:'Start'}));
  await screen.findByRole('button',{name:'Stop'});
  await screen.findByRole('button',{name:'Connect'}, {timeout:2500});
  fireEvent.click(screen.getByRole('button',{name:'Stop'}));
  await waitFor(()=>expect(screen.queryByRole('button',{name:'Stop'})).toBeNull());
  const lifecycleCalls=vi.mocked(invoke).mock.calls.filter(([command])=>command.startsWith('native_backend_'));
  // The panel's read-only GPU enumeration fires when the Backend tab mounts, before any lifecycle action.
   expect(lifecycleCalls).toEqual([['native_backend_gpus'],['native_backend_start'],['native_backend_status'],['native_backend_stop']]);
 });
 it('confirms upgrades and re-runs the installation only after the overwrite warning',async()=>{
  await installFixture('succeeded');
  const base=vi.mocked(invoke).getMockImplementation()!;
  vi.mocked(invoke).mockImplementation(async(command,args)=>command==='native_app_update'?false:command==='native_llm_read'?defaultLlmConfig:command==='native_llm_models'?{models:[],warnings:[]}:command==='native_install_update'?{state:'succeeded',stepId:null,logs:['mock update fixture'],error:null}:base(command,args));
  fireEvent.click(screen.getByRole('tab',{name:'Backend'}));
  expect(screen.getByRole('switch',{name:'Auto-start backend'})).toBeTruthy();
  fireEvent.click(screen.getByRole('button',{name:'Re-run installation'}));
  expect(screen.getByRole('alertdialog').textContent).toMatch(/overwrites the installation/);
  fireEvent.click(screen.getByRole('button',{name:'Cancel'}));expect(screen.queryByRole('alertdialog')).toBeNull();
  expect(vi.mocked(invoke).mock.calls.some(([c])=>c==='native_install_update')).toBe(false);
  fireEvent.click(screen.getByRole('button',{name:'Re-run installation'}));fireEvent.click(screen.getByRole('button',{name:'Overwrite and reinstall'}));
  await waitFor(()=>expect(invoke).toHaveBeenCalledWith('native_install_update',{reinstall:true,confirmed:true}));
  await waitFor(()=>expect((screen.getByRole('button',{name:'Upgrade'}) as HTMLButtonElement).disabled).toBe(false));
  fireEvent.click(screen.getByRole('button',{name:'Upgrade'}));
  expect(screen.getByRole('alertdialog').textContent).toContain('Update DEAS');
  fireEvent.click(screen.getByRole('button',{name:'Cancel'}));
  expect(vi.mocked(invoke).mock.calls.some(([c,args])=>c==='native_app_update'||(c==='native_install_update'&&!(args as {reinstall:boolean}).reinstall))).toBe(false);
  fireEvent.click(screen.getByRole('button',{name:'Upgrade'}));
  fireEvent.click(screen.getByRole('button',{name:'Update now'}));
  await waitFor(()=>expect(invoke).toHaveBeenCalledWith('native_app_update',{confirmed:true}));
  await waitFor(()=>expect(invoke).toHaveBeenCalledWith('native_install_update',{reinstall:false,confirmed:true}));
 });
 it('asks what to update and runs only the chosen part',async()=>{
  await installFixture('succeeded');
  const base=vi.mocked(invoke).getMockImplementation()!;
  let torch:{from:string[];to:string[]|null;blocked:string|null}={from:['torch==2.9.0'],to:['torch==2.14.1'],blocked:null};
  vi.mocked(invoke).mockImplementation(async(command,args)=>command==='native_app_update'?false:command==='native_torch_update_check'?torch:command==='native_llm_read'?defaultLlmConfig:command==='native_llm_models'?{models:[],warnings:[]}:command==='native_install_update'?{state:'succeeded',stepId:null,logs:[],error:null}:base(command,args));
  fireEvent.click(screen.getByRole('tab',{name:'Backend'}));
  const choose=async(name:string)=>{
   await waitFor(()=>expect((screen.getByRole('button',{name:'Upgrade'}) as HTMLButtonElement).disabled).toBe(false));
   vi.mocked(invoke).mockClear();
   fireEvent.click(screen.getByRole('button',{name:'Upgrade'}));
   const radio=await screen.findByRole('radio',{name:new RegExp(`^${name}`)});
   await waitFor(()=>expect((screen.getByRole('radio',{name:/^PyTorch only/}) as HTMLInputElement).disabled).toBe(torch.to===null||!!torch.blocked));
   return radio as HTMLInputElement;
  };
  const updates=()=>vi.mocked(invoke).mock.calls.filter(([c])=>c==='native_app_update'||c==='native_install_update');
  fireEvent.click(await choose('ComfyUI and node packs'));fireEvent.click(screen.getByRole('button',{name:'Update now'}));
  await waitFor(()=>expect(updates()).toEqual([['native_install_update',{reinstall:false,confirmed:true}]]));
  fireEvent.click(await choose('DEAS app only'));fireEvent.click(screen.getByRole('button',{name:'Update now'}));
  await waitFor(()=>expect(updates()).toEqual([['native_app_update',{confirmed:true}]]));
  const pytorch=await choose('PyTorch only');
  expect(pytorch.closest('label')!.textContent).toContain('torch==2.9.0 → torch==2.14.1');
  fireEvent.click(pytorch);fireEvent.click(screen.getByRole('button',{name:'Update now'}));
  await waitFor(()=>expect(updates()).toEqual([['native_install_update',{reinstall:false,confirmed:true,scope:'torch'}]]));
  torch={from:['torch==2.9.0'],to:['torch==2.14.1'],blocked:'Node packs not installed by DEAS (Foreign) are not known to work'};
  const blocked=await choose('PyTorch only');
  expect(blocked.disabled).toBe(true);expect(blocked.closest('label')!.textContent).toContain('Foreign');
  expect((screen.getByRole('radio',{name:/^Everything/}) as HTMLInputElement).checked).toBe(true);
  fireEvent.click(screen.getByRole('button',{name:'Cancel'}));
  torch={from:['torch==2.14.1'],to:null,blocked:null};
  expect((await choose('PyTorch only')).closest('label')!.textContent).toContain('Already on the newest');
  expect(updates()).toEqual([]);
 });
 it('skips the app step where self-update is unsupported and still updates the backend (issue #43)',async()=>{
  await installFixture('succeeded',()=>({app:'v9.9.9',comfy:true,nodepack:false,appSelfUpdate:false}));
  const base=vi.mocked(invoke).getMockImplementation()!;
  vi.mocked(invoke).mockImplementation(async(command,args)=>command==='native_app_update'?Promise.reject(new Error('must not run')):command==='native_open_releases'?undefined:command==='native_torch_update_check'?{from:[],to:null,blocked:null}:command==='native_install_update'?{state:'succeeded',stepId:null,logs:[],error:null}:base(command,args));
  fireEvent.click(screen.getByRole('tab',{name:'Backend'}));
  await waitFor(()=>expect((screen.getByRole('button',{name:'Upgrade'}) as HTMLButtonElement).disabled).toBe(false));
  fireEvent.click(screen.getByRole('button',{name:'Upgrade'}));
  const app=await screen.findByRole('radio',{name:/^DEAS app only/}) as HTMLInputElement;
  expect(app.disabled).toBe(true);expect(app.closest('label')!.textContent).toContain('Self-update is not supported');
  expect(screen.getByRole('alertdialog').textContent).toContain('DEAS v9.9.9 is available');
  fireEvent.click(screen.getByRole('button',{name:'Update now'}));
  await waitFor(()=>expect(invoke).toHaveBeenCalledWith('native_install_update',{reinstall:false,confirmed:true}));
  expect(vi.mocked(invoke).mock.calls.some(([c])=>c==='native_app_update')).toBe(false);
  expect(screen.queryByRole('alert')).toBeNull();
  fireEvent.click(await screen.findByRole('button',{name:'Open releases page'}));
  await waitFor(()=>expect(invoke).toHaveBeenCalledWith('native_open_releases'));
 });
 it.each(['later','now'] as const)('asks before restarting into a binary swapped on Windows (%s)',async choice=>{
  await installFixture('succeeded',()=>({app:'v9.9.9',comfy:true,nodepack:false,appSelfUpdate:true,appRestartPrompt:true}));
  const base=vi.mocked(invoke).getMockImplementation()!;
  vi.mocked(invoke).mockImplementation(async(command,args)=>command==='native_app_update'?true:command==='native_app_restart'?true:command==='native_backend_status'?{state:'stopped'}:command==='native_torch_update_check'?{from:[],to:null,blocked:null}:command==='native_install_update'?{state:'succeeded',stepId:null,logs:[],error:null}:base(command,args));
  fireEvent.click(screen.getByRole('tab',{name:'Backend'}));
  await waitFor(()=>expect((screen.getByRole('button',{name:'Upgrade'}) as HTMLButtonElement).disabled).toBe(false));
  fireEvent.click(screen.getByRole('button',{name:'Upgrade'}));
  expect((await screen.findByRole('radio',{name:/^DEAS app only/}) as HTMLInputElement).disabled).toBe(false);
  fireEvent.click(screen.getByRole('button',{name:'Update now'}));
  await waitFor(()=>expect(invoke).toHaveBeenCalledWith('native_install_update',{reinstall:false,confirmed:true}));
  const prompt=await screen.findByRole('alertdialog',{name:'Restart DEAS now?'});
  expect(vi.mocked(invoke).mock.calls.some(([c])=>c==='native_app_restart')).toBe(false);
  fireEvent.click(within(prompt).getByRole('button',{name:choice==='now'?'Restart now':'Later'}));
  if(choice==='now')await waitFor(()=>expect(invoke).toHaveBeenCalledWith('native_app_restart'));
  else{
   expect(screen.getByText('DEAS update installed. The new version starts the next time you open DEAS.')).toBeTruthy();
   await new Promise(r=>setTimeout(r,1200));
   expect(vi.mocked(invoke).mock.calls.some(([c])=>c==='native_app_restart')).toBe(false);
  }
  expect(screen.queryByRole('alertdialog')).toBeNull();
 });
 it('offers the releases page when the app step fails',async()=>{
  await installFixture('succeeded',()=>({app:'v9.9.9',comfy:false,nodepack:false,appSelfUpdate:true,appRestartPrompt:true}));
  const base=vi.mocked(invoke).getMockImplementation()!;
  vi.mocked(invoke).mockImplementation(async(command,args)=>{if(command==='native_app_update')throw new Error('Windows Controlled Folder Access (ransomware protection) blocks DEAS');return command==='native_torch_update_check'?{from:[],to:null,blocked:null}:base(command,args);});
  fireEvent.click(screen.getByRole('tab',{name:'Backend'}));
  await waitFor(()=>expect((screen.getByRole('button',{name:'Upgrade'}) as HTMLButtonElement).disabled).toBe(false));
  fireEvent.click(screen.getByRole('button',{name:'Upgrade'}));
  fireEvent.click(await screen.findByRole('button',{name:'Update now'}));
  expect((await screen.findByRole('alert')).textContent).toContain('Controlled Folder Access');
  expect(screen.getByRole('button',{name:'Open releases page'})).toBeTruthy();
  expect(vi.mocked(invoke).mock.calls.some(([c])=>c==='native_install_update')).toBe(false);
 });
 it.each([true,'download failed'] as const)('checks the app binary before touching the backend (%s)',async result=>{
  await installFixture('succeeded');
  const base=vi.mocked(invoke).getMockImplementation()!;
  let finish!:(value:boolean)=>void;
  const download=new Promise<boolean>(resolve=>{finish=resolve;});
  vi.mocked(invoke).mockImplementation(async(command,args)=>{
   if(command==='native_app_update'){if(typeof result==='string')throw new Error(result);return download;}
   if(command==='native_install_update')return {state:'succeeded',stepId:null,logs:[],error:null};
   return base(command,args);
  });
  fireEvent.click(screen.getByRole('tab',{name:'Backend'}));
  fireEvent.click(document.querySelector('.footer-version')!);
  fireEvent.click(screen.getByRole('button',{name:'Update now'}));
  await waitFor(()=>expect(invoke).toHaveBeenCalledWith('native_app_update',{confirmed:true}));
  expect(vi.mocked(invoke).mock.calls.some(([c])=>c==='native_install_update')).toBe(false);
  if(typeof result==='string'){
   expect((await screen.findByRole('alert')).textContent).toContain(result);
   expect(screen.queryByText('DEAS binary updated. Restarting automatically when updates and project saves are complete…')).toBeNull();
  }else{
   await act(async()=>{finish(result);});
   await waitFor(()=>expect(invoke).toHaveBeenCalledWith('native_install_update',{reinstall:false,confirmed:true}));
   await waitFor(()=>expect(invoke).toHaveBeenCalledWith('native_app_restart'));
   expect(screen.getByText('DEAS binary updated. Restarting automatically when updates and project saves are complete…')).toBeTruthy();
  }
 });
 it.each([false,true])('clears the footer arrow once an update finished (app replaced: %s)',async replaced=>{
  let comfy=true;
  await installFixture('succeeded',()=>({app:replaced?'v9.9.9':null,comfy,nodepack:false}));
  const base=vi.mocked(invoke).getMockImplementation()!;
  vi.mocked(invoke).mockImplementation(async(command,args)=>{
   if(command==='native_app_update')return replaced;
   if(command==='native_app_restart')return true;
   if(command==='native_install_update'){comfy=false;return {state:'succeeded',stepId:null,logs:[],error:null};}
   return base(command,args);
  });
  fireEvent.click(screen.getByRole('tab',{name:'Backend'}));
  await waitFor(()=>expect(document.querySelector('.footer-version.is-update')).not.toBeNull());
  fireEvent.click(document.querySelector('.footer-version')!);
  fireEvent.click(screen.getByRole('button',{name:'Update now'}));
  await waitFor(()=>expect(vi.mocked(invoke).mock.calls.filter(([c])=>c==='native_update_check').length).toBe(2));
  await waitFor(()=>expect(document.querySelector('.footer-version.is-update')).toBeNull());
 });
 it('shows a failed backend resume even when updating the environment succeeded',async()=>{
  await installFixture('succeeded');const base=vi.mocked(invoke).getMockImplementation()!;
  vi.mocked(invoke).mockImplementation(async(command,args)=>{
   if(command==='native_install_update')return {state:'succeeded',stepId:null,logs:[],error:'fixture owned backend could not restart'};
   if(command==='native_torch_update_check')return {from:[],to:null,blocked:null};
   return base(command,args);
  });
  fireEvent.click(screen.getByRole('tab',{name:'Backend'}));fireEvent.click(screen.getByRole('button',{name:'Upgrade'}));
  fireEvent.click(await screen.findByRole('radio',{name:/^ComfyUI and node packs/}));fireEvent.click(screen.getByRole('button',{name:'Update now'}));
  expect((await screen.findByRole('alert')).textContent).toContain('fixture owned backend could not restart');
 });
 it('goes back to the ComfyUI before the last update, and says so when there is none',async()=>{
  await installFixture('succeeded');const base=vi.mocked(invoke).getMockImplementation()!;
  let previous:unknown=null;
  vi.mocked(invoke).mockImplementation(async(command,args)=>command==='native_comfy_previous'?previous:base(command,args));
  fireEvent.click(screen.getByRole('tab',{name:'Backend'}));
  fireEvent.click(screen.getByRole('button',{name:'Back to previous ComfyUI'}));
  await screen.findByText(/There is no earlier version/);
  expect(screen.getByRole('button',{name:'Go back'})).toHaveProperty('disabled',true);
  fireEvent.click(screen.getByRole('button',{name:'Cancel'}));
  previous={from:{revision:'908b255d'.padEnd(40,'0'),version:'0.50.0',date:1797966553},to:{revision:'fdeffc24'.padEnd(40,'0'),version:'0.48.0',date:1796879584}};
  fireEvent.click(screen.getByRole('button',{name:'Back to previous ComfyUI'}));
  await waitFor(()=>expect(document.querySelector('[data-comfy-previous]')?.textContent).toMatch(/0\.50\.0 · 908b255d.*0\.48\.0 · fdeffc24/));
  fireEvent.click(screen.getByRole('button',{name:'Go back'}));
  await waitFor(()=>expect(invoke).toHaveBeenCalledWith('native_install_update',{reinstall:false,confirmed:true,scope:'previous'}));
  expect(vi.mocked(invoke).mock.calls.some(([command])=>command==='native_app_update')).toBe(false);
 });
 it('does not restart the replaced app over a failed backend update',async()=>{
  await installFixture('succeeded');const base=vi.mocked(invoke).getMockImplementation()!;
  vi.mocked(invoke).mockImplementation(async(command,args)=>{
   if(command==='native_app_update')return true;
   if(command==='native_install_update')throw Error('fixture backend update rejected');
   return base(command,args);
  });
  fireEvent.click(document.querySelector('.footer-version')!);fireEvent.click(screen.getByRole('button',{name:'Update now'}));
  expect((await screen.findByRole('alert')).textContent).toContain('fixture backend update rejected');
  await act(async()=>{});expect(invoke).not.toHaveBeenCalledWith('native_app_restart');
 });
 it('waits for backend completion and the project guard before restarting once',async()=>{
  await installFixture('succeeded');
  const base=vi.mocked(invoke).getMockImplementation()!;
  let finished=false,blockProject=true;
  const guard=(event:Event)=>{if(blockProject)event.preventDefault();};
  window.addEventListener('deas:before-update-restart',guard);
  try{
   vi.mocked(invoke).mockImplementation(async(command,args)=>{
    if(command==='native_app_update')return true;
    if(command==='native_app_restart')return true;
    if(command==='native_install_update'||command==='native_install_status')return {state:finished?'succeeded':'running',stepId:null,logs:[],error:null};
    return base(command,args);
   });
   fireEvent.click(document.querySelector('.footer-version')!);
   fireEvent.click(screen.getByRole('button',{name:'Update now'}));
   await waitFor(()=>expect(invoke).toHaveBeenCalledWith('native_install_update',{reinstall:false,confirmed:true}));
   expect(vi.mocked(invoke).mock.calls.some(([c])=>c==='native_app_restart')).toBe(false);
   finished=true;
   await waitFor(()=>expect((screen.getByRole('button',{name:'Upgrade'}) as HTMLButtonElement).disabled).toBe(false),{timeout:2500});
   expect(vi.mocked(invoke).mock.calls.some(([c])=>c==='native_app_restart')).toBe(false);
   blockProject=false;
   await waitFor(()=>expect(vi.mocked(invoke).mock.calls.filter(([c])=>c==='native_app_restart')).toHaveLength(1),{timeout:2500});
  }finally{window.removeEventListener('deas:before-update-restart',guard);}
 });
 it('never exposes backend start for a failed install',async()=>{
  await installFixture('failed');expect(screen.queryByRole('button',{name:'Start'})).toBeNull();
  expect(vi.mocked(invoke).mock.calls.some(([command])=>command==='native_backend_start')).toBe(false);
 });
 it('reports the installed build and asks for a restart when it differs from the running one',async()=>{
  vi.mocked(invoke).mockImplementation(async (c:string)=>c==='native_backend_test'?DEPS:fixture('stopped'));
  render(<I18nProvider><OwnedBackendPanel installSucceeded onConnectExisting={vi.fn()} appVersion={{running:'0.4.28',installed:'0.4.29'}}/></I18nProvider>);
  await screen.findByText(/Installed build v0\.4\.29/);
  expect(screen.getByText(/Restart DEAS to run it/)).toBeTruthy();
 });
 it('shows no restart hint when the installed build is the running one',async()=>{
  vi.mocked(invoke).mockImplementation(async (c:string)=>c==='native_backend_test'?DEPS:fixture('stopped'));
  render(<I18nProvider><OwnedBackendPanel installSucceeded onConnectExisting={vi.fn()} appVersion={{running:'0.4.29',installed:'0.4.29'}}/></I18nProvider>);
  await screen.findByText(/Installed build v0\.4\.29/);
  expect(screen.queryByText(/Restart DEAS/)).toBeNull();
 });
});
