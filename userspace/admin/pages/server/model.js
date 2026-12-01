// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What the Server page says of the parts of the machine, as plain values:
// each bay, supply, fan and port in words and in a state, which of them need
// a person, the page's health pill and the navigation's badge. The answer is
// `hardware server --json` (`GET /api/1/hardware/server`). The cards' own
// words are in their models; the chassis drawing is in chassis-model.js.

import { formatBytes } from '../../lib/chart-model.js';

const list = (value) => (Array.isArray(value) ? value : []);

/** Whether the machine has a BMC, which is what makes the page appear. */
export const hasBmc = (server) => server !== null && typeof server === 'object' && server.bmc !== null && typeof server.bmc === 'object';

/** The log's share used, 0 to 100, rounded; null when its size is not known. */
export function logShare(log) {
  if (!log || !(log.capacity > 0) || !Number.isFinite(log.entries)) return null;
  return Math.min(100, Math.round((log.entries / log.capacity) * 100));
}

/** The share of the log at which the page warns, before the BMC stops recording. */
export const LOG_WARN_SHARE = 80;

/** "1 Gb/s", "10 Gb/s", "100 Mb/s": a link's speed. */
export const speedWords = (mbps) => (mbps >= 1000 ? `${mbps / 1000} Gb/s` : `${mbps} Mb/s`);

/** "1.2 TB SAS", "480 GB SSD": what a bay's disk is. */
function diskWords(bay) {
  const kind = bay.media === 'ssd' ? 'SSD' : (typeof bay.interface === 'string' && bay.interface !== '' ? bay.interface.toUpperCase() : null);
  return [Number.isFinite(bay.size) ? formatBytes(bay.size) : null, kind].filter(Boolean).join(' ');
}

const BAY_STATES = Object.freeze({
  online: { kind: 'use', word: 'In use' },
  rebuilding: { kind: 'rebuild', word: 'Rebuilding' },
  copyback: { kind: 'rebuild', word: 'Copying back' },
  failed: { kind: 'fail', word: 'Failed' },
  offline: { kind: 'fail', word: 'Offline' },
  'hot-spare': { kind: 'spare', word: 'Hot spare' },
  'unconfigured-good': { kind: 'ready', word: 'Ready' },
  'unconfigured-bad': { kind: 'fail', word: 'Not usable' },
  jbod: { kind: 'direct', word: 'Used directly' },
});

/**
 * What a bay says of its disk, `{kind, word, sub, disk, percent, label}`:
 * `kind` is the class that draws it (`use`, `rebuild`, `fail`, `spare`,
 * `ready`, `direct`, `off`), `sub` the line under the word, `disk` what the
 * disk is and `label` the whole in a sentence for a screen reader. The states
 * are the ones storage raid names.
 */
export function bayInfo(bay) {
  const state = BAY_STATES[bay.state] ?? { kind: 'off', word: 'Other' };
  const percent = Number.isFinite(bay.rebuild) ? Math.round(bay.rebuild) : null;
  const volume = typeof bay.volume === 'string' && bay.volume !== '' ? bay.volume : null;
  const tag = volume ? [volume, bay.level].filter(Boolean).join(' · ') : null;
  let sub = null;
  if (bay.state === 'online') sub = tag ?? 'in a volume';
  else if (state.kind === 'rebuild') sub = [percent === null ? null : `${percent}%`, volume ? `into ${volume}` : null].filter(Boolean).join(' · ') || 'rebuilding';
  else if (bay.state === 'failed') sub = volume ? `was in ${volume}` : 'stopped working';
  else if (bay.state === 'offline') sub = volume ? `out of ${volume}` : 'out of its volume';
  else if (bay.state === 'hot-spare') sub = 'for any volume';
  else if (bay.state === 'unconfigured-good') sub = 'not in a volume';
  else if (bay.state === 'unconfigured-bad') sub = 'the controller marked it bad';
  else if (bay.state === 'jbod') sub = 'without RAID';
  else sub = 'state not known';
  const disk = diskWords(bay);
  return {
    ...state, sub, disk, percent, label: `${bay.bay}: ${state.word.toLowerCase()}, ${[sub, disk].filter(Boolean).join(', ')}`,
  };
}

const SUPPLY_STATES = Object.freeze({
  on: { kind: 'ok', tone: 'ok', word: 'On' },
  failed: { kind: 'fail', tone: 'bad', word: 'Failed' },
  'no-power': { kind: 'fail', tone: 'bad', word: 'No power' },
  warning: { kind: 'warn', tone: 'warn', word: 'Warning' },
  absent: { kind: 'off', tone: 'off', word: 'Not there' },
});

