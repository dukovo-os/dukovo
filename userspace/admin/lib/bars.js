// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The energy bars of the Server page's Power card: a bar for each day, the
// values above them, the weekdays below, and "Show the numbers", which opens
// the same as a table. The picture is `role="img"` with its words, and the
// numbers above and below it are hidden from a screen reader so that it does
// not hear them twice. What is drawn and said is lib/bars-model.js's; the
// hatch of a day that is not over is a pattern in the SVG, colored by
// pages/server/server.css, which also draws the bars in the text's color in
// forced colors.

import { h, uniqueId } from '../dom.js';
import {
  BARS_NOTE, barsLabel, barsTable, heightOf,
} from './bars-model.js';

const SVG = 'http://www.w3.org/2000/svg';
const WIDTH = 40;
const HEIGHT = 100;

/** An SVG element with `attributes`. */
function svg(tag, attributes = {}, ...children) {
  const element = document.createElementNS(SVG, tag);
  for (const [name, value] of Object.entries(attributes)) element.setAttribute(name, value);
  element.append(...children);
  return element;
}

/**
 * Energy bars that are drawn again with `update(model)` (lib/bars-model.js's
 * `barsOf`). Gives `{element, update}`.
 */
export function makeBars(id) {
  const tableId = uniqueId(`numbers-${id}`);
  const hatchId = uniqueId(`hatch-${id}`);
  const values = h('div', { class: 'bars-values', 'aria-hidden': 'true' });
  const picture = svg('svg', { class: 'bars-picture', preserveAspectRatio: 'none' });
  const names = h('div', { class: 'bars-names', 'aria-hidden': 'true' });
  const frame = h('div', { class: 'bars', 'data-chart': id }, values, picture, names);
  const note = h('p', { class: 'small muted' }, BARS_NOTE);
  const table = h('table', { class: 'tbl' });
  const box = h('div', { id: tableId, class: 'tbl-box numbers', role: 'region', tabindex: '0', hidden: true, 'aria-label': 'Energy a day' }, table);
  const toggle = h('button', { class: 'btn link small', type: 'button', 'aria-expanded': 'false', 'aria-controls': tableId }, 'Show the numbers');
  toggle.addEventListener('click', () => {
    const open = toggle.getAttribute('aria-expanded') !== 'true';
    toggle.setAttribute('aria-expanded', String(open));
    toggle.textContent = open ? 'Hide the numbers' : 'Show the numbers';
    box.hidden = !open;
  });
  const element = h('div', { class: 'bars-chart' }, frame, note, toggle, box);
  frame.hidden = true;

  function update(model) {
    frame.hidden = model.empty;
    note.hidden = model.empty;
    toggle.hidden = model.empty;
    if (model.empty) box.hidden = true;
    if (model.empty) return;
    const count = model.bars.length;
    picture.setAttribute('viewBox', `0 0 ${count * WIDTH} ${HEIGHT}`);
    frame.style.setProperty('--days', String(count));
    frame.setAttribute('role', 'img');
    frame.setAttribute('aria-label', barsLabel(model));
    picture.replaceChildren(
      svg('defs', {}, svg('pattern', {
        id: hatchId, width: 6, height: 6, patternUnits: 'userSpaceOnUse', patternTransform: 'rotate(45)',
      }, svg('line', { class: 'hatch', x1: 0, y1: 0, x2: 0, y2: 6 }))),
      ...model.bars.map((bar, at) => {
        const tall = (heightOf(model, bar) / 100) * (HEIGHT - 2);
        const attributes = {
          class: bar.partial ? 'bar partial' : 'bar', x: at * WIDTH + 4, y: HEIGHT - tall, width: WIDTH - 8, height: tall,
        };
        if (bar.partial) attributes.fill = `url(#${hatchId})`;
        return svg('rect', attributes);
      }));
    values.replaceChildren(...model.bars.map((bar) => h('span', {}, bar.kwh === null ? '' : (Math.round(bar.kwh * 10) / 10).toFixed(1))));
    names.replaceChildren(...model.bars.map((bar) => h('span', {}, bar.label)));
    const { head, rows } = barsTable(model);
    table.replaceChildren(
      h('caption', { class: 'sr-only' }, 'Energy a day'),
      h('thead', {}, h('tr', {}, ...head.map((words, at) => h('th', { scope: 'col', class: at === 0 ? '' : 'num' }, words)))),
      h('tbody', {}, ...rows.map((row) => h('tr', {}, h('th', { scope: 'row' }, row[0]), h('td', { class: 'num' }, row[1])))));
  }

  return { element, update };
}
