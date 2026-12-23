// The state of the page: what the backend streams, what the user chose, and the actions.

import { bytes, count, h, hideTip, morph, showTip } from './dom.js';
import { settle } from './island.js';
import { dressManual, readPlaces } from './manual.js';
import { SIZE } from './pager.js';
import { forget } from './reply.js';
import { changeOf } from './tailnet.js';
import { record } from './traffic.js';
import * as settings from './settings.js';
import { TOOLS, VIEWS, blockedRows, drawer, fileKey, findWait, live, locateForm, path, render, toolOf, waitKey, views } from './views.js';
import * as workflow from './workflow.js';

const S = {
  phase: 'connecting', facts: null, data: {}, offset: 0, paused: false, pausedAt: 0, waiting: {},
  view: 'home', page: '', detail: null, filter: '', server: '', tables: {}, marked: new Set(),
  history: false, unfinished: false, eventGroup: '', allProblems: false,
  locate: { server: '', config: '', paths: {}, busy: false, error: '', done: '', guessed: false },
  late: new Map(), lost: false, lostAt: 0,
  traffic: {}, trafficOf: '', trafficColors: {},
  files: { data: null, error: '', grouped: false, within: null, asked: '' }, file: null,
  console: { node: '', request: 'INFO', args: '', log: [], busy: false },
  tailnet: { data: null, error: '', at: 0, busy: false, capio: false },
  workflow: workflow.begin(), settings: settings.begin(), menu: false,
  theme: localStorage.getItem('theme') || 'system',
};
let token = sessionStorage.getItem('token') || '';
let dialog = null; // what draws the open dialog, when it changes with the state

const el = (id) => document.getElementById(id);

// ---- the backend

class Refused extends Error {}

async function call(name, body, query, method = 'POST') {
  const given = { headers: { Authorization: `Bearer ${token}` } };
  if (body !== undefined) {
    given.method = method;
    given.headers['Content-Type'] = 'application/json';
    given.body = JSON.stringify(body);
  }
  let response;
  try {
    response = await fetch(`/api/${name}${query ? `?${new URLSearchParams(query)}` : ''}`, given);
  } catch {
    throw new Error('No reply from capio-tools. Is it running?');
  }
  if (response.status === 401) {
    logOut();
    throw new Refused('The access token is no longer valid.');
  }
  const text = await response.text();
  let answer;
  try { answer = JSON.parse(text); } catch { answer = { error: text }; }
  if (!response.ok) throw new Error(answer.error || `The request failed (${response.status}).`);
  return answer;
}

function logOut() {
  if (S.phase === 'login') return;
  S.loginError = token ? 'This token is not valid. capio-tools makes a new one each time it starts.' : '';
  S.phase = 'login';
  token = '';
  sessionStorage.removeItem('token');
  draw();
}

let run = 0;

// Follow the stream for as long as the page is open.
async function follow() {
  const mine = ++run;
  let pause = 500;
  while (mine === run && token) {
    const abort = new AbortController();
    let heard = Date.now();
    const watch = setInterval(() => Date.now() - heard > 15000 && abort.abort(), 2000);
    try {
      S.facts = await call('facts');
      if (S.facts.manual) readPlaces().then(draw, () => {}); // without it there are fewer links
      const response = await fetch('/api/stream', { headers: { Authorization: `Bearer ${token}` }, signal: abort.signal });
      if (!response.ok) throw new Error('no stream');
      const reader = response.body.pipeThrough(new TextDecoderStream()).getReader();
      readTraffic();
      let text = '';
      for (;;) {
        const { value, done } = await reader.read();
        if (done || mine !== run) break;
        heard = Date.now();
        text += value;
        let end;
        while ((end = text.indexOf('\n\n')) >= 0) {
          const line = text.slice(0, end);
          text = text.slice(end + 2);
          if (line.startsWith('data: ')) receive(JSON.parse(line.slice(6)));
        }
        pause = 500;
      }
      if (mine !== run) reader.cancel();
    } catch (error) {
      if (error instanceof Refused) break;
    } finally {
      clearInterval(watch);
    }
    if (mine !== run || !token) break;
    if (S.phase !== 'lost') S.lostAt = Date.now();
    S.phase = 'lost';
    draw();
    await new Promise((resolve) => setTimeout(resolve, pause));
    pause = Math.min(pause * 2, 5000);
  }
}

function receive({ now_ms, ...sections }) {
  S.phase = 'live';
  if (S.paused) {
    Object.assign(S.waiting, sections);
    return;
  }
  S.offset = now_ms - Date.now();
  Object.assign(S.data, sections);
  if (sections.servers) record(S.traffic, sections.servers);
  judge();
  const waits = new Set((S.data.blocked || []).map(waitKey));
  for (const key of S.marked) if (!waits.has(key)) S.marked.delete(key);
  if (dialog?.name === 'locate' && dialog.nowhere && live(S).length) {
    closeDialog();
    say('Connected.', true);
  }
  if (S.data.status?.nowhere) guess();
  draw();
}

// The traffic since before the page was open. From here on the stream tells it.
async function readTraffic() {
  try {
    S.traffic = await call('traffic');
    record(S.traffic, S.data.servers || []);
    draw();
  } catch { /* the charts then start now */ }
}

