// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The Hardware errors card's body: one calm line when the kernel has heard of
// no hardware error since this start, else a line for the worst of them, the
// newest ten in a table under the group they belong to (the firmware's record
// from before this start, and the rest), and the memory devices that have
// errors. Two buttons sit under the heading: Show all, which lists every error
// the record keeps in place and then reads Show the last ten, and Save as a
// file. It is read when the page opens and again when the page reads the rest,
// and this file with it, which a machine with no error never needs more of.

import { fill, h } from '../../dom.js';
import { stable } from '../../lib/redraw.js';
import { saveText } from '../../lib/save-file.js';
import { button } from './cards.js';
import {
  CAPTION, deviceRows, errorGroups, hiddenCount, isAnswer, NOT_READ, summaryOf,
} from './errors-model.js';

const COLUMNS = ['When', 'Part', 'What happened', 'Severity', 'Found by'];
export const FILE = 'hardware-errors.json';

/** The part of an error: the card it is about, when the answer places it. */
function partOf(ctx, row, error) {
  const place = error?.place;
  if (!place) return row.part;
  const target = { dimm: 'memorymap', processor: 'processors' }[place.kind] ?? 'devices';
  // A board may name its slots by a letter and a number alone.
  const name = place.kind === 'dimm' && !/dimm/i.test(place.name) ? `DIMM ${place.name}` : place.name;
  const link = h('a', { href: `#${target}`, 'data-focus': `part:${row.key}` }, name);
  link.addEventListener('click', (event) => {
    event.preventDefault();
    ctx.openPart(place.kind, place.name);
  });
  return link;
}

/**
 * The rows of an error: its own, and under it the record as the command gave
 * it, which its button or a press on the row opens. `opened` holds the keys
 * of those open, so that a redraw keeps them.
 */
function rowsOf(ctx, row, error, opened, record) {
  const open = opened.has(row.key);
  const toggle = h('button', {
    type: 'button', class: 'btn link small', 'data-focus': `record:${row.key}`, 'aria-expanded': String(open), 'aria-label': `Raw record of the error ${row.when}, ${row.part}`,
  }, 'Record');
  const detailOf = () => h('tr', { class: 'hw-record' }, h('td', { colspan: String(COLUMNS.length) }, h('pre', { class: 'mono' }, record)));
  let detail = open ? detailOf() : null;
  const flip = () => {
    const now = !opened.has(row.key);
    if (now) opened.add(row.key);
    else opened.delete(row.key);
    if (now) {
      detail = detailOf();
      line.after(detail);
    } else {
      detail?.remove();
    }
    toggle.setAttribute('aria-expanded', String(now));
  };
  const line = h('tr', { class: 'hw-row' },
    h('td', { 'data-label': COLUMNS[0] }, row.when, ' ', toggle),
    h('td', { 'data-label': COLUMNS[1] }, partOf(ctx, row, error)),
    h('td', { 'data-label': COLUMNS[2] }, row.what, row.count > 1 && h('small', {}, `${row.count} times`)),
    h('td', { 'data-label': COLUMNS[3] }, h('span', { class: `st ${row.severity.tone}` }, row.severity.word)),
    h('td', { 'data-label': COLUMNS[4] }, row.found));
  line.addEventListener('click', (event) => {
    // A press that ends the selecting of a text is not one on the row.
    const selecting = globalThis.getSelection?.()?.isCollapsed === false;
    if (!event.target?.closest?.('a') && !selecting) flip();
  });
  return detail ? [line, detail] : [line];
}

/** The table of `groups`; a group's header spans the table, and the rows turn into cards on a phone. */
const tableOf = (ctx, caption, groups, errors, opened) => h('div', { class: 'tbl-box' }, h('table', { class: 'tbl stack' },
  h('caption', {}, caption),
  h('thead', {}, h('tr', {}, COLUMNS.map((name) => h('th', { scope: 'col' }, name)))),
  groups.map((group) => h('tbody', { 'data-group': group.key },
    h('tr', { class: 'hw-grp' }, h('th', { scope: 'colgroup', colspan: String(COLUMNS.length) }, group.title)),
    group.rows.map((row) => {
      const error = errors.get(row.key);
      return rowsOf(ctx, row, error, opened, JSON.stringify(error, null, 2));
    })))));

/** The memory devices that have errors, as a list. */
const devicesOf = (rows) => h('dl', { class: 'rows' }, rows.flatMap((row) => [
  h('dt', {}, row.name, row.size && h('small', {}, row.size)),
  h('dd', {}, row.words),
]));

/** The buttons under the heading, made once for `card` (cards.js, with a `.btns` row) and kept in `card.errorsView`. */
function viewOf(card, redraw) {
  const view = { all: false, answer: null, opened: new Set() };
  view.toggle = button('Show all', () => {
    view.all = !view.all;
    redraw();
  });
  view.save = button('Save as a file', () => saveText(FILE, `${JSON.stringify(view.answer, null, 2)}\n`));
  // The place for them is the card's, which page.js made with the card, between the place for a refusal and the body.
  view.row = card.element.querySelector('.btns');
  view.set = stable(card.body);
  fill(view.row, view.toggle, view.save);
  return view;
}

/** Draws `answer` (`GET /api/1/hardware/errors`, undefined when it could not be read) into `card`, made by cards.js. */
export function drawErrors(ctx, card, answer) {
  const { data, view } = ctx;
  card.errorsView ??= viewOf(card, () => drawErrors(ctx, card, card.errorsView.answer));
  const mine = card.errorsView;
  if (!isAnswer(answer)) {
    mine.answer = null;
    mine.row.hidden = true;
    card.head();
    mine.set(['unread'], () => h('p', {}, NOT_READ));
    return;
  }
  mine.answer = answer;
  const kept = answer.errors.length;
  const more = hiddenCount(answer) > 0;
  if (!more) mine.all = false;
  mine.row.hidden = false;
  mine.toggle.hidden = !more;
  mine.toggle.textContent = mine.all ? 'Show the last ten' : `Show all ${kept}`;
  // A server's part names are links with a card's name, which a half-width card cannot hold.
  card.element.classList.toggle('hw-wide', answer.errors.some((error) => error.place));
  const summary = summaryOf(answer);
  card.head(summary.pill);
  const groups = errorGroups(answer, { started: data.started, now: Math.floor(Date.now() / 1000), time: view.time }, mine.all);
  const devices = deviceRows(answer);
  mine.set([answer.errors, summary.lead, groups, devices, mine.all], () => [
    h('p', {}, summary.lead),
    groups.length > 0 && tableOf(ctx, mine.all ? `All ${kept} hardware errors the record keeps` : CAPTION, groups, new Map(answer.errors.map((error) => [String(error.seq), error])), mine.opened),
    groups.length > 0 && h('p', { class: 'small muted' }, 'Choose a row for the raw record.'),
    devices.length > 0 && h('p', {}, h('b', {}, 'Memory devices with errors')),
    devices.length > 0 && devicesOf(devices)]);
}
