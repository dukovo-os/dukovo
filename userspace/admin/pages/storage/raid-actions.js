// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What happens when a button of the RAID cards is pressed: the actions
// `storage.raid-*`, run as every page runs one (lib/action.js, which asks to
// unlock first), and the dialogs of those that ask something first, each read
// when it is wanted. After a change the controllers are read again. When a
// change is refused, admind's words hold the kernel's, so they are shown as
// they come; `journalctl -u admind` has the command that ran.

import { bayWord, disksOfVolume, volumeOfDisk } from './raid-actions-model.js';
import { volumeNameOf } from './raid-model.js';

/** `bay 4`, for the middle of a sentence. */
export const bayOf = (disk) => disk.bay.charAt(0).toLowerCase() + disk.bay.slice(1);

const dialogs = () => import('./raid-dialogs.js');

/**
 * The actions of the RAID cards. `reread()` reads the controllers again;
 * `data()` gives what was read last, `{raid, storage}`; `follow(listener)`
 * calls `listener(raid)` after each read until the function it gives is
 * called. Gives what the cards and dialogs press.
 */
export function makeActions(view, { reread, data, follow }) {
  /** Runs `storage.raid-ID` and reads again when it was done; gives whether it was. */
  async function run(id, args, {
    button, slot, unlock, done,
  } = {}) {
    const result = await view.api.run(`storage.raid-${id}`, args, {
      button, where: slot ? { slot } : {}, words: { unlock, done, running: done },
    });
    if (result.ok) await reread();
    return result.ok;
  }

  /** Blinks the bays of `disks`, or stops them when every one blinks. */
  function blink(entry, disks, where = {}) {
    const to = disks.every((disk) => disk.blink === true) ? 'off' : 'on';
    const words = disks.length === 1 ? bayOf(disks[0]) : 'the bays';
    return run('blink', { controller: entry.n, bays: disks.map((disk) => bayWord(entry, disk)), to }, {
      ...where, unlock: to === 'on' ? `blink ${words}` : `stop blinking ${words}`, done: to === 'on' ? 'The bays blink.' : 'The blinking is off.',
    });
  }

  const actions = {
    view,
    data,
    follow,
    reread,
    run,
    blink,

    /** A new volume on controller `entry`, with the disks `ids` chosen. */
    async create(entry, ids = []) {
      const { openCreate } = await import('./raid-create.js');
      return openCreate(actions, entry, ids);
    },

    /** The walk through the replacement of `disk`. */
    async replace(entry, disk) {
      const { openReplace } = await import('./raid-replace.js');
      return openReplace(actions, entry, disk);
    },

    /** Does the action `action` (raid-actions-model.js's `diskActions`) of `disk`. */
    async disk(entry, disk, action, where = {}) {
      const bay = bayWord(entry, disk);
      const place = bayOf(disk);
      const args = { controller: entry.n, bay };
      switch (action.id) {
        case 'blink':
          return blink(entry, [disk], where);
        case 'spare':
          return run('spare', action.volume === null ? args : { ...args, volume: action.volume }, { ...where, unlock: `make ${place} a hot spare`, done: `The disk in ${place} is a hot spare.` });
        case 'unspare':
          return run('unspare', args, { ...where, unlock: `stop ${place} being a hot spare`, done: `The disk in ${place} is no longer a hot spare.` });
        case 'without-raid':
          return run('disk', { ...args, to: 'without-raid' }, { ...where, unlock: `use ${place} without RAID`, done: `The disk in ${place} is used without RAID.` });
        case 'online':
          return run('disk', { ...args, to: 'online' }, { ...where, unlock: `bring ${place} online`, done: `The disk in ${place} is online.` });
        case 'rebuild':
          return run('disk', { ...args, to: 'rebuild' }, { ...where, unlock: `rebuild ${place}`, done: `The disk in ${place} is being rebuilt.` });
        case 'remove':
          return run('remove', args, { ...where, unlock: `prepare ${place} for removal`, done: `The disk in ${place} is spun down and blinks: take it out.` });
        case 'offline':
          return (await dialogs()).askOffline(actions, entry, disk, volumeOfDisk(entry, disk));
        case 'with-raid':
          return (await dialogs()).askWithRaid(actions, entry, disk);
        case 'replace':
          return actions.replace(entry, disk);
        case 'create':
          return actions.create(entry, [disk.id]);
        default:
          return false;
      }
    },

    /** Does the action `action` (`volumeActions`) of `volume`. */
    async volume(entry, volume, action, where = {}) {
      switch (action.id) {
        case 'blink':
          return blink(entry, disksOfVolume(entry, volume), where);
        case 'rename':
          return (await dialogs()).askRename(actions, entry, volume);
        case 'cache':
          return (await dialogs()).askCache(actions, entry, volume);
        case 'delete':
          return (await dialogs()).askDelete(actions, entry, volume, volumeNameOf(volume));
        default:
          return false;
      }
    },

    async patrol(entry, id, where = {}) {
      const to = id === 'patrol-stop' ? 'stop' : 'start';
      return run('patrol', { controller: entry.n, to }, { ...where, unlock: `${to} a patrol read`, done: to === 'start' ? 'The patrol read started.' : 'The patrol read stopped.' });
    },
    async schedule(entry) {
      return (await dialogs()).askSchedule(actions, entry);
    },
    async importForeign(entry) {
      return (await dialogs()).askImport(actions, entry);
    },
    async clearForeign(entry) {
      return (await dialogs()).askClear(actions, entry);
    },
    async testDisks(entry, tests) {
      return (await dialogs()).askTests(actions, entry, tests);
    },

    /** Starts or stops a self-test of `disk`. */
    test(entry, disk, kind, where = {}) {
      const place = bayOf(disk);
      return run('test', { controller: entry.n, bay: bayWord(entry, disk), kind }, {
        ...where,
        unlock: kind === 'stop' ? `stop the test of ${place}` : `test the disk in ${place}`,
        done: kind === 'stop' ? 'The test was stopped.' : `The disk in ${place} is testing itself.`,
      });
    },
  };
  return actions;
}
