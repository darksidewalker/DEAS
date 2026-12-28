/**
 * The interface in a browser (PLAN B-01c): commands, events and files over HTTP instead of Tauri.
 * `vite build --mode server` puts the modules of this folder in place of `@tauri-apps/api/*`, so the rest of
 * the interface is the same source for both hosts.
 */
export type Payload = Record<string, unknown>;

/** Tabs share the login but not dialogs and streamed answers. */
export const page = crypto.getRandomValues(new Uint32Array(4)).reduce((text, part) => text + part.toString(36), '');

export class Refused extends Error {
  constructor(readonly status: number, readonly word: string, readonly body: Payload) { super(word); }
}
const toLogin = () => { location.assign('/login'); };

export async function request(path: string, init: RequestInit = {}): Promise<Response> {
  const response = await fetch(path, { ...init, headers: { ...init.headers, 'x-deas-page': page }, credentials: 'same-origin' });
  if (response.ok) return response;
  const body: Payload = await response.json().catch(() => ({}));
  if (response.status === 401) toLogin();
  throw new Refused(response.status, String(body.error ?? response.status), body);
}
export const post = (path: string, body: unknown) => request(path, { method: 'POST', body: JSON.stringify(body), headers: { 'content-type': 'application/json' } });

type Listener = (payload: unknown) => void;
const listeners = new Map<string, Set<Listener>>();
export function on(event: string, listener: Listener): () => void {
  const own = listeners.get(event) ?? new Set<Listener>();
  listeners.set(event, own.add(listener));
  return () => { own.delete(listener); };
}
const tell = (event: string, payload: unknown) => { for (const listener of [...listeners.get(event) ?? []]) listener(payload); };

let source: EventSource | undefined;
/** Resolves once the server knows this page; dialogs and streams would otherwise go nowhere. */
export const connected = (): Promise<void> => new Promise(resolve => {
  if (source && source.readyState === EventSource.OPEN) { resolve(); return; }
  const stop = on('ready', () => { stop(); resolve(); });
  if (!source) connect();
});
function connect() {
  source = new EventSource(`/api/events?page=${page}`);
  source.onmessage = message => { const { event, payload } = JSON.parse(message.data) as { event: string; payload: unknown }; tell(event, payload); };
  source.onerror = () => {
    // The browser reconnects by itself unless the server refused, for example because the session ended.
    if (source?.readyState !== EventSource.CLOSED) return;
    source = undefined;
    setTimeout(() => { void request('/api/session').then(connect, error => { if (!(error instanceof Refused)) setTimeout(connect, 5000); }); }, 1000);
  };
}

export const fileUrl = (path: string, download = false) => `/api/file?path=${encodeURIComponent(path)}${download ? '&download=true' : ''}`;
export function download(path: string) {
  const link = document.createElement('a');
  link.href = fileUrl(path, true); link.download = '';
  document.body.append(link); link.click(); link.remove();
}

/** Proxies such as Cloudflare refuse requests above 100 MB. */
export const PIECE = 32 << 20;

function send(address: string, body: Blob, progress: (sent: number) => void, signal?: AbortSignal): Promise<Payload> {
  return new Promise((resolve, reject) => {
    const request = new XMLHttpRequest();
    request.open('POST', address);
    request.setRequestHeader('x-deas-page', page);
    request.upload.onprogress = event => progress(event.loaded);
    request.onload = () => {
      const answer = (() => { try { return JSON.parse(request.responseText) as Payload; } catch { return {}; } })();
      if (request.status === 200) resolve(answer);
      else { if (request.status === 401) toLogin(); reject(new Refused(request.status, String(answer.error ?? request.status), answer)); }
    };
    request.onerror = () => reject(new Error('network'));
    request.onabort = () => reject(new DOMException('cancelled', 'AbortError'));
    signal?.addEventListener('abort', () => request.abort());
    request.send(body);
  });
}
/** Sends a file of this device, large ones in pieces, and answers with its path on the server. */
export async function upload(file: File, progress?: (part: number) => void, signal?: AbortSignal): Promise<string> {
  const address = `/api/upload/${encodeURIComponent(file.name || 'file')}`;
  let at = 0, to = '', path = '';
  do {
    signal?.throwIfAborted();
    const start = at, piece = file.slice(at, at + PIECE);
    const answer = await send(to ? `${address}?to=${to}&at=${at}` : address, piece, sent => progress?.(Math.min(1, (start + sent) / (file.size || 1))), signal);
    at += piece.size; to = String(answer.to); path = String(answer.path);
  } while (at < file.size);
  return path;
}
