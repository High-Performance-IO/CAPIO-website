// What the page shows, from the state `S` that `app.js` keeps. Nothing here changes the state or asks
// the backend: an element says with `data-do` which action of `app.js` it is for.

import { h, bytes, clock, count, duration, latency, lineChart, rate, sparkline } from './dom.js';
import { map } from './map.js';

export const VIEWS = [
  ['overview', 'Overview'], ['apps', 'Apps'], ['files', 'Files'], ['blocked', 'Blocked'],
  ['network', 'Network'], ['events', 'Events'], ['console', 'Console'],
];

// The icon, the word and the tone of each state of a server.
const STATES = {
  up: ['●', 'up', 'good'],
  partial: ['◐', 'answers in part', 'warn'],
  control_off: ['◐', 'control service off', 'warn'],
  no_answer: ['✕', 'no answer', 'bad'],
  gone: ['✕', 'gone', 'bad'],
  offline: ['○', 'offline', 'off'],
  no_server: ['○', 'no CAPIO server', 'off'],
};

const EVENTS = {
  server_up: ['▲', 'server up', 'good', 'servers'], server_down: ['▼', 'server down', 'bad', 'servers'],
  connected: ['+', 'app connected', 'good', 'apps'], left: ['−', 'app left', 'off', 'apps'],
  blocked: ['◷', 'blocked', 'warn', 'waits'], unblocked: ['▸', 'unblocked', 'good', 'waits'],
  committed: ['✓', 'committed', 'good', 'files'],
  action: ['»', 'you', 'off', 'you'], problem: ['!', 'problem', 'bad', 'problems'],
};
export const EVENT_GROUPS = ['servers', 'apps', 'waits', 'files', 'you', 'problems'];

const VERDICTS = {
  deadlock: ['✕', 'Deadlock', 'bad'],
  no_producer: ['!', 'Nobody writes it', 'warn'],
  running: ['●', 'Its writer is running', 'good'],
  unknown: ['○', 'Cause unknown', 'off'],
};

const KINDS = { 'posix-memory': 'one', 'posix-fs': 'two', libcapio: 'three', pycapio: 'four' };

// ---- pieces

const badge = ([icon, word, tone], more) => h('span', { class: `state ${tone}` }, h('i', { 'aria-hidden': 'true' }, icon), word, more && ` ${more}`);
const button = (text, action, data = {}, kind = '') => h('button', { type: 'button', class: kind, 'data-do': action, ...data }, text);
const detail = (...key) => ({ 'data-do': 'open', 'data-detail': JSON.stringify(key) });
const nodeLink = (node) => h('button', { type: 'button', class: 'plain', ...detail('server', node) }, h('bdi', null, node));
const through = (row) => h('span', { class: 'kind' }, h('i', { class: `dot ${KINDS[row.kind] || 'other'}` }), row.through);

// A path, with its last part brighter: that is what tells two of them apart.
export function path(text) {
  const cut = text.replace(/\/+$/, '').lastIndexOf('/') + 1;
  return h('bdi', { class: 'path', title: text }, h('span', null, text.slice(0, cut)), text.slice(cut));
}

const panel = (title, tools, ...body) => h('section', { class: 'panel' },
  h('header', null, h('h2', null, title), h('div', { class: 'tools' }, tools)), ...body);

const field = (name, ...value) => h('div', { class: 'field' }, h('dt', null, name), h('dd', null, ...value));

const list = (S, name) => S.data[name] || [];
export const live = (S) => list(S, 'servers').filter((s) => s.info);
export const now = (S) => (S.paused ? S.pausedAt : Date.now()) + S.offset;
const since = (S, ms) => duration((now(S) - ms) / 1000);
// A wait goes on between two refreshes.
export const waited = (S, row) => row.seconds + Math.max(0, now(S) - (S.data.status?.taken_ms || now(S))) / 1000;
export const findApp = (S, node, tid) => list(S, 'apps').find((a) => a.node === node && a.tid === tid);
export const findWait = (S, node, id) => list(S, 'blocked').find((w) => w.node === node && w.id === id);

// How old what shows is, and whether that is too old.
export function freshness(S) {
  const taken = S.data.status?.taken_ms;
  const age = taken ? (now(S) - taken) / 1000 : null;
  return { age, stale: age !== null && age > Math.max(8, S.facts.interval * 3 + 2) };
}

function link(S, a, b) {
  const [there, back] = [[a, b], [b, a]].map(([from, to]) => list(S, 'links').find((l) => l.from === from && l.to === to));
  const mean = (values) => (values.length ? values.reduce((x, y) => x + y) / values.length : null);
  const both = [there, back].filter(Boolean);
  const rates = both.filter((l) => l.probe).map((l) => l.probe.mbit_s);
  const server = (name) => list(S, 'servers').find((s) => s.node === name);
  const same = (x, y) => x.toLowerCase() === y.toLowerCase();
  const tailnet = (server(a)?.tailnet || []).find((p) => same(p.peer, b)) || (server(b)?.tailnet || []).find((p) => same(p.peer, a));
  const sees = (from, to) => !server(from)?.sees || server(from).sees.includes(to);
  return {
    there, back, tailnet, rates,
    us: mean(both.filter((l) => l.ping).map((l) => l.ping.rtt_us_median)),
    error: both.map((l) => l.error).find(Boolean),
    apart: !sees(a, b) || !sees(b, a),
  };
}

const rates = (values) => {
  const low = Math.min(...values), high = Math.max(...values);
  return high <= low * 1.1 ? rate(high) : `${rate(low)} – ${rate(high)}`;
};

const tailnetPath = (t) => (!t.online ? 'offline' : t.direct ? 'direct' : t.relay ? `relayed by ${t.relay}` : 'no path yet');

// ---- the frame

