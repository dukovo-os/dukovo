// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The Usage card of one container: what it uses of the processor, memory,
// network and disks, now and over the last five minutes, from the follow's
// numbers. The numbers change every 5 seconds and are not announced.

import { fill, h } from '../../dom.js';
import { makeSpark } from '../../lib/spark.js';
import { sparkWords } from '../../lib/spark-model.js';
import { addSample, USAGE_SPAN, usageSeries } from './detail-model.js';
import { binaryWords, percentWords } from './model.js';

const perSecond = (value) => `${binaryWords(value)}/s`;
const latest = (points) => points.at(-1)?.value ?? 0;

// Each chart: the series it draws, what is written beside it, and what a screen reader calls it.
const CHARTS = Object.freeze([
  {
    series: 'cpu', name: 'CPU', format: percentWords, words: (all) => [h('b', {}, percentWords(latest(all.cpu))), ' CPU'],
  },
  {
    series: 'memory',
    name: 'Memory',
    format: binaryWords,
    words: (all, limit) => [h('b', {}, binaryWords(latest(all.memory))), limit ? ` of ${binaryWords(limit)}` : '', ' memory'],
  },
  {
    series: 'netIn', name: 'Network received', format: perSecond, words: (all) => [h('b', {}, perSecond(latest(all.netIn))), ` in · ${perSecond(latest(all.netOut))} out`],
  },
  {
    series: 'read', name: 'Disks read', format: perSecond, words: (all) => [h('b', {}, perSecond(latest(all.read))), ` read · ${perSecond(latest(all.write))} written`],
  },
]);

/** The card: `{element, add(at, row), stop(), setLimit(bytes)}`. `stop` says the numbers have ended and why the card shows none. */
export function makeUsage() {
  let samples = [];
  let limit = null;
  const parts = CHARTS.map((chart) => {
    const label = h('p', {});
    const spark = makeSpark();
    return {
      chart, label, spark, element: h('div', { class: 'ct-spark' }, label, spark.element),
    };
  });
  const grid = h('div', { class: 'ct-sparks', hidden: true }, parts.map((part) => part.element));
  const none = h('p', { class: 'muted' }, 'Waiting for the first numbers…');
  const live = h('span', { class: 'more muted' }, 'last 5 minutes, live');
  const element = h('section', { class: 'card', id: 'usage', 'aria-labelledby': 'usage-h' },
    h('h2', { id: 'usage-h' }, 'Usage', live), none, grid);

  function draw() {
    const all = usageSeries(samples);
    const to = samples.at(-1).at;
    for (const { chart, label, spark } of parts) {
      fill(label, chart.words(all, limit));
      const points = all[chart.series];
      spark.update({
        points, from: to - USAGE_SPAN, to, words: sparkWords(chart.name, points, chart.format, 'the last 5 minutes'),
      });
    }
    grid.hidden = false;
    live.hidden = false;
    none.hidden = true;
  }

  return {
    element,
    add(at, row) {
      samples = addSample(samples, at, row);
      if (samples.length > 0) draw();
    },
    /** A container that is not running uses nothing: the charts go, and `words` say so. */
    stop(words) {
      samples = [];
      grid.hidden = true;
      live.hidden = true;
      none.hidden = false;
      none.textContent = words;
    },
    setLimit(bytes) {
      limit = bytes;
    },
  };
}
