// The state of the page: what the backend streams, what the user chose, and the actions.

import { bytes, count, h, hideTip, morph, showTip } from './dom.js';
import { VIEWS, blockedRows, drawer, findWait, live, locateForm, path, render, waitKey } from './views.js';

const S = {
  phase: 'connecting', facts: null, data: {}, offset: 0, paused: false, pausedAt: 0, waiting: {},
  view: 'overview', detail: null, filter: '', server: '', tables: {}, marked: new Set(), sizes: {}, lit: '',
  history: false, directories: false, unfinished: false, eventGroup: '', allProblems: false,
  locate: { server: '', config: '', paths: {}, busy: false, error: '', done: '', guessed: false },
  console: { node: '', request: 'INFO', args: '', log: [], busy: false },
  theme: localStorage.getItem('theme') || 'system',
};
let token = sessionStorage.getItem('token') || '';
let dialog = null; // what draws the open dialog, when it changes with the state

const el = (id) => document.getElementById(id);

// ---- the backend

class Refused extends Error {}

async function call(name, body, query) {
  const given = { headers: { Authorization: `Bearer ${token}` } };
  if (body !== undefined) {
    given.method = 'POST';
    given.headers['Content-Type'] = 'application/json';
    given.body = JSON.stringify(body);
  }
  let response;
  try {
    response = await fetch(`/api/${name}${query ? `?${new URLSearchParams(query)}` : ''}`, given);
  } catch {
    throw new Error('capio-monitor does not answer. Is it running?');
  }
  if (response.status === 401) {
    logOut();
    throw new Refused('The access token is not valid any more.');
  }
  const text = await response.text();
  let answer;
  try { answer = JSON.parse(text); } catch { answer = { error: text }; }
  if (!response.ok) throw new Error(answer.error || `The request failed (${response.status}).`);
  return answer;
}

function logOut() {
  if (S.phase === 'login') return;
  S.loginError = token ? 'This token is not valid. capio-monitor makes a new one each time it starts.' : '';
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
      const response = await fetch('/api/stream', { headers: { Authorization: `Bearer ${token}` }, signal: abort.signal });
      if (!response.ok) throw new Error('no stream');
      const reader = response.body.pipeThrough(new TextDecoderStream()).getReader();
      S.data = {};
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
  const waits = new Set((S.data.blocked || []).map(waitKey));
  for (const key of S.marked) if (!waits.has(key)) S.marked.delete(key);
  if (dialog?.name === 'locate' && dialog.nowhere && live(S).length) {
    closeDialog();
    say('Connected.', true);
  }
  if (S.data.status?.nowhere) guess();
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
  const app = el('app');
  const next = h('div', { id: 'app' }, render(S));
  morph(app, next);
  const side = el('drawer'), open = Boolean(S.detail && S.facts && S.data.status);
  side.hidden = !open;
  document.body.classList.toggle('with-drawer', open);
  if (open) morph(side, h('aside', { id: 'drawer', 'aria-label': 'Details' }, drawer(S)));
  if (dialog?.draw) morph(el('dialog').firstChild, dialog.draw());
  const workflow = S.data.status?.workflows[0], blocked = S.data.blocked?.length;
  document.title = `${blocked ? `(${blocked} blocked) ` : ''}${workflow || 'capio-monitor'}`;
  measureBoxes();
}

function measureBoxes() {
  let changed = false;
  for (const box of document.querySelectorAll('[data-size]')) {
    const size = [box.clientWidth, box.clientHeight], old = S.sizes[box.dataset.size];
    if (!old || Math.abs(old[0] - size[0]) > 2) {
      S.sizes[box.dataset.size] = size;
      changed = true;
    }
  }
  if (changed) draw();
}

addEventListener('resize', draw);
// the ages grow while nothing arrives
setInterval(() => !document.hidden && !S.paused && draw(), 1000);
document.addEventListener('visibilitychange', draw);

function say(text, ok) {
  const toast = h('div', { class: `toast ${ok ? 'good' : 'bad'}` }, h('span', null, text), h('button', { type: 'button', class: 'plain', 'data-do': 'close-toast', 'aria-label': 'Close the message' }, '✕'));
  el('toasts').append(toast);
  while (el('toasts').children.length > 4) el('toasts').firstChild.remove();
  setTimeout(() => toast.remove(), ok ? 6000 : 15000);
}

function applyTheme() {
  if (S.theme === 'system') delete document.documentElement.dataset.theme;
  else document.documentElement.dataset.theme = S.theme;
}

// ---- where the page is: #/view, and ?detail for the drawer

