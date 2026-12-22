// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What the Power use card and its dialog say, as plain values, from `tune
// --json` and `power usage --json` (ADRs 1185 and 1186): the performance
// profile and what a low battery makes of it, what the machine draws, and
// which programs keep its processors from resting; and the call that
// changes the profile.

import { duration } from '../../lib/time.js';

/** The profile that saves power, which a low battery has in use. */
const SAVER = 'power-saver';

/** The charges the dialog offers, in percent, 0 for never. */
const PERCENTS = [0, 10, 15, 20, 30, 50];

/** What the profile `name` is for, in its file's words, or nothing for one that has none. */
const about = (report, name) => report.profiles.find((one) => one.name === name)?.description ?? '';

/** The card's pill: the machine saves power, or none. */
export const pillOf = (report) => (report?.saving ? { word: 'Saving power', tone: 'ok' } : null);

/** The sentence on what is in use now, or null while the profile chosen is and the machine is plugged in. */
export function nowWords(report) {
  if (report.low) return `The battery is low, so this machine saves power with the profile ${SAVER} until it is plugged in.`;
  if (report.on_battery) return 'This machine runs on its battery.';
  return null;
}

/** The rows on the profile, `[label, words]`; the one on a low battery only for a machine that has one. */
export function profileRows(report) {
  const rows = [['Profile', [report.chosen, about(report, report.chosen)].filter(Boolean).join(': ')]];
  if (report.battery) {
    rows.push(['Low battery', report.saver_below === 0 ? 'Changes nothing.' : `Saves power from ${report.saver_below}% down.`]);
  }
  return rows;
}

/** The profiles the dialog offers, `[name, words]`, with the one that fits the machine said so. */
export const profileChoices = (report) => report.profiles.map(({ name, description }) => [name, `${name}: ${description}${name === report.recommended ? ' (fits this machine)' : ''}`]);

/** What may be chosen for the charge at which a battery is low, when it is `now`: `[value, words]`. */
export const saverChoices = (now) => [...new Set([...PERCENTS, now])].sort((a, b) => a - b)
  .map((percent) => [percent, percent === 0 ? 'Never' : `From ${percent}% down`]);

/** The call that makes `report` what `wanted` says, with only what differs, or null when nothing does. */
export function profileCall(report, wanted) {
  const args = {};
  if (wanted.profile !== report.chosen) args.profile = wanted.profile;
  if (wanted.saver_below !== undefined && wanted.saver_below !== report.saver_below) args.saver_below = wanted.saver_below;
  return Object.keys(args).length === 0 ? null : { action: 'power.profile-set', args };
}

/** `value` with one digit after its point, and none from a hundred up. */
const short = (value) => value.toFixed(value >= 100 ? 0 : 1);

/** The sentences on what the whole machine used, from `power usage`'s answer. */
export function usageWords(usage) {
  const lines = [];
  if (!usage.on_battery) lines.push('The machine is plugged in, so nothing says how much all of it draws.');
  else if (usage.battery_watts === null) lines.push('The battery does not say how much the machine draws.');
  else {
    const left = usage.battery_seconds === null ? '' : `, which lasts about ${duration(usage.battery_seconds)} at that`;
    lines.push(`The machine draws ${short(usage.battery_watts)} W from its battery${left}.`);
  }
  if (usage.processor_watts !== null) lines.push(`Its processors use ${short(usage.processor_watts)} W.`);
  if (usage.rested_percent !== null && usage.wakes_per_second !== null) {
    lines.push(`${usage.processor_watts === null ? 'Its processors' : 'They'} rest ${Math.round(usage.rested_percent)}% of the time and wake ${Math.round(usage.wakes_per_second)} times a second.`);
  }
  return lines;
}

/** How many programs the card lists. */
export const LISTED = 15;

/** The table of the programs that cost the most power: `{columns, rows}`, each row one text for each column. */
export function programsOf(usage) {
  const watts = usage.processor_watts !== null;
  return {
    columns: ['Program', 'Wakes a second', 'Processor time', 'Share', ...(watts ? ['About'] : [])],
    rows: usage.programs.slice(0, LISTED).map((one) => [
      one.processes > 1 ? `${one.name} (${one.processes} processes)` : one.name,
      short(one.wakes_per_second),
      `${short(one.cpu_percent)}%`,
      `${short(one.share_percent)}%`,
      ...(watts ? [`${(one.watts ?? 0).toFixed(2)} W`] : []),
    ]),
  };
}

export const SHARE = 'A program costs power by the time it computes and by how often it wakes a processor. Its share is an estimate from both.';
export const NO_PROGRAMS = 'No program did anything in ten seconds.';
export const COUNTING = 'Counting for ten seconds…';
export const READER = 'An administrator can choose the profile and see what uses power.';
export const UNREAD = 'The profile could not be read just now.';
