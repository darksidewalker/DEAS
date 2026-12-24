import { useEffect, useRef } from 'react';
import { useI18n } from '../../i18n/I18nProvider';
import type { ChatCompacted, ChatContext, LongChat } from '../../lib/chat';
import '../../components/confirmDialog.css';

const short = (n: number) => n >= 10_000 ? `${Math.round(n / 1000)}k` : n >= 1000 ? `${(n / 1000).toFixed(1)}k` : String(n);
/** Rounded down, so 70 % is never shown before the question comes. */
const percent = (share: number) => String(Math.min(100, Math.floor(share * 100)));

/** The ring beside Send: how full the model's context is, with its details on hover and keyboard focus. */
export function ContextRing({ report }: { report: ChatContext }) {
  const { t } = useI18n();
  const share = report.limit ? report.used / report.limit : null;
  const level = share == null ? 'unknown' : share >= report.fullAt ? 'full' : share >= report.askAt ? 'high' : 'ok';
  const { parts } = report;
  const rows = ([
    [t('chat.context.conversation'), parts.conversation], [t('chat.context.pictures'), parts.pictures], [t('chat.context.summary'), parts.summary],
    [t('chat.context.instructions'), parts.instructions], [t('chat.context.work'), parts.work], [t('chat.context.search'), parts.search],
  ] as const).filter(([, n]) => n > 0);
  const ask = percent(report.askAt);
  const note = level === 'unknown' ? t('chat.context.unknown')
    : level !== 'ok' && !report.canCompact && !report.canContinue ? t('chat.context.small')
      : level === 'full' ? t('chat.context.full') : level === 'high' ? t('chat.context.high', { ask }) : t('chat.context.ok', { ask });
  const used = short(report.used);
  return <div className="chat-ring" data-chat-ring={level} tabIndex={0} role="img" aria-describedby="chat-ring-card"
    aria-label={share == null ? t('chat.context.labelUnknown', { used }) : t('chat.context.label', { percent: percent(share) })}>
    <svg viewBox="0 0 20 20" aria-hidden="true"><circle cx="10" cy="10" r="8"/>
      {share != null && <circle className="chat-ring-fill" cx="10" cy="10" r="8" pathLength={100} strokeDasharray={`${Math.min(100, share * 100)} 100`}/>}</svg>
    <div className="chat-ring-card" id="chat-ring-card" role="tooltip">
      <strong>{share == null ? t('chat.context.unknownHead', { used }) : t('chat.context.head', { percent: percent(share) })}</strong>
      {report.limit != null && <span>{t('chat.context.tokens', { used, limit: short(report.limit) })}</span>}
      <dl>{rows.map(([label, n]) => <div key={label}><dt>{label}</dt><dd>{short(n)}</dd></div>)}</dl>
      <span>{note}</span>
      <span className="forge-note">{t('chat.context.estimate')}</span>
    </div>
  </div>;
}

/** Asked before a message goes into a long chat. Nothing has been sent or saved yet; null = Cancel. */
export function LongChatDialog({ report, onDone }: { report: ChatContext; onDone: (choice: LongChat | null) => void }) {
  const { t } = useI18n();
  const dialog = useRef<HTMLDialogElement>(null);
  useEffect(() => { dialog.current?.showModal(); dialog.current?.querySelector('button')?.focus(); }, []);
  const share = report.used / (report.limit ?? report.used);
  const full = share >= report.fullAt;
  const choices: { id: LongChat; name: string; help: string }[] = [
    ...(full ? [] : [{ id: 'keep' as const, name: t('chat.long.keep'), help: t('chat.long.keepHelp') }]),
    ...(report.canCompact ? [{ id: 'compact' as const, name: t('chat.long.compact'), help: t('chat.long.compactHelp') }] : []),
    ...(report.canContinue ? [{ id: 'new' as const, name: t('chat.long.new'), help: t('chat.long.newHelp') }] : []),
  ];
  return <dialog ref={dialog} className="confirm-dialog chat-long" data-chat-long aria-labelledby="chat-long-title" onCancel={e => { e.preventDefault(); onDone(null); }}>
    <h4 id="chat-long-title">{t(full ? 'chat.long.titleFull' : 'chat.long.title')}</h4>
    <p>{t('chat.long.body', { percent: percent(share) })}</p>
    {choices.map(c => <button key={c.id} type="button" className="chat-long-choice" data-chat-long-choice={c.id} onClick={() => onDone(c.id)}><strong>{c.name}</strong><span>{c.help}</span></button>)}
    <p className="forge-note">{t('chat.long.warn')}</p>
    <div className="confirm-actions"><button type="button" data-chat-long-cancel onClick={() => onDone(null)}>{t('app.cancel')}</button></div>
  </dialog>;
}

/** Where the model stops reading word for word, with the summary it reads instead. */
export function CompactedNote({ compacted }: { compacted: ChatCompacted }) {
  const { t } = useI18n();
  return <details className="chat-compacted" data-chat-compacted>
    <summary>{compacted.fromTitle && !compacted.upto ? t('chat.continued', { title: compacted.fromTitle }) : t('chat.compacted')}</summary>
    <p>{compacted.summary}</p>
  </details>;
}
