// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What the RAID cards offer to change, as plain values and with no DOM: which
// actions a disk or a volume has in the state it is in, and why one that a
// person would look for is off; the words of the patrol read, of the setups
// from another controller and of the disks' self-tests. It reads the answers
// of `storage.raid` and `storage.raid-tests`; raid.js draws what it gives and
// raid-actions.js runs it. The kernel judges every change again on what the
// controller says at that moment, so a button that is on here can still be
// refused, in the kernel's words.

import { bytesWords, counted } from '../../lib/size-words.js';
import {
  baysWords, headPill, levelWords, listWords, raidBanners, volumeNameOf,
} from './raid-model.js';

const listOf = (value) => (Array.isArray(value) ? value : []);
const inNo = (value) => value === null || value === undefined;

/** The volume of `entry` that `disk` is in, or null. */
export const volumeOfDisk = (entry, disk) => (inNo(disk.volume) ? null : listOf(entry.volumes).find((one) => one.target === disk.volume) ?? null);

/** The disks of `volume`, those it lists or that name it. */
export const disksOfVolume = (entry, volume) => listOf(entry.disks).filter((disk) => listOf(volume.disks).includes(disk.id) || disk.volume === volume.target);

/** The controller of `raid` with the number `n`, or null. */
export const entryOf = (raid, n) => listOf(raid?.controllers).find((entry) => entry.n === n) ?? null;

/** The controller's name as it is typed to clear its foreign setups. */
export const controllerName = (entry) => entry.controller?.model || 'RAID controller';

/** How a bay is named to the actions: `4`, or `0:4` when the controller's disks are on more than one backplane. */
export function bayWord(entry, disk) {
  const backplanes = new Set(listOf(entry.disks).filter((one) => !inNo(one.enclosure)).map((one) => one.index));
  return backplanes.size > 1 && !inNo(disk.enclosure) ? `${disk.index}:${disk.slot}` : String(disk.slot);
}

/** The bays of `disks` as the actions take several: `4,5`. */
export const bayWords = (entry, disks) => disks.map((disk) => bayWord(entry, disk)).join(',');

/**
 * What an action that changes `disk` is given: its bay, and its serial number
 * as the page shows it, so that a disk that has gone into the bay since is
 * not changed in its place.
 */
export const diskArgs = (entry, disk) => ({
  controller: entry.n, bay: bayWord(entry, disk), ...(disk.serial ? { serial: disk.serial } : {}),
});

/** What is typed to delete `volume`, as the command asks for it: its name, else its `sd` name, else its number. */
export const typedFor = (volume) => String(volume.name || volume.os || volume.target);

/** The names of the volumes of `storage show` that are on the disk named `os`, which the controller's volume or disk appears as. */
export function mountedOn(storage, os) {
  if (!os || !storage) return [];
  const disk = listOf(storage.disks).find((one) => one.name === os);
  if (!disk) return [];
  const devices = [disk.name, ...listOf(disk.partitions).map((partition) => partition.name)];
  return listOf(storage.volumes)
    .filter((volume) => listOf(volume.devices).some((device) => devices.includes(device)))
    .map((volume) => String(volume.label || volume.mount || '').replace(/^dukovo-/, ''))
    .filter(Boolean);
}

const lower = (words) => words.charAt(0).toLowerCase() + words.slice(1);

/** Whether losing one more disk takes `volume` offline, as far as its level says for certain. */
function lastCopy(entry, volume) {
  const lost = disksOfVolume(entry, volume).filter((disk) => disk.state !== 'online').length;
  if (volume.level === 'raid0' || volume.level === 'raid00') return true;
  if (volume.level === 'raid1' || volume.level === 'raid5') return lost >= 1;
  if (volume.level === 'raid6') return lost >= 2;
  return false;
}

const FOREIGN_WHY = 'It holds a RAID setup from another controller: import or clear it first';

/**
 * The actions of a disk in the state it is in: `[{id, label, volume, off}]`,
 * `off` being why it cannot be pressed, or null. Blink comes first and then
 * what the state allows; an action that makes no sense for the state is left
 * out, and one a person would look for is kept with its reason.
 */
