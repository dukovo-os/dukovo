// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The Container card of a service's page (pages/services/container-card.js):
// what the service gives, what an administrator can ask for while it runs,
// the check for known flaws and the removal.

import assert from 'node:assert/strict';
import test from 'node:test';

import { setUnlockSeconds } from '../unlock.js';
import { makeContainerCard, servicePort } from '../pages/services/container-card.js';
import { containerRows } from '../pages/services/container-more.js';
import {
  detail, flaws, makeWorld, NGINX, settle,
} from './containers-more-fixtures.mjs';
import { buttonOf, refusal } from './databases-view.mjs';

const PATH = '/api/1/services/blog/container';
const service = { container: { image: NGINX, ports: ['8080:80', '127.0.0.1:53:53/udp'] } };

async function open(context, more = {}, shown = service) {
  const world = makeWorld(context, { path: '/services/blog', ...more });
  const card = makeContainerCard(world.view, 'blog');
  world.view.main.append(card.menu, card.element);
  card.set(shown);
  return { ...world, card };
}

test('a service\'s ports are written as the containers\' are', () => {
  assert.equal(servicePort('8080:80'), '8080→80');
  assert.equal(servicePort('127.0.0.1:53:53/udp'), '127.0.0.1:53→53/udp');
  assert.equal(servicePort('[::1]:8080:80'), '[::1]:8080→80');
});

test('the rows of an inspect answer are its state, folders and network', () => {
  assert.deepEqual(containerRows(detail()).map((row) => [row.label, row.value ?? row.items.length]), [['State', 'Running'], ['Folders', 3], ['Network', 'blog_default']]);
  assert.equal(containerRows({ state: 'running', mounts: [] })[1].value, 'None');
});

test('a service that runs no container has neither card nor menu', async (context) => {
  const { card } = await open(context, {}, { container: null });
  assert.equal(card.element.hidden, true);
  assert.equal(card.menu.querySelector('.menu-box').hidden, true);
});

test('the card says the image and ports, and asks nothing until Show more', async (context) => {
  const world = await open(context);
  assert.match(world.card.element.textContent, /nginx:1\.29\.3.*8080→80/);
  assert.deepEqual(world.calls, []);
});

test('a person who is no administrator has the image and ports alone', async (context) => {
  const world = await open(context, { session: { admin: false } });
  assert.equal(buttonOf(world.card.element, 'Show more'), undefined);
  assert.equal(world.card.menu.querySelector('.menu-box').hidden, true);
});

test('Show more reads the container, and its image can be checked for known flaws', async (context) => {
  const world = await open(context, { world: { reads: { [PATH]: detail(), [`${PATH}/flaws/${detail().image_id}`]: flaws() } } });
  await world.press(buttonOf(world.card.element, 'Show more'));
  assert.match(world.card.element.textContent, /\/shared\/www → \/usr\/share\/nginx\/html, read-only/);
  await world.press(buttonOf(world.card.element, 'Check for known flaws'));
  await settle();
  assert.match(world.card.element.textContent, /1 high.*1 medium.*openssl/);
});

test('a stopped service has no container to show', async (context) => {
  const world = await open(context, { world: { reads: { [PATH]: refusal('CTR-103', 'no container', 422) } } });
  await world.press(buttonOf(world.card.element, 'Show more'));
  assert.match(world.card.element.textContent, /The service is stopped, so it has no container now\./);
});

test('Remove this service sends forget when asked, and goes to the list', async (context) => {
  const world = await open(context);
  await world.press(world.card.menu.querySelector('button'));
  await world.press(world.card.menu.querySelectorAll('[role="menuitem"]')[0]);
  await settle();
  const forget = world.dialog().querySelector('input');
  forget.checked = true;
  await world.submit();
  assert.deepEqual(world.ranOf('service.remove'), [{ name: 'blog', forget: true }]);
  assert.deepEqual(world.went, ['/services']);
});

test('what needed an unlock goes at a lock, and is read again when the service changes', async (context) => {
  let stopped = false;
  const read = () => {
    if (stopped) throw refusal('CTR-103', 'no container', 422);
    return detail();
  };
  const world = await open(context, { world: { reads: { [PATH]: read } } });
  await world.press(buttonOf(world.card.element, 'Show more'));
  assert.match(world.card.element.textContent, /Running/);
  stopped = true;
  world.card.set({ ...service, state: 'stopped', since_ms: 2 });
  await settle();
  assert.match(world.card.element.textContent, /The service is stopped/);
  setUnlockSeconds(null);
  await settle();
  assert.doesNotMatch(world.card.element.textContent, /The service is stopped|Show less/);
  assert.ok(buttonOf(world.card.element, 'Show more'));
});
