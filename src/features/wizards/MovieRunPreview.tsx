import { useI18n } from '../../i18n/I18nProvider';
import type { RunPreview, RunPreviewStep } from '../../lib/movieRunPreview';

const seconds = (n: number) => `${Math.round(n * 100) / 100} s`;

/** What *Make the movie* will do from here, step by step, with sizes and lengths — shown before it starts; it starts nothing itself. */
export function MovieRunPreview({ preview, size, sceneName }: { preview: RunPreview; size?: { width: number; height: number }; sceneName: (id: string) => string }) {
  const { t } = useI18n();
  const { steps, end } = preview;
  const what = (s: RunPreviewStep) => s.kind === 'scene'
    ? s.ids.length > 1 ? t('wizards.movie.run.preview.chain', { count: String(s.ids.length), names: s.ids.map(sceneName).join(', ') }) : t('wizards.movie.run.preview.scene', { name: sceneName(s.ids[0]) })
    : s.kind === 'film' ? t('wizards.movie.run.preview.film', { count: String(s.clips) }) : t(`wizards.movie.run.preview.${s.kind}`);
  const facts = (s: RunPreviewStep) => [
    s.kind === 'scene' ? size ? `${size.width} × ${size.height}` : t('wizards.movie.run.preview.autoSize') : '',
    s.seconds !== undefined ? seconds(s.seconds) : '',
    s.kind === 'scene' && s.kept ? t('wizards.movie.run.preview.kept', { count: String(s.kept) }) : '',
    s.kind === 'scene' && s.again ? t('wizards.movie.run.preview.again', { count: String(s.again) }) : '',
  ].filter(Boolean).join(' · ');
  const stop = end.kind === 'refused' ? [end.ids.map(sceneName).join(', '), `${t(end.key)}${end.detail ? ` ${end.detail}` : ''}`].filter(Boolean).join(': ')
    : end.kind === 'blocked' ? [end.id && end.why === 'failed' && end.id !== 'music' ? sceneName(end.id) : '', t(`wizards.movie.run.blocked.${end.why}`)].filter(Boolean).join(': ') : '';
  return <div data-movie-run-preview>
    {steps.length ? <details className="movie-run-preview">
      <summary className="forge-note">{t('wizards.movie.run.preview.title')} · {t('wizards.movie.run.preview.count', { count: String(steps.length) })}</summary>
      <ol>{steps.map((s, n) => <li key={n} data-movie-run-preview-step={s.kind}>{what(s)}{facts(s) && <span className="forge-note"> · {facts(s)}</span>}</li>)}</ol>
    </details> : end.kind === 'done' && <p className="forge-note" data-movie-run-preview-nothing>{t('wizards.movie.run.preview.nothing')}</p>}
    {stop && <p className="forge-note" data-movie-run-preview-stop>{t('wizards.movie.run.preview.stop', { reason: stop })}</p>}
  </div>;
}
