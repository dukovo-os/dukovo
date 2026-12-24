// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The Last check card: every check of the last result, a failure first, with
// the ID of a warning or a failure linked to its page and what to do, and the
// checks before it. What the check is doing while it runs is on the page's
// head (page.js); a check that did not finish says so here.

import { h, icon } from '../../dom.js';
import { stable } from '../../lib/redraw.js';
import { makeCard } from './cards.js';
import {
  checkRows, earlierRows, hasResult, NOT_CHECKED, READER_CHECK, stateOf,
} from './model.js';

/** The card, drawn from `ctx` (see page.js). Gives `{element, draw}`. */
export function makeCheck(ctx) {
  const card = makeCard('check', 'Last check');
  const set = stable(card.body);

  /** Where a problem the check found is fixed, for the problems that have such a place: a link, or null. */
  function fixOf(id) {
    if (/^HW-19[123]$/.test(id)) {
      const link = h('a', { href: '#memorymap', 'data-focus': `fix:${id}` }, 'See the memory map');
      link.addEventListener('click', (event) => {
        event.preventDefault();
        ctx.openMemory();
      });
      return link;
    }
    if (/^HW-20[123]$/.test(id)) return h('a', { href: '/server', 'data-focus': `fix:${id}` }, 'See the Server page');
    return /^HW-21[12]$/.test(id) ? h('a', { href: '/server#power', 'data-focus': `fix:${id}` }, 'See Power on the Server page') : null;
  }

  /** A check as a list item that starts with its result in words, and whose ID leads to its page. */
  const itemOf = (row) => h('li', { class: 'hw-check' },
    h('p', {}, h('span', { class: `st ${row.tone}` }, row.word), ' ', h('b', {}, row.name), h('span', { class: 'muted' }, ` · ${row.area}`)),
    row.detail && h('p', { class: row.result === 'skipped' ? 'muted small' : 'small' }, row.detail),
    row.id && h('p', { class: 'small' }, h('a', { class: 'mono', href: `/help/errors/${encodeURIComponent(row.id)}`, 'data-focus': `help:${row.name}:${row.id}` }, row.id), row.advice && ` ${row.advice}`, fixOf(row.id) && [' ', fixOf(row.id)]));

  function draw() {
    const { data, admin, view } = ctx;
    const { last } = data;
    const ended = () => data.ended && h('div', { class: 'banner bad', role: 'status' }, icon('warn'),
      h('div', {}, h('p', {}, h('b', {}, 'The check did not finish. '), data.ended)));
    if (last === undefined) {
      card.head(null);
      set(['unread', data.ended], () => [ended(), h('p', {}, 'The last check could not be read.')]);
      return;
    }
    if (!hasResult(last)) {
      card.head(null);
      set(['none', data.ended], () => [ended(), h('p', {}, NOT_CHECKED), !admin && h('p', { class: 'muted' }, READER_CHECK)]);
      return;
    }
    const earlier = earlierRows(data.history, last, view.time);
    card.head(stateOf(last));
    set([data.ended, last, earlier], () => [
      ended(),
      h('ul', { class: 'hw-checks' }, checkRows(last).map(itemOf)),
      earlier.length > 0 && h('details', { class: 'hw-earlier', 'data-keep': 'earlier' },
        h('summary', { 'data-focus': 'earlier' }, 'Earlier checks'),
        h('ul', {}, earlier.map((one) => h('li', {}, one.words))))]);
  }

  return { element: card.element, draw };
}
