/** Dialogs of the browser host. Plain DOM: they also work before the interface runs and above any part of it. */
import { text, type TextKey } from './texts';
import { post, Refused, upload } from './transport';

type Kind = 'file' | 'files' | 'folder' | 'save' | 'confirm';
export interface Asked { id: string; download: boolean; question: { kind: Kind; title: string; text: string; filters: { name: string; endings: string[] }[]; name: string; folder: string | null } }
interface Entry { name: string; folder: boolean; size: number }

type Child = Node | string | false | undefined;
function el<K extends keyof HTMLElementTagNameMap>(tag: K, props: Partial<HTMLElementTagNameMap[K]> = {}, ...children: Child[]): HTMLElementTagNameMap[K] {
  const node = Object.assign(document.createElement(tag), props);
  node.append(...children.filter((child): child is Node | string => !!child));
  return node;
}
const button = (label: string, onclick: () => void, main = false) => el('button', { type: 'button', className: main ? 'action-button web-main' : 'action-button', onclick }, label);

/** A modal that answers once; Escape and a closed page answer with `fallback`. */
function modal<T>(title: string, fallback: T, build: (done: (value: T) => void, box: HTMLDialogElement) => Child[], signal?: AbortSignal): Promise<T> {
  return new Promise(resolve => {
    const box = el('dialog', { className: 'confirm-dialog web-dialog' });
    const heading = el('h3', { id: `web-${Math.random().toString(36).slice(2)}` }, title);
    box.setAttribute('aria-labelledby', heading.id);
    const before = document.activeElement;
    let open = true;
    const done = (value: T) => { if (!open) return; open = false; box.close(); box.remove(); if (before instanceof HTMLElement) before.focus(); resolve(value); };
    box.append(heading, ...build(done, box).filter((child): child is Node | string => !!child));
    box.addEventListener('cancel', event => { event.preventDefault(); done(fallback); });
    // Keys pressed here are not shortcuts of the interface behind it.
    box.addEventListener('keydown', event => event.stopPropagation());
    signal?.addEventListener('abort', () => done(fallback));
    document.body.append(box); box.showModal();
  });
}

let area: HTMLElement | undefined;
export function notice(message: string, stays = false) {
  area ??= document.body.appendChild(el('div', { className: 'web-notices' }));
  area.setAttribute('role', 'status');
  const line = area.appendChild(el('p', {}, message));
  const close = (after = 0) => { setTimeout(() => line.remove(), after); };
  if (!stays) close(4000);
  return { update: (next: string) => { line.textContent = next; }, close };
}

let asking: Promise<boolean> | undefined;
/** Commands that wait at the same time share one question. */
export const askPassword = () => asking ??= modal<boolean>(text('confirmTitle'), false, done => {
  const field = el('input', { type: 'password', autocomplete: 'current-password', required: true });
  const problem = el('p', { className: 'web-problem' }); problem.setAttribute('role', 'alert');
  const form = el('form', {}, el('p', {}, text('confirmText')), el('label', {}, text('password'), field), problem,
    el('div', { className: 'confirm-actions' }, button(text('cancel'), () => done(false)), el('button', { type: 'submit', className: 'action-button web-main' }, text('ok'))));
  form.onsubmit = event => {
    event.preventDefault();
    post('/api/confirm', { password: field.value }).then(() => done(true), error => {
      problem.textContent = error instanceof Refused && error.word === 'wait' ? text('tooMany') : error instanceof Refused && error.word === 'password' ? text('wrongPassword') : text('offline');
      field.select();
    });
  };
  return [form];
}).finally(() => { asking = undefined; });

/** True: reload and take what the other window saved. */
export const askChanged = () => modal<boolean>(text('changedTitle'), false, done => [
  el('p', {}, text('changedText')),
  el('div', { className: 'confirm-actions' }, button(text('keepMine'), () => done(false)), button(text('reload'), () => done(true), true)),
]);

const join = (folder: string, name: string) => { const mark = folder.includes('\\') ? '\\' : '/'; return folder.endsWith(mark) ? folder + name : folder + mark + name; };
const size = (bytes: number) => bytes < 1024 ? `${bytes} B` : bytes < 1 << 20 ? `${(bytes / 1024).toFixed(0)} KB` : bytes < 1 << 30 ? `${(bytes / (1 << 20)).toFixed(1)} MB` : `${(bytes / (1 << 30)).toFixed(2)} GB`;
const KINDS: Record<string, TextKey> = { input: 'input', output: 'output', models: 'models', projects: 'projects', environments: 'environments' };

