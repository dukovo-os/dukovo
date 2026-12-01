// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The chart kinds the Server page adds: the series route's words, the 24 hour
// sparkline, the energy bars, and what lib/chart-model.js gained for them (the
// watts and degrees formats, and a limit line).

import assert from 'node:assert/strict';
import test from 'node:test';

import {
  FORMATS, formatCelsius, formatWatts, labelOf, modelOf, rangeOf, yOf,
} from '../lib/chart-model.js';
import {
  BAR_DAYS, barsLabel, barsOf, barsTable, dailyAverage, formatKwh, heightOf,
} from '../lib/bars-model.js';
import { makeBars } from '../lib/bars.js';
import {
  lengthWords, pointsFor, seriesPath, SERIES_ROUTE,
} from '../lib/series-model.js';
import { makeSpark } from '../lib/spark.js';
import {
  pointsOf, SPARK, sparkLine, sparkWords,
} from '../lib/spark-model.js';
import { usePage } from './fake-dom.mjs';
import { NOW_SECONDS, series, time } from './server-fixtures.mjs';

test('a length is the largest unit that holds it whole, and a day only past two days', () => {
  assert.equal(lengthWords(300), '5m');
  assert.equal(lengthWords(900), '15m');
  assert.equal(lengthWords(86_400), '24h');
  assert.equal(lengthWords(172_800), '48h');
  assert.equal(lengthWords(7 * 86_400), '7d');
  assert.equal(lengthWords(31 * 86_400), '31d');
  assert.equal(lengthWords(90), '90s');
});

test('the series read asks for each name, encoded, with its span and step', () => {
  assert.equal(seriesPath(['bmc.watts'], '24h', '5m'), `${SERIES_ROUTE}?series=bmc.watts&since=24h&every=5m`);
  assert.equal(seriesPath(['bmc.temp{Inlet Temp}', 'b'], '7d', '1h'), `${SERIES_ROUTE}?series=bmc.temp%7BInlet%20Temp%7D&series=b&since=7d&every=1h`);
});

test('the points of one series come out of an answer, and an answer that is not a list has none', () => {
  const answer = [{ series: 'a', points: [[1, 2]] }, { series: 'b', points: 'no' }];
  assert.deepEqual(pointsFor(answer, 'a'), [[1, 2]]);
  assert.deepEqual(pointsFor(answer, 'b'), []);
  assert.deepEqual(pointsFor(answer, 'c'), []);
  assert.deepEqual(pointsFor(null, 'a'), []);
});

test('watts and degrees are written as a person reads them', () => {
  assert.equal(formatWatts(312), '312 W');
  assert.equal(formatWatts(1240), '1,240 W');
  assert.equal(formatCelsius(23), '23 °C');
  assert.equal(formatCelsius(23.46), '23 °C');
  assert.equal(formatCelsius(4.46), '4.5 °C');
  assert.equal(FORMATS.watts, formatWatts);
  assert.equal(FORMATS.celsius, formatCelsius);
});

test('a limit stretches the chart to hold it, is placed on the same scale as the points and is named in the label', () => {
  const chart = { id: 'cooling', name: 'Cooling', short: 'Cooling', kind: 'celsius', scale: 'peak', lines: [{ series: 'bmc.temp{Inlet Temp}', label: 'Inlet' }] };
  const answer = [{ series: 'bmc.temp{Inlet Temp}', points: [[NOW_SECONDS - 600, 22], [NOW_SECONDS - 300, 24], [NOW_SECONDS, 23]] }];
  const range = rangeOf('1h');
  const plain = modelOf(chart, answer, { range, now: NOW_SECONDS });
  assert.equal(plain.limit, null);
  assert.ok(plain.ceiling < 30);
  const limited = modelOf(chart, answer, { range, now: NOW_SECONDS, limit: { value: 42, label: 'Inlet alert' } });
  assert.deepEqual(limited.limit, { value: 42, label: 'Inlet alert' });
  assert.ok(limited.ceiling >= 42 * 1.1 - 1e-9, 'the limit is inside the picture');
  assert.ok(yOf(limited, 42) < yOf(limited, 24), 'a higher value is drawn higher');
  assert.match(labelOf(limited, time), /; inlet alert 42 °C$/);
  assert.doesNotMatch(labelOf(plain, time), /alert/);
});

test('the sparkline keeps the numbers, scales them into its box and leaves a point that is not a number out', () => {
  assert.deepEqual(pointsOf([[1, 2], [2, 'x'], [3, 4], null, [5]]), [{ at: 1, value: 2 }, { at: 3, value: 4 }]);
  assert.deepEqual(pointsOf(undefined), []);
  const line = sparkLine([{ at: 0, value: 0 }, { at: 10, value: 10 }], 0, 10);
  const [first, last] = line.split(' ').map((pair) => pair.split(',').map(Number));
  assert.equal(first[0], 0, 'the span starts at the left edge');
  assert.equal(last[0], SPARK.width);
  assert.ok(first[1] > last[1], 'a larger value is higher up the box');
  assert.equal(sparkLine([], 0, 10), '');
});

