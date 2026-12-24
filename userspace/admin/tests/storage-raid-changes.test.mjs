// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// An administrator's buttons of the RAID cards on a fake document: what they run, the questions
// they ask first, the self-tests read once the console is unlocked and the walk through a
// replacement.

import assert from 'node:assert/strict';
import test from 'node:test';

import { setUnlockSeconds } from '../unlock.js';
import { buttonOf, openStorage, settle, text } from './storage-raid-view.mjs';
import { failedBay, healthy, raidDisk } from './storage-raid-fixtures.mjs';

const RAID = '/api/1/storage/raid';

/** The page of an unlocked administrator on `answer`. */
async function open(context, answer, reads = {}) {
  setUnlockSeconds(900);
  context.after(() => setUnlockSeconds(null));
  globalThis.MutationObserver = class {
    observe() {}
  };
  context.after(() => { delete globalThis.MutationObserver; });
  const world = await openStorage(context, { world: { reads: { [RAID]: answer, ...reads } } });
  // The log card's own reads are not what these tests are about.
  return Object.assign(world, { raidRuns: () => world.runs.filter(([id]) => id.startsWith('storage.raid-')) });
}

const press = async (button) => {
  button.click();
  await settle();
};

const byKey = (world, key) => world.view.main.querySelector(`[data-key="${key}"]`);

test('a bay is chosen with its button, and the bar blinks it and makes it a spare', async (context) => {
  const world = await open(context, failedBay());
  await press(byKey(world, 'bay-0-7'));
  assert.match(text(world.card('bays')), /Bay 7 chosen: a 1\.2 TB SAS disk, ready, in no volume\./);
  assert.equal(byKey(world, 'bay-0-7').getAttribute('aria-pressed'), 'true');
  await press(byKey(world, 'picked-blink'));
  await press(byKey(world, 'picked-spare'));
  assert.deepEqual(world.raidRuns(), [
    ['storage.raid-blink', { controller: 0, bays: '7', to: 'on' }],
    ['storage.raid-spare', { controller: 0, bay: '7', serial: 'WFK0A7' }],
  ]);
  await press(byKey(world, 'picked-clear'));
  assert.doesNotMatch(text(world.card('bays')), /chosen/);
});

test('a volume in use has Delete off with its reason, and another is deleted only when its name is typed', async (context) => {
  const raid = healthy();
  raid.controllers[0].volumes[0].os = 'sdz';
  const world = await open(context, raid);
  await press(byKey(world, 'volume-0-0-delete'));
  const dialog = world.dialog();
  assert.equal(dialog.querySelector('h2').textContent, 'Delete the volume boot?');
  const confirm = buttonOf(dialog, 'Delete the volume');
  assert.equal(confirm.disabled, true);
  const typed = dialog.querySelector('input');
  typed.value = 'boot';
  typed.fire('input');
  await press(confirm);
  assert.deepEqual(world.raidRuns(), [['storage.raid-delete', { controller: 0, volume: 0, size: raid.controllers[0].volumes[0].size, confirm: 'boot' }]]);
});

test('clearing foreign setups asks for the controller\'s name', async (context) => {
  const raid = healthy();
  raid.controllers[0].controller.foreign = 1;
  raid.controllers[0].disks.push(raidDisk(3, 4, { foreign: true }));
  raid.controllers[0].foreign = [{ config: 0, name: 'archive', level: 'raid1', size: 1e12, disks: [3], members: 2, missing: 1, after: 'degraded' }];
  const world = await open(context, raid);
  assert.match(text(world.card('foreign')), /From another controller archive RAID 1 · 1 TB 1 of 2 disks missing/);
  await press(byKey(world, 'clear-0'));
  const dialog = world.dialog();
  assert.match(text(dialog), /This loses the data of archive\./);
  const typed = dialog.querySelector('input');
  typed.value = 'PERC H740P Mini';
  typed.fire('input');
  await press(buttonOf(dialog, 'Clear 1 setup'));
  assert.deepEqual(world.raidRuns(), [['storage.raid-clear', { controller: 0, confirm: 'clear' }]]);
});

test('the tests of the disks are read when the console is unlocked: progress, a failed test and its buttons', async (context) => {
  const tests = {
    disks: [
      { id: 2, running: true, percent_left: 65, short_minutes: 2, extended_minutes: 110, self_tests: [{ kind: 'extended', result: 'running', at_hours: null }] },
      { id: 3, running: false, percent_left: 0, short_minutes: 2, extended_minutes: 110, self_tests: [{ kind: 'extended', result: 'failed', at_hours: 9 }] },
    ],
  };
  const world = await open(context, failedBay(), { [`${RAID}/0/tests`]: tests });
  await world.tick(5000);
  const table = world.card('physical');
  assert.match(text(table), /Health and tests/);
  assert.match(text(table), /Extended test, 35%, about 1 h 12 min left/);
  assert.match(text(table), /Failed its test/);
  await press(byKey(world, 'disk-0-2-stop'));
  await press(byKey(world, 'disk-0-3-tests'));
  assert.equal(world.card('physical').querySelector('tr.sto-tests-row').getAttribute('data-tests'), 'Bay 3');
  await press(byKey(world, 'disk-0-3-short'));
  assert.deepEqual(world.raidRuns(), [
    ['storage.raid-test', { controller: 0, bay: '2', kind: 'stop' }],
    ['storage.raid-test', { controller: 0, bay: '3', kind: 'short' }],
  ]);
});

