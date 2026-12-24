// What the page shows, from the state `S` that `app.js` keeps. Nothing here changes the state or asks
// the backend: an element says with `data-do` which action of `app.js` it is for.

import { h, bytes, clock, count, duration, latency, rate } from './dom.js';
import { lineChart, sparkline } from './chart.js';
import { crowded, map } from './map.js';
import { SIZE, paged, pager } from './pager.js';
import { reply, structured } from './reply.js';
import { homeTool } from './home.js';
import { manualTabs, manualTool } from './manual.js';
import { settingsTool } from './settings.js';
import { machineDetail, tailnetView } from './tailnet.js';
import { hasTraffic, trafficPanel } from './traffic.js';
import { workflowTool } from './workflow.js';

export const VIEWS = [
  ['overview', 'Overview'], ['apps', 'Apps'], ['files', 'Files'], ['blocked', 'Blocked'],
  ['network', 'Network'], ['events', 'Events'], ['console', 'Console'], ['tailnet', 'Tailnet'],
];
// The tools beside the monitor. They need no server.
export const TOOLS = [
  ['home', 'capio-tools', homeTool, 'Tools and documentation for CAPIO'],
  ['capio-cl', 'CAPIO-CL', workflowTool, 'Workflow file editor'],
  ['configuration', 'CAPIO configuration', settingsTool, 'Server configuration file (capio.yaml)'],
  ['manual', 'Manual', manualTool, 'CAPIO documentation', manualTabs],
];
export const toolOf = (S) => TOOLS.find(([id]) => id === S.view);

// The views that there are: the tailnet is one with --headscale.
export const views = (S) => VIEWS.filter(([id]) => id !== 'tailnet' || S.facts?.tailnet);

// The icon, the word and the tone of each state of a server.
export const STATES = {
  up: ['●', 'up', 'good'],
  partial: ['◐', 'partial', 'warn'],
  control_off: ['◐', 'control off', 'warn'],
  no_answer: ['✕', 'no reply', 'bad'],
  gone: ['✕', 'gone', 'bad'],
  offline: ['○', 'offline', 'off'],
  no_server: ['○', 'no server', 'off'],
};

const EVENTS = {
  server_up: ['▲', 'server up', 'good', 'servers'], server_down: ['▼', 'server down', 'bad', 'servers'],
  connected: ['+', 'app connected', 'good', 'apps'], left: ['−', 'app disconnected', 'off', 'apps'],
  blocked: ['◷', 'blocked', 'warn', 'waits'], unblocked: ['▸', 'unblocked', 'good', 'waits'],
  committed: ['✓', 'committed', 'good', 'files'],
  action: ['»', 'action', 'off', 'actions'], problem: ['!', 'problem', 'bad', 'problems'],
};
export const EVENT_GROUPS = ['servers', 'apps', 'waits', 'files', 'actions', 'problems'];

const VERDICTS = {
  deadlock: ['✕', 'Deadlock', 'bad'],
  no_producer: ['!', 'No writer', 'warn'],
  running: ['●', 'Writer running', 'good'],
  unknown: ['○', 'Unknown cause', 'off'],
};

const KINDS = { 'posix-memory': 'one', 'posix-fs': 'two', libcapio: 'three', pycapio: 'four' };

// ---- pieces

export const badge = ([icon, word, tone], more) => h('span', { class: `state ${tone}` }, h('i', { 'aria-hidden': 'true' }, icon), word, more && ` ${more}`);
export const button = (text, action, data = {}, kind = '') => h('button', { type: 'button', class: kind, 'data-do': action, ...data }, text);
export const detail = (...key) => ({ 'data-do': 'open', 'data-detail': JSON.stringify(key) });
export const nodeLink = (node) => h('button', { type: 'button', class: 'plain', ...detail('server', node) }, h('bdi', null, node));
const through = (row) => h('span', { class: 'kind' }, h('i', { class: `dot ${KINDS[row.kind] || 'other'}` }), row.through);

// A path, with its last part brighter: that is what tells two of them apart.
export function path(text) {
  const cut = text.replace(/\/+$/, '').lastIndexOf('/') + 1;
  return h('bdi', { class: 'path', title: text }, h('span', null, text.slice(0, cut)), text.slice(cut));
}

export const panel = (title, tools, ...body) => h('section', { class: 'panel' },
  h('header', null, h('h2', null, title), h('div', { class: 'tools' }, tools)), ...body);

export const field = (name, ...value) => h('div', { class: 'field' }, h('dt', null, name), h('dd', null, ...value));

export const list = (S, name) => S.data[name] || [];
export const live = (S) => list(S, 'servers').filter((s) => s.info);
export const now = (S) => (S.paused ? S.pausedAt : Date.now()) + S.offset;
export const since = (S, ms) => duration((now(S) - ms) / 1000);
// A wait goes on between two refreshes.
export const waited = (S, row) => row.seconds + Math.max(0, now(S) - (row.taken_ms || now(S))) / 1000;
export const findApp = (S, node, tid) => list(S, 'apps').find((a) => a.node === node && a.tid === tid);
export const findWait = (S, node, id) => list(S, 'blocked').find((w) => w.node === node && w.id === id);

// The dot that tells how fresh the data is. Nothing else on the page changes when it is late.
function freshness(S) {
  const taken = S.data.status.taken_ms;
  const age = taken ? `Last update ${duration((now(S) - taken) / 1000)} ago` : 'No data yet';
  const late = list(S, 'servers').filter((s) => S.late.get(s.node)?.late).map((s) => s.node);
  const [tone, word, text] = S.lost ? ['bad', 'Disconnected', `capio-tools does not reply, retrying. ${age}`]
    : S.paused ? ['off', '', `Paused. ${age}`] : S.late.get('')?.late ? ['warn', '', `Late. ${age}`]
      : ['good', '', late.length ? `Live. ${age}. Late: ${late.join(', ')}` : `Live. ${age}`];
  return h('span', { class: `state ${tone}`, role: 'img', title: text, 'aria-label': text.split('.')[0] }, h('i', null, '●'), word);
}

// The mark of a single server that is late.
const lateMark = (S, s) => s.info && S.late.get(s.node)?.late
  && h('i', { class: 'state warn late', role: 'img', 'aria-label': 'late', title: `Last reply ${since(S, s.answered_ms)} ago` }, '●');

function link(S, a, b) {
  const [there, back] = [[a, b], [b, a]].map(([from, to]) => list(S, 'links').find((l) => l.from === from && l.to === to));
  const mean = (values) => (values.length ? values.reduce((x, y) => x + y) / values.length : null);
  const both = [there, back].filter(Boolean);
  const rates = both.filter((l) => l.probe).map((l) => l.probe.mbit_s);
  const server = (name) => list(S, 'servers').find((s) => s.node === name);
  const same = (x, y) => x.toLowerCase() === y.toLowerCase();
  // each end tells its own path: one that is direct is enough, since an idle end tells none
  const ends = [[a, b], [b, a]].map(([from, to]) => (server(from)?.tailnet || []).find((p) => same(p.peer, to))).filter(Boolean);
  const tailnet = ends.find((t) => t.direct) || ends.find((t) => t.relay) || ends[0];
  const sees = (from, to) => !server(from)?.sees || server(from).sees.includes(to);
  return {
    there, back, tailnet, rates, relayed: Boolean(tailnet?.online && !tailnet.direct && tailnet.relay),
    us: mean(both.filter((l) => l.ping).map((l) => l.ping.rtt_us_median)),
    error: both.map((l) => l.error).find(Boolean),
    apart: !sees(a, b) || !sees(b, a),
  };
}

