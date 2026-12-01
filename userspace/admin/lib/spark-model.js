// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What a sparkline shows, as plain values: the points of one series over
// 24 hours drawn into a small box, and the words that say the same to a
// screen reader ("PSU 1 output over the last 24 hours: rising from 150 W to
// 312 W"). lib/spark.js draws them. A series answers `[unix seconds,
// value]`; a value the machine could not read is null and is left out.

/** The size of the drawing, in the units of its `viewBox`; the picture is stretched to its cell. */
export const SPARK = Object.freeze({ width: 96, height: 22, pad: 2 });

/** A change smaller than this share of the highest value is a steady line, not a rise or a fall. */
const STEADY_SHARE = 0.03;

/** `[[at, value]]` as `[{at, value}]`, oldest first, without the values that are not numbers. */
export function pointsOf(points) {
  return (Array.isArray(points) ? points : [])
    .filter((point) => Array.isArray(point) && typeof point[1] === 'number' && Number.isFinite(point[1]))
    .map(([at, value]) => ({ at, value }))
    .sort((a, b) => a.at - b.at);
}

/**
 * The polyline for `points` (see `pointsOf`) over the span from `from` to
 * `to` in Unix seconds, in the drawing's units: "0,15 8,15 ...". The lowest
 * value is at the bottom and the highest at the top, so that a line that
 * hardly moves is still a line in the middle: when every value is the same
 * it is drawn flat in the middle. Empty for no point.
 */
export function sparkLine(points, from, to) {
  if (points.length === 0) return '';
  const { width, height, pad } = SPARK;
  const low = Math.min(...points.map((point) => point.value));
  const high = Math.max(...points.map((point) => point.value));
  const round = (number) => String(Math.round(number * 10) / 10);
  return points.map((point) => {
    const across = Math.min(1, Math.max(0, (point.at - from) / (to - from)));
    const up = high === low ? 0.5 : (point.value - low) / (high - low);
    return `${round(across * width)},${round(height - pad - up * (height - 2 * pad))}`;
  }).join(' ');
}

/**
 * What a screen reader says of the series: "Fan 1 over the last 24 hours:
 * rising from 5,400 to 5,520 RPM". `name` is what it measures, `format` writes
 * a value with its unit (lib/chart-model.js's), `words` names the span ("the
 * last 24 hours"). A line that stays within a few percent of its highest
 * value is "steady at" its latest value.
 */
export function sparkWords(name, points, format, words = 'the last 24 hours') {
  const head = `${name} over ${words}`;
  if (points.length === 0) return `${head}: no numbers yet`;
  const first = points[0].value;
  const last = points[points.length - 1].value;
  const high = Math.max(...points.map((point) => point.value));
  const low = Math.min(...points.map((point) => point.value));
  if (high - low <= Math.abs(high) * STEADY_SHARE) return `${head}: steady at ${format(last)}`;
  const trend = last > first ? 'rising' : 'falling';
  return `${head}: ${trend} from ${format(first)} to ${format(last)}`;
}
