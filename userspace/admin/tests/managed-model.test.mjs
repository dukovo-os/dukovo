// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// lib/managed-model.js (ADRs 1110 to 1113): the rules of a managed account in
// words, the sign-in windows as rows and as the command takes them, the
// managers to choose from, and the asks in the order the list shows them.

import assert from 'node:assert/strict';
import test from 'node:test';

import {
  askRows, askState, askWords, emptyWindow, hoursArg, hoursProblem, hoursWords, installsWords, isManaged,
  KINDS, managerChoices, managersArg, managersProblem, MANAGERS_MAX, mayBeManaged, moreProblem, moreWords,
  namesLine, nowWords, orderedAsks, placesWords, PRESETS, presetWords, windowProblem, windowsOf, windowText,
  WINDOWS_MAX,
} from '../lib/managed-model.js';
import { at, NOW, time } from './accounts-fixtures.mjs';

const person = (name, more = {}) => ({
  name, admin: false, disabled: false, managed: false, ...more,
});

test('the kinds of account and the presets are those of the command, in the order they are offered', () => {
  assert.deepEqual(KINDS.map((kind) => kind.value), ['administrator', 'standard', 'managed']);
  assert.deepEqual(PRESETS.map((preset) => preset.value), ['strict', 'balanced', 'light']);
  assert.equal(PRESETS[0].words, 'Asks before installs, this machine only, 07:00-20:00 daily.');
  assert.equal(PRESETS[1].words, 'Asks before installs, this machine only, any time.');
  assert.equal(PRESETS[2].words, 'Installs freely, this machine and SSH, any time.');
});

test('only an account that is not an administrator\'s and not managed already can be made managed', () => {
  assert.equal(mayBeManaged(person('sam')), true);
  assert.equal(mayBeManaged(person('chase', { admin: true })), false);
  assert.equal(mayBeManaged(person('kid', { managed: true })), false);
  assert.equal(isManaged(person('x', { managed: null })), false, 'what is not told is not taken for managed');
});

test('the managers to choose from are people who are not managed, disabled or the account itself', () => {
  const accounts = [
    person('sam'), person('alice', { admin: true }), person('kid', { managed: true }),
    person('old', { disabled: true }), person('bob'), person('unknown', { managed: null }),
  ];
  assert.deepEqual(managerChoices(accounts, 'bob'), ['alice', 'sam', 'unknown']);
  assert.deepEqual(managerChoices(accounts, null), ['alice', 'bob', 'sam', 'unknown']);
});

test('managers are one to eight', () => {
  assert.ok(managersProblem([]).startsWith('Choose one manager at least'));
  assert.equal(managersProblem(['a']), '');
  assert.equal(managersProblem(Array.from({ length: MANAGERS_MAX }, (_, at) => `m${at}`)), '');
  assert.equal(managersProblem(Array.from({ length: MANAGERS_MAX + 1 }, (_, at) => `m${at}`)), 'An account has at most 8 managers.');
  assert.equal(managersArg(['alice', 'bob']), 'alice,bob');
  assert.deepEqual([[], ['a'], ['a', 'b'], ['a', 'b', 'c']].map(namesLine), ['', 'a', 'a and b', 'a, b and c']);
});

test('the rules are said as a person says them', () => {
  assert.equal(installsWords('allowed'), 'Installs freely');
  assert.equal(installsWords('ask'), 'Asks a manager first');
  assert.equal(installsWords('never'), 'Never installs');
  assert.equal(placesWords(['screen']), 'This machine');
  assert.equal(placesWords(['screen', 'ssh']), 'This machine and SSH');
  assert.equal(placesWords(['ssh', 'screen', 'shares']), 'This machine, SSH and The shared folders');
  assert.equal(placesWords([]), 'Nowhere');
  assert.equal(hoursWords([]), 'Any time');
  assert.equal(hoursWords(['mon-fri 07:00-20:00', 'sat,sun 08:00-12:00']), 'mon-fri 07:00-20:00; sat,sun 08:00-12:00');
  assert.equal(presetWords({ preset: 'strict' }), 'The strict preset');
  assert.equal(presetWords({ preset: 'custom' }), 'Custom rules');
});

