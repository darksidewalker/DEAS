import { webHost } from '../../lib/host';
import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from 'react';
import { OPEN_RELEASE, SEND_TO_TVE } from '../../lib/media';
import { SEND_TO_TVE_FINISH } from '../../lib/tveFinish';
import { startupPhase, startupReady } from '../../lib/startup';
import { invoke, isTauri } from '@tauri-apps/api/core';
import { getCurrentWebview } from '@tauri-apps/api/webview';
import { comfyDropPoint, readComfyDropFiles, sendComfyDrop } from '../../lib/comfyDrop';
import { useI18n } from '../../i18n/I18nProvider';
import { showPartsEvent, initialSetupState, storageTarget, setupPlan, transitionSetup, validateBackend, validNodepackRef, defaultNodepackRef, type NativeEnvironmentInfo, type NativeSpace, type NativeUnfinishedInstall, type FeatureId, type InstallOptions, type NativeAppVersion, type NativeDocsUpdate, type NativeInstallPlan, type NativeInstallStatus, type NativeInstallDefaults, type NativeBackendStatus } from '../../lib/setup';
import { discoverCompute } from '../../lib/split';
import { RemoteBackendPanel } from './RemoteBackendPanel';
import './setup.css';
import { OpenComfyWorkflow, sendComfyWorkflow, type ComfyWorkflow } from '../../lib/comfyWorkflow';
import { OwnedBackendPanel } from './OwnedBackendPanel';
import { BackendPanels } from './BackendPanels';
import { EnvironmentParts, gigabytes, InterruptedText, isEnvironmentInfo, SpaceNote } from './EnvironmentParts';
import { llmSetupEvent } from '../../lib/llm';
import { librarySearchEvent } from '../../lib/wizards';
import { RepoLinks } from './RepoLinks';
import { GlobalSearch } from './GlobalSearch';
import type { SearchEntry, SearchPanel } from '../../lib/search';
import { QuickSettings } from '../../features/studio/QuickSettings';
import { DownloadWorkspace } from '../../features/downloads/DownloadWorkspace';
import { FoldersPanel, FolderFields } from '../../features/settings/FoldersPanel';
import { LanguageSetting } from '../../features/settings/LanguageSetting';
import { WindowSetting } from '../../features/settings/WindowSetting';
import { LogsPanel } from '../../features/logs/LogsPanel';
import { filesPresent, readFolders, type Folders } from '../../lib/settings';
import { authProviders } from '../../features/downloads/DownloadPluginPanel';
import { readAuthStatus, verifyAuthToken, percentOf } from '../../lib/downloads';
import type { DownloadStatus } from '../../lib/downloads';
import { forgetPref, isBoolean, isString, readPref, usePref, writePref } from '../../lib/preferences';
import { moveModelOrganization } from '../../lib/modelOrganization';
import {ExperienceWelcome,type Experience,type BeginnerPage} from '../../features/beginner/Experience';
// Root of the last successful install; restored on start only while its deas-install.json still exists.
const installedKey='install.root';
const unfinishedInstall='unfinished DEAS installation';
// Folder of an install that has started; asked about on the next start until it succeeds.
const unfinishedKey='install.unfinished';
/** The next numbered sibling: DEAS never reuses a folder an install left behind. */
export const nextFolder=(path:string)=>{const trimmed=path.replace(/[\\/]+$/,'');const numbered=/^(.*-)(\d+)$/.exec(trimmed);return numbered?`${numbered[1]}${Number(numbered[2])+1}`:`${trimmed}-2`;};
const updateScopes=(['all','app','comfy','torch'] as const).filter(scope=>!webHost||scope!=='app');
type UpdateScope=typeof updateScopes[number]|'previous';
interface ComfyCore {revision:string;version:string;date:number}
/** `native_comfy_previous`: one step back from the last ComfyUI update, null when there is none. */
interface ComfyPrevious {from:ComfyCore;to:ComfyCore}
const coreName=(core:ComfyCore)=>`${core.version?`${core.version} · `:''}${core.revision.slice(0,8)} · ${new Date(core.date*1000).toLocaleDateString()}`;
/** `native_torch_update_check`: exact from → to Torch packages, or why the PyTorch-only update is unavailable. */
type TorchUpdate={from:string[];to:string[]|null;blocked:string|null};
type SavedEnvironment={plan:NativeInstallPlan;status:NativeInstallStatus;folders:Folders}|{repair:NativeInstallPlan};
/** Keeps the studio/backend alive while top-level views change. */
export interface AiOSetupProps { experience?:Experience; onExperience?:(value:Experience)=>void; /** A movie is being made: the switch waits for it. */ experienceLocked?:boolean; beginnerPage?:BeginnerPage; onBeginnerPage?:(value:BeginnerPage)=>void; /** `inspect` is true for the explicit Connect button, false for the owned backend's automatic handoff. */ onConnectExisting: (baseUrl: string, inspect?: boolean) => void; onInstalled?: (features: readonly FeatureId[]) => void; /** Installed environment root plus its saved folder settings, for the Studio media roots. */ onEnvironment?: (environment: { root: string; folders: Folders; /** Its ComfyUI runs on a paired machine. */ remote?: true } | null) => void; studio?: ReactNode; footer?: ReactNode; studioTab?: 'generate'|'forge'|'chat'|'analysis'|'wizards'|'tve'|'monitor'|'map'; onStudioTab?: (tab:'generate'|'forge'|'chat'|'analysis'|'wizards'|'tve'|'monitor'|'map')=>void; onStudioActiveChange?: (active:boolean)=>void }
/** Automatic-only setup: folder + Director, the rest recommended; Start install is the single authorization. */
export function AiOSetup({ experience='advanced',onExperience,experienceLocked,beginnerPage='generate',onBeginnerPage, onConnectExisting, onInstalled, onEnvironment, studio, footer, studioTab='generate', onStudioTab, onStudioActiveChange }: AiOSetupProps) {
 const {t}=useI18n();
 const native=isTauri();
 const beginner=experience==='beginner';
 const [search,setSearch]=useState<''|'searching'|'found'|'none'>('');
 const [verified,setVerified]=useState<string[]>([]);
 const [configured,setConfigured]=useState<string[]>([]);const [authRevision,setAuthRevision]=useState(0);
 const [autoStart,setAutoStart]=usePref('backend.autostart',true,isBoolean);
 const [resumeAfterUpdate,setResumeAfterUpdate]=useState(()=>readPref('backend.resumeAfterUpdate','',isString));
 useEffect(()=>forgetPref('backend.resumeAfterUpdate'),[]);
 const [state,setState]=useState(()=>transitionSetup(initialSetupState(),{type:'automatic'}));
 const [error,setError]=useState('');
 const [storageRenamed,setStorageRenamed]=useState(false);
 const [pickerBusy,setPickerBusy]=useState(false);const [folderPickerBusy,setFolderPickerBusy]=useState(false);
 const pickerLock=useRef(false);
 const [storageParent,setStorageParent]=useState('');
 const [technicalError,setTechnicalError]=useState('');
 const [existingUrl,setExistingUrl]=useState('');
 const [nativePlan,setNativePlan]=useState<NativeInstallPlan|null>(null);
 const reopening=!!nativePlan?.reopenId;
 // A saved or chosen environment whose pinned node packs are outdated: offered an explicit update, never opened as-is.
 const [savedRepair,setSavedRepair]=useState<NativeInstallPlan|null>(null);const [confirmRepair,setConfirmRepair]=useState(false);
 const repairTarget=savedRepair??(nativePlan?.repair?nativePlan:null);
 const repairing=useRef<NativeInstallPlan|null>(null);
 const startedPlan=useRef<NativeInstallPlan|null>(null);
 const notifiedPlans=useRef(new Set<string>());
 const [defaults,setDefaults]=useState<NativeInstallDefaults|null>(null);
 const defaultsRequest=useRef<Promise<NativeInstallDefaults>|null>(null);
 const touched=useRef(new Set<string>());
 const operationLock=useRef(false);
 const [busy,setBusy]=useState(false);
 const [status,setStatus]=useState<NativeInstallStatus|null>(null);
 const [detectionError,setDetectionError]=useState('');
 const generation=useRef(0);
 const running=status?.state==='running';
 const defaultsLocked=useRef(false);
 defaultsLocked.current=!!nativePlan||busy||running||pickerBusy||folderPickerBusy;
 const edit=(event:Parameters<typeof transitionSetup>[1],field:string)=>{if(operationLock.current||running||pickerLock.current)return;touched.current.add(field);setState(s=>transitionSetup(s,event));};
 const [folders,setFolders]=useState<Folders>({});const [folderDraft,setFolderDraft]=useState<Folders>({});
 const [takeoverOn,setTakeoverOn]=useState(false);const [takeoverPath,setTakeoverPath]=useState('');const [confirmTakeover,setConfirmTakeover]=useState(false);
 // An install that stopped in the chosen folder: continue it, or start over in place.
 const [unfinished,setUnfinished]=useState<NativeUnfinishedInstall|null>(null);const [startOver,setStartOver]=useState(false);
 const plan=setupPlan(state);const choosesRemote=state.values.placement==='remote';
 const signature=JSON.stringify([plan,folderDraft,takeoverOn,takeoverPath,unfinished?.request.storagePath,startOver]);
 // The plan shown must be the one chosen: pairing with the other machine, never an install here instead.
 const remoteMatches=(nativePlan?.request.remote?.url??'')===(plan?.remote?.url.trim().replace(/\/+$/,'')??'');
 const planMatches=remoteMatches&&(['models','input','output'] as const).every(key=>nativePlan?.request.folders?.[key]===folderDraft[key])&&!!nativePlan&&plan?.route==='managed'&&nativePlan.request.storagePath===(takeoverOn&&takeoverPath?takeoverPath:plan.storagePath)&&(nativePlan.request.takeover??false)===takeoverOn&&nativePlan.request.backend===plan.backend&&nativePlan.request.comfyRef===plan.comfyRef&&nativePlan.request.nodepackRef===plan.nodepackRef&&JSON.stringify(nativePlan.request.features)===JSON.stringify(plan.features)&& (Object.keys(plan.options) as (keyof InstallOptions)[]).every(id=>nativePlan.request.options?.[id]===plan.options[id]);
 const [view,setView]=useState<'studio'|'downloads'|'comfy'|'backend'|'logs'>(beginner?'studio':'backend');
 // A "Send to TVE" from Library → Media lands in Studio; the shell switches its own studio tab (Advanced only).
 useEffect(()=>{const send=(event:Event)=>{const item=(event as CustomEvent<{media?:string;path?:string}>).detail;if(!beginner&&item?.media==='video'&&item.path)setView('studio');};window.addEventListener(SEND_TO_TVE,send);return()=>window.removeEventListener(SEND_TO_TVE,send);},[beginner]);
 useEffect(()=>{const send=(event:Event)=>{const items=(event as CustomEvent<{media?:string;path?:string}[]>).detail??[];if(!beginner&&items.some(i=>i?.media==='video'&&i.path))setView('studio');};window.addEventListener(SEND_TO_TVE_FINISH,send);return()=>window.removeEventListener(SEND_TO_TVE_FINISH,send);},[beginner]);
 // Global search only switches the view and the lazy panes; it never writes a setting or submits anything.
 const [searchPanel,setSearchPanel]=useState<{panel:SearchPanel;nonce:number}|null>(null);
 const searchNavigate=(entry:SearchEntry)=>{if(entry.beginnerTab){onExperience?.('beginner');onStudioTab?.('generate');onBeginnerPage?.(entry.beginnerTab);setView('studio');}else setView(entry.view);if(entry.studioTab&&!entry.beginnerTab)onStudioTab?.(entry.studioTab);if(entry.panel)setSearchPanel(p=>({panel:entry.panel!,nonce:(p?.nonce??0)+1}));if(entry.libraryView){const libraryView=entry.libraryView;setTimeout(()=>window.dispatchEvent(new CustomEvent('deas:library-view',{detail:libraryView})),50);}};
 useEffect(()=>{if(beginner){onStudioTab?.('generate');setView(installed?'studio':'backend');}},[beginner]);
 // Invalidate retained Studio work in the visibility commit, before deferred reads can redirect.
 useLayoutEffect(()=>{onStudioActiveChange?.(view==='studio');},[view,onStudioActiveChange]);
 const [llmSetupRequest,setLlmSetupRequest]=useState(0);
 useEffect(()=>{const open=()=>{setLlmSetupRequest(n=>n+1);setView('backend');};window.addEventListener(llmSetupEvent,open);return()=>window.removeEventListener(llmSetupEvent,open);},[]);
 // The parts list appears once the tab has read the environment.
 useEffect(()=>{const open=(e:Event)=>{setView('backend');const id=(e as CustomEvent<string>).detail;let tries=0;const show=()=>{const part=document.querySelector(`[data-part="${CSS.escape(id)}"]`);if(part)part.scrollIntoView({block:'center'});else if(++tries<50)setTimeout(show,100);};show();};window.addEventListener(showPartsEvent,open);return()=>window.removeEventListener(showPartsEvent,open);},[]);
 const [librarySearch,setLibrarySearch]=useState<{query:string;n:number}>();
 useEffect(()=>{const open=()=>{setView('downloads');window.setTimeout(()=>window.dispatchEvent(new CustomEvent('deas:library-view',{detail:'media'})),50);};window.addEventListener(OPEN_RELEASE,open);return()=>window.removeEventListener(OPEN_RELEASE,open);},[]);
 useEffect(()=>{const open=(e:Event)=>{const query=(e as CustomEvent).detail;if(typeof query!=='string'||!query.trim())return;setLibrarySearch(s=>({query:query.trim().slice(0,200),n:(s?.n??0)+1}));setView('downloads');};window.addEventListener(librarySearchEvent,open);return()=>window.removeEventListener(librarySearchEvent,open);},[]);
 const [backendStatus,setBackendStatus]=useState<NativeBackendStatus|null>(null);
 const [backendStartedNotice,setBackendStartedNotice]=useState(false);
 useEffect(()=>{
  setBackendStartedNotice(backendStatus?.state==='running');
  if(backendStatus?.state!=='running')return;
  const timer=window.setTimeout(()=>setBackendStartedNotice(false),3000);
  return()=>window.clearTimeout(timer);
 },[backendStatus?.state]);
 const comfyEndpoint=backendStatus?.state==='running'?backendStatus.endpoint??'':'';
 const [comfyLoaded,setComfyLoaded]=useState(false);
 const comfyFrame=useRef<HTMLIFrameElement>(null);
 const [comfyDropError,setComfyDropError]=useState(false);
 useEffect(()=>{
  const activeFrame=comfyFrame.current;
  if(!native||view!=='comfy'||!comfyEndpoint||!activeFrame)return;
  let alive=true,unlisten:(()=>void)|undefined,drop:AbortController|null=null;
  const reloaded=()=>{drop?.abort();drop=null;};
  activeFrame.addEventListener('load',reloaded);
  const failed=()=>{if(alive){setComfyDropError(true);void invoke('native_logs_comfy_drop_error').catch(()=>{});}};
  void (async()=>getCurrentWebview().onDragDropEvent(e=>{
   const frame=comfyFrame.current;
   if(!alive||e.payload.type!=='drop'||!frame)return;
   const payload=e.payload,point=comfyDropPoint(frame,payload.position);
   if(!point||!payload.paths.length)return;
   if(drop){failed();return;}
   const controller=new AbortController();drop=controller;setComfyDropError(false);
   void (async()=>{
    try{
     const files=await readComfyDropFiles(payload.paths,controller.signal);
     if(!alive||controller.signal.aborted||comfyFrame.current!==frame)return;
     const currentPoint=comfyDropPoint(frame,payload.position);
     if(!currentPoint)return;
     await sendComfyDrop(frame,comfyEndpoint,files,currentPoint,controller.signal);
    }catch{if(!controller.signal.aborted)failed();}
    finally{if(drop===controller)drop=null;}
   })();
  }))().then(stop=>{if(alive)unlisten=stop;else stop();},failed);
  return()=>{alive=false;drop?.abort();activeFrame.removeEventListener('load',reloaded);unlisten?.();};
 },[native,view,comfyEndpoint]);
 const handoff=useRef<AbortController|null>(null);
 useEffect(()=>()=>handoff.current?.abort(),[comfyEndpoint]);
 const openWorkflow=async(workflow:ComfyWorkflow,name:string)=>{
  if(!comfyEndpoint)throw new Error('Backend disconnected');
  handoff.current?.abort();const controller=new AbortController();handoff.current=controller;
  setView('comfy');
  // Wait for React to mount the previously unvisited editor before starting its handshake.
  await new Promise<void>(resolve=>setTimeout(resolve,0));
  if(!comfyFrame.current||controller.signal.aborted)throw new Error('Backend disconnected');
  await sendComfyWorkflow(comfyFrame.current,comfyEndpoint,workflow,name,controller.signal);
 };
 useEffect(()=>setComfyLoaded(false),[comfyEndpoint]);
 const comfyVisited=useRef(false);if(view==='comfy')comfyVisited.current=true;
 // After success the review hides; Upgrade / Re-run installation live in Backend.
 const succeeded=status?.state==='succeeded';const [confirmReinstall,setConfirmReinstall]=useState(false);
 // Native maintenance restores the previous lifecycle state; refresh without rerunning autostart.
 const updating=useRef(false);const [updates,setUpdates]=useState(0);
 const [available,setAvailable]=useState<{app:string|null;comfy:boolean;nodepack:boolean;appSelfUpdate?:boolean;appRestartPrompt?:boolean}|null>(null);
 // Windows/AppImage cannot replace the running binary: the app step becomes a manual download (issue #43).
 const manualApp=available?.appSelfUpdate===false;const [manualAppTag,setManualAppTag]=useState('');
 const [confirmUpgrade,setConfirmUpgrade]=useState(false);
 // What the confirmed Update changes; the PyTorch choice is checked natively each time the dialog opens.
 const [confirmPrevious,setConfirmPrevious]=useState(false);const [previousCore,setPreviousCore]=useState<ComfyPrevious|'checking'|null>(null);const [previousError,setPreviousError]=useState('');
 const [preferComfy,setPreferComfy]=useState(false);
 const [upgradeScope,setUpgradeScope]=useState<UpdateScope>('all');const [torchUpdate,setTorchUpdate]=useState<TorchUpdate|'checking'|null>(null);
 const [appReplaced,setAppReplaced]=useState(false);
 // Windows swaps the binary while DEAS runs: restart only after the user's OK; Later = next launch.
 const restartPrompt=!!available?.appRestartPrompt;const [restartChoice,setRestartChoice]=useState<''|'now'|'later'>('');
 const [updateBlocked,setUpdateBlocked]=useState(false);
const [updateNotice,setUpdateNotice]=useState('');
 // The documentation refresh (issue #113): explicit button, and folded into upgrade-all.
 const [confirmDocs,setConfirmDocs]=useState(false);const [docsBusy,setDocsBusy]=useState(false);const [docsNotice,setDocsNotice]=useState('');
 // The build recorded as installed on disk; an in-place app update replaces the binary while this
 // process keeps its compile-time version until restart (issue #113).
 const [appVersion,setAppVersion]=useState<NativeAppVersion|null>(null);
 useEffect(()=>{
  if(!native)return;
  let alive=true;
  invoke<NativeAppVersion>('native_installed_app_version').then(v=>{if(alive)setAppVersion(v);},()=>{});
  return()=>{alive=false;};
 },[native]);
 // A finished update re-checks; a replaced binary still reports its old version until the restart.
 useEffect(()=>{if(!native)return;let alive=true;invoke<NonNullable<typeof available>>('native_update_check').then(value=>{if(alive)setAvailable(appReplaced?{...value,app:null}:value);},()=>{});return()=>{alive=false;};},[native,updates]);
 const pending=available?[available.app&&`DEAS ${available.app}`,available.comfy&&'ComfyUI',available.nodepack&&t('app.updateNodes')].filter(Boolean):[];
 // Component versions, tools and free space of the open environment; read again after every run.
 const [info,setInfo]=useState<NativeEnvironmentInfo|null>(null);const [nodepackDraft,setNodepackDraft]=useState<string|null>(null);const [comfyLatest,setComfyLatest]=useState(false);
 const updateHint=pending.length?t('app.update',{list:pending.join(' · ')}):'';
 const inBackend=view==='backend';
 useEffect(()=>{if(!native)return;let alive=true;
  readAuthStatus().then(list=>{
   if(!alive)return null;
   const ids=list.filter(m=>m.configured).map(m=>m.providerId);setConfigured(ids);setVerified(old=>old.filter(id=>ids.includes(id)));
   return inBackend?null:Promise.all(ids.map(id=>verifyAuthToken(id).catch(()=>null)));
  }).then(checks=>{if(alive&&checks)setVerified(checks.filter(c=>c?.status==='verified').map(c=>c!.providerId));},()=>{});
  return()=>{alive=false;};},[native,inBackend,authRevision]);
 const [restartSignal,setRestartSignal]=useState(0);
 const [installedRoot,setInstalledRoot]=useState('');const installed=succeeded||!!installedRoot;
 // Split deployment (PLAN B-17): the open environment is a pairing with this machine, not a ComfyUI of its own.
 const [remoteUrl,setRemoteUrl]=useState('');
 const infoWanted=native&&!!installedRoot&&!running&&(view==='backend'||confirmUpgrade||confirmReinstall);
 useEffect(()=>{if(!infoWanted)return;let alive=true;invoke<unknown>('native_environment_info').then(v=>{if(alive)setInfo(isEnvironmentInfo(v)?v:null);},()=>{if(alive)setInfo(null);});return()=>{alive=false;};},[infoWanted,installedRoot,updates,status?.state]);
 useEffect(()=>{if(!confirmUpgrade)setNodepackDraft(null);},[confirmUpgrade]);
 const nodepackChange=info?.nodepack&&nodepackDraft!==null&&(nodepackDraft.trim()||defaultNodepackRef)!==info.nodepack.reference?nodepackDraft.trim()||defaultNodepackRef:null;
 const updateSpace=(scope:UpdateScope):NativeSpace|undefined=>scope==='app'?undefined:info?.space?.[scope==='torch'?'torch':'comfy'];
 const installTool=async(tool:string)=>{
  if(!native||operationLock.current||busy||running)return;
  operationLock.current=true;setBusy(true);setTechnicalError('');
  try{setStatus(await invoke<NativeInstallStatus>('native_tool_install',{tool,confirmed:true}));}
  catch(e){setTechnicalError(String(e));}
  finally{operationLock.current=false;setBusy(false);}
 };
 const [moveTarget,setMoveTarget]=useState('');const [moving,setMoving]=useState(false);const [moveNotice,setMoveNotice]=useState('');
 // A moved environment keeps its backend panel mounted: a remount would autostart a backend the user stopped to move it.
 const panelRoots=useRef<Record<string,string>>({});
 useEffect(()=>{onEnvironment?.(installedRoot?{root:installedRoot,folders,...(remoteUrl?{remote:true}:{})}:null);},[installedRoot,folders,remoteUrl,onEnvironment]);
 const review=state.opened&&!installed;const side=inBackend&&(review||installed);
 // A plan that could not be made replaces Start in the review panel; at the column end it sat below the fold.
 const planError=inBackend&&review&&!nativePlan&&!running&&!!technicalError;
 const connect=(baseUrl:string)=>{setView('studio');onConnectExisting(baseUrl,true);};
 const studioVisited=useRef(false);if(view==='studio')studioVisited.current=true;
 // Once opened, the Library stays mounted (hidden): the catalog view and a running
 // background download queue survive workspace tab switches; the tab shows live progress.
 const libraryVisited=useRef(false);if(view==='downloads')libraryVisited.current=true;
 const [downloadActivity,setDownloadActivity]=useState<DownloadStatus|null>(null);
 const downloadQueuePending=(downloadActivity?.jobs??[]).filter(j=>j.state!=='succeeded'&&j.state!=='failed'&&j.state!=='cancelled');
 const downloadProgress=percentOf(downloadActivity?.bytesPlaced??downloadActivity?.bytesDownloaded??0,downloadActivity?.totalBytes??0);
 // One read-only defaults request per mounted setup, also reused by StrictMode effect replay.
 useEffect(()=>{
  if(!native||!state.opened)return;
  let alive=true;
  defaultsRequest.current??=invoke<NativeInstallDefaults>('native_install_defaults',{});
  void defaultsRequest.current.then(result=>{
   if(!alive)return;
   if(!result||typeof result.storagePath!=='string'||!['cpu','nvidia','amd'].includes(result.backend)||!Array.isArray(result.warnings)){setDetectionError(t('setup.defaultsInvalid'));return;}
   setDefaults(result);
   setState(s=>{
    if(defaultsLocked.current)return s;
    return {...s,values:{...s.values,...(!touched.current.has('storage')&&!s.values.storage?{storage:result.storagePath}:{}),...(!touched.current.has('acceleration')&&!s.values.acceleration?{acceleration:result.backend}:{})}};
   });
  },e=>{if(alive)setDetectionError(String(e));});
  return ()=>{alive=false;};
 },[native,state.opened,t]);
 useEffect(()=>{generation.current++;setNativePlan(null);setTechnicalError('');},[signature]);
 // A started plan is consumed natively: after a failed/cancelled run, plan again instead of retrying a dead ID.
 useEffect(()=>{if((status?.state==='failed'||status?.state==='cancelled')&&nativePlan&&startedPlan.current===nativePlan){startedPlan.current=null;setNativePlan(null);setUnfinished(null);setStartOver(false);}},[status?.state,nativePlan]);
 useEffect(()=>{
  if(!native||status?.state!=='succeeded'||(!planMatches&&!reopening)||!nativePlan||startedPlan.current!==nativePlan||notifiedPlans.current.has(nativePlan.id))return;
  notifiedPlans.current.add(nativePlan.id);
  setView('studio');setRemoteUrl(nativePlan.request.remote?.url??'');setInstalledRoot(nativePlan.request.storagePath);writePref(installedKey,nativePlan.request.storagePath);forgetPref(unfinishedKey);setUnfinished(null);setStartOver(false);
  onInstalled?.(nativePlan.request.features);
 },[native,onInstalled,status,planMatches,nativePlan]);
 useEffect(()=>()=>{generation.current++;},[]);
 /** Load the choices of an unfinished install into the review; false when the folder holds none. */
 const adoptUnfinished=async(path:string)=>{
  const found=await invoke<NativeUnfinishedInstall|null>('native_install_unfinished',{storagePath:path}).catch(()=>null);
  if(!found||typeof found.request?.storagePath!=='string')return false;
  const {request}=found;
  touched.current.add('storage');touched.current.add('acceleration');
  setUnfinished(found);setStartOver(false);setStorageParent('');setStorageRenamed(false);setError('');setTechnicalError('');setNativePlan(null);
  setTakeoverOn(!!request.takeover);setTakeoverPath(request.takeover?request.storagePath:'');setFolderDraft(request.folders??{});
  setState(s=>({...transitionSetup(s,{type:'automatic'}),values:{...s.values,route:'managed',pack:'complete',storage:request.storagePath,acceleration:request.backend},features:request.features.includes('director')?['director']:[],options:request.options,comfyRef:request.comfyRef,nodepackRef:request.nodepackRef}));
  return true;
 };
 const leaveUnfinished=()=>{
  const path=unfinished?.request.storagePath??'';
  setUnfinished(null);setStartOver(false);forgetPref(unfinishedKey);setTakeoverOn(false);setTakeoverPath('');setNativePlan(null);
  setState(s=>transitionSetup(s,{type:'select',step:'storage',value:nextFolder(path)}));setStorageRenamed(true);
 };
 // Reuse one native validation/open operation across StrictMode effect replay; never reinstall on restore.
 const restoreRequest=useRef<Promise<SavedEnvironment|null>|null>(null);
 // Read-only preview, then the checked open; outdated pack pins come back as a repair offer instead of an error.
 const openSaved=async(root:string):Promise<SavedEnvironment>=>{
  const plan=await invoke<NativeInstallPlan>('native_install_plan',{request:{storagePath:root,backend:'cpu',features:[],options:{sage:false,radial:false,flash:false,ffmpeg:false},comfyRef:'master'}});
  if(plan.repair)return {repair:plan};
  if(!plan.reopenId)throw new Error('Saved environment is not a complete DEAS installation; no installation or backend was started');
  const folders=await readFolders(plan.request.storagePath);
  const status=await invoke<NativeInstallStatus>('native_install_open',{planId:plan.id,confirmed:true});
  return {plan,status,folders};
 };
 const repair=async()=>{
  const target=repairTarget;setConfirmRepair(false);
  if(!native||!target?.repair||operationLock.current||busy||running)return;
  operationLock.current=true;setBusy(true);setTechnicalError('');
  try{repairing.current=target;setStatus(await invoke<NativeInstallStatus>('native_install_repair',{planId:target.repair.id,confirmed:true}));}
  catch(e){repairing.current=null;setTechnicalError(String(e));}
  finally{operationLock.current=false;setBusy(false);}
 };
 // A successful repair leaves the environment checked natively, like a finished installation.
 useEffect(()=>{
  const target=repairing.current;
  if(!native||!target||!status||status.state==='running')return;
  repairing.current=null;
  const root=target.request.storagePath;
  if(status.state==='succeeded'){
   setSavedRepair(null);setNativePlan(null);
   void readFolders(root).then(setFolders,()=>{});
   setRemoteUrl('');setInstalledRoot(root);writePref(installedKey,root);
   onInstalled?.(target.request.features);
   return;
  }
  // The preview was consumed: offer a fresh one (or open it if the failed run already fixed the pins).
  void openSaved(root).then(result=>{
   if('repair' in result){setSavedRepair(result.repair);return;}
   setSavedRepair(null);setRemoteUrl(result.plan.request.remote?.url??'');setInstalledRoot(result.plan.request.storagePath);writePref(installedKey,result.plan.request.storagePath);setFolders(result.folders);
  },e=>setTechnicalError(String(e)));
 },[native,status]); // eslint-disable-line react-hooks/exhaustive-deps
 useEffect(()=>{
  // The splash hands off once this restore settles (or right away when nothing is remembered).
  const root=readPref(installedKey,'',isString);if(!native)return;if(!root){startupReady();const stopped=readPref(unfinishedKey,'',isString);if(stopped)void adoptUnfinished(stopped).then(found=>{if(!found)forgetPref(unfinishedKey);});return;}let alive=true;operationLock.current=true;setBusy(true);startupPhase('restore');
  restoreRequest.current??=(async()=>{
   const [found]=await filesPresent([`${root}/deas-install.json`]);if(!found){forgetPref(installedKey);return null;}
   return openSaved(root);
  })();
  restoreRequest.current.then(result=>{
   if(!alive||!result)return;
   if('repair' in result){setSavedRepair(result.repair);return;}
   touched.current.add('storage');touched.current.add('acceleration');
   setState(s=>{const next=transitionSetup(s,{type:'automatic'});return {...next,opened:s.opened,values:{...next.values,storage:result.plan.request.storagePath,acceleration:result.plan.request.backend},features:result.plan.request.features,options:result.plan.request.options,comfyRef:result.plan.request.comfyRef};});
   setRemoteUrl(result.plan.request.remote?.url??'');setInstalledRoot(result.plan.request.storagePath);setStatus(result.status);setFolders(result.folders);setView(v=>v==='backend'?'studio':v);
   if(!notifiedPlans.current.has(result.plan.id)){notifiedPlans.current.add(result.plan.id);onInstalled?.(result.plan.request.features);}
  },e=>{if(alive)setTechnicalError(String(e));}).finally(()=>{operationLock.current=false;if(alive)setBusy(false);startupReady();});
  return()=>{alive=false;};
 },[native]);
 useEffect(()=>{
  if(!native||!running) return;
  let alive=true,inflight=false;
  const poll=async()=>{
   if(inflight) return;inflight=true;
   try { const next=await invoke<NativeInstallStatus>('native_install_status');if(alive){setStatus(next);setTechnicalError('');} }
   catch(e){if(alive)setTechnicalError(String(e));}
   finally{inflight=false;}
  };
  void poll();const timer=window.setInterval(()=>void poll(),1000);
  return ()=>{alive=false;window.clearInterval(timer);};
 },[native,running]);
 const pickDirectory=async()=>{
  if(!native||running||busy||folderPickerBusy||pickerLock.current)return;
  pickerLock.current=true;setPickerBusy(true);setTechnicalError('');
  try {
   const parent=await invoke<string|null>('native_pick_directory',{title:t('setup.pickTitle')});
   if(parent!==null){setSavedRepair(null);setUnfinished(null);setStartOver(false);touched.current.add('storage');const flags=await filesPresent([`${parent}/deas-plan.json`,`${parent}/deas-install.json`]);const target=Array.isArray(flags)&&flags.some(Boolean)?parent:storageTarget(parent,'deas-environment');setStorageParent(parent);if(target){setState(s=>transitionSetup(s,{type:'select',step:'storage',value:target}));setError('');}else setError('setup.error.child');}
  }catch(e){setTechnicalError(String(e));}
  finally{pickerLock.current=false;setPickerBusy(false);}
 };
 const pickMoveTarget=async()=>{
  if(!native||running||busy||pickerLock.current)return;
  pickerLock.current=true;setPickerBusy(true);setTechnicalError('');setMoveNotice('');
  try {
   const parent=await invoke<string|null>('native_pick_directory',{title:t('setup.moveEnvironmentPick')});
   if(parent!==null){const target=storageTarget(parent,installedRoot.split(/[\\/]/).filter(Boolean).pop()||'deas-environment');if(target)setMoveTarget(target);else setError('setup.error.child');}
  }catch(e){setTechnicalError(String(e));}
  finally{pickerLock.current=false;setPickerBusy(false);}
 };
 const moveEnvironment=async()=>{
  const target=moveTarget;setMoveTarget('');
  if(!native||!target||operationLock.current||running||busy)return;
  operationLock.current=true;setBusy(true);setMoving(true);setTechnicalError('');
  try{
   const moved=await invoke<{root:string;warnings:string[]}>('native_environment_move',{target,confirmed:true});
   panelRoots.current[moved.root]=panelRoots.current[installedRoot]??installedRoot;
   setInstalledRoot(moved.root);writePref(installedKey,moved.root);moveModelOrganization(installedRoot,moved.root);
   setMoveNotice([t('setup.moveEnvironmentDone',{path:moved.root}),...moved.warnings].join(' '));
  }catch(e){setTechnicalError(String(e));}
  finally{operationLock.current=false;setBusy(false);setMoving(false);setUpdates(n=>n+1);}
 };
 const pickTakeover=async()=>{
  if(!native||running||busy||folderPickerBusy||pickerLock.current)return;
  pickerLock.current=true;setPickerBusy(true);setTechnicalError('');
  try {
   const dir=await invoke<string|null>('native_pick_directory',{title:t('setup.takeover.pickTitle')});
   if(dir!==null){const flags=await filesPresent([`${dir}/ComfyUI/main.py`,`${dir}/deas-plan.json`]);if(Array.isArray(flags)&&flags[0]&&!flags[1]){setUnfinished(null);setStartOver(false);setTakeoverPath(dir);setNativePlan(null);}else setTechnicalError(flags[1]?t('setup.takeover.managedError'):t('setup.takeover.mainpyError'));}
  }catch(e){setTechnicalError(String(e));}
  finally{pickerLock.current=false;setPickerBusy(false);}
 };
 const prepare=async()=>{
  if(!native||operationLock.current||busy||running||pickerBusy||folderPickerBusy||error||plan?.route!=='managed')return;
  operationLock.current=true;
  const version=generation.current;
  // Keep a failed/cancelled run's logs and error visible while planning the retry.
  setBusy(true);setNativePlan(null);setTechnicalError('');setStatus(s=>s?.state==='failed'||s?.state==='cancelled'?s:null);
  const {storagePath,backend,features,options,comfyRef}=plan;
  try{const result=await invoke<NativeInstallPlan>('native_install_plan',{request:{storagePath:takeoverOn&&takeoverPath?takeoverPath:storagePath,backend,features,options,comfyRef,...(takeoverOn?{takeover:true}:{}),...(plan.nodepackRef?{nodepackRef:plan.nodepackRef}:{}),...(Object.keys(folderDraft).length?{folders:folderDraft}:{}),...(plan.remote?{remote:plan.remote}:{})},...(unfinished?{unfinished:startOver?'clean':'resume'}:{})});if(version===generation.current)setNativePlan(result);}
  catch(e){if(version!==generation.current)return;if(!unfinished&&String(e).includes(unfinishedInstall)&&await adoptUnfinished(takeoverOn&&takeoverPath?takeoverPath:storagePath))return;if(version!==generation.current)return;if(!takeoverOn&&!unfinished&&String(e).includes(unfinishedInstall)){operationLock.current=false;setStorageParent('');edit({type:'select',step:'storage',value:nextFolder(storagePath)},'storage');setStorageRenamed(true);}else setTechnicalError(String(e));}
  finally{operationLock.current=false;setBusy(false);}
 };
 // Plans without a separate click; Start stays the only authorization.
 useEffect(()=>{
  if(!native||installed||running||busy||folderPickerBusy||nativePlan||technicalError||error||savedRepair||plan?.route!=='managed')return;
  const timer=window.setTimeout(()=>void prepare(),250);
  return ()=>window.clearTimeout(timer);
 });
 const start=async()=>{
  if(!native||operationLock.current||busy||running||folderPickerBusy||!nativePlan?.canExecute||nativePlan.unsupportedOptions.length||plan?.route!=='managed'||(!planMatches&&!reopening))return;
  operationLock.current=true;
  setBusy(true);setTechnicalError('');
  startedPlan.current=nativePlan;
  if(!reopening&&!nativePlan.request.remote)writePref(unfinishedKey,nativePlan.request.storagePath);
  try{const savedFolders=reopening?await readFolders(nativePlan.request.storagePath):folderDraft;const next=await invoke<NativeInstallStatus>(reopening?'native_install_open':'native_install_start',{planId:nativePlan.id,confirmed:true});setFolders(savedFolders);setStatus(next);}
  catch(e){startedPlan.current=null;setTechnicalError(String(e));}
  finally{operationLock.current=false;setBusy(false);}
 };
 useEffect(()=>{
  if(!confirmUpgrade||!native||!installed)return;
  let alive=true;setUpgradeScope(preferComfy?'comfy':'all');setPreferComfy(false);setTorchUpdate('checking');
  invoke<TorchUpdate>('native_torch_update_check').then(v=>{if(alive)setTorchUpdate(v);},e=>{if(alive)setTorchUpdate({from:[],to:null,blocked:String(e)});});
  return()=>{alive=false;};
 },[confirmUpgrade,native,installed]); // eslint-disable-line react-hooks/exhaustive-deps
 useEffect(()=>{if(!confirmUpgrade){setUpdateNotice('');setComfyLatest(false);}},[confirmUpgrade]);
 useEffect(()=>{
  if(!confirmPrevious||!native)return;
  let alive=true;setPreviousCore('checking');setPreviousError('');
  invoke<ComfyPrevious|null>('native_comfy_previous').then(v=>{if(alive)setPreviousCore(v??null);},e=>{if(alive){setPreviousCore(null);setPreviousError(String(e));}});
  return()=>{alive=false;};
 },[confirmPrevious,native]);
 const manualNotice=(tag:string)=><div className="aio-help" role="status" data-app-manual><p>{t('setup.appManualUpdate',{tag})}</p><button type="button" data-open-releases onClick={()=>void invoke('native_open_releases').catch(e=>setTechnicalError(String(e)))}>{t('setup.openReleases')}</button></div>;
 const update=async(reinstall:boolean,scope:UpdateScope='all')=>{
  // Issue #67: when nothing applies here the confirm used to close the dialog and change nothing at
  // all - a copy that does not own the environment has no environment step, and this build has no
  // newer release. Decide before closing, and name the reason where the user is looking.
  const environmentStep=reinstall||(installed&&scope!=='app');
  const applicationStep=!reinstall&&(scope==='all'||scope==='app');
  if(applicationStep&&!environmentStep&&!!available&&'app' in available&&!available.app){setUpdateNotice(t('setup.update.nothingApplies'));return;}
  setConfirmReinstall(false);setConfirmUpgrade(false);setConfirmPrevious(false);setUpdateNotice('');
  if(!native||operationLock.current||busy||running)return;
  operationLock.current=true;setBusy(true);setTechnicalError('');setUpdateBlocked(reinstall||(installed&&scope!=='app'));
  try{
   setManualAppTag('');
   if(!reinstall&&(scope==='all'||scope==='app')&&manualApp)setManualAppTag(available?.app??'');
   else if(!reinstall&&(scope==='all'||scope==='app')){const replaced=await invoke<boolean>('native_app_update',{confirmed:true}).catch(e=>{if(available?.app)setManualAppTag(available.app);throw e;});if(replaced){setAppReplaced(true);setAvailable(old=>old?{...old,app:null}:old);}}
   if(reinstall||(installed&&scope!=='app')){const next=await invoke<NativeInstallStatus>('native_install_update',{reinstall,confirmed:true,...(scope==='torch'||scope==='previous'?{scope}:!reinstall?{...(nodepackChange?{nodepackRef:nodepackChange}:{}),...(comfyLatest&&info?.comfyPin?{comfyLatest:true}:{})}:{})});updating.current=true;setStatus(next);if(scope==='all'&&!reinstall){void invoke<NativeDocsUpdate>('native_update_docs').then(r=>setDocsNotice(t('setup.updateDocsDone',{files:r.files,commit:r.commit})),e=>setDocsNotice(String(e)));}}
  }
  catch(e){setTechnicalError(String(e));}
  finally{operationLock.current=false;setBusy(false);}
 };
 const updateDocs=async()=>{
  setDocsBusy(true);setDocsNotice('');
  try{
   const r=await invoke<NativeDocsUpdate>('native_update_docs');
   setDocsNotice(t('setup.updateDocsDone',{files:r.files,commit:r.commit}));
  }catch(e){setDocsNotice(String(e));}
  finally{setDocsBusy(false);setConfirmDocs(false);}
 };
 useEffect(()=>{if(updating.current&&status&&status.state!=='running'){updating.current=false;setUpdateBlocked(status.state!=='succeeded');setUpdates(n=>n+1);}},[status,appReplaced]);
 useEffect(()=>{
  if(!appReplaced||busy||running||updateBlocked||(restartPrompt&&restartChoice!=='now'))return;
  let active=true,inflight=false,requested=false;
  const restart=async()=>{
   if(inflight||requested||!window.dispatchEvent(new Event('deas:before-update-restart',{cancelable:true})))return;
   inflight=true;
   try{
    const current=await invoke<NativeBackendStatus>('native_backend_status');
    writePref('backend.resumeAfterUpdate',current.state==='running'||current.state==='starting'?'running':'stopped');
    requested=await invoke<boolean>('native_app_restart');
    if(!requested)forgetPref('backend.resumeAfterUpdate');
   }
   catch(e){if(active){forgetPref('backend.resumeAfterUpdate');setTechnicalError(String(e));requested=true;}}
   finally{inflight=false;}
  };
  void restart();const timer=window.setInterval(()=>void restart(),1000);
  return()=>{active=false;window.clearInterval(timer);};
 },[appReplaced,busy,running,updateBlocked,restartPrompt,restartChoice]);
 const cancel=async()=>{
  if(!native||!running||busy)return;setBusy(true);
  try{await invoke('native_install_cancel');setStatus(await invoke<NativeInstallStatus>('native_install_status'));}
  catch(e){setTechnicalError(String(e));}finally{setBusy(false);}
 };
 return <section className={`aio-setup${beginner?' is-beginner':''}${view==='comfy'?' is-comfy':''}${inBackend?' is-backend':''}`} aria-label={t('setup.region')} data-workspace-view={view}>
  <div className="aio-topbar">{beginner?<div className="aio-tabs" role="tablist" aria-label={t('beginner.navigation')}>{(['generate','models','collection','wizards'] as const).map(id=><button type="button" role="tab" key={id} className="aio-tab" disabled={folderPickerBusy} data-beginner-tab={id} aria-selected={view==='studio'&&beginnerPage===id} onClick={()=>{onStudioTab?.('generate');onBeginnerPage?.(id);setView('studio');}}>{t(`beginner.${id}`)}</button>)}</div>:<><div className="aio-tabs" role="tablist" aria-label={t('setup.decisions')}>
   <button type="button" role="tab" data-node="studio" className="aio-tab" disabled={folderPickerBusy} data-studio-tab="generate" aria-selected={view==='studio'&&studioTab==='generate'} onClick={()=>{onStudioTab?.('generate');setView('studio');}}>{t('setup.tab.studio')}</button>
   <button type="button" role="tab" data-node="optional-downloads" className="aio-tab" disabled={folderPickerBusy} aria-selected={view==='downloads'} onClick={()=>setView('downloads')}>{t('downloads.title')}{downloadActivity?.state==='running'&&<span data-download-progress aria-hidden="true"> · {downloadProgress??0}%</span>}{downloadActivity?.state!=='running'&&downloadQueuePending.length>0&&<span data-download-queued aria-hidden="true"> · {downloadQueuePending.length}</span>}</button>
   <button type="button" role="tab" data-studio-tab="forge" className="aio-tab" disabled={folderPickerBusy} aria-selected={view==='studio'&&studioTab==='forge'} onClick={()=>{onStudioTab?.('forge');setView('studio');window.dispatchEvent(new Event('deas:forge-open'));}}>{t('studio.tab.forge')}</button>
   <button type="button" role="tab" data-studio-tab="chat" className="aio-tab" disabled={folderPickerBusy} aria-selected={view==='studio'&&studioTab==='chat'} onClick={()=>{onStudioTab?.('chat');setView('studio');window.dispatchEvent(new Event('deas:forge-open'));}}>{t('studio.tab.chat')}</button>
   <button type="button" role="tab" data-studio-tab="analysis" className="aio-tab" disabled={folderPickerBusy} aria-selected={view==='studio'&&studioTab==='analysis'} onClick={()=>{onStudioTab?.('analysis');setView('studio');}}>{t('studio.tab.analysis')}</button>
   <button type="button" role="tab" data-studio-tab="wizards" className="aio-tab" title={t('wizards.tabTitle')} disabled={folderPickerBusy} aria-selected={view==='studio'&&studioTab==='wizards'} onClick={()=>{onStudioTab?.('wizards');setView('studio');}}>{t('wizards.title')}</button>
   <button type="button" role="tab" data-studio-tab="tve" className="aio-tab" title={t('studio.tve.title')} disabled={folderPickerBusy} aria-selected={view==='studio'&&studioTab==='tve'} onClick={()=>{onStudioTab?.('tve');setView('studio');}}>{t('studio.tab.tve')}</button>
   {!webHost&&<button type="button" role="tab" data-node="comfy" className="aio-tab" disabled={folderPickerBusy} aria-selected={view==='comfy'} onClick={()=>setView('comfy')}>{t('setup.tab.comfy')}</button>}
  </div><div className="aio-tabs aio-utility-tabs" role="tablist" aria-label={t('studio.tab.utilities')}>
   <button type="button" role="tab" data-studio-tab="monitor" className="aio-tab" title={t('monitoring.title')} disabled={folderPickerBusy} aria-selected={view==='studio'&&studioTab==='monitor'} onClick={()=>{onStudioTab?.('monitor');setView('studio');}}>{t('monitoring.tab')}</button>
   <button type="button" role="tab" data-studio-tab="map" className="aio-tab" disabled={folderPickerBusy} aria-selected={view==='studio'&&studioTab==='map'} onClick={()=>{onStudioTab?.('map');setView('studio');}}>{t('studio.tab.map')}</button>
   <button type="button" role="tab" data-node="settings" className="aio-tab" disabled={folderPickerBusy} aria-selected={inBackend} onClick={()=>setView('backend')}>{t('settings.button')}</button>
   <button type="button" role="tab" data-node="logs" className="aio-tab" disabled={folderPickerBusy} aria-selected={view==='logs'} onClick={()=>setView('logs')}>{t('logs.title')}</button>
  </div></>}

{beginner&&<div className="aio-tabs beginner-backend-tabs" role="tablist" aria-label={t('settings.button')}><button type="button" role="tab" data-node="settings" className="aio-tab beginner-backend" disabled={folderPickerBusy} aria-selected={inBackend} onClick={()=>setView('backend')}>{t('settings.button')}</button></div>}
<QuickSettings root={installedRoot||undefined} experience={experience} onExperience={onExperience} experienceLocked={experienceLocked}/><GlobalSearch onNavigate={searchNavigate}/><RepoLinks canStar={verified.includes('github')}/></div>
  {inBackend&&<div className="backend-overview" aria-label={t('setup.overview')}>
   <span data-backend-installed className={installed?'is-set':undefined}>{installed&&<span aria-hidden="true">✓ </span>}{t('setup.backendLifecycle.title')} · <span>{t(installed?'setup.tab.installed':repairTarget?'setup.overview.repair':'setup.overview.missing')}</span>{(backendStatus?.state==='starting'||backendStatus?.state==='running')&&<small data-backend-state> · {t(backendStatus.state==='running'?'setup.backendStarted':'setup.backendStarting')}</small>}</span>
   {authProviders.filter(p=>configured.includes(p.id)).map(p=><span key={p.id} className="is-set" title={t('downloads.auth.set')} data-provider-configured={p.id}><span aria-hidden="true">✓ </span>{p.label} · {t('downloads.auth.set')}</span>)}
  </div>}
  {view!=='comfy'&&detectionError&&<p className="aio-error" role="alert">{t('setup.detectionError')}: {detectionError}</p>}
  {experience==='unset'&&onExperience&&<ExperienceWelcome onChoose={onExperience}/>}
  <div className={`aio-decision-area${side?'':' is-single'}`}>
  <div className="aio-left">
  {comfyVisited.current&&<div className="comfy-view" hidden={view!=='comfy'}>{comfyDropError&&<p role="alert">{t('setup.comfy.dropError')}</p>}{(!comfyEndpoint||!comfyLoaded)&&<div className="comfy-loading" role="status"><span className="aio-spinner" aria-hidden="true"/>{t(comfyEndpoint?'setup.comfy.loading':'setup.comfy.waiting')}</div>}{comfyEndpoint&&<iframe ref={comfyFrame} title={t('setup.comfy.title')} src={comfyEndpoint} onLoad={()=>setComfyLoaded(true)} sandbox="allow-scripts allow-same-origin allow-forms allow-downloads allow-modals allow-popups allow-popups-to-escape-sandbox" allow="clipboard-read; clipboard-write; fullscreen"/>}</div>}
  {status&&(status.state!=='succeeded'||status.error)&&view!=='comfy'&&(running||inBackend)&&<section className="aio-detail aio-status" aria-label={t('setup.installStatus')}><h3>{t('setup.installStatus')}</h3><p role="status">{running&&<span className="aio-spinner" aria-hidden="true"/>}{t(`setup.execution.${status.state}`)}{status.stepId&&` · ${status.stepId}`}</p>{status.logs.length>0&&<p className="aio-help aio-last-log">{status.logs[status.logs.length-1]}</p>}{status.error&&<p role="alert">{t('setup.technicalError')}: {status.error}</p>}{running&&<button disabled={busy} onClick={()=>void cancel()}>{t('setup.cancel')}</button>}</section>}
  {/* Once opened, the Studio stays mounted (hidden) so its panels keep their state across tab switches. */}
  {studioVisited.current&&<div className="aio-studio-host" hidden={view!=='studio'}><OpenComfyWorkflow.Provider value={comfyEndpoint?openWorkflow:null}>{studio}</OpenComfyWorkflow.Provider></div>}
  {inBackend&&installedRoot&&<section className="aio-detail" aria-label={t('setup.environmentFolder')}><h3>{t('setup.environmentFolder')}</h3><p style={{overflowWrap:'anywhere'}}><code>{installedRoot}</code></p>{!webHost&&<button type="button" disabled={!native||running||busy} onClick={()=>{setTechnicalError('');void invoke('native_media_reveal',{path:installedRoot}).catch(e=>setTechnicalError(String(e)));}}>{t('setup.openEnvironmentFolder')}</button>} {!remoteUrl&&<button type="button" disabled={!native||running||busy||pickerBusy} title={t('setup.moveEnvironmentHelp')} onClick={()=>void pickMoveTarget()}>{t('setup.moveEnvironment')}</button>}{moving&&<p role="status"><span className="aio-spinner" aria-hidden="true"/>{t('setup.moveEnvironmentBusy')}</p>}{moveNotice&&<p role="status">{moveNotice}</p>}</section>}
  {inBackend&&installedRoot&&!remoteUrl&&info&&<EnvironmentParts info={info} disabled={!native||running||busy} onNodepack={()=>{setConfirmUpgrade(true);setPreferComfy(true);}} onInstall={tool=>void installTool(tool)} onUpdate={()=>{setConfirmUpgrade(true);setPreferComfy(true);}}/>}
  {inBackend&&review&&defaults&&!status&&<div className="aio-help aio-detection" role="status"><p>{t(defaults.backend==='nvidia'?'setup.detectedNvidia':defaults.backend==='amd'?'setup.detectedAmd':'setup.cpuRecommendation')}</p><p>{t('setup.autoFindings')}</p>{typeof defaults.hardware?.name==='string'&&<p>{String(defaults.hardware.name)}</p>}{defaults.warnings.length>0&&<ul>{defaults.warnings.map((w,i)=><li key={i}>{w}</li>)}</ul>}</div>}
  {view==='logs'&&<LogsPanel/>}
  {inBackend&&<LanguageSetting/>}
  {inBackend&&!webHost&&<WindowSetting/>}
  {inBackend&&!installed&&repairTarget?.repair&&<section className="aio-detail aio-repair" aria-labelledby="env-repair-title" data-env-repair><h3 id="env-repair-title">{t('setup.repair.title')}</h3>{repairTarget.interrupted?<InterruptedText value={repairTarget.interrupted}/>:<p>{t('setup.repair.help')}</p>}<p className="aio-help" style={{overflowWrap:'anywhere'}}><code>{repairTarget.request.storagePath}</code></p><details><summary>{t('setup.repair.details')}</summary><p className="aio-help">{repairTarget.repair.reason}</p></details><button type="button" className="aio-confirm-button" data-env-repair-start title={t('setup.repair.actionHint')} disabled={!native||running||busy} onClick={()=>setConfirmRepair(true)}>{t('setup.repair.action')}</button></section>}
  {inBackend&&!installed&&<button type="button" data-upgrade disabled={!native||running||busy} onClick={()=>setConfirmUpgrade(true)}>{t('setup.upgrade')}</button>}
  {appReplaced&&<p role="status">{t(restartPrompt&&restartChoice!=='now'?(restartChoice==='later'?'setup.updateInstalledLater':'setup.updateInstalledPending'):'setup.updateRestart')}</p>}
  {appReplaced&&restartPrompt&&!restartChoice&&!busy&&!running&&!updateBlocked&&<div className="download-dialog" role="alertdialog" aria-modal="true" aria-labelledby="restart-title" onKeyDown={e=>{if(e.key==='Escape')setRestartChoice('later');}}><div className="download-dialog-card"><h3 id="restart-title">{t('setup.restartTitle')}</h3><p>{t('setup.restartText')}</p><div className="aio-actions"><button type="button" autoFocus onClick={()=>setRestartChoice('later')}>{t('setup.restartLater')}</button><button type="button" data-restart-now onClick={()=>setRestartChoice('now')}>{t('setup.restartNow')}</button></div></div></div>}
  {manualAppTag&&!confirmUpgrade&&manualNotice(manualAppTag)}
  {inBackend&&<>{!installed&&<section className="aio-detail"><button type="button" className="download-switch backend-autostart" role="switch" aria-label={t('setup.backendAutostart')} aria-checked={autoStart} onClick={()=>{setResumeAfterUpdate('');setAutoStart(v=>!v);}}><span>{t('setup.backendAutostart')}</span><span className="download-switch-knob" aria-hidden="true"/><span>{t(autoStart?'setup.autostartOn':'setup.autostartOff')}</span></button></section>}{installedRoot&&<FoldersPanel paired={!!remoteUrl} root={installedRoot} disabled={running||busy||folderPickerBusy} onChange={setFolders} onRestart={()=>setRestartSignal(n=>n+1)}/>}</>}
  <div hidden={!inBackend}><BackendPanels llmSetupRequest={llmSetupRequest} panelRequest={searchPanel} root={installedRoot} modelsDir={folders.models} onRestart={()=>setRestartSignal(n=>n+1)} onAuthChange={()=>{setConfigured([]);setVerified([]);setAuthRevision(n=>n+1);}}/></div>
  {libraryVisited.current&&<DownloadWorkspace view={view==='downloads'?'downloads':null} media={installedRoot?{input:folders.input??`${installedRoot}/ComfyUI/input`,output:folders.output??`${installedRoot}/ComfyUI/output`}:{}} authRevision={authRevision} installTarget={installedRoot||(plan?.route==='managed'?plan.storagePath:undefined)} modelsDir={installed?folders.models:folderDraft.models} onStatus={setDownloadActivity} searchRequest={librarySearch}/>}
  {view!=='comfy'&&<>{error&&<p className="aio-error" role="alert">{t(error)}</p>}{technicalError&&!planError&&<p className="aio-error" role="alert">{t('setup.technicalError')}: {technicalError}</p>}</>}
  </div>
  {/* Kept mounted (hidden) after success so backend polling and the Studio handoff continue on other tabs. */}
  {(side||installed)&&<aside className="aio-right" hidden={!side}>
  {inBackend&&review&&<section className="aio-detail aio-auto-review" aria-label={t('setup.autoReview')}><h3>{t('setup.autoReview')}</h3><p className="aio-help">{t(reopening?'setup.reuseHelp':native?'setup.autoHelp':'setup.autoBrowser')}</p>
   {unfinished&&!running&&<div className="aio-unfinished" role="group" aria-labelledby="unfinished-title" data-unfinished-install><h4 id="unfinished-title">{t('setup.unfinished.title')}</h4>
    <InterruptedText value={unfinished}/>
    <p className="aio-help">{t(startOver?'setup.unfinished.cleanHelp':'setup.unfinished.resumeHelp')}</p>
    <label><input type="checkbox" data-unfinished-clean disabled={busy} checked={startOver} onChange={e=>setStartOver(e.target.checked)}/>{t('setup.unfinished.clean')}</label>
    <button type="button" className="action-button" data-unfinished-other disabled={busy} onClick={leaveUnfinished}>{t('setup.unfinished.other')}</button>
   </div>}
   <fieldset className="aio-auto-fields" disabled={running||busy||pickerBusy||folderPickerBusy}>
    {!takeoverOn&&<><label htmlFor="auto-storage">{t('setup.storageDirectory')}</label><input id="auto-storage" value={state.values.storage??''} onChange={e=>{setSavedRepair(null);setUnfinished(null);setStartOver(false);setStorageParent('');setError('');setStorageRenamed(false);edit({type:'select',step:'storage',value:e.target.value},'storage');}}/>{storageRenamed&&<p className="aio-help" role="status">{t('setup.storageRenamed')}</p>}</>}
    <div className="aio-row">
     <button type="button" data-setup-action="pick" disabled={!native||takeoverOn} onClick={()=>void pickDirectory()}>{t('setup.pickParent')}</button>
     {!reopening&&<button type="button" className="action-button" aria-pressed={takeoverOn} title={t('setup.takeover.help')} onClick={()=>{setTakeoverOn(v=>!v);setUnfinished(null);setStartOver(false);setNativePlan(null);setTechnicalError('');setTakeoverPath('');}}>{t('setup.takeover.label')}</button>}
    </div>
    {storageParent&&!takeoverOn&&<p className="aio-help">{t('setup.selectedParent')}: <code>{storageParent}</code></p>}
    {takeoverOn&&<><p className="aio-help">{t('setup.takeover.warning')}</p><label htmlFor="auto-takeover">{t('setup.takeover.directory')}</label><div className="aio-row"><input id="auto-takeover" value={takeoverPath} spellCheck={false} onChange={e=>{setTakeoverPath(e.target.value);setUnfinished(null);setStartOver(false);setNativePlan(null);setTechnicalError('');}}/><button type="button" disabled={!native} onClick={()=>void pickTakeover()}>{t('setup.takeover.pick')}</button></div><p className="aio-help">{t('setup.takeover.help')}</p></>}
    {/* Split deployment (PLAN B-17a): where generation runs. Remote skips the local ComfyUI install. A server
        never contacts machines named in the browser, so it always generates itself. */}
    {!webHost&&<fieldset className="aio-row" data-setup-placement disabled={running||busy}>
     <legend>{t('setup.placement.question')}</legend>
     <label><input type="radio" name="setup-placement" checked={state.values.placement!=='remote'} onChange={()=>edit({type:'select',step:'placement',value:'local'},'placement')}/>{t('setup.placement.local')}</label>
     <label><input type="radio" name="setup-placement" checked={state.values.placement==='remote'} onChange={()=>edit({type:'select',step:'placement',value:'remote'},'placement')}/>{t('setup.placement.remote')}</label>
     {state.values.placement==='remote'&&<>
      <label htmlFor="auto-remote-url">{t('setup.placement.url')}</label><input id="auto-remote-url" type="url" value={state.remote?.url??''} spellCheck={false} onChange={e=>edit({type:'remote',url:e.target.value,token:state.remote?.token},'placement')}/>
      <label htmlFor="auto-remote-token">{t('setup.placement.token')}</label><input id="auto-remote-token" type="text" autoComplete="off" spellCheck={false} value={state.remote?.token??''} onChange={e=>edit({type:'remote',url:state.remote?.url??'',token:e.target.value},'placement')}/>
      <button type="button" data-setup-action="find-compute" disabled={running||busy||search==='searching'} onClick={()=>{setSearch('searching');void discoverCompute().then(d=>{setSearch(d?'found':'none');if(d)edit({type:'remote',url:d.url,token:state.remote?.token},'placement');},()=>setSearch('none'));}}>{t('setup.placement.find')}</button>
      {search&&<p className="aio-help" role="status" data-compute-search={search}>{t(`setup.placement.${search}`)}</p>}
      <p className="aio-help">{t('setup.placement.help')}</p>
     </>}
    </fieldset>}
    {!reopening&&!choosesRemote&&<><details><summary>{t('settings.optional')}</summary><p className="field-help">{t('settings.draftHelp')}</p><FolderFields folders={folderDraft} onChange={setFolderDraft} disabled={running||busy||pickerBusy||folderPickerBusy} onBusyChange={setFolderPickerBusy}/></details>
    <label title={t('setup.capabilityHelp')}><input type="checkbox" checked={state.features.includes('director')} onChange={()=>edit({type:'feature',id:'director'},'features')}/>{t('setup.feature.director.label')}</label><span className="aio-fact-sub">{t('setup.feature.director.short')}</span></>}
   </fieldset>
   {nativePlan&&!nativePlan.repair&&<div className="aio-start">
    {!nativePlan.request.remote&&<dl className="aio-facts">
     <div><dt>{t('setup.request.backend')}</dt><dd>{t(`setup.backend.${nativePlan.request.backend}.label`)}{typeof nativePlan.hardware?.name==='string'&&<span className="aio-fact-sub">{nativePlan.hardware.name}</span>}</dd></div>
     <div><dt>{t('setup.summary.selected')}</dt><dd>{nativePlan.request.features.includes('director')?t('setup.summary.director'):t('setup.summary.core')}</dd></div>
     {Array.isArray(nativePlan.torch?.packages)&&<div><dt>{t('setup.profile.packages')}</dt><dd>{String(nativePlan.torch.packages[0]).replace('==',' ')}{typeof nativePlan.torch.cuda==='string'&&<span className="aio-fact-sub">{t('setup.profile.cuda')} {nativePlan.torch.cuda}</span>}</dd></div>}
     {!reopening&&nativePlan.space&&<div data-install-space><dt>{t('setup.space.title')}</dt><dd>{t('setup.space.needed',{needed:gigabytes(nativePlan.space.needed)})}<span className="aio-fact-sub">{t('setup.space.free',{free:gigabytes(nativePlan.space.free)})}</span></dd></div>}
    </dl>}
    {!reopening&&<SpaceNote space={nativePlan.space}/>}
    <ol className="aio-chain" aria-label={t('setup.nativeSteps')}>{nativePlan.steps.map(s=><li key={s.id}><span title={s.detail}>{t(`installer.chain.${s.id}`)}</span></li>)}</ol>
    {nativePlan.warnings.length>0&&<details className="aio-notes"><summary>{t('setup.notes',{count:nativePlan.warnings.length})}</summary><ul className="aio-help">{nativePlan.warnings.map((w,i)=><li key={i}>{w}</li>)}</ul></details>}
    {nativePlan.unsupportedOptions.length>0&&<><h4>{t('setup.unsupported')}</h4><ul>{nativePlan.unsupportedOptions.map(o=><li key={o}>{o}</li>)}</ul></>}
    {nativePlan.unsupportedOptions.some(o=>o.startsWith('git:'))&&<p className="aio-help" data-git-missing>{t('setup.gitMissing',{command:/`([^`]+)`/.exec(nativePlan.unsupportedOptions.find(o=>o.startsWith('git:'))!)?.[1]??'git'})}</p>}
    {!nativePlan.canExecute&&(nativePlan.unsupportedOptions.length>0||!nativePlan.space)&&<p role="alert">{t('setup.blocked')}</p>}
    {!nativePlan.canExecute&&<button type="button" className="action-button" data-setup-action="check-again" disabled={running||busy} onClick={()=>setNativePlan(null)}>{t('setup.checkAgain')}</button>}
    <button className="aio-confirm-button" title={nativePlan.request.remote?undefined:t(reopening?'setup.reuseHelp':'setup.autoConsent')} disabled={(!planMatches&&!reopening)||running||busy||folderPickerBusy||!nativePlan.canExecute||nativePlan.unsupportedOptions.length>0} onClick={()=>{if(takeoverOn&&takeoverPath&&!unfinished&&planMatches&&nativePlan.canExecute)setConfirmTakeover(true);else void start();}}>{t(reopening?'setup.useExisting':nativePlan.request.remote?'setup.remote.pair':unfinished?(startOver?'setup.unfinished.startClean':'setup.unfinished.start'):takeoverOn&&takeoverPath?'setup.takeover.start':'setup.autoStart')}</button>
   </div>}
   {planError&&<p className="aio-error" role="alert">{t('setup.technicalError')}: {technicalError}</p>}
   <fieldset className="aio-auto-fields" disabled={running||busy||pickerBusy||folderPickerBusy}>
    {!reopening&&!choosesRemote&&<details className="aio-advanced"><summary>{t('setup.advanced')}</summary>
     <label htmlFor="auto-backend">{t('setup.request.backend')}</label><select id="auto-backend" value={state.values.acceleration??''} onChange={e=>edit({type:'select',step:'acceleration',value:e.target.value},'acceleration')}><option value="">{t('setup.manualBackend')}</option>{['cpu','nvidia','amd','intel'].map(id=><option key={id} value={id}>{t(`setup.backend.${id}.label`)}</option>)}</select>
     {(Object.keys(state.options) as (keyof InstallOptions)[]).map(id=><label key={id}><input type="checkbox" checked={state.options[id]} onChange={e=>edit({type:'option',id,enabled:e.target.checked},'options')}/>{t(`setup.option.${id}`)}</label>)}
     <p className="aio-help">{t('setup.optionsHelp')}</p>
     <label htmlFor="auto-ref">{t('setup.comfyRef')}</label><input id="auto-ref" value={state.comfyRef} maxLength={120} onChange={e=>edit({type:'ref',value:e.target.value},'ref')}/>
     <label htmlFor="auto-nodepack">{t('setup.nodepackRef')}</label><input id="auto-nodepack" value={state.nodepackRef??defaultNodepackRef} maxLength={120} spellCheck={false} disabled={!state.features.includes('director')} onChange={e=>edit({type:'nodepack',value:e.target.value},'ref')}/><p className="aio-help">{t('setup.nodepackRefHelp')}</p>
     <label htmlFor="existing-url">{t('setup.step.backend.label')}</label><input id="existing-url" type="url" value={existingUrl} spellCheck={false} onChange={e=>{setExistingUrl(e.target.value);setError('');}}/><p className="aio-help">{t('setup.backendHelp')}</p>
     <button type="button" disabled={!existingUrl.trim()} onClick={()=>{if(validateBackend(existingUrl.trim()))connect(existingUrl.trim());else setError('setup.error.backend');}}>{t('setup.inspect')}</button>
    </details>}
   </fieldset>{busy&&<p className="aio-help" role="status">{t('setup.busy')}</p>}
  </section>}
  {installed&&remoteUrl&&<RemoteBackendPanel key={remoteUrl} url={remoteUrl} onConnect={onConnectExisting} onStatusChange={setBackendStatus}/>}
  {installed&&!remoteUrl&&<OwnedBackendPanel key={`${panelRoots.current[installedRoot]??(installedRoot||startedPlan.current?.request.storagePath)}`} installSucceeded autoStart={resumeAfterUpdate?resumeAfterUpdate==='running':autoStart} refreshSignal={updates} onConnectExisting={onConnectExisting} onStatusChange={setBackendStatus} locked={running||busy} restartSignal={restartSignal} appVersion={appVersion} actions={<>
   <button type="button" data-upgrade title={t('setup.upgradeHint')} disabled={running||busy} onClick={()=>setConfirmUpgrade(true)}>{t('setup.upgrade')}</button>
   <button type="button" className="aio-danger" data-setup-action="reinstall" disabled={running||busy} onClick={()=>setConfirmReinstall(true)}>{t('setup.reinstall')}</button>
   <button type="button" data-setup-action="update-docs" disabled={running||busy} onClick={()=>setConfirmDocs(true)}>{t('setup.updateDocs')}</button>
   <button type="button" data-setup-action="comfy-previous" disabled={running||busy} onClick={()=>setConfirmPrevious(true)}>{t('setup.previous')}</button>
  </>}><button type="button" className="download-switch backend-autostart" role="switch" aria-label={t('setup.backendAutostart')} aria-checked={autoStart} onClick={()=>{setResumeAfterUpdate('');setAutoStart(v=>!v);}}><span>{t('setup.backendAutostart')}</span><span className="download-switch-knob" aria-hidden="true"/><span>{t(autoStart?'setup.autostartOn':'setup.autostartOff')}</span></button></OwnedBackendPanel>}
  {docsNotice&&<p role="status" data-docs-notice className="aio-help">{docsNotice}</p>}
  {confirmDocs&&<div className="download-dialog" role="alertdialog" aria-modal="true" aria-labelledby="docs-title" onKeyDown={e=>{if(e.key==='Escape')setConfirmDocs(false);}}><div className="download-dialog-card"><h3 id="docs-title">{t('setup.updateDocsTitle')}</h3><p>{t('setup.updateDocsText')}</p><div className="aio-actions"><button type="button" autoFocus onClick={()=>setConfirmDocs(false)}>{t('setup.reinstallCancel')}</button><button disabled={docsBusy} onClick={()=>void updateDocs()}>{t('setup.updateDocsConfirm')}</button></div></div></div>}
  {confirmPrevious&&<div className="download-dialog" role="alertdialog" aria-modal="true" aria-labelledby="previous-title" onKeyDown={e=>{if(e.key==='Escape')setConfirmPrevious(false);}}><div className="download-dialog-card"><h3 id="previous-title">{t('setup.previousTitle')}</h3>
   {previousCore==='checking'?<p role="status">{t('setup.previousChecking')}</p>:previousCore?<><dl className="aio-previous" data-comfy-previous><dt>{t('setup.previousNow')}</dt><dd>{coreName(previousCore.from)}</dd><dt>{t('setup.previousThen')}</dt><dd>{coreName(previousCore.to)}</dd></dl><p>{t('setup.previousText')}</p></>:<p role="status">{previousError||t('setup.previousNone')}</p>}
   <div className="aio-actions"><button type="button" autoFocus onClick={()=>setConfirmPrevious(false)}>{t('setup.reinstallCancel')}</button><button type="button" disabled={!native||running||busy||!previousCore||previousCore==='checking'} onClick={()=>void update(false,'previous')}>{t('setup.previousConfirm')}</button></div></div></div>}
  {confirmReinstall&&<div className="download-dialog" role="alertdialog" aria-modal="true" aria-labelledby="reinstall-title"><div className="download-dialog-card"><h3 id="reinstall-title">{t('setup.reinstallTitle')}</h3><p>{t('setup.reinstallWarning')}</p><SpaceNote space={info?.space?.reinstall} always/><div className="aio-actions"><button type="button" autoFocus onClick={()=>setConfirmReinstall(false)}>{t('setup.reinstallCancel')}</button><button type="button" className="aio-danger" disabled={info?.space?.reinstall.level==='short'} onClick={()=>void update(true)}>{t('setup.reinstallConfirm')}</button></div></div></div>}
  {moveTarget&&<div className="download-dialog" role="alertdialog" aria-modal="true" aria-labelledby="move-env-title"><div className="download-dialog-card"><h3 id="move-env-title">{t('setup.moveEnvironmentTitle')}</h3><p>{t('setup.moveEnvironmentWarning')}</p><p><code>{moveTarget}</code></p><div className="aio-actions"><button type="button" autoFocus onClick={()=>setMoveTarget('')}>{t('setup.takeover.cancel')}</button><button type="button" onClick={()=>void moveEnvironment()}>{t('setup.moveEnvironmentConfirm')}</button></div></div></div>}
  {confirmTakeover&&<div className="download-dialog" role="alertdialog" aria-modal="true" aria-labelledby="takeover-title"><div className="download-dialog-card"><h3 id="takeover-title">{t('setup.takeover.title')}</h3><p>{t('setup.takeover.warning')}</p><p><code>{takeoverPath}</code></p><div className="aio-actions"><button type="button" autoFocus onClick={()=>setConfirmTakeover(false)}>{t('setup.takeover.cancel')}</button><button type="button" className="aio-danger" onClick={()=>{setConfirmTakeover(false);void start();}}>{t('setup.takeover.confirm')}</button></div></div></div>}
  </aside>}
  </div>
  {confirmRepair&&repairTarget?.repair&&<div className="download-dialog" role="alertdialog" aria-modal="true" aria-labelledby="repair-confirm-title" onKeyDown={e=>{if(e.key==='Escape')setConfirmRepair(false);}}><div className="download-dialog-card"><h3 id="repair-confirm-title">{t('setup.repair.confirmTitle')}</h3><p>{t('setup.repair.confirmText')}</p><p><code>{repairTarget.request.storagePath}</code></p><div className="aio-actions"><button type="button" autoFocus onClick={()=>setConfirmRepair(false)}>{t('setup.reinstallCancel')}</button><button type="button" data-env-repair-confirm onClick={()=>void repair()}>{t('setup.repair.confirm')}</button></div></div></div>}
  {confirmUpgrade&&<div className="download-dialog" role="alertdialog" aria-modal="true" aria-labelledby="upgrade-title" onKeyDown={e=>{if(e.key==='Escape')setConfirmUpgrade(false);}}><div className="download-dialog-card"><h3 id="upgrade-title">{t('setup.updateTitle')}</h3>
   {manualApp&&available?.app&&manualNotice(available.app)}
   {updateNotice&&<p className="aio-help" role="status" data-update-notice>{updateNotice}</p>}
   {!installed?<p>{t(manualApp?'setup.update.appManualHint':'setup.updateAppWarning')}</p>:<fieldset className="aio-update-scopes"><legend>{t('setup.update.choose')}</legend>
    {updateScopes.map(scope=>{const torch=scope==='torch'?torchUpdate:null;const blocked=(scope==='app'&&manualApp)||(scope==='torch'&&(torch==='checking'||!torch?.to||!!torch.blocked));
     const hint=scope!=='torch'?t(`setup.update.${scope}${manualApp&&scope!=='comfy'?'Manual':''}Hint`):torch==='checking'||!torch?t('setup.update.torchChecking'):torch.blocked?torch.blocked:torch.to?`${torch.from.join(', ')} → ${torch.to.join(', ')}. ${t('setup.update.torchHint')}`:t('setup.update.torchCurrent',{from:torch.from.join(', ')});
     return <label key={scope} className="aio-update-scope"><input type="radio" name="update-scope" value={scope} checked={upgradeScope===scope} disabled={blocked} onChange={()=>setUpgradeScope(scope)}/><span><strong>{t(`setup.update.${scope}`)}</strong><small>{hint}</small></span></label>;})}
   </fieldset>}
   {installed&&info?.comfyPin&&(upgradeScope==='all'||upgradeScope==='comfy')&&<div className="aio-auto-fields" data-comfy-pin><p className="aio-help"><strong>{t('setup.comfyPin',{version:info.comfyPin})}</strong> {t('setup.comfyPinHelp')}</p><label><input type="checkbox" data-comfy-latest checked={comfyLatest} onChange={e=>setComfyLatest(e.target.checked)}/>{t('setup.comfyLatest')}</label></div>}
   {installed&&info?.nodepack&&(upgradeScope==='all'||upgradeScope==='comfy')&&<div className="aio-auto-fields"><label htmlFor="update-nodepack">{t('setup.nodepackRef')}</label><input id="update-nodepack" value={nodepackDraft??info.nodepack.reference} maxLength={120} spellCheck={false} onChange={e=>setNodepackDraft(e.target.value)}/><p className="aio-help">{t('setup.nodepackRefHelp')}</p></div>}
   {installed&&<SpaceNote space={updateSpace(upgradeScope)} always/>}
   <div className="aio-actions"><button type="button" autoFocus onClick={()=>setConfirmUpgrade(false)}>{t('setup.reinstallCancel')}</button><button type="button" disabled={!native||running||busy||(installed&&updateSpace(upgradeScope)?.level==='short')||!validNodepackRef(nodepackDraft??'')||(upgradeScope==='torch'&&(torchUpdate==='checking'||!torchUpdate?.to||!!torchUpdate.blocked))} onClick={()=>void update(false,installed?upgradeScope:'all')}>{t('setup.updateConfirm')}</button></div></div></div>}
  <footer className="footer">
   {(backendStatus?.state==='starting'||(backendStartedNotice&&backendStatus?.state==='running'))&&<span data-backend-notice role="status" className={`footer-backend${backendStatus.state==='running'?' is-ready':''}`}>
    {backendStatus.state==='starting'?t('setup.footer.starting'):<><span aria-hidden="true">✓ </span><span>{t('setup.footer.started')}</span></>}
   </span>}{footer??<button type="button" className={`footer-version${updateHint?' is-update':''}`} title={updateHint||t('setup.updateTitle')} onClick={()=>{setView('backend');setConfirmUpgrade(true);}}>{`${t('app.brand')} v${__APP_VERSION__}`}{updateHint&&<span aria-hidden="true"> ↑</span>}</button>}
  </footer>
 </section>;
}
export default AiOSetup;
