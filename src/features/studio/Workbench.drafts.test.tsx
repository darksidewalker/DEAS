import { collection, dock, evidence, h3VideoFiles, heldJob, videoEvidence, videoSam, settingsDrop } from './Workbench.testHarness';
import stageFixture from '../../../tests/fixtures/video-stages.json';
import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { beforeEach, expect, test, vi } from 'vitest';
import { Workbench } from './Workbench';
import { I18nProvider } from '../../i18n/I18nProvider';
import { faceRefineNodes, faceRefineStreamNodes, sam3VideoNodes } from '../../lib/sam3';
import { checkRecipePrerequisites } from '../../lib/recipePrerequisites';
import { readImageMetadata } from '../../lib/imageMetadata';
import { applyStudioSettings, captureStudioSettings } from '../../lib/preferences';
import { scanModels } from '../../lib/models';
import { deleteH3Draft, pollWorkbench, readCurrentWorkbench, readH3Session, runWorkbenchJob, uploadInput, type JobStatus } from '../../lib/jobs';

const turbo='MiniMaxH3/turbo/h3_turbo.safetensors';
const allNodes=[...faceRefineNodes,...faceRefineStreamNodes,...sam3VideoNodes,'DEAS_H3FacePreview','DEAS_H3SourceClip','DEAS_H3ClipLoad','DEAS_H3StreamVideoSave','DaSiWaH3DeropePrepare','DaSiWaH3DeropeRecover','DaSiWaH3HiResRegenerate'];
const video:JobStatus={...heldJob('clip','succeeded',evidence.baseUrl),outputRoot:'/out',outputs:[{filename:'talk.mp4',subfolder:'clips',type:'output',format:'video/mp4'}]};
let sent:Record<string,unknown>[]=[];
/** What the native queue holds. */
let queue:JobStatus[]=[];
const intents=(recipeId:string)=>sent.filter(i=>i.recipeId===recipeId);
async function mount(missing:string[]=[]){
 vi.mocked(scanModels).mockResolvedValue([...h3VideoFiles(),{category:'checkpoints',name:videoSam,path:'/m/'+videoSam,size:1,info:null}]);
 vi.mocked(checkRecipePrerequisites).mockResolvedValue({...videoEvidence,allowlist:{...videoEvidence.allowlist,nodes:[...videoEvidence.allowlist.nodes,...allNodes].filter(n=>!missing.includes(n)),checkpoints:[videoSam],loras:[turbo]}});
 queue=[video];
 vi.mocked(readCurrentWorkbench).mockImplementation(async()=>collection(queue));
 vi.mocked(pollWorkbench).mockImplementation(async()=>collection(queue));
 render(<I18nProvider><Workbench endpoint={evidence.baseUrl} roots={{models:'/m',output:'/out',input:'/in'}}/></I18nProvider>);
 await waitFor(()=>expect(document.querySelector('[data-job-id="clip"]')).not.toBeNull());
 fireEvent.click(document.querySelector('[data-job-id="clip"] .wb-queue-select')!);
}
const card=(id:string)=>{dock('Post-Processing');fireEvent.click(document.querySelector(`[data-post-card="${id}"]`)!);};
beforeEach(()=>{
 sent=[];
 localStorage.setItem('deas.pref.studio.run.pipeline',JSON.stringify('t2v'));
 vi.mocked(uploadInput).mockImplementation(async(_url,path)=>'deas-inputs/'+path.split('/').at(-1));
 vi.mocked(runWorkbenchJob).mockImplementation(async(base,intent)=>{sent.push(intent as never);const job={...heldJob(`job-${sent.length}`,'running',base),intent} as never;queue=[...queue,job];return job;});
});

const face=(x:number)=>({shot:0,first:0,last:24,seen:25,height:80,boxes:[[0,x,10,x+60,90]]});
const sheet=(faces=[face(100),face(500)])=>[['deas_face_tracks',JSON.stringify({version:1,fps:24,frames:48,tile:160,samples:3,columns:2,found:faces.length,shots:[[0,48]],faces})]] as [string,string][];