/** What a supply says: `{kind, tone, word, line, label}`; `line` is the one under its name ("On · 312 W"). */
export function supplyInfo(supply) {
  const state = SUPPLY_STATES[supply.state] ?? { kind: 'off', tone: 'off', word: 'Not known' };
  const watts = Number.isFinite(supply.watts_out) ? supply.watts_out : supply.watts_in;
  const line = state.kind === 'ok' && Number.isFinite(watts) ? `${state.word} · ${watts} W` : state.word;
  return {
    ...state, line, label: `${supply.name}: ${state.word.toLowerCase()}${state.kind === 'ok' && Number.isFinite(watts) ? `, ${watts} watts out` : ''}`,
  };
}

const FAN_STATES = Object.freeze({
  ok: { tone: 'ok', word: 'Turning' },
  warning: { tone: 'warn', word: 'Slow' },
  critical: { tone: 'bad', word: 'Failed' },
  failed: { tone: 'bad', word: 'Failed' },
  absent: { tone: 'off', word: 'Not there' },
});

/** What a fan says: `{tone, word, speed}`; `speed` is "5,520 RPM" or "No reading". */
export function fanInfo(fan) {
  const state = FAN_STATES[fan.state] ?? { tone: 'off', word: 'Not known' };
  return { ...state, speed: Number.isFinite(fan.rpm) ? `${Math.round(fan.rpm).toLocaleString('en-US')} RPM` : 'No reading' };
}

/** What a port says: `{kind, words}`; `kind` is `ok`, `slow` (linked at less than the card can) or `down`. */
export function portInfo(port) {
  if (!port || port.link !== true) return { kind: 'down', words: 'no link' };
  if (!Number.isFinite(port.speed_mbps)) return { kind: 'ok', words: 'linked' };
  if (Number.isFinite(port.most_mbps) && port.speed_mbps < port.most_mbps) {
    return { kind: 'slow', words: `${speedWords(port.speed_mbps)} of ${port.most_mbps / 1000}` };
  }
  return { kind: 'ok', words: speedWords(port.speed_mbps) };
}

/**
 * The parts that need a look, `[{id, kind, tone, words, href, person}]`:
 * `tone` is `bad` or `warn`, `person` whether a person has to act (a
 * rebuild goes on by itself, and a slow port is a cable to look at, not a
 * part that stopped). Bays, then supplies, fans, the log and the ports.
 */
export function needsOf(server) {
  const found = [];
  const add = (id, kind, tone, words, href, person = true) => found.push({
    id, kind, tone, words, href, person,
  });
  for (const bay of list(server?.bays)) {
    const info = bayInfo(bay);
    if (info.kind === 'fail') add(`bay-${bay.slot}`, 'bay', 'bad', bay.state === 'failed' ? `${bay.bay} failed. Replace the disk` : `${bay.bay} is ${info.word.toLowerCase()}`, '/storage#bays');
    else if (info.kind === 'rebuild') add(`bay-${bay.slot}`, 'bay', 'warn', `${bay.bay} is ${info.word.toLowerCase()}${bay.volume ? ` ${bay.volume}` : ''}${info.percent === null ? '' : `, ${info.percent}%`}`, '/storage#bays', false);
  }
  for (const supply of list(server?.supplies)) {
    const info = supplyInfo(supply);
    if (supply.state === 'failed') add(`supply-${supply.name}`, 'supply', 'bad', `${supply.name} failed`, '#power');
    else if (supply.state === 'no-power') add(`supply-${supply.name}`, 'supply', 'warn', `${supply.name} has no power`, '#power');
    else if (info.kind === 'warn') add(`supply-${supply.name}`, 'supply', 'warn', `${supply.name} reports a warning`, '#power');
  }
  for (const fan of list(server?.cooling?.fans)) {
    if (fan.state === 'critical' || fan.state === 'failed') add(`fan-${fan.name}`, 'fan', 'bad', `${fan.name} has stopped`, '#cooling');
    else if (fan.state === 'warning') add(`fan-${fan.name}`, 'fan', 'warn', `${fan.name} turns slowly`, '#cooling');
  }
  const share = logShare(server?.log);
  if (server?.log?.overflow === true) add('log', 'log', 'bad', 'The event log is full and has stopped recording', '#events');
  else if (share !== null && share >= LOG_WARN_SHARE) add('log', 'log', 'warn', `The event log is ${share}% full`, '#events');
  for (const port of list(server?.ports)) {
    const info = portInfo(port);
    if (info.kind === 'slow') add(`port-${port.name}`, 'port', 'warn', `${port.label}: ${info.words}`, '/networking', false);
  }
  return found;
}