// Which data is late. The backend tells how old it may be, from how often each server really
// answers. What was late counts as live again only after it was on time for a while.
const LIVE_AFTER = 10000;
const LOST_AFTER = 15000;

function judge() {
  const now = Date.now();
  S.lost = S.phase === 'lost' && now - S.lostAt > LOST_AFTER;
  if (S.paused) return;
  const status = S.data.status, all = new Map([['', status && [status.taken_ms, status.late_after_ms]]]);
  for (const s of S.data.servers || []) if (s.info) all.set(s.node, [s.answered_ms, s.late_after_ms]);
  for (const name of S.late.keys()) if (!all.has(name)) S.late.delete(name);
  for (const [name, given] of all) {
    if (!given?.[0]) continue;
    const it = S.late.get(name) || { late: false, since: 0 };
    S.late.set(name, it);
    if (now + S.offset - given[0] > (given[1] || Math.max(10000, S.facts.interval * 3000))) [it.late, it.since] = [true, now];
    else if (it.late && now - it.since > LIVE_AFTER) it.late = false;
  }
}

// The files are many: the backend searches and sorts them, and gives the page of them that shows.
// They are asked for again when the question changes, or the files or the waits do.
async function readFiles() {
  if (!S.data.files || S.phase !== 'live') return;
  const F = S.files, kept = S.tables.files ||= {};
  const changed = JSON.stringify([S.data.files.read, (S.data.blocked || []).map((w) => w.path)]);
  if (S.view === 'files') {
    const question = { text: S.filter, node: S.server, within: F.grouped ? null : F.within, uncommitted: S.unfinished, grouped: F.grouped, sort: kept.sort || 'path', down: Boolean(kept.down), page: kept.page || 1, size: kept.size || SIZE };
    const asked = JSON.stringify(question) + changed;
    if (asked !== F.asked) {
      F.asked = asked;
      try {
        const data = await call('files', question);
        if (asked !== F.asked) return; // another question came in the meantime
        [F.data, F.error, kept.page] = [data, '', data.page];
        question.page = data.page;
        F.asked = JSON.stringify(question) + changed;
      } catch (error) {
        if (asked === F.asked) F.error = error.message;
      }
      draw();
    }
  } else F.asked = '';
}

async function readFile() {
  if (S.detail?.[0] !== 'file' || S.phase !== 'live' || !S.data.files) return;
  const [, node, memory, path] = S.detail, key = fileKey({ node, memory, path });
  const asked = key + S.data.files.read;
  if (S.file?.asked === asked) return;
  S.file = { ...(S.file?.key === key ? S.file : {}), asked };
  try {
    const row = await call('file', undefined, { node, memory, path });
    if (S.file.asked === asked) S.file = { key, row, asked };
  } catch { /* it is asked again with the next list */ }
  draw();
}

// ---- drawing

let asked = false;

function draw() {
  if (asked) return;
  asked = true;
  requestAnimationFrame(() => {
    asked = false;
    paint();
  });
}

function paint() {
  readFiles();
  readFile();
  const app = el('app');
  const next = h('div', { id: 'app' }, render(S));
  morph(app, next);
  const side = el('drawer'), open = Boolean(S.detail && S.facts && S.data.status && !toolOf(S));
  side.hidden = !open;
  document.body.classList.toggle('with-drawer', open);
  if (open) morph(side, h('aside', { id: 'drawer', 'aria-label': 'Details' }, drawer(S)));
  if (dialog?.draw) morph(el('dialog').firstChild, dialog.draw());
  const running = S.data.status?.workflows[0], blocked = S.data.blocked?.length;
  document.title = `${blocked ? `(${blocked} blocked) ` : ''}${toolOf(S)?.[1] || running || 'capio-tools'}`;
  settle();
}

// the ages grow while nothing arrives
setInterval(() => {
  judge();
  if (document.hidden || S.paused) return;
  readTailnet();
  draw();
}, 1000);
document.addEventListener('visibilitychange', draw);

// The machines and the keys come from Headscale, and only while the view is open.
async function readTailnet(now) {
  const T = S.tailnet;
  if (S.phase !== 'live' || !S.facts?.tailnet || S.view !== 'tailnet') return;
  if (T.busy || (!now && Date.now() - T.at < 10000)) return;
  T.busy = true;
  try {
    [T.data, T.error] = [await call('tailnet'), ''];
  } catch (error) {
    T.error = error.message;
  }
  Object.assign(T, { busy: false, at: Date.now() });
  draw();
}

function say(text, ok) {
  const toast = h('div', { class: `toast ${ok ? 'good' : 'bad'}` }, h('span', null, text), h('button', { type: 'button', class: 'plain', 'data-do': 'close-toast', 'aria-label': 'Close the message' }, '✕'));
  el('toasts').append(toast);
  while (el('toasts').children.length > 4) el('toasts').firstChild.remove();
  setTimeout(() => toast.remove(), ok ? 6000 : 15000);
}

function applyTheme() {
  if (S.theme === 'system') delete document.documentElement.dataset.theme;
  else document.documentElement.dataset.theme = S.theme;
  dressManual(S.theme);
}

document.addEventListener('load', (event) => event.target.id === 'manual' && dressManual(S.theme), true);

// ---- where the page is: #/view, and ?detail for the drawer

