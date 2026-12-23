// The charts of values over time, drawn by uPlot.

import { clock, h, hideTip, showTip } from './dom.js';
import { color, island } from './island.js';

const hour = (ms) => new Date(ms).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit', second: '2-digit', hour12: false });

// How each value is written. A function does not go through the comparison of what is shown.
const formats = new Map();

// uPlot takes one list of times, and the values of each line at those times.
const columns = (series) => uPlot.join(series.map((s) => [s.points.map((p) => p[0]), s.points.map((p) => p[1])]));

// The value of a line that is nearest to the place `at`, for a line without a value there.
function nearest(values, at) {
  for (let far = 0; far < values.length; far++) {
    for (const i of [at - far, at + far]) if (values[i] !== null && values[i] !== undefined) return i;
  }
  return -1;
}

// The steps of an axis of bytes: they read as whole numbers of KiB, MiB...
const doubles = Array.from({ length: 44 }, (_, i) => 2 ** i);

function options(box, now) {
  const { id, series, whole, small, binary } = now();
  const line = (s) => ({ label: s.name, stroke: () => color(s.color), width: small ? 1.5 : 2, points: { show: false }, spanGaps: true, ...(s.dash ? { dash: s.dash === 'dashed' ? [7, 4] : [2, 3] } : {}) });
  const base = {
    width: box.clientWidth || 100, height: box.clientHeight || 40, ms: 1, legend: { show: false },
    series: [{}, ...series.map(line)],
    scales: { y: { range: (_, low, high) => [0, Math.max(high * 1.1, (now().max || 0) * 1.1, whole ? 1.1 : binary ? 1024 : 1e-6)] } },
  };
  if (small) return { ...base, cursor: { show: false }, axes: [{ show: false }, { show: false }], padding: [2, 0, 2, 0] };
  const axis = { stroke: () => color('quiet'), font: '11px system-ui, sans-serif', ticks: { show: false } };
  const grid = { stroke: () => color('line'), width: 1 };
  return {
    ...base,
    cursor: { y: false, points: { size: 8 }, drag: { x: true, y: false }, focus: { prox: series.length > 2 ? 20 : -1 } },
    focus: { alpha: 0.25 },
    axes: [
      { ...axis, grid: { show: false }, space: 80, size: 26, values: (_, times) => times.map(hour) },
      { ...axis, grid, space: 34, size: 74, values: (_, values) => values.map(formats.get(id)), ...(whole ? { incrs: [1, 2, 5, 10, 20, 50, 100, 200, 500, 1000, 5000, 10000] } : binary ? { incrs: doubles } : {}) },
    ],
  };
}

const kind = {
  open(box, first) {
    let given = first, zoomed = false, nearby = null; // nearby: the line under the pointer, if there are many
    const plot = new uPlot({
      ...options(box, () => given),
      hooks: first.small ? {} : {
        setSeries: [(_, i) => { nearby = i; }],
        setSelect: [(u) => { zoomed ||= u.select.width > 0; }],
        setCursor: [(u) => {
          const { idx, left, top } = u.cursor;
          if (idx === null || idx === undefined || left < 0) return hideTip();
          const area = u.over.getBoundingClientRect();
          const lines = given.series.map((s, i) => ({ s, at: nearest(u.data[i + 1], idx), values: u.data[i + 1], i: i + 1 })).filter((l) => l.at >= 0);
          // with many lines, the one that is pointed at comes first, then the highest
          if (lines.length > 4) lines.sort((a, b) => (b.i === nearby) - (a.i === nearby) || b.values[b.at] - a.values[a.at]);
          const rest = lines.splice(12).length;
          showTip([h('div', { class: 'quiet' }, clock(u.data[0][idx])), ...lines.map(({ s, at, values }) => {
            const parts = s.points.find((p) => p[0] === u.data[0][at])?.[2];
            return h('div', null, h('i', { class: `line ${s.color} ${s.dash || ''}` }), h('b', null, formats.get(given.id)(values[at])), ` ${s.name}`, parts && h('span', { class: 'quiet' }, ` ${parts}`));
          }), ...(rest ? [h('div', { class: 'quiet' }, `and ${rest} more`)] : [])], area.left + left, area.top + top);
        }],
      },
    }, columns(first.series), box);
    if (!first.small) plot.over.addEventListener('dblclick', () => { zoomed = false; });
    const sized = new ResizeObserver(() => box.clientWidth && plot.setSize({ width: box.clientWidth, height: box.clientHeight }));
    sized.observe(box);
    return {
      show(next) {
        given = next;
        // what the user zoomed on stays in view while values arrive
        plot.setData(columns(next.series), !zoomed);
        if (zoomed) plot.redraw();
      },
      close() {
        sized.disconnect();
        plot.destroy();
      },
    };
  },
};

// `series` is a list of { name, color, dash, points: [[ms, value, note], ...] }, all in the unit that `format`
// writes. `whole` is for values that are counts, and `binary` for bytes. The axis reaches `max` at
// least.
export function lineChart({ id, label, series, format, whole = false, binary = false, max = 0, tall = false, legend = true }) {
  if (new Set(series.flatMap((s) => s.points.map((p) => p[0]))).size < 2) return h('p', { class: 'empty' }, 'Collecting data…');
  formats.set(id, format);
  return h('figure', { class: 'chart', key: `chart-${id}` },
    h('figcaption', { class: 'legend' }, legend && series.length > 1 && series.map((s) => h('span', null, h('i', { class: `line ${s.color}` }), s.name)),
      h('span', null, 'Drag to zoom, double-click to reset')),
    // a chart of other lines is another chart
    island(kind, `${id}/${series.map((s) => s.name).join('/')}`, { class: `plot ${tall ? 'tall' : ''}`, role: 'img', 'aria-label': label }, { id, series, whole, binary, max }));
}

// The small line of a tile: the value beside it says the same.
export function sparkline(id, points) {
  if (points.length < 2) return null;
  return island(kind, `spark-${id}`, { class: 'spark', 'aria-hidden': 'true' }, { series: [{ name: '', color: 'one', points }], small: true });
}
