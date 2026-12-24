import { useEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { NumberField } from '../../components/NumberField';
import { useDialogBackdropClose } from '../../components/useDialogBackdropClose';
import { useI18n } from '../../i18n/I18nProvider';
import { checkModel } from '../../lib/modelCheck';
import type { LocalModel } from '../../lib/models';
import { MAX_PROFILES, bindableFamilies, importProfile, isProfileSettings, openProfileFile, profileModel, profilePaths, profileRecipe, profileStamp, profileState, recipeSettings, recipeSlots, saveProfileFile, slotFiles, type ProfileSettings, type ProfileSlot, type RecipeProfile } from '../../lib/recipeProfiles';
import './loraSets.css';

const slotLabel:Record<ProfileSlot,string>={textEncoders:'studio.run.textEncoder',textEncoders2:'studio.run.textEncoder2',textProjections:'studio.run.video.textProjection',vaes:'studio.run.vae',audioVaes:'studio.run.video.audioVae',low:'studio.run.video.slot.low'};
const key=(m:{category:string;name:string})=>`${m.category}\n${m.name}`;
type Draft={id?:string;name:string;model:string;family:string;files:RecipeProfile['files'];settings:ProfileSettings};
const empty:Draft={name:'',model:'',family:'',files:{},settings:recipeSettings({} as never)};

/**
 * Recipe profiles (PLAN MD-06), with the look of the LoRA sets dialog: the saved profiles with their evidence on the left, one profile's
 * model, recipe, exact files and starting values on the right. *Use* hands the profile to Generate; nothing here starts a run.
 */
export function RecipeProfilesDialog({models,profiles,onProfiles,stamps,endpoint,inUse,initial,samplers,schedulers,disabled,onUse,onClose}:{models:readonly LocalModel[];profiles:readonly RecipeProfile[];onProfiles:(change:(old:RecipeProfile[])=>RecipeProfile[])=>void;stamps:ReadonlyMap<string,string|null>;endpoint:string;inUse?:string;/** A model picked in the Models list: the form opens for it. */initial?:LocalModel;samplers:readonly string[];schedulers:readonly string[];disabled:boolean;onUse:(profile:RecipeProfile,model:LocalModel)=>Promise<void>;onClose:()=>void}){
 const {t}=useI18n();
 const dialog=useRef<HTMLDialogElement>(null),live=useRef(true);
 const [draft,setDraft]=useState<Draft>(()=>initial?forModel(empty,key(initial)):empty);
 const [busy,setBusy]=useState(false),[message,setMessage]=useState<{error:boolean;text:string}|null>(null);
 useEffect(()=>{const opener=document.activeElement as HTMLElement|null;const el=dialog.current!;el.showModal();live.current=true;return()=>{live.current=false;if(el.open)el.close();if(opener?.isConnected)opener.focus();};},[]);
 const backdrop=useDialogBackdropClose(onClose);
 const candidates=models.filter(m=>['checkpoints','diffusion_models','unet'].includes(m.category)&&m.path&&!m.metadataError&&!m.integrity);
 const chosen=candidates.find(m=>key(m)===draft.model);
 const families=chosen?bindableFamilies(chosen):[];
 const recipe=chosen&&families.some(f=>f.id===draft.family)?profileRecipe(draft.family,chosen):undefined;
 const slots=recipe?recipeSlots(recipe):[];
 /** The family's own values and the files Generate would match, as a start the user can change. */
 function forFamily(base:Draft,family:string,model:LocalModel):Draft {
  const next=profileRecipe(family,model);
  if(!next)return {...base,family:'',files:{}};
  return {...base,family,settings:recipeSettings(next),files:Object.fromEntries(recipeSlots(next).flatMap(slot=>{const first=slot==='low'?undefined:slotFiles(next,slot,models).matching[0];return first?[[slot,first]]:[];}))};
 }
 function forModel(base:Draft,value:string):Draft {
  const model=models.find(m=>key(m)===value&&!!m.path);
  if(!model)return {...base,model:''};
  const known=bindableFamilies(model),short=(model.name.split(/[\\/]/).pop()??'').replace(/\.[^.]+$/,'').slice(0,80);
  const next={...base,model:value,name:base.name||short};
  const family=known.find(f=>f.id===model.family)??(known.length===1?known[0]:undefined);
  return family?forFamily(next,family.id,model):{...next,family:'',files:{}};
 }
 const nameFree=!profiles.some(p=>p.id!==draft.id&&p.name.toLocaleLowerCase()===draft.name.trim().toLocaleLowerCase());
 const complete=!!chosen&&!!recipe&&draft.name.trim().length>0&&nameFree&&slots.every(s=>!!draft.files[s])&&(!draft.files.textEncoders2||draft.files.textEncoders!==draft.files.textEncoders2)&&isProfileSettings(draft.settings,recipe)&&(!!draft.id||profiles.length<MAX_PROFILES);
 const save=()=>{
  if(!complete||!chosen)return;
  const id=draft.id??crypto.randomUUID();
  const data={version:1 as const,id,name:draft.name.trim(),family:draft.family,model:{category:chosen.category,name:chosen.name},files:Object.fromEntries(slots.map(s=>[s,draft.files[s]!])),settings:draft.settings};
  // Older evidence stays: it is bound to the files, so it only counts while they are still the same.
  onProfiles(old=>old.some(p=>p.id===id)?old.map(p=>p.id===id?{...data,...(p.checked?{checked:p.checked}:{}),...(p.ran?{ran:p.ran}:{})}:p):[...old,data]);
  setDraft(d=>({...d,id}));setMessage({error:false,text:t('recipeProfile.saved')});
 };
 const edit=(p:RecipeProfile)=>{setDraft({id:p.id,name:p.name,model:key(p.model),family:p.family,files:{...p.files},settings:{...p.settings}});setMessage(null);};
 const run=async(action:()=>Promise<string|void>,failed:string)=>{if(busy)return;setBusy(true);setMessage(null);try{const done=await action();if(live.current&&done)setMessage({error:false,text:done});}catch{if(live.current)setMessage({error:true,text:t(failed)});}finally{if(live.current)setBusy(false);}};
 const bring=()=>run(async()=>{
  const source=await openProfileFile(t('recipeProfile.import'));
  if(source===null)return;
  const profile=profiles.length<MAX_PROFILES?importProfile(source,profiles):undefined;
  if(!profile)throw new Error('invalid');
  onProfiles(old=>[...old,profile]);if(live.current)edit(profile);return t('recipeProfile.imported');
 },'recipeProfile.importFailed');
 const use=(p:RecipeProfile)=>{const model=profileModel(p,models);if(model)void run(async()=>{await onUse(p,model);onClose();},'recipeProfile.useFailed');};
 const select=(id:string,label:string,value:string,onChange:(v:string)=>void,options:React.ReactNode,off=false)=><label><span>{label}</span><select data-profile-field={id} value={value} disabled={off} onChange={e=>onChange(e.target.value)}><option value="" disabled>{t('recipeProfile.choose')}</option>{options}</select></label>;
 const choice=(list:readonly string[],value:string)=>[...new Set([...list,value])].filter(Boolean).map(v=><option key={v} value={v}>{v}</option>);
 return createPortal(<dialog ref={dialog} {...backdrop} className="lora-sets-dialog" aria-label={t('recipeProfile.title')} data-recipe-profiles onCancel={e=>{e.preventDefault();onClose();}}>
  <header><h2>{t('recipeProfile.title')}</h2><button type="button" className="action-button" onClick={onClose}>{t('studio.close')}</button></header>
  <div className="lora-sets-body">
   <section aria-label={t('recipeProfile.list')}>
    <h3>{t('recipeProfile.list')}</h3>
    <p className="field-help">{t('recipeProfile.help')}</p>
    {!profiles.length&&<p>{t('recipeProfile.empty')}</p>}
    <ul>{profiles.map(p=>{const model=profileModel(p,models),paths=profilePaths(p,models),missing=paths.filter(f=>!f.path).map(f=>f.name),{state:known,changed}=profileState(p,profileStamp(p,models,stamps),endpoint);
     // Files that are there but not stamped yet prove nothing, and are not missing either.
     const state=missing.length?'missing':known==='missing'?'configured':known;
     const blocked=model&&checkModel(model).compatibility==='blocked';
     return <li key={p.id} data-recipe-profile={p.id} data-profile-state={state}>
      <strong>{p.name}</strong>{inUse===p.id&&<> · {t('recipeProfile.inUse')}</>}
      <p className="field-help">{p.model.name} · {profileRecipe(p.family,p.model)?.name??p.family}</p>
      <p role={state==='missing'?'alert':undefined}>{state==='missing'?t('recipeProfile.state.missing',{files:missing.join(', ')}):t(`recipeProfile.state.${state}`)}{changed&&<> · {t('recipeProfile.changed')}</>}</p>
      <div className="lora-set-actions">
       <button type="button" className="wb-dock-action" data-profile-use disabled={disabled||busy||blocked||missing.length>0} title={t('recipeProfile.useHelp')} aria-label={`${t('recipeProfile.use')}: ${p.name}`} onClick={()=>use(p)}>{t('recipeProfile.use')}</button>{' '}
       <button type="button" className="wb-dock-action" disabled={busy} aria-label={`${t('recipeProfile.edit')}: ${p.name}`} onClick={()=>edit(p)}>{t('recipeProfile.edit')}</button>{' '}
       <button type="button" className="wb-dock-action" disabled={busy||disabled} aria-label={`${t('recipeProfile.export')}: ${p.name}`} onClick={()=>void run(async()=>await saveProfileFile(t('recipeProfile.export'),p)?t('recipeProfile.exported'):undefined,'recipeProfile.exportFailed')}>{t('recipeProfile.export')}</button>{' '}
       <button type="button" className="wb-dock-action" disabled={busy} aria-label={`${t('recipeProfile.delete')}: ${p.name}`} onClick={()=>{onProfiles(old=>old.filter(x=>x.id!==p.id));if(draft.id===p.id)setDraft(empty);}}>{t('recipeProfile.delete')}</button>
      </div>
     </li>;})}</ul>
    <button type="button" className="action-button" data-profile-import disabled={busy||disabled||profiles.length>=MAX_PROFILES} onClick={()=>void bring()}>{t('recipeProfile.import')}</button>
   </section>
   <section aria-label={t(draft.id?'recipeProfile.editTitle':'recipeProfile.new')}>
    <h3>{t(draft.id?'recipeProfile.editTitle':'recipeProfile.new')}{draft.id&&<> <button type="button" className="wb-dock-action" onClick={()=>{setDraft(empty);setMessage(null);}}>{t('recipeProfile.new')}</button></>}</h3>
    <label><span>{t('recipeProfile.name')}</span><input data-profile-field="name" value={draft.name} maxLength={80} onChange={e=>setDraft({...draft,name:e.target.value})}/></label>
    {!nameFree&&<p role="alert">{t('recipeProfile.nameTaken')}</p>}
    {select('model',t('recipeProfile.model'),chosen?draft.model:'',v=>setDraft(forModel(draft,v)),candidates.map(m=><option key={key(m)} value={key(m)}>{m.category}/{m.name}</option>))}
    {select('family',t('recipeProfile.recipe'),recipe?draft.family:'',v=>chosen&&setDraft(forFamily(draft,v,chosen)),families.map(f=><option key={f.id} value={f.id}>{f.name}</option>),!chosen)}
    {chosen&&!families.length&&<p role="alert">{t('recipeProfile.noRecipe')}</p>}
    {recipe&&<p className="field-help" data-profile-modes>{t('recipeProfile.modes',{modes:recipe.pipelines.map(p=>t(`studio.run.pipe.${p}`)).join(', ')})}</p>}
    {recipe&&slots.map(slot=>{const files=slotFiles(recipe,slot,models),value=draft.files[slot]??'';const listed=files.matching.includes(value)||files.others.includes(value);
     return <label key={slot}><span>{t(slotLabel[slot])}</span><select data-profile-field={slot} value={value} onChange={e=>setDraft({...draft,files:{...draft.files,[slot]:e.target.value}})}><option value="" disabled>{t('recipeProfile.choose')}</option>{value&&!listed&&<option value={value} disabled>{t('studio.components.unavailable',{name:value})}</option>}
      {files.matching.length>0&&<optgroup label={t('studio.components.filtered')}>{files.matching.map(n=><option key={n} value={n}>{n}</option>)}</optgroup>}
      {files.others.length>0&&<optgroup label={t('recipeProfile.unproven')}>{files.others.map(n=><option key={n} value={n}>{n}</option>)}</optgroup>}
     </select></label>;})}
    {recipe&&<>
     {recipe.stepChoices?select('steps',t('studio.run.steps'),String(draft.settings.steps),v=>setDraft({...draft,settings:{...draft.settings,steps:Number(v)}}),recipe.stepChoices.map(n=><option key={n} value={n}>{n}</option>))
      :<label><span>{t('studio.run.steps')}</span><NumberField data-profile-field="steps" min={1} max={150} step={1} text={String(draft.settings.steps)} onCommit={n=>setDraft(d=>({...d,settings:{...d.settings,steps:Math.round(n)}}))}/></label>}
     <label><span>{t('studio.run.cfg')}</span><NumberField data-profile-field="cfg" min={0} max={30} step={0.1} text={String(draft.settings.cfg)} onCommit={n=>setDraft(d=>({...d,settings:{...d.settings,cfg:n}}))}/></label>
     {select('sampler',t('studio.recipe.sampler'),draft.settings.sampler,v=>setDraft({...draft,settings:{...draft.settings,sampler:v}}),choice(recipe.fixedSampler?[]:samplers,draft.settings.sampler),!!recipe.fixedSampler)}
     {select('scheduler',t('studio.recipe.scheduler'),draft.settings.scheduler,v=>setDraft({...draft,settings:{...draft.settings,scheduler:v}}),choice(schedulers,draft.settings.scheduler))}
    </>}
    <button type="button" className="action-button" data-profile-save disabled={!complete||busy} onClick={save}>{t('recipeProfile.save')}</button>
    {message&&<p role={message.error?'alert':'status'}>{message.text}</p>}
   </section>
  </div>
 </dialog>,document.body);
}
