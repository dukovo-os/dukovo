// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The Devices card's list: the devices of the machine in a table for each
// group, what each is to the system, its driver, its state and where it is,
// with the ones that work and need nothing folded away. Read when the card's
// button is pressed, and this file with it.

import { fill, h } from '../../dom.js';
import { setOff } from './cards.js';
import { boardOf, devicesOf, hiddenWords, NO_DEVICES } from './devices-model.js';

const COLUMNS = ['Device', 'Driver', 'State', 'Where'];

/** The button of a device with no driver, for an administrator whose machine may share a profile. */
const tellOf = (row, share) => row.bare && share && h('button', {
  class: 'btn small hw-tell', type: 'button', hidden: !share.enabled(), 'aria-label': `Tell the developers about ${row.name}`, onclick: () => share.open(),
}, 'Tell the developers');

/** A table of `rows` whose caption is `title`; the rows turn into cards on a phone. */
const tableOf = (title, rows, share) => h('div', { class: 'tbl-box' }, h('table', { class: 'tbl stack' },
  h('caption', {}, title),
  h('thead', {}, h('tr', {}, COLUMNS.map((name) => h('th', { scope: 'col' }, name)))),
  h('tbody', {}, rows.map((row) => h('tr', {},
    h('td', { 'data-label': COLUMNS[0] }, h('b', {}, row.name), row.small && h('small', {}, row.small), (row.notes ?? []).map((note) => h('small', {}, note))),
    h('td', { 'data-label': COLUMNS[1], class: row.driver.muted ? 'muted' : null }, row.driver.text),
    h('td', { 'data-label': COLUMNS[2] }, row.state ? h('span', { class: `st ${row.state.tone}` }, row.state.word) : h('span', { class: 'muted' }, '—'), tellOf(row, share)),
    h('td', { 'data-label': COLUMNS[3] }, row.where))))));

/** A cell of the board's table: its words, with a dot and a note for one that needs a look. */
const cellOf = (cell) => [
  cell.tone ? h('span', { class: `st ${cell.tone}` }, cell.text) : h('span', { class: cell.muted ? 'muted' : (cell.mono ? 'mono' : null) }, cell.text),
  cell.note && h('small', {}, cell.note),
];

const boardTable = (caption, columns, rows, share) => h('div', { class: 'tbl-box' }, h('table', { class: 'tbl stack' },
  h('caption', { class: 'sr-only' }, caption),
  h('thead', {}, h('tr', {}, columns.map((name) => h('th', { scope: 'col' }, name)))),
  h('tbody', {}, rows.map((row) => h('tr', {},
    h('td', { 'data-label': columns[0] }, h('b', {}, row.name), h('small', {}, [row.group, row.small].filter(Boolean).join(' · ')),
      row.state && h('small', {}, h('span', { class: `st ${row.state.tone}` }, row.state.word)), tellOf(row, share), row.notes.map((note) => h('small', {}, note))),
    row.cells.map((cell, at) => h('td', { 'data-label': columns[at + 1] }, cellOf(cell))))))));

/** Reads the devices and draws them into `card` (made by makeCard); `one` is the button that was pressed. */
export async function drawDevices(ctx, card, one) {
  const { view } = ctx;
  setOff(one, true);
  try {
    const answer = await view.api.get('/api/1/hardware/devices');
    const board = boardOf(answer, ctx.data.machine?.nodes?.length ?? 0);
    const { groups, hidden } = board ? { groups: board.rows, hidden: board.hidden } : devicesOf(answer);
    fill(card.errors);
    fill(card.body,
      groups.length === 0 && hidden.length === 0 && h('p', {}, NO_DEVICES),
      board ? boardTable('Devices', board.columns, board.rows, ctx.share) : groups.map((group) => tableOf(`${group.title} · ${group.rows.length}`, group.rows, ctx.share)),
      hidden.length > 0 && h('details', {}, h('summary', {}, hiddenWords(hidden.length)), board ? boardTable('Hidden devices', board.columns, hidden, ctx.share) : tableOf('Hidden devices', hidden, ctx.share)),
      h('p', { class: 'small muted' }, 'A device with no driver that you need? ', h('a', { href: '/report?about=hardware' }, 'Report it'), '; the report carries its IDs (vendor and device numbers, never a serial).'));
    card.heading.focus();
  } catch (error) {
    setOff(one, false);
    view.problem(error, { slot: card.errors });
  }
}
