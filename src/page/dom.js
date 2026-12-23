// The building of the page, and how values read. Every text goes through `clean` into a text node:
// the names and the paths come from the servers and are never read as HTML.

// Show the characters that have no shape, or that turn the text around them, as a sign.
export function clean(text) {
  return String(text).replace(/[\u0000-\u0008\u000b-\u001f\u007f-\u009f\u200e\u200f\u202a-\u202e\u2066-\u2069]/g, '\ufffd');
}

// An element. `key` tells it from its neighbours when the page is drawn again; `style` is an object;
// true and false set or leave out an attribute; children that are null or false are left out.
export function h(tag, attributes, ...children) {
  const node = document.createElement(tag);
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
  // a library draws the inside of an island
  if (old.dataset?.island) return;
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

// ---- the note beside the pointer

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
