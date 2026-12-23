// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The Chassis card: the front (the health light, the bays) and the back (the
// PCIe slots with their ports, the onboard network cards, the BMC's port and
// the power supplies) drawn from chassis-model.js, each part a button that
// opens its own card, and the parts that need a look listed under it with a
// link each. On a phone the same parts are drawn small and the list gives
// the words.

import { h } from '../../dom.js';
import { stable } from '../../lib/redraw.js';
import { makeCard, open } from './cards.js';
import {
  backOf, CHASSIS_HINT, emptySlotsWords, frontOf, identifyWords, layoutOf, layoutWords, LEGEND,
} from './chassis-model.js';
import { needsOf } from './model.js';

const led = (kind = '') => h('span', { class: `sv-led ${kind}`.trim(), 'aria-hidden': 'true' });

/** A part's button: `label` is what a screen reader says; it opens `href` when there is one. */
function partButton(ctx, key, className, label, href, ...children) {
  const one = h('button', { class: className, type: 'button', 'aria-label': label, 'data-focus': key }, ...children);
  one.addEventListener('click', () => open(ctx, href));
  return one;
}

function bayItem(ctx, bay) {
  if (bay.empty) {
    return h('li', {}, h('div', { class: 'sv-bay off', role: 'img', 'aria-label': bay.label }, h('span', { class: 'sv-num' }, String(bay.number)), h('span', { class: 'sv-name', 'aria-hidden': 'true' }, bay.name), h('span', { class: 'sv-word', 'aria-hidden': 'true' }, 'Empty')));
  }
  const second = { fail: 'bad', rebuild: 'amber' }[bay.kind] ?? '';
  const first = bay.kind === 'fail' ? '' : 'ok';
  return h('li', {}, partButton(ctx, `bay:${bay.number}`, `sv-bay ${bay.kind}`, bay.label, bay.href,
    h('span', { class: 'sv-ledrow', 'aria-hidden': 'true' }, led(first), led(second)),
    h('b', { class: 'sv-name', 'aria-hidden': 'true' }, bay.name),
    h('b', { class: 'sv-num', 'aria-hidden': 'true' }, String(bay.number)),
    h('span', { class: 'sv-word', 'aria-hidden': 'true' }, bay.kind === 'rebuild' && bay.percent !== null ? `${bay.word} ${bay.percent}%` : bay.word),
    h('span', { class: 'sv-pct', 'aria-hidden': 'true' }, bay.kind === 'rebuild' && bay.percent !== null ? `${bay.percent}%` : (bay.kind === 'fail' ? '×' : '')),
    h('span', { class: 'sv-sub', 'aria-hidden': 'true' }, bay.sub),
    h('span', { class: 'sv-sub', 'aria-hidden': 'true' }, bay.disk),
    h('span', { class: 'sv-grip', 'aria-hidden': 'true' })));
}

function jack(ctx, cardName, one) {
  const ledKind = { ok: 'ok', slow: 'amber', down: '' }[one.kind];
  return h('li', {}, partButton(ctx, `jack:${cardName}:${one.number}`, `sv-jack ${one.kind}`, one.label, one.href,
    led(ledKind), h('b', { 'aria-hidden': 'true' }, String(one.number)), h('span', { class: 'sv-sub', 'aria-hidden': 'true' }, one.kind === 'down' ? 'No link' : one.words)));
}

function supplyItem(ctx, one) {
  if (one.empty) return h('li', {}, h('div', { class: 'sv-part off', role: 'img', 'aria-label': one.label }, h('b', {}, one.name), h('span', { 'aria-hidden': 'true' }, 'Not there')));
  const ledKind = { ok: 'ok', fail: 'bad', warn: 'amber' }[one.kind] ?? '';
  return h('li', {}, partButton(ctx, `supply:${one.name}`, `sv-part ${one.kind}`, one.label, one.href,
    h('span', { class: 'sv-partname', 'aria-hidden': 'true' }, led(ledKind), h('b', {}, one.name)),
    h('span', { class: one.kind === 'fail' ? 'sv-word' : '', 'aria-hidden': 'true' }, one.line)));
}