export function diskActions(entry, disk, storage = null) {
  const found = [];
  const add = (id, label, off = null, volume = null) => found.push({ id, label, off, volume });
  const volume = volumeOfDisk(entry, disk);
  const name = volume ? volumeNameOf(volume) : null;
  add('blink', disk.blink === true ? 'Stop blinking' : 'Blink');
  if (disk.foreign === true) {
    add('spare', 'Make hot spare', FOREIGN_WHY);
    add('without-raid', 'Use without RAID', FOREIGN_WHY);
    add('remove', 'Prepare for removal');
    return found;
  }
  const remove = (off = null) => add('remove', 'Prepare for removal', disk.spun_down === true ? 'It is spun down already: pull it out' : off);
  switch (disk.state) {
    case 'unconfigured-good': {
      add('spare', 'Make hot spare');
      for (const one of listOf(entry.volumes).filter((each) => each.level !== 'raid0')) add('spare', `Make hot spare for ${volumeNameOf(one)}`, null, one.target);
      const jbod = entry.controller?.jbod;
      add('without-raid', 'Use without RAID', jbod === true ? null : 'This controller, as it is set up, cannot use a disk without RAID');
      add('create', 'Create a RAID volume…');
      remove();
      break;
    }
    case 'hot-spare':
      add('unspare', 'Stop being a hot spare');
      remove('It is a hot spare: stop it being one first');
      break;
    case 'jbod': {
      const on = mountedOn(storage, disk.os);
      add('with-raid', 'Use with RAID again…', on.length > 0 ? `The volume ${listWords(on)} is on it` : null);
      remove(on.length > 0 ? `The volume ${listWords(on)} is on it` : null);
      break;
    }
    case 'unconfigured-bad':
      add('with-raid', 'Make it ready…');
      add('replace', 'Replace…');
      remove();
      break;
    case 'online': {
      add('offline', 'Take offline…', volume && lastCopy(entry, volume) ? `The volume ${name} would lose its data without it` : null);
      if (disk.smart_alert === true || Number(disk.predictive) > 0) add('replace', 'Replace…');
      remove(volume ? `It is in the volume ${name}: take it offline first` : null);
      break;
    }
    case 'offline':
    case 'failed':
      add('replace', 'Replace…');
      if (volume?.state === 'offline') add('online', 'Bring online');
      else {
        add('online', 'Bring online', volume ? `The volume ${name} still works, so the disk is rebuilt instead` : 'It is in no volume');
        add('rebuild', 'Rebuild onto it');
      }
      remove();
      break;
    case 'rebuilding':
    case 'copyback':
      add('offline', 'Take offline…', 'It is being rebuilt');
      remove('It is being rebuilt');
      break;
    default:
      remove();
  }
  return found;
}

/** The actions of a volume, `[{id, label, off}]`; `disks` are its members, for the blink. */
export function volumeActions(entry, volume, storage = null) {
  const members = disksOfVolume(entry, volume);
  const blinking = members.length > 0 && members.every((disk) => disk.blink === true);
  const on = mountedOn(storage, volume.os);
  return [
    { id: 'blink', label: blinking ? 'Stop blinking' : 'Blink its bays', off: members.length === 0 ? 'None of its disks is here' : null },
    { id: 'rename', label: 'Rename…', off: null },
    { id: 'cache', label: 'Cache policy…', off: null },
    { id: 'delete', label: 'Delete…', off: on.length > 0 ? `Delete is refused while the volume ${listWords(on)} is mounted on it.` : null },
  ];
}

/**
 * What the bar under the bays says of the chosen disks, `{lead, words, actions}`;
 * null when none is chosen. One disk has its own actions, but only those that
 * can be pressed; several have Blink and Create.
 */
export function pickedBar(entry, disks, storage = null) {
  if (disks.length === 0) return null;
  const blinking = disks.every((disk) => disk.blink === true);
  const ready = disks.every((disk) => disk.state === 'unconfigured-good' && disk.foreign !== true);
  if (disks.length === 1) {
    const [disk] = disks;
    const volume = volumeOfDisk(entry, disk);
    const kind = [bytesWords(disk.size), disk.media === 'ssd' ? 'SSD' : String(disk.interface ?? '').toUpperCase()].filter(Boolean).join(' ');
    const state = ready ? 'ready, in no volume' : volume ? `in ${volumeNameOf(volume)}` : String(disk.state ?? 'state not known').replace(/-/g, ' ');
    const keep = ['spare', 'unspare', 'without-raid', 'replace', 'create'];
    return {
      lead: `${disk.bay} chosen:`,
      words: `a ${kind} disk, ${state}.`,
      actions: [
        { id: 'blink', label: blinking ? 'Stop blinking' : `Blink ${lower(disk.bay)}`, off: null },
        ...diskActions(entry, disk, storage).filter((one) => keep.includes(one.id) && one.off === null && one.volume === null)
          .map((one) => (one.id === 'spare' ? { ...one, label: 'Make it a hot spare' } : one)),
      ],
    };
  }
  return {
    lead: `${disks.length} bays chosen:`,
    words: `${lower(baysWords(disks))}.`,
    actions: [
      { id: 'blink', label: blinking ? 'Stop blinking' : 'Blink them', off: null },
      { id: 'create', label: 'Create a RAID volume…', off: ready ? null : 'Only disks that show Ready go into a new volume' },
    ],
  };
}

