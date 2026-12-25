import { useEffect, useRef, type ReactNode } from 'react';
import { useI18n } from '../../i18n/I18nProvider';

/** The full-window frame both video tools share: title, tools, ✕, Escape, and focus back to where it came from. */
export function VideoToolWindow({ title, tools, onClose, children, ...rest }: { title: string; tools?: ReactNode; onClose: () => void; children: ReactNode } & Record<`data-${string}`, string | boolean | undefined>) {
  const { t } = useI18n();
  const close = useRef(onClose);
  close.current = onClose;
  useEffect(() => {
    const before = document.activeElement as HTMLElement | null;
    const key = (e: KeyboardEvent) => {
      if (e.key === 'Escape' && !e.defaultPrevented && !(e.target instanceof Element && e.target.closest('select'))) close.current();
    };
    window.addEventListener('keydown', key);
    return () => { window.removeEventListener('keydown', key); if (before?.isConnected) before.focus(); };
  }, []);
  return <div className="wb-viewer video-tool" role="dialog" aria-modal="true" aria-label={title} {...rest}>
    <div className="wb-viewer-tools">
      <h2 className="wb-viewer-name">{title}</h2>
      {tools}
      <button type="button" autoFocus aria-label={t('videoTools.close')} title={t('videoTools.close')} data-video-tool-close onClick={onClose}>✕</button>
    </div>
    {children}
  </div>;
}
