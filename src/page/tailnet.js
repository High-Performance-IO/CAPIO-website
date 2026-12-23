// The tailnet: the machines and the join keys of Headscale, and the changes to them.

import { clock, count, duration, h } from './dom.js';
import { STATES, badge, button, col, detail, field, filters, kept, list, live, nodeLink, now, panel, table } from './views.js';

const LASTS = [[1, '1 hour'], [24, '1 day'], [168, '7 days'], [720, '30 days'], [2160, '90 days']];

const same = (a, b) => a.toLowerCase() === b.toLowerCase();
const server = (S, m) => list(S, 'servers').find((s) => [s.node, s.machine?.host || s.node].some((name) => same(name, m.name) || same(name, m.hostname)));
const runs = (s) => Boolean(s) && !['offline', 'no_server'].includes(s.state);
const time = (text) => (!text || text.startsWith('0001-') ? null : Date.parse(text));
const exits = ['0.0.0.0/0', '::/0'];
const machines = (S) => S.tailnet.data?.machines || [];
const pending = (m) => m.routes.filter((r) => !m.approved.includes(r));
const isCapio = (S, m) => runs(server(S, m)) || Boolean(S.facts.tailnet.tag && m.tags.includes(S.facts.tailnet.tag));

function expiry(S, text) {
  const at = time(text);
  if (at === null) return 'never';
  const left = (at - now(S)) / 1000;
  return left <= 0 ? h('span', { class: 'state bad' }, 'expired') : h('span', { title: clock(at) }, `in ${duration(left)}`);
}

const online = (S, m) => (m.online ? badge(['●', 'online', 'good']) : badge(['○', 'offline', 'off'], time(m.last_seen) && duration((now(S) - time(m.last_seen)) / 1000)));
const owner = (m) => (m.tags.length ? m.tags.join(', ') : m.user || '–');
const state = (S, m) => (runs(server(S, m)) ? badge(STATES[server(S, m).state]) : '–');

function keyState(S, k) {
  if (time(k.expiry) !== null && time(k.expiry) <= now(S)) return ['○', 'expired', 'off'];
  return k.used && !k.reusable ? ['○', 'used', 'off'] : ['●', 'valid', 'good'];
}

const act = (text, what, data, kind) => button(text, 'tailnet', { 'data-what': what, ...data }, kind);

export function tailnetView(S) {
  const T = S.tailnet, facts = S.facts.tailnet;
  if (!facts) return panel('Tailnet', null, h('p', { class: 'empty' }, 'Start capio-monitor with --headscale to see the tailnet.'));
  if (!T.data) return panel('Tailnet', null, T.error ? h('p', { class: 'notice bad' }, T.error) : h('p', { class: 'empty' }, 'Loading…'));
  const rows = kept(S, machines(S), (m) => [m.name, m.hostname, m.user || '', ...m.tags, ...m.addresses, m.online ? 'online' : 'offline'])
    .filter((m) => (!T.capio || isCapio(S, m)) && (!S.server || server(S, m)?.node === S.server));
  const routes = machines(S).filter((m) => pending(m).length).length;
  return [
    T.error && h('p', { class: 'notice bad' }, `Out of date: ${T.error}`),
    !facts.manages && h('p', { class: 'notice' }, S.facts.manages ? 'Read-only. Start with --headscale-manage to make changes.' : 'Read-only: the dashboard listens on the network.'),
    filters(S, h('label', { class: 'check' }, h('input', { type: 'checkbox', 'data-do': 'capio-only', checked: T.capio }), 'CAPIO only')),
    panel(`Machines (${rows.length})`, routes > 0 && h('span', { class: 'state warn' }, `${count(routes, 'machine')} with unapproved routes`), table(S, 'machines', [
      col('name', 'Machine', (m) => h('button', { type: 'button', class: 'plain', ...detail('machine', m.id) }, h('bdi', null, m.name)), (m) => m.name, { wide: true }),
      col('state', 'State', (m) => online(S, m), (m) => (m.online ? 0 : 1)),
      col('capio', 'CAPIO', (m) => state(S, m), (m) => (runs(server(S, m)) ? 0 : 1)),
      col('owner', 'User or tags', owner, owner),
      col('address', 'Address', (m) => m.addresses[0] || '–', (m) => m.addresses[0] || '', { optional: true }),
      col('routes', 'Routes', (m) => (m.routes.length ? h('span', { class: pending(m).length ? 'state warn' : '' }, `${m.routes.length - pending(m).length} of ${m.routes.length}`) : '–'), (m) => m.routes.length, { number: true, optional: true }),
      col('expiry', 'Login expiry', (m) => expiry(S, m.expiry), (m) => time(m.expiry) ?? Infinity),
    ], rows, { key: (m) => m.id, open: (m) => ['machine', m.id], empty: machines(S).length ? 'No match.' : 'No machines.', tone: (m) => (m.online ? '' : 'faded') })),
    panel(`Join keys (${T.data.keys.length})`, facts.manages && act('New key', 'create_key', {}, 'main'), table(S, 'keys', [
      col('key', 'Key', (k) => h('code', null, k.key), (k) => k.key),
      col('state', 'State', (k) => badge(keyState(S, k)), (k) => keyState(S, k)[1]),
      col('owner', 'User or tags', owner, owner),
      col('kind', 'Type', (k) => [k.reusable ? 'reusable' : 'single use', k.ephemeral && ', ephemeral'], (k) => `${k.reusable}${k.ephemeral}`),
      col('expiry', 'Expiry', (k) => expiry(S, k.expiry), (k) => time(k.expiry) ?? Infinity),
      col('created', 'Created', (k) => (time(k.created) ? clock(time(k.created)) : '–'), (k) => time(k.created) || 0, { optional: true }),
      facts.manages && col('actions', '', (k) => h('span', { class: 'actions' }, keyState(S, k)[1] === 'valid' && act('Expire', 'expire_key', { 'data-id': k.id }), act('Delete', 'delete_key', { 'data-id': k.id }, 'danger'))),
    ].filter(Boolean), T.data.keys, { key: (k) => k.id, empty: 'No join keys.' })),
  ];
}

