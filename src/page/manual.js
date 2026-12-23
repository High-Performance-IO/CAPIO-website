// The manual of CAPIO: a view that shows it, and the links to it from the tools. A program built
// without the manual links to the website.

import { h } from './dom.js';

const WEBSITE = 'https://capio.hpc4ai.it/docs/';
let options = {}; // the place of each option of the server in the manual

const base = (S) => (S.facts?.manual ? '/manual/' : WEBSITE);

// Read where the options are: in the manual of the release, or else in that of the development version.
export async function readPlaces() {
  const read = async (folder) => {
    const response = await fetch(`/manual/${folder}options.json`);
    const places = response.ok ? await response.json() : {};
    return Object.fromEntries(Object.entries(places).map(([key, place]) => [key, folder + place]));
  };
  const [release, master] = await Promise.all([read(''), read('master/')]);
  options = { ...master, ...release };
}

// A link opens another tab: what is in a form stays there.
export const manualLink = (S, place, title) => h('a', { href: base(S) + place, target: '_blank', rel: 'noopener', key: `manual-${place}` }, title);
// Where a page of the manual shows inside this page, or on the website.
export const manualHref = (S, page) => (S.facts?.manual === false ? WEBSITE + page : `#/manual/${page}`);
export const optionLink = (S, key) => options[key] && manualLink(S, options[key], 'Manual');

export function manualTool(S) {
  if (!S.facts) return h('p', { class: 'empty' }, 'Loading…');
  if (!S.facts.manual) return h('section', { class: 'panel' }, h('p', null, 'This build does not contain the manual: the build printed a warning with the reason. It is also at ', manualLink(S, '', WEBSITE), '.'));
  return h('iframe', { src: `/manual/${S.page || 'index.html'}`, title: 'CAPIO manual', id: 'manual' });
}

// The pages of the manual follow the theme that was chosen here.
export function dressManual(theme) {
  const page = document.getElementById('manual')?.contentDocument?.documentElement;
  page?.classList.toggle('dark-mode', theme === 'dark');
  page?.classList.toggle('light-mode', theme === 'light');
}
