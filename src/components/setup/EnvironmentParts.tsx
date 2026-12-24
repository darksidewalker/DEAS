import { useI18n } from '../../i18n/I18nProvider';
import type { NativeEnvironmentInfo, NativeInterrupted, NativeSpace } from '../../lib/setup';

export const gigabytes=(bytes:number)=>`${(bytes/1e9).toFixed(1)} GB`;
/** Only the exact native shape is shown. */
export function isEnvironmentInfo(value:unknown): value is NativeEnvironmentInfo {
 const v=value as NativeEnvironmentInfo|null;
 return !!v&&typeof v==='object'&&Array.isArray(v.tools)&&v.tools.every(tool=>typeof tool?.id==='string'&&Array.isArray(tool.missing))&&(v.nodepack===null||typeof v.nodepack?.reference==='string'&&typeof v.nodepack.revision==='string');
}
/** Free-space estimate: a warning when little stays free, a refusal when it does not fit; `always` also names a comfortable one. */
export function SpaceNote({space,always=false}:{space?:NativeSpace;always?:boolean}) {
 const {t}=useI18n();
 if(!space||(space.level==='ok'&&!always))return null;
 const values={needed:gigabytes(space.needed),free:gigabytes(space.free)};
 return <p className={space.level==='short'?'aio-error':'aio-help'} role={space.level==='short'?'alert':undefined} data-space={space.level}>{t(`setup.space.${space.level}`,values)}</p>;
}
/** What stopped, where and when, with the native error behind a disclosure. */
export function InterruptedText({value}:{value:NativeInterrupted}) {
 const {t}=useI18n();
 const step=value.step?t(`installer.chain.${value.step}`):'';
 const when=value.at?new Date(value.at*1000).toLocaleString():'';
 return <>
  <p data-interrupted={value.state}>{t(`setup.interrupted.${value.run==='install'||!value.run?'install':'update'}.${value.state||'running'}`)}{step&&` ${t('setup.interrupted.step',{step})}`}{when&&` (${when})`}</p>
  {value.error&&<details><summary>{t('setup.repair.details')}</summary><p className="aio-help" style={{overflowWrap:'anywhere'}}>{value.error}</p></details>}
 </>;
}
/** Node-pack version and the programs DEAS uses on this PC, plus an update that did not finish. */
export function EnvironmentParts({info,disabled,onNodepack,onInstall,onUpdate}:{info:NativeEnvironmentInfo;disabled:boolean;onNodepack:()=>void;onInstall:(tool:string)=>void;onUpdate:()=>void}) {
 const {t}=useI18n();
 return <section className="aio-detail aio-parts" aria-label={t('setup.parts.title')} data-environment-parts><h3>{t('setup.parts.title')}</h3>
  {info.interrupted&&<div role="status" data-interrupted-update><InterruptedText value={info.interrupted}/><p className="aio-help">{t('setup.interrupted.updateHelp')}</p><button type="button" disabled={disabled} onClick={onUpdate}>{t('setup.interrupted.updateAgain')}</button></div>}
  <dl className="aio-facts">
   {info.nodepack&&<div data-part="nodepack"><dt>{t('setup.parts.nodepack')}</dt><dd>{info.nodepack.reference}<span className="aio-fact-sub">{info.nodepack.revision.slice(0,8)}</span> <button type="button" className="action-button" data-nodepack-change title={t('setup.nodepackRefHelp')} disabled={disabled} onClick={onNodepack}>{t('setup.parts.change')}</button></dd></div>}
   {info.tools.map(tool=>{const name=t(`setup.parts.${tool.id}`);return <div key={tool.id} data-part={tool.id}><dt>{name}</dt><dd>{t(`setup.parts.${tool.source}`)}
    {tool.source==='missing'&&<><span className="aio-fact-sub">{t(`setup.parts.${tool.id}Need`,{missing:tool.missing.join(', ')})}</span>
     {tool.installable&&<button type="button" className="action-button" data-tool-install={tool.id} title={t('setup.parts.installHelp')} disabled={disabled} onClick={()=>onInstall(tool.id)}>{t('setup.parts.install',{name})}</button>}
     {tool.hint&&<span className="aio-fact-sub">{t('setup.parts.hint')} <code>{tool.hint}</code></span>}</>}
   </dd></div>;})}
  </dl>
 </section>;
}
