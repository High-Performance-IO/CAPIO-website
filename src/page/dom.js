// The building of the page, and how values read. Every text goes through `clean` into a text node:
// the names and the paths come from the servers and are never read as HTML.

const SVG = 'http://www.w3.org/2000/svg';
const SVG_TAGS = new Set(['svg', 'g', 'path', 'line', 'rect', 'circle', 'text', 'tspan', 'title', 'polyline']);

// Show the characters that have no shape, or that turn the text around them, as a sign.
export function clean(text) {
  return String(text).replace(/[\u0000-\u0008\u000b-\u001f\u007f-\u009f\u200e\u200f\u202a-\u202e\u2066-\u2069]/g, '\ufffd');
}

// An element. `key` tells it from its neighbours when the page is drawn again; `style` is an object;
// true and false set or leave out an attribute; children that are null or false are left out.
export function h(tag, attributes, ...children) {
  const node = SVG_TAGS.has(tag) ? document.createElementNS(SVG, tag) : document.createElement(tag);
  let value;
  for (const [name, given] of Object.entries(attributes || {})) {
    if (given === null || given === undefined || given === false) continue;
    if (name === 'key') node.key = String(given);
    else if (name === 'style') for (const [k, v] of Object.entries(given)) node.style.setProperty(k, v);
    else if (name === 'value') value = given;
    else if (name === 'checked') node.checked = true;
    else node.setAttribute(name, given === true ? '' : clean(given));
  }
  add(node, children);
  if (value !== undefined) node.value = value;
  return node;
}

function add(node, children) {
  for (const child of children) {
    if (Array.isArray(child)) add(node, child);
    else if (child instanceof Node) node.append(child);
    else if (child !== null && child !== undefined && child !== false) node.append(clean(child));
  }
}

// Change `old` into `next` with as few changes as possible: what the user has selected, scrolled or
// focused stays as it is.
export function morph(old, next) {
  if (old.nodeName !== next.nodeName || old.key !== next.key) {
    old.replaceWith(next);
    return;
  }
  if (old.nodeType === Node.TEXT_NODE) {
    if (old.data !== next.data) old.data = next.data;
    return;
  }
  for (const { name } of [...old.attributes]) {
    if (name !== 'style' && !next.hasAttribute(name)) old.removeAttribute(name);
  }
  for (const { name, value } of [...next.attributes]) {
    if (name !== 'style' && old.getAttribute(name) !== value) old.setAttribute(name, value);
  }
  if (old.style && old.style.cssText !== next.style.cssText) old.style.cssText = next.style.cssText;
  morphChildren(old, next);
  if (old.nodeName === 'INPUT') old.checked = next.checked;
  if ('value' in old && old.nodeName !== 'BUTTON' && old !== document.activeElement && old.value !== next.value) {
    old.value = next.value;
  }
}

function morphChildren(old, next) {
  const keyed = new Map();
  for (const child of old.childNodes) if (child.key !== undefined) keyed.set(child.key, child);
  let at = old.firstChild;
  for (const child of [...next.childNodes]) {
    const match = child.key !== undefined ? keyed.get(child.key) : at && at.key === undefined ? at : null;
    if (match && match.nodeName === child.nodeName) {
      if (match === at) at = at.nextSibling;
      else old.insertBefore(match, at);
      morph(match, child);
    } else {
      old.insertBefore(child, at);
    }
  }
  while (at) {
    const after = at.nextSibling;
    at.remove();
    at = after;
  }
}

// ---- values

export function duration(seconds) {
  const s = Math.max(0, seconds), whole = Math.floor(s);
  const two = (n) => String(n).padStart(2, '0');
  if (whole < 60) return `${whole}s`;
  if (whole < 3600) return `${Math.floor(whole / 60)}m ${two(whole % 60)}s`;
  if (whole < 86400) return `${Math.floor(whole / 3600)}h ${two(Math.floor(whole / 60) % 60)}m`;
  return `${Math.floor(whole / 86400)}d ${two(Math.floor(whole / 3600) % 24)}h`;
}

export function bytes(count) {
  let value = Math.max(0, count);
  if (value < 1024) return `${Math.round(value)} B`;
  for (const unit of ['KiB', 'MiB', 'GiB', 'TiB']) {
    value /= 1024;
    if (value < 1024 || unit === 'TiB') return `${value.toFixed(1)} ${unit}`;
  }
}

export function latency(us) {
  if (us < 1000) return `${us.toFixed(0)} µs`;
  return us < 10000 ? `${(us / 1000).toFixed(1)} ms` : `${(us / 1000).toFixed(0)} ms`;
}

export function rate(mbit) {
  if (mbit < 10) return `${mbit.toFixed(1)} Mbit/s`;
  return mbit < 1000 ? `${mbit.toFixed(0)} Mbit/s` : `${(mbit / 1000).toFixed(1)} Gbit/s`;
}

export function count(number, what) {
  return `${number} ${what}${number === 1 ? '' : 's'}`;
}

// The local time, with the day if it is not today.
export function clock(ms) {
  const time = new Date(ms), today = new Date();
  const hours = time.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit', second: '2-digit', hour12: false });
  if (time.toDateString() === today.toDateString()) return hours;
  return `${time.toLocaleDateString([], { day: 'numeric', month: 'short' })} ${hours}`;
}

