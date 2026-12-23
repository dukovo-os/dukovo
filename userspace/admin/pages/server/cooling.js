// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The Cooling card: the inlet and exhaust air and their difference with its
// trend, the two over 24 hours or 30 days with the inlet's alert limit, the
// fans with a sparkline each, and whether the fans are redundant. What each
// says is cooling-model.js's; the numbers are the snapshot's and the metrics
// the page reads.

import { fill, h } from '../../dom.js';
import { stable } from '../../lib/redraw.js';
import { makeChart } from '../../lib/chart.js';
import { modelOf } from '../../lib/chart-model.js';
import { pointsFor } from '../../lib/series-model.js';
import { makeSpark } from '../../lib/spark.js';
import { pointsOf, sparkWords } from '../../lib/spark-model.js';
import { makeCard, rangeControl, stateLine } from './cards.js';
import {
  COOLING_CHART, coolingPill, DIFFERENCE_NOTE, fanLine, fanRows, inletLimit, readings, renamed, showFansWords, trendOf,
} from './cooling-model.js';
import { fanSeries, rangeOf, RANGES, temperatureSeries } from './metrics-model.js';

/** The card, drawn from `ctx` (see page.js). Gives `{element, errors, draw}`. */
export function makeCooling(ctx) {
  const { view } = ctx;
  const card = makeCard('cooling', 'Cooling');
  const chart = makeChart('cooling', { stat: false, limitClass: 'sv-limit' });
  const sparks = new Map();
  const stats = h('div', { class: 'sv-stats' });
  const axis = h('div', { class: 'axis' });
  const range = rangeControl('Range', RANGES, ctx.state.coolingRange, (id) => ctx.setCoolingRange(id));
  const fans = h('div', {});
  const setFans = stable(fans);
  const line = h('div', {});
  // The fans are listed open, and closed on a phone, where the list is long; the person's own choice after that is kept.
  let fansOpen = globalThis.matchMedia?.('(max-width: 480px)').matches !== true;
  const left = h('div', { class: 'sv-cool-left' }, h('div', { class: 'sv-statrow' }, stats, range), chart.element, axis, h('p', { class: 'small muted' }, DIFFERENCE_NOTE));
  const right = h('div', { class: 'sv-cool-right' }, fans, line);

  function drawFans(cooling, now) {
    const rows = fanRows(cooling);
    if (rows.length === 0) {
      setFans([rows], () => h('p', { class: 'muted' }, 'The BMC lists no fans.'));
      return;
    }
    // The sparklines are kept from draw to draw and take their new numbers where they stand.
    rows.forEach((row, at) => {
      if (!sparks.has(row.name)) sparks.set(row.name, makeSpark());
      const points = pointsOf(pointsFor(ctx.data.series.sparks, fanSeries(cooling.fans[at])));
      sparks.get(row.name).update({ points, from: now - 86400, to: now, words: sparkWords(row.name, points, (value) => `${Math.round(value).toLocaleString('en-US')} RPM`) });
    });
    setFans([rows], () => {
      const table = h('div', { class: 'tbl-box' }, h('table', { class: 'tbl stack' },
        h('caption', { class: 'sr-only' }, 'Fans'),
        h('thead', {}, h('tr', {}, ['Fan', 'Speed', '24 h', 'State'].map((name, at) => h('th', { scope: 'col', class: at === 1 ? 'num' : null }, name)))),
        h('tbody', {}, rows.map((row) => h('tr', {},
          h('td', { 'data-label': 'Fan' }, row.name),
          h('td', { 'data-label': 'Speed', class: 'num' }, row.speed),
          h('td', { 'data-label': '24 h' }, sparks.get(row.name).element),
          h('td', { 'data-label': 'State' }, h('span', { class: `st ${row.tone}` }, row.word)))))));
      const details = h('details', { class: 'sv-details sv-fans', open: fansOpen }, h('summary', { 'data-focus': 'fans' }, showFansWords(rows.length)), table);
      details.addEventListener('toggle', () => { fansOpen = details.open === true || details.hasAttribute('open'); });
      return details;
    });
  }

  function draw() {
    const { server } = ctx.data;
    const { cooling } = server;
    card.head(coolingPill(cooling));
    const now = Math.floor(Date.now() / 1000);
    const names = temperatureSeries(cooling);
    const answer = renamed(ctx.data.series.temps, names);
    const span = rangeOf(ctx.state.coolingRange);
    const trend = ctx.state.coolingRange === '30d' && answer.length > 0
      ? trendOf(...['inlet', 'exhaust'].map((name) => (answer.find((one) => one.series === name)?.points ?? [])))
      : null;
    const numbers = readings(cooling, trend);
    if (numbers.length === 0 && cooling.fans.length === 0) {
      fill(card.body, h('p', { class: 'muted' }, 'This BMC tells nothing of the air or the fans.'));
      return;
    }
    fill(stats, numbers.map((one) => h('div', { class: 'stat' }, h('b', {}, one.value), h('span', {}, one.note))));
    chart.update(modelOf(COOLING_CHART, answer, { range: span, now, limit: inletLimit(cooling) }), view.time);
    fill(axis, h('span', {}, view.time.when(now - span.span)), h('span', {}, 'Now'));
    drawFans(cooling, now);
    const redundancy = fanLine(cooling);
    fill(line, redundancy && stateLine(redundancy.tone, redundancy.lead, redundancy.rest));
    if (!card.body.contains(left)) fill(card.body, h('div', { class: 'sv-cooling' }, numbers.length > 0 && left, right));
  }

  return { element: card.element, errors: card.errors, draw };
}
