// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What a disk's bay means, as plain values. `bay` is the field of that name
// in `storage show`: `{place: 'slot'|'port', number, controller, light,
// locate, removable}` for an NVMe or SATA disk, and null for any other.

import { isMirror, volumeName, volumeOf } from '../../lib/disk-model.js';
import { listOf, volumesOfDisk } from './model.js';

/** "Slot 3" or "SATA port 2". */
export const placeWords = (bay) => (bay.place === 'slot' ? `Slot ${bay.number}` : `SATA port ${bay.number}`);

/** "in slot 3" or "on SATA port 2", for the middle of a sentence. */
export const inPlace = (bay) => (bay.place === 'slot' ? `in slot ${bay.number}` : `on SATA port ${bay.number}`);

/** The other disks of the NVMe card that `disk` is on, which leave with it. A SATA port holds one disk. */
export function cardMates(disk, answer) {
  if (disk.bay?.place !== 'slot') return [];
  return listOf(answer, 'disks').filter((one) => one.name !== disk.name && one.bay?.place === 'slot' && one.bay.number === disk.bay.number);
}

const andWords = (words) => (words.length < 2 ? words.join('') : `${words.slice(0, -1).join(', ')} and ${words.at(-1)}`);

/** What uses `disk`, a line for each thing, such as "sdb1: part of the data mirror"; none when nothing does. */
export function usesOf(disk, answer) {
  const found = [];
  const volumes = volumesOfDisk(disk, answer);
  for (const partition of disk.partitions ?? []) {
    const volume = volumeOf(partition.name, volumes);
    if (volume?.mount) {
      const name = volumeName(volume);
      found.push(`${partition.name}: part of ${isMirror(volume) ? `${name.replace(/ volume$/, '')} mirror` : name}`);
    } else if (partition.type === 'swap' || partition.filesystem === 'swap') {
      found.push(`${partition.name}: swap space`);
    } else if (partition.mounts?.length > 0) {
      found.push(`${partition.name}: mounted at ${andWords(partition.mounts)}`);
    }
  }
  // A filesystem or a volume on the whole disk, which has no partition to name it.
  const whole = listOf(answer, 'filesystems').filter((one) => one.device === disk.name).map((one) => one.mount);
  if (whole.length > 0) found.push(`${disk.name}: mounted at ${andWords(whole)}`);
  for (const volume of listOf(answer, 'volumes')) {
    if (volume.mount && volume.devices?.includes(disk.name)) found.push(`${disk.name}: part of ${volumeName(volume)}`);
  }
  return found;
}

/** The words for the disks that a look for disks found: those of `after` that `before` does not have. */
export function foundWords(before, after) {
  const had = new Set(listOf(before, 'disks').map((disk) => disk.name));
  const names = listOf(after, 'disks').map((disk) => disk.name).filter((name) => !had.has(name));
  if (names.length === 0) return 'No new disk was found.';
  return `${andWords(names)} ${names.length === 1 ? 'was' : 'were'} found.`;
}