test('faces are looked at first, and only the ticked ones are refined, in that video alone',async()=>{
 await mount();card('face-analysis');
 const look=await screen.findByRole('button',{name:'Show the faces first'});
 await waitFor(()=>expect(look).toHaveProperty('disabled',false));
 vi.mocked(readImageMetadata).mockResolvedValue(sheet());
 fireEvent.click(look);
 await waitFor(()=>expect(intents('h3-face-tracks')).toHaveLength(1));
 expect(intents('h3-face-tracks')[0]).toEqual({recipeId:'h3-face-tracks',version:1,samCheckpoint:videoSam,threshold:0.5,maxObjects:4,detectInterval:1,outputPrefix:'DEAS/SAM3/faces',sourceVideo:'deas-inputs/talk.mp4'});
 // The video stays selected while and after its faces are looked for.
 expect(document.querySelector('[data-sam-video="source"]')?.textContent).toContain('talk.mp4');
 const done={...heldJob('job-1','succeeded',evidence.baseUrl),outputRoot:'/out',outputs:[{filename:'faces_00001_.png',subfolder:'DEAS/SAM3',type:'output' as const}],intent:intents('h3-face-tracks')[0] as never};
 queue=[video,done];
 await waitFor(()=>expect(document.querySelectorAll('[data-face]')).toHaveLength(2),{timeout:8000});
 expect(readImageMetadata).toHaveBeenCalledWith('/out/DEAS/SAM3/faces_00001_.png');
 fireEvent.click(screen.getByRole('checkbox',{name:'Face 2'}));
 const refine=screen.getByRole('button',{name:'Refine faces'});
 fireEvent.click(screen.getByRole('checkbox',{name:'Face 1'}));
 expect(refine).toHaveProperty('disabled',true);
 expect(document.querySelector('[data-face-refine="unavailable"]')?.textContent).toBe('Every face is unticked. Tick at least one.');
 fireEvent.click(screen.getByRole('checkbox',{name:'Face 1'}));
 fireEvent.change(document.querySelector('[data-sam-video="threshold"]')!,{target:{value:'0.4'}});
 expect(document.querySelector('[data-face-tracks-stale]')).not.toBeNull();
 await waitFor(()=>expect(refine).toHaveProperty('disabled',false));
 fireEvent.click(refine);
 await waitFor(()=>expect(intents('h3-face-refine')).toHaveLength(1));
 expect(intents('h3-face-refine')[0]).toMatchObject({sourceVideo:'deas-inputs/talk.mp4',skip:{tracks:[face(500).boxes]}});
},20000);

test('an older backend says what is missing, and refining without a look sends no selection',async()=>{
 await mount(['DEAS_H3FacePreview','DEAS_H3SourceClip']);card('face-analysis');
 const refine=await screen.findByRole('button',{name:'Refine faces'});
 await waitFor(()=>expect(refine).toHaveProperty('disabled',false));
 expect(screen.getByRole('button',{name:'Show the faces first'})).toHaveProperty('disabled',true);
 expect(document.querySelector('[data-face-refine="look-unavailable"]')?.textContent).toContain('Restart the backend once');
 // Every group is mounted: De-rope of the same video names its own missing part.
 expect(document.querySelector('[data-derope="run"]')).toHaveProperty('disabled',true);
 expect(document.querySelector('[data-derope="existing-unavailable"]')?.textContent).toContain('Restart the backend once');
 fireEvent.click(refine);
 await waitFor(()=>expect(intents('h3-face-refine')).toHaveLength(1));
 expect(intents('h3-face-refine')[0]).not.toHaveProperty('skip');
});

test('De-rope of the shown video uses the group settings without switching the generation pass on',async()=>{
 await mount();card('derope');
 const run=document.querySelector<HTMLButtonElement>('[data-derope="run"]')!;
 await waitFor(()=>expect(document.querySelector('[data-derope="existing-unavailable"]')?.textContent).toContain('choose a turbo LoRA'));
 fireEvent.change(document.querySelector('[data-derope="lora"]')!,{target:{value:turbo}});
 await waitFor(()=>expect(run.disabled).toBe(false));
 fireEvent.click(run);
 await waitFor(()=>expect(intents('h3-derope')).toHaveLength(1));
 expect(intents('h3-derope')[0]).toMatchObject({version:1,family:'minimax-h3',sourceVideo:'deas-inputs/talk.mp4',derope:{preset:'balanced',inject:0.48,lora:turbo},outputPrefix:'raw/video/DEAS_derope'});
 expect(JSON.parse(localStorage.getItem('deas.pref.studio.run.derope')!).enabled).toBe(false);
});

