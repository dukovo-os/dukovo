// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// A disk's bay on the Storage page, on a fake document: where the disk is, the
// switch of its light, taking it out, looking for disks, and the light of the
// disk to pull out of a mirror.

import assert from 'node:assert/strict';
import test from 'node:test';

import { makeRunner } from '../lib/action.js';
import { usesOf } from '../pages/storage/bay-model.js';
import { disk, show, showFailing, stick } from './storage-fixtures.mjs';
import { buttonOf, openStorage, settle, text } from './storage-raid-view.mjs';

/** The `bay` of a SATA disk in port `number`, as `storage show` gives it. */
const port = (number, more = {}) => ({
  place: 'port', number, controller: '0000:00:17.0', light: 'ahci', locate: false, removable: true, ...more,
});

/** `show` with sdc, a disk with nothing on it, and sdb of the mirror in ports of their own. */
function withBays(bay = port('3'), answer = show()) {
  answer.disks = answer.disks.map((one) => {
    if (one.name === 'sdc') return { ...stick(), bay };
    return { ...one, bay: one.name === 'sdb' ? port('2') : null };
  });
  return answer;
}

const open = async (context, rest, answer, { session = {} } = {}) => {
  globalThis.MutationObserver = class {
    observe() {}
  };
  context.after(() => { delete globalThis.MutationObserver; });
  const world = await openStorage(context, { rest, session, world: { reads: { '/api/1/storage': answer } } });
  world.went = [];
  world.notices = [];
  world.view.go = (path) => world.went.push(path);
  world.view.notice = (words) => world.notices.push(words);
  return world;
};

const panel = (world) => world.view.main.querySelector('#disk');

const press = async (root, words) => {
  buttonOf(root, words).click();
  await settle();
};

test('a disk in a bay says where it is and has the switch of its light and Take out', async (context) => {
  const world = await open(context, 'sdc', withBays());
  assert.match(text(panel(world)), /Where it is SATA port 3/);
  await press(panel(world), 'Blink bay light');
  assert.deepEqual(world.runs, [['storage.disk-blink', { disk: 'sdc', to: 'on' }]]);
  assert.ok(buttonOf(panel(world), 'Take out…'));
});

test('a light that is on is turned off by the same switch', async (context) => {
  const world = await open(context, 'sdc', withBays(port('3', { locate: true })));
  await press(panel(world), 'Stop blinking');
  assert.deepEqual(world.runs, [['storage.disk-blink', { disk: 'sdc', to: 'off' }]]);
});

test('a disk with no bay, no light or no way out has no button for it, and a reader has none', async (context) => {
  for (const [bay, admin, blink, takeOut] of [
    [null, true, false, false],
    [port('3', { light: null }), true, false, true],
    [port('3', { removable: false }), true, true, false],
    [port('3'), false, false, false],
  ]) {
    const world = await open(context, 'sdc', withBays(bay), { session: { admin } });
    assert.equal(Boolean(buttonOf(panel(world), 'Blink bay light')), blink);
    assert.equal(Boolean(buttonOf(panel(world), 'Take out…')), takeOut);
  }
});

test('taking out a disk that nothing uses asks, runs, says so and goes back to the Storage page', async (context) => {
  const world = await open(context, 'sdc', withBays());
  await press(panel(world), 'Take out…');
  assert.match(text(world.dialog()), /The disk stops and leaves the list\. Its bay light blinks until it is out\./);
  await press(world.dialog(), 'Take out');
  assert.deepEqual(world.runs, [['storage.disk-remove', { disk: 'sdc' }]]);
  assert.deepEqual(world.went, ['/storage']);
});

test('with no light, the question says where the disk is', async (context) => {
  const world = await open(context, 'sdc', withBays(port('3', { light: null })));
  await press(panel(world), 'Take out…');
  assert.match(text(world.dialog()), /leaves the list\. It is on SATA port 3\./);
});

test('a removal that runs as a task is reported when the task has ended, and not as done when it failed', async (context) => {
  for (const [state, went, said] of [['done', ['/storage'], 'sdc can be taken out now'], ['failed', [], 'sdc was not taken out.']]) {
    const world = await open(context, 'sdc', withBays());
    world.view.api.run = async () => ({ ok: true, task: 7 });
    world.answers['/api/1/tasks/7'] = { id: 7, state: 'running' };
    await press(panel(world), 'Take out…');
    await press(world.dialog(), 'Take out');
    assert.deepEqual(world.notices, []);
    for (const listener of world.listeners.task) listener({ id: 7, state });
    await settle();
    assert.deepEqual([world.went, world.notices], [went, [said]]);
  }
});

