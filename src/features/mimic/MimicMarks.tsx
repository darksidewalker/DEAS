import { useRef, useState, type KeyboardEvent, type MouseEvent } from 'react';
import { useI18n } from '../../i18n/I18nProvider';
import { MIMIC_DOTS, MIMIC_MARKS, markKinds, mimicColours, mimicGreys, type MimicMark, type MimicMarkKind, type MimicStyle } from '../../lib/mimic';

const blank = (marks: MimicMark[], kind: MimicMarkKind): MimicMark => ({ id: Math.max(0, ...marks.map(m => m.id)) + 1, name: '', kind, points: [] });

/** Dots on the first frame of the part: they say who or what is followed, in this order. `preview` shows what was understood. */
export function MimicMarks({ src, preview, marks, onChange, style, disabled }: { src: string; preview?: string; marks: MimicMark[]; onChange: (marks: MimicMark[]) => void; style: MimicStyle; disabled?: boolean }) {
  const { t } = useI18n();
  const area = useRef<HTMLDivElement>(null);
  const [picked, setPicked] = useState(0), [minus, setMinus] = useState(false);
  const active = marks.find(m => m.id === picked) ?? marks.at(-1);
  const full = marks.length >= MIMIC_MARKS, greys = mimicGreys[style], kinds = markKinds(style), all = style === 'all';
  // Following: a colour per mark, as in the preview. Correcting: what stays has the preview's colour.
  const colour = (m: MimicMark, i: number) => all ? mimicColours[m.kind === 'keep' ? 0 : 1] : mimicColours[i];
  const change = (id: number, patch: Partial<MimicMark>) => onChange(marks.map(m => m.id === id ? { ...m, ...patch } : m));
  const add = () => { const m = blank(marks, kinds[0]); setPicked(m.id); setMinus(false); onChange([...marks, m]); };
  const place = (e: MouseEvent, off: boolean) => {
    if (disabled) return;
    const r = area.current!.getBoundingClientRect(); if (!(r.width > 0 && r.height > 0)) return;
    const at = (v: number) => Math.round(Math.min(1, Math.max(0, v)) * 1e4) / 1e4;
    const dot: MimicMark['points'][number] = [at((e.clientX - r.left) / r.width), at((e.clientY - r.top) / r.height), off ? 0 : 1];
    // The first click needs no button: it marks the first person.
    if (!active) { if (!off) { const m = { ...blank(marks, kinds[0]), points: [dot] }; setPicked(m.id); onChange([m]); } return; }
    if (active.points.length < MIMIC_DOTS) change(active.id, { points: [...active.points, dot] });
  };
  const key = (e: KeyboardEvent, m: MimicMark, n: number) => {
    const by = ({ ArrowLeft: [-0.01, 0], ArrowRight: [0.01, 0], ArrowUp: [0, -0.01], ArrowDown: [0, 0.01] } as Record<string, [number, number]>)[e.key];
    if (!by || disabled) return;
    e.preventDefault();
    change(m.id, { points: m.points.map((p, i) => i === n ? [Math.min(1, Math.max(0, p[0] + by[0])), Math.min(1, Math.max(0, p[1] + by[1])), p[2]] : p) });
  };
  return <div className="mimic-marks" data-mimic-marks>
    <p className="forge-note">{t(all ? 'mimic.all.hint' : 'mimic.mark.hint')}</p>
    <div ref={area} className={`mimic-marks-picture${minus ? ' is-minus' : ''}`} data-mimic-mark-area onClick={e => place(e, minus)} onContextMenu={e => { e.preventDefault(); place(e, true); }}>
      <img src={preview ?? src} alt={t('mimic.mark.picture')} draggable={false} data-mimic-mark-picture={preview ? 'preview' : 'frame'}/>
      {marks.flatMap((m, i) => m.points.map(([x, y, on], n) => <button type="button" key={`${m.id}-${n}`} className={`mimic-dot${on ? '' : ' is-minus'}`} data-mimic-dot={`${i + 1}-${n + 1}`} style={{ left: `${x * 100}%`, top: `${y * 100}%`, background: colour(m, i) }}
        aria-label={t(on ? 'mimic.mark.dot' : 'mimic.mark.dotOff', { n: String(i + 1) })} title={t('mimic.mark.dotRemove')} disabled={disabled} onKeyDown={e => key(e, m, n)}
        onClick={e => { e.stopPropagation(); change(m.id, { points: m.points.filter((_, k) => k !== n) }); }}>{on ? i + 1 : '–'}</button>))}
    </div>
    <div className="wizards-methods" role="group" aria-label={t('mimic.mark.tool')}>
      <button type="button" className="forge-ghost" data-mimic-dot-on aria-pressed={!minus} disabled={disabled} onClick={() => setMinus(false)}>{t('mimic.mark.on')}</button>
      <button type="button" className="forge-ghost" data-mimic-dot-off aria-pressed={minus} disabled={disabled || !active} onClick={() => setMinus(true)}>{t('mimic.mark.off')}</button>
    </div>
    {marks.map((m, i) => <div className={`mimic-mark-row${all ? ' is-plain' : ''}${m.id === active?.id ? ' is-active' : ''}`} key={m.id} data-mimic-mark-row={i + 1}>
      <button type="button" className="mimic-mark-grey" style={{ background: colour(m, i) }} aria-pressed={m.id === active?.id} aria-label={t('mimic.mark.choose', { n: String(i + 1) })} title={t('mimic.mark.choose', { n: String(i + 1) })} disabled={disabled} onClick={() => setPicked(m.id)}>{i + 1}</button>
      <select data-mimic-mark-kind={i + 1} aria-label={t('mimic.mark.kind', { n: String(i + 1) })} value={m.kind} disabled={disabled} onChange={e => change(m.id, { kind: e.target.value as MimicMark['kind'] })}>{kinds.map(k => <option key={k} value={k}>{t(`mimic.mark.kind.${k}`)}</option>)}</select>
      {!all && <input type="text" data-mimic-mark-name={i + 1} aria-label={t('mimic.mark.name', { n: String(i + 1) })} placeholder={t('mimic.mark.placeholder')} maxLength={40} value={m.name} disabled={disabled} onFocus={() => setPicked(m.id)} onChange={e => change(m.id, { name: e.target.value })}/>}
      {!all && <span className="mimic-mark-grey" style={{ background: greys[i] }} title={t('mimic.mark.grey')} aria-hidden="true"/>}
      <button type="button" className="forge-ghost" data-mimic-mark-remove={i + 1} aria-label={t('mimic.mark.remove', { n: String(i + 1) })} title={t('mimic.mark.remove', { n: String(i + 1) })} disabled={disabled} onClick={() => onChange(marks.filter(x => x.id !== m.id))}>✕</button>
    </div>)}
    <div className="wizards-row"><button type="button" className="forge-ghost" data-mimic-mark-add disabled={disabled || full || !!active && !active.points.length} onClick={add}>{t(all ? 'mimic.all.add' : 'mimic.mark.add')}</button>
      {full && <span className="forge-note" role="status">{t('mimic.mark.max', { count: String(MIMIC_MARKS) })}</span>}</div>
  </div>;
}