export function machineDetail(S, id) {
  const m = machines(S).find((row) => row.id === id);
  if (!m) return S.tailnet.data || S.tailnet.error ? null : ['Machine', h('p', null, 'Loading…')];
  const s = server(S, m), manages = S.facts.tailnet.manages, on = { 'data-id': id };
  return [m.name, [
    h('p', null, online(S, m)),
    manages && h('p', { class: 'row' }, act('Rename', 'rename', on), act('Edit tags', 'tags', on), time(m.expiry) !== null && act('Disable expiry', 'keep_login', on), act('Expire login', 'expire', on, 'danger'), act('Delete', 'delete', on, 'danger')),
    h('dl', null, m.hostname !== m.name && field('Hostname', m.hostname), field('Addresses', m.addresses.join(' ')), m.user && field('User', m.user), m.tags.length > 0 && field('Tags', m.tags.join(' ')),
      field('Login expiry', expiry(S, m.expiry)), time(m.created) && field('Joined', clock(time(m.created))), !m.online && time(m.last_seen) && field('Last seen', clock(time(m.last_seen))),
      runs(s) && field('CAPIO', nodeLink(s.node), ' ', badge(STATES[s.state]))),
    m.routes.length > 0 && [h('h3', null, 'Routes'), h('ul', { class: 'lines' }, m.routes.map((r) => {
      const approved = m.approved.includes(r);
      return h('li', { key: r }, h('code', null, r), badge(approved ? ['●', 'approved', 'good'] : ['◌', 'not approved', 'warn']), exits.includes(r) && h('span', { class: 'quiet' }, 'exit node'),
        manages && act(approved ? 'Withdraw' : 'Approve', 'routes', { ...on, 'data-route': r }));
    }))],
  ]];
}

// ---- the changes

const split = (text) => [...new Set(String(text).split(/[\s,]+/).filter(Boolean).map((t) => (t.startsWith('tag:') ? t : `tag:${t}`)))];
const text = (name, label, value, hint) => h('label', null, label, h('input', { name, value, placeholder: hint, autocomplete: 'off', spellcheck: 'false' }));
const check = (name, label) => h('label', { class: 'check' }, h('input', { type: 'checkbox', name }), label);

// What a change breaks for the CAPIO server of the machine.
function losses(S, m) {
  const s = server(S, m);
  if (!runs(s)) return [];
  const apps = list(S, 'apps').filter((a) => a.node === s.node);
  return [`CAPIO server ${s.node}, ${live(S).length > 1 ? 'which the other servers lose' : 'the only one up'}`, ...apps.slice(0, 10).map((a) => `App ${a.app} (${a.tid})`), apps.length > 10 && `and ${apps.length - 10} more apps`].filter(Boolean);
}