test('a disk in use says by what, and offers only to close', async (context) => {
  const answer = withBays();
  answer.disks.find((one) => one.name === 'sdc').partitions = [{ name: 'sdc1', start: 2048, size: 1e9, type: 'linux', filesystem: 'ext4', mounts: ['/media/photos'] }];
  const world = await open(context, 'sdc', answer);
  await press(panel(world), 'Take out…');
  assert.match(text(world.dialog()), /sdc is in use.*sdc1: mounted at \/media\/photos/);
  assert.deepEqual(world.dialog().querySelectorAll('button[type="submit"]').map((one) => text(one)), ['Close']);
  assert.deepEqual(world.runs, []);
});

test('what uses a disk is its volumes, its swap space and where it is mounted', () => {
  assert.deepEqual(usesOf(show().disks[2], show()), ['sdb1: part of the data mirror']);
  const used = disk('sdd', 'A disk', 1e12, [
    { name: 'sdd1', type: 'swap', mounts: [] },
    { name: 'sdd2', type: 'linux', filesystem: 'ext4', mounts: ['/media/a', '/media/b'] },
    { name: 'sdd3', type: 'linux', filesystem: 'ext4', mounts: [] },
  ]);
  assert.deepEqual(usesOf(used, show()), ['sdd1: swap space', 'sdd2: mounted at /media/a and /media/b']);
});

test('the other disks of an NVMe card count as in use with it', async (context) => {
  const slot = { place: 'slot', number: '3', controller: '0000:41:00.0', light: null, locate: false, removable: true };
  const answer = show();
  answer.disks = answer.disks.map((one) => ({ ...one, bay: ['nvme0', 'sdc'].includes(one.name) ? slot : null }));
  const world = await open(context, 'sdc', answer);
  await press(panel(world), 'Take out…');
  assert.match(text(world.dialog()), /nvme0n1p2: part of the system/);
});

test('a look for disks names the new ones, or says that there is none', async (context) => {
  for (const [added, said] of [[[], 'No new disk was found.'], [[disk('sdd', 'New', 1e12, [], { bay: port('4') })], 'sdd was found.']]) {
    const world = await open(context, '', withBays());
    const after = withBays();
    after.disks.push(...added);
    world.answers['/api/1/storage'] = after;
    const look = world.head().buttons.find((one) => one.textContent === 'Look for disks');
    look.click();
    await settle();
    assert.deepEqual(world.runs, [['storage.rescan', {}]]);
    assert.deepEqual(world.notices, [said]);
  }
});

test('only an administrator of a machine that knows of bays is offered a look for disks', async (context) => {
  for (const [answer, admin, offered] of [[withBays(), true, true], [withBays(), false, false], [show(), true, false]]) {
    const world = await open(context, '', answer, { session: { admin } });
    assert.equal(world.head().buttons.some((one) => one.textContent === 'Look for disks'), offered);
  }
});

test('the steps to replace a mirror disk light the bay of the failing one', async (context) => {
  const world = await open(context, '', withBays(port('3'), showFailing()));
  await press(world.view.main.querySelector('.sto-banner'), 'How to replace a mirror disk');
  assert.match(text(world.dialog()), /The disk to replace is sdb, on SATA port 2\./);
  await press(world.dialog(), 'Blink its bay light');
  assert.deepEqual(world.runs, [['storage.disk-blink', { disk: 'sdb', to: 'on' }]]);
  assert.ok(buttonOf(world.dialog(), 'Stop blinking'));
});

test('a page that gives empty words for done says the outcome itself, so the runner says nothing', async () => {
  const notices = [];
  const run = makeRunner({
    request: async () => ({ done: true, changed: true }),
    actions: async () => [{ id: 'storage.rescan', title: 'Look for disks', method: 'POST', path: '/api/1/storage/rescan', changes: true }],
    session: () => ({ admin: true }),
    askToUnlock: async () => true,
    notice: (words) => notices.push(words),
    isOffline: () => false,
  });
  assert.equal((await run('storage.rescan', {}, { words: { done: '' } })).ok, true);
  assert.deepEqual(notices, []);
});