const rates = (values) => {
  const low = Math.min(...values), high = Math.max(...values);
  if (high <= low * 1.1) return rate(high);
  const [from, unit] = rate(low).split(' '), to = rate(high);
  return to.endsWith(` ${unit}`) ? `${from} – ${to}` : `${rate(low)} – ${to}`;
};

const tailnetPath = (t) => (!t.online ? 'offline' : t.direct ? 'direct' : t.relay ? `relayed by ${t.relay}` : 'no path yet');

// ---- the frame

// The menu at the right of the header: the tools, and what is for all of them.
function menu(S) {
  const here = toolOf(S)?.[0] || 'overview';
  return h('div', { class: 'menu', key: 'menu' },
    button(['Tools ', h('i', { 'aria-hidden': 'true' }, '▾')], 'menu', { id: 'menu', 'aria-expanded': String(S.menu), 'aria-controls': 'menu-items' }),
    S.menu && h('div', { class: 'items', id: 'menu-items' },
      h('nav', { 'aria-label': 'Tools' }, [['home', 'Home', null, 'All the tools and guides'], ['overview', 'Monitor', null, 'State and control of a running workflow'], ...TOOLS.slice(1)].map(([id, title, , what]) =>
        h('a', { href: `#/${id}`, key: id, 'data-do': 'close-menu', 'aria-current': here === id ? 'page' : null }, title, h('small', { class: 'quiet' }, what)))),
      h('div', { class: 'more' },
        button(['Theme', h('span', { class: 'quiet' }, S.theme)], 'theme'),
        button(['Help', h('kbd', null, '?')], 'help'))));
}

const homeLink = (S) => h('a', { class: 'home-link', href: '#/home', title: 'Home', 'aria-label': 'Home', key: 'home', 'aria-current': S.view === 'home' ? 'page' : null }, h('img', { src: '/icon.svg', alt: '' }));

export function render(S, draw) {
  // the manual is public
  if (S.phase === 'login' && S.view !== 'manual') return login(S);
  const tool = toolOf(S);
  if (tool) {
    return h('div', { class: 'frame', key: 'tool' },
      h('header', { class: 'top' }, homeLink(S), h('div', { class: 'brand' }, h('strong', null, tool[1]), h('span', { class: 'quiet' }, tool[3])), tool[4]?.(S),
        h('div', { class: 'tools' }, S.lost && h('span', { class: 'state bad', role: 'status' }, 'capio-tools does not reply'), menu(S))),
      h('main', { class: `view-${S.view}`, key: S.view }, tool[2](S, draw)));
  }
  if (!S.facts || !S.data.status) {
    return h('main', { class: 'alone' }, h('p', null, S.phase === 'lost' ? 'No reply from capio-tools. Is it running?' : 'Connecting…'));
  }
  const counts = { blocked: list(S, 'blocked').length, apps: list(S, 'apps').length, files: list(S, 'servers').reduce((sum, s) => sum + (s.files || 0), 0) };
  const workflow = S.data.status.workflows.filter(Boolean).join(', ');
  const m = S.data.status.measuring;
  return h('div', { class: 'frame', key: 'monitor' },
    h('header', { class: 'top' }, homeLink(S),
      h('div', { class: 'brand' }, h('strong', null, workflow || 'No workflow'), h('span', { class: 'quiet' }, workflow ? 'CAPIO workflow' : 'no server')),
      h('nav', { 'aria-label': 'Views' }, views(S).map(([id, title]) =>
        h('a', { href: `#/${id}`, 'aria-current': S.view === id ? 'page' : null }, title,
          counts[id] > 0 && h('span', { class: `count ${id === 'blocked' ? 'warn' : ''}` }, counts[id])))),
      h('div', { class: 'tools' },
        freshness(S),
        button(S.paused ? 'Resume' : 'Pause', 'pause', { title: 'Freeze the page (p)' }),
        S.facts.manages && button('Connect', 'locate', { title: 'Connect to the servers of a configuration (o)' }),
        menu(S))),
    m && h('div', { class: 'progress', role: 'status' },
      h('progress', { max: m.total, value: m.done, 'aria-label': 'Link measurement' }),
      `Measuring links: ${m.done} of ${m.total}`, m.link && `, ${m.link[0]} → ${m.link[1]}`),
    h('main', { class: `view-${S.view}` }, VIEW[S.view](S)));
}

function login(S) {
  return h('main', { class: 'alone' }, h('form', { 'data-submit': 'login', class: 'card' },
    h('h1', null, 'capio-tools'),
    h('p', null, 'Open the link printed by capio-tools, or paste its access token.'),
    h('label', null, 'Access token', h('input', { name: 'token', type: 'password', autocomplete: 'off', required: true })),
    S.loginError && h('p', { class: 'notice bad' }, S.loginError),
    h('button', { class: 'main' }, 'Log in')));
}

// ---- a table

// `columns` are { id, title, cell(row), sort(row), number, optional, wide }. The order and the number
// of rows shown are kept in S.tables[name]. With `paged` the rows are a page already, in order.
export function table(S, name, columns, rows, { key, open, empty, tone, mark, paged: given } = {}) {
  const kept = S.tables[name] ||= {};
  const by = columns.find((c) => c.id === kept.sort);
  let sorted = rows;
  if (by && !given) {
    const compare = (a, b) => (typeof a === 'string' ? a.localeCompare(b, undefined, { numeric: true }) : a - b);
    sorted = [...rows].sort((a, b) => compare(by.sort(a), by.sort(b)) * (kept.down ? -1 : 1));
  }
  const { rows: shown, at } = given ? { rows, at: given } : paged(S, name, sorted);
  if (!rows.length) return h('p', { class: 'empty' }, empty || 'No data.');
  const cls = (c) => [c.number && 'number', c.optional && 'optional', c.wide && 'wide'].filter(Boolean).join(' ');
  return [at.total > at.size && pager(name, at, 'top'), h('div', { class: 'scroll', key: `table-${name}`, tabindex: 0, role: 'region', 'aria-label': name },
    h('table', null,
      h('thead', null, h('tr', null,
        mark && h('th', { class: 'mark' }, h('input', { type: 'checkbox', 'aria-label': 'Select all rows', 'data-do': 'mark-all', checked: rows.every((r) => S.marked.has(key(r))) })),
        columns.map((c) => h('th', { class: cls(c), scope: 'col', 'aria-sort': by === c ? (kept.down ? 'descending' : 'ascending') : null },
          c.sort ? button([c.title, by === c && (kept.down ? ' ↓' : ' ↑')], 'sort', { 'data-table': name, 'data-column': c.id }, 'plain') : c.title)))),
      h('tbody', null, shown.map((row) =>
        h('tr', { key: key(row), class: tone?.(row) || '', ...(open ? detail(...open(row)) : {}) },
          mark && h('td', { class: 'mark' }, h('input', { type: 'checkbox', 'aria-label': 'Select row', 'data-do': 'mark', 'data-key': key(row), checked: S.marked.has(key(row)) })),
          columns.map((c) => h('td', { class: cls(c) }, c.cell(row)))))))),
    pager(name, at)];
}

