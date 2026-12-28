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

/** Sends a file of this device and answers with its path on the server. */
export function upload(file: File, progress?: (part: number) => void, signal?: AbortSignal): Promise<string> {
  return new Promise((resolve, reject) => {
    const send = new XMLHttpRequest();
    send.open('POST', `/api/upload/${encodeURIComponent(file.name || 'file')}`);
    send.setRequestHeader('x-deas-page', page);
    send.upload.onprogress = event => { if (event.lengthComputable) progress?.(event.loaded / event.total); };
    send.onload = () => {
      const body = (() => { try { return JSON.parse(send.responseText) as Payload; } catch { return {}; } })();
      if (send.status === 200) resolve(String(body.path));
      else { if (send.status === 401) toLogin(); reject(new Refused(send.status, String(body.error ?? send.status), body)); }
    };
    send.onerror = () => reject(new Error('network'));
    send.onabort = () => reject(new DOMException('cancelled', 'AbortError'));
    signal?.addEventListener('abort', () => send.abort());
    send.send(file);
  });
}
