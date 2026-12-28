import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import texts from './texts.json';

class Source {
  static OPEN = 1; static CLOSED = 2; static last: Source;
  readyState = 1; onmessage?: (e: { data: string }) => void; onerror?: () => void;
  constructor(readonly url: string) { Source.last = this; queueMicrotask(() => this.send('ready', null)); }
  send(event: string, payload: unknown) { this.onmessage?.({ data: JSON.stringify({ event, payload }) }); }
}
type Call = { path: string; body: unknown; page: string | null };
let calls: Call[];
/** Answers in order; the last one repeats. */
function server(...answers: [number, unknown][]) {
  calls = [];
  vi.stubGlobal('fetch', vi.fn((path: string, init: RequestInit = {}) => {
    calls.push({ path, body: init.body ? JSON.parse(String(init.body)) : undefined, page: new Headers(init.headers).get('x-deas-page') });
    const [status, body] = answers.length > 1 ? answers.shift()! : answers[0];
    return Promise.resolve(new Response(status === 204 ? null : JSON.stringify(body), { status }));
  }));
}
const dialog = () => vi.waitFor(() => { const box = document.querySelector<HTMLDialogElement>('dialog.web-dialog'); if (!box) throw new Error('no dialog'); return box; });
const press = (box: HTMLElement, label: string) => [...box.querySelectorAll('button')].find(b => b.textContent === label)!.click();
const own = { set: Storage.prototype.setItem, remove: Storage.prototype.removeItem, clear: Storage.prototype.clear };

beforeEach(() => {
  vi.resetModules();
  vi.stubGlobal('EventSource', Source);
  HTMLDialogElement.prototype.showModal = function () { this.open = true; };
  HTMLDialogElement.prototype.close = function () { this.open = false; };
  localStorage.clear(); localStorage.setItem('deas.locale.v1', 'en');
  // core.ts marks the page once; a fresh module must be able to do it again.
  const define = Object.defineProperty.bind(Object);
  vi.spyOn(Object, 'defineProperty').mockImplementation((target, key, what) => key === '__TAURI_INTERNALS__' ? target : define(target, key, what));
});
afterEach(() => {
  vi.useRealTimers(); vi.unstubAllGlobals(); document.body.replaceChildren();
  Object.assign(Storage.prototype, { setItem: own.set, removeItem: own.remove, clear: own.clear });
});