test('a plain Run keeps a draft only when asked to, and a draft is finished with the switched-on stages',async()=>{
 vi.mocked(readH3Session).mockImplementation(async(_url,session)=>({latestId:null,clips:session==='deas-drafts'?[{clipId:'d1',parent:null,frames:124,completed:1,export:null,width:1152,height:672,prompt:'two friends',bytes:9e7}]:[]}));
 await mount();
 const run=screen.getByRole('button',{name:'Run'});
 await waitFor(()=>expect(run).toHaveProperty('disabled',false));
 fireEvent.click(run);
 await waitFor(()=>expect(intents('video-generation')).toHaveLength(1));
 expect((intents('video-generation')[0].h3 as Record<string,unknown>).continuity).toBeUndefined();
 card('drafts');
 const keep=screen.getByRole('checkbox',{name:'Keep a draft of each clip'}) as HTMLInputElement;
 expect(keep.checked).toBe(false);
 fireEvent.click(keep);
 await waitFor(()=>expect(run).toHaveProperty('disabled',false));
 fireEvent.click(run);
 await waitFor(()=>expect(intents('video-generation')).toHaveLength(2));
 const [plain,kept]=intents('video-generation') as {h3:{continuity?:unknown};frames:number}[];
 expect(kept.h3.continuity).toEqual({session:'deas-drafts',sourceId:'',capture:true,action:'',outputMode:'full'});
 expect(kept.frames).toBe(plain.frames);
 // Both runs are still going: finish the queue, then the draft can be refined with the face pass alone.
 queue=[video];
 fireEvent.click(document.querySelector('[data-post-overlay-close]')!);
 card('face-analysis');fireEvent.click(document.querySelector('[data-face-refine="auto"]')!);
 card('drafts');fireEvent.click(document.querySelector('[data-cont-refine-open]')!);
 await waitFor(()=>expect(document.querySelector('[data-cont-refine-clip] option[value="d1"]')).toBeTruthy());
 expect(readH3Session).toHaveBeenCalledWith(evidence.baseUrl,'deas-drafts');
 fireEvent.change(document.querySelector('[data-cont-refine-clip]')!,{target:{value:'d1'}});
 expect(document.querySelector('[data-cont-refine-finish]')?.textContent).toBe('H3 Face-Refiner: result 1152 × 672');
 const refine=document.querySelector<HTMLButtonElement>('[data-cont-refine-run]')!;
 await waitFor(()=>expect(refine.disabled).toBe(false),{timeout:8000});
 await act(async()=>{fireEvent.click(refine);});
 await waitFor(()=>expect(intents('h3-clip-refine')).toHaveLength(1));
 const finish=intents('h3-clip-refine')[0];
 expect(finish).toMatchObject({session:'deas-drafts',clipId:'d1',prompt:'two friends',faceRefine:{samCheckpoint:videoSam,prompt:'two friends'}});
 expect(finish).not.toHaveProperty('latentUpscale');
 expect(deleteH3Draft).not.toHaveBeenCalled();
},20000);