export const col = (id, title, cell, sort, more) => ({ id, title, cell, sort, ...more });

// The filters of a list: words, and a server.
export function filters(S, ...more) {
  const nodes = [...new Set(list(S, 'servers').filter((s) => s.info).map((s) => s.node))];
  return h('div', { class: 'filters' },
    h('input', { type: 'search', id: 'filter', placeholder: 'Filter ( / )', 'aria-label': 'Filter rows', 'data-input': 'filter', value: S.filter }),
    h('select', { 'aria-label': 'Server', 'data-input': 'server', value: S.server },
      h('option', { value: '' }, 'All servers'), nodes.map((n) => h('option', { value: n, key: n }, n))),
    more);
}

// The rows that the filters let through.
export function kept(S, rows, words) {
  const wanted = S.filter.toLowerCase().split(/\s+/).filter(Boolean);
  return rows.filter((row) => {
    if (S.server && row.node && row.node !== S.server) return false;
    const text = wanted.length ? words(row).join(' ').toLowerCase() : '';
    return wanted.every((word) => text.includes(word));
  });
}

// ---- the overview

// What the servers cannot tell, because their CAPIO does not have the request.
const REQUESTS = {
  CLIENTS: 'apps', HISTORY: 'past apps', FILES: 'files', WAITERS: 'blocked apps', PING: 'latency',
};
function missingNote(S) {
  const missing = new Set(live(S).flatMap((s) => s.missing || []));
  const names = Object.keys(REQUESTS).filter((name) => missing.has(name)).map((name) => REQUESTS[name]);
  return names.length > 0 && h('p', { class: 'notice' }, `This version of CAPIO does not tell: ${names.join(', ')}.`);
}

function overview(S) {
  if (!list(S, 'servers').length) return nowhere(S);
  const points = list(S, 'points'), last = points.at(-1) || [0, 0, 0, 0, 0];
  const servers = list(S, 'servers');
  const expected = servers.filter((s) => s.info || ['no_answer', 'gone', 'control_off'].includes(s.state)).length;
  const total = (what) => servers.reduce((sum, s) => sum + (s[what] || 0), 0); // the page has the first files only
  const tile = (title, value, note, series, view, tone) => h('a', { class: `tile ${tone || ''}`, href: `#/${view}` },
    h('span', { class: 'quiet' }, title), h('strong', null, value), h('span', { class: 'quiet' }, note), sparkline(view, series));
  const blockedRows = list(S, 'blocked');
  const apps = list(S, 'apps').length;
  return [
    healthBanner(S),
    missingNote(S),
    h('div', { class: 'tiles' },
      tile('Servers up', `${live(S).length} of ${expected}`, `${count(servers.filter((s) => ['offline', 'no_server'].includes(s.state)).length, 'machine')} without server`, points.map((p) => [p[0], p[1]]), 'network'),
      tile('Connected apps', apps, `${apps - new Set(blockedRows.map((w) => `${w.node}/${w.tid}`)).size} running`, points.map((p) => [p[0], p[2]]), 'apps'),
      tile('Blocked apps', blockedRows.length, blockedRows.length ? `longest ${duration(waited(S, blockedRows[0]))}` : 'none', points.map((p) => [p[0], p[3]]), 'blocked', blockedRows.length ? 'warn' : ''),
      tile('In-memory data', bytes(last[4]), `${count(total('files'), 'file')}, ${total('uncommitted')} uncommitted`, points.map((p) => [p[0], p[4]]), 'files')),
    h('div', { class: 'grid' },
      h('div', { class: 'stack' },
        panel('Servers', null, serverTable(S)),
        panel('Blocked apps', blockedRows.length > 5 && h('a', { href: '#/blocked' }, `All ${blockedRows.length}`), blockedShort(S)),
        panel('App activity', null, lineChart({
          id: 'apps', label: 'Connected and blocked apps', whole: true, format: (v) => String(Math.round(v)),
          series: [{ name: 'connected', color: 'one', points: points.map((p) => [p[0], p[2]]) }, { name: 'blocked', color: 'two', points: points.map((p) => [p[0], p[3]]) }],
        }))),
      h('div', { class: 'stack' },
        panel('Network topology', button('Measure links', 'measure', { title: 'Latency and bandwidth of all links (m)' }), network(S, 'small')),
        hasTraffic(S) ? trafficPanel(S, 'overview', tailnetPath) : panel('Server link speeds', null, matrix(S)),
        panel('Recent events', h('a', { href: '#/events' }, 'All events'), eventList(S, list(S, 'events').slice(-10).reverse())))),
  ];
}

function healthBanner(S) {
  const problems = list(S, 'health');
  if (!problems.length) return h('section', { class: 'health good' }, h('strong', null, '✓ Healthy'), h('span', { class: 'quiet' }, 'All servers up, no long waits.'));
  const bad = problems.some((p) => p.level === 'bad');
  const go = (p) => {
    if (!p.key || p.view === 'overview' || p.view === 'files') return { 'data-do': 'go', 'data-view': p.view };
    if (p.view === 'server') return detail('server', p.key);
    return p.view === 'blocked' ? detail('wait', ...p.key) : detail('link', ...p.key);
  };
  return h('section', { class: `health ${bad ? 'bad' : 'warn'}` },
    h('strong', null, bad ? `✕ ${count(problems.length, 'problem')}` : `! ${count(problems.length, 'warning')}`),
    h('ul', null, problems.slice(0, S.allProblems ? 100 : 4).map((p) => h('li', { key: p.text },
      h('i', { class: `state ${p.level}`, 'aria-label': p.level === 'bad' ? 'problem' : 'warning' }, p.level === 'bad' ? '✕' : '!'),
      h('button', { type: 'button', class: 'plain', ...go(p) }, p.text), h('span', { class: 'quiet' }, p.detail))),
      problems.length > 4 && h('li', { key: '\nmore' }, button(S.allProblems ? 'Show less' : `Show ${problems.length - 4} more`, 'all-problems', {}, 'plain'))));
}

function serverTable(S) {
  const rows = list(S, 'servers');
  const some = (row, value) => (row.info ? value : h('span', { class: 'quiet' }, '–'));
  return table(S, 'servers', [
    col('node', 'Server', (r) => nodeLink(r.node), (r) => r.node, { wide: true }),
    col('state', 'State', (r) => [badge(STATES[r.state], r.since_ms && since(S, r.since_ms)), lateMark(S, r)], (r) => Object.keys(STATES).indexOf(r.state)),
    col('apps', 'Apps', (r) => some(r, r.apps), (r) => r.apps ?? -1, { number: true }),
    col('blocked', 'Blocked', (r) => some(r, r.blocked ? h('span', { class: 'state warn' }, r.blocked) : 0), (r) => r.blocked ?? -1, { number: true }),
    col('files', 'Files', (r) => some(r, r.files), (r) => r.files ?? -1, { number: true }),
    col('stored', 'Memory', (r) => some(r, bytes(r.stored || 0)), (r) => r.stored ?? -1, { number: true }),
    col('uptime', 'Uptime', (r) => some(r, r.info && duration(r.info.uptime_s)), (r) => r.info?.uptime_s ?? -1, { number: true, optional: true }),
  ], rows, { key: (r) => r.node, open: (r) => ['server', r.node], tone: (r) => (['offline', 'no_server', 'gone'].includes(r.state) ? 'faded' : '') });
}