const rowOf = (ctx, name, cardName, jacks) => [h('span', { class: 'sv-rowname' }, name), h('ul', { class: 'sv-jacks', 'aria-label': `${cardName} ports` }, jacks.map((one) => jack(ctx, cardName, one)))];

function slotRows(ctx, back) {
  const rows = [];
  for (const card of back.onboard) {
    rows.push(...rowOf(ctx, card.name.replace(/^Integrated /, ''), card.name, card.jacks));
  }
  for (const slot of back.slots.filter((one) => !one.empty)) rows.push(...rowOf(ctx, slot.name, `${slot.name}, ${slot.device}`, slot.jacks));
  if (back.bmc) {
    rows.push(h('span', { class: 'sv-rowname' }, 'BMC'), h('ul', { class: 'sv-jacks', 'aria-label': 'BMC port' },
      h('li', {}, partButton(ctx, 'bmc-port', 'sv-jack ok', back.bmc.label, back.bmc.href, led('ok'), h('b', { 'aria-hidden': 'true' }, 'BMC'), h('span', { class: 'sv-sub', 'aria-hidden': 'true' }, back.bmc.address)))));
  }
  return rows;
}

/** The card, drawn from `ctx` (see page.js). Gives `{element, errors, draw}`; `draw` reads `ctx.data.server`. */
export function makeChassis(ctx) {
  const card = makeCard('chassis', 'Chassis');
  const set = stable(card.body);

  function need(items) {
    if (items.length === 0) return null;
    return h('ul', { class: 'sv-need', 'aria-label': 'Parts that need a look' }, items.map((one) => h('li', {},
      h('a', { href: one.href, 'data-focus': `need:${one.href}:${one.words}`, onclick: (event) => { if (one.href.startsWith('#')) { event.preventDefault(); ctx.show(one.href.slice(1)); } } },
        h('i', { class: 'ic ic-warn', 'aria-hidden': 'true' }), h('span', { class: `sv-needtone ${one.tone}` }, one.words), h('span', { class: 'go', 'aria-hidden': 'true' }, '›')))));
  }

  function draw() {
    const { server } = ctx.data;
    card.head(null, identifyWords(server.identify));
    const layout = layoutOf(server.machine);
    const front = frontOf(server, layout);
    const back = backOf(server, layout);
    const empty = emptySlotsWords(back.emptySlots);
    const hasBack = back.supplies.length + back.slots.length + back.onboard.length + back.connectors.length > 0 || back.bmc;
    const needs = needsOf(server);
    set([layoutWords(layout), front, back, empty, needs], () => [
      h('figure', { class: 'sv-figure' },
        h('figcaption', {}, 'Front'),
        h('div', { class: 'sv-chassis' },
          h('div', { class: 'sv-ear' }, led(front.light.kind), h('span', {}, front.light.words)),
          front.bays.length > 0 && h('ul', { class: 'sv-bays', 'aria-label': 'Drive bays' }, front.bays.map((bay) => bayItem(ctx, bay))),
          front.connectors.length > 0 && h('div', { class: 'sv-tags' }, front.connectors.map((name) => h('span', {}, name))))),
      hasBack && h('figure', { class: 'sv-figure' },
        h('figcaption', {}, 'Back'),
        h('div', { class: 'sv-chassis sv-back' },
          back.supplies.length > 0 && h('ul', { class: 'sv-parts', 'aria-label': 'Power supplies' }, back.supplies.map((one) => supplyItem(ctx, one))),
          h('div', { class: 'sv-portrows' }, slotRows(ctx, back)),
          back.connectors.length > 0 && h('div', { class: 'sv-tags' }, back.connectors.map((name) => h('span', {}, name)))),
        empty && h('p', { class: 'small muted' }, empty)),
      need(needs),
      (hasBack || front.bays.length > 0) && h('ul', { class: 'legend', 'aria-label': 'What the colors mean' }, LEGEND.map((one) => h('li', {}, h('span', { class: `sv-swatch ${one.kind}`, 'aria-hidden': 'true' }), one.words))),
      h('p', { class: 'hint' }, CHASSIS_HINT),
      h('p', { class: 'hint' }, layoutWords(layout))]);
  }

  return { element: card.element, errors: card.errors, draw };
}
