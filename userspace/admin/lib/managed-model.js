// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What the Accounts pages say of a managed account (ADRs 1110 to 1113), as
// plain values: the presets and the rules in words, the sign-in windows as
// rows to edit and as the command takes them, the managers to choose from,
// and the asks of managed people in the order the list shows them. They are
// made from the JSON of `user rules --json` and `user asks --json`; times are
// Unix milliseconds. Nothing here touches the page.

import { isDisabled } from './account-model.js';
import { whenWords } from './snapshot-words.js';

/** The most managers an account has (`accounts::managed::MANAGERS_MAX`). */
export const MANAGERS_MAX = 8;

/** The most windows of sign-in hours an account has (`accounts::managed::WINDOWS_MAX`). */
export const WINDOWS_MAX = 14;

/** The most minutes of more time a manager gives at once (`accounts::managed::MORE_MAX`). */
export const MORE_MAX = 240;

/** The kinds of account that Add an account offers, in the order they are offered. */
export const KINDS = Object.freeze([
  { value: 'administrator', label: 'Administrator', words: 'Can change everything on this server once they unlock the console. Give this only to a person you trust with the whole machine.' },
  { value: 'standard', label: 'Standard', words: 'Signs in as themselves and uses the server within their own files. No one else sets their rules.' },
  { value: 'managed', label: 'Managed', words: 'A Standard account whose managers set what is installed, where the person signs in and when. It never signs in to this console.' },
]);

/** The presets, by what a person needs, with the rules each sets (`accounts::managed::Preset`). */
export const PRESETS = Object.freeze([
  { value: 'strict', label: 'Strict', words: 'Asks before installs, this machine only, 07:00-20:00 daily.' },
  { value: 'balanced', label: 'Balanced', words: 'Asks before installs, this machine only, any time.' },
  { value: 'light', label: 'Light', words: 'Installs freely, this machine and SSH, any time.' },
]);

/** The preset an account gets when it is made managed and none is chosen. */
export const PRESET_DEFAULT = 'balanced';

/** What a person installs for themselves: the values of the rule, with their words. */
export const INSTALLS = Object.freeze([
  { value: 'allowed', label: 'Installs freely', words: 'The person installs apps for themselves without asking.' },
  { value: 'ask', label: 'Asks a manager first', words: 'A first install, and an update that asks for more, waits for a manager\'s yes.' },
  { value: 'never', label: 'Never installs', words: 'The person installs nothing for themselves.' },
]);

/** Whether an AI client may act for the person: the values of the rule, with their words. */
export const AI_ACTIONS = Object.freeze([
  { value: 'allowed', label: 'Allowed', words: 'The person decides which AI clients use their apps, and what each may do.' },
  { value: 'ask', label: 'Asks a manager first', words: 'An AI client waits for a manager\'s yes before it uses the person\'s apps.' },
  { value: 'never', label: 'Never', words: 'No AI client uses the person\'s apps.' },
]);

/** Whether the person connects to other computers: the values of the rule, with their words. */
export const CONNECTING = Object.freeze([
  { value: 'allowed', label: 'Allowed', words: 'The person opens the shared folders of other computers in Files.' },
  { value: 'never', label: 'Never', words: 'Files gives the person no way to other computers, from their next sign-in.' },
]);

/** Whether the person shares folders with other people here: the values of the rule, with their words. */
export const SHARING = Object.freeze([
  { value: 'allowed', label: 'Allowed', words: 'The person shares folders with other people of this computer.' },
  { value: 'never', label: 'Never', words: 'Files offers no sharing and lists nothing new. A terminal can still change who opens a folder.' },
]);

/** The places a person signs in from: the values of the rule, with their words. */
export const PLACES = Object.freeze([
  { value: 'screen', label: 'This machine', words: 'The machine\'s own screen, consoles and serial lines.' },
  { value: 'ssh', label: 'SSH', words: 'From another machine, with a key or a password.' },
  { value: 'shares', label: 'The shared folders', words: 'File sharing over SMB.' },
]);

const label = (list, value) => list.find((one) => one.value === value)?.label ?? value;

/** Whether `account`, a row of `user list --json`, is managed. A row that does not say is not taken for one. */
export const isManaged = (account) => account.managed === true;

/** Whether `account` could be made managed: not an administrator's, and not managed already. */
export const mayBeManaged = (account) => account.admin !== true && !isManaged(account);

/**
 * The accounts that can manage `name`, by their names: people's accounts that
 * are not managed (a managed account manages none) and are not `name`
 * itself, as `check_managers` of authd holds them to. A disabled account
 * cannot sign in to answer, and is not offered.
 */
