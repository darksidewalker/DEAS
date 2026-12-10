import {useEffect,useState} from 'react';
import './models.css';
import {invoke,isTauri} from '@tauri-apps/api/core';
import {useI18n} from '../../i18n/I18nProvider';
import {oneOf,usePref} from '../../lib/preferences';
import {readDownloadCatalog,type DownloadCatalog,type CatalogEntry,type DownloadStatus} from '../../lib/downloads';
import type {LocalModel} from '../../lib/models';
import {ModelAdvice} from '../../components/ModelAdvice';
import {ModelPreview} from '../../components/models/ModelPreview';
import {checkModel} from '../../lib/modelCheck';
import {ModelCompanionAdvice} from '../downloads/ModelCompanionAdvice';
import type {ModelCompanionSuggestion} from '../../lib/modelCompanionAdvice';
import {assignCompanion,isAssignableSlot,slotCategories} from '../../lib/modelAssignments';
import {MODEL_GUIDES,baseGuide,installedGuide,localizedGuide,matchesGuide,type ModelGuide} from './modelGuides';
import {BeginnerModelDownload} from './BeginnerModelDownload';
import {DownloadPanel} from '../downloads/DownloadPluginPanel';
import {catalogModels,filterInstalled,modelFamily,installedMedia,type ModelMedia} from './modelCatalog';

