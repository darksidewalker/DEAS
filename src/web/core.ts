/** Stands in for `@tauri-apps/api/core`. */
import { askPassword, notice } from './dialogs';
import { text } from './texts';
import { connected, download, fileUrl, on, post, Refused, request, type Payload } from './transport';

export const isTauri = () => true;
export const convertFileSrc = (path: string) => fileUrl(path);

let channels = 0;
const open = new Map<string, Channel<unknown>>();
export class Channel<T = unknown> {
  readonly id = `c${++channels}`;
  onmessage: (part: T) => void = () => {};
}
on('channel', payload => { const { id, part } = payload as { id: string; part: unknown }; open.get(id)?.onmessage(part); });

const web = (address: string) => { window.open(address, '_blank', 'noopener,noreferrer'); return Promise.resolve(null); };
const TOKEN_PAGES: Record<string, string> = { huggingface: 'https://huggingface.co/settings/tokens', civitai: 'https://civitai.com/user/account', github: 'https://github.com/settings/tokens' };
const civitai = (nsfw: unknown) => nsfw ? 'https://civitai.red' : 'https://civitai.com';
/** What the desktop does with a window or a program of its own, this page does itself. */
const here: Record<string, (args: Payload) => Promise<unknown>> = {
  native_startup_phase: () => Promise.resolve(null),
  native_startup_ready: () => Promise.resolve(null),
  native_window_read: () => Promise.resolve('maximized'),
  native_open_web_page: args => /^https?:\/\//.test(String(args.url)) ? web(String(args.url)) : Promise.reject('Invalid address'),
  native_open_token_page: args => TOKEN_PAGES[String(args.providerId)] ? web(TOKEN_PAGES[String(args.providerId)]) : Promise.reject('Unknown provider'),
  native_open_repo: () => web('https://github.com/darksidewalker/DEAS'),
  native_open_releases: () => web('https://github.com/darksidewalker/DEAS/releases'),
  native_open_civitai_model: args => web(`${civitai(args.nsfw)}/models/${Number(args.modelId)}?modelVersionId=${Number(args.versionId)}`),
  native_open_civitai_creator: args => web(`${civitai(args.nsfw)}/user/${encodeURIComponent(String(args.username))}`),
  // The server is updated by replacing it.
  native_app_update: () => Promise.resolve(false),
  // There is no file manager here; the file itself is what the person is after.
  native_media_reveal: args => { download(String(args.path)); return Promise.resolve(null); },
};

const pause = (ms: number) => new Promise(done => setTimeout(done, ms));
/** An answer that takes longer is fetched in several requests. The command itself is sent once. */
async function answer(first: Response): Promise<unknown> {
  let body = await first.json() as Payload;
  let status = first.status, misses = 0;
  while (status === 202) {
    try {
      const next = await request(`/api/call/${String(body.call)}`, { method: 'POST' });
      status = next.status; body = await next.json() as Payload; misses = 0;
    } catch (error) {
      if (error instanceof Refused || ++misses > 30) throw error;
      await pause(Math.min(1000 * misses, 5000));
    }
  }
  return body.value;
}

function refusal(error: unknown): unknown {
  if (!(error instanceof Refused)) return text('offline');
  // The command's own error, exactly as the desktop app passes it on.
  if (error.word === 'command') return error.body.detail;
  if (error.word === 'refused') return text(error.body.reason === 'desktopOnly' ? 'desktopOnly' : 'notAllowed');
  // The interface knows this code from the desktop and clears it once the backend answers.
  if (error.word === 'backend') return `BACKEND_UNAVAILABLE: ${text('backend')}`;
  const known = ({ path: 'outside', address: 'address', environment: 'environment', busy: 'busy', keyForOtherAddress: 'otherAddress' } as const)[error.word];
  return known ? text(known) : `${text('failed')} (${error.word})`;
}

export async function invoke<T = unknown>(command: string, args: Payload = {}): Promise<T> {
  if (here[command]) return await here[command](args) as T;
  const used: string[] = [];
  const sent = Object.fromEntries(Object.entries(args).map(([name, value]) => {
    if (!(value instanceof Channel)) return [name, value];
    open.set(value.id, value); used.push(value.id);
    return [name, value.id];
  }));
  try {
    await connected();
    for (;;) {
      try { return await answer(await post(`/api/command/${command}`, sent)) as T; }
      catch (error) {
        if (!(error instanceof Refused) || error.word !== 'confirm') throw refusal(error);
        if (!await askPassword()) throw text('cancelled');
      }
    }
  } finally { for (const id of used) open.delete(id); }
}

on('download', payload => { download((payload as { path: string }).path); notice(text('downloading')); });
// Parts of the interface ask for this instead of `isTauri`.
Object.defineProperty(window, '__TAURI_INTERNALS__', { value: Object.freeze({}) });
