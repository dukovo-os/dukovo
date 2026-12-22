// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What the Accounts page decides about the graphical sign-in (ADRs 1120 to
// 1127), as plain values so that a test can hold each choice: whether the
// guest is on and whether a guest session runs, the words of the sign-in
// screen's settings and the call that changes them, and the checks of what is
// typed, which are the command's.

/** What the guest is, in one sentence. */
export const GUEST_WORDS = 'Guest: people can use this computer without an account. Everything they do is erased when they sign out.';

/** The most minutes a session may idle before it locks: the command's day. */
export const LOCK_MINUTES_MAX = 1440;

/**
 * The guest as the page knows it: `{on, running}`. The guest is on when its
 * account is in `accounts`; `running` is the number of its session at the
 * screen from `screens`, the lines of `session list`, false when none runs,
 * and null when the lines were not read.
 */
export function guestOf(accounts, screens) {
  const running = Array.isArray(screens) ? screens.find((one) => one.name === 'guest') : null;
  return {
    on: accounts.some((account) => account.name === 'guest'),
    running: Array.isArray(screens) ? (running ? running.session : false) : null,
  };
}

/** The call that turns the guest on, off, or off with a session that runs ended first. */
export const guestCall = (on, { now = false } = {}) => ({
  action: 'accounts.guest-set',
  args: on || !now ? { on } : { on, now: true },
});

/** The words of the question asked before a guest session that runs is ended. */
export const guestEndLead = (number) => [
  `The guest is signed in now, at the screen (session ${number}). Turning the guest off ends that session.`,
  'Whatever the guest did not save is lost, and everything they did is erased.',
];

/** How long `seconds` of idle time is, in the words of the page. */
export function lockWords(seconds) {
  if (!Number.isFinite(seconds) || seconds <= 0) return 'Each person chooses when their session locks.';
  const minutes = seconds / 60;
  if (Number.isInteger(minutes)) return `A session locks after at most ${minutes === 1 ? '1 minute' : `${minutes} minutes`} without input.`;
  return `A session locks after at most ${seconds} seconds without input.`;
}

/** The rows of the sign-in screen's settings, as `session settings --json` gives them: `[label, words]`. */
export function screenRows(settings) {
  return [
    ['People', settings.show_people === false ? 'The sign-in screen asks for a name and a password.' : 'The sign-in screen shows a tile for each person.'],
    ['Shut down and restart', settings.power_at_sign_in === 'administrators'
      ? 'Only an administrator can shut down or restart from the sign-in screen.'
      : 'Anyone can shut down or restart from the sign-in screen.'],
    ['Signs in at start', settings.auto_sign_in ? `${settings.auto_sign_in} signs in when the computer starts, with no password.` : 'No one signs in by themselves.'],
    ['Locks', lockWords(settings.lock_after_most ?? 0)],
  ];
}

/** Why `text`, the minutes typed for the lock, cannot be used: empty words when it can. Empty leaves it to each person. */
export function lockProblem(text) {
  const typed = text.trim();
  if (typed === '') return '';
  if (!/^[0-9]+$/.test(typed) || Number(typed) < 1 || Number(typed) > LOCK_MINUTES_MAX) {
    return `Give a whole number of minutes from 1 to ${LOCK_MINUTES_MAX}, or leave it empty.`;
  }
  return '';
}

/**
 * The call that makes the settings `now` what `wanted` says, with only what
 * differs, or null when nothing does. `wanted` is `{showPeople, adminsOnly,
 * autoSignIn, lockMinutes}`: two switches, the account that signs in at
 * start (an empty text for none) and the minutes as typed (empty for none).
 */
export function screenCall(now, wanted) {
  const args = {};
  if (wanted.showPeople !== (now.show_people !== false)) args.show_people = wanted.showPeople;
  const power = wanted.adminsOnly ? 'administrators' : 'anyone';
  if (power !== (now.power_at_sign_in ?? 'anyone')) args.power_at_sign_in = power;
  const auto = wanted.autoSignIn === '' ? 'off' : wanted.autoSignIn;
  if (auto !== (now.auto_sign_in ?? 'off')) args.auto_sign_in = auto;
  const seconds = wanted.lockMinutes.trim() === '' ? 0 : Number(wanted.lockMinutes.trim()) * 60;
  if (seconds !== (now.lock_after_most ?? 0)) args.lock_after_most = seconds;
  return Object.keys(args).length === 0 ? null : { action: 'accounts.sign-in-screen-set', args };
}

/** What the notice says once the call with `args` ran: what the screen shows changes only when it starts again. */
export const savedWords = (args) => ('show_people' in args || 'auto_sign_in' in args
  ? 'Saved. The people the screen shows and who signs in by themselves change when the computer restarts.'
  : 'Saved.');
