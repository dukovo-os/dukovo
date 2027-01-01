// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What the Encryption page says of `encrypt status system --json` and how it
// finds the recovery key in an action's answer.

import assert from 'node:assert/strict';
import test from 'node:test';

import {
  keyRows, lastDigits, pinProblem, progressOf, recoveryKeyOf,
} from '../pages/storage/encryption-model.js';

const KEY = '100001-200002-300003-400004-500005-600006-700007-712345';

test('the progress is a percent, what is left and about how long, and never over 100', () => {
  const found = progressOf({ left: 300e9, all: 400e9, seconds_left: 7260, stopped: null });
  assert.equal(found.percent, 25);
  assert.equal(found.words, '25 percent done, 300.0 GB left, about 2 h 1 min');
  assert.equal(progressOf({ left: 0, all: 0, seconds_left: null }).percent, 100);
  assert.equal(progressOf({ left: 5, all: 10, seconds_left: 5 }).words, '50 percent done, 5 B left, about 1 min');
  assert.equal(progressOf(null), null);
  assert.equal(progressOf({ left: -1, all: 10 }), null);
});

test('the recovery key is taken from the command\'s JSON line, and nothing else passes for one', () => {
  const line = `{"format":1,"recovery_key":"${KEY}"}`;
  assert.equal(recoveryKeyOf({ done: true, output: ['encrypt: writing over the swap area', line] }), KEY);
  assert.equal(recoveryKeyOf({ output: ['{"recovery_key":""}', 'null', '{'] }), null);
  assert.equal(recoveryKeyOf({}), null);
});

test('the key is shown as two rows of four groups and its last six digits are asked for', () => {
  assert.deepEqual(keyRows(KEY), ['100001-200002-300003-400004', '500005-600006-700007-712345']);
  assert.equal(lastDigits(KEY), '712345');
});

test('a PIN is empty for none, else at least 6 characters', () => {
  assert.equal(pinProblem(''), null);
  assert.equal(pinProblem('123456'), null);
  assert.match(pinProblem('12345'), /at least 6/);
});
