// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The Usage card's CPU chart on a machine of two or more processors: a line
// for each, from the series `cpu{socket0}` and on, with the big number still
// that of the whole machine.

/** The CPU chart with a line for each processor when `answer` has two or more of them; any other chart as it is. */
export function bySocket(chart, answer) {
  if (chart.id !== 'cpu') return chart;
  const sockets = (Array.isArray(answer) ? answer : []).map((one) => /^cpu\{socket(\d+)\}$/.exec(one.series)).filter(Boolean)
    .map((found) => Number(found[1])).sort((a, b) => a - b);
  if (sockets.length < 2) return chart;
  return { ...chart, whole: chart.lines[0], lines: sockets.map((socket, at) => ({ series: `cpu{socket${socket}}`, label: `Processor ${at + 1}` })) };
}
