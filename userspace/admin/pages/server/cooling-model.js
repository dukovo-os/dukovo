// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What the Cooling card says, as plain values: the inlet and exhaust air and
// their difference, whether the difference has risen or fallen over the
// 30 days, the fans in words, and the redundancy of the fans. The answer is
// `hardware server --json` (its `cooling`) and, for the trend, the 30-day
// series of the two temperatures.

import { formatCelsius } from '../../lib/chart-model.js';
import { pointsOf } from '../../lib/spark-model.js';
import { fanInfo } from './model.js';

const list = (value) => (Array.isArray(value) ? value : []);

/** A change of the difference over the range that is more than this many degrees is a rise or a fall. */
export const TREND_DEGREES = 2;

/** The chart definition of the inlet and exhaust, as lib/chart-model.js's `modelOf` draws it. */
export const COOLING_CHART = Object.freeze({
  id: 'cooling', name: 'Inlet and exhaust air', short: 'Cooling', now: 'Inlet now', kind: 'celsius', scale: 'peak',
  lines: [{ series: 'inlet', label: 'Inlet' }, { series: 'exhaust', label: 'Exhaust' }],
});

/** The chart's model needs the two series under the chart's own names: `answer` read for `names` (metrics-model.js's `temperatureSeries`) renamed. */
export function renamed(answer, names) {
  const rename = new Map([[names.inlet, 'inlet'], [names.exhaust, 'exhaust']]);
  return list(answer).filter((one) => rename.has(one.series)).map((one) => ({ ...one, series: rename.get(one.series) }));
}

/** The alert limit of the inlet as the chart draws it: `{value, label}`, or null when the machine gives none. */
export const inletLimit = (cooling) => (Number.isFinite(cooling?.inlet_limit) ? { value: cooling.inlet_limit, label: 'Inlet alert' } : null);

/**
 * How the difference of exhaust over inlet moved over the 30 days, `rising`,
 * `falling` or `steady`, from the two series' points (`[[at, value]]`): the
 * mean of the first tenth against the mean of the last tenth, since one day's
 * weather moves the inlet and a blocked airflow moves the difference for
 * good. `steady` for too few points.
 */
export function trendOf(inlet, exhaust) {
  const cold = new Map(pointsOf(inlet).map((point) => [point.at, point.value]));
  const gaps = pointsOf(exhaust).filter((point) => cold.has(point.at)).map((point) => point.value - cold.get(point.at));
  if (gaps.length < 10) return 'steady';
  const tenth = Math.floor(gaps.length / 10);
  const mean = (values) => values.reduce((sum, value) => sum + value, 0) / values.length;
  const change = mean(gaps.slice(-tenth)) - mean(gaps.slice(0, tenth));
  if (change > TREND_DEGREES) return 'rising';
  if (change < -TREND_DEGREES) return 'falling';
  return 'steady';
}

/**
 * The three numbers above the chart, `[{value, note}]`: the inlet, the
 * exhaust and their difference, with the trend named under the last once
 * `trend` is known (null before the 30 days are read). Empty without both.
 */
export function readings(cooling, trend) {
  if (!Number.isFinite(cooling?.inlet) || !Number.isFinite(cooling?.exhaust)) {
    return [cooling?.inlet, cooling?.exhaust].some(Number.isFinite)
      ? [{ value: formatCelsius(cooling.inlet ?? cooling.exhaust), note: Number.isFinite(cooling.inlet) ? 'Inlet' : 'Exhaust' }]
      : [];
  }
  return [
    { value: formatCelsius(cooling.inlet), note: 'Inlet' },
    { value: formatCelsius(cooling.exhaust), note: 'Exhaust' },
    { value: formatCelsius(cooling.exhaust - cooling.inlet), note: trend === null ? 'Difference' : `Difference, ${trend}` },
  ];
}

/** What the page says about the difference, which a blocked path of the air raises. */
export const DIFFERENCE_NOTE = 'A difference that rises over days means the airflow is blocked: a dusty filter, a missing blank or a cable bundle behind the fans.';

/** The fans' pill: `{word, kind}`, or null when the machine does not say. */
export function coolingPill(cooling) {
  return {
    redundant: { word: 'Redundant', kind: 'ok' },
    'not-redundant': { word: 'Not redundant', kind: 'warn' },
    degraded: { word: 'Degraded', kind: 'warn' },
  }[cooling?.fans_redundant] ?? null;
}

/** The fans' redundancy line and how many turn: `{tone, lead, rest}`; null when the machine does not say. */
export function fanLine(cooling) {
  const fans = list(cooling?.fans);
  const turning = fans.filter((fan) => fan.state === 'ok').length;
  const rest = fans.length > 0 ? `${turning} of ${fans.length} turning` : null;
  switch (cooling?.fans_redundant) {
    case 'redundant': return { tone: 'ok', lead: 'Redundant: one fan can fail', rest };
    case 'not-redundant': return { tone: 'warn', lead: 'Not redundant: another fan failing stops the cooling', rest };
    case 'degraded': return { tone: 'warn', lead: 'Degraded: a fan is not well', rest };
    default: return null;
  }
}

/** The fans' table rows: `{name, speed, tone, word}`. */
export const fanRows = (cooling) => list(cooling?.fans).map((fan) => ({ name: fan.name, ...fanInfo(fan) }));

export const showFansWords = (count) => `Show the ${count} fans`;
