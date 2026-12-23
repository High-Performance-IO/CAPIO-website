// The tool that writes a CAPIO-CL file. The page keeps what the user chose; CAPIO-CL, in the backend,
// checks it and writes the file.

import { count, h } from './dom.js';
import { flow } from './flow.js';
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

export const begin = () => ({ draft: saved(), chosen: '', yaml: '', error: '', note: '', asked: '' });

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
  if (targets.includes('')) return 'A file has no path yet.';
  if (named.includes('')) return 'A group has no name yet.';
  if (twice(targets)) return `${twice(targets)} is there twice.`;
  if (twice(named)) return `The group ${twice(named)} is there twice.`;
  const bare = rules.find((r) => r.commit === 'on_file' && !r.excluded && !lines(r.deps).length);
  if (bare) return `${bare.target}: say which files it waits for.`;
  const vague = rules.find((r) => r.commit === 'n_files' && !r.excluded && r.files === '');
  if (vague) return `${vague.target}: say how many files it gets.`;
  return '';
}

// A field of the form changed. `rule` and `group` say which one it is of.
export function change(W, { name, value, type, checked, dataset, validity }) {
  const { draft } = W;
  const it = dataset.rule ? draft.rules.find((r) => r.id === dataset.rule) : dataset.group ? draft.groups.find((g) => g.id === dataset.group) : draft;
  if (!it) return;
  it[name] = type === 'checkbox' ? checked : validity.badInput ? '?' : value;
  if (name === 'kind' && value === 'file' && it.commit === 'n_files') it.commit = 'on_termination';
}

// ---- the page

const COMMITS = {
  on_termination: 'every writer ends', on_close: 'it is closed', on_file: 'other files are complete', n_files: 'it has a number of files',
};
const input = (label, attributes, hint) => h('label', { class: attributes.class }, label, h('input', { type: 'text', spellcheck: 'false', autocomplete: 'off', 'data-input': 'workflow', ...attributes, class: null }), hint && h('small', { class: 'quiet' }, hint));
const area = (label, { value, ...attributes }, hint) => h('label', null, label, h('textarea', { rows: 3, spellcheck: 'false', 'data-input': 'workflow', ...attributes, value }), hint && h('small', { class: 'quiet' }, hint));
const choose = (label, { value, ...attributes }, options) => h('label', null, label, h('select', { 'data-input': 'workflow', ...attributes, value }, options.map(([id, text]) => h('option', { value: id, key: id }, text))));
const tick = (label, attributes) => h('label', { class: 'check' }, h('input', { type: 'checkbox', 'data-input': 'workflow', ...attributes }), label);

function completion(r) {
  if (r.excluded) return 'not handled by CAPIO';
  const how = { on_close: r.closes ? `closed ${r.closes} times` : 'closed', on_file: 'after other files', n_files: `${r.files || '?'} files`, on_termination: 'writers end' }[r.commit];
  return `${how}${r.mode === 'no_update' ? ', streamed' : ''}`;
}

function ruleList({ draft, chosen }) {
  if (!draft.rules.length) return h('p', { class: 'empty' }, 'Add each file or directory that the steps exchange.');
  return h('div', { class: 'scroll' }, h('table', null,
    h('thead', null, h('tr', null, ['File', 'Written by', 'Read by', 'Complete when', ''].map((title) => h('th', { scope: 'col' }, title)))),
    h('tbody', null, draft.rules.map((r) => h('tr', { key: r.id, 'data-do': 'rule', 'data-rule': r.id, class: r.id === chosen ? 'chosen' : '' },
      h('td', { class: 'wide' }, h('button', { type: 'button', class: 'plain', 'data-do': 'rule', 'data-rule': r.id }, r.target || 'no path yet'), r.kind === 'dir' && h('span', { class: 'quiet' }, ' directory')),
      h('td', { class: 'wide' }, names(r.producers).join(', ')), h('td', { class: 'wide' }, names(r.consumers).join(', ')), h('td', null, completion(r)),
      h('td', { class: 'number' }, button('Remove', 'remove-rule', { 'data-rule': r.id, 'aria-label': `Remove ${r.target}` })))))));
}

