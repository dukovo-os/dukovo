// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The models of the changes to a RAID controller: what a disk or a volume offers in the state it
// is in and why something is off, the setups from another controller, the patrol read, the disks'
// self-tests, the volume to create and the walk through a replacement. The fields are those of
// `storage raid --json` (raid.rs).

import assert from 'node:assert/strict';
import test from 'node:test';

import { makeTime } from '../lib/time.js';
import {
  bayWord, bayWords, diskActions, foreignModel, pageBanner, pagePill, patrolWords, pickedBar, testable, testState, typedFor, volumeActions,
} from '../pages/storage/raid-actions-model.js';
import {
  chosenWords, createArgs, offersOf, preselect, sizeOf, stripeChoices, stripes, survivesWords,
} from '../pages/storage/create-model.js';
import { bayState } from '../pages/storage/raid-model.js';
import { replaceState, startOf } from '../pages/storage/replace-model.js';
import { failedBay, healthy, NOW, raidDisk } from './storage-raid-fixtures.mjs';

const time = makeTime('UTC', () => NOW * 1000);
const show = { disks: [{ name: 'sdb', partitions: [{ name: 'sdb1' }] }], volumes: [{ label: 'dukovo-data', devices: ['sdb1'] }] };

/** The actions of the disk in bay `slot`, as `id` or `id (why it is off)`. */
const offered = (entry, slot, storage = null) => diskActions(entry, entry.disks.find((disk) => disk.slot === slot), storage)
  .map((one) => `${one.id}${one.volume === null ? '' : `:${one.volume}`}${one.off ? ` (${one.off})` : ''}`);

const server = () => failedBay().controllers[0];

test('a disk offers what its state allows, and says why something a person would look for is off', () => {
  const entry = server();
  entry.controller.jbod = true;
  assert.deepEqual(offered(entry, 7), ['blink', 'spare', 'spare:0', 'spare:1', 'without-raid', 'create', 'remove']);
  assert.deepEqual(offered(entry, 4), ['blink', 'replace', 'online (The volume data still works, so the disk is rebuilt instead)', 'rebuild', 'remove']);
  assert.deepEqual(offered(entry, 6), ['blink', 'offline (It is being rebuilt)', 'remove (It is being rebuilt)']);
  assert.deepEqual(offered(entry, 2), ['blink', 'offline', 'remove (It is in the volume data: take it offline first)']);
  // data has lost a disk, so one more offline takes it away, which is refused while the system uses it.
  assert.match(offered(entry, 2, show)[1], /^offline \(Taking it offline would take the volume data offline, and it is in use\)$/);
  entry.controller.jbod = false;
  assert.match(offered(entry, 7)[4], /cannot use a disk without RAID/);
});

