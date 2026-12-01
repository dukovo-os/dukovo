// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What the Management controller card says, as plain values: who the BMC is,
// where it answers, its clock against this machine's and its watchdog, and
// the checks of the dialog that changes its address. The answers are
// `bmc --json` for an administrator, with its `lan`, `clock` and `watchdog`,
// and the snapshot's `bmc` that every reader sees.

import { staleWords } from './model.js';

const IPV4 = /^(?:(?:25[0-5]|2[0-4]\d|1?\d?\d)\.){3}(?:25[0-5]|2[0-4]\d|1?\d?\d)$/;

/** Whether `text` is a dotted IPv4 address. */
export const isAddress = (text) => IPV4.test(String(text).trim());

/** The pill of the card: the BMC answers, or its last reading is old. */
export function answersPill(bmc, now, time) {
  const old = staleWords(bmc, now, time);
  return old === null ? { word: 'Answers', kind: 'ok' } : { word: old, kind: 'warn' };
}

/** "10.0.30.41, static" or "no address set, static". */
function addressWords(lan) {
  const how = lan.source === 'dhcp' ? 'from DHCP' : lan.source;
  return `${lan.address ?? 'no address set'}${how ? `, ${how}` : ''}`;
}

/** The clock in words: "2 s behind this machine", "right with this machine". */
export function clockWords(clock) {
  if (!clock || !Number.isFinite(clock.behind_seconds)) return null;
  const seconds = Math.abs(clock.behind_seconds);
  if (seconds < 2) return 'Right with this machine';
  const amount = seconds < 120 ? `${seconds} s` : (seconds < 7200 ? `${Math.round(seconds / 60)} min` : `${Math.round(seconds / 3600)} h`);
  return `${amount} ${clock.behind_seconds > 0 ? 'behind' : 'ahead of'} this machine`;
}

/** The watchdog in words: "Running, 60 s timeout. It has never gone off." */
export function watchdogWords(watchdog, time) {
  if (!watchdog) return null;
  const state = watchdog.running ? `Running, ${watchdog.timeout} s timeout` : 'Not running';
  let expiry = 'It has never gone off';
  if (typeof watchdog.last_expiry === 'string' && Number.isFinite(Date.parse(watchdog.last_expiry))) {
    expiry = `It last went off at ${time.when(Date.parse(watchdog.last_expiry) / 1000)}`;
  }
  return `${state}. ${expiry}.`;
}

/**
 * The card's rows, `[{label, value, mono}]`, from `bmc` (`bmc --json`, or
 * null while locked) and `snapshot` (the page's `bmc` member). The snapshot's
 * maker and firmware say who it is to every reader; the rest is the
 * administrator's.
 */
export function controllerRows(bmc, snapshot, time) {
  const rows = [{ label: 'Controller', value: [snapshot?.maker, snapshot?.firmware, snapshot?.ipmi_version ? `(IPMI ${snapshot.ipmi_version})` : null].filter(Boolean).join(' ') }];
  if (bmc === null) {
    rows.push({ label: 'Address', value: snapshot?.lan_address ?? 'none set', mono: Boolean(snapshot?.lan_address) });
    return rows;
  }
  const { lan } = bmc;
  if (lan) {
    rows.push({ label: 'Address', value: addressWords(lan), mono: true });
    const network = [lan.vlan ? `VLAN ${lan.vlan}` : null, lan.gateway ? `router ${lan.gateway}` : null].filter(Boolean).join(' · ');
    if (network) rows.push({ label: 'Network', value: network });
    if (lan.mac) rows.push({ label: 'MAC', value: lan.mac, mono: true });
  }
  const clock = clockWords(bmc.clock);
  if (clock) rows.push({ label: 'Clock', value: clock });
  const watchdog = watchdogWords(bmc.watchdog, time);
  if (watchdog) rows.push({ label: 'Watchdog', value: watchdog });
  return rows;
}

export const LOCKED_NOTE = 'Unlock the console to read the BMC\'s address, clock and watchdog.';
export const CHECK_NOTE = 'Changing the address is checked: this machine pings the new address, and puts the old one back if it does not answer within two minutes.';
export const NO_CHECK_WARNING = 'Without the check, a wrong address cuts this machine off from the BMC until someone sets it again at the machine itself or through the BMC\'s own menu.';
export const RESET_LEAD = 'The BMC restarts and answers again in about a minute. The server keeps running, and its fans run loud for a minute while the BMC starts.';

/**
 * Checks the address dialog's fields: `{mode, address, prefix, gateway, check}` ready for the action, or
 * `{error, field}`. A static address has a prefix of 1 to 32 and, when given, a gateway that is an address.
 */
export function checkAddress({ mode, address, prefix, gateway, check }) {
  if (mode === 'dhcp') return { mode: 'dhcp', check: check === true };
  if (!isAddress(address)) return { error: 'The address is four numbers from 0 to 255 with dots, such as 10.0.30.41.', field: 'address' };
  const bits = String(prefix).trim().replace(/^\//, '');
  if (!/^\d+$/.test(bits) || Number(bits) < 1 || Number(bits) > 32) return { error: 'The prefix is a number from 1 to 32, such as 24.', field: 'prefix' };
  const router = String(gateway ?? '').trim();
  if (router !== '' && !isAddress(router)) return { error: 'The gateway is an address such as 10.0.30.1, or empty.', field: 'gateway' };
  const found = { mode: 'static', address: String(address).trim(), prefix: Number(bits), check: check === true };
  return router === '' ? found : { ...found, gateway: router };
}
