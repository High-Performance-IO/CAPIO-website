// The pages of a long list: which part shows, and the way to the others.

import { h } from './dom.js';

export const SIZE = 50;
const SIZES = [25, 50, 100, 200];
const number = (n) => n.toLocaleString('en-US');

// The pages to offer: the first, the last, and those around the one that shows.
function near(page, pages) {
  const shown = [...new Set([1, page - 1, page, page + 1, pages])].filter((p) => p >= 1 && p <= pages).sort((a, b) => a - b);
  // a gap of a single page is that page
  return shown.flatMap((p, i) => (p - shown[i - 1] === 2 ? [p - 1, p] : p - shown[i - 1] > 2 ? [null, p] : [p]));
}

// `name` is the list, in S.tables. Nothing for a list that fits in the smallest page.
export function pager(name, { page, size, total }, where = '') {
  if (total <= SIZES[0]) return null;
  const pages = Math.max(1, Math.ceil(total / size));
  const go = (to, text, title, more) => h('button', { type: 'button', 'data-do': 'page', 'data-table': name, 'data-page': to, title, 'aria-label': title, disabled: to < 1 || to > pages, ...more }, text);
  return h('nav', { class: 'pager', key: `pager-${name}${where}`, 'aria-label': 'Pages' },
    h('span', { class: 'quiet' }, `${number((page - 1) * size + 1)}–${number(Math.min(total, page * size))} of ${number(total)}`),
    h('span', { class: 'pages' }, go(page - 1, '‹', 'Previous page'),
      near(page, pages).map((p) => (p === null ? h('span', { class: 'quiet' }, '…') : go(p, number(p), `Page ${p}`, p === page ? { 'aria-current': 'page' } : {}))),
      go(page + 1, '›', 'Next page')),
    h('label', { class: 'quiet' }, h('select', { 'data-input': 'size', 'data-table': name, 'aria-label': 'Rows per page', value: String(size) }, SIZES.map((s) => h('option', { value: String(s), key: s }, s))), ' per page'));
}

// The rows of the page of `rows` that shows. The place is kept in S.tables[name].
export function paged(S, name, rows) {
  const kept = S.tables[name] ||= {};
  const size = kept.size || SIZE;
  const page = Math.min(kept.page || 1, Math.max(1, Math.ceil(rows.length / size)));
  return { rows: rows.slice((page - 1) * size, page * size), at: { page, size, total: rows.length } };
}