test('an offline volume\'s disk is brought online and not rebuilt, and a foreign or a passed-through disk has its own reasons', () => {
  const entry = server();
  entry.volumes[1].state = 'offline';
  assert.deepEqual(offered(entry, 4), ['blink', 'replace', 'online', 'remove']);
  entry.disks[7].foreign = true;
  assert.match(offered(entry, 7)[1], /^spare \(It holds a RAID setup from another controller/);
  const direct = healthy().controllers[0];
  assert.deepEqual(offered(direct, 2, show), ['blink', 'with-raid (The volume data is on it)', 'remove (The volume data is on it)']);
  direct.disks[2].state = 'hot-spare';
  assert.deepEqual(offered(direct, 2), ['blink', 'unspare', 'remove (It is a hot spare: stop it being one first)']);
});

test('a volume in use is not deleted, and its blink is off again when every member blinks', () => {
  const entry = server();
  const actions = volumeActions(entry, entry.volumes[1], show);
  assert.deepEqual(actions.map((one) => one.id), ['blink', 'rename', 'cache', 'delete']);
  assert.equal(actions[3].off, 'Delete is refused while the volume data is mounted on it.');
  assert.equal(volumeActions(entry, entry.volumes[1], null)[3].off, null);
  for (const disk of entry.disks) disk.blink = true;
  assert.equal(volumeActions(entry, entry.volumes[1])[0].label, 'Stop blinking');
});

test('a bay is named with its backplane only when there is more than one', () => {
  const entry = server();
  assert.equal(bayWord(entry, entry.disks[4]), '4');
  entry.disks.push(raidDisk(8, 0, { enclosure: 33, index: 1, bay: 'Bay 0, backplane 2' }));
  assert.equal(bayWord(entry, entry.disks[4]), '0:4');
  assert.equal(bayWord(entry, entry.disks[8]), '1:0');
  assert.equal(bayWords(entry, [entry.disks[4], entry.disks[8]]), '0:4,1:0');
});

test('the chosen bays: one has its own actions, several go into a volume only when all are ready', () => {
  const entry = server();
  const one = pickedBar(entry, [entry.disks[7]]);
  assert.equal(`${one.lead} ${one.words}`, 'Bay 7 chosen: a 1.2 TB SAS disk, ready, in no volume.');
  assert.deepEqual(one.actions.map((action) => action.label), ['Blink bay 7', 'Make it a hot spare', 'Create a RAID volume…']);
  const two = pickedBar(entry, [entry.disks[2], entry.disks[7]]);
  assert.match(two.actions[1].off, /^Only disks that show Ready/);
  assert.equal(pickedBar(entry, []), null);
});

const foreign = () => {
  const entry = healthy().controllers[0];
  entry.controller.foreign = 2;
  entry.disks.push(raidDisk(3, 4, { foreign: true }), raidDisk(4, 5, { foreign: true }), raidDisk(5, 7, { foreign: true }));
  entry.foreign = [
    { config: 0, name: 'archive', level: 'raid1', size: 1_200_000_000_000, disks: [3, 4], members: 2, missing: 0, after: 'optimal' },
    { config: 1, name: 'media', level: 'raid5', size: 2_400_000_000_000, disks: [5], members: 3, missing: 2, after: 'offline' },
  ];
  return entry;
};

test('setups from another controller: what each volume is, what an import does, and the banner and pill', () => {
  const found = foreignModel(foreign());
  assert.equal(found.bays, 'bays 4, 5 and 7');
  assert.deepEqual(found.volumes.map((volume) => [volume.name, volume.head, volume.state.word, volume.bays, volume.importable]), [
    ['archive', 'RAID 1 · 1.2 TB', 'Complete', '4 and 5, 2 of its 2 disks', true],
    ['media', 'RAID 5 · 2.4 TB', '2 of 3 disks missing', '7, 1 of its 3 disks', false],
  ]);
  const raid = { controllers: [foreign()] };
  const banner = pageBanner(raid, { time, admin: true });
  assert.equal(banner.lead, 'Bays 4, 5 and 7 hold RAID volumes made on another controller.');
  assert.deepEqual(banner.buttons.map((one) => one.label), ['See what is on them', 'Blink bays 4, 5 and 7']);
  assert.deepEqual(pageBanner(raid, { time }).buttons.map((one) => one.label), ['See what is on them']);
  assert.deepEqual(pagePill(raid), { words: '2 foreign setups', kind: 'warn' });
  assert.equal(bayState(raid.controllers[0], raid.controllers[0].disks[3]).sub, 'archive · RAID 1');
  assert.equal(foreignModel(healthy().controllers[0]), null);
});

test('the patrol read says its schedule and whether it runs, and offers the other of start and stop', () => {
  const patrol = { mode: 'auto', every: 7 * 86400, continuous: false, next_in: 3600, state: 'stopped', runs: 4 };
  assert.match(patrolWords(patrol, time, NOW).value, /^Every 7 days · next /);
  assert.equal(patrolWords(patrol, time, NOW).action.id, 'patrol-start');
  assert.equal(patrolWords({ ...patrol, mode: 'off', state: 'active' }, time, NOW).value, 'Off · running now');
  assert.equal(patrolWords({ ...patrol, state: 'active' }, time, NOW).action.id, 'patrol-stop');
  assert.equal(patrolWords(null, time, NOW), null);
});

const logged = (more) => ({
  id: 3, running: false, percent_left: 0, short_minutes: 2, extended_minutes: 110, self_tests: [{ kind: 'short', result: 'passed', at_hours: 21804 }], ...more,
});

test('a self-test says its last result, its progress and time left, or that the disk runs none', () => {
  assert.equal(testState(logged(), time.duration).line, 'Short test passed at hour 21,804');
  assert.equal(testState(logged(), time.duration).extended, 'Extended test, about 1 h 50 min');
  const running = testState(logged({ running: true, percent_left: 65, self_tests: [{ kind: 'extended', result: 'running', at_hours: null }] }), time.duration);
  assert.deepEqual([running.percent, running.line], [35, 'Extended test, 35%, about 1 h 12 min left']);
  assert.equal(testState(logged({ self_tests: [{ kind: 'extended', result: 'failed', at_hours: 5 }] }), time.duration).failed, 'extended');
  assert.equal(testState(logged({ self_tests: [] }), time.duration).line, 'Never tested');
  assert.equal(testState(logged({ self_tests: null }), time.duration).runs, false);
});

test('one disk of a volume is tested at a time', () => {
  const entry = server();
  const idle = entry.disks.map((disk) => ({ ...logged(), id: disk.id }));
  const first = testable(entry, idle).filter((one) => one.first).map((one) => one.disk.slot);
  assert.deepEqual(first, [0, 2, 7]);
  const busy = idle.map((one) => (one.id === entry.disks.find((disk) => disk.slot === 3).id ? { ...one, running: true, percent_left: 5 } : one));
  const now = testable(entry, busy);
  assert.equal(now.some((one) => one.disk.slot === 3), false);
  assert.equal(now.find((one) => one.disk.slot === 2).off, 'another disk of data is testing itself');
  assert.deepEqual(now.filter((one) => one.first).map((one) => one.disk.slot), [0, 7]);
});

test('what is typed to delete a volume is what the command asks for', () => {
  assert.equal(typedFor({ name: 'data', os: 'sdb', target: 1 }), 'data');
  assert.equal(typedFor({ name: '', os: 'sdb', target: 1 }), 'sdb');
  assert.equal(typedFor({ name: null, os: null, target: 1 }), '1');
});

test('a disk that failed its test while still in use has a banner and a pill to replace it', () => {
  const raid = healthy();
  const tests = new Map([[0, [logged({ id: 1, self_tests: [{ kind: 'extended', result: 'failed', at_hours: 5 }] })]]]);
  const banner = pageBanner(raid, { time, tests, admin: true });
  assert.equal(banner.lead, 'The disk in bay 1 failed its extended test.');
  assert.deepEqual(banner.buttons.map((one) => one.label), ['Replace the disk in bay 1', 'Blink bay 1']);
  assert.deepEqual(pagePill(raid, tests), { words: 'Bay 1 failed its test', kind: 'bad' });
});

test('the levels offered, how many disks each survives and the one chosen at first come from the answer', () => {
  const { offered: levels, refused } = offersOf({
    levels: [
      { level: 'raid0', shapes: [{ spans: 1, usable: 4, survives: 0 }], why_not: null },
      { level: 'raid1', shapes: [], why_not: 'it takes 2 disks' },
      { level: 'raid5', shapes: [{ spans: 1, usable: 3, survives: 1 }], why_not: null },
    ],
  });
  assert.deepEqual(levels.map((one) => one.level), ['raid0', 'raid5']);
  assert.deepEqual(refused, ['RAID 1: it takes 2 disks.']);
  assert.equal(preselect(levels), 'raid5');
  assert.equal(preselect(levels, 'raid0'), 'raid0');
  assert.equal(survivesWords('raid0', 0).words, 'No failure');
  assert.equal(survivesWords('raid10', 1).words, '1 disk, or more in different pairs');
});

test('the size typed is sent only when it is less than all, and never more', () => {
  const usable = 3_600_731_087_872;
  assert.deepEqual(sizeOf('3.6', usable), { bytes: null });
  assert.deepEqual(sizeOf('', usable), { bytes: null });
  assert.deepEqual(sizeOf('2', usable), { bytes: 2_000_000_000_000 });
  assert.equal(sizeOf('4', usable).problem, 'Up to 3.6 TB.');
  assert.match(sizeOf('a lot', usable).problem, /as a number/);
  assert.deepEqual(stripes({ stripe_min: 65536, stripe_max: 262144 }), [65536, 131072, 262144]);
  assert.deepEqual(stripes({}), []);
  assert.deepEqual(stripeChoices({ stripe_min: 131072, stripe_max: 1048576 }), [
    ['', '256 KB, the usual size'], ['131072', '128 KB'], ['524288', '512 KB'], ['1048576', '1 MB'],
  ]);
});

test('the create action names the bays and only what differs from the controller\'s own', () => {
  const entry = server();
  const disks = [entry.disks[7]];
  const choice = { level: 'raid0', spans: null, usable: 1e12, name: 'data', size: '1', start: 'fast', stripe: null, write: null, read: null };
  assert.deepEqual(createArgs(entry, disks, choice).args, { controller: 0, level: 'raid0', bays: '7', start: 'fast', name: 'data' });
  assert.deepEqual(createArgs(entry, disks, { ...choice, name: '', size: '0.5', stripe: '65536', write: 'back', start: 'full' }).args,
    { controller: 0, level: 'raid0', bays: '7', start: 'full', size: '500000000000', stripe: '65536', write: 'back' });
  assert.match(createArgs(entry, disks, { ...choice, name: ' x' }).problem, /at most 15/);
  assert.match(createArgs(entry, disks, { ...choice, level: null }).problem, /level first/);
  assert.equal(chosenWords([entry.disks[2], entry.disks[3]]).words, '2 and 3, each a 1.2 TB SAS hard disk.');
});

test('the walk through a replacement follows the bay: blinking, gone, a new disk, the rebuild', () => {
  const entry = server();
  const start = startOf(entry, entry.disks[4]);
  const at = (chosen = null) => replaceState(entry, start, { chosen, duration: time.duration });
  assert.equal(at().step, 1);
  entry.disks[4].blink = true;
  assert.equal(at().step, 2);
  const [old] = entry.disks.splice(4, 1);
  assert.deepEqual([at().step, at().gone, at().fresh], [3, true, null]);
  const fresh = raidDisk(9, 4, { state: 'unconfigured-good', serial: 'NEW' });
  entry.disks.push(fresh);
  assert.deepEqual([at().step, at().passed, at().choices.map((one) => one.id)], [3, true, ['keep', 'spare']]);
  assert.equal(at('keep').step, 4);
  assert.equal(at('keep').done, false);
  fresh.state = 'copyback';
  assert.equal(at().step, 4);
  Object.assign(entry.volumes[1], { state: 'optimal' });
  Object.assign(entry.disks.find((disk) => disk.id === 6), { state: 'online', task: 'none' });
  fresh.state = 'online';
  assert.equal(at().done, true);
  assert.equal(old.id, start.id);
});

test('a new disk that is smaller, of another kind, unwell or foreign does not pass; with no spare the rebuild is offered', () => {
  const entry = server();
  const start = startOf(entry, entry.disks[4]);
  entry.disks.splice(6, 1);
  entry.disks[4] = raidDisk(9, 4, { state: 'unconfigured-good', serial: 'NEW' });
  const at = () => replaceState(entry, start);
  assert.deepEqual(at().choices.map((one) => one.id), ['rebuild', 'keep']);
  for (const [field, value] of [['size', 1000], ['media', 'ssd'], ['media_errors', 1], ['foreign', true]]) {
    const was = entry.disks[4][field];
    entry.disks[4][field] = value;
    assert.deepEqual([field, at().passed, at().choices.length], [field, false, 0]);
    entry.disks[4][field] = was;
  }
});
