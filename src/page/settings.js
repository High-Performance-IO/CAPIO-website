// The tool that writes the configuration file of the CAPIO server. The options, their help and their
// limits come from CAPIO, which also checks the values and writes the file.

import { count, h } from './dom.js';
import { button, panel } from './views.js';
import { opener, result } from './workflow.js';

const DRAFT = 'settings draft';

export function begin() {
  let values = {};
  try { values = JSON.parse(sessionStorage.getItem(DRAFT)) || {}; } catch { /* there is no draft */ }
  return { options: null, values, yaml: '', error: '', note: '', asked: '', search: '', changed: false };
}

// The secrets are not kept: they are asked for again if the page is loaded again.
export function keep(C) {
  const secret = new Set((C.options || []).filter((o) => o.secret).map((o) => o.key));
  sessionStorage.setItem(DRAFT, JSON.stringify(Object.fromEntries(Object.entries(C.values).filter(([key]) => !secret.has(key)))));
}

export function change(C, { name, value, validity }) {
  // a number field gives no text when what it holds is not a number: CAPIO then tells so
  if (validity.badInput) C.values[name] = '?';
  // an empty field is one that is not set
  else if (value === '') delete C.values[name];
  else C.values[name] = value;
}

// Of the parts that exclude each other, such as the backends: whether the option is of the chosen one.
function applies(C, key) {
  const part = key.match(/^(.*)\.config\.([^.]+)\./);
  if (!part) return true;
  const selected = `${part[1]}.selected`;
  return key in C.values || (C.values[selected] ?? C.options.find((o) => o.key === selected)?.default) === part[2];
}

// The names that the help puts in quotes, when CAPIO accepts others too.
const suggested = (option) => (option.key.endsWith('.selected') ? [...new Set([...option.help.matchAll(/'([a-z]+)'/g)].map((m) => m[1]))] : []);

function control(C, option) {
  const { key, choices, secret } = option, value = C.values[key] ?? '';
  const shown = option.chosen_by_server ? 'chosen by the server' : option.default === '' ? 'not set' : String(option.default);
  const given = { name: key, value, 'data-input': 'setting', id: `option-${key}`, 'aria-describedby': `help-${key}` };
  const names = typeof option.default === 'boolean' ? ['true', 'false'] : choices.length ? choices : suggested(option);
  if (names.length && (!value || names.includes(value))) {
    return h('select', given, h('option', { value: '', key: '\ndefault' }, `Default: ${shown}`), names.map((name) => h('option', { value: name, key: name }, name)));
  }
  const number = typeof option.default === 'number';
  return h('input', { ...given, type: secret ? 'password' : number ? 'number' : 'text', min: option.min, max: option.max, placeholder: shown, spellcheck: 'false', autocomplete: secret ? 'new-password' : 'off' });
}

function row(C, option) {
  const set = option.key in C.values;
  return h('div', { class: `option ${set ? 'set' : ''}`, key: option.key },
    h('div', null, h('label', { for: `option-${option.key}` }, option.key), set && button('Reset', 'reset-setting', { 'data-key': option.key, 'aria-label': `Reset ${option.key}` }, 'plain')),
    control(C, option),
    h('small', { class: 'quiet', id: `help-${option.key}` }, option.help, option.env && !option.help.includes(option.env) && ` Environment variable: ${option.env}.`));
}

export function settingsTool(S) {
  const C = S.settings;
  if (!C.options) return h('p', { class: C.error ? 'notice bad' : 'empty' }, C.error || 'Loading…');
  const words = C.search.toLowerCase().split(/\s+/).filter(Boolean);
  const shown = C.options.filter((o) => (words.length ? words.every((word) => `${o.key} ${o.help}`.toLowerCase().includes(word)) : applies(C, o.key)) && (!C.changed || o.key in C.values));
  const groups = [...new Set(shown.map((o) => o.group))];
  const known = new Set(C.options.map((o) => o.key)), others = Object.keys(C.values).filter((key) => !known.has(key));
  const secrets = C.options.some((o) => o.secret && C.values[o.key]);
  const set = Object.keys(C.values).length;
  return h('div', { class: 'editor' },
    h('div', { class: 'stack' },
      h('div', { class: 'filters' },
        h('input', { type: 'search', id: 'filter', placeholder: 'Find an option ( / )', 'aria-label': 'Find an option', 'data-input': 'find-setting', value: C.search }),
        h('label', { class: 'check' }, h('input', { type: 'checkbox', 'data-input': 'changed-settings', checked: C.changed }), `Only what is set (${set})`),
        h('div', { class: 'tools' }, opener('settings', '.yaml,.yml'), button('New', 'new-file', { 'data-what': 'settings' }))),
      groups.map((group) => h('section', { class: 'panel', key: group }, h('header', null, h('h2', null, group)), shown.filter((o) => o.group === group).map((o) => row(C, o)))),
      !groups.length && h('p', { class: 'empty', key: '\nnone' }, 'No option to show.'),
      others.length > 0 && panel('Other options of CAPIO-CL', null, others.map((key) => h('div', { class: 'option set', key },
        h('div', null, h('label', { for: `option-${key}` }, key), button('Reset', 'reset-setting', { 'data-key': key }, 'plain')),
        h('input', { type: 'text', name: key, id: `option-${key}`, value: C.values[key], 'data-input': 'setting' }))))),
    h('div', { class: 'aside' }, result(C, 'settings', 'capio.yaml', `✓ Valid, ${count(set, 'setting')}`),
      secrets && h('p', { class: 'notice warn' }, 'This file holds a secret. Keep it readable by you only: chmod 600 capio.yaml'),
      h('p', { class: 'quiet' }, 'What is not set keeps its default. Start each server with: ', h('code', null, 'capio_server capio.yaml'))));
}
