// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// Secrets (pages/containers/secrets.js): names and containers, never values,
// and the warning before one is removed whose container is still there.

import assert from 'node:assert/strict';
import test from 'node:test';

import { MINE, openPage } from './containers-more-fixtures.mjs';
import { refusal } from './databases-view.mjs';

const open = (context, more) => openPage(context, 'secrets.js', { path: '/containers/secrets', ...more });
const remove = (world, name) => world.view.main.querySelectorAll('button').find((one) => one.getAttribute('aria-label') === `Remove ${name}`);
const rows = (world) => world.view.main.querySelectorAll('tbody tr').map((row) => row.querySelectorAll('td').map((cell) => cell.textContent));

test('each secret names the container it was made for, linked while it is there', async (context) => {
  const world = await open(context);
  assert.deepEqual(rows(world).map((row) => row.slice(0, 2)), [['db-DB_PASSWORD', 'db'], ['gone-KEY', 'gone, which is gone']]);
  assert.equal(world.view.main.querySelector('tbody a').getAttribute('href'), '/containers/yours/db');
  assert.match(world.view.main.textContent, /never shown again/);
});

test('removing a secret whose container is there warns that it will not start', async (context) => {
  const world = await open(context);
  await world.press(remove(world, 'db-DB_PASSWORD'));
  assert.match(world.dialog().textContent, /The container db is still there.*does not start again without it/);
  await world.submit();
  await world.press(remove(world, 'gone-KEY'));
  assert.doesNotMatch(world.dialog().textContent, /still there/);
  await world.submit();
  assert.deepEqual(world.ranOf('containers.secret-remove'), [{ secret: 'db-DB_PASSWORD' }, { secret: 'gone-KEY' }]);
});

test('with the containers not read, the warning is given', async (context) => {
  const world = await open(context, { world: { reads: { [MINE]: refusal('CTR-114', 'no') } } });
  await world.press(remove(world, 'gone-KEY'));
  assert.match(world.dialog().textContent, /still there/);
});
