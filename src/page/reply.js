// The replies of the console: JSON as tables and rows, or as indented text.

import { bytes, clock, duration, h, latency, rate } from './dom.js';
import { island } from './island.js';
import { path } from './views.js';

const ROWS = 100; // the rows of a table before `Show more`
const TEXT = 200000; // the characters of the raw JSON before `Show all`
const FIRST = ['node', 'HostName', 'id', 'name', 'app', 'path']; // the columns that tell the rows apart
const entries = new Map(); // by id: the reply, which does not go through the comparison of an island

const isObject = (v) => v !== null && typeof v === 'object' && !Array.isArray(v);
const isEmpty = (v) => v === null || v === undefined || v === '' || (typeof v === 'object' && !Object.keys(v).length);
const order = (keys) => [...FIRST.filter((k) => keys.includes(k)), ...keys.filter((k) => !FIRST.includes(k))];

// The unit of a value, from the name that CAPIO and Tailscale give it. The dotted names are options.
function format(key, value) {
  if (key.includes('.')) return null;
  if (typeof value === 'string') {
    if (!/^\d{4}-\d\d-\d\dT\d\d:\d\d/.test(value)) return null;
    return value.startsWith('0001-') ? 'never' : Number.isNaN(Date.parse(value)) ? null : clock(Date.parse(value));
  }
  if (typeof value !== 'number') return null;
  if (/^(size|stored|bytes)$|Bytes$/.test(key)) return bytes(value);
  if (/_us(_|$)/.test(key)) return latency(value);
  if (key === 'mbit_s') return rate(value);
  if (/_ms$/.test(key)) return value > 1e11 ? clock(value) : `${value} ms`;
  if (/^seconds$|_s$/.test(key)) return value < 1 ? `${(value * 1000).toFixed(0)} ms` : duration(value);
  return null;
}

// The name of a value, without the unit that `format` writes.
function name(key, values) {
  if (key === 'mbit_s') return 'bandwidth';
  if (key === 'seconds') return 'duration';
  const formatted = values.some((v) => typeof v === 'number' && format(key, v) !== null);
  return (formatted ? key.replace(/_(us|ms|s)(?=_|$)/, '') : key).replace(/(?<=[a-z])_(?=[a-z])/g, key.includes('.') ? '_' : ' ');
}

// Something that opens on a click. Its content is made then.
function folded(title, make) {
  const box = h('details', null, h('summary', null, title));
  box.addEventListener('toggle', () => box.children.length === 1 && box.append(make()), { once: true });
  return box;
}

function simple(key, value) {
  if (isEmpty(value)) return h('span', { class: 'quiet' }, '–');
  if (typeof value === 'boolean') return value ? 'yes' : 'no';
  const text = format(key, value);
  if (text !== null) return h('span', { title: String(value) }, text);
  if (typeof value !== 'string') return String(value);
  if (value.length > 300) return folded(`${value.slice(0, 80)}… (${value.length} characters)`, () => h('div', { class: 'long' }, value));
  return key === 'path' ? path(value) : value;
}

function cell(key, value) {
  if (isEmpty(value) || typeof value !== 'object') return simple(key, value);
  const items = Array.isArray(value) ? value : Object.keys(value);
  if (Array.isArray(value) && value.length <= 5 && value.every((v) => typeof v !== 'object')) return value.join(', ');
  return folded(`${items.length} ${Array.isArray(value) ? 'item' : 'field'}${items.length === 1 ? '' : 's'}`, () => show(value));
}