function readPlace() {
  const [place, query] = location.hash.replace(/^#\/?/, '').split('?');
  const view = VIEWS.some(([id]) => id === place) ? place : 'overview';
  if (view !== S.view) S.lit = '';
  S.view = view;
  try {
    const detail = JSON.parse(new URLSearchParams(query).get('detail'));
    S.detail = Array.isArray(detail) ? detail : null;
  } catch {
    S.detail = null;
  }
  hideTip();
  draw();
}

function go(view, detail) {
  const query = detail ? `?${new URLSearchParams({ detail: JSON.stringify(detail) })}` : '';
  location.hash = `#/${view}${query}`;
}

addEventListener('hashchange', () => (takeToken() ? begin() : readPlace()));

// The link that capio-monitor prints ends with the token. It leaves the address bar at once.
function takeToken() {
  const found = location.hash.match(/^#token=([\w.~-]+)$/);
  if (!found) return false;
  token = found[1];
  sessionStorage.setItem('token', token);
  history.replaceState(null, '', '#/overview');
  return true;
}

function begin() {
  S.phase = 'connecting';
  readPlace();
  if (token) follow();
  else logOut();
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
el('dialog').addEventListener('click', (event) => event.target === el('dialog') && closeDialog());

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
  openDialog('config', h('div', null, heading(`Configuration of ${node}`), h('p', { class: 'quiet' }, 'Asking the server.')), { mine });
  let body;
  try {
    const entries = Object.entries(await call('config', undefined, { node })).sort(([a], [b]) => a.localeCompare(b));
    const rows = (words) => entries.filter(([key]) => key.toLowerCase().includes(words.toLowerCase())).map(([key, value]) =>
      h('tr', null, h('th', { scope: 'row' }, key), h('td', null, value === '' ? h('span', { class: 'quiet' }, 'empty') : typeof value === 'string' ? value : JSON.stringify(value))));
    const list = h('tbody', null, rows(''));
    const search = h('input', { type: 'search', placeholder: 'Filter the settings', 'aria-label': 'Filter the settings' });
    search.addEventListener('input', () => list.replaceChildren(...rows(search.value)));
    body = [h('p', { class: 'quiet' }, 'What the server runs with. It hides its secrets.'), search, h('div', { class: 'scroll' }, h('table', null, list))];
  } catch (error) {
    body = [h('p', { class: 'notice bad' }, error.message)];
  }
  if (dialog?.mine === mine) el('dialog').replaceChildren(h('div', null, heading(`Configuration of ${node}`), body));
}

// ---- the content of a file, a block at a time

async function showContent(node, name) {
  // the home of a file has all of it, the others the parts they used
  const file = S.data.files.rows.find((f) => f.node === node && f.path === name);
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
  const again = make('Read again', 'The file may have changed', () => load(at));
  const look = make('Text only', 'Show the text alone, or beside its bytes', () => { plain = !plain; look.textContent = plain ? 'Bytes and text' : 'Text only'; show(); });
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
    status.textContent = 'Reading.';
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
  if (start && !await confirm({ title: 'Start a server on this machine?', items: [`${L.server} -o capio.control.enabled=true ${L.config}`], text: 'It runs in the directory of the configuration, and goes on when capio-monitor ends.', action: 'Start it' })) return;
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
    if (server) [S.server, S.filter] = [server, ''];
    go(view);
    draw();
  },
  'close-dialog': closeDialog,
  'close-toast': (_, source) => source.parentNode.remove(),
  'all-problems': () => { S.allProblems = !S.allProblems; },
  pause: () => {
    S.paused = !S.paused;
    if (S.paused) S.pausedAt = Date.now();
    else {
      Object.assign(S.data, S.waiting);
      S.waiting = {};
    }
  },
  theme: () => {
    S.theme = { system: 'light', light: 'dark', dark: 'system' }[S.theme];
    localStorage.setItem('theme', S.theme);
    applyTheme();
    say(`Colours: ${S.theme === 'system' ? 'as the system' : S.theme}.`, true);
  },
  sort: ({ table, column }) => {
    const kept = S.tables[table] ||= {};
    if (kept.sort !== column) Object.assign(kept, { sort: column, down: false });
    else if (!kept.down) kept.down = true;
    else kept.sort = null;
  },
  more: ({ table }) => { (S.tables[table] ||= {}).most = (S.tables[table].most || 200) + 500; },
  history: ({ on }) => { S.history = Boolean(on); },
  'event-group': ({ group }) => { S.eventGroup = group; },
  toggle: ({ name }, source) => { S[name] = source.checked; },
  mark: ({ key }, source) => { S.marked[source.checked ? 'add' : 'delete'](key); },
  'mark-all': (_, source) => blockedRows(S).forEach((w) => S.marked[source.checked ? 'add' : 'delete'](waitKey(w))),
  measure: ({ links }, source) => working(source, () => call('measure', links ? JSON.parse(links) : [])),
  config: ({ node }) => showConfig(node),
  content: ({ file }) => showContent(...JSON.parse(file)),
  async release({ waits }, source) {
    const found = JSON.parse(waits).map(([node, id]) => findWait(S, node, id)).filter(Boolean);
    if (!found.length) return say('The app does not wait any more.', false);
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
      title: `Stop the server ${node}?`, action: 'Stop the server', items: [`capio_server, pid ${pid}`],
      text: `What it holds in memory is lost. ${apps ? `${count(apps, 'app')} connected to it will fail.` : 'No app is connected to it.'}`,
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
  'clear-console': () => { S.console.log = []; },
  help: () => openDialog('help', h('div', null, heading('Help'),
    h('p', null, 'The dashboard shows what every server of the workflow answers, and refreshes by itself. Click a row, a server or a link for everything about it.'),
    h('table', null, h('tbody', null, [['1 – 7', 'Go to a view'], ['/', 'Filter the rows'], ['m', 'Measure every link'], ['p', 'Pause: keep what the page shows still'], ['o', 'Choose or start a server'], ['Esc', 'Close the details, or a window'], ['?', 'This help']].map(([key, what]) => h('tr', null, h('th', null, h('kbd', null, key)), h('td', null, what))))),
    h('h3', null, 'Release and commit'),
    h('p', null, 'Release makes a server answer a blocked app now, as if there were nothing to wait for: an open or a stat fails, a read ends. Commit marks a file as complete, so every app that waits for it goes on. Both are for debugging, and both ask first.'),
    h('p', { class: 'quiet' }, `capio-monitor ${S.facts?.version || ''}`))),
};

document.addEventListener('click', (event) => {
  const source = event.target.closest('[data-do]');
  if (!source || source.disabled) return;
  // a selection of text in a row is not a click on it
  if (source.nodeName === 'TR' && String(getSelection())) return;
  Promise.resolve(actions[source.dataset.do]?.(source.dataset, source)).catch((error) => say(error.message, false));
  draw();
});

let typing = 0;

document.addEventListener('input', (event) => {
  const { target } = event, { value } = target;
  switch (target.dataset.input) {
    case 'filter': S.filter = value; break;
    case 'server': S.server = value; break;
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
  } else if (form.dataset.submit === 'connect') {
    locate(event.submitter?.value === 'start');
  } else if (form.dataset.submit === 'request') {
    const [node, request, args] = ['node', 'request', 'args'].map((name) => String(given.get(name)).trim());
    const asked = `${node} ${request} ${args}`.trim(), changes = S.facts.requests.find((r) => r.name === request)?.changes;
    if (changes && !await confirm({ title: `Run ${request}?`, items: [asked], text: 'This changes the state of the server.', action: 'Run it' })) return;
    const begun = Date.now(), entry = { id: begun, asked, ms: begun + S.offset };
    S.console.busy = true;
    draw();
    try {
      Object.assign(entry, { ok: true, text: JSON.stringify(await call('request', { node, request, args, confirmed: Boolean(changes) }), null, 2) });
    } catch (error) {
      Object.assign(entry, { ok: false, text: error.message });
    }
    entry.took = Date.now() - begun;
    S.console.busy = false;
    S.console.log = [entry, ...S.console.log].slice(0, 50);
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
  if (key === 'Escape') {
    if (target.id === 'filter' && S.filter) S.filter = target.value = '';
    else if (S.detail) go(S.view);
    draw();
    return;
  }
  if (['INPUT', 'SELECT', 'TEXTAREA'].includes(target.nodeName) && target.type !== 'checkbox') return;
  const view = VIEWS[Number(key) - 1];
  if (view) go(view[0]);
  else if (key === '/' && el('filter')) {
    event.preventDefault();
    el('filter').focus();
  } else if (key === 'm') actions.measure({});
  else if (key === 'p') actions.pause();
  else if (key === 'o' && S.facts?.manages) actions.locate();
  else if (key === '?') actions.help();
  draw();
});

// The map lights the links of the server under the pointer.
document.addEventListener('pointerover', (event) => {
  const node = event.target.closest?.('[data-node].node')?.dataset.node || '';
  const link = event.target.closest?.('.link');
  const lit = node || (link ? JSON.parse(link.dataset.detail).slice(1).join('\n') : '');
  if (lit !== S.lit) {
    S.lit = lit;
    draw();
  }
});
document.addEventListener('pointermove', (event) => {
  const tip = event.target.closest?.('[data-tip]');
  if (tip) showTip([h('span', null, tip.dataset.tip)], event.clientX, event.clientY);
});

applyTheme();
takeToken();
begin();