function blockedShort(S) {
  const rows = list(S, 'blocked').slice(0, 5);
  if (!rows.length) return h('p', { class: 'empty' }, 'No blocked apps.');
  return h('ul', { class: 'waits' }, rows.map((w) => h('li', { key: `${w.node}/${w.id}` },
    h('div', null,
      h('button', { type: 'button', class: 'plain', ...detail('wait', w.node, w.id) }, w.who), h('span', { class: 'quiet' }, ` on ${w.node}, for `), waitedText(S, w)),
    h('div', null, h('span', { class: 'quiet' }, `${w.request} waits for `), path(w.path || w.name), h('span', { class: 'quiet' }, ` ${w.path ? w.reason : ''}`)),
    h('div', { class: 'row' }, verdict(w), h('span', { class: 'quiet' }, writer(w)), waitButtons(w)))));
}

const waitedText = (S, w) => {
  const seconds = waited(S, w);
  return h('strong', { class: seconds >= 60 ? 'long' : '' }, duration(seconds));
};

function verdict(w) {
  const [icon, word, tone] = VERDICTS[w.cause.verdict];
  return badge([icon, w.cause.verdict === 'no_producer' && w.cause.chain.length ? 'Writer blocked' : word, tone]);
}

function writer(w) {
  const first = w.cause.chain[0];
  return first ? `written by ${first.app} (${first.tid}) on ${first.node}` : '';
}

const openHolders = (w) => w.holders.filter((f) => !f.committed);

function waitButtons(w) {
  const files = openHolders(w).map((f) => ({ node: f.node, path: w.path }));
  return h('span', { class: 'actions' },
    w.releasable && button('Release', 'release', { 'data-waits': JSON.stringify([[w.node, w.id]]), title: w.effect }),
    files.length > 0 && button('Commit file', 'commit', { 'data-files': JSON.stringify(files), title: 'Mark the file as complete' }));
}

// The first page while no server answers: how far the node of the monitor is in the tailnet, or the
// form that asks where the servers are.
function nowhere(S) {
  const { status } = S.data, { tailnet, unreachable } = status;
  const again = S.facts.manages && button('Use another configuration', 'locate');
  const errors = unreachable.length > 0 && h('ul', null, unreachable.map((line) => h('li', null, line)));
  const card = (title, ...content) => h('div', { class: 'card' }, h('h1', null, title), content);
  if (tailnet?.state === 'login') {
    return card('Add the monitor to the tailnet',
      h('p', null, 'The configuration has no key. Open this address and log in to add this machine:'),
      h('p', null, h('a', { href: tailnet.url, target: '_blank', rel: 'noopener noreferrer' }, tailnet.url)), again);
  }
  if (tailnet?.state === 'joining') return card('Joining the tailnet…', again);
  if (tailnet?.state === 'failed') {
    return card('Cannot join the tailnet', h('p', { class: 'notice bad pre' }, tailnet.error), h('p', null, 'Retrying.'), again);
  }
  if (tailnet && status.nowhere) {
    return card('No CAPIO server found',
      h('p', null, `The monitor is in the tailnet as ${tailnet.name}, but no machine of the servers is online there. It connects when one is.`), errors, again);
  }
  if (!status.nowhere) return card('No reply from any server', h('p', null, 'Retrying. Errors:'), errors, again);
  return card('Where are the servers?', errors,
    S.facts.manages ? locateForm(S) : h('p', null, 'Start capio-tools with the configuration of the workflow (-c), or with the address of a server (-e).'));
}

// The form that asks for the configuration of the servers.
export function locateForm(S) {
  return h('form', { 'data-submit': 'connect', class: 'locate' },
    h('label', null, 'Workflow configuration',
      h('input', { name: 'config', list: 'paths-config', value: S.locate.config, placeholder: '/path/to/capio.yaml', spellcheck: 'false', autocomplete: 'off', 'data-input': 'path' }),
      h('datalist', { id: 'paths-config' }, S.locate.paths.map((p) => h('option', { value: p, key: p })))),
    S.locate.error && h('p', { class: 'notice bad pre' }, S.locate.error),
    S.locate.done && h('p', { class: 'notice good pre' }, S.locate.done),
    h('div', { class: 'row' },
      h('button', { class: 'main', disabled: S.locate.busy }, 'Connect'),
      S.locate.busy && h('span', { class: 'quiet' }, 'Working…')),
    h('p', { class: 'quiet' }, 'The one that the servers run with. It tells how to find them, in their tailnet or with MTCL. The servers of this machine need none.'));
}

// ---- the network

function network(S, id) {
  const servers = list(S, 'servers');
  const nodes = servers.map((s) => ({
    name: s.node, state: STATES[s.state][2], live: Boolean(s.info), blocked: s.blocked,
    lines: s.info ? [count(s.apps, 'app'), ...(s.blocked ? [`${s.blocked} blocked`] : [])] : [STATES[s.state][1]],
  }));
  const up = nodes.filter((n) => n.live), links = [], relays = new Map(up.map((n) => [n.name, []]));
  up.forEach((a, i) => up.slice(i + 1).forEach((b) => {
    const l = link(S, a.name, b.name);
    const lines = [];
    if (l.apart) lines.push('not connected');
    else if (l.error) lines.push('failed');
    else {
      if (l.us !== null) lines.push(latency(l.us));
      if (l.rates.length) lines.push(rates(l.rates));
    }
    if (l.relayed) for (const n of [a, b]) relays.get(n.name).push(l.tailnet.relay);
    const route = l.tailnet ? `, ${tailnetPath(l.tailnet)}` : '';
    links.push({
      a: a.name, b: b.name, us: l.us, lines,
      state: l.apart ? 'apart' : l.error ? 'failed' : l.relayed ? 'relayed' : 'fine',
      title: `${a.name} – ${b.name}: ${lines.join(', ') || 'not measured'}${route}`,
    });
  }));
  // A server is behind a relay when most of its links are relayed. Those at the other end of these
  // links are not, if they reach the rest directly.
  for (const n of up) {
    const over = relays.get(n.name);
    n.relayed = over.length > (up.length - 1) / 2;
    if (over.length) n.note = `${over.length} of ${count(up.length - 1, 'link')} relayed by ${[...new Set(over)].join(', ')}`;
  }
  const entries = servers.filter((s) => s.info && s.direct).map((s) => ({ name: s.node, label: entryPoint(s.via) }));
  return [map(id, { nodes, links, entries }),
    h('p', { class: 'legend' },
      h('span', null, h('i', { class: 'stroke fine' }), 'connected'),
      links.some((l) => l.state === 'apart') && h('span', null, h('i', { class: 'stroke apart' }), 'not connected'),
      links.some((l) => l.state === 'relayed') && [h('span', null, h('i', { class: 'stroke relayed' }), 'relayed link'),
        up.some((n) => n.relayed) && h('span', { title: 'Most links of the server go through a relay' }, h('i', { class: 'ring relayed' }), 'behind a relay')],
      entries.length > 0 && h('span', null, h('i', { class: 'stroke entry' }), 'monitor entry point'),
      nodes.some((n) => !n.live) && h('span', null, h('i', { class: 'ring' }), 'no server'),
      crowded(up.length) && h('span', null, 'Hover a server for its link speeds'),
      h('span', null, 'Drag to pan, Ctrl+wheel to zoom'))];
}

