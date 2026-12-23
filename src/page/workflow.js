// The tool that writes a CAPIO-CL file. The page keeps what the user chose; CAPIO-CL, in the backend,
// checks it and writes the file.

import { count, h } from './dom.js';
import { flow } from './flow.js';
import { manualLink } from './manual.js';
import { button, panel } from './views.js';

const DRAFT = 'workflow draft';
const blank = () => ({ name: 'my_workflow', configuration: '', groups: [], rules: [] });

let lastId = 0;
const newId = () => `${Date.now().toString(36)}-${++lastId}`;

export const newRule = (target = '') => ({
  id: newId(), target, excluded: false, kind: 'file', producers: '', consumers: '',
  commit: 'on_termination', closes: '', deps: '', files: '', mode: 'update', media: 'fs', permanent: false, home: '',
});

const names = (text) => [...new Set(text.split(/[\s,]+/).filter(Boolean))];
const lines = (text) => [...new Set(text.split('\n').map((line) => line.trim()).filter(Boolean))];

function saved() {
  try {
    const draft = JSON.parse(localStorage.getItem(DRAFT));
    if (Array.isArray(draft?.rules) && Array.isArray(draft.groups)) return draft;
  } catch { /* there is none that can be read */ }
  return blank();
}

export const begin = () => ({ draft: saved(), editing: null, yaml: '', error: '', note: '', asked: '' });

export function keep(W) {
  localStorage.setItem(DRAFT, JSON.stringify(W.draft));
}

// ---- between the form and a CAPIO-CL document

export function toDocument({ name, configuration, groups, rules }) {
  const graph = rules.map((r) => {
    const rule = {};
    if (r.excluded) rule.exclude = true;
    if (r.excluded && !names(r.producers + r.consumers).length) return { [r.target.trim()]: rule };
    const streaming = { commit: r.commit === 'on_close' && r.closes !== '' ? `on_close:${r.closes}` : r.commit, mode: r.mode };
    if (r.commit === 'on_file') streaming.file_deps = lines(r.deps);
    if (r.kind === 'dir' && r.files !== '') streaming.n_files = Number(r.files);
    const storage = { media: r.media, permanent: r.permanent };
    if (r.home.trim()) storage.home_node = r.home.trim();
    Object.assign(rule, { type: r.kind, producers: names(r.producers), consumers: names(r.consumers), streaming, storage });
    return { [r.target.trim()]: rule };
  });
  const document = { version: '2.0', name: name.trim() };
  if (configuration.trim()) document.configuration = configuration.trim();
  if (groups.length) document.aliases = Object.fromEntries(groups.map((g) => [g.name.trim(), lines(g.paths)]));
  return { ...document, graph };
}

export function fromDocument({ name, configuration, aliases, graph }) {
  return {
    name, configuration: configuration || '',
    groups: Object.entries(aliases || {}).map(([group, paths]) => ({ id: newId(), name: group, paths: paths.join('\n') })),
    rules: graph.map((item) => {
      const [[target, rule]] = Object.entries(item), { streaming = {}, storage = {} } = rule;
      const [commit, closes = ''] = (streaming.commit || 'on_termination').split(':');
      return {
        ...newRule(target), excluded: Boolean(rule.exclude), kind: rule.type || 'file',
        producers: (rule.producers || []).join(', '), consumers: (rule.consumers || []).join(', '),
        commit, closes, deps: (streaming.file_deps || []).join('\n'), files: String(streaming.n_files ?? ''),
        mode: streaming.mode || (rule.streaming ? 'no_update' : 'update'),
        media: storage.media || 'fs', permanent: Boolean(storage.permanent), home: storage.home_node || '',
      };
    }),
  };
}

// What the form lacks, which a document cannot even say. The rest is for CAPIO-CL to tell.
export function lacks({ groups, rules }) {
  const twice = (all) => all.find((name, i) => all.indexOf(name) !== i);
  const targets = rules.map((r) => r.target.trim()), named = groups.map((g) => g.name.trim());
  if (targets.includes('')) return 'The path of a file is missing.';
  if (named.includes('')) return 'The name of a group is missing.';
  if (twice(targets)) return `${twice(targets)} is defined more than once.`;
  if (twice(named)) return `The group ${twice(named)} is defined more than once.`;
  const bare = rules.find((r) => r.commit === 'on_file' && !r.excluded && !lines(r.deps).length);
  if (bare) return `${bare.target}: the commit rule on_file requires at least one file.`;
  const vague = rules.find((r) => r.commit === 'n_files' && !r.excluded && r.files === '');
  if (vague) return `${vague.target}: the commit rule n_files requires the number of files.`;
  return '';
}

// ---- the dialog of a file or a group. It works on a copy, which `saveEntry` puts in the draft.

const LISTS = { rule: 'rules', group: 'groups' };