export function managerChoices(accounts, name) {
  return accounts
    .filter((account) => account.name !== name && !isManaged(account) && !isDisabled(account))
    .map((account) => account.name)
    .sort();
}

/** Why `names`, the managers chosen, will not do, or an empty text when they will. */
export function managersProblem(names) {
  if (names.length === 0) return 'Choose one manager at least, so that someone sets the rules and answers the asks.';
  return names.length > MANAGERS_MAX ? `An account has at most ${MANAGERS_MAX} managers.` : '';
}

/** The names `names` in a sentence: "alice", "alice and bob", "alice, bob and carol". */
export function namesLine(names) {
  if (names.length < 2) return names.join('');
  return `${names.slice(0, -1).join(', ')} and ${names.at(-1)}`;
}

/** The managers `names` as the `managers` argument takes them: with commas between. */
export const managersArg = (names) => names.join(',');

// ---- the rules in words ----------------------------------------------------------

/** What the installs rule `value` says. */
export const installsWords = (value) => label(INSTALLS, value);

/** What the AI actions rule `value` says. */
export const aiActionsWords = (value) => label(AI_ACTIONS, value);

/** What the connecting rule `value` says. */
export const connectingWords = (value) => label(CONNECTING, value);

/** What the sharing rule `value` says. */
export const sharingWords = (value) => label(SHARING, value);

/** Where the places `list` let a person sign in, in a line. */
export function placesWords(list) {
  if (list.length === 0) return 'Nowhere';
  const words = PLACES.filter((place) => list.includes(place.value)).map((place) => place.label);
  return words.length === 0 ? list.join(', ') : namesLine(words);
}

/** The sign-in windows `hours`, as the command writes them, in a line; "Any time" for none. */
export const hoursWords = (hours) => (hours.length === 0 ? 'Any time' : hours.join('; '));

/** The preset that `rules` are, or that they are custom. */
export function presetWords(rules) {
  const found = PRESETS.find((preset) => preset.value === rules.preset);
  return found ? `The ${found.label.toLowerCase()} preset` : 'Custom rules';
}

/**
 * How long the person may sign in, as `{label, value}` for a row of the
 * board: until when they may stay, from when they may sign in, or that they
 * may at any time or not before a manager gives more time. `time` is the
 * console's formatters (`makeTime`).
 */
export function nowWords(rules, time) {
  const at = (ms) => whenWords(ms, time);
  const paused = rules.frozen ? '; their programs are paused' : '';
  if (Number.isFinite(rules.allowed_until_ms)) return { label: 'May stay until', value: at(rules.allowed_until_ms) };
  if (Number.isFinite(rules.next_start_ms)) return { label: 'May sign in from', value: `${at(rules.next_start_ms)}${paused}` };
  if (rules.hours.length === 0) return { label: 'May sign in', value: 'At any time' };
  return { label: 'May sign in', value: `Not until a manager gives more time${paused}` };
}

/** The more time a manager gave, in a line, or null when there is none. */
export const moreWords = (rules, time) => (Number.isFinite(rules.more_until_ms) ? `More time until ${whenWords(rules.more_until_ms, time)}` : null);

// ---- sign-in windows ----------------------------------------------------------------

const DAYS = ['mon', 'tue', 'wed', 'thu', 'fri', 'sat', 'sun'];

/** Whether `text` is days as a window writes them: `daily`, or days and runs of days with commas, as `mon-fri,sun`. */
function daysOk(text) {
  if (text === 'daily') return true;
  return text.split(',').every((item) => {
    const [first, last, ...more] = item.split('-');
    if (more.length > 0 || !DAYS.includes(first)) return false;
    if (last === undefined) return true;
    return DAYS.includes(last) && DAYS.indexOf(first) <= DAYS.indexOf(last);
  });
}

/** The minutes after midnight that `text`, as `07:00`, is: 0 to 1440; null when it is no time. */
function minutesOf(text) {
  const found = /^(\d\d):(\d\d)$/.exec(text);
  if (found === null) return null;
  const [hours, minutes] = [Number(found[1]), Number(found[2])];
  if (minutes > 59 || hours > 24 || (hours === 24 && minutes !== 0)) return null;
  return hours * 60 + minutes;
}

/** A window that has not been filled in: Add a window starts with it. */
export const emptyWindow = () => ({ days: 'daily', from: '07:00', to: '20:00' });

/** The rows of `hours`, as the command writes them (`mon-fri 07:00-20:00`), to be edited: `{days, from, to}` each. */
export function windowsOf(hours) {
  return hours.map((text) => {
    const [days = '', times = ''] = text.split(' ');
    const [from = '', to = ''] = times.split('-');
    return { days, from, to };
  });
}

