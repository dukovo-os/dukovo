// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What the Power card says, as plain values: the power now, the redundancy of
// the supplies in words, what the energy costs at the rate the person gave,
// the supplies' table, the cap and its dialog's checks, and the voltages.
// The answers are `hardware server --json` (its `power`, `supplies` and
// `voltages`), `bmc power --json` for an administrator, and the energy bars'
// model (lib/bars-model.js).

import { formatWatts } from '../../lib/chart-model.js';
import { supplyInfo } from './model.js';

const list = (value) => (Array.isArray(value) ? value : []);

/** The power chart as lib/chart-model.js's `modelOf` draws it. */
export const POWER_CHART = Object.freeze({
  id: 'power', name: 'Power', short: 'Power', now: 'Now, from the BMC\'s power reading', kind: 'watts', scale: 'peak', lines: [{ series: 'bmc.watts', label: 'Power' }],
});

/** Where the power number comes from, in the words under it. */
export const sourceWords = (power) => (power?.from === 'sensor' ? 'Now, from a power sensor of the BMC' : 'Now, from the BMC\'s power reading');

/** "312 W", or null when the machine says no number. */
export const nowWords = (power) => (Number.isFinite(power?.watts) ? formatWatts(power.watts) : null);

/** The state of the supplies as a pill: `{word, kind}`, or null when the machine does not say. */
export function redundancyPill(server) {
  return {
    redundant: { word: 'Redundant', kind: 'ok' },
    'not-redundant': { word: 'Not redundant', kind: 'warn' },
    degraded: { word: 'Degraded', kind: 'warn' },
  }[server?.supplies_redundant] ?? null;
}

/** The names of the supplies that are not on. */
const offNames = (supplies) => list(supplies).filter((one) => supplyInfo(one).kind !== 'ok' && one.state !== 'absent').map((one) => one.name);

/** What a supply that is not on is doing, after its name. */
const WHY = Object.freeze({ 'no-power': 'has no power', failed: 'has failed', warning: 'reports a warning' });

/**
 * The redundancy line: `{tone, lead, rest}`, "Not redundant: PSU 2 has no
 * power." and what follows from it; null when the machine does not say.
 */
export function redundancyLine(server) {
  const { supplies } = server ?? {};
  const off = offNames(supplies);
  const on = list(supplies).filter((one) => supplyInfo(one).kind === 'ok').map((one) => one.name);
  const why = list(supplies).filter((one) => off.includes(one.name)).map((one) => `${one.name} ${WHY[one.state] ?? 'is not well'}`);
  switch (server?.supplies_redundant) {
    case 'redundant':
      return { tone: 'ok', lead: 'Redundant: one supply can fail.', rest: `${on.length} of ${list(supplies).length} supplies deliver.` };
    case 'not-redundant':
      return {
        tone: 'warn',
        lead: `Not redundant${why.length > 0 ? `: ${why.join('; ')}` : ''}.`,
        rest: on.length === 1 ? `${on[0]} carries the whole server. If it fails too, the server goes off.` : 'If another fails, the server goes off.',
      };
    case 'degraded':
      return { tone: 'warn', lead: `Degraded${why.length > 0 ? `: ${why.join('; ')}` : ''}.`, rest: 'The supplies still carry the server, with less to spare.' };
    default:
      return null;
  }
}

/** The words under a supply that is not well, in the table: what to look at. */
export function supplyAdvice(supply) {
  switch (supply.state) {
    case 'no-power': return 'It is in, but its cord brings no power. Check the cord and the PDU it is plugged into.';
    case 'failed': return 'It has failed. Replace it; the other supply carries the server meanwhile.';
    case 'warning': return supply.words ? `The BMC says: ${supply.words}.` : 'The BMC reports a warning.';
    default: return null;
  }
}

/** The input voltage as words, "229 V"; "No reading" when the machine says none. */
export const voltsWords = (volts) => (Number.isFinite(volts) ? `${Math.round(volts * 10) / 10} V` : 'No reading');

/** The supplies' table rows: `{name, info, advice, input, output}`. */
export function supplyRows(server) {
  return list(server?.supplies).map((supply) => ({
    name: supply.name,
    info: supplyInfo(supply),
    advice: supplyAdvice(supply),
    input: voltsWords(supply.volts_in),
    output: Number.isFinite(supply.watts_out) ? formatWatts(supply.watts_out) : 'No reading',
  }));
}

// ---- cost -----------------------------------------------------------------

/** `amount` in `currency` as the person reads money: "€1.91"; the currency's code in front when the browser has no name for it. */
export function moneyWords(amount, currency, digits = 2) {
  try {
    return new Intl.NumberFormat('en-US', {
      style: 'currency', currency, minimumFractionDigits: digits, maximumFractionDigits: digits,
    }).format(amount);
  } catch {
    return `${currency} ${amount.toFixed(digits)}`;
  }
}

