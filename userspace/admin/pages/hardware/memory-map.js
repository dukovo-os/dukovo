// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The Memory map card: a button for each slot, laid out by processor, channel
// and tab color for a board the program knows and as a list for any other, a
// panel for the slot chosen with its module and 30 days of errors, and the
// advice. The slots are one tab stop, which the arrow keys move in. The page
// reads it for an unlocked administrator, and this file with the first answer.

import { fill, h, icon, sheet } from '../../dom.js';
import { refill, stable } from '../../lib/redraw.js';
import { button, makeCard } from './cards.js';
import {
  advicePill, barsOf, BARS, buttonLines, buttonName, dayLabel, factsOf, groupsOf, groupTitle, move, slotsOf, stateOf, toneOf, totalWords,
} from './memory-map-model.js';

const SVG = 'http://www.w3.org/2000/svg';

function svg(tag, attributes, ...children) {
  const element = document.createElementNS(SVG, tag);
  for (const [name, value] of Object.entries(attributes)) element.setAttribute(name, value);
  element.append(...children);
  return element;
}

/** The card, drawn from `ctx` (see page.js). Gives `{element, errors, draw, choose}`. */
export function makeMemoryMap(ctx) {
  sheet('/boards.css');
  sheet('/pages/hardware/parts.css');
  const total = h('p', { class: 'small muted' });
  const card = makeCard('memorymap', 'Memory', { side: total });
  card.element.classList.add('hw-wide');
  const about = h('p', { class: 'small muted' });
  const maps = h('div', { class: 'hw-maps' });
  const panel = h('div', { class: 'hw-slot', hidden: true });
  const advice = h('ul', { class: 'hw-advice' });
  const set = stable(card.body);
  // The slot chosen, and the one that is the tab stop.
  let chosen = null;
  let focused = null;
  const buttons = new Map();

  const slotNamed = (name) => slotsOf(ctx.data.map).find((one) => one.slot === name);

  function slotButton(slot) {
    const one = h('button', {
      class: `hw-dimm ${toneOf(slot)}`, type: 'button', 'data-slot': slot.slot, 'data-focus': `slot:${slot.slot}`, 'aria-label': buttonName(slot), 'aria-pressed': String(slot.slot === chosen), tabindex: '-1',
    }, buttonLines(slot).map((words, at) => h(at === 0 ? 'b' : 'span', { 'aria-hidden': 'true' }, words)));
    one.addEventListener('click', () => choose(slot.slot === chosen ? null : slot.slot));
    one.addEventListener('focus', () => stop(slot.slot));
    buttons.set(slot.slot, one);
    return one;
  }

  function stop(name) {
    focused = name;
    for (const [slot, one] of buttons) one.tabIndex = slot === name ? 0 : -1;
  }

  /** A board's group: a table of rows (tab colors) and columns (channels). */
  function boardOf(group) {
    const channels = group.channels ?? Math.max(...group.slots.map((one) => one.channel ?? 1));
    return h('table', { class: 'hw-board' },
      h('thead', {}, h('tr', {}, h('td', {}), Array.from({ length: channels }, (_, at) => h('th', { scope: 'col' }, h('span', { class: 'hw-long' }, 'Channel '), String(at + 1))))),
      h('tbody', {}, group.rows.map((name, row) => h('tr', {},
        h('th', { scope: 'row' }, name),
        Array.from({ length: channels }, (_, at) => {
          const slot = group.slots.find((one) => one.row === row + 1 && one.channel === at + 1);
          return h('td', {}, slot && slotButton(slot));
        })))));
  }

  const listOf = (group) => h('ul', { class: 'hw-slots' }, group.slots.map((slot) => h('li', {}, slotButton(slot))));

  /** The buttons as rows, for the arrow keys: a board's rows across processors, and a list one to a row. */
  function grid(map) {
    if (map.layout !== 'board') return slotsOf(map).map((slot) => [slot.slot]);
    const groups = groupsOf(map);
    const rows = Math.max(...groups.map((group) => group.rows.length));
    return Array.from({ length: rows }, (_, row) => groups.flatMap((group) => group.slots.filter((one) => one.row === row + 1).sort((a, b) => a.channel - b.channel).map((one) => one.slot)));
  }

  maps.addEventListener('keydown', (event) => {
    const map = ctx.data.map;
    const name = event.target.dataset?.slot;
    if (!name || !map) return;
    const rows = grid(map);
    const row = rows.findIndex((one) => one.includes(name));
    const to = row < 0 ? null : move(rows, row, rows[row].indexOf(name), event.key);
    if (to === null) return;
    event.preventDefault();
    buttons.get(rows[to[0]][to[1]])?.focus();
  });

  function chart(slot, map) {
    const now = Date.now();
    const zone = ctx.view.time.zone;
    const bars = barsOf(slot.errors.days, map.limit, now, zone);
    return h('div', { class: 'hw-bars' },
      h('p', { class: 'small muted' }, `Corrected errors each day, ${slot.errors.days.length} days. The dashed line is the limit of ${map.limit} a day.`),
      svg('svg', {
        class: 'chart', viewBox: `0 0 ${BARS.width} ${BARS.height}`, preserveAspectRatio: 'none', role: 'img', 'aria-label': bars.words,
      },
      svg('line', { class: 'grid-line', x1: 0, x2: BARS.width, y1: BARS.height, y2: BARS.height }),
      ...bars.bars.map((bar) => svg('rect', {
        class: bar.over ? 'bar over' : 'bar', x: bar.x, y: bar.y, width: bar.width, height: bar.height,
      })),
      svg('line', { class: 'limit', x1: 0, x2: BARS.width, y1: bars.limitY, y2: bars.limitY })),
      h('div', { class: 'axis' }, h('span', {}, dayLabel(now, slot.errors.days.length - 1, zone)), h('span', {}, `Today, ${slot.errors.today}`)),
      bars.rows.length > 0 && h('details', { 'data-keep': `numbers:${slot.slot}` }, h('summary', { 'data-focus': `numbers:${slot.slot}` }, 'Show the numbers'),
        h('dl', { class: 'rows' }, bars.rows.flatMap(([day, count]) => [h('dt', {}, day), h('dd', {}, String(count))]))));
  }

  function drawPanel() {
    const map = ctx.data.map;
    const slot = chosen === null ? null : slotNamed(chosen);
    panel.hidden = !slot;
    if (!slot) return;
    const state = stateOf(slot, map.limit);
    refill(panel, () => {
      const close = button('Close', () => {
        choose(null);
        buttons.get(slot.slot)?.focus();
      }, 'link small');
      close.setAttribute('data-focus', 'close');
      return [
        h('div', { class: 'hw-slot-about' },
          h('div', { class: 'hw-slot-head' }, h('h3', {}, `Slot ${slot.slot}`), h('span', { class: `st ${state.tone}` }, state.words), close),
          h('dl', { class: 'rows' }, factsOf(slot, map.since).flatMap(([label, value, mono]) => [h('dt', {}, label), h('dd', { class: mono ? 'mono' : null }, value)]))),
        slot.module && slot.errors && chart(slot, map)];
    });
  }

  function choose(name) {
    chosen = name;
    for (const [slot, one] of buttons) one.setAttribute('aria-pressed', String(slot === name));
    if (name !== null) stop(name);
    drawPanel();
  }

  /** The maps, the chosen slot's panel and the advice, drawn from `map`. */
  function parts(map) {
    total.textContent = totalWords(map);
    about.textContent = map.about ?? '';
    buttons.clear();
    fill(maps, groupsOf(map).map((group) => h('section', { class: 'hw-map', 'aria-label': groupTitle(group) },
      h('h3', {}, groupTitle(group)),
      map.layout === 'board' ? boardOf(group) : listOf(group))));
    stop(buttons.has(focused) ? focused : slotsOf(map)[0]?.slot);
    if (chosen !== null && !buttons.has(chosen)) chosen = null;
    drawPanel();
    fill(advice, (map.advice ?? []).map((one) => h('li', { class: one.tone === 'ok' ? 'hw-fine' : 'hw-todo' },
      icon(one.tone === 'ok' ? 'check' : 'warn'),
      h('p', {}, h('span', { class: 'sr-only' }, one.tone === 'ok' ? 'Fine: ' : 'Advice: '), one.words,
        one.problem && [' ', h('a', { class: 'mono small', href: `/help/errors/${encodeURIComponent(one.problem)}`, 'data-focus': `advice:${one.problem}` }, one.problem)]))));
    return [about, maps, panel, advice];
  }

  function draw() {
    const map = ctx.data.map;
    card.head(advicePill(map));
    // The day is part of what shows: the chart's ends are named by it.
    set([map, dayLabel(Date.now(), 0, ctx.view.time.zone)], () => parts(map));
  }

  return { element: card.element, errors: card.errors, draw, choose };
}
