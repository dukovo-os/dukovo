// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// Volumes (pages/containers/volumes.js): size and use from `usage`, making,
// removing and removing the unused ones.

import assert from 'node:assert/strict';
import test from 'node:test';

import {
  MINE, openPage, typeIn, volumes,
} from './containers-more-fixtures.mjs';
import { buttonOf, fieldOf, refusal } from './databases-view.mjs';

const open = (context, more) => openPage(context, 'volumes.js', { path: '/containers/volumes', ...more });
const rows = (world) => world.view.main.querySelectorAll('tbody tr').map((row) => row.querySelectorAll('td').map((cell) => cell.textContent));
const remove = (world, name) => world.view.main.querySelectorAll('button').find((one) => one.getAttribute('aria-label') === `Remove ${name}`);

test('each volume has its size and use, and one in use cannot be removed', async (context) => {
  const world = await open(context);
  assert.deepEqual(rows(world).map((row) => [row[0], row[2], row[3]]), [['blog_db', '1.1 GB', '1 container'], ['old-test', '12 MB', 'Nothing']]);
  assert.ok(remove(world, 'blog_db').hasAttribute('disabled'));
  assert.ok(!remove(world, 'old-test').hasAttribute('disabled'));
});

test('without a usage the volumes are listed with their size not known', async (context) => {
  const world = await open(context, { world: { reads: { [`${MINE}/usage`]: refusal('CTR-114', 'no') } } });
  assert.deepEqual(rows(world).map((row) => row[2]), ['Not known', 'Not known']);
});

test('Make a volume sends its name', async (context) => {
  const world = await open(context);
  await world.press(buttonOf(world.head, 'Make a volume'));
  typeIn(fieldOf(world.dialog(), 'Name'), 'data');
  await world.submit();
  assert.deepEqual(world.ranOf('containers.volume-create'), [{ volume: 'data' }]);
});

test('removing a volume, and removing the unused ones, say that the data is lost', async (context) => {
  const world = await open(context);
  await world.press(remove(world, 'old-test'));
  assert.match(world.dialog().textContent, /cannot be got back/);
  await world.submit();
  await world.press(buttonOf(world.view.main, 'Remove unused volumes'));
  assert.match(world.dialog().textContent, /cannot be got back/);
  assert.match(world.dialog().textContent, /the ones you named too, with all the data in them/);
  await world.submit();
  assert.deepEqual(world.ranOf('containers.volume-remove'), [{ volume: 'old-test' }]);
  assert.deepEqual(world.ranOf('containers.volume-prune'), [{}]);
});

test('a volume page with none says so', async (context) => {
  const world = await open(context, { world: { reads: { [`${MINE}/volumes`]: [] } } });
  assert.match(world.view.main.textContent, /There is no volume yet\./);
});

test('after another volume comes above it, the focus stays on the same volume\'s Remove', async (context) => {
  let made = false;
  const more = () => [...(made ? [{ name: 'aaa', driver: 'local', created: '2026-11-01T10:00:00Z' }] : []), ...volumes()];
  const world = await open(context, { world: { reads: { [`${MINE}/volumes`]: more } } });
  remove(world, 'old-test').focus();
  made = true;
  await world.emit('change', {});
  assert.equal(world.view.main.querySelectorAll('tbody tr').length, 3);
  assert.equal(globalThis.document.activeElement.getAttribute('aria-label'), 'Remove old-test');
});