/** Walks the approved folders. `onplace` hears where the person is, `onfile` what was clicked. */
function browser(endings: string[], onplace: (folder: string | null, entries: Entry[]) => void, onfile?: (path: string) => void) {
  const where = el('p', { className: 'web-place' }), list = el('ul', { className: 'web-entries' });
  const box = el('div', { className: 'web-browser' }, where, list);
  const picked = new Set<string>();
  let turn = 0;
  const row = (label: string, detail: string, act: () => void, file = false) => {
    const line = el('button', { type: 'button', onclick: act }, el('span', {}, label), el('small', {}, detail));
    line.dataset.kind = file ? 'file' : 'folder';
    list.append(el('li', {}, line));
    return line;
  };
  const roots = async () => {
    const own = ++turn;
    const { folders, environments } = await (await post('/api/folders', {})).json() as { folders: { kind: string; path: string }[]; environments: string };
    if (own !== turn) return;
    where.textContent = text('folders'); list.replaceChildren(); picked.clear(); onplace(null, []);
    for (const { kind, path } of [...folders, ...(onfile ? [] : [{ kind: 'environments', path: environments }])]) row(KINDS[kind] ? text(KINDS[kind]) : path.split(/[\\/]/).at(-1) || path, path, () => { void go(path, [path]); });
  };
  const go = async (folder: string, trail: string[]): Promise<void> => {
    const own = ++turn;
    let found: { entries: Entry[]; more: boolean };
    try { found = await (await post('/api/folders', { path: folder })).json() as typeof found; }
    catch { if (own === turn) await roots(); return; }
    if (own !== turn) return;
    where.textContent = folder; list.replaceChildren(); picked.clear(); onplace(folder, found.entries);
    row(`‹ ${text('up')}`, '', () => { const back = trail.slice(0, -1); void (back.length ? go(back.at(-1)!, back) : roots()); });
    let shown = 0;
    for (const entry of found.entries) {
      const path = join(folder, entry.name);
      if (entry.folder) { shown++; row(entry.name, '', () => { void go(path, [...trail, path]); }); continue; }
      if (!onfile || (endings.length && !endings.includes('*') && !endings.includes(entry.name.split('.').at(-1)!.toLowerCase()))) continue;
      shown++;
      const line = row(entry.name, size(entry.size), () => { if (!picked.delete(path)) picked.add(path); line.setAttribute('aria-pressed', String(picked.has(path))); onfile(path); }, true);
      line.setAttribute('aria-pressed', 'false');
    }
    if (!shown) list.append(el('li', { className: 'web-empty' }, text('empty')));
    if (found.more) list.append(el('li', { className: 'web-empty' }, text('more')));
  };
  const start = (folder: string | null) => { void (folder ? go(folder, [folder]) : roots()).catch(() => { where.textContent = text('offline'); }); };
  return { box, start, picked };
}

const shown = new Map<string, AbortController>();
/** Answered elsewhere or given up by the server. */
export const closeStaleDialogs = (open: string[]) => { for (const [id, control] of shown) if (!open.includes(id)) control.abort(); };

/** Asks what a command on the server wants to know. A refused answer leaves the question open. */
export function showDialog({ id, question, download }: Asked): void {
  if (shown.has(id)) return;
  const control = new AbortController();
  let settled = false;
  shown.set(id, control);
  void modal<void>(question.title || text(question.kind === 'folder' ? 'chooseFolder' : question.kind === 'save' ? 'saveTitle' : 'chooseFile'), undefined, done => {
    const problem = el('p', { className: 'web-problem' }); problem.setAttribute('role', 'alert');
    const reply = (answer: unknown) => { problem.textContent = ''; post(`/api/dialog/${id}`, answer).then(() => { settled = true; done(); }, error => {
      if (error instanceof Refused && error.status === 404) { settled = true; done(); } else problem.textContent = text(error instanceof Refused ? 'answerRefused' : 'offline');
    }); };
    const cancel = button(text(question.kind === 'confirm' ? 'no' : 'cancel'), () => reply('cancel'));
    control.signal.addEventListener('abort', () => { settled = true; done(); });
    if (question.kind === 'confirm') return [el('p', {}, question.text), problem, el('div', { className: 'confirm-actions' }, cancel, button(text('yes'), () => reply('yes'), true))];

    const endings = question.filters.flatMap(filter => filter.endings.map(ending => ending.toLowerCase()));
    let place: string | null = null, names: string[] = [];
    if (question.kind === 'folder') {
      const use = button(text('useFolder'), () => { if (place) reply({ paths: [place] }); }, true);
      const files = browser([], folder => { place = folder; use.disabled = !folder; });
      use.disabled = true; files.start(question.folder);
      return [files.box, problem, el('div', { className: 'confirm-actions' }, cancel, use)];
    }
    if (question.kind === 'save') {
      const name = el('input', { type: 'text', value: question.name, required: true });
      const save = button(text('toServer'), () => {
        if (!place || !name.value.trim()) return;
        if (names.includes(name.value.trim()) && !confirm(text('exists'))) return;
        reply({ save: { folder: place, name: name.value.trim() } });
      }, !download);
      const files = browser([], (folder, entries) => { place = folder; save.disabled = !folder; names = entries.filter(entry => !entry.folder).map(entry => entry.name); });
      save.disabled = true; files.start(question.folder);
      return [el('label', {}, text('fileName'), name), files.box, problem, el('div', { className: 'confirm-actions' }, cancel, save,
        download && button(text('toDevice'), () => { if (name.value.trim()) reply({ download: { name: name.value.trim() } }); }, true))];
    }
    const several = question.kind === 'files';
    const use = button(text('useFiles'), () => { reply({ paths: [...files.picked] }); }, true);
    use.hidden = !several; use.disabled = true;
    const files = browser(endings, () => { use.disabled = true; }, path => { if (several) use.disabled = !files.picked.size; else reply({ paths: [path] }); });
    const device = el('input', { type: 'file', multiple: several, hidden: true, accept: endings.includes('*') ? '' : endings.map(ending => `.${ending}`).join(',') });
    const send = button(text('fromDevice'), () => device.click());
    device.onchange = () => {
      const chosen = [...device.files ?? []];
      if (!chosen.length) return;
      send.disabled = true;
      void (async () => {
        try {
          const paths: string[] = [];
          for (const file of chosen) paths.push(await upload(file, part => { send.textContent = `${text('uploading')} ${Math.round(part * 100)}%`; }, control.signal));
          reply({ paths });
        } catch { problem.textContent = text('uploadFailed'); }
        finally { send.disabled = false; send.textContent = text('fromDevice'); device.value = ''; }
      })();
    };
    files.start(question.folder);
    return [files.box, problem, device, el('div', { className: 'confirm-actions' }, cancel, send, use)];
  }, control.signal).then(() => { shown.delete(id); if (!settled) void post(`/api/dialog/${id}`, 'cancel').catch(() => {}); });
}
