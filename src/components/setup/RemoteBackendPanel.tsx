import { useCallback, useEffect, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { useI18n } from '../../i18n/I18nProvider';
import { splitHandshake, type SplitHandshake } from '../../lib/split';
import type { NativeBackendStatus, NativeEnvironmentInfo } from '../../lib/setup';

/** Split deployment (PLAN B-17): ComfyUI runs on a paired machine. DEAS reaches it through a tunnel on this machine, so
 * everything else treats the tunnel's address like a backend of its own. It neither starts nor stops the other machine. */
export function RemoteBackendPanel({ url, onConnect, onStatusChange }: { url: string; onConnect: (endpoint: string) => void; onStatusChange: (status: NativeBackendStatus | null) => void }) {
  const { t } = useI18n();
  const [endpoint, setEndpoint] = useState('');
  const [found, setFound] = useState<SplitHandshake | null>(null);
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(true);
  const live = useRef(false), asking = useRef(false);
  useEffect(() => { live.current = true; return () => { live.current = false; onStatusChange(null); }; }, [onStatusChange]);
  useEffect(() => {
    invoke<NativeEnvironmentInfo>('native_environment_info').then(info => {
      if (!live.current) return;
      if (info?.remote?.endpoint) { setEndpoint(info.remote.endpoint); onConnect(info.remote.endpoint); }
      else { setBusy(false); setError(t('setup.remote.closed')); }
    }, e => { if (live.current) { setBusy(false); setError(String(e)); } });
  }, [url]); // eslint-disable-line react-hooks/exhaustive-deps
  const check = useCallback(async (quiet: boolean) => {
    if (!endpoint || asking.current) return;
    asking.current = true;
    if (!quiet) setBusy(true);
    try {
      const next = await splitHandshake(endpoint);
      if (live.current) { setFound(next); setError(''); }
    } catch (e) { if (live.current) { setFound(null); setError(String(e)); } }
    finally { asking.current = false; if (live.current) setBusy(false); }
  }, [endpoint]);
  // A machine that was off is found again by itself; one that answers is asked rarely.
  useEffect(() => {
    void check(false);
    const timer = window.setInterval(() => void check(true), found ? 60_000 : 10_000);
    return () => window.clearInterval(timer);
  }, [check, !!found]); // eslint-disable-line react-hooks/exhaustive-deps
  const connected = !!found;
  useEffect(() => { onStatusChange({ state: connected ? 'running' : busy ? 'starting' : 'failed', endpoint: endpoint || null, error: error || null, generationReady: false }); }, [connected, busy, endpoint, error, onStatusChange]);
  return <section className="aio-detail" aria-label={t('setup.remote.title')} data-remote-backend={connected ? 'connected' : busy ? 'checking' : 'missing'}>
    <h3>{t('setup.remote.title')}</h3>
    <p style={{ overflowWrap: 'anywhere' }}><code>{url}</code></p>
    <p role="status">{connected ? t('setup.remote.connected', { version: found.comfy, nodes: String(found.nodes) }) : t(busy ? 'setup.placement.searching' : 'setup.remote.missing')}</p>
    {!!found?.missing.length && <p role="alert">{t('setup.remote.incomplete', { nodes: found.missing.join(', ') })}</p>}
    {error && <details><summary>{t('setup.repair.details')}</summary><p className="aio-help" style={{ overflowWrap: 'anywhere' }}>{error}</p></details>}
    <p className="aio-help">{t('setup.remote.help')}</p>
    <div className="aio-actions"><button type="button" data-remote-check disabled={busy || !endpoint} onClick={() => void check(false)}>{t('setup.backendLifecycle.test')}</button></div>
  </section>;
}