export function render(S) {
  if (S.phase === 'login') return login(S);
  if (!S.facts || !S.data.status) {
    return h('main', { class: 'alone' }, h('p', null, S.phase === 'lost' ? 'The dashboard does not answer. Is capio-monitor running?' : 'Connecting to the dashboard.'));
  }
  const { age, stale } = freshness(S);
  const lost = S.phase === 'lost';
  const [tone, word] = lost ? ['bad', 'Connection lost'] : S.paused ? ['warn', 'Paused'] : stale ? ['warn', 'Out of date'] : ['good', 'Live'];
  const counts = { blocked: list(S, 'blocked').length, apps: list(S, 'apps').length, files: S.data.files.rows.filter((f) => !f.directory).length + (S.data.files.total - S.data.files.rows.length) };
  const workflow = S.data.status.workflows.filter(Boolean).join(', ');
  const m = S.data.status.measuring;
  return h('div', { class: `frame ${lost || stale ? 'old' : ''}` },
    h('header', { class: 'top' },
      h('div', { class: 'brand' }, h('strong', null, workflow || 'capio-monitor'), h('span', { class: 'quiet' }, workflow ? 'CAPIO workflow' : 'no workflow')),
      h('nav', { 'aria-label': 'Views' }, VIEWS.map(([id, title]) =>
        h('a', { href: `#/${id}`, 'aria-current': S.view === id ? 'page' : null }, title,
          counts[id] > 0 && h('span', { class: `count ${id === 'blocked' ? 'warn' : ''}` }, counts[id])))),
      h('div', { class: 'tools' },
        h('span', { class: `state ${tone}`, title: 'How old what the page shows is' }, h('i', { 'aria-hidden': 'true' }, '●'), word, age !== null && h('span', { class: 'quiet' }, `${duration(age)} ago`)),
        button(S.paused ? 'Resume' : 'Pause', 'pause', { title: 'Keep what the page shows still (p)' }),
        S.facts.manages && button('Connect', 'locate', { title: 'Choose or start a server on this machine (o)' }),
        button('Theme', 'theme', { title: `Colours: ${S.theme}` }),
        button('?', 'help', { title: 'Help and keys (?)', 'aria-label': 'Help' }))),
    m && h('div', { class: 'progress', role: 'status' },
      h('progress', { max: m.total, value: m.done, 'aria-label': 'Measure of the links' }),
      `Measuring the links: ${m.done} of ${m.total}`, m.link && `, now ${m.link[0]} → ${m.link[1]}`),
    lost && h('p', { class: 'notice bad' }, 'The page has lost capio-monitor and tries again every few seconds. What follows is the last it knew.'),
    !lost && stale && !S.paused && h('p', { class: 'notice warn' }, `The last refresh was ${duration(age)} ago. A server probably takes long to answer; what follows may have changed.`),
    h('main', { class: `view-${S.view}` }, VIEW[S.view](S)));
}

function login(S) {
  return h('main', { class: 'alone' }, h('form', { 'data-submit': 'login', class: 'card' },
    h('h1', null, 'capio-monitor'),
    h('p', null, 'Open the link that capio-monitor printed in its terminal, or paste the access token at its end.'),
    h('label', null, 'Access token', h('input', { name: 'token', type: 'password', autocomplete: 'off', required: true })),
    S.loginError && h('p', { class: 'notice bad' }, S.loginError),
    h('button', { class: 'main' }, 'Open the dashboard')));
}

// ---- a table

// `columns` are { id, title, cell(row), sort(row), number, optional, wide }. The order and the number
// of rows shown are kept in S.tables[name].
function table(S, name, columns, rows, { key, open, empty, tone, mark } = {}) {
  const kept = S.tables[name] ||= {};
  const by = columns.find((c) => c.id === kept.sort);
  let sorted = rows;
  if (by) {
    const compare = (a, b) => (typeof a === 'string' ? a.localeCompare(b, undefined, { numeric: true }) : a - b);
    sorted = [...rows].sort((a, b) => compare(by.sort(a), by.sort(b)) * (kept.down ? -1 : 1));
  }
  const most = kept.most || 200;
  if (!rows.length) return h('p', { class: 'empty' }, empty || 'Nothing to show.');
  const cls = (c) => [c.number && 'number', c.optional && 'optional', c.wide && 'wide'].filter(Boolean).join(' ');
  return h('div', { class: 'scroll', key: `table-${name}`, tabindex: 0, role: 'region', 'aria-label': name },
    h('table', null,
      h('thead', null, h('tr', null,
        mark && h('th', { class: 'mark' }, h('input', { type: 'checkbox', 'aria-label': 'Mark every row', 'data-do': 'mark-all', checked: rows.every((r) => S.marked.has(key(r))) })),
        columns.map((c) => h('th', { class: cls(c), scope: 'col', 'aria-sort': by === c ? (kept.down ? 'descending' : 'ascending') : null },
          c.sort ? button([c.title, by === c && (kept.down ? ' ↓' : ' ↑')], 'sort', { 'data-table': name, 'data-column': c.id }, 'plain') : c.title)))),
      h('tbody', null, sorted.slice(0, most).map((row) =>
        h('tr', { key: key(row), class: tone?.(row) || '', ...(open ? detail(...open(row)) : {}) },
          mark && h('td', { class: 'mark' }, h('input', { type: 'checkbox', 'aria-label': 'Mark this row', 'data-do': 'mark', 'data-key': key(row), checked: S.marked.has(key(row)) })),
          columns.map((c) => h('td', { class: cls(c) }, c.cell(row))))))),
    rows.length > most && h('p', { class: 'empty' }, `${most} of ${rows.length} rows. `, button('Show more', 'more', { 'data-table': name })));
}

const col = (id, title, cell, sort, more) => ({ id, title, cell, sort, ...more });