/**
 * What the energy costs: `{rate, day, month, year, so_far}` as words, from
 * `rate` (`{per_kwh, currency}` or null), `daily` (`bars-model.js`'s
 * `dailyAverage`, kilowatt hours a day) and `soFar` (kilowatt hours of the
 * month's days with a reading, or null when the history does not reach the
 * month's first day). A month is thirty days and a year 365, which the page
 * says with "about". Null without a rate or without a daily number.
 */
export function costOf(rate, daily, soFar) {
  if (!rate || !(rate.per_kwh > 0) || !daily) return null;
  const perDay = daily.kwh * rate.per_kwh;
  const about = (days) => `About ${moneyWords(perDay * days, rate.currency, 0)}`;
  return {
    rate: `At ${moneyWords(rate.per_kwh, rate.currency)} per kWh`,
    day: `${moneyWords(perDay, rate.currency)} a day`,
    month: about(30),
    year: about(365),
    soFar: soFar === null ? null : moneyWords(soFar * rate.per_kwh, rate.currency),
  };
}

/** The Unix time of the start of the month that holds `now` (Unix seconds), in the zone of `time` (lib/time.js's). */
export function firstOfMonth(now, time) {
  const day = new Intl.DateTimeFormat('en-US', { day: 'numeric', timeZone: time.zone });
  let at = time.midnight(now);
  // Noon of the day before is inside that day whatever the clocks did.
  while (day.format(at * 1000) !== '1') at = time.midnight(at - 43_200);
  return at;
}

/** The kilowatt hours of the `bars` (lib/bars-model.js's) that fall on or after `firstOfMonth`, a Unix time; null when the first bar with a reading is after it, since the month's first days are then unknown. */
export function monthSoFar(bars, firstOfMonth) {
  const known = bars.filter((bar) => bar.kwh !== null);
  if (known.length === 0 || known[0].at > firstOfMonth) return null;
  return known.filter((bar) => bar.at >= firstOfMonth).reduce((sum, bar) => sum + bar.kwh, 0);
}

// ---- the cap --------------------------------------------------------------

/** The cap's words: `{line, active}`; "Power cap: none." or "Power cap: 450 W, on." */
export function capWords(cap) {
  if (!cap || !Number.isFinite(cap.watts)) return { line: 'Power cap: none.', active: false };
  return { line: `Power cap: ${formatWatts(cap.watts)}, ${cap.active ? 'on' : 'set but off'}.`, active: cap.active === true };
}

/** What the BMC does when the draw stays over the cap, from `bmc power`'s `cap`: "It hard powers off after 6 s" and the like; empty when it says nothing. */
export function capAction(cap) {
  const parts = [];
  if (typeof cap?.action === 'string' && cap.action !== '') parts.push(`over the cap it takes the action "${cap.action}"`);
  if (Number.isFinite(cap?.correction_ms)) parts.push(`it has ${Math.round(cap.correction_ms / 1000)} s to get under it`);
  return parts.length === 0 ? '' : `${parts.join(', and ').replace(/^./, (letter) => letter.toUpperCase())}.`;
}

export const CAP_LEAD = 'The BMC can hold the draw under a cap you set.';
export const CAP_LIMITS = 'A cap is 1 to 65,535 watts.';

/** The cap's watts typed in the dialog as a whole number of 1 to 65535, or null with the words of what is wrong. */
export function checkCap(text) {
  const value = String(text).trim();
  if (value === '') return { error: 'Type the cap in watts.' };
  if (!/^\d+$/.test(value) || Number(value) < 1 || Number(value) > 65_535) return { error: CAP_LIMITS };
  return { watts: Number(value) };
}

// ---- the rate -------------------------------------------------------------

/**
 * The rate typed in the dialog, as `hardware.server-rate` takes it, or
 * `{error, field}`: `per_kwh` is the number's text (up to 3 digits, then up
 * to 6 after the point, from 0.001 to 100) and `currency` its three capital
 * letters.
 */
export function checkRate(amount, currency) {
  const per = String(amount).trim().replace(',', '.');
  const code = String(currency).trim().toUpperCase();
  if (!/^\d{1,3}(\.\d{1,6})?$/.test(per) || Number(per) < 0.001 || Number(per) > 100) {
    return { error: 'The price of a kilowatt hour is a number from 0.001 to 100.', field: 'amount' };
  }
  if (!/^[A-Z]{3}$/.test(code)) return { error: 'The currency is three letters, such as EUR or USD.', field: 'currency' };
  return { per_kwh: per, currency: code };
}

/** The voltages for the list that opens: `{name, words, tone}`. */
export function voltageRows(server) {
  return list(server?.voltages).map((one) => ({
    name: one.name,
    words: voltsWords(one.volts),
    tone: one.state === 'critical' ? 'bad' : (one.state === 'warning' ? 'warn' : null),
  }));
}

export const showVoltagesWords = (count) => `Show the voltages (${count})`;
