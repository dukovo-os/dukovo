// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The Temperatures and fans card's body: a row for each temperature the
// machine reads, each disk and each thermal zone, with what it is now, the
// highest of the last 30 days and its limit, then a line for each fan. A
// temperature near its limit says so in words. The choice of degrees Celsius
// or Fahrenheit is kept in this browser. The page reads again every minute;
// the rows are drawn again from what it read, so that a change of unit is at
// once. It is read with the first answer, which the card waits for anyway.

import { fill, h } from '../../dom.js';
import { stable } from '../../lib/redraw.js';
import { keep, recall } from '../../lib/store.js';
import {
  ALERT_WITH_DISKS, ALERT_WORDS, fanRows, isServer, NO_FAN, NO_TEMPERATURE, noRecordWords, serverGroups, startTimes, tempRows, UNIT_KEY, UNITS, unitOf,
} from './sensors-model.js';

const COLUMNS = ['Sensor', 'Now', 'Highest, 30 days', 'Limit'];

/** A cell: its words, muted or with a state word after them, and a note under. */
const cellOf = (cell) => [
  cell.text && (cell.muted ? h('span', { class: 'muted' }, cell.text) : cell.text),
  cell.words && [cell.text && ' ', h('span', { class: `st ${cell.tone}` }, cell.words)],
  cell.note && h('small', {}, cell.note),
];

/** The table of `rows`, which turn into cards on a phone. */
const tableOf = (rows) => h('div', { class: 'tbl-box' }, h('table', { class: 'tbl stack' },
  h('caption', { class: 'sr-only' }, 'Temperatures now, and the highest of the last 30 days'),
  h('thead', {}, h('tr', {}, COLUMNS.map((name) => h('th', { scope: 'col' }, name)))),
  h('tbody', {}, rows.map((row) => h('tr', {},
    h('td', { 'data-label': COLUMNS[0] }, h('b', {}, row.name), row.small && h('small', {}, row.small)),
    [row.now, row.highest, row.limit].map((cell, at) => h('td', { 'data-label': COLUMNS[at + 1] }, cellOf(cell))))))));

/** A server's table: the groups with a row of their own, and where each sensor is read. */
const groupedTableOf = (groups) => h('div', { class: 'tbl-box' }, h('table', { class: 'tbl stack' },
  h('caption', { class: 'sr-only' }, 'Temperatures now, and the highest of the last 30 days'),
  h('thead', {}, h('tr', {}, [...COLUMNS, 'From'].map((name) => h('th', { scope: 'col' }, name)))),
  groups.map((group) => h('tbody', {},
    h('tr', { class: 'hw-grp' }, h('th', { scope: 'colgroup', colspan: String(COLUMNS.length + 1) }, group.title)),
    group.rows.map((row) => h('tr', {},
      h('td', { 'data-label': COLUMNS[0] }, h('b', {}, row.name), row.small && h('small', {}, row.small)),
      [row.now, row.highest, row.limit].map((cell, at) => h('td', { 'data-label': COLUMNS[at + 1] }, cellOf(cell))),
      h('td', { 'data-label': 'From' }, row.from)))))));

/** The body of `card`, made by cards.js, drawn from `ctx` (see page.js). Gives `{draw}`. */
export function makeTemps(ctx, card) {
  let unit = unitOf(recall(UNIT_KEY));
  const buttons = UNITS.map((id) => h('button', { type: 'button', 'data-unit': id }, `°${id}`));
  for (const one of buttons) {
    one.addEventListener('click', () => {
      unit = one.getAttribute('data-unit');
      keep(UNIT_KEY, unit);
      draw();
    });
  }
  const rows = h('div', { class: 'hw-body' });
  let all = false;
  const set = stable(rows);
  const toggle = h('button', { type: 'button', class: 'btn', 'data-focus': 'all' });
  toggle.addEventListener('click', () => {
    all = !all;
    draw();
  });
  // The place for the unit's choice is the card's, which page.js made with the card.
  fill(card.element.querySelector('.hw-unit'),
    h('span', { id: 'temps-unit', class: 'muted' }, 'Show in'),
    h('span', { class: 'seg', role: 'group', 'aria-labelledby': 'temps-unit' }, buttons));
  fill(card.body, rows);

  function draw() {
    const { data, view } = ctx;
    for (const one of buttons) {
      const on = one.getAttribute('data-unit') === unit;
      one.setAttribute('aria-pressed', String(on));
      one.classList.toggle('on', on);
    }
    if (data.sensors === undefined) {
      set(['unread'], () => h('p', {}, 'The temperatures and fans could not be read.'));
      return;
    }
    const { rows: found, none } = tempRows(data.sensors, data.highest, {
      unit, time: view.time, now: Math.floor(Date.now() / 1000), starts: startTimes(data.updates),
    });
    const fans = fanRows(data.sensors);
    const noRecord = noRecordWords(data.storage, data.raid);
    const server = isServer(data.sensors) ? serverGroups(data.sensors, found, unit) : null;
    const shown = server && server.groups.map((group) => ({ ...group, rows: group.rows.filter((row) => all || !row.extra) })).filter((group) => group.rows.length > 0);
    if (server) {
      toggle.textContent = all ? 'Show fewer sensors' : `Show all ${server.total} sensors`;
      toggle.setAttribute('aria-expanded', String(all));
    }
    set([all, found, shown, server?.folded, none, fans, noRecord, Boolean(data.sensors?.bmc)], () => [
      none && h('p', {}, NO_TEMPERATURE),
      found.length > 0 && (server ? groupedTableOf(shown) : tableOf(found)),
      server?.folded > 0 && h('div', { class: 'btns' }, toggle),
      found.length > 0 && h('p', { class: 'small muted' }, found.some((row) => row.name.startsWith('Disk ')) ? ALERT_WITH_DISKS : ALERT_WORDS),
      noRecord && h('p', { class: 'small muted' }, noRecord),
      fans.length > 0
        ? h('dl', { class: 'rows' }, fans.flatMap((fan) => [h('dt', {}, fan.name), h('dd', {}, fan.tone === 'ok' ? fan.words : h('span', { class: `st ${fan.tone}` }, fan.words))]))
        : h('p', {}, NO_FAN),
      data.sensors?.bmc && fans.length > 0 && h('p', { class: 'small muted' }, "The fans' history and redundancy are on the ", h('a', { href: '/server', 'data-focus': 'server' }, 'Server page'), '.')]);
  }

  return { draw };
}