test('the words of a sparkline say whether the numbers rose, fell or stayed, and say so when there are none', () => {
  const at = (...values) => pointsOf(values.map((value, index) => [index, value]));
  const rpm = (value) => `${value} rpm`;
  assert.equal(sparkWords('Fan 1', at(100, 100, 100), rpm), 'Fan 1 over the last 24 hours: steady at 100 rpm');
  assert.match(sparkWords('Fan 1', at(100, 150, 200), rpm), /rising from 100 rpm to 200 rpm/);
  assert.match(sparkWords('Fan 1', at(200, 150, 100), rpm), /falling from 200 rpm to 100 rpm/);
  assert.equal(sparkWords('Fan 1', [], rpm), 'Fan 1 over the last 24 hours: no numbers yet');
});

test('the sparkline is hidden from a screen reader until it has a line and words', (context) => {
  usePage(context);
  const spark = makeSpark();
  assert.equal(spark.element.getAttribute('aria-hidden'), 'true');
  spark.update({ points: pointsOf([[0, 1], [10, 2]]), from: 0, to: 10, words: 'Fan 1 over the last 24 hours: rising' });
  assert.equal(spark.element.getAttribute('role'), 'img');
  assert.equal(spark.element.getAttribute('aria-label'), 'Fan 1 over the last 24 hours: rising');
  assert.equal(spark.element.getAttribute('aria-hidden'), null);
  assert.equal(spark.element.children.length, 1);
  assert.ok(spark.element.children[0].getAttribute('points').length > 0);
});

test('energy bars: a day is the day\'s average power times 24 hours, and today is part of one, as far as it has gone', () => {
  const bars = barsOf(series(['bmc.watts'], 31 * 86_400, '1d'), 'bmc.watts', { now: NOW_SECONDS, time });
  assert.equal(bars.bars.length, BAR_DAYS);
  assert.deepEqual(bars.bars.map((bar) => bar.partial), [false, false, false, false, false, false, true]);
  assert.equal(formatKwh(bars.bars[0].kwh), '7.6 kWh');
  assert.ok(bars.bars[6].kwh < bars.bars[5].kwh, 'today so far is less than a whole day');
  assert.deepEqual(bars.bars.map((bar) => bar.label), ['Tue', 'Wed', 'Thu', 'Fri', 'Sat', 'Sun', 'Today']);
  assert.equal(bars.empty, false);
});

test('energy bars: the daily average is of whole days only, and the heights are scaled to the highest', () => {
  const bars = barsOf(series(['bmc.watts'], 31 * 86_400, '1d'), 'bmc.watts', { now: NOW_SECONDS, time });
  const average = dailyAverage(bars);
  assert.equal(average.days, 6);
  assert.ok(Math.abs(average.kwh - 7.552) < 0.001);
  assert.equal(heightOf(bars, bars.bars[3]), 100, 'the highest day fills the picture');
  assert.ok(heightOf(bars, bars.bars[4]) < 100);
});

test('energy bars: their words and numbers carry what the picture shows, and no history is an empty chart', () => {
  const bars = barsOf(series(['bmc.watts'], 31 * 86_400, '1d'), 'bmc.watts', { now: NOW_SECONDS, time });
  assert.equal(barsLabel(bars), 'Energy a day over the last 7 days: Tue 7.6 kWh, Wed 7.7 kWh, Thu 7.5 kWh, Fri 7.8 kWh, Sat 7.4 kWh, Sun 7.3 kWh, today so far 4.5 kWh');
  const table = barsTable(bars);
  assert.deepEqual(table.head, ['Day', 'Energy']);
  assert.deepEqual(table.rows[0], ['Today so far', '4.5 kWh']);
  assert.equal(table.rows.length, 7);
  const none = barsOf([], 'bmc.watts', { now: NOW_SECONDS, time });
  assert.equal(none.empty, true);
  assert.equal(none.bars.length, BAR_DAYS);
});

test('the bars are one picture with words, hatch the unfinished day, and show the numbers when asked', (context) => {
  usePage(context);
  const bars = makeBars('energy');
  const model = barsOf(series(['bmc.watts'], 31 * 86_400, '1d'), 'bmc.watts', { now: NOW_SECONDS, time });
  bars.update(barsOf([], 'bmc.watts', { now: NOW_SECONDS, time }));
  assert.equal(bars.element.querySelector('.bars').hidden, true, 'no history, no picture');
  bars.update(model);
  const frame = bars.element.querySelector('.bars');
  assert.equal(frame.hidden, false);
  assert.equal(frame.getAttribute('role'), 'img');
  assert.match(frame.getAttribute('aria-label'), /^Energy a day over the last 7 days/);
  const rects = bars.element.querySelectorAll('rect');
  assert.equal(rects.length, 7);
  assert.equal(rects.filter((rect) => rect.getAttribute('class') === 'bar partial').length, 1);
  assert.match(rects.at(-1).getAttribute('fill'), /^url\(#hatch-energy/);
  assert.equal(bars.element.querySelector('.bars-values').getAttribute('aria-hidden'), 'true');
  const toggle = bars.element.querySelector('button');
  assert.equal(toggle.textContent, 'Show the numbers');
  toggle.click();
  assert.equal(toggle.textContent, 'Hide the numbers');
  assert.equal(toggle.getAttribute('aria-expanded'), 'true');
  assert.equal(bars.element.querySelector('.numbers').hidden, false);
  assert.equal(bars.element.querySelectorAll('tbody tr').length, 7);
});