// `rows` are pairs of a name, which may be null, and an object.
function table(rows) {
  const keys = order([...new Set(rows.flatMap(([, row]) => Object.keys(row)))])
    .filter((key) => rows.some(([, row]) => Object.hasOwn(row, key) && !isEmpty(row[key])));
  const named = rows.some(([title]) => title !== null);
  const numeric = new Set(keys.filter((key) => rows.some(([, row]) => typeof row[key] === 'number')));
  const body = h('tbody');
  const more = h('button', { type: 'button' }, 'Show more');
  let shown = 0;
  const add = () => {
    body.append(...rows.slice(shown, shown += shown ? 1000 : ROWS).map(([title, row]) => h('tr', null, named && h('th', { scope: 'row' }, title),
      keys.map((key) => h('td', { class: numeric.has(key) ? 'number' : '' }, Object.hasOwn(row, key) ? cell(key, row[key]) : '–')))));
    more.hidden = shown >= rows.length;
  };
  more.addEventListener('click', add);
  add();
  return h('div', null, h('div', { class: 'scroll', tabindex: 0, role: 'region', 'aria-label': 'Reply' }, h('table', null,
    h('thead', null, h('tr', null, named && h('th', { scope: 'col' }, 'key'),
      keys.map((key) => h('th', { scope: 'col', title: key, class: numeric.has(key) ? 'number' : '' }, name(key, rows.slice(0, ROWS).map(([, row]) => row[key])))))), body)), more);
}

function show(value) {
  if (Array.isArray(value)) {
    if (!value.length) return h('p', { class: 'quiet' }, 'Empty list');
    if (value.every(isObject)) return table(value.map((row) => [null, row]));
    return table(value.map((item, i) => [String(i), { value: item }]));
  }
  if (!isObject(value)) return h('p', { class: 'long' }, simple('', value));
  const fields = order(Object.keys(value)).map((key) => [key, value[key]]);
  if (!fields.length) return h('p', { class: 'quiet' }, 'Empty');
  // a map of objects alike, such as the peers of a tailnet, is a table
  if (fields.length > 1 && fields.every(([, v]) => isObject(v)) && Object.keys(fields[0][1]).some((k) => fields.every(([, v]) => Object.hasOwn(v, k)))) return table(fields);
  const nested = ([, v]) => !isEmpty(v) && typeof v === 'object' && !(Array.isArray(v) && v.length <= 20 && v.every((item) => typeof item !== 'object'));
  const flat = fields.filter((f) => !nested(f));
  return h('div', null,
    flat.length > 0 && h('table', { class: 'fields' }, h('tbody', null, flat.map(([key, v]) =>
      h('tr', null, h('th', { scope: 'row', title: key }, name(key, [v])), h('td', null, Array.isArray(v) && v.length ? v.join(', ') : simple(key, v)))))),
    fields.filter(nested).map(([key, v]) => h('section', null, h('h3', null, name(key, []), Array.isArray(v) && ` (${v.length})`), show(v))));
}

function raw(data) {
  const text = JSON.stringify(data, null, 2);
  const area = h('pre', { tabindex: 0 }, text.slice(0, TEXT));
  if (text.length <= TEXT) return area;
  const all = h('button', { type: 'button' }, `Show all ${bytes(text.length)}`);
  all.addEventListener('click', () => { area.replaceChildren(text); all.remove(); });
  return h('div', null, area, all);
}

const kind = {
  open: (box) => ({
    show({ id, raw: asText }) {
      const { data } = entries.get(id);
      box.replaceChildren(asText ? raw(data) : show(data));
    },
    close() {},
  }),
};

// JSON that a server sends as text is JSON all the same.
function parsed(data) {
  if (typeof data !== 'string' || !/^\s*[[{]/.test(data)) return data;
  try { return JSON.parse(data); } catch { return data; }
}

// The reply of an entry of the console. It is made once, not at each refresh of the page.
export function reply(entry) {
  if (!entries.has(entry.id)) entries.set(entry.id, { data: parsed(entry.data) });
  return island(kind, `reply-${entry.id}`, { class: 'data' }, { id: entry.id, raw: Boolean(entry.raw) });
}

// Whether the JSON of an entry shows more than its data.
export const structured = (entry) => entry.ok && parsed(entry.data) !== null && typeof parsed(entry.data) === 'object';

export const forget = (kept) => { for (const id of entries.keys()) if (!kept.some((e) => e.id === id)) entries.delete(id); };
