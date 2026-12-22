// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// Holds what a page asks for to the input schema of admind's registry, so
// that a page that sends what admind would refuse fails its test. Not a test
// itself, and never installed.

import assert from 'node:assert/strict';
import { checkArgs, formFor } from '../lib/schema-model.js';
import { inputSchemas } from './registry.mjs';

/** The input schema of each action, from admind's registry. */
const SCHEMAS = inputSchemas();

/** Fails the test unless `args` are what admind takes for `action`. */
export function heldToSchema(action, args) {
  const form = formFor(SCHEMAS.get(action));
  assert.ok(form.ok, `${action} has a schema the console reads: ${form.why}`);
  assert.deepEqual(checkArgs(form, args ?? {}).map((one) => one.words), [], `${action} ${JSON.stringify(args)}`);
}
