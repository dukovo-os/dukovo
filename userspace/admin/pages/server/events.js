// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The Event log card: the BMC's log newest first, filtered by severity, how
// full it is, a file of the entries, and Clear, which asks first and keeps a
// copy on the machine (`hardware.bmc-events-clear`). The entries are those of the snapshot's `events`; what
// each says is events-model.js's. An entry's part is a link, and "The entry
// as recorded" opens what the BMC wrote.

import { fill, h } from '../../dom.js';
import { openFormDialog } from '../../lib/form-dialog.js';
import { stable } from '../../lib/redraw.js';
import { saveText } from '../../lib/save-file.js';
import { button, makeCard, open, rangeControl } from './cards.js';
import {
  clearLead, EVENTS_MORE, EVENTS_SHOWN, eventRows, FILTERS, FULL_NOTE, fullness, heldWords, moreWords, saveFile,
} from './events-model.js';

const CLEAR = 'hardware.bmc-events-clear';

/** The card, drawn from `ctx` (see page.js). Gives `{element, errors, draw, openClear}`. */
export function makeEvents(ctx) {
  const { view } = ctx;
  const card = makeCard('events', 'Event log');
  let filter = 'all';
  let shown = EVENTS_SHOWN;
  const filters = rangeControl('Show', FILTERS, filter, (id) => {
    filter = id;
    shown = EVENTS_SHOWN;
    draw();
  });
  const meter = h('div', { class: 'sv-fullness' });
  const table = h('div', {});
  const set = stable(table);
  const foot = h('div', { class: 'btns' });
  const top = h('div', { class: 'sv-eventbar' }, filters, meter);
  const logs = h('a', { class: 'sv-logs', href: '/logs?source=bmc' }, 'Open in Logs, as the source BMC');

  function drawMeter(log) {
    const full = fullness(log);
    const bar = h('i', {});
    fill(meter, full && [
      h('span', {}, h('span', { class: full.tone ? `st ${full.tone}` : null }, full.words), ' ', h('span', { class: 'small muted' }, `· ${full.count}`)),
      h('div', {
        class: `meter${full.tone ? ` ${full.tone}` : ''}`, role: 'img', 'aria-label': full.label,
      }, bar)]);
    bar.style.setProperty('--v', String(full?.share ?? 0));
  }

  function draw() {
    const { server } = ctx.data;
    card.head();
    const { rows, left } = eventRows(server.events, view.time, { filter, shown });
    drawMeter(server.log);
    const held = heldWords(server.log, server.events.length);
    set([rows, left, held, server.events.length === 0], () => [
      rows.length === 0
        ? h('p', { class: 'muted' }, server.events.length === 0 ? 'The BMC\'s event log is empty.' : 'No entry has this severity.')
        : h('div', { class: 'tbl-box' }, h('table', { class: 'tbl stack' },
          h('caption', { class: 'sr-only' }, 'The BMC\'s event log, newest first'),
          h('thead', {}, h('tr', {}, ['When', 'Severity', 'What happened', 'Part'].map((name) => h('th', { scope: 'col' }, name)))),
          h('tbody', {}, rows.map((row) => h('tr', {},
            h('td', { 'data-label': 'When' }, row.when),
            h('td', { 'data-label': 'Severity' }, h('span', { class: `st ${row.severity.tone}` }, row.severity.word)),
            h('td', { 'data-label': 'What happened' }, row.words,
              h('details', { class: 'sv-details', 'data-keep': `entry:${row.key}` }, h('summary', { 'data-focus': `entry:${row.key}` }, 'The entry as recorded'),
                h('dl', { class: 'rows' }, row.recorded.flatMap(([label, words]) => [h('dt', {}, label), h('dd', {}, words)])))),
            h('td', { 'data-label': 'Part' }, row.part ? h('a', { href: row.part.href, 'data-focus': `part:${row.key}`, onclick: (event) => { if (row.part.href.startsWith('#')) { event.preventDefault(); open(ctx, row.part.href); } } }, row.part.name) : '')))))),
      left > 0 && button(moreWords(left), () => { shown += EVENTS_MORE; draw(); }, 'link small', 'more'),
      held && h('p', { class: 'small muted' }, held)]);
  }

  fill(foot,
    button('Save as a file', () => {
      const file = saveFile(ctx.data.server.events, filter, new Date().toISOString());
      saveText(file.name, file.text);
    }),
    ctx.admin && button('Clear…', () => openClear(), 'danger'));

  async function openClear() {
    await openFormDialog(view, {
      title: 'Clear the event log',
      icon: 'warn',
      lead: clearLead(ctx.data.server.log),
      label: 'Clear the log',
      danger: true,
      command: { action: CLEAR, args: {} },
      submit: async (one, slot) => (await ctx.change(CLEAR, {}, {
        button: one, where: { slot }, words: { unlock: 'clear the BMC\'s event log', running: 'Clearing the event log', busy: 'Clearing…', done: 'The event log is cleared. A copy is kept on this machine.' },
      })).ok,
    });
  }

  fill(card.body, top, h('p', { class: 'small muted' }, FULL_NOTE), table, foot, logs);
  return {
    element: card.element, errors: card.errors, draw, openClear,
  };
}
