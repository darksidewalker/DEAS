import { PromptTagOptions } from './PromptTagOptions';
import { ImageReferencesManager } from './ImageReferencesManager';
import { rememberH3ReferenceDraft, restoreH3ReferenceDraft } from './h3ReferenceDrafts';
import { ReferenceAssignmentBar } from './ReferenceAssignmentBar';
import { StudioSelectionTools } from './StudioSelectionTools';
import { BulkFamilyDialog,familyEditable } from './BulkFamilyDialog';
import { useModelOrganization } from '../../lib/modelOrganization';
import { refreshModelIndex } from '../downloads/installedListing';
import { MODEL_LIBRARY_UPDATED,applyLibraryUpdate,backendIndexGap,backendModelNameKey,modelPathKey,type ModelLibraryUpdate } from '../../lib/modelLibrary';
import { ModelPreview } from '../../components/models/ModelPreview';
import { PromptNotesPanel } from './PromptNotesPanel';
import { LoraSetsDialog } from './LoraSetsDialog';
import { STUDIO_LORA_ADD, takeStudioLoras } from '../../lib/studioLoraSelection';
import { ModelAutoLoad, ModelViewAllControl } from '../../components/ModelAutoLoad';
import { modelFolderHidden, validHiddenModelFolders, type HiddenModelFolders } from '../../lib/modelFolders';
import { BeginnerLoras,isBeginnerLoraDraft,type BeginnerLoraDraft,type BeginnerLora } from '../beginner/BeginnerLoras';
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { backendErrorText } from '../../lib/backendErrors';
import { modelVariant } from '../../lib/movieRender';
import '../../components/setup/search.css';
import { type DownloadStatus } from '../../lib/downloads';
import { isStudioCollection } from '../../lib/preferences';
import { convertFileSrc, invoke, isTauri } from '@tauri-apps/api/core';
import { getCurrentWebview } from '@tauri-apps/api/webview';
import { backendView } from '../../lib/host';
import { useI18n } from '../../i18n/I18nProvider';
import { isGguf, clipLoaderName, nativeImageReferenceEncoders, nativeImageReferenceLimit, maxRunLoras, safeComfyModel, animaLoraNode, type DiagnosticImageIntentV1, type RecipeAllowlist } from '../../lib/execution';
import { deleteH3Draft, autoRefine, loadDiagnosticJobOutput, waitForWorkbenchJob, stopWorkbench, stopWorkbenchJob, runWorkbenchJob, readLtxSession, uploadMask, uploadInput, checkMusicSource, readH3Session, readRefMods, isImageIntent, type JobStatus } from '../../lib/jobs';
import { ContinuityRefine, type ClipRefineSetup } from './ContinuityRefine';
import { clipRefineNodes, deropeSourceNode, DRAFT_SESSION, type H3ClipRefineIntentV1, type H3DeropeIntentV1 } from '../../lib/clipRefine';
import { defaultVideoOutput, h3LatentChanged, h3LatentDefaults, h3RegenerateTargets, h3Scalings, isH3Video, isVideoEnhanceIntent, isVideoIntent, latentUpscaleSize, postStreamable, regenerateSize, regenerateSteps, regenerateBlockSteps, regenerateStartOf, rtxPostRefusedLeg, REGENERATE_DEFAULT_START, REGENERATE_FULL_START, videoFrames, type H3LatentAdvanced, type H3RegenerateTarget, type H3LatentUpscale,type H3RegenerateUpscale, type H3Scaling, type VideoFamily, type VideoIntentV1, type VideoOutput } from '../../lib/videoIntent';
import { musicFromMetadata } from '../../lib/musicMetadata';
import { defaultAbc, defaultMusicGeneration, isMusicIntent, isMusicPipeline, musicMaxDuration, type MusicIntentV1, type MusicPlanning } from '../../lib/musicIntent';
import { MusicPrompts, aceDialect, aceMusicFlashDialect, musicDialects, type MusicField } from './MusicPrompts';
import { MusicSettings } from './MusicSettings';
import { AceMusicSettings } from './AceMusicSettings';
import { AceMusicFlashSettings, type AceMusicFlashSettingsValue } from './AceMusicFlashSettings';
import {aceMusicProfile,aceLanguages,normalizeAceDuration,defaultAceSettings,defaultAceMusicFlash,aceMusicFlashDuration,isAceSettings,isAceMusicIntent,isAceMusicFlashIntent} from '../../lib/musicIntent';
import {parseAceMetadata,segmentBody} from '../../lib/aceMeta';
import { RunPlan } from './RunPlan';
import { DownloadPanel } from '../downloads/DownloadPluginPanel';
import { ContinuityOverlay } from './ContinuityOverlay';
import { ReferencesOverlay } from './ReferencesOverlay';
import { ReferenceEditorDialog } from './ReferenceEditorDialog';
import { ReferenceThumbnail } from './ReferenceThumbnail';
import { continuityRoleBlock, videoRoles, videoRoleBlock, videoRolePipeline, type VideoRole } from './videoRoles';
import { isMaskBlur, isMaskGrow, isNumber, isUnit, clamp } from './studioGuards';
import { wizardDraft } from './wizardDraft';
import { h3PlanKey, ltxPlanKey, splitContinuityPlans } from '../../lib/continuityPlans';
import { chainModeFamily, chainSeed, defaultPlan, isContinuityPlan, nextStep, protectNodes, type ContinuityPlan, type ModeFamily } from '../../lib/continuity';
import { defaultLyingSigma, isLyingSigma, lyingSigmaSamplingNodes, lyingSigmaScheduleIssue } from '../../lib/lyingSigma';
import { defaultMultiPass, fromMultiPass, multiPassBlock } from '../../lib/multiPass';
import { LyingSigmaControls } from './LyingSigmaControls';
import { checkRecipePrerequisites } from '../../lib/recipePrerequisites';
import { scanModels, writeModelFamily, type LocalModel } from '../../lib/models';
import { syncRemoteModels, respelled, fetchOutputs } from '../../lib/split';
import { saveSound } from '../../lib/tveFinish';
import { ModelFolderTree } from '../../components/ModelFolderTree';
import { NumberField } from '../../components/NumberField';
import { ModelSortControl } from '../../components/ModelSortControl';
import { isModelSort, sortModels, useModelUsage, recordModelUse, modelUsageKey } from '../../lib/modelBrowsing';
import { ModelMetadataTarget, ModelDeclaredBadge, publishModelFamily, useModelMetadataUpdates } from '../../components/models/ModelMetadataEditor';
import { ConfirmDialog } from '../../components/ConfirmDialog';
import { componentFiles, componentFilesNamed, componentMiss, defaultComponentOverrides, isComponentOverrides, type ComponentSlot } from '../../lib/modelComponents';
import { liveAssignment } from '../../lib/modelAssignments';
import { ComponentPicker } from './ComponentPicker';
import {checkLoraForExecution,checkModel,modelCheckText} from '../../lib/modelCheck';
import {ModelAdvice} from '../../components/ModelAdvice';
import {ModelCompanionAdvice} from '../downloads/ModelCompanionAdvice';
import { AudioEnhance, AudioEnhanceInstallFeedback } from './AudioEnhance';
import { activeWildcards, changedOptions, isTveCategory, optionLabelKey, postCategoryFunctions, postCategoryOrder, wildcardLabelKeys, type PostCategoryId, type TveCategoryId } from './dockBadges';
import { useAudioEnhance } from './useAudioEnhance';
import { NameStage, TvePostControls, defaultTve, type TveSection, fromVideoPost, isTvePref, relayIssue, rtxHardware, toVideoPost, usesRtx } from './TvePostControls';
import { DeropeControls, defaultDerope, deropeBlock, deropeNodes, fromDerope, isDeropePref, withDerope } from './DeropeControls';
import { facePreviewNode, facePreviewOf, faceSkip, type FacePreview, type H3FaceTracksIntentV1 } from '../../lib/faceTracks';
import { DialStrip } from './DialStrip';
import { RegionEditorDialog } from './RegionEditorDialog';
import { activeRegions, fromRegions, isRegionRows, noRegions, regionGate, regionsChecked, regionSpecs, regionsWithoutPrompt, type RegionRow } from '../../lib/regions';
import { DialRackDialog } from './DialRackDialog';
import { DialPresetsDialog } from './DialPresetsDialog';
import { DialCreateDialog } from './DialCreateDialog';
import { dialTimeline } from '../../lib/dialCurve';
import { dialNoCurveNames, dialOtherFamily, dialPipelineOf, isPickerDial } from '../../lib/dialInfo';
import { useDialInfo } from './useDialInfo';
import { activeDials, DIAL_FAMILY_H3, DIAL_ROWS, dialCatalog, dialCurveConflicts, dialGate, dialLabel, dialName, dialRackNode, fromDials, imageDialFamilies, isDialRows, isImageDials, noDials, type DialRow, type ImageDials } from '../../lib/dials';
import { ReferencePeople, ReferencesPanel, referenceKey, directorTags, firstVisualRef, forgeLabels, h3ForgeContext, prefillItems, h3Full, over, refCounts, refsProblem, type RefAdd, type RefMod, type VideoRef } from './ReferencesPanel';
import { mediaTypes, mediaViews, VideoStill, type MediaAction, type MediaRoots, type MediaSort, type MediaType, type MediaView } from '../media/MediaLibrary';
import { MediaPanel, MediaControls } from '../media/MediaPanel';
import { describeMedia, dropCssPoint, exportWithoutMetadata, itemFromEntry, dragItem, draggedItem, MEDIA_DRAG, MEDIA_IMAGE_DRAG, normalizedMediaPath, relativeMediaPath, relocatedJob, relocatedMediaItem, sameMediaPath, sameMediaSrc, sendToTve, type MediaDeletion, type MediaItem, type MediaRelocation } from '../../lib/media';
import { isBoolean, isString, oneOf, readPref, writePref, usePref, PreferencePersistenceContext, resetStudioPreferences, captureStudioSettings, applyStudioSettings } from '../../lib/preferences';
import { ProjectBar, type ProjectChange } from '../projects/ProjectBar';
import type { ImageDraft, ProjectSnapshot } from '../../lib/projects';
import { JobOutputPreview } from './JobOutputPreview';
import { GenerationMetadata } from './GenerationMetadata';
import { describeIntent } from './describeIntent';
import { clock, observeState, type StateSpan } from './queueElapsed';
import { RecentHistory } from './RecentHistory';
import { checkHistoryOutputs, historyInputSelectionContext, historyRestore, patchesOf, readHistoryForMedia, type HistoryOutputAvailability, type HistoryRestore } from './history';
import type { ForgeCanvasContext, ForgeSendCanvas } from '../../lib/forgeCanvas';
import { generationDuration } from './generationDuration';
import { formatEta, observeStep, stepRemaining, type StepEta } from './stepEta';
import { generationSettings, readImageMetadata, type GenerationSettings } from '../../lib/imageMetadata';
import { withRelayScale } from '../../lib/videoMetadata';
import { movieOutput, namingOptions, outputNamingTemplate, outputPrefix } from '../../lib/outputNaming';
import { useVideoStart } from '../../lib/videoStart';
import { OptionsPanel, defaultOptions, isOptionsPref, parseSigmas, runOptions } from './OptionsPanel';
import { familyOfModel, type Family } from './workbenchFamilies';
import { RecipeProfilesDialog } from './RecipeProfilesDialog';
import { useRecipeProfiles } from './useRecipeProfiles';
import { slotFiles, type RecipeProfile } from '../../lib/recipeProfiles';
import { useBlobSrc } from './useBlobSrc';
import { useMediaFault } from './useMediaFault';
import { useReferenceDraft } from './useReferenceDraft';
import { useSamSettings } from './useSamSettings';
import { ModelFilterInput, modelFilterMatch, useModelFilter } from './ModelFilter';
import { useQueueObserver, useRunQueue } from './useRunQueue';
import { useMovieChain, useMovieChainObserver } from './useMovieChain';
import { useContinuityRunner } from './useContinuityRunner';
import { imageIntent, musicIntent, videoIntent } from './workbenchIntents';
import { isSpeed, speedFamilies, speedNodes, speedOf, speedPlan, speedText, speeds } from '../../lib/overdrive';
import { AspectPicker, resolutionLabel } from './AspectPicker';
import { aspects, aspectOf, exactResolutions, exactTarget, namedResolutions, savedSize, scalingModes, canvasSize, scaleInput, inpaintCanvas, paddedCanvas, validCanvas, validSource, type Size, type ScalingMode } from '../../lib/resolution';
import { Sam3Controls, samTargets } from './Sam3Controls';
import { FaceRefineControls, Sam3VideoControls, type FaceRefineSettings } from './Sam3VideoControls';
import { isSam3VideoIntent, sam3VideoNodes, type Sam3VideoMaskIntentV1, isSam3Intent, type Sam3MaskIntentV1, faceRefineNodes, faceRefineStillNodes, faceRefineStreamNodes, isFaceRefineBlock, type H3FaceRefineBlock, type H3FaceRefineIntentV1 } from '../../lib/sam3';
import { StudioImageEditor, copyImageLayer, type EditorHandle, type EditorSnapshot } from './StudioImageEditor';
import { ImageViewer } from './ImageViewer';
import { StarMediaButton } from '../media/StarMediaButton';
import { CompareView } from './CompareView';
import { openVideoTool } from '../../lib/videoTools';
import { PromptOverlay } from './PromptOverlay';
import { PromptTextarea } from './PromptTextarea';
import { createPortal } from 'react-dom';
import { ForgeButton, HammerIcon, needsInlineForge, type ForgeFieldRequest } from '../forge/ForgeButton';
import { applyRefPrefill, nextShot, promptStructure, refPrefill } from '../../lib/h3Prompt';
import { dialectOf, labelCharacters, nativeTarget, H3, type NativeSegment } from '../../lib/forge';
import { chatRenderSize, type ChatRenderOutcome, type ChatRenderRequest, type ChatStudio } from '../../lib/chat';
import type { WizardBusy, WizardHandoff, WizardRun } from '../../lib/wizards';
import type { GridBase } from '../../lib/grid';
import { merge as mergeSetting } from '../../lib/presetSettings';
import { jobOutputPath } from '../../lib/wizards';
import { PresetPanel } from '../presets/PresetPanel';
import { WildcardPanel } from '../wildcards/WildcardPanel';
import { WildcardTabs } from '../wildcards/WildcardTabs';
import { useWildcardPacks } from '../wildcards/useWildcardPacks';
import { defaultWildcard, isWildcardRules, wildcardNode, parseWildcardLibrary, flattenCategories, mergeVariableLibrary, parsePins, parseVariableLibrary, scanVariables, variablePick, type WildcardLibrary } from '../../lib/wildcard';
import { containedImageHit, flattenImages, flattenLayer, visibleImages, type ImageLayer } from './imageEditor';
import './workbench.css';
import {BeginnerModels} from '../beginner/BeginnerModels';
import {BeginnerModelDownload} from '../beginner/BeginnerModelDownload';
import type {BeginnerPage} from '../beginner/Experience';
import { StepVideo } from './StepVideo';
import { NativeVideo, nativeVideo } from './NativeVideo';
import { TemporalPreview } from './TemporalPreview';
import { type VideoPref,type LatentPref,defaultLatent,isLatentPref,type RegeneratePref,defaultRegenerate,currentRegenerate,isRegeneratePref,latentModels,defaultLayout,defaultVideo,isVideoPref,modelCategories,supportedModelFormat,supportedLoraFormat,type Lora,LORA_STRENGTH_MEMORY,isLoraStrengths,isLoras,isFaceRefineSettings,h3ScalingKey,videoPipelines,outputKind,isImagePipe,draftPipe,randomSeed,isSeed,isWildcardSeed,isSeeds,dockTabs,pipelines,type Pipeline,inBounds,isAbc,isMusicGeneration,isMusicDuration,editModes } from './workbenchPrefs';
export interface WorkbenchProps { beginner?:boolean; beginnerPage?:BeginnerPage; onBeginnerPage?:(page:BeginnerPage)=>void; endpoint:string; ownedBackend?:boolean; /** Split deployment (PLAN B-17): the backend runs on a paired machine, which has the models; its results are fetched. */ remote?:true; planVisible?:boolean; forgeHost?:HTMLElement|null; forgeActive?:boolean; onOpenPromptForge?: (request?: ForgeFieldRequest) => void; forgeRequest?: ForgeFieldRequest | null; onH3ForgeAvailable?:(available:boolean)=>void; onOpenVideoPost?:()=>void; /** Environment folders: models are listed directly from disk (without it the running backend is asked), output enables direct previews of finished files. `extraModels` are additional model roots on other drives. */ roots?:MediaRoots&{models?:string;extraModels?:string[]}; /** Environment root for Prompt Forge (its saved LLM endpoint). */ root?:string; /** Prompts sent from the Prompt Forge tab; `n` changes per send. */ incoming?:{positive:string;negative:string;n:number;canvas?:ForgeSendCanvas}; onCanvasContext?:(context:ForgeCanvasContext|undefined)=>void; /** A picture Chat asks Generate to draw with its current settings; `id` changes per ask. */ chatRender?:ChatRenderRequest; onChatRender?:(id:string,outcome:ChatRenderOutcome)=>void; /** What Chat can draw with right now. */ onChatStudio?:(studio:ChatStudio)=>void; /** Media's right-click "Open in Media Analysis". */ onAnalyze?:(item:MediaItem)=>void; /** Hands Media Analysis' frame picker the input actions a picture would get here. */ onFrameActions?:(actions:(item:MediaItem)=>MediaAction[])=>void; /** A Dark Wizards draft to prepare here, and with `run` started through Generate's own Run path; `n` changes per hand-over. `run` reports that hand-over's progress and result. */ wizard?:WizardHandoff; onWizardApplied?:(n:number,error?:string,run?:WizardRun)=>void; /** Why SAM 3.1 text→mask cannot run here (empty when it can), so the wizard can disable its masked one-click run. */ /** What Generate is running that a wizard hand-over would disturb. */ onWizardBusy?:(busy:WizardBusy)=>void; onSamAvailability?:(reason:string)=>void; /** The Grid wizard's starting point: the current draft, reported while it changes. */ onGridBase?:(base:GridBase)=>void }
/** Text-to-image workbench: settings left, preview over the prompts, queue right, bottom dock with Media · Models · LoRAs tabs. */
export function Workbench(props:WorkbenchProps){
 const [project,setProject]=useState<ProjectSnapshot|null>(null);
 return <PreferencePersistenceContext.Provider value={!project&&!props.beginner}><WorkbenchContent {...props} project={project} onProject={setProject}/></PreferencePersistenceContext.Provider>;
}
function WorkbenchContent({beginner=false,beginnerPage='generate',onBeginnerPage,endpoint,ownedBackend=false,remote,roots={},root,incoming,onCanvasContext,chatRender,onChatRender,onChatStudio,onAnalyze,onFrameActions,onWizardApplied,onSamAvailability,onWizardBusy,onGridBase,wizard,onOpenVideoPost,forgeHost,forgeActive=true,onOpenPromptForge,forgeRequest,onH3ForgeAvailable,planVisible=false,project,onProject}:WorkbenchProps&{project:ProjectSnapshot|null;onProject:(project:ProjectSnapshot|null)=>void}){
 const {t,locale}=useI18n();const native=isTauri();const linuxVideo=nativeVideo();const modelsDir=roots.models;const outputDir=roots.output;const extraModelsKey=(roots.extraModels??[]).join('\n');
 const [media,setMedia]=useState<MediaItem|null>(null);
 const [browsed,setBrowsed]=useState<MediaItem|null>(null);
 const browsedBlob=useBlobSrc(browsed?.src,native&&browsed?.media!=='image'&&!linuxVideo);
 const [outputRevision,setOutputRevision]=useState(0);
 const [savedDockTab,setDockTab]=usePref('studio.dock.tab','media',oneOf(...dockTabs));
 const notesVisited=useRef(false);if(savedDockTab==='notes')notesVisited.current=true;
 const dockTab=beginner?'media':savedDockTab;
 const focusDockTab=useRef(false);
 const [openPostCategory,setOpenPostCategory]=useState<PostCategoryId|null>(null);
 const openPostCategoryRef=useRef<PostCategoryId|null>(null);
 openPostCategoryRef.current=openPostCategory;
 const restorePostFocus=useRef<PostCategoryId|null>(null);
 const postCardRefs=useRef<Partial<Record<PostCategoryId,HTMLButtonElement|null>>>({});
 const postOverlayRef=useRef<HTMLDivElement>(null);
 const postDrag=useRef({x:0,y:0});
 const postOverlayCloseRef=useRef<HTMLButtonElement>(null);
 const focusPostOverlay=useRef(false);
 const closePostCategory=useCallback((restoreFocus=true)=>{
  const current=openPostCategoryRef.current;
  if(current&&restoreFocus){
   restorePostFocus.current=current;
   postCardRefs.current[current]?.focus();
  }
  setOpenPostCategory(null);
 },[]);
 useLayoutEffect(()=>{
  if(openPostCategory&&focusPostOverlay.current){
   focusPostOverlay.current=false;
   postOverlayCloseRef.current?.focus();
  }else if(!openPostCategory&&restorePostFocus.current){
   const id=restorePostFocus.current;
   restorePostFocus.current=null;
   postCardRefs.current[id]?.focus();
  }
 },[openPostCategory]);
 useLayoutEffect(()=>{if(focusDockTab.current){document.querySelector<HTMLButtonElement>(`[data-dock-tab="${dockTab}"]`)?.focus();focusDockTab.current=false;}},[dockTab]);
 const openWildcards=()=>{focusDockTab.current=true;setDockTab('wildcards');document.querySelector<HTMLButtonElement>('[data-dock-tab="wildcards"]')?.focus();};
 const [dockHeight,setDockHeight]=usePref('studio.dock.height',defaultLayout.dock,isNumber);
 const [settingsWidth,setSettingsWidth]=usePref('studio.layout.settingsWidth',defaultLayout.settings,isNumber);
 const [queueWidth,setQueueWidth]=usePref('studio.layout.queueWidth',defaultLayout.queue,isNumber);
 const [settingsHidden,setSettingsHidden]=usePref('studio.layout.settingsHidden',false,isBoolean);
 const [dockHidden,setDockHidden]=usePref('studio.dock.hidden',false,isBoolean);
 useEffect(()=>{if(planVisible||beginner)setOpenPostCategory(null);},[planVisible,beginner]);
 const [promptHeight,setPromptHeight]=usePref('beginner.layout.promptHeight',110,isNumber);
 const [promptHidden,setPromptHidden]=usePref('beginner.layout.promptHidden',false,isBoolean);
 const [bodyWidth,setBodyWidth]=useState(1000);
 const [sortPref,setSort]=usePref<MediaSort>('studio.dock.sort','date',oneOf('date','name','size'));
 const [hideOtherLoraFamilies,setHideOtherLoraFamilies]=usePref('studio.dock.hideOtherLoraFamilies',false,(v):v is boolean=>typeof v==='boolean');
 const [backendOnlyView,setBackendOnlyView]=usePref('studio.dock.backendOnlyLoras',false,(v):v is boolean=>typeof v==='boolean');
 const [viewAllModels,setViewAllModels]=usePref('studio.dock.viewAllModels',false,(v):v is boolean=>typeof v==='boolean');
 const [modelSort,setModelSort]=usePref('studio.dock.modelSort','name',isModelSort);const modelUsage=useModelUsage();const [shuffleSeed,setShuffleSeed]=useState(()=>Math.floor(Math.random()*2147483647));
 const [dockView,setDockView]=usePref<MediaView>('studio.dock.view','tiles',oneOf(...mediaViews));
 const [dockType,setDockType]=usePref<MediaType>('studio.dock.type','all',oneOf(...mediaTypes));
 const [query,setQuery]=useState('');
 const [models,setModels]=useState<LocalModel[]|null>(null);
 useModelMetadataUpdates(setModels);
 const [scanning,setScanning]=useState(false);const [error,setErrorState]=useState('');const lastError=useRef('');const setError=(message:string)=>{lastError.current=message;setErrorState(message);};
 const queue=useRunQueue({native,scanning,setError});
 const {jobs,setJobs,working,busy,nativeRefining,stopping,stopAvailable,stopStatus,setStopStatus,recovered,setRecovered,preparing,frontendAdmitting,autoPlan,setAutoPlan,resolving,live,lock,stopLock,preparationGeneration,admissionEpoch,stopped,planRun,current,admissionBlocked,serialBlocked,
  reobserve,beginRun,activeRun,finishRun,addJob,endPlanRun,adoptSnapshot,beginStop,endStop}=queue;
 // Split deployment (PLAN B-17d): results of the paired machine are fetched once, also those finished while DEAS was closed.
 useEffect(()=>{
  if(!native||!remote||!outputDir)return;
  const done=readPref<string[]>('studio.remote.fetched',[],v=>Array.isArray(v)&&v.every(isString));
  const ready=jobs.filter(job=>job.state==='succeeded'&&job.promptId&&!done.includes(job.promptId));
  if(!ready.length)return;
  writePref('studio.remote.fetched',[...done,...ready.map(job=>job.promptId!)].slice(-300));
  for(const job of ready)void fetchOutputs(endpoint,null,job.promptId!,outputDir).catch(e=>setError(t('studio.run.remoteFetch',{error:String(e)})));
 },[native,remote,outputDir,jobs,endpoint]); // eslint-disable-line react-hooks/exhaustive-deps
 const [positive,setPositive]=usePref('studio.run.positive','',isString);
 const [negative,setNegative]=usePref('studio.run.negative','',isString);
 // YuE2 music authoring is separate state: never relabel image prompts, never serialize into image projects.
 const musicPromptPreferenceKeys=['studio.run.music.style','studio.run.music.lyrics'];
 const [musicStyle,setMusicStyle]=usePref('studio.run.music.style','',isString);
 const [musicLyrics,setMusicLyrics]=usePref('studio.run.music.lyrics','',isString);
 const [musicPlanning,setMusicPlanning]=usePref<MusicPlanning>('studio.run.music.planning','full',oneOf('off','full','melody'));
 const [musicDuration,setMusicDuration]=usePref('studio.run.music.maxDuration',{t2m:musicMaxDuration.t2m,cover:musicMaxDuration.cover},isMusicDuration);
 const [musicEncoderPref,setMusicEncoder]=usePref('studio.run.music.audioEncoder','',isString);
 const [musicAbc,setMusicAbc]=usePref('studio.run.music.abc',defaultAbc,isAbc);
 const [musicGeneration,setMusicGeneration]=usePref('studio.run.music.generation',defaultMusicGeneration,isMusicGeneration);
 const isFlashSettings=(v:unknown):v is AceMusicFlashSettingsValue=>{const s=v as AceMusicFlashSettingsValue;return !!s&&Number.isFinite(s.duration)&&s.duration>=aceMusicFlashDuration.min&&s.duration<=aceMusicFlashDuration.max&&typeof s.abc==='boolean';};
 const [flash,setFlash]=usePref('studio.run.music.flash',{duration:defaultAceMusicFlash.duration,abc:defaultAceMusicFlash.abc},isFlashSettings);
 const [musicSource,setMusicSource]=useState<MediaItem|null>(null);
 const [musicAce,setMusicAce]=usePref('studio.run.music.ace',defaultAceSettings,isAceSettings);
 const [aceDuration,setAceDuration]=usePref('studio.run.music.ace.duration',120,isNumber);
 const [aceProfilePref,setAceProfilePref]=usePref('studio.run.music.aceProfile','',isString);
 const [wildcard,setWildcard]=usePref('studio.run.wildcard',defaultWildcard,isWildcardRules);
 const [wildcardPackSeed,setWildcardPackSeed]=usePref('studio.run.wildcardPackSeed',wildcard.seed,isWildcardSeed);
 const [wildcardSeedMode,setWildcardSeedMode]=usePref('studio.run.wildcardSeedMode','fixed',oneOf('random','fixed'));
 const wildcardPacks=useWildcardPacks(native,dockTab==='wildcards',positive,negative,wildcardPackSeed);
 const submittedPrompts=wildcardPacks.preview??{positive,negative};
 const [wildcardEnabled,setWildcardEnabled]=usePref('studio.run.wildcardEnabled',false,isBoolean);
 const [wildcardLibrary,setWildcardLibrary]=useState<WildcardLibrary|null>(null);
 const [wildcardLoading,setWildcardLoading]=useState(false);
 const [wildcardLibraryError,setWildcardLibraryError]=useState('');
 const [wildcardRevision,setWildcardRevision]=useState(0);
 const [customVariables,setCustomVariables]=usePref('studio.run.customVariables','{}',isString);
 useEffect(()=>{setWildcardLibrary(null);setWildcardLibraryError('');
  if(!native||!endpoint.trim()){setWildcardLibraryError(t('wildcards.noBackend'));return;}
  let live=true;setWildcardLoading(true);
  invoke<string>('native_wildcard_library',{baseUrl:endpoint}).then(text=>{const next=parseWildcardLibrary(text);if(live){setWildcardLibrary(next);setWildcardLoading(false);}}).catch(e=>{if(live){setWildcardLibrary(null);setWildcardLibraryError(String(e));setWildcardLoading(false);}});
  return()=>{live=false;};
 },[native,endpoint,wildcardRevision]);
 const wildcardVars=useMemo(()=>{
  const categories=wildcardLibrary?flattenCategories(wildcardLibrary,wildcard.style):{};
  let custom:Record<string,string[]>={};try{custom=JSON.parse(customVariables||'{}');}catch{custom={};}
  let customLibrary:Record<string,string[]>={};try{customLibrary=parseVariableLibrary(custom);}catch{customLibrary={};}
  const names=new Set([...scanVariables(positive,{}).map(x=>x.name),...scanVariables(negative,{}).map(x=>x.name)]);
  const lib=mergeVariableLibrary(categories,customLibrary,names);
  const pins=parsePins(wildcard.variable_selections);
  return {lib,pins,
   positive:scanVariables(positive,lib).map(tok=>({...tok,pick:variablePick(tok.name,tok.key,lib,pins,wildcard.seed)})),
   negative:scanVariables(negative,lib).map(tok=>({...tok,pick:variablePick(tok.name,tok.key,lib,pins,wildcard.seed)}))};
 },[wildcardLibrary,wildcard.style,wildcard.seed,wildcard.variable_selections,customVariables,positive,negative]);
 const wildcardVarChips=wildcardEnabled&&wildcardVars.positive.length+wildcardVars.negative.length>0?wildcardVars.positive.map(tok=>({tok,side:'positive' as 'positive'|'negative'})).concat(wildcardVars.negative.map(tok=>({tok,side:'negative' as 'positive'|'negative'}))):[];
 const removeChip=(side:'positive'|'negative',name:string,index:number)=>{const setter=side==='positive'?setPositive:setNegative;setter(p=>{let seen=0;return p.replace(new RegExp(`\\$\\{${name}\\}|\\$${name}(?![A-Za-z0-9_])`,'g'),(m:string)=>seen++===index?'':m);});};
 const [checkpointPref,setCheckpoint]=usePref('studio.run.checkpoint','',isString);
 const [modelIdentity,setModelIdentity]=useState('');
 const identity=(m:LocalModel)=>JSON.stringify([m.category,m.path,m.name]);
 const [loraSetsOpen,setLoraSetsOpen]=useState(false);
 const [profilesOpen,setProfilesOpen]=useState<{model?:LocalModel}|null>(null);
 const [loras,setLoras]=usePref<Lora[]>('studio.run.loras',[],isLoras);
 // Outside `studio.run.`: a per-LoRA memory, not a run setting, so presets, drafts and Reset leave it alone.
 const [loraStrengths,setLoraStrengths]=usePref<Record<string,number>>('studio.loraStrengths',{},isLoraStrengths);
 const loraStrengthsRef=useRef(loraStrengths);loraStrengthsRef.current=loraStrengths;
 const rememberedStrength=(name:string)=>loraStrengthsRef.current[backendModelNameKey(name)]??1;
 const rememberLoraStrengths=(gone:readonly {name:string;strength:number}[])=>{if(gone.length)setLoraStrengths(old=>{
  const next={...old};for(const l of gone){const key=backendModelNameKey(l.name);delete next[key];if(l.strength!==1&&Number.isFinite(l.strength)&&Math.abs(l.strength)<=10)next[key]=l.strength;}
  const keys=Object.keys(next);for(const key of keys.slice(0,Math.max(0,keys.length-LORA_STRENGTH_MEMORY)))delete next[key];return next;});};
 // Manual picks for split-checkpoint companion slots (Wan 2.2 low noise), keyed by slot id.
 const [slotModels,setSlotModels]=usePref<Record<string,string>>('studio.run.video.slotModels',{},(v:unknown):v is Record<string,string>=>!!v&&!Array.isArray(v)&&typeof v==='object'&&Object.values(v).every(x=>typeof x==='string'));
 const [animaLoraRemap,setAnimaLoraRemap]=usePref('studio.run.animaLoraRemap',false,isBoolean);
 const {imageRefs,setImageRefs,imageRefmods,setImageRefmods,lastFrame,setLastFrame,sourceVideo,setSourceVideo,sourceVideoSize,setSourceVideoSize,lastOnlySrc,setLastOnlySrc,framePeople,setFramePeople,refs,setRefs,refmods,setRefmods,clearVideoInputs,holdReferences,returnReferences,relocateReferences,dropReferences}=useReferenceDraft(media);
 // The Director still is a NAMED opt-in, not a side effect of a filled lane (`h3Edit.ref2img`): off, the
 // picture edit stays the stock arm exactly as upstream; on, it runs through MiniMaxH3Director, which owns
 // the RefMod lane, the free canvas and denoise 1. Default off is the whole point of the switch.
 const [h3Ref2Img,setH3Ref2Img]=useState(false);
 const [historyDraft,setHistoryDraft]=useState<HistoryRestore|null>(null);
 const historyInputContext=historyInputSelectionContext(endpoint,roots.input);
 const [historySelectionContext,setHistorySelectionContext]=useState('');
 const [historySourceSelected,setHistorySourceSelected]=useState(false);
 const [historyOpen,setHistoryOpen]=useState(false);
 const referenceDrag='application/x-deas-reference-order';
 const draggedReference=useRef<(typeof imageRefs)[number]|null>(null);
 const moveReference=(from:number,to:number)=>setImageRefs(refs=>{
  if(from===to||from<0||to<0||from>=refs.length||to>=refs.length)return refs;
  const reordered=[...refs];reordered.splice(to,0,...reordered.splice(from,1));return reordered;
 });
 const [imageReferencePick,setImageReferencePick]=useState<MediaItem|null>(null);
 const [refVision,setRefVision]=usePref('studio.run.imageRef.vision','',isString);
 const [width,setWidth]=usePref('studio.run.width',1024,isNumber);
 const [height,setHeight]=usePref('studio.run.height',1024,isNumber);
 const [aspectPref,setAspect]=usePref('studio.run.aspect','auto',oneOf(...aspects));
 const [resolutionPref,setResolution]=usePref('studio.run.resolution',readPref('studio.run.resolution','',isString)==='auto'?'model':readPref('studio.run.width',0,isNumber)?'fixed':'model',oneOf('fixed','model','custom','exact',...namedResolutions));
 const [aspectWidth,setAspectWidth]=usePref('studio.run.aspectWidth',16,isNumber);
 const [aspectHeight,setAspectHeight]=usePref('studio.run.aspectHeight',9,isNumber);
 const [megapixels,setMegapixels]=usePref('studio.run.megapixels',1,isNumber);
 const [inputScaling,setInputScaling]=usePref<ScalingMode>('studio.run.inputScaling','off',oneOf(...scalingModes));
 const [mediaSize,setMediaSize]=useState<(Size&{src:string})|null>(null);
 const [refSize,setRefSize]=useState<(Size&{src:string})|null>(null);
 const [steps,setSteps]=usePref('studio.run.steps',20,isNumber);
 const [cfg,setCfg]=usePref('studio.run.cfg',5,isNumber);
 const [sampler,setSampler]=usePref('studio.run.sampler','euler',isString);
 const [scheduler,setScheduler]=usePref('studio.run.scheduler','normal',isString);
 const [lyingSigma,setLyingSigma]=usePref('studio.run.lyingSigma',defaultLyingSigma,isLyingSigma);
 const [textEncoderPref,setTextEncoder]=usePref('studio.run.textEncoder','',isString);
 const [textEncoder2Pref,setTextEncoder2]=usePref('studio.run.textEncoder2','',isString);
 const [vaePref,setVae]=usePref('studio.run.vae','',isString);
 const [componentOverrides,setComponentOverrides]=usePref('studio.run.componentOverrides',defaultComponentOverrides,isComponentOverrides);
 // Sampler/scheduler choices are whatever the running backend lists (read-only object_info); read once per endpoint, before a picker can open.
 const [choices,setChoices]=useState<RecipeAllowlist|null>(null);
 const [optionsPref,setOptions]=usePref('studio.run.options',defaultOptions,isOptionsPref);
 const [seed,setSeed]=usePref('studio.run.seed',randomSeed(),isSeed);
 const [seedMode,setSeedMode]=usePref('studio.run.seedMode','random',oneOf('random','fixed'));
 const [recentSeeds,setRecentSeeds]=usePref<number[]>('studio.run.recentSeeds',[],isSeeds);
 const [copyStatus,setCopyStatus]=useState('');
 const fixedSeed=(value:number)=>{setSeed(value);setSeedMode('fixed');};
 /** The seed a run submits in Random mode: a roll made at the moment of the run and put in the field,
  *  so a seed is never submitted twice — a reused seed means the same composition, and with a naming
  *  template without a time token even the identical job graph (issue #62). */
 const rollSeed=()=>{const value=randomSeed();setSeed(value);return value;};
 const copySeed=async(value:number)=>{try{await navigator.clipboard.writeText(String(value));setCopyStatus(t('studio.run.seedCopied'));}catch{setCopyStatus(t('studio.run.seedCopyFailed'));}};
 const [denoise,setDenoise]=usePref('studio.run.denoise',0.6,isNumber);
 // MOSS Skip Layer Guidance (core Simple SLG on the uncond branch); empty disables and keeps the unchanged graph.
 const [mossSkip,setMossSkip]=usePref('studio.run.moss.skipLayers','22',isString);
 const [pipelinePref,setPipeline]=usePref<Pipeline>('studio.run.pipeline','t2i',oneOf(...pipelines));
 const [video,setVideo]=usePref('studio.run.video',defaultVideo,isVideoPref);
 const [movieFiles,setMovieFiles]=useState<{names:WizardHandoff['movieNames'];prompt:string;chain:boolean}>();
 const [tve,setTve]=usePref('studio.run.tve',defaultTve,isTvePref);
 const [deropePref,setDerope]=usePref('studio.run.derope',defaultDerope,isDeropePref);
 const [dialRows,setDialRows]=usePref<DialRow[]>('studio.run.dials',[],isDialRows);
 const [imageDials,setImageDials]=usePref<ImageDials>('studio.run.imageDials',{},isImageDials);
 const [regions,setRegions]=usePref<RegionRow[]>('studio.run.regions',[],isRegionRows);
 const [dialCreateOpen,setDialCreateOpen]=useState(false);
 // A Movie Maker scene brings its own dials, in Beginner too (which has no rack of its own). The user's rows stay behind them, switched off.
 const [sceneRack,setSceneRack]=useState(false);const ownDials=useRef<DialRow[]|null>(null);
 const [regionsOpen,setRegionsOpen]=useState(false);const regionsButton=useRef<HTMLButtonElement>(null);
 const audioEnhance=useAudioEnhance('post');
 const [streamDecode,setStreamDecode]=usePref('studio.run.streamDecode',false,isBoolean);
 const [h3Latent,setH3Latent]=usePref('studio.run.latent.h3',defaultLatent,isLatentPref);
 const [ltxLatent,setLtxLatent]=usePref('studio.run.latent.ltx',defaultLatent,isLatentPref);
 const [storedRegenerate,setRegenerate]=usePref('studio.run.regenerate.h3',defaultRegenerate,isRegeneratePref);
 const regeneratePref=useMemo(()=>currentRegenerate(storedRegenerate),[storedRegenerate]);
 const [latentDownload,setLatentDownload]=useState<VideoFamily|null>(null);
 const latentDialog=useRef<HTMLDialogElement>(null);
 const [visionDownload,setVisionDownload]=useState(false);
 const visionDialog=useRef<HTMLDialogElement>(null);
 const [companionDownload,setCompanionDownload]=useState<{target:string;download?:{entry:string;files:readonly string[]}}|null>(null);
 const companionDialog=useRef<HTMLDialogElement>(null);
 useEffect(()=>{if(!companionDownload)return;const dialog=companionDialog.current!;dialog.showModal();return()=>{if(dialog.open)dialog.close();};},[companionDownload]);
 const latentIds=useMemo(()=>latentDownload==='minimax-h3'?['h3-latent-upscaler','h3-latent-upscaler-civitai']:latentDownload?['ltx-latent-upscaler','ltx-latent-upscaler-civitai']:[],[latentDownload]);
 const visionIds=useMemo(()=>['clip-vision-revision','clip-vision-revision-civitai'],[]);
 const visionDownloadStatus=(status:DownloadStatus)=>{if(status.state==='succeeded')void refreshChoices();};
 const closeVisionDownload=()=>{setVisionDownload(false);void refreshChoices();};
 useEffect(()=>{if(!visionDownload)return;const dialog=visionDialog.current!;dialog.showModal();return()=>{if(dialog.open)dialog.close();};},[visionDownload]);
 const capabilityEpoch=useRef(0);
 // Revision of the object_info read still in flight. The waiting poll joins it instead of superseding it (#39): on a backend
 // slower than the poll, superseding discarded every answer while ComfyUI queued the abandoned requests until all timed out.
 // One-shot reads (mount, dock switch, Dials, downloads) still fetch fresh capabilities.
 const capabilityPending=useRef<number|null>(null);
 const refreshChoices=useCallback(async(report=true,poll=false)=>{if(poll&&capabilityPending.current===capabilityEpoch.current)return;const revision=++capabilityEpoch.current;capabilityPending.current=revision;try{const value=await checkRecipePrerequisites(endpoint);if(live.current&&revision===capabilityEpoch.current)setChoices(value.allowlist);}catch(e){
  // A reachable backend whose object_info is rejected is not "pending": show the rejection even from the silent re-read.
  const rejected=!/^BACKEND_(UNAVAILABLE|TIMEOUT|REQUEST_FAILED):/.test(String(e instanceof Error?e.message:e));
  if((report||rejected)&&live.current&&revision===capabilityEpoch.current)setError(backendErrorText(e,t));}finally{if(capabilityPending.current===revision)capabilityPending.current=null;}},[endpoint,t]);
 const latentDownloadStatus=useCallback((status:DownloadStatus)=>{if(status.state==='succeeded')void refreshChoices();},[refreshChoices]);
 const closeLatentDownload=()=>{setLatentDownload(null);void refreshChoices();};
 useEffect(()=>{if(!latentDownload)return;const dialog=latentDialog.current!;dialog.showModal();return()=>{if(dialog.open)dialog.close();};},[latentDownload]);
 const [rolePick,setRolePick]=useState<MediaItem|null>(null);
 const [referenceDrops,setReferenceDrops]=useState<MediaItem[]>([]);
 const pendingReference=referenceDrops[0];
 const stageReferenceDrops=(items:MediaItem[])=>setReferenceDrops(queue=>[...queue,...items].slice(0,16));
 const nextReferenceDrop=()=>setReferenceDrops(queue=>queue.slice(1));
 const [detached,setDetached]=useState<'positive'|'negative'|null>(null);
 const [copiedPrompt,setCopiedPrompt]=useState<'positive'|'negative'|MusicField|null>(null);
 // Copy + clear sit under the expand button of each prompt field.
 const promptActions=(kind:'positive'|'negative'|MusicField,value:string,set:(v:string)=>void)=>{const name=t(kind==='style'||kind==='lyrics'?`studio.music.${kind}`:`studio.run.${kind}`);return <>
  <button type="button" className="wb-prompt-expand wb-prompt-copy" data-prompt-copy={kind} aria-label={t('studio.run.prompt.copy',{name})} title={t('studio.run.prompt.copy',{name})} disabled={!value} onClick={()=>void navigator.clipboard.writeText(value).then(()=>{setCopiedPrompt(kind);setTimeout(()=>setCopiedPrompt(c=>c===kind?null:c),1500);},()=>setError(t('studio.run.prompt.copyFailed')))}>{copiedPrompt===kind?'✓':'⧉'}</button>
  <button type="button" className="wb-prompt-expand wb-prompt-clear" data-prompt-clear={kind} aria-label={t('studio.run.prompt.clear',{name})} title={t('studio.run.prompt.clear',{name})} disabled={!value} onClick={()=>set('')}>✕</button>{kind==='positive'&&<PromptTagOptions root={root} modelsDir={roots.models}/>}</>;};
 const [sourceStrength,setSourceStrength]=usePref('studio.run.video.sourceStrength',1,isUnit);
 const [keepSourceAudio,setKeepSourceAudio]=usePref('studio.run.video.keepSourceAudio',false,isBoolean);
 const [sourceAudio,setSourceAudio]=usePref('studio.run.video.sourceAudio',false,isBoolean);
 const [h3Scaling,setH3Scaling]=usePref<H3Scaling>('studio.run.video.h3Scaling','Fill and crop',oneOf(...h3Scalings));
 // MiniMax H3 continuity plan (overlay): steps run one by one, each pinning the clip the previous one produced.
 // MiniMax H3 Continuity and the LTX Storyboard keep separate plans (one shared plan showed LTX generations in the H3 panel).
 useState(splitContinuityPlans);
 const [userPlan,setUserPlan]=usePref(h3PlanKey,defaultPlan(),isContinuityPlan);
 // Set when a step run re-attached the pinned source to the current backend endpoint (#87); cleared when the plan's source changes.
 const [sourceRebound,setSourceRebound]=useState(false);
 const [ltxPlan,setLtxPlan]=usePref(ltxPlanKey,defaultPlan(),isContinuityPlan);
 // Movie Maker's chain: while it holds a plan, the planner, Run all and clip pinning work on that one.
 const movie=useMovieChain(queue,{t,onWizardApplied});const {moviePlan}=movie;
 const [referencesOpen,setReferencesOpen]=useState(false);
 useEffect(()=>{if(!referencesOpen)setReferenceDrops([]);},[referencesOpen]);
const referencesButton=useRef<HTMLButtonElement>(null);
 // References opened from the Storyboard return focus to its button, not the (inert) dock button behind it.
 const storyReferences=useRef(false);
 const [continuityOpen,setContinuityOpen]=useState(false);const continuityButton=useRef<HTMLButtonElement>(null);
 const [dialsOpen,setDialsOpen]=useState(false);
 const dialsButton=useRef<HTMLButtonElement>(null),dialsDialog=useRef<HTMLDialogElement>(null),dialsClose=useRef<HTMLButtonElement>(null);
 const [rackOpen,setRackOpen]=useState(false);const [dialPresetsOpen,setDialPresetsOpen]=useState(false);const rackButton=useRef<HTMLButtonElement>(null);
 const closeDials=()=>{dialsDialog.current?.close();setDialsOpen(false);dialsButton.current?.focus();};
 const [edit,setEdit]=usePref('studio.run.edit','resample',oneOf(...editModes));
 // Post-Processing (SwarmUI Refine / Upscale): opt-in second pass after every run, or applied alone to the shown image.
 const [post,setPost]=usePref('studio.run.post',false,isBoolean);
 const [postTiled,setPostTiled]=usePref('studio.run.post.tiled',false,isBoolean);
 const [refineDenoise,setRefineDenoise]=usePref('studio.run.refineDenoise',0.25,isNumber);
 const [upscale,setUpscale]=usePref('studio.run.upscale',2,isNumber);
 const [upscaleModelPref,setUpscaleModel]=usePref('studio.run.upscaleModel','',isString);
 const [inpaintDenoise,setInpaintDenoise]=usePref('studio.run.inpaintDenoise',0.8,isNumber);
 // H3 edits regenerate fully by default (1.0); below 1 they keep the encoded source (still path).
 const [h3Denoise,setH3Denoise]=usePref('studio.run.h3Denoise',1,isNumber);
 const [inpaintOnlyMasked,setInpaintOnlyMasked]=usePref('studio.run.inpaintOnlyMasked',false,isBoolean);
 const sam=useSamSettings({native,models,choices});
 const {maskGrow,setMaskGrow,maskBlur,setMaskBlur}=sam;
 // One filter query per model picker; empty query renders every option (current behaviour).
 const [modelFilter,setModelFilter]=useModelFilter();
 const [faceRefineFilter,setFaceRefineFilter]=useModelFilter();
 // Off by default; denoise/crop/feather start from the reference node's defaults (unverified on H3 quality).
 const [faceRefine,setFaceRefine]=usePref<FaceRefineSettings>('studio.run.faceRefine',{auto:false,denoise:0.25,cropFactor:2.5,feather:6,prompt:'',minFace:24},isFaceRefineSettings);
 // Off: every kept draft is a latent file on disk.
 const [keepDraft,setKeepDraft]=usePref('studio.run.h3KeepLatent',false,isBoolean);
 const [imageFaceRefine,setImageFaceRefine]=usePref('studio.run.imageFaceRefine',false,isBoolean);
 const [samBusy,setSamBusy]=useState(false);const [samStatus,setSamStatus]=useState('');
 const [masked,setMasked]=useState(false);
 const editorRef=useRef<EditorHandle>(null);
 const sourceEpoch=useRef(0);const draftEpoch=useRef(0);
 const [strength,setStrength]=edit==='inpaint'?[inpaintDenoise,setInpaintDenoise]:[denoise,setDenoise];
 // Source image of each edit job, for the original/edited split view.
 const [sources,setSources]=useState<Record<string,MediaItem>>({});const [slider,setSlider]=useState(false);
 const [selectedJob,setSelectedJob]=useState('');const [selectedOutput,setSelectedOutput]=useState(0);
 const epoch=useRef(0);
 const [stopChoice,setStopChoice]=useState<{jobId:string}|null>(null);
 // Deferred DOM confirm instead of window.confirm: native video surfaces always draw over WebKit, so JS dialogs would blend behind the preview (and never trigger NativeVideo's modal occlusion rule).
 const [ask,setAsk]=useState<{message:ReactNode;run:()=>void}|null>(null);
 const stopMenu=useRef<HTMLDivElement>(null),stopTrigger=useRef<HTMLButtonElement>(null);
 const itemStopLock=useRef(false);
 useEffect(()=>{
  if(!stopChoice)return;
  stopMenu.current?.querySelector<HTMLButtonElement>('button:not(:disabled)')?.focus();
  const onDown=(e:Event)=>{if(!(e.target instanceof Node)||!(stopMenu.current?.contains(e.target)||stopTrigger.current?.contains(e.target)))setStopChoice(null);};
  const onKey=(e:KeyboardEvent)=>{if(e.key==='Escape'){e.preventDefault();setStopChoice(null);stopTrigger.current?.focus();}};
  document.addEventListener('mousedown',onDown);document.addEventListener('keydown',onKey);
  return()=>{document.removeEventListener('mousedown',onDown);document.removeEventListener('keydown',onKey);};
 },[stopChoice]);
 const MEDIA_IMAGE_RE=/\.(png|jpe?g|webp|bmp|avif|gif)$/i;
// shortcut: webkit-injected File.path only exists in Tauri; upgrade when Tauri's onDragDropEvent lands.
const droppedImage=(dt:DataTransfer):MediaItem|null=>{const f=dt.files?.[0] as (File&{path?:string})|undefined;return f?.path&&MEDIA_IMAGE_RE.test(f.name)?{name:f.name,path:f.path,media:'image',src:convertFileSrc(f.path)}:null;};
// A backend that was still warming up when first read is re-read until its capabilities arrive.
 useEffect(()=>{if(!native||!endpoint.trim()||choices)return;const timer=window.setInterval(()=>void refreshChoices(false,true),3000);return()=>window.clearInterval(timer);},[native,endpoint,choices,refreshChoices]);
const loadChoices=()=>{if(native&&!choices&&endpoint.trim())void refreshChoices(false);};
 // A native <select> opens synchronously on the first click; a list fetched on that click only shows on the second one.
 useEffect(()=>{setChoices(null);setLatentDownload(null);if(native&&endpoint.trim())void refreshChoices(false);return()=>{capabilityEpoch.current++;};},[native,endpoint,modelsDir,root]);
 // Models come from the environment's models folder (read-only scan, no backend probe); the backend list is the fallback.
 const libraryChanges=useRef<ModelLibraryUpdate[]>([]);const modelLoading=useRef(false);
 async function load(automatic=false){
  if(!native||(!automatic&&(lock.current||scanning))||(!modelsDir&&!endpoint.trim()))return;
  setScanning(true);modelLoading.current=true;setError('');libraryChanges.current=[];const version=++epoch.current;
  try{
   // The other machine may be off: its last known models stay, and the message says why nothing is new.
   let away:unknown;const names=remote?await syncRemoteModels().catch(e=>{away=e;return [] as string[];}):[];
   const next=remote&&modelsDir?respelled(await scanModels(modelsDir,[],true),names)
    :modelsDir?await (automatic?scanModels(modelsDir,extraModelsKey?extraModelsKey.split('\n'):[]):scanModels(modelsDir,extraModelsKey?extraModelsKey.split('\n'):[],true))
    :await checkRecipePrerequisites(endpoint).then(e=>{if(live.current&&version===epoch.current)setChoices(e.allowlist);return [...e.allowlist.checkpoints.map(name=>({category:'checkpoints',name})),...(e.allowlist.loras??[]).map(name=>({category:'loras',name}))].map(m=>({...m,path:'',size:0,info:null}));});
   if(live.current&&version===epoch.current){setModels(libraryChanges.current.reduce(applyLibraryUpdate,next));libraryChanges.current=[];}
   if(away)throw away;
  }catch(e){if(live.current&&version===epoch.current)setError(e instanceof Error?e.message:String(e));}
  finally{
   if(live.current&&version===epoch.current&&modelsDir&&!automatic&&endpoint.trim())await refreshChoices();
   if(live.current&&version===epoch.current){modelLoading.current=false;setScanning(false);}
  }
 }
 // A new root supersedes a pending scan; old replies must not restore the previous folder.
 useEffect(()=>{setModels(null);if(modelsDir)void load(true);else setScanning(false);return()=>{epoch.current++;};},[modelsDir,extraModelsKey,remote&&endpoint]); // eslint-disable-line react-hooks/exhaustive-deps
 // Files placed by hand reach the backend lists before the saved index knows them. Say so next to Reload;
 // scanning stays an explicit action (no implicit rescans, see the refocus fix).
 const indexGap=dockTab==='models'&&native&&modelsDir&&choices&&models&&!scanning
  ?backendIndexGap(models,{checkpoints:choices.checkpoints,diffusionModels:choices.diffusionModels}):'';
 const indexGapCount=indexGap?indexGap.split('\n').length:0;
 useEffect(()=>{const receive=(event:Event)=>{const change=(event as CustomEvent<ModelLibraryUpdate>).detail;if(!modelsDir||modelPathKey(change.root)!==modelPathKey(modelsDir))return;if(modelLoading.current)libraryChanges.current.push(change);setModels(old=>old?applyLibraryUpdate(old,change):change.complete??change.models??old);if((change.models||change.complete)&&endpoint.trim())void refreshChoices(false);};window.addEventListener(MODEL_LIBRARY_UPDATED,receive);return()=>window.removeEventListener(MODEL_LIBRARY_UPDATED,receive);},[modelsDir,endpoint,refreshChoices]);
 // Remembered picks are only valid while the folder still holds them.
 const byName=(a:LocalModel,b:LocalModel)=>a.name.localeCompare(b.name);
 // Tiles show the file name without folder (the tree shows it) and model extension; the full name stays the accessible name.
 const shortName=(n:string)=>(n.split(/[\\/]/).pop()??n).replace(/\.(safetensors|sft|ckpt|pt|pth|gguf)$/i,'');
 const familyOf=familyOfModel;
 // Content-detected components take precedence; unknown formats retain the family filename hints.
 const parts=(f?:Family)=>f?.loader==='diffusion'?{encoders:componentFiles(models??[],f,'textEncoders',componentOverrides.textEncoders),vaes:componentFiles(models??[],f,'vaes',componentOverrides.vaes),audioVaes:componentFiles(models??[],f,'audioVaes',componentOverrides.audioVaes),projections:componentFiles(models??[],f,'textProjections',componentOverrides.textProjections)}:null;
 // Wan 2.2 and other multi-file checkpoints: the family declares model slots. The primary slot is
 // the picked checkpoint; a companion resolves to the manual picker choice first, else to the
 // same name with the declared pair swapped (case kept). Upgrade when a header flag tells high from low.
 const extraSlots=(f?:Family)=>f?.video?.modelSlots?.filter(s=>!s.primary)??[];
 const slotFile=(m:LocalModel,id:string,f?:Family)=>{const manual=slotModels[id];if(manual&&manual!==m.name&&(models??[]).some(x=>x.name===manual&&x.category===m.category&&(!x.family||x.family===f?.id)))return manual;const [hi,lo]=f?.video?.modelSlots?.find(s=>s.id===id)?.namePair??[];if(!hi||!lo)return '';const low=m.name.replace(new RegExp(hi,'i'),x=>x===x.toUpperCase()?lo.toUpperCase():lo);return low!==m.name&&(models??[]).some(x=>x.name===low&&x.category===m.category)?low:'';};
 const missingSlots=(m:LocalModel,f?:Family)=>extraSlots(f).filter(s=>!slotFile(m,s.id,f)).map(s=>s.id);
 // Unknown checkpoints stay usable (self-contained loader, like SwarmUI); everything else must be a known family with a recipe for the pipeline.
 const blocked=(m:LocalModel,p:Pipeline):string=>{
 if(m.metadataError)return 'modelMeta.invalid';
 const inspection=checkModel(m);
 if(inspection.compatibility==='blocked'&&!(m.misplacedAllInOne&&inspection.reasons.every(r=>r.code==='component')))return `modelCheck.reason.${inspection.reasons[0]?.code??'conflict'}`;
 if(!supportedModelFormat(m))return 'modelMeta.format';
 // LoRA on a quantized base needs execution proof per pipeline; not advertised.
 const f=familyOf(m);
 if(/\.gguf$/i.test(m.name)&&loras.some(l=>l.enabled!==false&&((l.enabled===true&&m.name===checkpointPref)||!(models??[]).some(a=>a.category==='loras'&&a.name===l.name&&f&&a.family&&a.family!==(f.loraFamily??f.id)))))return 'studio.run.gguf.lora';
 if(isGguf(m.name)&&(!f||f.loader!=='diffusion'))return f?'studio.run.gguf.checkpoint':'studio.run.family.unknown';
 if(!f)return m.category==='checkpoints'&&(p==='t2i'||p==='i2i')?'':'studio.run.family.unknown';
 if(aceMusicProfile(f.id)?.version==='1.0'&&m.category!=='checkpoints')return 'studio.run.family.checkpointFolder';
 if(f.loader==='diffusion'&&m.category==='checkpoints'&&!aceMusicProfile(f.id))return 'studio.run.family.diffusionFolder';
 if(f.loader==='checkpoint'&&m.category!=='checkpoints')return 'studio.run.family.checkpointFolder';
 if(!f.pipelines.includes(p))return 'studio.run.pipe.noRecipe';
 // Missing companions block Run, not model selection: users must be able to open their pickers.
 if(videoPipelines.includes(p)&&missingSlots(m,f).length)return 'studio.run.family.noEncoder';
 return '';
 };
 const allModels=(models??[]).filter(m=>modelCategories.includes(m.category)).sort(byName);
 useEffect(()=>{onSamAvailability?.(sam.unavailable);},[sam.unavailable,onSamAvailability]);
 // A wizard hand-over replaces the draft and the plan in force, so none may arrive while Generate runs a plan, between its steps
 // too. `preparingStep`: the step Run next or Run all is preparing, before its job exists, and whose plan it is.
 const preparingStep=useRef<'movie'|'user'|null>(null);
 // A wizard run without a plan (a picture, a clip, a grid cell, a Movie Maker scene or track): the next hand-over would take its
 // reports away, so it counts from its own hand-over (held here by number) until its last report.
 const [heldRun,setHeldRun]=useState<{n:number;kind:'movie'|'grid'|'wizard'}>();
 const runEnded=(n:number)=>setHeldRun(held=>held?.n===n?undefined:held);
 const planStepsRunning=autoPlan||resolving||!!planRun.current||preparingStep.current!==null;
 const userPlanRunning=!moviePlan&&planStepsRunning;
 // Media sorting also serves the References picker while a model dock is active.
 const sort=sortPref;
 const [folders,setFolders]=useState<Record<string,string>>({});const folder=folders[dockTab]??'';
 const [bulkAnchorPath,setBulkAnchorPath]=useState('');
 const [bulkSelecting,setBulkSelecting]=useState(false),[bulkPaths,setBulkPaths]=useState<Set<string>>(new Set()),[bulkFamilyOpen,setBulkFamilyOpen]=useState(false);
 useEffect(()=>{setBulkSelecting(false);setBulkPaths(new Set());setBulkAnchorPath('');setBulkFamilyOpen(false);},[dockTab,modelsDir]);
 const toggleBulkPath=(path:string)=>{const next=new Set(bulkPaths);if(next.has(path))next.delete(path);else next.add(path);setBulkPaths(next);setBulkAnchorPath(next.has(path)?path:[...next].at(-1)??'');};
 const [favoriteViews,setFavoriteViews]=useState<Record<string,boolean>>({});const favoriteView=!!favoriteViews[dockTab];
 const [hiddenByDock,setHiddenByDock]=usePref<HiddenModelFolders>('studio.dock.hiddenFolders',{},validHiddenModelFolders);const hiddenFolderKey=`${modelsDir??endpoint}:${dockTab}`;const hiddenFolders=hiddenByDock[hiddenFolderKey]??[];
 const match=(m:LocalModel)=>(favoriteView||!modelFolderHidden(m.name,hiddenFolders))&&(!folder||m.name.replace(/\\/g,'/').startsWith(folder+'/'))&&m.name.toLowerCase().includes(query.trim().toLowerCase());
 // The same folder tree is used by Library and both Studio model docks.
 const folderTree=(list:LocalModel[])=><div className="studio-model-sidebar"><button type="button" className="studio-favorite-entry" data-studio-favorites disabled={!list.some(m=>m.path)} aria-current={favoriteView?'page':undefined} onClick={()=>{setFavoriteViews(old=>({...old,[dockTab]:true}));setFolders(old=>({...old,[dockTab]:''}));setQuery('');}}><span aria-hidden="true">★</span>{t('library.favorites')}<small>{(dockTab==='models'?allModels:allLoraModels).filter(m=>isFavorite(m.path)).length}</small></button><ModelFolderTree names={list.map(m=>m.name)} selected={favoriteView?'favorites://':folder} onSelect={path=>{setFavoriteViews(old=>({...old,[dockTab]:false}));setFolders(old=>({...old,[dockTab]:path}));}} storageKey={`studio:${modelsDir??endpoint}:${dockTab}`} rootLabel={t(`studio.run.dock.${dockTab}`)} hiddenFolders={hiddenFolders} onToggleHidden={path=>setHiddenByDock(old=>({...old,[hiddenFolderKey]:(old[hiddenFolderKey]??[]).includes(path)?(old[hiddenFolderKey]??[]).filter(p=>p!==path):[...old[hiddenFolderKey]??[],path]}))}/></div>;
 const [modelTileLimit,setModelTileLimit]=useState(60);
 useEffect(()=>setModelTileLimit(60),[dockTab,folder,query,modelSort,viewAllModels,hideOtherLoraFamilies,backendOnlyView]);
 const visibleModelTiles=(list:LocalModel[])=>sortModels(list.filter(match),modelSort,modelUsage,shuffleSeed).slice(0,modelTileLimit);
 const moreModelTiles=(list:LocalModel[])=>list.filter(match).length>modelTileLimit&&(viewAllModels?<ModelAutoLoad onMore={()=>setModelTileLimit(n=>n+60)}/>:<button type="button" className="library-load-more" onClick={()=>setModelTileLimit(n=>n+60)}>{t('library.loadMore',{count:Math.min(60,list.filter(match).length-modelTileLimit)})}</button>);
 // ComfyUI's LoadImage reads its input folder, and its output folder through the `name [output]` annotation (resolved and contained by ComfyUI).
 const under=(item:MediaItem|null,root?:string)=>item?.media==='image'&&item.path&&root?relativeMediaPath(item.path,root):'';
 // The overview names the picture only; the full ComfyUI name (folders, `[output]`) stays in the tooltip.
 const fileName=(name:string)=>(name.replace(/ \[output\]$/,'').split('/').pop()??name);
 const comfyName=(item:MediaItem|null)=>under(item,roots.input)||(under(item,outputDir)&&`${under(item,outputDir)} [output]`);
 const projectInput=project?.input?.path===media?.path?project?.input:null;
 // A Dark Wizards picture to edit may live outside the ComfyUI input/output folders; like a project input it is uploaded at Run.
 const [wizardPicture,setWizardPicture]=useState<{path:string;name:string}|null>(null);
 const wizardInput=!projectInput&&media?.path&&wizardPicture?.path===media.path&&!comfyName(media)?wizardPicture:null;
 const inputImage=comfyName(media)||(projectInput?projectInput.id+'.png':wizardInput?wizardInput.name:'');
 // Extra images pasted onto the source (SwarmUI editor image layers), in source pixels; they belong to one source.
 const [layers,setLayers]=useState<ImageLayer[]>([]);
 const [editorSnapshot,setEditorSnapshot]=useState<EditorSnapshot>();
 // Explicit selections belong to the currently selected backend namespace and
 // input root. A context change invalidates them; returning does not rebind them.
 useLayoutEffect(()=>{
  if(!historyDraft||historySelectionContext===historyInputContext)return;
  setHistorySelectionContext(historyInputContext);setHistorySourceSelected(false);
  sourceEpoch.current++;setEditorSnapshot(undefined);setMedia(null);setMediaSize(null);setLayers([]);setMasked(false);setLastFrame(null);
  setMusicSource(null);setSourceVideo(null);
  setImageRefs(values=>values.map(ref=>({...ref,item:{name:ref.item.name,media:'image',src:''}})));
 },[historyDraft,historySelectionContext,historyInputContext]);
 // Image pipelines stay clickable without an input; the missing picture only greys Run and names what to pick.
// A chip whose pipeline the remembered model cannot run picks the first compatible model (with its family defaults).
 const why=(id:Pipeline):string=>!allModels.some(m=>!blocked(m,id))?(id==='t2i'||id==='i2i'?'studio.run.noModels':'studio.run.pipe.noRecipe'):'';
 const pipeline:Pipeline=pipelinePref;
 // What the pipeline still needs picked: an image (i2i/i2v), a video (v2v) or at least one reference (ref2v).
 const mediaPipeline=!pipeline.startsWith('t2');
 const isVideo=videoPipelines.includes(pipeline);
 const isMusic=isMusicPipeline(pipeline);
 // First/last-frame controls belong to text/image-to-video; H3 continuity supports every video pipeline.
 const frameVideo=isVideo;
 const aspect=aspectPref==='auto'&&!mediaPipeline?'1:1':aspectPref;
 // Remembered picks are only valid while the folder still holds them and they fit the pipeline.
 /** The one Image pipeline accepts a model that can do text-to-image or editing. */
 const modeBlocked=(m:LocalModel,p:Pipeline)=>isImagePipe(p)?blocked(m,'t2i')&&blocked(m,'i2i'):videoPipelines.includes(p)?videoPipelines.map(v=>blocked(m,v as Pipeline)).every(Boolean)?blocked(m,p):'':isMusicPipeline(p)?blocked(m,'t2m')&&blocked(m,'cover'):blocked(m,p);
 const pipeBlocked=(m:LocalModel)=>modeBlocked(m,pipeline);
 const usable=allModels.filter(m=>!pipeBlocked(m));
 const model=checkpointPref?(modelIdentity?usable.find(m=>m.name===checkpointPref&&identity(m)===modelIdentity):usable.find(m=>m.name===checkpointPref)):usable[0];
 const checkpoint=model?.name??'';
 const savedModel=allModels.find(m=>m.name===checkpointPref&&(!modelIdentity||identity(m)===modelIdentity));
 const unavailableModelReason=checkpointPref&&!model?(savedModel?t(pipeBlocked(savedModel)):t(models?'studio.run.fileGone':'studio.quick.unavailable',{name:checkpointPref,names:checkpointPref})):'';
 // Issue #68: a listed file no pipeline can run is named with its reason in the picker instead of vanishing (the saved pick already shows its own reason).
 const notOffered=allModels.filter(m=>!(unavailableModelReason&&m===savedModel)&&pipelines.every(p=>blocked(m,p)));
 const family=familyOf(model);
 const variantId=model?.family?modelVariant(model.family,model.name)?.id:undefined;
 const variantLabel=variantId==='dmd-turbo'?t('studio.run.model.variant.dmdTurbo'):variantId==='rapid'?t('studio.run.model.variant.rapid'):'';
 const h3Image=pipeline==='i2i'&&family?.id==='minimax-h3';
 const imagePost=!isMusic&&!isVideo&&!h3Image&&post;
 const videoSource=sourceVideo??(!beginner&&pipeline==='v2v'&&media?.media==='video'?media:null);
 const inputPreview=media??(isVideo?videoSource:null);
 const mediaBlob=useBlobSrc(inputPreview?.src,native&&inputPreview?.media!=='image'&&!linuxVideo);
 const resolution=resolutionPref==='model'&&!family?.defaults?'fixed':resolutionPref;
 /** Width and height are typed, not derived from the aspect. */
 const sized=resolution==='fixed'||resolution==='exact';
 const aceProfile=isMusic?aceMusicProfile(family?.id):undefined;
 const flashFamily=family?.id==='ace-music-flash';
 const aceSplit=!!aceProfile&&model?.category!=='checkpoints';
 const split=aceProfile&&!aceSplit?null:parts(family);
 const referenceMethod=(pipeline==='t2i'||pipeline==='i2i')?family?.imagePrompting:undefined;
 const revisionOk=referenceMethod==='revision';
 const refMax=nativeImageReferenceLimit(referenceMethod);
 /** H3 numbers references after the edited picture (`<Picture 1>`). */
 const h3Refs=referenceMethod==='minimax-h3';
 const imageRefsButton=!!referenceMethod&&!isVideo&&!isMusic;
 const refTag=(i:number)=>h3Refs?i+2:i+1;
 const qwenRefs=referenceMethod==='qwen-image-2.1'&&imageRefs.length>0;
 const promptEncoder=imageRefs.length&&referenceMethod&&referenceMethod!=='revision'?(family?.condNode?family.condNode.node:nativeImageReferenceEncoders[referenceMethod]):'CLIPTextEncode';
 const validReference=(item:MediaItem|null):item is MediaItem&{path:string}=>!!item&&item.media==='image'&&typeof item.path==='string'&&!item.path.includes('\0')&&/^(?:\/|[A-Za-z]:[\\/]|\\\\)/.test(item.path);
 const promptImage=(dt:DataTransfer)=>draggedItem(dt)??droppedImage(dt);
 const restoredReferenceMethod=historyDraft&&isImageIntent(historyDraft.intent)?historyDraft.intent.imageReference?'revision':historyDraft.intent.nativeImageReference?.method:undefined;
 const historyReferenceCompatible=!!historyDraft&&!!referenceMethod&&(!restoredReferenceMethod||referenceMethod===restoredReferenceMethod);
 const replaceHistoryReference=(index:number,item:MediaItem|null)=>{
  if(!historyReferenceCompatible||historySelectionContext!==historyInputContext||!validReference(item))return;
  // This explicit Media choice is a new authoring input, not inferred identity.
  setImageRefs(values=>values.map((ref,i)=>i===index?{...ref,item:{...item}}:ref));
 };
 const recommended=family?{textEncoders:componentFiles(models??[],family,'textEncoders'),vaes:componentFiles(models??[],family,'vaes'),audioVaes:componentFiles(models??[],family,'audioVaes'),textProjections:componentFiles(models??[],family,'textProjections')}:null;
 const textEncoder=textEncoderPref||recommended?.textEncoders[0]||'';
 const dualClip=family?.clip?.loader==='dual';
 const recommendedSecond=dualClip?componentFilesNamed(models??[],family?.clip?.encoders?.[1]?[family.clip.encoders[1]]:[]):[];
 const textEncoder2=textEncoder2Pref||recommendedSecond[0]||'';
 const vae=vaePref||recommended?.vaes[0]||'';
 const videoFamily=family?.video?(family.video.intentFamily??family.id) as VideoFamily:undefined;
 // Bounded-stream families where the Studio path works end to end: MiniMax H3 (latent-upscale/regenerate
 // scope), LTX and Wan (any full-timeline row). HyperFlow is deliberately excluded - Studio injects no
 // latent-upscale for it (the injection gates on exact 'minimax-h3') while the backend stream path
 // requires one, so a Studio HyperFlow stream row could never compile; the Agent API door still admits it.
 const streamVideoFamily=isVideo&&(videoFamily==='minimax-h3'||videoFamily==='ltx-2'||videoFamily==='wan');
 // H3 picture edits reuse the H3 video latent upscale; the node refuses masked latents, so Inpaint has none.
 const h3MaskedEdit=pipeline==='i2i'&&family?.id==='minimax-h3'&&edit==='inpaint';
 const latent=(isVideo||(pipeline==='i2i'&&family?.id==='minimax-h3'&&!h3MaskedEdit))&&(videoFamily==='minimax-h3'||videoFamily==='ltx-2');
 const latentPref=videoFamily==='minimax-h3'?h3Latent:ltxLatent;
 const setLatentPref=videoFamily==='minimax-h3'?setH3Latent:setLtxLatent;
 const latentChoices=latentModels(videoFamily,choices);
 // The 2D H3 release (sharpness tiers, lower error on most scales) is the preferred default.
 const latentModel=latentPref.model||latentChoices.find(m=>/2d_conv/i.test(m))||latentChoices[0]||'';
 const latentSharpness=videoFamily==='minimax-h3'&&!!choices?.h3LatentSharpness&&/2d_conv/i.test(latentModel);
 const latentLowVram=videoFamily==='minimax-h3'&&!!choices?.h3LowVramTiling;
 // Overrides the installed pack cannot take are left out (sharpness: 2D only; join/references: pack 0.5.62); the defaults always go out.
 const latentAdvanced=h3LatentChanged(Object.fromEntries(Object.entries(latentPref.advanced??{}).filter(([k])=>(k!=='sharpness'||latentSharpness)&&(!['temporalJoin','tileReferences','weightResidency','maxResidentGb'].includes(k)||latentLowVram))) as H3LatentAdvanced);
 const latentEnabled=latent&&latentPref.enabled;
 // Options → Audio only: these runs save no picture, so a picture stage that is switched on neither runs nor blocks them.
 const audioOnly=isVideo&&isH3Video(videoFamily)&&!beginner /* its control is an Advanced one */?optionsPref.audioOnly??'':'';
 // Regenerate replaces the H3 video latent upscale; a stale pair of enabled prefs resolves to the classic upscale.
 // A picture edit runs the same node on the same latent (the compiler composes it after the sampler), so it is
 // offered there too; the node refuses a masked source latent, so Inpaint has neither — as with the latent upscale.
 const regenerateAvailable=videoFamily==='minimax-h3'&&(isVideo||(h3Image&&!h3MaskedEdit));
 // One home for the engaged arm: the switch only exists on an unmasked H3 picture edit, and a masked edit
 // never composes the Director (the compiler refuses ref2img beside a mask), so the wire follows this.
 const h3Director=h3Image&&!h3MaskedEdit&&h3Ref2Img;
 // A Director still has no strength dial: its scheduler is built at denoise 1, so the panel pins the
 // control rather than blocking Run, and the intent emits the value the graph is built at. Rows can only
 // exist while the switch is on - the toggle-off clears them and a history restore puts the switch back
 // when rows come with the draft - so the one engaged-arm predicate pins the schedule for both reasons.
 const denoisePinned=h3Director;
 // A masked edit composes no Director (the compiler refuses the switch beside a mask), so the lane
 // closes with it — and closing the lane clears the rows it closed, the switch's own toggle-off law.
 // Otherwise filled rows would sit hidden in state while the run silently emitted a stock `h3Edit`
 // without them: the one case the pane cannot express by refusing at the door, because the rows never
 // reach the intent to be refused in.
 useEffect(()=>{if(h3MaskedEdit&&imageRefmods.length)setImageRefmods([]);},[h3MaskedEdit]);
 const regenerateEnabled=regenerateAvailable&&regeneratePref.enabled&&!latentEnabled;
 // shortcut: name filter for the converted Open-H3-Regenerate-2K LoRA; upgrade to header metadata if converter names vary.
 const regenerateLoras=(choices?.loras??[]).filter(l=>/regenerat/i.test(l));
 const regenerateLora=regeneratePref.lora||regenerateLoras[0]||'';
 const regenerateOriginal=regeneratePref.target==='Original';
 const regenerateStart=regeneratePref.start??REGENERATE_DEFAULT_START;
 // Intent form: the full recipe sends nothing, 0 the legacy upscale-only denoise, anything between a start.
 const regenerateStrength:{start?:number;denoise?:number}=regenerateStart>=REGENERATE_FULL_START?{}:regenerateStart<=0?{denoise:0}:{start:regenerateStart};
 const regenerateRefineSteps=regenerateBlockSteps(regenerateStrength);
 const regenerateModel=regeneratePref.model||latentChoices.find(m=>/3d_conv/i.test(m))||latentChoices[0]||'';
 const regenerateSharpness=!regenerateOriginal&&/2d_conv/i.test(regenerateModel);
 const sharedSharpness=h3Latent.advanced?.sharpness??1;
 // One recipe for both arms: a film and a picture send the SAME block to the SAME node, so the still
 // cannot drift from the video words. The Post-process leg (`only`) never carries it, as with the plain upscale.
 const learnedUpscale=():H3LatentUpscale=>({model:latentModel,scale:latentPref.scale,steps:latentPref.steps,denoise:latentPref.denoise,...(latentAdvanced?{advanced:latentAdvanced}:{})});
 const regenerateUpscale=():H3RegenerateUpscale=>({model:regenerateOriginal?'interpolation':regenerateModel,regenerate:{lora:regenerateLora,target:regeneratePref.target,...((regeneratePref.strength??1)===1?{}:{strength:regeneratePref.strength}),...regenerateStrength,...(regenerateSharpness&&sharedSharpness!==1?{sharpness:sharedSharpness}:{}),...(regeneratePref.spatialTiling?{}:{spatialTiling:false}),...(regeneratePref.temporalChunking===false?{temporalChunking:false}:{})}});
 const latentNodes=[...(isVideo&&!(streamVideoFamily&&streamDecode)?['DEAS_VideoPostprocessGate']:[]),...(videoFamily==='minimax-h3'?['DaSiWaH3TiledUpscale']:['LatentUpscaleModelLoader','LTXVLatentUpsampler'])];
 useEffect(()=>setSourceRebound(false),[endpoint,userPlan.source?.clipId,userPlan.session]); // not the endpoint: re-attaching the source is what sets the note
 useEffect(()=>{setLatentDownload(null);},[videoFamily,isVideo,planVisible]);
 // The backend may still be booting, or optional models were added since the last probe: re-read when their controls open.
 // Re-read on every open: files placed into model folders after the first read must appear without a restart.
 useEffect(()=>{if((dockTab==='post'||dockTab==='options')&&native&&endpoint.trim())void refreshChoices(false);},[dockTab,native,endpoint,refreshChoices]);
 // Before the capability probe answers, `latentChoices` is empty: that is "backend pending", not a missing model.
 const latentProblems=!latentEnabled?[]:[...(!choices?[]:[...latentNodes.filter(n=>!choices.nodes.includes(n)),...(!latentChoices.includes(latentModel)?[t('studio.run.latent.missing',{name:latentModel||t('studio.run.latent.model')})]:[])]),...(!(videoFamily==='ltx-2'?latentPref.scale===2:latentPref.scale>=1&&latentPref.scale<=8&&Number.isInteger(latentPref.steps)&&latentPref.steps>=1&&latentPref.steps<=100&&latentPref.denoise>=0&&latentPref.denoise<=1)?[t('studio.run.latent.invalid')]:[])];
 // H3 keeps its Director continuity; LTX 2.x pins the source checkpoint's latent tail (DaSiWa LTX Continuity nodes, one pass, full timeline).
 const continuityH3=isH3Video(videoFamily)&&isVideo;
 const continuityLtx=videoFamily==='ltx-2'&&isVideo;
 // `of` names a plan: a movie hand-over's number, or null for the user's own.
 const planOf=(ltx:boolean,of:number|null)=>of===null?(ltx?ltxPlan:userPlan):movie.planOf(of);
 const setPlanOf=(ltx:boolean,v:ContinuityPlan|((p:ContinuityPlan)=>ContinuityPlan),of:number|null)=>{if(of!==null)movie.updatePlan(v,of);else if(ltx)setLtxPlan(v);else setUserPlan(v);};
 const plan=moviePlan?.plan??(continuityLtx?ltxPlan:userPlan);
 const setPlan=(v:ContinuityPlan|((p:ContinuityPlan)=>ContinuityPlan))=>setPlanOf(continuityLtx,v,moviePlan?.n??null);
 const continuityAvailable=continuityH3||continuityLtx;
 const continuityOn=continuityAvailable&&plan.enabled===true;
 const continuityReferences=pipeline==='v2v'||pipeline==='ref2v';
 const continuationWithoutReferences=continuityH3&&continuityReferences&&!!nextStep(plan)?.continuity.sourceId&&!plan.useReferences;
 useEffect(()=>{if(!continuityAvailable||planVisible)setContinuityOpen(false);},[continuityAvailable,planVisible]);
 const lastOnly=isVideo&&!!media&&lastOnlySrc===media.src&&lastFrame?.src===media.src;
 const firstFrame=isVideo&&!lastOnly&&media?.media==='image'?media:null;
 const videoModeName=isH3Video(videoFamily)?pipeline==='ref2v'||pipeline==='v2v'?'REF2VA':firstFrame&&lastFrame?'FL2VA':firstFrame?'I2VA':lastFrame?'L2VA':'T2VA':t(`studio.run.pipe.${pipeline}`);
 const needsInput=(pipeline==='i2i'||pipeline==='i2v')&&!inputImage&&!(isVideo&&(firstFrame?.path||(lastFrame?.path&&family?.video?.lastAlone)))?'studio.run.pipe.needsInput'
  :isMusic&&(pipeline==='cover'||musicSource)&&model&&blocked(model,'cover')?blocked(model,'cover')
  :pipeline==='cover'&&!musicSource?.path?'studio.music.needsSource'
  :pipeline==='v2v'&&!videoSource?.path?'studio.run.pipe.needsVideo'
  :pipeline==='ref2v'&&!refs.length&&!(isH3Video(videoFamily)&&refmods.length)?'studio.run.pipe.needsRefs'
  :pipeline==='ref2v'&&videoFamily==='minimax-h3-hyperflow'&&refs.some(r=>r.item.media!=='image')?'studio.run.video.refImagesOnlyHyperflow'
  :isVideo&&((refmods.length&&!isH3Video(videoFamily))||(refs.length&&!family?.video?.roles.includes('reference'))||(sourceVideo&&!family?.video?.roles.includes('source')))?'studio.run.video.roles.unsupported'
  :isVideo&&refs.some(r=>!family?.video?.referenceMedia.includes(r.item.media as 'image'|'video'|'audio'))?'studio.run.video.roles.unsupported'
  :isVideo&&refs.length>(family?.video?.maxReferences??0)?'studio.run.video.refFull'
  :isVideo&&!family?.video?.mixReferences&&(refs.length||refmods.length)&&(media?.media==='image'||lastFrame)?'studio.run.video.roles.mixing'
  :isVideo&&(!family?.pipelines.includes('t2v')||lastFrame&&!family?.video?.lastAlone)&&!firstFrame?'studio.run.pipe.needsInput'
  :isVideo?refsProblem(refs):'';
 const fps=family?.video?.fixedFps?family.video.fps:video.fps;
 const frames=videoFamily?videoFrames(videoFamily,video.seconds,fps):0;
 const audioVae=video.audioVae||recommended?.audioVaes[0]||'';
 /** The spatial upscaler the picker shows: a run sends this same file, never an empty value the picker hides. */
 const spatialUpscaler=video.upscaler||choices?.latentUpscaleModels?.[0]||'';
 const faceRefineBlock:H3FaceRefineBlock={samCheckpoint:sam.checkpoint,prompt:faceRefine.prompt.trim()||submittedPrompts.positive,threshold:sam.threshold,maxObjects:sam.video.maxObjects,detectInterval:sam.video.detectInterval,...(isVideo&&sam.video.cuts?{sceneThreshold:sam.video.sceneThreshold}:{}),denoise:faceRefine.denoise,cropFactor:faceRefine.cropFactor,feather:faceRefine.feather,...(faceRefine.minFace!==undefined?{minFace:faceRefine.minFace}:{}),...(faceRefine.primaryOnly?{subjects:'primary' as const}:{})};
 const faceRefineMissing=choices?(h3Image?faceRefineStillNodes:faceRefineNodes).filter(node=>!choices.nodes.includes(node)):[];
 // Blockers shared by generation chaining and the explicit action (which also needs a source video).
 const faceRefineSetup=!native?t('studio.sam.native'):!endpoint.trim()?t('studio.samVideo.noBackend'):!choices?t('studio.sam.checking')
  :h3Image&&choices.faceRefineStill!==true?t('studio.faceRefine.stillUnavailable')
  :faceRefineMissing.length?t('studio.samVideo.core',{names:faceRefineMissing.join(', ')})
  :!sam.checkpoint||!sam.files.includes(sam.checkpoint)||!choices.checkpoints.includes(sam.checkpoint)?t('studio.sam.missingModel')
  :!isFaceRefineBlock(faceRefineBlock)?t('studio.faceRefine.invalid'):'';
 const faceRefineAutoUnavailable=faceRefineSetup;
 const faceRefineAutoEnabled=h3Image?imageFaceRefine:faceRefine.auto;
 const textProjection=video.textProjection||recommended?.textProjections[0]||'';
 // Family labels filter browsing only. Every explicitly selected, present LoRA enters the intent.
 const {allLoraModels,loraByName,backendOnlyCount}=useMemo(()=>{
  const rows=(models??[]).filter(m=>m.category==='loras');
  const byKey=new Map<string,LocalModel>();
  for(const model of rows){
   const key=backendModelNameKey(model.name);
   if(!byKey.has(key))byKey.set(key,model);
  }
  let backendOnlyCount=0;
  // These IDs are reported by ComfyUI. They never supply a host file path to Library actions.
  for(const name of native&&modelsDir?choices?.loras??[]:[]){
   const key=backendModelNameKey(name);
   const model={category:'loras',name,path:'',size:0,info:null};
   if(byKey.has(key)||!safeComfyModel(name)||!supportedLoraFormat(model))continue;
   byKey.set(key,model);
   rows.push(model);
   backendOnlyCount++;
  }
  rows.sort((a,b)=>a.name.localeCompare(b.name));
  return {allLoraModels:rows,loraByName:byKey,backendOnlyCount};
 },[models,native,modelsDir,choices?.loras]);
 const loraMatchesFamily=(m:LocalModel)=>!family||!m.family||m.family===(family.loraFamily??family.id);
 const loraModels=allLoraModels.filter(loraMatchesFamily);
 const {isFavorite,toggleFavorite,setFavorites,error:favoriteError}=useModelOrganization();
 // Experimental Dial Rack rows steer a MiniMax H3 video generation, or an image of a family that declares dials (MOSS-Image, Krea 2; a list
 // each, constant strengths only); elsewhere the saved rows stay inert, like De-rope.
 const imageDialModel=isVideo||isMusic?undefined:imageDialFamilies[family?.id??''];
 const dialModel=imageDialModel??DIAL_FAMILY_H3;
 const dialsHere=(!beginner||sceneRack&&isVideo)&&(!!imageDialModel||isVideo&&isH3Video(videoFamily));
 const dialList=imageDialModel?imageDials[family!.id]??noDials:dialRows;
 const setDialList=(next:DialRow[])=>{if(imageDialModel)setImageDials(old=>({...old,[family!.id]:next}));else {ownDials.current=null;setDialRows(next);}};
 const dials=dialsHere?dialList:noDials;
 const showDials=dialsHere&&dialsOpen&&!planVisible;
 useEffect(()=>{
  if(!showDials){setDialsOpen(false);setRackOpen(false);setDialPresetsOpen(false);return;}
  const dialog=dialsDialog.current!;
  dialog.showModal();dialsClose.current?.focus();
  return()=>{if(dialog.open)dialog.close();};
 },[showDials]);
 // The backend's LoRA list is what the native prerequisite check compares against; the library scan stands in while it is unread.
 const dialListed=choices?.loras?choices.loras.map(dialName):models?allLoraModels.map(m=>dialName(m.name)):undefined;
 const dialBlock=dialGate({supported:dialsHere,nodes:choices?.nodes});
 // The dial files' own info (side labels, useful and overcook strengths, notes): read from the pack's catalog when Dials opens
 // on a backend that has the Dial Rack nodes. A failed read leaves the strip on its fallbacks.
 const dialInfo=useDialInfo(endpoint,native&&!!endpoint.trim()&&showDials&&!!choices?.nodes.includes(dialRackNode));
 // Dial files belong in Dials; the LoRA browser keeps only one that is already selected, so it can be removed. Which files those are:
 // the ones the pack's catalog lists once it was read (Dials was opened on this backend), every file inside loras/dials/
 // while it was not (`isPickerDial`).
 const dialCatalogRead=dialInfo.map?{map:dialInfo.map,partial:dialInfo.partial}:undefined;
 const browseBackendOnly=backendOnlyView&&!favoriteView&&!bulkSelecting;
 const pickerLora=(m:LocalModel)=>(!modelsDir||(!m.path)===browseBackendOnly)
  &&(!isPickerDial(m.name,dialCatalogRead)||loras.some(l=>backendModelNameKey(l.name)===backendModelNameKey(m.name)));
 const pickerLoraModels=allLoraModels.filter(pickerLora);
 const browsedLoraModels=favoriteView?pickerLoraModels.filter(m=>isFavorite(m.path)):hideOtherLoraFamilies&&!bulkSelecting?loraModels.filter(pickerLora):pickerLoraModels;
 const browsedModels=favoriteView?allModels.filter(m=>isFavorite(m.path)):allModels;
 const bulkMatching=(dockTab==='loras'?browsedLoraModels:browsedModels).filter(m=>match(m)&&familyEditable(m));
 const bulkTargets=(models??[]).filter(m=>bulkPaths.has(m.path)&&familyEditable(m));
 const bulkLabel=(m:LocalModel)=>familyOf(m)?.name??t('library.unclassified');
 const bulkAnchor=(models??[]).find(m=>m.path===(bulkPaths.has(bulkAnchorPath)?bulkAnchorPath:[...bulkPaths].at(-1)));
 // A custom schedule (Options tab text, else the model's own, e.g. Turbo) replaces steps/scheduler; image-to-image keeps its tail like AlignYourSteps does (round(steps·denoise) steps).
 const schedule=parseSigmas(optionsPref.sigmas??'')??family?.sigmas;
 const tail=(d:number)=>schedule&&schedule.slice(-(Math.max(1,Math.round((schedule.length-1)*d))+1));
 const sigmas=schedule&&(pipeline==='i2i'?tail(strength):schedule);
 // Unread lists keep the remembered model; native preparation rejects one the backend no longer lists.
 const upscaleModel=!choices||choices.upscaleModels?.includes(upscaleModelPref)?upscaleModelPref:'';
 // TVE post stages ride on every video pipeline; the chain is omitted when nothing is enabled.
 // De-rope re-renders a plain MiniMax H3 generation from its own latent (not HyperFlow, not TVE).
 const derope=videoFamily==='minimax-h3'?deropePref:defaultDerope;
 const videoPost=isVideo?withDerope(toVideoPost(tve,{relayMemorySaverAvailable:!choices||choices.nodes.includes('DaSiWa_RelayVSRMemorySaver')}),derope):undefined;
 // Image runs carry the SAME remembered TVE controls as `rtxPost` (owner ruling 2026-12-13: any image family,
 // any image mode); the still law has no chunkFrames and no video-only stages, and the build follows
 // the video arm's own node truth (absent choices = unknown, allowed).
 const rtxStill=(!isVideo&&!isMusic)&&rtxHardware(choices)&&(!choices||choices.nodes.includes('DaSiWa_RTX_UpscalerRefiner'))&&(tve.denoise||tve.deblur||tve.rtxUpscale)
  ?{...(tve.denoise?{denoise:tve.denoiseQuality}:{}),...(tve.deblur?{deblur:tve.deblurQuality}:{}),...(tve.rtxUpscale?{upscale:{mode:tve.rtxMode,quality:tve.rtxQuality,scale:tve.rtxScale}}:{})}
  :undefined;
 // Offered for adding: the dial files of the list, less those the pack's catalog says were made for another model family (the node refuses
 // them). Without a catalog every dial file is offered, as before.
 const dialFiles=dialCatalog(dialListed??[]).filter(f=>!dialOtherFamily(dialInfo.map?.[f],dialModel));
 const dialPipeline=imageDialModel?undefined:dialPipelineOf(videoModeName);
 // The lanes of the rack dialog: the clip the next job renders, or the whole Continuity piece when the plan starts it or continues a clip whose
 // frame count the plan holds (`plan.source.frames`, kept when the source is picked). Continued steps of a
 // reference pipeline carry `durationSeconds` (REF2VA, `buildVideoIntent`); the others are snapped from their frame count.
 const dialSpan=dialTimeline(frames,dialsHere&&continuityOn?plan:null,continuityReferences);
 // Time-curve refusals of the compiler, shown before Run. With Continuity on they are judged for the plan's next step.
 const dialNext=dialsHere&&continuityOn?nextStep(plan)?.continuity:undefined;
 const dialConflicts=dialCurveConflicts({rows:dials,steps,faceRefine:faceRefine.auto,tiledUpscale:latentEnabled,derope:!!videoPost?.derope,continued:!!dialNext?.sourceId,importedVideo:dialNext?.sourceKind==='video',pieceStartUnknown:dialSpan.basis==='planSource',...(dialSpan.basis==='planContinued'&&dialNext?.sourceId?{windowStart:dialSpan.window?dialSpan.window.start:null}:{}),noCurve:dialNoCurveNames(dialInfo.map),nodes:choices?.nodes});
 // A join's generated transitions sample their own window: not offered while a row with a time curve is on.
 // Regional prompt boxes: text to image on the families whose compiler path takes them. Elsewhere the rows are kept and not sent.
 const regionsHere=!beginner&&!isVideo&&!isMusic;
 const regionBlock=regionGate({family,editing:pipeline==='i2i',nodes:choices?.nodes});
 const regionRows=regionsHere&&(!regionBlock||regionBlock==='nodeMissing')?regions:noRegions;
 const regionsHeld=regionsHere&&(regionBlock==='family'||regionBlock==='mode')&&activeRegions(regions).length>0;
 useEffect(()=>{if(!regionsHere||planVisible)setRegionsOpen(false);},[regionsHere,planVisible]);
 const dialTransitionBlock=dialCurveConflicts({rows:dials,steps,transition:true}).includes('transition');
 const streamRequested=streamVideoFamily&&streamDecode;
 // P-02d: with a streamable TVE chain the control streams the processed output (one saver for every family).
 const streamPost=!!videoPost&&postStreamable(videoPost);
 const streamNode=streamPost?'DEAS_VideoPostStreamSave':videoFamily==='minimax-h3'?'DEAS_H3StreamVideoSave':family?.id==='ltx-2.5'?'DEAS_LTX25StreamVideoSave':videoFamily==='ltx-2'?'DEAS_LTXStreamVideoSave':'DEAS_WanStreamVideoSave';
 // H3 requires its latent upscale/regenerate unless a streamable chain is on; the segment exclusion is H3/LTX
 // (Wan has no continuity); the full-IMAGE and container exclusions are shared and the node name follows the path.
 const streamReason=!streamVideoFamily?'':
  isH3Video(videoFamily)&&!(latentEnabled||regenerateEnabled)&&!streamPost?t('studio.run.streamDecode.requires')
  :continuityOn&&plan.outputMode==='segment'&&(isH3Video(videoFamily)||videoFamily==='ltx-2')?t('studio.run.streamDecode.fullTimeline')
  :(videoPost&&!streamPost)||faceRefine.auto?t('studio.run.streamDecode.fullImage')
  :['Animated WebP','Animated AVIF'].includes(optionsPref.output?.container??'Auto')?t('studio.run.streamDecode.container')
  :choices&&!choices.nodes.includes(streamNode)?t('studio.run.streamDecode.nodeMissing',{node:streamNode}):'';
 // Explicit enables belong to this model draft; inherited selections keep family-filtered inactivity.
 const selectedLoras=loras.filter(l=>{
  const model=loraByName.get(backendModelNameKey(l.name));
  return l.enabled!==false&&(l.enabled===true||!model||loraMatchesFamily(model));
 });
 const activeLoras=selectedLoras.flatMap(({name,strength,target})=>{
  const model=loraByName.get(backendModelNameKey(name));
  // A slot `target` only rides the intent while a split-checkpoint family is selected;
  // single-model families keep the plain {name,strength} pair.
  return model?[target&&family?.video?.modelSlots?.length?{name:model.name,strength,target}:{name:model.name,strength}]:[];
 });
 const previousUses=useRef<Set<string>|null>(null);
 const appliedUsageModels=[...(model?[model]:[]),...activeLoras.flatMap(l=>{const m=loraByName.get(backendModelNameKey(l.name));return m?[m]:[];})];
 const appliedUsageKey=appliedUsageModels.map(modelUsageKey).join('\0');
 useEffect(()=>{if(!models){previousUses.current=null;return;}const next=new Set(appliedUsageModels.map(modelUsageKey));if(previousUses.current){for(const m of appliedUsageModels)if(!previousUses.current.has(modelUsageKey(m)))recordModelUse(m);}previousUses.current=next;},[models!==null,appliedUsageKey]);


 const beginnerLoraModels=loraModels.filter(m=>!!family&&m.family===(family.loraFamily??family.id)&&supportedLoraFormat(m)&&!m.metadataError&&!m.offline);
 const beginnerLoraDraft=useRef<BeginnerLoraDraft|null>(readPref('beginner.loras',null,isBeginnerLoraDraft));
 const changeBeginnerLoras=(next:BeginnerLora[])=>{if(!model)return;const allowed=new Set(beginnerLoraModels.map(m=>m.name));const before=new Set(loras.map(l=>l.name)),after=new Set(next.map(l=>l.name));rememberLoraStrengths(loras.filter(l=>!after.has(l.name)));const safe=next.filter(l=>allowed.has(l.name)).map(l=>before.has(l.name)?l:{...l,strength:rememberedStrength(l.name)});setLoras(safe);beginnerLoraDraft.current={model:identity(model),loras:safe};writePref('beginner.loras',beginnerLoraDraft.current);};

 const animaImage=!isVideo&&!isMusic&&family?.id==='anima';
 const animaLoraRequested=animaImage&&animaLoraRemap&&activeLoras.length>0;
 const animaLoraAvailable=choices?.nodes.includes(animaLoraNode)===true;
 const lyingSigmaActive=!isVideo&&!isMusic&&lyingSigma.factor!==0;
 const lyingSigmaCustom=!!sigmas||h3Image||!!(family as (Family&{sigmaNode?:string})|undefined)?.sigmaNode;
 const lyingSigmaIssue=lyingSigmaActive?lyingSigmaScheduleIssue(sampler,steps,pipeline==='i2i'?strength:1,lyingSigmaCustom):undefined;
 const lyingSigmaMissing=lyingSigmaActive&&choices?(lyingSigmaCustom?lyingSigmaSamplingNodes.slice(0,1):lyingSigmaSamplingNodes).filter(n=>!choices.nodes.includes(n)):[];
 const lyingSigmaUnavailable=lyingSigmaIssue?t(`studio.run.lyingSigma.${lyingSigmaIssue}`):lyingSigmaMissing.length?t('studio.run.lyingSigma.missing'):undefined;
 const speedKnown=isVideo&&speedFamilies.includes(family?.id??'');
 const options=runOptions(optionsPref,choices,speedKnown?family?.id:undefined);
 // Multi-pass (Options): LTX and music have none, which the card and the plan say; on other models a conflict blocks Run.
 const multiPref=optionsPref.multiPass??defaultMultiPass;
 const multiPassNone=isMusic?t('studio.run.multiPass.music'):videoFamily==='ltx-2'?t('studio.run.multiPass.ltx'):'';
 const multiPassSetting=multiPassBlock(multiPref,{steps,schedule:isVideo||h3Image?undefined:schedule,stored:isVideo&&!!family?.videoSigmaNode});
 const multiPassOn=multiPref.enabled&&!multiPassNone&&!beginner;
 const wanShare=Math.floor((1-video.refinerStep/steps)*100+1e-6)/100;
 const multiPassGate=isVideo?'DEAS_VideoPostprocessGate':'DEAS_ImagePostprocessGate';
 const multiPassProblem=!multiPassOn||audioOnly?''
  :isVideo&&isH3Video(videoFamily)&&continuityOn?t('studio.run.multiPass.continuity')
  :videoFamily==='minimax-h3'&&isVideo&&keepDraft&&!(optionsPref.output?.container??'').startsWith('Animated')?t('studio.run.multiPass.draft')
  :videoFamily==='wan'&&isVideo&&multiPref.denoise>wanShare?t('studio.run.multiPass.wanDenoise',{max:String(wanShare)})
  :videoFamily==='wan'&&isVideo&&streamRequested&&!videoPost?t('studio.run.multiPass.wanStream')
  :choices&&!choices.nodes.includes(multiPassGate)?t('studio.run.multiPass.gateMissing'):'';
 const audioOnlyProblem=audioOnly&&continuityOn?t('studio.run.opt.audioOnly.continuity'):'';
 const moss=family?.id==='moss-image';
 const mossIssues:{name:string;reset:()=>void}[]=!moss?[]:[
  ...(['attention','cache','compile','vae','sigmas'] as const).filter(k=>k==='vae'?optionsPref.vae==='tiled':!!optionsPref[k]?.trim()).map(k=>({name:t(`studio.run.opt.${k}`),reset:()=>setOptions({...optionsPref,[k]:defaultOptions[k]})})),
  ...(pipeline==='i2i'&&visibleImages(layers).length?[{name:t('studio.editor.layers'),reset:()=>setLayers(layers.map(l=>({...l,visible:false})))}]:[]),
  ...(pipeline==='i2i'&&inputScaling==='pad'?[{name:t('studio.run.resolution.scaling'),reset:()=>setInputScaling('off')}]:[]),
 ];
 // Music omits every image/video dependency; only the YuE2 graph's own nodes, choices and the cover encoder matter.
 const musicEncoders=choices?.audioEncoders??[];
 const musicEncoder=musicEncoderPref||musicEncoders[0]||'';
 const musicNodes=flashFamily?['TextEncodeAceMusicFlash','EmptyAceMusicFlashLatentAudio','ConditioningZeroOut','VAEDecodeAudio','SaveAudioAdvanced',...(flash.abc?['AceMusicFlashGenerateABC']:[])]:aceProfile?['KSampler','ConditioningZeroOut','VAEDecodeAudio','SaveAudioAdvanced',...(aceProfile.version==='1.0'?['TextEncodeAceStepAudio','EmptyAceStepLatentAudio','ModelSamplingSD3','LatentOperationTonemapReinhard','LatentApplyOperationCFG']:['TextEncodeAceStepAudio1.5','EmptyAceStep1.5LatentAudio','ModelSamplingAuraFlow']),...(aceSplit?['UNETLoader','DualCLIPLoader','VAELoader']:['CheckpointLoaderSimple']),...(activeLoras.length?['LoraLoaderModelOnly']:[])]:['YuE2GenerateMusic','EmptyYuE2LatentAudio','VAEDecodeAudio','SaveAudioAdvanced','ConditioningZeroOut',...(split?['UNETLoader','CLIPLoader','VAELoader']:[]),...(pipeline==='cover'?['LoadAudio','AudioEncoderLoader','SheetSage2AudioToABC']:musicPlanning==='off'?[]:['YuE2GenerateABC'])];
 // YuE2 from separate files: the picked model is the diffusion model, encoder and VAE are their own picks.
 const yueSplit=isMusic&&!aceProfile&&!flashFamily?split:null;
 // An empty Style is an unfinished draft, not an incompatible dependency: it blocks Run without the dependency warning.
 const musicNeedsStyle=isMusic&&!musicStyle.trim();
 // No backend capabilities yet (starting, stopped, unreachable): one calm notice and a disabled Run, never dependency warnings.
 const backendPending=native&&!choices;
 // What the video post chain lacks: its own settings, then nodes and files the backend does not list. A saved draft's finish has the same needs.
 const postSetupGaps:string[]=[
  ...(isVideo&&((tve.frameGen&&tve.engine==='rife'&&!tve.rifeModel)||(tve.loop&&tve.loopBackend==='rife'&&!tve.loopModel))?[t('studio.tve.post.needsRifeModel')]:[]),
  ...(isVideo&&derope.enabled&&derope.mode==='turbo'&&!derope.lora?[t('studio.run.derope.needsLora')]:[]),
  ...(isVideo&&!rtxHardware(choices)&&usesRtx({...defaultTve,...tve})?[t('studio.tve.post.rtxHardwareOff')]:[]),
  // An enabled RelayVSR stage that cannot run blocks Run with its reason (missing node, files or an upscaler conflict).
  ...(isVideo&&relayIssue({...defaultTve,...tve},choices)?[t(`studio.tve.post.relayIssue.${relayIssue({...defaultTve,...tve},choices)}`)]:[]),
 ];
 const postMissing:string[]=[
  ...(isVideo&&videoPost&&choices?[...(videoPost.upscaleModel&&!choices.upscaleModels?.includes(videoPost.upscaleModel)?[videoPost.upscaleModel]:[]),
   ...(videoPost.rtx&&!choices.nodes.includes('DaSiWa_RTX_UpscalerRefiner')?['DaSiWa_RTX_UpscalerRefiner']:[]),
   ...(videoPost.frameGeneration?.engine==='rtx'&&!choices.nodes.includes('DaSiWa_RTX_FrameGeneration')?['DaSiWa_RTX_FrameGeneration']:[]),
   ...(videoPost.frameGeneration?.engine==='rife'&&!choices.frameInterpolationModels?.includes(videoPost.frameGeneration.model)?[videoPost.frameGeneration.model]:[]),
   ...(videoPost.loop&&!choices.nodes.includes('DaSiWa_SeamlessLoop')?['DaSiWa_SeamlessLoop']:[]),
   ...(videoPost.derope?.keepBackground&&!choices.deropeKeepBackground?[t('studio.run.derope.keepBackgroundMissing')]:[]),
   ...(videoPost.derope?deropeNodes.filter(n=>!choices.nodes.includes(n)):[]),
   ...(videoPost.derope?.lora&&!choices.loras?.includes(videoPost.derope.lora)?[videoPost.derope.lora]:[]),
   ...(videoPost.loop?.backend==='rife'&&videoPost.loop.model&&!choices.frameInterpolationModels?.includes(videoPost.loop.model)?[videoPost.loop.model]:[])]:[]),
 ];
 // A LoRA in DEAS's index that the backend does not list would only fail after Run.
 const backendLoraNames=useMemo(()=>choices?.loras?new Set(choices.loras.map(backendModelNameKey)):null,[choices?.loras]);
 const unlistedLoras=backendLoraNames?selectedLoras.filter(l=>loraByName.has(backendModelNameKey(l.name))&&!backendLoraNames.has(backendModelNameKey(l.name))):[];
 const unavailable=isMusic?[
  ...(aceSplit&&split?[...(!split.encoders.includes(textEncoder)?[textEncoder||t('studio.run.textEncoder')]:[]),...(!textEncoder2||textEncoder===textEncoder2||!split.encoders.includes(textEncoder2)?[textEncoder2||t('studio.run.textEncoder2')]:[]),...(!split.vaes.includes(vae)?[vae||t('studio.run.vae')]:[])]:[]),
  ...(yueSplit?[...(!yueSplit.encoders.includes(textEncoder)?[textEncoder||t('studio.run.textEncoder')]:[]),...(!yueSplit.vaes.includes(vae)?[vae||t('studio.run.vae')]:[]),
   ...(!choices?[]:[...(!choices.diffusionModels?.includes(checkpoint)?[checkpoint]:[]),...(textEncoder&&!choices.textEncoders?.includes(textEncoder)?[textEncoder]:[]),...(vae&&!choices.vaes?.includes(vae)?[vae]:[]),...(!choices.clipTypes?.includes('yue2')?['CLIPLoader: yue2']:[])])]:[]),
  ...(!choices?[]:[...(aceProfile?(aceSplit?[...(!choices.diffusionModels?.includes(checkpoint)?[checkpoint]:[]),...(!choices.dualTextEncoders?.includes(textEncoder)||!choices.dualTextEncoders?.includes(textEncoder2)?[t('studio.components.title')]:[]),...(!choices.dualClipTypes?.includes('ace')?['DualCLIPLoader: ace']:[]),...(!choices.vaes?.includes(vae)?[vae||t('studio.run.vae')]:[])]:!choices.checkpoints.includes(checkpoint)?[checkpoint]:[]):[]),...musicNodes.filter(n=>!choices.nodes.includes(n)),...(!choices.samplers.includes(sampler)?[sampler]:[]),...(!choices.schedulers.includes(scheduler)?[scheduler]:[]),
   ...(pipeline==='cover'&&!musicEncoders.includes(musicEncoder)?[musicEncoder||t('studio.music.needsEncoder')]:[])]),
 ]:[
  ...(activeLoras.length>maxRunLoras?[t('studio.run.loras.limit',{count:String(activeLoras.length),max:String(maxRunLoras)})]:[]),
  ...(audioOnly?[]:latentProblems),
  ...imageRefs.filter(r=>!r.item.path).map(r=>t('studio.history.missingInput',{name:r.item.name})),
  ...refs.filter(r=>!r.item.path).map(r=>t('studio.history.missingInput',{name:r.item.name})),
  ...mossIssues.map(i=>t('studio.run.moss.plain',{name:i.name})),
  ...(imageRefs.length&&!referenceMethod?[t('studio.run.reference.inactive')]:[]),
  ...(imageRefs.length&&referenceMethod?(!choices?[]:(revisionOk?['CLIPVisionLoader','LoadImage','CLIPVisionEncode','unCLIPConditioning']:[promptEncoder,'LoadImage',...(qwenRefs?['ImageScale']:[])]).filter(n=>!choices.nodes.includes(n))):[]),
  ...((models||choices)?selectedLoras.filter(l=>!loraByName.has(backendModelNameKey(l.name))).map(l=>models?t('studio.run.fileGone',{name:`LoRA: ${l.name}`}):`LoRA: ${l.name}`):[]),
  ...unlistedLoras.map(l=>`${t('modelCheck.reason.missingModel')}: LoRA: ${l.name}`),
 ...allLoraModels.filter(m=>(checkLoraForExecution(m).compatibility==='blocked'||!supportedLoraFormat(m))&&selectedLoras.some(l=>backendModelNameKey(l.name)===backendModelNameKey(m.name))).map(m=>`${checkLoraForExecution(m).compatibility==='blocked'?modelCheckText(checkLoraForExecution(m),t):t('modelMeta.format')} LoRA: ${m.name}`),
  ...(split&&!split.encoders.includes(textEncoder)?[textEncoder||t('studio.run.textEncoder')]:[]),
  ...(dualClip&&split&&(!textEncoder2||!split.encoders.includes(textEncoder2))?[textEncoder2||t('studio.run.textEncoder2')]:[]),
  ...(dualClip&&choices?[...(!choices.nodes.includes(isGguf(textEncoder)||isGguf(textEncoder2)?'DualCLIPLoaderGGUF':'DualCLIPLoader')?[isGguf(textEncoder)||isGguf(textEncoder2)?'DualCLIPLoaderGGUF':'DualCLIPLoader']:[]),
   ...((!choices.dualTextEncoders?.includes(textEncoder)||!choices.dualTextEncoders?.includes(textEncoder2))?[textEncoder2||t('studio.run.textEncoder2')]:[]),
   ...(!choices.dualClipTypes?.includes(family?.clipType??'')?[`DualCLIPLoader: ${family?.clipType??''}`]:[])]:[]),
  ...(split&&!split.vaes.includes(vae)?[vae||t('studio.run.vae')]:[]),
  ...(split&&isVideo&&family?.audioVaes&&!split.audioVaes.includes(audioVae)?[audioVae||t('studio.run.video.audioVae')]:[]),
  ...(split&&isVideo&&family?.textProjections&&!split.projections.includes(textProjection)?[textProjection||t('studio.run.video.textProjection')]:[]),
  ...(audioOnly?[]:postSetupGaps),
  // Active dial rows that cannot run block Run with the reason instead of being dropped.
  ...(activeDials(dials).length?[...(dialBlock==='nodeMissing'?[t('studio.dials.nodeMissingRun')]:[]),
   ...(dialListed?activeDials(dials).filter(r=>!dialListed.includes(r.dial)).map(r=>t('studio.dials.unavailable',{name:r.dial})):[]),
   // A row of another model family (from a preset, history or an older session): the node refuses it. Known only with the catalog.
   ...activeDials(dials).filter(r=>dialOtherFamily(dialInfo.map?.[dialName(r.dial)],dialModel)).map(r=>t('studio.dials.otherFamilyRun',{name:r.dial,family:dialInfo.map![dialName(r.dial)].family!,model:dialModel})),
   ...dialConflicts.map(c=>t(`studio.dials.conflict.${c}`))]:[]),
  // A region that cannot run blocks Run with the reason instead of being left out of the picture.
  ...(activeRegions(regionRows).length?[...(regionBlock==='nodeMissing'?[t('studio.regions.reason.nodeMissing')]:[]),...regionsWithoutPrompt(regionRows).map(n=>t('studio.regions.needsPrompt',{index:String(n)}))]:[]),
  ...(audioOnly?choices?['VAEDecodeAudio','SaveAudioAdvanced'].filter(n=>!choices.nodes.includes(n)):[]:postMissing),
  ...(choices?[...(!isVideo&&wildcardEnabled&&!choices.nodes.includes(wildcardNode)?[wildcardNode]:[]),...(!choices.samplers.includes(sampler)?[sampler]:[]),...(!choices.schedulers.includes(scheduler)?[scheduler]:[]),
  ...(imageRefs.length>0&&revisionOk&&(!refVision||!choices.visionModels?.includes(refVision))?[refVision||t('studio.run.reference.vision')]:[]),
   ...(imagePost&&upscaleModelPref&&!choices.upscaleModels?.includes(upscaleModelPref)?[upscaleModelPref]:[]),
   ...(imagePost&&!choices.nodes.includes('DEAS_ImagePostprocessGate')?[t('studio.run.post.baselineMissing')]:[]),
   ...(imagePost&&postTiled&&!family?.temporalLatent&&!choices.nodes.includes('DaSiWaTiledDiffusion')?['DaSiWaTiledDiffusion']:[]),
   ...(optionsPref.attention&&!options?.attention&&!options?.sage?[optionsPref.attention]:[]),
   ...(optionsPref.cache&&!options?.cache?[optionsPref.cache]:[]),...(optionsPref.compile&&!options?.compile?[optionsPref.compile]:[]),
   ...(optionsPref.vae==='tiled'&&!options?.vaeTile?['VAEDecodeTiled']:[])]:[])
 ];
 if(lyingSigmaUnavailable)unavailable.push(lyingSigmaUnavailable);
 if(multiPassProblem)unavailable.push(multiPassProblem);
 if(audioOnlyProblem)unavailable.push(audioOnlyProblem);
 if(!isMusic&&wildcardPacks.error)unavailable.push(wildcardPacks.error);
 if(animaLoraRequested&&choices&&!animaLoraAvailable)unavailable.push(t('loraSets.animaRemapUnavailable'));
 if((isMusic||isVideo&&videoFamily!=='wan')&&!audioEnhance.ready)unavailable.push(t('studio.audioEnhance.notReady'));
 // A chained refinement that cannot run blocks Run instead of being silently dropped.
 if(streamRequested&&streamReason&&!audioOnly)unavailable.push(streamReason);
 if((h3Image||isVideo&&isH3Video(videoFamily))&&faceRefineAutoEnabled&&faceRefineAutoUnavailable&&!audioOnly)unavailable.push(faceRefineAutoUnavailable);
 const lowSlots=isVideo&&model?extraSlots(family).map(s=>({id:s.id,name:slotFile(model,s.id,family)})):[];
 const lowModel=lowSlots.find(s=>s.id==='low')?.name??lowSlots[0]?.name??'';
 const slotCandidates=(m:LocalModel)=>(models??[]).filter(x=>x.category===m.category&&x.name!==m.name&&(!x.family||x.family===family?.id)).map(x=>x.name).sort();
 if(lowSlots.some(s=>!s.name))unavailable.push(t('studio.run.video.slotMissing',{slot:t(`studio.run.video.slot.${lowSlots.find(s=>!s.name)!.id}`)}));
 const lowFile=lowModel?(models??[]).find(m=>m.name===lowModel&&m.category===model?.category):undefined;
 if(lowFile&&checkModel(lowFile).compatibility==='blocked')unavailable.push(`${lowFile.metadataError?t('modelMeta.invalid'):modelCheckText(checkModel(lowFile),t)} ${lowModel}`);
 if(!isMusic&&[checkpoint,textEncoder,lowModel].some(isGguf)){
  if(choices){
   const dual=videoFamily==='ltx-2'&&isVideo&&!!family?.textProjections;
   const quantizedEncoder=isGguf(textEncoder);
   const loader=clipLoaderName(textEncoder,dual);
   const encoders=quantizedEncoder?(dual?choices.ggufDualTextEncoders:choices.ggufTextEncoders):choices.textEncoders;
   const types=quantizedEncoder?(dual?choices.ggufDualClipTypes:choices.ggufClipTypes):choices.clipTypes;
   for(const name of [checkpoint,lowModel].filter(Boolean)){
    const node=isGguf(name)?(family?.ggufLoader??'UnetLoaderGGUF'):(family?.safetensorsLoader??'UNETLoader');
    if(!choices.nodes.includes(node))unavailable.push(node);
    if(family?.videoSigmaNode&&!choices.nodes.includes(family.videoSigmaNode))unavailable.push(family.videoSigmaNode);
    if(!(isGguf(name)?choices.ggufDiffusionModels:choices.diffusionModels)?.includes(name))unavailable.push(name);
   }
   for(const node of [loader,'VAELoader'])if(!choices.nodes.includes(node))unavailable.push(node);
   for(const name of [textEncoder,...(dual?[textProjection]:[])].filter(Boolean))if(!encoders?.includes(name))unavailable.push(name);
   for(const name of [vae,...((isVideo||h3Director)&&family?.audioVaes?[audioVae]:[])].filter(Boolean))if(!choices.vaes?.includes(name))unavailable.push(name);
   if(family?.clipType&&!types?.includes(family.clipType))unavailable.push(`${loader}: ${family.clipType}`);
  }
 }
 const selectedModelCheck=checkModel(model??savedModel,{family:family?.id,...(choices&&model?{available:model.category==='checkpoints'?choices.checkpoints:isGguf(model.name)?choices.ggufDiffusionModels??[]:choices.diffusionModels??[],loaders:choices.nodes,requiredLoaders:[model.category==='checkpoints'?'CheckpointLoaderSimple':isGguf(model.name)?family?.ggufLoader??'UnetLoaderGGUF':family?.safetensorsLoader??'UNETLoader']}: {})});
 const companionChecks=split?[
  {name:textEncoder,slot:'textEncoders' as const,categories:['text_encoders','clip']},
  ...(dualClip?[{name:textEncoder2,slot:'textEncoders' as const,categories:['text_encoders','clip']}]:[]),
  {name:vae,slot:'vaes' as const,categories:['vae']},
  ...((isVideo||h3Director)&&family?.audioVaes?[{name:audioVae,slot:'audioVaes' as const,categories:['vae']}]:[]),
  ...(isVideo&&family?.textProjections?[{name:textProjection,slot:'textProjections' as const,categories:['text_encoders','clip']}]:[])
 ].map(({name,slot,categories})=>({slot,name,check:checkModel((models??[]).find(m=>m.name===name&&categories.includes(m.category)),{name,component:componentOverrides[slot]?undefined:family?.components?.[slot]})})):[];
 for(const entry of companionChecks)if(entry.check.compatibility==='blocked')unavailable.push(`${entry.name}: ${modelCheckText(entry.check,t)}`);
 // A RefMod still samples the Director's own pinned schedule: a partial denoise would reach a row the
 // engine refuses, so Run names it here instead of queueing a job that cannot compile.
 // The index and the backend disagree about a selected file: one of the two lists is old. Re-read both once per
 // disagreement, so a deleted file is reported as gone and a new one becomes usable without a manual Reload.
 const listMismatch=native&&modelsDir&&models&&choices&&!scanning?[...(model&&selectedModelCheck.reasons.some(r=>r.code==='missingModel')&&![...choices.checkpoints,...choices.diffusionModels??[],...choices.ggufDiffusionModels??[]].some(n=>backendModelNameKey(n)===backendModelNameKey(model.name))?[model.path]:[]),...unlistedLoras.map(l=>l.name)].join('\n'):'';
 useEffect(()=>{
  if(!listMismatch||!modelsDir)return;
  void refreshModelIndex(modelsDir,extraModelsKey?extraModelsKey.split('\n'):[]).catch(()=>{}).then(()=>{if(live.current)void refreshChoices(false);});
 },[listMismatch,modelsDir,extraModelsKey]); // eslint-disable-line react-hooks/exhaustive-deps
 if(selectedModelCheck.compatibility==='blocked'||selectedModelCheck.availability==='missing')unavailable.push(modelCheckText(selectedModelCheck,t));
 const auxiliaryFiles=[
  ...(imagePost&&upscaleModelPref?[{name:upscaleModelPref,category:'upscale_models'}]:[]),
  ...(isVideo&&videoPost?.upscaleModel?[{name:videoPost.upscaleModel,category:'upscale_models'}]:[]),
  ...(latentEnabled?[{name:latentModel,category:'latent_upscale_models'}]:[]),
  ...(imageRefs.length&&revisionOk&&refVision?[{name:refVision,category:'clip_vision'}]:[]),
  ...(!isMusic&&!isVideo&&!beginner&&sam.enabled?[{name:sam.checkpoint,category:'checkpoints'}]:[])
 ];
 for(const {name,category} of auxiliaryFiles){const file=(models??[]).find(m=>m.name===name&&m.category===category);if(file&&checkModel(file).compatibility==='blocked')unavailable.push(`${name}: ${modelCheckText(checkModel(file),t)}`);}

 const source=mediaSize&&mediaSize.src===media?.src?mediaSize:!media&&isVideo&&sourceVideoSize?.src===videoSource?.src?sourceVideoSize??undefined:undefined;
 const modelSize=family?.defaults??{width:1024,height:1024};
 // Canvas edges snap to the family's latent/patch multiple (SDXL: 64 buckets, H3/LTX: 32); unknown models use the safe 16.
 const grid=qwenRefs?32:family?.multiple??16;
 // PLAN D-15 (mirror of the native wall `jobs::family_grid_refusal`): the ACCEPTED canvas must sit on the family's own grid, not merely on the generic 8-cell latent grid. An unknown family keeps the latent floor — the native law invents no constraint either; the Director's multi-reference law stays 32 (its own native arm).
 const requiredCanvasGrid=qwenRefs?32:(family?.multiple??8);
 // Multi-reference Auto follows the Director: the first picture or video by slot, never whatever the preview shows.
 const firstRef=pipeline==='ref2v'?firstVisualRef(refs):undefined;
 const firstRefSrc=firstRef?.item.src;const firstRefMedia=firstRef?.item.media;
 useEffect(()=>{
  if(!firstRefSrc)return;
  let live=true;
  const done=(width:number,height:number)=>{if(live&&width>0&&height>0)setRefSize({src:firstRefSrc,width,height});};
  if(firstRefMedia==='video'){const v=document.createElement('video');v.preload='metadata';v.onloadedmetadata=()=>done(v.videoWidth,v.videoHeight);v.src=firstRefSrc;}
  else{const i=new Image();i.onload=()=>done(i.naturalWidth,i.naturalHeight);i.src=firstRefSrc;}
  return()=>{live=false;};
 },[firstRefSrc,firstRefMedia]);
 const autoSource=pipeline==='ref2v'?(refSize&&refSize.src===firstRefSrc?refSize:undefined):source;
 const selectedCanvas=canvasSize(aspect,resolution,{width:aspectWidth,height:aspectHeight},megapixels,{width,height},modelSize,mediaPipeline?autoSource:undefined,grid);
 const canvas=qwenRefs?{width:Math.round(selectedCanvas.width/32)*32,height:Math.round(selectedCanvas.height/32)*32}:selectedCanvas;
 // Post-processing scales both edges and snaps each to the model grid.
 const up=(s:Size):Size=>({width:Math.max(grid,Math.round(s.width*upscale/grid)*grid),height:Math.max(grid,Math.round(s.height*upscale/grid)*grid)});
 /** The same for a finished picture: a scale that would pass the canvas limit becomes the largest one that fits. */
 const upWithin=(s:Size):Size=>{
  const full=up(s),fit=Math.min(upscale,8192/s.width,8192/s.height,Math.sqrt(16_777_216/(s.width*s.height)));
  const edge=(n:number)=>Math.max(grid,Math.floor(n*fit/grid)*grid);
  return validCanvas(full)||fit<1?full:{width:edge(s.width),height:edge(s.height)};
 };
 // Tiled refine: tiles at the model's native size, overlap an eighth of the shorter edge (at least 64 px), all on the model grid.
 const snap=(n:number)=>Math.max(grid,Math.round(n/grid)*grid);
 const tiled=postTiled&&!family?.temporalLatent&&choices?.nodes?.includes('DaSiWaTiledDiffusion')?{tileWidth:snap(modelSize.width),tileHeight:snap(modelSize.height),overlap:snap(Math.max(64,Math.min(modelSize.width,modelSize.height)/8))}:null;
 const inpaint=pipeline==='i2i'&&edit==='inpaint';
 const scaled=pipeline!=='i2i'||!source?null:scaleInput(inpaint?'off':(h3Director?'target':inputScaling),source,canvas,grid);
 if(moss){
  // Check this variant's emitted nodes, not the checkpoint diagnostic's missingNodes.
  const saver=['DaSiWa_MetadataImageSaver','DaSiWa_MetadataConfig'].every(n=>choices?.nodes.includes(n))?['DaSiWa_MetadataImageSaver','DaSiWa_MetadataConfig']:['SaveImage'];
  const required=[isGguf(checkpoint)?'UnetLoaderGGUF':'UNETLoader',clipLoaderName(textEncoder),'VAELoader',promptEncoder,'KSampler','VAEDecode',...saver,...(mossSkip.trim()?['SkipLayerGuidanceDiTSimple']:[]),...(pipeline==='i2i'?['LoadImage','VAEEncode',...(scaled?.resize?['ImageScale']:[])]:['EmptyFlux2LatentImage']),...(inpaint?['LoadImageMask','SetLatentNoiseMask','ImageCompositeMasked']:[])];
  unavailable.push(...(!choices?[]:[...required.filter(n=>!choices.nodes.includes(n)),...(!(isGguf(textEncoder)?choices.ggufClipTypes:choices.clipTypes)?.includes('moss_image')?[`${clipLoaderName(textEncoder)}: moss_image`]:[])]));
 }
 // Video snaps the canvas to the family multiple like images; a video source only drives Auto aspect.
 const editableSource=media?.media==='image'&&source&&(inpaint?validSource:validCanvas)(source)?source:null;
 /** A picture off the model's grid keeps all its pixels: it is padded to this canvas and the savers cut the rim off again. */
 const paddedEdit=pipeline==='i2i'&&source&&!inpaint&&!moss&&!h3Image&&!scaled?.resize&&choices?.nodes?.includes('DEAS_ExactSource')?paddedCanvas(source,grid):undefined;
 const outputSize=paddedEdit??((inpaint||(moss&&pipeline==='i2i'&&!scaled?.resize))&&source?source:(scaled?.size??canvas));
 /** The size the savers write when it is not the rendered canvas. An edit that keeps its source's size has none. */
 const exactWanted=exactTarget(aspect,resolution,{width:aspectWidth,height:aspectHeight},{width,height},(mediaPipeline?autoSource:undefined)??modelSize);
 const exactSize=paddedEdit&&source?{width:source.width,height:source.height}:exactWanted&&!isMusic&&outputSize.width===canvas.width&&outputSize.height===canvas.height&&(exactWanted.width!==canvas.width||exactWanted.height!==canvas.height)?exactWanted:undefined;
 const latentSize=latentEnabled&&videoFamily?latentUpscaleSize(videoFamily,outputSize,latentPref.scale):outputSize;
 const protectProblem=choices&&protectNodes.some(n=>!choices.nodes.includes(n))?t('studio.run.cont.protectNodes'):undefined;
 if(continuityH3&&continuityOn&&plan.protect&&protectProblem)unavailable.push(protectProblem);
 if(latentEnabled&&!audioOnly&&!validCanvas(latentSize))unavailable.push(t('studio.run.resolution.invalid'));
 const regenerateCanvas=regenerateSize(outputSize.width,outputSize.height,regeneratePref.target);
 // The nodes the card must see: the regenerate node always, and the video post gate only where a gate is
 // composed at all (a picture edit's arm has none — the same split `latentNodes` draws).
 const regenerateNodes=[...(streamRequested?[]:[...(isVideo?['DEAS_VideoPostprocessGate']:[])]),'DaSiWaH3HiResRegenerate'];
 // Before the capability probe answers there is nothing to report yet (same as latentProblems).
 const regenerateGaps=(nodes:readonly string[],size:{width:number;height:number})=>[...(!choices?[]:[
  ...nodes.filter(n=>!choices.nodes.includes(n)).map(name=>t('studio.run.regenerate.nodeMissing',{name})),
  ...(!regenerateLoras.includes(regenerateLora)?[t('studio.run.regenerate.loraMissing')]:[]),
   ...(!choices.h3RegenerateTuning&&(regenerateStrength.denoise!==undefined||regenerateSharpness&&sharedSharpness!==1)?[t('studio.run.regenerate.tuningMissing')]:[]),
   ...(regenerateStrength.start!==undefined&&!choices.h3RegenerateStart?[t('studio.run.regenerate.startMissing')]:[]),
   ...(regeneratePref.temporalChunking===false&&!choices.h3RegenerateTemporal?[t('studio.run.regenerate.temporalMissing')]:[]),
   ...(regenerateOriginal&&!choices.h3RegenerateOriginal?[t('studio.run.regenerate.originalUnavailable')]:[]),
   ...(!regenerateOriginal&&!latentChoices.includes(regenerateModel)?[t('studio.run.latent.missing',{name:regenerateModel||t('studio.run.latent.model')})]:[])]),
  ...(!validCanvas(size)?[t('studio.run.resolution.invalid')]:[])];
 const regenerateProblems=!regenerateEnabled?[]:regenerateGaps(regenerateNodes,regenerateCanvas);
 if(!audioOnly)unavailable.push(...regenerateProblems);
 const recipeProfiles=useRecipeProfiles({native,endpoint,models:models??[],jobs,ready:!!choices&&!!model&&!scanning&&!unavailable.length,
  selection:{family:family?.id,model,files:{textEncoders:textEncoder,textEncoders2:textEncoder2,vaes:vae,audioVaes:audioVae,textProjections:textProjection,low:lowModel}}});
 const sizeErrorFor=(continuing=false)=>isMusic?needsInput:inpaint&&source&&!validSource(source)?'studio.editor.sourceSize'
  :needsInput&&!continuing?needsInput
  :inpaint&&source?''
  :moss&&pipeline==='i2i'&&source&&!scaled?.resize&&(source.width%grid!==0||source.height%grid!==0)?'studio.run.moss.resize'
  :(!validCanvas(outputSize)||(outputSize.width%requiredCanvasGrid!==0||outputSize.height%requiredCanvasGrid!==0))?'studio.run.resolution.invalid'
  :(pipeline==='i2i'||pipeline==='i2v'||pipeline==='v2v')&&!source&&!(isVideo&&sized)&&!(continuing&&sized)?'studio.run.resolution.waiting'
  :mediaPipeline&&aspect==='auto'&&!sized&&(firstRef||(pipeline!=='ref2v'&&inputPreview&&inputPreview.media!=='audio'))&&!autoSource?'studio.run.resolution.waiting':'';
 const sizeError=sizeErrorFor();
 const continuitySizeError=sizeErrorFor(continuationWithoutReferences);
 const historyProblems=historyDraft?[
  ...historyDraft.unsupported,
  ...(!choices?['capabilities unvalidated']:[]),
  ...(historyDraft.source&&(!(isMusicIntent(historyDraft.intent)?musicSource?.path:isVideoIntent(historyDraft.intent)&&historyDraft.intent.family==='ltx-2'&&historyDraft.intent.sourceVideo?videoSource?.path:media)||!historySourceSelected)?[t('studio.history.missingInput',{name:historyDraft.source.name})]:[]),
  ...(isVideoIntent(historyDraft.intent)&&historyDraft.intent.firstFrame&&!firstFrame?.path?[t('studio.history.missingInput',{name:historyDraft.intent.firstFrame})]:[]),
  ...(historyDraft.lastFrame&&!lastFrame?.path?[t('studio.history.missingInput',{name:historyDraft.lastFrame.name})]:[]),
  ...(historySelectionContext!==historyInputContext?['input context changed']:[]),
  ...(isVideoIntent(historyDraft.intent)&&videoFamily!==historyDraft.intent.family?['video.family']:[]),
  ...(isImageIntent(historyDraft.intent)&&imageRefs.length&&historyDraft.intent.imageReference&&referenceMethod!=='revision'?['imageReference.method']:[]),
  ...(isImageIntent(historyDraft.intent)&&imageRefs.length&&historyDraft.intent.nativeImageReference&&referenceMethod!==historyDraft.intent.nativeImageReference.method?['nativeImageReference.method']:[]),
  ...(isImageIntent(historyDraft.intent)&&pipeline==='i2i'&&source&&(outputSize.width!==historyDraft.intent.width||outputSize.height!==historyDraft.intent.height)?['effective dimensions']:[]),
 ]:[];
 // Forge reads this actual authoring calculation. It never guesses from saved
 // preferences or changes the source/model/scaling path to accept a canvas.
 const acceptsForgeCanvas=(requested:Size)=>{
  if(!model||!validCanvas(requested)||requested.width%requiredCanvasGrid!==0||requested.height%requiredCanvasGrid!==0)return false;
  let produced=requested;
  if(pipeline==='i2i'){
   if(!source)return false;
   const next=scaleInput(inpaint?'off':(h3Director?'target':inputScaling),source,requested,grid);
   produced=inpaint||(moss&&!next.resize)?source:next.size;
  }
  return produced.width===requested.width&&produced.height===requested.height;
 };
 const forgeCanvasKey=JSON.stringify([historyInputContext,root,roots.models,outputDir,project?.id,checkpoint,family?.id,pipeline,edit,inputScaling,media?.src,source?.width,source?.height,grid,requiredCanvasGrid,resolution,aspect,aspectWidth,aspectHeight,megapixels,width,height,outputSize.width,outputSize.height,sizeError]);
 useEffect(()=>{
  onCanvasContext?.({key:forgeCanvasKey,effective:model&&!sizeError&&validCanvas(outputSize)&&outputSize.width%requiredCanvasGrid===0&&outputSize.height%requiredCanvasGrid===0?{width:outputSize.width,height:outputSize.height}:null,model:modelSize,grid,requiredGrid:requiredCanvasGrid,resolution,megapixels,fixed:{width,height},acceptsCanvas:acceptsForgeCanvas});
 },[forgeCanvasKey,onCanvasContext]); // eslint-disable-line react-hooks/exhaustive-deps
 useEffect(()=>()=>onCanvasContext?.(undefined),[onCanvasContext]);
 useEffect(()=>{
  if(!incoming)return;
  // Image prompt handoff has no music target: Style/Lyrics are never filled from positive/negative.
  if(isMusic){setError(t('studio.music.handoffBlocked'));return;}
  if(incoming.canvas&&(incoming.canvas.contextKey!==forgeCanvasKey||!acceptsForgeCanvas(incoming.canvas.canvas))){setError(t('forge.canvas.handoffBlocked'));return;}
  setPositive(incoming.positive);if(incoming.negative.trim())setNegative(incoming.negative);
  if(incoming.canvas&&(incoming.canvas.canvas.width!==canvas.width||incoming.canvas.canvas.height!==canvas.height)){setWidth(incoming.canvas.canvas.width);setHeight(incoming.canvas.canvas.height);setResolution('fixed');}
 },[incoming?.n]); // eslint-disable-line react-hooks/exhaustive-deps
 // Chat: what it can draw with right now, and drawing what it asks for with Generate's own settings.
 const chatDialect=family?dialectOf(family.id):undefined;
 const chatBlocked=!native?t('chat.render.desktopOnly')
  :backendPending||!endpoint.trim()?t('chat.render.noBackend')
  :!checkpoint?t('chat.render.noCheckpoint')
  :isVideo||isMusic||pipeline!=='t2i'?t('chat.render.notTextToImage')
  :unavailable.length?t('chat.render.missing',{names:unavailable.join(', ')})
  :historyProblems.length?t('chat.render.history'):'';
 useEffect(()=>{onChatStudio?.({checkpoint,...(chatDialect?{dialect:chatDialect}:{}),...(chatBlocked?{blocked:chatBlocked}:{})});},[checkpoint,chatDialect,chatBlocked,onChatStudio]);
 useEffect(()=>{
  if(!chatRender)return;
  const ask=chatRender;
  const fail=(error:string)=>onChatRender?.(ask.id,{error});
  if(chatBlocked){fail(chatBlocked);return;}
  // The model can have been changed while the prompt was written.
  if(![chatDialect,nativeTarget(chatDialect)].some(d=>d?.toLowerCase()===ask.target.toLowerCase())){fail(t('chat.render.otherModel',{label:ask.label,model:chatDialect??checkpoint}));return;}
  const size=chatRenderSize(ask,modelSize,outputSize,grid);
  if(size===null){fail(t('chat.render.badSize',{aspect:ask.aspect??'',resolution:ask.resolution??''}));return;}
  lastError.current='';
  // Told as soon as the job exists: Chat follows it, and an automatic refine after it, by itself.
  const started=(job:JobStatus,intent:DiagnosticImageIntentV1,refined?:Promise<JobStatus|null>)=>onChatRender?.(ask.id,{job,width:intent.width,height:intent.height,seed:intent.seed,checkpoint:intent.checkpoint,...(refined?{refined}:{})});
  void run(undefined,undefined,{positive:ask.positive,negative:ask.negative,...(size?{size}:{}),started}).then(done=>{
   if(!done)fail(lastError.current||t('chat.render.notStarted'));
  },e=>fail(e instanceof Error?e.message:String(e)));
 },[chatRender?.id]); // eslint-disable-line react-hooks/exhaustive-deps
 const ratio=aspect==='auto'?(source?source.width/source.height:1):aspect==='custom'?aspectWidth/aspectHeight:Number(aspect.split(':')[0])/Number(aspect.split(':')[1]);
 const swatchRatio=Number.isFinite(ratio)&&ratio>0?ratio:1;
 const readMediaSize=(width:number,height:number)=>{if(inputPreview&&width>0&&height>0){const size={src:inputPreview.src,width,height};if(media)setMediaSize(size);if(inputPreview.src===videoSource?.src)setSourceVideoSize(size);}};
 function buildImageIntent(naming:string,out:VideoOutput,only?:{image:string;size:Size;upscaleOnly?:boolean},includeFaceRefine=true):DiagnosticImageIntentV1{
  const intent=imageIntent({activeLoras,componentOverrides,checkpoint,seed,steps,cfg,sampler,scheduler,family,pipeline,textEncoder,vae,submittedPrompts,positive,negative,wildcardSeed:wildcardPacks.preview?wildcardPackSeed:undefined,wildcard,wildcardEnabled,variables:wildcardVars.lib,
   split:!!split,dualClip,textEncoder2,audioVae,outputSize,exactSize,up,upscaleModel,sigmas,refineTail:tail(refineDenoise),refineDenoise,post,tiled,layers,inputImage,strength,scaled,media,comfyName,imageRefs,referenceMethod,refVision,imageRefmods,
   ...(only?{up:upWithin}:{}),h3Image,h3Director,h3Denoise,denoisePinned,video,multiPass:multiPassOn?multiPassSetting:undefined,latentUpscale:regenerateEnabled?regenerateUpscale():latentEnabled?learnedUpscale():undefined,faceRefine:imageFaceRefine?faceRefineBlock:undefined,rtxStill,lyingSigma,lyingSigmaActive,animaLoraRequested,mossSkip,dials:imageDialModel?dials:noDials,regions:regionRows,options,previewOnly:optionsPref.previewOnly},naming,out,only,includeFaceRefine);
  return Object.freeze({...intent,...namingOptions({...tve.nameStages,resize:tve.nameStages?.resize && (!!intent.refine || !!only && (intent.width>only.size.width || intent.height>only.size.height))})});
 }
 /** The pixel size of a picture, read from the file itself. */
 async function pictureSize(src:string):Promise<Size>{
  const probe=new Image();await new Promise<void>((resolve,reject)=>{probe.onload=()=>resolve();probe.onerror=()=>reject(new Error(t('studio.editor.insertFailed')));probe.src=src;});
  return {width:probe.naturalWidth,height:probe.naturalHeight};
 }
 /** Refine/Upscale on a shown picture; one whose size no setting states is measured first. */
 const measuring=useRef(false);
 async function runPost(only:NonNullable<ReturnType<typeof postFor>>,upscaleOnly=false){
  if(measuring.current)return;
  try{let size=only.size;if(!size){measuring.current=true;try{size=await pictureSize(only.src);}finally{measuring.current=false;}}const done=await run({...only,size,...(upscaleOnly?{upscaleOnly}:{})});
   // The chosen scale did not fit the canvas limit: say which one was used.
   const fit=upWithin(size);if(done&&fit.width!==up(size).width)setMoreResult(t('studio.run.post.fitted',{scale:String(+(fit.width/size.width).toFixed(2)),chosen:String(upscale),width:String(fit.width),height:String(fit.height)}));}
  catch(e){setError(e instanceof Error?e.message:String(e));}
 }
 /** `only` = Post-process: the refine/upscale pass alone on that image (an image-to-image job), without a first generation. */
 /** `step` = a continuity planner step (H3): its seconds and action replace the controls, and the finished job's clip is pinned to it. */
 async function run(only?:{image:string;size:Size;src:string;item:MediaItem;upscaleOnly?:boolean},step?:{index:number;all:boolean},chat?:{positive:string;negative:string;size?:Size;started?:(job:JobStatus,intent:DiagnosticImageIntentV1,refined?:Promise<JobStatus|null>)=>void}):Promise<{job:JobStatus;intent:DiagnosticImageIntentV1|VideoIntentV1|MusicIntentV1}|undefined>{
  if(!native||stopLock.current||admissionBlocked||samBusy||nativeRefining||scanning||((step||autoPlan||planRun.current||resolving)&&(!step||serialBlocked)))return;
  if(step&&!continuityOn)return;
  if(!isMusic&&wildcardPacks.pending)return;
  if(!checkpoint){setError(t('studio.run.noModels'));return;}
  if(backendPending||(only?unavailable.filter(issue=>issue!==lyingSigmaUnavailable&&issue!==multiPassProblem):unavailable).length||musicNeedsStyle||historyProblems.length)return; // The overlay derives dependency warnings from the current selections.
  const editing=!only&&inpaint;
  if(!only&&!chat?.size&&(step?continuitySizeError:sizeError)){setError(t(step?continuitySizeError:sizeError,{multiple:String(grid)}));return;}
  if(editing&&!masked){setError(t('studio.run.edit.needsMask'));return;}
  const target=only?upWithin(only.size):up(outputSize);
  const refinePass=post&&!h3Image&&!isVideo;
  if((refinePass||only)&&!validCanvas(target)){setError(t('studio.run.resolution.invalid'));return;}
  // The same noise in every clip of a chain adds up until the picture breaks (docs/VERIFICATION.md): a fixed seed counts on from clip to clip.
  const capturedSeed=seedMode==='random'?rollSeed():step&&isVideo&&!only?chainSeed(seed,step.index+(plan.source?1:0)):seed;
  const prefix=outputPrefix(outputNamingTemplate(optionsPref.outputNaming),{type:(isMusic||audioOnly)&&!only?'audio':isVideo&&!only?'video':'image',seed:capturedSeed,model:checkpoint});
  const naming=movieOutput(prefix,isVideo&&!only?movieStem(step?.index):undefined,capturedSeed);
  if(naming===null){setError(t('studio.run.opt.outputNaming.invalid'));return;}
  const out=optionsPref.output??defaultVideoOutput;
  if(!isMusic&&!only&&!chat&&wildcardSeedMode==='random'&&wildcardPacks.preview)setWildcardPackSeed(randomSeed());
  if(isMusic&&!only)return await runMusic(naming,capturedSeed);
  // The started video job is returned like a picture job, so a wizard run can follow it.
  if(isVideo&&!only)return await runVideo(naming,out,capturedSeed,step);
  const layerSnapshot=layers.filter(l=>l.visible).map(l=>({...l}));const inputLayers=visibleImages(layerSnapshot);
  const refSnap=imageRefs.map(r=>({path:r.item.path!,strength:r.strength}));
  const methodSnapshot=referenceMethod,visionSnapshot=refVision;
  const base=structuredClone(buildImageIntent(naming,out,only));
  // Chat draws its own prompt (and size) with Generate's settings; Generate's own fields stay as they are. Regions are part of Generate's prompt.
  if(chat)delete (base as {regions?:unknown}).regions;
  const scale=(n:number,to:number,from:number)=>Math.max(8,Math.round(n*to/from/8)*8);
  const built:DiagnosticImageIntentV1=chat?{...base,positivePrompt:chat.positive,...(chat.negative.trim()?{negativePrompt:chat.negative}:{}),...(chat.size?{width:chat.size.width,height:chat.size.height,...(base.refine?{refine:{...base.refine,width:scale(base.refine.width,chat.size.width,base.width),height:scale(base.refine.height,chat.size.height,base.height)}}:{})}:{})}:base;
  const intent={...built,seed:capturedSeed};
  const automaticSam=!only&&!beginner&&sam.enabled?structuredClone(sam.settings()):null;
  if(automaticSam&&(sam.unavailable||!automaticSam.targets.length)){setError(sam.unavailable||t('studio.sam.needsTargets'));return;}
  const from=only?.item??(pipeline==='i2i'?media:null);
  const ticket=beginRun();
  let admitted=false;let started:JobStatus|undefined;
  let refined:JobStatus|null=null;let settleRefined:((job:JobStatus|null)=>void)|undefined;
  try{
   // Canvas paint is mutable and cannot be structured-cloned.
   for(const layer of layerSnapshot){
    if(!layer.paint)continue;
    const paint=document.createElement('canvas');paint.width=layer.paint.width;paint.height=layer.paint.height;
    const context=paint.getContext('2d');if(!context)throw new Error('canvas');
    context.drawImage(layer.paint,0,0);layer.paint=paint;
   }
   // Capture geometry and PNG before any async upload; subsequent edits belong to the next job.
   const masked=editing&&inpaintOnlyMasked?editorRef.current?.maskBounds(maskGrow+maskBlur):null;
   // A picture off the model's grid is sampled on the next grid size and put back at its own size.
   const offGrid=editing&&(outputSize.width%grid!==0||outputSize.height%grid!==0);
   const bounds=masked??(offGrid?{x:0,y:0,width:outputSize.width,height:outputSize.height}:null);
   const target=masked?canvasSize('auto','model',masked,1,masked,modelSize,masked,grid):offGrid?inpaintCanvas(outputSize,grid):null;
   if(target&&!validCanvas(target))throw new Error(t('studio.run.resolution.invalid'));
   const inpaintCrop=bounds&&target?{...bounds,targetWidth:target.width,targetHeight:target.height}:null;
   const maskSnapshot=editing?editorRef.current?.maskPng():null;
   if(editing&&!maskSnapshot)throw new Error(t('studio.run.edit.needsMask'));
   const imageSnapshot=!only&&pipeline==='i2i'?editorRef.current?.imagePng():null;
   const [maskPng,imagePng]=await Promise.all([maskSnapshot,imageSnapshot]);
   const inputMask=maskPng?await uploadMask(endpoint,maskPng):null;
   // A changed base needs the complete image stack baked once, with the mask kept separate.
   const painted=imagePng||only||pipeline!=='i2i'?[]:await Promise.all(layerSnapshot.filter(l=>l.visible).map(async l=>{const png=await flattenLayer(l);return png?await uploadMask(endpoint,png):l.name;}));
   // Edited composites are job scratch (backend temp); only the H3 Director timeline needs an input-folder name.
   const withLayers=imagePng?{...intent,inputImage:await uploadMask(endpoint,imagePng,intent.h3Edit?.ref2img===true)}:painted.some((name,i)=>name!==inputLayers[i].image)?{...intent,inputLayers:inputLayers.map((l,i)=>({...l,image:painted[i]}))}:{...intent};
   if(projectInput&&!imagePng&&!only&&pipeline==='i2i')withLayers.inputImage=await uploadInput(endpoint,projectInput.path);
   else if(wizardInput&&!imagePng&&!only&&pipeline==='i2i')withLayers.inputImage=await uploadInput(endpoint,wizardInput.path);
   if(imagePng)delete withLayers.inputLayers;
   // Even matching UI roots cannot prove this backend still owns the shown job's directory.
   if(only&&!only.image&&only.item.path)withLayers.inputImage=await uploadInput(endpoint,only.item.path);
   const h3EditPicture=methodSnapshot==='minimax-h3'&&family?.condNode?media?.path:undefined;
   if((refSnap.length||h3EditPicture)&&methodSnapshot){
    const images=await Promise.all(refSnap.map(r=>uploadInput(endpoint,r.path)));
    if(methodSnapshot==='revision')withLayers.imageReference={visionModel:visionSnapshot,images:images.map((image,i)=>({image,strength:refSnap[i].strength}))};
    else if(methodSnapshot==='minimax-h3'){
     // MD-10 slice B: the cond-node family uploads the picture to edit first (<Picture 1>, the node's image_1).
     const edit=h3EditPicture?await uploadInput(endpoint,h3EditPicture):null;
     withLayers.nativeImageReference={method:methodSnapshot,images:edit?[edit,...images]:images};
    }
    else withLayers.nativeImageReference={method:methodSnapshot,images};
   }
   if(!activeRun(ticket))return;
   admitted=true;
   // The run row re-checks the engine's leg law on the COMPOSED row: the inpaint crop leg rides here (it
   // needs the editor's mask bounds) and refuses `rtxPost` beside it exactly like the built legs did
   // (W1); every other leg was already checked in buildImageIntent.
   const sentRow=inputMask?{...withLayers,inputMask,...(maskBlur?{maskBlur}:{}),...(inpaintCrop?{inpaintCrop}:{})}:{...withLayers};
   if(rtxPostRefusedLeg(sentRow))delete sentRow.rtxPost;
   const job=await runWorkbenchJob(endpoint,Object.freeze(sentRow),ticket.admissionEpoch);
   started=job;
   if(activeRun(ticket)){addJob(job);setBrowsed(null);setSelectedOutput(0);setSelectedJob(job.id);if(from)setSources(s=>({...s,[job.id]:from}));setRecentSeeds(list=>[intent.seed,...list.filter(s=>s!==intent.seed)].slice(0,10));}
   const refining=automaticSam&&activeRun(ticket);
   chat?.started?.(job,intent,refining?new Promise(resolve=>{settleRefined=resolve;}):undefined);
   if(refining){setSamBusy(true);const result=await autoRefine(endpoint,intent,automaticSam,ticket.admissionEpoch,job.id);refined=result.job;if(activeRun(ticket)){if(result.job){addJob(result.job);setSelectedJob(result.job.id);setSelectedOutput(0);}setSamStatus(t('studio.sam.done',{skipped:String(result.skipped)}));setOutputRevision(r=>r+1);}}
  }catch(e){if(activeRun(ticket))setError(e instanceof Error?e.message:String(e));}
  finally{settleRefined?.(refined);if(activeRun(ticket))setSamBusy(false);finishRun(ticket,admitted);}
  return started&&{job:started,intent};
 }
 /** Adds one SAM mask layer per target (or for the picked selection); `only` replaces the SAM targets field (Dark Wizards' *Replace what*). Resolves to the number of layers added, undefined when it did not complete. */
 async function maskWithSam(selection?:Pick<Sam3MaskIntentV1,'positivePoints'|'negativePoints'|'box'>,only?:string[],grow=0):Promise<number|undefined>{
  if(sam.unavailable||serialBlocked||admissionBlocked||!inpaint||!editorRef.current||!editableSource)return;
  const editor=editorRef.current,sourceVersion=sourceEpoch.current,draftVersion=draftEpoch.current;
  const size={...editableSource},settings=structuredClone(sam.settings());
  const targets=selection?['']:only??settings.targets;if(!targets.length)return;
  const image=editor.sourcePng();const revision=editor.contentRevision();const results:{png:Uint8Array;name:string}[]=[];
  const ticket=beginRun();setSamBusy(true);setSamStatus('');let admitted=false;
  const active=()=>activeRun(ticket)&&sourceVersion===sourceEpoch.current&&draftVersion===draftEpoch.current;
  try{
   const input=await uploadMask(endpoint,await image);
   for(const prompt of targets){
    if(!active()||editor.contentRevision()!==revision)return;
    const intent:Sam3MaskIntentV1={recipeId:'sam3-mask',version:1,checkpoint:settings.checkpoint,inputImage:input,width:size.width,height:size.height,outputPrefix:'DEAS/SAM3/mask',threshold:settings.threshold,...(selection??{prompt})};
    admitted=true;const job=await runWorkbenchJob(endpoint,intent,ticket.admissionEpoch);
    if(!active())return;addJob(job);
    const done=await waitForWorkbenchJob(job,active);if(!active()||editor.contentRevision()!==revision)return;
    const output=await loadDiagnosticJobOutput(done.id,0);if(!active()||editor.contentRevision()!==revision)return;
    results.push({png:new Uint8Array(output.bytes),name:prompt||t('studio.sam.selection')});
   }
   if(!active()||editor.contentRevision()!==revision)return;
   let count=0;
   for(const result of results){if(!active())return;const added=await editorRef.current!.addMask(result.png,result.name,grow?{grow}:undefined);if(added)count++;if(active())setSamStatus(t(added?'studio.sam.maskAdded':'studio.sam.noMatch'));}
   return count;
  }catch(e){if(activeRun(ticket))setError(e instanceof Error?e.message:String(e));}
  finally{if(activeRun(ticket))setSamBusy(false);finishRun(ticket,admitted);}
 }
 async function refineObjects(item?:MediaItem){
  if(!native||serialBlocked||admissionBlocked||isVideo||isMusic||!model||unavailable.length||historyProblems.length)return;
  const editor=!item||item.src===media?.src?editorRef.current:null;
  const picked=item??media;if(!editor&&(!picked?.path||picked.media!=='image'))return;
  const snapshot=editor?.capture();const image=editor?.sourcePng();const masks=inpaint?editor?.refineMasks():undefined;
  const size=snapshot?{width:snapshot.source.width,height:snapshot.source.height}:null;
  const settings=structuredClone(sam.settings());
  const intent={...structuredClone(buildImageIntent('DEAS/AutoRefine',optionsPref.output??defaultVideoOutput,undefined,false))};
  const refs=imageRefs.map(r=>({...r,item:{...r.item}})),method=referenceMethod,vision=refVision;
  const ticket=beginRun();setSamBusy(true);setSamStatus('');let admitted=false;
  try{
   const [selectedMasks,sourcePng]=await Promise.all([masks??[],image??null]);
   // Imported SAM layers already represent these named groups: do not refine them twice.
   const names=new Set(selectedMasks.map(m=>m.name.trim().toLowerCase()));settings.targets=settings.targets.filter(target=>!names.has(target.toLowerCase()));
   if(settings.targets.length&&sam.unavailable)throw new Error(sam.unavailable);
   if(!settings.targets.length&&!selectedMasks.length)throw new Error(t('studio.sam.needsTargets'));
   let sourceSize=size;
   if(!sourceSize)sourceSize=await pictureSize(picked!.src);
   const png=sourcePng??await flattenImages([{id:'source',name:picked!.name,src:picked!.src,x:0,y:0,...sourceSize,visible:true}],sourceSize.width,sourceSize.height);
   const sourceImage=await uploadMask(endpoint,png);
   Object.assign(intent,{width:sourceSize.width,height:sourceSize.height,inputImage:sourceImage,denoise:settings.denoise});
   for(const key of ['inputResize','inputLayers','inputMask','maskBlur','inpaintCrop','upscaleModel','refine','lyingSigma','faceRefine','rtxPost','regions','multiPass'] as const)delete intent[key];
   if(refs.length&&method){const uploaded=await Promise.all(refs.map(r=>uploadInput(endpoint,r.item.path!)));if(method==='revision')intent.imageReference={visionModel:vision,images:uploaded.map((image,i)=>({image,strength:refs[i].strength}))};else intent.nativeImageReference={method,images:uploaded};}
   if(!activeRun(ticket))return;
   admitted=true;const result=await autoRefine(endpoint,intent,settings,ticket.admissionEpoch,null,selectedMasks.map(m=>({name:m.name,png:Array.from(m.png)})));
   if(activeRun(ticket)){if(result.job){addJob(result.job);setBrowsed(null);setSelectedJob(result.job.id);setSelectedOutput(0);if(picked)setSources(s=>({...s,[result.job!.id]:picked}));}setSamStatus(t('studio.sam.done',{skipped:String(result.skipped)}));setOutputRevision(r=>r+1);}
  }catch(e){if(activeRun(ticket))setError(e instanceof Error?e.message:String(e));}
  finally{if(activeRun(ticket))setSamBusy(false);finishRun(ticket,admitted);}
 }
 /** Music intent from the independent music state only (no image `common` spread); `sourceAudio` is the uploaded name for covers. */
 function buildMusicIntent(naming:string,capturedSeed:number,sourceAudio?:string):MusicIntentV1{
  if((aceProfile||flashFamily)&&(pipeline!=='t2m'||musicSource))throw new Error(t(blocked(model!,'cover')||'studio.music.needsSource'));
  return musicIntent({activeLoras,componentOverrides,checkpoint,seed,steps,cfg,sampler,scheduler,family,pipeline,textEncoder,vae,textEncoder2,style:musicStyle,lyrics:musicLyrics,planning:musicPlanning,duration:musicDuration,generation:musicGeneration,abc:musicAbc,audioEncoder:musicEncoder,
   split:!!yueSplit,flash:flashFamily?flash:undefined,ace:aceProfile?{settings:musicAce,duration:aceDuration,split:aceSplit}:undefined,audioEnhance:audioEnhance.intent},naming,capturedSeed,sourceAudio);
 }
 async function runMusic(naming:string,capturedSeed:number):Promise<{job:JobStatus;intent:MusicIntentV1}|undefined>{
  if(needsInput){setError(t(needsInput));return;}
  const sourcePath=pipeline==='cover'?musicSource?.path:undefined;
  if(pipeline==='cover'&&(!sourcePath||!musicEncoder)){setError(t(sourcePath?'studio.music.needsEncoder':'studio.music.needsSource'));return;}
  // Snapshot everything before the first await; later edits belong to the next job.
  const draft=structuredClone(buildMusicIntent(naming,capturedSeed));
  const ticket=beginRun();
  let admitted=false;
  try{
   // A sound-less video or a source too long to decode in one piece is refused here, before any upload.
   if(draft.mode==='cover')await checkMusicSource(sourcePath!);
   if(!activeRun(ticket))return;
   const intent:MusicIntentV1=draft.mode==='cover'?{...draft,sourceAudio:await uploadInput(endpoint,sourcePath!)}:draft;
   if(!activeRun(ticket))return;
   admitted=true;
   const job=await runWorkbenchJob(endpoint,Object.freeze(intent),ticket.admissionEpoch);
   if(activeRun(ticket)){addJob(job);setBrowsed(null);setSelectedOutput(0);setSlider(false);setSelectedJob(job.id);setRecentSeeds(list=>[intent.seed,...list.filter(s=>s!==intent.seed)].slice(0,10));}
   return activeRun(ticket)?{job,intent}:undefined;
  }catch(e){if(activeRun(ticket))setError(e instanceof Error?e.message:String(e));}
  finally{finishRun(ticket,admitted);}
 }
 function buildVideoIntent(vf:VideoFamily,naming:string,out:VideoOutput,nameOf:(item:MediaItem,force?:boolean)=>string,cont:ReturnType<typeof nextStep>=null):VideoIntentV1{
  const intent=videoIntent({activeLoras,componentOverrides,checkpoint,seed,steps,cfg,sampler,scheduler,family,pipeline,textEncoder,vae,submittedPrompts,wildcardSeed:wildcardPacks.preview?wildcardPackSeed:undefined,audioVae,textProjection,spatialUpscaler,lowModel,outputSize,exactSize,fps,video,plan,
   multiPass:multiPassOn?multiPassSetting:undefined,options,chunkHeadroom:optionsPref.chunkHeadroom,enhancedPreview:family&&optionsPref.enhancedPreview!==false?choices?.videoPreviews?.[family.id]:undefined,videoPost,audioEnhance:audioEnhance.intent,h3Scaling,frameVideo,firstFrame,lastFrame,media,videoSource,sourceAudio,sourceStrength,keepSourceAudio:keepSourceAudio&&!beginner /* its switch is an Advanced control */,refs:!choices||choices.nodes.includes('MiniMaxH3AddGuide')?refs:refs.map(({soundtrack:_s,...r})=>r) /* an older ComfyUI cannot anchor a song; it stays a reference */,refmods,
   latentUpscale:latentEnabled?learnedUpscale():regenerateEnabled?regenerateUpscale():undefined,ltxLatentModel:latentEnabled?latentModel:undefined,faceRefine:faceRefine.auto?faceRefineBlock:undefined,streamDecode,dials,dialSpan,audioOnly},vf,naming,out,nameOf,cont);
  return {...intent,...namingOptions(tve.nameStages)};
 }
 const wizardRunning=useRef(false);
 const draftAvailable=isVideo&&videoFamily==='minimax-h3'&&!continuityOn&&!audioOnly;
 const draftProblem=draftAvailable&&keepDraft&&(optionsPref.output?.container??'').startsWith('Animated')?t('studio.drafts.container'):'';
 const draftKept=draftAvailable&&keepDraft&&!draftProblem&&!beginner /* its switch is an Advanced control */;
 async function runVideo(naming:string,out:VideoOutput,capturedSeed:number,step?:{index:number;all:boolean}):Promise<{job:JobStatus;intent:VideoIntentV1}|undefined>{
  if(!videoFamily||!family||!split||!model)return;
  // A restart of the owned backend listens on a new loopback port, which makes the pinned source look foreign. The
  // checkpoint itself is stored under the session on that backend's disk, so an explicit run re-attaches it when this
  // backend still lists it and only blocks when the checkpoint is genuinely gone (issue #87).
  if(step&&plan.source&&plan.source.endpoint!==endpoint){
   if(!await rebindSource()){movie.stopRunAll(moviePlan?.n);return;}
  }
  // Issue #80: a plain Run with Continuity active and no picked source is a new take. It must capture its checkpoint like planner step 0 does.
  if(continuityLtx&&plan.source?.kind==='video'){setError(t('studio.run.cont.ltxNoVideoSource'));movie.stopRunAll(moviePlan?.n);return;}
  const freshTake:ReturnType<typeof nextStep>=!step&&continuityOn&&!plan.source&&!plan.steps.some(s=>s.clipId)?{index:0,continuity:{session:plan.session,sourceId:'',capture:true,action:'',outputMode:plan.outputMode}}
   // A kept draft is such a take in a session of its own; index -1 takes nothing from the plan's steps. A wizard's clips are not kept.
   :!step&&!wizardRunning.current&&draftKept?{index:-1,continuity:{session:DRAFT_SESSION,sourceId:'',capture:true,action:'',outputMode:'full'}}:null;
  const next=step?nextStep(plan):freshTake;
  const cont=next?{...next,continuity:{...next.continuity}}:null;
  if(cont&&!continuityReferences)delete cont.continuity.useReferences;
  if(step&&cont?.index!==step.index){setError(t('studio.run.cont.stale'));return;}
  // Inputs may have changed while Continuity was off; the backend would refuse the other family only after the upload.
  if(step&&continuityH3&&cont?.continuity.sourceId&&chainFamily&&chainFamily!==prospectiveFamily(videoRoleState())){setError(blockMessage('studio.run.video.roles.continuity'));movie.stopRunAll(moviePlan?.n);return;}
  if(step)preparingStep.current=moviePlan?'movie':'user';
  const ticket=beginRun();
  let admitted=false;
  try{
   const uploads=new Set<string>();
   const identify=(item:MediaItem,force=false)=>{const name=!force&&comfyName(item);if(name)return name;uploads.add(item.path!);return item.path!;};
   const draft={...structuredClone(buildVideoIntent(videoFamily,naming,out,identify,cont)),seed:capturedSeed};
   const names=new Map(await Promise.all([...uploads.keys()].map(async path=>[path,await uploadInput(endpoint,path)] as const)));
   // Replace only upload placeholders in the captured draft, never rebuild from controls after awaits.
   const intent=JSON.parse(JSON.stringify(draft),(key,value:unknown)=>['image','file','sourceVideo','firstFrame','lastFrame'].includes(key)&&typeof value==='string'&&names.has(value)?names.get(value):value) as VideoIntentV1;
   if(!activeRun(ticket))return;
   admitted=true;
   const job=await runWorkbenchJob(endpoint,Object.freeze(intent),ticket.admissionEpoch);
   if(activeRun(ticket)){
    addJob(job);setBrowsed(null);setSelectedOutput(0);setSlider(false);setSelectedJob(job.id);setRecentSeeds(list=>[intent.seed,...list.filter(s=>s!==intent.seed)].slice(0,10));
    if(cont&&step){planRun.current={jobId:job.id,...step,ltx:intent.family==='ltx-2',...(moviePlan?{movie:moviePlan.n}:{}),...(cont.continuity.sourceKind==='video'&&(intent.family==='minimax-h3'||intent.family==='minimax-h3-hyperflow')?{imported:{sourceId:cont.continuity.sourceId,width:intent.width,height:intent.height,modeFamily:intent.h3.mode==='REF2VA'?'ref2va' as const:'fl2va' as const}}:{})};setPlan(p=>({...p,steps:p.steps.map((x,i)=>i===cont.index?{...x,jobId:job.id}:x)}));
     movie.trackShot(job,intent,cont.index);}
   }
   if(cont&&step&&activeRun(ticket)){
    if(job.state==='succeeded')void runner.pinClip(job);
    else if(job.state==='failed'||job.state==='cancelled')movie.endStep();
   }
   return activeRun(ticket)?{job,intent}:undefined;
  }catch(e){if(activeRun(ticket)){setError(e instanceof Error?e.message:String(e));movie.stopRunAll(moviePlan?.n);}}
  finally{if(step)preparingStep.current=null;finishRun(ticket,admitted);}
 }
 // Re-attach the plan's pinned source to the current backend endpoint. The read happens only on an explicit run, keeps
 // the plan's clip id, and says so when the session no longer lists that checkpoint.
 async function rebindSource():Promise<boolean>{
  const source=plan.source;
  if(!source||source.endpoint===endpoint)return true;
  try{
   const session=await (continuityLtx?readLtxSession:readH3Session)(endpoint,plan.session);
   const found=(source.kind==='video'
    ? session.clips.some(c=>c.importedVideo?.sourceId===source.clipId)
    : session.clips.some(c=>c.clipId===source.clipId));
   if(!found||!live.current){setError(t('studio.run.cont.sourceEndpointChanged'));return false;}
   setPlan(plan=>({...plan,source:{...plan.source!,endpoint}}));setSourceRebound(true);return true;
  }catch(e){if(live.current)setError(e instanceof Error?e.message:String(e));return false;}
 }
 useQueueObserver(queue,{native,samBusy,media,setError,
  // Re-reading admitted mask jobs must not replace an explicitly adopted editor draft.
  onRecovered:next=>{if(!media)setSelectedJob(id=>id||next.jobs.filter(job=>!job.intent||!isSam3Intent(job.intent)).at(-1)?.id||'');},
  onSucceeded:()=>setOutputRevision(r=>r+1),
  onPlanStepDone:job=>void runner.pinClip(job),onPlanStepEnded:movie.endStep});
 // The planner's runner: pins each step's clip and, under Run all, starts the next one. Its effect belongs here, after the observer's.
 const chainStartError=()=>lastError.current||(!native?t('studio.backendHelp'):backendPending?t('studio.run.backendPending'):historyProblems.length?t('studio.history.blocked',{items:historyProblems.join(' · ')}):unavailable.length?t('studio.quick.unavailable',{names:unavailable.join(', ')}):t('wizards.run.notStarted'));
 const runner=useContinuityRunner(queue,movie,{plan,on:continuityOn,planOf,setPlanOf},{run:step=>run(undefined,step),samBusy,wildcards:wildcardPacks,
  unready:historyProblems.length>0||unavailable.length>0,forgetError:()=>{lastError.current='';},startError:chainStartError,setError,t});
 async function stop(){
  if(stopLock.current)return;
  const settleChain=movie.stopAll();
  beginStop();setSamBusy(false);
  try{
   if(!stopAvailable)throw new Error(t('studio.run.stop.unsupported'));
   const next=await stopWorkbench();
   if(!live.current)return;
   adoptSnapshot(next);
   for(const job of next.jobs)stopped.current.add(job.id);
   settleChain(next.jobs);
   // Unresolved jobs settle via polling or stay dismissed; details go to the native log only.
   if(next.outcome!=='partial')setStopStatus(t(`studio.run.stop.${next.outcome}`));
  }catch(e){if(live.current){setError(`${t('studio.run.stop.failed')} ${e instanceof Error?e.message:String(e)}`);setRecovered(false);}}
  finally{endStop();}
 }
 // Ctrl+Enter presses Run itself, so a disabled Run stays disabled. Not from a retained hidden tab or over a dialog.
 const runButton=useRef<HTMLButtonElement>(null);
 useEffect(()=>{
  const key=(e:KeyboardEvent)=>{
   if(e.key!=='Enter'||!(e.ctrlKey||e.metaKey)||e.shiftKey||e.altKey||e.repeat||e.isComposing)return;
   const button=runButton.current;
   if(!button||button.closest('[hidden]')||document.querySelector('dialog[open]'))return;
   e.preventDefault();button.click();
  };
  window.addEventListener('keydown',key);return()=>window.removeEventListener('keydown',key);
 },[]);
 // Right-click on an active queue entry offers stopping just that generation.
 const [jobMenu,setJobMenu]=useState<{x:number;y:number;job:JobStatus;trigger:HTMLButtonElement;path?:string}|null>(null);
 useEffect(()=>{if(!jobMenu)return;const close=()=>setJobMenu(null);const key=(e:KeyboardEvent)=>{if(e.key==='Escape'){e.preventDefault();jobMenu.trigger.focus();close();}};
  window.addEventListener('click',close);window.addEventListener('keydown',key);window.addEventListener('resize',close);
  return()=>{window.removeEventListener('click',close);window.removeEventListener('keydown',key);window.removeEventListener('resize',close);};},[jobMenu]);
 async function stopJob(job:JobStatus){
  const selected=jobs.find(j=>j.id===job.id);
  if(itemStopLock.current||stopLock.current||!selected||!stoppable(selected))return;
  const generation=preparationGeneration.current;
  itemStopLock.current=true;setError('');setStopStatus('');
  // Only this job owns the H3 sequence; peer preparations and admission keep their tickets.
  if(planRun.current?.jobId===selected.id)movie.endStep();
  movie.stopShot(selected.id);
  try{const next=await stopWorkbenchJob(selected);if(!live.current||generation!==preparationGeneration.current)return;reobserve();setJobs(list=>list.map(j=>j.id===next.id?next:j));if(next.error)setError(`${t('studio.run.stop.failed')} ${next.error}`);}
  catch(e){if(live.current&&generation===preparationGeneration.current)setError(`${t('studio.run.stop.failed')} ${e instanceof Error?e.message:String(e)}`);}
  finally{itemStopLock.current=false;}
 }
 // Picking media on the strip takes over the preview until the next job is selected.
 const select=(item:MediaItem)=>{if(historyDraft)setHistorySourceSelected(true);setBrowsed(null);setSelectedJob('');if(media?.src===item.src)return;sourceEpoch.current++;setEditorSnapshot(undefined);setMedia(item);setLayers([]);setMasked(false);};
 // A dock tile dropped on the editor becomes a layer at its original size, centred on the drop point (image-to-image only).
 const insertLayer=(item:MediaItem,at:{x:number;y:number})=>{
  if(!source||!media)return;
  const name=comfyName(item),version=sourceEpoch.current;
  if(!name||item.media!=='image'||layers.length>=4){setError(t('studio.run.edit.insertHint'));return;}
  if(pipeline!=='i2i'){pickPipeline('i2i',true);setEdit('resample');}
  const draftVersion=draftEpoch.current;
  const probe=new Image();
  probe.onload=()=>{
   if(!live.current||sourceEpoch.current!==version||draftEpoch.current!==draftVersion)return;
   if(!(probe.naturalWidth>0&&probe.naturalHeight>0)){setError(t('studio.editor.insertFailed'));return;}
   const scale=Math.min(1,8192/probe.naturalWidth,8192/probe.naturalHeight); // original pixel size, capped at the 8192 px layer limit
   const width=Math.max(8,Math.round(probe.naturalWidth*scale)),height=Math.max(8,Math.round(probe.naturalHeight*scale));
   const cx=Number.isFinite(at.x)?at.x:source.width/2,cy=Number.isFinite(at.y)?at.y:source.height/2;
   const layer:ImageLayer={id:crypto.randomUUID(),name,src:item.src,visible:true,width,height,x:Math.max(1-width,Math.min(source.width-1,Math.round(cx-width/2))),y:Math.max(1-height,Math.min(source.height-1,Math.round(cy-height/2)))};
   setLayers(list=>list.length>=4?list:[...list,layer]);
  };
  probe.onerror=()=>{if(live.current&&sourceEpoch.current===version&&draftEpoch.current===draftVersion)setError(t('studio.editor.insertFailed'));};
  probe.src=item.src;
 };
 // The shared shell owns viewport sizing; observe this pane only to bound dock resizing.
 const shell=useRef<HTMLDivElement>(null);const [bodyHeight,setBodyHeight]=useState(600);
 // Model discovery is explicit; returning to the window must not invalidate Run readiness.

 useEffect(()=>{if(browsed)shell.current?.querySelectorAll<HTMLMediaElement>('.wb-current-preview video, .wb-current-preview audio').forEach(el=>{if(!el.paused)el.pause();});},[browsed?.src]);
 useLayoutEffect(()=>{
  const measure=()=>{const el=shell.current;if(el?.clientWidth)setBodyWidth(el.clientWidth);if(el?.clientHeight)setBodyHeight(el.clientHeight);};measure();
  window.addEventListener('resize',measure);
  const ro=typeof ResizeObserver==='undefined'?null:new ResizeObserver(measure);if(shell.current)ro?.observe(shell.current);
  return()=>{window.removeEventListener('resize',measure);ro?.disconnect();};
 },[]);
 const sideSize=clamp(settingsWidth,220,Math.max(220,bodyWidth-128-320-20));
 const queueSize=clamp(queueWidth,128,Math.max(128,bodyWidth-sideSize-320-20));
 const sideMax=Math.max(220,bodyWidth-queueSize-320-20),queueMax=Math.max(128,bodyWidth-sideSize-320-20);
 const dockMax=Math.max(120,bodyHeight-260),dockSize=clamp(dockHeight,120,dockMax);
 const promptMax=Math.max(80,bodyHeight-320),promptSize=clamp(promptHeight,80,promptMax);
 const dragCleanup=useRef<()=>void>(()=>{});
 useEffect(()=>()=>dragCleanup.current(),[]);
 const dragPane=(e:React.PointerEvent<HTMLDivElement>,start:number,min:number,max:number,set:(n:number)=>void,vertical=false,reverse=false)=>{
  if(e.button!==0)return;e.preventDefault();dragCleanup.current();
  const el=e.currentTarget,id=e.pointerId,at=vertical?e.clientY:e.clientX,sign=vertical||reverse?-1:1;
  el.setPointerCapture?.(id);
  const stop=()=>{window.removeEventListener('pointermove',move);window.removeEventListener('pointerup',up);window.removeEventListener('pointercancel',cancel);window.removeEventListener('keydown',escape);el.removeEventListener('lostpointercapture',cancel);if(el.hasPointerCapture?.(id))el.releasePointerCapture(id);dragCleanup.current=()=>{};};
  const move=(ev:PointerEvent)=>{if(ev.pointerId===id)set(clamp(start+((vertical?ev.clientY:ev.clientX)-at)*sign,min,max));};
  const up=(ev:PointerEvent)=>{if(ev.pointerId===id)stop();};
  const cancel=()=>{set(start);stop();};
  const escape=(ev:KeyboardEvent)=>{if(ev.key==='Escape'){ev.preventDefault();cancel();}};
  window.addEventListener('pointermove',move);window.addEventListener('pointerup',up);window.addEventListener('pointercancel',cancel);window.addEventListener('keydown',escape);el.addEventListener('lostpointercapture',cancel);dragCleanup.current=stop;
 };
 const resizeKey=(e:React.KeyboardEvent,start:number,min:number,max:number,set:(n:number)=>void,vertical=false,reverse=false)=>{
  const delta=(e.key===(vertical?'ArrowUp':'ArrowRight')?1:e.key===(vertical?'ArrowDown':'ArrowLeft')?-1:0)*(reverse?-1:1);
  if(e.key==='Home'||e.key==='End'||delta){e.preventDefault();set(e.key==='Home'?min:e.key==='End'?max:clamp(start+delta*(e.shiftKey?64:16),min,max));}
 };
 // Arrow on a pane's edge line: fully hides the pane (state stays mounted) and shows it again.
 const paneToggle=(hidden:boolean,setHidden:(v:boolean)=>void,pane:'settings'|'dock'|'prompt',controls:string,left?:number)=>{const label=t(`studio.layout.${pane}${hidden?'Expand':'Collapse'}`);return <button type="button" className="wb-pane-toggle" data-pane-toggle={pane} data-dir={pane==='settings'?(hidden?'right':'left'):(hidden?'up':'down')} aria-expanded={!hidden} aria-controls={controls} aria-label={label} title={label} style={left===undefined?undefined:{left}} onClick={()=>{dragCleanup.current();setHidden(!hidden);}}><svg viewBox="0 0 24 24" aria-hidden="true" fill="none" stroke="currentColor" strokeWidth="2.5" strokeLinecap="round" strokeLinejoin="round"><path d="m6 9 6 6 6-6"/></svg></button>;};
 const columnHandle=(side:'settings'|'queue')=>{const left=side==='settings',size=left?sideSize:queueSize,min=left?220:128,max=left?sideMax:queueMax,set=left?setSettingsWidth:setQueueWidth,locked=left&&settingsHidden;return <div className="wb-column-handle" role="separator" tabIndex={0} aria-orientation="vertical" aria-label={t(`studio.layout.${side}`)} title={t(`studio.layout.${side}`)} aria-controls={`studio-${side}`} aria-valuemin={min} aria-valuemax={max} aria-valuenow={size} data-locked={locked||undefined} onKeyDown={e=>{if(!locked)resizeKey(e,size,min,max,set,false,!left);}} onPointerDown={e=>{if(!locked)dragPane(e,size,min,max,set,false,!left);}}/>;};
 const shown=jobs.find(j=>j.id===selectedJob)??null;
 const fault=useMediaFault(media?.src,shown?.id,browsed?.src,slider),mediaFault=fault.text;
 const [previewVisible,setPreviewVisible]=useState(false);
 useLayoutEffect(()=>{
  if(!shown?.temporalPreview){setPreviewVisible(false);return;}
  const update=()=>setPreviewVisible(!document.hidden&&!shell.current?.closest('[hidden]'));
  const observer=new MutationObserver(update);
  for(let element:HTMLElement|null=shell.current;element;element=element.parentElement)observer.observe(element,{attributes:true,attributeFilter:['hidden']});
  document.addEventListener('visibilitychange',update);update();
  return()=>{observer.disconnect();document.removeEventListener('visibilitychange',update);};
 },[!!shown?.temporalPreview]);
 const previewIntent=shown?.intent&&isVideoIntent(shown.intent)?shown.intent:undefined;
 const previewDuration=previewIntent?previewIntent.frames/previewIntent.frameRate:undefined;
 const temporalPreview=shown?.state==='running'&&previewVisible&&!browsed&&!planVisible&&(!beginner||beginnerPage==='generate')&&optionsPref.enhancedPreview!==false&&previewIntent?shown.temporalPreview:undefined;
 const paired=!!shown?.outputs.some(o=>o.role==='original'||o.role==='processed');
 const outputIndex=paired&&shown?.outputs[selectedOutput]?selectedOutput:0;
 const audioOutputIndex=shown?.outputs[selectedOutput]?selectedOutput:0;
 const visibleOutputs=shown?(paired?[shown.outputs[outputIndex]]:shown.outputs):[];
 const terminalOutput=(job:JobStatus)=>(job.state==='succeeded'||job.state==='failed'||job.state==='cancelled')&&job.outputs.length>0;
 // #88: a selected/restored job probes native output availability so a missing file is
 // reported in place (row marked unavailable, chooser disabled) instead of dropping the
 // job, its selection or its remaining playable outputs.
 const [outputAvailability,setOutputAvailability]=useState<Record<string,HistoryOutputAvailability[]>>({});
 const outputMissing=(jobId:string,index:number)=>outputAvailability[jobId]?.[index]==='missing';
 const visibleMissing=shown?shown.outputs.filter((_,index)=>outputMissing(shown.id,index)).length:0;
 useEffect(()=>{
  if(!shown||!terminalOutput(shown)||!shown.outputRoot||shown.outputs.length===0)return;
  let alive=true;
  const id=shown.id;
  checkHistoryOutputs(id).then(availability=>{if(alive)setOutputAvailability(previous=>({...previous,[id]:availability}));}).catch(()=>{});
  return()=>{alive=false;};
 },[shown?.id,shown?.outputRoot,shown?.state,shown?.outputs.length]);
 const duration=(job:JobStatus)=>{const value=generationDuration(job,locale);return value!==null?<span data-generation-duration> · {value}</span>:null;};
 // Remaining-time estimate per active job from client-observed step updates; idempotent per render, dropped once the job leaves sampling.
 const etas=useRef(new Map<string,StepEta>());
 const eta=(job:JobStatus)=>{const p=(job.state==='queued'||job.state==='running')&&job.phase!=='audio'&&job.progress;if(!p){etas.current.delete(job.id);return null;}const now=Date.now(),next=observeStep(etas.current.get(job.id),p,now);etas.current.set(job.id,next);const left=stepRemaining(next,now);return left===null?null:<span data-step-eta> · {t('studio.run.eta',{time:formatEta(left,locale)})}</span>;};
 // Issue #92: an optional native audio stage keeps a job running after its backend pass has finished. The
 // finished backend counter must not stay on screen — it reads as a job stuck at 100 % — so the stage
 // names itself and reports the media milliseconds it has actually processed (the step ETA law does not
 // apply to it).
 const audioWorkingKey=(job:JobStatus)=>job.postStage?.mode==='stems'?'studio.run.audioWorking.stems':job.postStage?.mode==='deep'?'studio.run.audioWorking.deep':job.postStage?.mode==='clean'?'studio.run.audioWorking.clean':'studio.run.audioWorking';
 // Queue rows of waiting and running jobs: time as this window measured it, since the native status carries none before the end.
 const spans=useRef(new Map<string,StateSpan>());
 const liveRow=(job:JobStatus)=>{
  if(job.state!=='queued'&&job.state!=='running'){spans.current.delete(job.id);return null;}
  const now=Date.now(),span=observeState(spans.current.get(job.id),job.state,now);spans.current.set(job.id,span);
  const i=job.intent,d=i&&(isImageIntent(i)||isVideoIntent(i)||isMusicIntent(i)||isVideoEnhanceIntent(i))?describeIntent(i):null,facts=d?[d.steps!==null&&`${d.steps} ${t('studio.run.steps')}`,d.seed!==null&&`${t('studio.run.seed')} ${d.seed}`,d.model.split(/[\\/]/).pop()].filter(Boolean).join(' · '):job.id.slice(0,8);
  return <span data-queue-live title={facts}><span data-queue-elapsed title={t('studio.jobs.elapsedHint')}>{clock(now-span.since)}</span> · {facts}</span>;
 };
 const workingLabel=(job:JobStatus)=>job.phase==='audio'?t(audioWorkingKey(job)):t('studio.run.working');
 const progressText=(job:JobStatus)=>job.progress?(job.progressUnit==='milliseconds'?<>{formatEta(job.progress.value,locale)} / {formatEta(job.progress.max,locale)}</>:<>{job.samplingPass&&<>{t('studio.jobs.pass',{pass:String(job.samplingPass.pass),of:String(job.samplingPass.of)})} · </>}{job.progress.value}/{job.progress.max}</>):null;
 // Metadata is an overlay on the preview, opened on demand, so the stage keeps the column's width.
 const [metaOpen,setMetaOpen]=usePref('studio.run.metadataOpen',false,isBoolean);
 // A queue pick of an edit job brings its source back into the editor (with the job's mode) when no other draft is open,
 // e.g. after ✕ or browsing elsewhere; an open draft with masks or inserted layers is never replaced.
 const pickJob=(j:JobStatus,index=0)=>{
  setSelectedOutput(index);setSlider(false);
  setBrowsed(null);
  setSelectedJob(j.id); // Preview only: restoring a job's settings is the explicit Reuse action.
 };
 const clearSource=()=>{setSelectedJob('');sourceEpoch.current++;setEditorSnapshot(undefined);setMedia(null);setLayers([]);setMasked(false);};
 const closePreview=()=>{if(browsed){setBrowsed(null);return;}if(isVideo&&firstFrame){removeVideoRole('first');return;}clearSource();};
 const pairedOriginal=shown?.outputs.find(o=>o.role==='original');
 const pairedProcessed=shown?.outputs.find(o=>o.role==='processed');
 const originalItem=shown?sources[shown.id]:undefined;
 const original=paired?(shown?.outputRoot&&pairedOriginal&&pairedProcessed?convertFileSrc([shown.outputRoot,pairedOriginal.subfolder,pairedOriginal.filename].filter(Boolean).join('/')):undefined):shown?sources[shown.id]?.src:undefined;
 // Edit jobs open side by side: the live editor (masks/layers kept until a new image is sent to edit) left, the render right.
 // While an edit draft is open, any queue pick opens beside it, so its controls never vanish behind a result.
 const sideBySide=!paired&&!!shown&&(!!original||(pipeline==='i2i'&&!!editableSource))&&!(slider&&original);
 const editorLeft=sideBySide&&!!editableSource&&(!original||original===media?.src);
 // What still blocks Run is shown on the preview, where the missing pick or mask belongs (the mask only while the editor is visible).
 const hint=backendPending?'studio.run.backendPending':sizeError||(inpaint&&!masked&&(!shown||editorLeft)?'studio.run.edit.needsMask':'');
 // Click a render (or a browsed picture) for a full-window, zoomable view.
 const [viewer,setViewer]=useState<{src:string;alt:string;item?:MediaItem}|null>(null); const fileSrc=(job:JobStatus,o:JobStatus['outputs'][number])=>job.outputRoot?convertFileSrc([job.outputRoot,o.subfolder,o.filename].filter(Boolean).join('/')):null;
 const openImage=(event:React.MouseEvent<HTMLImageElement>,item:MediaItem)=>{
  const image=event.currentTarget;
  if(containedImageHit({x:event.clientX,y:event.clientY},{width:image.naturalWidth,height:image.naturalHeight},image.getBoundingClientRect()))setViewer({src:item.src,alt:item.name,item});
 };
 // Local outputs retain their captured root; rootless playback stays bound to the job endpoint (Linux uses NativeVideo).
 // Linux plays audio through libmpv like video: WebKitGTK has no FLAC decoder and never plays asset:// media.
 const videoStart=useVideoStart();
 const audioPlayer=(item:MediaItem,src:string|undefined,active=true,output=false)=>linuxVideo&&item.path?<NativeVideo key={item.path} source={{path:item.path}} label={item.name} active={active} audioOnly/>
  :<audio key={item.src} data-output-audio={output||undefined} src={src} controls aria-label={item.name} onError={fault.onError}/>;
 const videoSrc=(job:JobStatus,o:JobStatus['outputs'][number])=>fileSrc(job,o)??backendView(job.baseUrl,new URLSearchParams({filename:o.filename,subfolder:o.subfolder,type:o.type}));
 const num=(id:string,value:number,set:(n:number)=>void,min:number,max:number,step:number,fixed?:string,slider=false)=><label key={id} className="wb-field"><span>{t(`studio.run.${id}`)}</span><NumberField data-num={id} inputMode="numeric" text={String(value)} onCommit={set} reject={false} min={min} max={max} step={step} disabled={!!fixed} title={fixed}/>
  {/* Pointer shortcut for the number field above, which stays the labelled, keyboard-reachable control. */}
  {slider&&<input type="range" className="wb-slider" aria-hidden="true" tabIndex={-1} value={value} min={min} max={max} step={step} disabled={!!fixed} onChange={e=>set(Number(e.target.value))}/>}</label>;
 const outputItem=(job:JobStatus,o:JobStatus['outputs'][number]):MediaItem=>({name:o.filename,media:o.format?.startsWith('audio/')||/\.(wav|mp3|flac|ogg|m4a)$/i.test(o.filename)?'audio':isVideoOut(o)?'video':'image',src:fileSrc(job,o)??'',...(job.outputRoot?{path:[job.outputRoot,o.subfolder,o.filename].filter(Boolean).join('/')}:{})});
 useEffect(()=>{
  const moved=(event:Event)=>{
   const move=(event as CustomEvent<MediaRelocation>).detail;
   if(!move||typeof move.oldPath!=='string'||typeof move.path!=='string')return;
   const oldSrc=native?convertFileSrc(move.oldPath):move.oldPath,newSrc=native?convertFileSrc(move.path):move.path;
   const repair=(item:MediaItem|null)=>item?relocatedMediaItem(item,move):null;
   setMedia(repair);setBrowsed(repair);relocateReferences(move,oldSrc,newSrc);setMusicSource(repair);setRolePick(repair);setImageReferencePick(repair);
   setMediaSize(value=>value&&sameMediaSrc(value.src,oldSrc)?{...value,src:newSrc}:value);
   setRefSize(value=>value&&sameMediaSrc(value.src,oldSrc)?{...value,src:newSrc}:value);
   const repairSize=(size:(Size&{src:string})|null)=>size&&sameMediaSrc(size.src,oldSrc)?{...size,src:newSrc}:size;
   for(const [key,draft] of drafts.current)drafts.current.set(key,{...draft,musicSource:repair(draft.musicSource),sourceVideo:repair(draft.sourceVideo),sourceVideoSize:repairSize(draft.sourceVideoSize),media:repair(draft.media),mediaSize:repairSize(draft.mediaSize),lastFrame:repair(draft.lastFrame),lastOnlySrc:sameMediaSrc(draft.lastOnlySrc,oldSrc)?newSrc:draft.lastOnlySrc,refs:draft.refs.map(r=>({...r,item:relocatedMediaItem(r.item,move)})),imageRefs:draft.imageRefs.map(r=>({...r,item:relocatedMediaItem(r.item,move)}))});
   const advanced=advancedReferences.current;if(advanced){advanced.sourceVideo=repair(advanced.sourceVideo);advanced.lastFrame=repair(advanced.lastFrame);advanced.lastOnlySrc=sameMediaSrc(advanced.lastOnlySrc,oldSrc)?newSrc:advanced.lastOnlySrc;advanced.refs=advanced.refs.map(r=>({...r,item:relocatedMediaItem(r.item,move)}));advanced.imageRefs=advanced.imageRefs.map(r=>({...r,item:relocatedMediaItem(r.item,move)}));}
   setSources(values=>Object.fromEntries(Object.entries(values).map(([key,item])=>[key,relocatedMediaItem(item,move)])));
   setJobs(values=>values.map(job=>job.outputRoot?relocatedJob(job,job.outputRoot,move):job));
   if(outputDir){
    const relative=move.path.replace(/\\/g,'/').slice(outputDir.replace(/\\/g,'/').replace(/\/+$/,'').length+1);
    setLayers(values=>values.map(layer=>sameMediaSrc(layer.src,oldSrc)?{...layer,src:newSrc,name:`${relative} [output]`}:layer));
   }
   setViewer(value=>value&&sameMediaSrc(value.src,oldSrc)?{src:newSrc,alt:move.path.split(/[\\/]/).at(-1)!,item:value.item?relocatedMediaItem(value.item,move):undefined}:value);
  };
  window.addEventListener('deas-media-relocated',moved);return()=>window.removeEventListener('deas-media-relocated',moved);
 },[native,outputDir]);
 useEffect(()=>{
  const removed=(event:Event)=>{
   const {deleted}=(event as CustomEvent<MediaDeletion>).detail;
   const paths=new Set(deleted.map(normalizedMediaPath)),srcs=new Set(deleted.map(path=>native?convertFileSrc(path):path));
   const missing=(item:MediaItem|null|undefined)=>!!item?.path&&paths.has(normalizedMediaPath(item.path));
   const keep=(item:MediaItem|null)=>missing(item)?null:item;
   setMedia(keep);setBrowsed(keep);dropReferences(missing,srcs);setMusicSource(keep);setRolePick(keep);setImageReferencePick(keep);
   setRefSize(value=>value&&srcs.has(value.src)?null:value);
   setSources(values=>Object.fromEntries(Object.entries(values).filter(([,item])=>!missing(item))));
   setLayers(values=>values.filter(layer=>!srcs.has(layer.src)));setViewer(value=>value&&(srcs.has(value.src)||missing(value.item))?null:value);
   for(const [key,draft] of drafts.current)drafts.current.set(key,{...draft,media:keep(draft.media),mediaSize:missing(draft.media)?null:draft.mediaSize,musicSource:keep(draft.musicSource),sourceVideo:keep(draft.sourceVideo),sourceVideoSize:missing(draft.sourceVideo)?null:draft.sourceVideoSize,lastFrame:keep(draft.lastFrame),lastOnlySrc:draft.lastOnlySrc&&srcs.has(draft.lastOnlySrc)?null:draft.lastOnlySrc,imageRefs:draft.imageRefs.filter(ref=>!missing(ref.item)),refs:draft.refs.filter(ref=>!missing(ref.item)),layers:draft.layers.filter(layer=>!srcs.has(layer.src)),...(missing(draft.media)?{editor:undefined,masked:false}:{})});
   const advanced=advancedReferences.current;if(advanced){advanced.sourceVideo=keep(advanced.sourceVideo);advanced.lastFrame=keep(advanced.lastFrame);advanced.lastOnlySrc=advanced.lastOnlySrc&&srcs.has(advanced.lastOnlySrc)?null:advanced.lastOnlySrc;advanced.refs=advanced.refs.filter(ref=>!missing(ref.item));advanced.imageRefs=advanced.imageRefs.filter(ref=>!missing(ref.item));}
   if(missing(media)){sourceEpoch.current++;setMediaSize(null);setLayers([]);setMasked(false);setEditorSnapshot(undefined);}
   // Historical intent is retained; the deleted file is no longer the active preview.
   // #88: the job stays selected and its remaining outputs stay playable; only the deleted
   // rows are marked unavailable.
   setOutputAvailability(previous=>{
     const next={...previous};
     for(const job of jobs){
       const flagged:number[]=[];
       job.outputs.forEach((output,index)=>{if(missing(outputItem(job,output)))flagged.push(index);});
       if(flagged.length===0)continue;
       const slots=next[job.id]??job.outputs.map(()=>'unvalidated' as HistoryOutputAvailability);
       for(const index of flagged)slots[index]='missing';
       next[job.id]=slots;
     }
     return next;
   });
  };
  window.addEventListener('deas-media-deleted',removed);return()=>window.removeEventListener('deas-media-deleted',removed);
 },[native,media,jobs,selectedJob]);
 // Post-process takes the shown render (its submitted size), else the current edit source.
 const isVideoOut=(o:JobStatus['outputs'][number])=>!!o.format?.startsWith('video/')||/\.(webm|mkv|mp4|avif)$/i.test(o.filename);
 // The Slider compare layers two web <video> elements (libmpv cannot clip one surface over another); WebKitGTK never plays asset:// video, so on Linux both sides play from blob: copies.
 const compareOut=shown&&original&&slider&&terminalOutput(shown)&&shown.outputRoot?pairedProcessed??shown.outputs[0]:undefined;
 const compareBlob=linuxVideo&&!!compareOut&&isVideoOut(compareOut);
 const compareOriginal=useBlobSrc(original,compareBlob),compareEdited=useBlobSrc(shown&&compareOut?fileSrc(shown,compareOut)??undefined:undefined,compareBlob);
 const compareFault=compareBlob?compareOriginal.error??compareEdited.error??'':'';
 // Full view steps through finished local image results in queue order (each paired product in role order); video/audio are skipped.
 const viewerList=jobs.flatMap(j=>terminalOutput(j)&&j.outputRoot?j.outputs.map(o=>outputItem(j,o)).filter(i=>i.media==='image'||i.media==='video'):[]);
 // Prefer exactly the visible media; a rootless/unfinished selected job cannot borrow another row's path.
 const samVideoSource=browsed??(shown?(terminalOutput(shown)&&shown.outputs[audioOutputIndex]?outputItem(shown,shown.outputs[audioOutputIndex]):null):media);
 const samVideoOutput=(item:MediaItem)=>!!item.path&&jobs.some(job=>job.intent?.recipeId==='sam3-video-mask'&&job.outputs.some(o=>{const path=outputItem(job,o).path;return path&&normalizedMediaPath(path)===normalizedMediaPath(item.path!);}));
 const {cuts,sceneThreshold,...samVideoBase}=sam.video;
 const samVideoDraft:Sam3VideoMaskIntentV1={recipeId:'sam3-video-mask',version:1,...samVideoBase,...(cuts?{sceneThreshold}:{}),sourceVideo:'pending.mp4',outputPrefix:'DEAS/SAM3/face-mask'};
 const samVideoMissing=sam3VideoNodes.filter(node=>node!=='DEAS_SAM3VideoWindow'&&!choices?.nodes.includes(node));
 const samVideoUnavailable=!native?t('studio.sam.native'):!endpoint.trim()?t('studio.samVideo.noBackend'):!choices?t('studio.sam.checking')
  :!choices.nodes.includes('DEAS_SAM3VideoWindow')?t('studio.samVideo.adapter')
  :cuts&&!choices.nodes.includes('DEAS_SAM3ShotMask')?t('studio.samVideo.cutsAdapter')
  :samVideoMissing.length?t('studio.samVideo.core',{names:samVideoMissing.join(', ')})
  :!sam.checkpoint||!sam.files.includes(sam.checkpoint)?t('studio.sam.missingModel')
  :samVideoSource?.media!=='video'?t('studio.samVideo.noSource'):!samVideoSource.path?t('studio.samVideo.localSource')
  :!isSam3VideoIntent(samVideoDraft)?t('studio.samVideo.invalid'):'';
 async function analyzeFaceMasks(){
  if(lock.current||samVideoUnavailable||serialBlocked||admissionBlocked||scanning||!samVideoSource?.path||!isVideo||!isH3Video(videoFamily))return;
  const sourcePath=samVideoSource.path,capturedEndpoint=endpoint,draft=Object.freeze({...samVideoDraft});
  const ticket=beginRun();let admitted=false;
  try{
   const sourceVideo=await uploadInput(capturedEndpoint,sourcePath);
   if(!activeRun(ticket))return;
   const intent=Object.freeze({...draft,sourceVideo});
   if(!isSam3VideoIntent(intent))throw new Error(t('studio.samVideo.invalid'));
   admitted=true;const job=await runWorkbenchJob(capturedEndpoint,intent,ticket.admissionEpoch);
   if(activeRun(ticket)){addJob(job);setBrowsed(null);setSelectedOutput(0);setSlider(false);setSelectedJob(job.id);}
  }catch(e){if(activeRun(ticket))setError(e instanceof Error?e.message:String(e));}
  finally{finishRun(ticket,admitted);}
 }
 // Read-only look at the faces of the shown video; the ticks belong to that video and stay until another look.
 const [faceLook,setFaceLook]=useState<{jobId:string;source:string;settings:string}|null>(null);
 const [faceFound,setFaceFound]=useState<{source:string;settings:string;preview:FacePreview;sheet:string}|null>(null);
 const [facesOff,setFacesOff]=useState<ReadonlySet<number>>(new Set());
 const faceDetection={samCheckpoint:sam.checkpoint,threshold:sam.threshold,maxObjects:sam.video.maxObjects,detectInterval:sam.video.detectInterval,...(sam.video.cuts?{sceneThreshold:sam.video.sceneThreshold}:{})};
 const faceDetectionKey=JSON.stringify(faceDetection);
 const facesHere=faceFound&&samVideoSource?.path&&normalizedMediaPath(samVideoSource.path)===faceFound.source?faceFound:null;
 const faceLookJob=faceLook?jobs.find(j=>j.id===faceLook.jobId):undefined;
 const faceLookDone=faceLookJob?.state==='succeeded'&&!!faceLookJob.outputRoot;
 useEffect(()=>{
  if(!faceLook||faceLookJob&&['queued','running','unknown'].includes(faceLookJob.state))return;
  const look=faceLook;setFaceLook(null);
  if(!faceLookJob)return; // cleared from the queue
  const sheet=faceLookDone&&faceLookJob.outputs[0]?outputItem(faceLookJob,faceLookJob.outputs[0]):null;
  if(!sheet?.path)return;
  void readImageMetadata(sheet.path).then(rows=>{
   if(!live.current)return;
   const preview=facePreviewOf(rows);
   if(!preview){setError(t('studio.faceTracks.unreadable'));return;}
   setFacesOff(new Set());setFaceFound({source:look.source,settings:look.settings,preview,sheet:sheet.src});
  }).catch(e=>{if(live.current)setError(e instanceof Error?e.message:String(e));});
 },[faceLook,faceLookJob?.state,faceLookDone]); // eslint-disable-line react-hooks/exhaustive-deps
 const faceLookUnavailable=samVideoSource?.media!=='video'?t('studio.samVideo.noSource'):!samVideoSource.path?t('studio.samVideo.localSource')
  :faceRefineSetup||(choices&&!choices.nodes.includes(facePreviewNode)?t('studio.faceTracks.adapter'):'');
 async function lookForFaces(){
  if(lock.current||faceLookUnavailable||serialBlocked||admissionBlocked||scanning||!samVideoSource?.path||!isVideo||!isH3Video(videoFamily))return;
  const sourcePath=samVideoSource.path,capturedEndpoint=endpoint,settings=faceDetectionKey;
  const draft:Omit<H3FaceTracksIntentV1,'sourceVideo'>=Object.freeze({recipeId:'h3-face-tracks',version:1,...faceDetection,outputPrefix:'DEAS/SAM3/faces'});
  const ticket=beginRun();let admitted=false;
  try{
   const sourceVideo=await uploadInput(capturedEndpoint,sourcePath);
   if(!activeRun(ticket))return;
   // The video stays on screen: its faces are chosen beside it, the sheet is only their carrier.
   admitted=true;const job=await runWorkbenchJob(capturedEndpoint,Object.freeze({...draft,sourceVideo}),ticket.admissionEpoch);
   if(activeRun(ticket)){addJob(job);setFaceLook({jobId:job.id,source:normalizedMediaPath(sourcePath),settings});}
  }catch(e){if(activeRun(ticket))setError(e instanceof Error?e.message:String(e));}
  finally{finishRun(ticket,admitted);}
 }
 const faceRefineUnavailable=faceRefineSetup||(samVideoSource?.media!=='video'?t('studio.samVideo.noSource'):!samVideoSource.path?t('studio.samVideo.localSource')
  :!checkpoint||!textEncoder||!vae||!audioVae?t('studio.faceRefine.models')
  :choices&&faceRefineStreamNodes.some(node=>!choices.nodes.includes(node))?t('studio.samVideo.core',{names:faceRefineStreamNodes.filter(node=>!choices.nodes.includes(node)).join(', ')})
  :facesHere&&facesHere.preview.faces.length>0&&facesOff.size===facesHere.preview.faces.length?t('studio.faceTracks.allOff'):'');
 // The shown video's own prompt: a random wildcard has rolled the word for the next run by now.
 const shownPrompt=()=>{const made=browsed?undefined:shown?.intent as {positivePrompt?:string;prompt?:string;faceRefine?:{prompt?:string}}|undefined;return made?.positivePrompt??made?.prompt??made?.faceRefine?.prompt;};
 async function refineFaces(){
  if(lock.current||faceRefineUnavailable||serialBlocked||admissionBlocked||scanning||!samVideoSource?.path||!isVideo||!isH3Video(videoFamily))return;
  const capturedSeed=seedMode==='random'?rollSeed():seed;
  const sourcePath=samVideoSource.path,capturedEndpoint=endpoint,skip=facesHere?faceSkip(facesHere.preview,facesOff):undefined;
  const madeWith=shownPrompt();
  const draft:Omit<H3FaceRefineIntentV1,'sourceVideo'>=Object.freeze({recipeId:'h3-face-refine',version:1,family:videoFamily,model:checkpoint,textEncoder,vae,audioVae,startSeconds:0,durationSeconds:0,
   seed:capturedSeed,steps,sampler,scheduler,shiftVideo:video.shiftVideo,shiftAudio:video.shiftAudio,outputPrefix:'raw/video/DEAS_face_refine',faceRefine:{...faceRefineBlock,prompt:faceRefine.prompt.trim()||madeWith||faceRefineBlock.prompt},...(skip?{skip}:{})});
  const ticket=beginRun();let admitted=false;
  try{
   const sourceVideo=await uploadInput(capturedEndpoint,sourcePath);
   if(!activeRun(ticket))return;
   admitted=true;const job=await runWorkbenchJob(capturedEndpoint,Object.freeze({...draft,sourceVideo}),ticket.admissionEpoch);
   if(activeRun(ticket)){addJob(job);setBrowsed(null);setSelectedOutput(0);setSlider(false);setSelectedJob(job.id);}
  }catch(e){if(activeRun(ticket))setError(e instanceof Error?e.message:String(e));}
  finally{finishRun(ticket,admitted);}
 }
 // De-rope of the shown video, with the group's own settings; its prompt is the current one.
 const deropeVideoUnavailable=!native?t('studio.sam.native'):!endpoint.trim()?t('studio.samVideo.noBackend'):!choices?t('studio.sam.checking')
  :samVideoSource?.media!=='video'?t('studio.samVideo.noSource'):!samVideoSource.path?t('studio.samVideo.localSource')
  :deropeNodes.some(n=>!choices.nodes.includes(n))?t('studio.run.derope.missing')
  :!choices.nodes.includes(deropeSourceNode)?t('studio.run.derope.existingAdapter')
  :!checkpoint||!textEncoder||!vae||!audioVae?t('studio.faceRefine.models')
  :deropePref.mode==='turbo'&&!deropePref.lora?t('studio.run.derope.needsLora')
  :deropePref.mode==='turbo'&&!choices.loras?.includes(deropePref.lora)?deropePref.lora
  :deropePref.keepBackground&&!choices.deropeKeepBackground?t('studio.run.derope.keepBackgroundMissing'):'';
 async function deropeVideo(){
  if(lock.current||deropeVideoUnavailable||serialBlocked||admissionBlocked||scanning||!samVideoSource?.path||!isVideo||videoFamily!=='minimax-h3')return;
  const sourcePath=samVideoSource.path,capturedEndpoint=endpoint;
  const draft:Omit<H3DeropeIntentV1,'sourceVideo'>=Object.freeze({recipeId:'h3-derope',version:1,family:'minimax-h3',model:checkpoint,textEncoder,vae,audioVae,prompt:shownPrompt()??submittedPrompts.positive,
   seed:seedMode==='random'?rollSeed():seed,sampler,scheduler,shiftVideo:video.shiftVideo,shiftAudio:video.shiftAudio,derope:deropeBlock(deropePref),
   ...(activeLoras.length?{loras:activeLoras}:{}),...(options?{options}:{}),...(optionsPref.output?{output:optionsPref.output}:{}),outputPrefix:'raw/video/DEAS_derope'});
  const ticket=beginRun();let admitted=false;
  try{
   const sourceVideo=await uploadInput(capturedEndpoint,sourcePath);
   if(!activeRun(ticket))return;
   admitted=true;const job=await runWorkbenchJob(capturedEndpoint,Object.freeze({...draft,sourceVideo}),ticket.admissionEpoch);
   if(activeRun(ticket)){addJob(job);setBrowsed(null);setSelectedOutput(0);setSlider(false);setSelectedJob(job.id);}
  }catch(e){if(activeRun(ticket))setError(e instanceof Error?e.message:String(e));}
  finally{finishRun(ticket,admitted);}
 }
  // Refine a saved clip (a Continuity clip or a kept draft): the finishes switched on in Post-Processing run on the clip's saved latent, in a
  // generation's order; with none on, Hi-Res Regenerate with its current settings. Nothing of the plan, the prompt box or the switches changes.
  const clipFaces=faceRefine.auto,clipUpscales=latentEnabled||regenerateEnabled||!(clipFaces||videoPost);
  const clipUpscale=():H3LatentUpscale|H3RegenerateUpscale=>latentEnabled?learnedUpscale():regenerateUpscale();
  const clipCanvas=(width:number,height:number)=>!clipUpscales?{width,height}:latentEnabled?latentUpscaleSize('minimax-h3',{width,height},latentPref.scale):regenerateSize(width,height,regeneratePref.target);
  // An exact size chosen in Generate also cuts a saved clip of the same canvas; a clip of another size keeps its own.
  const clipExact=(size:Size)=>exactSize&&size.width===canvas.width&&size.height===canvas.height?exactSize:undefined;
  const clipSize=(width:number,height:number)=>savedSize(clipExact({width,height}),{width,height},clipCanvas(width,height));
  const clipPictures=refs.filter(r=>r.item.media==='image'&&r.item.path).slice(0,9);
  const refinableHere=isVideo&&videoFamily==='minimax-h3';
  const clipRefine=(session:string):ClipRefineSetup=>({
   finish:[...(videoPost?.derope?[t('studio.run.derope.title')]:[]),...(clipFaces?[t('studio.samVideo.title')]:[]),
    ...(clipUpscales?[latentEnabled?`${t('studio.run.post.group.latent')} ×${latentPref.scale}`:`${t('studio.run.regenerate.title')} ${regenerateOriginal?t('studio.run.regenerate.original'):regeneratePref.target}`]:[]),
    ...(videoPost&&Object.keys(videoPost).some(k=>!['derope','useMmap','diskOutput'].includes(k))?[t('studio.tve.post.title')]:[])].join(' → '),
   size:clipSize,
   references:clipPictures.length,
   problem:clip=>{
    if(!native||!endpoint.trim())return t('studio.sam.native');
    if(!choices)return t('studio.sam.checking');
    const missing=clipRefineNodes.filter(n=>!choices.nodes.includes(n));
    if(missing.length)return t('studio.run.cont.refine.adapter');
    if(!checkpoint||!textEncoder||!vae||!audioVae)return t('studio.faceRefine.models');
    if(clipFaces&&faceRefineSetup)return faceRefineSetup;
    const gaps=[...postSetupGaps,...postMissing];
    if(gaps.length)return gaps.join(' · ');
    if(!clipUpscales)return '';
    const size=clipCanvas(clip.width,clip.height);
    return (latentEnabled?[...(latentProblems),...(validCanvas(size)?[]:[t('studio.run.resolution.invalid')])]:regenerateGaps(['DaSiWaH3HiResRegenerate'],size))[0]??'';
   },
   run:async(clip,prompt,useReferences)=>{
    if(lock.current||serialBlocked||admissionBlocked||scanning)return false;
    const capturedEndpoint=endpoint,output=optionsPref.output&&!optionsPref.output.container.startsWith('Animated')?optionsPref.output:undefined;
    const pictures=useReferences?clipPictures.map(r=>r.item.path!):[];
    // The clip's own prompt steers its faces too, unless Face-Refiner has one.
    const faces=clipFaces?{faceRefine:{...faceRefineBlock,prompt:faceRefine.prompt.trim()||prompt}}:{};
    const draft:H3ClipRefineIntentV1=Object.freeze({recipeId:'h3-clip-refine',version:1,family:'minimax-h3',model:checkpoint,textEncoder,vae,audioVae,session,clipId:clip.clipId,
     width:clip.width,height:clip.height,...(clipExact(clip)?{exactSize:clipExact(clip)}:{}),frames:clip.frames,prompt,seed:seedMode==='random'?rollSeed():seed,steps,sampler,scheduler,shiftVideo:video.shiftVideo,shiftAudio:video.shiftAudio,
     ...(clipUpscales?{latentUpscale:clipUpscale()}:{}),...faces,...(videoPost?{videoPost}:{}),...((latentEnabled||clipFaces||videoPost?.derope)&&activeLoras.length?{loras:activeLoras}:{}),...(options?{options}:{}),...(output?{output}:{}),...namingOptions(tve.nameStages),outputPrefix:'raw/video/DEAS_clip_refine'});
    const ticket=beginRun();let admitted=false;
    try{
     const references=await Promise.all(pictures.map(path=>uploadInput(capturedEndpoint,path)));
     if(!activeRun(ticket))return false;
     const intent=Object.freeze({...draft,...(references.length?{references}:{})});
     admitted=true;const job=await runWorkbenchJob(capturedEndpoint,intent,ticket.admissionEpoch);
     if(activeRun(ticket)){addJob(job);setBrowsed(null);setSelectedOutput(0);setSlider(false);setSelectedJob(job.id);}
     return true;
    }finally{finishRun(ticket,admitted);}
   }});
 const shownOutput=shown&&terminalOutput(shown)&&shown.outputRoot&&shown.outputs[outputIndex]&&shown.intent&&isImageIntent(shown.intent)?outputItem(shown,shown.outputs[outputIndex]):null;
 // No `size` when only the file knows it: an RTX or latent upscale changes it after the settings, and a dock file has none.
 const postFor=(item:MediaItem):{image:string;size?:Size;src:string;item:MediaItem}|null=>shownOutput?.src===item.src&&shown?.intent&&isImageIntent(shown.intent)?{image:'',size:shown.outputs[outputIndex]?.role==='original'?shown.intent:shown.intent.rtxPost?.upscale||shown.intent.latentUpscale?undefined:shown.intent.refine??shown.intent,src:shownOutput.src,item:shownOutput}
  :media?.src===item.src&&inputImage&&source?{image:wizardInput?'':inputImage,size:source,src:media.src,item:media}
  :item.media==='image'&&item.src&&item.path?{image:'',src:item.src,item}:null; // any other image (browsed dock file): upload by path
 // Floating edit buttons over an editable image: a mode makes it the image-to-image source and opens that mode's controls on the left.
 const noEditModel=!allModels.some(m=>!blocked(m,'i2i'));
 // Role edits share the existing media/reference drafts; only LTX's independent source needs another handle.
 const roleReferenceCounts=useRef({refs:refs.length,mods:refmods.length});roleReferenceCounts.current={refs:refs.length,mods:refmods.length};
 const videoRoleState=()=>({first:!!firstFrame,last:!!lastFrame,source:!!videoSource&&!!family?.video?.roles.includes('source'),references:refs.length+refmods.length+(pipeline==='v2v'&&!sourceVideo&&!family?.video?.roles.includes('source')&&!!videoSource?1:0)});
 // A Continuity chain continues inside the checkpoint's own latent family (`mode_family` in the node pack). When the plan
 // recorded it — picking a source reads it from the session listing, a finished step pins it with its clip — the guard
 // compares the family the controls would produce with the chain's real family instead of guessing from the pipeline
 // (issue #87). Plans saved before the family was recorded keep the older reference/pipeline proxy.
 // Switched off, the plan is only kept: an ordinary run may use any inputs. `runVideo` checks the family again for a step.
 const continuityChain=continuityH3&&continuityOn&&!!(plan.source||plan.steps.some(s=>s.clipId));
 const chainFamily:ModeFamily|undefined=chainModeFamily(plan);
 const prospectiveFamily=(state:{references:number}):ModeFamily=>state.references>0||pipeline==='ref2v'||pipeline==='v2v'?'ref2va':'fl2va';
 const videoModeBlocked=(changes:Partial<ReturnType<typeof videoRoleState>>)=>{
  const state={...videoRoleState(),...changes};
  if(!continuityChain)return '';
  if(chainFamily)return chainFamily!==prospectiveFamily(state)?'studio.run.video.roles.continuity':'';
  return (state.references>0)!==(pipeline==='ref2v'||pipeline==='v2v')?'studio.run.video.roles.continuity':'';
 };
 const roleBlock=(role:VideoRole,item:MediaItem|null,count=videoRoleState().references)=>{
  const state={...videoRoleState(),references:count};
  const reason=continuityChain?continuityRoleBlock(chainFamily,role,prospectiveFamily(state),pipeline==='ref2v'||pipeline==='v2v'):'';
  if(reason)return reason;
  return videoRoleBlock(family?.video,role,item,state);
 };
 const updateVideoMode=(changes:Partial<ReturnType<typeof videoRoleState>>,edit:()=>void)=>{
  const reason=videoModeBlocked(changes);if(reason){setError(blockMessage(reason));return false;}
  const state={...videoRoleState(),...changes};
  edit();const next=videoRolePipeline(state);
  setPipeline(next==='t2v'&&!family?.pipelines.includes('t2v')?'i2v':next);return true;
 };
 const roleBlocked=roleBlock;
 // The blocked message names both families: the chain's, and the one this change would switch the run to.
 const continuityFamilies=()=>{const chain=chainFamily??prospectiveFamily(videoRoleState());const frame=firstFrame&&lastFrame?'FL2VA':firstFrame?'I2VA':lastFrame?'L2VA':'T2VA';return{chain:chain==='ref2va'?'REF2VA':frame,mode:chain==='ref2va'?frame:'REF2VA'};};
 const blockMessage=(key:string)=>key==='studio.run.video.roles.continuity'?t(key,continuityFamilies()):t(key);
 const assignVideoRole=(role:VideoRole,item:MediaItem)=>{
  const reason=role==='reference'?refBlock(item):roleBlocked(role,item);if(reason){setError(blockMessage(reason));return false;}
  if(role==='reference')return addRefs([{item}]);
  if(role==='source')return updateVideoMode({source:true},()=>{setSourceVideo(item);if(media?.media!=='image')select(item);if(historyDraft)setHistorySourceSelected(true);});
  if(role==='first'||role==='both')return updateVideoMode({first:true,last:role==='both'||!!lastFrame&&lastFrame.src!==item.src},()=>{select(item);setLastOnlySrc(null);if(role==='both')setLastFrame(item);else if(lastFrame?.src===item.src)setLastFrame(null);});
  return updateVideoMode({first:!!firstFrame&&firstFrame.src!==item.src,last:true},()=>{if(!firstFrame||firstFrame.src===item.src){select(item);setLastOnlySrc(item.src);}setLastFrame(item);});
 };
 const removeVideoRole=(role:'first'|'last'|'source')=>{
  updateVideoMode({[role]:false},()=>{if(role==='first'){clearSource();setLastOnlySrc(null);}else if(role==='last'){setLastFrame(null);if(lastOnly){clearSource();setLastOnlySrc(null);}}else{setSourceVideo(null);if(media?.media==='video')clearSource();}});
 };
 const videoAssignmentActions=(item:MediaItem|null,complete?:(role:VideoRole)=>void)=>videoRoles
  .filter(role=>!isH3Video(videoFamily)||!item||role==='reference'||(role==='source'?item.media==='video':item.media==='image'))
  .map(role=>{
  const reason=role==='reference'&&item?refBlock(item):roleBlocked(role,item);
  return {id:role,label:t(`studio.run.video.roles.${role}`),reason:reason?t(reason):undefined,assign:()=>{
   if(item&&assignVideoRole(role,item))complete?.(role);
  }};
 });
 const videoRoleEditor=(compact=false)=>compact?<ReferenceAssignmentBar selected={rolePick} actions={videoAssignmentActions(rolePick)}>{([['source',sourceVideo??(family?.video?.roles.includes('source')?videoSource:null)]] as const).map(([role,item])=>item&&<div className="reference-role-chip" key={role} data-video-role-card={role}><span>{t(`studio.run.video.roles.${role}`)}</span><strong title={item.name}>{item.name}</strong><button type="button" data-video-role-remove={role} aria-label={t('studio.run.video.roles.remove',{role:t(`studio.run.video.roles.${role}`)})} onClick={()=>removeVideoRole(role)}>×</button></div>)}{pipeline==='v2v'&&!sourceVideo&&!family?.video?.roles.includes('source')&&videoSource&&<div className="reference-role-chip"><span>{t('studio.run.video.roles.reference')}</span><strong title={videoSource.name}>{videoSource.name}</strong><button type="button" aria-label={t('studio.run.video.roles.remove',{role:t('studio.run.video.roles.reference')})} onClick={()=>updateVideoMode({references:refs.length+refmods.length},()=>{clearSource();setSourceVideo(null);})}>×</button></div>}</ReferenceAssignmentBar>:<fieldset className="wb-group" data-video-roles><legend>{t('studio.run.video.roles.title')}</legend>
  <p className="field-help">{rolePick?.name??t('studio.run.video.roles.pick')}</p>{rolePick&&<div className="reference-thumb"><ReferenceThumbnail reference={{item:rolePick,second:0,strength:1,mediaMode:'video'}}/></div>}
  <div className="wb-ref-toolbar">{videoRoles.map(role=>{const reason=role==='reference'&&rolePick?refBlock(rolePick):roleBlocked(role,rolePick);return <button key={role} type="button" className="wb-dock-action" data-video-role={role} disabled={!!reason} title={reason?blockMessage(reason):undefined} onClick={()=>{if(rolePick)assignVideoRole(role,rolePick);}}>{t(`studio.run.video.roles.${role}`)}</button>;})}</div>
  {([['first',firstFrame],['last',lastFrame],['source',sourceVideo??(family?.video?.roles.includes('source')?videoSource:null)]] as const).map(([role,item])=>item&&<div className="wb-ref" key={role} data-video-role-card={role}>
   <div className="reference-thumb"><ReferenceThumbnail reference={{item,second:0,strength:1,mediaMode:'video'}}/></div>
   <strong>{t(`studio.run.video.roles.${role}`)} · {item.name}</strong>
   <button type="button" className="wb-dock-action" data-video-role-remove={role} aria-label={t('studio.run.video.roles.remove',{role:t(`studio.run.video.roles.${role}`)})} onClick={()=>removeVideoRole(role)}>✕</button>
  </div>)}
  {pipeline==='v2v'&&!sourceVideo&&!family?.video?.roles.includes('source')&&videoSource&&<div className="wb-ref"><strong>{t('studio.run.video.roles.reference')} · {videoSource.name}</strong><button type="button" className="wb-dock-action" aria-label={t('studio.run.video.roles.remove',{role:t('studio.run.video.roles.reference')})} onClick={()=>{updateVideoMode({references:refs.length+refmods.length},()=>{clearSource();setSourceVideo(null);});}}>✕</button></div>}
 </fieldset>;
 // References: LTX keyframes are images; H3 REF2VA also takes videos and audio within the Director limits. Returns why an item cannot be added.
 const isRef=(item:MediaItem)=>refs.some(r=>r.item.src===item.src);
 const refBlock=(item:MediaItem,list=refs,mods=refmods)=>roleBlocked('reference',item,list.length+mods.length)||(!family?.video?.referenceMedia.includes(item.media as 'image'|'video'|'audio')?(isH3Video(videoFamily)?'studio.run.video.refImagesOnlyHyperflow':'studio.run.video.refImagesOnly'):isH3Video(videoFamily)&&h3Full(list,item)?'studio.run.video.refFull':'');
 // Adds in order. H3 permits the same file in independent reference slots; LTX retains its existing de-duplication.
 const addRefs=(adds:RefAdd[],replace=false,packMods?:RefMod[])=>{
  const mods=packMods??refmods;
  if(packMods&&mods.length&&(!isH3Video(videoFamily)||!family?.video?.mixReferences&&(firstFrame||lastFrame))){setError(t(isH3Video(videoFamily)?'studio.run.video.roles.mixing':'studio.run.video.roles.unsupported'));return false;}
  const legacy=pipeline==='v2v'&&!sourceVideo&&!family?.video?.roles.includes('source')&&videoSource;
  let next=replace?[]:legacy?[{item:legacy,second:0,strength:1,mediaMode:sourceAudio?'video_audio' as const:'video' as const},...refs]:refs;const refused:string[]=[];
  for(const {item,...rest} of adds){if(!item.path||!isH3Video(videoFamily)&&next.some(r=>r.item.src===item.src))continue;
   const ref:VideoRef={item,second:next.length?video.seconds:0,strength:1,mediaMode:'video',...rest,uiKey:crypto.randomUUID()};
   // Limits count the reference as it will be used (a pack may bring a sound-only video).
   const why=refBlock(item,next,mods)||(isH3Video(videoFamily)&&over(refCounts([...next,ref]))?'studio.run.video.refFull':'');
   if(why)refused.push(`${item.name}: ${blockMessage(why)}`);else next=[...next,ref];}
  if((replace||packMods)&&refused.length){setError(refused.join(' · '));return false;}
  if(packMods){const why=(next.length&&!family?.video?.roles.includes('reference')||next.some(r=>!family?.video?.referenceMedia.includes(r.item.media as 'image'|'video'|'audio')))?'studio.run.video.roles.unsupported':isH3Video(videoFamily)?refsProblem(next):'';if(why){setError(t(why));return false;}}
  if(next.length!==refs.length||replace||packMods){const changed=updateVideoMode({references:next.length+(packMods?mods.length:roleReferenceCounts.current.mods)},()=>{roleReferenceCounts.current.refs=next.length;setRefs(next);if(packMods){roleReferenceCounts.current.mods=mods.length;setRefmods(mods);}if(legacy){setSourceVideo(null);clearSource();}});if(!changed)return false;}setError(refused.join(' · '));return true;
 };
 const changeRefs=(next:VideoRef[])=>{updateVideoMode({references:next.length+roleReferenceCounts.current.mods},()=>{roleReferenceCounts.current.refs=next.length;setRefs(next);});};
 const toggleRef=(item:MediaItem)=>{const at=refs.map(r=>r.item.src).lastIndexOf(item.src);if(at>=0)changeRefs(refs.filter((_,i)=>i!==at));else addRefs([{item}]);};
 // H3 badges are the Director's own prompt labels, so what the dock shows is what the prompt may reference.
 const refTags=directorTags(refs);
 const refLabel=(r:VideoRef,i:number)=>videoFamily==='ltx-2'?t('studio.run.video.mark.at',{second:String(r.second)}):refTags[i];
 const refsTab=isVideo&&!!family?.video;
 useEffect(()=>{if(!refsTab||planVisible)setReferencesOpen(false);},[refsTab,planVisible]);
 // First/last-frame badges; one image in both roles gets both labels.
 const frameMarks=new Map<string,string>();
 for(const [item,key] of [[firstFrame,'forge.role.first-frame'],[lastFrame,'forge.role.last-frame']] as const)if(item?.path)frameMarks.set(item.path,frameMarks.has(item.path)?`${frameMarks.get(item.path)} + ${t(key)}`:t(key));
 const imageMarks=new Map<string,string>();
 if(h3Refs){if(media?.path)imageMarks.set(media.path,'<Picture 1>');imageRefs.forEach((r,i)=>{if(r.item.path)imageMarks.set(r.item.path,[imageMarks.get(r.item.path),`<Picture ${i+2}>`].filter(Boolean).join(' + '));});}
 const marks=new Map(isVideo?[
  ...frameMarks,...refs.reduce((marks,r,i)=>{if(r.item.path)marks.set(r.item.path,[marks.get(r.item.path),refLabel(r,i)].filter(Boolean).join(' + '));return marks;},new Map<string,string>()),
  ...(videoSource?.path?[[videoSource.path,t(family?.video?.roles.includes('source')?'studio.run.video.source':'studio.run.video.roles.reference')] as const]:[])
 ]:pipeline==='cover'?(musicSource?.path?[[musicSource.path,t('studio.music.source')] as const]:[]):imageRefs.flatMap(r=>r.item.path?[[r.item.path,t('studio.run.reference.remove')] as const]:[]));
 // H3 edits: <Picture 1> is the source, so the first picture added without a source becomes it.
 const addPromptRef=(item:MediaItem)=>{if(h3Refs&&(!media||media.path===item.path)){if(!media)select(item);return;}
  setImageRefs(v=>v.length>=refMax?v:[...v,{item:{...item},strength:0.6}]);
  if(revisionOk&&native&&!(choices?.visionModels?.length??0))setVisionDownload(true);};
 const addH3ImageRefs=(items:MediaItem[])=>{const images=items.filter(validReference),source=media??images[0];if(!media&&source)select(source);const adds=images.filter(item=>item.path!==source?.path).map(item=>({item:{...item},strength:0.6}));if(adds.length)setImageRefs(previous=>[...previous,...adds].slice(0,refMax));};
 const togglePromptRef=(item:MediaItem&{path:string})=>{const at=imageRefs.findIndex(r=>r.item.path===item.path);if(at>=0){setImageRefs(v=>v.filter((_,j)=>j!==at));return;}addPromptRef(item);};
 /** Clearing <Picture 1> promotes the first reference to the source, so Picture 1 stays filled. */
 const useAsSource=(item:MediaItem,at=imageRefs.findIndex(r=>r.item.src===item.src))=>{if(at>=0)setImageRefs(v=>h3Refs&&media?v.map((r,j)=>j===at?{...r,item:{...media}}:r):v.filter((_,j)=>j!==at));select(item);};
 const imageReferenceReason=(item:MediaItem)=>media?.path===item.path?t('studio.run.reference.sourceCard'):
  imageRefs.length>=refMax?t('studio.run.reference.max',{count:imageRefs.length,max:refMax}):'';
 const addImageDropReference=(item:MediaItem)=>setImageRefs(current=>
  current.length>=refMax?current:[...current,{item,strength:0.6}]);
 const hasImageReferences=isVideo?refs.some(({item})=>item.media==='image'):imageRefs.length>0;
 const canAutoAssign=!!(referencesOpen&&pendingReference?.media==='image'&&hasImageReferences&&
  (isVideo?!refBlock(pendingReference):validReference(pendingReference)&&!imageReferenceReason(pendingReference)));
 useEffect(()=>{
  if(!pendingReference||!canAutoAssign)return;
  if(isVideo)assignVideoRole('reference',pendingReference);
  else addImageDropReference(pendingReference);
  nextReferenceDrop();
 },[pendingReference,canAutoAssign,isVideo]);
 const pendingActions=pendingReference?(isVideo?videoAssignmentActions(pendingReference,nextReferenceDrop):[
  {id:'source',label:t('studio.run.reference.useSource'),assign:()=>{useAsSource(pendingReference);nextReferenceDrop();}},
  {id:'reference',label:t('studio.run.video.roles.reference'),reason:imageReferenceReason(pendingReference),
   assign:()=>{addImageDropReference(pendingReference);nextReferenceDrop();}},
 ]):[];
 const dropPrompt=pendingReference&&!canAutoAssign?<ReferenceEditorDialog assignment key={pendingReference.path}
  name={pendingReference.name} heading={t('studio.run.reference.assignDrop')}
  onClose={nextReferenceDrop} restoreFocus={()=>null}>
  <ReferenceAssignmentBar prompt videoRoles={isVideo} selected={pendingReference} actions={pendingActions}/>
 </ReferenceEditorDialog>:null;
 const clearH3Source=()=>{const[first,...rest]=imageRefs;if(!first){clearSource();return;}setImageRefs(rest);select(first.item);};
 const changeMusicSource=(item:MediaItem|null)=>{setMusicSource(item);if(item)setPipeline('cover');else if(model&&!blocked(model,'t2m'))setPipeline('t2m');if(historyDraft)setHistorySourceSelected(!!item);};
 const inputActions=(item:MediaItem):MediaAction[]=>!item.path?[]:isVideo?[...(lastFrame?.src===item.src?[{label:t('studio.run.video.removeLast'),input:true,onClick:()=>removeVideoRole('last')}]:[]),...(isRef(item)?[{label:t('studio.run.video.removeRef',{name:item.name}),input:true,onClick:()=>toggleRef(item)}]:[]),...videoRoles.filter(role=>role==='reference'||(role==='source'?item.media==='video':item.media==='image')).map(role=>({label:t(`studio.run.video.${({first:'useFirst',last:'useLast',both:'useBoth',reference:'addRef',source:'useSource'} as const)[role]}`),input:true,onClick:()=>assignVideoRole(role,item),blocked:(role==='reference'?refBlock(item):roleBlocked(role,item))?blockMessage(role==='reference'?refBlock(item):roleBlocked(role,item)):undefined}))]
  // Cover sources are audio files or videos with an audio track (core LoadAudio reads the first stream); images cannot be covered.
  :isMusic&&(item.media==='audio'||item.media==='video')?[musicSource?.path===item.path?{label:t('studio.music.removeSource'),input:true,onClick:()=>changeMusicSource(null)}:{label:t('studio.music.useSource'),input:true,onClick:()=>changeMusicSource(item),blocked:model&&blocked(model,'cover')?t(blocked(model,'cover')):undefined}]
  :isImagePipe(pipeline)&&item.media==='image'?[
   ...(media?.src===item.src?[]:[{label:t('studio.run.reference.useSource'),input:true,onClick:()=>useAsSource(item)}]),
   ...(referenceMethod&&validReference(item)?[imageRefs.some(r=>r.item.path===item.path)?{label:t('studio.run.reference.remove'),onClick:()=>togglePromptRef(item)}:{label:t('studio.run.reference.use'),many:true,onClick:()=>togglePromptRef(item),blocked:(imageRefs.length>=refMax&&t('studio.run.reference.max',{count:imageRefs.length,max:refMax}))||undefined}]:[])]
  :[];
 // Copy prompt (PLAN L-07 F3): the file's own embedded positive prompt, read on click; the status line says what happened.
 const copyPromptOf=async(path:string)=>{try{const prompt=generationSettings(await readImageMetadata(path))?.positive;if(!prompt){setMoreResult(t('studio.run.metadata.none'));return;}await navigator.clipboard.writeText(prompt);setMoreResult(t('studio.run.metadata.copied'));}catch{setMoreResult(t('studio.run.metadata.copyFailed'));}};
 // Compare videos: a result opens beside what it was made from (Original/Processed, or the job's source clip); any other video opens alone as A.
 const comparePair=(item:MediaItem):MediaItem[]=>{
  if(!shown||!shown.outputs.some(o=>sameMediaPath(outputItem(shown,o).path,item.path)))return [item];
  const other=paired?(sameMediaPath(pairedProcessed&&outputItem(shown,pairedProcessed).path,item.path)?pairedOriginal:pairedProcessed):undefined;
  const partner=other?outputItem(shown,other):paired?undefined:sources[shown.id];
  if(partner?.media!=='video'||!partner.path||sameMediaPath(partner.path,item.path))return [item];
  return other&&other===pairedProcessed?[item,partner]:[partner,item];
 };
 const mediaActions=(item:MediaItem):MediaAction[]=>[...inputActions(item),...(item.media==='image'?[{label:t('studio.sam.refine'),onClick:()=>void refineObjects(item),blocked:(!native||serialBlocked||admissionBlocked||isVideo||isMusic||!model||(!item.path&&item.src!==media?.src))?t('studio.sam.refineHelp'):sam.targets.length?sam.unavailable||undefined:item.src===media?.src&&masked?undefined:t('studio.sam.needsTargets')}]:[]),...(item.path&&item.media!=='audio'?[{label:t('studio.run.metadata.apply'),onClick:()=>void applyFileSettings(item,'all'),blocked:samVideoOutput(item)?t('studio.samVideo.hint'):(!native||scanning||working||autoPlan||resolving||!!planRun.current)?t('studio.run.metadata.native'):undefined}]:[]),...(item.path?[{label:t('studio.run.exportClean.label'),more:true,hint:t('studio.run.exportClean.hint'),onClick:()=>void exportClean(item.path!),blocked:native?undefined:t('studio.run.exportClean.native')}]:[]),...(onAnalyze&&item.path&&(item.media==='image'||item.media==='video')?[{label:t('analysis.open'),more:true,onClick:()=>onAnalyze(item)}]:[]),...(item.path&&item.media==='video'?[{label:t('videoCompare.open'),more:true,hint:t('videoCompare.openHint'),onClick:()=>openVideoTool('compare',comparePair(item)),blocked:native?undefined:t('studio.tve.sendNative')},{label:t('videoAssembly.open'),more:true,hint:t('videoAssembly.openHint'),onClick:()=>openVideoTool('assemble',comparePair(item)),blocked:native?undefined:t('studio.tve.sendNative')}]:[]),...(!beginner&&item.path&&item.media==='video'?[{label:t('studio.tve.send'),more:true,hint:t('studio.tve.sendHint'),onClick:()=>{sendToTve(item);},blocked:native?undefined:t('studio.tve.sendNative')}]:[]),
 ...(item.path&&item.media==='video'?[{label:t('studio.tve.finish.saveSound'),more:true,hint:t('studio.tve.finish.soundHint'),onClick:()=>void saveSound([{path:item.path!,start:0,end:1e6,audio:true}],t('studio.tve.finish.soundTitle')),blocked:native?undefined:t('studio.tve.finish.native')}]:[]),...(item.path&&(item.media==='image'||item.media==='video')?[{label:t('studio.run.metadata.copyPrompt'),more:true,hint:t('studio.run.metadata.copyPromptHint'),onClick:()=>void copyPromptOf(item.path!),blocked:native?undefined:t('studio.run.metadata.native')}]:[])];
 // Native Save As prepares a clean copy; replacement needs separate confirmation and cancellation stays silent.
 const exportClean=async(path:string)=>{const ticket=++exportFeedbackEpoch.current;setMoreResult(null);setExportResult(null);try{const saved=await exportWithoutMetadata(path,t('studio.run.exportClean.title'),{title:t('studio.run.exportClean.replaceTitle'),message:t('studio.run.exportClean.replaceMessage')});if(saved&&ticket===exportFeedbackEpoch.current)setExportResult(t('studio.run.exportClean.done',{path:saved.path}));}catch(e){if(ticket===exportFeedbackEpoch.current)setExportResult(t('studio.run.exportClean.failed',{error:e instanceof Error?e.message:String(e)}));}};
 // After every render, so the frame picker always asks the current actions (not a render-time side effect).
 useEffect(()=>{onFrameActions?.(inputActions);});
 const stageMark=media?.path&&marks.get(media.path);
 // MiniMax H3 video: the hammer is the Director's Prompt Forge for this run (same mode/references the intent gets).
 const forgeContext=isH3Video(videoFamily)&&isVideo?h3ForgeContext({pipeline,media:lastOnly?null:media,lastFrame,refs,refmods,framePeople,sourceAudio,seconds:video.seconds,canvas:outputSize,inputRoot:roots.input,outputRoot:outputDir}):undefined;
 useEffect(()=>{onH3ForgeAvailable?.(!!forgeContext);},[!!forgeContext,onH3ForgeAvailable]);
 // Insert at the cursor of the positive prompt (else append), like the node's toolbar.
 const insertPrompt=(text:string)=>{const el=document.getElementById('run-positive') as HTMLTextAreaElement|null;const at=el&&document.activeElement===el?el.selectionStart:positive.length;setPositive(positive.slice(0,at)+text+positive.slice(at));};
 const prefill=()=>{
  if(refmods.some(r=>!r.kinds?.length)){setError(t('studio.run.prompt.prefillKinds'));return;}
  const picks=pipeline==='v2v'?(media?.media==='video'?[{type:'video' as const,slot:0,mediaMode:sourceAudio?'video_audio' as const:'video' as const}]:[]):prefillItems(refs);
  const fields=refPrefill(picks,pipeline==='ref2v'?refmods.map((r,i)=>({slot:i+1,kinds:r.kinds!,description:r.description,motion:r.forgeRole==='motion'})):[]);
  if(!fields){setError(t('studio.run.prompt.prefillEmpty'));return;}
  setPositive(applyRefPrefill(positive,fields));
};
// Director prompt helpers live inside the hammer panel (H3 video only); insert at the cursor of the positive prompt (else append), like the node's toolbar.
const promptTools=forgeContext&&<>
 <button type="button" data-insert-structure onClick={()=>insertPrompt(promptStructure(forgeContext.mode))}>{t('studio.run.prompt.structure')}</button>
 <button type="button" data-insert-shot onClick={()=>insertPrompt(nextShot(positive))}>{t('studio.run.prompt.shot')}</button>
 {forgeContext.mode==='REF2VA'&&<button type="button" data-prefill onClick={prefill}>{t('studio.run.prompt.prefill')}</button>}</>;
 const tools=(item:MediaItem,showStar=true)=>{const actions=mediaActions(item);const moreActions=actions.filter(a=>a.more).map(a=><button key={a.label} type="button" data-media-action data-media-export-clean={a.label===t('studio.run.exportClean.label')||undefined} disabled={!!a.blocked} title={a.blocked||a.hint} onClick={()=>selectMoreAction(true,a.onClick)}>{a.label}</button>);return <div className="wb-edit-tools wb-media-tools" data-media-tools role="toolbar" aria-label={t('studio.run.edit.title')}>
  {/* Keep per-file actions shared with the context menu; secondary actions live in More. */}
  {!isVideo&&!actions.some(a=>a.input)&&<button type="button" data-use-input onClick={()=>select(item)}>{t('studio.run.useInput')}</button>}
  {actions.filter(a=>!a.more).map(a=><button key={a.label} type="button" data-media-action data-media-settings={a.label===t('studio.run.metadata.apply')||undefined} data-media-export-clean={a.label===t('studio.run.exportClean.label')||undefined} data-use-input={a.input||undefined} disabled={!!a.blocked} title={a.blocked||a.hint} onClick={a.onClick}>{a.label}</button>)}
  {item.media==='image'&&editModes.map(m=><button key={m} type="button" data-edit={m} aria-pressed={pipeline==='i2i'&&edit===m&&media?.src===item.src} disabled={noEditModel} title={noEditModel?t('studio.run.noModels'):undefined} onClick={()=>{if(pipeline!=='i2i')pickPipeline('i2i',true);select(item);setEdit(m);}}>{t(`studio.run.edit.${m}`)}</button>)}
 {/* More: Refine = the refine+upscale pass alone, Upscale = the upscale pass alone (no diffusion) — both use the Post-Processing settings on the shown image. Metadata actions mirror the dock's "use these settings" and add a prompt-only refill. */}
  {/* More stays on every image; Refine/Upscale are disabled with a reason outside the image-model pipelines. */}
  {item.media==='image'&&(()=>{const only=postFor(item);const off=!native||scanning||admissionBlocked||autoPlan||resolving||!!planRun.current||historyProblems.length>0;const metaOff=off||!item.path;const postOff=isVideo||h3Image||!only;return <details className="wb-more" open={moreFor===item.src}><summary data-more aria-haspopup="menu" onClick={e=>{e.preventDefault();setMoreResult(null);setMoreFor(moreFor===item.src?null:item.src);}}>{t('studio.run.more')}<span className="wb-more-caret" aria-hidden="true">▾</span></summary><div className="wb-more-menu">
   <button type="button" data-run-post disabled={off||postOff} title={t(postOff?'studio.run.post.imageOnly':'studio.run.post.refineHint')} onClick={()=>{if(only)selectMoreAction(true,()=>void runPost(only));}}>{t('studio.run.post.refine')}</button>
   <button type="button" data-run-upscale disabled={off||postOff} title={t(postOff?'studio.run.post.imageOnly':'studio.run.post.upscaleHint')} onClick={()=>{if(only)selectMoreAction(true,()=>void runPost(only,true));}}>{t('studio.run.post.upscale')}</button>
   <button type="button" data-more-apply disabled={metaOff} title={metaOff?t('studio.run.metadata.native'):t('studio.run.metadata.applyHint')} onClick={()=>selectMoreAction(true,()=>void applyFileSettings(item,'all'))}>{t('studio.run.metadata.apply')}</button>
   <button type="button" data-more-reuse disabled={metaOff} title={metaOff?t('studio.run.metadata.native'):t('studio.run.metadata.reuseHint')} onClick={()=>selectMoreAction(true,()=>void applyFileSettings(item,'prompt'))}>{t('studio.run.metadata.reuse')}</button>{moreActions}</div></details>;})()}
  {item.media==='video'&&(()=>{const off=samVideoOutput(item)||!native||!item.path||scanning||admissionBlocked||autoPlan||resolving||!!planRun.current;const hint=samVideoOutput(item)?t('studio.samVideo.hint'):!native?t('studio.run.metadata.native'):'';return <details className="wb-more" open={moreFor===item.src}><summary data-more aria-haspopup="menu" onClick={e=>{e.preventDefault();setMoreResult(null);setMoreFor(moreFor===item.src?null:item.src);}}>{t('studio.run.more')}<span className="wb-more-caret" aria-hidden="true">▾</span></summary><div className="wb-more-menu">
   <button type="button" data-more-apply disabled={off} title={hint||t('studio.run.metadata.videoApplyHint')} onClick={()=>selectMoreAction(true,()=>void applyFileSettings(item,'all'))}>{t('studio.run.metadata.apply')}</button>
   <button type="button" data-more-reuse disabled={off} title={hint||t('studio.run.metadata.videoReuseHint')} onClick={()=>selectMoreAction(true,()=>void applyFileSettings(item,'prompt'))}>{t('studio.run.metadata.reuse')}</button>{moreActions}</div></details>;})()}
  {item.media==='audio'&&(native&&!!item.path||moreActions.length>0)&&<details className="wb-more" open={moreFor===item.src}><summary data-more aria-haspopup="menu" onClick={e=>{e.preventDefault();setMoreResult(null);setMoreFor(moreFor===item.src?null:item.src);}}>{t('studio.run.more')}</summary><div className="wb-more-menu">
   {native&&!!item.path&&<><button type="button" data-more-apply disabled={scanning||admissionBlocked||autoPlan||resolving||!!planRun.current} title={t('studio.run.metadata.applyHint')} onClick={()=>selectMoreAction(true,()=>void applyFileSettings(item,'all'))}>{t('studio.run.metadata.apply')}</button>
   <button type="button" data-more-reuse disabled={scanning||admissionBlocked||autoPlan||resolving||!!planRun.current} title={t('studio.run.metadata.musicReuseHint')} onClick={()=>selectMoreAction(true,()=>void applyFileSettings(item,'prompt'))}>{t('studio.run.metadata.musicReuse')}</button></>}{moreActions}</div></details>}
  {original&&(paired||media?.src!==item.src)&&<button type="button" className="wb-edit-view" data-edit-compare aria-pressed={slider&&(item.media==='image'||item.media==='video')} disabled={item.media!=='image'&&item.media!=='video'} title={item.media!=='image'&&item.media!=='video'?t('studio.run.edit.sliderImageOnly'):undefined} onClick={()=>setSlider(!slider)}>{t('studio.run.edit.slider')}</button>}
  {showStar&&<StarMediaButton item={item}/>}
 </div>;};
 // Canonical preview toolbar: one stage slot (top right, beside Metadata/Close) fed by whatever the stage shows.
 // Only the split view keeps a second, per-pane row for the draft editor.
 const stageTools=()=>browsed?tools(browsed)
  :shown?(terminalOutput(shown)&&shown.outputRoot&&shown.outputs[outputIndex]?tools(outputItem(shown,shown.outputs[outputIndex]),false):null)
  :media?(inputImage||(!editableSource&&pipeline==='ref2v'&&media.path)?tools(media):editableSource?null:<div className="wb-media-tools" data-media-tools><StarMediaButton item={media}/></div>)
  :null;
 const modelValue=(m:LocalModel)=>allModels.filter(other=>other.name===m.name).length>1?identity(m):m.name;
 // The filter hides non-matching options but never the selected one; the notOffered group stays visible while any of its options match.
 const selectedModelValue=model?modelValue(model):checkpointPref||checkpoint;
 const visibleUsable=usable.filter(m=>modelFilterMatch(m.name,modelFilter)||modelValue(m)===selectedModelValue);
 const visibleNotOffered=notOffered.filter(m=>modelFilterMatch(m.name,modelFilter)||'not-offered:'+modelValue(m)===selectedModelValue);
 const toggleLora=(name:string,on:boolean)=>{
  const key=backendModelNameKey(name);
  const model=loraByName.get(key);
  const others=loras.filter(l=>backendModelNameKey(l.name)!==key);
  if(!on)rememberLoraStrengths(loras.filter(l=>backendModelNameKey(l.name)===key));
  setLoras(on?[...others,{name,strength:rememberedStrength(name),...(model&&!loraMatchesFamily(model)?{enabled:true}:{})}]:others);
 };
 // Session drafts are independent of persisted global defaults and immutable submitted jobs.
 const scope=JSON.stringify([root,modelsDir,extraModelsKey,endpoint,roots.input,outputDir,project?.id]);
 const captureDraft=()=>{
  const settings=captureStudioSettings();
  for(const key of ['studio.run.checkpoint','studio.run.pipeline','studio.run.brush'])delete settings[key];
  return {settings,pipeline,sourceVideo,sourceVideoSize,media,mediaSize,layers:layers.map(copyImageLayer),editor:editorRef.current?.capture()??editorSnapshot,masked,lastFrame,lastOnlySrc,imageRefs,refs,refmods,framePeople,musicSource,historyDraft,historySelectionContext,historySourceSelected};
 };
 const drafts=useRef(new Map<string,ReturnType<typeof captureDraft>>());
 const pipelineModels=useRef(new Map<string,string>());
 const draftKey=(p:Pipeline,m:LocalModel)=>JSON.stringify([scope,draftPipe(p),identity(m)]);
 const outgoingDraft=useRef<{scope:string;pipeline:Pipeline;model:LocalModel;capture:typeof captureDraft}|null>(null);
 const activeScope=useRef(scope),explicitScopeRestore=useRef(false);
 const rememberDraft=()=>{const outgoing=outgoingDraft.current;if(outgoing){drafts.current.set(JSON.stringify([outgoing.scope,draftPipe(outgoing.pipeline),identity(outgoing.model)]),outgoing.capture());pipelineModels.current.set(JSON.stringify([outgoing.scope,draftPipe(outgoing.pipeline)]),identity(outgoing.model));}};
 useLayoutEffect(()=>{
  if(activeScope.current!==scope){
   rememberDraft();draftEpoch.current++;outgoingDraft.current=null;activeScope.current=scope;
   if(!explicitScopeRestore.current){
    const previous=pipelineModels.current.get(JSON.stringify([scope,draftPipe(pipeline)]));
    setModelIdentity(previous??modelIdentity);
    if(previous){
     setCheckpoint((JSON.parse(previous) as string[])[2]);
     const saved=drafts.current.get(JSON.stringify([scope,draftPipe(pipeline),previous]));
     if(saved){applyDraft(saved);if(saved.historyDraft)setHistorySelectionContext('');} // Returning never rebinds explicit history sources.
    }
   }
   explicitScopeRestore.current=false;return;
  }
  explicitScopeRestore.current=false;
  if(model)outgoingDraft.current={scope,pipeline,model,capture:captureDraft};
  else if(outgoingDraft.current?.scope===scope)outgoingDraft.current.capture=captureDraft;
 });
 // Persist file assignments only. Session drafts continue to own transient editor state and history.
 const referenceDraftKind=isVideo&&isH3Video(videoFamily)?'video':h3Refs&&isImagePipe(pipeline)?'image':null;
 const referenceDraftKey=native&&!beginner&&!project&&referenceDraftKind&&model
  ?JSON.stringify([ownedBackend&&root?['owned',root]:['endpoint',endpoint],modelsDir,roots.input,outputDir,referenceDraftKind,identity(model)]):null;
 const visitedReferenceDrafts=useRef(new Set<string>());
 const [loadedReferenceDraft,setLoadedReferenceDraft]=useState<string|null>(null);
 useLayoutEffect(()=>{
  if(referenceDraftKey&&!visitedReferenceDrafts.current.has(referenceDraftKey)){
   visitedReferenceDrafts.current.add(referenceDraftKey);
   const saved=restoreH3ReferenceDraft(referenceDraftKey);
   if(saved&&!historyDraft){
    sourceEpoch.current++;setMedia(saved.source);setMediaSize(null);
    setEditorSnapshot(undefined);setLayers([]);setMasked(false);
    if(saved.kind==='image')setImageRefs(saved.refs);
    else {
     setPipeline(saved.mode);
     setRefs(saved.refs);setRefmods(saved.mods);setLastFrame(saved.last);
     setSourceVideo(saved.sourceVideo);setSourceVideoSize(null);
     setLastOnlySrc(saved.lastOnly?saved.source?.src??null:null);
     setFramePeople({...saved.source&&saved.firstPeople?{[saved.source.src]:saved.firstPeople}:{},
      ...saved.last&&saved.lastPeople?{[saved.last.src]:saved.lastPeople}:{}});
    }
   }
  }
  setLoadedReferenceDraft(referenceDraftKey);
 },[referenceDraftKey]);
 useEffect(()=>{
  if(!referenceDraftKey||loadedReferenceDraft!==referenceDraftKey||historyDraft)return;
  if(referenceDraftKind==='image')rememberH3ReferenceDraft(referenceDraftKey,{kind:'image',source:media,refs:imageRefs});
  if(referenceDraftKind==='video')rememberH3ReferenceDraft(referenceDraftKey,{
   kind:'video',mode:pipeline==='i2v'||pipeline==='v2v'||pipeline==='ref2v'?pipeline:'t2v',
   source:media,last:lastFrame,sourceVideo,lastOnly:!!lastOnlySrc,refs,mods:refmods,
   firstPeople:media?framePeople[media.src]:undefined,lastPeople:lastFrame?framePeople[lastFrame.src]:undefined,
  });
 },[referenceDraftKey,loadedReferenceDraft,referenceDraftKind,historyDraft,pipeline,media,imageRefs,lastFrame,sourceVideo,lastOnlySrc,refs,refmods,framePeople]);
 /** Steps, CFG, sampler and scheduler of the family, or of the variant the file name tells (a turbo merge). */
 const startingSampling=(m:LocalModel,d:{steps:number;cfg:number;sampler:string;scheduler:string})=>{
  const variant=m.family?modelVariant(m.family,m.name):undefined,v={...d,...(variant?familyOf(m)?.variants?.find(x=>x.id===variant.id)?.defaults:undefined)};
  setSteps(v.steps||d.steps);setCfg(v.cfg??d.cfg);setSampler(v.sampler||d.sampler);setScheduler(v.scheduler||d.scheduler);return variant;
 };
 const startingSettings=(m:LocalModel,seedNegative=false)=>{setLyingSigma({...defaultLyingSigma});setResolution('model');const profile=aceMusicProfile(m.family);if(profile){setAceProfilePref(JSON.stringify([m.path,m.family]));setMusicAce({...defaultAceSettings,shift:profile.shift});setAceDuration(normalizeAceDuration(120,m.family));}const d=profile??familyOf(m)?.defaults;if(d){if('width' in d){setWidth(d.width);setHeight(d.height);}const variant=startingSampling(m,d);if(variant?.id==='rapid')setMossSkip('');if(seedNegative&&variant?.id!=='rapid'&&'negative' in d&&typeof d.negative==='string'&&!negative.trim())setNegative(d.negative);}};
 // A new or corrected variant gets its own profile; persisted overrides keep their binding.
 useLayoutEffect(()=>{if(aceProfile&&model&&aceProfilePref!==JSON.stringify([model.path,model.family])){startingSettings(model);setCheckpoint(model.name);setModelIdentity(identity(model));}},[aceProfile?.version,model?.path,model?.family,aceProfilePref]);
 /**
  * Without a saved choice the first usable model is preselected. Nobody picked it, so it never got its starting values: a new profile
  * ran every model at the neutral 20 steps on *normal*. They are given once, unless somebody
  * has changed one of the four; nothing else is touched.
  */
 useLayoutEffect(()=>{
  if(beginner||checkpointPref||!model||project||historyDraft||isMusic||!familyOf(model)?.defaults||steps!==20||cfg!==5||sampler!=='euler'||scheduler!=='normal')return;
  startingSampling(model,familyOf(model)!.defaults!);
 },[beginner,checkpointPref,model?.path,project?.id,historyDraft]);
 const seedPreferenceKeys=['studio.run.seed','studio.run.seedMode','studio.run.wildcardPackSeed','studio.run.wildcardSeedMode'];
 const switchDraft=(p:Pipeline,m:LocalModel,defaults=false,keepSource=false,keepPrompts=false)=>{
  setMovieFiles(undefined);
  if(draftPipe(p)===draftPipe(pipeline)&&model&&identity(m)===identity(model)){if(p!==pipeline)setPipeline(p);setCheckpoint(m.name);setModelIdentity(identity(m));if(!checkpointPref&&defaults)startingSettings(m,true);return;}
  rememberDraft();draftEpoch.current++;setPipeline(p);setCheckpoint(m.name);setModelIdentity(identity(m));setBrowsed(null);setSelectedJob('');
  const saved=drafts.current.get(draftKey(p,m));
  if(!saved){setFaceRefine({...faceRefine,auto:false});setImageFaceRefine(false);}
  if(!saved)setLoras(loras.map(l=>l.enabled===true?{name:l.name,strength:l.strength}:l));
  // Only the checkpoint changed: its remembered settings return, the prompts on screen stay.
  // First visit to another checkpoint of the SAME family keeps the current settings instead of family defaults, so models can be compared side by side; family defaults still apply when the family (or pipeline) changes.
  if(!saved&&isMusicPipeline(p)){setMusicSource(null);if(!blocked(m,'t2m'))setPipeline('t2m');}
  if(!saved&&videoPipelines.includes(p)&&!isVideo&&!keepSource){sourceEpoch.current++;setMedia(null);setMediaSize(null);clearVideoInputs();setLayers([]);setMasked(false);}
  // The seed and its mode belong to the session, not to a model (owner, 2026-12-23): a remembered draft never brings an older seed back. The wildcard seed decides what the prompts on screen draw, so it stays with them.
  if(saved)applyDraft({...saved,settings:{...saved.settings,[seedPreferenceKeys[0]]:seed,[seedPreferenceKeys[1]]:seedMode,...(keepPrompts?{[seedPreferenceKeys[2]]:wildcardPackSeed,[seedPreferenceKeys[3]]:wildcardSeedMode,'studio.run.positive':positive,'studio.run.negative':negative,[musicPromptPreferenceKeys[0]]:musicStyle,[musicPromptPreferenceKeys[1]]:musicLyrics}:{})}},keepSource);else if(defaults&&!(p===pipeline&&model&&identity(m)!==identity(model)&&familyOf(m)&&familyOf(m)===familyOf(model)))startingSettings(m,!keepPrompts);
 };
 const applyDraft=(saved:ReturnType<typeof captureDraft>,keepSource=false)=>{
  if(!applyStudioSettings(saved.settings))return;
  if(!keepSource){sourceEpoch.current++;setMedia(saved.media);setMediaSize(saved.mediaSize);setLayers(saved.layers.map(copyImageLayer));setEditorSnapshot(saved.editor);setMasked(saved.masked);}
  if(videoPipelines.includes(saved.pipeline)||isMusicPipeline(saved.pipeline))setPipeline(saved.pipeline);setSourceVideo(saved.sourceVideo);setSourceVideoSize(saved.sourceVideoSize);setLastFrame(saved.lastFrame);setLastOnlySrc(saved.lastOnlySrc);setImageRefs(saved.imageRefs);setRefs(saved.refs);setRefmods(saved.refmods);setFramePeople(saved.framePeople);setMusicSource(saved.musicSource);
  setHistoryDraft(saved.historyDraft);setHistorySelectionContext(saved.historySelectionContext);setHistorySourceSelected(saved.historySourceSelected);
  setBrowsed(null);setSelectedJob('');
 };
 const pickModel=(m:LocalModel)=>switchDraft(pipeline,m,true,false,true);
 /** A recipe profile in Generate: the family is declared on the file, then the ordinary controls get the profile's files and starting values. */
 const applyRecipeProfile=async(profile:RecipeProfile,file:LocalModel)=>{
  let target=file;
  if(file.family!==profile.family){target=await writeModelFamily(file.path,profile.family);publishModelFamily(target);}
  const recipe=familyOf(target),next=recipe&&(!blocked(target,pipeline)?pipeline:(recipe.pipelines as Pipeline[]).find(p=>!blocked(target,p)));
  if(!recipe||!next)throw new Error('This recipe cannot run the file');
  const sameKind=isImagePipe(next)===isImagePipe(pipeline)&&videoPipelines.includes(next)===isVideo&&isMusicPipeline(next)===isMusic;
  switchDraft(next,target,true,false,sameKind);startingSettings(target);
  const {files,settings}=profile,open:Partial<Record<ComponentSlot,boolean>>={};
  for(const [slot,owner] of [['textEncoders','textEncoders'],['textEncoders2','textEncoders'],['vaes','vaes'],['audioVaes','audioVaes'],['textProjections','textProjections']] as const)if(files[slot]&&!slotFiles(recipe,slot,models??[]).matching.includes(files[slot]!))open[owner]=true;
  setTextEncoder(files.textEncoders??'');setTextEncoder2(files.textEncoders2??'');setVae(files.vaes??'');openAll(open);
  setVideo(v=>({...v,audioVae:files.audioVaes??'',textProjection:files.textProjections??''}));
  if(files.low)setSlotModels(old=>({...old,low:files.low!}));
  applySampling(settings);setHistoryDraft(null);
 };
 // Dark Wizards: prepare an ordinary draft (model, picture, prompt, size); with `run`, Generate starts that draft afterwards.
 // Grid wizard (UX-22): every cell starts from the draft held before the first cell; a model of another family starts from its
 // own starting settings; the cell's overrides go on top. Remembered per-model drafts are not touched; `restore` puts the draft back.
 const gridHeld=useRef<{settings:Record<string,unknown>;checkpoint:string;identity:string;model:LocalModel}|null>(null);
 const applyGridHandoff=(w:WizardHandoff)=>{
  const fail=(key:string)=>{const text=t(key);setError(text);onWizardApplied?.(w.n,text);};
  const g=w.grid;
  if(g?.restore){const held=gridHeld.current;gridHeld.current=null;if(held){applyStudioSettings(held.settings);setCheckpoint(held.checkpoint);setModelIdentity(held.identity);}onWizardApplied?.(w.n,undefined,{state:'succeeded'});return;}
  const cell=g?.cell;
  if(!cell){fail('wizards.handoff.model');return;}
  if(beginner){fail('grid.run.beginner');return;}
  if(!gridHeld.current){
   if(!model){fail('wizards.handoff.model');return;}
   const settings=captureStudioSettings();for(const key of ['studio.run.checkpoint','studio.run.pipeline','studio.run.brush'])delete settings[key];
   gridHeld.current={settings,checkpoint,identity:identity(model),model};
  }
  const held=gridHeld.current;
  const m=allModels.find(x=>x.path===cell.model.path)??allModels.find(x=>x.name===cell.model.name);
  if(!m||pipeBlocked(m)){fail('wizards.handoff.model');return;}
  // A preset line: only the keys that preset stores go onto the held draft (model and pipeline stay the grid's).
  const start=cell.preset?Object.fromEntries(Object.entries(held.settings).map(([key,value])=>[key,Object.hasOwn(cell.preset!.settings,key)&&!['studio.run.checkpoint','studio.run.pipeline','studio.run.brush'].includes(key)?mergeSetting(value,cell.preset!.settings[key]):value])):held.settings;
  if(cell.preset&&Object.keys(cell.preset.settings).some(key=>!['studio.run.checkpoint','studio.run.pipeline','studio.run.brush'].includes(key)&&!isStudioCollection(key)&&!Object.hasOwn(held.settings,key))){fail('grid.run.preset');return;}
  if(!applyStudioSettings(start)){fail(cell.preset?'grid.run.preset':'grid.run.restore');return;}
  // A chain that was only prepared would turn the cells into its steps; like any other hand-over, a cell releases it.
  if(moviePlan){setAutoPlan(false);movie.release();}
  setHistoryDraft(null);setBrowsed(null);setSelectedJob('');
  setOptions(v=>v.audioOnly?{...v,audioOnly:''}:v); // Every cell shows a picture.
  setCheckpoint(m.name);setModelIdentity(identity(m));
  if(familyOf(m)!==familyOf(held.model))startingSettings(m);
  setLoras(cell.loras.map(l=>({name:l.name,strength:l.strength,enabled:true})));
  setPositive(cell.positive);setNegative(cell.negative);
  setSeedMode('fixed');setSeed(cell.seed);
  setWildcardSeedMode('fixed');setWildcardPackSeed(cell.wildcardSeed);
  if(cell.steps!==undefined)setSteps(cell.steps);
  if(cell.cfg!==undefined)setCfg(cell.cfg);
  if(cell.sampler)setSampler(cell.sampler);
  if(cell.scheduler)setScheduler(cell.scheduler);
  if(cell.width&&cell.height){setWidth(cell.width);setHeight(cell.height);setResolution(cell.exact?'exact':'fixed');}
  if(cell.seconds!==undefined){const seconds=cell.seconds;setVideo(v=>({...v,seconds}));}
  if(cell.denoise!==undefined)setDenoise(cell.denoise);
  setError('');setWizardStart(w.n);setHeldRun({n:w.n,kind:'grid'});
 };
 const submittedSettings=(i:DiagnosticImageIntentV1|VideoIntentV1)=>({model:'checkpoint' in i?i.checkpoint:i.model,positive:i.positivePrompt,negative:i.negativePrompt,seed:i.seed,steps:i.steps,cfg:i.cfg,sampler:i.sampler,scheduler:i.scheduler,width:(i.exactSize??i).width,height:(i.exactSize??i).height,loras:(i.loras??[]).map(l=>({name:l.name,strength:l.strength})),...('frames' in i?{frames:i.frames,frameRate:i.frameRate}:{}),...('denoise' in i&&i.denoise!==undefined?{denoise:i.denoise}:{})});
 const gridBase:GridBase={pipeline,media:isImagePipe(pipeline)?'image':isVideo?'video':null,
  model:model?{name:model.name,path:model.path,family:model.family??null}:null,models:usable.map(m=>({name:m.name,path:m.path,family:m.family??null})),
  positive,negative,seed,wildcardSeed:wildcardPackSeed,steps,cfg,sampler,scheduler,width:outputSize.width,height:outputSize.height,...(exactSize?{exactSize}:{}),
  ...(isVideo?{seconds:video.seconds}:{}),...(pipeline==='i2i'?{denoise}:{}),loras:activeLoras,
  samplers:[...(choices?.samplers??[])],schedulers:[...(choices?.schedulers??[])],loraNames:(models??[]).filter(m=>m.category==='loras').map(m=>m.name),
  ...(beginner?{blocked:'grid.run.beginner'}:{})};
 const gridBaseKey=JSON.stringify(gridBase);
 useEffect(()=>{onGridBase?.(JSON.parse(gridBaseKey) as GridBase);},[gridBaseKey]); // eslint-disable-line react-hooks/exhaustive-deps
 const wizardApplied=useRef(0),wizardRefused=useRef(0);
 const wizardBeginnerSize=useRef<{model:string;size?:Size;cfg?:number;seconds?:number;sampling?:WizardHandoff['sampling'];resolution?:string}|null>(null);
 const [wizardStart,setWizardStart]=useState<number>();
 // A masked one-click run first waits for the editor to hold the picture, then masks it with SAM 3.1 from *Replace what*.
 const [wizardMask,setWizardMask]=useState<{n:number;targets:string[];grow:number}>();
 // A masked run still waiting for its picture blocks only while Generate holds its draft, or it could block for ever.
 const wizardBusy:WizardBusy=!!moviePlan&&planStepsRunning?'movie':heldRun&&!(wizardMask&&!inpaint)?heldRun.kind:userPlanRunning?'plan':'';
 useEffect(()=>{onWizardBusy?.(wizardBusy);},[wizardBusy,onWizardBusy]);
 const applySampling=(x:NonNullable<WizardHandoff['sampling']>)=>{if(Number.isInteger(x.steps)&&x.steps>=1&&x.steps<=150)setSteps(x.steps);if(Number.isFinite(x.cfg)&&x.cfg>=0&&x.cfg<=30)setCfg(x.cfg);if(x.sampler)setSampler(x.sampler);if(x.scheduler)setScheduler(x.scheduler);};
 const wizardJob=useRef<{n:number;job:JobStatus;intent:DiagnosticImageIntentV1|VideoIntentV1|MusicIntentV1}|undefined>(undefined);
 useEffect(()=>{
  if(!wizard||wizardApplied.current===wizard.n||wizardRefused.current===wizard.n||models===null)return;
  // While the user's own plan runs, only a chain that asks to run may take over (it brings its own plan). Anything else would
  // rewrite the draft the user's next step is built from, and a chain that is only prepared would be run by the user's Run all.
  // A grid's restore still passes. A refused hand-over touches nothing, so an earlier one's pending start stays its own.
  if(userPlanRunning&&!(wizard.continuity&&wizard.run)&&!wizard.grid?.restore){wizardRefused.current=wizard.n;onWizardApplied?.(wizard.n,t('wizards.busy.plan'));return;}
  wizardApplied.current=wizard.n;wizardJob.current=undefined;movie.reset();setWizardStart(undefined);setWizardMask(undefined);setHeldRun(undefined);
  if(wizard.source==='grid'){applyGridHandoff(wizard);return;}
  const fail=(key:string)=>{setError(t(key));onWizardApplied?.(wizard.n,t(key));};
  const m=allModels.find(x=>x.path===wizard.model.path)??allModels.find(x=>x.name===wizard.model.name);
  // Beginner accepts only models its composer can use itself (family starting settings), like its Models page.
  if(!m||blocked(m,wizard.pipeline)||(beginner&&!beginnerTarget(m))){fail('wizards.handoff.model');return;}
  if(beginner){
   // Beginner restores its own per-model LoRA draft and starting settings when the model changes; the wizard's draft has no LoRAs and keeps its size.
   beginnerLoraDraft.current={model:identity(m),loras:[]};writePref('beginner.loras',beginnerLoraDraft.current);
   wizardBeginnerSize.current=model&&identity(model)===identity(m)?null:{model:identity(m),size:wizard.size,cfg:wizard.cfg,seconds:wizard.seconds,sampling:wizard.sampling,resolution:wizard.size?undefined:wizard.resolution};
  }
  switchDraft(wizard.pipeline,m,true);
  setHistoryDraft(null);setLoras([]);setRegions([]);
  setOptions(v=>v.audioOnly?{...v,audioOnly:''}:v); // A wizard's video step needs its picture.
  sourceEpoch.current++;setEditorSnapshot(undefined);setLayers([]);setMasked(false);setMediaSize(null);setBrowsed(null);setSelectedJob('');
  const draft=wizardDraft(wizard,comfyName);
  if(!draft){fail('wizards.handoff.model');return;}
  setImageRefs(draft.imageRefs);setMedia(draft.media);
  if(draft.video){
   // Video hand-overs reset the other inputs; a Replace video step keeps its clip as the guide, a Movie Maker shot has none.
   setRefs(draft.video.refs);setLastFrame(draft.video.lastFrame??null);setLastOnlySrc(draft.video.lastFrame&&draft.media?.src===draft.video.lastFrame.src&&!wizard.frames?.first?draft.video.lastFrame.src:null);setWizardPicture(null);setSourceVideo(draft.video.sourceVideo);setSourceVideoSize(null);
   if(wizard.source==='movie')setRefmods(draft.refmods??[]);
   setSceneRack(!!draft.dials?.length);
   if(draft.dials){
    const scene=draft.dials,own=beginner?[]:ownDials.current??=dialRows;
    setDialRows([...scene,...own.filter(r=>!scene.some(s=>dialName(s.dial)===dialName(r.dial))).map(r=>({...r,on:false}))].slice(0,DIAL_ROWS));
   }
   if(draft.video.sourceStrength!==undefined)setSourceStrength(draft.video.sourceStrength);
   if(draft.video.sourceVideo)setKeepSourceAudio(false);
  }
  else setWizardPicture(draft.wizardPicture);
  // A Movie Maker chain brings its own continuity plan; any other hand-over releases a movie plan and leaves the user's own alone.
  // Releasing a movie plan ends its Run all, also while its last clip is still being pinned, or it would run on as the user's.
  if(moviePlan)setAutoPlan(false);
  const nextMoviePlan=movie.hold(wizard.n,wizard.continuity);
  // A single movie scene is a take of its own: the user's Continuity/Storyboard is switched off (its steps and session stay), or the scene would run as its next step.
  if(wizard.source==='movie'&&draft.video&&!draft.music&&!nextMoviePlan)for(const set of [setUserPlan,setLtxPlan])set(p=>p.enabled?{...p,enabled:false}:p);
  if(draft.seconds!==undefined){const seconds=draft.seconds,fps=draft.fps;setVideo(v=>({...v,seconds,...(fps?{fps}:{})}));}
  if(draft.edit)setEdit(draft.edit);
  // A resample draft brings its canvas: the picture is scaled onto it (trimming the few pixels the model grid costs), whatever scaling Generate was left at.
  if(draft.edit==='resample'&&wizard.size&&wizard.pictureSize&&draft.media){setMediaSize({src:draft.media.src,...wizard.pictureSize});setInputScaling('crop');}
  if(draft.denoise)(draft.denoise.inpaint?setInpaintDenoise:setDenoise)(draft.denoise.value);
  if(draft.maskBlur!==undefined)setMaskBlur(draft.maskBlur);
  if(draft.loras){const picked=draft.loras.map(l=>({name:l.name,strength:l.strength}));setLoras(picked.map(l=>({...l,enabled:true})));if(beginner){beginnerLoraDraft.current={model:identity(m),loras:picked};writePref('beginner.loras',beginnerLoraDraft.current);}}
  if(draft.music){const mu=draft.music;setMusicStyle(mu.style);setMusicLyrics(mu.lyrics);if(aceMusicProfile(m.family)){setAceDuration(mu.seconds);
   // Movie Maker's tempo and lyrics language for ACE-Step 1.5 (after the model's starting settings, which this functional update builds on).
   const bpm=mu.bpm!==undefined&&Number.isInteger(mu.bpm)&&mu.bpm>=10&&mu.bpm<=300?mu.bpm:undefined,language=mu.language&&aceLanguages.includes(mu.language)?mu.language:undefined;
   if(bpm!==undefined||language)setMusicAce(a=>({...a,...(bpm!==undefined?{bpm}:{}),...(language?{language}:{})}));}
   else setMusicDuration(d=>({...d,t2m:mu.seconds}));}
  if(wizard.size){setWidth(wizard.size.width);setHeight(wizard.size.height);setResolution('fixed');}
  else if(wizard.aspect&&wizard.aspect!=='custom'&&(aspects as readonly string[]).includes(wizard.aspect)){
   // Movie Maker without a fixed size: the movie's aspect, and its resolution choice when it brings one (else Generate keeps its own).
   setAspect(wizard.aspect as typeof aspect);
   if(wizard.resolution&&(wizard.resolution==='model'||namedResolutions.includes(wizard.resolution)))setResolution(wizard.resolution);else if(sized)setResolution('model');
  }
  // The strategy's measured CFG for this family (set after switchDraft's starting values; Beginner reapplies it below after its model reset).
  if(wizard.cfg!==undefined&&Number.isFinite(wizard.cfg))setCfg(wizard.cfg);
  // Movie Maker with the movie's own settings: the shot's Steps/CFG/sampler/scheduler (Beginner reapplies them below after its model reset).
  if(wizard.sampling)applySampling(wizard.sampling);
  if(wizard.wizard==='movie')setOptions(v=>({...v,speed:wizard.speed==='normal'?'':wizard.speed}));
  setMovieFiles(wizard.source==='movie'&&wizard.movieNames?{names:wizard.movieNames,prompt:wizard.positive,chain:!!wizard.continuity}:undefined);
  setPositive(wizard.positive);setError('');
  // A hand-over that asked to run starts one commit later, so Run builds its intent from the draft that was just applied.
  const maskTargets=wizard.run&&wizard.source==='edit'&&wizard.edit==='inpaint'&&wizard.mask?samTargets(wizard.mask):[];
  if(maskTargets.length){
   // The draft stays prepared in Generate either way; without SAM the user masks there by hand.
   if(sam.unavailable)onWizardApplied?.(wizard.n,undefined,{state:'unknown',error:sam.unavailable});
   else {setWizardMask({n:wizard.n,targets:maskTargets,grow:wizard.maskGrow??0});setHeldRun({n:wizard.n,kind:'wizard'});onWizardApplied?.(wizard.n,undefined,{state:'queued',masking:true});}
  }
  else if(wizard.run&&wizard.continuity)movie.start(wizard.n,wizard.continuity.shotIds);
  else if(wizard.run){setWizardStart(wizard.n);setHeldRun({n:wizard.n,kind:wizard.source==='movie'?'movie':'wizard'});}else onWizardApplied?.(wizard.n);
 },[wizard?.n,models===null]); // eslint-disable-line react-hooks/exhaustive-deps
 // The wizard's own Run goes through Workbench's Run path — the same capture, upload, admission and queue a Generate press uses.
 useEffect(()=>{
  const n=wizardStart;
  if(n===undefined||wizardApplied.current!==n||wizardJob.current)return;
  // After the SAM pass Generate re-reads the native queue before it admits the next job; Run waits for that instead of failing.
  // A grid cell may change the prompt or wildcard seed: wait until the wildcard expansion matches the draft.
  // A movie chain's last clip may still be read for pinning when Movie Maker hands its next step over: Run would refuse it now.
  if(admissionBlocked||samBusy||nativeRefining||scanning||resolving||(!isMusic&&wildcardPacks.pending))return;
  setWizardStart(undefined);lastError.current='';
  // A later hand-over replaced this run: its late reply must not take the newer run's place.
  wizardRunning.current=true;const running=run();wizardRunning.current=false; // read before run's first await
  void running.then(started=>{
   if(wizardApplied.current!==n)return;
   if(!started){runEnded(n);onWizardApplied?.(n,undefined,{state:'unknown',error:lastError.current||t('wizards.run.notStarted')});return;}
   wizardJob.current={n,job:started.job,intent:started.intent};
   if(started.job.state!=='queued'&&started.job.state!=='running')runEnded(n);
   onWizardApplied?.(n,undefined,{state:started.job.state,job:started.job,...(started.job.progress?{value:started.job.progress.value,max:started.job.progress.max}:{})});
  },e=>{if(wizardApplied.current!==n)return;runEnded(n);onWizardApplied?.(n,undefined,{state:'unknown',error:e instanceof Error?e.message:String(e)});});
 },[wizardStart,admissionBlocked,samBusy,nativeRefining,scanning,resolving,wildcardPacks.pending]); // eslint-disable-line react-hooks/exhaustive-deps
 // Masking needs the mounted editor with the picture's size; Run starts one commit after the mask layers exist.
 useEffect(()=>{
  const pending=wizardMask;
  if(!pending||wizardApplied.current!==pending.n)return;
  if(!inpaint||!editableSource||!editorRef.current||samBusy||serialBlocked||admissionBlocked)return;
  setWizardMask(undefined);
  const n=pending.n,report=(error:string)=>{runEnded(n);onWizardApplied?.(n,undefined,{state:'unknown',error});};
  // A picture Run refuses is refused after the SAM pass anyway; say so before spending it.
  if(sizeError){report(t(sizeError,{multiple:String(grid)}));return;}
  if(sam.unavailable){report(sam.unavailable);return;}
  lastError.current='';
  void maskWithSam(undefined,pending.targets,pending.grow).then(added=>{
   if(wizardApplied.current!==n)return;
   if(added===undefined){report(lastError.current||t('wizards.run.notStarted'));return;}
   if(!added){report(t('wizards.run.noMask',{target:pending.targets.join(', ')}));return;}
   setWizardStart(n);
  },e=>report(e instanceof Error?e.message:String(e)));
 },[wizardMask,inpaint,editableSource,samBusy,serialBlocked,admissionBlocked]); // eslint-disable-line react-hooks/exhaustive-deps
 // Only the wizard's own job is followed here; Generate's poller stays the single status reader of the session.
 useEffect(()=>{
  const held=wizardJob.current;if(!held)return;
  const found=jobs.find(j=>j.id===held.job.id);if(!found||found===held.job)return;
  held.job=found;
  if(found.state==='queued'||found.state==='running'){onWizardApplied?.(held.n,undefined,{state:found.state,job:found,...(found.progress?{value:found.progress.value,max:found.progress.max}:{}),...(found.preview?{preview:found.preview}:{})});return;}
  wizardJob.current=undefined;runEnded(held.n);
  // A video step's result is its video; picture runs keep their picture (a video job's first-frame PNG is not the result).
  const isVideoRun=held.intent.recipeId==='video-generation',isMusicRun=held.intent.recipeId==='music-generation';
  const output=isMusicRun?found.outputs.find(o=>o.format?.startsWith('audio/')||/\.(flac|wav|mp3|ogg|opus|m4a)$/i.test(o.filename)):isVideoRun?found.outputs.find(o=>o.format?.startsWith('video/')||/\.(mp4|webm|mkv|mov)$/i.test(o.filename)):found.outputs.find(o=>!o.format?.startsWith('video/'));
  const path=output&&found.state==='succeeded'?jobOutputPath(found,output):undefined;
  const problem=found.state!=='succeeded'?(found.error||t(found.state==='cancelled'?'wizards.run.cancelled':'wizards.run.failed')):(path?undefined:t('wizards.run.noFile'));
  onWizardApplied?.(held.n,undefined,{state:found.state,job:found,
   ...(path?{picture:{path,width:'width' in held.intent?held.intent.width:0,height:'height' in held.intent?held.intent.height:0,seed:held.intent.seed,checkpoint:'checkpoint' in held.intent?held.intent.checkpoint:held.intent.model,...(found.metadata?.generationMs!=null?{ms:found.metadata.generationMs}:{}),...(isVideoRun?{video:true}:{}),...(isMusicRun?{audio:true}:{}),...(isMusicRun?{}:{settings:submittedSettings(held.intent as DiagnosticImageIntentV1|VideoIntentV1)})}}:{}),
   ...(problem?{error:problem}:{})});
 },[jobs]); // eslint-disable-line react-hooks/exhaustive-deps
 useMovieChainObserver(queue,movie,{t,onWizardApplied});
 const beginnerTarget=(m:LocalModel)=>familyOf(m)?.defaults||m.family==='yue2'||aceMusicProfile(m.family)?pipelines.find(p=>!blocked(m,p)):undefined;
 const assignmentApplied=useRef(false);
 const beginnerUse=(m:LocalModel)=>{const target=beginnerTarget(m);if(!target)return;
  const next=!blocked(m,pipeline)?pipeline:target;
  switchDraft(next,m,true,false,outputKind(next)===outputKind(pipeline));
  // Files assigned on the Models page win for this model; leaving such a model restores the automatic pick.
  const assigned=liveAssignment(m,models??[]);
  if(Object.keys(assigned).length||assignmentApplied.current){
   setTextEncoder(assigned.textEncoders??'');setTextEncoder2(assigned.textEncoders2??'');setVae(assigned.vaes??'');
   if(assigned.textEncoders||assigned.textEncoders2||assigned.vaes)setComponentOverrides(v=>({...v,textEncoders:v.textEncoders||!!(assigned.textEncoders||assigned.textEncoders2),vaes:v.vaes||!!assigned.vaes}));
   assignmentApplied.current=Object.keys(assigned).length>0;
  }
  onBeginnerPage?.('generate');
 };
 const beginnerModelsOpened=useRef(false);if(beginner&&beginnerPage==='models')beginnerModelsOpened.current=true;
 const beginnerCollectionOpened=useRef(false);if(beginner&&beginnerPage==='collection')beginnerCollectionOpened.current=true;
 // Keep technical settings in a separate in-session draft. Prompts and the chosen model
 // are shared; entering beginner never runs, downloads or replaces a running job.
 const beginnerModelKey=useRef(''),beginnerSamplingEdited=useRef(false),beginnerSizeEdited=useRef(false),projectSize=useRef<{id:string;settings:Record<string,unknown>}|null>(null);
 const beginnerMusicEdited=useRef(new Set<string>());
 const musicSettingPreferenceKeys=['studio.run.music.planning','studio.run.music.maxDuration','studio.run.music.audioEncoder','studio.run.music.abc','studio.run.music.generation','studio.run.music.ace','studio.run.music.ace.duration','studio.run.music.aceProfile'];
 const editMusic=<T,>(index:number,set:(value:T)=>void)=>(value:T)=>{if(beginner)beginnerMusicEdited.current.add(musicSettingPreferenceKeys[index]);set(value);};
 // The retained Forge tab hosts the writer of the field the hammer was clicked on; Apply sends the text back to that field.
 const [continuityApply,setContinuityApply]=useState<{stepId:string;action:string;n:number}|null>(null);
 const aceMetadata=(segs:NativeSegment[])=>{const meta=parseAceMetadata(segmentBody(segs,'Metadata'));if(Object.keys(meta).length)editMusic(5,setMusicAce)({...musicAce,...meta});};
 const forgeRequestDialect=forgeRequest?(forgeRequest.field==='style'||forgeRequest.field==='lyrics'?(aceProfile?.version==='1.5'?aceDialect:flashFamily?aceMusicFlashDialect:musicDialects[forgeRequest.field]):forgeRequest.field==='continuity'?H3:dialectOf(model?.family)):dialectOf(model?.family);
 const applyForgeField=(request:ForgeFieldRequest,text:string)=>{if(request.field==='positive')setPositive(text);else if(request.field==='negative')setNegative(text);else if(request.field==='style')setMusicStyle(text);else if(request.field==='lyrics')setMusicLyrics(text);else if(request.stepId)setContinuityApply({stepId:request.stepId,action:text,n:(continuityApply?.n??0)+1});};
 const previousBeginner=useRef(false),advancedSettings=useRef<Record<string,unknown>|null>(null);
 const advancedReferences=useRef<{imageRefs:typeof imageRefs;refs:typeof refs;refmods:typeof refmods;lastFrame:typeof lastFrame;lastOnlySrc:typeof lastOnlySrc;sourceVideo:typeof sourceVideo;framePeople:typeof framePeople;plan:ContinuityPlan;ltxPlan:ContinuityPlan;movie?:{n:number;enabled:boolean|undefined}}|null>(null);
 useEffect(()=>{
  if(beginner===previousBeginner.current)return;previousBeginner.current=beginner;
  if(beginner){
   const saved=captureStudioSettings();
   const modeSharedPreferenceKeys=['studio.run.positive','studio.run.checkpoint','studio.run.pipeline','studio.run.aspect','studio.run.resolution',...musicPromptPreferenceKeys];// canvas size is authored intent, like prompt and model
   // An open project owns its size: it comes back too, unless another one is chosen in Beginner.
   const sizePreferenceKeys=['studio.run.aspect','studio.run.resolution'];
   projectSize.current=project?{id:project.id,settings:Object.fromEntries(sizePreferenceKeys.map(key=>[key,saved[key]]))}:null;
   for(const key of modeSharedPreferenceKeys)delete saved[key];
   advancedSettings.current=saved;beginnerSamplingEdited.current=false;beginnerSizeEdited.current=false;beginnerMusicEdited.current.clear();
   advancedReferences.current={imageRefs,refs,refmods,lastFrame,lastOnlySrc,sourceVideo,framePeople,plan:userPlan,ltxPlan,movie:moviePlan?{n:moviePlan.n,enabled:moviePlan.plan.enabled}:undefined};
   clearVideoInputs();setImageRefs([]);setFramePeople({});setUserPlan(p=>({...p,enabled:false}));setLtxPlan(p=>({...p,enabled:false}));if(moviePlan)setPlan(p=>({...p,enabled:false}));
   setLoras(model&&beginnerLoraDraft.current?.model===identity(model)?beginnerLoraDraft.current.loras:[]);setNegative('');setPost(false);setTve(defaultTve);setDerope(defaultDerope);setDialRows([]);ownDials.current=null;setSceneRack(false);setImageDials({});setRegions([]);setH3Latent(defaultLatent);setLtxLatent(defaultLatent);setStreamDecode(false);setRegenerate(r=>({...r,enabled:false}));setFaceRefine(f=>({...f,auto:false}));setImageFaceRefine(false);setWildcardEnabled(false);setOptions(defaultOptions);setLyingSigma({...defaultLyingSigma});setSeedMode('random');setEdit('resample');setTextEncoder('');setVae('');setComponentOverrides(defaultComponentOverrides);
   // Entering Beginner keeps the user's Steps/CFG; only a model change resets them to family starting values.
   if(model&&!isMusic){startingSettings(model);setSteps(steps);setCfg(cfg);}beginnerModelKey.current=model?identity(model):'';
  }else if(advancedSettings.current){
   // Steps/CFG the user typed in Beginner carry over; automatic family values never overwrite Advanced ones.
   if(beginnerSamplingEdited.current)Object.assign(advancedSettings.current,{'studio.run.steps':steps,'studio.run.cfg':cfg});
   if(projectSize.current&&projectSize.current.id===project?.id&&!beginnerSizeEdited.current)Object.assign(advancedSettings.current,projectSize.current.settings);
   const authored=captureStudioSettings();
   if(beginnerMusicEdited.current.size&&aceProfile)beginnerMusicEdited.current.add(musicSettingPreferenceKeys[7]);
   for(const key of beginnerMusicEdited.current)advancedSettings.current[key]=authored[key];
   applyStudioSettings(advancedSettings.current);advancedSettings.current=null;const saved=advancedReferences.current;if(saved){setImageRefs(saved.imageRefs);setRefs(saved.refs);setRefmods(saved.refmods);setLastFrame(saved.lastFrame);setLastOnlySrc(saved.lastOnlySrc);setFramePeople(saved.framePeople);setSourceVideo(saved.sourceVideo);setUserPlan(saved.plan);setLtxPlan(saved.ltxPlan);/* Only the switch Beginner turned off: the held chain may be another one by now, or have pinned clips since. */if(saved.movie&&moviePlan?.n===saved.movie.n){const{enabled}=saved.movie;setPlan(p=>({...p,enabled}));}advancedReferences.current=null;}}
 },[beginner]);
 useEffect(()=>{if(!beginner||!model)return;const sameModel=beginnerModelKey.current===identity(model);beginnerModelKey.current=identity(model);const draft=beginnerLoraDraft.current;const allowed=new Set(beginnerLoraModels.map(m=>m.name));setLoras(!isGguf(model.name)&&draft?.model===identity(model)?draft.loras.filter(l=>allowed.has(l.name)):[]);if(!isMusic){startingSettings(model);if(sameModel){setSteps(steps);setCfg(cfg);}}const fromWizard=wizardBeginnerSize.current;if(fromWizard?.model===identity(model)){wizardBeginnerSize.current=null;if(fromWizard.size||fromWizard.resolution)beginnerSizeEdited.current=true;if(fromWizard.size){setWidth(fromWizard.size.width);setHeight(fromWizard.size.height);setResolution('fixed');}if(fromWizard.cfg!==undefined)setCfg(fromWizard.cfg);if(fromWizard.sampling)applySampling(fromWizard.sampling);if(fromWizard.resolution&&(fromWizard.resolution==='model'||namedResolutions.includes(fromWizard.resolution)))setResolution(fromWizard.resolution);}const wizardSeconds=fromWizard?.model===identity(model)?fromWizard.seconds:undefined;const videoDefaults=familyOf(model)?.video;setVideo({...defaultVideo,...(videoDefaults?{seconds:videoDefaults.seconds,fps:videoDefaults.fps}:{}),...(wizardSeconds?{seconds:wizardSeconds}:{})});},[beginner,model?.path,model?.name,model?.family]);
 // Only authored intent is shared across restarts. Automatic beginner settings must
 // never overwrite the user's persisted advanced technical defaults.
 useEffect(()=>{if(!beginner||project)return;writePref('studio.run.positive',positive);writePref('studio.run.checkpoint',checkpointPref);writePref('studio.run.pipeline',pipeline);writePref('studio.run.aspect',aspectPref);if(resolutionPref!=='fixed'&&resolutionPref!=='exact')writePref('studio.run.resolution',resolutionPref);writePref(musicPromptPreferenceKeys[0],musicStyle);writePref(musicPromptPreferenceKeys[1],musicLyrics);},[beginner,project,positive,checkpointPref,pipeline,aspectPref,resolutionPref,musicStyle,musicLyrics]);
 const pickPipeline=(wanted:Pipeline,keepSource=false)=>{
  if(isImagePipe(wanted)&&isImagePipe(pipeline)||videoPipelines.includes(wanted)&&isVideo||isMusicPipeline(wanted)&&isMusic)return; // already the Image pipeline; the picture to edit picks the mode
  const no=(m:LocalModel)=>modeBlocked(m,wanted);
  const previous=pipelineModels.current.get(JSON.stringify([scope,draftPipe(wanted)]));
  const next=allModels.find(m=>identity(m)===previous&&!no(m))??(model&&!no(model)?model:allModels.find(m=>!no(m)));
  // Image: the model's capability (H3 edits only) and the picture to edit pick t2i/i2i.
  const p:Pipeline=isImagePipe(wanted)&&next?(blocked(next,'t2i')?'i2i':wanted):videoPipelines.includes(wanted)&&next&&!familyOf(next)?.pipelines.includes(wanted)?'i2v':wanted;
  // Same output kind (image/video/music): the prompts on screen carry over; another kind restores its own draft.
  if(next)switchDraft(p,next,!model||identity(next)!==identity(model),keepSource,outputKind(p)===outputKind(pipeline));else setPipeline(p);
 };
 // H3's remembered submode can outlive its session-only inputs after restart.
 // An ordinary empty draft starts from text; explicit restored inputs/continuity
 // retain their missing-input gates and are never silently converted.
 useEffect(()=>{
  if(!isVideo||!isH3Video(videoFamily)||!family?.pipelines.includes('t2v')||pipeline==='t2v'
   ||historyDraft||plan.source||plan.steps.some(step=>step.clipId)
   ||firstFrame||lastFrame||videoSource||refs.length||refmods.length)return;
  setPipeline('t2v');
 },[isVideo,videoFamily,family,pipeline,historyDraft,plan.source,plan.steps,firstFrame,lastFrame,videoSource,refs.length,refmods.length]);
 // The picture to edit decides the Image mode; models without text-to-image (H3) stay on edit.
 useEffect(()=>{if(!isImagePipe(pipeline)||!model)return;const want=media?.media==='image'||blocked(model,'t2i')?'i2i':'t2i';if(want!==pipeline)setPipeline(want);},[beginner,pipeline,media,model]);
 useEffect(()=>{
  const layout=()=>{dragCleanup.current();setSettingsWidth(defaultLayout.settings);setQueueWidth(defaultLayout.queue);setDockHeight(defaultLayout.dock);setSettingsHidden(false);setDockHidden(false);setPromptHeight(110);setPromptHidden(false);};
  const defaults=()=>setAsk({message:t(project?'studio.quick.confirmProject':'studio.quick.confirm'),run:()=>{if(beginner){beginnerLoraDraft.current=null;writePref('beginner.loras',null);}drafts.current.clear();pipelineModels.current.clear();draftEpoch.current++;resetStudioPreferences();setResolution('model');const first=allModels.find(m=>!blocked(m,'t2i'));if(first){setCheckpoint(first.name);setModelIdentity(identity(first));startingSettings(first,true);}}});
  window.addEventListener('deas:reset-studio-layout',layout);window.addEventListener('deas:request-studio-defaults',defaults);
  return()=>{window.removeEventListener('deas:reset-studio-layout',layout);window.removeEventListener('deas:request-studio-defaults',defaults);};
 });
 // Each toolbar owns its menu; split-view tools must not open or dismiss a sibling menu.
 const [moreFor,setMoreFor]=useState<string|null>(null);const [moreResult,setMoreResult]=useState<ReactNode>(null);
 const [exportResult,setExportResult]=useState<string|null>(null);const exportFeedbackEpoch=useRef(0);
 useEffect(()=>{setExportResult(null);return()=>{exportFeedbackEpoch.current++;};},[scope,pipeline,modelIdentity,selectedJob,selectedOutput,browsed?.src,media?.src]);
 const selectMoreAction=(_selected:true,action:()=>void)=>{setMoreFor(null);action();};
 useEffect(()=>{
  if(!moreFor)return;
  const onDown=(e:Event)=>{if(!(e.target instanceof Element)||!e.target.closest('.wb-more[open]'))setMoreFor(null);};
  const onKey=(e:KeyboardEvent)=>{if(e.key==='Escape'){e.preventDefault();const trigger=document.querySelector<HTMLElement>('.wb-more[open] summary');setMoreFor(null);trigger?.focus();}};
  document.addEventListener('mousedown',onDown);document.addEventListener('keydown',onKey);
  return()=>{document.removeEventListener('mousedown',onDown);document.removeEventListener('keydown',onKey);};
 },[moreFor]);
 // Explicit "use these settings": only values the metadata carries; a model/LoRA is picked only if this folder holds it (by full name, else by basename). Returns what was skipped.
 const base=(n:string)=>n.replace(/\\/g,'/').split('/').at(-1)!.toLowerCase();
 const resolveMetadataModel=(list:LocalModel[],name:string)=>{const exact=list.filter(m=>m.name===name);if(exact.length)return exact.length===1?exact[0]:undefined;const matches=list.filter(m=>base(m.name)===base(name)||!name.includes('.')&&shortName(m.name).toLowerCase()===base(name));return matches.length===1?matches[0]:undefined;};
 const stoppable=(j:JobStatus)=>stopAvailable&&(j.state==='queued'||j.state==='running');
 const reusable=(j:JobStatus)=>!!j.intent&&!isVideoEnhanceIntent(j.intent)&&!isSam3Intent(j.intent)&&!isSam3VideoIntent(j.intent);
 // The clicked job's own immutable intent, through the same projection as Recent history.
 const reusePrompt=(j:Pick<JobStatus,'intent'>)=>{metadataRead.current++;if(j.intent&&(isImageIntent(j.intent)||isVideoIntent(j.intent))){setPositive(j.intent.positivePrompt);setNegative(j.intent.negativePrompt);}else if(j.intent&&isMusicIntent(j.intent)){if(!isMusic)pickPipeline('t2m');setMusicStyle(j.intent.style);setMusicLyrics(j.intent.lyrics);}};
 const reuseJob=(j:JobStatus)=>{
  if(!j.intent||isVideoEnhanceIntent(j.intent)||isSam3Intent(j.intent)||isSam3VideoIntent(j.intent))return false;
  return restoreHistory(historyRestore({id:j.id,clientId:null,promptId:j.promptId,origin:'studio',appVersion:j.appVersion??'',admittedAt:0,observedAt:0,revision:0,state:j.state,intent:j.intent,outputs:[],outputRoot:j.outputRoot??null,backendOrigin:j.baseUrl,error:j.error},{endpoint,inputRoot:roots.input,allow:choices,models:models??[]}));
 };
 // A fixed canvas keeps its own aspect visible: the matching preset, else custom with the reduced ratio.
 const restoreAspect=(w:number,h:number)=>{const a=aspectOf(w,h);setAspect(a.aspect);if(a.custom){setAspectWidth(a.custom.width);setAspectHeight(a.custom.height);}};
 // "Use these settings" changes only what must change (owner rule 2026-12-18). A restored component that
 // Auto would pick for that family stays Auto; "All files" opens only for a slot whose file the filtered
 // list does not hold, and is never closed by a restore.
 const keepAuto=(f:Family|undefined,slot:ComponentSlot,file:string|undefined,open:Partial<Record<ComponentSlot,boolean>>,second=false):string=>{
  if(!file)return '';
  const filtered=!f?[]:second?componentFilesNamed(models??[],f.clip?.encoders?.[1]?[f.clip.encoders[1]]:[]):componentFiles(models??[],f,slot);
  if(filtered[0]===file)return '';
  if(!filtered.includes(file))open[slot]=true;
  return file;
 };
 const openAll=(open:Partial<Record<ComponentSlot,boolean>>)=>{if(Object.keys(open).length)setComponentOverrides(v=>({...v,...open}));};
 // The current resolution mode/aspect stay when they already yield the restored size; else only the aspect
 // moves when that suffices; a size neither reaches is pinned as before.
 const restoreCanvas=(w:number,h:number,f:Family|undefined,exact?:Size)=>{
  if(exact){
   const now=exactTarget(aspect,resolutionPref,{width:aspectWidth,height:aspectHeight},{width,height});
   if(aspect!=='auto'&&now?.width===exact.width&&now.height===exact.height)return;
   setWidth(exact.width);setHeight(exact.height);setResolution('exact');restoreAspect(exact.width,exact.height);return;
  }
  const model=f?.defaults??{width:1024,height:1024},g=f?.multiple??16;
  // The mode as the restored family sees it (Model size needs family defaults, like `resolution` above).
  const mode=resolutionPref==='model'&&!f?.defaults?'fixed':resolutionPref;
  const yields=(a:string,custom:Size)=>{if(exactResolutions.includes(mode))return false;const s=canvasSize(a,mode,custom,megapixels,{width,height},model,undefined,g);return s.width===w&&s.height===h;};
  if(mode==='fixed'?width===w&&height===h:aspect!=='auto'&&yields(aspect,{width:aspectWidth,height:aspectHeight}))return;
  const a=aspectOf(w,h);
  if(mode!=='fixed'&&yields(a.aspect,a.custom??{width:aspectWidth,height:aspectHeight})){setAspect(a.aspect);if(a.custom){setAspectWidth(a.custom.width);setAspectHeight(a.custom.height);}return;}
  setWidth(w);setHeight(h);setResolution('fixed');restoreAspect(w,h);
 };
 // A DEAS post-process output (Upscale alone, or a model-upscale refine) records the post pass with the
 // controls current at that time, not the generation. Its source upload under the input root carries the
 // generation's own embedded settings, so restore those plus the post pass that produced this file.
 type PostPass={inputImage?:string;denoise?:number;upscaleModel?:string;width?:number;height?:number};
 const postSourcePath=(pass:PostPass)=>pass.inputImage&&(pass.denoise===0||!!pass.upscaleModel)&&roots.input&&/^deas-inputs\/[A-Za-z0-9_-]+\.(?:png|jpe?g|webp)$/i.test(pass.inputImage)?`${roots.input.replace(/[\\/]+$/,'')}/${pass.inputImage}`:undefined;
 const readPostSource=async(pass:PostPass,depth=0):Promise<GenerationSettings|null>=>{
  const path=postSourcePath(pass);if(!path||depth>3)return null;
  const found=generationSettings(await readImageMetadata(path).catch(()=>[]));
  if(!found)return null;
  return postSourcePath(found)?readPostSource(found,depth+1):found;
 };
 const applyPostSource=(source:GenerationSettings,pass:PostPass):string[]=>{
  const skipped=applySettings(source);
  const factor=pass.width&&source.width?pass.width/source.width:NaN;
  // The Upscale control is 1–4 in quarter steps; both edges must come from that one factor (grid rounding aside).
  if(Number.isFinite(factor)&&factor>=1&&factor<=4&&Math.abs(factor*4-Math.round(factor*4))<1e-9&&pass.height&&source.height&&Math.abs(source.height*factor-pass.height)<64){
   setUpscale(factor);setUpscaleModel(pass.upscaleModel??'');
   if(pass.denoise===0)setPost(false);else if(pass.denoise!==undefined){setPost(true);setPostTiled(false);setRefineDenoise(pass.denoise);}
  }else skipped.push(`${t('studio.run.upscale')}: ${pass.width}×${pass.height}`);
  return skipped;
 };
 const restoreFaces=(face:H3FaceRefineBlock|undefined,auto:boolean)=>{
  setFaceRefine(face?{auto,denoise:face.denoise,cropFactor:face.cropFactor,feather:face.feather,prompt:face.prompt,minFace:face.minFace??0,primaryOnly:face.subjects==='primary'}:{...faceRefine,auto});
  if(face)sam.setVideo({checkpoint:face.samCheckpoint,threshold:face.threshold,maxObjects:face.maxObjects,detectInterval:face.detectInterval,cuts:face.sceneThreshold!==undefined,sceneThreshold:face.sceneThreshold??0.3});
 };
 const restoreH3Upscale=(u:H3LatentUpscale|H3RegenerateUpscale|undefined)=>{
  setH3Latent(u&&!u.regenerate?{...defaultLatent,...u,enabled:true}:u?.regenerate?{...h3Latent,enabled:false,advanced:{...h3Latent.advanced,sharpness:u.regenerate.sharpness??1}}:{...h3Latent,enabled:false});
  setRegenerate(u?.regenerate?{...regeneratePref,enabled:true,model:u.regenerate.target==='Original'?regeneratePref.model:u.model,lora:u.regenerate.lora,target:u.regenerate.target,spatialTiling:u.regenerate.spatialTiling??true,...(u.regenerate.temporalChunking===false?{temporalChunking:false}:{}),strength:u.regenerate.strength,start:regenerateStartOf(u.regenerate),v:3}:{...regeneratePref,enabled:false});
 };
 const applySettings=(s:GenerationSettings):string[]=>{
  rememberDraft();
  restoreFaces(s.video?.faceRefine??undefined,!!s.video?.faceRefine);setImageFaceRefine(false);
  setLyingSigma(s.lyingSigma&&isLyingSigma(s.lyingSigma)?{...s.lyingSigma}:{...lyingSigma,factor:0});
  setMossSkip(s.skipLayers??'');
  // The file names RelayVSR's models; only their headers here know the ×2/×4.
  const relay=s.video?.relayVsr&&withRelayScale(s.video.relayVsr,choices?.relayVsr);
  const skipped=(s.skipped??[]).filter(item=>!(relay&&item==='videoPost.relayVsr')).map(item=>item==='video.intent'?t('studio.run.metadata.videoPartial'):item);
  const restoredModel=s.checkpoint?resolveMetadataModel(allModels,s.checkpoint):undefined;
  const restoredFamily=familyOf(restoredModel);
  if(s.checkpoint){
   draftEpoch.current++;setCheckpoint(restoredModel?.name??s.checkpoint);setModelIdentity(restoredModel?identity(restoredModel):'unresolved:'+s.checkpoint);
   if(!restoredModel)skipped.push(`${t('studio.run.checkpoint')}: ${s.checkpoint}`);
   else {
    if(restoredFamily?.id!==family?.id){
     setTextEncoder('');setTextEncoder2('');setVae('');setVideo(defaultVideo);setOptions({...structuredClone(defaultOptions),outputNaming:optionsPref.outputNaming});
     setPost(false);setPostTiled(false);setUpscale(2);setUpscaleModel('');setTve(defaultTve);setDerope(defaultDerope);setDialRows([]);setH3Latent({...h3Latent,enabled:false});setLtxLatent({...ltxLatent,enabled:false});
     setSourceVideo(null);setImageRefs([]);setRefs([]);setRefmods([]);setFramePeople({});setLastFrame(null);setLoras([]);setWildcardEnabled(false);
    }
    if(!restoredFamily?.pipelines.includes(pipeline)&&restoredFamily)setPipeline(restoredFamily.video?'t2v':'t2i');
    else if(!restoredFamily&&pipeline!=='t2i'&&pipeline!=='i2i')setPipeline('t2i');
   }
  }
  setHistoryDraft(null);
  setOptions(v=>({...v,multiPass:fromMultiPass(s.multiPass)}));
  if(s.wildcard&&isWildcardRules(s.wildcard)){setWildcardEnabled(true);setWildcard(structuredClone(s.wildcard));}
  if(s.sigmas)setOptions(v=>({...v,sigmas:s.sigmas!.join(', ')}));else if(s.scheduler&&(!choices?.schedulers||choices.schedulers.includes(s.scheduler)))setOptions(v=>({...v,sigmas:''}));
  // Rows the graph's MAIDialRack ran come back switched on; an H3 graph without a rack clears stale rows.
  // An image graph of a dial family sets that family's own list the same way.
  const filePicture=s.media!=='video',fileFamily=s.checkpoint?restoredFamily:family;
  if(filePicture&&fileFamily&&fileFamily.id in imageDialFamilies)setImageDials(old=>({...old,[fileFamily.id]:fromDials(s.dials).filter(r=>!r.time)}));
  else if(s.dials)setDialRows(fromDials(s.dials));
  // Regions are part of a picture's prompt: a picture without them clears the boxes.
  if(filePicture)setRegions(s.regions??[]);
  if(s.media==='video'){
   if(!isVideo)setPipeline('t2v');
   if(s.frames!==undefined&&s.frameRate!==undefined&&s.frameRate>0)setVideo(v=>({...v,seconds:s.frames!/s.frameRate!,fps:s.frameRate!}));
  }
  if(s.positive!==undefined)setPositive(s.positive);if(s.negative!==undefined)setNegative(s.negative);
  if(s.seed!==undefined&&isSeed(s.seed))fixedSeed(s.seed);if(s.steps!==undefined)setSteps(s.steps);if(s.cfg!==undefined)setCfg(s.cfg);
  // Backend lists are checked when already read; otherwise native preparation rejects an unknown name later.
  for(const [key,value,list,set] of [['sampler',s.sampler,choices?.samplers,setSampler],['scheduler',s.scheduler,choices?.schedulers,setScheduler]] as const){
   if(!value)continue;if(list&&!list.includes(value))skipped.push(`${t(key==='sampler'?'studio.recipe.sampler':'studio.recipe.scheduler')}: ${value}`);else set(value);
  }
  const settingsFamily=restoredModel?restoredFamily:family;
  if(s.width&&s.height)restoreCanvas(s.width,s.height,settingsFamily,s.exactSize);
  if(s.textEncoder!==undefined||s.vae!==undefined){const open={};setTextEncoder(keepAuto(settingsFamily,'textEncoders',s.textEncoder,open));setTextEncoder2(keepAuto(settingsFamily,'textEncoders',s.textEncoder2,open,true));if(s.vae!==undefined)setVae(keepAuto(settingsFamily,'vaes',s.vae,open));openAll(open);}
  if(s.video){
   // Undefined = the file does not say; null = its graph shows that the stage was off.
   const v=s.video,open:Partial<Record<ComponentSlot,boolean>>={};
   const known=Object.fromEntries((['shiftVideo','shiftAudio','shiftHigh','shiftLow','refinerStep'] as const).flatMap(k=>v[k]===undefined?[]:[[k,v[k]]]));
   setVideo(old=>({...old,...known,...(v.audioVae?{audioVae:keepAuto(settingsFamily,'audioVaes',v.audioVae,open)}:{})}));
   if(v.lowModel)setSlotModels({low:v.lowModel});
   const scaling=h3Scalings.find(x=>x===v.inputScaling);if(scaling)setH3Scaling(scaling);
   if(v.options)setOptions(old=>({...old,...patchesOf(v.options)}));
   if(v.latentUpscale!==undefined)restoreH3Upscale(v.latentUpscale??undefined);
   if(v.videoPost!==undefined||relay){setTve(fromVideoPost(relay?{...v.videoPost,relayVsr:relay}:v.videoPost??undefined));setDerope(fromDerope(v.videoPost?.derope));}
   openAll(open);
  }
  if(s.loras){const candidates=(models??[]).filter(m=>m.category==='loras');setLoras(s.loras.flatMap(l=>{const m=resolveMetadataModel(candidates,l.name);if(!m)skipped.push(`LoRA: ${l.name}`);return m?[{name:m.name,strength:l.strength,enabled:true}]:[];}));}
  return skipped;
 };
 // Ignore reads overtaken by a newer action, selection, authoring edit or unmount.
 const metadataRead=useRef(0),metadataContext=useRef<()=>string>(()=> ''),lastMetadataContext=useRef('');
 metadataContext.current=()=>JSON.stringify([scope,captureStudioSettings(),browsed?.src,media?.src,selectedJob,sourceEpoch.current,draftEpoch.current,layers,masked,editorRef.current?.contentRevision()]);
 useEffect(()=>{const context=metadataContext.current();if(lastMetadataContext.current!==context){lastMetadataContext.current=context;metadataRead.current++;}});
 const applyFileSettings=async(item:MediaItem,mode:'all'|'prompt',preview=false)=>{
  setMoreResult(null);
  if(!native||!item.path)return;
  if(samVideoOutput(item)){if(preview)setBrowsed(item);return;}
  const revision=++metadataRead.current;
  const matches=jobs.filter(j=>reusable(j)&&j.outputs.some(o=>{const path=outputItem(j,o).path;return path&&normalizedMediaPath(path)===normalizedMediaPath(item.path!);}));
  const job=matches.length===1?matches[0]:undefined;
  const context=metadataContext.current();
  const current=()=>live.current&&revision===metadataRead.current&&context===metadataContext.current();
  const postFromSource=async(pass:PostPass)=>{
   if(mode!=='all'||!postSourcePath(pass))return false;
   const source=await readPostSource(pass);
   if(!current()||!source)return false;
   const skipped=applyPostSource(source,pass);
   if(preview)setBrowsed(item);
   setMoreResult(<>{t('studio.run.metadata.postSource')}{skipped.length>0&&<> {t('studio.run.metadata.skipped',{items:skipped.join(' · ')})}</>}</>);
   return true;
  };
  const intentPass=(intent:JobStatus['intent']):PostPass=>intent&&isImageIntent(intent)?{inputImage:intent.inputImage,denoise:intent.denoise,upscaleModel:intent.upscaleModel,width:intent.width,height:intent.height}:{};
  if(job){
   // Only a post-process output reads its source; every other queued job restores synchronously as before.
   if(postSourcePath(intentPass(job.intent))){if(await postFromSource(intentPass(job.intent)))return;if(revision!==metadataRead.current||!live.current)return;}
   if(mode==='prompt')reusePrompt(job);else if(!reuseJob(job))return;if(preview)setBrowsed(item);return;
  }
  const saved=await readHistoryForMedia(item.path).catch(()=>null);
  if(!current())return;
  if(saved&&await postFromSource(intentPass(saved.intent)))return;
  if(!current())return;
  if(saved){
   if(mode==='prompt')reusePrompt(saved);
   else if(!restoreHistory(historyRestore(saved,{endpoint,inputRoot:roots.input,allow:choices,models:models??[]})))return;
   if(preview)setBrowsed(item);
   setMoreResult(t('studio.run.metadata.applied'));return;
  }
  let entries;try{entries=await readImageMetadata(item.path);}catch{if(current()){if(preview)setBrowsed(item);setMoreResult(t('studio.run.metadata.failed'));}return;}
  if(!current())return;
  if(preview)setBrowsed(item);
  // A song: the graph in its file is the whole job, so it comes back like a Recent history record.
  const song=item.media==='audio'?musicFromMetadata(entries,name=>resolveMetadataModel(allModels,name)?.family):null;
  if(song){
   if(mode==='prompt')reusePrompt({intent:song});
   else {
    const intent={...song,checkpoint:resolveMetadataModel(allModels,song.checkpoint)?.name??song.checkpoint};
    if(!restoreHistory(historyRestore({id:'file',clientId:null,promptId:null,origin:'studio',appVersion:'',admittedAt:0,observedAt:0,revision:0,state:'succeeded',intent,outputs:[],outputRoot:null,backendOrigin:(()=>{try{return new URL(endpoint).origin;}catch{return endpoint;}})(),error:null},{endpoint,inputRoot:roots.input,allow:choices,models:models??[]})))return;
    if(preview)setBrowsed(item);
   }
   setMoreResult(t('studio.run.metadata.applied'));return;
  }
  const settings=generationSettings(entries);
  if(!settings||mode==='prompt'&&settings.positive===undefined&&settings.negative===undefined)return setMoreResult(t('studio.run.metadata.reuseEmpty'));
  if(mode==='prompt'){
   if(settings.positive!==undefined)setPositive(settings.positive);if(settings.negative!==undefined)setNegative(settings.negative);
   setMoreResult(t('studio.run.metadata.applied'));return;
  }
  if(await postFromSource(settings))return;
  if(!current())return;
  const skipped=applySettings(settings);
  setMoreResult(<>{t('studio.run.metadata.partial')}{settings.dialStart!==undefined&&<> {t('studio.dials.restoredPiece',{seconds:String(+settings.dialStart.toFixed(3))})}</>}{skipped.length>0&&<> {t('studio.run.metadata.skipped',{items:skipped.join(' · ')})}</>}</>);
 };
 const restoreHistory=(value:HistoryRestore,confirmed=false)=>{
  if(!confirmed&&(masked||layers.length||editorRef.current?.imageEdited())){setAsk({message:t('studio.run.metadata.replaceEditor'),run:()=>restoreHistory(value,true)});return false;}
  metadataRead.current++;rememberDraft();draftEpoch.current++;setEditorSnapshot(undefined);
  const intent=value.intent;
  const name=isVideoIntent(intent)?intent.model:intent.checkpoint,matching=allModels.filter(m=>m.name===name);
  setModelIdentity(matching.length===1?identity(matching[0]):'unresolved:'+name);
  // Use the same setters as ordinary authoring: an open project keeps its normal
  // autosave and unsaved-close protection. Native jobs and the queue are untouched.
  setHistoryDraft(value);setHistorySelectionContext(historyInputContext);setHistorySourceSelected(false);
  sourceEpoch.current++;setMedia(null);setMediaSize(null);setLayers([]);setMasked(false);setMusicSource(null);
  setSourceVideo(null);setLastFrame(null);setLastOnlySrc(null);setBrowsed(null);setSelectedJob('');setRefs(value.videoRefs.map(v=>({item:{name:v.name,media:v.type,src:v.name},second:0,strength:v.strength,mediaMode:v.mediaMode??'video',...(v.trimStart!==undefined?{trimStart:v.trimStart}:{}),...(v.trimEnd!==undefined?{trimEnd:v.trimEnd}:{}),...(v.soundtrack?{soundtrack:true as const}:{})})));setRefmods([]);setFramePeople({});setImageRefs([]);
  if(isMusicIntent(intent)){
   audioEnhance.restore(intent.audioEnhance);
   if(isAceMusicFlashIntent(intent)){
    // Flash restores authoring text, length and the score toggle; history.ts keeps the record
    // flagged unsupported, so Run stays blocked until the user edits something.
    setMusicStyle(intent.style);setMusicLyrics(intent.lyrics);
    setFlash({...flash,duration:intent.maxDuration,abc:intent.abc});
    fixedSeed(intent.seed);setCheckpoint(intent.checkpoint);
    setOptions({...value.options,outputNaming:outputNamingTemplate(optionsPref.outputNaming)});
    setPipeline(value.pipeline);return true;
   }
   // Music restores only music state; image/video controls keep their current values.
   setMusicStyle(intent.style);setMusicLyrics(intent.lyrics);setMusicPlanning(intent.planning);
   if(isAceMusicIntent(intent)){setAceProfilePref(JSON.stringify([matching.length===1?matching[0].path:undefined,intent.family]));setMusicAce({...intent.ace});setAceDuration(intent.maxDuration);const aceFamily=matching.length===1?familyOf(matching[0]):family,open:Partial<Record<ComponentSlot,boolean>>={};setTextEncoder(keepAuto(aceFamily,'textEncoders',intent.diffusion?.textEncoder,open));setTextEncoder2(keepAuto(aceFamily,'textEncoders',intent.diffusion?.textEncoder2,open,true));setVae(keepAuto(aceFamily,'vaes',intent.diffusion?.vae,open));openAll(open);}
   else {
    setMusicGeneration({...intent.generation});
    if(intent.diffusion){const yueFamily=matching.length===1?familyOf(matching[0]):family,open:Partial<Record<ComponentSlot,boolean>>={};setTextEncoder(keepAuto(yueFamily,'textEncoders',intent.diffusion.textEncoder,open));setVae(keepAuto(yueFamily,'vaes',intent.diffusion.vae,open));openAll(open);}
   }
   if(intent.mode==='t2m'){setMusicDuration({...musicDuration,t2m:intent.maxDuration});if(!isAceMusicIntent(intent)&&intent.abc)setMusicAbc({...intent.abc});}
   else {setMusicDuration({...musicDuration,cover:intent.maxDuration});setMusicEncoder(intent.audioEncoder);}
   fixedSeed(intent.seed);setCheckpoint(intent.checkpoint);setSteps(intent.steps);setCfg(intent.cfg);setSampler(intent.sampler);setScheduler(intent.scheduler);setOptions({...value.options,outputNaming:outputNamingTemplate(optionsPref.outputNaming)});
   setPipeline(value.pipeline);return true;
  }
  const restoredFace=isFaceRefineBlock(intent.faceRefine)?intent.faceRefine:undefined;
  if(isImageIntent(intent))setImageFaceRefine(!!restoredFace);
  const restoredFaceAuto=isVideoIntent(intent)?!!restoredFace:faceRefine.auto;
  restoreFaces(restoredFace,restoredFaceAuto);
  setPositive(intent.positivePrompt);setNegative(intent.negativePrompt);
  fixedSeed(intent.seed);setCheckpoint(isVideoIntent(intent)?intent.model:intent.checkpoint);
  setSteps(intent.steps);setCfg(intent.cfg);setSampler(intent.sampler);setScheduler(intent.scheduler);
  setLyingSigma(isImageIntent(intent)&&intent.lyingSigma?{...intent.lyingSigma}:{...lyingSigma,factor:0});
 setAnimaLoraRemap(isImageIntent(intent)&&intent.animaLoraRemap===true);
  setMossSkip(isImageIntent(intent)?intent.skipLayers??'':'');
  const historyFamily=matching.length===1?familyOf(matching[0]):family;
  // A source pipeline's canvas follows its (not yet chosen) source, so the size is pinned with aspect Auto as before.
  // An audio-only run was sampled on its own small canvas: the size in Settings stays the user's.
  const ownCanvas=!!value.options.audioOnly&&value.options.audioOnly!=='canvas';
  if(!ownCanvas&&['i2i','i2v','v2v','ref2v'].includes(value.pipeline)){const size=intent.exactSize??intent;setWidth(size.width);setHeight(size.height);setResolution(intent.exactSize?'exact':'fixed');setAspect('auto');}
  else if(!ownCanvas)restoreCanvas(intent.width,intent.height,historyFamily,intent.exactSize);
  setLoras((intent.loras??[]).map(l=>({...l,enabled:true})));setOptions(old=>({...old,...value.options,speed:value.options.speed??old.speed,outputNaming:outputNamingTemplate(optionsPref.outputNaming)}));
  setDialRows(fromDials(isVideoIntent(intent)&&(intent.family==='minimax-h3'||intent.family==='minimax-h3-hyperflow')?intent.dials:undefined));
  if(isImageIntent(intent)){
   const id=intent.family??intent.diffusion?.family;if(id&&id in imageDialFamilies)setImageDials(old=>({...old,[id]:fromDials(intent.dials)}));
   setRegions(fromRegions(intent.regions).rows);
  }
  setPipeline(value.pipeline);const open:Partial<Record<ComponentSlot,boolean>>={};
  setImageRefs(value.references.map(ref=>({item:{name:ref.name,media:'image',src:''},strength:ref.strength})));
  setPost(false);setInputScaling('off');setEdit('resample');
  // Videos and stills carry the same block: the learned latent upscale or Hi-Res Regenerate, never both.
  if(isVideoIntent(intent)){
   setTve(fromVideoPost(intent.videoPost));setDerope(fromDerope(intent.videoPost?.derope));audioEnhance.restore(intent.audioEnhance);
   setStreamDecode(intent.streamDecode===true);
   if(intent.family==='minimax-h3')restoreH3Upscale(intent.latentUpscale);
   if(intent.family==='ltx-2')setLtxLatent(intent.latentUpscale?{...defaultLatent,...intent.latentUpscale,enabled:true}:{...ltxLatent,enabled:false});
  }
  setWildcardEnabled(false);setSourceAudio(false);
  if(isVideoIntent(intent)){
   setTextEncoder(keepAuto(historyFamily,'textEncoders',intent.textEncoder,open));setTextEncoder2('');setVae(keepAuto(historyFamily,'vaes',intent.vae,open));
   // Every field the family reads comes from the intent; other families' video fields keep their values.
   const shared={seconds:intent.frames/intent.frameRate,fps:intent.frameRate};
   if(intent.family==='ltx-2'){const ltx=intent.ltx;setVideo(v=>({...v,...shared,passes:ltx.passes,upscaler:ltx.spatialUpscaler??'',audioVae:keepAuto(historyFamily,'audioVaes',ltx.audioVae,open),textProjection:keepAuto(historyFamily,'textProjections',ltx.textProjection,open)}));setSourceStrength(ltx.sourceStrength??1);setKeepSourceAudio(ltx.keepSourceAudio===true);}
   else if(intent.family==='wan'){const wan=intent.wan;setVideo(v=>({...v,...shared,shiftHigh:wan.shiftHigh,shiftLow:wan.shiftLow,refinerStep:wan.refinerStep}));setSlotModels({low:wan.lowModel});}
   else {const h3=intent.h3;setVideo(v=>({...v,...shared,audioVae:keepAuto(historyFamily,'audioVaes',h3.audioVae,open),shiftVideo:h3.shiftVideo,shiftAudio:h3.shiftAudio}));setH3Scaling(h3.inputScaling??'Fill and crop');}
  }else{
   setTextEncoder(keepAuto(historyFamily,'textEncoders',intent.diffusion?.textEncoder,open));setTextEncoder2(keepAuto(historyFamily,'textEncoders',intent.diffusion?.textEncoder2,open,true));setVae(keepAuto(historyFamily,'vaes',intent.diffusion?.vae,open));
   // A text-to-image intent carries no denoise/mask: those controls keep their values.
   if(intent.denoise!==undefined){setDenoise(intent.denoise);setInpaintDenoise(intent.denoise);}setEdit(intent.inputMask?'inpaint':'resample');if(intent.inputMask)setMaskBlur(intent.maskBlur??0);setInpaintOnlyMasked(false);
   setRefVision(intent.imageReference?.visionModel??'');
   if(intent.wildcard){setWildcard(structuredClone(intent.wildcard));setWildcardEnabled(true);}
   if(intent.h3Edit){const edit=intent.h3Edit;setVideo(v=>({...v,shiftVideo:edit.shiftVideo,shiftAudio:edit.shiftAudio,...(edit.audioVae?{audioVae:keepAuto(historyFamily,'audioVaes',edit.audioVae,open)}:{})}));setH3Ref2Img(intent.h3Edit.ref2img===true||!!intent.h3Edit.refmods?.length);setH3Denoise(intent.denoise??1);restoreH3Upscale(intent.latentUpscale);setImageRefmods(intent.h3Edit.refmods?.map(r=>({name:r.name,strength:r.strength,description:r.description??''}))??[]);}
   if(intent.refine){setPost(true);setPostTiled(!!intent.refine.tiled);setUpscale(intent.refine.width/intent.width);setRefineDenoise(intent.refine.denoise);setUpscaleModel(intent.refine.upscaleModel??'');}
   // A still intent's own RTX stage seeds the shared TVE memory; each field is assigned only when the intent carries it.
   const stillRtx=intent.rtxPost;
   if(stillRtx)setTve({...tve,rtxUpscale:!!stillRtx.upscale,...(stillRtx.upscale?{rtxMode:stillRtx.upscale.mode,rtxQuality:stillRtx.upscale.quality,rtxScale:stillRtx.upscale.scale}:{}),denoise:!!stillRtx.denoise,...(stillRtx.denoise?{denoiseQuality:stillRtx.denoise}:{}),deblur:!!stillRtx.deblur,...(stillRtx.deblur?{deblurQuality:stillRtx.deblur}:{})});
  }
  openAll(open);
  return true;
 };
 const tile=(m:LocalModel,pressed:boolean,onClick:()=>void,extra?:React.ReactNode,reason='',warning='' )=>{const choosing=bulkSelecting&&familyEditable(m);const backendHint=modelsDir&&m.category==='loras'&&!m.path?t('studio.run.backendOnlyLora'):undefined;return <li key={identity(m)} data-family-selected={choosing&&bulkPaths.has(m.path)||undefined}>{choosing&&<input className="studio-family-choice" type="checkbox" aria-label={t('library.selectModel',{name:m.name})} checked={bulkPaths.has(m.path)} onChange={()=>toggleBulkPath(m.path)}/>}<ModelMetadataTarget model={m} actions={m.path&&(m.category==='loras'||modelCategories.includes(m.category))?[{label:t(isFavorite(m.path)?'library.unfavoriteAction':'library.favoriteAction'),onClick:()=>toggleFavorite(m.path)},...(modelCategories.includes(m.category)?[{label:t('recipeProfile.menu'),disabled:!native,onClick:()=>setProfilesOpen({model:m})}]:[])]:[]}><button type="button" aria-label={m.name} aria-description={backendHint} aria-haspopup="menu" aria-keyshortcuts="Shift+F10" aria-pressed={pressed} aria-disabled={!choosing&&!!reason} data-family-mismatch={!!warning||undefined} data-backend-only={!!backendHint||undefined} title={backendHint?[m.name,backendHint].join('\n'):reason?t(reason):warning?t(warning):m.name} onClick={()=>{if(choosing)toggleBulkPath(m.path);else if(!reason)onClick();}}><ModelPreview model={m} fallback={<span className="wb-thumb" aria-hidden="true">◆</span>}/><span className="wb-tile-name">{shortName(m.name)}</span>{familyOf(m)&&<small className="wb-family">{familyOf(m)!.name}</small>}<ModelDeclaredBadge model={m} compact/>{isFavorite(m.path)&&<span className="wb-lora-favorite" aria-label={t('library.favorites')}>★</span>}</button></ModelMetadataTarget>{!choosing&&extra}</li>;};
 const pick=(id:string,value:string,list:readonly string[],set:(v:string)=>void,onFocus?:()=>void)=><label key={id} className="wb-field"><span>{t(id)}</span><select data-pick={id} value={value} onFocus={onFocus} onPointerDown={onFocus} onChange={e=>set(e.target.value)}>{(list.includes(value)?list:[value,...list]).map(v=><option key={v} value={v}>{v}</option>)}</select></label>;
 const componentPick=(id:string,slot:ComponentSlot,value:string,list:readonly string[],set:(value:string)=>void)=><span key={slot} style={{display:'contents'}} data-run-component={slot}><ComponentPicker label={t(id)} value={value} automatic={recommended?.[slot][0]??''} files={list} all={componentOverrides[slot]} onAll={all=>setComponentOverrides({...componentOverrides,[slot]:all})} onChange={set} miss={family&&list.length===0&&!componentOverrides[slot]?componentMiss(models??[],family,slot):undefined}/>{companionChecks.find(c=>c.slot===slot&&c.name===(value||recommended?.[slot][0]||''))&&<ModelAdvice check={companionChecks.find(c=>c.slot===slot&&c.name===(value||recommended?.[slot][0]||''))!.check}/>}</span>;
 function movieStem(index?:number){
  if(!movieFiles)return undefined;
  if(movieFiles.chain)return moviePlan?movieFiles.names?.[index??nextStep(moviePlan.plan)?.index??0]:undefined;
  return !continuityOn&&movieFiles.prompt===positive?movieFiles.names?.[0]:undefined;
 }
 const naming=movieOutput(outputPrefix(outputNamingTemplate(optionsPref.outputNaming),{type:isMusic||audioOnly?'audio':isVideo?'video':'image',seed,model:checkpoint}),isVideo?movieStem():undefined,seed);
 // The plan shows the cover source by its dock name only; the upload handle exists after Run.
 const samControls=()=><Sam3Controls value={sam.value} onChange={sam.setValue} models={sam.files} margin={maskGrow} onMargin={setMaskGrow} unavailable={sam.unavailable} refineUnavailable={sam.targets.length?sam.unavailable:undefined} status={samStatus} busy={serialBlocked||admissionBlocked} onMask={inpaint?()=>void maskWithSam():undefined} maskDisabled={samBusy||!sam.targets.length} onRefine={()=>void refineObjects()} canRefine={!!media&&(masked||!!sam.targets.length)}/>;
 const preview=planVisible&&naming!==null?(isMusic?(aceProfile&&(pipeline!=='t2m'||musicSource)?null:buildMusicIntent(naming,seed,musicSource?.name??'')):isVideo?(videoFamily&&model&&split?buildVideoIntent(videoFamily,naming,optionsPref.output??defaultVideoOutput,(item,force=false)=>(!force&&comfyName(item))||item.path||item.name):null):buildImageIntent(naming,optionsPref.output??defaultVideoOutput)):null;
 const previewDrop=useRef(async(_paths:string[])=>{});
 // The beginner starting-image row accepts image drops like picking one in the media panel.
 const beginnerImageDrop=useRef(async(_paths:string[])=>{});
 previewDrop.current=async(paths:string[])=>{
  if(scanning||working||autoPlan||resolving||planRun.current)return;
  const revision=++metadataRead.current,context=metadataContext.current();
  try{
   const entries=await describeMedia(paths);
   if(!live.current||revision!==metadataRead.current||context!==metadataContext.current())return;
   const item=entries.map(itemFromEntry).find(item=>!!item);
   if(item)void applyFileSettings(item,'all',true);
  }catch{if(live.current&&revision===metadataRead.current&&context===metadataContext.current())setMoreResult(t('studio.run.metadata.failed'));}
 };
 beginnerImageDrop.current=async(paths:string[])=>{
  try{
   const entries=await describeMedia(paths);
   const item=entries.map(itemFromEntry).find(entry=>entry&&entry.media==='image');
   if(item)select(item);
  }catch{setMoreResult(t('studio.run.metadata.failed'));}
 };
 useEffect(()=>{
  if(!native)return;
  let alive=true,unlisten:(()=>void)|undefined;
  void (async()=>getCurrentWebview().onDragDropEvent(e=>{
   if(!alive||e.payload.type!=='drop'||document.querySelector('dialog[open], [aria-modal="true"]'))return;
   const stage=shell.current?.querySelector('.wb-stage');if(!stage||stage.closest('[hidden]'))return;
   const {x,y}=dropCssPoint(e.payload.position);
   const inside=(el:Element)=>{const r=el.getBoundingClientRect();return r.width>0&&r.height>0&&x>=r.left&&x<=r.right&&y>=r.top&&y<=r.bottom;};
   const input=document.querySelector('.beginner-input:not([hidden])') as HTMLElement|null;
   if(input&&inside(input))void beginnerImageDrop.current(e.payload.paths);
   else if(inside(stage))void previewDrop.current(e.payload.paths);
  }))().then(stop=>{if(alive)unlisten=stop;else stop();}).catch(()=>{if(alive)setMoreResult(t('studio.run.metadata.dropFailed'));});
  return()=>{alive=false;unlisten?.();};
 },[native]);
 const planNotices=[t('studio.plan.validation'),...(multiPref.enabled&&multiPassNone&&!beginner?[multiPassNone]:[]),...(!isMusic&&wildcardPacks.pending?[t('wildpacks.resolving')]:[]),...(historyProblems.length?[t('studio.history.blocked',{items:historyProblems.join(' · ')})]:[]),...(backendPending?[t('studio.run.backendPending')]:[]),...(unavailable.length?[t('studio.quick.unavailable',{names:unavailable.join(', ')})]:[]),...(musicNeedsStyle?[t('studio.music.needsStyle')]:[]),...(!checkpoint?[t('studio.run.noModels')]:[]),...(sizeError?[t(sizeError,{multiple:String(grid)})]:[]),...(inpaint&&!masked?[t('studio.run.edit.needsMask')]:[]),...(naming===null?[t('studio.run.opt.outputNaming.invalid')]:[]),...(!choices?[]:[]),...((isVideo&&(post||wildcardEnabled||optionsPref.sigmas?.trim()))||(h3Image&&post)?[t('studio.plan.imageOnly')]:[]),...(h3Image&&imageRefs.length&&outputSize.width*outputSize.height<2_000_000?[t('studio.run.reference.h3Area')]:[]),...(isMusic&&(post||wildcardEnabled||optionsPref.sigmas?.trim()||(!aceProfile&&activeLoras.length))?[t('studio.plan.imageOnly')]:[])];
 const inputNotes=[...(inpaint?[t('studio.plan.mask',{blur:String(maskBlur),grow:String(maskGrow),crop:t(inpaintOnlyMasked?'studio.plan.yes':'studio.plan.no')})]:[]),...(pipeline==='i2i'&&layers.some(l=>l.visible)?[t('studio.plan.layersPending')]:[]),...(isVideo||imageRefs.length||pipeline==='cover'?[t('studio.plan.uploadPending')]:[])];
 const liveProjectDraft:ImageDraft={positivePrompt:positive,negativePrompt:negative,checkpoint:project?checkpointPref:checkpoint,width:project&&!model?width:outputSize.width,height:project&&!model?height:outputSize.height,...(exactSize?{exactSize}:project&&!model&&project.draft.exactSize?{exactSize:project.draft.exactSize}:{}),steps,cfg,sampler,scheduler,seed,denoise,pipeline:pipeline==='i2i'?'i2i':'t2i'};
 // Beginner replaces the technical controls with its own; the open project keeps the Advanced ones and follows only what both modes share.
 const heldProjectDraft=useRef(liveProjectDraft);if(!beginner)heldProjectDraft.current=liveProjectDraft;
 const projectDraft:ImageDraft=beginner?{...heldProjectDraft.current,positivePrompt:positive,checkpoint:liveProjectDraft.checkpoint,pipeline:liveProjectDraft.pipeline,...(beginnerSamplingEdited.current?{steps,cfg}:{}),...(beginnerSizeEdited.current?{width:liveProjectDraft.width,height:liveProjectDraft.height,exactSize:liveProjectDraft.exactSize}:{})}:liveProjectDraft;
 const showProjectInput=(input:ProjectSnapshot['input']|undefined)=>{
  sourceEpoch.current++;setEditorSnapshot(undefined);setLayers([]);setMasked(false);setBrowsed(null);setSelectedJob('');
  setMedia(input?{name:input.id+'.png',path:input.path,src:convertFileSrc(input.path),media:'image'}:null);
  setMediaSize(input?{src:convertFileSrc(input.path),width:input.width,height:input.height}:null);
 };
 const restoreProject=(next:ProjectSnapshot|null,change:ProjectChange)=>{
  // An imported picture is only a new source; LoRAs, post-processing and references stay as they are.
  if(change==='import'){if(historyDraft)setHistorySourceSelected(true);onProject(next);showProjectInput(next?.input);return;}
  if(change==='open')holdReferences();else if(change==='close')returnReferences();
  rememberDraft();outgoingDraft.current=null;explicitScopeRestore.current=true;draftEpoch.current++;setModelIdentity('');setEditorSnapshot(undefined);
  setHistoryDraft(null);
  const exact=next?.draft.exactSize;
  const d=next?.draft??{positivePrompt:readPref('studio.run.positive','',isString),negativePrompt:readPref('studio.run.negative','',isString),checkpoint:readPref('studio.run.checkpoint','',isString),width:readPref('studio.run.width',1024,isNumber),height:readPref('studio.run.height',1024,isNumber),steps:readPref('studio.run.steps',20,isNumber),cfg:readPref('studio.run.cfg',5,isNumber),sampler:readPref('studio.run.sampler','euler',isString),scheduler:readPref('studio.run.scheduler','normal',isString),seed:readPref('studio.run.seed',0,isSeed),denoise:readPref('studio.run.denoise',0.6,isNumber),pipeline:readPref('studio.run.pipeline','t2i',oneOf(...pipelines))};
  setLyingSigma({...defaultLyingSigma});
  onProject(next);setPositive(d.positivePrompt);setNegative(d.negativePrompt);setCheckpoint(d.checkpoint);setWidth((exact??d).width);setHeight((exact??d).height);setSteps(d.steps);setCfg(d.cfg);setSampler(d.sampler);setScheduler(d.scheduler);setSeed(d.seed);setDenoise(d.denoise);setPipeline(d.pipeline);
  setSeedMode(next?'fixed':readPref('studio.run.seedMode','random',oneOf('random','fixed')));
  setResolution(exact?'exact':next?'fixed':readPref('studio.run.resolution','fixed',oneOf('fixed','model','custom','exact',...namedResolutions)));
  // A project's fixed canvas shows its own aspect; `auto` would read as 1:1 outside the media pipelines.
  if(next&&!['i2i','i2v','v2v','ref2v'].includes(d.pipeline))restoreAspect((exact??d).width,(exact??d).height);else setAspect(next?'auto':readPref('studio.run.aspect','auto',oneOf(...aspects)));
  // This first project schema stores baseline image controls, not optional processing/editor state.
  setLoras(next?[]:readPref('studio.run.loras',[],isLoras));setPost(next?false:readPref('studio.run.post',false,isBoolean));setOptions(next?defaultOptions:readPref('studio.run.options',defaultOptions,isOptionsPref));
  setTextEncoder(next?'':readPref('studio.run.textEncoder','',isString));setVae(next?'':readPref('studio.run.vae','',isString));
  setComponentOverrides(next?defaultComponentOverrides:readPref('studio.run.componentOverrides',defaultComponentOverrides,isComponentOverrides));setVideo(next?defaultVideo:readPref('studio.run.video',defaultVideo,isVideoPref));
  setWildcardEnabled(next?false:readPref('studio.run.wildcardEnabled',false,isBoolean));setEdit(next?'resample':readPref('studio.run.edit','resample',oneOf(...editModes)));setInputScaling(next?'off':readPref('studio.run.inputScaling','off',oneOf(...scalingModes)));
  setRecentSeeds(readPref('studio.run.recentSeeds',[],isSeeds));
  showProjectInput(next?.input);
 };
 // Beginner has no component pickers: missing ACE split files become a download card, not a dependency warning.
 // An ACE all-in-one in unet/diffusion_models only needs moving: never offer downloads of what the file already holds.
 const misplacedAio=isMusic&&!!model?.misplacedAllInOne;
 const misplacedAioNote=misplacedAio?t('studio.music.aceMisplaced',{name:model!.name,folder:`${modelsDir??'models'}/checkpoints`}):'';
 const aceMissing=beginner&&aceSplit&&family&&!misplacedAio?[
  ...(family.clip?.encoders??[]).filter(e=>!componentFilesNamed(models??[],[e]).length).map(e=>({file:`${e}.safetensors`,target:'text_encoders' as const})),
  ...(split?.vaes.length?[]:(family.vaes??[]).slice(0,1).map(v=>({file:`${v}.safetensors`,target:'vae' as const}))),
 ]:[];
 const stageWarnings=[...new Set([
  ...(historyDraft?.source&&!media?[t('studio.history.missingInput',{name:historyDraft.source.name})]:[]),
  ...(historyProblems.length?[t('studio.history.blocked',{items:historyProblems.join(' · ')})]:[]),
  ...(checkpointPref&&models&&!model?[savedModel?t('studio.quick.unavailable',{names:checkpointPref}):t('studio.run.fileGone',{name:checkpointPref}),...allModels.filter(m=>m.name===checkpointPref).map(m=>blocked(m,pipeline)).filter(Boolean).map(reason=>t(reason))]:[]),
  ...(misplacedAio?[misplacedAioNote]:[]),
  ...(unavailable.length&&!aceMissing.length&&!(beginner&&misplacedAio)?[t('studio.quick.unavailable',{names:unavailable.join(', ')})]:[]),
  ...(error?[backendErrorText(error,t)]:[]),...(shown?.error?[backendErrorText(shown.error,t)]:[]),
 ])];
 // One Steps/CFG control set for Advanced and Beginner: same state, limits and fixed-schedule rule.
 const editSteps=(n:number)=>{if(beginner)beginnerSamplingEdited.current=true;setSteps(n);},editCfg=(n:number)=>{if(beginner)beginnerSamplingEdited.current=true;setCfg(n);};
 const samplerField=family?.fixedSampler?<label className="wb-field"><span>{t('studio.recipe.sampler')}</span><select value={family.fixedSampler} disabled title={family.defaultsNote}><option value={family.fixedSampler}>{family.fixedSampler}</option></select></label>:pick('studio.recipe.sampler',sampler,choices?.samplers??[],setSampler,loadChoices);
 const stepsField=family?.stepChoices?<label className="wb-field"><span>{t('studio.run.steps')}</span><select data-num="steps" value={steps} onChange={e=>editSteps(Number(e.target.value))}>{family.stepChoices.map(n=><option key={n} value={n}>{n}</option>)}</select></label>:num('steps',sigmas?sigmas.length-1:steps,editSteps,1,150,1,sigmas&&t('studio.run.customSchedule.hint'),true);
 const cfgField=num('cfg',cfg,editCfg,0,30,0.5,undefined,true);
 const samplingFields=<>{stepsField}{cfgField}</>;
 const speedRun=speedPlan({family:family?.id,speed:options?.speed,steps,sampler,scheduler,shiftVideo:video.shiftVideo,width:outputSize.width,height:outputSize.height,frames,compile:!!options?.compile,cache:!!options?.cache,multiPass:multiPassOn,dials:activeDials(dials).length>0,continuity:continuityOn});
 // A backend without the nodes: the choice stays, the line says what is missing.
 const speedNow=speedOf(optionsPref.speed,family?.id);
 const speedNote=!speedNow?'':choices&&!choices.nodes.includes(speedNodes.sparse)?t('studio.speed.noNode'):speedNow==='overdrive'&&choices&&!choices.nodes.includes(speedNodes.grow)?t('studio.speed.noGrow'):speedText(speedRun,t);
 const speedField=speedKnown?<label className={beginner?'beginner-control-label':'wb-field wb-wide'}><span>{t('studio.run.opt.speed')}</span><select data-speed value={speedNow} title={t('studio.speed.help')} onChange={e=>setOptions({...optionsPref,speed:isSpeed(e.target.value)?e.target.value:''})}><option value="">{t('studio.speed.off')}</option>{speeds.map(s=><option key={s} value={s}>{t(`studio.speed.${s}`)}</option>)}</select>{speedNote&&<small data-speed-note>{speedNote}</small>}</label>:null;
 const schedulerField=sigmas?<label className="wb-field"><span>{t('studio.recipe.scheduler')}</span><select value="custom" disabled title={t('studio.run.customSchedule.hint')}><option value="custom">{t('studio.run.customSchedule')}</option></select></label>
       :pick('studio.recipe.scheduler',scheduler,choices?.schedulers??[],setScheduler,loadChoices);
 const pair=(left:ReactNode,right:ReactNode)=><div className="wb-controls wb-wide">{left}{right}</div>;
 const playingPreview=temporalPreview&&!viewer&&!continuityOpen&&!showDials&&!regionsOpen&&!referencesOpen&&!visionDownload&&!latentDownload&&!stopChoice?temporalPreview:undefined;
 // Only more queued work (jobs, preparations, a Run all sequence) needs the choice; a single run just stops.
 const stopQueue=jobs.filter(j=>j.state==='queued'||j.state==='running'||(j.state==='unknown'&&!stopped.current.has(j.id))).length+preparing+(busy?1:0)+(autoPlan?1:0);
 const stopCurrent=jobs.find(j=>j.id===stopChoice?.jobId);
 const stopCurrentReason=!stopCurrent?'studio.run.stop.noCurrent':!stopAvailable?'studio.run.stop.unsupported':stopCurrent.state==='unknown'?'studio.run.stop.unknown':!stoppable(stopCurrent)?'studio.run.stop.inactive':'';
 const runControls=(<div className="wb-run-actions">
     <button ref={runButton} type="button" className="aio-confirm-button wb-run" data-run disabled={(beginner&&!family?.defaults&&!(model&&beginnerTarget(model)))||!native||scanning||admissionBlocked||samBusy||nativeRefining||autoPlan||resolving||!!planRun.current||!!sizeError||(inpaint&&!masked)||!checkpoint||backendPending||(!isMusic&&wildcardPacks.pending)||unavailable.length>0||musicNeedsStyle||historyProblems.length>0} title={beginner&&!family?.defaults&&!(model&&beginnerTarget(model))?t('beginner.unknownFamily'):!native?t('studio.backendHelp'):backendPending?t('studio.run.backendPending'):historyProblems.length?t('studio.history.blocked',{items:historyProblems.join(' · ')}):busy||current?undefined:!isMusic&&wildcardPacks.pending?t('wildpacks.resolving'):sizeError?t(sizeError,{multiple:String(grid)}):inpaint&&!masked?t('studio.run.edit.needsMask'):!checkpoint?t(why(pipeline)||'studio.run.noModels'):unavailable.length?t('studio.quick.unavailable',{names:unavailable.join(', ')}):musicNeedsStyle?t('studio.music.needsStyle'):undefined} onClick={()=>void run()}>{t('studio.run.run')}</button>{(working||current||nativeRefining||autoPlan||resolving||preparing>0||frontendAdmitting||stopping||(!recovered&&!!error))&&<button type="button" ref={stopTrigger} className="wb-run-stop" data-run-stop aria-haspopup={stopQueue>1?'menu':undefined} aria-expanded={stopQueue>1||stopChoice?!!stopChoice:undefined} disabled={stopping} aria-label={t('studio.run.stop.label')} title={t(stopQueue>1?'studio.run.stop.hint':'studio.run.stop.current')} onClick={()=>{if(stopQueue<=1){void stop();return;}setStopChoice(stopChoice?null:{jobId:(jobs.find(j=>j.state==='running')??current)?.id??''});}}>{t(stopping?'studio.run.stop.stopping':'studio.run.stop.label')}</button>}{stopChoice&&<div ref={stopMenu} role="menu" data-run-stop-choice className="media-menu wb-stop-menu" aria-label={t('studio.run.stop.choose')}>
    <button type="button" role="menuitem" data-run-stop-current disabled={!!stopCurrentReason||stopping} title={stopCurrentReason?t(stopCurrentReason):undefined} aria-describedby={stopCurrentReason?'studio-stop-current-reason':undefined} onClick={()=>{if(stopCurrent&&!stopCurrentReason){setStopChoice(null);void stopJob(stopCurrent);}}}>{t('studio.run.stop.current')}</button>{stopCurrentReason&&<small id="studio-stop-current-reason">{t(stopCurrentReason)}</small>}
    <button type="button" role="menuitem" data-run-stop-all disabled={stopping} onClick={()=>{setStopChoice(null);void stop();}}>{t('studio.run.stop.all')}</button>
   </div>}<span id="project-actions-slot" hidden={beginner}/></div>);
 // How many settings in a dock tab are switched on / differ from default; nothing when all defaults.
 const wildcardChanges=activeWildcards(wildcardEnabled,wildcard),optionChanges=changedOptions(optionsPref);
 const postByCategory=postCategoryFunctions({
  video:isVideo,
  audio:isMusic||(isVideo&&videoFamily!=='wan'),
  latent:latentEnabled,
  streamDecode:streamRequested,
  tve,
  rtxNode:rtxHardware(choices)&&(!choices||choices.nodes.includes('DaSiWa_RTX_UpscalerRefiner')),
  refine:post,
  imageUpscaleModel:upscaleModelPref,
  sam:sam.enabled,
  audioMode:audioEnhance.mode,
  music:isMusic,
  h3Video:isH3Video(videoFamily),
  h3Image,
  moss,
  latentSpikeGuard:videoFamily==='minimax-h3'&&latentEnabled&&!!(latentPref.advanced?.spikeGuard),
  regenerate:regenerateEnabled,
  regenerateTiling:regenerateEnabled&&regeneratePref.spatialTiling,
  samVideoCuts:sam.video.cuts,
  faceRefine:faceRefineAutoEnabled&&!faceRefineAutoUnavailable,
  faceRefinePrimaryOnly:faceRefineAutoEnabled&&!faceRefineAutoUnavailable&&!!faceRefine.primaryOnly,
  refineTiled:post&&postTiled&&!family?.temporalLatent&&!!choices?.nodes?.includes('DaSiWaTiledDiffusion'),
  derope:videoFamily==='minimax-h3'&&derope.enabled,
  deropeKeepBackground:videoFamily==='minimax-h3'&&derope.enabled&&deropePref.keepBackground,
  deropeDistilled:videoFamily==='minimax-h3'&&derope.enabled&&deropePref.mode==='full'&&deropePref.distilled,
  keepDraft:videoFamily==='minimax-h3'&&keepDraft,
 });
 const postChanges=postCategoryOrder.flatMap(id=>postByCategory[id]);
 const tveTitles:Record<TveCategoryId,string>={'tve-rtx':'studio.run.post.card.tveRtx','tve-loop':'studio.tve.post.loop','tve-relay':'studio.tve.post.relayVsr','tve-frame':'studio.tve.post.frameGen'};
 const tveSections:Record<TveCategoryId,TveSection>={'tve-rtx':'rtx','tve-loop':'loop','tve-relay':'relayVsr','tve-frame':'frameGen'};
 const postCategories=postCategoryOrder.map(id=>{
  const count=postByCategory[id].length;
  const active=count>0;
  const available=id==='audio'?isMusic||isVideo:id==='latent'?latent:id==='stream'?streamVideoFamily:id==='face-analysis'?(h3Image||isVideo&&isH3Video(videoFamily)):id==='sam'?!isVideo&&!isMusic:(id==='refine'||id==='model'&&!isVideo)?!isVideo&&!isMusic&&!h3Image:id==='derope'||id==='drafts'?isVideo&&videoFamily==='minimax-h3':id==='regenerate'?regenerateAvailable:id==='tve-rtx'?!isMusic&&(rtxHardware(choices)||active):isVideo;
  const reason=id==='audio'?(!isMusic&&!isVideo?t('studio.run.post.reason.audioVideoOnly'):isVideo&&videoFamily==='wan'&&audioEnhance.mode!=='off'?t('studio.run.post.reason.audioManualOnly'):'')
   :id==='latent'?(h3MaskedEdit?t('studio.run.post.reason.latentMasked'):!latent?t('studio.run.post.reason.latentOnly'):latentProblems[0]??'')
   :id==='stream'?(!isVideo?t('studio.run.post.reason.videoOnly'):'')
   :id==='face-analysis'?(!(h3Image||isVideo&&isH3Video(videoFamily))?t('studio.faceRefine.h3Only'):faceRefineAutoEnabled&&faceRefineAutoUnavailable?faceRefineAutoUnavailable:'')
   :id==='sam'?(isVideo||isMusic?t('studio.run.post.reason.imageOnly'):sam.enabled&&sam.unavailable?sam.unavailable:'')
   :(id==='refine'||id==='model'&&!isVideo)?(isVideo||isMusic?t('studio.run.post.reason.imageOnly'):h3Image?t('studio.run.h3EditHint'):'')
   :id==='derope'?(!(isVideo&&videoFamily==='minimax-h3')?t('studio.run.post.reason.h3VideoOnly'):'')
   :id==='drafts'?(!(isVideo&&videoFamily==='minimax-h3')?t('studio.run.post.reason.h3VideoOnly'):keepDraft?draftProblem:'')
   :id==='regenerate'?(!regenerateAvailable?t(h3MaskedEdit?'studio.run.post.reason.regenerateMasked':'studio.run.post.reason.h3VideoOnly'):regenerateProblems[0]??'')
   :id==='tve-rtx'&&isMusic?t('studio.run.post.reason.videoOnly') /* D15: the panel's own fallback for a TVE stage on music already says this; the card must not stay silent */
   :id==='tve-rtx'&&!rtxHardware(choices)?t('studio.tve.post.rtxHardware')
   :!isVideo&&id!=='tve-rtx'?t('studio.run.post.reason.videoOnly'):'';
  const title=t(id==='audio'?'studio.audioEnhance.title':id==='latent'?'studio.run.post.group.latent':id==='stream'?'studio.run.post.group.stream':id==='face-analysis'?'studio.samVideo.title':id==='sam'?'studio.sam.title':id==='refine'?'studio.run.post.group.refine':id==='model'?'studio.run.post.model':id==='derope'?'studio.run.derope.title':id==='drafts'?'studio.drafts.title':id==='regenerate'?'studio.run.regenerate.title':tveTitles[id as TveCategoryId]);
  return {id,title,count,active,available,reason};
 });
 const activePostCategory=openPostCategory?postCategories.find(c=>c.id===openPostCategory):undefined;
 useEffect(()=>{if(activePostCategory&&!activePostCategory.available)closePostCategory(false);},[activePostCategory?.id,activePostCategory?.available,closePostCategory]);
 useEffect(()=>{
  if(!openPostCategory||dockTab!=='post'||planVisible||beginner||dockHidden)return;
  const onKey=(e:KeyboardEvent)=>{
   const overlayEl=postOverlayRef.current;
   if(!overlayEl||!overlayEl.isConnected||overlayEl.closest('[hidden], [data-collapsed]'))return;
   if(Array.from(document.querySelectorAll<HTMLElement>('dialog[open], #global-search-panel, .wb-viewer, .wb-prompt-overlay, [data-run-stop-choice], .media-menu')).some(el=>!el.closest('[hidden]')))return;
   if(e.key==='Escape'&&!e.defaultPrevented){
    e.preventDefault();
    closePostCategory(true);
   }
  };
  document.addEventListener('keydown',onKey);
  return()=>document.removeEventListener('keydown',onKey);
 },[openPostCategory,dockTab,planVisible,beginner,dockHidden,closePostCategory]);
 // What each badge counts, by name: the badge's tooltip and the open panel's summary line.
 const dockItems:Partial<Record<typeof dockTab,{count:number;names:string[];reset:()=>void}>>={
  loras:{count:loras.length,names:loras.map(l=>l.name.replace(/^.*[\\/]/,'').replace(/\.(safetensors|gguf|ckpt|pt)$/i,'')),reset:()=>{rememberLoraStrengths(loras);setLoras([]);}},
  wildcards:{count:wildcardChanges.length,names:wildcardChanges.map(k=>t(wildcardLabelKeys[k])),reset:()=>{const {style,token_budget,auto_reroll,variables_json}=defaultWildcard;setWildcardEnabled(false);setWildcard({...wildcard,style,token_budget,auto_reroll,variables_json});}},
  post:{count:postChanges.length,names:postCategories.filter(c=>c.active).map(c=>c.count>1?`${c.title} (${c.count})`:c.title),reset:()=>{
   // Switches the counted stages off and keeps what was tuned inside them.
   const on=postByCategory,counted=(id:PostCategoryId)=>on[id].length>0;
   if(counted('audio'))audioEnhance.setMode('off');
   if(counted('latent'))setLatentPref({...latentPref,enabled:false});
   // A remembered regenerate switch would take over the moment latent upscale is off.
   if(counted('latent')||counted('regenerate'))setRegenerate({...regeneratePref,enabled:false});
   if(counted('stream'))setStreamDecode(false);
   if(counted('face-analysis')){if(h3Image)setImageFaceRefine(false);else setFaceRefine({...faceRefine,auto:false});}
   if(counted('sam'))sam.setValue({...sam.value,enabled:false});
   if(counted('refine'))setPost(false);
   if(counted('derope'))setDerope({...deropePref,enabled:false});
   if(counted('drafts'))setKeepDraft(false);
   if(counted('model')||postCategoryOrder.some(id=>isTveCategory(id)&&counted(id)))setTve({...tve,...(counted('model')&&isVideo?{upscaleModel:''}:{}),...(counted('tve-rtx')?{denoise:false,deblur:false,rtxUpscale:false}:{}),...(counted('tve-loop')?{loop:false}:{}),...(counted('tve-relay')?{relayVsr:false}:{}),...(counted('tve-frame')?{frameGen:false}:{})});
  }},
  options:{count:optionChanges.length,names:optionChanges.map(k=>t(optionLabelKey(k))),reset:()=>setOptions(structuredClone(defaultOptions))},
 };
 const changedText=(count:number,names:string[])=>t('studio.run.dock.changed',{count:String(count),names:names.join(', ')});
 // aria-hidden keeps each tab's accessible name stable; the count stays visible and in the tooltip.
 const dockBadge=(n:number,names:string[])=>n>0&&<small className="wb-dock-badge" aria-hidden="true" title={changedText(n,names)}>{n}</small>;
 const dialsAction=dialsHere&&<button ref={dialsButton} type="button" className="wb-dock-action wb-wide" data-open-dials aria-haspopup="dialog" aria-expanded={showDials} onClick={()=>{setDialsOpen(true);if(native&&endpoint.trim())void refreshChoices(false);}}>{t('studio.run.dock.dials')}{dockBadge(activeDials(dials).length,activeDials(dials).map(r=>r.dial))}</button>;
 const openItems=dockItems[dockTab];
 useEffect(()=>{
  const apply=()=>{if(!models||!modelsDir||scanning)return;const adds=takeStudioLoras(modelsDir);if(!adds.length)return;
   setModels(old=>{if(!old)return old;const missing=adds.filter(m=>!old.some(existing=>existing.path===m.path||existing.name===m.name));return missing.length?[...old,...missing]:old;});
   setLoras(old=>{const missing=adds.filter(m=>!old.some(l=>l.name===m.name));const enabled=old.map(l=>l.enabled!==true&&adds.some(m=>m.name===l.name)?{...l,enabled:true}:l);return missing.length?[...enabled,...missing.map(m=>({name:m.name,strength:rememberedStrength(m.name),enabled:true}))]:enabled.some((l,i)=>l!==old[i])?enabled:old;});
  };
  apply();window.addEventListener(STUDIO_LORA_ADD,apply);return()=>window.removeEventListener(STUDIO_LORA_ADD,apply);
 },[models,modelsDir,scanning,setLoras]);
 const dockNavigation=<div className="wb-dock-tabs" role="tablist" aria-label={t('studio.run.dock')}>{dockTabs.filter(id=>!beginner||id==='media').map(id=><button key={id} role="tab" type="button" data-dock-tab={id} aria-selected={dockTab===id} onClick={e=>{if(!e.currentTarget.dataset.revealOpen)focusDockTab.current=true;setDockTab(id);if(id==='options'||id==='post')loadChoices();}}>{t(id==='wildcards'?'wildcards.title':id==='presets'?'presets.title':`studio.run.dock.${id}`)}{dockBadge(dockItems[id]?.count??0,dockItems[id]?.names??[])}</button>)}</div>;
 /** Image prompt references: count/limit chip and numbered thumbnails; shown under the prompt and in the References overlay. */
 const insertTag=(tag:string)=>setPositive(positive.trim()?`${positive.trimEnd()} ${tag}`:tag);
 const pipelineOptions=(['image','video','music'] as const).map(id=>{const reason=id==='image'?(why('t2i')&&why('i2i')):id==='video'?(videoPipelines.every(p=>why(p as Pipeline))?'studio.run.pipe.noRecipe':''):(why('t2m')&&why('cover'));return <option key={id} value={id} disabled={!!reason} title={reason?t(reason):undefined}>{t(`studio.run.pipe.${id}`)}</option>;});
 const musicSourceFields=<>{isMusic&&<p className="wb-active" data-music-mode>{t(`studio.run.pipe.${pipeline}`)}</p>}
    {isMusic&&<p className="wb-active" data-music-source><span>{t('studio.music.source')}</span><strong title={musicSource?.path}>{musicSource?.name??''}</strong>{(musicSource||pipeline==='cover')&&<button type="button" className="wb-dock-action" data-music-source-remove aria-label={t('studio.music.removeSource')} title={t('studio.music.removeSource')} onClick={()=>changeMusicSource(null)}>✕</button>}</p>}</>;
 const musicSettings=flashFamily?<AceMusicFlashSettings value={flash} onChange={setFlash} beginner={beginner}/>:aceProfile?<AceMusicSettings family={family!.id} version={aceProfile.version} value={musicAce} onChange={editMusic(5,setMusicAce)} duration={aceDuration} onDuration={editMusic(6,setAceDuration)} beginner={beginner}/>:isMusic?<MusicSettings pipeline={pipeline as 't2m'|'cover'} planning={musicPlanning} onPlanning={editMusic(0,p=>{setMusicPlanning(p);if(p==='off'&&musicGeneration.cfgScale===1)editMusic(4,setMusicGeneration)({...musicGeneration,cfgScale:1.01});})} maxDuration={pipeline==='cover'?musicDuration.cover:musicDuration.t2m} onMaxDuration={editMusic(1,n=>setMusicDuration({...musicDuration,[pipeline==='cover'?'cover':'t2m']:n}))} encoder={musicEncoder} encoders={musicEncoders} onEncoder={editMusic(2,setMusicEncoder)} onReadChoices={loadChoices} abc={musicAbc} onAbc={editMusic(3,setMusicAbc)} generation={musicGeneration} onGeneration={editMusic(4,setMusicGeneration)} beginner={beginner}/>:null;
 const imageRefBar=()=><>
  {imageRefs.length>0&&<p className="wb-active wb-wide" data-reference-chip><span>{t('studio.run.reference.max',{count:imageRefs.length,max:refMax})}{!referenceMethod&&<> · {t('studio.run.reference.inactive')}</>}{referenceMethod==='minimax-h3'&&<> · {t('studio.run.reference.h3Tags')}</>}</span>{revisionOk&&<>{pick('studio.run.reference.vision',refVision,choices?.visionModels??[],setRefVision,loadChoices)}{!(choices?.visionModels?.length??0)&&<span>{t('studio.run.reference.needs')}</span>}</>}</p>}
  {(imageRefs.length>0||(h3Refs&&!!media))&&<div className="wb-reference-strip wb-wide">
      {h3Refs&&<div className="wb-reference-card" data-reference-source role="group" aria-label={t('studio.run.reference.sourceCard')} onDragOver={e=>{if(e.dataTransfer.types.includes(referenceDrag)||e.dataTransfer.types.includes(MEDIA_DRAG)||e.dataTransfer.types.includes('Files')){e.preventDefault();e.stopPropagation();e.dataTransfer.dropEffect='copy';}}} onDrop={e=>{const ref=e.dataTransfer.types.includes(referenceDrag)?draggedReference.current?.item:null;const item=ref??promptImage(e.dataTransfer);if(item&&(ref||validReference(item))){e.preventDefault();e.stopPropagation();draggedReference.current=null;useAsSource(item);}}}>
       <div className="wb-reference-thumb">{media?<img src={media.src} alt={media.name} title={media.name} draggable={false}/>:<span role="status">{t('studio.run.reference.sourceEmpty')}</span>}<span className="wb-reference-position" title={t('studio.run.reference.sourceCard')}>{1}</span>{media&&<button type="button" className="wb-reference-remove" data-reference-source-remove aria-label={t('studio.run.reference.sourceRemove')} title={t('studio.run.reference.sourceRemove')} onClick={clearH3Source}>✕</button>}</div>
       <small>{t('studio.run.reference.sourceCard')}</small>
      </div>}
      {imageRefs.map((r,i)=><div key={`${i}:${r.item.path}`} className="wb-reference-card" data-reference-controls data-history-reference-unresolved={historyDraft&&!r.item.path?true:undefined} data-reference-position={i+1} role="group" aria-label={t('studio.run.reference.position',{position:i+1})} draggable onDragStart={e=>{e.stopPropagation();e.dataTransfer.clearData();e.dataTransfer.setData(referenceDrag,String(i));e.dataTransfer.effectAllowed='move';draggedReference.current=r;}} onDragEnd={()=>{draggedReference.current=null;}} onDragOver={e=>{if(e.dataTransfer.types.includes(referenceDrag)&&draggedReference.current){e.preventDefault();e.stopPropagation();e.dataTransfer.dropEffect='move';}else if(historyDraft&&(e.dataTransfer.types.includes(MEDIA_DRAG)||e.dataTransfer.types.includes('Files'))){e.preventDefault();e.stopPropagation();e.dataTransfer.dropEffect=historyReferenceCompatible&&(e.dataTransfer.types.includes(MEDIA_IMAGE_DRAG)||validReference(promptImage(e.dataTransfer)))?'copy':'none';}}} onDrop={e=>{if(e.dataTransfer.types.includes(referenceDrag)){e.preventDefault();e.stopPropagation();moveReference(imageRefs.indexOf(draggedReference.current!),i);draggedReference.current=null;}else if(historyDraft&&(e.dataTransfer.types.includes(MEDIA_DRAG)||e.dataTransfer.types.includes('Files'))){e.preventDefault();e.stopPropagation();replaceHistoryReference(i,promptImage(e.dataTransfer));}}}>
       <div className="wb-reference-thumb">{r.item.src?<img src={r.item.src} alt={r.item.name} title={r.item.name} draggable={false}/>:<span role="status" title={r.item.name}>{t('studio.history.missingInput',{name:r.item.name})}</span>}<span className="wb-reference-position" title={t('studio.run.reference.position',{position:i+1})}>{refTag(i)}</span><button type="button" className="wb-reference-remove" data-reference-remove aria-label={`${t('studio.run.reference.remove')} · ${i+1}`} title={t('studio.run.reference.remove')} onClick={()=>setImageRefs(v=>v.filter((_,j)=>j!==i))}>✕</button></div>
       {historyDraft&&!r.item.path&&<><small>{t('studio.history.referenceReselect')}</small><button type="button" data-history-reference-select={i} disabled={!historyReferenceCompatible||!validReference(browsed??media)} onClick={()=>replaceHistoryReference(i,browsed??media)}>{t('studio.history.referenceUseSelected',{position:i+1})}</button></>}
       {isImagePipe(pipeline)&&!beginner&&<button type="button" className="wb-dock-action" data-reference-make-source onClick={()=>useAsSource(r.item,i)}>{t('studio.run.reference.useSource')}</button>}
       {h3Refs&&<button type="button" className="wb-dock-action" data-reference-insert onClick={()=>insertTag(`<Picture ${refTag(i)}>`)} aria-label={t('studio.run.video.insertLabel',{label:`<Picture ${refTag(i)}>`})} title={t('studio.run.video.insertLabel',{label:`<Picture ${refTag(i)}>`})}>{t('studio.run.video.insert')}</button>}
       {revisionOk&&num('reference.strength',r.strength,n=>setImageRefs(v=>v.map((e,j)=>j===i?{...e,strength:clamp(n,0,1)}:e)),0,1,0.05,undefined,true)}
      </div>)}
     </div>}
 </>;
 return <>
 <div className="studio-project-bar-host" hidden={beginner}><ProjectBar draft={projectDraft} applied={project} busy={busy||!!current||nativeRefining||autoPlan||resolving} onRestore={restoreProject}/></div>
 {planVisible&&<RunPlan intent={preview} pipeline={pipeline} notices={planNotices} outputRoot={outputDir} inputNotes={inputNotes}/>}
 {beginnerModelsOpened.current&&<div className="beginner-workspace" hidden={!beginner||beginnerPage!=='models'}><BeginnerModels models={allModels} library={models??[]} root={root} modelsDir={modelsDir} loading={scanning} onRefresh={()=>void load()} onUse={beginnerUse} reason={m=>beginnerTarget(m)?'':!familyOf(m)?.defaults&&m.family!=='yue2'&&!aceMusicProfile(m.family)?t('beginner.unknownFamily'):t(modeBlocked(m,pipeline)||'studio.run.pipe.noRecipe')}/></div>}
 {beginnerCollectionOpened.current&&<section className="beginner-collection" hidden={!beginner||beginnerPage!=='collection'} aria-label={t('beginner.collection')}>
  <div className="beginner-page-heading"><div><p className="eyebrow">{"DEAS · "}{t('beginner.collection')}</p><h1>{t('beginner.collectionTitle')}</h1><p>{t('beginner.collectionHint')}</p></div></div>
  {browsed&&<><div className="beginner-collection-preview">{browsed.media==='image'?<img src={browsed.src} alt={browsed.name}/>:browsed.media==='video'?(browsed.path?<NativeVideo source={{path:browsed.path}} label={browsed.name} active onSize={readMediaSize}/>:<video src={browsed.src} controls/>):<audio src={browsed.src} controls/>}<button type="button" onClick={()=>setBrowsed(null)}>{t('beginner.close')} ×</button></div><div className="beginner-collection-actions">{inputActions(browsed).map(action=><button type="button" key={action.label} disabled={!!action.blocked} title={action.blocked} onClick={action.onClick}>{action.label}</button>)}<StarMediaButton item={browsed}/></div></>}
  <MediaPanel selected={browsed} onSelect={setBrowsed} actions={mediaActions} marks={marks} roots={roots} outputRevision={outputRevision} controls={{query,onQuery:setQuery,sort,onSort:setSort,view:dockView,onView:setDockView,type:dockType,onType:setDockType}}/>
 </section>}
 <div className={`workbench-host${beginner?' beginner-mode':''}`} hidden={planVisible||(beginner&&beginnerPage!=='generate')}>

 <div className="workbench" data-workbench ref={shell} onLoadedDataCapture={fault.onLoadedDataCapture}>
 {historyDraft&&<div className="wb-history-draft" role="status" data-history-draft>{t('studio.history.draft')}{(historyDraft.source||historyDraft.references.length>0||historyDraft.lastFrame)&&<p>{t('studio.history.inputReselect')}</p>}{historyProblems.length>0&&<><p>{t('studio.history.blocked',{items:historyProblems.join(' · ')})}</p><button type="button" className="wb-dock-action" data-history-new-draft onClick={()=>setHistoryDraft(null)}>{t('studio.history.newDraft')}</button></>}</div>}
  <div className="wb-body">
   <aside id="studio-settings" className="wb-side" hidden={settingsHidden} style={{flexBasis:sideSize}}>
    {beginner?<section className="beginner-composer" aria-label={t('beginner.composer')}>
  <label className="beginner-control-label" htmlFor="beginner-mode">{t('beginner.creationMode')}</label>
  <div className="beginner-mode-picker"><select id="beginner-mode" aria-label={t('beginner.creationMode')} value={isImagePipe(pipeline)?'image':isVideo?'video':'music'} onChange={e=>pickPipeline(e.target.value==='image'?'t2i':e.target.value==='video'?'t2v':'t2m')}>{pipelineOptions}</select></div>
  {isVideo&&<p className="wb-active" data-video-mode>{t('studio.run.video.roles.mode',{mode:videoModeName})}</p>}
  {isImagePipe(pipeline)&&<p className="wb-active" data-image-mode>{t(`studio.run.pipe.${pipeline}`)}</p>}
  {beginner&&activeDials(dials).length>0&&<div className="beginner-input" data-beginner-scene-dials><p>{`${t('studio.run.dock.dials')}: ${activeDials(dials).map(r=>dialLabel(r.dial)).join(', ')}`}</p><button type="button" data-beginner-scene-dials-clear onClick={()=>{setSceneRack(false);setDialRows([]);}}>{t('beginner.wizard.clear')}</button></div>}
  {isImagePipe(pipeline)&&(imageRefs.length>0||inpaint)&&<div className="beginner-input" data-beginner-wizard-draft><p>{[inpaint?t('beginner.wizard.mask'):'',imageRefs.length?t('beginner.wizard.references',{names:imageRefs.map(r=>r.item.name).join(', ')}):''].filter(Boolean).join(' · ')}</p><button type="button" data-beginner-wizard-clear onClick={()=>{setImageRefs([]);setEdit('resample');}}>{t('beginner.wizard.clear')}</button></div>}
  <span className="beginner-control-label">{t('beginner.yourModel')}</span>
  <button type="button" className="beginner-selected-model" onClick={()=>onBeginnerPage?.('models')}><span className="beginner-model-monogram" aria-hidden="true">{(family?.name??'DEAS').slice(0,1)}</span><span><strong>{model?shortName(model.name):t('beginner.chooseModel')}</strong><small>{family?.name??t('beginner.browseModels')}</small></span><span className="beginner-change-model">{t('beginner.change')} ↗</span></button>
  {(model||savedModel)&&<ModelAdvice check={selectedModelCheck}/>}
  {musicSourceFields}
  {beginner&&misplacedAio&&<div className="beginner-input" data-beginner-misplaced-aio><p>{misplacedAioNote}</p><button type="button" disabled={scanning} onClick={()=>void load()}>{t('studio.music.aceRescan')}</button></div>}
  {aceMissing.length>0&&<div className="beginner-input" data-beginner-components><p>{t('beginner.aceComponents')}</p>{(['text_encoders','vae'] as const).map(target=>{const files=aceMissing.filter(m=>m.target===target).map(m=>m.file);return files.length?<BeginnerModelDownload key={target+files.join()} guide={{name:family!.name,repo:'Comfy-Org/ace_step_1.5_ComfyUI_files',files,target}} root={root} modelsDir={modelsDir} onStatus={s=>{if(s.state==='succeeded'){void load();void refreshChoices(false);}}}/>:null;})}</div>}
  {isMusic?<div className="wb-controls">{musicSettings}</div>:<div className="beginner-size-picker">
   <label className="beginner-control-label" htmlFor="beginner-aspect">{t('studio.run.resolution.aspect')}<select id="beginner-aspect" data-beginner-aspect value={aspect} onChange={e=>{beginnerSizeEdited.current=true;setAspect(e.target.value as typeof aspect);if(sized)setResolution('model');}}>{aspects.filter(a=>a!=='custom'&&(a!=='auto'||mediaPipeline)).map(a=><option key={a} value={a}>{a==='auto'?t('studio.run.resolution.auto'):a}</option>)}</select></label>
   <label className="beginner-control-label" htmlFor="beginner-resolution">{t('studio.run.resolution.title')}<select id="beginner-resolution" data-beginner-resolution value={resolution} onChange={e=>{beginnerSizeEdited.current=true;setResolution(e.target.value);}}>{['model',...namedResolutions,...(resolutionPref==='fixed'||resolutionPref==='exact'?[resolutionPref]:[])].map(r=><option key={r} value={r} disabled={r==='model'&&!family?.defaults}>{r==='fixed'||r==='exact'?t('beginner.wizard.size',{size:`${width}×${height}`}):resolutionLabel(r,t)}</option>)}</select></label>
  </div>
  }
  {(!isMusic||aceProfile)&&<div className="beginner-size-picker beginner-sampling">{samplingFields}{aceProfile&&samplerField}{speedField}</div>}
  {(!isMusic||!!aceProfile)&&<BeginnerLoras models={isGguf(model?.name??'')?[]:beginnerLoraModels} selected={activeLoras} onChange={changeBeginnerLoras} onRefresh={()=>void load()} disabled={scanning||!model||isGguf(model.name)} reason={model&&isGguf(model.name)?t('studio.run.gguf.lora'):undefined}/>}
  {isVideo&&<button type="button" ref={referencesButton} className="wb-dock-action" data-open-references aria-haspopup="dialog" onClick={()=>setReferencesOpen(true)}>{t('studio.run.dock.references')}</button>}
  {(isImagePipe(pipeline)||pipeline==='i2v'||isMusic)&&<div className="beginner-input"><button type="button" onClick={()=>onBeginnerPage?.('collection')}>{t(isMusic?'beginner.collection':'beginner.chooseImage')}</button><p>{isMusic?musicSource?.name??t('studio.music.needsSource'):media?.name??t('beginner.inputHint')}</p></div>}
  <div className="beginner-composer-footer"><p><span aria-hidden="true">✧</span> {t('beginner.settingsHint')}</p></div>
 </section>:<>
    <section className="wb-settings" aria-label={t('studio.run.settings')}>
     <label className="wb-field wb-pipeline"><span>{t('studio.run.pipeline')}</span><select data-pipeline value={isImagePipe(pipeline)?'image':isVideo?'video':isMusic?'music':pipeline} onChange={e=>{pickPipeline(e.target.value==='image'?(media?'i2i':'t2i'):e.target.value==='video'?'t2v':e.target.value==='music'?'t2m':e.target.value as Pipeline);}}>{pipelineOptions}</select></label>
     {isVideo&&<p className="wb-active" data-video-mode>{t('studio.run.video.roles.mode',{mode:videoModeName})}</p>}
     <div className="wb-checkpoint"><label className="wb-field"><span>{t('studio.run.checkpoint')}{family&&<> · {family.name}</>}{variantLabel&&<> · {variantLabel}</>}</span><ModelFilterInput attr="data-model-filter" value={modelFilter} onQuery={setModelFilter}/><select data-model-picker aria-label={t('studio.run.checkpoint')} title={unavailableModelReason||checkpointPref||checkpoint} value={model?modelValue(model):checkpointPref||checkpoint} onChange={e=>{const next=allModels.find(m=>modelValue(m)===e.target.value&&!pipeBlocked(m));if(next)pickModel(next);}}>
      {!checkpointPref&&!checkpoint&&<option value="" disabled>{t('studio.run.noModels')}</option>}
      {unavailableModelReason&&(modelFilterMatch(checkpointPref,modelFilter)||checkpointPref===selectedModelValue)&&<option value={checkpointPref} disabled title={unavailableModelReason}>{checkpointPref} — {unavailableModelReason}</option>}
      {visibleUsable.map(m=><option key={identity(m)} value={modelValue(m)} title={m.name}>{m.name}</option>)}
      {visibleNotOffered.length>0&&<optgroup label={t('studio.run.notOffered',{count:String(notOffered.length)})} data-not-offered>{visibleNotOffered.map(m=><option key={'x'+identity(m)} value={'not-offered:'+modelValue(m)} disabled>{m.name} — {t(blocked(m,'t2i')||'studio.run.family.unknown')}</option>)}</optgroup>}
     </select></label><button type="button" className="wb-dock-action wb-lora-button" data-open-lora-sets aria-haspopup="dialog" aria-expanded={loraSetsOpen} onClick={()=>{setLoraSetsOpen(true);if(animaImage&&!animaLoraAvailable&&native&&endpoint.trim())void refreshChoices(false);}}>{t('studio.run.loras')} · {loras.length}</button></div>
     {(model||savedModel)&&<ModelAdvice check={selectedModelCheck}/>}
     {model&&<ModelCompanionAdvice model={model} models={models??[]} onOpen={s=>setCompanionDownload({target:s.target,...(s.download?{download:s.download}:{})})}/>}
     {pipeline==='i2i'&&<p className="wb-active"><span>{t('studio.run.pipe.input')} · {t(`studio.run.edit.${edit}`)}</span><strong title={inputImage}>{fileName(inputImage)}</strong></p>}
     {imageRefsButton&&<button ref={referencesButton} type="button" className="wb-dock-action wb-wide" data-open-references aria-haspopup="dialog" aria-expanded={referencesOpen} title={t('studio.run.reference.max',{count:imageRefs.length,max:refMax})} onClick={()=>setReferencesOpen(true)} onDragOver={e=>{if(e.dataTransfer.types.includes(MEDIA_DRAG))e.preventDefault();}} onDrop={e=>{const item=draggedItem(e.dataTransfer);if(item?.media==='image'&&validReference(item)){e.preventDefault();addPromptRef(item);setReferencesOpen(true);}}}>{t('studio.run.dock.references')} · {imageRefs.length}</button>}
    {pipeline==='i2v'&&!lastOnly&&<p className="wb-active"><span>{t('studio.run.pipe.input')}</span><strong title={inputImage}>{fileName(inputImage)}</strong></p>}
    {pipeline==='v2v'&&<p className="wb-active"><span>{t('studio.run.video.source')}</span><strong title={media?.path}>{videoSource?.name??''}</strong></p>}
    {musicSourceFields}
     <div className="wb-controls">
     {isMusic?musicSettings
     :inpaint?<p className="wb-resolution-hint">{t('studio.run.edit.size',{width:String(outputSize.width),height:String(outputSize.height)})}</p>:<>
      <label className="wb-field"><span>{t('studio.run.resolution.aspect')}</span><AspectPicker data-aspect value={aspect} ratio={swatchRatio} omit={mediaPipeline?[]:['auto']} onChange={a=>{setAspect(a);if(sized)setResolution('model');}}/></label>
      <label className="wb-field"><span>{t('studio.run.resolution.title')}</span><select data-resolution value={resolution} onChange={e=>setResolution(e.target.value)}>{['fixed','exact','model',...namedResolutions,'custom'].map(r=><option key={r} value={r} disabled={r==='model'&&!family?.defaults}>{resolutionLabel(r,t)}</option>)}</select></label>
      {aspect==='custom'&&<>{num('resolution.aspectWidth',aspectWidth,setAspectWidth,1,100,0.1)}{num('resolution.aspectHeight',aspectHeight,setAspectHeight,1,100,0.1)}</>}
      {resolution==='custom'&&num('resolution.megapixels',megapixels,setMegapixels,0.01,16,0.05)}
      {num('width',(exactWanted??canvas).width,n=>{setWidth(n);setHeight((exactWanted??canvas).height);setResolution(exactWanted?'exact':'fixed');},64,8192,exactWanted?2:8)}{num('height',(exactWanted??canvas).height,n=>{setHeight(n);setWidth((exactWanted??canvas).width);setResolution(exactWanted?'exact':'fixed');},64,8192,exactWanted?2:8)}{exactSize&&<p className="wb-resolution-hint wb-wide" data-exact-size>{t('studio.run.resolution.exactHint',{render:`${outputSize.width} × ${outputSize.height}`,save:`${exactSize.width} × ${exactSize.height}`})}</p>}{family?.id==='moss-image'&&<><label className="wb-field"><span>{t('studio.run.moss.skipLayers')}</span><input data-moss-skip-layers value={mossSkip} onChange={e=>setMossSkip(e.target.value)}/></label><p className="wb-resolution-hint">{t('studio.run.moss.skipLayersHint')}</p></>}</>}
      {isVideo&&family?.video&&split&&<>
       {num('video.seconds',video.seconds,n=>setVideo({...video,seconds:clamp(n,0.5,15)}),0.5,15,0.5)}{num('video.fps',fps,n=>setVideo({...video,fps:clamp(n,1,120)}),1,120,1,family.video.fixedFps?t('studio.run.video.fixedFps',{fps:String(family.video.fps)}):undefined)}
       <p className="wb-resolution-hint wb-wide">{t('studio.run.video.length',{frames:String(frames),seconds:((frames-1)/fps).toFixed(2)})}</p>
       {videoFamily==='ltx-2'&&<>
        {/* Passes live under Options (next to the greyed-out Multi-pass card); the upscaler and
            its TVE stage stay here, as they only make sense once passes > 1. */}
        {video.passes>1&&pick('studio.run.video.upscaler',spatialUpscaler,choices?.latentUpscaleModels??[],v=>setVideo({...video,upscaler:v}),loadChoices)}{video.passes>1&&<NameStage stage="spatial" value={tve} onChange={setTve}/>}</>}
       {videoFamily==='wan'&&<>{num('video.shiftHigh',video.shiftHigh,n=>setVideo({...video,shiftHigh:clamp(n,0.5,20)}),0.5,20,0.5)}{num('video.shiftLow',video.shiftLow,n=>setVideo({...video,shiftLow:clamp(n,0.5,20)}),0.5,20,0.5)}
        {/* One sigma schedule split between the two chains: the graph runs HIGH on steps 0..refinerStep
            and LOW on the rest, so the per-model step counts are the pair below (total Steps = high + low). */}
        {num('video.highSteps',video.refinerStep,n=>{const h=clamp(Math.round(n),1,149);const l=Math.min(Math.max(1,steps-video.refinerStep),150-h);setVideo({...video,refinerStep:h});setSteps(h+l);},1,149,1)}{num('video.lowSteps',Math.max(1,steps-video.refinerStep),n=>{const l=clamp(Math.round(n),1,149);const h=Math.min(Math.max(1,video.refinerStep),150-l);setVideo({...video,refinerStep:h});setSteps(h+l);},1,149,1)}
        {model&&extraSlots(family).map(s=><label className="wb-field wb-wide" key={`slot-${s.id}`}><span>{t(`studio.run.video.slot.${s.id}`)}</span><select data-slot-model={s.id} aria-label={t(`studio.run.video.slot.${s.id}`)} title={t('studio.run.video.slotHint')} value={slotFile(model,s.id,family)} onChange={e=>setSlotModels({...slotModels,[s.id]:e.target.value})}><option value="">{t('studio.run.video.slotPick')}</option>{slotCandidates(model).map(n=><option key={n} value={n}>{n}</option>)}</select></label>)}</>}
       {videoFamily==='minimax-h3'&&<>{num('video.shiftVideo',video.shiftVideo,n=>setVideo({...video,shiftVideo:clamp(n,0.01,100)}),0.01,100,0.5)}{num('video.shiftAudio',video.shiftAudio,n=>setVideo({...video,shiftAudio:clamp(n,0.01,100)}),0.01,100,0.5)}
        {/* The Director scales every reference picture/video (incl. first/last frame) to the canvas with this mode. */}
        {(pipeline!=='t2v'||!!lastFrame)&&<><label className="wb-field wb-wide"><span>{t('studio.run.resolution.scaling')}</span><select data-h3-scaling value={h3Scaling} title={t(`studio.run.resolution.hint.${h3ScalingKey[h3Scaling]}`)} onChange={e=>setH3Scaling(e.target.value as H3Scaling)}>{h3Scalings.map(s=><option key={s} value={s}>{t(`studio.run.resolution.scale.${h3ScalingKey[s]}`)}</option>)}</select></label><p className="wb-resolution-hint wb-wide">{t(`studio.run.resolution.hint.${h3ScalingKey[h3Scaling]}`)}</p></>}</>}
       {/* An LTX source clip also guides a run of the other video modes, so its controls follow the clip. */}
       {videoFamily==='ltx-2'?(pipeline==='v2v'||!!videoSource)&&<>{num('video.sourceStrength',sourceStrength,n=>setSourceStrength(clamp(n,0,1)),0,1,0.05,undefined,true)}
         <label className="wb-field wb-wide"><span><input type="checkbox" style={{width:'auto'}} data-keep-source-audio aria-describedby="keep-source-audio-hint" checked={keepSourceAudio} onChange={e=>setKeepSourceAudio(e.target.checked)}/>{t('studio.run.video.keepSourceAudio')}</span></label><p id="keep-source-audio-hint" className="wb-resolution-hint wb-wide">{t('studio.run.video.keepSourceAudioHint')}</p></>
        :pipeline==='v2v'&&<label className="wb-field wb-wide"><span><input type="checkbox" style={{width:'auto'}} checked={sourceAudio} onChange={e=>setSourceAudio(e.target.checked)}/>{t('studio.run.video.sourceAudio')}</span></label>}
       {refsTab&&<button ref={referencesButton} type="button" className="wb-dock-action wb-wide" data-open-references aria-haspopup="dialog" aria-expanded={referencesOpen} onClick={()=>setReferencesOpen(true)} onDragOver={e=>{if(e.dataTransfer.types.includes(MEDIA_DRAG))e.preventDefault();}} onDrop={e=>{const item=draggedItem(e.dataTransfer);if(item){e.preventDefault();setRolePick(item);setReferencesOpen(true);}}}>{t('studio.run.dock.references')} · {refs.length+refmods.length+(firstFrame?1:0)+(lastFrame?1:0)+(videoSource?1:0)}</button>}
       {isH3Video(videoFamily)&&(pipeline==='v2v'||pipeline==='ref2v')&&!/ref2va/i.test(checkpoint)&&<p className="wb-resolution-hint wb-wide">{t('studio.run.video.ref2vaHint')}</p>}
       {forgeContext&&onOpenPromptForge&&<button type="button" className="wb-dock-action wb-wide" data-open-prompt-forge onClick={()=>onOpenPromptForge()}>{t('studio.tab.forge')}</button>}
       {dialsAction}
       {continuityAvailable&&<button ref={continuityButton} type="button" className="wb-dock-action wb-wide" data-continuity-open aria-haspopup="dialog" aria-expanded={continuityOpen} data-continuity-enabled={continuityOn} onClick={()=>setContinuityOpen(true)}>{t(continuityLtx?(continuityOn?'studio.run.dock.story':'studio.run.dock.storyOff'):continuityOn?'studio.run.dock.continuity':'studio.run.dock.continuityOff')}</button>}
       {continuityAvailable&&moviePlan&&<p className="wb-resolution-hint wb-wide" data-movie-plan-notice>{t('studio.run.cont.movie',{count:String(moviePlan.plan.steps.length)})} <button type="button" className="wb-dock-action" data-movie-plan-release disabled={autoPlan||resolving||!!planRun.current||!!current} onClick={movie.release}>{t('studio.run.cont.movieRelease')}</button></p>}
       {frameVideo&&<p className="wb-resolution-hint wb-wide">{lastFrame?<>{t('studio.run.video.lastFrame')}: <strong>{lastFrame.name}</strong> <button type="button" aria-label={t('studio.run.cont.remove')} title={t('studio.run.cont.remove')} onClick={()=>removeVideoRole('last')}>✕</button></>:t('studio.run.video.lastFrameHint')}</p>}
      </>}
      {pipeline==='i2i'&&!inpaint&&<label className="wb-field wb-wide"><span>{t('studio.run.resolution.scaling')}</span><select data-input-scaling value={inputScaling} title={h3Director?t('studio.run.resolution.scalingDirector'):t(`studio.run.resolution.hint.${inputScaling}`)} disabled={h3Director} onChange={e=>setInputScaling(e.target.value as ScalingMode)}>{scalingModes.map(s=><option key={s} value={s}>{t(`studio.run.resolution.scale.${s}`)}</option>)}</select>{h3Director&&<small data-scaling-director>{t('studio.run.resolution.scalingDirector')}</small>}</label>}
      {pipeline==='i2i'?<>
       {pair(stepsField,null)}
       {pair(samplerField,schedulerField)}
       {pair(cfgField,num('denoise',h3Image?(denoisePinned?1:h3Denoise):inpaint?strength:denoise,h3Image?setH3Denoise:inpaint?setStrength:setDenoise,0,1,0.05,denoisePinned?t(imageRefmods.length?'studio.run.h3.refmodDenoise':'studio.run.h3.ref2imgDenoise'):undefined,true))}
       {h3Image&&pair(num('video.shiftVideo',video.shiftVideo,n=>setVideo({...video,shiftVideo:clamp(n,0.01,100)}),0.01,100,0.5),num('video.shiftAudio',video.shiftAudio,n=>setVideo({...video,shiftAudio:clamp(n,0.01,100)}),0.01,100,0.5))}
       {inpaint&&<>
        <label className="wb-field wb-wide" title={t('studio.run.maskGrowHelp')}><span><input type="checkbox" style={{width:'auto'}} checked={inpaintOnlyMasked} onChange={e=>setInpaintOnlyMasked(e.target.checked)}/>{t('studio.run.inpaintOnlyMasked')}</span></label>
        {pair(num('maskGrow',maskGrow,n=>{if(isMaskGrow(n))setMaskGrow(n);},0,512,1,inpaintOnlyMasked?undefined:t('studio.run.maskGrowInactive'),true),
          num('maskBlur',maskBlur,n=>{if(isMaskBlur(n))setMaskBlur(n);},0,31,1,undefined,true))}
        {samStatus&&<p className="wb-wide" role="status">{samStatus}</p>}
       </>}
      </>:<>{samplingFields}{samplerField}{schedulerField}{speedField}</>}
      {!isVideo&&!isMusic&&<>{dialsAction}
       {regionsHere&&<button ref={regionsButton} type="button" className="wb-dock-action wb-wide" data-open-regions aria-haspopup="dialog" aria-expanded={regionsOpen} onClick={()=>setRegionsOpen(true)}>{t('studio.regions.open')}{dockBadge(activeRegions(regionRows).length,activeRegions(regionRows).map(r=>r.prompt))}</button>}
       {regionsHeld&&<p className="wb-resolution-hint wb-wide" data-regions-held>{t(`studio.regions.reason.${regionBlock}`)}</p>}</>}
      {!isVideo&&!isMusic&&<LyingSigmaControls value={lyingSigma} onChange={setLyingSigma} unavailable={lyingSigmaUnavailable}/>}
      <div className="wb-field wb-seed">
       <div className="wb-seed-heading"><span>{t('studio.run.seed')}</span><div className="wb-seed-row" data-seed-actions><button type="button" aria-label={t('studio.run.seedDecrease')} title={t('studio.run.seedDecrease')} onClick={()=>fixedSeed(seed===0?Number.MAX_SAFE_INTEGER:seed-1)}>−</button><button type="button" aria-label={t('studio.run.seedIncrease')} title={t('studio.run.seedIncrease')} onClick={()=>fixedSeed(seed===Number.MAX_SAFE_INTEGER?0:seed+1)}>+</button>{(['random','fixed'] as const).map(mode=><button key={mode} type="button" aria-pressed={seedMode===mode} onClick={()=>setSeedMode(mode)}>{t(`studio.run.seedMode.${mode}`)}</button>)}<button type="button" aria-label={t('studio.run.newSeed')} title={t('studio.run.newSeed')} onClick={()=>setSeed(randomSeed())}>⟳</button></div></div>
       <input data-seed aria-label={t('studio.run.seed')} type="number" inputMode="numeric" value={seed} min={0} max={Number.MAX_SAFE_INTEGER} step={1} onChange={e=>{const n=Number(e.target.value);if(isSeed(n))fixedSeed(n);}}/>
       <button type="button" disabled={!recentSeeds.length} onClick={()=>fixedSeed(recentSeeds[0])}>{t('studio.run.seedLast')}</button>
       <details className="wb-seed-history"><summary>{t('studio.run.seedHistory')}</summary>{recentSeeds.map(value=><div className="wb-seed-row" key={value}><button type="button" aria-label={t('studio.run.seedUse',{seed:String(value)})} title={t('studio.run.seedUse',{seed:String(value)})} onClick={()=>fixedSeed(value)}>{value}</button><button type="button" aria-label={t('studio.run.seedCopy',{seed:String(value)})} title={t('studio.run.seedCopy',{seed:String(value)})} onClick={()=>void copySeed(value)}>⧉</button></div>)}</details>
       {copyStatus&&<span role="status">{copyStatus}</span>}
      </div>
     </div>
     {split&&<details className="wb-model-files" data-run-components open={(split.encoders.length===0&&!componentOverrides.textEncoders)||(split.vaes.length===0&&!componentOverrides.vaes)||(isVideo&&!!family?.audioVaes&&split.audioVaes.length===0&&!componentOverrides.audioVaes)||(isVideo&&!!family?.textProjections&&split.projections.length===0&&!componentOverrides.textProjections)||undefined}><summary>{t('studio.components.title')}</summary><div className="wb-component-menu">
      {componentPick('studio.run.textEncoder','textEncoders',textEncoderPref,split.encoders,setTextEncoder)}
      {dualClip&&<span style={{display:'contents'}} data-run-component="textEncoders2"><ComponentPicker key="textEncoders2" label={t('studio.run.textEncoder2')} value={textEncoder2Pref} automatic={recommendedSecond[0]??''} files={componentFilesNamed(models??[],family?.clip?.encoders?.[1]?[family.clip.encoders[1]]:[])} all={componentOverrides.textEncoders} onAll={all=>setComponentOverrides({...componentOverrides,textEncoders:all})} onChange={setTextEncoder2}/>{companionChecks.find(c=>c.slot==='textEncoders'&&c.name===textEncoder2)&&<ModelAdvice check={companionChecks.find(c=>c.slot==='textEncoders'&&c.name===textEncoder2)!.check}/>}</span>}
      {componentPick('studio.run.vae','vaes',vaePref,split.vaes,setVae)}
      {isVideo&&family?.audioVaes&&componentPick('studio.run.video.audioVae','audioVaes',video.audioVae,split.audioVaes,v=>setVideo({...video,audioVae:v}))}
      {isVideo&&family?.textProjections&&componentPick('studio.run.video.textProjection','textProjections',video.textProjection,split.projections,v=>setVideo({...video,textProjection:v}))}
     </div></details>}
     <button type="button" className="wb-dock-action wb-wide" data-open-recipe-profiles aria-haspopup="dialog" aria-expanded={!!profilesOpen} title={t('recipeProfile.help')} onClick={()=>{setProfilesOpen({});void recipeProfiles.readStamps().catch(()=>{});}}>{t('recipeProfile.title')}{recipeProfiles.inUse&&<> · {recipeProfiles.inUse.name}</>}</button>
     {!native&&<p className="field-help">{t('studio.jobs.browser')}</p>}
     </section></>}
   </aside>
   {columnHandle('settings')}{paneToggle(settingsHidden,setSettingsHidden,'settings','studio-settings',settingsHidden?9:sideSize+5)}
   <div className="wb-center">
    <section className={`wb-stage${!browsed&&sideBySide?' wb-split':''}`} data-video-metadata={metaOpen&&(browsed?.media==='video'||!browsed&&(shown?visibleOutputs.some(isVideoOut)||!!playingPreview:media?.media==='video'))||undefined} aria-label={t('studio.run.preview')} onDragOver={e=>{if(e.dataTransfer.types.includes(MEDIA_DRAG))e.preventDefault();}} onDrop={e=>{if(e.defaultPrevented)return;const item=draggedItem(e.dataTransfer);if(item){e.preventDefault();void applyFileSettings(item,'all',true);}}}>
     {stageWarnings.length>0&&<div className="wb-stage-warning" role="alert">{stageWarnings.map(message=><p key={message}>{message}</p>)}{mossIssues.map(issue=><button type="button" key={issue.name} onClick={issue.reset}>{t('studio.run.opt.reset',{name:issue.name})}</button>)}</div>}
     {(browsed||media||shown)&&<button type="button" className="wb-stage-close" data-preview-close aria-label={t('studio.run.close')} title={t('studio.run.close')} onClick={closePreview}>✕</button>}
     {(browsed||media||shown)&&<button type="button" className="wb-stage-meta" data-metadata-toggle aria-pressed={metaOpen} onClick={()=>setMetaOpen(!metaOpen)}>{t('studio.run.metadata.button')}</button>}
     {stageTools()}
     {(moreResult||exportResult)&&<p className="wb-more-feedback" role="status">{moreResult||exportResult}</p>}
     {!browsed&&(media||shown)&&(hint||(!shown&&stageMark))&&<div className="wb-stage-notes">{!shown&&stageMark&&<span className="media-mark wb-stage-mark">{stageMark}</span>}{hint&&<p className="wb-stage-hint" role="status">{t(hint,{multiple:String(grid)})}</p>}</div>}
     {(browsed||media||shown)&&metaOpen&&<GenerationMetadata job={browsed?null:shown} media={browsed??(shown?null:media)} onRestore={reuseJob}/>}
     {browsed&&<figure className="media-preview" data-browsed-preview>{browsed.media==='image'?<img className="wb-zoomable" src={browsed.src} alt={browsed.name} role="button" tabIndex={0} aria-label={t('studio.run.viewer.open')} title={t('studio.run.viewer.open')} onClick={e=>openImage(e,browsed)} onKeyDown={e=>{if(e.key==='Enter'||e.key===' '){e.preventDefault();setViewer({src:browsed.src,alt:browsed.name,item:browsed});}}}/>:browsed.media==='video'?linuxVideo?<StepVideo path={browsed.path??''} src={browsed.src} label={browsed.name}/>:native&&browsed.path?<StepVideo path={browsed.path} src={browsedBlob.url} label={browsed.name}/>:<video src={native?browsedBlob.url:browsed.src} controls/>:audioPlayer(browsed,native?browsedBlob.url:browsed.src)}<figcaption>{browsed.name}{browsedBlob.error&&<span className="error-message"> · {browsedBlob.error}</span>}</figcaption></figure>}
     <div className="wb-current-preview" hidden={!!browsed}>
     {editableSource&&media&&<div className="wb-editor-host" hidden={!!shown&&!editorLeft}>
      <StudioImageEditor key={sourceEpoch.current} draftGeneration={scope+draftEpoch.current} snapshot={editorSnapshot} ref={editorRef} source={{src:media.src,name:media.name,width:editableSource.width,height:editableSource.height}} layers={layers} onLayers={setLayers} maskMode={inpaint} onMask={setMasked} onInsert={insertLayer} sam={{busy:samBusy||serialBlocked||admissionBlocked,unavailable:sam.unavailable,onPick:selection=>void maskWithSam(selection)}} layout={sideBySide?'split':'full'}/>
      {sideBySide&&inputImage&&tools(media)}<button type="button" className="wb-editor-caption" data-editor-caption onClick={()=>setViewer({src:media.src,alt:media.name,item:media})}>{media.name} · {t('studio.run.edit.insertHint')}</button>
     </div>}
     {sideBySide&&!editorLeft&&originalItem&&<figure className="media-preview"><img className="wb-zoomable" data-original-preview src={original} alt={t('studio.run.edit.original')} role="button" tabIndex={0} aria-label={t('studio.run.viewer.open')} title={t('studio.run.viewer.open')} onClick={e=>openImage(e,originalItem)} onKeyDown={e=>{if(e.key==='Enter'||e.key===' '){e.preventDefault();setViewer({src:originalItem.src,alt:originalItem.name,item:originalItem});}}}/></figure>}
     {shown&&media&&!sideBySide&&<button type="button" className="wb-return-draft" data-editor-return onClick={()=>setSelectedJob('')}>{t('studio.editor.returnDraft')}</button>}
     {shown?<div className="wb-shown"><p className="wb-job-line"><span data-state={shown.state}>{t(`studio.jobs.${shown.state}`)}</span> · <code>{shown.id.slice(0,8)}</code>{duration(shown)}</p>
      {paired&&terminalOutput(shown)&&<div className="wb-output-choices" role="group" aria-label={t('studio.jobs.outputs')}>{shown.outputs.map((o,index)=><button type="button" key={index} data-output-role={o.role} data-output-missing={outputMissing(shown.id,index)||undefined} aria-pressed={index===outputIndex} disabled={outputMissing(shown.id,index)} title={outputMissing(shown.id,index)?t('studio.jobs.outputUnavailable'):undefined} onClick={()=>{setSelectedOutput(index);setSlider(false);}}>{o.role?t(`studio.jobs.role.${o.role}`):o.filename}</button>)}</div>}
      {terminalOutput(shown)&&(shown.outputRoot?<figure className="media-preview"><div className="wb-media-content" data-media-content>{original&&slider?compareBlob&&!(compareOriginal.url&&compareEdited.url)?null:<CompareView key={`${original}|${shown.id}`} original={compareBlob?compareOriginal.url!:original} originalAlt={t(paired?'studio.jobs.role.original':'studio.run.edit.original')} edited={compareBlob?compareEdited.url!:fileSrc(shown,pairedProcessed??shown.outputs[0])!} onError={fault.onError} editedAlt={paired?t('studio.jobs.role.processed'):shown.outputs[0].filename} dividerLabel={t('studio.run.edit.divider')} playLabel={t('studio.run.edit.comparePlay')} pauseLabel={t('studio.run.edit.comparePause')} video={isVideoOut(pairedProcessed??shown.outputs[0])} framePath={outputItem(shown,pairedProcessed??shown.outputs[0]).path}/>
        :outputMissing(shown.id,outputIndex)?<p className="media-help" data-output-unavailable>{t('studio.jobs.outputUnavailable')}</p>:visibleOutputs.map(o=>outputMissing(shown.id,shown.outputs.indexOf(o))?<p key={o.filename} className="media-help" data-output-unavailable>{t('studio.jobs.outputUnavailable')}</p>:outputItem(shown,o).media==='audio'?audioPlayer(outputItem(shown,o),fileSrc(shown,o)!,!browsed,true):isVideoOut(o)?linuxVideo||(native&&outputItem(shown,o).path)?<StepVideo key={o.filename} path={outputItem(shown,o).path!} src={videoSrc(shown,o)??''} label={o.filename} active={!browsed} autoPlay={videoStart!=='off'} startMuted={videoStart==='muted'} loop onError={fault.onError}/>:<video key={o.filename} src={videoSrc(shown,o)} controls autoPlay={videoStart!=='off'} muted={videoStart==='muted'} loop onError={fault.onError}/>:<img key={o.filename} className="wb-zoomable" src={fileSrc(shown,o)!} alt={o.filename} title={t('studio.run.viewer.open')} draggable={!!outputItem(shown,o).path} onDragStart={e=>{const it=outputItem(shown,o);if(it.path)dragItem(e.dataTransfer,it);}} onClick={e=>openImage(e,outputItem(shown,o))}/>)}</div><figcaption><span className="wb-output-stars">{shown.outputs.map(o=><StarMediaButton key={o.filename} item={outputItem(shown,o)}/>)}</span>{original&&slider&&<>{t(paired?'studio.jobs.role.original':'studio.run.edit.original')} | {paired&&t('studio.jobs.role.processed')} · </>}{visibleOutputs.map(o=>o.role?`${t(`studio.jobs.role.${o.role}`)} · ${o.filename}`:o.filename).join(' · ')}{visibleMissing>0&&<span className="error-message" data-output-unavailable-count> · {t('studio.jobs.outputUnavailable')}</span>}{(mediaFault||compareFault)&&<> · <span className="error-message">{mediaFault||compareFault}</span></>}</figcaption></figure>:isVideoOut(shown.outputs[outputIndex])?<figure className="media-preview"><div className="wb-media-content" data-media-content>{visibleOutputs.filter(isVideoOut).map(o=>linuxVideo?<NativeVideo key={o.filename} source={{baseUrl:shown.baseUrl,filename:o.filename,subfolder:o.subfolder,type:o.type}} label={o.filename} active={!browsed} autoPlay={videoStart!=='off'} startMuted={videoStart==='muted'} loop/>:<video key={o.filename} src={videoSrc(shown,o)} controls autoPlay={videoStart!=='off'} muted={videoStart==='muted'} loop onError={fault.onError}/>)}</div><figcaption><span className="wb-output-stars">{shown.outputs.map(o=><StarMediaButton key={o.filename} item={outputItem(shown,o)}/>)}</span>{shown.outputs.map(o=>o.filename).join(' · ')}{mediaFault&&<> · <span className="error-message">{mediaFault}</span></>}</figcaption></figure>:<JobOutputPreview job={shown} outputRoot={shown.outputRoot} outputIndex={outputIndex} auto/>)}
      {(shown.state==='queued'||shown.state==='running')&&((shown.preview||playingPreview)?<figure className="media-preview" aria-busy="true">{playingPreview?<TemporalPreview key={shown.id} preview={playingPreview} maxDuration={previewDuration} active label={workingLabel(shown)} fallback={shown.preview}/>:shown.preview?<img src={shown.preview} alt={workingLabel(shown)}/>:null}{shown.progress&&<figcaption><progress value={shown.progress.value} max={shown.progress.max}/> {progressText(shown)}{eta(shown)}</figcaption>}</figure>
       :<p className="empty-note" aria-busy="true"><span className="aio-spinner" aria-hidden="true"/> {workingLabel(shown)}{shown.progress&&<> {progressText(shown)}{eta(shown)}</>}</p>)}</div>
     :inputPreview&&!editableSource?<figure className="media-preview">{inputPreview.media==='image'?<img className="wb-zoomable" src={inputPreview.src} alt={inputPreview.name} title={t('studio.run.viewer.open')} draggable={!!inputPreview.path} onDragStart={e=>{if(inputPreview.path)dragItem(e.dataTransfer,inputPreview);}} onClick={e=>openImage(e,inputPreview)} onLoad={e=>readMediaSize(e.currentTarget.naturalWidth,e.currentTarget.naturalHeight)}/>:inputPreview.media==='video'?linuxVideo?<StepVideo path={inputPreview.path??''} src={inputPreview.src} label={inputPreview.name} active={!browsed} onSize={readMediaSize}/>:native&&inputPreview.path?<StepVideo path={inputPreview.path} src={mediaBlob.url} label={inputPreview.name} onSize={readMediaSize} onError={fault.onError}/>:<video src={native?mediaBlob.url:inputPreview.src} controls onError={fault.onError} onLoadedMetadata={e=>readMediaSize(e.currentTarget.videoWidth,e.currentTarget.videoHeight)}/>:audioPlayer(inputPreview,native?mediaBlob.url:inputPreview.src,!browsed)}
 <figcaption>{inputPreview.name}{(mediaBlob.error||mediaFault)&&<> · <span className="error-message">{mediaBlob.error??mediaFault}</span></>}</figcaption></figure>
      :!media?(beginner?<div className="beginner-empty-preview"><div className="beginner-preview-art" aria-hidden="true"><span/><svg viewBox="0 0 100 100" fill="none"><rect x="16" y="20" width="68" height="62" rx="10"/><path d="m22 65 20-21 16 16 11-12 12 16"/><circle cx="65" cy="37" r="6"/></svg><i>✧</i></div><span className="beginner-preview-kicker">{t('beginner.createEyebrow')}</span><h2>{t('beginner.previewTitle')}</h2><p>{t('beginner.createSubtitle')}</p>{hint&&<p className="beginner-preview-hint" role="status">{t(hint)}</p>}<span className="beginner-preview-bottom">{t('beginner.previewBottom')}</span></div>:<p className="empty-note" role={hint?'status':undefined}>{t(hint||'studio.run.empty')}</p>):null}
     </div>
     {viewer&&(()=>{const index=viewerList.findIndex(i=>i.src===viewer.src),go=(i:MediaItem)=>()=>setViewer({src:i.src,alt:i.name,item:i});return <ImageViewer src={viewer.src} alt={viewer.alt} item={viewer.item} onClose={()=>setViewer(null)} position={index<0?undefined:{index,total:viewerList.length}} onPrev={index>0?go(viewerList[index-1]):undefined} onNext={index>=0&&index<viewerList.length-1?go(viewerList[index+1]):undefined}/>;})()}
    </section>
    {beginner&&<div className="beginner-prompt-divider">
     <div className="wb-dock-handle" data-beginner-prompt-resize role="separator" aria-orientation="horizontal" aria-controls="studio-prompts" aria-label={t('studio.layout.prompt')} title={t('studio.layout.prompt')} tabIndex={0} aria-valuemin={80} aria-valuemax={promptMax} aria-valuenow={promptSize} data-locked={promptHidden||undefined} onKeyDown={e=>{if(!promptHidden)resizeKey(e,promptSize,80,promptMax,setPromptHeight,true);}} onPointerDown={e=>{if(!promptHidden)dragPane(e,promptSize,80,promptMax,setPromptHeight,true);}}/>
     {paneToggle(promptHidden,setPromptHidden,'prompt','studio-prompts')}
    </div>}
    <div id="studio-prompts" className="wb-prompts" hidden={beginner&&promptHidden} style={beginner?{height:promptSize}:undefined}>
     {isMusic?<MusicPrompts writerEnabled={!aceProfile||aceProfile.version==='1.5'} ace={aceProfile?.version==='1.5'?{duration:aceDuration,language:musicAce.language,onSegments:aceMetadata}:flashFamily?{duration:flash.duration,language:'auto',onSegments:()=>{},dialect:aceMusicFlashDialect}:undefined} endpoint={endpoint} root={root} style={musicStyle} lyrics={musicLyrics} onStyle={setMusicStyle} onLyrics={setMusicLyrics} actions={promptActions} onOpenPromptForge={onOpenPromptForge}/>:<>
     <div className="wb-prompt" onDragOver={e=>{if(e.dataTransfer.types.includes(MEDIA_DRAG)||e.dataTransfer.types.includes('Files')){e.preventDefault();const item=promptImage(e.dataTransfer);e.dataTransfer.dropEffect=referenceMethod&&(imageRefs.length<refMax||(h3Refs&&!media))&&(e.dataTransfer.types.includes(MEDIA_IMAGE_DRAG)||validReference(item))?'copy':'none';}}} onDrop={e=>{if(e.dataTransfer.types.includes(MEDIA_DRAG)||e.dataTransfer.types.includes('Files'))e.preventDefault();const item=promptImage(e.dataTransfer);if(referenceMethod&&validReference(item)&&(imageRefs.length<refMax||(h3Refs&&!media)))addPromptRef(item);}}><div className="wb-prompt-label"><label htmlFor="run-positive">{t('studio.run.positive')}</label><small data-prompt-count="positive">{positive.length} / {16384}</small></div>
      <div className="wb-prompt-body"><PromptTextarea root={root} target={nativeTarget(dialectOf(model?.family))??'generic'} id="run-positive" data-run-positive value={positive} maxLength={16384} placeholder={t(beginner?'beginner.promptPlaceholder':'studio.run.positiveHint')} onChange={e=>setPositive(e.target.value)}/>
       <div className="wb-prompt-actions"><button type="button" className="wb-prompt-expand" data-prompt-expand="positive" aria-label={t('studio.run.prompt.expand',{name:t('studio.run.positive')})} title={t('studio.run.prompt.expand',{name:t('studio.run.positive')})} aria-pressed={detached==='positive'} onClick={()=>setDetached(detached==='positive'?null:'positive')}>⤢</button>{promptActions('positive',positive,setPositive)}{onOpenPromptForge?<button type="button" className="forge-anchor forge-hammer forge-link" data-forge-open aria-label={t('forge.button')} title={t('studio.tab.forge')} onClick={()=>onOpenPromptForge({field:'positive',brief:positive,h3:forgeContext})}><HammerIcon/></button>:<ForgeButton endpoint={endpoint} root={root} dialect={dialectOf(model?.family)} value={positive} image={pipeline==='i2i'?inputImage||undefined:undefined} onApply={setPositive} onWildcards={openWildcards} wildcard={wildcardEnabled?wildcard:undefined} h3={forgeContext} tools={promptTools}/>}</div></div></div>
     <div className="wb-prompt wb-negative"><div className="wb-prompt-label"><label htmlFor="run-negative">{t('studio.run.negative')}</label><small data-prompt-count="negative">{negative.length} / {16384}</small></div>
      <div className="wb-prompt-body"><PromptTextarea root={root} target={nativeTarget(dialectOf(model?.family))??'generic'} id="run-negative" data-run-negative value={negative} maxLength={16384} placeholder={t('studio.run.negativeHint')} onChange={e=>setNegative(e.target.value)}/>
       <div className="wb-prompt-actions"><button type="button" className="wb-prompt-expand" data-prompt-expand="negative" aria-label={t('studio.run.prompt.expand',{name:t('studio.run.negative')})} title={t('studio.run.prompt.expand',{name:t('studio.run.negative')})} aria-pressed={detached==='negative'} onClick={()=>setDetached(detached==='negative'?null:'negative')}>⤢</button>{promptActions('negative',negative,setNegative)}{onOpenPromptForge&&<button type="button" className="forge-anchor forge-hammer forge-link" data-forge-open-negative aria-label={t('forge.button')} title={t('studio.tab.forge')} onClick={()=>onOpenPromptForge({field:'negative',brief:negative})}><HammerIcon/></button>}</div></div></div></>}
     {wildcardVarChips.length>0&&<div className="wb-var-chips wb-wide" data-var-chips aria-label={t('wildcards.varsTitle')}>{wildcardVarChips.map(({tok,side},i)=><span key={`${tok.key}:${i}`} className="wb-var-chip" data-var-chip={tok.name} title={tok.known?`$${tok.name} → ${tok.pick}`:t('wildcards.varUnknown',{name:tok.name})}><button type="button" className="wb-var-chip-main" aria-label={`$${tok.name}`} onClick={()=>{setDockHidden(false);setDockTab('wildcards');}}>{`$${tok.name}`}{tok.known?` → ${tok.pick}`:' ?'}</button><button type="button" className="wb-var-chip-x" aria-label={t('wildcards.chipRemove',{name:tok.name})} onClick={()=>removeChip(side,tok.name,tok.key.split(':')[1]?Number(tok.key.split(':')[1]):0)}>×</button></span>)}</div>}
     {!isMusic&&imageRefBar()}
     {!isMusic&&detached&&<PromptOverlay root={root} target={nativeTarget(dialectOf(model?.family))??'generic'} key={detached} title={t(`studio.run.${detached}`)} value={detached==='positive'?positive:negative} onChange={detached==='positive'?setPositive:setNegative} onClose={()=>setDetached(null)} placeholder={t(detached==='positive'?'studio.run.positiveHint':'studio.run.negativeHint')} maxLength={16384} closeLabel={t('studio.run.prompt.close')}>{detached==='positive'&&(onOpenPromptForge?<button type="button" className="forge-anchor forge-hammer forge-link" data-forge-open aria-label={t('forge.button')} title={t('studio.tab.forge')} onClick={()=>onOpenPromptForge({field:'positive',brief:positive,h3:forgeContext})}><HammerIcon/></button>:<ForgeButton endpoint={endpoint} root={root} dialect={dialectOf(model?.family)} value={positive} image={pipeline==='i2i'?inputImage||undefined:undefined} onApply={setPositive} onWildcards={openWildcards} wildcard={wildcardEnabled?wildcard:undefined} h3={forgeContext} tools={promptTools}/>)}</PromptOverlay>}
    </div>
    {wildcardEnabled&&<div className="wildcard-prompt-status"><button type="button" className="wildcard-badge" title={t('wildcards.baseNotice')} onClick={()=>setDockTab('wildcards')}>{t(wildcard.auto_reroll?'wildcards.activeAuto':'wildcards.active')}</button><button type="button" className="wildcard-badge" onClick={()=>setWildcardEnabled(false)}>{t('wildcards.disable')}</button></div>}
   </div>
   {columnHandle('queue')}
   <section id="studio-queue" style={{flexBasis:queueSize}} className="wb-queue" aria-label={t('studio.run.queue')}>
    <RecentHistory liveIds={jobs.map(j=>j.id)} context={{endpoint,inputRoot:roots.input,allow:choices,models:models??[]}} outputRoot={outputDir} projectOpen={!!project} authoringBusy={working||autoPlan||resolving||!!planRun.current} onRestore={restoreHistory} onOpenChange={setHistoryOpen}/>
    <h3>{t('studio.run.queue')}</h3>
    {jobs.length===0?<p className="media-help">{t('studio.run.queueEmpty')}</p>:<ul hidden={historyOpen}>{jobs.map(j=><li key={j.id} data-job-id={j.id}>{(terminalOutput(j)?j.outputs:[null]).map((o,index)=><div className="wb-queue-output" key={index}><button className="wb-queue-select" type="button" aria-current={j.id===selectedJob&&(!j.outputs.some(o=>o.role)||index===outputIndex)} data-state={j.state} onClick={()=>pickJob(j,index)} onKeyDown={e=>{const path=o?outputItem(j,o).path:undefined;if((e.key==='ContextMenu'||e.key==='F10'&&e.shiftKey)&&native&&(reusable(j)||stoppable(j)||path)){e.preventDefault();const r=e.currentTarget.getBoundingClientRect();setJobMenu({x:r.left,y:r.bottom,job:j,trigger:e.currentTarget,path});}}} onContextMenu={e=>{const path=o?outputItem(j,o).path:undefined;if(!native||!(reusable(j)||stoppable(j)||path))return;e.preventDefault();setJobMenu({x:e.clientX,y:e.clientY,job:j,trigger:e.currentTarget,path});}}>
     {o&&outputItem(j,o).media==='audio'?<span className="wb-thumb" aria-hidden="true">♪</span>:j.outputRoot&&o&&!isVideoOut(o)?<img src={fileSrc(j,o)!} alt="" draggable onDragStart={e=>dragItem(e.dataTransfer,outputItem(j,o))}/>:o&&isVideoOut(o)?(native&&j.outputRoot?<VideoStill path={[j.outputRoot,o.subfolder,o.filename].filter(Boolean).join('/')} fallback={<span className="wb-thumb" aria-hidden="true">▶</span>}/>:<span className="wb-thumb" aria-hidden="true">▶</span>):j.preview?<img src={j.preview} alt=""/>:<span className="wb-thumb" aria-hidden="true">{j.state==='cancelled'?'×':j.state==='failed'||j.state==='unknown'?'!':j.state==='succeeded'?'✓':'…'}</span>}
     <span className="wb-queue-text"><strong>{t(`studio.jobs.${j.state}`)} · {j.id.slice(0,8)}{duration(j)}{j.phase==='audio'&&<> · {t(audioWorkingKey(j))}</>}{j.progress&&<> {progressText(j)}{eta(j)}</>}</strong><small>{o?.role&&<strong>{t(`studio.jobs.role.${o.role}`)} · </strong>}{o?.filename??j.outputs[0]?.filename??liveRow(j)??j.id.slice(0,8)}</small></span></button>{o&&j.outputRoot&&<StarMediaButton item={outputItem(j,o)}/>}</div>)}</li>)}</ul>}
    {jobMenu&&<div className="media-menu" role="menu" aria-label={jobMenu.job.id.slice(0,8)} style={{left:Math.min(jobMenu.x,window.innerWidth-200),top:Math.min(jobMenu.y,window.innerHeight-48)}}>{reusable(jobMenu.job)&&<button type="button" role="menuitem" autoFocus data-job-reuse disabled={working||autoPlan||resolving||!!planRun.current} onClick={()=>{const job=jobMenu.job;setJobMenu(null);reuseJob(job);}}>{t('studio.run.metadata.apply')}</button>}{jobMenu.job.intent&&(isImageIntent(jobMenu.job.intent)||isVideoIntent(jobMenu.job.intent))&&<button type="button" role="menuitem" data-job-reuse-prompt disabled={working||autoPlan||resolving||!!planRun.current} onClick={()=>{const job=jobMenu.job;setJobMenu(null);reusePrompt(job);}}>{t('studio.run.metadata.reuse')}</button>}{stoppable(jobMenu.job)&&<button type="button" role="menuitem" autoFocus={!reusable(jobMenu.job)} data-job-stop onClick={()=>{const job=jobMenu.job;setJobMenu(null);void stopJob(job);}}>{t('studio.run.stop.job')}</button>}{jobMenu.path&&<button type="button" role="menuitem" autoFocus={!reusable(jobMenu.job)&&!stoppable(jobMenu.job)} data-job-export-clean title={t('studio.run.exportClean.hint')} onClick={()=>{const path=jobMenu.path!;setJobMenu(null);void exportClean(path);}}>{t('studio.run.exportClean.label')}</button>}</div>}
     {runControls}
     <div id="project-status-slot" hidden={beginner}/>{stopStatus&&<p role="status" data-run-stop-status>{stopStatus}</p>}
   </section>
  </div>
  <div id="studio-dock" className="wb-dock" data-studio-model-dock={dockTab} hidden={beginner} data-view={dockView} data-collapsed={dockHidden||undefined} style={dockHidden?undefined:{height:dockSize}}>
   <div className="wb-dock-handle" role="separator" aria-orientation="horizontal" aria-label={t('studio.run.dockResize')} title={t('studio.run.dockResize')} tabIndex={0} aria-valuemin={120} aria-valuemax={dockMax} aria-valuenow={dockSize} data-locked={dockHidden||undefined} onKeyDown={e=>{if(!dockHidden)resizeKey(e,dockSize,120,dockMax,setDockHeight,true);}} onPointerDown={e=>{if(!dockHidden)dragPane(e,dockSize,120,dockMax,setDockHeight,true);}}/>
   {paneToggle(dockHidden,setDockHidden,'dock','studio-dock')}
   {dockTab==='media'?<MediaPanel selected={browsed??media} onSelect={setBrowsed} roots={roots} outputRevision={outputRevision} controls={{query,onQuery:setQuery,sort,onSort:setSort,view:dockView,onView:setDockView,type:dockType,onType:setDockType}} toolbar={dockNavigation} marks={marks} actions={mediaActions}/>:<div className="media-toolbar">{dockNavigation}
    {(dockTab==='models'||dockTab==='loras')&&<><StudioSelectionTools active={bulkSelecting} count={bulkTargets.length} disabled={!modelsDir||!models?.length||scanning} anchorLabel={bulkAnchor?bulkLabel(bulkAnchor):undefined} onToggle={()=>{setBulkSelecting(v=>!v);setBulkPaths(new Set());setBulkAnchorPath('');}} onSelectMatching={()=>{if(bulkAnchor)setBulkPaths(new Set(bulkMatching.filter(m=>bulkLabel(m)===bulkLabel(bulkAnchor)).map(m=>m.path)));}} onClear={()=>{setBulkPaths(new Set());setBulkAnchorPath('');}} onFamily={()=>setBulkFamilyOpen(true)} onFavorite={value=>setFavorites(bulkTargets.map(m=>m.path),value)}/><MediaControls query={query} onQuery={setQuery} sort={sort} onSort={setSort} view={dockView} onView={setDockView} sortControl={<><ModelSortControl value={modelSort} onChange={setModelSort} onShuffle={()=>setShuffleSeed(n=>n+1)}/><ModelViewAllControl value={viewAllModels} onChange={setViewAllModels}/>{dockTab==='loras'&&!favoriteView&&!bulkSelecting&&<>
     <label className="model-view-all" title={t('studio.run.hideOtherLoraFamiliesHelp')}><input type="checkbox" data-hide-other-lora-families checked={hideOtherLoraFamilies} onChange={e=>setHideOtherLoraFamilies(e.target.checked)}/>{t('studio.run.hideOtherLoraFamilies')}</label>
     {native&&modelsDir&&<label className="model-view-all" title={t('studio.run.backendOnlyLorasHelp')}><input type="checkbox" data-backend-only-loras checked={backendOnlyView} onChange={e=>{setBackendOnlyView(e.target.checked);setFolders(old=>({...old,loras:''}));}}/>{t('studio.run.backendOnlyLoras')}</label>}
    </>}</>}/><button type="button" className="wb-dock-action" data-run-load aria-describedby={indexGapCount?'studio-index-gap':undefined} data-attention={indexGapCount?'':undefined} disabled={!native||busy||(!modelsDir&&!endpoint.trim())} onClick={()=>void load()}>{t(models||(dockTab==='loras'&&backendOnlyCount>0)?'studio.run.reload':'studio.run.load')}</button></>}
   </div>}
   {!!openItems?.count&&<p className="wb-dock-summary" data-dock-summary><span>{changedText(openItems.count,openItems.names)}</span><button type="button" className="wb-dock-action" data-dock-reset onClick={()=>setAsk({message:t('studio.run.dock.resetConfirm',{names:openItems.names.join(', ')}),run:openItems.reset})}>{t('studio.run.dock.reset')}</button></p>}
   {indexGapCount>0&&<p id="studio-index-gap" className="field-help wb-index-gap" role="status" data-index-gap={indexGapCount}>{t('studio.run.indexGap',{count:indexGapCount})}</p>}
    {bulkFamilyOpen&&<BulkFamilyDialog models={bulkTargets} root={modelsDir!} onClose={()=>setBulkFamilyOpen(false)} onUpdated={paths=>setBulkPaths(old=>new Set([...old].filter(path=>!paths.includes(path))))}/>}
   {notesVisited.current&&<div className="wb-dock-panel wb-notes-panel" hidden={dockTab!=='notes'}><PromptNotesPanel
    mainPrompts={{positive,negative}}
    onUsePrompts={(notePositive,noteNegative)=>{setPositive(notePositive);setNegative(noteNegative);}}/></div>}
   {dockTab==='presets'&&<div className="wb-dock-panel"><PresetPanel disabled={busy||!!current||autoPlan||resolving}/></div>}
    {dockTab==='wildcards'&&<div className="wb-dock-panel">
     <WildcardTabs catalog={wildcardPacks} native={native} seed={wildcardPackSeed} seedMode={wildcardSeedMode}
      onSeed={next=>{setWildcardPackSeed(next);setWildcardSeedMode('fixed');}}
      onSeedMode={mode=>{if(mode==='random'&&mode!==wildcardSeedMode)setWildcardPackSeed(randomSeed());setWildcardSeedMode(mode);}}
      onReroll={()=>setWildcardPackSeed(randomSeed())}
      onInsert={(token,side)=>(side==='positive'?setPositive:setNegative)(prompt=>prompt.trim()?prompt+' '+token:token)}
      library={<WildcardPanel library={wildcardLibrary} loading={wildcardLoading} error={wildcardLibraryError} onReload={()=>setWildcardRevision(v=>v+1)} value={wildcard} onChange={setWildcard} enabled={wildcardEnabled} onEnabled={setWildcardEnabled} customVariables={customVariables} onCustomVariables={setCustomVariables} positive={positive} negative={negative} onInsert={name=>setPositive(p=>`${p.trim()?`${p} `:''}$${name}`)}/>}/>
    </div>}
{dockTab==='post'&&<section className="wb-dock-panel wb-post" aria-label={t('studio.run.dock.post')}>
    <div className="wb-post-cards" role="group" aria-label={t('studio.run.dock.post')}>
     {postCategories.map(cat=><button key={cat.id} ref={el=>{postCardRefs.current[cat.id]=el;}} type="button" className="wb-post-card" disabled={!cat.available} title={cat.reason||undefined} data-post-card={cat.id} data-post-state={cat.active?'active':cat.available?'inactive':'unavailable'} data-post-count={cat.count} aria-haspopup="dialog" aria-expanded={openPostCategory===cat.id} aria-describedby={cat.reason?`wb-post-reason-${cat.id}`:undefined} onClick={e=>{if(!e.currentTarget.dataset.revealOpen)focusPostOverlay.current=true;setOpenPostCategory(cat.id);if(native&&endpoint.trim())void refreshChoices(false);}}>
      <span className="wb-post-card-head">
       <strong className="wb-post-card-title">{cat.title}</strong>
       <span className="wb-post-card-tags">{isTveCategory(cat.id)&&<span className="tve-badge" data-post-card-tve aria-hidden="true">{t('studio.tab.tve')}</span>}<span className="wb-post-card-badge" data-post-card-count={cat.id}>{t('studio.run.post.card.count',{count:String(cat.count)})}</span></span>
      </span>
      <span className="wb-post-card-meta">
       <span className="wb-post-card-status"><span aria-hidden="true">{cat.active?'●':cat.available?'○':'⊘'}</span> {t(cat.active?'studio.run.post.card.active':cat.available?'studio.run.post.card.inactive':'studio.run.post.card.unavailable')}</span>
       <span className="wb-post-card-action" aria-hidden="true">{t('studio.run.post.card.open')}</span>
      </span>
      {cat.reason&&<small className="wb-post-card-reason" id={`wb-post-reason-${cat.id}`}>{cat.reason}</small>}
     </button>)}
    </div>
    {openPostCategory!=='audio'&&(audioEnhance.installing||audioEnhance.error)&&<div className="wb-options" data-audio-enhance="post" data-audio-enhance-dock-feedback><AudioEnhanceInstallFeedback settings={audioEnhance}/></div>}
    <div className="wb-post-overlay-host" hidden={!openPostCategory}>
     <div ref={postOverlayRef} role="dialog" aria-label={activePostCategory?.title??t('studio.run.dock.post')} data-post-overlay={openPostCategory??undefined} className="wb-post-overlay">
      <header className="wb-post-overlay-header" onPointerDown={e=>{
       if(e.button!==0||(e.target as HTMLElement).closest('button'))return;
       const r=postOverlayRef.current!.getBoundingClientRect();
       postDrag.current={x:e.clientX-r.left,y:e.clientY-r.top};
       e.currentTarget.setPointerCapture(e.pointerId);
      }} onPointerMove={e=>{
       if(!e.currentTarget.hasPointerCapture(e.pointerId))return;
       const panel=postOverlayRef.current!;
       panel.dataset.moved='';
       panel.style.setProperty('--post-x',`${e.clientX-postDrag.current.x}px`);
       panel.style.setProperty('--post-y',`${e.clientY-postDrag.current.y}px`);
      }} onPointerUp={e=>{if(e.currentTarget.hasPointerCapture(e.pointerId))e.currentTarget.releasePointerCapture(e.pointerId);}}>
       <div className="wb-post-overlay-heading">
        <h2>{activePostCategory?.title}{activePostCategory&&isTveCategory(activePostCategory.id)&&<> <span className="tve-badge" title={t('studio.tve.post.badgeHint')}>{t('studio.tab.tve')}</span></>}</h2>
        {activePostCategory&&<span className="wb-post-card-badge">{t(activePostCategory.active?'studio.run.post.card.active':activePostCategory.available?'studio.run.post.card.inactive':'studio.run.post.card.unavailable')} · {t('studio.run.post.card.count',{count:String(activePostCategory.count)})}</span>}
       </div>
       <button ref={postOverlayCloseRef} type="button" className="wb-dock-action" data-post-overlay-close onClick={()=>closePostCategory(true)}>{t('studio.close')}</button>
      </header>
      <div className="wb-post-overlay-body">
       <div className="wb-post-category" data-post-category="audio" hidden={openPostCategory!=='audio'}>
        <AudioEnhance scope="post" settings={audioEnhance} hideInstallFeedback={openPostCategory!=='audio'} automatic={isMusic||isVideo&&videoFamily!=='wan'} source={shown&&terminalOutput(shown)&&shown.outputs[audioOutputIndex]&&(/\.(flac|wav|mp3|opus|ogg|m4a|webm|mkv|mp4|mov)$/i.test(shown.outputs[audioOutputIndex].filename))?{jobId:shown.id,index:audioOutputIndex}:undefined} name={shown?.outputs[audioOutputIndex]?.filename}/>
       </div>
       <div className="wb-post-category" data-post-category="latent" hidden={openPostCategory!=='latent'}>
        {latent?<fieldset className="wb-group" data-post-group="latent"><legend>{t('studio.run.post.group.latent')}</legend><div className="wb-options">
         <div className="wb-option"><label className="wb-option-row"><input data-latent-upscale-enabled type="checkbox" checked={latentPref.enabled} disabled={regenerateEnabled} onChange={e=>{setLatentPref({...latentPref,enabled:e.target.checked,model:latentPref.model||latentModel});if(e.target.checked&&choices&&!latentChoices.includes(latentModel))setLatentDownload(videoFamily!);}}/>{t('studio.run.latent.enabled')}</label><small>{t('studio.run.latent.hint',{width:String(latentSize.width),height:String(latentSize.height)})}</small>{regenerateEnabled&&<small data-latent-regenerate-on>{t('studio.run.latent.regenerateOn')}</small>}</div>
         <label className="wb-option"><span>{t('studio.run.latent.model')}</span><select data-latent-upscale-model value={latentModel} onChange={e=>setLatentPref({...latentPref,model:e.target.value})}>{!latentChoices.includes(latentModel)&&<option value={latentModel}>{latentModel||t('studio.run.latent.choose')}</option>}{latentChoices.map(m=><option key={m} value={m}>{m}</option>)}</select></label>
         <label className="wb-option"><span>{t('studio.run.upscale')}</span><input data-latent-upscale-scale type="number" min={1} max={8} step={0.25} disabled={videoFamily==='ltx-2'} value={videoFamily==='ltx-2'?2:latentPref.scale} onChange={e=>setLatentPref({...latentPref,scale:Number(e.target.value)})}/></label>
         {videoFamily==='minimax-h3'&&<><div className="wb-option-stack">
          <label className="wb-option"><span>{t('studio.run.latent.steps')}</span><input data-latent-upscale-steps type="number" min={1} max={100} step={1} value={latentPref.steps} onChange={e=>setLatentPref({...latentPref,steps:Number(e.target.value)})}/><small>{t('studio.run.latent.stepsHint')}</small></label>
          <NameStage stage="latent" value={tve} onChange={setTve}/>
         </div><label className="wb-option"><span>{t('studio.run.latent.denoise')}</span><input data-latent-upscale-denoise type="number" min={0} max={1} step={0.05} value={latentPref.denoise} title={t('studio.run.latent.denoiseHint')} onChange={e=>{const n=e.target.valueAsNumber;if(Number.isFinite(n))setLatentPref({...latentPref,denoise:clamp(n,0,1)});}}/></label></>}
         {videoFamily!=='minimax-h3'&&<NameStage stage="latent" value={tve} onChange={setTve}/>}
        </div>
         {videoFamily==='minimax-h3'&&(()=>{const a={...h3LatentDefaults,...latentPref.advanced};const set=(patch:H3LatentAdvanced)=>setLatentPref({...latentPref,advanced:{...latentPref.advanced,...patch}});
           const num=(k:'cfg'|'memoryBudgetMb'|'guardSensitivity'|'guardStrength'|'memoryReservePct'|'continuityMaskStrength',min:number,max:number,step:number,hint?:string)=><label className="wb-option" key={k}><span>{t(`studio.run.latent.${k}`)}</span><input data-latent-advanced={k} type="number" min={min} max={max} step={step} value={a[k]} onChange={e=>set({[k]:Number(e.target.value)})}/>{hint&&<small>{t(hint)}</small>}</label>;
           const flag=(k:'spatialTiling'|'temporalChunking'|'spikeGuard'|'memoryPlanning'|'continuitySoftRefine',hint?:string)=><div className="wb-option" key={k}><label className="wb-option-row"><input data-latent-advanced={k} type="checkbox" checked={a[k]} onChange={e=>set({[k]:e.target.checked})}/>{t(`studio.run.latent.${k}`)}</label>{hint&&<small>{t(hint)}</small>}</div>;
           const choose=(k:'scheduler'|'precision'|'guardMode',options:readonly string[])=><label className="wb-option" key={k}><span>{t(`studio.run.latent.${k}`)}</span><select data-latent-advanced={k} value={a[k]} onChange={e=>set({[k]:e.target.value} as H3LatentAdvanced)}>{(options.includes(a[k])?options:[a[k],...options]).map(o=><option key={o} value={o}>{o}</option>)}</select></label>;
           return <details className="wb-model-files" data-latent-upscale-more><summary aria-label={t('studio.run.latent.more')}>☰ {t('studio.run.latent.more')}</summary><div className="wb-options">
            {num('cfg',0,20,0.1)}{choose('scheduler',choices?.schedulers??[h3LatentDefaults.scheduler])}{choose('precision',['auto','bf16','fp16','fp32'])}
            <label className="wb-option" key="sharpness"><span>{t('studio.run.latent.sharpness')}</span><input data-latent-advanced="sharpness" type="number" min={1} max={6} step={1} disabled={!latentSharpness} value={a.sharpness} title={t('studio.run.regenerate.sharpnessHint')} onChange={e=>{const n=e.target.valueAsNumber;if(Number.isFinite(n))set({sharpness:clamp(Math.round(n),1,6)});}}/><small>{t(!choices?.h3LatentSharpness?'studio.run.latent.sharpnessMissing':latentSharpness?'studio.run.latent.sharpnessHint':'studio.run.latent.sharpness2dOnly')}</small></label>
            {flag('spatialTiling')}{flag('temporalChunking')}
            <label className="wb-option" key="temporalJoin"><span>{t('studio.run.latent.temporalJoin')}</span><select data-latent-advanced="temporalJoin" disabled={!latentLowVram} value={a.temporalJoin} onChange={e=>set({temporalJoin:e.target.value as 'prefix'|'crossfade'})}><option value="prefix">{t('studio.run.latent.temporalJoinPrefix')}</option><option value="crossfade">{t('studio.run.latent.temporalJoinCrossfade')}</option></select><small>{t(latentLowVram?'studio.run.latent.temporalJoinHint':'studio.run.latent.lowVramMissing')}</small></label>
            <label className="wb-option" key="tileReferences"><span>{t('studio.run.latent.tileReferences')}</span><select data-latent-advanced="tileReferences" disabled={!latentLowVram} value={a.tileReferences} onChange={e=>set({tileReferences:e.target.value as 'full'|'crop_video'|'crop_all'})}><option value="full">{t('studio.run.latent.tileReferencesFull')}</option><option value="crop_video">{t('studio.run.latent.tileReferencesCropVideo')}</option><option value="crop_all">{t('studio.run.latent.tileReferencesCropAll')}</option></select><small>{t(latentLowVram?'studio.run.latent.tileReferencesHint':'studio.run.latent.lowVramMissing')}</small></label>
            <label className="wb-option" key="weightResidency"><span>{t('studio.run.latent.weightResidency')}</span><select data-latent-advanced="weightResidency" disabled={!latentLowVram} value={a.weightResidency} onChange={e=>set({weightResidency:e.target.value as 'auto'|'keep'|'stream'})}><option value="auto">{t('studio.run.latent.weightResidencyAuto')}</option><option value="keep">{t('studio.run.latent.weightResidencyKeep')}</option><option value="stream">{t('studio.run.latent.weightResidencyStream')}</option></select><small>{t(latentLowVram?'studio.run.latent.weightResidencyHint':'studio.run.latent.lowVramMissing')}</small></label>
            {a.weightResidency!=='stream'&&<label className="wb-option" key="maxResidentGb"><span>{t('studio.run.latent.maxResidentGb')}</span><input data-latent-advanced="maxResidentGb" type="number" min={0} max={1024} step={0.5} disabled={!latentLowVram} value={a.maxResidentGb} onChange={e=>{const n=e.target.valueAsNumber;if(Number.isFinite(n))set({maxResidentGb:clamp(n,0,1024)});}}/><small>{t('studio.run.latent.maxResidentGbHint')}</small></label>}
            {flag('memoryPlanning','studio.run.latent.memoryPlanningHint')}{a.memoryPlanning&&num('memoryReservePct',0,100,5)}{num('memoryBudgetMb',0,131072,256,'studio.run.latent.memoryBudgetHint')}
            {flag('spikeGuard','studio.run.latent.spikeGuardHint')}{a.spikeGuard&&<>{num('guardSensitivity',1.5,12,0.1)}{num('guardStrength',0,1,0.05)}{choose('guardMode',['burn_direction','both'])}</>}
            {flag('continuitySoftRefine','studio.run.latent.continuityHint')}{a.continuitySoftRefine&&num('continuityMaskStrength',0,1,0.05)}
            </div><button type="button" className="wb-dock-action" data-latent-advanced-reset disabled={!h3LatentChanged(latentPref.advanced)} onClick={()=>setLatentPref({...latentPref,advanced:undefined})}>{t('studio.run.latent.reset')}</button>
           </details>;})()}
        {latentProblems.map(problem=><p role="status" key={problem}>{problem}</p>)}
         <button type="button" className="wb-dock-action" data-latent-upscale-offer onClick={()=>setLatentDownload(videoFamily!)}>{t('studio.run.latent.download')}</button>
        </fieldset>:<p className="field-help" data-post-unavailable="latent">{t(h3MaskedEdit?'studio.run.post.reason.latentMasked':'studio.run.post.reason.latentOnly')}</p>}
       </div>
       <div className="wb-post-category" data-post-category="stream" hidden={openPostCategory!=='stream'}>
        {streamVideoFamily?<fieldset className="wb-group" data-post-group="stream"><legend>{t('studio.run.post.group.stream')}</legend><div className="wb-options">
         <div className="wb-option"><label className="wb-option-row"><input data-stream-decode type="checkbox" checked={streamDecode} disabled={!streamDecode&&!!streamReason} aria-describedby="wb-stream-help" onChange={e=>setStreamDecode(e.target.checked)}/>{t('studio.run.streamDecode.label')}</label><small id="wb-stream-help">{streamReason||t('studio.run.streamDecode.hint')}</small></div>
        </div></fieldset>:<p className="field-help" data-post-unavailable="stream">{t('studio.run.post.reason.videoOnly')}</p>}
       </div>
       <div className="wb-post-category" data-post-category="regenerate" hidden={openPostCategory!=='regenerate'}>
        {regenerateAvailable?<fieldset className="wb-group" data-post-group="regenerate"><legend>{t('studio.run.regenerate.title')}</legend><div className="wb-options">
         <div className="wb-option"><label className="wb-option-row"><input data-regenerate-enabled type="checkbox" checked={regenerateEnabled} disabled={latentEnabled} onChange={e=>setRegenerate({...regeneratePref,enabled:e.target.checked,lora:regenerateLora,model:regenerateModel})}/>{t(regenerateOriginal?'studio.run.regenerate.original':'studio.run.regenerate.enabled')}</label><small>{t(regenerateOriginal?'studio.run.regenerate.originalHint':'studio.run.regenerate.hint',{width:String(regenerateCanvas.width),height:String(regenerateCanvas.height)})}</small>{latentEnabled&&<small data-regenerate-latent-on>{t('studio.run.regenerate.latentOn')}</small>}</div>
         <label className="wb-option"><span>{t('studio.run.regenerate.lora')}</span><select data-regenerate-lora value={regenerateLora} onChange={e=>setRegenerate({...regeneratePref,lora:e.target.value})}>{!regenerateLoras.includes(regenerateLora)&&<option value={regenerateLora}>{regenerateLora||t('studio.run.regenerate.noLora')}</option>}{regenerateLoras.map(l=><option key={l} value={l}>{l}</option>)}</select></label>
         <label className="wb-option"><span>{t('studio.run.regenerate.strength')}</span><input data-regenerate-strength type="number" min={0} max={2} step={0.05} value={regeneratePref.strength??1} title={t('studio.run.regenerate.strengthHint')} onChange={e=>{const n=e.target.valueAsNumber;if(Number.isFinite(n))setRegenerate({...regeneratePref,strength:clamp(n,0,2)});}}/><small>{t('studio.run.regenerate.strengthHint')}</small></label>
         <label className="wb-option"><span>{t('studio.run.regenerate.denoise')}</span><input data-regenerate-start type="number" min={0} max={REGENERATE_FULL_START} step={0.01} value={regenerateStart} title={t('studio.run.regenerate.denoiseHint')} onChange={e=>{const n=e.target.valueAsNumber;if(Number.isFinite(n))setRegenerate({...regeneratePref,start:n>=0.905?REGENERATE_FULL_START:clamp(n,0,REGENERATE_FULL_START),v:3});}}/><small>{t('studio.run.regenerate.denoiseHint')}</small><small data-regenerate-steps={regenerateRefineSteps} role={regenerateRefineSteps===0?'alert':undefined}>{t(regenerateStrength.start!==undefined?'studio.run.regenerate.stepsStart':regenerateRefineSteps>0?'studio.run.regenerate.steps':regenerateOriginal?'studio.run.regenerate.stepsNoneOriginal':'studio.run.regenerate.stepsNone',{count:String(regenerateRefineSteps),start:String(regenerateStart)})}</small></label>
         <label className="wb-option"><span>{t('studio.run.regenerate.sharpness')}</span><input data-regenerate-sharpness type="number" min={1} max={6} step={1} disabled={!regenerateSharpness} value={sharedSharpness} title={t('studio.run.regenerate.sharpnessHint')} onChange={e=>{const n=e.target.valueAsNumber;if(Number.isFinite(n))setH3Latent({...h3Latent,advanced:{...h3Latent.advanced,sharpness:clamp(Math.round(n),1,6)}});}}/><small>{t('studio.run.regenerate.sharpnessHint')}</small></label>
         {!regenerateOriginal&&<label className="wb-option"><span>{t('studio.run.regenerate.model')}</span><select data-regenerate-model value={regenerateModel} onChange={e=>setRegenerate({...regeneratePref,model:e.target.value})}>{!latentChoices.includes(regenerateModel)&&<option value={regenerateModel}>{regenerateModel||t('studio.run.latent.choose')}</option>}{latentChoices.map(m=><option key={m} value={m}>{m}</option>)}</select></label>}
          <label className="wb-option"><span>{t('studio.run.regenerate.target')}</span><select data-regenerate-target value={regeneratePref.target} onChange={e=>setRegenerate({...regeneratePref,target:e.target.value as H3RegenerateTarget})}>{h3RegenerateTargets.map(o=><option key={o} value={o}>{o==='Original'?t('studio.run.regenerate.original'):o}</option>)}</select></label>
         <div className="wb-option-stack">
          <div className="wb-option"><label className="wb-option-row"><input data-regenerate-tiling type="checkbox" checked={regeneratePref.spatialTiling} onChange={e=>setRegenerate({...regeneratePref,spatialTiling:e.target.checked})}/>{t('studio.run.latent.spatialTiling')}</label></div>
          <NameStage stage="regenerate" value={tve} onChange={setTve}/>
         </div>
        <div className="wb-option"><label className="wb-option-row"><input data-regenerate-windows type="checkbox" checked={regeneratePref.temporalChunking===false} title={t('studio.run.regenerate.singleWindowHint')} onChange={e=>setRegenerate({...regeneratePref,temporalChunking:e.target.checked?false:true})}/>{t('studio.run.regenerate.singleWindow')}</label><small>{t('studio.run.regenerate.singleWindowHint')}</small></div>
        </div>
        {regenerateProblems.map(problem=><p role="status" key={problem}>{problem}</p>)}
        </fieldset>:<p className="field-help" data-post-unavailable="regenerate">{t(h3MaskedEdit?'studio.run.post.reason.regenerateMasked':'studio.run.post.reason.h3VideoOnly')}</p>}
       </div>
       <div className="wb-post-category" data-post-category="face-analysis" hidden={openPostCategory!=='face-analysis'}>
        {isVideo&&isH3Video(videoFamily)?<Sam3VideoControls value={sam.video} onChange={sam.setVideo} models={sam.files} sourceName={samVideoSource?.media==='video'?samVideoSource.name:undefined} unavailable={samVideoUnavailable} busy={serialBlocked||admissionBlocked||scanning} onAnalyze={()=>void analyzeFaceMasks()} refine={{value:faceRefine,onChange:setFaceRefine,unavailable:faceRefineUnavailable,autoUnavailable:faceRefineAutoUnavailable,onRefine:()=>void refineFaces(),
         tracks:{unavailable:faceLookUnavailable,looking:!!faceLook,onLook:()=>void lookForFaces(),...(facesHere?{found:{preview:facesHere.preview,sheet:facesHere.sheet,stale:facesHere.settings!==faceDetectionKey,off:facesOff,onOff:setFacesOff}}:{})}}}/>:h3Image?<fieldset className="wb-group" data-post-group="face-analysis"><legend>{t('studio.samVideo.title')}</legend><div className="wb-options"><label className="wb-option"><span>{t('studio.sam.model')}</span><ModelFilterInput attr="data-face-refine-filter" value={faceRefineFilter} onQuery={setFaceRefineFilter}/><select data-face-refine="checkpoint" value={sam.checkpoint} onChange={e=>sam.setVideo({checkpoint:e.target.value})}><option value="">{t('studio.sam.choose')}</option>{sam.files.filter(name=>modelFilterMatch(name,faceRefineFilter)||name===sam.checkpoint).map(name=><option key={name} value={name}>{name}</option>)}</select></label><label className="wb-option"><span>{t('studio.sam.threshold')}</span><input data-face-refine="threshold" type="number" min={0} max={1} step={0.05} value={Number.isNaN(sam.threshold)?'':sam.threshold} onChange={e=>sam.setVideo({threshold:e.target.valueAsNumber})}/></label></div><FaceRefineControls still refine={{value:{...faceRefine,auto:imageFaceRefine},onChange:v=>{setImageFaceRefine(v.auto);setFaceRefine({...v,auto:faceRefine.auto});},unavailable:'',autoUnavailable:faceRefineAutoUnavailable}}/></fieldset>:<p className="field-help" data-post-unavailable="face-analysis">{t('studio.faceRefine.h3Only')}</p>}
       </div>
       <div className="wb-post-category" data-post-category="sam" hidden={openPostCategory!=='sam'}>
        {!isVideo&&!isMusic?samControls():<p className="field-help" data-post-unavailable="sam">{t('studio.run.post.reason.imageOnly')}</p>}
       </div>
       <div className="wb-post-category" data-post-category="refine" hidden={openPostCategory!=='refine'}>
        {!isVideo?<fieldset className="wb-group" data-post-group="refine" disabled={isMusic||h3Image}><legend>{t('studio.run.post.group.refine')}</legend>{(isMusic||h3Image)&&<p className="field-help" data-post-unavailable="refine">{isMusic?t('studio.run.post.reason.imageOnly'):t('studio.run.h3EditHint')}</p>}<div className="wb-options">
         <div className="wb-option"><span><label className="wb-option-row"><input data-refine="auto" type="checkbox" checked={post} onChange={e=>setPost(e.target.checked)}/>{t('studio.run.post.enabled')}</label></span><small>{t('studio.run.post.hint',{width:String(up(outputSize).width),height:String(up(outputSize).height)})}</small></div>
         <div className="wb-option"><span><label className="wb-option-row"><input type="checkbox" checked={postTiled&&!family?.temporalLatent} disabled={!!family?.temporalLatent||(!!choices&&!choices.nodes?.includes('DaSiWaTiledDiffusion'))} onChange={e=>setPostTiled(e.target.checked)}/>{t('studio.run.post.tiled')}</label></span><small>{t(family?.temporalLatent?'studio.run.post.tiledFamily':choices&&!choices.nodes?.includes('DaSiWaTiledDiffusion')?'studio.run.post.tiledMissing':'studio.run.post.tiledHint',{width:String(snap(modelSize.width)),height:String(snap(modelSize.height)),overlap:String(snap(Math.max(64,Math.min(modelSize.width,modelSize.height)/8)))})}</small></div>
         <label className="wb-option"><span>{t('studio.run.post.denoise')}</span><input type="number" value={refineDenoise} min={0.05} max={1} step={0.05} onChange={e=>{const n=Number(e.target.value);if(Number.isFinite(n))setRefineDenoise(clamp(n,0.05,1));}}/></label>
         <label className="wb-option"><span>{t('studio.run.upscale')}</span><input type="number" value={upscale} min={1} max={4} step={0.25} onChange={e=>{const n=Number(e.target.value);if(Number.isFinite(n))setUpscale(clamp(n,1,4));}}/></label>
        <NameStage stage="resize" value={tve} onChange={setTve}/>
        </div></fieldset>:<p className="field-help" data-post-unavailable="refine">{t('studio.run.post.reason.imageOnly')}</p>}
       </div>
       <div className="wb-post-category" data-post-category="model" hidden={openPostCategory!=='model'}>
        {isVideo?<fieldset className="wb-group" data-post-group="model"><legend>{t('studio.run.post.model')}</legend><div className="wb-options">
         <label className="wb-option"><select data-tve-post="upscaleModel" aria-label={t('studio.run.post.model')} value={tve.upscaleModel} onFocus={loadChoices} onPointerDown={loadChoices} onChange={e=>setTve({...tve,upscaleModel:e.target.value})}><option value="">{t('studio.tve.post.off')}</option>{(choices?.upscaleModels??[]).map(m=><option key={m} value={m}>{m}</option>)}{tve.upscaleModel&&!choices?.upscaleModels?.includes(tve.upscaleModel)&&<option value={tve.upscaleModel}>{tve.upscaleModel}</option>}</select><small>{t('studio.run.post.group.modelHint')}</small></label>
        <NameStage stage="model" value={tve} onChange={setTve}/>
        </div></fieldset>:<fieldset className="wb-group" data-post-group="model" disabled={isMusic||h3Image}><legend>{t('studio.run.post.model')}</legend><div className="wb-options">
         <label className="wb-option"><span>{t('studio.run.post.model')}</span><select data-image-post="upscaleModel" aria-label={t('studio.run.post.model')} value={upscaleModelPref} onFocus={loadChoices} onPointerDown={loadChoices} onChange={e=>{setUpscaleModel(e.target.value);if(e.target.value)setPost(true);}}><option value="">{t('studio.run.post.lanczos')}</option>{(choices?.upscaleModels??[]).map(m=><option key={m} value={m}>{m}</option>)}{upscaleModelPref&&!choices?.upscaleModels?.includes(upscaleModelPref)&&<option value={upscaleModelPref}>{upscaleModelPref}</option>}</select><small>{t('studio.run.post.group.imageModelHint')}</small></label>
        <NameStage stage="model" value={tve} onChange={setTve}/>
        </div></fieldset>}
       </div>
       <div className="wb-post-category" data-post-category="derope" hidden={openPostCategory!=='derope'}>
        {isVideo&&videoFamily==='minimax-h3'?<DeropeControls value={deropePref} onChange={setDerope} allow={choices} onRead={loadChoices} conflict={continuityOn&&plan.outputMode==='segment'&&nextStep(plan)?.continuity.sourceKind==='video'}
         existing={{source:samVideoSource?.media==='video'?samVideoSource.name:undefined,unavailable:deropeVideoUnavailable,busy:serialBlocked||admissionBlocked||scanning,onRun:()=>void deropeVideo()}}/>:<p className="field-help" data-post-unavailable="derope">{t('studio.run.post.reason.h3VideoOnly')}</p>}
       </div>
       <div className="wb-post-category" data-post-category="drafts" hidden={openPostCategory!=='drafts'}>
        {refinableHere?<fieldset className="wb-group" data-post-group="drafts"><legend>{t('studio.drafts.title')}</legend>
         <div className="wb-options"><div className="wb-option"><label className="wb-option-row"><input data-keep-draft type="checkbox" checked={keepDraft} onChange={e=>setKeepDraft(e.target.checked)}/>{t('studio.drafts.keep')}</label><small>{t('studio.drafts.keepHint')}</small>
          {keepDraft&&continuityOn&&<small data-draft-continuity>{t('studio.drafts.continuity')}</small>}{keepDraft&&draftProblem&&<small role="status">{draftProblem}</small>}</div></div>
         {openPostCategory==='drafts'&&<ContinuityRefine endpoint={endpoint} session={DRAFT_SESSION} running={!!current||busy} setup={clipRefine(DRAFT_SESSION)} onDelete={clip=>deleteH3Draft(clip.clipId)}/>}
        </fieldset>:<p className="field-help" data-post-unavailable="drafts">{t('studio.run.post.reason.h3VideoOnly')}</p>}
       </div>
       {(Object.keys(tveSections) as TveCategoryId[]).map(id=><div key={id} className="wb-post-category" data-post-category={id} hidden={openPostCategory!==id}>
        {(isVideo||(id==='tve-rtx'&&!isVideo&&!isMusic))?<fieldset className="wb-group" data-post-group={id}><legend>{t(tveTitles[id])}</legend><TvePostControls section={tveSections[id]} image={!isVideo} value={tve} onChange={setTve} allow={choices} onRead={loadChoices} fps={fps} modelCard={false} onRelayDownload={d=>setCompanionDownload({target:d.target,download:{entry:d.entry,files:[d.file]}})}/>{onOpenVideoPost&&<button type="button" className="wb-dock-action" data-open-video-post onClick={onOpenVideoPost}>{t('studio.tve.open')}</button>}</fieldset>:<><p className="field-help" data-post-unavailable={id}>{t('studio.run.post.reason.videoOnly')}</p>{onOpenVideoPost&&<fieldset className="wb-group" data-post-group={id}><legend>{t(tveTitles[id])}</legend><button type="button" className="wb-dock-action" data-open-video-post onClick={onOpenVideoPost}>{t('studio.tve.open')}</button></fieldset>}</>}
       </div>)}
      </div>
     </div>
    </div>
   </section>}


   {dockTab==='options'&&<section className="wb-dock-panel" aria-label={t('studio.run.dock.options')}><OptionsPanel value={optionsPref} onChange={setOptions} allow={choices} multiPass={{steps:multiPassSetting.steps,fixed:!!multiPassSetting.sigmas||isVideo&&!!family?.videoSigmaNode,unsupported:multiPassNone,problem:multiPassProblem}} audioOnlyProblem={audioOnlyProblem} ltxPasses={videoFamily==='ltx-2'?{value:video.passes,onChange:n=>setVideo({...video,passes:n as VideoPref['passes']}),hasUpscalers:!!(choices?.latentUpscaleModels?.length||!choices)}:undefined} family={family?.id} video={isVideo} imageInput={pipeline==='i2i'} onRead={loadChoices} canRead={native&&!!endpoint.trim()}/></section>}
   {(dockTab==='models'||dockTab==='loras')&&<section className="wb-dock-panel wb-model-browser-panel" aria-label={t(`studio.run.dock.${dockTab}`)}>
    {!models&&!(dockTab==='loras'&&backendOnlyCount>0)&&<p className="media-help">{t(modelsDir?'studio.run.scanHelp':'studio.run.loadHelp')}</p>}
    {models&&dockTab==='models'&&(browsedModels.length===0?<div className="media-browser">{folderTree(allModels)}<p className="media-help">{t(favoriteView?'library.noFavorites':'studio.run.noModels')}</p></div>:<div className="media-browser">{folderTree(favoriteView?allModels:browsedModels)}<div className="studio-model-results" data-model-scroll><ul className="wb-tiles" data-run-checkpoint>{visibleModelTiles(browsedModels).map(m=>tile(m,m===model,()=>pickModel(m),undefined,pipeBlocked(m)))}</ul>{moreModelTiles(browsedModels)}</div></div>)}
    {favoriteError&&<p role="alert">{t('library.organizationFailed')}</p>}{(models||backendOnlyCount>0)&&dockTab==='loras'&&(browsedLoraModels.length===0?<div className="media-browser">{folderTree(pickerLoraModels)}<p className="media-help">{t(favoriteView?'library.noFavorites':'studio.run.noLoras')}</p></div>:<div className="media-browser">{folderTree(favoriteView?pickerLoraModels:browsedLoraModels)}<div className="studio-model-results" data-model-scroll><ul className="wb-tiles wb-loras">{visibleModelTiles(browsedLoraModels).map(m=>{const key=backendModelNameKey(m.name);const sameName=(l:Lora)=>backendModelNameKey(l.name)===key;const on=loras.find(sameName);return tile(m,activeLoras.some(l=>l.name===m.name),()=>on&&(on.enabled===false||!selectedLoras.includes(on))?setLoras(loras.map(l=>sameName(l)?{...l,enabled:true}:l)):toggleLora(m.name,!on),on&&<NumberField aria-label={t('studio.run.strength',{name:m.name})} text={String(on.strength)} onCommit={n=>setLoras(loras.map(l=>sameName(l)?{...l,strength:n}:l))} min={-10} max={10} step={0.05}/> ,'',!loraMatchesFamily(m)?'studio.run.loraFamilyMismatch':'');})}</ul>{moreModelTiles(browsedLoraModels)}</div></div>)}
   </section>}
  </div>
 </div>
 {ask&&<ConfirmDialog message={ask.message} onDone={accepted=>{const run=ask.run;setAsk(null);if(accepted)run();}}/>}
 {companionDownload&&<dialog ref={companionDialog} data-companion-download className="continuity-overlay" aria-label={t('downloads.title')} onCancel={e=>{e.preventDefault();setCompanionDownload(null);}}><header className="continuity-overlay-header"><h2>{t('downloads.title')}</h2><button type="button" onClick={()=>setCompanionDownload(null)}>{t('studio.close')}</button></header><div className="wb-dock-panel"><p>{t('studio.run.latent.consent')}</p><DownloadPanel embedded installTarget={root} modelsDir={modelsDir} initialCategory={companionDownload.target} {...(companionDownload.download?{initialEntryIds:[companionDownload.download.entry],filenameFilter:[...companionDownload.download.files]}:{})} onStatus={s=>{if(s.state==='succeeded'){void load();void refreshChoices(false);}}}/></div></dialog>}
  {visionDownload&&<dialog ref={visionDialog} data-vision-download className="continuity-overlay" aria-label={t("studio.run.reference.dlAsk")} onCancel={e=>{e.preventDefault();closeVisionDownload();}}><header className="continuity-overlay-header"><h2>{t("studio.run.reference.dlAsk")}</h2><button type="button" onClick={closeVisionDownload}>{t("studio.close")}</button></header><div className="wb-dock-panel"><p>{t("studio.run.latent.consent")}</p><DownloadPanel embedded installTarget={root} modelsDir={modelsDir} initialEntryIds={visionIds} filenameFilter={["clip_vision_g.safetensors"]} onStatus={visionDownloadStatus}/></div></dialog>}
 {latentDownload&&<dialog ref={latentDialog} data-latent-upscale-download className="continuity-overlay" aria-label={t('studio.run.latent.download')} onCancel={e=>{e.preventDefault();closeLatentDownload();}}><header className="continuity-overlay-header"><h2>{t('studio.run.latent.download')}</h2><button type="button" onClick={closeLatentDownload}>{t('studio.close')}</button></header><div className="wb-dock-panel"><p>{t('studio.run.latent.consent')}</p><DownloadPanel embedded installTarget={root} modelsDir={modelsDir} initialEntryIds={latentIds} filenameFilter={latentDownload==='minimax-h3'?['minimax_h3_latent_upscaler_2d_conv_v1_fp16.safetensors','minimax_h3_latent_upscaler_3d_conv_v1_bf16.safetensors','MiniMax H3 Latent Upscaler.safetensors','minimax h3 latent upscaler.safetensors','minimax_h3_latent_upscaler.safetensors']:['ltx-2.3-spatial-upscaler-x2-1.1.safetensors','LTX-2.3-Latent-Upscaler.safetensors']} onStatus={latentDownloadStatus}/></div></dialog>}
 {profilesOpen&&<RecipeProfilesDialog models={models??[]} profiles={recipeProfiles.profiles} onProfiles={recipeProfiles.setProfiles} stamps={recipeProfiles.stamps} endpoint={endpoint} inUse={recipeProfiles.inUse?.id} initial={profilesOpen.model} samplers={choices?.samplers??[]} schedulers={choices?.schedulers??[]} disabled={!native||scanning} onUse={applyRecipeProfile} onClose={()=>setProfilesOpen(null)}/>}
 {loraSetsOpen&&<LoraSetsDialog animaRemap={animaImage?{checked:animaLoraRemap,available:animaLoraAvailable,onChange:setAnimaLoraRemap}:undefined} root={modelsDir??endpoint} selected={loras} active={activeLoras.map(l=>l.name)} models={allLoraModels} onChange={setLoras} usable={m=>supportedLoraFormat(m)&&checkLoraForExecution(m).compatibility!=='blocked'} onClose={()=>setLoraSetsOpen(false)} onBrowse={()=>{setLoraSetsOpen(false);setDockTab('loras');}} loraSlots={family?.video?.modelSlots&&family.video.modelSlots.length>1?family.video.modelSlots.map(s=>({id:s.id,label:t(`studio.run.video.loraTarget.${s.id}`)})):undefined}/>}
 {referencesOpen&&refsTab&&!planVisible&&<ReferencesOverlay dropPrompt={dropPrompt} onDropItems={isH3Video(videoFamily)?stageReferenceDrops:undefined} manager={isH3Video(videoFamily)} subtitle={family?.name} pickerHint={t('studio.run.video.roles.pick')} onClose={()=>{setReferencesOpen(false);if(storyReferences.current){storyReferences.current=false;document.querySelector<HTMLButtonElement>('[data-story-open-references]')?.focus();}else referencesButton.current?.focus();}} picker={<MediaPanel toolbar={error?<p role="alert" className="error-message">{backendErrorText(error,t)}</p>:undefined} selected={rolePick} onSelect={setRolePick} roots={roots} outputRevision={outputRevision} controls={{query,onQuery:setQuery,sort,onSort:setSort,view:dockView,onView:setDockView,type:dockType,onType:setDockType}} marks={marks} actions={mediaActions}/>}>{!isH3Video(videoFamily)&&videoRoleEditor()}{refmods.length>0&&!isH3Video(videoFamily)&&<div className="wb-ref"><p>{t('studio.run.video.roles.unsupported')}</p><button type="button" className="wb-dock-action" data-video-refmods-clear onClick={()=>updateVideoMode({references:refs.length},()=>setRefmods([]))}>{t('studio.run.video.roles.remove',{role:t('studio.run.video.refmods')})}</button></div>}{(family?.video?.roles.includes('reference')||refs.length>0)&&<ReferencesPanel manager={isH3Video(videoFamily)} frames={{first:firstFrame,last:lastFrame,onRemove:removeVideoRole}} assignment={isH3Video(videoFamily)?videoRoleEditor(true):undefined} endpoint={endpoint} root={root} refs={refs} onChange={changeRefs} family={isH3Video(videoFamily)?videoFamily:'ltx-2'} seconds={video.seconds} label={refLabel} onAdd={addRefs} onPack={(adds,mods,replace)=>addRefs(adds,replace,mods)} inputRoot={roots.input} outputRoot={outputDir} refmods={refmods} onRefmods={next=>{if(next.length&&!family?.video?.mixReferences&&(firstFrame||lastFrame)){setError(t('studio.run.video.roles.mixing'));return;}updateVideoMode({references:roleReferenceCounts.current.refs+next.length},()=>{roleReferenceCounts.current.mods=next.length;setRefmods(next);});}} library={native&&endpoint.trim()?()=>readRefMods(endpoint):undefined} refmodCreate={native&&endpoint.trim()&&isH3Video(videoFamily)?{vae,audioVae,modelsDir:roots.models,vaes:family?componentFiles(models??[],family,'vaes'):[],audioVaes:family?componentFiles(models??[],family,'audioVaes'):[],upload:path=>uploadInput(endpoint,path),onKept:()=>setOutputRevision(r=>r+1)}:undefined} onInsert={insertTag}/>}</ReferencesOverlay>}
 {referencesOpen&&imageRefsButton&&<ReferencesOverlay dropPrompt={dropPrompt} onDropItems={h3Refs?stageReferenceDrops:undefined} manager={h3Refs} imageEdit={h3Refs} subtitle={h3Refs?`${family?.name} · ${t('studio.run.pipe.i2i')}`:undefined} onClose={()=>{setReferencesOpen(false);referencesButton.current?.focus();}} picker={<MediaPanel toolbar={error?<p role="alert" className="error-message">{backendErrorText(error,t)}</p>:undefined} selected={h3Refs?imageReferencePick:null} onSelect={item=>{if(h3Refs)setImageReferencePick(item);else if(item.path&&validReference(item))togglePromptRef(item as MediaItem&{path:string});}} roots={roots} outputRevision={outputRevision} controls={{query,onQuery:setQuery,sort,onSort:setSort,view:dockView,onView:setDockView,type:dockType,onType:setDockType}} marks={marks} actions={mediaActions}/>}>{h3Refs?<ImageReferencesManager managedDrops source={media} refs={imageRefs} selected={imageReferencePick} max={refMax} valid={validReference} onAdd={addH3ImageRefs} onSource={useAsSource} onClearSource={clearH3Source} onChange={setImageRefs} onInsert={insertTag} onReplace={replaceHistoryReference} replaceAllowed={historyReferenceCompatible} refmods={h3MaskedEdit?undefined:imageRefmods} onRefmods={h3MaskedEdit?undefined:(next:RefMod[])=>{setImageRefmods(next);if(next.length)setH3Denoise(1);}} ref2img={h3Image&&!h3MaskedEdit?h3Director:undefined} {...(h3Image&&!h3MaskedEdit?{onRef2Img:(on:boolean)=>{setH3Ref2Img(on);if(on)setH3Denoise(1);else setImageRefmods([]);}}:{})} library={native&&endpoint.trim()?()=>readRefMods(endpoint):undefined} endpoint={endpoint} refmodCreate={native&&endpoint.trim()&&h3Image&&!h3MaskedEdit?{vae,audioVae,modelsDir:roots.models,vaes:family?componentFiles(models??[],family,'vaes'):[],audioVaes:family?componentFiles(models??[],family,'audioVaes'):[],upload:path=>uploadInput(endpoint,path),onKept:()=>setOutputRevision(r=>r+1)}:undefined}/>:<div className="wb-image-references" data-image-references>{imageRefBar()}{imageRefmods.length>0&&<div className="wb-ref"><p>{t('studio.run.video.roles.unsupported')}</p><button type="button" className="wb-dock-action" data-image-refmods-clear onClick={()=>setImageRefmods([])}>{t('studio.run.video.roles.remove',{role:t('studio.run.video.refmods')})}</button></div>}</div>}</ReferencesOverlay>}
 {/* Keep H3 editors with their Workbench state; only their DOM lives in the retained Forge tab. */}
 {/* Plain positive/negative hammer clicks get the full PromptForge tab (seeded, see App);
   only H3 Director, music and continuity requests keep their inline writer here. */}
 {forgeHost&&(forgeContext||needsInlineForge(forgeRequest))&&createPortal(<section className="forge-tab" aria-label={t('studio.tab.forge')} data-h3-forge-tab>
  <ForgeButton inline active={forgeActive} endpoint={endpoint} root={root} dialect={forgeRequest?forgeRequestDialect:dialectOf(model?.family)} value={forgeRequest?forgeRequest.brief:positive} onApply={forgeRequest?text=>applyForgeField(forgeRequest,text):setPositive} h3={forgeRequest?.h3??forgeContext} segment={forgeRequest?.segment} context={forgeRequest?.context} tools={!forgeRequest||forgeRequest.field==='positive'?promptTools:undefined} onSegments={forgeRequest?.field==='style'?aceMetadata:undefined}/>
  {forgeContext&&<div className="forge-output">
   {frameVideo&&[firstFrame,lastFrame].map((item,i)=>item&&<div className="wb-wide" key={`${i}:${item.src}`} data-frame-people={i===0?'first':'last'}>
       <ReferencePeople key={item.src} prominent title={`${t(i===0?'forge.role.first-frame':'forge.role.last-frame')} · ${item.name}`} r={{item,second:0,strength:1,mediaMode:'video',who:[],...framePeople[item.src]}} label="" allowEmpty endpoint={endpoint} root={root} inputRoot={roots.input} outputRoot={outputDir} onChange={x=>setFramePeople(p=>({...p,[item.src]:{...p[item.src],...x}}))}/>
      </div>)}
   {pipeline==='ref2v'&&refs.map((r,i)=>r.item.media==='image'&&labelCharacters(forgeLabels(refs)[i]).length>0&&<div key={referenceKey(r,i)}>
    <ReferencePeople prominent title={r.item.name} r={r} label={forgeLabels(refs)[i]} endpoint={endpoint} root={root} inputRoot={roots.input} outputRoot={outputDir} onChange={x=>setRefs(current=>current.map((pick,j)=>j===i?{...pick,...x}:pick))}/>
   </div>)}
   </div>}
 </section>,forgeHost)}
 {showDials&&<dialog ref={dialsDialog} className="continuity-overlay" data-dials-settings aria-label={t('studio.run.dock.dials')} onCancel={e=>{e.preventDefault();closeDials();}}>
  <header className="continuity-overlay-header"><h2>{t('studio.run.dock.dials')}</h2><button ref={dialsClose} type="button" onClick={closeDials}>{t('studio.close')}</button></header>
  <div className="continuity-overlay-body"><DialStrip model={dialModel} still={!!imageDialModel} hint={imageDialModel?`studio.dials.hint.${family!.id}`:undefined} value={dialList} onChange={setDialList} files={dialFiles} listed={dialListed} gate={dialBlock} seconds={dialSpan.seconds} onRead={loadChoices} conflicts={dialConflicts} rackRef={rackButton} onOpenRack={imageDialModel?undefined:()=>setRackOpen(true)} onOpenPresets={()=>setDialPresetsOpen(true)} info={dialInfo.map} infoStatus={dialInfo.status} onRefreshInfo={dialBlock?undefined:dialInfo.refresh} onOpenCreate={imageDialModel?undefined:()=>setDialCreateOpen(true)}/></div>
 </dialog>}
 {showDials&&rackOpen&&!imageDialModel&&<DialRackDialog value={dialRows} onChange={setDialRows} files={dialFiles} listed={dialListed} gate={dialBlock} onRead={loadChoices} timeline={dialSpan} steps={steps} conflicts={dialConflicts} endpoint={endpoint} modelsDir={modelsDir} info={dialInfo.map} infoStatus={dialInfo.status} onRefreshInfo={dialBlock?undefined:dialInfo.refresh} pipeline={dialPipeline} onClose={()=>{setRackOpen(false);rackButton.current?.focus();}}/>}
 {showDials&&dialPresetsOpen&&!rackOpen&&<DialPresetsDialog endpoint={endpoint} rows={dialList} seconds={dialSpan.seconds} still={!!imageDialModel} onLoad={setDialList} onClose={()=>setDialPresetsOpen(false)}/>}
 {showDials&&dialCreateOpen&&<DialCreateDialog endpoint={endpoint} modelsDir={modelsDir} onClose={()=>setDialCreateOpen(false)} onSaved={()=>loadChoices()}/>}
 {regionsHere&&regionsOpen&&!planVisible&&<RegionEditorDialog value={regions} onChange={setRegions} size={outputSize} gate={regionBlock} untested={!regionsChecked(family?.id)} root={root} target={nativeTarget(dialectOf(model?.family))??'generic'} onClose={()=>{setRegionsOpen(false);regionsButton.current?.focus();}}/>}
 {continuityOpen&&continuityAvailable&&!planVisible&&<ContinuityOverlay blocker={dialTransitionBlock?t('studio.dials.conflict.transition'):undefined} captureTransition={continuityAvailable&&videoFamily&&model&&split&&naming!==null&&!dialTransitionBlock?()=>{
    const epoch=admissionEpoch.current,capturedEndpoint=endpoint,uploads=new Set<string>();
    const identify=(item:MediaItem,force=false)=>{const name=!force&&comfyName(item);if(name)return name;uploads.add(item.path!);return item.path!;};
    const intent=structuredClone(buildVideoIntent(videoFamily,naming,optionsPref.output??defaultVideoOutput,identify));
    return {admissionEpoch:epoch,intent,prepare:async()=>{
      const names=new Map(await Promise.all([...uploads].map(async path=>[path,await uploadInput(capturedEndpoint,path)] as const)));
      return JSON.parse(JSON.stringify(intent),(key,value:unknown)=>['image','file','sourceVideo','firstFrame','lastFrame'].includes(key)&&typeof value==='string'&&names.has(value)?names.get(value):value) as VideoIntentV1;
    }};
  }:undefined} protectProblem={continuityH3?protectProblem:undefined} clipRefine={continuityH3&&refinableHere?clipRefine(plan.session):undefined} endpoint={endpoint} root={root} forgeContext={continuityH3?forgeContext:undefined} family={continuityLtx?'ltx':'h3'} outputRoot={outputDir} mainPrompt={positive} onMainPrompt={setPositive} refs={refs} onRefs={changeRefs} onOpenReferences={refsTab?()=>{storyReferences.current=true;setReferencesOpen(true);}:undefined} frames={{first:firstFrame?.name,last:frameVideo&&lastFrame?lastFrame.name:undefined}} allowReferences={continuityReferences&&continuityH3} plan={plan} onChange={setPlan} onRun={runner.runPlan} sourceRebound={sourceRebound} onOpenPromptForge={onOpenPromptForge} applyAction={continuityApply} onApplied={()=>setContinuityApply(null)} running={autoPlan||resolving||!!planRun.current||!!current} disabled={!native||busy||admissionBlocked||!isVideo||!!continuitySizeError||wildcardPacks.pending||unavailable.length>0} onClose={()=>{setContinuityOpen(false);continuityButton.current?.focus();}}/>}
 </div></>;
}
