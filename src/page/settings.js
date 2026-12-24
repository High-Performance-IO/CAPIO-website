// The tool that writes the configuration file of the CAPIO server, one component at a time. The
// options, their help and their limits come from CAPIO, which also checks the values and writes the
// file. The page only says in which step each option is, and which ones come first.

import { count, h } from './dom.js';
import { optionLink } from './manual.js';
import { button } from './views.js';
import { opener, result } from './workflow.js';

const DRAFT = 'settings draft';
const BACKEND = 'capio.backend.selected', DISCOVERY = 'capio.discovery.selected', CONTROL = 'capio.control.';

// The steps. An option is in the first one that has the beginning of its key, and those that no step
// has are in `other`. The `first` ones show at once, the rest under More options.
const STEPS = [
  { id: 'backend', title: 'Backend', about: 'Communication between the servers.', of: ['capio.backend.'],
    first: ['.selected', '.control_url', '.auth_key', '.mtcl.protocol', '.mtcl.port'] },
  { id: 'discovery', title: 'Discovery', about: 'Method used by the servers to find each other.', of: ['capio.discovery.'], first: ['.'],
    when: (C) => value(C, BACKEND) !== 'none' || DISCOVERY in C.values },
  { id: 'workflow', title: 'Workflow', about: 'CAPIO-CL file and options of the workflow.', of: ['capiocl.'], first: ['.config_path', '.workflow_name', '.store_all_in_memory'] },
  { id: 'files', title: 'Storage', about: 'Directories and memory used for the files.', of: ['capio.root', 'capio.metadata_dir', 'capio.storage.'], first: ['capio.root', '.file_initial_size'] },
  { id: 'control', title: 'Control service', about: 'Service of the server to which the Monitor connects.', of: [CONTROL], first: ['.enabled', '.tailnet_port', '.token'] },
  { id: 'speed', title: 'Performance', about: 'Cache sizes, timeouts and polling intervals.', of: ['capio.cache.', 'capio.location.', 'capio.polling.'], first: ['capio.cache.'] },
  { id: 'other', title: 'Debugging', about: 'Options for debugging, and any option not listed in the other sections.', of: [], first: ['.'] },
];
const REVIEW = { id: 'review', title: 'Summary', about: 'Options that differ from the defaults, and the resulting file.' };

// What the choices mean, in a few words. One that is not here shows its name only.
const MEANING = {
  none: 'Single server, no communication', mtcl: 'Servers on the same network, over MTCL', mpi: 'MPI. Requires mpiexec',
  mpisync: 'MPI with blocking receives. Requires mpiexec', tailnet: 'Servers on different networks, over a Headscale tailnet',
  mcast: 'UDP multicast', fs: 'Token files in a shared directory', headscale: 'Nodes of the tailnet. Requires the tailnet backend',
};

export function begin() {
  let values = {};
  try { values = JSON.parse(sessionStorage.getItem(DRAFT)) || {}; } catch { /* there is no draft */ }
  return { options: null, values, yaml: '', error: '', note: '', asked: '', search: '', step: 'backend', more: false };
}

// The secrets are not kept: they are asked for again if the page is loaded again.
export function keep(C) {
  const secret = new Set((C.options || []).filter((o) => o.secret).map((o) => o.key));
  sessionStorage.setItem(DRAFT, JSON.stringify(Object.fromEntries(Object.entries(C.values).filter(([key]) => !secret.has(key)))));
}

const option = (C, key) => C.options.find((o) => o.key === key);
// What the server uses, as text: the value that is set, or the default.
const value = (C, key) => C.values[key] ?? String(option(C, key)?.default ?? '');

export function change(C, { name, type, checked, value: given, validity }) {
  const picked = type === 'checkbox' ? String(checked) : given;
  // a number field gives no text when what it holds is not a number: CAPIO then tells so
  if (validity.badInput) C.values[name] = '?';
  // an empty field, or a choice that is the default, is an option that is not set
  else if (picked === '' || (['checkbox', 'radio'].includes(type) && picked === String(option(C, name).default))) delete C.values[name];
  else C.values[name] = picked;
  // the tailnet has its own discovery, which works with nothing else
  if (name === BACKEND) {
    if (picked === 'tailnet') C.values[DISCOVERY] = 'headscale';
    else if (picked === 'none' || C.values[DISCOVERY] === 'headscale') delete C.values[DISCOVERY];
  }
}

// ---- the steps

const stepOf = (key) => STEPS.find((s) => s.of.some((start) => key.startsWith(start))) || STEPS.at(-1);
export const steps = (C) => [...STEPS.filter((s) => !s.when || s.when(C)), REVIEW];
export const current = (C) => steps(C).find((s) => s.id === C.step) || steps(C)[0];

// The step on the side `by` of this one: 1 for the next, -1 for the one before.
export const beside = (C, by) => steps(C)[steps(C).indexOf(current(C)) + by];

// The step of the option that CAPIO refuses, from its message.
export function wrong(C) {
  const key = C.error && Object.keys(C.values).find((k) => C.error.includes(`'${k}'`));
  return key ? stepOf(key).id : '';
}

