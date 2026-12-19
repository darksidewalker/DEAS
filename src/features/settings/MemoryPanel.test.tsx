import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { invoke, isTauri } from '@tauri-apps/api/core';
import { I18nProvider } from '../../i18n/I18nProvider';
import { MemoryPanel } from './MemoryPanel';

vi.mock('@tauri-apps/api/core',()=>({invoke:vi.fn(),isTauri:vi.fn(()=>false),convertFileSrc:(path:string)=>`asset://localhost/${path}`}));

beforeEach(()=>{localStorage.clear();localStorage.setItem('deas.locale.v1','en');vi.mocked(invoke).mockReset();vi.mocked(isTauri).mockReturnValue(false);});
afterEach(()=>{cleanup();vi.resetAllMocks();});

const native=()=>{vi.mocked(isTauri).mockReturnValue(true);};
const readFixture=(read:Record<string,unknown>,write?:unknown)=>{vi.mocked(invoke).mockImplementation(async(command:string,_args?:any)=>{
 if(command==='native_agent_guard_read')return read;
 if(command==='native_memory_write')return write??{};
 return undefined;
});};
const box=(key:string)=>document.querySelector(`label[data-memory-check="${key}"] input`) as HTMLInputElement;
const button=(selector:string)=>document.querySelector(selector) as HTMLButtonElement;
const mount=()=>render(<I18nProvider><MemoryPanel/></I18nProvider>);
const loaded=async()=>{await waitFor(()=>expect(box('freeOnRenderComplete')).toBeTruthy());};

it('shows the shipped defaults when the guard file holds nothing',async()=>{
 native();
 readFixture({});
 mount();
 await loaded();
 expect(box('freeOnRenderComplete').checked).toBe(false);
 expect(box('freeOnQueueEnd').checked).toBe(true);
 expect(box('ramWatchdog').checked).toBe(true);
 expect(button('[data-memory-apply]').disabled).toBe(true);
});

it('mirrors the saved words from the guard file',async()=>{
 native();
 readFixture({freeOnRenderComplete:true,ramWatchdog:false});
 mount();
 await loaded();
 expect(box('freeOnRenderComplete').checked).toBe(true);
 expect(box('freeOnQueueEnd').checked).toBe(true); // the file said nothing about it: the shipped default holds
 expect(box('ramWatchdog').checked).toBe(false);
 expect(button('[data-memory-apply]').disabled).toBe(true);
});

it('applies only the changed key, confirms the save and re-disables Apply',async()=>{
 native();
 readFixture({}, {guard:{freeOnRenderComplete:true}});
 mount();
 await loaded();
 fireEvent.click(box('freeOnRenderComplete'));
 const apply=button('[data-memory-apply]');
 expect(apply.textContent).toBe('Apply');
 expect(apply.disabled).toBe(false);
 fireEvent.click(apply);
 await waitFor(()=>expect(invoke).toHaveBeenCalledWith('native_memory_write',{patch:{freeOnRenderComplete:true}}));
 await screen.findByText('Memory settings saved.');
 await waitFor(()=>expect(button('[data-memory-apply]').disabled).toBe(true));
 expect(box('freeOnRenderComplete').checked).toBe(true);
 expect(box('freeOnQueueEnd').checked).toBe(true);
 expect(box('ramWatchdog').checked).toBe(true);
});

it('frees RAM/VRAM through the native bridge and confirms',async()=>{
 native();
 readFixture({});
 mount();
 await loaded();
 const free=button('[data-memory-free]');
 expect(free.textContent).toBe('Free RAM/VRAM now');
 fireEvent.click(free);
 await waitFor(()=>expect(invoke).toHaveBeenCalledWith('native_free_memory'));
 await screen.findByText('Models unloaded and caches freed.');
});

it('reports a failed free honestly in the alert',async()=>{
 native();
 vi.mocked(invoke).mockImplementation(async(command:string)=>{
  if(command==='native_free_memory')throw Error('No backend is running');
  return undefined;
 });
 mount();
 await loaded();
 fireEvent.click(button('[data-memory-free]'));
 const alert=await screen.findByRole('alert');
 expect(alert.textContent).toBe('Could not free memory: No backend is running');
 expect(invoke).toHaveBeenCalledWith('native_free_memory');
});

it('greys out every control and skips the guard read without a native environment',()=>{
 vi.mocked(isTauri).mockReturnValue(false);
 mount();
 for(const key of ['freeOnRenderComplete','freeOnQueueEnd','ramWatchdog'])expect(box(key).disabled).toBe(true);
 expect(button('[data-memory-apply]').disabled).toBe(true);
 expect(button('[data-memory-free]').disabled).toBe(true);
 expect(invoke).not.toHaveBeenCalledWith('native_agent_guard_read');
});