/** The kinds that count in the health pill and the badge. */
const COUNTED = new Set(['bay', 'supply', 'fan', 'log']);

const counted = (count, noun) => `${count} ${noun}${count === 1 ? '' : 's'}`;

/** The head's pill, `{words, kind}`: the worst of the bays, supplies, fans and the log. */
export function healthOf(server) {
  const items = needsOf(server).filter((one) => COUNTED.has(one.kind));
  const failures = items.filter((one) => one.tone === 'bad').length;
  const warnings = items.length - failures;
  if (items.length === 0) return { words: 'All well', kind: 'ok' };
  const words = [failures > 0 && counted(failures, 'failure'), warnings > 0 && counted(warnings, 'warning')].filter(Boolean).join(', ');
  return { words, kind: failures > 0 ? 'bad' : 'warn' };
}

/** The navigation's badge: how many supplies, fans, bays and the log need a person; null for none. */
export function badgeOf(server) {
  const count = needsOf(server).filter((one) => COUNTED.has(one.kind) && one.person).length;
  return count === 0 ? null : { count, label: 'need a look', kind: 'info' };
}

/** How old the BMC's snapshot is, in words, once it is more than five minutes old; null while it is fresh or has no time. `now` is in Unix seconds. */
export function staleWords(bmc, now, time) {
  const read = typeof bmc?.read === 'string' ? Date.parse(bmc.read) / 1000 : Number.NaN;
  if (!Number.isFinite(read) || now - read <= 300) return null;
  return `Last read ${time.relative(read)}`;
}

/** "Dell Inc. PowerEdge R740": the maker and the model, whatever the machine says of them. */
export function modelWords(machine) {
  return [machine?.maker, machine?.model].filter((word) => typeof word === 'string' && word.trim() !== '').join(' ');
}

/** The lengths the identify light blinks for, as the Blink menu lists them: the action's `length`, the menu's words and what is said once it is done. */
export const BLINK_CHOICES = Object.freeze([
  { length: '1m', label: '1 minute', done: 'The identify light blinks for 1 minute.' },
  { length: '5m', label: '5 minutes', done: 'The identify light blinks for 5 minutes.' },
  { length: '15m', label: '15 minutes', done: 'The identify light blinks for 15 minutes.' },
  { length: 'on', label: 'Until turned off', done: 'The identify light stays on until you turn it off.' },
  { length: 'off', label: 'Turn off', done: 'The identify light is off.' },
]);

/** The boot devices of Restart into: the action's `device`, the menu's words, where the start goes and why the restart is made. */
export const BOOT_CHOICES = Object.freeze([
  { device: 'setup', label: 'BIOS setup', into: 'BIOS setup', why: 'To open the firmware\'s setup on the next start.' },
  { device: 'network', label: 'The network, once', into: 'the network', why: 'To start from the network, once.' },
  { device: 'disk', label: 'The first disk', into: 'the first disk', why: 'To start from the first disk, once.' },
]);

/** The choice of `BOOT_CHOICES` for `device`. */
export const bootWords = (device) => BOOT_CHOICES.find((one) => one.device === device) ?? BOOT_CHOICES[0];

/**
 * The rows of the facts under the head, `[{label, value, mono, change}]`:
 * the model, the service tag (an administrator who has unlocked the console
 * reads it from the BMC's FRU as `tag`, and is told how to see it before),
 * the management controller, how long the machine has run and the rack
 * location, which an administrator may change (`change: 'rack'`). `up` is
 * lib-free: the Hardware page's `upWords`.
 */
export function factRows(server, { tag, admin, up }) {
  const rows = [{ label: 'Model', value: modelWords(server.machine) || 'Not told' }];
  if (tag) rows.push({ label: 'Service tag', value: tag, mono: true });
  else if (admin) rows.push({ label: 'Service tag', value: 'Shown once unlocked' });
  const bmc = [server.bmc?.maker, server.bmc?.firmware].filter(Boolean).join(' ');
  if (bmc) rows.push({ label: 'Management controller', value: bmc });
  if (up) rows.push({ label: 'On for', value: up });
  rows.push({ label: 'Rack location', value: server.machine?.rack ?? 'Not set', muted: !server.machine?.rack, ...(admin ? { change: 'rack' } : {}) });
  return rows;
}

/** The rack location typed: `{rack}` of 1 to 64 printable characters, or `{error}`. */
export function checkRack(text) {
  const rack = String(text).trim();
  if (rack === '' || [...rack].length > 64 || /[\u0000-\u001f\u007f-\u009f]/.test(rack)) return { error: 'A location is 1 to 64 characters, such as Rack B4, U12.' };
  return { rack };
}
