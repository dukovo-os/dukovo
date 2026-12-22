// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What the Sleep card and its dialogs say, as plain values, from `power
// status` and `session settings` (ADRs 1182 and 1183): what keeps the
// machine awake, its last sleep, and when it sleeps by itself, with what the
// lid, the power button and an almost empty battery do; and the calls that
// put it to sleep and change those.

import { duration } from '../../lib/time.js';

const MINUTE = 60;

/** What woke the machine, for each word of `woken_by`: the sentence that ends the last sleep. */
const WOKEN_BY = {
  timer: 'It woke by itself, as it was asked to.',
  'power-button': 'The power button woke it.',
  lid: 'Opening the lid woke it.',
  key: 'A key or a mouse button woke it.',
  battery: 'It woke because its battery ran low.',
  system: 'It woke by itself, because it was too hot or was asked to shut down.',
};

/** What may be chosen for each setting, `[value, words]`; the words read after the setting's own. */
export const CHOICES = {
  lid: [['sleep', 'Sleep'], ['lock', 'Lock the screen'], ['nothing', 'Do nothing']],
  button: [['shut-down', 'Shut down'], ['sleep', 'Sleep'], ['nothing', 'Do nothing']],
  critical: [['shut-down', 'Shut down'], ['sleep', 'Sleep']],
};

/** The idle times the dialog offers, in seconds, 0 for never. */
const IDLE_SECONDS = [0, 5, 10, 15, 30, 60, 120, 300].map((minutes) => minutes * MINUTE);

/** The charges the dialog offers, in percent, 0 for never. */
const PERCENTS = [0, 2, 3, 5, 10, 15, 20];

/** The lengths of a sleep that the dialog offers, in minutes; null is until somebody wakes the machine. */
const SLEEP_MINUTES = [30, 60, 120, 240, 480, 720, 1440, null];

/** The length the dialog opens with: an hour, so that a machine nobody is near comes back. */
export const SLEEP_FIRST = 60;

/** `offered` with `now` in its place when it is none of them, for a value written in the file by hand. */
const withNow = (offered, now) => (offered.includes(now) ? offered : [...offered, now].sort((a, b) => a - b));

/** What may be chosen for an idle time that is `now`: `[value, words]`. */
export const idleChoices = (now) => withNow(IDLE_SECONDS, now).map((seconds) => [seconds, seconds === 0 ? 'Never' : `After ${duration(seconds)}`]);

/** What may be chosen for the charge that is almost empty, when it is `now`: `[value, words]`. */
export const percentChoices = (now) => withNow(PERCENTS, now).map((percent) => [percent, percent === 0 ? 'Never' : `At ${percent}%`]);

/** What may be chosen for the length of a sleep: `[value, words]`. */
export const sleepChoices = () => SLEEP_MINUTES.map((minutes) => [minutes, minutes === null ? 'Until someone at it wakes it' : `For ${duration(minutes * MINUTE)}`]);

/** The lines on what keeps the machine awake, from `power status`'s answer. */
export function awakeLines(status) {
  const holds = Array.isArray(status?.awake) ? status.awake : [];
  return holds.map((one) => `${one.who} keeps this machine from going to sleep by itself: ${one.why}`);
}

/** The sentence on the machine's last sleep. */
export function lastWords(status, time) {
  const last = status?.last;
  if (!last) return 'It has not slept since it started.';
  return [`It last slept for ${duration(last.seconds)}, until ${time.when(last.woke_at)}.`, WOKEN_BY[last.woken_by]].filter(Boolean).join(' ');
}

/** Whether `power`, `hardware power`'s answer, has a battery of the machine's own, which a UPS is not. */
export const hasBattery = (power) => power?.supplies?.some?.((one) => one?.kind === 'battery') === true;

/** What `value` is called among `choices`, as it goes on after a colon. */
const nameOf = (choices, value) => (choices.find(([one]) => one === value) ?? ['', String(value)])[1];

/**
 * The rows of the settings, `[label, words]`. Without a `battery` those of
 * the lid and the battery are left out, as such a machine has neither.
 */
export function settingsRows(settings, battery) {
  const idle = (seconds) => nameOf(idleChoices(seconds), seconds);
  if (!battery) {
    return [
      ['Without input', `${idle(settings.sleep)}.`],
      ['Power button', `${nameOf(CHOICES.button, settings.power_button)}.`],
    ];
  }
  const both = (onMains, onBattery) => (onMains === onBattery ? `${onMains}.` : `${onBattery} on the battery. ${onMains} while plugged in.`);
  return [
    ['Without input', both(idle(settings.sleep), idle(settings.sleep_on_battery))],
    ['Closing the lid', both(nameOf(CHOICES.lid, settings.lid_close), nameOf(CHOICES.lid, settings.lid_close_on_battery))],
    ['Power button', `${nameOf(CHOICES.button, settings.power_button)}.`],
    ['Almost empty battery', settings.battery_critical === 0 ? 'Nothing is done.'
      : `${nameOf(CHOICES.critical, settings.battery_critical_does)} at ${settings.battery_critical}%.`],
  ];
}

/** The call that makes the settings `now` what `wanted` says, with only what differs, or null when nothing does. */
export function settingsCall(now, wanted) {
  const args = Object.fromEntries(Object.entries(wanted).filter(([name, value]) => value !== now[name]));
  return Object.keys(args).length === 0 ? null : { action: 'power.sleep-settings-set', args };
}

/** The call that puts the machine to sleep for `minutes`, or with null until somebody wakes it. */
export const sleepCall = (minutes) => ({ action: 'power.sleep', args: minutes === null ? {} : { minutes } });

/** What a sleep does, which the dialog says first. */
export const sleepLead = (host) => [
  `Every program on ${host} stops where it is and goes on when the machine wakes. Its services and this console do not answer meanwhile, and whoever uses its screen finds it locked.`,
  'Nothing wakes it over the network. Someone at the machine can, with its power button, a key or its lid. Give it a time to have it wake by itself.',
];

/** What the shell says while the machine sleeps: until `until`, a Unix time in seconds, or null. */
export const asleepWords = (host, until, time) => (until === null
  ? `${host} is asleep until someone at it wakes it.`
  : `${host} is asleep. It wakes ${time.when(until)}, or when someone at it wakes it.`);

/** How long the shell says so before it says that the machine does not answer: ten minutes past its time, or thirty days. */
export const asleepQuietMs = (minutes) => (minutes === null ? 30 * 24 * 60 : minutes + 10) * MINUTE * 1000;

export const LOCKED = 'Unlock to see when this machine goes to sleep by itself.';
export const UNREAD = 'When this machine goes to sleep by itself could not be read just now.';
export const READER = 'An administrator can put this machine to sleep and choose when it does so by itself.';
export const NO_SCREENS = 'It sleeps only when it is asked to: it has no graphical sign-in, which is what puts an idle machine to sleep.';
