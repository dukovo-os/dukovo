// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The Hardware page on a server of two processors, and the models of what it
// adds; and a machine of one processor, which has none of it.

import assert from 'node:assert/strict';
import test, { afterEach, beforeEach } from 'node:test';

import { combine } from '../lib/chart-model.js';
import { boardOf } from '../pages/hardware/devices-model.js';
import { barsOf, buttonLines, buttonName, move, toneOf } from '../pages/hardware/memory-map-model.js';
import { nodeWords } from '../pages/hardware/model.js';
import { partsOf } from '../pages/hardware/palette.js';
import { chartsOf, factsOf } from '../pages/hardware/processors-model.js';
import { isServer, serverGroups, tempRows } from '../pages/hardware/sensors-model.js';
import { bySocket } from '../pages/overview/sockets.js';
import { errorEvents } from '../pages/reliability/hardware-row.js';
import { NOW, sensors, show, time } from './hardware-fixtures.mjs';
import {
  memoryMap, processors, serverDevices, serverReads, serverSensors,
} from './hardware-server-fixtures.mjs';
import { openHardware, settle } from './hardware-view.mjs';

const realObserver = globalThis.MutationObserver;
beforeEach(() => {
  globalThis.MutationObserver = class { observe() {} disconnect() {} };
});
afterEach(() => {
  if (realObserver === undefined) delete globalThis.MutationObserver;
  else globalThis.MutationObserver = realObserver;
});

const text = (root) => root.textContent.replace(/\s+/g, ' ');

test('a server has the processors, the memory map and the firmware, and This machine names them', async (context) => {
  const world = await openHardware(context, { world: { reads: serverReads() } });
  await settle();
  const machine = text(world.card('machine'));
  assert.match(machine, /Processors2 × Intel Xeon Gold 6152 · 22 cores each, 88 threads in all/);
  assert.match(machine, /NUMA nodes2, 16 GiB each/);
  assert.match(machine, /The memory map/);
  assert.match(text(world.card('processors')), /Processor 1.*NUMA node 0 · 16 GiB.*Processor 2/);
  assert.equal(world.card('memorymap').querySelectorAll('button').filter((one) => one.getAttribute('data-slot')).length, 24);
  assert.match(text(world.card('firmware')), /iDRAC9/);
  assert.match(text(world.card('check')), /See the memory map/);
});

test('a slot that is chosen shows its module and errors, and Close puts the panel away', async (context) => {
  const world = await openHardware(context, { world: { reads: serverReads() } });
  await settle();
  const card = world.card('memorymap');
  card.querySelectorAll('button').find((one) => one.getAttribute('data-slot') === 'A1').click();
  assert.match(text(card), /Slot A131 corrected errors today, over the limit/);
  assert.match(text(card), /Serial4A1C29F0/);
  await world.press(card, 'Close');
  assert.equal(card.querySelectorAll('div').find((one) => one.getAttribute('class') === 'hw-slot').hidden, true);
});

test('a row of the errors opens the record as the command gave it, and its button closes it', async (context) => {
  const world = await openHardware(context, { world: { reads: serverReads() } });
  await settle();
  const card = world.card('errors');
  const toggle = card.querySelectorAll('button').find((one) => one.textContent === 'Record');
  // A press of the button reaches its row in a browser; the fake document does not pass an event up.
  const row = card.querySelectorAll('tr').find((one) => one.getAttribute('class') === 'hw-row');
  row.click();
  assert.match(card.querySelector('pre').textContent, /"source": "bert"/);
  assert.equal(toggle.getAttribute('aria-expanded'), 'true');
  row.click();
  assert.equal(card.querySelector('pre'), null);
});

test('a machine of one processor with no slots has none of the server\'s cards or words', async (context) => {
  const world = await openHardware(context);
  for (const id of ['processors', 'memorymap', 'firmware']) assert.equal(world.card(id), null, id);
  assert.doesNotMatch(text(world.card('machine')), /NUMA|memory map/);
  assert.ok(!world.calls.includes('/api/1/hardware/processors'));
  assert.equal(isServer(sensors()), false);
  assert.equal(boardOf({ devices: [{ name: 'x', where: 'PCI 0000:00:00.0' }] }), null);
  assert.equal(nodeWords([]), null);
});

