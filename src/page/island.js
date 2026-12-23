// The parts of the page that a library draws. `morph` leaves them alone, and `settle` gives them
// what they show after the page is drawn.

import { h } from './dom.js';

const wanted = new Map(); // by id: { kind, given }, what the last drawing of the page asks for
const open = new Map(); // by id: { box, shown, part }

// A place for a library in the page. `kind` has open(box, given), which returns { show, close }.
export function island(kind, id, attributes, given) {
  wanted.set(id, { kind, given });
  return h('div', { ...attributes, key: `island-${id}`, 'data-island': id });
}

// Colours for a canvas, which does not read the variables of the style sheet.
export const color = (name) => getComputedStyle(document.documentElement).getPropertyValue(`--${name}`).trim();

export function settle() {
  const boxes = new Map([...document.querySelectorAll('[data-island]')].map((box) => [box.dataset.island, box]));
  for (const [id, { box, part }] of open) {
    if (boxes.get(id) === box) continue;
    part.close();
    open.delete(id);
  }
  const theme = ['surface', 'ink', 'one'].map(color).join();
  for (const [id, box] of boxes) {
    const { kind, given } = wanted.get(id);
    const shown = theme + JSON.stringify(given);
    let it = open.get(id);
    if (!it) open.set(id, it = { box, part: kind.open(box, given) });
    if (it.shown === shown) continue;
    it.shown = shown;
    it.part.show(given);
  }
  for (const id of wanted.keys()) if (!boxes.has(id)) wanted.delete(id);
}