const entryPoint = (via) => via.replace(/^(mtcl|tailnet):/, '$1 ');

// The speeds from the server of the row to the one of the column.
function matrix(S) {
  const nodes = live(S).map((s) => s.node);
  if (nodes.length < 2) return h('p', { class: 'empty' }, 'Needs two servers up.');
  const level = (us) => (us < 1000 ? 1 : us < 10000 ? 2 : us < 60000 ? 3 : 4);
  const cell = (from, to) => {
    if (from === to) return h('td', { class: 'self' });
    const own = list(S, 'links').find((l) => l.from === from && l.to === to);
    const back = list(S, 'links').find((l) => l.from === to && l.to === from);
    const trip = own?.ping || back?.ping; // a round trip is of both directions
    const error = own?.error, { relayed, tailnet } = link(S, from, to);
    return h('td', { class: [error ? 'failed' : trip ? `level${level(trip.rtt_us_median)}` : '', relayed && 'relayed'].filter(Boolean).join(' '), title: relayed ? tailnetPath(tailnet) : null },
      h('button', { type: 'button', class: 'plain', ...detail('link', from, to), 'aria-label': `From ${from} to ${to}` },
        error ? 'failed' : trip ? h('b', null, latency(trip.rtt_us_median)) : '–',
        h('span', null, own?.probe ? rate(own.probe.mbit_s) : ' '), relayed && h('span', { class: 'relay' }, 'relayed')));
  };
  return h('div', { class: 'scroll', key: 'matrix', tabindex: 0, role: 'region', 'aria-label': 'Server link speeds' },
    h('table', { class: 'matrix' },
      h('thead', null, h('tr', null, h('th', null, 'from ↓ to →'), nodes.map((n) => h('th', { scope: 'col', title: n }, h('bdi', null, n))))),
      h('tbody', null, nodes.map((from) => h('tr', { key: from }, h('th', { scope: 'row', title: from }, h('bdi', null, from)), nodes.map((to) => cell(from, to)))))),
    h('p', { class: 'legend' }, 'Latency: ', ['< 1 ms', '< 10 ms', '< 60 ms', '≥ 60 ms'].map((t, i) => h('span', null, h('i', { class: `box level${i + 1}` }), t)),
      live(S).some((a) => live(S).some((b) => a !== b && link(S, a.node, b.node).relayed)) && h('span', null, h('i', { class: 'box relayed' }), 'relayed'),
      !list(S, 'links').some((l) => l.probe) && h('span', null, 'Bandwidth not measured yet')));
}

function networkView(S) {
  return [
    panel('Network topology', button('Measure links', 'measure', { title: 'Latency and bandwidth of all links (m)' }, 'main'), network(S, 'big')),
    panel('Server link speeds', null, matrix(S)),
    hasTraffic(S) && trafficPanel(S, 'network', tailnetPath),
  ];
}

// ---- the lists

function appsView(S) {
  const old = S.history;
  const tabs = h('div', { class: 'choice', role: 'group', 'aria-label': 'Apps' },
    h('button', { type: 'button', 'aria-pressed': String(!old), 'data-do': 'history', 'data-on': '' }, 'Connected'),
    h('button', { type: 'button', 'aria-pressed': String(old), 'data-do': 'history', 'data-on': '1' }, 'History'));
  if (old) {
    const { rows: all, total } = S.data.history;
    const rows = kept(S, all, (r) => [r.node, r.app, r.through, r.pid, r.tid, r.left_ms ? 'disconnected' : 'connected']);
    return [filters(S, tabs), panel(`App history (${rows.length})`, all.length < total && h('span', { class: 'quiet' }, `last ${all.length} of ${total}`), table(S, 'history', [
      col('app', 'App', (r) => h('b', null, r.app), (r) => r.app, { wide: true }),
      col('node', 'Server', (r) => nodeLink(r.node), (r) => r.node),
      col('through', 'Interface', through, (r) => r.through),
      col('state', 'State', (r) => badge(r.left_ms ? ['○', 'disconnected', 'off'] : ['●', 'connected', 'good']), (r) => (r.left_ms ? 1 : 0)),
      col('connected', 'Connected', (r) => clock(r.connected_ms), (r) => r.connected_ms),
      col('left', 'Disconnected', (r) => (r.left_ms ? clock(r.left_ms) : '–'), (r) => r.left_ms || Infinity),
      col('stayed', 'Duration', (r) => duration(((r.left_ms || now(S)) - r.connected_ms) / 1000), (r) => (r.left_ms || now(S)) - r.connected_ms, { number: true }),
      col('pid', 'PID', (r) => r.pid, (r) => r.pid, { number: true, optional: true }),
      col('tid', 'TID', (r) => r.tid, (r) => r.tid, { number: true, optional: true }),
    ], rows, { key: (r) => `${r.node}/${r.tid}/${r.connected_ms}`, empty: 'No match.' }))];
  }
  const wait = (r) => r.waiter !== null && findWait(S, r.node, r.waiter);
  const rows = kept(S, list(S, 'apps'), (r) => [r.node, r.app, r.through, r.pid, r.tid, wait(r) ? `blocked ${wait(r).name}` : 'running']);
  return [filters(S, tabs), panel(`Connected apps (${rows.length})`, null, table(S, 'apps', [
    col('app', 'App', (r) => h('button', { type: 'button', class: 'plain', ...detail('app', r.node, r.tid) }, r.app), (r) => r.app, { wide: true }),
    col('node', 'Server', (r) => nodeLink(r.node), (r) => r.node),
    col('through', 'Interface', through, (r) => r.through),
    col('state', 'State', (r) => (wait(r) ? badge(['◷', 'blocked', waited(S, wait(r)) >= 60 ? 'bad' : 'warn'], duration(waited(S, wait(r)))) : badge(['●', 'running', 'good'])), (r) => (wait(r) ? -wait(r).seconds : 1)),
    col('doing', 'Activity', (r) => (wait(r) ? [`${wait(r).request} `, path(wait(r).path || '')] : r.writes.length ? ['writes ', path(r.writes.at(-1))] : '–'), null, { wide: true }),
    col('writes', 'Writes', (r) => count(r.writes.length, 'file'), (r) => r.writes.length, { number: true }),
    col('since', 'Duration', (r) => (r.connected_ms ? since(S, r.connected_ms) : '–'), (r) => -(r.connected_ms || 0), { number: true, optional: true }),
    col('pid', 'PID', (r) => r.pid, (r) => r.pid, { number: true, optional: true }),
  ], rows, { key: (r) => `${r.node}/${r.tid}`, open: (r) => ['app', r.node, r.tid], empty: list(S, 'apps').length ? 'No match.' : 'No connected apps.' }))];
}

