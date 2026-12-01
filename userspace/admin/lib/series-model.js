// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The read of `metrics.series` (`metrics show NAME... --since 24h --every
// 5m`), as plain values: the address that asks for exactly the series a page
// draws, in the words the route takes. The answer is `[{series, points:
// [[unix seconds, value]]}]`, the same as `metrics.usage` gives.

/** The route of the read. */
export const SERIES_ROUTE = '/api/1/metrics/series';

const UNITS = [['d', 86400], ['h', 3600], ['m', 60], ['s', 1]];

/**
 * The words the route takes for a length of `seconds`: the largest unit that
 * holds it whole, but a day only for more than two ("24h", "7d", "5m", "15m").
 */
export function lengthWords(seconds) {
  for (const [unit, size] of UNITS) {
    if (seconds % size === 0 && seconds / size >= 1 && (unit !== 'd' || seconds > 2 * 86400)) return `${seconds / size}${unit}`;
  }
  return `${seconds}s`;
}

/** The address that reads `names` (a list of series names) since `since` ago, a point every `every`: both are words from `lengthWords`. */
export function seriesPath(names, since, every) {
  const wanted = names.map((name) => `series=${encodeURIComponent(name)}`).join('&');
  return `${SERIES_ROUTE}?${wanted}&since=${since}&every=${every}`;
}

/** The points of the series `name` in `answer` as `[[at, value]]`, or an empty list when it has none. */
export function pointsFor(answer, name) {
  const found = (Array.isArray(answer) ? answer : []).find((one) => one.series === name);
  return Array.isArray(found?.points) ? found.points : [];
}
