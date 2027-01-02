import { revealLabel } from '../../lib/host';
import { validMovieName, movieFileStem } from '../../lib/movieManifest';
import { useEffect, useMemo, useRef, useState } from 'react';
import { convertFileSrc, invoke, isTauri } from '@tauri-apps/api/core';
import { useI18n } from '../../i18n/I18nProvider';
import { LORA_STRENGTH, SCENE_FAMILIES, sceneDials, setFileSeconds, setMovieDials, setMovieLoras, movieLorasFor, setMovieRefmods, setSceneDials, followMusic, type MixMode, type MusicMade, musicPerScene, songMode, sceneFamily, setMovieModel, isSceneFamily, MIX_LIMITS, SAMPLING_LIMITS, manifestProblem, setRender, setShotSampling, roleOf, assignMedia, dropMedia, scenesUsing, setTransition, type MediaRole, addMedia, addScene, removeMedia, setMediaNote, markResultsMissing, removeScene, setWanted, setRemake, musicOn, bulkMedia, type MediaBulk, WANTED_LIMITS, moveScene, moveMedia, setEverywhere, sceneGroup, scenesSeconds, setMix, setMusicFile, setSceneInputs, setSceneSeconds, setShotLoras, setShotModel, reviseItem, newMovie, setBrief, setItemTitle, setLocked, editItem, type MovieItem, type MovieManifest, type SceneOrder } from '../../lib/movieManifest';
import { cancelLlm, llmCancelled, llmSetupEvent, type LlmModel } from '../../lib/llm';
import { applyMusic, applyPlan, inputsLine, actualSeconds, dialogueRoom, withoutPlanPlacements, planWithPaths, type ApplyOptions, musicDiff, planDiff, promptLimit, segmentLimits, type MusicCheck, type PlanCheck, type PlanMode, type StoryPlan } from '../../lib/movieStory';
import { listPlannerModels, logMovieNotice, musicBudget, musicPayload, outlineBudget, plannerDestination, plannerPayload, requestMusic, requestOutline, requestOutlineMusic, requestReview, requestRevision, requestScene } from '../../lib/movieStoryRun';
import { REWRITE_REASONS, fingerprint, placedBasis, sceneBasis, staleScenes, type SceneBasis } from '../../lib/movieOutlineRewrite';
import { CONTEXT_CHOICES, DEFAULT_CONTEXT, WANTED_FIT_KEYS, wantedFit, wantedFor, autoScenes, fitMovieToTrack, fitsTrack, trackGap, composePlan, existingSceneContext, outlineMusicRequest, outlineRequest, outlineSceneContext, reviewWindows, type ContinuityIssue, type Outline, type WrittenScene } from '../../lib/moviePlanSteps';
import { finishOutline, followOrder, followOutlineWarnings, orderProblem, outlineGaps, sameOrder, withMovieTimes } from '../../lib/movieOutlineEdit';
import { INSTRUCTION_MAX, outlineDiff, reviseRequest, type OutlineRevision } from '../../lib/movieOutlineRevise';
import { recordShotRun, shotHandoff, type ShotEnv } from '../../lib/movieSegments';
import { chainHandoff, chainOf } from '../../lib/movieChainRun';
import { chainResume, resumeSessions, type ChainClips, type ChainResume } from '../../lib/movieChainResume';
import { MUSIC_FAMILIES, isRestrictedMusicFamily, lyricsFit, mixMusic, musicInfo, mixPlan, musicHandoff, musicSeconds, pickMusic, recordGeneratedMusic, recordScore, setMusicFields, setMusicLoras, setMusicOn, setMusicPrompt, styleText } from '../../lib/movieMusic';
import { MUSIC_BPM, MUSIC_PRESETS, musicPreset, presetDialect, presetName, styleFor } from '../../lib/musicPresets';
import { speedOf, speeds, type Speed } from '../../lib/overdrive';
import { MOVIE_RESOLUTIONS, modelVariant, movieExact, movieRender, movieSize, shotSampling } from '../../lib/movieRender';
import { SHOT_FAMILY } from '../../lib/movieSegments';
import { aceLanguages } from '../../lib/musicIntent';
import { showPartsEvent, type NativeEnvironmentInfo } from '../../lib/setup';
import { forgetPref, isString, rawPref, readPref, usePref, writePref } from '../../lib/preferences';
import { cancelForge, forgeError, forgeModels, nativeForgeCancel, type ForgeModels } from '../../lib/forge';
import { forgeMusic, musicWriterApplies } from '../../lib/movieMusicForge';
import { addSongScene, fitSong, parseTimed, plainLines, removeSongScene, setSongSceneSeconds, singsIn, songSpan, sungIn } from '../../lib/movieSong';
import { chainPlan, firstTakeFrames } from '../../lib/movieChains';
import { dialTimeline } from '../../lib/dialCurve';
import { componentFiles, type ComponentFamily } from '../../lib/modelComponents';
import { readH3Session, readRefMods, uploadInput } from '../../lib/jobs';
import type { LocalModel } from '../../lib/models';
import { MovieRefMods } from './MovieReferences';
import { MovieDialogueEditor, MovieIdentities, MovieMediaIdentity } from './MovieDirectorEditor';
import { MovieLoras } from './MovieLoras';
import { SceneDials, dialSummary } from './SceneDials';
import { modelFolders } from '../../lib/analysis';
import { MovieSong } from './MovieSong';
import { forgeCanvas, forgedPatch, needsForge, sceneForgeJob, type SceneForgeSettings } from '../../lib/movieForge';
import { AssemblyError, assemblyPlan, assembleMovie, recordFilm } from '../../lib/movieAssemble';
import { realAssembleDeps, stopAssemblyJob } from '../../lib/movieAssembleRun';
import { advanceItemEpochs, canApplyMusicGeneration, canApplySceneStep, canCompleteFilm, canCompleteMix, captureFilmSubmission, captureMixSubmission, captureMusicSubmission, captureSceneSubmission, needsStitch, nextMovieStep, type MovieRunCaps, pendingTargetShot, recordCompletedChainShot, shouldRestitchAfterShot, type PendingGeneration, type SceneInputContext, type ShotOrigin, type SubmittedFilm, type SubmittedMix } from '../../lib/movieRun';
import type { JobStatus } from '../../lib/jobs';
import { AspectPicker, resolutionLabel } from '../studio/AspectPicker';
import type { MediaRoots } from '../media/MediaLibrary';
import { SceneInputMarks, SceneInputs } from './SceneInputs';
import { MovieTimeline, sceneState, type MoviePanelTarget } from './MovieTimeline';
import { MoviePanel } from './MoviePanel';
import { MoviePlayer } from './MoviePlayer';
import { MovieMediaPool, MovieMediaSettings, describeMediaClip, describeMediaPicture } from './MovieMedia';
import { MovieRunPreview } from './MovieRunPreview';
import { previewMovieRun } from '../../lib/movieRunPreview';
import { MovieOutlineEditor } from './MovieOutlineEditor';
import { MovieOutlineProposal } from './MovieOutlineProposal';
import { MovieGoneMedia, MoviePlanPreview } from './MoviePlanPreview';
import { MovieBar, MovieKinds, MovieNeeds, MovieStep, type MovieMain } from './MovieGuide';
import { GUIDE_STEPS, MOVIE_KINDS, guideNeeds, guideStage, movieKind, nextGuideAction, planReady, type GuideNeed, type GuidePlan, type GuideRun, type GuideStep, type MovieKind, type NeedKey } from '../../lib/movieGuide';
import '../downloads/installedGallery.css';
import builtinFamilies from '../../families/builtin.json' with { type: 'json' };
import { findInLibrary, modelsForFamilies, type WizardHandoff, type WizardModel, type WizardRun } from '../../lib/wizards';
import { checkMovie, listMovies, movieHasContent, movieName, newMovieId, openMovie, keepUnreadableDraft, removeMovie, saveMovie, type MovieCheck, type MovieList } from '../../lib/movies';

const fileName = (p: string) => p.split(/[\\/]/).pop() ?? p;
/** The movie being edited survives leaving the tab, switching wizards and restarting the app (saved movies stay explicit files). */
const DRAFT_KEY = 'wizards.movie.draft';
/** The pattern example shown inside the movie filename field. */
const SCENE_PATTERN_EXAMPLE = 'scene_%scene%';
/** A draft this version cannot read waits here until it is a file beside the saved movies. */
const UNREADABLE_KEY = 'wizards.movie.draftUnreadable';
const DRAFT_MAX_CHARS = 2_000_000;
type MovieDraft = { movie: MovieManifest; dirty: boolean };
/** The planner's context window per language model (`provider:id`), chosen next to the model. */
const CONTEXT_KEY = 'wizards.movie.llmContext';
const isContexts = (v: unknown): v is Record<string, number> => !!v && typeof v === 'object' && !Array.isArray(v) && Object.values(v).every(n => (CONTEXT_CHOICES as readonly number[]).includes(n as number));
/**
 * A stepped plan in progress: the approved outline and every scene written so far (kept across leaving the tab and restarting, for the
 * movie it belongs to). `approved` = the outline was accepted and scenes are being written.
 */
type MusicPart = Pick<StoryPlan, 'music' | 'musicLyrics' | 'musicBpm'>;
/**
 * `reviewed`: the continuity review ran (and the scenes it flagged were rewritten once). `basis`: what each written scene was written
 * from, so that after an edit only the scenes it reaches are written again (`movieOutlineRewrite.ts`); `musicBasis` the same for the music.
 * `order`: which movie scene each outline scene lands on, once scenes were added, removed or moved (by position before). `revision`: an
 * outline changed by an instruction that waits to be accepted or rejected.
 */
interface PlanJob { order?: SceneOrder; revision?: OutlineRevision & { instruction: string }; basis?: (SceneBasis | null)[]; musicBasis?: string; musicErrors?: string[]; movieId: string; mode: PlanMode; rePlaceMine?: boolean; outline: Outline; warnings: string[]; approved: boolean; written: (WrittenScene | null)[]; failed: { n: number; error: string }[]; reviewed?: boolean; fixes?: { scene: number; problem: string; fixed: boolean }[]; music?: MusicPart; musicDone: boolean }
const JOB_KEY = 'wizards.movie.planJob';
const LAST_PLAN_KEY = 'wizards.movie.lastPlan';
/** What the open movie is going to be, as chosen on the first screen (`lib/movieGuide.ts`). */
const KIND_KEY = 'wizards.movie.kind';
const isKind = (v: unknown): v is { id: string; kind: MovieKind } => { const x = v as { id: string; kind: MovieKind }; return !!x && typeof x.id === 'string' && MOVIE_KINDS.includes(x.kind); };
const isJob = (v: unknown): v is PlanJob => { const j = v as PlanJob; return !!j && typeof j === 'object' && typeof j.movieId === 'string' && (j.mode === 'suggest' || j.mode === 'write') && !!j.outline?.plan && Array.isArray(j.outline.plan.segments) && Array.isArray(j.outline.cast) && Array.isArray(j.written) && j.written.length === j.outline.plan.segments.length && (j.basis === undefined || Array.isArray(j.basis) && j.basis.length === j.written.length) && Array.isArray(j.failed) && typeof j.approved === 'boolean'
  && (j.order === undefined || Array.isArray(j.order?.lands) && j.order.lands.length === j.written.length && Array.isArray(j.order.dropped))
  && (j.revision === undefined || Array.isArray(j.revision?.outline?.plan?.segments) && Array.isArray(j.revision.outline.cast) && Array.isArray(j.revision.from) && j.revision.from.length === j.revision.outline.plan.segments.length && Array.isArray(j.revision.warnings)); };
/** The finished plan waiting for *Apply plan* (hours of model time): kept like the draft, for the movie it belongs to. */
interface KeptPlan { movieId: string; mode: PlanMode; check: PlanCheck; opts: ApplyOptions; continuity: { scene: number; problem: string; fixed: boolean }[] | null }
const CHECK_KEY = 'wizards.movie.planCheck';
const isKeptPlan = (v: unknown): v is KeptPlan => { const k = v as KeptPlan; return !!k && typeof k === 'object' && typeof k.movieId === 'string' && (k.mode === 'suggest' || k.mode === 'write') && Array.isArray(k.check?.plan?.segments) && Array.isArray(k.check.errors) && Array.isArray(k.check.warnings) && !!k.opts && typeof k.opts === 'object' && (k.continuity === null || Array.isArray(k.continuity)); };
/** Plans stored up to 0.4.32 named their media by position in the pool of the movie stored with them. */
const jobWithPaths = (j: PlanJob, m: MovieManifest): PlanJob => {
  const own = <T extends Outline>(o: T): T => ({ ...o, plan: planWithPaths(o.plan, m) });
  return { ...j, outline: own(j.outline), ...(j.revision ? { revision: { ...j.revision, outline: own(j.revision.outline) } } : {}) };
};
/** What Generate is making for this movie right now: scene ids, or `music`. Still there at the next start, it was cut off. */
interface InFlight { movieId: string; ids: string[] }
const INFLIGHT_KEY = 'wizards.movie.inFlight';
const isInFlight = (v: unknown): v is InFlight => { const x = v as InFlight; return !!x && typeof x.movieId === 'string' && Array.isArray(x.ids) && x.ids.every(i => typeof i === 'string'); };
const readDraft = (): MovieDraft | null => readPref<MovieDraft | null>(DRAFT_KEY, null, (v): v is MovieDraft => !!v && typeof v === 'object' && typeof (v as MovieDraft).dirty === 'boolean' && manifestProblem((v as MovieDraft).movie) === undefined);
const languageLabel = (code: string, locale: string) => { try { return `${new Intl.DisplayNames([locale], { type: 'language' }).of(code) ?? code} (${code})`; } catch { return code; } };

/**
 * Movie Maker, first stages (UX-22d2): Brief and Cast / references. This only edits and saves the movie plan; nothing here generates,
 * submits a job or analyses a picture, and reopening a saved movie never resumes anything.
 */
const PLAN_FAMILY = 'minimax-h3';
/** Servers the user said not to be asked about again (host and port). */
const TRUSTED_KEY = 'wizards.movie.trustedServers';
const isHosts = (v: unknown): v is string[] => Array.isArray(v) && v.length <= 50 && v.every(x => typeof x === 'string');
/** Whether something may go to this planner only after a question. */
const mustAsk = (where: { remote: boolean; host: string }) => where.remote && !readPref(TRUSTED_KEY, [], isHosts).includes(where.host);
/** The video model and the planner chosen last, for the next movie. */
const LAST_MODEL_KEY = 'wizards.movie.lastModel', LAST_LLM_KEY = 'wizards.movie.lastLlm';
/** The movie's default video model: the chosen one, else the one chosen last, else a turbo variant, else the first of its family (MiniMax H3 unless the movie is made with LTX). */
const movieModel = (m: MovieManifest, all: readonly WizardModel[]) => {
  const family = m.render?.family ?? 'minimax-h3', list = modelsForFamilies([family], all), last = readPref(LAST_MODEL_KEY, '', isString);
  return list.find(x => x.name === m.render?.model) ?? list.find(x => x.name === last) ?? list.find(x => !!modelVariant(family, x.name)) ?? list[0];
};
/** The planner to begin with: the one chosen last, else Prompt Forge's model, else the first that is not one of Prompt Forge's own prompt writers. */
const firstPlanner = (list: readonly LlmModel[]): string => {
  const keys = list.map(m => `${m.provider}:${m.id}`), wanted = [readPref(LAST_LLM_KEY, '', isString), readPref('forge.model', '', isString)];
  return wanted.find(k => keys.includes(k)) ?? keys.find(k => !/promptforge/i.test(k)) ?? keys[0] ?? '';
};
const familyData = (id: string) => (builtinFamilies as { id: string; name: string; loraFamily?: string }[]).find(f => f.id === id);
/** The family a model family's LoRAs are listed under (LTX 2.5 takes LTX 2.3's). */
const loraFamilyOf = (id: string) => familyData(id)?.loraFamily ?? id;
export interface MovieMakerProps {
  /** The environment root Prompt Forge and Chat use for their LLM configuration and models (not the models folder). */
  root?: string;
  /** Model folders (Generate's own): where Whisper for a song's lyrics is looked for. */
  folders?: { models?: string; extraModels?: string[] };
  /** Input/output folders for the media panel the scene inputs are picked from (Generate's own). */
  mediaRoots?: MediaRoots;
  /** Backend address for the final Join (Continuity's Join clips recipe). */
  endpoint?: string;
  /** Installed models as the Dark Wizards tab scanned them (null while unknown). */
  models?: WizardModel[] | null;
  /** Hands a shot to Generate as an ordinary draft (optionally running it); the result comes back through `outcome`. */
  onPrepare?: (handoff: Omit<WizardHandoff, 'n'>) => void;
  outcome?: { n: number; error?: string; run?: WizardRun };
  handoff?: number;
  /** What Movie Maker is working on right now ('' = nothing), so the wizard list can show it while another wizard is open. */
  onWorking?: (text: string) => void;
  /** Reports whether *Make the movie* is under way, between its Generate jobs too. */
  onRunning?: (running: boolean) => void;
  /** Why no hand-over may be sent right now ('' = free): what Generate is running. Gates the buttons only, never the run's own steps. */
  busyReason?: string;
}
function MovieFileName({ value, placeholder, onChange, scene = false }: { value?: string; placeholder?: string; onChange: (v?: string) => void; scene?: boolean }) {
  const { t } = useI18n();
  const [draft, setDraft] = useState(value ?? '');
  useEffect(() => setDraft(value ?? ''), [value]);
  const invalid = !!draft && !validMovieName(draft);
  return <label className="forge-field">
    <span>{t(scene ? 'wizards.movie.fileStem' : 'wizards.movie.filePattern')}</span>
    <input maxLength={80} data-movie-filename={scene ? 'scene' : 'movie'} placeholder={placeholder} value={draft}
      aria-invalid={invalid} onChange={e => {
        const name = e.target.value;
        setDraft(name);
        if (!name || validMovieName(name)) onChange(name || undefined);
      }} onBlur={() => { if (invalid) setDraft(value ?? ''); }}/>
    <small role={invalid ? 'alert' : undefined}>{t(invalid ? 'wizards.movie.fileError' : 'wizards.movie.fileHint')}</small>
  </label>;
}