test('a socket\'s series is part of the whole, never added to it', () => {
  const answer = ['cpu', 'cpu{socket0}', 'cpu{socket1}'].map((series, at) => ({ series, points: [[10, at + 1]] }));
  assert.deepEqual(combine(answer, 'cpu'), [{ at: 10, value: 1 }]);
  const chart = { id: 'cpu', lines: [{ series: 'cpu' }] };
  assert.deepEqual(bySocket(chart, answer).lines.map((line) => line.series), ['cpu{socket0}', 'cpu{socket1}']);
  assert.equal(bySocket(chart, answer.slice(0, 2)), chart);
});

test('the slots say their state in words, and the arrows stay inside the map', () => {
  const slot = memoryMap().groups[0].slots[0];
  assert.deepEqual(buttonLines(slot), ['A1', '16 GiB', '31 errors']);
  assert.equal(buttonName(slot), 'A1, 16 GiB, 31 errors today, channel 1');
  assert.equal(toneOf(slot, 24), 'warn');
  assert.deepEqual(move([['a', 'b'], ['c']], 0, 1, 'ArrowDown'), [1, 0]);
  assert.equal(move([['a']], 0, 0, 'x'), null);
  const bars = barsOf(slot.errors.days, 24, NOW, 'UTC');
  assert.equal(bars.bars.filter((bar) => bar.over).length, 1);
  assert.match(bars.words, /the most 31, 1 over the limit of 24/);
});

test('a processor that does not tell its power says so, and counts since the ledger began', () => {
  const [one] = processors().processors;
  assert.match(chartsOf({ ...one, series: { ...one.series, power: null } })[1].absent, /does not tell how much power/);
  assert.deepEqual(factsOf(one)[2], ['Corrected errors', '1 in 30 days']);
  assert.deepEqual(factsOf({ ...one, errors: null })[2], ['Corrected errors', 'Not counted yet']);
});

test('a server\'s temperatures are grouped, with cores and all but the hottest disk folded', () => {
  const answer = serverSensors();
  const { rows } = tempRows(answer, [], { unit: 'C', time, now: NOW / 1000 });
  const { groups, total, folded } = serverGroups(answer, rows, 'C');
  assert.equal(total, rows.length);
  assert.ok(folded >= 6);
  const first = groups.find((group) => group.id === 'processors').rows.find((row) => !row.extra);
  assert.equal(first.name, 'Processor 1, package');
  assert.equal(first.small, 'Its hottest core: core 7, 47 °C');
  assert.equal(first.from, 'The kernel');
});

test('the devices have the board\'s columns, and a narrow link says why', () => {
  const { columns, rows } = boardOf(serverDevices(), 2);
  assert.deepEqual(columns, ['Device', 'Slot', 'NUMA node', 'PCIe link', 'Driver', 'Firmware', 'PCIe errors']);
  const narrow = rows.find((row) => row.name === 'Mellanox ConnectX-4 Lx').cells[2];
  assert.equal(narrow.text, 'x4 Gen 3 of x8 Gen 3');
  assert.match(narrow.note, /4 lanes/);
  assert.equal(boardOf(serverDevices(), show().nodes?.length ?? 0).columns.includes('NUMA node'), false);
});

test('the search finds each slot and processor, and Reliability the days with errors', () => {
  const found = partsOf(memoryMap(), serverDevices(), processors()).map((one) => one.title);
  assert.ok(['Memory slot B12', 'PCIe slot 3', 'Processor 2'].every((title) => found.includes(title)));
  assert.deepEqual(partsOf(null, null, null), []);
  const events = errorEvents(memoryMap(), NOW);
  assert.equal(events.length, 7);
  assert.deepEqual([events[0].sub, events.at(-1).sub], ['A1: 1', 'A1: 31']);
});
