import { closeStaleDialogs, showDialog } from './dialogs';
import { load } from './shared';
import { on, page, request } from './transport';
import './web.css';

on('dialog', payload => showDialog(payload as Parameters<typeof showDialog>[0]));
// A question may have been sent while the connection was gone, and an answered one may still be shown.
on('ready', () => { void request(`/api/dialogs?page=${page}`).then(r => r.json()).then((open: Parameters<typeof showDialog>[0][]) => { closeStaleDialogs(open.map(o => o.id)); open.forEach(showDialog); }, () => {}); });

const start = async () => { await load(); await import('../main'); };
start().catch(() => {
  const note = document.createElement('p');
  note.className = 'web-start-error'; note.setAttribute('role', 'alert');
  note.textContent = 'DEAS could not load its settings from the server. Reload this page.';
  document.getElementById('root')?.append(note);
});
