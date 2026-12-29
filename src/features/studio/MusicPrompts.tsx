import {useState,type ReactNode} from 'react';
import {useI18n} from '../../i18n/I18nProvider';
import {ForgeButton,type ForgeFieldRequest} from '../forge/ForgeButton';
import {PromptTextarea} from './PromptTextarea';
import {PromptOverlay} from './PromptOverlay';
import type {NativeSegment} from '../../lib/forge';

export type MusicField='style'|'lyrics';
/** Exact DaSiWa Prompt Writer dialects; neither is a native image Forge target, so the hammer takes the writer route. */
export const musicDialects:Record<MusicField,string>={style:'YuE2 Song Style',lyrics:'YuE2 Lyrics'};
/** ACE-Step 1.5 is written by the native Prompt Forge writer: the Style field takes its Caption, Lyrics its Lyrics. ACE Music V1 Flash has its own native writer with the same two segments. */
export const aceDialect='ACE-Step 1.5';
export const aceMusicFlashDialect='ACE Music V1 Flash';
export const aceSegments:Record<MusicField,string>={style:'Caption',lyrics:'Lyrics'};
export const MUSIC_TEXT_LIMIT=16384;

/** Two independent YuE2 editors (Style, Lyrics) in the `.wb-prompts` slot: no negative prompt, no image references. */
/** What ACE-Step's writer is told besides the brief: the song's length and the sung language, and `onSong` receives its Metadata (tempo, key, signature, language). `dialect` picks the writer (ACE-Step 1.5 by default, ACE Music V1 Flash for the Flash family). */
export interface AceWriter { duration:number; language:string; onSegments:(segments:NativeSegment[])=>void; dialect?:string }
export function MusicPrompts({endpoint,root,style,lyrics,onStyle,onLyrics,actions,writerEnabled=true,ace,onOpenPromptForge}:{
 endpoint:string;root?:string;style:string;lyrics:string;writerEnabled?:boolean;ace?:AceWriter;
 onStyle:(v:string)=>void;onLyrics:(v:string)=>void;
 /** Copy/clear buttons shared with the image prompts (Workbench owns clipboard feedback). */
 actions:(field:MusicField,value:string,set:(v:string)=>void)=>ReactNode;
 /** With it the Style/Lyrics hammers link to the Prompt Forge tab with a field request instead of opening their popover. */
 onOpenPromptForge?: (request: ForgeFieldRequest) => void;
}){
 const {t}=useI18n();const [expanded,setExpanded]=useState<MusicField|null>(null);
 const fields=[{id:'style' as const,value:style,set:onStyle},{id:'lyrics' as const,value:lyrics,set:onLyrics}];
 const aceContext=(id:MusicField)=>ace?[`Song length: about ${Math.round(ace.duration)} seconds. Sung language: ${ace.language}.`,id==='style'?(lyrics.trim()?`Lyrics already written (the caption must fit them; keep them out of the caption):\n${lyrics.trim().slice(0,4000)}`:'No lyrics yet.'):(style.trim()?`Caption already chosen (the lyrics must fit it): ${style.trim().slice(0,1500)}`:''),id==='lyrics'?'Write the lyrics for this song; the Lyrics segment is what will be used.':ace.dialect===aceMusicFlashDialect?'Write the caption for this song; the Caption segment is what will be used.':'Write the caption and the metadata for this song; the Caption and Metadata segments are what will be used.'].filter(Boolean).join('\n'):undefined;
 const writer=(f:typeof fields[number])=>writerEnabled&&(ace?<ForgeButton key={f.id} endpoint={endpoint} root={root} dialect={ace.dialect??aceDialect} segment={aceSegments[f.id]} context={aceContext(f.id)} value={f.value} onApply={f.set} onSegments={f.id==='style'?ace.onSegments:undefined} link={onOpenPromptForge?{field:f.id,navigate:onOpenPromptForge}:undefined}/>:<ForgeButton key={f.id} endpoint={endpoint} root={root} dialect={musicDialects[f.id]} value={f.value} onApply={f.set} link={onOpenPromptForge?{field:f.id,navigate:onOpenPromptForge}:undefined}/>);
 const selected=fields.find(f=>f.id===expanded);
 return <>
  {fields.map(f=>{const title=t(`studio.music.${f.id}`);return <div className="wb-prompt" key={f.id} data-music-field={f.id}>
   <div className="wb-prompt-label"><label htmlFor={`run-music-${f.id}`}>{title}</label><small data-prompt-count={f.id}>{f.value.length} / {MUSIC_TEXT_LIMIT}</small></div>
   <div className="wb-prompt-body">
    <PromptTextarea root={root} target="generic" id={`run-music-${f.id}`} data-music-prompt={f.id} value={f.value} maxLength={MUSIC_TEXT_LIMIT} placeholder={t(`studio.music.${f.id}Hint`)} onChange={e=>f.set(e.target.value)}/>
    <div className="wb-prompt-actions">
     <button type="button" className="wb-prompt-expand" data-prompt-expand={f.id} aria-label={t('studio.run.prompt.expand',{name:title})} title={t('studio.run.prompt.expand',{name:title})} aria-pressed={expanded===f.id} onClick={()=>setExpanded(expanded===f.id?null:f.id)}>⤢</button>
     {actions(f.id,f.value,f.set)}{writer(f)}
    </div>
   </div>
  </div>;})}
  {selected&&<PromptOverlay root={root} target="generic" key={selected.id} title={t(`studio.music.${selected.id}`)} value={selected.value} onChange={selected.set} onClose={()=>setExpanded(null)} placeholder={t(`studio.music.${selected.id}Hint`)} maxLength={MUSIC_TEXT_LIMIT} closeLabel={t('studio.run.prompt.close')}>{writer(selected)}</PromptOverlay>}
 </>;
}
