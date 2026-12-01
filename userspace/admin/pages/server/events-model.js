// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What the Event log card says, as plain values: the entries of the BMC's log
// newest first with a severity, words and the part each is about, the filter
// by severity, how full the log is, and the file the entries are saved as.
// The entries are those of `bmc events --json`, which metricsd keeps in its
// snapshot (the newest 200); `hardware server --json` gives them with the
// log's own count.

import { LOG_WARN_SHARE, logShare } from './model.js';

const list = (value) => (Array.isArray(value) ? value : []);

/** How many entries the card shows before "Show more". */
export const EVENTS_SHOWN = 6;

/** How many more "Show more" adds. */
export const EVENTS_MORE = 50;

/** The severities the card filters by: the word of the buttons and the severities of the log each holds. */
export const FILTERS = Object.freeze([
  { id: 'all', label: 'All', severities: null },
  { id: 'critical', label: 'Critical', severities: ['critical', 'non-recoverable'] },
  { id: 'warning', label: 'Warning', severities: ['warning'] },
  { id: 'info', label: 'Information', severities: ['info'] },
]);

/** The severity of an entry as the card sorts it: an entry the BMC gave no severity is information. */
export function severityOf(entry) {
  if (entry.severity === 'critical' || entry.severity === 'non-recoverable') return { id: 'critical', word: 'Critical', tone: 'bad' };
  if (entry.severity === 'warning') return { id: 'warning', word: 'Warning', tone: 'warn' };
  return { id: 'info', word: 'Information', tone: 'off' };
}

/** The part an entry is about, as a link: `{name, href}` for a bay, a supply, a fan or a memory module; null for any other. */
export function partOf(entry) {
  const name = `${entry.sensor ?? ''}`;
  const bay = /(?:bay|drive slot|disk)\s*#?(\d+)/i.exec(name);
  if (bay) return { name: `Bay ${bay[1]}`, href: '/storage#bays' };
  const supply = /\bPS(?:U)?\s*(\d+)\b|power supply\s*(\d+)/i.exec(name);
  if (supply) return { name: `PSU ${supply[1] ?? supply[2]}`, href: '#power' };
  const module = /\bDIMM\s*([A-Z]\d+)/i.exec(name);
  if (module) return { name: `DIMM ${module[1].toUpperCase()}`, href: '/hardware#memory' };
  const fan = /\bfan\s*(\d+)/i.exec(name);
  if (fan) return { name: `Fan ${fan[1]}`, href: '#cooling' };
  return null;
}

/** A time since the BMC started as `bmc` and metricsd write it: `HH:MM:SS`, after `D-` past a day. */
const clock = (seconds) => {
  const pad = (value) => String(value).padStart(2, '0');
  const days = Math.floor(seconds / 86400);
  const rest = seconds % 86400;
  const time = `${pad(Math.floor(rest / 3600))}:${pad(Math.floor((rest % 3600) / 60))}:${pad(rest % 60)}`;
  return days > 0 ? `${days}-${time}` : time;
};

/** When the BMC logged `entry`, as metricsd's log line says it: RFC 3339 in UTC, `start +HH:MM:SS`, or `no time`. */
function loggedAt(entry) {
  if (typeof entry.time === 'string') return entry.time;
  if (Number.isFinite(entry.since_start)) return `start +${clock(entry.since_start)}`;
  return 'no time';
}

/**
 * The entry of `entries` that a line of the BMC's log names: record `id`,
 * logged at `logged` as the line says it. The time must match too, since
 * a cleared log numbers its records again; null when no entry does.
 */
export function entryOf(entries, id, logged) {
  return list(entries).find((entry) => Number(entry.id) === Number(id) && loggedAt(entry) === logged) ?? null;
}

/** When an entry happened, in the person's time; an entry whose clock was not set says how long after the BMC started it came. */
export function whenWords(entry, time) {
  if (typeof entry.time === 'string' && Number.isFinite(Date.parse(entry.time))) return time.when(Date.parse(entry.time) / 1000);
  if (Number.isFinite(entry.since_start)) return `start +${clock(entry.since_start)}`;
  return '—';
}

