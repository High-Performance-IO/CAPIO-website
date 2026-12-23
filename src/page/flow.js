// The picture of a workflow: its steps, the files, and who writes and reads each one, from left to
// right. Drawn by Cytoscape.js.

import { h, hideTip, showTip } from './dom.js';
import { color, island } from './island.js';

const style = () => [
  { selector: 'node', style: {
    label: 'data(label)', width: 'data(wide)', height: 30, color: color('ink'), 'background-color': color('surface'),
    'border-width': 1.5, 'border-color': color('edge'), shape: 'round-rectangle',
    'font-family': 'system-ui, sans-serif', 'font-size': 12, 'text-valign': 'center', 'text-halign': 'center', 'overlay-opacity': 0,
  } },
  { selector: 'node.step', style: { 'background-color': color('accent-soft'), 'border-color': color('one'), 'font-weight': 600 } },
  { selector: 'node.file', style: { shape: 'ellipse', height: 34 } },
  { selector: 'node.dir', style: { shape: 'cut-rectangle' } },
  { selector: 'node.chosen', style: { 'border-color': color('accent'), 'border-width': 3 } },
  { selector: 'edge', style: {
    width: 1.5, 'line-color': color('edge'), 'target-arrow-color': color('edge'), 'target-arrow-shape': 'triangle', 'curve-style': 'bezier', 'overlay-opacity': 0,
  } },
  // the reader starts before the file is complete
  { selector: 'edge.stream', style: { 'line-style': 'dashed', 'line-color': color('three'), 'target-arrow-color': color('three') } },
];

const short = (text) => (text.length > 26 ? `…${text.slice(-25)}` : text);

function elements({ rules, chosen }) {
  const steps = new Set(rules.flatMap((r) => [...r.producers, ...r.consumers]));
  const node = (id, label, classes, more) => ({ group: 'nodes', classes, data: { id, label: short(label), wide: Math.min(label.length, 26) * 7 + 30, tip: label, ...more } });
  const edge = (source, target, classes, tip) => ({ group: 'edges', classes, data: { id: `${source}\n${target}`, source, target, tip } });
  return [
    ...[...steps].map((s) => node(`s ${s}`, s, 'step')),
    ...rules.map((r) => node(`f ${r.id}`, r.target, `${r.kind === 'dir' ? 'dir' : 'file'} ${r.id === chosen ? 'chosen' : ''}`, { rule: r.id })),
    ...rules.flatMap((r) => [
      ...r.producers.map((p) => edge(`s ${p}`, `f ${r.id}`, '', `${p} writes ${r.target}`)),
      ...r.consumers.map((c) => edge(`f ${r.id}`, `s ${c}`, r.stream ? 'stream' : '', `${c} reads ${r.target}${r.stream ? ' while it is written' : ' once it is complete'}`)),
    ]),
  ];
}

// The column of each node: after the nodes that lead to it. A cycle stops at the number of nodes.
function columns(cy) {
  const at = new Map(cy.nodes().map((n) => [n.id(), 0]));
  const most = Math.min(cy.nodes().length, 60);
  for (let round = 0, moved = true; moved && round < most; round++) {
    moved = false;
    cy.edges().forEach((e) => {
      const next = at.get(e.data('source')) + 1;
      if (next > at.get(e.data('target')) && next < most) {
        at.set(e.data('target'), next);
        moved = true;
      }
    });
  }
  return at;
}

function arrange(cy) {
  const at = columns(cy), rows = new Map();
  cy.nodes().forEach((n) => {
    const column = at.get(n.id());
    if (!rows.has(column)) rows.set(column, []);
    rows.get(column).push(n);
  });
  // each column in the order of what leads to it, so that fewer lines cross
  let x = 0;
  for (const column of [...rows.keys()].sort((a, b) => a - b)) {
    const nodes = rows.get(column);
    const height = (n) => {
      const before = n.incomers('node').map((o) => o.position('y'));
      return before.length ? before.reduce((a, b) => a + b) / before.length : 0;
    };
    const order = new Map(nodes.map((n) => [n.id(), height(n)]));
    nodes.sort((a, b) => order.get(a.id()) - order.get(b.id()));
    const wide = Math.max(...nodes.map((n) => n.data('wide')));
    x += wide / 2;
    nodes.forEach((n, i) => n.position({ x, y: (i - (nodes.length - 1) / 2) * 52 }));
    x += wide / 2 + 70;
  }
}

const kind = {
  open(box) {
    const cy = cytoscape({ container: box, style: style(), minZoom: 0.1, maxZoom: 2, boxSelectionEnabled: false, autounselectify: true, autoungrabify: true });
    const fit = () => {
      if (cy.elements().empty()) return;
      cy.fit(undefined, 16);
      if (cy.zoom() > 1.1) cy.zoom(1.1);
      cy.center();
    };
    let drawn = '';
    cy.on('mousemove', 'node, edge', ({ target, originalEvent }) => showTip([h('span', null, target.data('tip'))], originalEvent.clientX, originalEvent.clientY));
    cy.on('mouseover', 'node[rule]', () => { box.style.cursor = 'pointer'; });
    cy.on('mouseout', 'node, edge', () => { box.style.cursor = ''; hideTip(); });
    cy.on('tap', 'node[rule]', ({ target }) => box.dispatchEvent(new CustomEvent('choose-rule', { bubbles: true, detail: target.data('rule') })));
    cy.on('resize', fit);
    box.addEventListener('wheel', (event) => cy.userZoomingEnabled(event.ctrlKey || event.metaKey), { capture: true, passive: true });
    return {
      show(given) {
        const next = elements(given);
        cy.style(style());
        const shape = JSON.stringify(next.map((e) => [e.data.id, e.data.label]));
        if (shape === drawn) {
          for (const e of next) cy.getElementById(e.data.id).data(e.data).classes(e.classes);
          return;
        }
        drawn = shape;
        cy.elements().remove();
        cy.add(next);
        arrange(cy);
        fit();
      },
      close: () => cy.destroy(),
    };
  },
};

// `rules` are { id, target, kind, producers, consumers, stream }; `chosen` is the id of one.
export const flow = (given) => island(kind, 'flow', { class: 'flow', role: 'img', 'aria-label': `Data flow: ${given.rules.length} files` }, given);
