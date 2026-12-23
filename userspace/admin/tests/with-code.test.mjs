// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The code font for the commands in the words of the machine's programs (lib/with-code.js).

import test from 'node:test';
import assert from 'node:assert/strict';

import { withCode } from '../lib/with-code.js';
import { usePage } from './fake-dom.mjs';

test('a command between backticks is in the code font', (context) => {
  usePage(context);
  const words = withCode('Run `service db start`, or `service db explain`.');
  assert.deepEqual(words.map((one) => one.textContent ?? one), ['Run ', 'service db start', ', or ', 'service db explain', '.']);
  assert.deepEqual([words[1].tag, words[3].tag], ['code', 'code']);
});

test('words without a command, or with a lone backtick, stay as they are', (context) => {
  usePage(context);
  assert.deepEqual(withCode('Nothing to run'), ['Nothing to run']);
  assert.deepEqual(withCode('A lone ` stays'), ['A lone ` stays']);
});
