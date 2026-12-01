// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What the Server page reads of the metrics, and the ranges its two line
// charts offer: power over 24 hours or 30 days, inlet and exhaust over the
// same, the energy of the last days, and a sparkline for each fan and each
// supply over 24 hours (design 8, "Metrics reads"). Series names are the ones
// metricsd keeps for the BMC: `bmc.watts`, `bmc.temp{NAME}`, `bmc.fan{NAME}`
// and `bmc.power{NAME}`.

import { lengthWords, seriesPath } from '../../lib/series-model.js';

/** The ranges of the two line charts: the chart's words (as lib/chart-model.js's) and the route's. */
export const RANGES = Object.freeze([
  { id: '24h', label: '24 h', words: 'the last 24 hours', span: 86400, every: 300 },
  { id: '30d', label: '30 days', words: 'the last 30 days', span: 30 * 86400, every: 3600 },
]);

/** The range with the word `id`; the first for any other word. */
export const rangeOf = (id) => RANGES.find((range) => range.id === id) ?? RANGES[0];

/** How many days of energy are read: a month and a day, for the month's sum so far and the last seven bars. */
export const ENERGY_DAYS = 31;

/** The step of a sparkline's points, in seconds: a point every 15 minutes over 24 hours. */
export const SPARK_EVERY = 900;

/** The series that holds the power: the BMC's reading, where it has DCMI. */
export const WATTS = 'bmc.watts';

const DAY = 86400;

/** The series names of the chart of inlet and exhaust: the sensor the answer names, else the names Dell's BMC gives. */
export function temperatureSeries(cooling) {
  return {
    inlet: `bmc.temp{${cooling?.inlet_sensor ?? 'Inlet Temp'}}`,
    exhaust: `bmc.temp{${cooling?.exhaust_sensor ?? 'Exhaust Temp'}}`,
  };
}

/** The series of a fan's sparkline: the fan's name, as the sensor is. */
export const fanSeries = (fan) => `bmc.fan{${fan.series ?? fan.name}}`;

/** The series of a supply's sparkline: its output sensor, when the answer names one; else none. */
export const supplySeries = (supply) => (typeof supply.series === 'string' ? `bmc.power{${supply.series}}` : null);

/** The address that reads the power chart for `range`. */
export const powerPath = (range) => seriesPath([WATTS], lengthWords(range.span), lengthWords(range.every));

/** The address that reads the energy of the last days: the day's average power, a point a day. */
export const energyPath = () => seriesPath([WATTS], lengthWords(ENERGY_DAYS * DAY), '1d');

/** The address that reads the inlet and exhaust for `range`. */
export const temperaturePath = (cooling, range) => {
  const names = temperatureSeries(cooling);
  return seriesPath([names.inlet, names.exhaust], lengthWords(range.span), lengthWords(range.every));
};

/** The address that reads the sparklines of `names` over 24 hours; null for none. At most 16 names are asked for, the route's limit. */
export const sparksPath = (names) => (names.length === 0 ? null : seriesPath(names.slice(0, 16), '24h', lengthWords(SPARK_EVERY)));
