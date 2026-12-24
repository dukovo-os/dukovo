// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What the table of the list is made of: the row of a container or of a
// service, the line that heads a group or a Compose project, and the cells
// that the follow fills with what a container uses.

import { h } from '../../dom.js';
import { counted } from '../../lib/size-words.js';
import {
  actionId, binaryWords, imageWords, openAddress, percentWords, portWords, statsFor, terminalAddress,
} from './model.js';

export const COLUMNS = Object.freeze(['Container', 'Now', 'Image', 'Ports', 'CPU', 'Memory', 'Since']);

/** The words that stand for a published port that no other machine can reach. */
export const LOCAL_WORDS = 'Allowed only on this machine';

/**
 * A published port and, for one that is up, whether it opens from here:
 * `firewall` is `firewall list --json`'s answer, or null when it could not be
 * read, and then nothing is claimed either way.
 */
function portLine(port, facts) {
  const opens = portOpens(port, facts);
  return h('span', { class: 'ct-portline' }, h('span', { class: 'ct-port' }, portWords(port)), opens && [' ', opens]);
}

/** Whether a published port opens from here, as a link or as words, or null when nothing is claimed; `facts` as for `portLine`. */
export function portOpens(port, { up, firewall, host }) {
  if (!up || port.protocol !== 'tcp' || firewall === null) return null;
  const address = openAddress(port, firewall, host);
  return address === null
    ? h('span', { class: 'muted small' }, LOCAL_WORDS)
    : h('a', {
      href: address, target: '_blank', rel: 'noopener noreferrer', 'aria-label': `Open port ${port.host} in a new tab`, 'data-focus': `open:${portWords(port)}`,
    }, 'Open');
}

function portsCell(row, facts) {
  if (row.ports.length === 0) return row.hostNetwork ? h('span', { class: 'muted' }, 'The machine\'s network') : null;
  return row.ports.map((port) => portLine(port, { up: row.up, ...facts }));
}

/** A cell the follow fills: empty, and left out on a narrow screen, until it has a number. */
const usageCell = (label, value) => h('td', { 'data-label': label, class: 'num' }, value);

/** The table row of `row` (list-model.js's). `facts` are `{view, firewall, host}`. */
export function containerLine(row, { view, ...facts }) {
  const terminal = row.devbox && view.session.terminal && row.owner?.key === 'mine' && row.up;
  return h('tr', { 'data-key': row.key },
    h('th', { scope: 'row', class: 'svc-name' },
      h('a', { href: row.href, 'data-focus': row.key }, row.name),
      row.devbox && h('span', { class: 'pill info ct-chip' }, 'Devbox'),
      row.group === 'services' && h('span', { class: 'pill ct-chip' }, 'Service'),
      terminal && h('a', {
        class: 'btn small ct-rowbtn', href: terminalAddress(row.owner, row.container), 'aria-label': `Open in Terminal: ${row.name}`, 'data-focus': `terminal:${row.key}`,
      }, 'Open in Terminal')),
    h('td', { 'data-label': 'Now' },
      h('span', { class: `st ${row.state.kind}` }, row.state.word),
      row.health && [' ', h('span', { class: `ct-health ${row.health.kind}` }, row.health.word)],
      row.off && [' ', h('span', { class: 'pill' }, 'Off at boot')]),
    h('td', { 'data-label': 'Image' }, h('code', { class: 'ct-img', title: row.image }, imageWords(row.image))),
    h('td', { 'data-label': 'Ports' }, portsCell(row, facts)),
    usageCell('CPU'),
    usageCell('Memory', row.memory === null ? null : binaryWords(row.memory)),
    h('td', { 'data-label': 'Since' }, row.since !== null && h('time', {
      datetime: new Date(row.since * 1000).toISOString(), title: view.time.full(row.since),
    }, view.time.when(row.since))));
}

/**
 * Writes what each container uses into its row of `table`. `usage` holds the
 * last `stats` rows of each owner; a limit is said only when it is below the
 * highest there is, which for a container with no limit is the machine's
 * memory.
 */
export function paintUsage(table, rows, usage) {
  const all = Object.values(usage).flat();
  const most = Math.max(0, ...all.map((stat) => stat.memory_limit ?? 0));
  const lines = new Map([...table.querySelectorAll('tr[data-key]')].map((line) => [line.getAttribute('data-key'), line]));
  for (const row of rows) {
    const line = lines.get(row.key);
    if (!line || row.owner === null) continue;
    const stat = row.up ? statsFor(usage[row.owner.key], row.id) : null;
    const [cpu, memory] = line.querySelectorAll('td.num');
    cpu.textContent = stat ? percentWords(stat.cpu_percent) : '';
    const limit = stat && stat.memory_limit > 0 && stat.memory_limit < most ? ` of ${binaryWords(stat.memory_limit)}` : '';
    memory.textContent = stat ? `${binaryWords(stat.memory_bytes)}${limit}` : '';
  }
}

/** The line that heads a group: "Yours · 2 containers". */
export function groupHead(words, note) {
  return h('tr', { class: 'ct-group' },
    h('th', { colspan: String(COLUMNS.length), scope: 'rowgroup' }, words, h('span', { class: 'muted' }, ` · ${note}`)));
}

export const containersNote = (count) => counted(count, 'container');
export const servicesNote = (count) => counted(count, 'container service');

/** A line across the table that holds `content`. */
export const wideLine = (content, className = 'ct-wide-line') => h('tr', { class: className },
  h('td', { colspan: String(COLUMNS.length) }, content));

// What each button of a project does: the verb and the words of the runner.
const PROJECT_VERBS = Object.freeze([
  ['project-start', 'Start all', 'Starting', 'start'],
  ['project-stop', 'Stop all', 'Stopping', 'stop'],
  ['project-restart', 'Restart all', 'Restarting', 'restart'],
]);

/** The line of a Compose project of `owner`, with the buttons that act on all of it; `press(action, args, words, button)` runs one. */
export function projectHead(view, owner, project, press) {
  const buttons = PROJECT_VERBS.map(([verb, label, doing, word]) => {
    const action = actionId(owner, verb);
    const button = h('button', {
      class: 'btn small', type: 'button', 'aria-label': `${label} in ${project}`, 'data-focus': `${owner.key}:${project}:${verb}`,
    }, label);
    button.addEventListener('click', () => press(action, { project }, {
      unlock: `${word} the project ${project}`,
      busy: `${doing}…`,
      running: `${doing} the project ${project}`,
      done: `${project}: done.`,
      unchanged: `${project}: nothing changed.`,
    }, button));
    return h('span', { class: 'ct-action' }, button, view.api.inline(action, { project }));
  });
  return wideLine([h('span', {}, 'Compose project ', h('b', {}, project)), h('span', { class: 'ct-gbtns' }, buttons)], 'ct-sub');
}