const fileState = (f) => badge(f.committed ? ['●', 'committed', 'good'] : f.directory ? ['▸', 'directory', 'off'] : ['◌', 'uncommitted', 'warn']);

function growth(S, f) {
  if (!f.writing) return '–';
  if (f.writing.per_second > 0) return `${bytes(f.writing.per_second)}/s`;
  // one refresh without growth says nothing
  if (now(S) - f.writing.changed_ms < 10000) return '–';
  return h('span', { class: 'quiet' }, `idle ${since(S, f.writing.changed_ms)}`);
}

export const fileKey = (f) => `${f.node}\n${f.memory ? 1 : 0}\n${f.path}`;

function filesView(S) {
  const F = S.files, grouped = F.grouped;
  const { rows, total, page } = F.data || { rows: [], total: 0, page: 1 };
  const kept = S.tables.files ||= {};
  const tab = (on, text) => h('button', { type: 'button', 'aria-pressed': String(grouped === on), 'data-do': 'files', 'data-grouped': on ? '1' : '' }, text);
  const inside = (r) => ({ 'data-do': 'files', 'data-within': r.path });
  const word = (r) => (r.waits ? h('span', { class: 'state warn' }, count(r.waits, 'app')) : '–');
  const options = { paged: { page, size: kept.size || SIZE, total }, empty: !F.data ? 'Loading…' : list(S, 'servers').some((s) => s.files) ? 'No match.' : 'No files.' };
  const sorted = () => 0; // the backend sorts them
  const body = grouped ? table(S, 'files', [
    col('path', 'Directory', (r) => h('button', { type: 'button', class: 'plain', ...inside(r) }, path(r.path)), sorted, { wide: true }),
    col('node', 'Servers', (r) => (r.nodes.length === 1 ? nodeLink(r.nodes[0]) : h('span', { title: r.nodes.join(', ') }, count(r.nodes.length, 'server'))), sorted),
    col('files', 'Files', (r) => r.files.toLocaleString('en-US'), sorted, { number: true }),
    col('uncommitted', 'Uncommitted', (r) => r.uncommitted, sorted, { number: true }),
    col('size', 'Size', (r) => bytes(r.size), sorted, { number: true }),
    col('waits', 'Waiters', word, sorted, { number: true }),
  ], rows, { ...options, key: (r) => r.path }) : table(S, 'files', [
    col('path', 'Path', (r) => h('button', { type: 'button', class: 'plain', ...detail('file', r.node, r.memory, r.path) }, path(r.path)), sorted, { wide: true }),
    col('node', 'Server', (r) => nodeLink(r.node), sorted),
    col('state', 'State', fileState, sorted),
    col('size', 'Size', (r) => bytes(r.size), sorted, { number: true }),
    col('growth', 'Write rate', (r) => growth(S, r), sorted, { number: true }),
    col('open', 'Open by', (r) => count(new Set(r.open.map((o) => o.tid)).size, 'app'), sorted, { number: true, optional: true }),
    col('waits', 'Waiters', word, sorted, { number: true }),
    col('held', 'Storage', (r) => (r.memory ? 'memory' : 'disk'), sorted, { optional: true }),
    col('view', '', (r) => button('View', 'content', { 'data-file': JSON.stringify([r.node, r.path]) })),
  ], rows, { ...options, key: fileKey, open: (r) => ['file', r.node, r.memory, r.path] });
  return [
    filters(S, h('div', { class: 'choice', role: 'group', 'aria-label': 'Rows' }, tab(false, 'Files'), tab(true, 'Directories')),
      h('label', { class: 'check' }, h('input', { type: 'checkbox', 'data-do': 'toggle', 'data-name': 'unfinished', checked: S.unfinished }), 'Uncommitted only')),
    S.data.files.truncated.map((t) => h('p', { class: 'notice warn', key: t.node }, `${t.node} lists its first ${t.listed.toLocaleString('en-US')} files only: a CAPIO server does not list more.`)),
    F.error && h('p', { class: 'notice bad' }, F.error),
    panel(`${grouped ? 'Directories' : 'Files'} (${total.toLocaleString('en-US')})`,
      F.within !== null && !grouped && h('span', { class: 'within' }, 'in ', path(F.within), ' ', button('✕', 'files', { title: 'Show every directory', 'aria-label': 'Show every directory' }, 'plain')), body)];
}

export const waitKey = (w) => `${w.node}/${w.id}`;
export const blockedRows = (S) => kept(S, list(S, 'blocked'), (w) => [w.node, w.who, w.name, VERDICTS[w.cause.verdict][1]]);

function blockedView(S) {
  const rows = blockedRows(S), marked = rows.filter((w) => S.marked.has(waitKey(w)));
  const free = marked.filter((w) => w.releasable), files = new Map();
  for (const w of marked) for (const f of openHolders(w)) files.set(`${f.node}\n${w.path}`, { node: f.node, path: w.path });
  const order = Object.keys(VERDICTS);
  return [filters(S,
    marked.length > 0 && button(`Release ${marked.length === free.length ? free.length : `${free.length} of ${marked.length}`} selected`, 'release', { 'data-waits': JSON.stringify(free.map((w) => [w.node, w.id])), disabled: !free.length }, 'danger'),
    marked.length > 0 && files.size > 0 && button(`Commit ${count(files.size, 'file')}`, 'commit', { 'data-files': JSON.stringify([...files.values()]) }, 'danger')),
    panel(`Blocked apps (${rows.length})`, null, table(S, 'blocked', [
      col('waited', 'Blocked for', (w) => waitedText(S, w), (w) => w.seconds, { number: true }),
      col('who', 'App', (w) => h('button', { type: 'button', class: 'plain', ...detail('wait', w.node, w.id) }, w.who), (w) => w.who),
      col('path', 'Waiting for', (w) => [`${w.request} of `, path(w.path || w.name), h('span', { class: 'quiet' }, w.path ? ` ${w.reason}` : '')], (w) => w.path || w.name, { wide: true }),
      col('cause', 'Cause', (w) => [verdict(w), h('div', { class: 'quiet' }, writer(w))], (w) => order.indexOf(w.cause.verdict)),
      col('node', 'Server', (w) => nodeLink(w.node), (w) => w.node),
      col('actions', '', waitButtons),
    ], rows, { key: waitKey, open: (w) => ['wait', w.node, w.id], mark: true, empty: list(S, 'blocked').length ? 'No match.' : 'No blocked apps.' })),
  ];
}

const eventList = (S, events) => (events.length ? h('ul', { class: 'events' }, events.map((e) => {
  const [icon, word, tone] = EVENTS[e.kind];
  return h('li', { key: e.number }, h('time', null, clock(e.ms)), badge([icon, word, tone]), e.node && nodeLink(e.node), h('span', { class: 'what' }, e.text));
})) : h('p', { class: 'empty' }, 'No events yet.'));