export function MovieMaker({ root, mediaRoots, folders = {}, endpoint, models = null, onPrepare, outcome, handoff, onWorking, onRunning, busyReason = '' }: MovieMakerProps) {
  const { t, locale } = useI18n();
  const native = isTauri();
  const restored = useRef<MovieDraft | null | undefined>(undefined);
  const unreadable = useRef<string | null>(null);
  if (restored.current === undefined) {
    restored.current = readDraft();
    const text = restored.current ? null : rawPref(DRAFT_KEY);
    unreadable.current = text && text !== 'null' ? text : readPref(UNREADABLE_KEY, null, isString);
    // The new draft takes the old one's place within moments.
    if (unreadable.current) { forgetPref(DRAFT_KEY); writePref(UNREADABLE_KEY, unreadable.current); }
  }
  const [movie, setMovie] = useState<MovieManifest>(() => restored.current?.movie ?? newMovie(newMovieId(), ''));
  const [dirty, setDirty] = useState(() => restored.current?.dirty ?? false);
  const [draft, setDraft] = useState(1);
  const draftRef = useRef(1);
  const openSeq = useRef(0);
  const movieRef = useRef(movie); movieRef.current = movie;
  const epochsRef = useRef<Map<string, number>>(new Map());
  const musicMade = useRef<Map<string, MusicMade>>(new Map());
  // Every change is kept as the working draft (debounced); a saved movie file is still only written by *Save movie*.
  useEffect(() => {
    const id = window.setTimeout(() => { const text = JSON.stringify({ movie, dirty }); if (text.length <= DRAFT_MAX_CHARS) writePref(DRAFT_KEY, { movie, dirty }); else forgetPref(DRAFT_KEY); }, 300);
    return () => window.clearTimeout(id);
  }, [movie, dirty]);
  const latest = useRef({ movie, dirty }); latest.current = { movie, dirty };
  const updateMovie = (next: MovieManifest, nextDirty: boolean, freshDraft = false) => {
    // Music for the scenes switched back before anything was made again: they are up to date again.
    if (freshDraft) musicMade.current = new Map(); else next = followMusic(movieRef.current, next, musicMade.current);
    epochsRef.current = freshDraft ? new Map() : advanceItemEpochs(movieRef.current, next, epochsRef.current);
    movieRef.current = next;
    latest.current = { movie: next, dirty: nextDirty };
    setMovie(next);
    setDirty(nextDirty);
  };
  useEffect(() => () => { const d = latest.current; if (JSON.stringify(d).length <= DRAFT_MAX_CHARS) writePref(DRAFT_KEY, d); }, []);
  useEffect(() => {
    const text = unreadable.current;
    if (!text) return;
    unreadable.current = null;
    if (!native) { setError(t('wizards.movie.draftHeld')); return; }
    void keepUnreadableDraft(text).then(path => { forgetPref(UNREADABLE_KEY); setError(t('wizards.movie.draftKept', { path })); }, () => setError(t('wizards.movie.draftHeld')));
  }, []); // eslint-disable-line react-hooks/exhaustive-deps
  const [saved, setSaved] = useState<MovieList | null>(null);
  const [note, setNote] = useState(() => restored.current?.dirty ? t('wizards.movie.restored') : '');
  const [error, setError] = useState('');
  const [gone, setGone] = useState<MovieCheck | null>(null);
  // Which card's settings are open in the non-blocking panel (a scene, the music or the film).
  const [panel, setPanel] = useState<MoviePanelTarget>(null);
  const [describing, setDescribing] = useState(false);
  // Media picked for one setting at once (the media cards' boxes), and what that setting could not do.
  const [mediaSel, setMediaSel] = useState<string[]>([]);
  const [bulkNote, setBulkNote] = useState('');
  const [refused, setRefused] = useState<string[]>([]);
  const [inputsOpen, setInputsOpen] = useState('');
  // The Dial Rack that is open: a scene's id, `movie` for the rack of every scene, '' for none.
  const [dialsOpen, setDialsOpen] = useState('');
  // How many scenes had no room left when a medium was marked *in every scene* (MiniMax H3 takes at most 12 references).
  const [everywhereNote, setEverywhereNote] = useState<{ path: string; scenes: number } | undefined>();
  const [keptPlan] = useState<KeptPlan | null>(() => { const k = readPref<KeptPlan | null>(CHECK_KEY, null, isKeptPlan); return k && restored.current && k.movieId === restored.current.movie.id ? { ...k, check: { ...k.check, plan: planWithPaths(k.check.plan!, restored.current.movie) } } : null; });
  const [planMode, setPlanMode] = useState<PlanMode>(keptPlan?.mode ?? 'suggest');
  const [llm, setLlm] = useState<LlmModel[] | null>(null);
  const [llmKey, setLlmKey] = useState('');
  const [contexts, setContexts] = useState<Record<string, number>>(() => readPref(CONTEXT_KEY, {}, isContexts));
  const context = contexts[llmKey] ?? DEFAULT_CONTEXT;
  const setContext = (n: number) => { const next = { ...contexts, [llmKey]: n }; setContexts(next); writePref(CONTEXT_KEY, next); };
  const [job, setJobState] = useState<PlanJob | null>(() => { const j = readPref<PlanJob | null>(JOB_KEY, null, isJob); return j && restored.current && j.movieId === restored.current.movie.id ? jobWithPaths(j, restored.current.movie) : null; });
  const jobRef = useRef(job); jobRef.current = job;
  const setJob = (next: PlanJob | null) => { jobRef.current = next; setJobState(next); if (next) writePref(JOB_KEY, next); else forgetPref(JOB_KEY); };
  // The last finished plan's outline and scene texts, so that the plan can still be changed by an instruction after it was used.
  const [lastPlan, setLastPlan] = useState<PlanJob | null>(() => { const j = readPref<PlanJob | null>(LAST_PLAN_KEY, null, isJob); return j && restored.current && j.movieId === restored.current.movie.id ? j : null; });
  const keepPlan = (j: PlanJob) => { const { order: _o, revision: _r, ...plan } = j; setLastPlan(plan); writePref(LAST_PLAN_KEY, plan); };
  const [writing, setWriting] = useState<{ kind: 'scene' | 'review' | 'fix' | 'music' | 'forge'; n: number; total: number; title: string } | null>(null);
  const stopWriting = useRef(false);
  // *Stop after this scene* was pressed: the button now offers to end the request at once.
  const [stopping, setStopping] = useState(false);
  /** The planner request under way ('' = none), so that it can be ended instead of only having its answer ignored. */
  const plannerId = useRef('');
  const nextPlannerId = () => plannerId.current = crypto.randomUUID();
  /** Prompt Forge is refining the planner's music: its own Stop ends that, and the planner's text is kept. */
  const forgingMusic = useRef(false);
  const cancelPlanner = () => { if (forgingMusic.current) void nativeForgeCancel().catch(() => undefined); else if (plannerId.current) void cancelLlm(plannerId.current).catch(() => undefined); };
  // *Change the outline by an instruction*: the text, and the request under way (its number: a cancelled one's answer is not taken).
  const [instruction, setInstruction] = useState('');
  const [revising, setRevising] = useState(false);
  const revisionRun = useRef(0);
  const [sceneProposal, setSceneProposal] = useState<{ id: string; scene: WrittenScene; forged?: boolean } | null>(null);
  const [rewriting, setRewriting] = useState('');
  // *Place my media again*: a suggested plan may also move media you put into scenes yourself (off: your placements are binding).
  const [rePlaceMine, setRePlaceMine] = useState(false);
  /** How a plan of this mode treats existing media placements, and the movie as that plan sees it. */
  const planOpts = (mode: PlanMode, mine = rePlaceMine): ApplyOptions => mode === 'suggest' ? { replan: true, ...(mine ? { rePlaceMine: true } : {}) } : {};
  const planView = (m: MovieManifest, mode: PlanMode, mine = rePlaceMine) => withoutPlanPlacements(m, planOpts(mode, mine));
  /** The same for a stepped plan: also with the scenes in the order its outline was given. */
  const jobOpts = (j: PlanJob): ApplyOptions => ({ ...planOpts(j.mode, !!j.rePlaceMine), ...(j.order ? { order: j.order } : {}) });
  const jobView = (m: MovieManifest, j: PlanJob) => withoutPlanPlacements(m, jobOpts(j));
  const [checkOpts, setCheckOpts] = useState<ApplyOptions>(keptPlan?.opts ?? {});
  // What the continuity review of the shown proposal found (null = no review ran).
  const [continuity, setContinuity] = useState<{ scene: number; problem: string; fixed: boolean }[] | null>(keptPlan?.continuity ?? null);
  const [planning, setPlanning] = useState(false);
  const [ask, setAsk] = useState<{ host: string; chars: number; scenes: number; mode: PlanMode | 'music'; /** Asked once for the whole one-button run, its pictures included. */ goal?: GuideRun['goal']; pictures?: number } | null>(null);
  const [askNoMore, setAskNoMore] = useState(false);
  /** The server the run under way may send to: allowed once at its start. */
  const granted = useRef('');
  const [musicCheck, setMusicCheck] = useState<MusicCheck | null>(null);
  const [musicReplace, setMusicReplace] = useState(false);
  const [check, setCheck] = useState<PlanCheck | null>(keptPlan?.check ?? null);
  // Kept until it is applied, discarded or replaced; leaving the tab or restarting must not cost the whole writing run.
  useEffect(() => {
    if (check?.plan) writePref(CHECK_KEY, { movieId: movieRef.current.id, mode: planMode, check, opts: checkOpts, continuity } satisfies KeptPlan);
    else forgetPref(CHECK_KEY);
  }, [check, checkOpts, continuity, planMode]);
  const limits = segmentLimits(PLAN_FAMILY);
  const h3Models = models ? modelsForFamilies([PLAN_FAMILY], models) : [];
  // The default video model is part of the movie (its Steps/CFG belong to it); the first installed one when unset or gone.
  const render = movieRender(movie);
  const videoModel = movieModel(movie, models ?? []);
  const defaultFamily = movie.render?.family ?? SHOT_FAMILY;
  const familyOf = (g: MovieItem) => sceneFamily(movie, g);
  const startFor = (shot?: MovieItem) => shotSampling(movie, shot, shot ? familyOf(shot) ?? SHOT_FAMILY : defaultFamily, shot?.model || videoModel?.name || '', videoModel?.name ?? '');
  const movieSampling = startFor();
  const variant = videoModel ? modelVariant(defaultFamily, videoModel.name) : undefined;
  const fixedSize = movieSize(movie.aspect, render.resolution, defaultFamily) && (movieExact(movie.aspect, render.resolution) ?? movieSize(movie.aspect, render.resolution, defaultFamily));
  // The shot/chain/music Generate is making for us: active job ownership is global across drafts and released only when settled,
  // while permission to publish a result is checked separately against the current draft, revisions and effective submitted inputs.
  const sent = useRef<PendingGeneration | null>(null);
  const [activePending, setActivePending] = useState<PendingGeneration | null>(null);
  const setPending = (next: PendingGeneration | null) => { sent.current = next; setActivePending(next); };
  // Read before the effect below clears it. Nothing is started again: the person decides.
  const [cutOff, setCutOff] = useState<InFlight | null>(() => { const x = readPref<InFlight | null>(INFLIGHT_KEY, null, isInFlight); return x && x.ids.length && x.movieId === restored.current?.movie.id ? x : null; });
  useEffect(() => {
    if (!activePending?.run) { forgetPref(INFLIGHT_KEY); return; }
    setCutOff(null);
    writePref(INFLIGHT_KEY, { movieId: movieRef.current.id, ids: activePending.kind === 'music' ? ['music'] : activePending.shots.map(x => x.id).filter(id => !activePending.completedIds.includes(id)) } satisfies InFlight);
  }, [activePending]);
  const [shotState, setShotState] = useState<{ draft: number; id: string; state: string; error?: string } | null>(null);
  const [chainBusy, setChainBusy] = useState(false);
  const chainBusyRef = useRef(false);
  const setChainActive = (next: boolean) => { chainBusyRef.current = next; setChainBusy(next); };
  const isGenBusy = () => (!!sent.current && sent.current.run) || chainBusyRef.current;
  const currentShotState = shotState?.draft === draft ? shotState : null;
  const making = (!!activePending && activePending.run) || chainBusy;
  // A shot's own model and LoRAs are checked against what is installed before anything is handed over.
  const modelsRef = useRef(models); modelsRef.current = models;
  const h3Loras = models ? models.filter(x => x.category === 'loras' && x.family === PLAN_FAMILY) : [];
  // A scene may use an LTX model of its own (UX-22d7b1); or as the movie's default (UX-22d7b4).
  const ltxModels = models ? modelsForFamilies(SCENE_FAMILIES, models) : [];
  const lorasFor = (g: MovieItem) => { const f = familyOf(g); return f ? (models ?? []).filter(x => x.category === 'loras' && x.family === loraFamilyOf(f)) : h3Loras; };
  const envOf = (all: readonly WizardModel[]): ShotEnv => ({
    resolveModel: name => { const x = modelsForFamilies([PLAN_FAMILY, ...SCENE_FAMILIES], all).find(y => y.name === name); return x && { name: x.name, path: x.path, ...(isSceneFamily(x.family) ? { family: x.family } : {}) }; },
    hasLora: (name, family) => all.some(x => x.category === 'loras' && x.name === name && x.family === (family ? loraFamilyOf(family) : PLAN_FAMILY)),
  });
  const env = envOf(models ?? []);
  // MiniMax H3's saved references: the library, and what making or opening one from a scene's Inputs needs.
  const refmodLibrary = native && endpoint?.trim() ? () => readRefMods(endpoint) : undefined;
  const refmodBackend = useMemo(() => {
    const family = familyData(PLAN_FAMILY) as ComponentFamily | undefined;
    if (!native || !endpoint?.trim() || !models || !family) return undefined;
    const vaes = componentFiles(models as LocalModel[], family, 'vaes'), audioVaes = componentFiles(models as LocalModel[], family, 'audioVaes');
    return { vae: vaes[0] ?? '', audioVae: audioVaes[0] ?? '', vaes, audioVaes, modelsDir: folders.models, upload: (path: string) => uploadInput(endpoint, path) };
  }, [native, endpoint, models, folders.models]);
  // With only LTX installed a movie that has no scenes and no chosen model yet is an LTX movie from the start.
  const onlyLtx = !!models && !h3Models.length ? ltxModels[0] : undefined;
  useEffect(() => {
    const cur = movieRef.current;
    if (!onlyLtx || !isSceneFamily(onlyLtx.family) || cur.render?.model || cur.items.some(i => i.kind === 'segment')) return;
    updateMovie(setMovieModel(cur, onlyLtx.name, onlyLtx.family), latest.current.dirty);
  }, [onlyLtx?.path, movie.id]); // eslint-disable-line react-hooks/exhaustive-deps
  const sceneCtxFor = (m: MovieManifest): SceneInputContext => {
    const all = modelsRef.current ?? [];
    const def = movieModel(m, all);
    return { defaultModel: def && { name: def.name, path: def.path }, toSrc: convertFileSrc, env: envOf(all), track: trackInfoRef.current ?? undefined };
  };
  const forgeNote = useRef('');
  const makeShot = (id: string, run: boolean, origin: ShotOrigin = 'manual'): boolean => {
    if (isGenBusy() || !onPrepare || !videoModel) return false;
    if (referenceMode && !track) { setError(t('wizards.movie.music.trackUnknown')); return false; }
    const cur = movieRef.current;
    const r = shotHandoff(cur, id, { name: videoModel.name, path: videoModel.path }, run, convertFileSrc, env, track);
    if ('blocked' in r) { setError(r.detail ? `${t(r.blocked)} ${r.detail}` : t(r.blocked)); return false; }
    const shot = cur.items.find(i => i.id === id && i.kind === 'segment');
    const found = chainOf(cur, id), isContinued = !!found && found.chain.ids[0] !== id;
    const sub = captureSceneSubmission((handoff ?? 0) + 1, draftRef.current, cur, epochsRef.current, [id], [shot?.seconds ? actualSeconds(cur, shot, isContinued) : undefined], run, origin, false, sceneCtxFor(cur));
    if (!sub) { setError(t('wizards.movie.staleSubmission')); logMovieNotice('submission-stale'); return false; }
    setError(''); setNote(r.skipped ? t('wizards.movie.shot.skipped', { count: String(r.skipped) }) : forgeNote.current); forgeNote.current = '';
    setPending(sub); setChainActive(false); setShotState(run ? { draft: sub.draft, id, state: 'queued' } : null);
    onPrepare(r.handoff);
    return true;
  };
  // A chain reports one shot after the other (`run.step`); a lone shot reports once. The chain is busy until its last shot ends or one fails.
  // With `resume` it goes on after the scenes that keep their clips.
  const makeChain = (id: string, run: boolean, origin: ShotOrigin = 'manual', resume?: ChainResume): boolean => {
    const cur = movieRef.current;
    const found = chainOf(cur, id);
    if (isGenBusy() || !onPrepare || !videoModel || !found) return false;
    const r = chainHandoff(cur, found.chain, found.index, { name: videoModel.name, path: videoModel.path }, run, convertFileSrc, env, referenceMode, resume);
    if ('blocked' in r) { setError(r.detail ? `${t(r.blocked)} ${r.detail}` : t(r.blocked)); return false; }
    const sub = captureSceneSubmission((handoff ?? 0) + 1, draftRef.current, cur, epochsRef.current, found.chain.ids, r.actualSeconds, run, origin, true, sceneCtxFor(cur), r.handoff.continuity?.plan.session, resume?.from);
    if (!sub) { setError(t('wizards.movie.staleSubmission')); logMovieNotice('submission-stale'); return false; }
    setError(''); setNote(r.skipped ? t('wizards.movie.shot.skipped', { count: String(r.skipped) }) : forgeNote.current); forgeNote.current = '';
    setPending(sub); setChainActive(run); setShotState(run ? { draft: sub.draft, id: found.chain.ids[resume?.from ?? 0], state: 'queued' } : null);
    onPrepare(r.handoff);
    return true;
  };
  useEffect(() => {
    const s = sent.current, r = outcome?.run;
    if (!s || !outcome || outcome.n !== s.n) return;
    if (outcome.error) {
      setPending(null); setChainActive(false);
      if (s.draft === draftRef.current) {
        if (autoRunRef.current) { autoRunRef.current = false; setAutoRun(false); }
        setRestitch(false);
      }
      const cur = movieRef.current;
      if (s.kind === 'music') {
        const valid = canApplyMusicGeneration(draftRef.current, cur, epochsRef.current, s, musicSeconds(cur), currentMusicModelPath());
        setShotState(valid ? { draft: s.draft, id: 'music', state: 'failed', error: outcome.error } : null);
        if (valid) setError(outcome.error);
      } else {
        const target = pendingTargetShot(s);
        const valid = !!target.id && !!canApplySceneStep(draftRef.current, cur, epochsRef.current, s, target.id, target.stepIndex, sceneCtxFor(cur));
        setShotState(valid ? { draft: s.draft, id: target.id, state: 'failed', error: outcome.error } : null);
        if (valid) setError(outcome.error);
      }
      return;
    }
    if (!r) { if (!s.run) setPending(null); return; }
    if (s.kind === 'music') {
      const cur = movieRef.current;
      const valid = canApplyMusicGeneration(draftRef.current, cur, epochsRef.current, s, musicSeconds(cur), currentMusicModelPath());
      if (r.state === 'queued' || r.state === 'running') {
        if (s.draft === draftRef.current) setShotState(valid ? { draft: s.draft, id: 'music', state: r.state, ...(r.error ? { error: r.error } : {}) } : null);
        return;
      }
      setPending(null);
      const musicOk = r.state === 'succeeded' && !!r.picture?.audio;
      if ((!musicOk || !valid) && s.draft === draftRef.current && autoRunRef.current) { autoRunRef.current = false; setAutoRun(false); }
      if (!valid) {
        if (s.draft === draftRef.current) setShotState(null);
        return;
      }
      setShotState({ draft: s.draft, id: 'music', state: r.state, ...(r.error ? { error: r.error } : {}) });
      if (r.state === 'unknown' && r.error) setError(r.error);
      const next = recordGeneratedMusic(cur, r);
      if (next !== cur) updateMovie(next, true);
      return;
    }
    const target = pendingTargetShot(s, r.step), id = target.id;
    const cur = movieRef.current;
    const matched = canApplySceneStep(draftRef.current, cur, epochsRef.current, s, id, target.stepIndex, sceneCtxFor(cur));
    if (r.state === 'queued' || r.state === 'running') {
      if (s.draft === draftRef.current) setShotState(matched ? { draft: s.draft, id, state: r.state, ...(r.error ? { error: r.error } : {}) } : null);
      return;
    }
    const shotOk = r.state === 'succeeded' && !!r.picture?.video;
    const lastShot = !r.step || r.step.index >= r.step.total - 1;
    if (lastShot || !shotOk) { setPending(null); setChainActive(false); }
    if (!shotOk && s.draft === draftRef.current) {
      if (autoRunRef.current) { autoRunRef.current = false; setAutoRun(false); }
      setRestitch(false);
    }
    if (!matched) {
      if (s.draft === draftRef.current) { setShotState(null); if (s.origin === 'auto' && autoRunRef.current) { autoRunRef.current = false; setAutoRun(false); } }
      return;
    }
    if (shotOk && !lastShot) setPending(recordCompletedChainShot(s, id));
    setShotState({ draft: s.draft, id, state: r.state, ...(r.error ? { error: r.error } : {}) });
    if (!shotOk && r.state === 'unknown' && r.error) setError(r.error);
    if (shotOk || !s.completedIds.includes(id)) {
      const next = recordShotRun(cur, id, r, matched.actualSeconds, s.session);
      if (next !== cur) updateMovie(next, true);
    }
    // A scene (re)made intentionally on its own: the film is stitched again once every scene is made.
    if (shouldRestitchAfterShot(s, lastShot, r.state, shotOk)) setRestitch(true);
  }, [outcome]); // eslint-disable-line react-hooks/exhaustive-deps

  const refresh = async () => { if (!native) return; try { setSaved(await listMovies()); } catch (e) { setError(e instanceof Error ? e.message : String(e)); } };
  useEffect(() => { void refresh(); }, []); // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => {
    if (!native || !root) { setLlm([]); return; }
    let alive = true;
    listPlannerModels(root).then(list => { if (alive) { setLlm(list); setLlmKey(k => k || firstPlanner(list)); } }, () => { if (alive) setLlm([]); });
    return () => { alive = false; };
  }, [native, root]);
  const llmModel = llm?.find(m => `${m.provider}:${m.id}` === llmKey);
  // Scene prompts are written by Prompt Forge (MiniMax H3's Director) — its own model list and settings, shared with the Forge tab.
  // Listed directly from the node pack: reading the list never sends anyone to the LLM setup.
  const [forgeList, setForgeList] = useState<ForgeModels | null>(null);
  const [forgeListError, setForgeListError] = useState('');
  const [forgeRev, setForgeRev] = useState(0);
  const [forgeModelPref, setForgeModelPref] = usePref('forge.model', '', isString);
  useEffect(() => { const bump = () => setForgeRev(n => n + 1); window.addEventListener('deas:llm-changed', bump); return () => window.removeEventListener('deas:llm-changed', bump); }, []);
  useEffect(() => {
    setForgeList(null); setForgeListError('');
    if (!native || !endpoint || !root) return;
    let alive = true;
    forgeModels(endpoint, root).then(l => { if (alive) setForgeList(l); }, e => { if (alive) setForgeListError(forgeError(e) || String(e)); });
    return () => { alive = false; };
  }, [native, endpoint, root, forgeRev]);
  const forgeUsable = forgeList?.models.filter(m => !m.disabled) ?? [];
  const forgeModel = forgeUsable.some(m => m.id === forgeModelPref) ? forgeModelPref : forgeUsable[0]?.id ?? '';
  const forgeBlocked = !native || !endpoint || !root ? t('wizards.movie.forge.native') : forgeListError ? t(forgeListError) : !forgeList ? t('forge.loading') : !forgeModel ? t('wizards.movie.forge.noModel') : '';
  const forgeRequest = useRef('');
  const forgeSettings = (): SceneForgeSettings => {
    const n = readPref<number>('forge.creativity', 5, (v): v is number => typeof v === 'number' && Number.isFinite(v));
    return {
      model: forgeModel, detail: readPref<number>('forge.detail', 5, (v): v is number => typeof v === 'number' && Number.isFinite(v)), creativity: forgeList?.creativity[n - 1] ?? '', creativityStep: n,
      shots: readPref<string | number>('forge.h3.shots', 'Auto', (v): v is string | number => v === 'Auto' || (typeof v === 'number' && Number.isFinite(v))), seePictures: readPref<boolean>('forge.h3.see', false, (v): v is boolean => typeof v === 'boolean'),
      canvas: forgeCanvas(movieSize(movieRef.current.aspect, movieRender(movieRef.current).resolution, movieRef.current.render?.family ?? SHOT_FAMILY)), inputRoot: mediaRoots?.input, outputRoot: mediaRoots?.output, toSrc: convertFileSrc,
    };
  };
  const story = movie.items.find(i => i.kind === 'story');
  const segments = movie.items.filter(i => i.kind === 'segment');
  const outlineSize = limits ? outlineRequest(planView(movie, 'suggest'), limits, 'suggest').size : 0;
  const wanted = wantedFor(movie), fit = limits ? wantedFit(wanted, limits) : undefined;
  const planBlocked = !native || !root ? t('wizards.movie.plan.native') : !limits ? t('wizards.movie.plan.noLimits') : !llmModel ? t('wizards.movie.plan.noModel')
    // The words of a song are enough to plan a music video from.
    : !movie.items.find(i => i.id === 'brief')?.text.trim() && !(songMode(movie) && plainLines(movie.items.find(i => i.kind === 'music')?.timed).length) ? t('wizards.movie.plan.needStory')
    : fit ? t(WANTED_FIT_KEYS[fit.why], { min: String(fit.min), max: String(fit.max) })
    : outlineSize > outlineBudget(context) ? t('wizards.movie.plan.tooLong', { max: String(outlineBudget(context)) }) : '';
  // The scene's own inputs, as the planner is told about them (a kept scene in the same place keeps them).
  const ownInputs = (j: PlanJob) => (n: number) => { const g = jobView(movieRef.current, j).items.filter(i => i.kind === 'segment')[n]; return g?.inputs ? inputsLine(g, !!sceneFamily(movieRef.current, g)) : undefined; };
  // ACE-Step 1.5 music is written by its Prompt Forge writer from what the planner decided (a seed style, tempo, lyrics draft); any
  // other music model keeps the planner's text. A Forge failure leaves the planner's text with a warning, never an error.
  const forgeMusicPass = async (check: MusicCheck, m: MovieManifest): Promise<MusicCheck> => {
    if (!check.music || !llmModel || !root || !musicWriterApplies(m, musicModel?.family)) return check;
    forgingMusic.current = true;
    try {
      const done = await forgeMusic(root, llmModel, m, check.music, musicSeconds(m), { detail: readPref<number>('forge.detail', 5, (v): v is number => typeof v === 'number' && Number.isFinite(v)), creativity: readPref<number>('forge.creativity', 5, (v): v is number => typeof v === 'number' && Number.isFinite(v)) });
      return { ...check, music: done.music, warnings: [...check.warnings, ...done.warnings.map(w => `Music (Prompt Forge): ${w}`)] };
    } catch (e) {
      return { ...check, warnings: [...check.warnings, `Music: Prompt Forge failed (${forgeError(e) ? t(forgeError(e)) : e instanceof Error ? e.message : String(e)}); the planner's music text is used.`] };
    } finally { forgingMusic.current = false; }
  };
  const run = async (mode: PlanMode | 'music') => {
    if (!llmModel || !limits || !root) return;
    const startDraft = draftRef.current, cur = movieRef.current;
    setAsk(null); setError(''); setNote('');
    if (mode === 'music') {
      setMusicCheck(null); setWritingMusic(true);
      try { const res = await requestMusic(root, llmModel, cur, context, nextPlannerId()); const out = res.music ? await forgeMusicPass(res, cur) : res; if (draftRef.current === startDraft) setMusicCheck(out); }
      catch (e) { if (draftRef.current === startDraft && !llmCancelled(e)) setError(e instanceof Error ? e.message : String(e)); }
      finally { if (draftRef.current === startDraft) setWritingMusic(false); }
      return;
    }
    // Step 1 of the stepped plan: the outline. It is shown for approval before any scene is written.
    setCheck(null); setContinuity(null); setJob(null); setPlanning(true); setPlanMode(mode);
    try {
      const res = await requestOutline(root, llmModel, planView(cur, mode), limits, mode, context, nextPlannerId());
      if (draftRef.current !== startDraft) return;
      if (!res.outline) setCheck({ errors: res.errors, warnings: res.warnings });
      else setJob({ movieId: cur.id, mode, ...(mode === 'suggest' && rePlaceMine ? { rePlaceMine: true } : {}), outline: res.outline, warnings: res.warnings, approved: false, written: res.outline.plan.segments.map(() => null), failed: [], musicDone: mode === 'write' || !musicOn(cur) });
    }
    catch (e) { if (draftRef.current === startDraft && !llmCancelled(e)) setError(e instanceof Error ? e.message : String(e)); }
    finally { if (draftRef.current === startDraft) setPlanning(false); }
  };
  /** Scene `n` of a stepped plan as it would be asked for now, with `written` as the texts around it. */
  const jobScene = (j: PlanJob, o: Outline, n: number, written: PlanJob['written'], fix?: string) =>
    outlineSceneContext(jobView(movieRef.current, j), o, n, written, ownInputs(j), fix);
  const musicPrint = (o: Outline) => { const r = outlineMusicRequest(movieRef.current, o); return fingerprint(`${r.system}\n${r.user}`); };
  /** The outline as the scene steps take it: cleaned up, on the model's grid (no change to one already taken). */
  const taken = (j: PlanJob) => { const m = jobView(movieRef.current, j); return finishOutline(withMovieTimes(j.outline, m, j.mode), m, limits!, j.mode); };
  const staleIn = (j: PlanJob, o: Outline, follow: boolean) => staleScenes(j.written, j.basis ?? [], n => jobScene(j, o, n, j.written), follow);
  /**
   * A plan stopped by a version without edit information: its outline could not be edited, so it is what the scenes were written from.
   * The largest window is assumed, so that nothing a smaller one might have left out is missed.
   */
  const withBasis = (j: PlanJob): PlanJob => {
    // Up to 0.4.31 the number of scenes could not change once one was written.
    if (j.basis?.some(b => b && b.total === undefined)) return { ...j, basis: j.basis.map((b, n) => b && placedBasis(b, n, j.written.length)) };
    if (j.basis || !limits || !j.written.some(Boolean)) return j;
    const o = taken(j), widest = CONTEXT_CHOICES[CONTEXT_CHOICES.length - 1];
    return { ...j, basis: j.written.map((w, n) => w ? sceneBasis(jobScene(j, o, n, j.written), widest) : null), ...(j.music ? { musicBasis: musicPrint(o) } : {}) };
  };
  useEffect(() => { const cur = jobRef.current; if (cur) { const next = withBasis(cur); if (next !== cur) setJob(next); } }, []); // eslint-disable-line react-hooks/exhaustive-deps
  // What an edit (or a change of the movie) makes stale among the written scenes, shown before anything is written again.
  const rewrite = useMemo(() => {
    if (!job || !limits || !job.written.some(Boolean)) return { scenes: new Map<number, never>(), music: false };
    const o = taken(job);
    return { scenes: staleIn(job, o, true), music: !!job.musicBasis && musicOn(movie) && job.musicBasis !== musicPrint(o) };
  }, [job, movie]); // eslint-disable-line react-hooks/exhaustive-deps
  /**
   * The stepped plan with a changed outline. `from` says where each scene stood when scenes were added, removed or moved: its written text,
   * what it was written from and its movie scene follow it. What an edit reaches among the written scenes is compared again.
   */
  const withOutline = (given: PlanJob, outline: Outline, from?: readonly (number | null)[]): PlanJob => {
    const cur = withBasis(given), total = cur.written.length, moved = !!from && !sameOrder(from, total);
    const kept = from ?? cur.written.map((_, n) => n);
    const follow = <T,>(list: readonly (T | null)[]) => kept.map(i => i === null ? null : list[i]);
    const now = (n: number) => kept.indexOf(n), same = (n: number) => now(n) >= 0 && JSON.stringify(cur.outline.plan.segments[n]) === JSON.stringify(outline.plan.segments[now(n)]);
    return {
      ...cur, outline, revision: undefined, warnings: followOutlineWarnings(cur.warnings, cur.outline, outline, moved ? from : undefined),
      written: follow(cur.written), ...(cur.basis ? { basis: follow(cur.basis) } : {}), failed: cur.failed.filter(f => same(f.n)).map(f => ({ ...f, n: now(f.n) })),
      // Scenes with new neighbours are reviewed again; what the last review had rewritten stays listed under the scene's number now.
      ...(moved ? { order: followOrder(cur.order, movieRef.current, total, from), reviewed: false, fixes: cur.fixes?.flatMap(x => x.fixed && now(x.scene - 1) >= 0 ? [{ ...x, scene: now(x.scene - 1) + 1 }] : []) } : {}),
    };
  };
  const editJob = (outline: Outline, from?: readonly (number | null)[]) => { const cur = jobRef.current; if (cur) setJob(withOutline(cur, outline, from)); };
  // *Change the outline by an instruction*: one request; its answer is kept with the plan and shown as a proposal, nothing is taken yet.
  const reviseOutline = async () => {
    const cur = jobRef.current, wish = instruction.trim();
    if (!cur || !wish || !llmModel || !limits || !root || writing || revising || planning || reviseTooLong) return;
    const startDraft = draftRef.current, mine = ++revisionRun.current, current = () => draftRef.current === startDraft && revisionRun.current === mine;
    setError(''); setNote(''); setRevising(true);
    try {
      const where = await plannerDestination(root, llmModel);
      if (!current()) return;
      if (mustAsk(where)) { if (!window.confirm(t('wizards.movie.plan.revise.remote', { host: where.host }))) return; logMovieNotice('plan-remote'); }
      const view = jobView(movieRef.current, cur), base = withMovieTimes(cur.outline, view, cur.mode);
      const res = await requestRevision(root, llmModel, view, base, limits, cur.mode, wish, context, nextPlannerId());
      if (!current() || !jobRef.current) return;
      if (!res.revision) setError(`${t('wizards.movie.plan.invalid')} ${res.errors.slice(0, 6).join(' ')}`);
      else if (outlineDiff(base, res.revision).same) setNote(t('wizards.movie.plan.revise.nothing'));
      else setJob({ ...jobRef.current, outline: base, revision: { ...res.revision, instruction: wish } });
    } catch (e) { if (current()) setError(e instanceof Error ? e.message : String(e)); }
    finally { if (current()) setRevising(false); }
  };
  const cancelRevision = () => { revisionRun.current += 1; setRevising(false); cancelPlanner(); };
  const acceptRevision = () => {
    const cur = jobRef.current, r = cur?.revision;
    if (!cur || !r || orderProblem(jobView(movieRef.current, cur), cur.written.length, r.from)) return;
    const next = withOutline(cur, r.outline, r.from);
    setJob({ ...next, warnings: [...next.warnings, ...r.warnings] });
    setInstruction('');
  };
  const reviseTooLong = !!job && !!limits && !!instruction.trim() && reviseRequest(jobView(movie, job), job.outline, limits, job.mode, instruction).size > outlineBudget(context);
  // Step 2 and 3: every scene that is not written yet, or was written from something that has changed since, one request each, then the
  // continuity review and the music; Stop ends after the scene being written.
  const writeScenes = async () => {
    const start = jobRef.current;
    if (!start || !llmModel || !limits || !root || writing || start.revision || outlineGaps(start.outline).length) return;
    const startDraft = draftRef.current;
    stopWriting.current = false; setStopping(false); setError(''); setNote('');
    const based = withBasis(start);
    let outline = taken(based);
    let cur: PlanJob = { ...based, outline, approved: true, failed: [] };
    if (cur.musicBasis && cur.musicBasis !== musicPrint(outline)) cur = { ...cur, musicDone: false, music: undefined, musicBasis: undefined, musicErrors: undefined };
    setJob(cur);
    const total = cur.outline.plan.segments.length;
    const put = <T,>(list: readonly (T | null)[], n: number, value: T) => list.map((x, k) => k === n ? value : x);
    try {
      for (let n = 0; n < total; n++) {
        // A length changed on the timeline meanwhile (*Plan from my scenes*) counts from the next scene on.
        outline = taken(cur); cur = { ...cur, outline };
        const again = !!cur.written[n];
        // The scenes before this one are settled, so it is compared with their texts as they are now.
        const behind = staleIn(cur, outline, false);
        if (again && !behind.has(n)) continue;
        if (stopWriting.current || draftRef.current !== startDraft) break;
        setWriting({ kind: 'scene', n: n + 1, total, title: cur.outline.plan.segments[n].title });
        // A text that is going to be replaced is not shown to the writer.
        const ahead = staleIn(cur, outline, true);
        const shown = cur.written.map((w, k) => k !== n && (k > n ? ahead : behind).has(k) ? null : w);
        try {
          const asked = jobScene(cur, outline, n, shown);
          const res = await requestScene(root, llmModel, asked, context, nextPlannerId());
          if (draftRef.current !== startDraft) return;
          cur = res.scene ? {
            ...cur, written: put(cur.written, n, res.scene), basis: put(cur.basis ?? cur.written.map(() => null), n, sceneBasis(asked, context)),
            // The review runs again; what it found about this scene is about its old text.
            ...(again ? { reviewed: false, fixes: cur.fixes?.filter(x => x.fixed && x.scene !== n + 1) } : {}),
          } : { ...cur, failed: [...cur.failed, { n, error: res.errors.join(' ') }] };
        } catch (e) {
          if (draftRef.current !== startDraft) return;
          if (llmCancelled(e)) break;
          cur = { ...cur, failed: [...cur.failed, { n, error: e instanceof Error ? e.message : String(e) }] };
        }
        setJob(cur);
      }
      // Scenes a change on the timeline reached after they were written are shown as such instead of being passed over.
      const settled = () => !staleIn(cur, taken(cur), false).size;
      if (draftRef.current !== startDraft || stopWriting.current || cur.written.some(w => !w) || !settled()) return;
      // Continuity review: windows of neighbouring scenes are read together; a scene with a real break is rewritten once with the problem.
      if (!cur.reviewed) {
        cur = { ...cur, warnings: cur.warnings.filter(w => !w.startsWith('Continuity review of scenes ')) };
        const windows = reviewWindows(cur.outline, cur.written, context);
        const found = new Map<number, string>();
        for (const [k, [from, to]] of windows.entries()) {
          if (stopWriting.current || draftRef.current !== startDraft) return;
          setWriting({ kind: 'review', n: k + 1, total: windows.length, title: '' });
          try {
            const res = await requestReview(root, llmModel, cur.outline, cur.written, from, to, context, nextPlannerId());
            if (draftRef.current !== startDraft) return;
            for (const x of res.issues) found.set(x.scene, found.has(x.scene) ? `${found.get(x.scene)} ${x.problem}` : x.problem);
            if (res.errors.length) cur = { ...cur, warnings: [...cur.warnings, `Continuity review of scenes ${from + 1}–${to + 1} was not usable: ${res.errors.join(' ')}`] };
          } catch (e) { if (draftRef.current !== startDraft || llmCancelled(e)) return; cur = { ...cur, warnings: [...cur.warnings, `Continuity review of scenes ${from + 1}–${to + 1} failed: ${e instanceof Error ? e.message : String(e)}`] }; }
        }
        const issues: ContinuityIssue[] = [...found].map(([scene, problem]) => ({ scene, problem })).sort((a, b) => a.scene - b.scene);
        for (const x of issues) {
          if (stopWriting.current || draftRef.current !== startDraft) return;
          const n = x.scene - 1;
          setWriting({ kind: 'fix', n: x.scene, total, title: cur.outline.plan.segments[n].title });
          const found = (fixed: boolean) => [...(cur.fixes ?? []).filter(f => f.scene !== x.scene), { scene: x.scene, problem: x.problem, fixed }];
          try {
            const asked = jobScene(cur, outline, n, cur.written, x.problem);
            const res = await requestScene(root, llmModel, asked, context, nextPlannerId());
            if (draftRef.current !== startDraft) return;
            if (res.scene) {
              const nextStale = staleIn(cur, outline, false).has(n + 1);
              cur = { ...cur, written: put(cur.written, n, res.scene), basis: put(cur.basis!, n, sceneBasis(asked, context)), fixes: found(true) };
              // The review is what checks the seam to the next scene: that one is not written again for it.
              const next = cur.basis![n + 1];
              if (next && next.previous !== null && !nextStale) cur = { ...cur, basis: put(cur.basis!, n + 1, sceneBasis(jobScene(cur, outline, n + 1, cur.written), next.context)) };
            } else cur = { ...cur, fixes: found(false) };
          } catch (e) { if (draftRef.current !== startDraft || llmCancelled(e)) return; cur = { ...cur, fixes: found(false) }; }
          setJob(cur);
        }
        cur = { ...cur, reviewed: true, fixes: cur.fixes ?? [] };
        setJob(cur);
      }
      if (!cur.musicDone && musicOn(movieRef.current)) {
        setWriting({ kind: 'music', n: total, total, title: t('wizards.movie.music.title') });
        const musicBasis = musicPrint(outline);
        try { const planned = await requestOutlineMusic(root, llmModel, movieRef.current, cur.outline, context, nextPlannerId()); const mu = planned.music ? await forgeMusicPass(planned, movieRef.current) : planned; if (draftRef.current !== startDraft) return; cur = { ...cur, musicDone: true, musicBasis, ...(mu.music ? { music: mu.music } : { musicErrors: mu.errors }) }; }
        catch (e) { if (draftRef.current !== startDraft || llmCancelled(e)) return; cur = { ...cur, musicDone: true, musicBasis, musicErrors: [e instanceof Error ? e.message : String(e)] }; }
        setJob(cur);
      }
      if (!settled()) return;
      const res = composePlan(jobView(movieRef.current, cur), cur.outline, cur.written, limits, cur.mode, cur.music);
      // The scenes' real prompts: Prompt Forge writes each changed scene from its text, its media as they will be placed and its length.
      if (res.plan) {
        const forged = await forgePlan(res.plan, cur, startDraft);
        if (forged === null || !settled()) return;
        res.warnings.push(...forged);
      }
      if (res.plan) { setContinuity(cur.fixes ?? null); setCheckOpts(jobOpts(cur)); setCheck({ ...res, warnings: [...cur.warnings, ...cur.musicErrors ?? [], ...res.warnings] }); setPlanMode(cur.mode); keepPlan(cur); setJob(null); }
      else setCheck(res);
    } finally { if (draftRef.current === startDraft) setWriting(null); }
  };
  /**
   * Prompt Forge pass over a composed plan: each scene the plan writes (not made, not locked) is written again by the Director with the
   * scene's inputs exactly as the plan will place them. A scene Forge cannot write keeps the planner's text, with a warning. Returns the
   * warnings, or null when the draft changed or Stop was pressed (the stepped plan stays, *Continue writing* resumes).
   */
  const forgePlan = async (plan: StoryPlan, j: PlanJob, startDraft: number): Promise<string[] | null> => {
    if (forgeBlocked) return [`Prompt Forge did not write the scene prompts: ${forgeBlocked} The scene prompts are the planner's text.`];
    const settings = forgeSettings(), warnings: string[] = [];
    const preview = applyPlan(jobView(movieRef.current, j), plan, planOpts(j.mode, !!j.rePlaceMine));
    const scenes = preview.items.filter(i => i.kind === 'segment');
    for (const [k, seg] of plan.segments.entries()) {
      if (stopWriting.current) return null;
      const g = scenes[k];
      if (!g || g.state === 'done' || g.locked) continue;
      const r = sceneForgeJob(preview, g.id, settings);
      if ('blocked' in r) continue;
      setWriting({ kind: 'forge', n: k + 1, total: plan.segments.length, title: seg.title });
      const id = crypto.randomUUID(); forgeRequest.current = id;
      try {
        const out = await r.run(endpoint!, root!, id);
        if (draftRef.current !== startDraft) return null;
        if (stopWriting.current && forgeRequest.current !== id) return null;
        const text = out.simple_prompt?.trim();
        if (text) { const { text: prompt, forged: _f, ...from } = forgedPatch(preview, g.id, text.slice(0, promptLimit().maxChars)); plan.segments[k] = { ...seg, prompt, forged: true, ...from }; }
        else warnings.push(`Scene ${k + 1}: Prompt Forge returned no prompt; the planner's text is used.`);
        for (const w of (Array.isArray(out.warnings) ? out.warnings : []).slice(0, 3)) if (typeof w === 'string') warnings.push(`Scene ${k + 1} (Prompt Forge): ${w.slice(0, 300)}`);
      } catch (e) {
        if (draftRef.current !== startDraft) return null;
        if (stopWriting.current) return null;
        warnings.push(`Scene ${k + 1}: Prompt Forge failed (${forgeError(e) ? t(forgeError(e)) : 'stopped'}); the planner's text is used.`);
      } finally { if (forgeRequest.current === id) forgeRequest.current = ''; }
    }
    return warnings;
  };
  // One scene written by Prompt Forge from its current text, inputs and length; shown before it replaces anything.
  /** Scene ids are used again after a scene was removed: a late answer belongs to the scene it was asked for, not to a new one of the same id. */
  const sceneStill = (id: string) => { const epoch = epochsRef.current.get(id) ?? 0; return () => (epochsRef.current.get(id) ?? 0) === epoch && movieRef.current.items.some(i => i.id === id); };
  const forgeOne = async (id: string) => {
    if (forgeBlocked || rewriting) return;
    const startDraft = draftRef.current, still = sceneStill(id);
    const r = sceneForgeJob(movieRef.current, id, forgeSettings());
    if ('blocked' in r) { setError(t(`wizards.movie.forge.blocked.${r.blocked}`)); return; }
    setRewriting(id); setSceneProposal(null); setError('');
    const req = crypto.randomUUID(); forgeRequest.current = req;
    try {
      const out = await r.run(endpoint!, root!, req);
      if (draftRef.current !== startDraft || forgeRequest.current !== req || !still()) return;
      const text = out.simple_prompt?.trim();
      if (text) setSceneProposal({ id, forged: true, scene: { prompt: text.slice(0, promptLimit().maxChars), dialogue: [] } });
      else setError(t('wizards.movie.forge.empty'));
    } catch (e) { if (draftRef.current === startDraft && forgeRequest.current === req) { const k = forgeError(e); if (k) setError(t(k)); } }
    finally { if (forgeRequest.current === req) forgeRequest.current = ''; if (draftRef.current === startDraft) setRewriting(''); }
  };
  // MiniMax H3 scenes are made with a prompt Prompt Forge wrote for exactly this take: one that has none yet, or whose length, media or sung words
  // changed since, is written first. When the Forge cannot write it, the scene is made with DEAS's own H3 layout of its text.
  const [forging, setForging] = useState('');
  const forgeTried = useRef(new Set<string>());
  const triedKey = (id: string) => `${id}:${movieRef.current.items.find(i => i.id === id)?.revision}`;
  const toForge = (id: string, chain: boolean, from = 0): string[] => {
    if (forgeBlocked) return [];
    // A scene that keeps its clip keeps its prompt too: a new one would outdate the clip.
    const ids = chain ? (chainOf(movieRef.current, id)?.chain.ids ?? [id]).slice(from) : [id];
    return ids.filter(x => needsForge(movieRef.current, x) && !forgeTried.current.has(triedKey(x)));
  };
  /** Writes these scenes' prompts; false when it was stopped or the movie is another one now. */
  const forgeFirst = async (ids: string[]): Promise<boolean> => {
    const startDraft = draftRef.current, failed: string[] = [];
    try {
      for (const id of ids) {
        const still = sceneStill(id), r = sceneForgeJob(movieRef.current, id, forgeSettings());
        forgeTried.current.add(triedKey(id));
        if ('blocked' in r) continue;
        setForging(id); const req = crypto.randomUUID(); forgeRequest.current = req;
        try {
          const out = await r.run(endpoint!, root!, req), prompt = out.simple_prompt?.trim();
          if (draftRef.current !== startDraft || forgeRequest.current !== req || !still()) return false;
          if (!prompt) { failed.push(id); continue; }
          const next = reviseItem(movieRef.current, id, forgedPatch(movieRef.current, id, prompt.slice(0, promptLimit().maxChars)));
          updateMovie(next, true); forgeTried.current.add(triedKey(id));
        } catch { if (draftRef.current !== startDraft || forgeRequest.current !== req) return false; failed.push(id); }
      }
      // Shown once the scene is handed over, which clears the notes before it.
      forgeNote.current = failed.length ? t('wizards.movie.forge.fallback', { scenes: failed.map(id => sceneName(id)).join(', ') }) : '';
      return true;
    } finally { forgeRequest.current = ''; if (draftRef.current === startDraft) setForging(''); }
  };
  /**
   * Prepare, Make and Make again of one scene or chain. A continued scene is made from the clip before it, with the scenes after it; when that
   * checkpoint cannot be used, `whole` makes the chain from its first scene (*Try again*), else the reason is shown.
   */
  const makeNow = async (id: string, run: boolean, whole = false) => {
    const found = chainOf(movieRef.current, id), chain = !!found && found.chain.ids.length > 1, at = found ? found.chain.ids.indexOf(id) : 0;
    let resume: ChainResume | undefined;
    if (chain && at > 0) {
      const startDraft = draftRef.current, clips = await readChainClips(movieRef.current);
      if (draftRef.current !== startDraft || isGenBusy()) return;
      const now = chainOf(movieRef.current, id);
      resume = now && chainResume(movieRef.current, now.chain, now.index, clips, now.chain.ids.indexOf(id));
      if (!resume && !whole) { setError(t('wizards.movie.shot.resumeGone')); return; }
    }
    const ids = toForge(id, chain, resume?.from);
    if (ids.length) { if (forging || isGenBusy()) return; setError(''); setNote(''); if (!await forgeFirst(ids)) return; }
    if (chain) makeChain(id, run, 'manual', resume); else makeShot(id, run);
  };
  const stopForge = () => { const id = forgeRequest.current; forgeRequest.current = ''; if (id && endpoint && root) void cancelForge(endpoint, root, id).catch(() => undefined); };
  // *Rewrite with the planner* on one scene: its story, neighbours and inputs; the answer is shown before it replaces anything.
  const rewriteScene = async (id: string) => {
    if (!llmModel || !root || rewriting) return;
    const startDraft = draftRef.current, cur = movieRef.current, still = sceneStill(id);
    const g = cur.items.find(i => i.id === id);
    const c = existingSceneContext(cur, id, g?.inputs ? inputsLine(g, !!sceneFamily(cur, g)) : 'none (text only)');
    if (!c) return;
    try { const where = await plannerDestination(root, llmModel); if (draftRef.current !== startDraft || !still()) return; if (mustAsk(where) && !window.confirm(t('wizards.movie.scene.rewriteRemote', { host: where.host }))) return; }
    catch (e) { if (draftRef.current === startDraft) setError(e instanceof Error ? e.message : String(e)); return; }
    setRewriting(id); setSceneProposal(null); setError('');
    try {
      const res = await requestScene(root, llmModel, c, context, nextPlannerId());
      if (draftRef.current !== startDraft || !still()) return;
      if (res.scene) setSceneProposal({ id, scene: res.scene }); else setError(`${t('wizards.movie.plan.invalid')} ${res.errors.join(' ')}`);
    } catch (e) { if (draftRef.current === startDraft) setError(e instanceof Error ? e.message : String(e)); }
    finally { if (draftRef.current === startDraft) setRewriting(''); }
  };
  // A model on another machine only ever receives the brief after the destination and contents are shown and confirmed here.
  const begin = async (mode: PlanMode | 'music', guided = false) => {
    if ((mode === 'music' ? musicWriteBlocked : planBlocked) || !llmModel || !limits || !root) return;
    setError(''); setNote('');
    try {
      const where = await plannerDestination(root, llmModel);
      const sent = mode === 'music' ? musicPayload(movie) : plannerPayload(movie, limits, mode);
      if (mustAsk(where) && !(guided && granted.current === where.host)) setAsk({ host: where.host, chars: sent.disclosure.storyCharacters, scenes: sent.disclosure.scenes, mode }); else await run(mode);
    } catch (e) { setError(e instanceof Error ? e.message : String(e)); }
  };
  const [writingMusic, setWritingMusic] = useState(false);
  const musicWriteBlocked = !native || !root ? t('wizards.movie.plan.native') : !llmModel ? t('wizards.movie.plan.noModel')
    : !movie.items.find(i => i.id === 'brief')?.text.trim() ? t('wizards.movie.plan.needStory') : musicPayload(movie).size > musicBudget(context) ? t('wizards.movie.plan.tooLong', { max: String(musicBudget(context)) }) : '';
  const [rewriteMade, setRewriteMade] = useState(false);
  const diff = check?.plan ? planDiff(movie, check.plan, { rewriteMade, ...checkOpts }) : undefined;
  const final = movie.items.find(i => i.id === 'final');
  const filmPlan = assemblyPlan(movie);
  const owned = useRef<{ cancelled: boolean; job?: JobStatus; submitted: SubmittedFilm } | null>(null);
  const [joining, setJoining] = useState('');
  const [mismatch, setMismatch] = useState<{ got: number; want: number } | null>(null);
  const joinBlocked = !native || !endpoint ? t('wizards.movie.film.native') : !filmPlan.ok ? t('wizards.movie.film.notReady') : making ? t('wizards.movie.film.making') : '';
  const join = async () => {
    if (joinBlocked || owned.current || isGenBusy()) return;
    const cur = movieRef.current;
    const submitted = captureFilmSubmission(draftRef.current, cur, epochsRef.current);
    if (!submitted) { setError(t('wizards.movie.staleSubmission')); logMovieNotice('submission-stale'); return; }
    const mine: { cancelled: boolean; job?: JobStatus; submitted: SubmittedFilm } = { cancelled: false, submitted };
    owned.current = mine; setError(''); setNote(''); setMismatch(null); setJoining(t('wizards.movie.film.joining'));
    try {
      const r = await assembleMovie(cur, realAssembleDeps(endpoint!, job => { mine.job = job; }), () => !mine.cancelled,
        (step, n, total) => { if (owned.current === mine) setJoining(step === 'copy' ? t('wizards.movie.film.copying', { n: String(n), total: String(total) }) : step === 'check' ? t('wizards.movie.film.checking') : t('wizards.movie.film.joining')); });
      if (owned.current !== mine || !canCompleteFilm(draftRef.current, movieRef.current, epochsRef.current, mine.submitted)) {
        if (owned.current === mine && autoRunRef.current) { autoRunRef.current = false; setAutoRun(false); }
        // Never drop a finished film silently: say why it was not taken (the movie changed while it was joined).
        if (owned.current === mine && draftRef.current === mine.submitted.draft) setNote(t('wizards.movie.film.changed'));
        return;
      }
      updateMovie(recordFilm(movieRef.current, r), true);
      if (r.mismatch && r.expectedSeconds !== undefined && r.seconds !== undefined) setMismatch({ got: r.seconds, want: r.expectedSeconds });
      setNote(r.fallback ? t('wizards.movie.film.doneFallback', { reason: r.fallback }) : t('wizards.movie.film.done')); logMovieNotice(r.fallback ? 'join-fallback' : 'join-done');
    } catch (e) {
      const code = e instanceof AssemblyError ? e.code : 'failed';
      logMovieNotice(mine.cancelled || code === 'cancelled' ? 'join-cancelled' : code === 'blocked' ? 'join-blocked' : 'join-failed');
      if (!mine.cancelled && owned.current === mine && draftRef.current === mine.submitted.draft) setError(e instanceof Error ? e.message : String(e));
    } finally { if (owned.current === mine) { owned.current = null; setJoining(''); } }
  };
  const stopJoin = () => {
    const o = owned.current; if (!o || o.cancelled) return;
    o.cancelled = true;
    if (o.job && (o.job.state === 'queued' || o.job.state === 'running')) void stopAssemblyJob(o.job).catch(e => setError(e instanceof Error ? e.message : String(e)));
  };
  useEffect(() => () => { const o = owned.current; if (o) { o.cancelled = true; if (o.job && (o.job.state === 'queued' || o.job.state === 'running')) void stopAssemblyJob(o.job).catch(() => undefined); } }, []);
  // Music bed: choose a track, set level/ducking/fade, mix it onto the joined film (the film itself is never changed).
  const music = movie.items.find(i => i.kind === 'music'), score = movie.items.find(i => i.kind === 'score');
  const musicPlan = mixPlan(movie);
  const mixRef = useRef<{ submitted: SubmittedMix } | null>(null);
  const [mixing, setMixing] = useState(false);
  // FFmpeg times and cuts a song and joins the film; on Windows DEAS can install it (Backend tab). Looked at again until it is there.
  const [ffmpeg, setFfmpeg] = useState<{ ok: boolean; hint: string } | undefined>();
  useEffect(() => {
    if (!native || !root || ffmpeg?.ok) return;
    let alive = true;
    const look = () => invoke<NativeEnvironmentInfo | null>('native_environment_info').then(i => { const x = i?.tools?.find(y => y.id === 'ffmpeg'); if (alive && x) setFfmpeg({ ok: !x.missing.length, hint: x.hint ?? '' }); }, () => undefined);
    void look();
    const timer = ffmpeg ? window.setInterval(look, 5000) : undefined;
    return () => { alive = false; window.clearInterval(timer); };
  }, [native, root, ffmpeg?.ok]); // eslint-disable-line react-hooks/exhaustive-deps
  // Reference mode: the music goes to H3 as an audio reference of each cut shot (its slice of the track) instead of being mixed in afterwards.
  const referenceMode = musicPerScene(movie);
  const [trackInfo, setTrackInfo] = useState<{ path: string; seconds: number } | null>(null);
  const trackInfoRef = useRef<{ path: string; seconds: number } | null>(null);
  const updateTrackInfo = (next: { path: string; seconds: number } | null) => { trackInfoRef.current = next; setTrackInfo(next); };
  useEffect(() => {
    updateTrackInfo(null);
    const path = music?.file;
    if (!native || !path || !musicOn(movie)) return;
    let alive = true;
    musicInfo(path).then(r => {
      if (!alive || !(r?.seconds > 0)) return;
      updateTrackInfo({ path, seconds: r.seconds });
      // Kept with the movie: the planning is fitted to it.
      const next = setFileSeconds(movieRef.current, path, r.seconds);
      if (next !== movieRef.current) updateMovie(next, latest.current.dirty);
    }, () => undefined);
    return () => { alive = false; };
  }, [native, music?.file, musicOn(movie), movie.id, ffmpeg?.ok]); // eslint-disable-line react-hooks/exhaustive-deps
  const track = referenceMode && music?.file && trackInfo?.path === music.file && trackInfo.seconds ? trackInfo : undefined;
  const musicModels = models ? modelsForFamilies(MUSIC_FAMILIES, models) : [];
  const [musicPath, setMusicPath] = useState('');
  const musicPathRef = useRef(''); musicPathRef.current = musicPath;
  const musicModel = musicModels.find(x => x.path === musicPath) ?? musicModels[0];
  const currentMusicModelPath = () => {
    const list = modelsRef.current ? modelsForFamilies(MUSIC_FAMILIES, modelsRef.current) : [];
    return (list.find(x => x.path === musicPathRef.current) ?? list[0])?.path ?? '';
  };
  // ACE-Step LoRAs of the chosen model's LoRA family (header-detected); YuE2 has no LoRA path.
  const musicLoraFamily = musicModel && !isRestrictedMusicFamily(musicModel.family) ? (builtinFamilies as { id: string; loraFamily?: string }[]).find(f => f.id === musicModel.family)?.loraFamily : undefined;
  const musicLoraModels = models && musicLoraFamily ? models.filter(x => x.category === 'loras' && x.family === musicLoraFamily) : [];
  const musicLoras = music?.loras ?? [];
  // Music texts: a preset is shown in the chosen model's dialect (ACE-Step tags or YuE2's Style line); tempo and language are ACE-Step's.
  const aceMusic = !isRestrictedMusicFamily(musicModel?.family);
  const musicStyleShown = styleFor(music?.text ?? '', music?.preset, musicModel?.family);
  // The style as it is actually sent (the vocals cue is matched to the lyrics) and whether the lyrics fit the track length.
  const musicStyleSent = styleText(movie, musicModel?.family);
  const musicFit = lyricsFit(movie);
  const room = (g: MovieItem) => dialogueRoom(movie, g, !!g.continuous);
  const presetValue = (() => { const p = musicPreset(music?.preset); return p && [p.ace, p.yue2].includes((music?.text ?? '').trim()) ? p.id : ''; })();
  const makeMusic = (run: boolean): boolean => {
    if (isGenBusy() || !onPrepare || !musicModel) return false;
    const cur = movieRef.current;
    const r = musicHandoff(cur, { name: musicModel.name, path: musicModel.path, family: musicModel.family }, run, name => musicLoraModels.some(x => x.name === name), true);
    if ('blocked' in r) { setError('detail' in r ? `${t(r.blocked)} ${r.detail}` : t(r.blocked)); return false; }
    const sub = captureMusicSubmission((handoff ?? 0) + 1, draftRef.current, cur, epochsRef.current, r.handoff.music?.seconds ?? musicSeconds(cur), run, musicModel.path);
    if (!sub) { setError(t('wizards.movie.staleSubmission')); logMovieNotice('submission-stale'); return false; }
    setError(''); setNote('');
    setPending(sub); setChainActive(false); setShotState(run ? { draft: sub.draft, id: 'music', state: 'queued' } : null);
    onPrepare(r.handoff);
    return true;
  };
  const generating = activePending?.kind === 'music' && activePending.run;
  const mixBlocked = !native ? t('wizards.movie.music.native') : musicPlan.ok ? '' : t(`wizards.movie.music.why.${musicPlan.why}`);
  const chooseMusic = async () => {
    const startDraft = draftRef.current;
    try { const path = await pickMusic(t('wizards.movie.music.pickTitle')); if (path && draftRef.current === startDraft) change(m => setMusicFile(m, path)); }
    catch (e) { if (draftRef.current === startDraft) setError(e instanceof Error ? e.message : String(e)); }
  };
  const mixIt = async () => {
    if (!musicPlan.ok || mixing || mixRef.current) return;
    const cur = movieRef.current;
    const submitted = captureMixSubmission(draftRef.current, cur, epochsRef.current);
    if (!submitted) { setError(t('wizards.movie.staleSubmission')); logMovieNotice('submission-stale'); return; }
    const mine = { submitted };
    mixRef.current = mine;
    setError(''); setNote(''); setMixing(true);
    try {
      const r = await mixMusic(musicPlan);
      if (mixRef.current !== mine || !canCompleteMix(draftRef.current, movieRef.current, epochsRef.current, mine.submitted)) {
        if (mixRef.current === mine && autoRunRef.current) { autoRunRef.current = false; setAutoRun(false); }
        // Never drop a finished mix silently, as for the film.
        if (mixRef.current === mine && draftRef.current === mine.submitted.draft) setNote(t('wizards.movie.music.changed'));
        return;
      }
      updateMovie(recordScore(movieRef.current, r), true);
      setNote(t('wizards.movie.music.done'));
    }
    catch (e) { if (mixRef.current === mine && draftRef.current === mine.submitted.draft) setError(e instanceof Error ? e.message : String(e)); }
    finally { if (mixRef.current === mine) { mixRef.current = null; setMixing(false); } }
  };
  const musicSecs = musicSeconds(movie);
  // --- Make the movie: one step after the other until the film (and its music) is done; Stop ends admission of the next wizard stage.
  const [autoRun, setAutoRun] = useState(false);
  const autoRunRef = useRef(false);
  const [guide, setGuide] = useState<GuideRun | null>(null);
  const underWay = autoRun || !!guide;
  useEffect(() => { onRunning?.(underWay); }, [underWay, onRunning]);
  const [restitch, setRestitch] = useState(false);
  const lastStep = useRef('');
  const busy = making || !!joining || mixing || !!forging;
  const isStageBusy = () => isGenBusy() || !!owned.current || !!mixRef.current;
  // The checkpoints of finished scenes in seamless chains, so that a chain can go on from its first changed scene. Read when the scenes'
  // results change; what cannot be read counts as gone (native logs why), and that chain is made from its start.
  const readChainClips = async (m: MovieManifest): Promise<ChainClips> => new Map(await Promise.all((native && endpoint ? resumeSessions(m) : []).map(async session =>
    [session, await readH3Session(endpoint!, session).then(x => x?.clips ?? [], () => [])] as const)));
  const chainSessions = native && endpoint ? resumeSessions(movie) : [];
  const clipsKey = chainSessions.length ? JSON.stringify([endpoint, chainSessions, segments.map(g => g.revisions.find(x => x.n === g.revision)?.result?.outputId)]) : '';
  const [chainClips, setChainClips] = useState<{ key: string; clips: ChainClips }>({ key: '', clips: new Map() });
  useEffect(() => {
    if (!clipsKey) return;
    let alive = true;
    void readChainClips(movieRef.current).then(clips => { if (alive) setChainClips({ key: clipsKey, clips }); });
    return () => { alive = false; };
  }, [clipsKey]); // eslint-disable-line react-hooks/exhaustive-deps
  const clipsPending = !!clipsKey && chainClips.key !== clipsKey;
  const caps: MovieRunCaps = { musicModel: !!musicModel, canStitch: native && !!endpoint, resume: (m, chain, index) => chainResume(m, chain, index, chainClips.clips) };
  const step = nextMovieStep(movie, caps);
  useEffect(() => {
    if (!autoRun || busy || clipsPending) return;
    if (step.kind === 'scene') { const ids = toForge(step.id, step.chain, step.from); if (ids.length) { void forgeFirst(ids).then(ok => { if (!ok) { autoRunRef.current = false; setAutoRun(false); } }); return; } }
    const key = step.kind === 'scene' ? `scene:${step.id}:${movie.items.find(i => i.id === step.id)?.revision}:${step.from ?? 0}` : step.kind;
    // The same step twice without progress means it could not start (the reason is on screen): stop instead of looping.
    if (key === lastStep.current && step.kind !== 'done') { autoRunRef.current = false; setAutoRun(false); return; }
    lastStep.current = key;
    const started = step.kind === 'scene' ? (step.chain ? makeChain(step.id, true, 'auto', step.from ? (() => { const f = chainOf(movie, step.id); return f && caps.resume?.(movie, f.chain, f.index); })() : undefined) : makeShot(step.id, true, 'auto'))
      : step.kind === 'film' ? (joinBlocked ? (setError(joinBlocked), false) : (void join(), true))
      : step.kind === 'music' ? makeMusic(true)
      : step.kind === 'mix' ? (musicPlan.ok ? (void mixIt(), true) : false)
      : null;
    if (started === false) { autoRunRef.current = false; setAutoRun(false); return; }
    if (started === null) {
      autoRunRef.current = false; setAutoRun(false);
      if (step.kind === 'done') setNote(t('wizards.movie.run.done')); else if (step.kind === 'blocked') setError(t(`wizards.movie.run.blocked.${step.why}`));
    }
  }, [autoRun, busy, step.kind, step.kind === 'scene' ? step.id : '', movie, clipsPending]); // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => {
    if (!restitch || autoRun || busy) return;
    setRestitch(false);
    if (native && endpoint && needsStitch(movie)) void join();
  }, [restitch, autoRun, busy, movie]); // eslint-disable-line react-hooks/exhaustive-deps
  const startRun = () => { setError(''); setNote(''); lastStep.current = ''; setRestitch(false); autoRunRef.current = true; setAutoRun(true); };
  const stopRun = () => { autoRunRef.current = false; setAutoRun(false); setRestitch(false); if (forging) stopForge(); };
  const scoredClip = score?.state === 'done' ? score.revisions.find(r => r.n === score.revision)?.result?.outputId : undefined;
  const filmClip = final?.state === 'done' ? final.revisions.find(r => r.n === final.revision)?.result?.outputId : undefined;
  // The finished film as it is meant to be watched: with its music mixed in when music is on and mixed, else the joined film.
  const finalClip = [musicOn(movie) && score?.mix?.mode === 'mix' ? scoredClip : undefined, filmClip].find(c => !!c && /\.(mp4|webm|mkv|mov)$/i.test(c));
  const why = (w: string) => t(`wizards.movie.film.why.${w}`);
  // The chain a shot belongs to: the first shot makes the whole chain; a continued shot is made together with it.
  const chainLen = (id: string) => { const f = chainOf(movie, id); return f && f.chain.ids[0] === id ? f.chain.ids.length : 1; };
  const continued = (id: string) => { const f = chainOf(movie, id); return !!f && f.chain.ids[0] !== id; };
  /** How many scenes are made when a continued scene is made again from the clip before it; 0 when it cannot be. */
  const fromHere = (id: string) => { const f = chainOf(movie, id), at = f ? f.chain.ids.indexOf(id) : 0; return f && at > 0 && chainResume(movie, f.chain, f.index, chainClips.clips, at) ? f.chain.ids.length - at : 0; };
  const shotBlock = (g: { id: string }, _n: number) => !videoModel ? t('wizards.movie.shot.noModel') : continued(g.id) ? t('wizards.movie.shot.withChain') : undefined;
  /** The movie as it was when a scene's length field got the focus (its values in between do not count). */
  const lengthFrom = useRef<MovieManifest | null>(null);
  const change = (f: (m: MovieManifest) => MovieManifest) => {
    setError(''); setNote('');
    try { updateMovie(f(movieRef.current), true); } catch (e) { setError(e instanceof Error ? e.message : String(e)); }
  };
  const resetDraftRunState = () => {
    draftRef.current += 1; setDraft(draftRef.current);
    autoRunRef.current = false; setAutoRun(false); setRestitch(false); lastStep.current = '';
    if (!isGenBusy()) setShotState(null);
    if (!owned.current) setMismatch(null);
    setPlanning(false); setWritingMusic(false); setDescribing(false); revisionRun.current += 1; setRevising(false); setInstruction('');
    stopWriting.current = true; stopForge(); cancelPlanner(); setWriting(null); setJob(null); setSceneProposal(null); setRewriting('');
    setAsk(null); setListening(false); setCheck(null); setMusicCheck(null); setMusicReplace(false); setRewriteMade(false);
    setGuide(null); setOpened(null); setLastPlan(null); setCutOff(null); setRefused([]); setInputsOpen(''); setPanel(null); setMediaSel([]); setBulkNote('');
  };
  const isSceneRunning = (id: string) =>
    making && currentShotState?.id === id && (currentShotState.state === 'queued' || currentShotState.state === 'running')
    && activePending?.kind === 'scene' && !!canApplySceneStep(draft, movie, epochsRef.current, activePending, id, activePending.chain ? activePending.shots.findIndex(x => x.id === id) : 0, sceneCtxFor(movie));
  const brief = movie.items.find(i => i.id === 'brief')!;
  // + adds after the open scene (else at the end); − removes the open scene.
  const scene = panel?.kind === 'scene' ? segments.find(i => i.id === panel.id) : undefined;
  const sceneIndex = scene ? segments.indexOf(scene) : segments.length - 1;
  // Pictures are described by the chosen model through Media Analysis' describe path (only the text is kept) — all of them, or one from
  // its panel. A note that is already there is replaced only after a warning, so another model can be tried for other results; a model
  // on another machine only gets the pictures after the same confirmation as the plan.
  const describeAll = async (only?: string, missing = false) => {
    if (!root || !llmModel || describing) return;
    const startDraft = draftRef.current;
    const todo = (movieRef.current.media ?? []).filter(x => x.media !== 'audio' && (!only || x.path === only) && !(missing && x.note?.trim()));
    if (!todo.length) return;
    const noted = todo.filter(x => x.note?.trim()).length;
    if (noted && !window.confirm(only ? t('wizards.movie.media.overwriteOne') : t('wizards.movie.media.overwriteConfirm', { count: String(noted), total: String(todo.length) }))) return;
    try {
      const where = await plannerDestination(root, llmModel);
      if (draftRef.current !== startDraft) return;
      if (mustAsk(where) && !(missing && granted.current === where.host) && !window.confirm(t('wizards.movie.media.remoteConfirm', { count: String(todo.length), host: where.host }))) return;
    } catch (e) { if (draftRef.current === startDraft) setError(e instanceof Error ? e.message : String(e)); return; }
    setDescribing(true); setError('');
    let failed = '';
    for (const x of todo) {
      if (draftRef.current !== startDraft) return;
      try { const text = x.media === 'video' ? await describeMediaClip(root, llmModel.id, x.path, convertFileSrc) : await describeMediaPicture(root, llmModel.id, convertFileSrc(x.path), x.path.split(/[\\/]/).pop() ?? 'picture.png'); if (draftRef.current !== startDraft) return; if (text) updateMovie(setMediaNote(movieRef.current, x.path, text), true); }
      catch (e) { failed = e instanceof Error ? e.message : String(e); }
    }
    if (draftRef.current !== startDraft) return;
    setDescribing(false);
    if (failed) setError(t('wizards.movie.media.describeFailed', { error: failed }));
  };
  const gap = trackGap(movie);
  const newSceneSeconds = limits ? Math.min(limits.max, Math.max(limits.min, 5)) : 5;
  // The movie is saved by itself shortly after every change; the button is only there when that failed.
  const [saveFailed, setSaveFailed] = useState(false);
  /** Writes the movie as it is now; true when the file holds it. */
  const store = async (): Promise<boolean> => {
    const cur = movieRef.current, startDraft = draftRef.current;
    try {
      await saveMovie({ ...cur, title: movieName(cur, t('wizards.movie.untitled')) });
      // An edit or a finished scene that came in meanwhile is not in the file.
      if (draftRef.current === startDraft && movieRef.current === cur) { latest.current = { movie: cur, dirty: false }; setDirty(false); }
      if (draftRef.current === startDraft) setSaveFailed(false);
      void refresh();
      return movieRef.current === cur;
    } catch (e) { if (draftRef.current === startDraft) { setSaveFailed(true); setError(`${t('wizards.movie.saveFailed')} ${e instanceof Error ? e.message : String(e)}`); } return false; }
  };
  useEffect(() => {
    if (!native || !dirty || !movieHasContent(movie)) return;
    const id = window.setTimeout(() => void store(), 1500);
    return () => window.clearTimeout(id);
  }, [movie, dirty]); // eslint-disable-line react-hooks/exhaustive-deps
  const save = async () => { setError(''); setNote(''); if (await store()) setNote(t('wizards.movie.saved')); };
  /** A plan being written or waiting to be applied is work too: New and Open drop it with the movie. */
  const planOpen = () => !!jobRef.current || !!check?.plan || !!guide;
  /** Before another movie takes this one's place: it is saved first; asked is only when something would really be lost. */
  const mayLeave = async (): Promise<boolean> => {
    const unsaved = latest.current.dirty && movieHasContent(movieRef.current), kept = !unsaved || (native && await store());
    return (kept && !planOpen()) || window.confirm(t('wizards.movie.discard'));
  };
  const open = async (id: string) => {
    if (isStageBusy()) return;
    const req = ++openSeq.current;
    if (!await mayLeave() || req !== openSeq.current || isStageBusy()) return;
    setError(''); setNote('');
    setGone(null);
    try {
      const loaded = await openMovie(id);
      if (req !== openSeq.current || isStageBusy()) return;
      resetDraftRunState();
      const openedDraft = draftRef.current;
      updateMovie(loaded, false, true); setNote(t('wizards.movie.opened'));
      // Read-only look at which recorded clips and reference pictures are gone; failing to look never blocks opening.
      void checkMovie(id).then(c => { if (draftRef.current === openedDraft) setGone(c.missing.length || c.truncated ? c : null); }, () => { if (draftRef.current === openedDraft) setError(t('wizards.movie.check.failed')); });
    } catch (e) { if (req === openSeq.current) setError(e instanceof Error ? e.message : String(e)); }
  };
  const fresh = async () => { if (isStageBusy()) return; const req = ++openSeq.current; if (!await mayLeave() || req !== openSeq.current || isStageBusy()) return; setSaveFailed(false); resetDraftRunState(); updateMovie(newMovie(newMovieId(), ''), false, true); setGone(null); setError(''); setNote(''); forgetPref(DRAFT_KEY); };
  // Every scene is made with LTX (an empty movie: every scene will be), so its media are frames, not references.
  const allLtx = segments.length ? segments.every(g => familyOf(g)) : !!movie.render?.family;
  const pickMovieModel = (name: string) => {
    const x = [...h3Models, ...ltxModels].find(y => y.name === name);
    if (!x) return;
    const family = isSceneFamily(x.family) ? x.family : undefined;
    // Between H3 and LTX the scenes that follow the default lose their references and source clip; made and locked ones keep their model.
    const losing = !family === !movie.render?.family ? 0 : segments.filter(g => !g.model && !g.locked && g.state !== 'done' && (g.inputs?.refs?.length || g.inputs?.source)).length;
    if (losing && !window.confirm(t('wizards.movie.shot.modelDropInputs', { count: String(losing) }))) return;
    writePref(LAST_MODEL_KEY, x.name);
    change(m => setMovieModel(m, x.name, family, videoModel?.name ?? m.render?.model));
  };
  const panelScene = panel?.kind === 'scene' ? segments.find(i => i.id === panel.id) : undefined;
  const panelMedia = panel?.kind === 'media' ? movie.media?.find(x => x.path === panel.path) : undefined;
  const poolScenes = segments.map((g, n) => ({ id: g.id, name: g.title.trim() || t('wizards.movie.scene.untitled', { n: String(n + 1) }) }));
  // One line saying what Movie Maker is working on (a run, a scene, the join, the mix, the planner, describing), shown in the header.
  const sceneName = (id: string) => { const n = segments.findIndex(i => i.id === id); return n < 0 ? id : segments[n].title.trim() || t('wizards.movie.scene.untitled', { n: String(n + 1) }); };
  const working = autoRun ? t(`wizards.movie.run.step.${step.kind}`, { name: step.kind === 'scene' ? sceneName(step.id) : '' })
    : joining ? joining : mixing ? t('wizards.movie.music.mixing')
    : making && activePending?.kind === 'music' ? t('wizards.movie.music.generating')
    : making ? t('wizards.movie.run.step.scene', { name: currentShotState?.id ? sceneName(currentShotState.id) : '' })
    : planning || revising || writing || writingMusic || rewriting ? t('wizards.movie.plan.busy')
    : describing ? t('wizards.movie.media.describing') : '';
  const onWorkingRef = useRef(onWorking); onWorkingRef.current = onWorking;
  useEffect(() => { onWorkingRef.current?.(working); }, [working]);
  // Scenes *Make the movie* will make: not made, outdated, or switched to Remake under their card.
  const toMake = segments.filter(g => g.state !== 'done' || g.remake).length;
  // An outline is planned for the scenes as they are, and its scene n lands on movie scene n: no adding, removing or moving on the timeline meanwhile.
  const orderBlocked = planning ? t('wizards.movie.scene.moveOutline') : job ? t('wizards.movie.scene.movePlanning') : '';
  // Every step the run will take, with the refusals its hand-overs would give (the same checks makeShot/makeChain/makeMusic run).
  const runPreview = segments.length && videoModel && !autoRun && !busy ? previewMovieRun(movie, {
    caps, musicSeconds,
    refusal: (s, m) => {
      if (s.kind === 'music') {
        const r = musicModel && musicHandoff(m, { name: musicModel.name, path: musicModel.path, family: musicModel.family }, true, name => musicLoraModels.some(x => x.name === name), true);
        return r && 'blocked' in r ? { key: r.blocked, ...('detail' in r ? { detail: r.detail } : {}) } : undefined;
      }
      const def = { name: videoModel.name, path: videoModel.path }, found = chainOf(m, s.id);
      if (!s.chain && referenceMode && !track) return { key: 'wizards.movie.music.trackUnknown' };
      const r = s.chain && found ? chainHandoff(m, found.chain, found.index, def, true, convertFileSrc, env, referenceMode) : shotHandoff(m, s.id, def, true, convertFileSrc, env, track);
      return 'blocked' in r ? { key: r.blocked, ...(r.detail ? { detail: r.detail } : {}) } : undefined;
    },
  }) : undefined;
  const pickedMedia = mediaSel.filter(p => movie.media?.some(x => x.path === p));
  const bulk = (action: MediaBulk) => {
    if (!pickedMedia.length) return;
    if (action.kind === 'remove' && pickedMedia.length > 1 && !window.confirm(t('wizards.movie.media.bulkRemoveConfirm', { count: String(pickedMedia.length) }))) return;
    setError(''); setNote('');
    try {
      const r = bulkMedia(movieRef.current, pickedMedia, action);
      updateMovie(r.movie, true); setRefused([]);
      const sceneName = (id: string) => poolScenes.find(x => x.id === id)?.name ?? id;
      setBulkNote([
        r.skipped.length ? t('wizards.movie.media.bulkSkipped', { count: String(r.skipped.length), total: String(pickedMedia.length) }) : '',
        r.refused.length ? t('wizards.movie.media.refused', { scenes: r.refused.map(sceneName).join(', ') }) : '',
        r.full.length ? t('wizards.movie.everywhereSkipped', { count: String(r.full.length) }) : '',
      ].filter(Boolean).join(' '));
      if (action.kind === 'remove') { setMediaSel([]); if (panel?.kind === 'media' && pickedMedia.includes(panel.path)) setPanel(null); }
    } catch (e) { setError(e instanceof Error ? e.message : String(e)); }
  };
  const assign = (path: string, scenes: string[], role: MediaRole, label?: string, director?: Parameters<typeof assignMedia>[5]) => {
    setError('');
    try { const r = assignMedia(movieRef.current, path, scenes, role, label, director); updateMovie(r.movie, true); setRefused(r.refused); }
    catch (e) { setError(e instanceof Error ? e.message : String(e)); }
  };
  // --- The guided way (UX-35): one open step, one button that does the next thing, and a run that goes from the idea to the plan or the film.
  const [choice, setChoice] = useState<{ id: string; kind: MovieKind } | null>(() => readPref(KIND_KEY, null, isKind));
  const [choosing, setChoosing] = useState(false);
  const pickKind = (k: MovieKind) => { const next = { id: movieRef.current.id, kind: k }; setChoice(next); writePref(KIND_KEY, next); setChoosing(false); setOpened(null); };
  const known = movieKind(movie, choice?.id === movie.id ? choice.kind : undefined);
  /** The kind the controls are laid out for; `asked` = the first screen is shown instead of them. */
  const kind = known ?? 'film', asked = choosing || !known;
  const [reader, setReader] = useState<boolean | undefined>();
  const [songRun, setSongRun] = useState(0);
  const [listening, setListening] = useState(false);
  const songDone = useRef<(() => void) | null>(null);
  const [planFirst, setPlanFirst] = usePref<boolean>('wizards.movie.planFirst', true, (v): v is boolean => typeof v === 'boolean');
  const needs = guideNeeds(movie, kind, { ffmpeg: ffmpeg?.ok, videoModel: models ? !!videoModel : native ? undefined : false, planner: llm ? !!llmModel : undefined, forge: forgeBlocked, reader: native ? reader : false });
  const plan: GuidePlan = {
    ...(job ? { job: { failed: job.failed.length, written: job.written.filter(Boolean).length, waits: !!job.revision || outlineGaps(job.outline).length > 0 } } : {}),
    ...(check ? { check: check.plan ? 'plan' as const : 'unusable' as const } : {}),
  };
  const thinking = planning || revising || !!writing || writingMusic || describing;
  const guideBusy = busy || autoRun || thinking || !!ask;
  const filmReady = step.kind === 'done' && !!finalClip;
  const stage = guideStage(movie, { making: busy || autoRun, planning: thinking && !writingMusic && !(describing && !guide) || (!!guide && !planReady(movie)) || !!ask, plan: check && !check.plan && !guide ? { ...plan, check: undefined } : plan, film: !!finalClip });
  // A step the user opened stays open until the movie moves on to another one.
  const [opened, setOpened] = useState<{ step: GuideStep; at: GuideStep } | null>(null);
  const shown = opened?.at === stage ? opened.step : stage;
  const openStep = (s: GuideStep) => setOpened(s === stage ? null : { step: s, at: stage });
  const maker = useRef<HTMLDivElement>(null);
  const seen = useRef<GuideStep>('idea');
  useEffect(() => { if (seen.current === shown) return; seen.current = shown; maker.current?.querySelector(`[data-movie-step="${shown}"]`)?.scrollIntoView?.({ block: 'start' }); }, [shown]);
  /** Opens what a control is folded into and brings it into view. */
  const goTo = (sel: string, press = false) => {
    const el = maker.current?.querySelector<HTMLElement>(sel);
    if (!el) return;
    for (let x = el.parentElement; x; x = x.parentElement) if (x instanceof HTMLDetailsElement) x.open = true;
    el.scrollIntoView?.({ block: 'center' });
    if (press) el.click(); else el.focus();
  };
  // The app's search shows a control that sits in a closed step or in another kind's part.
  useEffect(() => {
    const show = (e: Event) => {
      const el = maker.current?.querySelector((e as CustomEvent<string>).detail);
      if (!el) return;
      const only = el.closest<HTMLElement>('[data-movie-only]')?.dataset.movieOnly, body = el.closest<HTMLElement>('[data-movie-step-body]')?.dataset.movieStepBody as GuideStep | undefined;
      if (asked || (only && only !== kind)) pickKind(only === 'song' ? 'song' : 'film');
      if (body) openStep(body);
    };
    window.addEventListener('deas:reveal-movie', show);
    return () => window.removeEventListener('deas:reveal-movie', show);
  });
  const applyCheck = () => { if (!check?.plan) return; const plan = check.plan!; change(m => applyPlan(m, plan, { rewriteMade, ...checkOpts })); logMovieNotice('plan-applied'); setCheck(null); setRewriteMade(false); setNote(t('wizards.movie.plan.applied')); };
  const startAsked = useRef(false);
  const toDescribe = (movie.media ?? []).filter(x => x.media !== 'audio' && !x.note?.trim()).length;
  /** The question about a planner on another machine comes here, once for everything the run sends: later nobody may be watching. */
  const startGuide = async (goal: GuideRun['goal']) => {
    const startDraft = draftRef.current;
    setError(''); setNote(''); setOpened(null); granted.current = '';
    if (llmModel && llmModel.provider !== 'local' && root && !planReady(movie)) {
     if (startAsked.current) return;
     startAsked.current = true;
     try {
      const where = await plannerDestination(root, llmModel);
      if (draftRef.current !== startDraft) return;
      if (mustAsk(where)) { setAskNoMore(false); setAsk({ host: where.host, chars: 0, scenes: 0, mode: 'suggest', goal, pictures: toDescribe }); return; }
    } catch (e) { if (draftRef.current === startDraft) setError(e instanceof Error ? e.message : String(e)); return; }
     finally { startAsked.current = false; }
    }
    setGuide({ goal, done: {} });
  };
  const allowAsked = () => {
    if (!ask) return;
    logMovieNotice('plan-remote');
    if (askNoMore) writePref(TRUSTED_KEY, [...new Set([...readPref(TRUSTED_KEY, [], isHosts), ask.host])].slice(-50));
    if (ask.goal) { granted.current = ask.host; setAsk(null); setGuide({ goal: ask.goal, done: {} }); } else void run(ask.mode);
  };
  const guidePending = useRef(false);
  const [guideTick, setGuideTick] = useState(0);
  useEffect(() => {
    if (!guide || guidePending.current || guideBusy) return;
    const a = nextGuideAction(movie, guide, { kind, plan, step, describe: native && !!root && !!llmModel && !!toDescribe });
    if (a === 'ready' || a === 'ask' || a === 'stuck') {
      setGuide(null);
      if (a === 'ready') setNote(t('wizards.movie.guide.planReady'));
      if (a === 'stuck') { setError(e => e || t('wizards.movie.guide.stuck')); if (!planReady(movie) && !job && !check) setOpened({ step: 'idea', at: guideStage(movie, { making: false, planning: false, plan: {}, film: !!finalClip }) }); }
      return;
    }
    const startDraft = draftRef.current;
    guidePending.current = true;
    setGuide({ ...guide, done: { ...guide.done, [a]: (guide.done[a] ?? 0) + 1 } });
    const act = async () => {
      if (a === 'describe') await describeAll(undefined, true);
      else if (a === 'song') { setListening(true); await new Promise<void>(done => { songDone.current = done; setSongRun(n => n + 1); }); setListening(false); }
      else if (a === 'plan') { if (planBlocked) setError(planBlocked); else await begin(songMode(movie) || segments.length ? 'write' : 'suggest', true); }
      else if (a === 'write') await writeScenes();
      else if (a === 'apply') applyCheck();
      else if (a === 'retry') { if (step.kind === 'blocked' && step.id) { if (segments.some(g => g.id === step.id)) await makeNow(step.id, true, true); else makeMusic(true); } }
      else if (busyReason) { setError(busyReason); setGuide(null); }
      else { setGuide(null); startRun(); }
    };
    void act().finally(() => { guidePending.current = false; if (draftRef.current === startDraft) setGuideTick(n => n + 1); });
  }, [guide, guideBusy, guideTick, job, check, movie]); // eslint-disable-line react-hooks/exhaustive-deps
  /** Stops what runs: the planner at once, scenes being made after the one under way. */
  const stopAll = () => {
    setGuide(null); setAsk(null);
    if (autoRun) stopRun(); else if (joining) stopJoin(); else if (forging) stopForge();
    if (revising) cancelRevision();
    if (planning || writing || writingMusic) { stopWriting.current = true; setStopping(true); cancelPlanner(); stopForge(); }
  };
  /** *Tell DEAS what to change* on a plan that is already in use: its outline opens again with the change as a proposal. */
  const canRevise = !job && !check && !guideBusy && !!lastPlan && lastPlan.movieId === movie.id && lastPlan.written.length === segments.length && !!llmModel;
  const reviseUsed = () => { if (!lastPlan || !instruction.trim()) return; setOpened(null); setJob(lastPlan); void reviseOutline(); };
  const count = segments.length, madeCount = segments.filter(g => g.state === 'done' && !g.remake).length;
  const writingText = writing && (writing.kind === 'forge' ? t('wizards.movie.forge.writing', { n: String(writing.n), total: String(writing.total), title: writing.title })
    : writing.kind === 'review' ? t('wizards.movie.plan.checkingContinuity', { n: String(writing.n), total: String(writing.total) })
    : writing.kind === 'fix' ? t('wizards.movie.plan.fixingScene', { n: String(writing.n), title: writing.title })
    : t('wizards.movie.plan.writingScene', { n: String(writing.n), total: String(writing.total), title: writing.title }));
  const missing = needs.find(x => x.state === 'need') ?? needs.find(x => x.state === 'wait');
  const needText = (key: NeedKey, state: GuideNeed['state']) => {
    if (key === 'ffmpeg') return `${t('wizards.movie.guide.need.ffmpeg.need')}${ffmpeg?.hint ? ` ${ffmpeg.hint}` : ''}`;
    const file = music?.file && fileName(music.file);
    if (state === 'ok') switch (key) {
      case 'song': return file ?? '';
      case 'lyrics': return parseTimed(music?.timed).length ? t('wizards.movie.guide.need.lyrics.ok', { lines: String(parseTimed(music?.timed).length) }) : t('wizards.movie.guide.need.lyrics.auto');
      case 'media': case 'singer': return movie.media?.length ? t('wizards.movie.guide.need.media.ok', { count: String(movie.media.length), names: movie.media.slice(0, 3).map(x => fileName(x.path)).join(', ') }) : t('wizards.movie.guide.need.media.placed');
      case 'video': return t('wizards.movie.guide.need.video.ok', { name: videoModel?.name ?? '' });
      case 'planner': return t('wizards.movie.guide.need.planner.ok', { name: llmModel?.name ?? '' });
    }
    return t(`wizards.movie.guide.need.${key}.${state === 'wait' ? 'wait' : state === 'ok' ? 'ok' : state}`);
  };
  const needAction = (key: NeedKey, state: GuideNeed['state']) => {
    const change = t('wizards.movie.guide.change'), add = t('wizards.movie.guide.add');
    switch (key) {
      case 'story': return state === 'ok' ? undefined : { label: t('wizards.movie.guide.write'), run: () => goTo('[data-movie-story]') };
      case 'song': return { label: state === 'ok' ? change : t('wizards.movie.guide.choose'), run: () => void chooseMusic() };
      case 'lyrics': return { label: t('wizards.movie.guide.show'), run: () => goTo('[data-movie-song-lyrics]') };
      case 'singer': case 'media': return { label: state === 'ok' ? change : add, run: () => goTo('[data-movie-media-add]', true) };
      case 'video': return state === 'need' ? { label: t('wizards.movie.guide.find'), run: () => findInLibrary('MiniMax H3') } : state === 'ok' && h3Models.length + ltxModels.length > 1 ? { label: change, run: () => goTo('[data-movie-shot-model]') } : undefined;
      case 'planner': return state === 'wait' ? undefined : state === 'ok' ? { label: change, run: () => goTo('[data-movie-llm]') } : { label: t('wizards.movie.guide.setUp'), run: () => window.dispatchEvent(new Event(llmSetupEvent)) };
      case 'ffmpeg': return { label: t('wizards.movie.guide.setUp'), run: () => window.dispatchEvent(new CustomEvent(showPartsEvent, { detail: 'ffmpeg' })) };
      case 'forge': return undefined;
    }
  };
  const main: MovieMain = (() => {
    const stop = { id: 'stop', label: t(autoRun ? 'wizards.movie.run.stop' : 'wizards.movie.guide.stop'), run: stopAll, running: autoRun };
    const progress = busy || autoRun ? count ? { done: madeCount, total: count } : undefined : writing ? { done: writing.n - 1, total: writing.total } : undefined;
    if (ask) return { id: 'wait', label: t('wizards.movie.guide.continue'), disabled: true, head: t('wizards.movie.plan.remoteTitle'), warn: true };
    if (guide || autoRun || thinking || busy) {
      const head = writingText || working || (listening && t('wizards.movie.song.reading')) || t('wizards.movie.guide.working');
      // One scene made on its own, a mix or a description has no stop of its own here (Generate and Monitoring do).
      return guide || autoRun || planning || revising || writing || writingMusic || joining || forging ? { ...stop, head, progress, ...(autoRun ? { note: t('wizards.movie.guide.made', { done: String(madeCount), count: String(count) }) } : {}) }
        : { id: 'wait', label: t('wizards.movie.guide.wait'), disabled: true, head, progress };
    }
    if (check?.plan) { const held = !!checkOpts.order && (busy || autoRun); return { id: 'apply', label: t('wizards.movie.guide.use'), run: applyCheck, disabled: held, head: t('wizards.movie.guide.checkHead'), note: t('wizards.movie.guide.checkNote') }; }
    if (job?.revision) return { id: 'wait', label: t('wizards.movie.guide.continue'), disabled: true, head: t('wizards.movie.guide.revisionHead'), warn: true };
    if (job) { const gaps = outlineGaps(job.outline); return gaps.length ? { id: 'wait', label: t('wizards.movie.guide.continue'), disabled: true, head: t('wizards.movie.plan.outlineGaps', { scenes: gaps.join(', ') }), warn: true }
      : { id: 'continue', label: t('wizards.movie.guide.continue'), run: () => void startGuide('plan'), disabled: !llmModel, head: t('wizards.movie.guide.outlineHead'), note: t('wizards.movie.plan.outlineProgress', { done: String(job.written.filter(Boolean).length), total: String(job.written.length) }) }; }
    if (filmReady && !toMake) return { id: 'reveal', label: revealLabel(t('wizards.movie.result.reveal')), title: t('wizards.movie.result.revealHint'), disabled: !native, head: t('wizards.movie.guide.filmHead'), note: t('wizards.movie.guide.filmNote'), run: () => { void invoke('native_media_reveal', { path: finalClip }).catch(e => setError(String(e))); } };
    if (planReady(movie)) {
      const off = ffmpeg?.ok === false ? needText('ffmpeg', 'need') : !native || !onPrepare ? t('wizards.movie.plan.native') : busyReason || (!videoModel ? needText('video', models ? 'need' : 'wait') : ''), failed = step.kind === 'blocked' && step.why === 'failed' && !!step.id;
      return { id: 'run', label: failed ? t('wizards.movie.guide.again') : toMake && toMake < count ? t('wizards.movie.run.startCount', { count: String(toMake) }) : t('wizards.movie.run.start'), run: failed ? () => void startGuide('film') : startRun, disabled: !!off, title: off || undefined, warn: !!off || failed,
        head: off || t(failed ? 'wizards.movie.guide.failedHead' : madeCount ? 'wizards.movie.guide.goOnHead' : 'wizards.movie.guide.readyHead'), note: t(madeCount ? 'wizards.movie.guide.made' : 'wizards.movie.guide.size', { done: String(madeCount), count: String(count), seconds: String(scenesSeconds(movie)) }) };
    }
    // The words of a song that is still to be read are no reason to stop here.
    const unread = kind === 'song' && !songMode(movie) && !brief.text.trim() && !!reader;
    const why = missing ? needText(missing.key, missing.state) : unread ? '' : planBlocked || (!planFirst && busyReason) || '';
    return { id: 'plan', label: t(planFirst ? 'wizards.movie.guide.make.plan' : 'wizards.movie.guide.make.film'), run: () => void startGuide(planFirst ? 'plan' : 'film'), disabled: !!why, title: why || undefined, warn: !!why, head: why || t('wizards.movie.guide.allThere'), note: t(planFirst ? 'wizards.movie.guide.planNote' : 'wizards.movie.guide.straightNote') };
  })();
  const media = movie.media?.length ?? 0;
  const summary: Record<GuideStep, string> = {
    idea: shown === 'idea' ? t(`wizards.movie.guide.sum.${kind}`) : [kind === 'song' && music?.file ? fileName(music.file) : '', brief.text.trim().replace(/\s+/g, ' ').slice(0, 70), media ? t('wizards.movie.guide.sum.media.count', { count: String(media) }) : '', movie.aspect].filter(Boolean).join(' · '),
    plan: count ? t('wizards.movie.guide.size', { count: String(count), seconds: String(scenesSeconds(movie)) }) : t('wizards.movie.guide.sum.plan'),
    scenes: count ? t('wizards.movie.guide.made', { done: String(madeCount), count: String(count) }) : t('wizards.movie.guide.sum.scenes'),
    film: t(finalClip ? 'wizards.movie.guide.sum.filmReady' : 'wizards.movie.guide.sum.filmWait'),
  };
  const stepDone: Record<GuideStep, boolean> = { idea: !needs.some(x => x.state === 'need' || x.state === 'wait') || (!!count && madeCount === count), plan: planReady(movie) && !job && !check?.plan, scenes: !!count && madeCount === count, film: filmReady };
  const step1 = {
    story: <div key="story">      <label className="forge-field"><span>{t('wizards.movie.story')}</span>
        <textarea data-movie-story rows={4} maxLength={20000} value={brief.text} placeholder={t('wizards.movie.storyPlaceholder')} onChange={e => change(m => editItem(m, 'brief', e.target.value))}/></label></div>,
    // Empty, its *Add* is the one in the checklist.
    pool: <div key="pool" className={movie.media?.length ? undefined : 'movie-pool-empty'}>
      <MovieIdentities movie={movie} onChange={change}/>
      <MovieMediaPool media={movie.media ?? []} scenes={poolScenes} usedIn={path => scenesUsing(movie, path)} roleOf={path => roleOf(movie, path)} planPlaced={path => movie.media?.find(x => x.path === path)?.placedBy === 'plan'} roots={mediaRoots} toSrc={convertFileSrc} describing={describing}
        open={panel?.kind === 'media' ? panel.path : undefined} onOpen={path => { setRefused([]); setPanel({ kind: 'media', path }); }}
        onAdd={items => change(m => addMedia(m, items))} onRemove={path => { change(m => dropMedia(m, path)); if (panel?.kind === 'media' && panel.path === path) setPanel(null); }}
        onDropOnScene={(path, id) => { const x = movie.media?.find(y => y.path === path); if (!x) return; const role = roleOf(movie, path); assign(path, [...new Set([...scenesUsing(movie, path), id])], allLtx && role === 'reference' ? (x.media === 'video' ? 'source' : 'first') : role, x.label); }}
        onMove={(path, to) => change(m => moveMedia(m, path, to))}
        onDescribe={native && root && llmModel ? () => describeAll() : null}
        selected={pickedMedia} onSelect={paths => { setMediaSel(paths); setBulkNote(''); }} onBulk={bulk} bulkNote={bulkNote} family={allLtx ? 'ltx-2' : 'minimax-h3'}/>
    </div>,
    song: <div key="song" data-movie-only="song" hidden={kind !== 'song' || !music?.file}>
      <MovieSong wanted={kind === 'song'} auto={songRun} onAutoDone={() => songDone.current?.()} onReader={setReader} movie={movie} native={native} root={root} folders={modelFolders(folders.models, folders.extraModels, root)} limits={limits} busy={busy || planning || !!writing} onChange={change} onPick={() => void chooseMusic()}
        languages={aceLanguages.filter(l => l !== 'unknown').map(l => ({ code: l, label: languageLabel(l, locale) }))}/>
    </div>,
    music: <div key="music" data-movie-only="film" hidden={kind === 'song'}>
      <div className="movie-music-brief" data-movie-music-brief>
        <label className="movie-check movie-music-switch"><input type="checkbox" data-movie-music-on checked={musicOn(movie)} onChange={e => change(m => setMusicOn(m, e.target.checked))}/> <strong>{t('wizards.movie.music.on')}</strong></label>
        <p className="forge-note" data-movie-music-on-hint>{t(songMode(movie) ? 'wizards.movie.song.on' : musicOn(movie) ? 'wizards.movie.music.onHint' : 'wizards.movie.music.offHint', { seconds: String(musicSecs) })}</p>
        {musicOn(movie) && !songMode(movie) && <>
        <fieldset className="movie-music-kind" data-movie-music-kind>
          <legend className="forge-note">{t('wizards.movie.music.kind')}</legend>
          <label className="movie-check"><input type="radio" name={`movie-music-kind-${movie.id}`} data-movie-music-kind-option="instrumental" checked={!music?.vocals} onChange={() => change(m => setMusicFields(m, { vocals: false }))}/> {t('wizards.movie.music.kindInstrumental')}</label>
          <label className="movie-check"><input type="radio" name={`movie-music-kind-${movie.id}`} data-movie-music-kind-option="song" checked={!!music?.vocals} onChange={() => change(m => setMusicFields(m, { vocals: true }))}/> {t('wizards.movie.music.kindSong')}</label>
        </fieldset>
        <p className="forge-note" data-movie-music-kind-hint>{t(music?.vocals ? 'wizards.movie.music.kindSongHint' : 'wizards.movie.music.kindInstrumentalHint')}</p>
        <div className="wizards-fields movie-music-row">
          <label className="forge-field"><span>{t('wizards.movie.music.preset')}</span>
            <select data-movie-music-preset value={presetValue} onChange={e => { const p = musicPreset(e.target.value); change(m => p ? setMusicFields(setMusicPrompt(m, p[presetDialect(musicModel?.family)]), { preset: p.id, bpm: p.bpm }) : setMusicFields(m, { preset: undefined })); }}>
              <option value="">{t('wizards.movie.music.presetOwn')}</option>
              {MUSIC_PRESETS.map(p => <option key={p.id} value={p.id}>{presetName(p, locale)}</option>)}
            </select></label>
          {aceMusic && <label className="forge-field movie-num"><span>{t('wizards.movie.music.bpm')}</span>
            <input type="number" data-movie-music-bpm min={MUSIC_BPM[0]} max={MUSIC_BPM[1]} step={1} value={music?.bpm ?? ''} placeholder={t('wizards.movie.music.bpmAuto')} title={t('wizards.movie.music.bpmHint')}
              onChange={e => { const v = Number(e.target.value); change(m => setMusicFields(m, { bpm: e.target.value === '' || !Number.isFinite(v) ? undefined : v })); }}/></label>}
          {aceMusic && !!music?.vocals && <label className="forge-field"><span>{t('wizards.movie.music.language')}</span>
            <select data-movie-music-language value={music?.language ?? 'en'} onChange={e => change(m => setMusicFields(m, { language: e.target.value }))}>
              {aceLanguages.filter(l => l !== 'unknown').map(l => <option key={l} value={l}>{languageLabel(l, locale)}</option>)}
            </select></label>}
        </div>
        <div className="movie-music-texts">
          <div className="movie-field-with-note">
            <label className="forge-field"><span>{t('wizards.movie.music.prompt')}</span>
              <textarea data-movie-music-prompt rows={3} maxLength={2000} value={musicStyleShown} placeholder={t('wizards.movie.music.promptPlaceholder')} onChange={e => change(m => setMusicPrompt(m, e.target.value))}/></label>
            {musicStyleSent !== musicStyleShown.trim() && <p className="forge-note" data-movie-music-style-note title={t('wizards.movie.music.styleSentHint')}>{t('wizards.movie.music.styleSent', { style: musicStyleSent })}</p>}
          </div>
          {!!music?.vocals && <div className="movie-field-with-note">
            <label className="forge-field"><span>{t('wizards.movie.music.lyrics')}</span>
              <textarea data-movie-music-lyrics rows={3} maxLength={4000} value={music?.lyrics ?? ''} placeholder={t('wizards.movie.music.lyricsPlaceholder')} onChange={e => change(m => setMusicFields(m, { lyrics: e.target.value }))}/></label>
            {musicFit && <p className="forge-note" data-movie-music-fit>{t(`wizards.movie.music.fit.${musicFit.key}`, { words: String(musicFit.words), seconds: String(musicFit.seconds), fits: String(musicFit.fits) })}</p>}
          </div>}
        </div>
        <div className="wizards-row movie-button-group">
          <button type="button" className="forge-ghost" data-movie-music-write disabled={!!musicWriteBlocked || writingMusic || planning} title={musicWriteBlocked || t('wizards.movie.music.writeHint')} onClick={() => void begin('music')}>{t(writingMusic ? 'wizards.movie.plan.busy' : 'wizards.movie.music.write')}</button>
          {writingMusic && <button type="button" className="forge-ghost" data-movie-music-cancel onClick={cancelPlanner}>{t('wizards.movie.plan.cancel')}</button>}
        </div>
        {musicCheck && !musicCheck.music && <div className="wizards-step" data-movie-music-invalid>
          <p className="error-message" role="alert">{t('wizards.movie.plan.invalid')}</p>
          <ul>{musicCheck.errors.slice(0, 6).map((e, n) => <li key={n} className="forge-note">{e}</li>)}</ul>
        </div>}
        {musicCheck?.music && (() => { const mu = musicCheck.music, d = musicDiff(movie, mu, musicReplace); return <div className="wizards-step movie-plan-music" data-movie-music-proposal>
          <strong>{t('wizards.movie.music.proposal')}</strong>
          {mu.music && <p className="forge-note">{t(`wizards.movie.plan.musicField.${d.style}`, { field: t('wizards.movie.music.prompt'), value: mu.music })}</p>}
          {mu.musicBpm && <p className="forge-note">{t(`wizards.movie.plan.musicField.${d.bpm}`, { field: t('wizards.movie.music.bpm'), value: String(mu.musicBpm) })}</p>}
          {mu.musicLyrics && <><p className="forge-note">{t(`wizards.movie.plan.musicField.${d.lyrics}`, { field: t('wizards.movie.music.lyrics'), value: t('wizards.movie.plan.lyricsBelow') })}</p><pre className="movie-plan-lyrics">{mu.musicLyrics}</pre></>}
          {musicCheck.warnings.map((w, n) => <p key={n} className="forge-note">{w}</p>)}
          <label className="forge-note movie-check"><input type="checkbox" data-movie-music-replace checked={musicReplace} onChange={e => setMusicReplace(e.target.checked)}/> {t('wizards.movie.music.replace')}</label>
          <div className="wizards-row movie-button-group">
            <button type="button" className="action-button" data-movie-music-apply onClick={() => { change(m => applyMusic(m, mu, musicReplace)); setMusicCheck(null); setMusicReplace(false); }}>{t('wizards.movie.plan.apply')}</button>
            <button type="button" className="forge-ghost" data-movie-music-discard onClick={() => { setMusicCheck(null); setMusicReplace(false); }}>{t('wizards.movie.plan.discard')}</button>
          </div>
        </div>; })()}
        </>}
      </div>
    </div>,
  };
  /** The scenes: shown in the step that is open, the plan's while another one is. */
  const timeline = <div className="wizards-step" data-movie-scenes>
      <span className="forge-note" data-movie-length>{t('wizards.movie.scenesLength', { seconds: String(scenesSeconds(movie)), actual: String(Math.round(segments.reduce((a, g, n) => a + actualSeconds(movie, g, !!g.continuous && n > 0), 0) * 100) / 100) })}</span>
      {gap !== undefined && limits && !fitsTrack(movie) && <div className="wizards-row" data-movie-track-gap>
        <span className="forge-note" role="status">{t(gap < 0 ? 'wizards.movie.fit.short' : 'wizards.movie.fit.long', { seconds: String(Math.round(Math.abs(gap) * 10) / 10) })}</span>
        <button type="button" className="forge-ghost" data-movie-track-fit disabled={busy || autoRun} onClick={() => change(m => songMode(m) ? fitSong(m, limits) : fitMovieToTrack(m, music!.fileSeconds!, limits))}>{t('wizards.movie.fit.run')}</button>
      </div>}
      {!!segments.length && !videoModel && <p className="forge-note" data-movie-shot-nomodel>{t(h3Models.length + ltxModels.length ? 'wizards.movie.shot.modelGone' : 'wizards.movie.shot.noModel')}</p>}
      <MovieTimeline isLtx={g => !!familyOf(g)} scenes={segments} music={music} film={final} open={panel} onOpen={setPanel} toSrc={convertFileSrc}
        running={isSceneRunning}
        moveBlocked={busy || autoRun ? t('wizards.movie.scene.moveBusy') : orderBlocked}
        structureBlocked={orderBlocked}
        onMove={(id, targetId, side) => change(m => {
          if (side === 'before') return moveScene(m, id, targetId);
          // After the target: before the scene that follows the target's seamless chain (or at the end).
          const order = m.items.filter(i => i.kind === 'segment'), group = sceneGroup(m, targetId);
          const after = order[order.findIndex(i => i.id === group[group.length - 1]) + 1];
          return moveScene(m, id, after?.id ?? null);
        })}
        cutsOnly={songMode(movie) ? t('wizards.movie.song.cutsOnly') : ''}
        onRename={(id, title) => change(m => setItemTitle(m, id, title))}
        onRemake={(id, on) => change(m => setRemake(m, id, on))}
        onTransition={(id, kind, seconds) => { change(m => setTransition(m, id, kind, seconds)); if (!autoRunRef.current && !(sent.current?.kind === 'scene' && sent.current.origin === 'auto' && sent.current.draft === draftRef.current)) setRestitch(true); }}
        onAdd={() => { const next = (songMode(movie) && limits ? addSongScene(movie, scene?.id, limits) : undefined) ?? addScene(movie, newSceneSeconds, scene?.id); change(() => next); const id = next.items.filter(i => i.kind === 'segment')[sceneIndex + 1]?.id; if (id) setPanel({ kind: 'scene', id }); }}
        onRemove={id => {
          // A made scene holds a finished clip: ask first (the file itself stays where it is). The open panel moves to a neighbour.
          if (segments.length <= 1 && (!!joining || mixing)) return;
          const at = segments.findIndex(g => g.id === id), g = segments[at];
          if (!g || (g.state === 'done' && !window.confirm(t('wizards.movie.scene.removeMade', { name: g.title.trim() || t('wizards.movie.scene.untitled', { n: String(at + 1) }) })))) return;
          change(m => songMode(m) && limits ? removeSongScene(m, id, limits) : removeScene(m, id));
          setSceneProposal(p => p?.id === id ? null : p);
          if (panel?.kind === 'scene' && panel.id === id) { const next = segments[at + 1]?.id ?? segments[at - 1]?.id; setPanel(next ? { kind: 'scene', id: next } : null); }
        }}/>
      {runPreview && <MovieRunPreview preview={runPreview} size={fixedSize} sceneName={sceneName}/>}
      <details className="movie-more"><summary>{t('wizards.movie.guide.scenesHelp')}</summary><p className="forge-note">{t('wizards.movie.scenesHint')} {t('wizards.movie.run.hintRemake')}</p></details>
  </div>;
  const timelineIn: GuideStep = shown === 'scenes' || shown === 'film' ? shown : 'plan';
  const stepProps = (id: GuideStep) => ({ n: GUIDE_STEPS.indexOf(id) + 1, id, summary: summary[id], open: shown === id, done: stepDone[id], later: GUIDE_STEPS.indexOf(id) > GUIDE_STEPS.indexOf(stage), onOpen: () => openStep(id) });
  return <div ref={maker} className="forge-card wizards-form movie-maker" data-wizard-form="movie">
    <div className="forge-card-head movie-head">
      <h3 className="forge-card-title">{t(asked ? 'wizards.movie.name' : `wizards.movie.guide.kind.${kind}`)}</h3>
      <input hidden={asked} type="text" className="movie-title" data-movie-title aria-label={t('wizards.movie.movieTitle')} placeholder={t('wizards.movie.movieTitle')} value={movie.title} maxLength={120} onChange={e => change(m => setBrief(m, { title: e.target.value }))}/>
      {!asked && movieHasContent(movie) && <span className="forge-note" {...(dirty ? { 'data-movie-dirty': true } : { 'data-movie-kept': true })}>{t(!dirty ? 'wizards.movie.savedAuto' : saveFailed || !native ? 'wizards.movie.unsaved' : 'wizards.movie.saving')}</span>}
      <div className="movie-button-group" role="group" aria-label={t('wizards.movie.file')}>
        {!asked && !count && !guideBusy && !guide && <button type="button" className="movie-link" data-movie-kind-change onClick={() => setChoosing(true)}>{t('wizards.movie.guide.other')}</button>}
        <button type="button" className="forge-ghost" data-movie-new hidden={asked && !dirty} disabled={busy} onClick={() => void fresh()}>{t('wizards.movie.new')}</button>
        <button type="button" className="forge-ghost" data-movie-save hidden={!saveFailed || !dirty} disabled={!native || !dirty} onClick={() => void save()}>{t('wizards.movie.save')}</button>
      </div>
    </div>
    <MovieKinds hidden={!asked} onPick={pickKind}/>
    {gone && <div className="wizards-step" role="alert" data-movie-gone>
      <p className="forge-note">{t('wizards.movie.check.missing', { count: String(gone.missing.length) })}</p>
      <ul>{gone.missing.slice(0, 30).map((f, n) => <li key={n} className="forge-note" title={f.path}>{t(`wizards.movie.check.${f.kind}`, { title: movie.items.find(i => i.id === f.id)?.title || f.id, name: fileName(f.path) })}</li>)}</ul>
      {gone.truncated && <p className="forge-note">{t('wizards.movie.check.truncated')}</p>}
      <div className="wizards-row">
        {gone.missing.some(f => f.kind === 'result') && <button type="button" className="forge-ghost" data-movie-gone-mark onClick={() => { const ids = [...new Set(gone.missing.filter(f => f.kind === 'result').map(f => f.id))]; change(m => markResultsMissing(m, ids)); setGone(g => g && { ...g, missing: g.missing.filter(f => f.kind !== 'result') }); }}>{t('wizards.movie.check.mark')}</button>}
        <button type="button" className="forge-ghost" data-movie-gone-dismiss onClick={() => setGone(null)}>{t('wizards.movie.check.dismiss')}</button>
      </div>
    </div>}
    <div className="movie-guide" data-movie-guide hidden={asked}>
      <MovieStep {...stepProps('idea')}>
        <MovieNeeds needs={needs} text={needText} action={needAction}/>
        {(kind === 'song' ? [step1.song, step1.pool, step1.story] : kind === 'media' ? [step1.pool, step1.story, step1.song] : [step1.story, step1.pool, step1.song])}
        <div className="movie-essentials">
          <label className="forge-field"><span>{t('wizards.movie.aspect')}</span>
            <AspectPicker data-movie-aspect value={movie.aspect} omit={['custom']} onChange={a => change(m => setBrief(m, { aspect: a }))}/></label>
          <div className="movie-length" hidden={kind === 'song'}>
        <label className="forge-field movie-num"><span>{t('wizards.movie.plan.wantedSeconds')}</span>
          <input type="number" data-movie-wanted-seconds min={limits?.min ?? 1} max={WANTED_LIMITS.seconds} step={limits?.step ?? 0.5} value={movie.wanted?.seconds ?? ''} placeholder={String(wanted.seconds)} title={t('wizards.movie.plan.wantedSecondsHint')} disabled={planning || !!writing}
            onChange={e => { const v = Number(e.target.value); change(m => setWanted(m, { seconds: e.target.value === '' || !(v > 0) ? undefined : Math.min(WANTED_LIMITS.seconds, v) })); }}/></label>
            <div className="movie-chips" role="group" aria-label={t('wizards.movie.plan.wantedSeconds')}>{[30, 60, 120].map(n => <button type="button" key={n} aria-pressed={wanted.seconds === n} data-movie-length-chip={n} disabled={planning || !!writing} onClick={() => change(m => setWanted(m, { seconds: n }))}>{t('wizards.movie.scene.seconds', { seconds: String(n) })}</button>)}</div>
          </div>
          {kind === 'song' && <p className="forge-note">{t('wizards.movie.guide.songLength')}</p>}
        </div>
        <MovieFileName key={movie.id} value={movie.filePattern} placeholder={SCENE_PATTERN_EXAMPLE} onChange={filePattern => change(m => ({ ...m, filePattern }))}/>
        {step1.music}
        <details className="movie-more" data-movie-customise>
          <summary>{t('wizards.movie.guide.customise')}</summary>
          <p className="forge-note">{t('wizards.movie.guide.customiseHint')}</p>
          <div className="wizards-fields movie-idea-head">
          <label className="forge-field"><span>{t('studio.run.resolution.title')}</span>
            <select data-movie-render-resolution value={render.resolution} onChange={e => change(m => setRender(m, { resolution: e.target.value }))}>
              {MOVIE_RESOLUTIONS.map(r => <option key={r} value={r}>{resolutionLabel(r, t)}</option>)}
            </select></label>
          <label className="forge-field movie-num"><span>{t('studio.run.steps')}</span>
            <input type="number" data-movie-render-steps min={SAMPLING_LIMITS.steps[0]} max={SAMPLING_LIMITS.steps[1]} step={1} value={movieSampling?.steps ?? ''}
              onChange={e => { const v = Number(e.target.value); if (e.target.value !== '' && Number.isFinite(v)) change(m => setRender(m, { steps: v })); }}/></label>
          <label className="forge-field movie-num"><span>{t('studio.run.cfg')}</span>
            <input type="number" data-movie-render-cfg min={SAMPLING_LIMITS.cfg[0]} max={SAMPLING_LIMITS.cfg[1]} step={0.1} value={movieSampling?.cfg ?? ''}
              onChange={e => { const v = Number(e.target.value); if (e.target.value !== '' && Number.isFinite(v)) change(m => setRender(m, { cfg: v })); }}/></label>
          <label className="forge-field"><span>{t('studio.run.opt.speed')}</span>
            <select data-movie-render-speed value={render.speed ?? (speedOf(undefined, defaultFamily) || 'normal')} title={t('studio.speed.help')} onChange={e => change(m => setRender(m, { speed: e.target.value as 'normal' | Speed }))}>
              <option value="normal">{t('studio.speed.off')}</option>{speeds.filter(s => !allLtx || s === 'fast').map(s => <option key={s} value={s}>{t(`studio.speed.${s}`)}</option>)}
            </select></label>
          {(render.steps !== undefined || render.cfg !== undefined) && <button type="button" className="forge-ghost movie-render-reset" data-movie-render-reset title={t('wizards.movie.render.resetHint')} aria-label={t('wizards.movie.render.resetHint')}
            onClick={() => change(m => setRender(m, { steps: undefined, cfg: undefined }))}>{t('wizards.movie.render.reset')}</button>}
          </div>
      <p className="forge-note" data-movie-render-note>{t('wizards.movie.render.movieNote', {
          size: movie.aspect === 'auto' ? t('wizards.movie.render.autoSize') : fixedSize ? `${fixedSize.width}×${fixedSize.height}` : '—',
          steps: String(movieSampling?.steps ?? '—'), cfg: String(movieSampling?.cfg ?? '—'), sampler: `${movieSampling?.sampler ?? '—'} / ${movieSampling?.scheduler ?? '—'}`,
          model: videoModel?.name ?? t('wizards.movie.render.noModel'),
        }) + (render.steps === undefined && render.cfg === undefined ? ` ${t(variant ? 'wizards.movie.render.variantStart' : 'wizards.movie.render.familyStart', { variant: variant?.id ?? '' })}` : '')}</p>
      {movie.aspect === 'auto' && <p className="forge-note" data-movie-aspect-auto>{t('wizards.movie.aspectAuto')}</p>}
      {(h3Models.length + ltxModels.length > 1 || (!videoModel && h3Models.length + ltxModels.length > 0)) && <label className="forge-field"><span>{t('wizards.movie.shot.model')}</span>
        <select data-movie-shot-model value={videoModel?.name ?? ''} disabled={busy || autoRun} onChange={e => pickMovieModel(e.target.value)}>
          {!videoModel && <option value="">—</option>}
          {[PLAN_FAMILY, ...SCENE_FAMILIES].map(f => { const list = [...h3Models, ...ltxModels].filter(x => x.family === f); return !!list.length && <optgroup key={f} label={familyData(f)?.name ?? f}>{list.map(x => <option key={x.path} value={x.name}>{x.name}</option>)}</optgroup>; })}
        </select></label>}
      <div className="movie-music-brief" data-movie-loras>
        <strong className="movie-subtitle">{t('wizards.movie.loras.title')}</strong>
        <p className="forge-note">{t('wizards.movie.loras.hint')}</p>
        <MovieLoras value={movie.render?.loras ?? []} installed={(models ?? []).filter(x => x.category === 'loras' && x.family === loraFamilyOf(defaultFamily))} disabled={busy || autoRun} none={t('wizards.movie.loras.none')} onChange={list => change(m => setMovieLoras(m, list))}/>
      </div>
      {!allLtx && <div className="movie-music-brief" data-movie-references>
        <MovieRefMods value={movie.refmods ?? []} library={refmodLibrary} onChange={list => change(m => setMovieRefmods(m, list))}/>
        <div className="wizards-row">
          <strong className="movie-subtitle">{t('studio.run.dock.dials')}</strong>
          <span className="forge-note" data-movie-dials-now>{dialSummary(movie.render?.dials ?? []) || t('wizards.movie.dials.none')}</span>
          <button type="button" className="forge-ghost" data-movie-dials-open aria-haspopup="dialog" onClick={() => setDialsOpen('movie')}>{t('wizards.movie.dials.open')}</button>
        </div>
      </div>}
          <div className="movie-planner">
      {llm && !llm.length && <p className="forge-note" data-movie-no-model>{t('wizards.movie.plan.noModel')}</p>}
      {!!llm?.length && <label className="forge-field"><span>{t('wizards.movie.plan.model')}</span>
        <select data-movie-llm value={llmKey} onChange={e => { setLlmKey(e.target.value); writePref(LAST_LLM_KEY, e.target.value); setAsk(null); }}>
          {llm.map(m => <option key={`${m.provider}:${m.id}`} value={`${m.provider}:${m.id}`}>{m.provider === 'local' ? m.name : `${m.name} (${m.provider})`}</option>)}
        </select></label>}
      {!!llm?.length && <label className="forge-field"><span>{t('wizards.movie.plan.context')}</span>
        <select data-movie-llm-context value={context} title={t('wizards.movie.plan.contextHint')} aria-describedby="movie-llm-context-hint" disabled={planning || revising || !!writing} onChange={e => setContext(Number(e.target.value))}>
          {CONTEXT_CHOICES.map(n => <option key={n} value={n}>{t('wizards.movie.plan.contextTokens', { tokens: n.toLocaleString(locale) })}</option>)}
        </select></label>}
      {!!llm?.length && <p className="forge-note" id="movie-llm-context-hint" data-movie-llm-context-hint>{t('wizards.movie.plan.contextHint')}</p>}
      <div className="movie-forge" data-movie-forge>
        <strong className="movie-subtitle">{t('wizards.movie.forge.title', { model: allLtx ? familyData(defaultFamily)?.name ?? 'LTX' : familyData(PLAN_FAMILY)?.name ?? '' })}</strong>
        <p className="forge-note">{[allLtx ? '' : t('wizards.movie.forge.hint'), allLtx || segments.some(g => familyOf(g)) ? t('wizards.movie.forge.hintLtx') : ''].filter(Boolean).join(' ')}</p>
        {forgeUsable.length > 0 && <label className="forge-field"><span>{t('wizards.movie.forge.model')}</span>
          <select data-movie-forge-model value={forgeModel} disabled={planning || !!writing} onChange={e => setForgeModelPref(e.target.value)}>
            {forgeUsable.map(m => <option key={m.id} value={m.id}>{m.label}</option>)}
          </select></label>}
        {forgeBlocked && <p className="forge-note" data-movie-forge-blocked>{forgeBlocked}</p>}
      </div>
            <div className="movie-inline-fields" data-movie-plan-wanted>
        <label className="forge-field movie-num"><span>{t('wizards.movie.plan.wantedScenes')}</span>
          <input type="number" data-movie-wanted-scenes min={1} max={WANTED_LIMITS.scenes} step={1} value={movie.wanted?.scenes ?? ''} placeholder={limits ? `${t('wizards.movie.plan.scenesAuto')} (${autoScenes(movie, wanted.seconds, limits)})` : t('wizards.movie.plan.scenesAuto')} title={t('wizards.movie.plan.wantedScenesHint', { max: String(limits?.max ?? 15) })} disabled={planning || !!writing}
            onChange={e => { const v = Math.round(Number(e.target.value)); change(m => setWanted(m, { scenes: e.target.value === '' || !(v >= 1) ? undefined : Math.min(WANTED_LIMITS.scenes, v) })); }}/></label>
            </div>
          </div>
        </details>
      </MovieStep>
      <MovieStep {...stepProps('plan')}>
        <div className="wizards-step" data-movie-plan>
        {!count && !job && !check && !guide && !thinking && <p className="forge-note" data-movie-plan-empty>{t('wizards.movie.guide.planEmpty')}</p>}
      {ask && <div className="wizards-step" role="alertdialog" aria-label={t('wizards.movie.plan.remoteTitle')} data-movie-remote>
        <strong>{t('wizards.movie.plan.remoteTitle')}</strong>
        <p className="forge-note">{ask.goal ? t(ask.pictures ? 'wizards.movie.guide.sendPictures' : 'wizards.movie.guide.send', { host: ask.host, count: String(ask.pictures) }) : t('wizards.movie.plan.remoteBody', { chars: String(ask.chars), scenes: String(ask.scenes), host: ask.host })}</p>
        <label className="forge-note movie-check"><input type="checkbox" data-movie-remote-trust checked={askNoMore} onChange={e => setAskNoMore(e.target.checked)}/> {t('wizards.movie.guide.askNoMore', { host: ask.host })}</label>
        <div className="wizards-row movie-button-group">
          <button type="button" className="action-button" data-movie-remote-send onClick={allowAsked}>{t('wizards.movie.plan.remoteSend')}</button>
          <button type="button" className="forge-ghost" data-movie-remote-cancel onClick={() => { setAsk(null); setGuide(null); }}>{t('wizards.movie.plan.cancel')}</button>
        </div>
      </div>}
      {job && (() => {
        const view = jobView(movie, job), outline = withMovieTimes(job.outline, view, job.mode), revision = job.revision;
        const list = outline.plan.segments, stale = rewrite.scenes;
        // Written and still what its scene would be written from.
        const fresh = list.map((_, n) => !!job.written[n] && !stale.has(n)), done = fresh.filter(Boolean).length;
        const editing = !writing && !revising && !revision && !!limits, gaps = editing ? outlineGaps(outline) : [];
        // What accepting a proposed outline would have written again.
        const proposed = revision && limits ? withOutline(job, revision.outline, revision.from) : undefined;
        const next = proposed && taken(proposed);
        const mark = (n: number) => !job.written[n] ? undefined : stale.has(n) ? 'again' as const : 'written' as const;
        const reasons = REWRITE_REASONS.map(why => ({ why, scenes: [...stale].filter(([, w]) => w === why).map(([n]) => n + 1).join(', ') })).filter(x => x.scenes);
        const seconds = Math.round(list.reduce((a, x) => a + x.seconds, 0) * 10) / 10;
        return <div className="wizards-step movie-outline" data-movie-outline>
          <strong>{t('wizards.movie.plan.outlineTitle', { scenes: String(list.length), seconds: String(seconds) })}</strong>
          <p className="forge-note">{t(job.approved ? 'wizards.movie.plan.outlineProgress' : 'wizards.movie.plan.outlineIntro', { done: String(done), total: String(list.length) })}</p>
          <MovieGoneMedia movie={movie} segments={list}/>
          {editing ? <MovieOutlineEditor outline={outline} movie={view} mode={job.mode} limits={limits}
            written={job.written.some(Boolean) ? list.map((_, n) => mark(n)) : undefined} failed={job.failed} onChange={editJob}/> : revision && proposed && next ? <MovieOutlineProposal outline={outline} movie={view} revision={{ ...revision, outline: withMovieTimes(revision.outline, view, job.mode) }} instruction={revision.instruction}
            written={job.written.map(Boolean)} again={[...staleIn(proposed, next, true).keys()].map(n => n + 1)} musicAgain={!!proposed.musicBasis && musicOn(movie) && proposed.musicBasis !== musicPrint(next)}
            onAccept={acceptRevision} onReject={() => setJob({ ...job, revision: undefined })}/> : <>
          <details className="movie-outline-bible" data-movie-outline-bible open={!job.approved}>
            <summary className="forge-note">{t('wizards.movie.plan.lore')}</summary>
            <p className="forge-note">{outline.plan.lore}</p>
            {outline.style && <p className="forge-note" data-movie-outline-style>{t('wizards.movie.plan.style', { style: outline.style })}</p>}
            {!!outline.cast.length && <ul className="movie-outline-cast" data-movie-outline-cast>{outline.cast.map(c => <li key={c.name} className="forge-note"><strong>{c.name}</strong>: {c.look}</li>)}</ul>}
          </details>
          <ol className="movie-outline-scenes" data-movie-outline-scenes>{list.map((x, n) => { const failed = job.failed.find(f => f.n === n);
            return <li key={n} className={`forge-note${fresh[n] ? ' is-done' : failed ? ' is-failed' : ''}`} data-movie-outline-scene={n + 1}>
              <strong>{x.title}</strong> · {t('wizards.movie.scene.seconds', { seconds: String(x.seconds) })}{n > 0 ? ` · ${x.continuous ? t('wizards.movie.transition.seamless') : x.blend ? t('wizards.movie.transition.blend', { seconds: String(x.blend) }) : t('wizards.movie.transition.cut')}` : ''} — {x.prompt}
              {job.written[n] && <span className="movie-outline-mark" data-movie-outline-mark={mark(n)} title={t(stale.has(n) ? 'wizards.movie.plan.sceneAgain' : 'wizards.movie.plan.sceneWritten')}> {stale.has(n) ? '↻' : '✓'}</span>}
              {failed && <span className="error-message" data-movie-outline-failed> {failed.error}</span>}
            </li>; })}</ol>
          </>}
          {editing && <div className="movie-outline-revise" data-movie-outline-revise>
            <label className="forge-field"><span>{t('wizards.movie.plan.revise.title')}</span>
              <textarea data-movie-revise-instruction rows={2} maxLength={INSTRUCTION_MAX} value={instruction} placeholder={t('wizards.movie.plan.revise.placeholder')} aria-describedby="movie-revise-hint" onChange={e => setInstruction(e.target.value)}/></label>
            <p className="forge-note" id="movie-revise-hint">{t('wizards.movie.plan.revise.hint')}</p>
            {reviseTooLong && <p className="forge-note" role="status" data-movie-revise-blocked>{t('wizards.movie.plan.tooLong', { max: String(outlineBudget(context)) })}</p>}
            <button type="button" className="forge-ghost" data-movie-revise-run disabled={!llmModel || planning || !instruction.trim() || reviseTooLong} title={llmModel ? undefined : t('wizards.movie.plan.noModel')} onClick={() => void reviseOutline()}>{t('wizards.movie.plan.revise.run')}</button>
          </div>}
          {revising && <div className="wizards-row"><p className="forge-note" role="status" data-movie-revising>{t('wizards.movie.plan.revise.busy')}</p>
            <button type="button" className="forge-ghost" data-movie-revise-cancel onClick={cancelRevision}>{t('wizards.movie.plan.cancel')}</button></div>}
          {[...job.warnings, ...job.musicErrors ?? []].map((w, n) => <p key={n} className="forge-note" data-movie-plan-warning>{w}</p>)}
          {writing && <p className="forge-note" role="status" data-movie-writing>{writing.kind === 'forge' ? t('wizards.movie.forge.writing', { n: String(writing.n), total: String(writing.total), title: writing.title })
            : writing.kind === 'review' ? t('wizards.movie.plan.checkingContinuity', { n: String(writing.n), total: String(writing.total) })
            : writing.kind === 'fix' ? t('wizards.movie.plan.fixingScene', { n: String(writing.n), title: writing.title })
            : t('wizards.movie.plan.writingScene', { n: String(writing.n), total: String(writing.total), title: writing.title })}</p>}
          {!writing && !revision && (!!stale.size || rewrite.music) && <div className="movie-outline-rewrite" role="status" data-movie-outline-rewrite>
            {!!stale.size && <p className="forge-note"><strong>{t('wizards.movie.plan.rewriteCount', { count: String(stale.size) })}</strong></p>}
            {reasons.map(x => <p key={x.why} className="forge-note">{t(`wizards.movie.plan.rewrite.${x.why}`, { scenes: x.scenes })}</p>)}
            {rewrite.music && <p className="forge-note">{t('wizards.movie.plan.rewrite.music')}</p>}
          </div>}
          {!!gaps.length && <p className="forge-note" role="status" data-movie-outline-gaps>{t('wizards.movie.plan.outlineGaps', { scenes: gaps.join(', ') })}</p>}
          <div className="wizards-row movie-button-group">
            {!writing && !revising && !revision && <button type="button" className="action-button" data-movie-outline-write disabled={!llmModel || planning || !!gaps.length} onClick={() => void writeScenes()}>{t(job.written.some(Boolean) ? 'wizards.movie.plan.continueWriting' : 'wizards.movie.plan.writeScenes', { count: String(list.length - done) })}</button>}
            {writing && <button type="button" className="forge-ghost" data-movie-outline-stop title={stopping ? t('wizards.movie.plan.stopNowHint') : undefined}
              onClick={() => { if (stopping) cancelPlanner(); stopWriting.current = true; setStopping(true); stopForge(); }}>{t(stopping ? 'wizards.movie.plan.stopNow' : 'wizards.movie.plan.stopWriting')}</button>}
            {!writing && !revising && !revision && <button type="button" className="forge-ghost" data-movie-outline-discard onClick={() => setJob(null)}>{t('wizards.movie.plan.discard')}</button>}
          </div>
        </div>;
      })()}
      {check && !check.plan && <div className="wizards-step" data-movie-plan-invalid>
        <p className="error-message" role="alert">{t('wizards.movie.plan.invalid')}</p>
        <ul>{check.errors.slice(0, 12).map((e, n) => <li key={n} className="forge-note">{e}</li>)}</ul>
      </div>}
      {check?.plan && diff && <div className="wizards-step" data-movie-plan-diff>
        <strong>{t('wizards.movie.plan.diffTitle', { segments: String(check.plan.segments.length) })}</strong>
        <p className="forge-note">{t('wizards.movie.plan.diffLine', { added: String(diff.added), changed: String(diff.changed.length), unchanged: String(diff.unchanged.length), locked: String(diff.lockedKept.length), removed: String(diff.removed.length) })}</p>
        <p className="forge-note">{t('wizards.movie.plan.diffStory', { state: t(`wizards.movie.plan.state.${diff.story}`) })}</p>
        {segments.some(g => g.state === 'done') && <label className="forge-note"><input type="checkbox" data-movie-plan-rewrite checked={rewriteMade} onChange={e => setRewriteMade(e.target.checked)}/> {t('wizards.movie.plan.rewriteMade')}</label>}
        {!!diff.staleAfter.length && <p className="forge-note" data-movie-plan-stale>{t('wizards.movie.plan.stale', { count: String(diff.staleAfter.length) })}</p>}
        <MovieGoneMedia movie={movie} segments={check.plan.segments}/>
        <MoviePlanPreview movie={movie} plan={check.plan} options={{ rewriteMade, ...checkOpts }}/>
        {continuity && (continuity.length ? <details className="forge-note" data-movie-plan-continuity>
          <summary>{t('wizards.movie.plan.continuityFixed', { fixed: String(continuity.filter(x => x.fixed).length), open: String(continuity.filter(x => !x.fixed).length) })}</summary>
          <ul>{continuity.map(x => <li key={x.scene}>{t(x.fixed ? 'wizards.movie.plan.continuityRewritten' : 'wizards.movie.plan.continuityOpen', { n: String(x.scene), problem: x.problem })}</li>)}</ul>
        </details> : <p className="forge-note" data-movie-plan-continuity>{t('wizards.movie.plan.continuityClean')}</p>)}
        {check.warnings.map((w, n) => <p key={n} className="forge-note" data-movie-plan-warning>{w}</p>)}
        <div className="wizards-row movie-button-group">
          <button type="button" className="action-button" data-movie-plan-apply disabled={!!checkOpts.order && (busy || autoRun)} title={checkOpts.order && (busy || autoRun) ? t('wizards.movie.scene.moveBusy') : undefined} onClick={applyCheck}>{t('wizards.movie.plan.apply')}</button>
          <button type="button" className="forge-ghost" data-movie-plan-discard onClick={() => setCheck(null)}>{t('wizards.movie.plan.discard')}</button>
        </div>
      </div>}
        </div>
        {timelineIn === 'plan' && timeline}
        {canRevise && !!count && <div className="movie-revise-used" data-movie-revise-used>
          <label className="forge-field"><span>{t('wizards.movie.guide.tell')}</span>
            <input type="text" data-movie-revise-text maxLength={INSTRUCTION_MAX} value={instruction} placeholder={t('wizards.movie.plan.revise.placeholder')} onChange={e => setInstruction(e.target.value)} onKeyDown={e => { if (e.key === 'Enter') reviseUsed(); }}/></label>
          <button type="button" className="forge-ghost" data-movie-revise-go disabled={!instruction.trim()} onClick={reviseUsed}>{t('wizards.movie.guide.tellGo')}</button>
        </div>}
      {story && <details className="movie-lore" data-movie-story-stage>
        <summary className="forge-note">{t('wizards.movie.plan.lore')}</summary>
        <textarea aria-label={t('wizards.movie.plan.lore')} data-movie-lore rows={4} maxLength={20000} disabled={!!story.locked} value={story.text} onChange={e => change(m => editItem(m, story.id, e.target.value))}/>
      </details>}
        <details className="movie-more" data-movie-by-hand>
          <summary>{t('wizards.movie.guide.byHand')}</summary>
          <p className="forge-note">{t('wizards.movie.plan.intro')}</p>
          {limits && <p className="forge-note" data-movie-limits>{t('wizards.movie.plan.limits', { min: String(limits.min), max: String(limits.max), step: String(limits.step ?? 0.1) })}{limits.unverified ? ` ${t('wizards.movie.plan.unverified')}` : ''}</p>}
      <div className="wizards-row movie-button-group">
        <button type="button" className="action-button" data-movie-plan-run disabled={songMode(movie) || !!planBlocked || planning || revising || !!writing} title={songMode(movie) ? t('wizards.movie.song.planFixed') : planBlocked || undefined} onClick={() => void begin('suggest')}>{t(planning && planMode === 'suggest' ? 'wizards.movie.plan.busy' : 'wizards.movie.plan.run')}</button>
        <button type="button" className="forge-ghost" data-movie-plan-write disabled={!!planBlocked || planning || revising || !!writing || !segments.length} title={planBlocked || (!segments.length ? t('wizards.movie.plan.writeNeedsScenes') : undefined)} onClick={() => void begin('write')}>{t(planning && planMode === 'write' ? 'wizards.movie.plan.busy' : 'wizards.movie.plan.write')}</button>
        {planBlocked && <span className="forge-note" data-movie-plan-blocked>{planBlocked}</span>}
        {!planBlocked && songMode(movie) && <span className="forge-note" data-movie-plan-song>{t('wizards.movie.song.planFixed')}</span>}
      </div>
      <div className="wizards-row">
        {planning && <button type="button" className="forge-ghost" data-movie-plan-cancel onClick={cancelPlanner}>{t('wizards.movie.plan.cancel')}</button>}
        <label className="forge-note movie-check" title={t('wizards.movie.plan.rePlaceMineHint')}><input type="checkbox" data-movie-plan-replace-media checked={rePlaceMine} disabled={planning || !!writing || !movie.media?.length} onChange={e => setRePlaceMine(e.target.checked)}/> {t('wizards.movie.plan.rePlaceMine')}</label>
      </div>
        </details>
      </MovieStep>
      <MovieStep {...stepProps('scenes')}>
      {forging && <div className="wizards-row"><p className="forge-note" role="status" data-movie-forging>{t('wizards.movie.forge.writing', { n: String(segments.findIndex(i => i.id === forging) + 1), total: String(segments.length), title: sceneName(forging) })}</p>
        {!autoRun && <button type="button" className="forge-ghost" data-movie-forging-stop onClick={stopForge}>{t('wizards.movie.plan.cancel')}</button>}</div>}
      {autoRun && !forging && <p className="forge-note" role="status" data-movie-run-step>{t(`wizards.movie.run.step.${step.kind}`, { name: step.kind === 'scene' ? (movie.items.find(i => i.id === step.id)?.title || t('wizards.movie.scene.untitled', { n: String(segments.findIndex(i => i.id === step.id) + 1) })) : '' })}</p>}
      {joining && <p className="forge-note" data-movie-run-joining>{joining}</p>}
      {cutOff && <p className="forge-note" role="status" data-movie-cut-off>{t('wizards.movie.cutOff', { names: cutOff.ids.map(id => id === 'music' ? t('wizards.movie.music.title') : poolScenes.find(x => x.id === id)?.name ?? id).join(', ') })}</p>}
        {!count && <p className="forge-note">{t('wizards.movie.guide.scenesEmpty')}</p>}
        {timelineIn === 'scenes' && timeline}
      </MovieStep>
      <MovieStep {...stepProps('film')}>
      {finalClip && <div className="movie-result" data-movie-result>
        <strong>{t(finalClip === filmClip ? 'wizards.movie.result.film' : 'wizards.movie.result.scored')}</strong>
        {shown === 'film' && panel?.kind !== 'film' && panel?.kind !== 'music' && <MoviePlayer path={finalClip} media="video" toSrc={convertFileSrc} data-movie-result-video/>}
        <div className="wizards-row movie-button-group">
          <button type="button" className="forge-ghost" data-movie-result-open onClick={() => setPanel({ kind: 'film' })}>{t('wizards.movie.result.open')}</button>
        </div>
      </div>}
        {!finalClip && <p className="forge-note">{t('wizards.movie.guide.filmEmpty')}</p>}
        {timelineIn === 'film' && timeline}
      </MovieStep>
    </div>
      {note && <p className="forge-note" role="status" data-movie-note>{note}</p>}
      {error && <p className="error-message" role="alert" data-movie-error>{error}</p>}
    {panelScene && (() => { const g = panelScene, n = segments.indexOf(g); return <MoviePanel kind="scene" title={g.title.trim() || t('wizards.movie.scene.untitled', { n: String(n + 1) })} onClose={() => setPanel(null)}>
      <div className="wizards-step movie-scene-editor" key={g.id} data-movie-segment={g.id}>
          <MovieFileName key={g.id} scene value={g.fileStem} placeholder={movieFileStem(movie, { ...g, fileStem: undefined })}
            onChange={fileStem => change(m => ({ ...m, items: m.items.map(s => s.id === g.id ? { ...s, fileStem } : s) }))}/>
          {/* First: a click on a made scene shows its clip without scrolling. */}
          {g.state === 'done' && (() => { const out = g.revisions.find(r => r.n === g.revision)?.result?.outputId; return out && /\.(mp4|webm|mkv|mov)$/i.test(out) ? <MoviePlayer path={out} media="video" toSrc={convertFileSrc} data-movie-shot-video/> : null; })()}
          <div className="wizards-row">
            {songMode(movie) && limits ? <label className="forge-note" title={t('wizards.movie.song.lengthHint')}>{t('wizards.movie.plan.segSeconds')} <input type="number" key={g.seconds} data-movie-seg-seconds min={limits.min} max={limits.max} step="any" defaultValue={Math.round((g.seconds ?? 0) * 1000) / 1000} disabled={!!g.locked}
              onKeyDown={e => { if (e.key === 'Enter') e.currentTarget.blur(); }}
              onBlur={e => { const box = e.currentTarget, v = Number(box.value), now = Math.round((g.seconds ?? 0) * 1000) / 1000; if (box.value !== '' && v > 0 && v !== now) { const next = setSongSceneSeconds(movieRef.current, g.id, v, limits); if (next.items.find(i => i.id === g.id)?.seconds !== g.seconds) { change(() => next); return; } } box.value = String(now); }}/></label>
            : <label className="forge-note">{t('wizards.movie.plan.segSeconds')} <input type="number" data-movie-seg-seconds min={limits?.min ?? 1} max={limits?.max ?? 15} step={limits?.step ?? 0.5} value={Math.round((g.seconds ?? 0) * 1000) / 1000} disabled={!!g.locked}
              onFocus={() => { lengthFrom.current = movieRef.current; }} onBlur={() => { lengthFrom.current = null; }}
              onChange={e => { const v = Number(e.target.value); if (Number.isFinite(v) && v > 0) change(m => setSceneSeconds(m, g.id, v, lengthFrom.current ?? m)); }}/></label>}
          </div>
          {songMode(movie) && (() => { const span = songSpan(movie, g.id), words = sungIn(movie, g.id); return <div data-movie-scene-song>
            <p className="forge-note">{t(words ? 'wizards.movie.song.sceneWords' : words === '' ? 'wizards.movie.song.sceneQuiet' : 'wizards.movie.song.sceneUnknown', { from: (span?.from ?? 0).toFixed(1), to: (span?.to ?? 0).toFixed(1), words: words ?? '' })}</p>
            <label className="forge-note movie-check"><input type="checkbox" data-movie-scene-sings checked={singsIn(movie, g)} disabled={!!g.locked || words === ''} onChange={e => change(m => reviseItem(m, g.id, { sings: e.target.checked ? undefined : false }))}/> {t('wizards.movie.song.sings')}</label>
          </div>; })()}
          <textarea aria-label={t('wizards.movie.plan.segPrompt')} data-movie-seg-prompt rows={3} maxLength={promptLimit().maxChars} disabled={!!g.locked} value={g.text} placeholder={t('wizards.movie.scene.promptPlaceholder')} onChange={e => change(m => editItem(m, g.id, e.target.value))}/>
          {!familyOf(g) && <MovieDialogueEditor key={g.id} movie={movie} scene={g} onChange={change}/>}
          {g.forged && <p className="forge-note" data-movie-scene-forged>{t('wizards.movie.forge.forged', { model: familyData(familyOf(g) ?? PLAN_FAMILY)?.name ?? '' })}</p>}
          <div className="wizards-row movie-button-group">
            <button type="button" className="action-button" data-movie-scene-forge disabled={!!g.locked || !!rewriting || !!forgeBlocked || !g.text.trim()} title={forgeBlocked || t(familyOf(g) ? 'wizards.movie.forge.oneHintLtx' : 'wizards.movie.forge.oneHint')} onClick={() => void forgeOne(g.id)}>{t(rewriting === g.id ? 'wizards.movie.plan.busy' : 'wizards.movie.forge.one')}</button>
            <button type="button" className="forge-ghost" data-movie-scene-rewrite disabled={!!g.locked || !!rewriting || !llmModel || !native || !root} title={!llmModel ? t('wizards.movie.plan.noModel') : t('wizards.movie.scene.rewriteHint')} onClick={() => void rewriteScene(g.id)}>{t(rewriting === g.id ? 'wizards.movie.plan.busy' : 'wizards.movie.scene.rewrite')}</button>
          </div>
          {sceneProposal?.id === g.id && <div className="wizards-step" data-movie-scene-proposal>
            <strong>{t(sceneProposal.forged ? 'wizards.movie.forge.proposal' : 'wizards.movie.scene.proposal')}</strong>
            <p className="forge-note">{sceneProposal.scene.prompt}</p>
            {sceneProposal.scene.entry && <p className="forge-note">{t('wizards.movie.plan.entry')} {sceneProposal.scene.entry}</p>}
            {sceneProposal.scene.dialogue.map((d, k) => <p key={k} className="forge-note">{t('wizards.movie.plan.line', { name: d.speaker, line: d.line })}</p>)}
            {sceneProposal.scene.exit && <p className="forge-note">{t('wizards.movie.plan.exit')} {sceneProposal.scene.exit}</p>}
            <div className="wizards-row movie-button-group">
              <button type="button" className="action-button" data-movie-scene-proposal-apply disabled={!!g.locked} onClick={() => { const w = sceneProposal.scene, forged = !!sceneProposal.forged; change(m => reviseItem(m, g.id, forged ? forgedPatch(m, g.id, w.prompt) : { text: w.prompt, entry: w.entry ?? '', exit: w.exit ?? '', dialogue: w.dialogue, forged: undefined, draft: undefined, forgedFrom: undefined })); setSceneProposal(null); }}>{t('wizards.movie.plan.apply')}</button>
              <button type="button" className="forge-ghost" data-movie-scene-proposal-discard onClick={() => setSceneProposal(null)}>{t('wizards.movie.plan.discard')}</button>
            </div>
          </div>}
          <div className="wizards-row" data-movie-scene-inputs={g.id}>
            <SceneInputMarks inputs={g.inputs} toSrc={convertFileSrc}/>
            <button type="button" className="forge-ghost" data-movie-scene-inputs-open disabled={!!g.locked} onClick={() => setInputsOpen(g.id)}>{t('wizards.movie.scene.inputs')}</button>
          </div>
          {!familyOf(g) && !continued(g.id) && <div className="wizards-row" data-movie-scene-dials={g.id}>
            <span className="forge-note" data-movie-scene-dials-now>{dialSummary(sceneDials(movie, g)) || t('wizards.movie.dials.none')}{!g.dials && !!movie.render?.dials?.length ? ` · ${t('wizards.movie.dials.fromMovie')}` : ''}</span>
            <button type="button" className="forge-ghost" data-movie-scene-dials-open aria-haspopup="dialog" disabled={!!g.locked} onClick={() => setDialsOpen(g.id)}>{t('wizards.movie.dials.open')}</button>
            {g.dials && <button type="button" className="forge-ghost" data-movie-scene-dials-reset disabled={!!g.locked} onClick={() => change(m => setSceneDials(m, g.id, undefined))}>{t('wizards.movie.dials.useMovie')}</button>}
          </div>}
          <details data-movie-shot-settings={g.id}>
            <summary className="forge-note">{t('wizards.movie.shot.settings', { count: String(g.loras?.length ?? 0) })}</summary>
            {continued(g.id) ? <p className="forge-note" data-movie-shot-inherits>{t('wizards.movie.shot.inherits')}</p> : <>
              <label className="forge-field"><span>{t('wizards.movie.shot.ownModel')}</span>
                <select data-movie-shot-own-model value={g.model ?? ''} disabled={!!g.locked} onChange={e => { const x = ltxModels.find(y => y.name === e.target.value); if (!(e.target.value ? isSceneFamily(x?.family) : movie.render?.family) !== !familyOf(g) && (g.inputs?.refs?.length || g.inputs?.source) && !window.confirm(t('wizards.movie.shot.ltxDropInputs'))) return; change(m => setShotModel(m, g.id, e.target.value || null, x && isSceneFamily(x.family) ? x.family : undefined)); }}>
                  <option value="">{t('wizards.movie.shot.defaultModel', { name: videoModel?.name ?? '—' })}</option>
                  {g.model && ![...h3Models, ...ltxModels].some(x => x.name === g.model) && <option value={g.model}>{g.model}</option>}
                  {h3Models.map(x => <option key={x.path} value={x.name}>{x.name}</option>)}
                  {SCENE_FAMILIES.map(f => { const list = ltxModels.filter(x => x.family === f); return !!list.length && <optgroup key={f} label={familyData(f)?.name ?? f}>{list.map(x => <option key={x.path} value={x.name}>{x.name}</option>)}</optgroup>; })}
                </select></label>
              {familyOf(g) && <p className="forge-note" data-movie-shot-ltx>{t('wizards.movie.shot.ltxNote')}</p>}
              {(() => { const eff = startFor(g); return <div className="wizards-row" data-movie-shot-sampling={g.id}>
                <label className="forge-note">{t('studio.run.steps')} <input type="number" data-movie-shot-steps min={SAMPLING_LIMITS.steps[0]} max={SAMPLING_LIMITS.steps[1]} step={1} value={g.sampling?.steps ?? ''} placeholder={String(eff?.steps ?? '')} disabled={!!g.locked}
                  onChange={e => { const v = Number(e.target.value); change(m => setShotSampling(m, g.id, { ...g.sampling, steps: e.target.value === '' || !Number.isFinite(v) ? undefined : v })); }}/></label>
                <label className="forge-note">{t('studio.run.cfg')} <input type="number" data-movie-shot-cfg min={SAMPLING_LIMITS.cfg[0]} max={SAMPLING_LIMITS.cfg[1]} step={0.1} value={g.sampling?.cfg ?? ''} placeholder={String(eff?.cfg ?? '')} disabled={!!g.locked}
                  onChange={e => { const v = Number(e.target.value); change(m => setShotSampling(m, g.id, { ...g.sampling, cfg: e.target.value === '' || !Number.isFinite(v) ? undefined : v })); }}/></label>
                <span className="forge-note" data-movie-shot-sampling-note>{t('wizards.movie.shot.samplingNote', { steps: String(eff?.steps ?? '—'), cfg: String(eff?.cfg ?? '—') })}</span>
              </div>; })()}
              <strong className="movie-subtitle">{t('wizards.movie.loras.title')}</strong>
              <MovieLoras value={g.loras ?? []} installed={lorasFor(g)} disabled={!!g.locked} none={t('wizards.movie.shot.noLora')} onChange={list => change(m => setShotLoras(m, g.id, list))}/>
              {!!movieLorasFor(movie, g).length && <p className="forge-note" data-movie-lora-from-movie>{t('wizards.movie.loras.fromMovie', { names: movieLorasFor(movie, g).map(l => `${fileName(l.name)} (${l.strength})`).join(', ') })}</p>}
            </>}
          </details>
          <div className="wizards-row movie-button-group" data-movie-shot={g.id}>
            <span className="forge-note" data-movie-shot-state>{t(`wizards.movie.shot.state.${sceneState(g, isSceneRunning(g.id))}`)}</span>
            <button type="button" className="forge-ghost" data-movie-shot-prepare disabled={!native || !onPrepare || !videoModel || making || !!forging || !!busyReason || continued(g.id)} title={busyReason || shotBlock(g, n)} onClick={() => void makeNow(g.id, false)}>{t(chainLen(g.id) > 1 ? 'wizards.movie.shot.prepareChain' : 'wizards.movie.shot.prepare')}</button>
            <button type="button" className="action-button" data-movie-shot-make disabled={!native || !onPrepare || !videoModel || making || !!forging || !!busyReason || (continued(g.id) && !fromHere(g.id))} title={busyReason || (fromHere(g.id) ? t('wizards.movie.shot.makeFromHint') : shotBlock(g, n) ?? (g.state === 'done' ? t('wizards.movie.shot.againHint') : undefined))} onClick={() => void makeNow(g.id, true)}>{fromHere(g.id) ? t('wizards.movie.shot.makeFrom', { count: String(fromHere(g.id)) }) : chainLen(g.id) > 1 ? t(g.state === 'done' ? 'wizards.movie.shot.chainAgain' : 'wizards.movie.shot.makeChain', { count: String(chainLen(g.id)) }) : t(g.state === 'done' ? 'wizards.movie.shot.again' : 'wizards.movie.shot.make')}</button>
          </div>
          {!!fromHere(g.id) && <p className="forge-note" data-movie-shot-from-note>{t('wizards.movie.shot.makeFromHint')}</p>}
          {g.state === 'done' && !continued(g.id) && <p className="forge-note" data-movie-shot-again-note>{t('wizards.movie.shot.againHint')}</p>}
          {currentShotState?.id === g.id && currentShotState.error && <p className="error-message" role="alert" data-movie-shot-error>{currentShotState.error}</p>}
          <p className="forge-note" data-movie-seg-actual>{t('wizards.movie.plan.actual', { seconds: (Math.round(actualSeconds(movie, g, !!g.continuous) * 100) / 100).toString() })}</p>
          {room(g) && <p className="forge-note" data-movie-seg-room>{t('wizards.movie.plan.room', { spoken: String(room(g)!.spoken), fits: String(room(g)!.fits) })}</p>}
          {(g.dialogue ?? []).map((d, k) => <p key={k} className="forge-note" data-movie-seg-line>{t('wizards.movie.plan.line', { name: d.speaker, line: d.line })}</p>)}
      </div>
    </MoviePanel>; })()}
    {everywhereNote && <p className="error-message" role="alert" data-movie-everywhere-note>{t('wizards.movie.everywhereSkipped', { count: String(everywhereNote.scenes) })}</p>}
    {panelMedia && <MoviePanel kind="media" title={panelMedia.path.split(/[\\/]/).pop() ?? panelMedia.path} onClose={() => setPanel(null)}>
      <MovieMediaIdentity movie={movie} path={panelMedia.path} onChange={change}/>
      <MovieMediaSettings family={allLtx ? 'ltx-2' : 'minimax-h3'} item={panelMedia} scenes={poolScenes} used={scenesUsing(movie, panelMedia.path)} current={roleOf(movie, panelMedia.path)} refused={refused} toSrc={convertFileSrc}
        onEverywhere={roleOf(movie, panelMedia.path) === 'reference' ? (on => { const { movie: next, skipped } = setEverywhere(movieRef.current, panelMedia.path, on); movieRef.current = next; setMovie(next); setDirty(true); setEverywhereNote(!on || !skipped.length ? undefined : { path: panelMedia.path, scenes: new Set(skipped.map(x => x.scene)).size }); }) : null}
        onDescribe={native && root && llmModel ? () => void describeAll(panelMedia.path) : null} describing={describing}
        endpoint={endpoint} root={root} roots={mediaRoots}
        onNote={note => change(m => setMediaNote(m, panelMedia.path, note))} onAssign={(scenes, role, label, director) => assign(panelMedia.path, scenes, role, label, director)}/>
    </MoviePanel>}
    {panel?.kind === 'music' && final && <MoviePanel kind="music" title={t('wizards.movie.music.title')} onClose={() => setPanel(null)}>
      <div className="wizards-step" data-movie-music>
      <span className="forge-note">{t('wizards.movie.music.title')}</span>
      <p className="forge-note">{t('wizards.movie.music.intro')}</p>
      <p className="forge-note" data-movie-music-summary>{musicStyleShown.trim() ? t('wizards.movie.music.summary', { style: musicStyleShown.trim(), kind: t(music?.lyrics?.trim() ? 'wizards.movie.music.withLyrics' : 'wizards.movie.music.instrumental') }) : t('wizards.movie.music.needPrompt')}</p>
      {musicModels.length > 1 && <label className="forge-field"><span>{t('wizards.movie.music.model')}</span>
        <select data-movie-music-model value={musicModel?.path ?? ''} onChange={e => setMusicPath(e.target.value)}>{musicModels.map(x => <option key={x.path} value={x.path}>{x.name}</option>)}</select></label>}
      {isRestrictedMusicFamily(musicModel?.family) && <p className="forge-note" data-movie-music-licence>{t('wizards.movie.music.licence')}</p>}
      {musicModel && (musicLoraFamily || musicLoras.length > 0) && <details data-movie-music-loras>
        <summary className="forge-note">{t('wizards.movie.music.loras')} ({musicLoras.length})</summary>
        {musicLoras.map(l => <div className="wizards-row" key={l.name} data-movie-music-lora={l.name}>
          <select aria-label={t('wizards.movie.shot.loraName')} data-movie-music-lora-name value={l.name}
            onChange={e => change(m => setMusicLoras(m, musicLoras.map(x => x.name === l.name ? { ...x, name: e.target.value } : x)))}>
            <option value={l.name}>{l.name}{musicLoraModels.some(x => x.name === l.name) ? '' : ` — ${t('wizards.movie.shot.loraGone')}`}</option>
            {musicLoraModels.filter(x => x.name !== l.name && !musicLoras.some(y => y.name === x.name)).map(x => <option key={x.path} value={x.name}>{x.name}</option>)}
          </select>
          <input type="number" aria-label={t('wizards.movie.shot.loraStrength', { name: l.name })} data-movie-music-lora-strength min={LORA_STRENGTH[0]} max={LORA_STRENGTH[1]} step={0.05} value={l.strength}
            onChange={e => { const v = Number(e.target.value); if (Number.isFinite(v)) change(m => setMusicLoras(m, musicLoras.map(x => x.name === l.name ? { ...x, strength: v } : x))); }}/>
          <button type="button" className="forge-ghost" data-movie-music-lora-remove aria-label={t('wizards.movie.shot.loraRemove', { name: l.name })} onClick={() => change(m => setMusicLoras(m, musicLoras.filter(x => x.name !== l.name)))}>{t('wizards.movie.castRemove')}</button>
        </div>)}
        {(() => { const free = musicLoraModels.find(x => !musicLoras.some(l => l.name === x.name)); return <button type="button" className="forge-ghost" data-movie-music-lora-add disabled={!free || musicLoras.length >= 8} title={musicLoraModels.length ? undefined : t('wizards.movie.music.noLora')}
          onClick={() => free && change(m => setMusicLoras(m, [...musicLoras, { name: free.name, strength: 1 }]))}>{t('wizards.movie.shot.loraAdd')}</button>; })()}
        {!musicLoraModels.length && <p className="forge-note" data-movie-music-nolora>{t('wizards.movie.music.noLora')}</p>}
      </details>}
      <div className="wizards-row movie-button-group">
        <button type="button" className="forge-ghost" data-movie-music-prepare disabled={!native || !onPrepare || !musicModel || making || !!forging || !!busyReason} title={busyReason || undefined} onClick={() => makeMusic(false)}>{t('wizards.movie.music.prepare')}</button>
        <button type="button" className="action-button" data-movie-music-generate disabled={!native || !onPrepare || !musicModel || making || !!forging || !!busyReason} title={busyReason || (musicModel ? undefined : t('wizards.movie.music.noModel'))} onClick={() => makeMusic(true)}>{t(generating ? 'wizards.movie.music.generating' : 'wizards.movie.music.generate', { seconds: String(musicSecs) })}</button>
        {!musicModel && <span className="forge-note" data-movie-music-nomodel>{t('wizards.movie.music.noModel')}</span>}
      </div>
      {currentShotState?.id === 'music' && currentShotState.error && <p className="error-message" role="alert" data-movie-music-error>{currentShotState.error}</p>}
      <div className="wizards-row movie-button-group">
        <button type="button" className="forge-ghost" data-movie-music-pick disabled={!native} onClick={() => void chooseMusic()}>{t(music?.file ? 'wizards.movie.music.change' : 'wizards.movie.music.pick')}</button>
        {music?.file && <span className="forge-note wizards-name" title={music.file} data-movie-music-file>{fileName(music.file)}</span>}
        {music?.file && <button type="button" className="forge-ghost" data-movie-music-clear onClick={() => change(m => setMusicFile(m, null))}>{t('wizards.movie.music.clear')}</button>}
      </div>
      {score?.mix?.mode === 'mix' && <div className="wizards-fields">
        {([['levelDb', 'level'], ['duckDb', 'duck'], ['fadeSeconds', 'fade']] as const).map(([key, label]) => <label className="forge-field" key={key}><span>{t(`wizards.movie.music.${label}`)}</span>
          <input type="number" data-movie-mix={key} min={MIX_LIMITS[key][0]} max={MIX_LIMITS[key][1]} step={key === 'fadeSeconds' ? 0.5 : 1} value={score.mix![key]}
            onChange={e => { const v = Number(e.target.value); if (Number.isFinite(v)) change(m => setMix(m, { [key]: v })); }}/></label>)}
      </div>}
      {score?.mix && <label className="forge-field"><span>{t('wizards.movie.music.mode')}</span>
        <select data-movie-mix-mode value={score.mix.mode} onChange={e => change(m => setMix(m, { mode: e.target.value as MixMode }))}>
          <option value="mix">{t('wizards.movie.music.modeMix')}</option><option value="h3-reference">{t('wizards.movie.music.modeH3')}</option><option value="song">{t('wizards.movie.music.modeSong')}</option>
        </select></label>}
      {score?.mix && <p className="forge-note" data-movie-music-hint>{t(score.mix.mode === 'song' ? 'wizards.movie.music.hintSong' : score.mix.mode === 'mix' ? 'wizards.movie.music.hint' : 'wizards.movie.music.hintH3')}</p>}
      <div className="wizards-row movie-button-group">
        <button type="button" className="action-button" data-movie-music-run disabled={!!mixBlocked || mixing} title={mixBlocked || undefined} onClick={() => void mixIt()}>{t(mixing ? 'wizards.movie.music.mixing' : score?.state === 'done' ? 'wizards.movie.music.again' : 'wizards.movie.music.run')}</button>
        {mixBlocked && <span className="forge-note" data-movie-music-blocked>{mixBlocked}</span>}
      </div>
      {score && (score.state === 'stale' || (score.state === 'planned' && score.revisions.some(r => r.result))) && <p className="forge-note" data-movie-music-stale>{t('wizards.movie.music.stale')}</p>}
      {scoredClip && /\.(mp4|webm|mkv|mov)$/i.test(scoredClip) && <MoviePlayer path={scoredClip} media="video" toSrc={convertFileSrc} data-movie-scored-video/>}

      </div>
    </MoviePanel>}
    {panel?.kind === 'film' && (final || !!joining) && <MoviePanel kind="film" title={t('wizards.movie.film.title')} onClose={() => setPanel(null)}>
      <div className="wizards-step" data-movie-film>
      <span className="forge-note">{t('wizards.movie.film.title')}</span>
      <p className="forge-note">{t('wizards.movie.film.intro')}</p>
      {!filmPlan.ok && filmPlan.missing.length > 0 && <ul data-movie-film-missing>{filmPlan.missing.map(x => <li key={x.id} className="forge-note">{t('wizards.movie.film.missing', { title: x.title, why: why(x.why) })}</li>)}</ul>}
      {final?.state === 'stale' && <p className="forge-note" data-movie-film-stale>{t('wizards.movie.film.stale')}</p>}
      <div className="wizards-row movie-button-group">
        <button type="button" className="action-button" data-movie-film-run disabled={!!joinBlocked || !!joining} title={joinBlocked || undefined} onClick={() => void join()}>{t(final?.state === 'done' ? 'wizards.movie.film.again' : 'wizards.movie.film.run')}</button>
        {joining && <button type="button" className="forge-ghost" data-movie-film-stop onClick={stopJoin}>{t('wizards.run.stop')}</button>}
        {joining && <span className="forge-note" role="status" data-movie-film-progress>{joining}</span>}
        {joinBlocked && !joining && <span className="forge-note" data-movie-film-blocked>{joinBlocked}</span>}
      </div>
      {mismatch && <p className="forge-note" role="alert" data-movie-film-mismatch>{t('wizards.movie.film.mismatch', { got: String(mismatch.got), want: String(mismatch.want) })}</p>}
      {filmClip && /\.(mp4|webm|mkv|mov)$/i.test(filmClip) && <MoviePlayer path={filmClip} media="video" toSrc={convertFileSrc} data-movie-film-video/>}
      {finalClip && finalClip !== filmClip && <><p className="forge-note">{t('wizards.movie.result.scored')}</p><MoviePlayer path={finalClip} media="video" toSrc={convertFileSrc} data-movie-film-scored-video/></>}

      </div>
    </MoviePanel>}
      {inputsOpen && (() => { const g = segments.find(i => i.id === inputsOpen); return g ? <SceneInputs family={familyOf(g) ? 'ltx-2' : 'minimax-h3'} title={g.title || t('wizards.movie.scene.untitled', { n: String(segments.indexOf(g) + 1) })} inputs={g.inputs} seconds={g.seconds ?? 5} roots={mediaRoots} endpoint={endpoint} root={root} toSrc={convertFileSrc}
        onChange={inputs => change(m => setSceneInputs(m, g.id, inputs))} onInsert={tag => change(m => editItem(m, g.id, `${m.items.find(i => i.id === g.id)?.text.trimEnd() ?? ''} ${tag}`.trim()))} library={refmodLibrary} refmodCreate={refmodBackend} onClose={() => setInputsOpen('')}/> : null; })()}
      {dialsOpen && (() => {
        const shared = { endpoint, installed: (models ?? []).filter(x => x.category === 'loras').map(x => x.name), modelsDir: folders.models, onClose: () => setDialsOpen('') };
        if (dialsOpen === 'movie') return <SceneDials {...shared} title={t('wizards.movie.dials.movieTitle')} value={movie.render?.dials ?? []} steps={movieSampling?.steps ?? 30} onChange={rows => change(m => setMovieDials(m, rows))}/>;
        const g = segments.find(i => i.id === dialsOpen);
        if (!g) return null;
        const found = chainOf(movie, g.id), plan = found && found.chain.ids.length > 1 ? chainPlan(movie, found.chain, 'dials').plan : null;
        return <SceneDials {...shared} key={g.id} title={`${t('studio.run.dock.dials')} · ${sceneName(g.id)}`} value={sceneDials(movie, g)} steps={startFor(g)?.steps ?? 30} timeline={dialTimeline(firstTakeFrames(g.seconds ?? 5), plan, true)} onChange={rows => change(m => setSceneDials(m, g.id, rows))}/>;
      })()}
    <details className="movie-saved" data-movie-saved open={asked}>
      <summary>{t('wizards.movie.open')}</summary>
      {saved && !saved.movies.length && <p className="forge-note" data-movie-none>{t('wizards.movie.none')}</p>}
      {saved?.movies.map(s => <div className="wizards-row" key={s.id} data-movie-saved-item={s.id}>
        <button type="button" className="forge-ghost" data-movie-open={s.id} disabled={busy} onClick={() => void open(s.id)}>{s.title || s.id}</button>
        {s.id !== movie.id && <button type="button" className="movie-x" data-movie-remove={s.id} aria-label={t('wizards.movie.removeNamed', { name: s.title || s.id })} title={t('wizards.movie.removeNamed', { name: s.title || s.id })}
          onClick={() => { if (window.confirm(t('wizards.movie.removeConfirm', { name: s.title || s.id }))) void removeMovie(s.id).then(refresh, e => setError(e instanceof Error ? e.message : String(e))); }}>✕</button>}
        <span className="forge-note">{t('wizards.movie.savedInfo', { items: String(s.items), seconds: String(s.targetSeconds) })}</span>
      </div>)}
      {!!saved?.damaged && <p className="forge-note" data-movie-damaged>{t('wizards.movie.damaged', { count: String(saved.damaged) })}</p>}
    </details>
    {!asked && <MovieBar main={main}>
      {main.id === 'plan' && <label className="forge-note movie-check"><input type="checkbox" data-movie-plan-first checked={planFirst} onChange={e => setPlanFirst(e.target.checked)}/> {t('wizards.movie.guide.planFirst')}</label>}
    </MovieBar>}
  </div>;
}