test('how long the person may stay is until a time, from a time, any time or not before more time', () => {
  const rules = { hours: ['daily 07:00-20:00'], allowed_until_ms: null, next_start_ms: null, frozen: false };
  assert.deepEqual(nowWords({ ...rules, allowed_until_ms: at(2026, 11, 14, 20, 0) }, time), { label: 'May stay until', value: 'today 8:00 PM' });
  assert.deepEqual(nowWords({ ...rules, next_start_ms: at(2026, 11, 15, 7, 0) }, time), { label: 'May sign in from', value: 'Nov 15 7:00 AM' });
  assert.equal(nowWords({ ...rules, next_start_ms: at(2026, 11, 15, 7, 0), frozen: true }, time).value, 'Nov 15 7:00 AM; their programs are paused');
  assert.deepEqual(nowWords({ ...rules, hours: [] }, time), { label: 'May sign in', value: 'At any time' });
  assert.deepEqual(nowWords(rules, time), { label: 'May sign in', value: 'Not until a manager gives more time' });
  assert.equal(moreWords({ more_until_ms: at(2026, 11, 14, 11, 0) }, time), 'More time until today 11:00 AM');
  assert.equal(moreWords({ more_until_ms: null }, time), null);
  assert.ok(NOW < at(2026, 11, 14, 11, 0));
});

test('a window is read from the command\'s words into rows, and written back as the command takes it', () => {
  const rows = windowsOf(['mon-fri 07:00-20:00', 'sat,sun 08:00-24:00']);
  assert.deepEqual(rows, [{ days: 'mon-fri', from: '07:00', to: '20:00' }, { days: 'sat,sun', from: '08:00', to: '24:00' }]);
  assert.deepEqual(rows.map(windowText), ['mon-fri 07:00-20:00', 'sat,sun 08:00-24:00']);
  assert.equal(hoursArg(rows), 'mon-fri 07:00-20:00;sat,sun 08:00-24:00');
  assert.equal(hoursArg([]), '', 'no windows is any time');
  assert.equal(windowText({ days: ' daily ', from: '07:00 ', to: ' 20:00' }), 'daily 07:00-20:00');
  assert.equal(windowProblem(emptyWindow()), '');
});

test('a window is held to the rule of Window::parse', () => {
  const row = (days, from, to) => ({ days, from, to });
  for (const good of [row('daily', '00:00', '24:00'), row('mon', '07:00', '07:01'), row('mon-fri,sun', '07:00', '20:00'), row('sat,sun', '08:30', '12:00')]) {
    assert.equal(windowProblem(good), '', windowText(good));
  }
  for (const bad of [row('', '07:00', '20:00'), row('weekdays', '07:00', '20:00'), row('fri-mon', '07:00', '20:00'), row('mon-', '07:00', '20:00'), row('mon-tue-wed', '07:00', '20:00'), row('Mon', '07:00', '20:00')]) {
    assert.ok(windowProblem(bad).startsWith('Write the days'), windowText(bad));
  }
  for (const bad of [row('daily', '7:00', '20:00'), row('daily', '07:00', '25:00'), row('daily', '07:60', '20:00'), row('daily', '07:00', '24:30'), row('daily', '07:00', ''), row('daily', 'noon', '20:00')]) {
    assert.ok(windowProblem(bad).startsWith('Write each time'), windowText(bad));
  }
  for (const bad of [row('daily', '20:00', '07:00'), row('daily', '07:00', '07:00')]) {
    assert.ok(windowProblem(bad).startsWith('A window ends after it starts'), windowText(bad));
  }
});