// Whether the option matters with what is chosen: that of another backend, or of a part that is off,
// does not. One that is set always shows.
function matters(C, { key }) {
  if (key in C.values) return true;
  const part = key.match(/^(.*)\.config\.([^.]+)\./);
  if (part) return value(C, `${part[1]}.selected`) === part[2];
  if (key === `${CONTROL}tailnet_port` && value(C, BACKEND) !== 'tailnet') return false;
  const names = key.split('.');
  for (let n = names.length - 1; n > 0; n--) {
    const above = `${names.slice(0, n).join('.')}.enabled`;
    if (above !== key && option(C, above) && value(C, above) !== 'true') return false;
  }
  return true;
}

// What the server would refuse when it starts, and the check of the file cannot tell.
function warnings(C, id) {
  const has = (key) => Boolean(C.values[key]);
  const tailnet = value(C, BACKEND) === 'tailnet', found = value(C, DISCOVERY) === 'headscale';
  return [
    id === 'backend' && tailnet && !has('capio.backend.config.tailnet.control_url') && 'The tailnet backend requires control_url.',
    id === 'discovery' && tailnet !== found && 'The tailnet backend and the headscale discovery must be selected together.',
    id === 'control' && value(C, `${CONTROL}enabled`) === 'true' && ['mtcl', 'tailnet'].includes(value(C, BACKEND)) && !has(`${CONTROL}token`) && 'A token is required: without it the servers do not start. It is a password between them and the Monitor. Choose any long text, or generate it.',
    id === 'control' && value(C, `${CONTROL}enabled`) === 'true' && !['mtcl', 'tailnet'].includes(value(C, BACKEND)) && 'The Monitor needs the mtcl backend, also for a single server, or the tailnet backend.',
  ].filter(Boolean);
}

// ---- the page

// A short name: the key without what the step already says.
function label({ key }) {
  const text = key.replace(/^capio(cl)?\./, '').replace(/^(backend|discovery|control|storage)\./, '').replace(/^config\.[^.]+\./, '').replace(/[._]/g, ' ')
    .replace(/ ms$/, ' (ms)').replace(/ us$/, ' (µs)').replace(/\b(url|ip|api)\b/g, (word) => word.toUpperCase());
  return text[0].toUpperCase() + text.slice(1);
}

// The names that the help puts in quotes, when CAPIO accepts others too.
const names = (o) => (o.choices.length ? o.choices : [...new Set([...o.help.matchAll(/'([a-z]+)'/g)].map((m) => m[1]))]);

const problem = (C, key) => C.error.includes(`'${key}'`) && h('p', { class: 'notice bad', role: 'alert', id: `error-${key}`, key: 'error' }, C.error);

function cards(S, o) {
  const C = S.settings;
  const chosen = value(C, o.key), all = names(o);
  return h('fieldset', { class: 'cards', key: o.key }, h('legend', { class: 'quiet' }, o.key),
    [...all, ...(all.includes(chosen) ? [] : [chosen])].map((name) => h('label', { class: name === chosen ? 'chosen' : '', key: name },
      h('input', { type: 'radio', name: o.key, value: name, checked: name === chosen, 'data-input': 'setting' }),
      h('span', null, h('b', null, name), h('small', { class: 'quiet' }, MEANING[name] || '')))),
    h('small', null, optionLink(S, o.key)), problem(C, o.key));
}

function field(S, o) {
  const C = S.settings;
  if (o.key.endsWith('.selected')) return cards(S, o);
  const { key, secret } = o, set = C.values[key] ?? '';
  const by = o.chosen_by_server ? 'chosen by the server' : o.default === '' ? '' : String(o.default);
  const given = { name: key, id: `option-${key}`, 'data-input': 'setting', 'aria-describedby': `help-${key}` };
  const help = h('small', { class: 'quiet', id: `help-${key}` }, o.help, o.env && !o.help.includes(o.env) && ` Environment variable: ${o.env}.`, ' ', optionLink(S, o.key));
  const name = [label(o), h('code', { class: 'quiet' }, key)];
  if (typeof o.default === 'boolean' && !o.chosen_by_server) {
    return h('div', { class: 'setting', key }, h('label', { class: 'check' }, h('input', { ...given, type: 'checkbox', checked: value(C, key) === 'true' }), name), help, problem(C, key));
  }
  return h('div', { class: 'setting', key }, h('label', { for: given.id }, name),
    typeof o.default === 'boolean' ? h('select', { ...given, value: set }, [['', by], ['true', 'yes'], ['false', 'no']].map(([id, text]) => h('option', { value: id, key: id }, text)))
      : h('input', { ...given, value: set, type: secret ? 'password' : typeof o.default === 'number' ? 'number' : 'text', min: o.min, max: o.max, placeholder: by, spellcheck: 'false', autocomplete: secret ? 'new-password' : 'off' }),
    key === `${CONTROL}token` && !set && h('div', { class: 'row' }, button('Generate', 'new-token')), help, problem(C, key));
}

