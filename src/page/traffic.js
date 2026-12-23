// The traffic of the servers in the tailnet: one line for each server, and one for each connection
// of the server that is picked. It is drawn from the byte counters that the servers report.

import { bytes, h } from './dom.js';
import { lineChart } from './chart.js';

const POINTS = 450; // as many as the backend keeps
// The colours, in the order that is told apart best. The lines after the eighth are dashed, and
// those after the sixteenth dotted.
const COLORS = ['one', 'two', 'three', 'yellow', 'magenta', 'green', 'four', 'red'];
const DASHES = ['', 'dashed', 'dotted'];
const SLOTS = DASHES.flatMap((dash) => COLORS.map((color) => ({ color, dash })));
const speed = (value) => `${bytes(value)}/s`;
const mark = (s) => h('i', { class: `line ${s.color} ${s.dash}` });

// Add the last rates of `servers` to `traffic`: { server: { machine: [[ms, received, sent], ...] } }.
export function record(traffic, servers) {
  for (const s of servers) {
    for (const t of s.tailnet || []) {
      const machines = traffic[s.node] ||= {};
      const [received, sent] = [Math.round(t.received_per_second), Math.round(t.sent_per_second)];
      if (!machines[t.host] && !received && !sent) continue; // most machines of a tailnet never talk
      const points = machines[t.host] ||= [];
      if (points.length && points.at(-1)[0] >= s.answered_ms) continue;
      points.push([s.answered_ms, received, sent]);
      if (points.length > POINTS) points.shift();
    }
  }
}

// The sum of the connections of a server at each time: it reads them all at once.
function sum(connections) {
  const total = new Map();
  for (const points of connections) {
    for (const [ms, received, sent] of points) {
      const [r, s] = total.get(ms) || [0, 0];
      total.set(ms, [r + received, s + sent]);
    }
  }
  return [...total].map(([ms, [r, s]]) => [ms, r, s]).sort((a, b) => a[0] - b[0]);
}

// A colour and a dash for each of `lines`, the busiest if there are too many. A line keeps its own
// while others come and go: `slots` remembers them.
function dress(slots, lines) {
  const total = (line) => line.points.reduce((all, p) => all + p[1] + p[2], 0);
  const kept = lines.length <= SLOTS.length ? lines : [...lines].sort((a, b) => total(b) - total(a)).slice(0, SLOTS.length);
  const names = kept.map((l) => l.name).sort();
  for (const name of Object.keys(slots)) if (!names.includes(name)) delete slots[name];
  for (const name of names) slots[name] ??= SLOTS.findIndex((_, i) => !Object.values(slots).includes(i));
  return kept.map((l) => ({ ...l, ...SLOTS[slots[l.name]] })).sort((a, b) => a.name.localeCompare(b.name, undefined, { numeric: true }));
}

export const hasTraffic = (S) => (S.data.servers || []).some((s) => s.tailnet?.length);

// `path` writes how a connection goes.
export function trafficPanel(S, id, path) {
  const servers = (S.data.servers || []).filter((s) => s.info && s.tailnet?.length).sort((a, b) => a.node.localeCompare(b.node, undefined, { numeric: true }));
  const picked = servers.find((s) => s.node === S.trafficOf);
  return h('section', { class: 'panel', key: `traffic-${id}` },
    h('header', null, h('h2', null, 'Server traffic'), h('div', { class: 'tools' },
      h('select', { 'data-input': 'traffic', 'aria-label': 'Server of the traffic', value: picked?.node || '' },
        h('option', { value: '' }, 'All servers'), servers.map((s) => h('option', { value: s.node, key: s.node }, s.node))))),
    picked ? split(S, id, picked, path) : together(S, id, servers));
}

// One line for each server: all that it receives and sends.
function together(S, id, servers) {
  const lines = dress(S.trafficColors[''] ||= {}, servers.map((s) => ({ name: s.node, points: sum(Object.values(S.traffic[s.node] || {})) })));
  return [
    lineChart({
      id: `${id}-all`, label: 'Traffic of each server, received and sent', format: speed, binary: true, tall: true, legend: false,
      series: lines.map((l) => ({ name: l.name, color: l.color, dash: l.dash, points: l.points.map(([ms, r, s]) => [ms, r + s, `RX ${speed(r)}, TX ${speed(s)}`]) })),
    }),
    h('p', { class: 'legend' }, lines.map((l) => h('button', { type: 'button', class: 'plain', key: l.name, 'data-do': 'traffic', 'data-node': l.name, title: 'Show its connections' }, mark(l), h('bdi', null, l.name))),
      h('span', null, lines.length < servers.length ? `RX + TX, the ${lines.length} busiest of ${servers.length}` : 'RX + TX')),
  ];
}

// The total of a server, and a line for each of its connections.
function split(S, id, server, path) {
  const machines = S.traffic[server.node] || {}, all = Object.keys(machines);
  if (!all.length) return h('p', { class: 'empty' }, 'No traffic yet.');
  const to = (host) => server.tailnet.find((t) => t.host === host);
  const total = sum(Object.values(machines));
  const lines = dress(S.trafficColors[server.node] ||= {}, all.map((host) => ({ name: to(host)?.peer || host, host, points: machines[host] })));
  const max = lines.flatMap((l) => l.points).reduce((most, p) => Math.max(most, p[1], p[2]), 0);
  const line = (l, column) => ({ name: l.name, color: l.color, dash: l.dash, points: l.points.map((p) => [p[0], p[column]]) });
  const chart = (title, what, series, more) => [h('h3', null, title), lineChart({ id: `${id}-${server.node}-${what}`, label: `${title} of ${server.node}`, format: speed, binary: true, series, ...more })];
  return [
    chart('Total', 'total', [line({ name: 'RX', color: 'one', points: total }, 1), line({ name: 'TX', color: 'two', points: total }, 2)]),
    chart('RX by connection', 'rx', lines.map((l) => line(l, 1)), { max, legend: false }),
    chart('TX by connection', 'tx', lines.map((l) => line(l, 2)), { max, legend: false }),
    lines.length < all.length && h('p', { class: 'quiet' }, `The ${lines.length} busiest of ${all.length} connections.`),
    h('div', { class: 'scroll' }, h('table', { class: 'connections' },
      h('thead', null, h('tr', null, ['Connection', 'Path', 'RX total', 'TX total'].map((t, i) => h('th', { scope: 'col', class: i > 1 ? 'number' : '' }, t)))),
      h('tbody', null, lines.map((l) => {
        const t = to(l.host);
        return h('tr', { key: l.host }, h('td', null, mark(l), h('bdi', { title: l.host }, l.name)), h('td', { title: t?.direct || null }, t ? path(t) : '–'),
          h('td', { class: 'number' }, t ? bytes(t.received) : '–'), h('td', { class: 'number' }, t ? bytes(t.sent) : '–'));
      }))))];
}
