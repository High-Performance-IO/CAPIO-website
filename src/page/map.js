// The map of the network, drawn by Cytoscape.js and arranged by its fCoSE layout.

import { hideTip, showTip, h } from './dom.js';
import { color, island } from './island.js';

const ME = '\n monitor'; // not the name of a server: those have no line break
const CROWD = 7; // with more servers than this, a link shows its numbers only when it is pointed at
const remembered = new Map(); // by map: where each node is, for when the map is opened again

const style = () => [
  { selector: 'node', style: {
    shape: 'round-rectangle', width: 'data(wide)', height: 'data(tall)', label: 'data(label)', color: color('ink'),
    'background-color': color('raised'), 'border-width': 2, 'border-color': color('good'),
    'font-family': 'system-ui, sans-serif', 'font-size': 12, 'line-height': 1.3, 'text-wrap': 'wrap', 'text-valign': 'center', 'text-halign': 'center',
    'overlay-opacity': 0,
  } },
  { selector: 'node.warn', style: { 'border-color': color('warn') } },
  // two lines, so that it does not only differ in colour
  { selector: 'node.relay', style: { 'border-color': color('relay'), 'border-style': 'double', 'border-width': 5 } },
  { selector: 'node.bad', style: { 'border-color': color('bad') } },
  { selector: 'node.away', style: { 'background-opacity': 0, 'border-width': 1, 'border-style': 'dashed', color: color('quiet') } },
  { selector: 'node.away.off', style: { 'border-color': color('edge') } },
  { selector: 'node.me', style: { 'background-color': color('accent-soft'), 'border-color': color('one'), 'border-width': 1, color: color('accent'), shape: 'round-rectangle', 'corner-radius': 20 } },
  { selector: 'edge', style: {
    width: 2, 'line-color': color('edge'), 'curve-style': 'straight', 'text-margin-x': 'data(x)', 'text-margin-y': 'data(y)', label: 'data(label)', color: color('ink'),
    'font-family': 'system-ui, sans-serif', 'font-size': 11, 'line-height': 1.25, 'text-wrap': 'wrap',
    'text-background-color': color('surface'), 'text-background-opacity': 1, 'text-background-padding': 3, 'text-background-shape': 'round-rectangle',
    'overlay-opacity': 0,
  } },
  { selector: 'edge.relayed', style: { 'line-color': color('relay'), 'line-style': 'dashed', 'line-dash-pattern': [7, 5] } },
  { selector: 'edge.failed, edge.apart', style: { 'line-color': color('bad'), color: color('bad') } },
  { selector: 'edge.apart', style: { 'line-style': 'dashed', 'line-dash-pattern': [2, 6] } },
  { selector: 'edge.entry', style: { width: 1.5, 'line-color': color('one'), 'line-style': 'dotted' } },
  { selector: 'edge.crowded', style: { width: 1, label: '', opacity: 0.6 } },
  { selector: 'edge.crowded.apart, edge.crowded.failed', style: { width: 2.5, opacity: 1, 'z-index': 5 } },
  { selector: '.dim', style: { opacity: 0.2 } },
  { selector: 'node.lit', style: { 'border-color': color('accent'), 'border-width': 3 } },
  { selector: 'edge.lit', style: { width: 3, 'line-color': color('accent'), label: 'data(label)', opacity: 1, 'z-index': 9 } },
  { selector: 'edge.relayed.lit', style: { 'line-color': color('relay') } },
  { selector: 'edge.bare', style: { label: '' } },
  { selector: 'node.far', style: { label: 'data(far)', height: 62 } },
  { selector: 'edge.failed.lit, edge.apart.lit', style: { 'line-color': color('bad') } },
];

// How long a link is drawn, in pixels: a slow one is longer.
const wanted = (us) => (us === null ? 200 : 175 + 25 * Math.max(0, Math.log10(us / 1000)));

const short = (text, most) => (text.length > most ? `${text.slice(0, most - 1)}…` : text);

function elements({ nodes, links, entries }) {
  const up = nodes.filter((n) => n.live).length;
  const node = (id, lines, classes, tip, open) => {
    const label = lines.map((line) => short(line, 24)).join('\n');
    return { group: 'nodes', classes, data: { id, label, tip, open, wide: Math.max(96, Math.max(...lines.map((l) => Math.min(l.length, 24))) * 7 + 22), tall: 14 + lines.length * 16 } };
  };
  return [
    ...nodes.map((n) => node(n.name, [n.name, n.lines.join(', ')], `${n.live ? 'live' : 'away'} ${n.blocked ? 'warn' : n.state} ${n.relayed ? 'relay' : ''}`, `${n.name}: ${[...n.lines, n.note].filter(Boolean).join(', ')}`, ['server', n.name])),
    ...(entries.length ? [node(ME, ['monitor', entries.length > 1 ? `${entries.length} entry points` : entries[0].label], 'me', `Entry points: ${entries.map((e) => `${e.name} (${e.label})`).join(', ')}`)] : []),
    ...links.map((l) => ({ group: 'edges', classes: `${l.state} ${up > CROWD ? 'crowded' : ''}`, data: { id: `${l.a}\n${l.b}`, source: l.a, target: l.b, label: l.lines.join('\n'), x: 0, y: 0, tip: l.title, open: ['link', l.a, l.b], long: wanted(l.us) } })),
    ...entries.map((e) => ({ group: 'edges', classes: 'entry', data: { id: `${ME}\n${e.name}`, source: ME, target: e.name, label: '', x: 0, y: 0, tip: `Entry point: ${e.name}, ${e.label}`, long: 150 } })),
  ];
}

