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

function options(box, { id, series, whole, small }) {
  const line = (s) => ({ label: s.name, stroke: () => color(s.color), width: small ? 1.5 : 2, points: { show: false }, spanGaps: true });
  const base = {
    width: box.clientWidth || 100, height: box.clientHeight || 40, ms: 1, legend: { show: false },
    series: [{}, ...series.map(line)],
    scales: { y: { range: (_, low, high) => [0, Math.max(high * 1.1, whole ? 1.1 : 1e-6)] } },
  };
  if (small) return { ...base, cursor: { show: false }, axes: [{ show: false }, { show: false }], padding: [2, 0, 2, 0] };
  const axis = { stroke: () => color('quiet'), font: '11px system-ui, sans-serif', ticks: { show: false } };
  const grid = { stroke: () => color('line'), width: 1 };
  return {
    ...base,
    cursor: { y: false, points: { size: 8 }, drag: { x: true, y: false } },
    axes: [
      { ...axis, grid: { show: false }, space: 80, size: 26, values: (_, times) => times.map(hour) },
      { ...axis, grid, space: 34, size: 74, values: (_, values) => values.map(formats.get(id)), ...(whole ? { incrs: [1, 2, 5, 10, 20, 50, 100, 200, 500, 1000, 5000, 10000] } : {}) },
    ],
  };
}

const kind = {
  open(box, first) {
    let given = first, zoomed = false;
    const plot = new uPlot({
      ...options(box, first),
      hooks: first.small ? {} : {
        setSelect: [(u) => { zoomed ||= u.select.width > 0; }],
        setCursor: [(u) => {
          const { idx, left, top } = u.cursor;
          if (idx === null || idx === undefined || left < 0) return hideTip();
          const area = u.over.getBoundingClientRect();
          showTip([h('div', { class: 'quiet' }, clock(u.data[0][idx])), ...given.series.map((s, i) => {
            const at = nearest(u.data[i + 1], idx);
            return at >= 0 && h('div', null, h('i', { class: `line ${s.color}` }), h('b', null, formats.get(given.id)(u.data[i + 1][at])), ` ${s.name}`);
          }).filter(Boolean)], area.left + left, area.top + top);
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

// `series` is a list of { name, color, points: [[ms, value], ...] }, all in the unit that `format`
// writes. `whole` is for values that are counts.
export function lineChart({ id, label, series, format, whole = false }) {
  if (new Set(series.flatMap((s) => s.points.map((p) => p[0]))).size < 2) return h('p', { class: 'empty' }, 'The history starts here: it needs a second value.');
  formats.set(id, format);
  return h('figure', { class: 'chart', key: `chart-${id}` },
    h('figcaption', { class: 'legend' }, series.length > 1 && series.map((s) => h('span', null, h('i', { class: `line ${s.color}` }), s.name)),
      h('span', null, 'Drag to zoom in, double-click to see everything.')),
    // a chart of other lines is another chart
    island(kind, `${id}/${series.map((s) => s.name).join('/')}`, { class: 'plot', role: 'img', 'aria-label': label }, { id, series, whole }));
}

// The small line of a tile: the value beside it says the same.
export function sparkline(id, points) {
  if (points.length < 2) return null;
  return island(kind, `spark-${id}`, { class: 'spark', 'aria-hidden': 'true' }, { series: [{ name: '', color: 'one', points }], small: true });
}
