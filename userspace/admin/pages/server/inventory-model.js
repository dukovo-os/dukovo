// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What the Inventory and firmware card says, as plain values: what the parts
// say of themselves (the BMC's FRU, which an administrator reads once the
// console is unlocked, serial numbers included), the firmware table every
// reader sees, the checks of the asset tag and the file the card saves. The
// answers are `bmc fru --json` and `hardware firmware --json`.

import { modelWords } from './model.js';

const list = (value) => (Array.isArray(value) ? value : []);

/** How many rows of the firmware table show before "Show more". */
export const FIRMWARE_SHOWN = 10;

const MONTHS = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];

/** "Jun 12, 2023" for "2023-06-12"; any other text as it is. */
export function dateWords(text) {
  const found = /^(\d{4})-(\d{2})-(\d{2})/.exec(String(text));
  if (!found || Number(found[2]) < 1 || Number(found[2]) > 12) return String(text);
  return `${MONTHS[Number(found[2]) - 1]} ${Number(found[3])}, ${found[1]}`;
}

/** Where a firmware row was read from, in words. */
export function fromWords(row) {
  switch (row.from) {
    case 'firmware-tables': return 'The firmware\'s tables';
    case 'bmc': return 'The BMC';
    case 'controller': return 'The controller';
    case 'card': return 'The card';
    case 'disk': return /^Bays? /.test(row.part ?? '') ? 'The disks, through the controller' : 'The disk';
    case 'kernel': return 'The kernel';
    default: return row.from ? String(row.from) : 'Not told';
  }
}

/** The firmware table: `{rows, total, left}`; each row `{part, version, from}` with the date after the version. The first `shown` rows are kept. */
export function firmwareRows(answer, shown = FIRMWARE_SHOWN) {
  const all = Array.isArray(answer) ? answer : list(answer?.rows ?? answer?.firmware);
  const rows = all.slice(0, shown).map((row) => ({
    part: row.part, version: [row.version, row.date ? dateWords(row.date) : null].filter(Boolean).join(', ') || 'Not told', from: fromWords(row),
  }));
  return { rows, total: all.length, left: Math.max(0, all.length - rows.length) };
}

export const moreFirmwareWords = (left) => `Show ${left} more`;

/** "BMC, iDRAC9" etc are the rows' own words; the caption of the table says how many are shown. */
export const firmwareCaption = (shown, total) => (shown < total ? `Firmware versions, the first ${shown} of ${total}` : 'Firmware versions');

/**
 * What the parts say of themselves, `[{label, value, mono, tag}]`, from `fru`
 * (`bmc fru --json`) and `machine` (the page's `machine` member). A field the
 * FRU leaves empty is left out. The row of the asset tag has `tag: true`, and
 * its value is empty when none is set.
 */
export function factRows(fru, machine) {
  const product = fru?.product;
  const rows = [];
  const add = (label, value, mono = false) => {
    if (typeof value === 'string' && value.trim() !== '') rows.push({ label, value: value.trim(), mono });
  };
  add('Product', product?.name || modelWords(machine));
  add('Service tag', product?.serial_number, true);
  add('Chassis serial', fru?.chassis?.serial_number, true);
  if (fru?.board) {
    const board = [fru.board.part_number, fru.board.serial_number ? `serial ${fru.board.serial_number}` : null].filter(Boolean).join(', ');
    add('Board', board, true);
  }
  rows.push({ label: 'Asset tag', value: product?.asset_tag?.trim() ?? '', mono: false, tag: true });
  return rows;
}

/** The service tag, once the FRU is read; null before. */
export const serviceTag = (fru) => (fru?.product?.serial_number?.trim() || null);

export const LOCKED_NOTE = 'Unlock the console to read the serial numbers and the asset tag.';
export const FACTS_HEAD = 'What the parts say of themselves';

/** The asset tag typed: `{tag}`, or `{error}`. DCMI's asset tag is 1 to 63 printable ASCII characters. */
export function checkTag(text) {
  const tag = String(text).trim();
  if (tag === '') return { error: 'Type the tag, or use Remove the tag.' };
  if (tag.length > 63 || !/^[\x20-\x7e]+$/.test(tag)) return { error: 'An asset tag is 1 to 63 letters, digits and the usual signs.' };
  return { tag };
}

/** The file Save as a file makes: `{name, text}`, the facts and the firmware as JSON. */
export function saveFile(fru, machine, firmware, nowIso) {
  const facts = factRows(fru, machine).filter((row) => row.value !== '').map(({ label, value }) => ({ label, value }));
  const rows = (Array.isArray(firmware) ? firmware : list(firmware?.rows ?? firmware?.firmware));
  return { name: 'server-inventory.json', text: `${JSON.stringify({ format: 1, saved: nowIso, facts, firmware: rows }, null, 2)}\n` };
}