// Put the monitor on the side of its server that is farthest from the other servers and links.
function besideItsServer(me) {
  const server = me.neighborhood('node'), at = server.position();
  const others = [...server.cy().nodes('.live').difference(server).map((n) => n.position()), ...server.cy().edges().difference(me.connectedEdges()).map((e) => e.midpoint())];
  // there is less room above and below than on the sides
  const room = (p) => Math.min(1e6, ...others.map((o) => Math.hypot(o.x - p.x, o.y - p.y))) * (p.y === at.y ? 1 : 0.6);
  const sides = [[190, 0], [-190, 0], [0, 100], [0, -100]].map(([x, y]) => ({ x: at.x + x, y: at.y + y }));
  me.position(sides.reduce((best, side) => (room(side) > room(best) ? side : best)));
}

// Move the numbers of a link along it, off the boxes, the other links and their numbers.
function spreadNumbers(cy) {
  const edges = cy.edges().not('.crowded');
  const points = edges.map((e) => {
    const [a, b] = [e.source().position(), e.target().position()];
    return Array.from({ length: 41 }, (_, i) => ({ x: a.x + ((b.x - a.x) * i) / 40, y: a.y + ((b.y - a.y) * i) / 40 }));
  });
  const order = new Map(edges.map((e, i) => [e.id(), i]));
  const taken = cy.nodes().map((n) => ({ ...n.position(), w: n.width(), h: n.height() }));
  for (const edge of edges.filter('[label != ""]')) {
    const lines = edge.data('label').split('\n'), middle = edge.midpoint(), from = edge.source().position(), to = edge.target().position();
    const box = (t) => ({ x: middle.x + (to.x - from.x) * t, y: middle.y + (to.y - from.y) * t, w: Math.max(...lines.map((l) => l.length)) * 6 + 10, h: lines.length * 14 + 8 });
    const under = (a) => points.reduce((sum, line, i) => sum + (i === order.get(edge.id()) ? 0 : line.filter((p) => Math.abs(p.x - a.x) < a.w / 2 && Math.abs(p.y - a.y) < a.h / 2).length), 0);
    const over = (a) => 60 * under(a) + taken.reduce((sum, b) => sum + Math.max(0, (a.w + b.w) / 2 - Math.abs(a.x - b.x)) * Math.max(0, (a.h + b.h) / 2 - Math.abs(a.y - b.y)), 0);
    const costs = [0, 0.1, -0.1, 0.18, -0.18, 0.26, -0.26, 0.34, -0.34].map(box).map((a) => [over(a), a]);
    const best = costs.reduce((a, b) => (b[0] < a[0] ? b : a))[1];
    edge.data({ x: best.x - middle.x, y: best.y - middle.y });
    taken.push(best);
  }
}

