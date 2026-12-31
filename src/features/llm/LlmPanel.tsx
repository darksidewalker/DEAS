import { useEffect, useRef, useState } from 'react';
import { invoke, isTauri } from '@tauri-apps/api/core';
import { useI18n } from '../../i18n/I18nProvider';
import { discoverLlmModels, generateLlm, type LlmConfig, type LlmModel, type LlmProvider, type LlmResult, type LlmSkipped } from '../../lib/llm';
import './llm.css';

// The two LLM words of the guard file, saved like Backend → Memory's.
type LlmCycleGuard = { llmCycleUnload?: boolean; llmCycleReload?: boolean };

const modelKey = (model: LlmModel) => JSON.stringify([model.provider, model.id]);

// A different environment gets fresh drafts, locks and result ownership immediately.
export function LlmPanel({ root }: { root: string }) {
  return <EnvironmentLlmPanel key={root} root={root} />;
}

function EnvironmentLlmPanel({ root }: { root: string }) {
  const { t } = useI18n();
  const native = isTauri();
  const [config, setConfig] = useState<LlmConfig | null>(null);
  const [saved, setSaved] = useState<LlmConfig | null>(null);
  const [models, setModels] = useState<LlmModel[]>([]);
  const [warnings, setWarnings] = useState<string[]>([]);
  const [local, setLocal] = useState<{ folder: string; skipped: LlmSkipped[] }>({ folder: '', skipped: [] });
  const [selected, setSelected] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [message, setMessage] = useState(false);
  const [result, setResult] = useState<LlmResult | null>(null);
  const [prompt, setPrompt] = useState('');
  const [guard, setGuard] = useState<LlmCycleGuard | null>(null);
  const [guardBusy, setGuardBusy] = useState(false);
  const [guardError, setGuardError] = useState('');
  // Apart from `epoch`: a switch must not disown a model request that is still running.
  const live = useRef(true);
  const epoch = useRef(0);
  const lock = useRef(false);

  const refresh = async (token: number) => {
    try {
      const next = await discoverLlmModels(root);
      if (epoch.current !== token) return;
      setModels(next.models); setWarnings(next.warnings); setLocal({ folder: next.folder ?? '', skipped: next.skipped ?? [] });
    } catch (e) {
      if (epoch.current !== token) return;
      // A failed external refresh must not remove previously discovered local models.
      setModels(previous => previous.filter(model => model.provider === 'local'));
      setError(String(e));
    }
  };

  useEffect(() => {
    live.current = true;
    if (native && root) invoke<LlmCycleGuard>('native_agent_guard_read').then(words => { if (live.current) setGuard(words ?? {}); }, e => { if (live.current) setGuardError(String(e)); });
    return () => { live.current = false; };
  }, [native, root]);
  useEffect(() => {
    const token = ++epoch.current;
    if (native && root) {
      lock.current = true; setBusy(true);
      void (async () => {
        try {
          const value = await invoke<LlmConfig>('native_llm_read', { root });
          if (epoch.current !== token) return;
          setConfig(value); setSaved(value);
          await refresh(token);
        } catch (e) { if (epoch.current === token) setError(String(e)); }
        finally { if (epoch.current === token) { lock.current = false; setBusy(false); } }
      })();
    }
    return () => { ++epoch.current; lock.current = false; };
  }, [native, root]);

  const dirty = config?.provider !== saved?.provider || config?.baseUrl !== saved?.baseUrl || (config?.apiKey ?? '') !== (saved?.apiKey ?? '');
  const remote = config?.provider !== 'local';
  const valid = config !== null && (!remote || !!config.baseUrl.trim()) && (config.provider !== 'openaiapi' || !!config.apiKey?.trim());
  const model = models.find(value => modelKey(value) === selected);
  const edit = (next: LlmConfig) => {
    if (lock.current) return;
    setConfig(next); setModels([]); setWarnings([]); setSelected('');
    setMessage(false); setResult(null); setError('');
  };
  const request = async (action: 'save' | 'refresh' | 'test') => {
    if (lock.current || !config || !native || !root || (action === 'save' ? !dirty || !valid : dirty || (action === 'test' && !model))) return;
    const token = ++epoch.current;
    lock.current = true; setBusy(true); setError(''); setMessage(false); setResult(null);
    if (action !== 'test') { setSelected(''); setWarnings([]); }
    try {
      if (action === 'save') {
        const next = await invoke<LlmConfig>('native_llm_write', { root, config });
        if (epoch.current !== token) return;
        setConfig(next); setSaved(next); setMessage(true);
        window.dispatchEvent(new Event('deas:llm-changed'));
        await refresh(token);
      } else if (action === 'refresh') {
        window.dispatchEvent(new Event('deas:llm-changed'));
        await refresh(token);
      } else if (model) {
        const next = await generateLlm(root, { model: { id: model.id, provider: model.provider }, system: t('llm.test.system'), prompt: prompt.trim() || t('llm.test.defaultPrompt'), maxTokens: model.provider === 'openaiapi' ? 4096 : 64, temperature: 0.2 });
        if (epoch.current === token) setResult(next);
      }
    } catch (e) { if (epoch.current === token) setError(String(e)); }
    finally { if (epoch.current === token) { lock.current = false; setBusy(false); } }
  };
  // Switching unload off takes reload with it: reload does nothing without it.
  const toggleGuard = async (key: 'llmCycleUnload' | 'llmCycleReload', checked: boolean) => {
    if (guardBusy || !native) return;
    setGuardBusy(true); setGuardError('');
    const patch: LlmCycleGuard = key === 'llmCycleUnload' && !checked ? { llmCycleUnload: false, llmCycleReload: false } : { [key]: checked };
    try {
      const answer = await invoke<{ guard?: LlmCycleGuard }>('native_memory_write', { patch });
      if (live.current) setGuard(current => ({ ...current, ...patch, ...answer?.guard }));
    } catch (e) { if (live.current) setGuardError(String(e)); }
    finally { if (live.current) setGuardBusy(false); }
  };
  return <section className="aio-detail startup-panel llm-panel" aria-label={t('llm.title')}>
    <h3>{t('llm.title')}</h3>
    <p className="aio-help">{t('llm.help')}</p>
    {!config ? <p className="aio-help">{t(!native ? 'llm.native' : !root ? 'llm.root' : error ? 'llm.unavailable' : 'llm.loading')}</p> : <>
      <fieldset disabled={busy} className="llm-fields">
        <label className="startup-field" data-llm-field="provider"><span>{t('llm.provider')}</span><select value={config.provider} onChange={e => { const provider = e.target.value as LlmProvider; const { apiKey, ...rest } = config; const next = { ...rest, provider, baseUrl: provider === 'openaiapi' ? 'https://api.openai.com/v1' : config.baseUrl }; const sameOfficialHost = config.baseUrl.replace(/\/$/, '') === 'https://api.openai.com/v1'; edit((provider === 'openai' || (provider === 'openaiapi' && sameOfficialHost)) && apiKey ? { ...next, apiKey } : next); }}>
          <option value="local">{t('llm.provider.local')}</option><option value="ollama">{t('llm.provider.ollama')}</option><option value="openaiapi">{t('llm.provider.openaiapi')}</option><option value="openai">{t('llm.provider.openai')}</option>
        </select></label>
        {remote && <label className="startup-field" data-llm-field="baseUrl"><span>{t('llm.baseUrl')}</span><input type="url" readOnly={config.provider === 'openaiapi'} value={config.baseUrl} onChange={e => edit({ ...config, baseUrl: e.target.value })} /></label>}
        {(config.provider === 'openai' || config.provider === 'openaiapi') && <label className="startup-field" data-llm-field="apiKey"><span>{t(config.provider === 'openaiapi' ? 'llm.apiKey.required' : 'llm.apiKey')}</span><input type="password" autoComplete="off" value={config.apiKey ?? ''} onChange={e => { const apiKey = e.target.value.trim(); const { apiKey: _, ...rest } = config; edit(apiKey ? { ...rest, apiKey } : rest); }} /></label>}
      </fieldset>
      <div className="aio-actions"><button type="button" className="aio-confirm-button" data-llm-action="save" disabled={busy || !dirty || !valid} onClick={() => void request('save')}>{t('llm.save')}</button><button type="button" data-llm-action="refresh" disabled={busy || dirty} onClick={() => void request('refresh')}>{t('llm.refresh')}</button></div>
      {config.provider === 'openaiapi' && <p className="aio-help">{t('llm.openai.help')}</p>}
      {guard && <label className="download-check" data-llm-check="llmCycleUnload"><input type="checkbox" checked={guard.llmCycleUnload ?? false} disabled={guardBusy} onChange={e => void toggleGuard('llmCycleUnload', e.target.checked)} /><span>{t('llm.llmCycleUnload')}</span></label>}
      {guard && <p className="aio-help">{t('llm.llmCycleUnloadHelp')}</p>}
      {guard && <label className="download-check" data-llm-check="llmCycleReload"><input type="checkbox" checked={guard.llmCycleReload ?? false} disabled={guardBusy || !(guard.llmCycleUnload ?? false)} onChange={e => void toggleGuard('llmCycleReload', e.target.checked)} /><span>{t('llm.llmCycleReload')}</span></label>}
      {guard && <p className="aio-help">{t('llm.llmCycleReloadNote')}</p>}
      {guardError && <p className="aio-help llm-warning" data-llm-guard-error>{t('llm.guardError')}: {guardError}</p>}
      {dirty && <p className="aio-help">{t('llm.dirty')}</p>}
      {dirty && !valid && <p className="aio-help">{t('llm.invalid')}</p>}
      <label className="startup-field" data-llm-field="testModel"><span>{t('llm.test.model')}</span><select value={selected} disabled={busy || dirty} onChange={e => { setSelected(e.target.value); setResult(null); }}>
        <option value="">{t('llm.test.choose')}</option>
        {(['local', 'ollama', 'openaiapi', 'openai'] as const).map(provider => {
          const group = models.filter(value => value.provider === provider);
          return group.length > 0 && <optgroup key={provider} label={t(provider === 'local' ? 'llm.models.local' : `llm.provider.${provider}`)}>
            {group.map(value => <option key={modelKey(value)} value={modelKey(value)}>{value.name === value.id ? value.id : `${value.name} · ${value.id}`}</option>)}
          </optgroup>;
        })}
      </select></label>
      {!busy && !dirty && models.length === 0 && <p className="aio-help">{t('llm.models.empty')}</p>}
      {local.folder && <p className="aio-help" data-llm-folder>{t('llm.folder')} <code>{local.folder}</code></p>}
      {local.skipped.length > 0 && <div className="aio-help llm-skipped" data-llm-skipped><p>{t('llm.skipped')}</p><ul>{local.skipped.map(s => <li key={s.file}><code>{s.file}</code>: {t(`llm.skip.${s.reason}`, { detail: s.detail || '?' })}</li>)}</ul></div>}
      {warnings.map((warning, index) => <p key={index} role="status" className="aio-help llm-warning">{warning}</p>)}
      <label className="startup-field" data-llm-field="testPrompt"><span>{t('llm.test.prompt')}</span><input value={prompt} placeholder={t('llm.test.defaultPrompt')} disabled={busy} onChange={e => { setPrompt(e.target.value); setResult(null); }} /></label>
      <div className="aio-actions"><button type="button" data-llm-action="test" disabled={busy || dirty || !model} onClick={() => void request('test')}>{t('llm.test')}</button></div>
      {busy && <p role="status" className="aio-help">{t('llm.busy')}</p>}
    </>}
    {message && <p role="status" className="aio-help">{t('llm.saved')}</p>}
    {result && <div className="llm-result" role="status"><p>{t('llm.backend')}: {t(result.backend === 'local' ? 'llm.models.local' : `llm.provider.${result.backend}`)}</p><pre>{result.text}</pre></div>}
    {error && <p role="alert" className="aio-error">{t('llm.error')}: {error}</p>}
  </section>;
}
