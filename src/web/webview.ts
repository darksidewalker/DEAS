/** Stands in for `@tauri-apps/api/webview`: files dropped on the page are uploaded, then named by their path. */
import { notice } from './dialogs';
import { text } from './texts';
import { upload } from './transport';

type Position = { x: number; y: number };
type Drop = { type: 'enter' | 'drop'; paths: string[]; position: Position } | { type: 'over'; position: Position } | { type: 'leave' };
type Handler = (event: { event: string; id: number; payload: Drop }) => void;
const handlers = new Set<Handler>();
const tell = (payload: Drop) => { for (const handler of [...handlers]) handler({ event: 'drag', id: 0, payload }); };

const files = (event: DragEvent) => !!event.dataTransfer?.types.includes('Files');
/** Some places read dropped files themselves; one drop must not arrive twice. */
const own = (event: DragEvent) => event.defaultPrevented;
// `dropCssPoint` expects physical pixels on Windows, as Tauri reports them there.
const scale = /Windows/i.test(navigator.userAgent) ? () => devicePixelRatio : () => 1;
const at = (event: DragEvent): Position => ({ x: event.clientX * scale(), y: event.clientY * scale() });

addEventListener('dragover', event => { if (files(event)) { if (!own(event)) tell({ type: 'over', position: at(event) }); event.preventDefault(); } });
addEventListener('dragenter', event => { if (files(event) && !event.relatedTarget) tell({ type: 'enter', paths: [], position: at(event) }); });
addEventListener('dragleave', event => { if (!event.relatedTarget) tell({ type: 'leave' }); });
addEventListener('drop', event => {
  if (!files(event)) return;
  const taken = own(event);
  event.preventDefault();
  if (taken || !handlers.size) { tell({ type: 'leave' }); return; }
  const position = at(event), dropped = [...event.dataTransfer?.files ?? []];
  void (async () => {
    const say = notice(text('uploading'), true);
    try {
      const paths: string[] = [];
      for (const [index, file] of dropped.entries()) paths.push(await upload(file, part => say.update(`${text('uploading')} ${file.name} ${Math.round(part * 100)}% (${index + 1}/${dropped.length})`)));
      say.close();
      if (paths.length) tell({ type: 'drop', paths, position }); else tell({ type: 'leave' });
    } catch { say.update(text('uploadFailed')); say.close(6000); tell({ type: 'leave' }); }
  })();
});

export const getCurrentWebview = () => ({
  onDragDropEvent: (handler: Handler) => { handlers.add(handler); return Promise.resolve(() => { handlers.delete(handler); }); },
});