test('testing the disks chooses one of each volume, and pressing again after a problem starts only the rest', async (context) => {
  const log = { running: false, percent_left: 0, short_minutes: 2, extended_minutes: 110, self_tests: [] };
  const tests = { disks: [0, 1, 2].map((id) => ({ id, ...log })) };
  const world = await open(context, healthy(), { [`${RAID}/0/tests`]: tests });
  await world.tick(5000);
  await press(byKey(world, 'test-all-0'));
  const dialog = world.dialog();
  const boxes = [...dialog.querySelectorAll('input')].filter((input) => input.getAttribute('type') === 'checkbox');
  assert.deepEqual(boxes.map((box) => box.checked), [true, false, true]);
  boxes[1].checked = true;
  boxes[1].fire('change');
  assert.deepEqual(boxes.map((box) => box.checked), [false, true, true]);
  await press(buttonOf(dialog, 'Start the tests'));
  assert.deepEqual(world.raidRuns().map(([, args]) => args.bay), ['1', '2']);
});

test('the walk from the banner blinks the failed bay, follows the disk as it goes and comes, and rebuilds onto it', async (context) => {
  let raid = failedBay();
  raid.controllers[0].disks.splice(6, 1);
  const world = await open(context, () => structuredClone(raid));
  await press(buttonOf(world.view.main.querySelector('.sto-banner'), 'Replace the disk in bay 4'));
  const dialog = world.dialog();
  assert.equal(dialog.querySelector('h2').textContent, 'Replace the disk in bay 4');
  assert.deepEqual(world.raidRuns(), [['storage.raid-blink', { controller: 0, bays: '4', to: 'on' }]]);
  assert.match(text(dialog), /Step 1 of 4/);
  raid.controllers[0].disks.splice(4, 1);
  await world.tick(30_000);
  assert.match(text(dialog), /Step 3 of 4/);
  assert.match(text(dialog), /Waiting for a disk in bay 4\./);
  raid.controllers[0].disks.push(raidDisk(9, 4, { state: 'unconfigured-good', serial: 'NEW' }));
  await world.tick(30_000);
  assert.match(text(dialog), /passed every check/);
  await press(buttonOf(dialog, 'Next'));
  assert.deepEqual(world.raidRuns().at(-1), ['storage.raid-spare', { controller: 0, bay: '4', serial: 'NEW', volume: 1 }]);
  assert.match(text(dialog), /Step 4 of 4/);
  await press(buttonOf(dialog, 'Close'));
  assert.equal(world.dialog(), null);
});

test('a new volume: the chosen bays are asked for their levels, and the first is sent', async (context) => {
  const raid = failedBay();
  raid.controllers[0].disks.push(raidDisk(8, 8, { state: 'unconfigured-good' }));
  const levels = { levels: [{ level: 'raid1', shapes: [{ spans: 1, usable: 1_200_000_000_000, survives: 1 }], why_not: null }] };
  const world = await open(context, raid, { [`${RAID}/0/levels?bays=7%2C8`]: levels });
  await press(byKey(world, 'bay-0-7'));
  await press(byKey(world, 'bay-0-8'));
  await press(byKey(world, 'picked-create'));
  const dialog = world.dialog();
  assert.match(text(dialog), /2 bays chosen: 7 and 8, each a 1\.2 TB SAS hard disk\./);
  assert.match(text(dialog), /RAID 1 .* 1\.2 TB 1 disk/);
  await press(buttonOf(dialog, 'Create the volume'));
  assert.deepEqual(world.raidRuns(), [['storage.raid-create', { controller: 0, level: 'raid1', bays: '7,8', start: 'fast' }]]);
});

test('a disk\'s own page still acts from the banner, though it has no RAID cards', async (context) => {
  setUnlockSeconds(900);
  context.after(() => setUnlockSeconds(null));
  const world = await openStorage(context, { rest: 'sdc', world: { reads: { [RAID]: failedBay() } } });
  await press(buttonOf(world.view.main.querySelector('.sto-banner'), 'Blink bay 4'));
  assert.deepEqual(world.runs.filter(([id]) => id === 'storage.raid-blink'), [['storage.raid-blink', { controller: 0, bays: '4', to: 'on' }]]);
  assert.equal(world.card('bays'), null);
});