function ruleForm(r) {
  const of = (name) => ({ name, value: r[name], 'data-rule': r.id });
  const mark = (name) => ({ name, checked: r[name], 'data-rule': r.id });
  return h('div', { class: 'form', key: `rule-${r.id}` },
    input('Path', { ...of('target'), id: 'rule-target', placeholder: 'results/*.dat' }, 'A path, a pattern with * or ?, or the name of a group. It is relative to CAPIO_DIR.'),
    h('div', { class: 'row' }, tick('Leave it to the file system: CAPIO does not handle it', mark('excluded'))),
    !r.excluded && [
      h('div', { class: 'pair', key: 'who' }, input('Written by', { ...of('producers'), placeholder: 'step1, step2' }, 'The CAPIO_APP_NAME of the steps.'), input('Read by', { ...of('consumers'), placeholder: 'step3' })),
      h('div', { class: 'pair', key: 'when' },
        choose('It is a', of('kind'), [['file', 'file'], ['dir', 'directory']]),
        choose('Complete when', of('commit'), Object.entries(COMMITS).filter(([id]) => id !== 'n_files' || r.kind === 'dir')),
        r.commit === 'on_close' && input('Times it is closed', { ...of('closes'), type: 'number', min: 1, placeholder: '1' }),
        r.kind === 'dir' && input(r.commit === 'n_files' ? 'Number of files' : 'Number of files, if known', { ...of('files'), type: 'number', min: 0 })),
      r.commit === 'on_file' && area('The files it waits for', of('deps'), 'One for each line: paths or groups.'),
      h('div', { class: 'pair', key: 'how' },
        choose('Readers get its data', of('mode'), [['update', 'once it is complete'], ['no_update', 'while it is written']]),
        choose('Kept in', of('media'), [['fs', 'the file system'], ['memory', 'memory']])),
      h('details', { key: 'more', open: Boolean(r.home || r.permanent) }, h('summary', null, 'More'),
        h('div', { class: 'row' }, tick('Keep it when the workflow ends', mark('permanent'))),
        input('Home node', { ...of('home'), placeholder: 'create' }, 'The node that keeps the file. With create, the one where it is created.')),
    ]);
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
  const W = S.workflow, { draft } = W, chosen = draft.rules.find((r) => r.id === W.chosen);
  const drawn = draft.rules.filter((r) => !r.excluded && r.target.trim()).map((r) => ({ id: r.id, target: r.target.trim(), kind: r.kind, producers: names(r.producers), consumers: names(r.consumers), stream: r.mode === 'no_update' }));
  return h('div', { class: 'editor' },
    h('div', { class: 'stack' },
      panel('Workflow', [opener('workflow', '.yaml,.yml,.json'), button('New', 'new-file', { 'data-what': 'workflow' })],
        h('div', { class: 'form pair' },
          input('Name', { name: 'name', value: draft.name }, 'The same as CAPIO_WORKFLOW_NAME.'),
          input('TOML file of CAPIO-CL, if any', { name: 'configuration', value: draft.configuration, placeholder: 'runtime.toml' }))),
      drawn.length > 0 && h('section', { class: 'panel', key: 'flow' }, h('header', null, h('h2', null, 'Data flow')), flow({ rules: drawn, chosen: W.chosen }),
        h('p', { class: 'legend' }, h('span', null, h('i', { class: 'stroke' }), 'read once complete'), h('span', null, h('i', { class: 'stroke stream' }), 'read while written'))),
      panel(`Files${draft.rules.length ? ` (${draft.rules.length})` : ''}`, button('Add file', 'add-rule', {}, 'main'), ruleList(W)),
      chosen && h('section', { class: 'panel', key: 'rule' }, h('header', null, h('h2', null, chosen.target || 'New file'), h('div', { class: 'tools' }, button('Duplicate', 'copy-rule', { 'data-rule': chosen.id }), button('Close', 'rule', { 'data-rule': '' }))), ruleForm(chosen)),
      panel('Groups', button('Add group', 'add-group'),
        draft.groups.length ? draft.groups.map((g) => h('div', { class: 'form pair', key: g.id },
          input('Name', { name: 'name', value: g.name, 'data-group': g.id }), area('Its files', { name: 'paths', value: g.paths, 'data-group': g.id }, 'One for each line.'),
          h('div', null, button('Remove', 'remove-group', { 'data-group': g.id }))))
          : h('p', { class: 'empty' }, 'A group gives one name to several files, to use it as a path.'))),
    h('div', { class: 'aside' }, result(W, 'workflow', 'workflow.yaml', `✓ Valid CAPIO-CL 2.0, ${count(draft.rules.length, 'file')}`)));
}
