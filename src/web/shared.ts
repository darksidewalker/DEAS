/**
 * Settings and drafts live in `localStorage`. In a browser that would tie them to one device, so the server keeps
 * them: loaded before the interface starts, and every change sent back. If another page changed the same entry in
 * the meantime, the person decides; nothing is overwritten silently.
 */
import { askChanged } from './dialogs';
import { on, page, post, request, Refused } from './transport';

type Entry = { value: string | null; number: number };
const numbers = new Map<string, number>();
const waiting = new Map<string, string | null>();
const mine = (key: string) => key.startsWith('deas');
let timer = 0, sending: Promise<void> | undefined, stopped = false;

const set = Storage.prototype.setItem, remove = Storage.prototype.removeItem, clear = Storage.prototype.clear;
const later = () => { clearTimeout(timer); timer = window.setTimeout(() => { void flush(); }, 400); };
const changed = (key: string, before: string | null, value: string | null) => { if (mine(key) && before !== value && !stopped) { waiting.set(key, value); later(); } };

function take() {
  const changes = [...waiting].map(([key, value]) => ({ key, value, number: numbers.get(key) ?? 0 }));
  waiting.clear();
  return changes;
}
async function send() {
  const changes = take();
  if (!changes.length) return;
  try {
    const { done, late } = await (await post('/api/shared', changes)).json() as { done: Record<string, Entry>; late: Record<string, Entry> };
    for (const [key, entry] of Object.entries(done)) numbers.set(key, entry.number);
    const keys = Object.keys(late);
    if (!keys.length) return;
    if (await askChanged()) { stopped = true; location.reload(); return; }
    // This page wins, knowingly: send again with the numbers it lost to.
    for (const key of keys) { numbers.set(key, late[key].number); if (!waiting.has(key)) waiting.set(key, localStorage.getItem(key)); }
    later();
  } catch (error) {
    // Kept for the next try, unless something newer is already waiting.
    for (const { key, value } of changes) if (!waiting.has(key)) waiting.set(key, value);
    if (!(error instanceof Refused)) { clearTimeout(timer); timer = window.setTimeout(() => { void flush(); }, 5000); }
  }
}
/** One request at a time: a second one would still carry the old numbers. */
export async function flush(): Promise<void> {
  if (sending) { await sending; }
  sending = send().finally(() => { sending = undefined; });
  await sending;
}

export async function load(): Promise<void> {
  const { entries } = await (await request('/api/shared')).json() as { entries: Record<string, Entry> };
  for (const key of Object.keys(localStorage)) if (mine(key)) remove.call(localStorage, key);
  for (const [key, entry] of Object.entries(entries)) {
    numbers.set(key, entry.number);
    if (entry.value !== null) set.call(localStorage, key, entry.value);
  }
  Storage.prototype.setItem = function (key: string, value: string) { const before = this.getItem(key); set.call(this, key, value); if (this === localStorage) changed(String(key), before, String(value)); };
  Storage.prototype.removeItem = function (key: string) { const before = this.getItem(key); remove.call(this, key); if (this === localStorage) changed(String(key), before, null); };
  Storage.prototype.clear = function () { const keys = this === localStorage ? Object.keys(this) : []; const before = new Map(keys.map(key => [key, this.getItem(key)])); clear.call(this); for (const key of keys) changed(key, before.get(key) ?? null, null); };
  // The last keystrokes before the page goes. The browser allows only a small body here.
  addEventListener('pagehide', () => {
    if (stopped || !waiting.size) return;
    const body = JSON.stringify(take());
    if (body.length < 60_000) void fetch('/api/shared', { method: 'POST', body, keepalive: true, headers: { 'x-deas-page': page } });
  });
  on('ready', () => { if (waiting.size) later(); });
}