/** `library`: every scanned file (encoders, VAEs too); `models` holds only the main-model cards. */
export function BeginnerModels({models,library,root,modelsDir,onUse,onRefresh,reason,loading}:{models:LocalModel[];library?:LocalModel[];root?:string;modelsDir?:string;onUse:(model:LocalModel)=>void;onRefresh:()=>void;reason:(model:LocalModel)=>string;loading:boolean}) {
 const {t,locale}=useI18n();const [query,setQuery]=useState('');
 const cleanName=(name:string)=>(name.split(/[\\/]/).pop()??name).replace(/\.(safetensors|sft|gguf|ckpt|pth|pt)$/i,'').replace(/_/g,' ');
 const matches=(name:string,guide?:ModelGuide)=>matchesGuide(query,name,guide);
 const [guideDownload,setGuideDownload]=useState<ModelGuide|null>(null);
 const [companion,setCompanion]=useState<ModelCompanionSuggestion|null>(null),[companionFor,setCompanionFor]=useState<LocalModel|null>(null);
 const [tab,setTab]=usePref('beginner.models.tab','installed',oneOf('installed','explore','all'));
 const [media,setMedia]=usePref<ModelMedia>('beginner.models.media','all',oneOf('all','image','video','music'));
 const [catalog,setCatalog]=useState<DownloadCatalog|null>(null),[error,setError]=useState(false),[revision,setRevision]=useState(0);
 const [entry,setEntry]=useState<CatalogEntry|null>(null),[preview,setPreview]=useState<{src?:string;model?:LocalModel;name:string}|null>(null),[downloading,setDownloading]=useState(false);
 useEffect(()=>{if(tab==='installed'||!isTauri())return;let live=true;setError(false);
  readDownloadCatalog().then(value=>{if(live)setCatalog(value);},()=>{if(live)setError(true);void invoke('native_logs_beginner_error',{operation:'catalog'}).catch(()=>{});});
  return()=>{live=false;};
 },[tab,revision]);
 const status=(value:DownloadStatus)=>{setDownloading(value.state==='running');if(value.state==='succeeded')onRefresh();};
 const installed=filterInstalled(models,media).filter(m=>matches(m.name+' '+(m.info?.civitai?.name??''),installedGuide(m)));const offered=catalogModels(catalog?.entries??[],media).filter(e=>matches(e.label));
 const featured=media==='video'||media==='music'?[]:MODEL_GUIDES.filter(g=>matches(g.name,g));
 const isDownload=!!entry||!!guideDownload||!!companion;
 const tags=(guide:ModelGuide)=><div className="beginner-model-tags" aria-label={t('beginner.tags')}>{guide.tags.map(tag=><button key={tag} type="button" aria-label={t('beginner.filterTag',{tag})} onClick={()=>setQuery(tag)}>{tag}</button>)}</div>;
 const guideCopy=(guide:ModelGuide,familyOnly=false)=>{const g=localizedGuide(guide,locale);return <>{familyOnly&&<small className="beginner-family-guide">{t('beginner.familyGuide')}</small>}<p>{g.summary}</p>{tags(g)}<div className="beginner-prompt-guide"><h4>{t('beginner.howToPrompt')}</h4><p>{g.prompting}</p></div><p className="beginner-model-note">{g.note}</p></>;};
 // The native file scan and the download catalog have different identities. Do not claim a
 // remote pack is installed merely because its label resembles a local filename.
 const placeholder=(name:string)=><div className="beginner-model-placeholder"><span className="beginner-cover-orbit" aria-hidden="true"/><strong>{cleanName(name).slice(0,40)}</strong><small>{t('beginner.noPreview')}</small></div>;
 const image=(src:string|undefined,name:string,credit?:string)=><div className="beginner-model-visual">{src?<button type="button" className="beginner-model-image" aria-label={t('beginner.enlarge',{name})} onClick={()=>setPreview({src,name})}><img src={src} alt={name} loading="lazy"/></button>:placeholder(name)}{credit&&<small className="beginner-image-credit">{credit}</small>}</div>;
 // Installed cards reuse the Library cover: the saved local file first (a video plays muted on
 // hover), then the CivitAI preview. Video previews cannot be shown by an <img> element.
 const installedVisual=(m:LocalModel,guide?:ModelGuide)=>{
  if(!m.localPreview&&!m.info?.civitai?.preview)return image(guide?.image,m.name,guide?localizedGuide(guide,locale).credit:undefined);
  const fallback=guide?.image?<img src={guide.image} alt={m.name} loading="lazy"/>:placeholder(m.name);
  return <div className="beginner-model-visual"><button type="button" className="beginner-model-image" aria-label={t('beginner.enlarge',{name:m.name})} onClick={()=>setPreview({model:m,name:m.name})}><ModelPreview model={m} fallback={fallback}/></button></div>;
 };
 return <section className="beginner-models" aria-label={t('beginner.models')}>
  <div className="beginner-page-heading"><div><p className="eyebrow">{"DEAS · "}{t('beginner.models')}</p><h1>{t('beginner.modelsTitle')}</h1><p>{t('beginner.modelsHint')}</p></div><button type="button" disabled={loading} onClick={onRefresh}>{t('beginner.refresh')}</button></div>
  <div className="beginner-model-toolbar"><div role="tablist" aria-label={t('beginner.modelSource')}>{(['installed','explore','all'] as const).map(id=><button key={id} role="tab" type="button" aria-selected={tab===id} onClick={()=>setTab(id)}>{t(`beginner.source.${id}`)}</button>)}</div><div role="group" aria-label={t('beginner.mediaFilter')}>{(['all','image','video','music'] as const).map(id=><button key={id} type="button" aria-pressed={media===id} data-model-media={id} onClick={()=>setMedia(id)}>{t(id==='music'?'studio.run.pipe.music':`beginner.media.${id}`)}</button>)}</div></div>
  <label className="beginner-model-search"><span aria-hidden="true">⌕</span><input type="search" aria-label={t('beginner.searchModels')} placeholder={t('beginner.searchModels')} value={query} onChange={e=>setQuery(e.target.value)}/><small>{tab==='installed'?installed.length:tab==='explore'?featured.length+offered.length:installed.length+featured.length+offered.length} {t('beginner.results')}</small></label>
  <p className="beginner-search-hint">{t('beginner.tagHint')}</p>
  {isDownload&&<div className="beginner-download"><button type="button" disabled={downloading} onClick={()=>{setEntry(null);setGuideDownload(null);setCompanion(null);setCompanionFor(null);}}>← {t('beginner.backModels')}</button><h2>{guideDownload?.name??entry?.label??t('downloads.folder.'+companion?.target)}</h2><p>{t('beginner.downloadHint')}</p>{guideDownload?<BeginnerModelDownload key={guideDownload.id} guide={guideDownload} root={root} modelsDir={modelsDir} onStatus={status}/>:companion?<DownloadPanel key={companion.slot} embedded installTarget={root} modelsDir={modelsDir} initialCategory={companion.target} onStatus={status} assign={companionFor&&isAssignableSlot(companion.slot)?{modelName:companionFor.info?.civitai?.name??cleanName(companionFor.name),categories:slotCategories(companion.slot),onAssign:file=>{const slot=companion.slot;if(!isAssignableSlot(slot))return;assignCompanion(companionFor.path,slot,file.name);setCompanion(null);setCompanionFor(null);}}:undefined}/>:entry&&<DownloadPanel key={entry.id} embedded installTarget={root} modelsDir={modelsDir} initialEntryId={entry.id} onStatus={status}/>}</div>}
  <div hidden={isDownload}>
   {tab!=='explore'&&<><h2>{t('beginner.source.installed')}</h2>{loading?<p role="status">{t('beginner.loading')}</p>:!installed.length?<p>{t('beginner.noInstalled')}</p>:<div className="beginner-model-grid">{installed.map(m=>{const family=modelFamily(m),blocked=reason(m),guide=installedGuide(m);return <article className="beginner-model-card" key={m.path||m.category+'/'+m.name}>
    {installedVisual(m,guide)}<div className="beginner-model-copy"><small className="beginner-installed">● {t('beginner.source.installed')}</small><h3>{m.info?.civitai?.name??cleanName(m.name)}</h3>{guide?guideCopy(guide,!baseGuide(m)):<p>{family?t('beginner.capabilities',{name:family.name,modes:family.pipelines.map(p=>t(`studio.run.pipe.${p}`)).join(' · ')}):t('beginner.unknownFamily')}</p>}<small>{installedMedia(m)?t(installedMedia(m)==='music'?'studio.run.pipe.music':`beginner.media.${installedMedia(m)}`):t('beginner.unknownMedia')} · {(m.size/1073741824).toFixed(1)} {"GiB"}</small><details className="beginner-model-filename"><summary>{t('beginner.fileDetails')}</summary><small>{m.name}</small></details><ModelAdvice check={checkModel(m)}/><ModelCompanionAdvice model={m} models={library??models} onOpen={s=>{setCompanionFor(m);setCompanion(s);}}/>{blocked&&<p className="field-help">{blocked}</p>}<button type="button" className="aio-confirm-button" disabled={!!blocked} title={blocked||undefined} onClick={()=>onUse(m)}>{t('beginner.useModel')} →</button></div>
   </article>;})}</div>}</>}
   {tab!=='installed'&&<><h2>{t('beginner.featuredModels')}</h2><div className="beginner-model-grid" data-featured-models>{featured.map(guide=>{const lg=localizedGuide(guide,locale),local=models.find(m=>baseGuide(m)?.id===guide.id),blocked=local?reason(local):'';return <article className="beginner-model-card" data-guide={guide.id} key={guide.id}>
    {image(guide.image,guide.name,lg.credit)}<div className="beginner-model-copy"><small className="beginner-model-version">{guide.id==='moss-sft'?'SFT · OpenMOSS':'BASE MODEL'}</small><h3>{guide.name}</h3><ModelAdvice check={local?checkModel(local):checkModel(undefined,{remote:true,name:guide.name})}/>{guideCopy(guide)}<div className="beginner-model-actions">{local?<button type="button" className="aio-confirm-button" disabled={!!blocked} title={blocked||undefined} onClick={()=>onUse(local)}>{t('beginner.useModel')} →</button>:<small>{t('beginner.notInstalled')}</small>}<button type="button" onClick={()=>setGuideDownload(guide)}>{t('beginner.downloadModel')} ↓</button></div><details className="beginner-model-filename"><summary>{t('beginner.sourceCredits')}</summary><p>{lg.credit}</p><a href={guide.source} target="_blank" rel="noreferrer">{guide.source}</a></details></div>
   </article>;})}</div>{!featured.length&&<p>{t('beginner.noCatalog')}</p>}</>}
   {tab!=='installed'&&<><h2>{t('beginner.moreModels')}</h2><p className="field-help">{t('beginner.catalogHint')}</p>{error?<p role="alert">{t('beginner.catalogError')} <button type="button" onClick={()=>setRevision(r=>r+1)}>{t('beginner.retry')}</button></p>:!catalog?<p role="status">{t('beginner.loading')}</p>:!offered.length?<p>{t('beginner.noCatalog')}</p>:<div className="beginner-model-grid">{offered.map(e=><article className="beginner-model-card" key={e.id}>{image(e.preview,e.label)}<div className="beginner-model-copy"><small>{e.media?t(`beginner.media.${e.media}`):t('beginner.unknownMedia')}</small><h3>{e.label}</h3><ModelAdvice check={checkModel(undefined,{remote:true,name:e.label})}/><p>{t('beginner.packDescription',{name:e.base??e.label})}</p>{e.auth&&<p className="field-help">{t('beginner.authHint')}</p>}<button type="button" onClick={()=>setEntry(e)}>{t('beginner.downloadModel')} ↓</button></div></article>)}</div>}</>}
  </div>
  {preview&&<PreviewDialog src={preview.src} model={preview.model} name={preview.name} onClose={()=>setPreview(null)}/>}
 </section>;
}

function PreviewDialog({src,model,name,onClose}:{src?:string;model?:LocalModel;name:string;onClose:()=>void}){
 const {t}=useI18n();const [dialog,setDialog]=useState<HTMLDialogElement|null>(null);
 useEffect(()=>{if(dialog&&typeof dialog.showModal==='function')dialog.showModal();},[dialog]);
 return <dialog ref={setDialog} className="beginner-preview-dialog" open={typeof HTMLDialogElement==='undefined'||!HTMLDialogElement.prototype.showModal?true:undefined} onCancel={onClose}><button type="button" autoFocus onClick={onClose}>{t('beginner.close')} ×</button>{model?<ModelPreview model={model} videoControls fallback={src?<img src={src} alt={name}/>:null}/>:<img src={src} alt={name}/>}<p>{name}</p></dialog>;
}
