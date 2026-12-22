// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The walk through the replacement of a disk behind a controller, as plain
// values: where it stands, from what `storage.raid` says now against what it
// said of the disk when the walk began. The controller does the work, so the
// walk follows the bay: the old disk goes, a disk comes, and the volume is
// rebuilt. raid-replace.js draws it.

import { bytesWords } from '../../lib/size-words.js';
import { disksOfVolume, volumeOfDisk } from './raid-actions-model.js';
import { volumeNameOf, volumeTask } from './raid-model.js';

const listOf = (value) => (Array.isArray(value) ? value : []);
const lower = (words) => words.charAt(0).toLowerCase() + words.slice(1);

/** What is remembered of the disk `disk` when the walk begins: which bay it is in and what a new disk has to match. */
export function startOf(entry, disk) {
  const volume = volumeOfDisk(entry, disk) ?? listOf(entry.volumes).find((one) => listOf(one.disks).includes(disk.id)) ?? null;
  return {
    n: entry.n, id: disk.id, serial: disk.serial, bay: disk.bay, enclosure: disk.enclosure, index: disk.index, slot: disk.slot,
    size: disk.size, interface: disk.interface, media: disk.media, volume: volume?.target ?? null,
  };
}

/** The checks of a new disk, each `{ok, words}`. */
export function checksOf(entry, start, disk) {
  const volume = listOf(entry.volumes).find((one) => one.target === start.volume) ?? null;
  const named = volume ? ` as the other disks in ${volumeNameOf(volume)}` : ' as the one it replaces';
  const bigEnough = disk.size >= start.size;
  const sameKind = disk.interface === start.interface && disk.media === start.media;
  const healthy = !disk.smart_alert && !(disk.media_errors > 0) && !(disk.predictive > 0) && disk.state !== 'unconfigured-bad';
  const model = [disk.vendor, disk.model].filter(Boolean).join(' ') || 'The disk';
  return [
    { ok: bigEnough, words: `${model}, ${bytesWords(disk.size)}: ${bigEnough ? `as large${named}` : `smaller than the ${bytesWords(start.size)} it replaces`}` },
    { ok: sameKind, words: sameKind ? 'The same kind of disk as they are' : 'Another kind of disk (hard disk or SSD, SAS or SATA) than the one it replaces' },
    { ok: healthy, words: healthy ? 'Healthy: it answers the controller and reports no errors' : 'It reports errors or is marked bad: use another disk' },
    { ok: disk.foreign !== true, words: disk.foreign === true ? 'It holds a RAID setup from another controller: clear that on the Storage page first' : 'It holds no RAID setup from another controller' },
  ];
}

/**
 * Where the replacement stands: `{step, blinking, gone, done, old, fresh,
 * checks, passed, spare, task, volume, pull, choices}`. `step` is 1 to 4;
 * `old` the failed disk while it is in the bay, `fresh` the disk that came
 * after it, `spare` the disk that took its place. `chosen` is what the person
 * picked for the new disk (`keep`, `spare` or `rebuild`) once Next was
 * pressed, or null.
 */
export function replaceState(entry, start, { chosen = null, duration = String } = {}) {
  const disks = listOf(entry.disks);
  const here = disks.find((disk) => disk.enclosure === start.enclosure && disk.slot === start.slot) ?? null;
  const old = here && here.id === start.id && here.serial === start.serial ? here : null;
  const fresh = here && !old ? here : null;
  const volume = listOf(entry.volumes).find((one) => one.target === start.volume) ?? null;
  const members = volume ? disksOfVolume(entry, volume) : [];
  const spare = members.find((disk) => disk.spare && disk.id !== fresh?.id && !(disk.enclosure === start.enclosure && disk.slot === start.slot)) ?? null;
  const task = volume ? volumeTask(entry, volume, duration) : null;
  const gone = !old;
  const busy = fresh && (fresh.state === 'rebuilding' || fresh.state === 'copyback');
  const inPlace = fresh && ['online', 'hot-spare'].includes(fresh.state);
  const checks = fresh ? checksOf(entry, start, fresh) : [];
  const passed = checks.length > 0 && checks.every((one) => one.ok);
  const whole = !volume || (volume.state === 'optimal' && !task);
  let step = old ? (old.blink === true || old.spun_down === true ? 2 : 1) : 3;
  if (busy || inPlace || (fresh && chosen !== null)) step = 4;
  const done = step === 4 && whole && !busy;
  const bay = lower(start.bay);
  const name = volume ? volumeNameOf(volume) : null;
  const choices = [];
  if (fresh && fresh.state === 'unconfigured-good' && passed) {
    if (spare) {
      choices.push({ id: 'keep', label: `Leave it to the controller to move data back onto ${bay}`, words: `When the rebuild onto ${lower(spare.bay)} ends, the controller copies it to ${bay} and ${lower(spare.bay)} is the hot spare again.` });
      choices.push({ id: 'spare', label: `Make ${bay} the new hot spare`, words: `Nothing is copied, and ${name} stays on ${lower(spare.bay)}.` });
    } else if (volume && volume.state !== 'optimal') {
      choices.push({ id: 'rebuild', label: `Rebuild ${name} onto ${bay}`, words: 'The disk becomes a hot spare for this volume, and the controller rebuilds onto it. The volume stays usable meanwhile.' });
      choices.push({ id: 'keep', label: 'Wait for the controller', words: 'It may start the rebuild by itself.' });
    } else {
      choices.push({ id: 'spare', label: `Make ${bay} a hot spare`, words: 'It takes over when another disk fails.' });
      choices.push({ id: 'keep', label: 'Leave it Ready', words: 'It is in no volume until one is made with it.' });
    }
  }
  return {
    step, done, gone, old, fresh, checks, passed, spare, task, volume, choices,
    blinking: here?.blink === true,
    // A failed disk can be pulled; one that still works is taken offline first.
    pull: old && old.state === 'online' ? 'offline' : null,
  };
}
