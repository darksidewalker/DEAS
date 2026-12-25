import { act, renderHook, waitFor } from '@testing-library/react';
import { beforeEach, expect, test, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import type { JobStatus } from '../../lib/jobs';
import type { LocalModel } from '../../lib/models';
import type { RecipeProfile } from '../../lib/recipeProfiles';
import { useRecipeProfiles } from './useRecipeProfiles';

vi.mock('@tauri-apps/api/core',()=>({invoke:vi.fn()}));
const file=(category:string,name:string):LocalModel=>({category,name,path:`/m/${category}/${name}`,size:1,info:null});
const models=[file('diffusion_models','m.safetensors'),file('text_encoders','t.safetensors'),file('vae','v.safetensors')];
const profile:RecipeProfile={version:1,id:'p',name:'P',family:'anima',model:{category:'diffusion_models',name:'m.safetensors'},files:{textEncoders:'t.safetensors',vaes:'v.safetensors'},settings:{steps:9,cfg:1,sampler:'euler',scheduler:'simple'}};
const job=(state:JobStatus['state'],vae='v.safetensors')=>({id:'j',state,intent:{checkpoint:'m.safetensors',diffusion:{textEncoder:'t.safetensors',vae}}}) as unknown as JobStatus;
let vaeStamp:string;
beforeEach(()=>{vaeStamp='1';localStorage.setItem('deas.pref.studio.recipeProfiles',JSON.stringify([profile]));vi.mocked(invoke).mockImplementation(async(_c,a)=>(a as {paths:string[]}).paths.map(p=>p.includes('/vae/')?vaeStamp:'1'));});
const start=(jobs:JobStatus[])=>renderHook(({jobs}:{jobs:JobStatus[]})=>useRecipeProfiles({native:true,endpoint:'http://a',models,selection:{files:{}},ready:false,jobs}),{initialProps:{jobs}});

test('a finished job of the profile records the run; an old one, another file or a replaced file does not',async()=>{
 let hook=start([job('running')]);
 await waitFor(()=>expect(hook.result.current.stamps.size).toBe(3));
 hook.rerender({jobs:[job('succeeded')]});
 await waitFor(()=>expect(hook.result.current.profiles[0].ran).toBeTruthy());
 hook.unmount();
 const none=async(before:JobStatus[],after:JobStatus[],between=()=>{})=>{
  localStorage.setItem('deas.pref.studio.recipeProfiles',JSON.stringify([profile]));
  hook=start(before);await waitFor(()=>expect(hook.result.current.stamps.size).toBe(3));between();hook.rerender({jobs:after});
  await act(async()=>{await new Promise(r=>setTimeout(r,20));});expect(hook.result.current.profiles[0].ran).toBeUndefined();hook.unmount();
 };
 await none([],[job('succeeded')]);
 await none([job('running','x.safetensors')],[job('succeeded','x.safetensors')]);
 await none([job('running')],[job('failed')]);
 await none([job('running')],[job('succeeded')],()=>{vaeStamp='2';});
});