export function edit(W, what, id, from) {
  const known = W.draft[LISTS[what]].find((it) => it.id === id);
  const it = known ? { ...known } : what === 'rule' ? { ...newRule(), ...from, id: newId(), target: '' } : { id: newId(), name: '', paths: '' };
  W.editing = { what, it, known: Boolean(known), error: '', busy: false, typed: { producers: '', consumers: '' }, list: '', at: -1 };
}

// The draft with what the dialog has. A group that changes its name changes it where it is used.
export function withEntry({ draft, editing: { what, it, known } }) {
  const list = draft[LISTS[what]], next = { ...draft, [LISTS[what]]: known ? list.map((old) => (old.id === it.id ? it : old)) : [...list, it] };
  const before = what === 'group' && known && list.find((old) => old.id === it.id).name.trim(), after = it.name?.trim();
  if (before && after && before !== after) {
    next.rules = draft.rules.map((r) => ({
      ...r, target: r.target.trim() === before ? after : r.target, deps: lines(r.deps).map((dep) => (dep === before ? after : dep)).join('\n'),
    }));
  }
  return next;
}

export function without({ draft, editing: { what, it } }) {
  return { ...draft, [LISTS[what]]: draft[LISTS[what]].filter((old) => old.id !== it.id) };
}

// How many files name the group.
export const uses = ({ rules }, name) => rules.filter((r) => r.target.trim() === name || (r.commit === 'on_file' && lines(r.deps).includes(name))).length;

// ---- the steps that write or read a file: each one is a badge, beside a field that suggests the
// steps that the workflow has. `typed` is the text that is not a badge yet, `list` the field whose
// suggestions show, and `at` the one that the arrows are on.

export function addSteps({ editing }, field, text) {
  editing.it[field] = names(`${editing.it[field]} ${text}`).join(', ');
  Object.assign(editing, { typed: { ...editing.typed, [field]: '' }, list: '', at: -1 });
}

export function dropStep({ editing }, field, name) {
  editing.it[field] = names(editing.it[field]).filter((step) => step !== name).join(', ');
}

export function dropLast({ editing }, field) {
  editing.it[field] = names(editing.it[field]).slice(0, -1).join(', ');
}

// What is typed becomes badges up to its last separator, and the rest stays in the field.
export function typeSteps(W, field, text) {
  const cut = text.search(/[^\s,]*$/);
  if (cut) addSteps(W, field, text.slice(0, cut));
  W.editing.typed[field] = text.slice(cut);
  Object.assign(W.editing, { list: field, at: -1 });
}

// What was typed and not added is not lost when the dialog is saved.
export function settle(W) {
  if (W.editing.what === 'rule') for (const field of ['producers', 'consumers']) addSteps(W, field, W.editing.typed[field]);
}

export function suggestions({ draft, editing: { it, typed } }, field) {
  const text = typed[field].toLowerCase(), has = names(it[field]);
  const all = [...new Set([...draft.rules, it].flatMap((r) => [...names(r.producers), ...names(r.consumers)]))];
  const starts = (name) => name.toLowerCase().startsWith(text);
  return all.filter((name) => !has.includes(name) && name.toLowerCase().includes(text)).sort((a, b) => starts(b) - starts(a) || a.localeCompare(b));
}

// A field changed: of the dialog if it says so, else of the workflow.
export function change(W, { name, value, type, checked, dataset, validity }) {
  const it = dataset.entry ? W.editing?.it : W.draft;
  if (!it) return;
  it[name] = type === 'checkbox' ? checked : validity.badInput ? '?' : value;
  if (name === 'kind' && value === 'file' && it.commit === 'n_files') it.commit = 'on_termination';
}

// ---- the page

const COMMITS = {
  on_termination: 'on_termination: all producers terminate', on_close: 'on_close: the file is closed', on_file: 'on_file: other files are committed', n_files: 'n_files: the directory has N files',
};
const input = (label, attributes, hint) => h('label', { class: attributes.class }, label, h('input', { type: 'text', spellcheck: 'false', autocomplete: 'off', 'data-input': 'workflow', ...attributes, class: null }), hint && h('small', { class: 'quiet' }, hint));
const area = (label, { value, ...attributes }, hint) => h('label', null, label, h('textarea', { rows: 3, spellcheck: 'false', 'data-input': 'workflow', ...attributes, value }), hint && h('small', { class: 'quiet' }, hint));
const choose = (label, { value, ...attributes }, options) => h('label', null, label, h('select', { 'data-input': 'workflow', ...attributes, value }, options.map(([id, text]) => h('option', { value: id, key: id }, text))));
const tick = (label, attributes) => h('label', { class: 'check' }, h('input', { type: 'checkbox', 'data-input': 'workflow', ...attributes }), label);

