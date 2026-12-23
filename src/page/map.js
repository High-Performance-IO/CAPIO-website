// The map of the network: where each server goes, and its drawing.

import { h } from './dom.js';

let placed = { key: '', at: new Map() };

// How long a link is drawn: a slow one is longer. The unit is that of a link under a millisecond.
function wanted(us) {
  return us === null ? 1.4 : 1.1 + 0.2 * Math.max(0, Math.log10(us / 1000));
}

// Positions for `names` where the distance of two of them is close to `length(a, b)`. The ones known
// from the last time start where they were, so the map does not jump.
function place(names, length) {
  const key = names.join('\n') + names.flatMap((a, i) => names.slice(i + 1).map((b) => Math.round(length(a, b) * 3))).join();
  if (placed.key === key) return placed.at;
  const at = names.map((name, i) => {
    const turn = (2 * Math.PI * i) / names.length + 0.4;
    return placed.at.get(name)?.slice() || [Math.cos(turn) * names.length ** 0.5 * 0.6, Math.sin(turn) * names.length ** 0.5 * 0.6];
  });
  for (let step = 0; step < 400; step++) {
    const force = 0.25 * (1 - step / 400);
    for (let i = 0; i < names.length; i++) {
      for (let j = i + 1; j < names.length; j++) {
        const dx = at[j][0] - at[i][0], dy = at[j][1] - at[i][1];
        const far = Math.hypot(dx, dy) || 0.01, goal = length(names[i], names[j]);
        const move = (force * (far - goal)) / far / (1 + names.length / 12);
        at[i][0] += dx * move; at[i][1] += dy * move;
        at[j][0] -= dx * move; at[j][1] -= dy * move;
      }
    }
  }
  placed = { key, at: new Map(names.map((name, i) => [name, at[i]])) };
  return placed.at;
}

// Fit the positions in the area, turned the way that leaves the most room between the boxes.
function fit(points, area, size) {
  let best = null;
  for (let turn = 0; turn < 18; turn++) {
    const angle = (Math.PI * turn) / 18, cos = Math.cos(angle), sin = Math.sin(angle);
    const turned = points.map(([x, y]) => [x * cos - y * sin, x * sin + y * cos]);
    const range = (i) => {
      const all = turned.map((p) => p[i]);
      return [Math.min(...all), Math.max(...all)];
    };
    const [x, y] = [range(0), range(1)];
    const free = [area[0] - size[0] - 16, area[1] - size[1] - 16];
    let sx = free[0] / Math.max(x[1] - x[0], 1e-3), sy = free[1] / Math.max(y[1] - y[0], 1e-3);
    [sx, sy] = [Math.min(sx, sy * 3), Math.min(sy, sx * 3)];
    const at = turned.map((p) => [area[0] / 2 + (p[0] - (x[0] + x[1]) / 2) * sx, area[1] / 2 + (p[1] - (y[0] + y[1]) / 2) * sy]);
    let room = 1e9;
    for (let i = 0; i < at.length; i++) {
      for (let j = i + 1; j < at.length; j++) {
        room = Math.min(room, Math.max(Math.abs(at[i][0] - at[j][0]) / size[0], Math.abs(at[i][1] - at[j][1]) / size[1] / 1.6));
      }
    }
    if (!best || room > best.room + 1e-6) best = { room, at };
  }
  return separate(best.at, area, size);
}

// Push apart the boxes that overlap, and keep them all in the area.
function separate(at, area, size) {
  const gap = [size[0] + 12, size[1] + 12];
  for (let step = 0; step < 200; step++) {
    let moved = false;
    for (let i = 0; i < at.length; i++) {
      for (let j = i + 1; j < at.length; j++) {
        const over = [0, 1].map((k) => gap[k] - Math.abs(at[i][k] - at[j][k]));
        if (over[0] <= 0 || over[1] <= 0) continue;
        const k = over[0] / area[0] < over[1] / area[1] ? 0 : 1, way = at[i][k] <= at[j][k] ? 1 : -1;
        at[i][k] -= (way * over[k]) / 2;
        at[j][k] += (way * over[k]) / 2;
        moved = true;
      }
    }
    for (const p of at) for (const k of [0, 1]) p[k] = Math.min(area[k] - size[k] / 2 - 4, Math.max(size[k] / 2 + 4, p[k]));
    if (!moved) break;
  }
  return at;
}

const short = (text, most) => (text.length > most ? `${text.slice(0, most - 1)}…` : text);