function readPlace() {
  const [place, query] = location.hash.replace(/^#\/?/, '').split('?');
  const [view, ...page] = place.split('/');
  S.view = [...VIEWS, ...TOOLS].some(([id]) => id === view) ? view : 'home';
  // a page of the manual, by its file name: the address must not choose anything else to show
  S.page = view === 'manual' && /^(master\/)?\w+\.html$/.test(page.join('/')) ? page.join('/') : '';
  try {
    const detail = JSON.parse(new URLSearchParams(query).get('detail'));
    S.detail = Array.isArray(detail) ? detail : null;
  } catch {
    S.detail = null;
  }
  hideTip();
  readTailnet();
  writeFile();
  draw();
}

function go(view, detail) {
  const query = detail ? `?${new URLSearchParams({ detail: JSON.stringify(detail) })}` : '';
  location.hash = `#/${view}${query}`;
}

addEventListener('hashchange', () => (takeToken() ? begin() : readPlace()));

// The link that capio-tools prints ends with the token. It leaves the address bar at once.
function takeToken() {
  const found = location.hash.match(/^#token=([\w.~-]+)$/);
  if (!found) return false;
  token = found[1];
  sessionStorage.setItem('token', token);
  history.replaceState(null, '', '#/home');
  return true;
}

function begin() {
  S.phase = 'connecting';
  readPlace();
  if (token) {
    follow();
    writeFile();
  } else logOut();
  draw();
}

// ---- the files that the tools write

const FILES = {
  workflow: { name: 'workflow.yaml', begin: workflow.begin, keep: workflow.keep },
  settings: { name: 'capio.yaml', begin: settings.begin, keep: settings.keep },
};
let writing = 0;

// Have the backend check what the user chose and write the file, a moment after the last change.
async function writeFile(wait = 0) {
  const what = { 'capio-cl': 'workflow', configuration: 'settings' }[S.view], mine = ++writing;
  if (!what || !token) return;
  const it = S[what];
  await new Promise((resolve) => setTimeout(resolve, wait));
  if (mine !== writing) return;
  try {
    if (what === 'settings' && !it.options) {
      it.options = await call('tools/options');
      draw();
    }
    FILES[what].keep(it);
    const missing = what === 'workflow' && workflow.lacks(it.draft);
    if (missing) throw new Error(missing);
    const { yaml } = what === 'workflow' ? await call('tools/workflow', { text: JSON.stringify(workflow.toDocument(it.draft)) })
      : await call('tools/settings', it.values, undefined, 'PUT');
    if (mine === writing) [it.yaml, it.error] = [yaml, ''];
  } catch (error) {
    if (mine === writing) it.error = error.message;
  }
  draw();
}

// A step of the configuration, from its beginning.
function showStep(step) {
  Object.assign(S.settings, { step, search: '', more: false });
  paint();
  scrollTo(0, 0);
  el('step-title')?.focus({ preventScroll: true });
}

// The dialog that adds a file or a group, or changes the one with this id.
function editEntry(what, id, from) {
  const W = S.workflow;
  workflow.edit(W, what, id, from);
  const content = () => h('div', null, heading(workflow.entryTitle(W.editing)), workflow.entryForm(S));
  openDialog('entry', content(), { draw: content, firm: true });
  el('entry-name').focus();
}

// The field that has the focus keeps its text when the page is drawn: it is emptied here.
function emptySteps(field) {
  el(`steps-${field}`).value = S.workflow.editing.typed[field];
}

// Take what the dialog has, if CAPIO-CL accepts the workflow with it. What was wrong before does not
// keep the dialog open.
async function saveEntry() {
  const W = S.workflow, { editing } = W;
  workflow.settle(W);
  const draft = workflow.withEntry(W);
  Object.assign(editing, { busy: true, error: '' });
  draw();
  try {
    const missing = workflow.lacks(draft);
    if (missing) throw new Error(missing);
    await call('tools/workflow', { text: JSON.stringify(workflow.toDocument(draft)) });
  } catch (error) {
    if (error.message !== W.error) editing.error = error.message;
  }
  editing.busy = false;
  if (!editing.error && W.editing === editing && dialog?.name === 'entry') {
    W.draft = draft;
    closeDialog();
    writeFile();
  }
  draw();
}

async function openFile(what, file) {
  const it = S[what];
  try {
    const text = await file.text();
    if (what === 'workflow') {
      const { version, document } = await call('tools/workflow', { text });
      Object.assign(it, { draft: workflow.fromDocument(document), note: version === '2.0' ? '' : `${file.name} is of version ${version}: it is now of version 2.0.` });
    } else {
      const values = await call('tools/settings', { text });
      Object.assign(it, { values: Object.fromEntries(Object.entries(values).map(([key, value]) => [key, String(value)]).filter(([, value]) => value !== '')), note: '', step: 'review', search: '' });
    }
    say(`${file.name} opened.`, true);
    writeFile();
  } catch (error) {
    say(`${file.name}: ${error.message}`, false);
  }
  draw();
}

// ---- the dialogs

function openDialog(kind, content, options = {}) {
  const box = el('dialog');
  box.className = kind;
  box.replaceChildren(content);
  dialog = { name: kind, ...options };
  if (!box.open) box.showModal();
}

function closeDialog() {
  dialog = null;
  if (el('dialog').open) el('dialog').close();
  el('dialog').replaceChildren();
}

el('dialog').addEventListener('close', () => {
  if (el('dialog').open) return;
  dialog?.closed?.();
  dialog = null;
});
el('dialog').addEventListener('click', (event) => event.target === el('dialog') && !dialog?.firm && closeDialog());

const closeButton = () => h('button', { type: 'button', class: 'plain', 'data-do': 'close-dialog', 'aria-label': 'Close' }, '✕');
const heading = (...title) => h('header', null, h('h2', null, ...title), closeButton());

// Ask before something that changes a server. True if the user agrees.
function confirm({ title, items = [], text, action }) {
  return new Promise((resolve) => {
    let agreed = false;
    const yes = h('button', { type: 'button', class: 'danger filled' }, action);
    yes.addEventListener('click', () => {
      agreed = true;
      closeDialog();
      resolve(true);
    });
    const no = h('button', { type: 'button', 'data-do': 'close-dialog', autofocus: true }, 'Cancel');
    openDialog('confirm', h('div', null, heading(title), h('ul', null, items.slice(0, 20).map((item) => h('li', null, item)), items.length > 20 && h('li', null, `and ${items.length - 20} more`)), h('p', null, text), h('footer', null, no, yes)),
      { closed: () => agreed || resolve(false) });
  });
}

// Ask for values, and whether to go on. `fields` are the content of a form; the answer is its values,
// or null if the user does not agree.
function ask({ title, items = [], text, fields, action, danger }) {
  return new Promise((resolve) => {
    let given = null;
    const form = h('form', { 'data-submit': 'ask', class: 'ask' }, items.length > 0 && h('ul', null, items.map((item) => h('li', null, item))), fields, text && h('p', { class: 'quiet' }, text),
      h('footer', null, h('button', { type: 'button', 'data-do': 'close-dialog' }, 'Cancel'), h('button', { class: danger ? 'danger filled' : 'main' }, action)));
    form.addEventListener('submit', () => {
      given = new FormData(form);
      closeDialog();
      resolve(given);
    });
    openDialog('confirm', h('div', null, heading(title), form), { closed: () => given || resolve(null) });
    form.querySelector('input, select')?.focus();
  });
}

// A new key is shown once: nothing here or in the backend keeps it.
function showKey(key) {
  const copy = h('button', { type: 'button', class: 'main' }, 'Copy');
  copy.addEventListener('click', () => navigator.clipboard.writeText(key).then(() => { copy.textContent = 'Copied'; }, () => say('The browser did not allow the copy.', false)));
  openDialog('confirm', h('div', null, heading('New join key'), h('p', null, 'Shown only once. Copy it now.'), h('code', { class: 'secret' }, key),
    h('p', { class: 'quiet' }, 'Use it as capio.backend.config.tailnet.auth_key, or with:'), h('pre', { class: 'pre' }, `tailscale up --login-server ${S.facts.tailnet.url} --auth-key …`),
    h('footer', null, copy, h('button', { type: 'button', 'data-do': 'close-dialog' }, 'Close'))));
}

// Run an action once at a time, with its button off meanwhile.
async function working(source, work) {
  if (source) source.disabled = true;
  try {
    return await work();
  } catch (error) {
    say(error.message, false);
  } finally {
    if (source) source.disabled = false;
    draw();
  }
}

function tell(outcomes) {
  const failed = outcomes.filter((o) => !o.ok);
  if (outcomes.length - failed.length > 3) say(`${outcomes.length - failed.length} done.`, true);
  else outcomes.filter((o) => o.ok).forEach((o) => say(o.text, true));
  failed.slice(0, 3).forEach((o) => say(o.text, false));
}

async function showConfig(node) {
  const mine = {};
  openDialog('config', h('div', null, heading(`${node} configuration`), h('p', { class: 'quiet' }, 'Loading…')), { mine });
  let body;
  try {
    const entries = Object.entries(await call('config', undefined, { node })).sort(([a], [b]) => a.localeCompare(b));
    const rows = (words) => entries.filter(([key]) => key.toLowerCase().includes(words.toLowerCase())).map(([key, value]) =>
      h('tr', null, h('th', { scope: 'row' }, key), h('td', null, value === '' ? h('span', { class: 'quiet' }, 'empty') : typeof value === 'string' ? value : JSON.stringify(value))));
    const list = h('tbody', null, rows(''));
    const search = h('input', { type: 'search', placeholder: 'Filter options', 'aria-label': 'Filter options' });
    search.addEventListener('input', () => list.replaceChildren(...rows(search.value)));
    body = [h('p', { class: 'quiet' }, 'Running configuration, secrets hidden.'), search, h('div', { class: 'scroll' }, h('table', null, list))];
  } catch (error) {
    body = [h('p', { class: 'notice bad' }, error.message)];
  }
  if (dialog?.mine === mine) el('dialog').replaceChildren(h('div', null, heading(`${node} configuration`), body));
}

// ---- the content of a file, a block at a time

async function showContent(node, name) {
  // the home of a file has all of it, the others the parts they used
  const file = await call('file', undefined, { node, path: name });
  if (file?.memory && file.home !== node && live(S).some((s) => s.node === file.home)) node = file.home;
  const mine = {}, size = S.facts.block;
  let at = 0, total = 0, plain = false, block = null;
  const status = h('p', { class: 'quiet', role: 'status' }), area = h('div', { class: 'content', tabindex: 0 });
  const make = (text, title, act) => {
    const b = h('button', { type: 'button', title }, text);
    b.addEventListener('click', act);
    return b;
  };
  const last = () => Math.floor(Math.max(0, total - 1) / size) * size;
  const move = (to) => load(Math.min(Math.max(0, to), last()));
  const first = make('⏮', 'First block', () => move(0)), back = make('◀', 'Block before', () => move(at - size));
  const next = make('▶', 'Next block', () => move(at + size)), end = make('⏭', 'Last block', () => move(last()));
  const again = make('Reload', 'Read the block again', () => load(at));
  const look = make('Text only', 'Switch between text and bytes', () => { plain = !plain; look.textContent = plain ? 'Bytes and text' : 'Text only'; show(); });
  const jump = h('input', { type: 'text', inputmode: 'numeric', 'aria-label': 'Go to a byte', placeholder: 'Go to byte', size: 11 });
  jump.addEventListener('keydown', (e) => e.key === 'Enter' && Number.isFinite(Number(jump.value)) && jump.value !== '' && move(Math.floor(Number(jump.value) / size) * size));

  function show() {
    if (!block) return;
    const { hex, glyphs, kinds, offset } = block;
    if (plain) {
      area.replaceChildren(h('pre', null, glyphs.map((g, i) => (kinds[i] === 'c' ? (g === '↵' ? '\n' : g === '→' ? '\t' : g) : g)).join('')));
      return;
    }
    const width = innerWidth < 720 ? 8 : 16, rows = [];
    for (let row = 0; row < kinds.length; row += width) {
      const cells = [], text = [];
      for (let i = row; i < Math.min(row + width, kinds.length); i++) {
        const cls = { b: 'binary', c: 'control', m: 'missing' }[kinds[i]] || '';
        cells.push(h('span', { class: cls }, hex.slice(i * 2, i * 2 + 2)));
        text.push(h('span', { class: cls }, glyphs[i]));
      }
      rows.push(h('div', { class: 'bytes' }, h('span', { class: 'quiet' }, (offset + row).toString(16).padStart(8, '0')), h('code', null, cells), h('samp', null, text)));
    }
    area.replaceChildren(...rows);
  }

  async function load(to) {
    status.textContent = 'Loading…';
    try {
      const read = await call('content', undefined, { node, path: name, offset: to });
      if (dialog?.mine !== mine) return;
      [block, at, total] = [read, read.offset, read.size];
      const missing = [...block.kinds].filter((k) => k === 'm').length;
      const range = block.kinds.length ? `Bytes ${at} to ${at + block.kinds.length - 1} of ${total} (${bytes(total)})` : 'The file is empty';
      status.textContent = `${range}, on ${node}${block.held === 'disk' ? ', from its disk' : ''}.${missing ? ` The server does not have ${count(missing, 'byte')} of them yet: an app that writes keeps its last bytes until it has enough of them or closes the file.` : ''}`;
      [first.disabled, back.disabled, next.disabled, end.disabled] = [at === 0, at === 0, at >= last(), at >= last()];
      show();
      area.scrollTop = 0;
    } catch (error) {
      status.textContent = error.message;
    }
  }

  openDialog('file', h('div', null, heading(path(name)), h('div', { class: 'row' }, first, back, next, end, jump, again, look), status, area), { mine });
  await load(0);
}

// ---- where CAPIO is

async function guess() {
  if (S.locate.guessed || !S.facts?.manages) return;
  S.locate.guessed = true;
  try {
    const { server, config } = await call('paths');
    S.locate.server ||= server || '';
    S.locate.config ||= config || '';
    draw();
  } catch { /* the fields stay empty */ }
}

async function locate(start) {
  const L = S.locate;
  if (L.busy) return;
  if (start && !await confirm({ title: 'Start a local server?', items: [`${L.server} -o capio.control.enabled=true ${L.config}`], text: 'It runs in the directory of the configuration, and keeps running after capio-tools exits.', action: 'Start server' })) return;
  Object.assign(L, { busy: true, error: '', done: '' });
  draw();
  try {
    L.done = (await call(start ? 'start' : 'connect', { server: L.server, config: L.config })).done;
    say(L.done, true);
  } catch (error) {
    L.error = error.message;
  }
  L.busy = false;
  draw();
}

// ---- the actions, by the name in data-do

const actions = {
  open: ({ detail }) => go(S.view, JSON.parse(detail)),
  close: () => go(S.view),
  go: ({ view, server }) => {
    if (server) {
      [S.server, S.filter, S.files.within] = [server, '', null];
      firstPages();
    }
    go(view);
    draw();
  },
  menu: () => { S.menu = !S.menu; },
  'close-menu': () => { S.menu = false; },
  edit: ({ what, id }) => editEntry(what, id),
  'copy-entry': () => {
    workflow.settle(S.workflow);
    editEntry('rule', '', S.workflow.editing.it);
  },
  'add-step': ({ field, name }) => {
    workflow.addSteps(S.workflow, field, name);
    emptySteps(field);
  },
  'drop-step': ({ field, name }) => {
    workflow.dropStep(S.workflow, field, name);
    el(`steps-${field}`).focus();
  },
  'delete-entry': () => {
    const W = S.workflow, { what, it } = W.editing, left = what === 'group' ? workflow.uses(W.draft, it.name.trim()) : 0;
    W.draft = workflow.without(W);
    closeDialog();
    say(`${what === 'rule' ? it.target : it.name} deleted.${left ? ` ${count(left, 'file')} still refer${left === 1 ? 's' : ''} to it: the name is now treated as a path.` : ''}`, !left);
    writeFile();
  },
  step: ({ step }) => showStep(step),
  // CAPIO checks what the step has before the next one
  async 'next-step'(_, source) {
    const C = S.settings, next = settings.beside(C, 1).id;
    source.disabled = true;
    await writeFile();
    source.disabled = false;
    if (settings.wrong(C) !== settings.current(C).id) showStep(next);
  },
  'more-settings': () => { S.settings.more = !S.settings.more; },
  async 'new-file'({ what }) {
    const it = S[what], used = what === 'workflow' ? it.draft.rules.length + it.draft.groups.length : Object.keys(it.values).length;
    if (used && !await confirm({ title: 'Discard the current file?', text: 'Changes that were not downloaded are lost.', action: 'New file' })) return;
    if (what === 'workflow') localStorage.removeItem('workflow draft');
    else sessionStorage.removeItem('settings draft');
    Object.assign(it, FILES[what].begin(), { options: it.options });
    writeFile();
  },
  'copy-file': ({ what }) => navigator.clipboard.writeText(S[what].yaml).then(() => say('Copied.', true), () => say('The browser did not allow the copy.', false)),
  download: ({ what }) => {
    const url = URL.createObjectURL(new Blob([S[what].yaml], { type: 'application/yaml' }));
    h('a', { href: url, download: FILES[what].name }).click();
    setTimeout(() => URL.revokeObjectURL(url), 10000);
  },
  'close-dialog': closeDialog,
  'close-toast': (_, source) => source.parentNode.remove(),
  'all-problems': () => { S.allProblems = !S.allProblems; },
  traffic: ({ node }) => { S.trafficOf = node; },
  pause: () => {
    S.paused = !S.paused;
    if (S.paused) S.pausedAt = Date.now();
    else {
      Object.assign(S.data, S.waiting);
      S.waiting = {};
      readTraffic(); // what the page missed
    }
  },
  theme: () => {
    S.theme = { system: 'light', light: 'dark', dark: 'system' }[S.theme];
    localStorage.setItem('theme', S.theme);
    applyTheme();
    say(`Theme: ${S.theme}.`, true);
  },
  sort: ({ table, column }) => {
    const kept = S.tables[table] ||= {};
    kept.page = 1;
    if (kept.sort !== column) Object.assign(kept, { sort: column, down: false });
    else if (!kept.down) kept.down = true;
    else kept.sort = null;
  },
  page: ({ table, page }) => { (S.tables[table] ||= {}).page = Number(page); },
  files: ({ grouped, within }) => {
    Object.assign(S.files, { data: null, asked: '', grouped: Boolean(grouped), within: within ?? null });
    S.tables.files = { size: S.tables.files?.size };
    if (within) S.filter = ''; // it chose the directory, not its files
  },
  history: ({ on }) => { S.history = Boolean(on); firstPages(); },
  'event-group': ({ group }) => { S.eventGroup = group; firstPages(); },
  toggle: ({ name }, source) => { S[name] = source.checked; firstPages(); },
  mark: ({ key }, source) => { S.marked[source.checked ? 'add' : 'delete'](key); },
  'mark-all': (_, source) => blockedRows(S).forEach((w) => S.marked[source.checked ? 'add' : 'delete'](waitKey(w))),
  measure: ({ links }, source) => working(source, () => call('measure', links ? JSON.parse(links) : [])),
  map: ({ map, what }) => document.querySelector(`[data-island="${map}"]`).dispatchEvent(new CustomEvent('map', { detail: what })),
  config: ({ node }) => showConfig(node),
  content: ({ file }) => showContent(...JSON.parse(file)),
  async release({ waits }, source) {
    const found = JSON.parse(waits).map(([node, id]) => findWait(S, node, id)).filter(Boolean);
    if (!found.length) return say('The app is no longer blocked.', false);
    const one = found.length === 1;
    const agreed = await confirm({
      title: `Release ${count(found.length, 'blocked app')}?`, action: 'Release', items: found.map((w) => `${w.who} on ${w.node}, in ${w.request} of ${w.path || w.name}`),
      text: one ? `The server answers it now: ${found[0].effect}.` : 'The server answers each app now, as if there were nothing to wait for. An open or a stat fails, and a read ends as at the end of the file.',
    });
    if (agreed) await working(source, async () => tell(await call('release', found.map(({ node, id }) => ({ node, id })))));
  },
  async commit({ files }, source) {
    const list = JSON.parse(files), paths = new Set(list.map((f) => f.path));
    const waits = S.data.blocked.filter((w) => paths.has(w.path)).length;
    const agreed = await confirm({
      title: `Commit ${count(list.length, 'file')}?`, action: 'Commit', items: list.map((f) => `${f.path} on ${f.node}`),
      text: `Readers then take it as complete, with what it holds now, even if an app is still writing it. ${waits ? `${count(waits, 'app')} waiting for it.` : 'No app waits for it.'}`,
    });
    if (agreed) await working(source, async () => tell(await call('commit', list)));
  },
  async stop({ pid, node }, source) {
    const apps = S.data.apps.filter((a) => a.node === node).length;
    const agreed = await confirm({
      title: `Stop server ${node}?`, action: 'Stop server', items: [`capio_server, pid ${pid}`],
      text: `Its in-memory data is lost. ${apps ? `${count(apps, 'app')} connected to it will fail.` : 'No app is connected to it.'}`,
    });
    if (agreed) await working(source, async () => say((await call('stop', { pid: Number(pid) })).done, true));
  },
  locate() {
    const nowhere = !live(S).length;
    Object.assign(S.locate, { error: '', done: '' });
    guess();
    const content = () => h('div', null, heading('Connect to a server'), locateForm(S));
    openDialog('locate', content(), { draw: content, nowhere });
  },
  choose: ({ socket }, source) => working(source, async () => {
    say((await call('connect', { socket })).done, true);
    closeDialog();
  }),
  'clear-console': () => {
    S.console.log = [];
    forget([]);
  },
  raw: ({ id }) => {
    const entry = S.console.log.find((e) => String(e.id) === id);
    if (entry) entry.raw = !entry.raw;
  },
  'capio-only': (_, source) => { S.tailnet.capio = source.checked; },
  async tailnet({ what, id, route }, source) {
    const asked = changeOf(S, what, id, route);
    if (!asked) return say('It is not in the tailnet any more.', false);
    const given = await ask(asked);
    if (!given) return;
    await working(source, async () => {
      try {
        const { done, key } = await call('tailnet', { machine: asked.name || '', ...asked.change(given) });
        if (key) showKey(key);
        else say(`${done}.`, true);
        if (what === 'delete') go('tailnet');
      } finally {
        await readTailnet(true);
      }
    });
  },
  help: () => { S.menu = false; openDialog('help', h('div', null, heading('Help'),
    h('p', null, 'Click a row, a server or a link for its details.'),
    h('table', null, h('tbody', null, [[`1 – ${views(S).length}`, 'Switch view'], ['/', 'Filter rows'], ['m', 'Measure links'], ['p', 'Pause or resume'], ['o', 'Connect to or start a server'], ['Esc', 'Close details or dialog'], ['?', 'Help']].map(([key, what]) => h('tr', null, h('th', null, h('kbd', null, key)), h('td', null, what))))),
    h('h3', null, 'Release and commit'),
    h('p', null, 'Release ends a wait now: an open or a stat fails, a read ends. Commit marks a file as complete and wakes its waiters. Both are for debugging.'),
    h('p', { class: 'quiet' }, `capio-tools ${S.facts?.version || ''}`))); },
};

document.addEventListener('click', (event) => {
  if (S.menu && !event.target.closest('.menu')) {
    S.menu = false;
    draw();
  }
  const source = event.target.closest('[data-do]');
  if (!source || source.disabled) return;
  // a selection of text in a row is not a click on it
  if (source.nodeName === 'TR' && String(getSelection())) return;
  Promise.resolve(actions[source.dataset.do]?.(source.dataset, source)).catch((error) => say(error.message, false));
  draw();
});

// Another choice of rows starts at the first page.
const firstPages = () => Object.values(S.tables).forEach((kept) => { kept.page = 1; });

let typing = 0;

document.addEventListener('input', (event) => {
  const { target } = event, { value } = target;
  switch (target.dataset.input) {
    case 'filter': S.filter = value; firstPages(); break;
    case 'workflow':
      workflow.change(S.workflow, target);
      if (!target.dataset.entry) writeFile(250);
      break;
    case 'setting': settings.change(S.settings, target); writeFile(250); break;
    case 'find-setting': S.settings.search = value; break;
    case 'open-file': {
      const [file] = target.files;
      target.value = ''; // the same file can be opened again
      if (file) openFile(target.dataset.what, file);
      break;
    }
    case 'server': S.server = value; firstPages(); break;
    case 'traffic': S.trafficOf = value; break;
    case 'size': S.tables[target.dataset.table] = { ...S.tables[target.dataset.table], size: Number(value), page: 1 }; break;
    case 'console': S.console[target.name] = value; break;
    case 'path': {
      S.locate[target.name] = value;
      const mine = ++typing;
      setTimeout(async () => {
        if (mine !== typing) return;
        try {
          const { paths } = await call('paths', { field: target.name, text: value });
          if (mine === typing) S.locate.paths[target.name] = paths.slice(0, 50);
          draw();
        } catch { /* no completion */ }
      }, 120);
      break;
    }
    default: return;
  }
  draw();
});

document.addEventListener('submit', async (event) => {
  event.preventDefault();
  const form = event.target, given = new FormData(form);
  if (form.dataset.submit === 'login') {
    token = String(given.get('token')).trim().replace(/^.*#token=/, '');
    sessionStorage.setItem('token', token);
    S.loginError = '';
    begin();
  } else if (form.dataset.submit === 'entry') {
    if (!S.workflow.editing.busy) saveEntry();
  } else if (form.dataset.submit === 'connect') {
    locate(event.submitter?.value === 'start');
  } else if (form.dataset.submit === 'request') { // the console
    const [node, request, args] = ['node', 'request', 'args'].map((name) => String(given.get(name)).trim());
    const asked = `${node} ${request} ${args}`.trim(), changes = S.facts.requests.find((r) => r.name === request)?.changes;
    if (changes && !await confirm({ title: `Run ${request}?`, items: [asked], text: 'It modifies the server.', action: 'Run' })) return;
    const begun = Date.now(), entry = { id: begun, asked, ms: begun + S.offset };
    S.console.busy = true;
    draw();
    try {
      Object.assign(entry, { ok: true, data: await call('request', { node, request, args, confirmed: Boolean(changes) }) });
    } catch (error) {
      Object.assign(entry, { ok: false, error: error.message });
    }
    entry.took = Date.now() - begun;
    S.console.busy = false;
    S.console.log = [entry, ...S.console.log].slice(0, 50);
    forget(S.console.log);
    draw();
  }
});

document.addEventListener('keydown', (event) => {
  const { key, target } = event;
  if ((key === 'Enter' || key === ' ') && target.dataset?.do && !['BUTTON', 'INPUT', 'A'].includes(target.nodeName)) {
    event.preventDefault();
    target.dispatchEvent(new MouseEvent('click', { bubbles: true }));
    return;
  }
  if (event.ctrlKey || event.metaKey || event.altKey || el('dialog').open || S.phase === 'login') return;
  if (key === 'Escape' && S.menu) {
    S.menu = false;
    el('menu').focus();
    draw();
    return;
  }
  if (key === 'Escape') {
    if (target.id === 'filter' && toolOf(S)) S.settings.search = target.value = '';
    else if (target.id === 'filter' && S.filter) S.filter = target.value = '';
    else if (S.detail) go(S.view);
    draw();
    return;
  }
  if (['INPUT', 'SELECT', 'TEXTAREA'].includes(target.nodeName) && target.type !== 'checkbox') return;
  const view = !toolOf(S) && views(S)[Number(key) - 1];
  if (view) go(view[0]);
  else if (key === '/' && el('filter')) {
    event.preventDefault();
    el('filter').focus();
  } else if (key === '?') actions.help();
  else if (toolOf(S)) return;
  else if (key === 'm') actions.measure({});
  else if (key === 'p') actions.pause();
  else if (key === 'o' && S.facts?.manages) actions.locate();
  draw();
});

// ---- the field that adds steps to a file

const stepsOf = ({ target }) => target.dataset?.steps;

document.addEventListener('input', (event) => {
  const field = stepsOf(event);
  if (!field) return;
  workflow.typeSteps(S.workflow, field, event.target.value);
  emptySteps(field);
  draw();
});
document.addEventListener('keydown', (event) => {
  const field = stepsOf(event), W = S.workflow, { key } = event;
  if (!field || event.isComposing) return;
  const E = W.editing, open = E.list === field, found = open ? workflow.suggestions(W, field) : [];
  if (key === 'ArrowDown' || key === 'ArrowUp') {
    if (!open) Object.assign(E, { list: field, at: -1 });
    else if (found.length) E.at = key === 'ArrowDown' ? (E.at + 1) % found.length : (Math.max(E.at, 0) || found.length) - 1;
  } else if (key === 'Enter' && (found[E.at] || E.typed[field])) {
    workflow.addSteps(W, field, found[E.at] || E.typed[field]);
    emptySteps(field);
  } else if (key === 'Escape' && (found.length || E.typed[field])) {
    // it closes the suggestions, then clears the text, and only then the dialog
    if (!found.length) E.typed[field] = '';
    E.list = '';
    emptySteps(field);
  } else if (key === 'Backspace' && !event.target.value) {
    workflow.dropLast(W, field);
  } else {
    return;
  }
  event.preventDefault();
  draw();
  el(`steps-${field}`).parentNode.querySelector('[aria-selected=true]')?.scrollIntoView({ block: 'nearest' });
});
document.addEventListener('focusin', (event) => {
  const field = stepsOf(event);
  if (!field) return;
  Object.assign(S.workflow.editing, { list: field, at: -1 });
  draw();
});
document.addEventListener('focusout', (event) => {
  const field = stepsOf(event), E = S.workflow.editing;
  // the window lost the focus, not the field
  if (!field || document.activeElement === event.target) return;
  // a button that is being pressed must not move: what is typed is added when the dialog is saved
  if (event.relatedTarget?.nodeName !== 'BUTTON') workflow.addSteps(S.workflow, field, E.typed[field]);
  E.list = '';
  draw();
});
// A press on a suggestion, or beside the field, leaves the focus in the field.
document.addEventListener('mousedown', (event) => {
  const box = event.target.closest?.('.step-names');
  if (!box || event.target.closest('input, button')) return;
  event.preventDefault();
  box.querySelector('input').focus();
});

document.addEventListener('choose-rule', ({ detail }) => editEntry('rule', detail));
// The map tells which server or link was clicked.
document.addEventListener('open-detail', ({ detail }) => go(S.view, detail));
document.addEventListener('pointermove', (event) => {
  const tip = event.target.closest?.('[data-tip]');
  if (tip) showTip([h('span', null, tip.dataset.tip)], event.clientX, event.clientY);
  else if (!event.target.closest?.('[data-island]')) hideTip();
});

applyTheme();
takeToken();
begin();
