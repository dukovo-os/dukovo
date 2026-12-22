// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The Processors card: a panel for each processor with its figures, the
// charts of its use, power and temperature over the range chosen for all of
// them, and its facts. The page reads it for a machine with two or more
// processors or a BMC, and this file with the first answer.

import { fill, h, sheet } from '../../dom.js';
import { makeChart } from '../../lib/chart.js';
import { modelOf } from '../../lib/chart-model.js';
import { rangeControl } from '../../lib/range-control.js';
import { usageDue } from '../overview/refresh.js';
import { makeCard } from './cards.js';
import {
  chartsOf, chartsPath, DEFAULT_RANGE, factsOf, figuresOf, headWords, listOf, NOT_READ, rangeOf, RANGES,
} from './processors-model.js';

/** The card, drawn from `ctx` (see page.js). Gives `{element, draw}`. */
export function makeProcessors(ctx) {
  sheet('/boards.css');
  sheet('/pages/hardware/parts.css');
  const card = makeCard('processors', 'Processors');
  card.element.classList.add('hw-wide');
  let range = DEFAULT_RANGE;
  let latest = 0;
  let readAt = -Infinity;
  const panels = new Map();
  const grid = h('div', { class: 'hw-cpus' });
  const control = rangeControl(range, (id) => {
    range = id;
    readSeries();
  }, RANGES);
  card.body.append(h('div', { class: 'hw-unit' }, control), grid);

  /** A panel is made once, so that an open table of numbers stays open. */
  function panelOf(processor) {
    let panel = panels.get(processor.processor);
    if (panel) return panel;
    const title = h('h3', { id: `processor-${processor.processor}-h` }, `Processor ${processor.processor}`);
    const head = h('p', { class: 'muted' });
    const figures = h('div', { class: 'hw-figures' });
    const charts = chartsOf(processor).map((one) => (one.absent
      ? { ...one, element: h('div', {}, h('h4', {}, one.title), h('p', { class: 'muted small' }, one.absent)) }
      : { ...one, drawn: makeChart(one.chart.id, { limitClass: 'limit' }) }));
    const facts = h('dl', { class: 'rows' });
    const element = h('section', { class: 'hw-cpu', 'aria-labelledby': title.id },
      h('div', { class: 'hw-cpu-head' }, title, head), figures,
      charts.map((one) => one.element ?? h('div', {}, h('h4', {}, one.title), one.drawn.element)), facts);
    panel = {
      element, head, figures, charts, facts,
    };
    panels.set(processor.processor, panel);
    return panel;
  }

  function draw() {
    const answer = ctx.data.processors;
    const list = listOf(answer);
    if (answer === undefined || list.length === 0) {
      fill(grid, h('p', {}, NOT_READ));
      return;
    }
    const drawn = list.map((processor) => {
      const panel = panelOf(processor);
      panel.head.textContent = headWords(processor);
      fill(panel.figures, figuresOf(processor).map((one) => h('p', {}, h('b', {}, one.value), h('span', { class: 'muted small' }, one.label))));
      fill(panel.facts, factsOf(processor).flatMap(([label, value]) => [h('dt', {}, label), h('dd', { class: label === 'Microcode' ? 'mono' : null }, value)]));
      return panel.element;
    });
    if (drawn.some((element) => element.parentNode !== grid) || grid.children.length !== drawn.length) fill(grid, drawn);
    if (usageDue(readAt, Date.now(), range)) readSeries();
  }

  /** Reads the series of every processor over the range; only the last read to ask is drawn. */
  async function readSeries() {
    const chosen = rangeOf(range);
    const path = chartsPath(ctx.data.processors, chosen);
    if (path === null) return;
    readAt = Date.now();
    latest += 1;
    const mine = latest;
    const answer = await ctx.view.api.get(path).catch(() => null);
    if (mine !== latest || ctx.view.signal.aborted) return;
    const now = Math.floor(Date.now() / 1000);
    for (const panel of panels.values()) {
      for (const one of panel.charts) {
        if (one.drawn) one.drawn.update(modelOf(one.chart, answer, { range: chosen, now, limit: one.limit }), ctx.view.time);
      }
    }
  }

  return { element: card.element, errors: card.errors, draw };
}