// Draw the map. `nodes` are { name, state, lines }, the ones that are not `live` without links;
// `links` are { a, b, us, lines, state, title }; `entries` tell where the monitor connects:
// { name, label }. `lit` is the server, or the link as "a\nb", that the pointer or the user chose.
export function map({ nodes, links, entries, width, height, lit }) {
  const live = nodes.filter((n) => n.live), rest = nodes.filter((n) => !n.live);
  const small = live.length > 12, size = small ? [104, 26] : [150, 46];
  const perRow = Math.max(1, Math.floor((width - 16) / 158)), rows = Math.ceil(rest.length / perRow);
  const strip = rest.length ? rows * 36 + 26 : 0;
  const total = height + strip;
  const names = live.map((n) => n.name), me = '\n monitor';
  if (entries.length) names.push(me);
  const pair = new Map(links.map((l) => [`${l.a}\n${l.b}`, l]));
  const find = (a, b) => pair.get(`${a}\n${b}`) || pair.get(`${b}\n${a}`);
  const length = (a, b) => {
    if (a === me || b === me) return entries.some((e) => e.name === a || e.name === b) ? 1 : 1.9;
    const link = find(a, b);
    return link ? wanted(link.us) : 1.8;
  };
  const raw = place(names, length);
  const at = new Map();
  fit(names.map((n) => raw.get(n)), [width, height], size).forEach((p, i) => at.set(names[i], p));

  const crowded = live.length > 7;
  const chosen = (l) => lit && (lit === l.a || lit === l.b || lit === `${l.a}\n${l.b}`);
  const drawn = links.filter((l) => at.has(l.a) && at.has(l.b));
  // a label goes near the middle of its link, off the boxes and the other labels
  const taken = [...at.values()].map(([x, y]) => [x - size[0] / 2, y - size[1] / 2, x + size[0] / 2, y + size[1] / 2]);
  const label = (from, to, lines) => {
    const wide = Math.max(...lines.map((t) => t.length)) * 6.4 + 12, tall = lines.length * 14 + 4;
    const long = Math.hypot(to[0] - from[0], to[1] - from[1]) || 1;
    // on the line, or beside it where the boxes leave no room
    const across = [(from[1] - to[1]) / long, (to[0] - from[0]) / long];
    const aside = Math.abs(across[0]) * wide / 2 + Math.abs(across[1]) * tall / 2 + 3;
    for (const off of [0, aside, -aside]) {
      for (const t of [0.5, 0.42, 0.58, 0.34, 0.66, 0.27, 0.73]) {
        const x = from[0] + (to[0] - from[0]) * t + across[0] * off, y = from[1] + (to[1] - from[1]) * t + across[1] * off;
        const box = [x - wide / 2, y - tall / 2, x + wide / 2, y + tall / 2];
        const free = box[0] >= 0 && box[1] >= 0 && box[2] <= width && box[3] <= height
          && !taken.some((o) => box[0] < o[2] && o[0] < box[2] && box[1] < o[3] && o[1] < box[3]);
        if (free) {
          taken.push(box);
          return { x, y, wide, tall, lines };
        }
      }
    }
    return null;
  };
  const text = (l, kind) => l && h('g', { class: `label ${kind}` },
    h('rect', { x: l.x - l.wide / 2, y: l.y - l.tall / 2, width: l.wide, height: l.tall, rx: 4 }),
    l.lines.map((line, i) => h('text', { x: l.x, y: l.y - l.tall / 2 + 14 + i * 14, 'text-anchor': 'middle' }, line)));

  const strokes = [], texts = [];
  for (const entry of entries.filter((e) => at.has(e.name))) {
    const [from, to] = [at.get(me), at.get(entry.name)];
    strokes.push(h('line', { class: 'entry', x1: from[0], y1: from[1], x2: to[0], y2: to[1] }));
  }
  // the chosen links take their room first
  let hidden = 0;
  for (const link of [...drawn].sort((a, b) => Boolean(chosen(b)) - Boolean(chosen(a)))) {
    const [from, to] = [at.get(link.a), at.get(link.b)];
    const line = { x1: from[0], y1: from[1], x2: to[0], y2: to[1] };
    const key = `${link.a}\n${link.b}`;
    strokes.push(h('g', { key, class: `link ${link.state} ${chosen(link) ? 'lit' : lit ? 'dim' : ''}`, 'data-do': 'open', 'data-detail': JSON.stringify(['link', link.a, link.b]), 'data-tip': link.title },
      h('line', line), h('line', { ...line, class: 'hit' })));
    if (!link.lines.length) continue;
    const numbers = !crowded || chosen(link) ? label(from, to, link.lines) : null;
    if (numbers) texts.push(text(numbers, link.state));
    else hidden++;
  }
  const box = (n, x, y, [w, tall]) => h('g', {
    key: n.name, class: `node ${n.state} ${lit === n.name ? 'lit' : ''}`, tabindex: 0, role: 'button', 'aria-label': `${n.name}, ${n.lines.join(', ')}`,
    'data-do': 'open', 'data-detail': JSON.stringify(['server', n.name]), 'data-node': n.name,
  },
    h('title', null, n.name),
    h('rect', { x: x - w / 2, y: y - tall / 2, width: w, height: tall, rx: 8 }),
    h('circle', { cx: x - w / 2 + 13, cy: tall > 30 ? y - 8 : y, r: 4 }),
    h('text', { class: 'name', x: x - w / 2 + 23, y: tall > 30 ? y - 4 : y + 4 }, short(n.name, Math.floor((w - 28) / 7.2))),
    tall > 30 && h('text', { class: `sub ${n.blocked ? 'blocked' : ''}`, x: x - w / 2 + 23, y: y + 13 }, short(n.lines.join(', '), 21)));
  return {
    hidden,
    svg: h('svg', { class: `map ${crowded ? 'crowded' : ''}`, viewBox: `0 0 ${width} ${total}`, width, height: total, role: 'group', 'aria-label': 'Map of the servers and their links' },
      strokes, texts,
      live.map((n) => box(n, ...at.get(n.name), size)),
      entries.length > 0 && h('g', { class: 'me' },
        h('title', null, entries.map((e) => `${e.name}: ${e.label}`).join('\n')),
        h('rect', { x: at.get(me)[0] - size[0] / 2, y: at.get(me)[1] - 20, width: size[0], height: 40, rx: 20 }),
        h('text', { x: at.get(me)[0], y: at.get(me)[1] - 3, 'text-anchor': 'middle' }, 'this monitor'),
        h('text', { class: 'sub', x: at.get(me)[0], y: at.get(me)[1] + 12, 'text-anchor': 'middle' },
          entries.length > 1 ? `connects to ${entries.length}` : short(entries[0].label, small ? 14 : 21))),
      rest.length > 0 && h('line', { class: 'grid', x1: 0, x2: width, y1: height + 6, y2: height + 6 }),
      rest.map((n, i) => box(n, 84 + (i % perRow) * 158, height + 36 + Math.floor(i / perRow) * 36, [150, 28]))),
  };
}