test('the hours are at most fourteen windows, and the first that is wrong is named', () => {
  const window = { days: 'mon', from: '07:00', to: '08:00' };
  assert.equal(hoursProblem(Array.from({ length: WINDOWS_MAX }, () => window)), '');
  assert.equal(hoursProblem(Array.from({ length: WINDOWS_MAX + 1 }, () => window)), 'An account has at most 14 windows.');
  assert.ok(hoursProblem([window, { days: 'x', from: '07:00', to: '08:00' }]).startsWith('Window 2: Write the days'));
  assert.equal(hoursProblem([]), '');
});

test('more time is a whole number of minutes from 1 to 240', () => {
  for (const good of ['1', '30', ' 45 ', '240']) assert.equal(moreProblem(good), '', good);
  for (const bad of ['', ' ', '0', '-5', '241', '1.5', 'half', '1e2x']) assert.ok(moreProblem(bad).startsWith('Give a whole number'), bad);
});

const waiting = (id, asked, more = {}) => ({
  id, account: 'kid', kind: 'time', state: 'waiting', asked_ms: asked, answered_ms: null, by: null, install: null, minutes: 30, ...more,
});

test('the asks that wait come first, the oldest first, then the answered ones, the newest first', () => {
  const asks = [
    waiting(1, 100, { state: 'yes', by: 'alice', answered_ms: 500 }),
    waiting(2, 300),
    waiting(3, 200),
    waiting(4, 50, { state: 'lapsed', answered_ms: 900 }),
    waiting(5, 120, { state: 'no', by: 'chase', answered_ms: 700 }),
  ];
  assert.deepEqual(orderedAsks(asks).map((ask) => ask.id), [3, 2, 4, 5, 1]);
  assert.deepEqual(asks.map((ask) => ask.id), [1, 2, 3, 4, 5], 'the answer\'s own list is not reordered');
});

test('an ask says what it is for and how it stands', () => {
  assert.deepEqual(askWords(waiting(1, 0)), { title: '30 more minutes', detail: '' });
  assert.equal(askWords(waiting(1, 0, { minutes: 1 })).title, '1 more minute');
  assert.deepEqual(askWords(waiting(1, 0, { kind: 'ai-actions', client: 'claw' })), { title: 'Actions by claw', detail: 'an AI client' });
  const install = (more) => waiting(2, 0, {
    kind: 'install', minutes: null, install: {
      id: 'org.example.paint', name: 'Paint', version: '2.1', publisher: 'Example', asks_for: [], update: false, ...more,
    },
  });
  assert.deepEqual(askWords(install({})), { title: 'Install Paint 2.1', detail: 'by Example' });
  assert.deepEqual(askWords(install({ update: true, asks_for: ['the camera', 'the microphone'] })), {
    title: 'An update to Paint 2.1', detail: 'by Example · asks for the camera, the microphone',
  });
  assert.equal(askState(waiting(1, 0)), 'Waiting');
  assert.equal(askState(waiting(1, 0, { state: 'yes', by: 'alice' })), 'Yes, from alice');
  assert.equal(askState(waiting(1, 0, { state: 'no', by: null })), 'No');
  assert.equal(askState(waiting(1, 0, { state: 'lapsed' })), 'Lapsed');
});

test('the rows of the list carry the number, the account, the words and whether the ask waits', () => {
  const rows = askRows([waiting(9, at(2026, 11, 14, 9, 30)), waiting(4, at(2026, 11, 13, 9, 0), { state: 'yes', by: 'alice', answered_ms: at(2026, 11, 13, 9, 5) })], time);
  assert.deepEqual(rows, [
    { id: 9, account: 'kid', title: '30 more minutes', detail: '', asked: '9:30 AM', state: 'Waiting', waiting: true },
    { id: 4, account: 'kid', title: '30 more minutes', detail: '', asked: 'Yesterday 9:00 AM', state: 'Yes, from alice', waiting: false },
  ]);
});
