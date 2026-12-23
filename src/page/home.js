// The first page: where to go from here.

import { count, h } from './dom.js';
import { manualHref } from './manual.js';

const TOOLS = [
  ['overview', 'monitor', 'Monitor', 'State and control of a running workflow: applications, files, blocked processes and network.'],
  ['capio-cl', 'capio-cl', 'CAPIO-CL', 'Create and edit the CAPIO-CL file of a workflow.'],
  ['configuration', 'configuration', 'CAPIO configuration', 'Create and edit the configuration file of the server, capio.yaml.'],
  ['manual', 'manual', 'Manual', 'Documentation of all the components, for the latest releases and the development versions.'],
];

// The components, with the names of their icon and of their pages in the manual.
const COMPONENTS = [
  ['capio', 'CAPIO', 'Middleware that injects streaming into file-based workflows', 'capio'],
  ['capio-cl', 'CAPIO-CL', 'Coordination language of the workflows', 'CAPIO-CL'],
  ['pycapio', 'PyCAPIO', 'CAPIO for Python applications', 'PyCAPIO'],
  ['calf', 'CALF', 'Logging library', 'CALF'],
  ['capio-tools', 'capio-tools', 'Monitor and configuration editors', 'capio-tools'],
];

const icon = (name) => h('span', { class: 'icon' }, h('img', { src: `/icons/${name}.svg`, alt: '' }));

// What the monitor has now, on its card.
function running(S) {
  if (S.lost) return ['bad', 'capio-tools does not reply'];
  const status = S.data.status;
  if (!status) return ['', 'Connecting…'];
  const workflows = status.workflows.filter(Boolean), up = (S.data.servers || []).filter((s) => s.info).length;
  if (!up) return ['', 'No server connected'];
  const blocked = S.data.blocked?.length || 0;
  return [blocked ? 'warn' : 'good', `${workflows.join(', ') || 'Workflow'}: ${count(up, 'server')} up${blocked ? `, ${blocked} blocked` : ''}`];
}

export function homeTool(S) {
  const [tone, state] = running(S);
  return h('div', { class: 'home' },
    h('section', { class: 'welcome' },
      h('span', { class: 'icon' }, h('img', { src: '/icons/capio-tools.svg', alt: 'capio-tools' })),
      h('div', null, h('h1', null, 'Cross-Application Programmable I/O'), h('p', { class: 'quiet' }, 'Tools and documentation for CAPIO workflows.'))),
    h('nav', { class: 'places', 'aria-label': 'Tools' }, TOOLS.map(([view, name, title, about]) =>
      h('a', { href: `#/${view}`, key: view }, icon(name), h('strong', null, title), h('span', { class: 'quiet' }, about),
        view === 'overview' && h('span', { class: `now ${tone}` }, h('i', { 'aria-hidden': 'true' }, '●'), ' ', state)))),
    h('h2', { id: 'components' }, 'Components'),
    h('ul', { class: 'components', 'aria-labelledby': 'components' }, COMPONENTS.map(([name, title, about, repository]) => {
      const guide = name.replace('-', '');
      const repo = `https://github.com/High-Performance-IO/${repository}`;
      const link = (href, text) => h('a', { href, 'aria-label': `${title}: ${text}`, ...(href.startsWith('#') ? {} : { target: '_blank', rel: 'noopener' }) }, text);
      return h('li', { key: name }, icon(name), h('div', null, h('strong', null, title), h('span', { class: 'quiet' }, about),
        h('span', { class: 'links' }, ...(name === 'capio-tools' ? [link(`${repo}/blob/master/docs/README.md`, 'Documentation')] : [link(manualHref(S, `${guide}/${guide}_user.html`), 'User guide'), link(manualHref(S, `${guide}/${guide}_developer.html`), 'Developer guide')]), link(repo, 'GitHub'))));
    })),
    S.facts && h('p', { class: 'quiet version' }, `capio-tools ${S.facts.version}`));
}