/** What happened: the plain sentence the BMC's event carries in `said`, else "SENSOR: EVENT" (just the event for one with no sensor). */
export function wordsOf(entry) {
  if (typeof entry.said === 'string' && entry.said !== '') return entry.said;
  const what = entry.event ?? 'an entry the console cannot read';
  return entry.sensor ? `${entry.sensor}: ${what}` : what;
}

/** The rows under "The entry as recorded": `[label, words]`. */
export function recordedRows(entry) {
  return [
    ['Record', `0x${Number(entry.id).toString(16).toUpperCase().padStart(4, '0')} (${entry.id})`],
    ['Sensor', entry.sensor ? `${entry.sensor}${Number.isFinite(entry.sensor_number) ? ` (number ${entry.sensor_number})` : ''}` : (Number.isFinite(entry.sensor_number) ? `number ${entry.sensor_number}` : null)],
    ['Type', entry.sensor_type ?? null],
    ['Offset', entry.event ?? null],
    ['Direction', entry.direction ?? null],
  ].filter(([, words]) => words !== null);
}

/**
 * The rows of the table for `entries`, newest first, kept to the `filter`
 * (an id of `FILTERS`): `{rows, total, left}`; `rows` are the first `shown`,
 * `left` how many more the filter holds, and `total` how many the filter
 * holds. A row is `{key, when, severity, words, part, recorded}`.
 */
export function eventRows(entries, time, { filter = 'all', shown = EVENTS_SHOWN } = {}) {
  const wanted = FILTERS.find((one) => one.id === filter)?.severities ?? null;
  const kept = list(entries).filter((entry) => wanted === null || wanted.includes(entry.severity ?? 'info')).reverse();
  const rows = kept.slice(0, shown).map((entry) => ({
    key: entry.id, when: whenWords(entry, time), severity: severityOf(entry), words: wordsOf(entry), part: partOf(entry), recorded: recordedRows(entry),
  }));
  return { rows, total: kept.length, left: Math.max(0, kept.length - rows.length) };
}

/** "Show 342 more"; the step's own number when fewer are left. */
export const moreWords = (left) => `Show ${Math.min(left, EVENTS_MORE)} more`;

/** The log's fullness: `{share, tone, words, count, note}`; null when its size is not known. */
export function fullness(log) {
  const share = logShare(log);
  if (share === null) return null;
  let tone = null;
  if (log.overflow === true) tone = 'bad';
  else if (share >= LOG_WARN_SHARE) tone = 'warn';
  return {
    share,
    tone,
    words: log.overflow === true ? 'Log full' : `Log ${share}% full`,
    count: `${log.entries.toLocaleString('en-US')} of ${log.capacity.toLocaleString('en-US')} entries`,
    label: `${log.entries.toLocaleString('en-US')} of ${log.capacity.toLocaleString('en-US')} entries used`,
  };
}

export const FULL_NOTE = 'A full log stops recording, so the console warns at 80%. Clearing it keeps a copy on this machine first.';

/** What the card says when the snapshot holds fewer entries than the log has: the page keeps the newest ones. */
export function heldWords(log, held) {
  if (!log || !Number.isFinite(log.entries) || log.entries <= held) return null;
  return `This page holds the newest ${held} of the ${log.entries.toLocaleString('en-US')} entries; the rest stay in the BMC and in Logs.`;
}

/** The text of the file Save as a file makes: the JSON of the entries the filter holds, newest first, and the name it is saved as. */
export function saveFile(entries, filter, nowIso) {
  const wanted = FILTERS.find((one) => one.id === filter)?.severities ?? null;
  const kept = list(entries).filter((entry) => wanted === null || wanted.includes(entry.severity ?? 'info')).reverse();
  return { name: 'bmc-event-log.json', text: `${JSON.stringify({ format: 1, saved: nowIso, events: kept }, null, 2)}\n` };
}

/** The question of the dialog that clears the log. */
export function clearLead(log) {
  const count = Number.isFinite(log?.entries) ? `${log.entries.toLocaleString('en-US')} entries` : 'its entries';
  return [`This erases the BMC's event log, ${count}.`, 'A copy is kept on this machine first, and the lines metricsd wrote of them stay in Logs.'];
}