// The filters of a list: words, and a server.
function filters(S, ...more) {
  const nodes = [...new Set(list(S, 'servers').filter((s) => s.info).map((s) => s.node))];
  return h('div', { class: 'filters' },
    h('input', { type: 'search', id: 'filter', placeholder: 'Filter ( / )', 'aria-label': 'Keep the rows with these words', 'data-input': 'filter', value: S.filter }),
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

function overview(S) {
  if (!list(S, 'servers').length) return nowhere(S);
  const points = list(S, 'points'), last = points.at(-1) || [0, 0, 0, 0, 0];
  const servers = list(S, 'servers');
  const expected = servers.filter((s) => s.info || ['no_answer', 'gone', 'control_off'].includes(s.state)).length;
  const files = S.data.files.rows.filter((f) => !f.directory);
  const writing = files.filter((f) => !f.committed).length;
  const tile = (title, value, note, series, view, tone) => h('a', { class: `tile ${tone || ''}`, href: `#/${view}` },
    h('span', { class: 'quiet' }, title), h('strong', null, value), h('span', { class: 'quiet' }, note), sparkline(series));
  const blockedRows = list(S, 'blocked');
  const apps = list(S, 'apps').length;
  return [
    healthBanner(S),
    h('div', { class: 'tiles' },
      tile('Servers that answer', `${live(S).length} of ${expected}`, count(servers.filter((s) => ['offline', 'no_server'].includes(s.state)).length, 'other machine'), points.map((p) => p[1]), 'network'),
      tile('Connected apps', apps, `${apps - new Set(blockedRows.map((w) => `${w.node}/${w.tid}`)).size} running`, points.map((p) => p[2]), 'apps'),
      tile('Blocked apps', blockedRows.length, blockedRows.length ? `longest ${duration(waited(S, blockedRows[0]))}` : 'none waits', points.map((p) => p[3]), 'blocked', blockedRows.length ? 'warn' : ''),
      tile('Data in memory', bytes(last[4]), `${count(files.length, 'file')}, ${writing} being written`, points.map((p) => p[4]), 'files')),
    h('div', { class: 'grid' },
      h('div', { class: 'stack' },
        panel('Servers', null, serverTable(S)),
        panel('Blocked, and why', blockedRows.length > 5 && h('a', { href: '#/blocked' }, `All ${blockedRows.length}`), blockedShort(S)),
        panel('Apps over time', null, lineChart({
          id: 'apps', label: 'Connected and blocked apps over time', whole: true, format: (v) => String(Math.round(v)), height: 150,
          series: [{ name: 'connected', color: 'one', points: points.map((p) => [p[0], p[2]]) }, { name: 'blocked', color: 'two', points: points.map((p) => [p[0], p[3]]) }],
        }))),
      h('div', { class: 'stack' },
        panel('Who is connected to whom', button('Measure the links', 'measure', { title: 'Round trip and bandwidth of every link (m)' }), network(S, 'small', 520, 310)),
        panel('Speed between servers', null, matrix(S)),
        panel('What just happened', h('a', { href: '#/events' }, 'All events'), eventList(S, list(S, 'events').slice(-10).reverse())))),
  ];
}

function healthBanner(S) {
  const problems = list(S, 'health');
  if (!problems.length) return h('section', { class: 'health good' }, h('strong', null, '✓ Everything is healthy'), h('span', { class: 'quiet' }, 'Every server answers, and no app has been blocked for long.'));
  const bad = problems.some((p) => p.level === 'bad');
  const go = (p) => {
    if (!p.key || p.view === 'overview' || p.view === 'files') return { 'data-do': 'go', 'data-view': p.view };
    if (p.view === 'server') return detail('server', p.key);
    return p.view === 'blocked' ? detail('wait', ...p.key) : detail('link', ...p.key);
  };
  return h('section', { class: `health ${bad ? 'bad' : 'warn'}` },
    h('strong', null, bad ? `✕ ${count(problems.length, 'problem')}` : `! ${count(problems.length, 'thing')} to look at`),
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
    col('state', 'State', (r) => badge(STATES[r.state], r.since_ms && since(S, r.since_ms)), (r) => Object.keys(STATES).indexOf(r.state)),
    col('apps', 'Apps', (r) => some(r, r.apps), (r) => r.apps ?? -1, { number: true }),
    col('blocked', 'Blocked', (r) => some(r, r.blocked ? h('span', { class: 'state warn' }, r.blocked) : 0), (r) => r.blocked ?? -1, { number: true }),
    col('files', 'Files', (r) => some(r, r.files), (r) => r.files ?? -1, { number: true }),
    col('stored', 'In memory', (r) => some(r, bytes(r.stored || 0)), (r) => r.stored ?? -1, { number: true }),
    col('uptime', 'Up for', (r) => some(r, r.info && duration(r.info.uptime_s)), (r) => r.info?.uptime_s ?? -1, { number: true, optional: true }),
  ], rows, { key: (r) => r.node, open: (r) => ['server', r.node], tone: (r) => (['offline', 'no_server', 'gone'].includes(r.state) ? 'faded' : '') });
}

function blockedShort(S) {
  const rows = list(S, 'blocked').slice(0, 5);
  if (!rows.length) return h('p', { class: 'empty' }, 'No app waits.');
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
  return badge([icon, w.cause.verdict === 'no_producer' && w.cause.chain.length ? 'Its writer is stuck' : word, tone]);
}

function writer(w) {
  const first = w.cause.chain[0];
  return first ? `written by ${first.app} (${first.tid}) on ${first.node}` : '';
}

const openHolders = (w) => w.holders.filter((f) => !f.committed);

function waitButtons(w) {
  const files = openHolders(w).map((f) => ({ node: f.node, path: w.path }));
  return h('span', { class: 'actions' },
    w.releasable && button('Release', 'release', { 'data-waits': JSON.stringify([[w.node, w.id]]), title: `Release it: ${w.effect}` }),
    files.length > 0 && button('Commit file', 'commit', { 'data-files': JSON.stringify(files), title: 'Take its file as complete' }));
}

// The first page when there is nowhere to connect, or nothing answers.
function nowhere(S) {
  const status = S.data.status;
  if (!status.nowhere) {
    return h('div', { class: 'card' }, h('h1', null, 'No server answers yet'),
      h('p', null, 'capio-monitor keeps trying to connect. It found this:'),
      h('ul', null, status.unreachable.map((line) => h('li', null, line))),
      S.facts.manages && button('Choose or start a server', 'locate', {}, 'main'));
  }
  return h('div', { class: 'card' }, h('h1', null, 'No CAPIO server to watch'),
    status.instances.length > 1 ? null : h('p', null, 'capio-monitor looks for a server on this machine and connects by itself as soon as one runs with its control service on.'),
    status.instances.length < 2 && status.unreachable.map((line) => h('p', { class: 'notice warn' }, line)),
    S.facts.manages ? locateForm(S) : h('p', null, 'Start a server there, or start capio-monitor with -e and the address of one.'));
}

// The servers of this machine to choose from, and the form that reads a configuration.
export function locateForm(S) {
  const found = S.data.status.instances;
  const input = (name, label, hint) => h('label', null, label,
    h('input', { name, list: `paths-${name}`, value: S.locate[name], placeholder: hint, spellcheck: 'false', autocomplete: 'off', 'data-input': 'path' }),
    h('datalist', { id: `paths-${name}` }, (S.locate.paths[name] || []).map((p) => h('option', { value: p, key: p }))));
  return h('form', { 'data-submit': 'connect', class: 'locate' },
    found.length > 0 && [h('h3', null, 'Servers that run here'), h('ul', { class: 'choices' }, found.map((i) => h('li', { key: i.socket || i.pid },
      i.socket ? button('Connect', 'choose', { 'data-socket': i.socket }) : null,
      h('span', null, i.pid ? `pid ${i.pid}` : 'in a container', ' ', h('span', { class: 'quiet' }, i.socket || 'its control service is off: start it with -o capio.control.enabled=true')))))],
    h('h3', null, 'From a configuration'),
    input('server', 'The program capio_server', '/path/to/capio_server'),
    input('config', 'The configuration of the workflow', '/path/to/capio.yaml'),
    S.locate.error && h('p', { class: 'notice bad pre' }, S.locate.error),
    S.locate.done && h('p', { class: 'notice good pre' }, S.locate.done),
    !S.locate.error && S.data.status.stopped && h('p', { class: 'notice bad pre' }, S.data.status.stopped),
    h('div', { class: 'row' },
      h('button', { class: 'main', name: 'how', value: 'connect', disabled: S.locate.busy }, 'Connect where it says'),
      h('button', { name: 'how', value: 'start', disabled: S.locate.busy || found.length > 0, title: found.length ? 'A server runs here already' : '' }, 'Start a server here'),
      S.locate.busy && h('span', { class: 'quiet' }, 'Working on it.')),
    h('p', { class: 'quiet' }, 'A server started here goes on when capio-monitor ends.'));
}

// ---- the network

function network(S, id, width, height) {
  const servers = list(S, 'servers');
  const nodes = servers.map((s) => ({
    name: s.node, state: STATES[s.state][2], live: Boolean(s.info), blocked: s.blocked,
    lines: s.info ? [count(s.apps, 'app'), ...(s.blocked ? [`${s.blocked} blocked`] : [])] : [STATES[s.state][1]],
  }));
  const up = nodes.filter((n) => n.live), links = [];
  up.forEach((a, i) => up.slice(i + 1).forEach((b) => {
    const l = link(S, a.name, b.name);
    const lines = [];
    if (l.apart) lines.push('not connected');
    else if (l.error) lines.push('measure failed');
    else {
      if (l.us !== null) lines.push(latency(l.us));
      if (l.rates.length) lines.push(rates(l.rates));
    }
    const route = l.tailnet ? `, ${tailnetPath(l.tailnet)}` : '';
    links.push({
      a: a.name, b: b.name, us: l.us, lines,
      state: l.apart ? 'apart' : l.error ? 'failed' : l.tailnet && !l.tailnet.direct && l.tailnet.relay ? 'relayed' : 'fine',
      title: `${a.name} – ${b.name}: ${lines.join(', ') || 'not measured'}${route}`,
    });
  }));
  const entries = servers.filter((s) => s.info && s.direct).map((s) => ({ name: s.node, label: entryPoint(s.via) }));
  const size = S.sizes[id] || [width, height];
  const drawn = map({ nodes, links, entries, width: Math.max(280, size[0]), height, lit: S.lit });
  return h('div', { class: 'mapbox', 'data-size': id, key: `map-${id}` }, drawn.svg,
    h('p', { class: 'legend' },
      h('span', null, h('i', { class: 'stroke fine' }), 'connected'),
      servers.some((s) => s.tailnet?.length) && h('span', null, h('i', { class: 'stroke relayed' }), 'through a relay'),
      h('span', null, h('i', { class: 'stroke entry' }), 'where this monitor connects'),
      nodes.some((n) => !n.live) && h('span', null, h('i', { class: 'ring' }), 'below the line: machines without a server that answers'),
      drawn.hidden > 0 && h('span', null, 'Point at a server for the numbers of its links, or see the table of the speeds.')));
}

const entryPoint = (via) => (via.startsWith('unix:') ? `socket ${via.slice(via.lastIndexOf('/') + 1)}` : via.replace(/^tcp:/, 'tcp '));

// The speeds from the server of the row to the one of the column.
function matrix(S) {
  const nodes = live(S).map((s) => s.node);
  if (nodes.length < 2) return h('p', { class: 'empty' }, 'A link needs two servers that answer.');
  const level = (us) => (us < 1000 ? 1 : us < 10000 ? 2 : us < 60000 ? 3 : 4);
  const cell = (from, to) => {
    if (from === to) return h('td', { class: 'self' });
    const own = list(S, 'links').find((l) => l.from === from && l.to === to);
    const back = list(S, 'links').find((l) => l.from === to && l.to === from);
    const trip = own?.ping || back?.ping; // a round trip is of both directions
    const error = own?.error;
    return h('td', { class: error ? 'failed' : trip ? `level${level(trip.rtt_us_median)}` : '' },
      h('button', { type: 'button', class: 'plain', ...detail('link', from, to), 'aria-label': `From ${from} to ${to}` },
        error ? 'failed' : trip ? h('b', null, latency(trip.rtt_us_median)) : '–',
        h('span', null, own?.probe ? rate(own.probe.mbit_s) : ' ')));
  };
  return h('div', { class: 'scroll', key: 'matrix', tabindex: 0, role: 'region', 'aria-label': 'Speeds between the servers' },
    h('table', { class: 'matrix' },
      h('thead', null, h('tr', null, h('th', null, 'from ↓ to →'), nodes.map((n) => h('th', { scope: 'col', title: n }, h('bdi', null, n))))),
      h('tbody', null, nodes.map((from) => h('tr', { key: from }, h('th', { scope: 'row', title: from }, h('bdi', null, from)), nodes.map((to) => cell(from, to)))))),
    h('p', { class: 'legend' }, 'Round trip: ', ['under 1 ms', 'under 10 ms', 'under 60 ms', 'slower'].map((t, i) => h('span', null, h('i', { class: `box level${i + 1}` }), t)),
      !list(S, 'links').some((l) => l.probe) && h('span', null, 'Measure the links to see the bandwidth.')));
}

function networkView(S) {
  const paths = list(S, 'servers').flatMap((s) => (s.tailnet || []).filter((p) => p.online).map((p) => ({ node: s.node, ...p })));
  return [
    panel('Map of the network', button('Measure the links', 'measure', { title: 'Round trip and bandwidth of every link (m)' }, 'main'), network(S, 'big', 1100, 460)),
    panel('Speed between servers', null, matrix(S)),
    paths.length > 0 && panel('Traffic in the tailnet', null, table(S, 'traffic', [
      col('node', 'Server', (r) => nodeLink(r.node), (r) => r.node),
      col('peer', 'Peer', (r) => h('bdi', null, r.peer), (r) => r.peer),
      col('path', 'Path', (r) => tailnetPath(r), (r) => tailnetPath(r)),
      col('address', 'Address', (r) => r.direct || '–', (r) => r.direct, { optional: true }),
      col('in', 'Receives', (r) => `${bytes(r.received_per_second)}/s`, (r) => r.received_per_second, { number: true }),
      col('out', 'Sends', (r) => `${bytes(r.sent_per_second)}/s`, (r) => r.sent_per_second, { number: true }),
      col('received', 'Received', (r) => bytes(r.received), (r) => r.received, { number: true, optional: true }),
      col('sent', 'Sent', (r) => bytes(r.sent), (r) => r.sent, { number: true, optional: true }),
    ], paths, { key: (r) => `${r.node}/${r.peer}` })),
  ];
}

// ---- the lists

function appsView(S) {
  const old = S.history;
  const tabs = h('div', { class: 'choice', role: 'group', 'aria-label': 'Which apps' },
    h('button', { type: 'button', 'aria-pressed': String(!old), 'data-do': 'history', 'data-on': '' }, 'Connected now'),
    h('button', { type: 'button', 'aria-pressed': String(old), 'data-do': 'history', 'data-on': '1' }, 'Every app that connected'));
  if (old) {
    const { rows: all, total } = S.data.history;
    const rows = kept(S, all, (r) => [r.node, r.app, r.through, r.pid, r.tid, r.left_ms ? 'left' : 'connected']);
    return [filters(S, tabs), panel(`Connections (${rows.length})`, all.length < total && h('span', { class: 'quiet' }, `the last ${all.length} of ${total}`), table(S, 'history', [
      col('app', 'App', (r) => h('b', null, r.app), (r) => r.app, { wide: true }),
      col('node', 'Server', (r) => nodeLink(r.node), (r) => r.node),
      col('through', 'Through', through, (r) => r.through),
      col('state', 'State', (r) => badge(r.left_ms ? ['○', 'left', 'off'] : ['●', 'connected', 'good']), (r) => (r.left_ms ? 1 : 0)),
      col('connected', 'Connected', (r) => clock(r.connected_ms), (r) => r.connected_ms),
      col('left', 'Left', (r) => (r.left_ms ? clock(r.left_ms) : '–'), (r) => r.left_ms || Infinity),
      col('stayed', 'Stayed', (r) => duration(((r.left_ms || now(S)) - r.connected_ms) / 1000), (r) => (r.left_ms || now(S)) - r.connected_ms, { number: true }),
      col('pid', 'Process', (r) => r.pid, (r) => r.pid, { number: true, optional: true }),
      col('tid', 'Thread', (r) => r.tid, (r) => r.tid, { number: true, optional: true }),
    ], rows, { key: (r) => `${r.node}/${r.tid}/${r.connected_ms}`, empty: 'No app matches.' }))];
  }
  const wait = (r) => r.waiter !== null && findWait(S, r.node, r.waiter);
  const rows = kept(S, list(S, 'apps'), (r) => [r.node, r.app, r.through, r.pid, r.tid, wait(r) ? `blocked ${wait(r).name}` : 'running']);
  return [filters(S, tabs), panel(`Connected apps (${rows.length})`, null, table(S, 'apps', [
    col('app', 'App', (r) => h('button', { type: 'button', class: 'plain', ...detail('app', r.node, r.tid) }, r.app), (r) => r.app, { wide: true }),
    col('node', 'Server', (r) => nodeLink(r.node), (r) => r.node),
    col('through', 'Through', through, (r) => r.through),
    col('state', 'State', (r) => (wait(r) ? badge(['◷', 'blocked', waited(S, wait(r)) >= 60 ? 'bad' : 'warn'], duration(waited(S, wait(r)))) : badge(['●', 'running', 'good'])), (r) => (wait(r) ? -wait(r).seconds : 1)),
    col('doing', 'Now', (r) => (wait(r) ? [`${wait(r).request} `, path(wait(r).path || '')] : r.writes.length ? ['writes ', path(r.writes.at(-1))] : '–'), null, { wide: true }),
    col('writes', 'Writes', (r) => count(r.writes.length, 'file'), (r) => r.writes.length, { number: true }),
    col('since', 'Connected for', (r) => (r.connected_ms ? since(S, r.connected_ms) : '–'), (r) => -(r.connected_ms || 0), { number: true, optional: true }),
    col('pid', 'Process', (r) => r.pid, (r) => r.pid, { number: true, optional: true }),
  ], rows, { key: (r) => `${r.node}/${r.tid}`, open: (r) => ['app', r.node, r.tid], empty: list(S, 'apps').length ? 'No app matches.' : 'No app is connected. An app connects when it runs with libcapio_posix.so, libcapio or PyCAPIO.' }))];
}

const fileState = (f) => badge(f.committed ? ['●', 'committed', 'good'] : f.directory ? ['▸', 'directory', 'off'] : ['◌', 'being written', 'warn']);

function growth(S, f) {
  if (!f.writing) return '–';
  if (f.writing.per_second > 0) return `${bytes(f.writing.per_second)}/s`;
  // one refresh without growth says nothing
  if (now(S) - f.writing.changed_ms < 10000) return '–';
  return h('span', { class: 'quiet' }, `still for ${since(S, f.writing.changed_ms)}`);
}

export const fileKey = (f) => `${f.node}\n${f.memory ? 1 : 0}\n${f.path}`;

function filesView(S) {
  const { rows: all, total } = S.data.files;
  const rows = kept(S, all, (r) => [r.path, r.node, r.home, r.committed ? 'committed' : r.directory ? 'directory' : 'being written', r.memory ? 'memory' : 'disk'])
    .filter((r) => (S.directories || !r.directory) && (!S.unfinished || (!r.committed && !r.directory)));
  const waits = new Map();
  for (const w of list(S, 'blocked')) waits.set(w.path, (waits.get(w.path) || 0) + 1);
  const check = (name, text) => h('label', { class: 'check' }, h('input', { type: 'checkbox', 'data-do': 'toggle', 'data-name': name, checked: S[name] }), text);
  return [filters(S, check('unfinished', 'Only being written'), check('directories', 'Directories')),
    panel(`Files (${rows.length})`, all.length < total && h('span', { class: 'quiet' }, `the first ${all.length} of ${total}`), table(S, 'files', [
      col('path', 'Path', (r) => h('button', { type: 'button', class: 'plain', ...detail('file', r.node, r.memory, r.path) }, path(r.path)), (r) => r.path, { wide: true }),
      col('node', 'Server', (r) => nodeLink(r.node), (r) => r.node),
      col('state', 'State', fileState, (r) => (r.committed ? 2 : r.directory ? 1 : 0)),
      col('size', 'Size', (r) => (r.directory ? '–' : bytes(r.size)), (r) => (r.directory ? -1 : r.size), { number: true }),
      col('growth', 'Grows', (r) => growth(S, r), (r) => r.writing?.per_second ?? -1, { number: true }),
      col('open', 'Open in', (r) => count(new Set(r.open.map((o) => o.tid)).size, 'app'), (r) => r.open.length, { number: true, optional: true }),
      col('waits', 'Waited for by', (r) => (waits.get(r.path) ? h('span', { class: 'state warn' }, count(waits.get(r.path), 'app')) : '–'), (r) => waits.get(r.path) || 0, { number: true }),
      col('held', 'Held', (r) => (r.memory ? 'in memory' : 'on disk'), (r) => String(r.memory), { optional: true }),
      col('view', '', (r) => !r.directory && button('View', 'content', { 'data-file': JSON.stringify([r.node, r.path]) })),
    ], rows, { key: fileKey, open: (r) => ['file', r.node, r.memory, r.path], empty: all.length ? 'No file matches.' : 'No server holds a file.' }))];
}

export const waitKey = (w) => `${w.node}/${w.id}`;
export const blockedRows = (S) => kept(S, list(S, 'blocked'), (w) => [w.node, w.who, w.name, VERDICTS[w.cause.verdict][1]]);

function blockedView(S) {
  const rows = blockedRows(S), marked = rows.filter((w) => S.marked.has(waitKey(w)));
  const free = marked.filter((w) => w.releasable), files = new Map();
  for (const w of marked) for (const f of openHolders(w)) files.set(`${f.node}\n${w.path}`, { node: f.node, path: w.path });
  const order = Object.keys(VERDICTS);
  return [filters(S,
    marked.length > 0 && button(`Release ${marked.length === free.length ? free.length : `${free.length} of ${marked.length}`} marked`, 'release', { 'data-waits': JSON.stringify(free.map((w) => [w.node, w.id])), disabled: !free.length }, 'danger'),
    marked.length > 0 && files.size > 0 && button(`Commit ${count(files.size, 'file')}`, 'commit', { 'data-files': JSON.stringify([...files.values()]) }, 'danger')),
    panel(`Blocked apps (${rows.length})`, null, table(S, 'blocked', [
      col('waited', 'Waiting', (w) => waitedText(S, w), (w) => w.seconds, { number: true }),
      col('who', 'App', (w) => h('button', { type: 'button', class: 'plain', ...detail('wait', w.node, w.id) }, w.who), (w) => w.who),
      col('path', 'What it waits for', (w) => [`${w.request} of `, path(w.path || w.name), h('span', { class: 'quiet' }, w.path ? ` ${w.reason}` : '')], (w) => w.path || w.name, { wide: true }),
      col('cause', 'Why', (w) => [verdict(w), h('div', { class: 'quiet' }, writer(w))], (w) => order.indexOf(w.cause.verdict)),
      col('node', 'Server', (w) => nodeLink(w.node), (w) => w.node),
      col('actions', '', waitButtons),
    ], rows, { key: waitKey, open: (w) => ['wait', w.node, w.id], mark: true, empty: list(S, 'blocked').length ? 'No blocked app matches.' : 'No app waits.' })),
  ];
}

const eventList = (S, events) => (events.length ? h('ul', { class: 'events' }, events.map((e) => {
  const [icon, word, tone] = EVENTS[e.kind];
  return h('li', { key: e.number }, h('time', null, clock(e.ms)), badge([icon, word, tone]), e.node && nodeLink(e.node), h('span', { class: 'what' }, e.text));
})) : h('p', { class: 'empty' }, 'Nothing has happened since capio-monitor started.'));

function eventsView(S) {
  const rows = kept(S, list(S, 'events'), (e) => [e.node, e.text, EVENTS[e.kind][1]]).filter((e) => !S.eventGroup || EVENTS[e.kind][3] === S.eventGroup).reverse();
  const most = S.tables.events?.most || 200;
  return [filters(S, h('div', { class: 'choice', role: 'group', 'aria-label': 'Which events' }, ['', ...EVENT_GROUPS].map((g) =>
    h('button', { type: 'button', 'aria-pressed': String(S.eventGroup === g), 'data-do': 'event-group', 'data-group': g }, g || 'all')))),
    panel(`Events (${rows.length})`, h('span', { class: 'quiet' }, 'since capio-monitor started, the last 1000'), eventList(S, rows.slice(0, most)),
      rows.length > most && button('Show more', 'more', { 'data-table': 'events' }))];
}

// ---- the console

const ARGUMENTS = {
  PING: ['node2 10', 'the other server, and how many round trips'], PROBE: ['node2 8388608', 'the other server, and how many bytes'],
  FILES: ['/data', 'only the files under this path (may be empty)'], COMMIT: ['/data/file', 'the path to commit'],
  RELEASE: ['12', 'the number of the wait, from WAITERS'], READ: ['0 4096 /data/file', 'the first byte, how many, and the path'],
};

function consoleView(S) {
  const c = S.console, [example, hint] = ARGUMENTS[c.request] || ['', 'This request takes no arguments.'];
  return [panel('Send a request to a server', null, h('form', { 'data-submit': 'request', class: 'console' },
    h('label', null, 'Server', h('select', { name: 'node', 'data-input': 'console', value: c.node || live(S)[0]?.node || '' }, live(S).map((s) => h('option', { value: s.node, key: s.node }, s.node)))),
    h('label', null, 'Request', h('select', { name: 'request', 'data-input': 'console', value: c.request }, S.facts.requests.filter((r) => r.name !== 'HELLO').map((r) => h('option', { value: r.name, key: r.name }, r.changes ? `${r.name} (changes the server)` : r.name)))),
    h('label', { class: 'grow' }, 'Arguments', h('input', { name: 'args', value: c.args, placeholder: example, autocomplete: 'off', spellcheck: 'false', 'data-input': 'console' })),
    h('button', { class: 'main', disabled: c.busy }, c.busy ? 'Waiting' : 'Send')), h('p', { class: 'quiet' }, hint)),
  c.log.length > 0 && panel('Replies', button('Clear', 'clear-console'), c.log.map((entry) =>
    h('article', { key: entry.id, class: 'reply' }, h('header', null, h('code', null, entry.asked), h('span', { class: 'quiet' }, `${clock(entry.ms)}, ${entry.took} ms`)),
      h('pre', { class: entry.ok ? '' : 'failed', tabindex: 0 }, entry.text))))];
}

const VIEW = { overview, apps: appsView, files: filesView, blocked: blockedView, network: networkView, events: eventsView, console: consoleView };

// ---- the details

// The title and the content of the drawer; none when what it was about is not there any more.
export function drawer(S) {
  const [what, ...key] = S.detail;
  const made = { server: serverDetail, app: appDetail, file: fileDetail, wait: waitDetail, link: linkDetail }[what]?.(S, ...key);
  const [title, body] = made || ['No longer there', h('p', null, { app: 'The app has left.', wait: 'The app does not wait any more.', file: 'No server holds this file any more.' }[what] || 'The server is not listed any more.')];
  return h('div', null, h('header', null, h('h2', null, h('bdi', null, title)), button('✕', 'close', { 'aria-label': 'Close the details' }, 'plain')), body);
}

function serverDetail(S, node) {
  const s = list(S, 'servers').find((row) => row.node === node);
  if (!s) return null;
  const m = s.machine, i = s.info;
  const advice = {
    control_off: 'It runs, but its control service is off, so it tells nothing more. Start it again on its machine with -o capio.control.enabled=true.',
    no_server: 'This machine is in the tailnet, but no CAPIO server that the others know runs on it.',
    offline: 'This machine is not connected to the tailnet.',
    gone: 'No server lists it any more: it ended, or the network to it is down.',
  }[s.state];
  const others = live(S).filter((o) => o.node !== node && i);
  const apps = list(S, 'apps').filter((a) => a.node === node);
  return [node, [
    h('p', null, badge(STATES[s.state], s.since_ms && since(S, s.since_ms))),
    advice && h('p', null, advice),
    s.error && s.state !== 'control_off' && h('p', { class: 'notice bad' }, s.error),
    s.network_error && h('p', { class: 'notice warn' }, s.network_error),
    i && h('p', { class: 'row' }, button('Configuration', 'config', { 'data-node': node }), button('Its apps', 'go', { 'data-view': 'apps', 'data-server': node }), button('Its files', 'go', { 'data-view': 'files', 'data-server': node }),
      s.local && S.facts.manages && button('Stop the server', 'stop', { 'data-pid': i.pid, 'data-node': node }, 'danger')),
    h('dl', null,
      i && [field('Workflow', i.workflow), field('Backend', `${i.backend}, servers found by ${i.discovery}`), i.root && field('Files on disk', path(i.root)),
        field('Process', `pid ${i.pid}, CAPIO ${i.version}`), field('Up for', duration(i.uptime_s)),
        field('Holds', `${count(s.files, 'file')}, ${bytes(s.stored)} in memory`)],
      s.via && field('Reached', s.direct ? `directly, at ${s.via}` : `through ${s.relay || s.via}`),
      !i && s.answered_ms && field('Last answer', clock(s.answered_ms)),
      m && field('Tailnet', m.online ? 'online' : 'offline'),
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
    h('dl', null, field('Server', nodeLink(node)), field('Through', through(a)), field('Process', `pid ${a.pid}, thread ${a.tid}`),
      a.connected_ms && field('Connected', `${clock(a.connected_ms)}, ${since(S, a.connected_ms)} ago`)),
    w && why(S, w),
    h('h3', null, a.writes.length ? `Writes ${count(a.writes.length, 'file')}` : 'Writes no file'),
    h('ul', { class: 'lines' }, a.writes.slice(0, 200).map((p) => h('li', { key: p }, path(p)))),
  ]];
}

function waitDetail(S, node, id) {
  const w = findWait(S, node, id);
  return w && [w.who, [why(S, w), findApp(S, node, w.tid) && h('p', null, h('button', { type: 'button', class: 'plain', ...detail('app', node, w.tid) }, 'More about the app'))]];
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
    deadlock: ['bad', 'These apps wait for each other. None goes on until you release one of them or commit a file.'],
    running: ['good', 'The wait ends when the running app writes or commits the file.'],
    no_producer: ['warn', w.cause.chain.length ? 'No connected app writes the last file. Until one does, all of them wait.'
      : w.holders.length ? 'No connected app writes the file any more, so nothing will end this wait by itself.'
        : 'No server holds the file and no connected app writes it. The app that should create it has not started, has ended, or uses another path.'],
  }[w.cause.verdict];
  return [h('h3', null, 'Why it waits'), h('p', null, 'For ', waitedText(S, w)), h('ol', { class: 'steps' }, steps),
    conclusion && h('p', { class: `notice ${conclusion[0]}` }, conclusion[1]),
    w.holders.length > 0 && [h('h3', null, 'Who holds the file'), h('ul', { class: 'lines' }, w.holders.map((f) => h('li', { key: `${f.node}${f.memory}` }, nodeLink(f.node), h('span', null, bytes(f.size)), fileState(f), !f.directory && button('View', 'content', { 'data-file': JSON.stringify([f.node, w.path]) }))))],
    (w.releasable || uncommitted.length > 0) && [h('h3', null, 'What you can do'), h('ul', { class: 'plainlist' },
      w.releasable && h('li', null, `Release the app: ${w.effect}.`),
      uncommitted.length > 0 && h('li', null, 'Commit the file: it then counts as complete, with what it holds now, for every app that waits for it.')), h('p', null, waitButtons(w))]];
}

function fileDetail(S, node, memory, name) {
  const f = S.data.files.rows.find((r) => r.node === node && r.memory === memory && r.path === name);
  if (!f) return null;
  const waits = list(S, 'blocked').filter((w) => w.path === name);
  return [name.slice(name.replace(/\/+$/, '').lastIndexOf('/') + 1) || name, [
    h('p', null, path(name)), h('p', null, fileState(f)),
    !f.directory && h('p', { class: 'row' }, button('View its content', 'content', { 'data-file': JSON.stringify([node, name]) }), !f.committed && button('Commit', 'commit', { 'data-files': JSON.stringify([{ node, path: name }]) }, 'danger')),
    h('dl', null, field('Held by', nodeLink(node), memory ? ', in memory' : ', on disk'), !f.directory && field('Size', bytes(f.size)),
      memory && !f.directory && f.stored !== f.size && field('On this server', bytes(f.stored)), f.writing && field('Grows', growth(S, f)),
      f.home && f.home !== node && field('Home', nodeLink(f.home))),
    f.open.length > 0 && [h('h3', null, 'Open in'), h('ul', { class: 'lines' }, f.open.slice(0, 200).map((o) => h('li', { key: `${o.tid}/${o.fd}` },
      h('b', null, findApp(S, node, o.tid)?.app || 'an app that left'), h('span', { class: 'quiet' }, `thread ${o.tid}, descriptor ${o.fd}`))))],
    waits.length > 0 && [h('h3', null, 'Waited for by'), h('ul', { class: 'lines' }, waits.map((w) => h('li', { key: waitKey(w) },
      h('button', { type: 'button', class: 'plain', ...detail('wait', w.node, w.id) }, w.who), h('span', { class: 'quiet' }, `on ${w.node}, for ${duration(waited(S, w))}`))))],
  ]];
}

function linkDetail(S, a, b) {
  const l = link(S, a, b);
  const way = (from, to, record) => [h('h3', null, `${from} → ${to}`), record ? h('dl', null,
    record.ping && field('Round trip', h('b', null, latency(record.ping.rtt_us_median)), ` between ${latency(record.ping.rtt_us_min)} and ${latency(record.ping.rtt_us_max)}`),
    record.probe && field('Bandwidth', h('b', null, rate(record.probe.mbit_s)), ` with ${bytes(record.probe.bytes)}`),
    record.error && field('Failed', record.error), field('Measured', `${since(S, record.measured_ms)} ago`)) : h('p', { class: 'quiet' }, 'Not measured in this direction yet.')];
  // a round trip is of both directions, wherever it is measured from
  const trips = [...(l.there?.trips || []), ...(l.back?.trips || [])].sort((x, y) => x[0] - y[0]);
  const speeds = [[a, b, l.there, 'one'], [b, a, l.back, 'two']].map(([from, to, r, color]) => ({ name: `${from} → ${to}`, color, points: r?.rates || [] })).filter((s) => s.points.length);
  const t = l.tailnet;
  return [`${a} – ${b}`, [
    l.apart && h('p', { class: 'notice bad' }, 'These two servers do not both list each other: they are not connected, and files of one cannot reach the apps of the other.'),
    h('p', null, button('Measure this link', 'measure', { 'data-links': JSON.stringify([[a, b], [b, a]]) })),
    way(a, b, l.there), way(b, a, l.back),
    trips.length > 1 && [h('h3', null, 'Round trip over time'), lineChart({ id: 'trips', label: 'Round trip over time', series: [{ name: 'round trip', color: 'one', points: trips }], format: latency, width: 420, height: 160 })],
    speeds.some((s) => s.points.length > 1) && [h('h3', null, 'Bandwidth over time'), lineChart({ id: 'rates', label: 'Bandwidth over time', series: speeds, format: rate, width: 420, height: 160 })],
    t && [h('h3', null, 'Tailnet'), h('dl', null, field('Path', tailnetPath(t)), t.direct && field('Address', t.direct),
      field('Traffic', `${bytes(t.received)} received, ${bytes(t.sent)} sent`))],
  ]];
}
