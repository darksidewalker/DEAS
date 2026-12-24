import { useId } from 'react';
import { useI18n } from '../../i18n/I18nProvider';
import type { FacePreview } from '../../lib/faceTracks';

/** Edge of one face picture on screen; the sheet's own tiles are larger. */
const EDGE = 56;
/** The faces a refinement would work on, per shot, with a tick each. Only the ticks are state; the pictures come from the contact sheet. */
export function FaceTracks({ preview, sheet, off, onChange, minFace, stale }: { preview: FacePreview; sheet: string; off: ReadonlySet<number>; onChange: (off: ReadonlySet<number>) => void; minFace: number; /** The detection settings changed since. */ stale: boolean }) {
  const { t } = useI18n();
  const id = useId();
  const set = (faces: number[], on: boolean) => { const next = new Set(off); for (const i of faces) { if (on) next.delete(i); else next.add(i); } onChange(next); };
  const time = (frame: number) => `${(frame / preview.fps).toFixed(1)} s`;
  const strip = preview.samples * EDGE;
  return <div className="wb-face-tracks" data-face-tracks>
    {!preview.faces.length ? <p className="media-help">{t('studio.faceTracks.none')}</p> : <p className="media-help">{t('studio.faceTracks.hint')}</p>}
    {stale && <p className="media-help" data-face-tracks-stale>{t('studio.faceTracks.stale')}</p>}
    {preview.shots.map(([first, end], shot) => {
      const faces = preview.faces.flatMap((f, i) => f.shot === shot ? [i] : []);
      if (!faces.length) return null;
      const left = faces.filter(i => !off.has(i)).length;
      return <fieldset key={shot} className="wb-face-shot" data-face-shot={shot} aria-labelledby={`${id}-${shot}`}>
        <label className="wb-option-row"><input type="checkbox" checked={left > 0} ref={el => { if (el) el.indeterminate = left > 0 && left < faces.length; }} onChange={() => set(faces, left < faces.length)}/>
          <span id={`${id}-${shot}`}>{t('studio.faceTracks.shot', { n: String(shot + 1), from: time(first), to: time(end) })}</span></label>
        <div className="wb-face-list">{faces.map(i => {
          const f = preview.faces[i], small = f.height < minFace;
          const name = t('studio.faceTracks.face', { n: String(i + 1) });
          return <label key={i} className="wb-face" data-face={i} data-off={off.has(i) || small || undefined}>
            <span className="wb-face-pictures" aria-hidden="true" style={{ width: strip, height: EDGE }}><img src={sheet} alt="" draggable={false}
              style={{ width: preview.columns * strip, marginLeft: -(i % preview.columns) * strip, marginTop: -Math.floor(i / preview.columns) * EDGE }}/></span>
            <span className="wb-option-row"><input type="checkbox" aria-label={name} checked={!off.has(i)} onChange={e => set([i], e.target.checked)}/>{name}</span>
            <small>{t('studio.faceTracks.size', { px: String(f.height), seconds: (f.seen / preview.fps).toFixed(1) })}{small ? ` · ${t('studio.faceTracks.small')}` : ''}</small>
          </label>;
        })}</div>
      </fieldset>;
    })}
    {preview.found > preview.faces.length && <p className="media-help">{t('studio.faceTracks.more', { shown: String(preview.faces.length), found: String(preview.found) })}</p>}
  </div>;
}
