// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The Power card: the power now and its line over 24 hours or 30 days, the
// energy of each day as bars, what the energy costs at the person's rate,
// the supplies with a sparkline each, whether they are redundant, the power
// cap and the voltages. The numbers are the snapshot's (`hardware server`),
// the metrics the page reads for what it draws, and, for the cap's dialog,
// `bmc power`. What each says is power-model.js's.

import { fill, h } from '../../dom.js';
import { stable } from '../../lib/redraw.js';
import { barsOf, dailyAverage } from '../../lib/bars-model.js';
import { makeBars } from '../../lib/bars.js';
import { makeChart } from '../../lib/chart.js';
import { formatWatts, modelOf } from '../../lib/chart-model.js';
import { makeSpark } from '../../lib/spark.js';
import { pointsOf, sparkWords } from '../../lib/spark-model.js';
import { pointsFor } from '../../lib/series-model.js';
import { openFormDialog } from '../../lib/form-dialog.js';
import {
  banner, button, closingButton, makeCard, rangeControl, stateLine, textField,
} from './cards.js';
import { rangeOf, RANGES, supplySeries } from './metrics-model.js';
import {
  CAP_LEAD, CAP_LIMITS, capAction, capWords, checkCap, checkRate, costOf, firstOfMonth, monthSoFar, nowWords, POWER_CHART, redundancyLine, redundancyPill, showVoltagesWords,
  sourceWords, supplyRows, voltageRows,
} from './power-model.js';

const WORDS = {
  cap: { unlock: 'set the power cap', running: 'Setting the power cap', busy: 'Setting…', done: 'The power cap is set.' },
  capOff: { unlock: 'turn the power cap off', running: 'Turning the power cap off', busy: 'Turning off…', done: 'The power cap is off.' },
  rate: { unlock: 'set the electricity rate', running: 'Setting the rate', busy: 'Setting…', done: 'The rate is set.' },
  rateOff: { unlock: 'remove the electricity rate', running: 'Removing the rate', busy: 'Removing…', done: 'The rate is removed.' },
};