function completion(r) {
  if (r.excluded) return 'excluded';
  if (r.commit === 'on_close' && r.closes) return `on_close:${r.closes}`;
  return r.commit === 'n_files' ? `n_files: ${r.files || '?'}` : r.commit;
}

const opens = (what, id) => ({ 'data-do': 'edit', 'data-what': what, 'data-id': id });

function ruleList({ rules }) {
  if (!rules.length) return h('p', { class: 'empty' }, 'No files defined.');
  return h('div', { class: 'scroll' }, h('table', null,
    h('thead', null, h('tr', null, ['Path', 'Producers', 'Consumers', 'Commit rule', 'Mode'].map((title) => h('th', { scope: 'col' }, title)))),
    h('tbody', null, rules.map((r) => h('tr', { key: r.id, ...opens('rule', r.id) },
      h('td', { class: 'wide' }, h('button', { type: 'button', class: 'plain', ...opens('rule', r.id) }, r.target), r.kind === 'dir' && h('span', { class: 'quiet' }, ' directory')),
      h('td', { class: 'wide' }, names(r.producers).join(', ')), h('td', { class: 'wide' }, names(r.consumers).join(', ')), h('td', null, completion(r)), h('td', null, r.excluded ? '' : r.mode))))));
}

function groupList({ groups }) {
  if (!groups.length) return h('p', { class: 'empty' }, 'No groups defined. A group (alias) is a name for a list of paths.');
  return h('div', { class: 'scroll' }, h('table', null,
    h('thead', null, h('tr', null, ['Name', 'Paths'].map((title) => h('th', { scope: 'col' }, title)))),
    h('tbody', null, groups.map((g) => h('tr', { key: g.id, ...opens('group', g.id) },
      h('td', { class: 'wide' }, h('button', { type: 'button', class: 'plain', ...opens('group', g.id) }, g.name)), h('td', { class: 'wide' }, lines(g.paths).join(', ')))))));
}

function stepsField(W, field, label, hint) {
  const { it, typed, list, at } = W.editing, id = `steps-${field}`, has = names(it[field]);
  const found = list === field ? suggestions(W, field) : [];
  return h('div', { class: 'step-field', key: field }, h('label', { for: id }, label),
    h('div', { class: 'step-names' },
      has.map((name) => h('span', { class: 'step', key: name }, name,
        h('button', { type: 'button', 'data-do': 'drop-step', 'data-field': field, 'data-name': name, 'aria-label': `Remove ${name}`, title: `Remove ${name}` }, '×'))),
      h('input', {
        type: 'text', id, key: '\ninput', value: typed[field], 'data-steps': field, spellcheck: 'false', autocomplete: 'off', placeholder: has.length ? '' : 'Application name',
        role: 'combobox', 'aria-autocomplete': 'list', 'aria-expanded': String(found.length > 0), 'aria-controls': `${id}-list`, 'aria-activedescendant': found[at] ? `${id}-${at}` : null,
      }),
      found.length > 0 && h('ul', { role: 'listbox', id: `${id}-list`, key: '\nlist', 'aria-label': 'Applications of the workflow' }, found.map((name, i) =>
        h('li', { role: 'option', id: `${id}-${i}`, key: name, 'aria-selected': String(i === at), 'data-do': 'add-step', 'data-field': field, 'data-name': name }, name)))),
    hint && h('small', { class: 'quiet' }, hint));
}

function ruleForm(S) {
  const W = S.workflow;
  const r = W.editing.it;
  const of = (name) => ({ name, value: r[name], 'data-entry': 'yes' });
  const mark = (name) => ({ name, checked: r[name], 'data-entry': 'yes' });
  return [
    input('Path', { ...of('target'), id: 'entry-name', placeholder: 'results/*.dat' }, 'Path relative to CAPIO_DIR, pattern (* and ?) or group name.'),
    tick('Exclude: not handled by CAPIO', mark('excluded')),
    !r.excluded && [
      h('div', { class: 'pair', key: 'who' }, stepsField(W, 'producers', 'Producers', 'Values of CAPIO_APP_NAME. Press Enter or comma to add.'), stepsField(W, 'consumers', 'Consumers')),
      h('div', { class: 'pair', key: 'when' },
        choose('Type', of('kind'), [['file', 'file'], ['dir', 'directory']]),
        choose('Commit rule', of('commit'), Object.entries(COMMITS).filter(([id]) => id !== 'n_files' || r.kind === 'dir')),
        r.commit === 'on_close' && input('Number of closes', { ...of('closes'), type: 'number', min: 1, placeholder: '1' }),
        r.kind === 'dir' && input(r.commit === 'n_files' ? 'Number of files' : 'Number of files (optional)', { ...of('files'), type: 'number', min: 0 })),
      r.commit === 'on_file' && area('File dependencies', of('deps'), 'Paths or group names, one per line.'),
      h('div', { class: 'pair', key: 'how' },
        choose('Mode', of('mode'), [['update', 'update: read after the commit'], ['no_update', 'no_update: read while written']]),
        choose('Storage', of('media'), [['fs', 'File system'], ['memory', 'Memory']])),
      h('div', { class: 'pair', key: 'more' },
        input('Home node', { ...of('home'), placeholder: 'create' }, 'Node that stores the file. create: the node that creates it.'),
        tick('Permanent: kept after the workflow ends', mark('permanent'))),
      h('p', { class: 'quiet', key: 'manual' }, 'Manual: ', manualLink(S, 'capiocl/capiocl_semantics.html#commit-rule', 'commit rules'), ', ', manualLink(S, 'capiocl/capiocl_semantics.html#firing-rule', 'modes'), ', ', manualLink(S, 'capiocl/capiocl_syntax_v2.html#storage', 'storage'), '.'),
    ],
  ];
}