/** The window `row` as the command takes it. */
export const windowText = (row) => `${row.days.trim()} ${row.from.trim()}-${row.to.trim()}`;

/** Why `row` is no window, in words, or an empty text when it is one: the rule of `Window::parse`. */
export function windowProblem(row) {
  const days = row.days.trim();
  if (!daysOk(days)) return 'Write the days as daily, mon-fri, or days with commas, as sat,sun. A week starts on Monday.';
  const [from, to] = [minutesOf(row.from.trim()), minutesOf(row.to.trim())];
  if (from === null || to === null) return 'Write each time as 07:00, from 00:00 to 24:00.';
  if (from >= to) return 'A window ends after it starts. One across midnight is two windows: until 24:00, and from 00:00 the next day.';
  return '';
}

/** Why the rows `rows` will not do as the sign-in hours, or an empty text: each window, and at most `WINDOWS_MAX`. */
export function hoursProblem(rows) {
  if (rows.length > WINDOWS_MAX) return `An account has at most ${WINDOWS_MAX} windows.`;
  for (const [at, row] of rows.entries()) {
    const problem = windowProblem(row);
    if (problem !== '') return `Window ${at + 1}: ${problem}`;
  }
  return '';
}

/** The `hours` argument for `rows`: the windows with semicolons between, and an empty text for any time. */
export const hoursArg = (rows) => rows.map(windowText).join(';');

// ---- more time ------------------------------------------------------------------------

/** Why `text` is not a number of minutes of more time, in words, or an empty text when it is: 1 to `MORE_MAX`. */
export function moreProblem(text) {
  const minutes = Number(text.trim());
  if (text.trim() === '' || !Number.isInteger(minutes) || minutes < 1 || minutes > MORE_MAX) {
    return `Give a whole number of minutes from 1 to ${MORE_MAX}.`;
  }
  return '';
}

// ---- asks ---------------------------------------------------------------------------

/**
 * The asks of `user asks --json`, in the order the list shows them: those
 * that wait first, the oldest of them first since it has waited longest,
 * then the answered and lapsed ones, the newest first.
 */
export function orderedAsks(asks) {
  const waiting = asks.filter((ask) => ask.state === 'waiting').sort((a, b) => a.asked_ms - b.asked_ms);
  const rest = asks.filter((ask) => ask.state !== 'waiting').sort((a, b) => (b.answered_ms ?? b.asked_ms) - (a.answered_ms ?? a.asked_ms));
  return [...waiting, ...rest];
}

/** Whether `ask` waits for an answer. */
export const isWaiting = (ask) => ask.state === 'waiting';

/** What `ask` is for, as `{title, detail}`: "30 more minutes", the bundle with what it asks for, or an AI client's actions. */
export function askWords(ask) {
  if (ask.kind === 'time') {
    const minutes = ask.minutes ?? 0;
    return { title: `${minutes} more ${minutes === 1 ? 'minute' : 'minutes'}`, detail: '' };
  }
  if (ask.kind === 'ai-actions') return { title: `Actions by ${ask.client}`, detail: 'an AI client' };
  const bundle = ask.install;
  if (!bundle) return { title: ask.kind, detail: '' };
  const title = bundle.update ? `An update to ${bundle.name} ${bundle.version}` : `Install ${bundle.name} ${bundle.version}`;
  const asksFor = bundle.asks_for?.length > 0 ? `asks for ${bundle.asks_for.join(', ')}` : null;
  return { title, detail: [`by ${bundle.publisher}`, asksFor].filter(Boolean).join(' · ') };
}

/**
 * The rows of the Asks list for `asks`, in order: `{id, account, title,
 * detail, asked, state, waiting}`. `time` is the console's formatters
 * (`makeTime`).
 */
export function askRows(asks, time) {
  return orderedAsks(asks).map((ask) => ({
    id: ask.id,
    account: ask.account,
    ...askWords(ask),
    asked: time.when(ask.asked_ms / 1000),
    state: askState(ask),
    waiting: isWaiting(ask),
  }));
}

/** The state of `ask` in words: "Waiting", "Yes, from alice", "No, from alice", "Lapsed". */
export function askState(ask) {
  if (ask.state === 'waiting') return 'Waiting';
  if (ask.state === 'lapsed') return 'Lapsed';
  const word = ask.state === 'yes' ? 'Yes' : 'No';
  return ask.by ? `${word}, from ${ask.by}` : word;
}