function eventsView(S) {
  const rows = kept(S, list(S, 'events'), (e) => [e.node, e.text, EVENTS[e.kind][1]]).filter((e) => !S.eventGroup || EVENTS[e.kind][3] === S.eventGroup).reverse();
  const { rows: shown, at } = paged(S, 'events', rows);
  return [filters(S, h('div', { class: 'choice', role: 'group', 'aria-label': 'Event type' }, ['', ...EVENT_GROUPS].map((g) =>
    h('button', { type: 'button', 'aria-pressed': String(S.eventGroup === g), 'data-do': 'event-group', 'data-group': g }, g || 'all')))),
    panel(`Events (${rows.length})`, h('span', { class: 'quiet' }, 'last 1000'), at.total > at.size && pager('events', at, 'top'), eventList(S, shown), pager('events', at))];
}

// ---- the console

const ARGUMENTS = {
  PING: ['node2 10', 'target server, round trips'], PROBE: ['node2 8388608', 'target server, bytes'],
  FILES: ['/data', 'path prefix (optional)'], COMMIT: ['/data/file', 'file path'],
  RELEASE: ['12', 'waiter id, from WAITERS'], READ: ['0 4096 /data/file', 'offset, length, path'],
};

function consoleView(S) {
  const c = S.console, [example, hint] = ARGUMENTS[c.request] || ['', 'No arguments'];
  return [panel('Server request', null, h('form', { 'data-submit': 'request', class: 'console' },
    h('label', null, 'Server', h('select', { name: 'node', 'data-input': 'console', value: c.node || live(S)[0]?.node || '' }, live(S).map((s) => h('option', { value: s.node, key: s.node }, s.node)))),
    h('label', null, 'Request', h('select', { name: 'request', 'data-input': 'console', value: c.request }, S.facts.requests.filter((r) => r.name !== 'HELLO').map((r) => h('option', { value: r.name, key: r.name }, r.changes ? `${r.name} (modifies)` : r.name)))),
    h('label', { class: 'grow' }, 'Arguments', h('input', { name: 'args', value: c.args, placeholder: example, autocomplete: 'off', spellcheck: 'false', 'data-input': 'console' })),
    h('button', { class: 'main', disabled: c.busy }, c.busy ? 'Sending…' : 'Send')), h('p', { class: 'quiet' }, hint)),
  c.log.length > 0 && panel('Replies', button('Clear', 'clear-console'), c.log.map((entry) =>
    h('article', { key: entry.id, class: 'reply' }, h('header', null, h('code', null, entry.asked), h('span', { class: 'quiet' }, `${clock(entry.ms)}, ${entry.took} ms`),
        structured(entry) && button(entry.raw ? 'Table' : 'Raw JSON', 'raw', { 'data-id': entry.id })),
      entry.ok ? reply(entry) : h('pre', { class: 'failed', tabindex: 0 }, entry.error))))];
}

const VIEW = { overview, apps: appsView, files: filesView, blocked: blockedView, network: networkView, events: eventsView, console: consoleView, tailnet: tailnetView };

// ---- the details

// The title and the content of the drawer; none when what it was about is not there any more.
export function drawer(S) {
  const [what, ...key] = S.detail;
  const made = { server: serverDetail, app: appDetail, file: fileDetail, wait: waitDetail, link: linkDetail, machine: machineDetail }[what]?.(S, ...key);
  const [title, body] = made || ['Not found', h('p', null, { app: 'The app disconnected.', wait: 'The app is no longer blocked.', file: 'No server holds this file.', machine: 'The machine is not in the tailnet.' }[what] || 'The server is no longer listed.')];
  return h('div', null, h('header', null, h('h2', null, h('bdi', null, title)), button('✕', 'close', { 'aria-label': 'Close details' }, 'plain')), body);
}

function serverDetail(S, node) {
  const s = list(S, 'servers').find((row) => row.node === node);
  if (!s) return null;
  const m = s.machine, i = s.info;
  const advice = {
    control_off: 'Control service off. Restart the server with -o capio.control.enabled=true.',
    no_server: 'In the tailnet, but not running a known CAPIO server.',
    offline: 'Not connected to the tailnet.',
    gone: 'No server lists it: it ended, or its network is down.',
  }[s.state];
  const others = live(S).filter((o) => o.node !== node && i);
  const apps = list(S, 'apps').filter((a) => a.node === node);
  return [node, [
    h('p', null, badge(STATES[s.state], s.since_ms && since(S, s.since_ms))),
    advice && h('p', null, advice),
    s.error && s.state !== 'control_off' && h('p', { class: 'notice bad' }, s.error),
    s.network_error && h('p', { class: 'notice warn' }, s.network_error),
    i && h('p', { class: 'row' }, button('Configuration', 'config', { 'data-node': node }), button('Apps', 'go', { 'data-view': 'apps', 'data-server': node }), button('Files', 'go', { 'data-view': 'files', 'data-server': node })),
    h('dl', null,
      i && [field('Workflow', i.workflow), field('Backend', `${i.backend}, ${i.discovery} discovery`), i.root && field('Root directory', path(i.root)),
        field('Process', `pid ${i.pid}, CAPIO ${i.version}`), field('Uptime', duration(i.uptime_s)),
        field('Data', `${count(s.files, 'file')}, ${bytes(s.stored)} in memory`)],
      s.via && field('Connection', s.direct ? `direct, ${s.via}` : `via ${s.relay || s.via}`),
      s.answered_ms && field('Last reply', i ? `${since(S, s.answered_ms)} ago` : clock(s.answered_ms)), i && s.listed_ms && field('File list', `read ${since(S, s.listed_ms)} ago`),
      m && field('Tailnet', `${m.online ? 'online' : 'offline'}${m.host && m.host !== node ? `, as ${m.host}` : ''}`),
      m && !m.online && Date.parse(m.last_seen) > 0 && field('Last seen', `${clock(Date.parse(m.last_seen))}, ${since(S, Date.parse(m.last_seen))} ago`),
      m?.addresses.length > 0 && field('Addresses', m.addresses.join(' ')),
      m?.tags.length > 0 && field('Tags', m.tags.join(' '))),
    others.length > 0 && [h('h3', null, 'Links'), h('ul', { class: 'lines' }, others.map((o) => {
      const l = link(S, node, o.node);
      const parts = [l.apart && 'not connected', l.us !== null && latency(l.us), l.rates.length > 0 && rates(l.rates), l.tailnet && tailnetPath(l.tailnet)].filter(Boolean);
      return h('li', { key: o.node }, h('button', { type: 'button', class: 'plain', ...detail('link', node, o.node) }, o.node), h('span', { class: 'quiet' }, parts.join(', ') || 'not measured'));
    }))],
    apps.length > 0 && [h('h3', null, 'Apps'), h('ul', { class: 'lines' }, apps.map((a) => {
      const w = a.waiter !== null && findWait(S, node, a.waiter);
      return h('li', { key: a.tid }, h('button', { type: 'button', class: 'plain', ...detail('app', node, a.tid) }, a.app), through(a), w ? badge(['◷', 'blocked', 'warn'], duration(waited(S, w))) : badge(['●', 'running', 'good']));
    }))],
  ]];
}

