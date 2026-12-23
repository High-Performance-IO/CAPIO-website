// The traffic of the servers in the tailnet: a chart for each server, and one line for each of its
// connections once a server is picked. It is drawn from the byte counters that the servers report.

import { bytes, count, h } from './dom.js';
import { lineChart } from './chart.js';

const POINTS = 450; // as many as the backend keeps
const COLORS = ['one', 'two', 'three', 'yellow', 'magenta', 'green', 'four', 'red']; // in the order that is told apart best
const speed = (value) => `${bytes(value)}/s`;

// Add the last rates of `servers` to `traffic`: { server: { peer: [[ms, received, sent], ...] } }.
export function record(traffic, servers) {
  for (const s of servers) {
    for (const t of s.tailnet || []) {
      const peers = traffic[s.node] ||= {};
      const [received, sent] = [Math.round(t.received_per_second), Math.round(t.sent_per_second)];
      if (!peers[t.peer] && !received && !sent) continue; // most machines of a tailnet never talk
      const points = peers[t.peer] ||= [];
      if (points.length && points.at(-1)[0] >= s.answered_ms) continue;
      points.push([s.answered_ms, received, sent]);
      if (points.length > POINTS) points.shift();
    }
  }
}

// The sum of some connections at each time.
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

const line = (name, color, points, column) => ({ name, color, points: points.map((p) => [p[0], p[column]]) });
const highest = (lists) => lists.flat().reduce((most, p) => Math.max(most, p[1], p[2]), 0);

export const hasTraffic = (S) => (S.data.servers || []).some((s) => s.tailnet?.length);

// `path` writes how a connection goes.
export function trafficPanel(S, id, path) {
  const servers = (S.data.servers || []).filter((s) => s.info && s.tailnet?.length);
  const picked = servers.find((s) => s.node === S.trafficOf);
  const pick = (node, text, attributes) => h('button', { type: 'button', class: 'plain', 'data-do': 'traffic', 'data-node': node, ...attributes }, text);
  const frame = (title, tools, ...body) => h('section', { class: 'panel', key: `traffic-${id}` },
    h('header', null, h('h2', null, title), h('div', { class: 'tools' }, tools)), body);
  if (picked) {
    return frame(['Traffic: ', h('bdi', null, picked.node)], pick('', '← All servers'), split(S, id, picked, path));
  }
  const all = servers.map((s) => ({ node: s.node, points: sum(Object.values(S.traffic[s.node] || {})) }));
  const max = highest(all.map((s) => s.points)); // one scale, so that the servers compare
  return frame('Server traffic', h('span', { class: 'legend' }, h('span', null, h('i', { class: 'line one' }), 'RX'), h('span', null, h('i', { class: 'line two' }), 'TX')),
    h('div', { class: 'traffic' }, all.map(({ node, points }) => h('div', { key: node, class: 'server', 'data-do': 'traffic', 'data-node': node },
      pick(node, h('bdi', null, node), { title: 'Show each connection' }),
      lineChart({ id: `${id}-${node}`, label: `Traffic of ${node}`, format: speed, still: true, max, binary: true, series: [line('RX', 'one', points, 1), line('TX', 'two', points, 2)] })))));
}

// Each connection of a server is a line. Those after the seventh busiest are one line together.
function split(S, id, server, path) {
  const peers = S.traffic[server.node] || {};
  const total = (points) => points.reduce((all, p) => all + p[1] + p[2], 0);
  let names = Object.keys(peers).sort((a, b) => total(peers[b]) - total(peers[a]));
  const rest = names.length > COLORS.length ? names.splice(COLORS.length - 1) : [];
  // a connection keeps its colour while others come and go
  const colors = S.trafficColors[server.node] ||= {};
  for (const name of Object.keys(colors)) if (!names.includes(name)) delete colors[name];
  for (const name of names.sort()) colors[name] ||= COLORS.find((c) => !Object.values(colors).includes(c));
  const lines = names.map((name) => ({ name, color: colors[name], points: peers[name] }));
  if (rest.length) lines.push({ name: count(rest.length, 'other'), color: 'quiet', points: sum(rest.map((name) => peers[name])) });
  if (!lines.length) return h('p', { class: 'empty' }, 'No traffic yet.');
  const max = highest(lines.map((l) => l.points));
  const chart = (way, column) => [h('h3', null, way), lineChart({
    id: `${id}-${server.node}-${way}`, label: `${way} of ${server.node} by connection`, format: speed, max, binary: true, legend: false,
    series: lines.map((l) => line(l.name, l.color, l.points, column)),
  })];
  const to = (name) => server.tailnet.find((t) => t.peer === name);
  return [chart('RX', 1), chart('TX', 2),
    h('div', { class: 'scroll' }, h('table', { class: 'connections' },
      h('thead', null, h('tr', null, ['Connection', 'Path', 'RX total', 'TX total'].map((t, i) => h('th', { scope: 'col', class: i > 1 ? 'number' : '' }, t)))),
      h('tbody', null, lines.map((l) => h('tr', { key: l.name }, h('td', null, h('i', { class: `line ${l.color}` }), h('bdi', null, l.name)),
        h('td', { title: to(l.name)?.direct || null }, to(l.name) ? path(to(l.name)) : '–'),
        h('td', { class: 'number' }, to(l.name) ? bytes(to(l.name).received) : '–'), h('td', { class: 'number' }, to(l.name) ? bytes(to(l.name).sent) : '–'))))))];
}