// ---- the patrol read -----------------------------------------------------------

const DAY = 86400;

/** "Every 7 days", "Every 12 hours". */
const everyWords = (seconds) => (seconds % DAY === 0 ? `Every ${counted(seconds / DAY, 'day')}` : `Every ${counted(Math.round(seconds / 3600), 'hour')}`);

/**
 * The patrol read in words, or null where the kernel does not say: when it
 * runs, and whether it runs now. `now` is Unix seconds, `time` lib/time.js's.
 */
export function patrolWords(patrol, time, now) {
  if (!patrol) return null;
  let when;
  if (patrol.mode === 'off') when = 'Off';
  else if (patrol.mode === 'manual') when = 'Only when it is started by hand';
  else if (patrol.mode === 'auto') {
    when = patrol.continuous ? 'One run after another' : Number.isFinite(patrol.every) ? everyWords(patrol.every) : 'By itself';
    if (Number.isFinite(patrol.next_in)) when += ` · next ${time.when(now + patrol.next_in)}`;
  } else when = 'Not known';
  const running = patrol.state === 'active';
  return {
    value: `${when}${running ? ' · running now' : ''}`,
    running,
    action: running ? { id: 'patrol-stop', label: 'Stop the patrol read' } : { id: 'patrol-start', label: 'Start patrol read now' },
  };
}

// ---- setups from another controller ------------------------------------------------

const AFTER = Object.freeze({
  optimal: { word: 'Optimal', tone: 'ok', words: 'Optimal, with all its data' },
  degraded: { word: 'Degraded', tone: 'warn', words: 'Degraded: it works and holds its data, with a disk missing' },
  offline: { word: 'Offline', tone: 'bad', words: 'Offline: too few of its disks are here. Put more of them in, and look again.' },
});

/**
 * The volumes of setups from another controller, or null when there is none:
 * `{n, name, setups, disks, bays, volumes, importable}`, where `disks` are the
 * disks that hold them and `volumes` each `{key, name, head, state, bays, after,
 * disks, importable}`.
 */
export function foreignModel(entry) {
  const disks = listOf(entry.disks);
  const found = listOf(entry.foreign);
  const held = disks.filter((disk) => disk.foreign === true || found.some((volume) => listOf(volume.disks).includes(disk.id)));
  const setups = Number(entry.controller?.foreign) > 0 ? entry.controller.foreign : new Set(found.map((volume) => volume.config)).size;
  if (found.length === 0 && setups === 0) return null;
  const volumes = found.map((volume, at) => {
    const own = disks.filter((disk) => listOf(volume.disks).includes(disk.id));
    const members = Number.isFinite(volume.members) ? volume.members : null;
    const missing = Number.isFinite(volume.missing) ? volume.missing : null;
    let state = { word: 'Not known', tone: 'off' };
    if (missing === 0) state = { word: 'Complete', tone: 'ok' };
    else if (missing !== null) state = { word: members === null ? `${counted(missing, 'disk')} missing` : `${missing} of ${counted(members, 'disk')} missing`, tone: volume.after === 'offline' ? 'bad' : 'warn' };
    const slots = baysWords(own).replace(/^(Bays?|Slots?) /, '');
    const have = members === null ? '' : `, ${own.length} of its ${counted(members, 'disk')}`;
    return {
      key: `foreign-${entry.n}-${volume.config}-${at}`,
      name: volume.name || `volume ${at + 1}`,
      head: [levelWords(volume.level), Number.isFinite(volume.size) ? bytesWords(volume.size) : null].filter(Boolean).join(' · '),
      level: levelWords(volume.level),
      state,
      bays: own.length > 0 ? `${slots}${have}` : 'None of its disks is here',
      after: AFTER[volume.after] ?? { word: 'Not known', tone: 'off', words: 'Not known until it is imported' },
      disks: own,
      importable: volume.after !== 'offline',
    };
  });
  return {
    n: entry.n,
    name: controllerName(entry),
    setups,
    disks: held,
    bays: held.length > 0 ? lower(baysWords(held)) : '',
    volumes,
    importable: volumes.filter((volume) => volume.importable),
  };
}