/** The card, drawn from `ctx` (see page.js). Gives `{element, errors, draw}`. */
export function makePower(ctx) {
  const { view } = ctx;
  const card = makeCard('power', 'Power');
  const chart = makeChart('power', { stat: false });
  const bars = makeBars('energy');
  const sparks = new Map();
  const big = h('b', {});
  const note = h('span', {});
  const peak = h('p', { class: 'small' });
  const axis = h('div', { class: 'axis' });
  const range = rangeControl('Range', RANGES, ctx.state.powerRange, (id) => ctx.setPowerRange(id));
  const trend = h('div', { class: 'sv-trend' },
    h('div', { class: 'sv-statrow' }, h('div', { class: 'stat' }, big, note), range), chart.element, axis, peak);
  const energy = h('div', { class: 'sv-energy' }, h('div', { class: 'stat' }, h('b', { class: 'sv-kwh' }), h('span', {})), bars.element);
  const cost = h('div', { class: 'sv-cost' });
  const supplies = h('div', { class: 'tbl-box' });
  const lines = h('div', { class: 'sv-lines' });
  const voltages = h('details', { class: 'sv-details' });
  const setCost = stable(cost);
  const setSupplies = stable(supplies);
  const setLines = stable(lines);
  const setVoltages = stable(voltages);

  function sparkFor(supply) {
    if (!sparks.has(supply.name)) sparks.set(supply.name, makeSpark());
    return sparks.get(supply.name);
  }

  function drawTrend(server, now) {
    const span = rangeOf(ctx.state.powerRange);
    const model = modelOf(POWER_CHART, ctx.data.series.power, { range: span, now });
    chart.update(model, view.time);
    big.textContent = nowWords(server.power) ?? '–';
    note.textContent = sourceWords(server.power);
    const [line] = model.lines;
    fill(peak, line.summary.count === 0 ? 'No numbers of the power yet.' : [
      h('span', { class: 'muted' }, 'Peak'), ` ${formatWatts(line.summary.peak.value)} at ${view.time.when(line.summary.peak.at)} · `, h('span', { class: 'muted' }, 'Average'), ` ${formatWatts(line.summary.average)}`]);
    fill(axis, h('span', {}, view.time.when(now - span.span)), h('span', {}, 'Now'));
  }

  function drawEnergy(server, now) {
    const model = barsOf(ctx.data.series.energy, 'bmc.watts', { now, time: view.time });
    bars.update(model);
    const daily = dailyAverage(model);
    const [value, words] = energy.querySelector('.stat').children;
    value.textContent = daily ? `${(Math.round(daily.kwh * 10) / 10).toFixed(1)} kWh` : '–';
    words.textContent = daily ? `A day, on average over the last ${daily.days} full ${daily.days === 1 ? 'day' : 'days'}` : 'No energy numbers yet';
    return { model, daily };
  }

  function drawCost(server, { model, daily }, now) {
    const rate = server.machine?.rate ?? null;
    const month = barsOf(ctx.data.series.energy, 'bmc.watts', { now, time: view.time, days: 31 }).bars;
    const kept = rate && daily ? costOf(rate, daily, monthSoFar(month, firstOfMonth(now, view.time))) : null;
    const change = () => ctx.admin && button(rate ? 'Change the rate' : 'Set the rate', () => openRate(), 'link small', 'rate');
    if (kept === null) {
      setCost([Boolean(rate)], () => [h('p', { class: 'muted' }, rate ? 'The cost comes once there are numbers of the energy.' : 'No electricity rate is set, so the cost is not told.'), change()]);
      return;
    }
    setCost([Boolean(rate), kept], () => [
      h('div', { class: 'stat' }, h('b', {}, kept.day), h('span', {}, kept.rate)),
      h('dl', { class: 'rows' },
        kept.soFar && [h('dt', {}, 'This month so far'), h('dd', {}, kept.soFar)],
        h('dt', {}, 'A month'), h('dd', {}, kept.month),
        h('dt', {}, 'A year'), h('dd', {}, kept.year)),
      change()]);
  }

  function drawSupplies(server, now) {
    const rows = supplyRows(server);
    if (rows.length === 0) {
      setSupplies([rows], () => h('p', { class: 'muted sv-pad' }, 'The BMC lists no power supplies.'));
      return;
    }
    const names = new Map(server.supplies.map((one) => [one.name, supplySeries(one)]));
    // The sparklines are kept from draw to draw and take their new numbers where they stand.
    for (const row of rows) {
      const series = names.get(row.name);
      if (!series) continue;
      const points = pointsOf(pointsFor(ctx.data.series.sparks, series));
      sparkFor(row).update({ points, from: now - 86400, to: now, words: sparkWords(`${row.name} output`, points, formatWatts) });
    }
    setSupplies([rows, [...names]], () => h('table', { class: 'tbl stack' },
      h('caption', { class: 'sr-only' }, 'Power supplies'),
      h('thead', {}, h('tr', {}, ['Supply', 'State', 'Input', 'Output now', '24 h'].map((name) => h('th', { scope: 'col' }, name)))),
      h('tbody', {}, rows.map((row) => {
        const spark = names.get(row.name) ? sparkFor(row) : null;
        return h('tr', {},
          h('td', { 'data-label': 'Supply' }, h('b', {}, row.name)),
          h('td', { 'data-label': 'State' }, h('span', { class: `st ${row.info.tone}` }, row.info.word), row.advice && h('small', {}, row.advice)),
          h('td', { 'data-label': 'Input' }, row.input),
          h('td', { 'data-label': 'Output now' }, row.output),
          h('td', { 'data-label': '24 h' }, spark ? spark.element : ''));
      }))));
  }

  function drawLines(server) {
    const line = redundancyLine(server);
    const cap = capWords(server.power?.cap ?? null);
    setLines([line, server.power ? cap.line : null], () => [
      line && (line.tone === 'ok' ? stateLine('ok', line.lead, line.rest) : banner('warn', line.lead, line.rest)),
      server.power && h('div', { class: 'sv-capline' },
        h('span', {}, cap.line), h('span', { class: 'small muted' }, CAP_LEAD),
        ctx.admin && button('Set a power cap…', () => openCap(), 'small', 'cap'))]);
    const rows = voltageRows(server);
    voltages.hidden = rows.length === 0;
    setVoltages([rows], () => [
      h('summary', { 'data-focus': 'voltages' }, showVoltagesWords(rows.length)),
      h('ul', {}, rows.map((row) => h('li', {}, h('b', {}, row.name), ' · ', row.tone ? h('span', { class: `st ${row.tone}` }, row.words) : row.words)))]);
  }

  function draw() {
    const { server } = ctx.data;
    card.head(redundancyPill(server));
    const now = Math.floor(Date.now() / 1000);
    if (!server.power && server.supplies.length === 0) {
      fill(card.body, h('p', { class: 'muted' }, 'This BMC tells nothing of the power: it has no power reading and lists no supplies.'));
      return;
    }
    if (!card.body.contains(trend)) {
      fill(card.body, h('div', { class: 'sv-power' }, server.power && trend, server.power && energy, server.power && cost), supplies, lines, voltages);
    }
    if (server.power) {
      drawTrend(server, now);
      drawCost(server, drawEnergy(server, now), now);
    }
    drawSupplies(server, now);
    drawLines(server);
  }

  async function openCap() {
    const cap = ctx.data.server.power?.cap ?? null;
    const field = textField('Cap, in watts', { hint: CAP_LIMITS, value: Number.isFinite(cap?.watts) ? String(cap.watts) : '', inputmode: 'numeric' });
    const action = capAction(ctx.data.bmcPower?.cap);
    // Left out, the action's watts mean no limit: the cap is turned off.
    const off = capWords(cap).active && closingButton('Turn the cap off', async (one) => (await ctx.change('hardware.power-cap', {}, {
      button: one, where: { slot: card.errors }, words: WORDS.capOff,
    })).ok);
    await openFormDialog(view, {
      title: 'Set a power cap',
      icon: 'power',
      lead: [CAP_LEAD, action].filter(Boolean),
      fields: [field.element, off],
      label: 'Set the cap',
      command: () => {
        const found = checkCap(field.input.value);
        return found.error ? null : { action: 'hardware.power-cap', args: { watts: found.watts } };
      },
      submit: async (one, slot) => {
        const found = checkCap(field.input.value);
        if (found.error) {
          field.fail(found.error);
          return false;
        }
        return (await ctx.change('hardware.power-cap', { watts: found.watts }, { button: one, where: { slot }, words: WORDS.cap })).ok;
      },
    });
  }

  async function openRate() {
    const rate = ctx.data.server.machine?.rate ?? null;
    const amount = textField('Price of a kilowatt hour', { hint: 'What the electricity company charges, such as 0.25.', value: rate ? String(rate.per_kwh) : '', inputmode: 'decimal' });
    const currency = textField('Currency', { hint: 'Three letters, such as EUR or USD.', value: rate?.currency ?? '' });
    const remove = rate && closingButton('Remove the rate', async (one) => (await ctx.change('hardware.server-rate', {}, {
      button: one, where: { slot: card.errors }, words: WORDS.rateOff,
    })).ok);
    await openFormDialog(view, {
      title: 'Set the electricity rate',
      icon: 'info',
      lead: 'The cost on this card is the energy of a day times this price. The console keeps the rate on this machine.',
      fields: [amount.element, currency.element, remove],
      label: 'Set the rate',
      command: () => {
        const found = checkRate(amount.input.value, currency.input.value);
        return found.error ? null : { action: 'hardware.server-rate', args: { per_kwh: found.per_kwh, currency: found.currency } };
      },
      submit: async (one, slot) => {
        const found = checkRate(amount.input.value, currency.input.value);
        if (found.error) {
          (found.field === 'currency' ? currency : amount).fail(found.error);
          return false;
        }
        return (await ctx.change('hardware.server-rate', { per_kwh: found.per_kwh, currency: found.currency }, { button: one, where: { slot }, words: WORDS.rate })).ok;
      },
    });
  }

  return {
    element: card.element, errors: card.errors, draw, openCap, openRate,
  };
}