function appDetail(S, node, tid) {
  const a = findApp(S, node, tid);
  if (!a) return null;
  const w = a.waiter !== null && findWait(S, node, a.waiter);
  return [a.app, [
    h('p', null, w ? badge(['◷', 'blocked', 'warn'], duration(waited(S, w))) : badge(['●', 'running', 'good'])),
    h('dl', null, field('Server', nodeLink(node)), field('Interface', through(a)), field('Process', `pid ${a.pid}, thread ${a.tid}`),
      a.connected_ms && field('Connected', `${clock(a.connected_ms)}, ${since(S, a.connected_ms)} ago`)),
    w && why(S, w),
    h('h3', null, a.writes.length ? `Files written (${a.writes.length})` : 'No files written'),
    h('ul', { class: 'lines' }, a.writes.slice(0, 200).map((p) => h('li', { key: p }, path(p)))),
  ]];
}

function waitDetail(S, node, id) {
  const w = findWait(S, node, id);
  return w && [w.who, [why(S, w), findApp(S, node, w.tid) && h('p', null, h('button', { type: 'button', class: 'plain', ...detail('app', node, w.tid) }, 'App details'))]];
}

// Why an app waits, step by step, and what can be done.
function why(S, w) {
  const uncommitted = openHolders(w);
  const steps = [h('li', null, h('b', null, w.who), ` on ${w.node} waits in ${w.request} for`, h('div', null, path(w.path || w.name)), w.path && w.reason)];
  let circle = false;
  w.cause.chain.forEach((p, i) => {
    const again = p.node === w.node && p.tid === w.tid;
    circle ||= again;
    steps.push(h('li', null, h('b', null, `${p.app} (${p.tid})`), ` on ${p.node} writes it`,
      again || (w.cause.verdict === 'deadlock' && i === w.cause.chain.length - 1) ? ', and is in this chain already.' : p.waits_for ? [', but waits itself for', h('div', null, path(p.waits_for))] : ', and is running.'));
  });
  const conclusion = {
    deadlock: ['bad', 'Circular wait. Release an app or commit a file to break it.'],
    running: ['good', 'Ends when the writer writes or commits the file.'],
    no_producer: ['warn', w.cause.chain.length ? 'No connected app writes the last file of the chain.'
      : w.holders.length ? 'The file has no writer: the wait will not end by itself.'
        : 'The file does not exist and has no writer. Its producer has not started, has ended, or uses another path.'],
  }[w.cause.verdict];
  return [h('h3', null, 'Cause'), h('p', null, 'Blocked for ', waitedText(S, w)), h('ol', { class: 'steps' }, steps),
    conclusion && h('p', { class: `notice ${conclusion[0]}` }, conclusion[1]),
    w.holders.length > 0 && [h('h3', null, 'File copies'), h('ul', { class: 'lines' }, w.holders.map((f) => h('li', { key: `${f.node}${f.memory}` }, nodeLink(f.node), h('span', null, bytes(f.size)), fileState(f), !f.directory && button('View', 'content', { 'data-file': JSON.stringify([f.node, w.path]) }))))],
    (w.releasable || uncommitted.length > 0) && [h('h3', null, 'Actions'), h('ul', { class: 'plainlist' },
      w.releasable && h('li', null, `Release: ${w.effect}.`),
      uncommitted.length > 0 && h('li', null, 'Commit file: marks it as complete, with its current content.')), h('p', null, waitButtons(w))]];
}

function fileDetail(S, node, memory, name) {
  if (S.file?.key !== fileKey({ node, memory, path: name })) return [name, h('p', { class: 'empty' }, 'Loading…')];
  const f = S.file.row;
  if (!f) return null;
  const waits = list(S, 'blocked').filter((w) => w.path === name);
  return [name.slice(name.replace(/\/+$/, '').lastIndexOf('/') + 1) || name, [
    h('p', null, path(name)), h('p', null, fileState(f)),
    !f.directory && h('p', { class: 'row' }, button('View content', 'content', { 'data-file': JSON.stringify([node, name]) }), !f.committed && button('Commit', 'commit', { 'data-files': JSON.stringify([{ node, path: name }]) }, 'danger')),
    h('dl', null, field('Server', nodeLink(node), memory ? ', memory' : ', disk'), !f.directory && field('Size', bytes(f.size)),
      memory && !f.directory && f.stored !== f.size && field('Local size', bytes(f.stored)), f.writing && field('Write rate', growth(S, f)),
      f.home && f.home !== node && field('Home', nodeLink(f.home))),
    f.open.length > 0 && [h('h3', null, 'Open by'), h('ul', { class: 'lines' }, f.open.slice(0, 200).map((o) => h('li', { key: `${o.tid}/${o.fd}` },
      h('b', null, findApp(S, node, o.tid)?.app || 'disconnected app'), h('span', { class: 'quiet' }, `thread ${o.tid}, descriptor ${o.fd}`))))],
    waits.length > 0 && [h('h3', null, 'Waiters'), h('ul', { class: 'lines' }, waits.map((w) => h('li', { key: waitKey(w) },
      h('button', { type: 'button', class: 'plain', ...detail('wait', w.node, w.id) }, w.who), h('span', { class: 'quiet' }, `on ${w.node}, for ${duration(waited(S, w))}`))))],
  ]];
}

function linkDetail(S, a, b) {
  const l = link(S, a, b);
  const way = (from, to, record) => [h('h3', null, `${from} → ${to}`), record ? h('dl', null,
    record.ping && field('Latency', h('b', null, latency(record.ping.rtt_us_median)), ` between ${latency(record.ping.rtt_us_min)} and ${latency(record.ping.rtt_us_max)}`),
    record.probe && field('Bandwidth', h('b', null, rate(record.probe.mbit_s)), ` with ${bytes(record.probe.bytes)}`),
    record.error && field('Failed', record.error), field('Measured', `${since(S, record.measured_ms)} ago`)) : h('p', { class: 'quiet' }, 'Not measured yet.')];
  // a round trip is of both directions, wherever it is measured from
  const trips = [...(l.there?.trips || []), ...(l.back?.trips || [])].sort((x, y) => x[0] - y[0]);
  const speeds = [[a, b, l.there, 'one'], [b, a, l.back, 'two']].map(([from, to, r, color]) => ({ name: `${from} → ${to}`, color, points: r?.rates || [] })).filter((s) => s.points.length);
  const t = l.tailnet;
  return [`${a} – ${b}`, [
    l.apart && h('p', { class: 'notice bad' }, 'Not connected: files cannot move between these servers.'),
    h('p', null, button('Measure link', 'measure', { 'data-links': JSON.stringify([[a, b], [b, a]]) })),
    way(a, b, l.there), way(b, a, l.back),
    trips.length > 1 && [h('h3', null, 'Latency history'), lineChart({ id: 'trips', label: 'Latency history', series: [{ name: 'latency', color: 'one', points: trips }], format: latency })],
    speeds.some((s) => s.points.length > 1) && [h('h3', null, 'Bandwidth history'), lineChart({ id: 'rates', label: 'Bandwidth history', series: speeds, format: rate })],
    t && [h('h3', null, 'Tailnet'), h('dl', null, field('Path', tailnetPath(t)), t.direct && field('Address', t.direct),
      field('Traffic', `${bytes(t.received)} received, ${bytes(t.sent)} sent`))],
  ]];
}
