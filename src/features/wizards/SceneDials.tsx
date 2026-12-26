import { useCallback, useEffect, useRef, useState } from 'react';
import { useI18n } from '../../i18n/I18nProvider';
import { activeDials, dialCatalog, dialCurveConflicts, dialGate, dialLabel, dialName, dialRackNode, DIAL_FAMILY_H3, type DialRow } from '../../lib/dials';
import { dialNoCurveNames, dialOtherFamily } from '../../lib/dialInfo';
import type { DialTimeline } from '../../lib/dialCurve';
import { checkRecipePrerequisites } from '../../lib/recipePrerequisites';
import { DialPresetsDialog } from '../studio/DialPresetsDialog';
import { DialRackDialog } from '../studio/DialRackDialog';
import { DialStrip } from '../studio/DialStrip';
import { useDialInfo } from '../studio/useDialInfo';

/** Which dials are on, for a card or a summary line. */
export const dialSummary = (rows: readonly DialRow[]) => activeDials(rows).map(r => `${dialLabel(r.dial)} ${+r.strength.toFixed(2)}${r.time ? ' ∿' : ''}`).join(', ');

export interface SceneDialsProps {
  title: string;
  value: readonly DialRow[];
  onChange: (rows: DialRow[]) => void;
  onClose: () => void;
  endpoint?: string;
  /** Installed LoRA names, until the backend's own list was read. */
  installed: readonly string[];
  modelsDir?: string;
  steps: number;
  /** The scene's (or its chain's) time line for curves; without it the rows are for scenes of any length and take none. */
  timeline?: DialTimeline;
}
/**
 * Generate's own Dial Rack (strip, time curves, presets) over a Movie Maker scene's rows or the movie's: the rows are kept in the movie, the
 * rack set in Generate is not touched. Nothing here runs anything.
 */
export function SceneDials({ title, value, onChange, onClose, endpoint = '', installed, modelsDir, steps, timeline }: SceneDialsProps) {
  const { t } = useI18n();
  const dialog = useRef<HTMLDialogElement>(null), rackButton = useRef<HTMLButtonElement>(null);
  const [backend, setBackend] = useState<{ loras?: readonly string[]; nodes: readonly string[] } | null>(null);
  const [rack, setRack] = useState(false), [presets, setPresets] = useState(false);
  const alive = useRef(true);
  useEffect(() => { alive.current = true; const d = dialog.current!; d.showModal(); return () => { alive.current = false; if (d.open) d.close(); }; }, []);
  const read = useCallback(() => {
    if (!endpoint.trim()) return;
    checkRecipePrerequisites(endpoint).then(r => { if (alive.current && r.allowlist) setBackend({ loras: r.allowlist.loras, nodes: r.allowlist.nodes }); }, () => undefined);
  }, [endpoint]);
  useEffect(read, [read]);
  const listed = (backend?.loras ?? installed).map(dialName), gate = dialGate({ supported: true, nodes: backend?.nodes });
  const info = useDialInfo(endpoint, !!endpoint.trim() && !!backend?.nodes.includes(dialRackNode));
  const files = dialCatalog(listed).filter(f => !dialOtherFamily(info.map?.[f], DIAL_FAMILY_H3));
  const set = (rows: readonly DialRow[]) => onChange(rows.map(r => timeline || !r.time ? r : (({ time: _t, ...rest }) => rest)(r)));
  const seconds = timeline?.seconds ?? 5;
  const conflicts = dialCurveConflicts({ rows: value, steps, noCurve: dialNoCurveNames(info.map), nodes: backend?.nodes });
  return <>
    <dialog ref={dialog} className="continuity-overlay" data-scene-dials aria-label={title} onCancel={e => { e.preventDefault(); onClose(); }}>
      <header className="continuity-overlay-header"><h2>{title}</h2><button type="button" data-scene-dials-close onClick={onClose}>{t('studio.close')}</button></header>
      <div className="continuity-overlay-body">
        {!timeline && <p className="forge-note">{t('wizards.movie.dials.movieHint')}</p>}
        <DialStrip value={value} onChange={set} files={files} listed={listed} gate={gate} seconds={seconds} onRead={read} conflicts={conflicts} rackRef={rackButton}
          onOpenRack={timeline ? () => setRack(true) : undefined} onOpenPresets={() => setPresets(true)} info={info.map} infoStatus={info.status} onRefreshInfo={gate ? undefined : info.refresh}/>
      </div>
    </dialog>
    {rack && timeline && <DialRackDialog value={value} onChange={set} files={files} listed={listed} gate={gate} onRead={read} timeline={timeline} steps={steps} conflicts={conflicts} endpoint={endpoint} modelsDir={modelsDir} info={info.map} infoStatus={info.status} onRefreshInfo={gate ? undefined : info.refresh} onClose={() => { setRack(false); rackButton.current?.focus(); }}/>}
    {presets && !rack && <DialPresetsDialog endpoint={endpoint} rows={value} seconds={seconds} still={!timeline} onLoad={set} onClose={() => setPresets(false)}/>}
  </>;
}