describe('commands', () => {
  it('sends arguments and the page, and answers with the value', async () => {
    server([200, { value: [1] }]);
    const { invoke } = await import('./core');
    expect(await invoke('native_x', { path: '/a' })).toEqual([1]);
    expect(calls).toEqual([{ path: '/api/command/native_x', body: { path: '/a' }, page: expect.stringMatching(/^[a-z0-9]+$/) }]);
  });
  it('fetches a slow answer once it is announced, without sending the command again', async () => {
    server([202, { call: 'c1' }], [200, { value: 'done' }], [202, { call: 'c2' }], [200, { value: 'early' }]);
    const { invoke } = await import('./core');
    const running = invoke('native_x');
    await vi.waitFor(() => expect(calls).toHaveLength(1));
    await new Promise(done => setTimeout(done, 50));
    expect(calls).toHaveLength(1);
    Source.last.send('answered', { call: 'c1' });
    expect(await running).toBe('done');
    // The announcement may even be faster than the first answer.
    Source.last.send('answered', { call: 'c2' });
    expect(await invoke('native_y')).toBe('early');
    expect(calls.map(c => c.path)).toEqual(['/api/command/native_x', '/api/call/c1', '/api/command/native_y', '/api/call/c2']);
  });
  it('lets previews take turns without holding up anything else', async () => {
    let open = 0, most = 0; const finish: (() => void)[] = [];
    vi.stubGlobal('fetch', vi.fn(async (path: string) => {
      if (path.endsWith('thumbnail')) { most = Math.max(most, ++open); await new Promise<void>(done => finish.push(done)); open--; }
      return new Response('{"value":1}');
    }));
    const { invoke } = await import('./core');
    const all = Array.from({ length: 20 }, () => invoke('native_media_thumbnail', { path: '/a' }));
    await vi.waitFor(() => expect(open).toBe(6));
    expect(await invoke('native_backend_status')).toBe(1);
    const ending = setInterval(() => finish.shift()?.(), 1);
    expect(await Promise.all(all)).toHaveLength(20); clearInterval(ending);
    expect(most).toBe(6);
  });
  it('tries again when the server was busy, but not for other refusals', async () => {
    server([503, { error: 'busy' }], [200, { value: 3 }]);
    const { invoke } = await import('./core');
    expect(await invoke('native_x')).toBe(3);
    expect(calls).toHaveLength(2);
  });
  it('asks by itself when the announcement got lost', async () => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
    server([202, { call: 'c1' }], [200, { value: 1 }]);
    const { invoke } = await import('./core');
    const running = invoke('native_x');
    await vi.advanceTimersByTimeAsync(3100);
    expect(await running).toBe(1);
  });
  it('passes on the error of a command unchanged and explains a refusal', async () => {
    const { invoke } = await import('./core');
    server([422, { error: 'command', detail: 'boom' }]);
    await expect(invoke('native_x')).rejects.toBe('boom');
    server([403, { error: 'backend' }]);
    await expect(invoke('native_x')).rejects.toMatch(/^BACKEND_UNAVAILABLE:/);
    server([403, { error: 'refused', reason: 'desktopOnly' }]);
    await expect(invoke('native_x')).rejects.toBe(texts.en.desktopOnly);
  });
  it('asks for the password and then repeats the command', async () => {
    server([403, { error: 'confirm' }], [204, null], [200, { value: 7 }]);
    const { invoke } = await import('./core');
    const running = invoke('native_x', { a: 1 });
    const box = await dialog();
    box.querySelector('input')!.value = 'secret';
    box.querySelector('form')!.dispatchEvent(new Event('submit', { cancelable: true }));
    expect(await running).toBe(7);
    expect(calls.map(c => [c.path, c.body])).toEqual([['/api/command/native_x', { a: 1 }], ['/api/confirm', { password: 'secret' }], ['/api/command/native_x', { a: 1 }]]);
    expect(document.querySelector('dialog')).toBeNull();
  });
  it('gives up when the password question is cancelled', async () => {
    server([403, { error: 'confirm' }]);
    const { invoke } = await import('./core');
    const running = invoke('native_x');
    press(await dialog(), texts.en.cancel);
    await expect(running).rejects.toBe(texts.en.cancelled);
    expect(calls).toHaveLength(1);
  });
  it('streams parts of an answer to their channel only', async () => {
    const { Channel, invoke } = await import('./core');
    const channel = new Channel<string>(), parts: string[] = [];
    channel.onmessage = part => parts.push(part);
    calls = [];
    vi.stubGlobal('fetch', vi.fn((_: string, init: RequestInit) => {
      expect(JSON.parse(String(init.body))).toEqual({ onEvent: channel.id });
      Source.last.send('channel', { id: channel.id, part: 'a' }); Source.last.send('channel', { id: 'other', part: 'b' });
      return Promise.resolve(new Response('{"value":null}'));
    }));
    await invoke('native_chat_send', { onEvent: channel });
    expect(parts).toEqual(['a']);
  });
  it('builds file addresses and opens only web pages', async () => {
    server([200, {}]);
    const opened = vi.fn(); vi.stubGlobal('open', opened);
    const { convertFileSrc, invoke } = await import('./core');
    expect(convertFileSrc('/a b/ü&.png')).toBe('/api/file?path=%2Fa%20b%2F%C3%BC%26.png');
    await invoke('native_open_web_page', { url: 'https://example.com/x' });
    expect(opened).toHaveBeenCalledWith('https://example.com/x', '_blank', 'noopener,noreferrer');
    await expect(invoke('native_open_web_page', { url: 'javascript:alert(1)' })).rejects.toBeTruthy();
    expect(opened).toHaveBeenCalledTimes(1); expect(calls).toEqual([]);
  });
});

