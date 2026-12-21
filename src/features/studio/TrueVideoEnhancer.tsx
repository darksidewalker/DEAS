import { useEffect, useRef, useState } from 'react';
import { useI18n } from '../../i18n/I18nProvider';
import type { VideoPostInspection } from '../../lib/videoPost';
import { VideoPostProcessing } from './VideoPostProcessing';
import { TveBackendEnhance } from './TveBackendEnhance';
import { TveFinish } from './TveFinish';
import { TveQueue } from './TveQueue';
import { MediaPanel } from '../media/MediaPanel';
import { mediaTypes, mediaViews, type MediaRoots, type MediaSort, type MediaType, type MediaView } from '../media/MediaLibrary';
import { normalizedMediaPath, type MediaDeletion, type MediaItem } from '../../lib/media';
import { oneOf, usePref } from '../../lib/preferences';
import './TrueVideoEnhancer.css';

/** TVE tab: inspect a source (OS chooser or Media tile) and enhance it on the owned backend; the job joins the Studio queue. */
export function TrueVideoEnhancer({ endpoint = '', roots, incoming, incomingFinish }: { endpoint?: string; roots?: MediaRoots; /** Media's "Send to TVE": a local video to inspect as the source; `n` makes repeats of the same file count. */ incoming?: { item: MediaItem; n: number }; /** Media's "Send to TVE Finish": videos appended to the Finish clip list. */ incomingFinish?: { items: MediaItem[]; n: number } } = {}) {
  const { t } = useI18n();
  const [source, setSource] = useState<VideoPostInspection | null>(null);
  const [picked, setPicked] = useState<MediaItem | null>(null);
  const [query, setQuery] = useState('');
  const [sort, setSort] = usePref<MediaSort>('tve.media.sort', 'date', oneOf('date', 'name', 'size'));
  const [view, setView] = usePref<MediaView>('tve.media.view', 'tiles', oneOf(...mediaViews));
  const [type, setType] = usePref<MediaType>('tve.media.type', 'video', oneOf(...mediaTypes));
  const [busy, setBusy] = useState(false);
  const pending = useRef(false);
  // A video sent while an inspection is still running waits for it instead of being dropped.
  const queued = useRef<MediaItem | null>(null);
  const [received, setReceived] = useState('');
  const take = (item: MediaItem) => { setReceived(item.name); setPicked({ ...item }); };
  useEffect(() => {
    const item = incoming?.item;
    if (item?.media !== 'video' || !item.path) return;
    if (pending.current) queued.current = item; else take(item);
  }, [incoming?.n]); // eslint-disable-line react-hooks/exhaustive-deps
  const release = () => { pending.current = false; setBusy(false); const next = queued.current; queued.current = null; if (next) take(next); };
  useEffect(() => {
    const removed = (event: Event) => {
      const paths = new Set((event as CustomEvent<MediaDeletion>).detail.deleted.map(normalizedMediaPath));
      setPicked(value => value?.path && paths.has(normalizedMediaPath(value.path)) ? null : value);
      if (queued.current?.path && paths.has(normalizedMediaPath(queued.current.path))) queued.current = null;
    };
    window.addEventListener('deas-media-deleted', removed);
    return () => window.removeEventListener('deas-media-deleted', removed);
  }, []);
  return <section className="tve" data-tve aria-label={t('studio.tve.title')}>
    <header className="tve-heading"><div><p className="eyebrow">{t('studio.tab.tve')}</p><h2>{t('studio.tve.title')}</h2></div></header>
    <div className="tve-columns">
      <section className="tve-panel"><h3>{t('studio.tve.source')}</h3>
        <VideoPostProcessing picked={picked} onInspected={setSource} disabled={busy} acquire={() => { if (pending.current) return false; pending.current = true; setBusy(true); return true; }} release={release}/>
        {received && <p className="field-help" role="status" data-tve-received>{t('studio.tve.received', { name: received })}</p>}
        {roots && <div className="tve-media" data-tve-media><p className="field-help">{t('studio.tve.pick')}</p><MediaPanel selected={picked} onSelect={item => { if (item?.media === 'video' && item.path && !busy) { setReceived(''); setPicked({ ...item }); } }} roots={roots} controls={{ query, onQuery: setQuery, sort, onSort: setSort, view, onView: setView, type, onType: setType }}/></div>}
      </section>
      <TveBackendEnhance endpoint={endpoint} source={source} disabled={busy}/>
    </div>
    <div className="tve-lower" data-tve-lower><TveQueue picked={picked} endpoint={endpoint}/><TveFinish picked={picked} incoming={incomingFinish}/></div>
  </section>;
}