// What to ask before a change, and the change to send for what the user gives; null if what it is
// about is gone.
export function changeOf(S, what, id, route) {
  if (what === 'create_key') {
    return {
      title: 'New join key', action: 'Create',
      text: 'Machines that join with tags belong to no user, and the access policy must define the tags. An ephemeral machine is removed when it goes offline.',
      fields: [
        h('label', null, 'User', h('select', { name: 'user' }, h('option', { value: '' }, 'none, tags only'), S.tailnet.data.users.map((u) => h('option', { value: u.id }, u.name)))),
        text('tags', 'Tags', S.facts.tailnet.tag, 'tag:capio'),
        h('label', null, 'Expiry', h('select', { name: 'hours', value: '24' }, LASTS.map(([hours, name]) => h('option', { value: hours }, name)))),
        check('reusable', 'Reusable'), check('ephemeral', 'Ephemeral')],
      change: (given) => ({ change: what, user: given.get('user') ? Number(given.get('user')) : null, tags: split(given.get('tags')), reusable: given.has('reusable'), ephemeral: given.has('ephemeral'), hours: Number(given.get('hours')) }),
    };
  }
  const plain = { change: () => ({ change: what, id: Number(id) }) };
  if (what === 'expire_key' || what === 'delete_key') {
    const k = S.tailnet.data?.keys.find((row) => row.id === id);
    const word = what === 'expire_key' ? 'Expire' : 'Delete';
    return k ? { ...plain, title: `${word} join key?`, items: [k.key], text: 'No machine can join with it any more. The machines that joined stay.', action: word, danger: true } : null;
  }
  const m = machines(S).find((row) => row.id === id);
  if (!m) return null;
  const about = { ...plain, name: m.name };
  const tag = S.facts.tailnet.tag;
  switch (what) {
    case 'rename': return { ...about, title: `Rename ${m.name}`, action: 'Rename', fields: text('name', 'Name', m.name), items: runs(server(S, m)) ? [`It runs the CAPIO server ${server(S, m).node}`] : [],
      text: 'Its DNS name in the tailnet changes too. What uses the old name stops finding it.', change: (given) => ({ change: what, id: Number(id), name: String(given.get('name')).trim() }) };
    case 'tags': return { ...about, title: `Tags of ${m.name}`, action: 'Save', fields: text('tags', 'Tags', m.tags.join(' '), 'tag:capio'),
      text: [!m.tags.length && `It then belongs to its tags and no longer to ${m.user || 'its user'}. This cannot be undone. `, 'Only the tags that the access policy defines are accepted, and its rules may depend on them.', tag && ` CAPIO servers find each other by ${tag}.`],
      change: (given) => ({ change: what, id: Number(id), tags: split(given.get('tags')) }) };
    case 'keep_login': return { ...about, title: `Disable the login expiry of ${m.name}?`, action: 'Disable expiry', text: 'The machine stays in the tailnet until it is expired or deleted.' };
    case 'expire': return { ...about, title: `Expire the login of ${m.name}?`, action: 'Expire login', danger: true, items: losses(S, m), text: 'It leaves the tailnet until it logs in again.' };
    case 'delete': return { ...about, title: `Delete ${m.name}?`, action: 'Delete', danger: true, items: losses(S, m), text: 'It leaves the tailnet for good, and must join again as a new machine.' };
    case 'routes': {
      const approved = m.approved.includes(route);
      // the two routes of an exit node go together
      const these = exits.includes(route) ? exits.filter((r) => m.routes.includes(r)) : [route];
      const routes = [...m.approved.filter((r) => !these.includes(r)), ...(approved ? [] : these)];
      return { ...about, title: `${approved ? 'Withdraw' : 'Approve'} ${count(these.length, 'route')} of ${m.name}?`, items: these, action: approved ? 'Withdraw' : 'Approve', danger: approved,
        text: approved ? 'The tailnet no longer reaches these addresses through the machine.' : 'The tailnet reaches these addresses through the machine.', change: () => ({ change: what, id: Number(id), routes }) };
    }
    default: return null;
  }
}