const kind = {
  open(box, { id }) {
    const places = remembered.get(id) || new Map();
    remembered.set(id, places);
    const cy = cytoscape({ container: box, style: style(), minZoom: 0.15, maxZoom: 3, boxSelectionEnabled: false, autounselectify: true });
    let arranged = '', moved = false; // moved: the user chose what is in view

    const fit = () => cy.elements().nonempty() && cy.fit(undefined, 18) && cy.zoom() > 1.25 && cy.zoom(1.25) && cy.center();
    const keep = () => cy.nodes().forEach((n) => { places.set(n.id(), { ...n.position() }); });

    function arrange() {
      const me = cy.getElementById(ME), aside = me.degree() === 1; // else the layout finds its place
      const crowd = cy.nodes('.live').length > CROWD;
      const linked = cy.nodes('.live').union(aside ? [] : me);
      const near = linked.union(linked.edgesWith(linked));
      near.layout({
        name: 'fcose', quality: 'proof', randomize: false, animate: false, fit: false, nodeSeparation: 120, nodeRepulsion: 12000,
        idealEdgeLength: (edge) => edge.data('long') * (crowd ? 1.5 : 1), edgeElasticity: 0.2, gravity: 0.3, numIter: 4000,
      }).run();
      const stretch = box.clientWidth < 560 ? [0.85, 0.9] : crowd ? [1.7, 1] : box.clientHeight < 420 ? [1.2, 0.68] : [1.5, 0.9];
      // the boxes and the numbers are wider than tall, and so is the room for the map
      linked.positions((n) => ({ x: n.position('x') * stretch[0], y: n.position('y') * stretch[1] }));
      if (aside && crowd) {
        const all = linked.boundingBox(), { x, y } = me.neighborhood('node').position();
        me.position({ x: x > (all.x1 + all.x2) / 2 ? all.x2 + 110 : all.x1 - 110, y });
      } else if (aside) besideItsServer(me);
      // the machines without a server that answers stand in rows below
      const away = cy.nodes('.away');
      if (away.nonempty()) {
        const over = near.nonempty() ? near.union(me).boundingBox() : { x1: 0, y2: 0, w: 0 };
        const wide = Math.max(...away.map((n) => n.width())) + 16;
        const cols = Math.min(away.length, Math.max(3, Math.floor(over.w / wide))), rows = Math.ceil(away.length / cols);
        away.layout({ name: 'grid', cols, rows, fit: false, animate: false, avoidOverlap: false, boundingBox: { x1: over.x1 + over.w / 2 - (cols * wide) / 2, y1: over.y2 + 24, w: cols * wide, h: rows * 60 } }).run();
      }
      keep();
      fit();
    }

    function show(given) {
      const next = elements(given), ids = new Set(next.map((e) => e.data.id));
      cy.batch(() => {
        cy.elements().filter((e) => !ids.has(e.id())).remove();
        next.forEach((e, i) => {
          const old = cy.getElementById(e.data.id);
          if (old.nonempty()) {
            const lit = ['lit', 'dim', 'far', 'bare'].filter((c) => old.hasClass(c)).join(' ');
            old.data(e.data).classes(`${e.classes} ${lit}`);
            return;
          }
          const turn = (2 * Math.PI * i) / given.nodes.length + 0.4;
          if (e.group === 'nodes') e.position = { ...(places.get(e.data.id) || { x: 220 * Math.cos(turn), y: 160 * Math.sin(turn) }) };
          cy.add(e);
        });
      });
      cy.style(style());
      const order = [...ids].sort().join('\t') + given.nodes.map((n) => n.live).join();
      if (order === arranged) return spreadNumbers(cy);
      // where the user left them, if the map is opened again with the same nodes
      if (!arranged && cy.nodes().every((n) => places.has(n.id()))) fit();
      else arrange();
      spreadNumbers(cy);
      arranged = order;
    }

    cy.on('mouseover', 'node, edge', ({ target }) => {
      const near = target.isNode() ? target.closedNeighborhood() : target.union(target.connectedNodes());
      cy.batch(() => {
        cy.elements().removeClass('lit dim far bare');
        cy.elements().difference(near).addClass('dim');
        near.edges().union(target).addClass('lit');
        // many links have no room for their numbers: the box at the other end shows them
        if (target.isNode()) {
          for (const edge of near.edges('.crowded')) {
            const other = edge.connectedNodes().difference(target);
            edge.addClass('bare');
            other.data('far', [other.data('label').split('\n')[0], edge.data('label') || 'not measured'].join('\n')).addClass('far');
          }
        }
      });
      box.style.cursor = target.data('open') ? 'pointer' : '';
    });
    cy.on('mousemove', 'node, edge', ({ target, originalEvent }) => showTip([h('span', null, target.data('tip'))], originalEvent.clientX, originalEvent.clientY));
    cy.on('mouseout', 'node, edge', () => {
      cy.elements().removeClass('lit dim far bare');
      box.style.cursor = '';
      hideTip();
    });
    cy.on('tap', 'node, edge', ({ target }) => target.data('open') && box.dispatchEvent(new CustomEvent('open-detail', { bubbles: true, detail: target.data('open') })));
    cy.on('dragfree', 'node', () => {
      keep();
      spreadNumbers(cy);
    });
    cy.on('dragpan scrollzoom pinchzoom', () => { moved = true; });
    cy.on('resize', () => moved || fit());
    // the wheel scrolls the page, and zooms the map with Ctrl
    box.addEventListener('wheel', (event) => cy.userZoomingEnabled(event.ctrlKey || event.metaKey), { capture: true, passive: true });
    box.addEventListener('touchstart', () => cy.userZoomingEnabled(true), { capture: true, passive: true });
    box.addEventListener('map', ({ detail }) => {
      moved = detail !== 'arrange';
      if (detail === 'arrange') {
        arrange();
        spreadNumbers(cy);
      } else cy.zoom({ level: cy.zoom() * (detail === 'closer' ? 1.3 : 1 / 1.3), renderedPosition: { x: cy.width() / 2, y: cy.height() / 2 } });
    });
    return { show, close: () => cy.destroy() };
  },
};

// `nodes` are { name, state, live, blocked, relayed, lines, note }, `links` { a, b, us, lines, state, title } and
// `entries`, the servers that this monitor connects to, { name, label }.
export function map(id, given) {
  const control = (what, sign, title) => h('button', { type: 'button', 'data-do': 'map', 'data-map': id, 'data-what': what, title, 'aria-label': title }, sign);
  return h('div', { class: 'mapbox', key: `map-${id}` },
    island(kind, id, { class: `map ${id}`, role: 'img', 'aria-label': `Network topology: ${given.nodes.length} machines, ${given.links.length} links` }, { id, ...given }),
    h('div', { class: 'controls' }, control('closer', '+', 'Zoom in'), control('farther', '−', 'Zoom out'), control('arrange', '⟲', 'Reset layout')));
}

// Whether the links of a map of `servers` show their numbers only when they are pointed at.
export const crowded = (servers) => servers > CROWD;
