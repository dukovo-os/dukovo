// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What the energy bars show, as plain values: the power reading `bmc.watts`
// averaged for each day, written as the energy of the day in kilowatt hours
// (the day's average power times 24 hours), a bar for each of the last days
// with the newest drawn hatched when the day is not over, and the words of a
// label and of the table under "Show the numbers". lib/bars.js draws them.
//
// `metrics.series` answers `[{series, points: [[unix seconds, value]]}]`;
// here each point is one day's average in watts, stamped with any moment of
// that day, so a point is put in the day that `time.midnight` says holds it.

import { pointsOf } from './spark-model.js';

const DAY = 86400;

/** How many days the bars show. */
export const BAR_DAYS = 7;

/** An energy in kilowatt hours with one decimal: "7.6 kWh". */
export const formatKwh = (kwh) => `${(Math.round(kwh * 10) / 10).toFixed(1)} kWh`;

const WEEKDAYS = new Map();

/** The short name of the weekday of `seconds` in `time`'s zone: "Tue". */
function weekday(time, seconds) {
  if (!WEEKDAYS.has(time.zone)) WEEKDAYS.set(time.zone, new Intl.DateTimeFormat('en-US', { weekday: 'short', timeZone: time.zone }));
  return WEEKDAYS.get(time.zone).format(seconds * 1000);
}

/**
 * The model of the bars for `answer` (`metrics.series`) and the series
 * `name`, over the last `days` days that end at `now` in Unix seconds:
 * `{bars: [{at, label, kwh, partial}], highest, empty}`, oldest first. A day
 * with no reading has `kwh` null and no bar. The day of `now` is `partial`:
 * its energy is what the average power gave over the hours that have passed.
 */
export function barsOf(answer, name, { now, time, days = BAR_DAYS }) {
  const found = (Array.isArray(answer) ? answer : []).find((one) => one.series === name);
  const byDay = new Map(pointsOf(found?.points).map((point) => [time.midnight(point.at), point.value]));
  const today = time.midnight(now);
  const bars = [];
  for (let back = days - 1; back >= 0; back -= 1) {
    // Midnight of each day is found from noon of it, which the clocks' changes never move to another day.
    const at = time.midnight(today - back * DAY + DAY / 2);
    const watts = byDay.get(at);
    const partial = at === today;
    let kwh = null;
    if (watts !== undefined) kwh = partial ? (watts * Math.max(0, now - today)) / 3600 / 1000 : (watts * 24) / 1000;
    bars.push({ at, label: partial ? 'Today' : weekday(time, at + DAY / 2), kwh, partial });
  }
  const highest = Math.max(0, ...bars.map((bar) => bar.kwh ?? 0));
  return { bars, highest, empty: bars.every((bar) => bar.kwh === null) };
}

/** The height of a bar as a share of the picture, 0 to 100; the highest bar fills it. */
export const heightOf = (model, bar) => (bar.kwh === null || model.highest === 0 ? 0 : Math.max(2, Math.round((bar.kwh / model.highest) * 100)));

/** The average energy of the whole days of `model` in kilowatt hours, with how many days it is over; null when none has a reading. */
export function dailyAverage(model) {
  const whole = model.bars.filter((bar) => !bar.partial && bar.kwh !== null);
  if (whole.length === 0) return null;
  return { kwh: whole.reduce((sum, bar) => sum + bar.kwh, 0) / whole.length, days: whole.length };
}

/** What a screen reader says of the bars: "Energy a day over the last 7 days: Tue 7.6 kWh, ..., today so far 4.5 kWh". */
export function barsLabel(model) {
  const head = `Energy a day over the last ${model.bars.length} days`;
  if (model.empty) return `${head}: no numbers yet`;
  const parts = model.bars.filter((bar) => bar.kwh !== null).map((bar) => (bar.partial ? `today so far ${formatKwh(bar.kwh)}` : `${bar.label} ${formatKwh(bar.kwh)}`));
  return `${head}: ${parts.join(', ')}`;
}

/** The note under the bars, which says what the hatched bar is and where the energy comes from. */
export const BARS_NOTE = 'Today so far, hatched. Energy is the power reading added up.';

/** The table under "Show the numbers": `{head, rows}`, newest first. */
export function barsTable(model) {
  return {
    head: ['Day', 'Energy'],
    rows: [...model.bars].reverse().filter((bar) => bar.kwh !== null).map((bar) => [bar.partial ? 'Today so far' : bar.label, formatKwh(bar.kwh)]),
  };
}
