// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The Usage card's CPU chart on a machine of two or more processors: a line
// for each, from the series `cpu{socket0}` and on, with the big number still
// that of the whole machine.

import { modelOf, statOf } from '../../lib/chart-model.js';

/** The CPU chart with a line for each processor when `answer` has two or more of them; any other chart as it is. */
export function bySocket(chart, answer) {
  if (chart.id !== 'cpu') return chart;
  const sockets = (Array.isArray(answer) ? answer : []).map((one) => /^cpu\{socket(\d+)\}$/.exec(one.series)).filter(Boolean)
    .map((found) => Number(found[1])).sort((a, b) => a - b);
  if (sockets.length < 2) return chart;
  return { ...chart, lines: sockets.map((socket, at) => ({ series: `cpu{socket${socket}}`, label: `Processor ${at + 1}` })) };
}

/** Draws `chart` from `answer` into `drawn` (lib/chart.js's), with a line for each processor where there are several. */
export function drawUsage(drawn, chart, answer, options, time) {
  const lines = bySocket(chart, answer);
  drawn.update(modelOf(lines, answer, options), time);
  if (lines === chart) return;
  // Lines that are parts of one series would add up to more than the machine's use.
  const words = statOf(modelOf(chart, answer, options), time);
  const [value, note] = drawn.element.querySelector('.stat').children;
  value.textContent = words.value;
  note.textContent = words.note;
}
