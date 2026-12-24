// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The Firmware card: the version of each part's firmware and where it was
// read from, as `hardware firmware` gives them. The page reads it for an
// administrator, and this file with the answer; a machine that tells none has
// no card.

import { h } from '../../dom.js';
import { stable } from '../../lib/redraw.js';
import { firmwareRows } from '../server/inventory-model.js';
import { makeCard } from './cards.js';

const COLUMNS = ['Part', 'Version', 'Read from'];

/** The card, drawn from `ctx` (see page.js). Gives `{element, draw}`, where `draw` says whether there is anything to show. */
export function makeFirmware(ctx) {
  const card = makeCard('firmware', 'Firmware');
  card.element.classList.add('hw-wide');
  const set = stable(card.body);

  function draw() {
    const { rows } = firmwareRows(ctx.data.firmware, Infinity);
    if (rows.length === 0) return false;
    set([rows], () => [h('div', { class: 'tbl-box' }, h('table', { class: 'tbl stack' },
      h('caption', { class: 'sr-only' }, 'Firmware versions'),
      h('thead', {}, h('tr', {}, COLUMNS.map((name) => h('th', { scope: 'col' }, name)))),
      h('tbody', {}, rows.map((row) => h('tr', {},
        h('td', { 'data-label': COLUMNS[0] }, h('b', {}, row.part)),
        h('td', { 'data-label': COLUMNS[1], class: 'mono' }, row.version),
        h('td', { 'data-label': COLUMNS[2] }, row.from)))))),
    h('p', { class: 'small muted' }, h('a', { href: '/updates#firmware', 'data-focus': 'sets' }, 'Firmware sets on the Updates page'))]);
    return true;
  }

  return { element: card.element, draw };
}
