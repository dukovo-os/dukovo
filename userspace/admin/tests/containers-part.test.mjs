// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The parts of the Containers page that the shell uses: the badge, the
// Overview's things to look at and the palette's rows.

import assert from 'node:assert/strict';
import test from 'node:test';

import { count } from '../pages/containers/badge.js';
import { needs } from '../pages/containers/overview.js';
import { providers } from '../pages/containers/palette.js';
import { PAGES } from '../pages.js';
import { setUnlockSeconds } from '../unlock.js';
import { machine, mine } from './containers-fixtures.mjs';
import { fakeCx } from './overview-fixtures.mjs';

const answers = () => ({ '/api/1/containers/mine': mine(), '/api/1/containers/machine': machine() });

/** A shell context for the parts, unlocked or not until the test ends. */
function cxOf(context, { unlocked = true, admin = true, given = answers() } = {}) {
  setUnlockSeconds(unlocked ? 900 : null);
  context.after(() => setUnlockSeconds(null));
  return fakeCx(given, { name: 'alice', admin });
}

test('the badge counts the containers in trouble, the machine\'s only while unlocked', async (context) => {
  const cx = cxOf(context);
  assert.deepEqual(await count(cx), { count: 2, label: 'in trouble', kind: 'bad' });
  const locked = cxOf(context, { unlocked: false });
  assert.equal(await count(locked), null);
  assert.deepEqual(locked.calls, ['/api/1/containers/mine']);
});

test('a person who is no administrator never has the machine\'s read', async (context) => {
  const cx = cxOf(context, { admin: false });
  await needs(cx);
  assert.deepEqual(cx.calls, ['/api/1/containers/mine']);
});

test('the parts share one read', async (context) => {
  const cx = cxOf(context);
  await Promise.all([count(cx), needs(cx), providers[0].items(cx)]);
  assert.deepEqual(cx.calls, ['/api/1/containers/mine', '/api/1/containers/machine']);
});

test('the Overview has each container in trouble, with how many of its owner run and are stopped', async (context) => {
  const items = await needs(cxOf(context));
  assert.deepEqual(items.map((item) => [item.title, item.severity, item.href]), [
    ['The container blog-app-1 is unhealthy', 'warn', '/containers/machine/blog-app-1'],
    ['The container importer failed: exited (status 1)', 'bad', '/containers/machine/importer'],
  ]);
  assert.equal(items[0].detail, 'The machine\'s: 3 running, 1 stopped, 2 in trouble.');
});

test('a machine with no Podman has nothing to count, and another failure is told', async (context) => {
  const missing = () => { throw Object.assign(new Error('no'), { id: 'CTR-101' }); };
  assert.equal(await count(cxOf(context, { given: { '/api/1/containers/mine': missing, '/api/1/containers/machine': missing } })), null);
  await assert.rejects(count(cxOf(context, { given: {} })));
});

test('the palette has each container\'s page and what can be done with it, under its owner\'s action', async (context) => {
  const items = await providers[0].items(cxOf(context));
  const of = (key) => items.find((item) => item.key === key);
  assert.equal(of('mine:db').href, '/containers/yours/db');
  assert.equal(of('machine:blog-web-1').title, 'blog-web-1 (the machine\'s)');
  assert.deepEqual([of('start:mine:db').action, of('start:mine:db').args], ['containers.start', { name: 'db' }]);
  assert.deepEqual([of('stop:machine:blog-web-1').action, of('restart:machine:blog-web-1').action], ['containers-machine.stop', 'containers-machine.restart']);
  assert.equal(of('stop:mine:db'), undefined);
  assert.equal(of('start:machine:cache'), undefined);
  assert.equal(new Set(items.map((item) => item.key)).size, items.length);
  assert.equal((await providers[1].items(cxOf(context)))[0].href, '/containers?run');
});

test('the entry is after Services, with its pages beneath it', () => {
  const entry = PAGES.find((page) => page.id === 'containers');
  assert.equal(entry.nav.order, 95);
  assert.deepEqual(entry.children.map((child) => child.title), ['Images', 'Networks', 'Volumes', 'Secrets']);
});

test('an owner whose list cannot be read does not take the others\' numbers with it', async (context) => {
  const broken = () => { throw Object.assign(new Error('The store is broken'), { id: 'CTR-114', title: 'The store is broken' }); };
  const cx = cxOf(context, { given: { '/api/1/containers/mine': mine(), '/api/1/containers/machine': broken } });
  const items = await needs(cx);
  assert.deepEqual(items.map((item) => [item.title, item.detail]), [['Containers could not be read', 'The machine\'s: The store is broken']]);
});
