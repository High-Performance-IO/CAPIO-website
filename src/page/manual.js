// The manuals of the components: a view that shows them, and the links to them from the tools.
// `manual/build.py` makes one for each version of each component, in `<component>/` and in
// `master/<component>/`. A program built without them links to the website.

import { h } from './dom.js';
import { island } from './island.js';

const WEBSITE = 'https://capio.hpc4ai.it/docs/';
const COMPONENTS = [['capio', 'CAPIO'], ['capiocl', 'CAPIO-CL'], ['pycapio', 'PyCAPIO'], ['calf', 'CALF']];
const FOUND = 60; // the most results of a search that show
const PLACE = /^((?:master\/)?(\w+))\/([\w-]+\.html)(?:#(.*))?$/;

let options = {}; // the place of each option of the server
const books = {}; // by folder: { nav, search }, or { missing } if this build has none
let redraw = () => {};

// ---- where things are

// The page that an address names, after `#/manual/`. It must not choose anything else to show.
export function readPage(address) {
  const [, folder, name, file, anchor = ''] = address.match(PLACE) || ['', 'capio', 'capio', 'capio_user.html'];
  return { folder, name, file, anchor, master: folder.startsWith('master/') };
}

const address = (folder, file) => `#/manual/${folder}/${file}`;
export const manualHref = (S, place) => (S.facts?.manual === false ? WEBSITE + place : `#/manual/${place}`);
// This link opens another tab: what is in a form stays there. The opener shares the access token.
export const manualLink = (S, place, title) => h('a', { href: manualHref(S, place), target: '_blank', rel: S.facts?.manual === false ? 'noopener' : 'opener', key: `manual-${place}` }, title);
export const optionLink = (S, key) => options[key] && manualLink(S, options[key], 'Manual');

const read = async (path) => {
  const response = await fetch(`/manual/${path}`);
  return response.ok ? response.json() : null;
};

// Read where the options are: in the manual of the release, or else in that of the development version.
export async function readPlaces() {
  const places = async (folder) => Object.fromEntries(Object.entries(await read(`${folder}/options.json`) || {}).map(([key, place]) => [key, `${folder}/${place}`]));
  const [release, master] = await Promise.all([places('capio'), places('master/capio')]);
  options = { ...master, ...release };
}

function book(folder) {
  if (!books[folder]) {
    books[folder] = {};
    read(`${folder}/nav.json`).then((nav) => { books[folder] = nav ? { nav } : { missing: true }; }, () => delete books[folder]).then(() => redraw());
  }
  return books[folder];
}

function searchable(folder) {
  const it = books[folder];
  if (!it.search) {
    it.search = [];
    read(`${folder}/search.json`).then((entries) => { it.search = entries || []; }, () => delete it.search).then(() => redraw());
  }
  return it.search;
}

// ---- the view

export function manualTabs(S) {
  const { name, master } = S.page;
  return h('nav', { 'aria-label': 'Components' }, COMPONENTS.map(([id, title]) =>
    h('a', { href: address(master ? `master/${id}` : id, `${id}_user.html`), 'aria-current': id === name ? 'page' : null }, title)));
}

const files = (nav) => new Set([...nav.guides.flatMap((g) => [g.page, ...g.pages.map(([, label]) => label)].map((label) => `${label}.html`)), ...nav.source.map(([, label]) => `${label}.html`)]);

// The two versions. The other one shows the same page if it has it.
function versions({ folder, name, file }) {
  const one = (place, title) => {
    const nav = book(place).nav;
    const same = nav && files(nav).has(file) ? file : `${name}_user.html`;
    return h('a', { href: address(place, same), 'aria-current': place === folder ? 'true' : null }, h('span', null, title), h('small', null, nav?.version || '…'));
  };
  return h('div', { class: 'versions', role: 'group', 'aria-label': 'Version' }, one(name, 'Release'), one(`master/${name}`, 'Development'));
}

function results(folder, words) {
  const text = words.trim().toLowerCase();
  const rank = ([title]) => { const t = title.toLowerCase(); return t === text ? 0 : t.startsWith(text) ? 1 : 2; };
  // the pages come first in the file, and the order of equal ranks stays
  const found = searchable(folder).filter(([title]) => title.toLowerCase().includes(text)).sort((a, b) => rank(a) - rank(b));
  if (!found.length) return h('p', { class: 'empty' }, 'No results.');
  return [h('ul', { class: 'found' }, found.slice(0, FOUND).map(([title, scope, place]) =>
    h('li', null, h('a', { href: address(folder, place) }, h('span', null, title), scope && scope !== title && h('small', null, scope))))),
  found.length > FOUND && h('p', { class: 'quiet' }, `${FOUND} of ${found.length} results.`)];
}

function contents({ folder, file }, nav) {
  const link = (title, label, more) => h('li', null, h('a', { href: address(folder, `${label}.html`), 'aria-current': file === `${label}.html` ? 'page' : null, ...more }, title));
  return [...nav.guides.map((g) => h('ul', { key: g.page }, link(g.title, g.page, { class: 'guide' }), g.pages.map(([title, label]) => link(title, label)))),
    h('ul', { key: 'source' }, h('li', { class: 'guide' }, 'Source code'), nav.source.map(([title, label]) => link(title, label)))];
}

export function manualTool(S, draw) {
  redraw = draw;
  const it = book(S.page.folder);
  if (it.missing) return h('section', { class: 'panel' }, h('p', null, 'This build does not contain the manual: the build printed a warning with the reason. It is also at ', h('a', { href: WEBSITE, target: '_blank', rel: 'noopener' }, WEBSITE), '.'));
  if (!it.nav) return h('p', { class: 'empty' }, 'Loading…');
  return h('div', { class: 'book' },
    h('aside', { class: 'index', 'aria-label': 'Contents' },
      versions(S.page),
      h('input', { type: 'search', id: 'filter', placeholder: `Search ${it.nav.title} ( / )`, 'aria-label': `Search the manual of ${it.nav.title}`, 'data-input': 'manual', value: S.search }),
      h('div', { class: 'list', key: S.search.trim() ? 'found' : 'contents' }, S.search.trim() ? results(S.page.folder, S.search) : contents(S.page, it.nav))),
    island(PAGE, 'manual', { class: 'pages' }, S.page));
}

// ---- a page, from the HTML that Doxygen writes

const ID = 'm-'; // before the ids of a page, so that none is one of the dashboard

// Take the title and the text out of a page of Doxygen, with links that stay in this view.
function convert(text, base) {
  // the page forbids styles and scripts in the attributes: the ones here are only read
  const quiet = text.replace(/<[a-z][^>]*>/gi, (tag) => tag.replace(/\s(style|on\w+)=/g, ' data-$1='));
  const page = new DOMParser().parseFromString(quiet, 'text/html');
  const article = h('article', { class: 'page' });
  const above = [...page.querySelectorAll('#nav-path .navelem a')];
  if (above.length) article.append(h('p', { class: 'above' }, above.flatMap((a, i) => [i > 0 && ' / ', a])));
  article.append(...page.querySelectorAll('.header, .contents'));
  article.querySelectorAll('script, .levels, .ttc, .permalink, .toc, .snippet:empty, .dynheader img').forEach((node) => node.remove());
  for (const node of article.querySelectorAll('*')) {
    for (const rule of node.dataset.style?.split(';') || []) {
      const [name, value] = rule.split(':').map((part) => part.trim());
      if (['width', 'height', 'text-align', 'display'].includes(name) && value) node.style.setProperty(name, value);
    }
    if (node.id) node.id = ID + node.id;
    if (node.hasAttribute('src')) node.src = new URL(node.getAttribute('src'), base).pathname;
    if (node.hasAttribute('href')) {
      const to = new URL(node.getAttribute('href'), base);
      const inside = to.origin === location.origin && to.pathname.startsWith('/manual/') && (to.pathname.slice(8) + to.hash);
      node.removeAttribute('target');
      if (inside && PLACE.test(inside)) node.setAttribute('href', `#/manual/${inside}`);
      else if (/^https?:$/.test(to.protocol)) Object.assign(node, { href: to.href, target: '_blank', rel: 'noopener' });
      else node.removeAttribute('href');
    }
  }
  article.querySelectorAll('table.markdownTable, table.doxtable').forEach((table) => {
    const box = h('div', { class: 'scroll' });
    table.replaceWith(box);
    box.append(table);
  });
  fold(article);
  return article;
}

// The lists of the classes and of the files are trees, whose branches close.
function fold(article) {
  for (const arrow of article.querySelectorAll('.directory .arrow')) {
    const row = arrow.closest('tr');
    const toggle = h('button', { type: 'button', class: 'plain', 'aria-expanded': 'true', 'aria-label': 'Show the contents' }, '▾');
    toggle.addEventListener('click', () => {
      const open = toggle.getAttribute('aria-expanded') !== 'true';
      for (const other of row.parentNode.rows) {
        if (other === row || !other.id.startsWith(row.id)) continue;
        other.hidden = !open;
        other.querySelector('[aria-expanded]')?.setAttribute('aria-expanded', 'true');
      }
      toggle.setAttribute('aria-expanded', String(open));
    });
    arrow.replaceChildren(toggle);
  }
}

// The headings of a page, beside it.
function outline(article, { folder, file }) {
  const headings = [...article.querySelectorAll('.doxsection, .groupheader')].map((heading) => [heading.textContent.trim(), (heading.id || heading.querySelector('[id]')?.id || '').slice(ID.length)]).filter(([, id]) => id);
  return headings.length > 1 && h('nav', { class: 'outline', 'aria-label': 'On this page' }, h('strong', null, 'On this page'),
    headings.map(([title, id]) => h('a', { href: address(folder, `${file}#${id}`) }, title)));
}

let clicked = true; // going back keeps the position that the browser restores

function scrollTo(anchor) {
  let id = anchor;
  try { id = decodeURIComponent(anchor); } catch { /* it is not encoded */ }
  const target = id && document.getElementById(ID + id);
  if (target) (target.closest('h1, h2, h3, h4') || target).scrollIntoView();
  else if (clicked) window.scrollTo(0, 0);
  clicked = false;
}

document.addEventListener('click', (event) => {
  const link = event.target.closest?.('a[href^="#/manual"]');
  if (!link) return;
  clicked = true;
  if (link.getAttribute('href') === location.hash) scrollTo(readPage(location.hash.slice(9)).anchor);
});

const PAGE = {
  open(box) {
    let shown = '', at = '';
    return {
      async show(page) {
        const { folder, file, anchor } = page, wanted = `${folder}/${file}`;
        if (at === `${wanted}#${anchor}`) return; // only the theme changed
        at = `${wanted}#${anchor}`;
        if (shown !== wanted) {
          let article, beside;
          try {
            const response = await fetch(`/manual/${wanted}`);
            if (response.ok) {
              article = convert(await response.text(), new URL(`/manual/${wanted}`, location.href));
              beside = outline(article, page);
            } else article = h('article', { class: 'page' }, h('p', { class: 'empty' }, 'This manual has no such page.'));
          } catch {
            article = h('article', { class: 'page' }, h('p', { class: 'notice bad' }, 'No reply from capio-tools. Is it running?'));
          }
          if (!at.startsWith(`${wanted}#`)) return; // another page was asked for in the meantime
          shown = wanted;
          box.replaceChildren(...[article, beside].filter(Boolean));
          window.dressSnippets();
          // the images move what is below them
          if (anchor) await Promise.allSettled([...box.querySelectorAll('img')].map((image) => image.decode()));
          if (at !== `${wanted}#${anchor}`) return;
        }
        scrollTo(anchor);
      },
      close() {},
    };
  },
};