describe('shared settings', () => {
  const entries = { 'deas.pref.x': { value: '1', number: 4 }, 'deas.pref.gone': { value: null, number: 2 } };
  const pause = () => new Promise(done => setTimeout(done, 450));

  it('takes the state of the server and leaves foreign entries alone', async () => {
    localStorage.setItem('deas.pref.old', 'x'); localStorage.setItem('foreign', 'y');
    server([200, { entries }]);
    await (await import('./shared')).load();
    expect({ ...localStorage }).toEqual({ foreign: 'y', 'deas.pref.x': '1' });
  });
  it('sends changes with the number it knows, and nothing else', async () => {
    server([200, { entries }], [200, { done: { 'deas.pref.x': { value: '2', number: 5 } }, late: {} }]);
    await (await import('./shared')).load();
    localStorage.setItem('deas.pref.x', '1'); localStorage.setItem('foreign', 'z'); await pause();
    expect(calls).toHaveLength(1);
    localStorage.setItem('deas.pref.x', '2'); localStorage.removeItem('deas.pref.y'); await pause();
    localStorage.removeItem('deas.pref.x'); await pause();
    expect(calls.slice(1).map(c => c.body)).toEqual([[{ key: 'deas.pref.x', value: '2', number: 4 }], [{ key: 'deas.pref.x', value: null, number: 5 }]]);
  });
  it('asks when another window was faster, and overwrites only on request', async () => {
    server([200, { entries }], [200, { done: {}, late: { 'deas.pref.x': { value: 'theirs', number: 9 } } }], [200, { done: { 'deas.pref.x': { value: 'mine', number: 10 } }, late: {} }]);
    await (await import('./shared')).load();
    localStorage.setItem('deas.pref.x', 'mine');
    const box = await dialog();
    expect(calls).toHaveLength(2);
    press(box, texts.en.keepMine); await pause();
    expect(calls[2].body).toEqual([{ key: 'deas.pref.x', value: 'mine', number: 9 }]);
  });
  it('keeps a change while the server is away', async () => {
    server([200, { entries }], [500, { error: 'write' }], [200, { done: {}, late: {} }]);
    await (await import('./shared')).load();
    localStorage.setItem('deas.pref.x', '2'); await pause();
    localStorage.setItem('deas.pref.z', '3'); await pause();
    expect(calls[2].body).toEqual([{ key: 'deas.pref.x', value: '2', number: 4 }, { key: 'deas.pref.z', value: '3', number: 0 }]);
  });
});

describe('the rest of the host', () => {
  it('sends a large file in pieces, each after the other', async () => {
    const sent: [string, number][] = [];
    class Request { upload = {}; status = 200; responseText = ''; onload?: () => void; address = ''; open(_: string, address: string) { this.address = address; } setRequestHeader() {} send(body: Blob) { sent.push([this.address, body.size]); this.responseText = '{"path":"/u/a.mp4","to":"id"}'; queueMicrotask(() => this.onload?.()); } }
    vi.stubGlobal('XMLHttpRequest', Request);
    const { PIECE, upload } = await import('./transport');
    const file = (size: number) => ({ name: 'a.mp4', size, slice: (from: number, to: number) => ({ size: Math.min(size, to) - from }) }) as unknown as File;
    expect(await upload(file(PIECE * 2 + 5))).toBe('/u/a.mp4');
    expect(sent).toEqual([['/api/upload/a.mp4', PIECE], [`/api/upload/a.mp4?to=id&at=${PIECE}`, PIECE], [`/api/upload/a.mp4?to=id&at=${PIECE * 2}`, 5]]);
    sent.length = 0; await upload(file(0)); expect(sent).toEqual([['/api/upload/a.mp4', 0]]);
  });
  it('has every text in every language', () => {
    for (const [name, own] of Object.entries(texts)) {
      expect(Object.keys(own), name).toEqual(Object.keys(texts.en));
      expect(Object.values(own).every(text => text.trim()), name).toBe(true);
    }
  });
  it('delivers events until nobody listens', async () => {
    const [{ listen }, { connected }] = [await import('./event'), await import('./transport')];
    const heard = vi.fn(), stop = await listen('progress', heard);
    await connected();
    Source.last.send('progress', { done: 1 }); stop(); Source.last.send('progress', { done: 2 });
    expect(heard.mock.calls.map(([e]) => e.payload)).toEqual([{ done: 1 }]);
  });
  it('lets an unsaved draft hold the browser tab', async () => {
    const { getCurrentWindow } = await import('./window');
    const stop = await getCurrentWindow().onCloseRequested(event => event.preventDefault());
    const leave = () => { const event = new Event('beforeunload', { cancelable: true }); dispatchEvent(event); return event.defaultPrevented; };
    expect(leave()).toBe(true); stop(); expect(leave()).toBe(false);
  });
  it('answers a save dialog, and cancels it only when it was left', async () => {
    server([200, { folders: [], environments: '/e' }], [204, null]);
    const { showDialog } = await import('./dialogs');
    const question = { kind: 'save' as const, title: 'Save', text: '', filters: [], name: 'a.json', folder: null };
    showDialog({ id: 'one', download: true, question });
    press(await dialog(), texts.en.toDevice);
    await vi.waitFor(() => expect(document.querySelector('dialog')).toBeNull());
    expect(calls.filter(c => c.path.includes('dialog')).map(c => c.body)).toEqual([{ download: { name: 'a.json' } }]);
    showDialog({ id: 'two', download: true, question });
    (await dialog()).dispatchEvent(new Event('cancel', { cancelable: true }));
    await vi.waitFor(() => expect(calls.at(-1)).toMatchObject({ path: '/api/dialog/two', body: 'cancel' }));
  });
});
