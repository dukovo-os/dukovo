// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The Ports panel of the Networking page: a row for each physical port, with
// its link, what the switch at its other end says of itself, its traffic and
// errors of a day, and Blink, which flashes the port's own light. The words
// are links-model.js's.

import { fill, h } from '../../dom.js';
import { pointsOf, sparkWords } from '../../lib/spark-model.js';
import { makeSpark } from '../../lib/spark.js';
import { formatBits } from '../../lib/chart-model.js';
import {
  cardWords, errorWords, isSlow, keptPort, labelOf, linkOf, pluggedWords, portsOf, queueWords,
} from './links-model.js';

const COLUMNS = ['Port', 'Card and driver', 'Link', 'MTU', 'Plugged into', 'Traffic, 24 h', 'Errors, 24 h'];
const DAY = 86_400;
/** How long a light blinks, as `network blink` does with no time given. */
const BLINK_SECONDS = 300;

/** A day of a port's received and sent bytes a second together, oldest first. */
export function trafficOf(usage, name) {
  const sums = new Map();
  for (const series of Array.isArray(usage) ? usage : []) {
    if (series.name !== `net.rx{${name}}` && series.name !== `net.tx{${name}}`) continue;
    for (const { at, value } of pointsOf(series.points)) sums.set(at, (sums.get(at) ?? 0) + value);
  }
  return [...sums].sort((a, b) => a[0] - b[0]).map(([at, value]) => ({ at, value }));
}

function trafficSpark(port, usage) {
  if (!port.up) return null;
  const points = trafficOf(usage, port.name);
  if (points.length === 0) return null;
  const spark = makeSpark();
  const to = points.at(-1).at;
  spark.update({ points, from: to - DAY, to, words: sparkWords(`${labelOf(port)} traffic`, points, formatBits, '24 hours') });
  return spark.element;
}

/**
 * The panel. `set(data)` draws `{ports, modules, history, usage, trying}`:
 * the port answer, a map of port to module, what metricsd keeps, a day of
 * usage and the name a trial is changing the MTU of.
 */
export function makePorts(view) {
  const pill = h('span', { class: 'pill warn', hidden: true });
  const body = h('tbody');
  // What a read says and what Blink says have places of their own, so that a good read takes no refusal away.
  const unread = h('div', { class: 'net-errors' });
  const errors = h('div', { class: 'net-errors' });
  const table = h('table', { class: 'tbl stack net-ports' },
    h('caption', { class: 'sr-only' }, 'Physical network ports'),
    h('thead', {}, h('tr', {},
      COLUMNS.map((name) => h('th', { scope: 'col', class: name === 'MTU' ? 'num' : '' }, name)),
      h('th', { scope: 'col' }, h('span', { class: 'sr-only' }, 'Actions')))),
    body);
  const element = h('section', { class: 'card', 'aria-labelledby': 'ports-h' },
    h('h2', { id: 'ports-h' }, 'Ports', pill, h('span', { class: 'more muted' }, 'Named as the chassis labels them')),
    unread,
    errors,
    h('div', { class: 'tbl-box' }, table),
    h('p', { class: 'hint' }, 'Plugged into: what the switch says of itself over LLDP. Blink flashes the port\'s own light for 5 minutes, where the card can.'));

  /** Until when each port that was told to blink from here does. */
  const until = new Map();
  let data = null;
  let last = null;

  function blinkButton(port) {
    const on = until.has(port.name);
    const button = h('button', {
      class: 'btn link small', type: 'button', 'data-blink': port.name, 'aria-label': `${on ? 'Stop blinking' : 'Blink'} ${labelOf(port)}`,
    }, on ? 'Stop' : 'Blink');
    button.addEventListener('click', async () => {
      fill(errors);
      const result = await view.api.run('network.blink', { port: port.name, seconds: on ? 0 : BLINK_SECONDS }, {
        button,
        words: { unlock: `blink ${labelOf(port)}`, done: on ? 'The light is left to the card.' : `${labelOf(port)} blinks for 5 minutes.` },
        where: { slot: errors },
      });
      if (!result.ok) return;
      if (on) until.delete(port.name);
      else until.set(port.name, Date.now() + BLINK_SECONDS * 1000);
      draw();
    });
    return button;
  }

  function rowOf(port) {
    const link = linkOf(port, data.modules.get(port.name));
    const found = errorWords(keptPort(data.history, port.name)?.errors);
    const plugged = pluggedWords(port.neighbor);
    const tried = data.trying !== null && (port.name === data.trying || port.bond === data.trying);
    const cell = (at, attributes, ...children) => h('td', { 'data-label': COLUMNS[at], ...attributes }, ...children);
    return h('tr', { 'data-port': port.name },
      cell(0, {}, h('b', {}, labelOf(port)), port.label && h('small', { class: 'mono' }, port.name)),
      cell(1, {}, cardWords(port), h('small', {}, 'MAC ', h('span', { class: 'mono' }, port.mac), queueWords(port) && ` · ${queueWords(port)}`)),
      cell(2, {}, h('span', { class: `st ${link.kind}` }, link.word), link.notes.map((note) => h('small', {}, note))),
      cell(3, { class: 'num' }, String(port.mtu), tried && h('small', {}, 'Being tried')),
      cell(4, plugged ? {} : { class: 'muted' }, plugged ?? 'Nothing heard'),
      cell(5, {}, trafficSpark(port, data.usage)),
      cell(6, {}, port.up && found ? (found.kind === 'warn' ? h('span', { class: 'st warn' }, found.word) : found.word) : null),
      h('td', {}, port.blinks && view.session.admin === true && blinkButton(port)));
  }

  function draw() {
    const ports = portsOf(data.ports);
    for (const [name, end] of until) if (Date.now() >= end) until.delete(name);
    // Drawn again only when what it says changes, so that a button in hand stays in hand.
    const key = JSON.stringify([view.session.admin, [...until.keys()], { ...data, modules: [...data.modules] }]);
    if (key === last) return;
    last = key;
    const slow = ports.filter(isSlow).length;
    pill.hidden = slow === 0;
    pill.textContent = `${slow} slow ${slow === 1 ? 'link' : 'links'}`;
    const held = element.contains(document.activeElement) ? document.activeElement.dataset?.blink : null;
    fill(body, ports.map(rowOf));
    if (held) element.querySelector(`[data-blink="${held}"]`)?.focus();
  }

  return {
    element,
    unread,
    set(next) {
      data = next;
      draw();
    },
  };
}