test('a saved clip of the canvas Generate renders for an exact size is finished at that size; another one keeps its own',async()=>{
 vi.mocked(readH3Session).mockImplementation(async(_url,session)=>({latestId:null,clips:session==='deas-drafts'?[[ 'd1',1920,1088],['d2',1152,672]].map(([clipId,width,height])=>({clipId:clipId as string,parent:null,frames:124,completed:1,export:null,width:width as number,height:height as number,prompt:'two friends',bytes:9e7})):[]}));
 for(const [key,value] of [['resolution','exact 1080p'],['aspect','16:9']])localStorage.setItem(`deas.pref.studio.run.${key}`,JSON.stringify(value));
 await mount();
 card('face-analysis');fireEvent.click(document.querySelector('[data-face-refine="auto"]')!);
 card('drafts');fireEvent.click(document.querySelector('[data-cont-refine-open]')!);
 await waitFor(()=>expect(document.querySelector('[data-cont-refine-clip] option[value="d1"]')).toBeTruthy());
 for(const [n,id,size] of [[1,'d1','1920 × 1080'],[2,'d2','1152 × 672']] as const){
  fireEvent.change(document.querySelector('[data-cont-refine-clip]')!,{target:{value:id}});
  expect(document.querySelector('[data-cont-refine-finish]')?.textContent).toBe(`H3 Face-Refiner: result ${size}`);
  const refine=document.querySelector<HTMLButtonElement>('[data-cont-refine-run]')!;
  await waitFor(()=>expect(refine.disabled).toBe(false),{timeout:8000});
  await act(async()=>{fireEvent.click(refine);});
  await waitFor(()=>expect(intents('h3-clip-refine')).toHaveLength(n));
  queue=[video];
 }
 const [first,second]=intents('h3-clip-refine');
 expect(first).toMatchObject({width:1920,height:1088,exactSize:{width:1920,height:1080}});
 expect(second).not.toHaveProperty('exactSize');
},20000);

test('Use these settings on a clip without history brings its shifts, length and post stages back, and switches off what it did not run',async()=>{
 const stages=stageFixture as unknown as Record<string,{intent:any;graph:unknown}>;
 await mount();
 act(()=>{expect(applyStudioSettings({'studio.run.tve':{...JSON.parse(localStorage.getItem('deas.pref.studio.run.tve')??'null')??(captureStudioSettings()['studio.run.tve'] as object),denoise:true}})).toBe(true);});
 const drop=async(name:string)=>{
  const {intent,graph}=stages[name];
  vi.mocked(readImageMetadata).mockResolvedValue([['prompt',JSON.stringify(graph).replaceAll(intent.model,'h3.safetensors')]]);
  settingsDrop(`/outside/${name}.mp4`);
  await waitFor(()=>expect(captureStudioSettings()['studio.run.seed']).toBe(intent.seed));
  await waitFor(()=>expect((captureStudioSettings()['studio.run.derope'] as {preset:string}).preset).toBe(intent.videoPost.derope.preset));
  return {intent,settings:captureStudioSettings() as Record<string,any>};
 };
 const all=await drop('h3all');
 expect(all.settings['studio.run.video']).toMatchObject({shiftVideo:all.intent.h3.shiftVideo,shiftAudio:all.intent.h3.shiftAudio,seconds:124/24});
 expect(all.settings['studio.run.latent.h3']).toMatchObject({enabled:true,scale:1.5,steps:4,denoise:0.3,advanced:{spikeGuard:true,guardSensitivity:5,cfg:1.5}});
 expect(all.settings['studio.run.faceRefine']).toMatchObject({auto:true,denoise:0.25,primaryOnly:true});
 expect(all.settings['studio.run.derope']).toMatchObject({enabled:true,mode:'turbo',inject:0.7,keepBackground:true});
 expect(all.settings['studio.run.tve']).toMatchObject({denoise:true,denoiseQuality:'High',rtxUpscale:true,rtxScale:1.5,frameGen:true,engine:'rife',multiplier:2});
 expect(all.settings['studio.run.options']).toMatchObject({attention:'a:pytorch attention',vae:'tiled',tile:512,cache:'EasyCache',threshold:0.1,compile:'inductor'});
 // The other clip regenerated instead, without a face pass or RTX refine: those go off.
 const other=await drop('h3regen');
 expect(other.settings['studio.run.latent.h3'].enabled).toBe(false);
 expect(other.settings['studio.run.regenerate.h3']).toMatchObject({enabled:true,target:'2K',start:0.6,strength:0.9,spatialTiling:false});
 expect(other.settings['studio.run.faceRefine'].auto).toBe(false);
 expect(other.settings['studio.run.tve']).toMatchObject({denoise:false,rtxUpscale:false,frameGen:true,engine:'rtx',multiplier:3});
});