// ---- a chart of lines over time

let charts = new Map();

// `series` is a list of { name, color, points: [[ms, value], ...] }, at most three, all in the unit
// that `format` writes. The pointer shows the values of each moment.
export function lineChart({ id, label, series, format, width = 560, height = 170, whole = false }) {
  const left = 62, right = 12, top = 10, bottom = 24;
  const all = series.flatMap((s) => s.points);
  if (all.length < 2) return h('p', { class: 'empty' }, 'The history starts here: it needs a second value.');
  const from = Math.min(...all.map((p) => p[0])), to = Math.max(...all.map((p) => p[0]), from + 1000);
  const ticks = niceTicks(Math.max(...all.map((p) => p[1])), whole), max = ticks.at(-1);
  const x = (ms) => left + ((ms - from) / (to - from)) * (width - left - right);
  const y = (v) => height - bottom - (v / max) * (height - top - bottom);
  charts.set(id, { series, format, x, from, to, left, right, width, top, bottom, height });
  return h('figure', { class: 'chart' },
    series.length > 1 && h('figcaption', { class: 'legend' }, series.map((s) =>
      h('span', null, h('i', { class: `line ${s.color}` }), s.name))),
    h('svg', { viewBox: `0 0 ${width} ${height}`, role: 'img', 'aria-label': label, 'data-chart': id },
      ticks.map((t) => h('g', null,
        h('line', { class: t ? 'grid' : 'axis', x1: left, x2: width - right, y1: y(t), y2: y(t) }),
        h('text', { class: 'tick', x: left - 8, y: y(t) + 4, 'text-anchor': 'end' }, format(t)))),
      [from, to].map((ms, i) => h('text', { class: 'tick', x: x(ms), y: height - 6, 'text-anchor': i ? 'end' : 'start' }, clock(ms))),
      series.map((s) => h('polyline', { class: `line ${s.color}`, points: s.points.map((p) => `${x(p[0]).toFixed(1)},${y(p[1]).toFixed(1)}`).join(' ') })),
      h('line', { class: 'cross', x1: -9, x2: -9, y1: top, y2: height - bottom })));
}

function niceTicks(max, whole) {
  const goal = Math.max(max, whole ? 1 : 1e-9) / 3;
  const power = 10 ** Math.floor(Math.log10(goal));
  let step = [1, 2, 5, 10].map((m) => m * power).find((s) => s >= goal * 0.999);
  if (whole) step = Math.max(1, Math.ceil(step));
  const ticks = [0];
  while (ticks.at(-1) < max || ticks.length < 2) ticks.push(ticks.at(-1) + step);
  return ticks;
}

// The small line of a tile: the value beside it says the same.
export function sparkline(points) {
  if (points.length < 2) return null;
  const max = Math.max(...points, 1);
  const at = points.map((v, i) => `${((i / (points.length - 1)) * 100).toFixed(1)},${(23 - (v / max) * 21).toFixed(1)}`);
  return h('svg', { class: 'spark', viewBox: '0 0 100 24', preserveAspectRatio: 'none', 'aria-hidden': 'true' },
    h('polyline', { points: at.join(' ') }));
}

export function showTip(lines, x, y) {
  const tip = document.getElementById('tip');
  tip.replaceChildren(...lines);
  tip.hidden = false;
  const box = tip.getBoundingClientRect();
  tip.style.left = `${Math.max(4, Math.min(x + 14, innerWidth - box.width - 8))}px`;
  tip.style.top = `${y + 18 + box.height > innerHeight ? y - box.height - 10 : y + 18}px`;
}

export function hideTip() {
  document.getElementById('tip').hidden = true;
}

document.addEventListener('pointermove', (event) => {
  const svg = event.target.closest?.('[data-chart]');
  for (const cross of document.querySelectorAll('[data-chart] .cross')) {
    if (cross.parentNode !== svg) cross.setAttribute('x1', -9), cross.setAttribute('x2', -9);
  }
  const chart = svg && charts.get(svg.dataset.chart);
  if (!chart) {
    if (!event.target.closest?.('[data-tip]')) hideTip();
    return;
  }
  const box = svg.getBoundingClientRect();
  const at = ((event.clientX - box.left) / box.width) * chart.width;
  const span = chart.width - chart.left - chart.right;
  const ms = chart.from + ((at - chart.left) / span) * (chart.to - chart.from);
  const near = (points) => points.reduce((a, b) => (Math.abs(b[0] - ms) < Math.abs(a[0] - ms) ? b : a));
  const found = chart.series.filter((s) => s.points.length).map((s) => [s, near(s.points)]);
  const moment = near(found.map((f) => f[1]))[0], x = chart.x(moment);
  svg.querySelector('.cross').setAttribute('x1', x);
  svg.querySelector('.cross').setAttribute('x2', x);
  showTip([h('div', { class: 'quiet' }, clock(moment)), ...found.map(([s, p]) =>
    h('div', null, h('i', { class: `line ${s.color}` }), h('b', null, chart.format(p[1])), ` ${s.name}`))], event.clientX, event.clientY);
});
