import {useI18n} from '../../i18n/I18nProvider';
import {aceMusicFlashDuration} from '../../lib/musicIntent';

export interface AceMusicFlashSettingsValue { duration:number; abc:boolean }
export interface AceMusicFlashSettingsProps {
 value:AceMusicFlashSettingsValue; onChange:(v:AceMusicFlashSettingsValue)=>void;
 /** Beginner: target length only; the hidden ABC value still submits unchanged. */
 beginner?:boolean;
}
/** ACE Music Flash controls: the length ceiling (0.08-600 s on the 0.04 s frame grid; the song can finish earlier) and the ABC score toggle. */
export function AceMusicFlashSettings({value,onChange,beginner}:AceMusicFlashSettingsProps){
 const {t}=useI18n();
 const d=aceMusicFlashDuration;
 return <>
  <label className="wb-field"><span>{t('studio.music.flashDuration')}</span><input type="number" inputMode="decimal" data-music-flash-duration value={value.duration} min={d.min} max={d.max} step={d.step} onChange={e=>{const n=Number(e.target.value);if(e.target.value!==''&&Number.isFinite(n)&&n>=d.min&&n<=d.max)onChange({...value,duration:n});}}/></label>
  <p className="wb-resolution-hint">{t('studio.music.flashDurationHint')}</p>
  {!beginner&&<details className="wb-model-files wb-wide" data-music-flash-settings><summary>{t('studio.music.flashSettings')}</summary><div className="wb-controls">
   <label className="wb-field"><span>{t('studio.music.flashAbc')}</span><input type="checkbox" data-music-flash-abc checked={value.abc} onChange={e=>onChange({...value,abc:e.target.checked})}/></label>
  </div></details>}
 </>;
}