// A token that nobody can guess.
export function newToken(C) {
  C.values[`${CONTROL}token`] = [...crypto.getRandomValues(new Uint8Array(32))].map((byte) => byte.toString(16).padStart(2, '0')).join('');
}

// The keys that only CAPIO-CL knows, from a file that was opened.
const unknown = (C, id) => (id === 'workflow' ? Object.keys(C.values).filter((key) => !option(C, key)).map((key) => ({ key, default: '', help: 'CAPIO-CL option not recognised by this version.', choices: [] })) : []);

function questions(S, step) {
  const C = S.settings;
  const here = [...C.options.filter((o) => stepOf(o.key) === step && matters(C, o)), ...unknown(C, step.id)];
  const first = here.filter((o) => step.first.some((part) => o.key.includes(part))), rest = here.filter((o) => !first.includes(o));
  const open = C.more || rest.some((o) => problem(C, o.key)), set = rest.filter((o) => o.key in C.values).length;
  return [
    warnings(C, step.id).map((text) => h('p', { class: 'notice warn', key: text }, text)),
    first.map((o) => field(S, o)),
    rest.length > 0 && button(open ? 'Fewer options' : `More options (${rest.length}${set ? `, ${set} set` : ''})`, 'more-settings', { 'aria-expanded': String(open), key: '\nmore' }, 'plain more'),
    open && rest.map((o) => field(S, o)),
  ];
}

function review(C) {
  const secret = new Set(C.options.filter((o) => o.secret).map((o) => o.key));
  const set = Object.keys(C.values), parts = steps(C).filter((s) => s !== REVIEW);
  const wrongs = parts.flatMap((s) => warnings(C, s.id));
  return [
    wrongs.map((text) => h('p', { class: 'notice warn', key: text }, text)),
    h('dl', { class: 'summary' }, parts.map((s) => {
      const keys = set.filter((key) => stepOf(key) === s);
      return h('div', { key: s.id }, h('dt', null, button(s.title, 'step', { 'data-step': s.id }, 'plain')),
        h('dd', null, keys.length ? keys.map((key) => h('div', { key }, h('code', { class: 'quiet' }, key), ' ', secret.has(key) ? '••••••' : C.values[key])) : h('span', { class: 'quiet' }, 'defaults')));
    })),
    set.length ? result(C, 'settings', 'capio.yaml', `✓ Valid, ${count(set.length, 'setting')}`) : h('p', { class: 'notice' }, 'All options have their default value. No configuration file is required.'),
    [...secret].some((key) => C.values[key]) && h('p', { class: 'notice warn', key: 'secret' }, 'The file contains a secret. Restrict its permissions: chmod 600 capio.yaml'),
    set.length > 0 && h('p', { class: 'quiet', key: 'start' }, 'Usage: ', h('code', null, 'capio_server capio.yaml')),
  ];
}

function search(S) {
  const C = S.settings;
  const words = C.search.toLowerCase().split(/\s+/).filter(Boolean);
  const found = C.options.filter((o) => words.every((word) => `${o.key} ${label(o)} ${o.help}`.toLowerCase().includes(word)));
  return h('section', { class: 'panel', key: '\nsearch' }, h('h1', null, `${count(found.length, 'option')} found`), found.map((o) => field(S, o)));
}

export function settingsTool(S) {
  const C = S.settings;
  if (!C.options) return h('p', { class: C.error ? 'notice bad' : 'empty' }, C.error || 'Loading…');
  const all = steps(C), step = current(C), at = all.indexOf(step), bad = wrong(C);
  return h('div', { class: 'wizard' },
    h('div', { class: 'side' },
      h('ol', { class: 'steps-list', 'aria-label': 'Steps' }, all.map((s, i) => h('li', { key: s.id },
        h('button', { type: 'button', 'data-do': 'step', 'data-step': s.id, 'aria-current': s === step && !C.search ? 'step' : null, class: s.id === bad ? 'wrong' : '' },
          h('i', { 'aria-hidden': 'true' }, s.id === bad ? '!' : i + 1), s.title)))),
      h('input', { type: 'search', id: 'filter', placeholder: 'Search options ( / )', 'aria-label': 'Search options', 'data-input': 'find-setting', value: C.search }),
      h('div', { class: 'row' }, opener('settings', '.yaml,.yml'), button('New', 'new-file', { 'data-what': 'settings' }))),
    C.search.trim() ? search(S) : h('section', { class: 'panel', key: step.id },
      h('p', { class: 'quiet' }, `Step ${at + 1} of ${all.length}`), h('h1', { id: 'step-title', tabindex: -1 }, step.title), h('p', { class: 'about quiet' }, step.about),
      step === REVIEW ? review(C) : questions(S, step),
      h('footer', { key: '\nfooter' },
        at > 0 && button('Back', 'step', { 'data-step': all[at - 1].id }),
        step !== REVIEW && button('Go to summary', 'step', { 'data-step': 'review' }, 'plain'),
        step !== REVIEW && button('Next', 'next-step', { 'aria-label': `Next: ${all[at + 1].title}` }, 'main'))));
}
