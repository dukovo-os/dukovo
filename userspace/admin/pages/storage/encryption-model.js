// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What the Encryption page says of `encrypt status system --json`, which is
// `{disks, state, refusal, progress, passphrases, recovery_key, tpm, pin,
// tpm_problem, key_servers}`, and of the answers that carry a recovery key. Nothing here
// touches the page.

import { bytesWords } from '../../lib/size-words.js';
import { dayWords } from '../../lib/snapshot-words.js';
import { duration } from '../../lib/time.js';

/** The state in words. A state this console does not know is said as it is. */
export function stateWords(state) {
  const words = {
    plain: 'Not encrypted',
    prepared: 'Encrypted from the next start on',
    encrypting: 'Being encrypted while it is used',
    encrypted: 'Encrypted',
  };
  return Object.hasOwn(words, state) ? words[state] : String(state);
}

/** How far the encryption is: `{percent, words, stopped}`, or null when nothing says. */
export function progressOf(progress) {
  if (!progress || !(progress.all >= 0) || !(progress.left >= 0)) return null;
  const done = Math.max(0, progress.all - progress.left);
  const percent = progress.all === 0 ? 100 : Math.min(100, Math.floor((done * 100) / progress.all));
  const time = Number.isFinite(progress.seconds_left) ? `, about ${duration(progress.seconds_left)}` : '';
  return {
    percent,
    words: `${percent} percent done, ${bytesWords(progress.left)} left${time}`,
    stopped: progress.stopped ?? null,
  };
}

/** What opens the disk, as `[label, words]` rows. */
export function opensIt(report) {
  const tpm = !report.tpm ? 'Does not open it' : report.pin ? 'Opens it at each start, with a PIN' : 'Opens it at each start';
  return [
    ['Passphrases', String(report.passphrases)],
    ['Recovery key', report.recovery_key ? 'Yes' : 'None: make a new one'],
    ['TPM', tpm],
  ];
}

/** The key servers as `[url, words, silent]` rows. */
export function keyServersOf(report) {
  const all = Array.isArray(report.key_servers) ? report.key_servers : [];
  return all.map((server) => {
    const ago = server.answered_seconds_ago;
    const words = Number.isFinite(ago) ? `Last answered ${duration(ago)} ago` : 'Not asked yet';
    return [String(server.url), words, server.silent === true];
  });
}

/** What a security key wants before it opens the disk, by the state's `check`. */
const CHECKS = Object.freeze({ pin: 'opens it with its PIN', finger: 'opens it with a fingerprint or its PIN' });

/** The security keys as `{number, name, words, idle}`: `idle` is one that is not used. `zone` is the machine's. */
export function securityKeysOf(report, zone, now = Date.now()) {
  const all = Array.isArray(report.security_keys) ? report.security_keys : [];
  return all.map((key) => ({
    number: key.number,
    name: `Security key ${key.number}`,
    words: [
      Number.isFinite(key.added) ? `added ${dayWords(key.added * 1000, zone, now)}` : 'added by Linux',
      CHECKS[key.check] ?? 'not used, as it asks for no PIN',
    ].join(', '),
    idle: !Object.hasOwn(CHECKS, key.check ?? ''),
  }));
}

/** The recovery key that the command printed, in the answer of an action, or null. */
export function recoveryKeyOf(answer) {
  for (const line of Array.isArray(answer?.output) ? answer.output : []) {
    try {
      const found = JSON.parse(line)?.recovery_key;
      if (typeof found === 'string' && found !== '') return found;
    } catch {
      // Another line of the command.
    }
  }
  return null;
}

/** The last six digits of `key`, which a person types back. */
export const lastDigits = (key) => key.slice(key.lastIndexOf('-') + 1);

/** The eight groups of `key` as two rows of four. */
export function keyRows(key) {
  const groups = key.split('-');
  return [groups.slice(0, 4).join('-'), groups.slice(4).join('-')];
}

/** Why `pin` cannot be a new PIN, or null. The command checks it too. */
export function pinProblem(pin) {
  return pin !== '' && [...pin].length < 6 ? 'A PIN has at least 6 characters.' : null;
}
