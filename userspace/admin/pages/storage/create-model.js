// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What the dialog that creates a RAID volume says and sends, as plain values.
// Which levels the chosen disks make, how much each holds and how many disks
// it survives come from `storage.raid-levels`; nothing here works a size out.
// raid-create.js draws it.

import { bytesWords, counted } from '../../lib/size-words.js';
import { bayWords } from './raid-actions-model.js';
import { baysWords, levelWords, listWords } from './raid-model.js';

const WORDS = Object.freeze({
  raid0: 'The fastest, and every byte usable. One failed disk loses it all.',
  raid1: 'Two disks that hold the same data.',
  raid5: 'The most space with one disk\'s worth of safety. A rebuild reads every other disk.',
  raid6: 'Two disks\' worth of safety. Writes are slower.',
  raid10: 'Mirrored pairs. Fast writes and quick rebuilds.',
  raid50: 'Several RAID 5 sets read and written as one.',
  raid60: 'Several RAID 6 sets read and written as one.',
});

export const levelNote = (level) => WORDS[level] ?? '';

/** How many disks may fail, as `survives` of a shape says it. A spanned level may lose more when they are in different spans. */
export function survivesWords(level, survives) {
  if (survives === 0) return { words: 'No failure', tone: 'bad' };
  const spread = level === 'raid10' ? ', or more in different pairs' : level === 'raid50' || level === 'raid60' ? ', or more in different sets' : '';
  return { words: `${counted(survives, 'disk')}${spread}`, tone: null };
}

/** The levels of the answer that can be made, and the lines that say why the others cannot. */
export function offersOf(answer) {
  const levels = Array.isArray(answer?.levels) ? answer.levels : [];
  return {
    offered: levels.filter((one) => Array.isArray(one.shapes) && one.shapes.length > 0),
    refused: levels.filter((one) => !(Array.isArray(one.shapes) && one.shapes.length > 0) && one.why_not)
      .map((one) => `${levelWords(one.level)}: ${String(one.why_not).replace(/\.$/, '')}.`),
  };
}

/** The level chosen at first: the one chosen before, else a mirror for two disks, else parity, else the first. */
export function preselect(offered, before = null) {
  const names = offered.map((one) => one.level);
  return [before, 'raid1', 'raid5', 'raid10', 'raid6'].find((level) => names.includes(level)) ?? names[0] ?? null;
}

/** The size of `usable` bytes as a number and its unit, as `bytesWords` writes it. */
export function sizeParts(usable) {
  const [number, unit] = bytesWords(usable).split(' ');
  return { number, unit };
}

const FACTOR = Object.freeze({ B: 1, KB: 1e3, MB: 1e6, GB: 1e9, TB: 1e12, PB: 1e15 });

/**
 * What the size typed, in the unit of `usable`, asks for: `{bytes}`, null when
 * it is the whole of what can be had (so nothing is sent and the controller
 * takes it all), or `{problem}`.
 */
export function sizeOf(typed, usable) {
  const { number, unit } = sizeParts(usable);
  const text = typed.trim();
  if (text === '' || text === number) return { bytes: null };
  const value = Number(text);
  if (!Number.isFinite(value) || value <= 0) return { problem: `Give a size in ${unit}, as a number.` };
  const bytes = Math.round(value * FACTOR[unit]);
  if (bytes > usable) return { problem: `Up to ${number} ${unit}.` };
  return { bytes };
}

/** The stripe sizes the controller takes, powers of two between its least and its most, in bytes. */
export function stripes(controller) {
  const least = controller?.stripe_min;
  const most = controller?.stripe_max;
  if (!(least > 0 && most >= least)) return [];
  const found = [];
  for (let size = least; size <= most; size *= 2) found.push(size);
  return found;
}

const stripeWords = (bytes) => (bytes >= 1024 * 1024 ? `${bytes / (1024 * 1024)} MB` : `${bytes / 1024} KB`);

/** The stripe `storage raid create` takes where none is given, in bytes. */
const STRIPE_USUAL = 256 * 1024;

/** What the dialog offers for the stripe, each `[value, words]`: the usual one first, whose value is empty as it is not sent. */
export const stripeChoices = (controller) => [
  ['', `${stripeWords(STRIPE_USUAL)}, the usual size`],
  ...stripes(controller).filter((bytes) => bytes !== STRIPE_USUAL).map((bytes) => [String(bytes), stripeWords(bytes)]),
];

/** "4 bays chosen: 2, 3, 4 and 5, each a 1.2 TB SAS hard disk." */
export function chosenWords(disks) {
  if (disks.length === 0) return { lead: 'No bay chosen.', words: 'Choose the bays on the drawing.' };
  const kinds = new Set(disks.map((disk) => [bytesWords(disk.size), disk.media === 'ssd' ? 'SSD' : String(disk.interface ?? '').toUpperCase(), disk.media === 'hdd' ? 'hard disk' : 'disk'].filter(Boolean).join(' ')));
  const where = listWords(disks.map((disk) => String(disk.slot)));
  return {
    lead: `${counted(disks.length, 'bay')} chosen:`,
    words: kinds.size === 1 ? `${where}, ${disks.length === 1 ? 'a' : 'each a'} ${[...kinds][0]}.` : `${where}, of different kinds.`,
  };
}

/** The note above the button: what the volume takes away. */
export const lossWords = (disks) => (disks.length === 0 ? '' : `Anything on the disks in ${baysWords(disks).replace(/^Bay/, 'bay').replace(/^Slot/, 'slot')} is lost. The change goes in the journal.`);

/**
 * The arguments of `storage.raid-create`, or `{problem}`. `choice` is `{level,
 * spans, usable, name, size, start, stripe, write, read}`, where `spans`,
 * `stripe`, `write` and `read` are null when the controller's own is taken.
 */
export function createArgs(entry, disks, choice) {
  if (!choice.level) return { problem: 'Choose the bays and a level first.' };
  const name = choice.name ?? '';
  if (!/^$|^[!-~](?:[ -~]{0,13}[!-~])?$/.test(name)) return { problem: 'A name is at most 15 printable characters, with no space at its ends.' };
  const size = sizeOf(choice.size ?? '', choice.usable);
  if (size.problem) return { problem: size.problem };
  const args = { controller: entry.n, level: choice.level, bays: bayWords(entry, disks), start: choice.start ?? 'fast' };
  if (choice.spans) args.spans = choice.spans;
  if (size.bytes !== null) args.size = String(size.bytes);
  if (choice.stripe) args.stripe = String(choice.stripe);
  if (choice.write) args.write = choice.write;
  if (choice.read) args.read = choice.read;
  if (name !== '') args.name = name;
  return { args };
}