/** The banner for the foreign setups of `raid`, or null: `{id, tone, lead, detail, foreign: {n, bays, words}}`. */
export function foreignBanner(raid) {
  for (const entry of listOf(raid?.controllers)) {
    const found = foreignModel(entry);
    if (!found) continue;
    const many = found.disks.length !== 1;
    const where = found.disks.length > 0 ? baysWords(found.disks) : 'Disks of this controller';
    return {
      id: `raid-foreign-${entry.n}`,
      tone: 'warn',
      lead: `${where} ${many ? 'hold' : 'holds'} RAID volumes made on another controller.`,
      detail: 'The controller leaves them alone until you choose: import them to use their data here, or clear them to use the disks for something else.',
      foreign: { n: entry.n, disks: found.disks, words: found.bays },
    };
  }
  return null;
}

/** The pill for the foreign setups, or null. */
export function foreignPill(raid) {
  const setups = listOf(raid?.controllers).reduce((sum, entry) => sum + (foreignModel(entry)?.setups ?? 0), 0);
  return setups > 0 ? { words: counted(setups, 'foreign setup'), kind: 'warn' } : null;
}

// ---- the disks' self-tests -----------------------------------------------------------

const KINDS = Object.freeze({ short: 'Short', extended: 'Extended', conveyance: 'Conveyance' });
const RESULTS = Object.freeze({
  passed: { word: 'Passed', tone: 'ok' }, failed: { word: 'Failed', tone: 'bad' }, aborted: { word: 'Stopped', tone: 'off' }, running: { word: 'Running', tone: 'warn' },
});

/** The minutes a disk says a test takes, as "about 2 min", or null. */
const lengthWords = (minutes, duration) => (Number.isFinite(minutes) && minutes > 0 ? `about ${duration(minutes * 60)}` : null);

/**
 * What is known of a disk's self-tests from its entry `tests` of
 * `storage.raid-tests`: `{runs, running, percent, line, failed, short, extended,
 * rows}`. `runs` is false for a disk that runs none. Which test is running is
 * the disk's newest log entry, which some disks write only at the end.
 */
export function testState(tests, duration) {
  if (!tests || !Array.isArray(tests.self_tests)) {
    return { runs: false, running: false, percent: null, line: tests ? 'Runs no self-test' : null, failed: null, short: 'Short test', extended: 'Extended test', rows: [] };
  }
  const log = tests.self_tests;
  const running = tests.running === true;
  const done = running && Number.isFinite(tests.percent_left) ? Math.min(100, Math.max(0, 100 - tests.percent_left)) : null;
  const newest = log.find((one) => one.result !== 'running');
  const kind = log[0]?.result === 'running' ? log[0].kind : null;
  let line = 'Never tested';
  if (running) {
    const minutes = kind === 'short' ? tests.short_minutes : kind === 'extended' ? tests.extended_minutes : null;
    const left = done !== null && Number.isFinite(minutes) && minutes > 0 ? `, about ${duration(Math.max(60, (minutes * 60 * tests.percent_left) / 100))} left` : '';
    line = `${KINDS[kind] ? `${KINDS[kind]} test` : 'Self-test'}${done === null ? ' running' : `, ${done}%`}${left}`;
  } else if (newest) {
    const result = RESULTS[newest.result]?.word.toLowerCase() ?? newest.result;
    line = `${KINDS[newest.kind] ?? 'Self'} test ${result}${Number.isFinite(newest.at_hours) ? ` at hour ${newest.at_hours.toLocaleString('en-US')}` : ''}`;
  }
  const short = lengthWords(tests.short_minutes, duration);
  const extended = lengthWords(tests.extended_minutes, duration);
  return {
    runs: true,
    running,
    percent: done,
    line,
    failed: !running && newest?.result === 'failed' ? newest.kind : null,
    short: short ? `Short test, ${short}` : 'Short test',
    extended: extended ? `Extended test, ${extended}` : 'Extended test',
    rows: log.map((one) => ({
      test: KINDS[one.kind] ?? 'Other',
      result: RESULTS[one.result] ?? { word: String(one.result), tone: 'off' },
      hour: Number.isFinite(one.at_hours) ? one.at_hours.toLocaleString('en-US') : 'Not logged',
    })),
  };
}

/**
 * The disks of `entry` that a test can be started on, `[{disk, volume, off,
 * first}]`: `volume` is the number of the volume a disk is in, or null, of
 * which one disk is tested at a time so that its reads stay fast; `off` says
 * why one cannot be chosen now, and `first` marks those chosen at first.
 */
