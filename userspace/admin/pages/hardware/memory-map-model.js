// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What the Memory map card says, from `hardware memory --json`, as plain
// values. A board the program knows is laid out by processor, channel and tab
// color; any other machine has a plain list of the slots in the firmware's
// order. An error count is that of the ledger, whose days are the machine's
// local days.

import { amountWords } from './model.js';

export const NOT_READ = 'The memory map could not be read.';

const counted = (count, noun) => `${count} ${noun}${count === 1 ? '' : 's'}`;
const list = (value) => (Array.isArray(value) ? value : []);

export const groupsOf = (map) => list(map?.groups);
export const slotsOf = (map) => groupsOf(map).flatMap((group) => list(group.slots));
/** Whether the machine has slots to show: a machine with none has no card. */
export const hasSlots = (map) => slotsOf(map).length > 0;

/** How bad a slot is: `bad` for an uncorrected error, `warn` over the limit or with errors today, `ok` for a module with neither, `empty` without one. */
export function toneOf(slot, limit) {
  if (!slot.module) return 'empty';
  if (slot.errors?.uncorrected > 0) return 'bad';
  return slot.errors && (slot.errors.today > limit || slot.errors.today > 0) ? 'warn' : 'ok';
}

/** The lines on a slot's button: `[name, size, state]`; an empty one says so. */
export function buttonLines(slot) {
  if (!slot.module) return [slot.slot, 'Empty'];
  const { errors } = slot;
  let words = 'Not counted';
  if (errors) {
    if (errors.uncorrected > 0) words = counted(errors.uncorrected, 'uncorrected error');
    else words = errors.today > 0 ? counted(errors.today, 'error') : 'No errors';
  }
  return [slot.slot, amountWords(slot.module.bytes) ?? 'Module', words];
}

/** The button's name for a screen reader: "A1, 16 GiB, 31 errors today, channel 1". */
export function buttonName(slot) {
  const [name, size, state] = buttonLines(slot);
  const today = slot.errors && !(slot.errors.uncorrected > 0) ? `${state} today` : state;
  return [name, size, today, slot.channel ? `channel ${slot.channel}` : null].filter(Boolean).join(', ');
}

export const groupTitle = (group) => [
  group.processor ? `Processor ${group.processor}` : 'Memory slots',
  list(group.nodes).length > 0 ? `NUMA ${group.nodes.length === 1 ? 'node' : 'nodes'} ${group.nodes.join(', ')}` : null,
].filter(Boolean).join(' · ');

/** "32 GiB DDR4 2666 MT/s, registered, in 2 of 24 slots". */
export function totalWords(map) {
  const made = [amountWords(map.total_bytes), map.kind, map.speed > 0 ? `${map.speed} MT/s` : null].filter(Boolean).join(' ');
  return [made, map.registered ? 'registered' : null, `in ${map.modules} of ${map.slots} slots`].filter(Boolean).join(', ');
}

/** The pill of the advice: "2 pieces of advice", or null when there is none to act on. */
export function advicePill(map) {
  const count = list(map?.advice).filter((one) => one.tone !== 'ok').length;
  return count === 0 ? null : { word: count === 1 ? '1 piece of advice' : `${count} pieces of advice`, tone: 'warn' };
}

/** The heading of the chosen slot, `{words, tone}`. */
export function stateOf(slot, limit) {
  if (!slot.module) return { words: 'Empty', tone: 'off' };
  const errors = slot.errors;
  if (!errors) return { words: 'Errors are not counted yet', tone: 'off' };
  if (errors.uncorrected > 0) return { words: `${counted(errors.uncorrected, 'uncorrected error')} in ${list(errors.days).length || 30} days`, tone: 'bad' };
  if (errors.today > limit) return { words: `${counted(errors.today, 'corrected error')} today, over the limit`, tone: 'warn' };
  return errors.today > 0 ? { words: `${counted(errors.today, 'corrected error')} today`, tone: 'warn' } : { words: 'No errors today', tone: 'ok' };
}

/** The facts of the chosen slot, `[[label, value, mono]]`. */
export function factsOf(slot, since) {
  const day = /^(\d{4})-(\d{2})-(\d{2})$/.exec(since ?? '');
  const from = day ? dayLabel(Date.UTC(day[1], day[2] - 1, day[3], 12), 0, 'UTC') : since;
  const { module, errors } = slot;
  if (!module) return [['Module', 'None', false]];
  const made = [amountWords(module.bytes), module.kind, module.speed > 0 ? `${module.speed} MT/s` : null].filter(Boolean).join(' ');
  const rows = [
    ['Module', [made, module.registered ? 'registered' : null].filter(Boolean).join(', '), false],
    ['Maker', module.maker ?? 'Not told', false],
    ['Part number', module.part ?? 'Not told', true],
    ['Serial', module.serial ?? 'Not told', true],
  ];
  if (errors) {
    rows.push(['Corrected', `${errors.today} today, ${errors.month} in 30 days`, false]);
    rows.push(['Uncorrected', errors.uncorrected > 0 ? `${errors.uncorrected} in 30 days` : `None since ${from}`, false]);
  }
  return rows;
}

/** The size of the bars' picture, in the units of its `viewBox`. */
export const BARS = Object.freeze({ width: 300, height: 72, gap: 0.2 });

/** The label of the day `back` days before `now` (milliseconds), in the person's zone: "Oct 24". */
export const dayLabel = (now, back, zone) => new Intl.DateTimeFormat('en-US', { month: 'short', day: 'numeric', timeZone: zone }).format(new Date(now - back * 86_400_000));

/**
 * The bars of `days` (oldest first, ending today) with the limit line:
 * `{bars: [{x, y, width, height, over}], limitY, words, rows}`. The picture
 * is as high as the highest day or the limit, whichever is more.
 */
export function barsOf(days, limit, now, zone) {
  const values = list(days);
  const top = Math.max(limit, ...values, 1) * 1.15;
  const step = values.length > 0 ? BARS.width / values.length : BARS.width;
  const bars = values.map((value, at) => {
    const height = value > 0 ? Math.max(1, (value / top) * BARS.height) : 0;
    return {
      x: at * step + (step * BARS.gap) / 2, y: BARS.height - height, width: step * (1 - BARS.gap), height, over: value > limit,
    };
  }).filter((bar) => bar.height > 0);
  const rows = values.map((value, at) => [dayLabel(now, values.length - 1 - at, zone), value]).filter(([, value]) => value > 0).reverse();
  const most = Math.max(0, ...values);
  const over = values.filter((value) => value > limit).length;
  const words = most === 0
    ? `Corrected errors each day, ${values.length} days: none. The limit is ${limit} a day.`
    : `Corrected errors each day, ${values.length} days: ${counted(rows.length, 'day')} with errors, the most ${most}, ${over} over the limit of ${limit} a day.`;
  return {
    bars, limitY: BARS.height - (limit / top) * BARS.height, words, rows,
  };
}

/** Where an arrow key goes from `[row, column]` in `grid` (rows of buttons, a row may be shorter); null for a key that is not one. */
export function move(grid, row, column, key) {
  const clamp = (value, most) => Math.min(most, Math.max(0, value));
  const at = (r, c) => [r, clamp(c, grid[r].length - 1)];
  switch (key) {
    case 'ArrowRight': return at(row, column + 1);
    case 'ArrowLeft': return at(row, column - 1);
    case 'ArrowDown': return at(clamp(row + 1, grid.length - 1), column);
    case 'ArrowUp': return at(clamp(row - 1, grid.length - 1), column);
    case 'Home': return at(row, 0);
    case 'End': return at(row, grid[row].length - 1);
    default: return null;
  }
}