const groupForm = (g) => [
  input('Name', { name: 'name', value: g.name, id: 'entry-name', 'data-entry': 'yes', placeholder: 'inputs' }),
  area('Paths', { name: 'paths', value: g.paths, rows: 6, 'data-entry': 'yes' }, 'One per line.'),
];

// The content of the dialog that adds or changes a file or a group, below its title.
export const entryTitle = ({ what, known }) => `${known ? 'Edit' : 'Add'} ${what === 'rule' ? 'file' : 'group'}`;
export function entryForm(S) {
  const W = S.workflow;
  const { what, it, known, error, busy } = W.editing;
  return h('form', { 'data-submit': 'entry', class: 'form', novalidate: true },
    what === 'rule' ? ruleForm(S) : groupForm(it),
    error && h('p', { class: 'notice bad pre', role: 'alert', key: 'error' }, error),
    h('footer', { key: 'footer' },
      known && h('div', { class: 'left' }, button('Delete', 'delete-entry', {}, 'danger'), what === 'rule' && button('Duplicate', 'copy-entry')),
      button('Cancel', 'close-dialog'), h('button', { class: 'main', disabled: busy }, known ? 'Save' : 'Add')));
}

// The file to save, beside the form. `S.tools[what]` has { yaml, error, note }.
export function result(it, what, file, more) {
  return panel(file, [button('Copy', 'copy-file', { 'data-what': what, disabled: !it.yaml }), button('Download', 'download', { 'data-what': what, disabled: !it.yaml }, 'main')],
    it.note && h('p', { class: 'notice', key: 'note' }, it.note),
    it.error ? h('p', { class: 'notice warn pre', role: 'status', key: 'state' }, it.error) : it.yaml && h('p', { class: 'state good', role: 'status', key: 'state' }, more),
    h('pre', { class: `yaml ${it.error ? 'old' : ''}`, tabindex: 0, 'aria-label': file, key: 'yaml' }, it.yaml || ''));
}

export const opener = (what, accept) => h('label', { class: 'button' }, 'Open…', h('input', { type: 'file', accept, 'data-input': 'open-file', 'data-what': what, class: 'hidden' }));

export function workflowTool(S) {
  const W = S.workflow, { draft } = W;
  const drawn = draft.rules.filter((r) => !r.excluded).map((r) => ({ id: r.id, target: r.target.trim(), kind: r.kind, producers: names(r.producers), consumers: names(r.consumers), stream: r.mode === 'no_update' }));
  const title = (text, list) => (list.length ? `${text} (${list.length})` : text);
  return h('div', { class: 'editor' },
    h('div', { class: 'stack' },
      panel('Workflow', [opener('workflow', '.yaml,.yml,.json'), button('New', 'new-file', { 'data-what': 'workflow' })],
        h('div', { class: 'form pair' },
          input('Name', { name: 'name', value: draft.name }, 'Must match CAPIO_WORKFLOW_NAME.'),
          input('CAPIO-CL configuration (TOML, optional)', { name: 'configuration', value: draft.configuration, placeholder: 'runtime.toml' }))),
      drawn.length > 0 && h('section', { class: 'panel', key: 'flow' }, h('header', null, h('h2', null, 'Data flow')), flow({ rules: drawn }),
        h('p', { class: 'legend' }, h('span', null, h('i', { class: 'stroke' }), 'update'), h('span', null, h('i', { class: 'stroke stream' }), 'no_update'))),
      panel(title('Files', draft.rules), button('Add file', 'edit', { 'data-what': 'rule' }), ruleList(draft)),
      panel(title('Groups', draft.groups), button('Add group', 'edit', { 'data-what': 'group' }), groupList(draft))),
    h('div', { class: 'aside' }, result(W, 'workflow', 'workflow.yaml', `✓ Valid CAPIO-CL 2.0, ${count(draft.rules.length, 'file')}`)));
}