export function testable(entry, tests) {
  const known = listOf(entry.disks).map((disk) => ({ disk, state: testState(testsOfDisk(tests, disk.id), String), volume: volumeOfDisk(entry, disk) }));
  const busy = new Set(known.filter((one) => one.state.running && one.volume).map((one) => one.volume.target));
  const taken = new Set();
  return known.filter((one) => one.state.runs && !one.state.running).map(({ disk, volume }) => {
    const target = volume?.target ?? null;
    const off = busy.has(target) ? `another disk of ${volumeNameOf(volume)} is testing itself` : null;
    const first = off === null && !taken.has(target);
    if (target !== null) taken.add(target);
    return { disk, volume: target, off, first };
  });
}

/** The entry of the disk `id` in the tests `disks` of a controller, or undefined. */
export const testsOfDisk = (disks, id) => listOf(disks).find((one) => one.id === id);

/**
 * The first disk whose newest self-test failed and that the controller still
 * uses, as the banner and the pill say it, or null. `tests` maps a
 * controller's number to the `disks` of its `storage.raid-tests`.
 */
export function failedTest(raid, tests) {
  for (const entry of listOf(raid?.controllers)) {
    for (const disk of listOf(entry.disks)) {
      const state = testState(testsOfDisk(tests?.get(entry.n), disk.id), String);
      if (!state.failed || disk.state === 'failed') continue;
      const volume = volumeOfDisk(entry, disk);
      return {
        n: entry.n,
        disk,
        id: `raid-test-${entry.n}-${disk.id}`,
        tone: 'bad',
        lead: `The disk in ${lower(disk.bay)} failed its ${state.failed} test.`,
        detail: `It still works${volume && volume.state === 'optimal' ? `, and the volume ${volumeNameOf(volume)} is whole` : ''}. Replace the disk before it stops.`,
        pill: { words: `${disk.bay} failed its test`, kind: 'bad' },
      };
    }
  }
  return null;
}

// ---- the page's banner and pill ------------------------------------------------------

/** The buttons of a banner for the disks `disks` of controller `n` that are to be replaced. */
function replaceButtons(n, disks, admin) {
  const one = disks.length === 1 ? lower(disks[0].bay) : null;
  if (!admin) return [{ id: 'raid-replace', label: 'How to replace the failed disk', n, disks }];
  return [
    { id: 'raid-replace', label: one ? `Replace the disk in ${one}` : `Replace the disk in ${lower(disks[0].bay)} first`, n, disks },
    { id: 'raid-blink', label: blinkWords(disks, one ? `Blink ${one}` : `Blink ${lower(baysWords(disks))}`), n, disks },
  ];
}

const blinkWords = (disks, words) => (disks.every((disk) => disk.blink === true) ? 'Stop blinking' : words);

/**
 * The worst thing the controllers say as the page's banner, `{id, tone, lead,
 * detail, buttons}`, or null: a volume or a disk that is lost, a disk that
 * failed its own test, a setup from another controller, then the rest.
 * `tests` is `failedTest`'s map; `admin` whether the person can change the
 * machine, who alone gets the buttons that do.
 */
export function pageBanner(raid, { time, tests = null, admin = false }) {
  const own = raidBanners(raid, { time }).map((found) => {
    const entry = found.replace && entryOf(raid, found.replace.n);
    const disks = entry ? listOf(entry.disks).filter((disk) => found.replace.bays.includes(disk.bay)) : [];
    return { id: found.id, tone: found.tone, lead: found.lead, detail: found.detail, buttons: disks.length > 0 ? replaceButtons(entry.n, disks, admin) : [] };
  });
  const bad = own.find((one) => one.tone === 'bad');
  if (bad) return bad;
  const test = failedTest(raid, tests);
  if (test) {
    return { id: test.id, tone: test.tone, lead: test.lead, detail: test.detail, buttons: admin ? replaceButtons(test.n, [test.disk], admin) : [] };
  }
  const foreign = foreignBanner(raid);
  if (foreign) {
    const { n, disks, words } = foreign.foreign;
    const buttons = [{ id: 'raid-see', label: 'See what is on them' }];
    if (admin && disks.length > 0) buttons.push({ id: 'raid-blink', label: blinkWords(disks, `Blink ${words}`), n, disks });
    return { id: foreign.id, tone: foreign.tone, lead: foreign.lead, detail: foreign.detail, buttons };
  }
  return own[0] ?? null;
}

/** The pill by the page's title, `{words, kind}`, or null, in the banner's order. */
export function pagePill(raid, tests = null) {
  const own = headPill(raid);
  if (own?.kind === 'bad') return own;
  return failedTest(raid, tests)?.pill ?? foreignPill(raid) ?? own;
}
