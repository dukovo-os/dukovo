// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The words and logic of the Server page's cards, from the R740-like and the
// QEMU-like machines of server-fixtures.mjs: what needs a look, the drawing of
// the chassis, the power, the cooling, the event log, the controller, the
// accounts, the inventory and the series each card reads.

import assert from 'node:assert/strict';
import test from 'node:test';

import {
  checkNew, factoryWarning, factoryNames, accountRows, mayWords, passwordProblem,
} from '../pages/server/accounts-model.js';
import {
  backOf, emptySlotsWords, frontOf, healthLight, identifyWords, layoutOf, layoutWords,
} from '../pages/server/chassis-model.js';
import {
  answersPill, checkAddress, clockWords, controllerRows, isAddress, watchdogWords,
} from '../pages/server/controller-model.js';
import {
  coolingPill, fanLine, fanRows, inletLimit, readings, trendOf,
} from '../pages/server/cooling-model.js';
import {
  entryOf, eventRows, fullness, heldWords, partOf, recordedRows, saveFile, severityOf, wordsOf,
} from '../pages/server/events-model.js';
import {
  checkTag, firmwareRows, serviceTag, factRows as inventoryFacts,
} from '../pages/server/inventory-model.js';
import {
  badgeFor,
} from '../pages/server/badge.js';
import {
  fanSeries, powerPath, rangeOf, sparksPath, supplySeries, temperaturePath, energyPath,
} from '../pages/server/metrics-model.js';
import {
  badgeOf, checkRack, factRows, hasBmc, healthOf, needsOf, staleWords,
} from '../pages/server/model.js';
import {
  capAction, capWords, checkCap, checkRate, costOf, moneyWords, redundancyLine, redundancyPill, supplyRows, voltageRows,
} from '../pages/server/power-model.js';
import {
  bmc, firmware, fru, NOW_SECONDS, noBmc, qemu, r740, time, users,
} from './server-fixtures.mjs';

test('a machine has a BMC when the answer names one, and nothing else is a BMC', () => {
  assert.equal(hasBmc(r740()), true);
  assert.equal(hasBmc(qemu()), true);
  assert.equal(hasBmc(noBmc()), false);
  assert.equal(hasBmc(null), false);
  assert.equal(hasBmc({ bmc: 'yes' }), false);
});

test('what needs a look: a failed bay, a rebuild, a supply without power and a slow link, and who must act', () => {
  const needs = needsOf(r740());
  assert.deepEqual(needs.map((one) => one.words), [
    'Bay 4 failed. Replace the disk', 'Bay 6 is rebuilding data, 42%', 'PSU 2 has no power', 'Slot 2, port 1: 1 Gb/s of 25',
  ]);
  assert.deepEqual(needs.map((one) => one.tone), ['bad', 'warn', 'warn', 'warn']);
  assert.deepEqual(needs.map((one) => one.person), [true, false, true, false], 'a rebuild and a slow link need no one yet');
  assert.equal(needs[0].href, '/storage#bays');
  assert.deepEqual(needsOf(qemu()), []);
});

test('the page\'s health is a pill of failures and warnings, and its badge counts what a person must do', () => {
  assert.deepEqual(healthOf(r740()), { words: '1 failure, 2 warnings', kind: 'bad' });
  assert.deepEqual(healthOf(qemu()), { words: 'All well', kind: 'ok' });
  assert.deepEqual(badgeOf(r740()), { count: 2, label: 'need a look', kind: 'info' });
  assert.equal(badgeOf(qemu()), null);
});

test('the navigation shows the Server page only for a machine with a BMC, with a count only when there is one', () => {
  assert.deepEqual(badgeFor(r740()), { count: 2, label: 'need a look', kind: 'info', show: true });
  assert.deepEqual(badgeFor(qemu()), { count: 0, show: true }, 'listed, with no number');
  assert.equal(badgeFor(noBmc()), null);
  assert.equal(badgeFor(null), null);
});

test('the facts under the title, and the rack location a person may change', () => {
  const rows = factRows(r740(), { tag: '7XK2J93', admin: true, up: '12 days' });
  assert.deepEqual(rows.map((row) => row.label), ['Model', 'Service tag', 'Management controller', 'On for', 'Rack location']);
  assert.equal(rows[1].mono, true);
  assert.equal(rows[4].change, 'rack');
  assert.deepEqual(checkRack(' B4, U12 '), { rack: 'B4, U12' });
  assert.match(checkRack('').error, /1 to 64 characters/);
  assert.match(checkRack('x'.repeat(65)).error, /1 to 64 characters/);
});

test('a snapshot older than five minutes says how old it is', () => {
  const snapshot = (read) => ({ read });
  assert.equal(staleWords(snapshot('2026-11-30T14:03:00Z'), NOW_SECONDS, time), null);
  assert.match(staleWords(snapshot('2026-11-30T13:00:00Z'), NOW_SECONDS, time), /^Last read /);
  assert.equal(staleWords({}, NOW_SECONDS, time), null);
});

test('the chassis is drawn from the model\'s layout, and from what the machine says when the layout is not known', () => {
  const layout = layoutOf(r740().machine);
  assert.equal(layout.name, 'R740');
  assert.equal(layoutOf(qemu().machine), null);
  const front = frontOf(r740(), layout);
  assert.deepEqual(front.light, { kind: 'bad', words: 'Health: needs attention' });
  assert.deepEqual(front.bays.map((bay) => bay.kind), ['use', 'use', 'use', 'use', 'fail', 'use', 'rebuild', 'ready']);
  assert.equal(front.bays[6].sub, '42% · into data');
  assert.equal(frontOf(qemu(), null).bays.length, 0);
  assert.equal(healthLight(qemu()).words, 'Health: well');
});

test('the back has its slots, the card on the board, the supplies and the BMC port, and names the empty slots', () => {
  const back = backOf(r740(), layoutOf(r740().machine));
  assert.deepEqual(back.emptySlots, ['Slot 1']);
  assert.deepEqual(back.supplies.map((one) => [one.name, one.kind]), [['PSU 1', 'ok'], ['PSU 2', 'fail']]);
  assert.deepEqual(back.slots.map((slot) => slot.jacks.length), [0, 2, 2]);
  assert.equal(back.onboard[0].jacks.length, 4);
  assert.equal(back.bmc.address, '10.0.30.41');
  // The firmware's own names of the slots are matched to the layout's by their number.
  const named = { ...r740(), slots: r740().slots.map((slot) => ({ ...slot, name: `PCIe ${slot.name}` })) };
  const drawn = backOf(named, layoutOf(named.machine));
  assert.deepEqual(drawn.slots.map((slot) => [slot.name, slot.empty]), [['Slot 1', true], ['Slot 2', false], ['Slot 3', false]]);
  assert.equal(drawn.slots[1].device, 'Mellanox ConnectX-4 Lx');
  assert.equal(backOf(qemu(), null).supplies.length, 0);
  assert.equal(emptySlotsWords([]), '');
  assert.equal(emptySlotsWords(['Slot 1']), 'Slot 1 is empty.');
  assert.equal(emptySlotsWords(['Slot 1', 'Slot 3']), 'Slot 1 and Slot 3 are empty.');
  assert.match(layoutWords(layoutOf(r740().machine)), /R740's own layout/);
  assert.match(layoutWords(null), /what the machine tells of itself/);
  assert.equal(identifyWords('on'), 'Identify light on');
  assert.equal(identifyWords(null), '');
});

test('the power card: redundancy in words, the supplies with advice, and the voltages with the one that is wrong', () => {
  assert.deepEqual(redundancyPill(r740()), { word: 'Not redundant', kind: 'warn' });
  const line = redundancyLine(r740());
  assert.equal(line.lead, 'Not redundant: PSU 2 has no power.');
  assert.match(line.rest, /PSU 1 carries the whole server/);
  const rows = supplyRows(r740());
  assert.equal(rows[0].input, '229 V');
  assert.equal(rows[0].advice, null);
  assert.match(rows[1].advice, /Check the cord and the PDU/);
  assert.deepEqual(voltageRows(r740()).map((row) => [row.name, row.words, row.tone]), [
    ['PS1 Voltage 1', '229 V', null], ['PS2 Voltage 2', '0 V', 'bad'], ['System Board 3.3V', '3.3 V', null],
  ]);
});

test('the cost of the energy is said with the currency, a month as thirty days and a year as 365', () => {
  assert.equal(moneyWords(1.891, 'EUR'), '€1.89');
  assert.equal(moneyWords(57.2, 'USD', 0), '$57');
  const cost = costOf({ per_kwh: 0.25, currency: 'EUR' }, { kwh: 7.6 }, 57);
  assert.deepEqual(cost, {
    rate: 'At €0.25 per kWh', day: '€1.90 a day', month: 'About €57', year: 'About €694', soFar: '€14.25',
  });
  assert.equal(costOf({ per_kwh: 0.25, currency: 'EUR' }, { kwh: 7.6 }, null).soFar, null);
  assert.equal(costOf(null, { kwh: 7.6 }, 0), null);
  assert.equal(costOf({ per_kwh: 0.25, currency: 'EUR' }, null, 0), null);
});

test('the power cap and the electricity rate are checked before they are sent', () => {
  assert.deepEqual(capWords({ active: false }), { line: 'Power cap: none.', active: false });
  assert.deepEqual(checkCap('300'), { watts: 300 });
  assert.match(checkCap('0').error, /1 to 65,535 watts/);
  assert.match(checkCap('x').error, /1 to 65,535 watts/);
  assert.deepEqual(checkRate('0.25', 'eur'), { per_kwh: '0.25', currency: 'EUR' }, 'the text admind takes, not a number');
  assert.deepEqual(checkRate(' 0,123456 ', 'usd'), { per_kwh: '0.123456', currency: 'USD' });
  for (const typed of ['0.1234567', '0100', '.25', '0', '100.5', '1e2']) assert.equal(checkRate(typed, 'EUR').field, 'amount', typed);
  assert.match(checkRate('', '').error, /0\.001 to 100/);
  assert.equal(capAction({ active: false }), '');
});

test('the cooling card: the readings, a steady difference, the fans as one line and the inlet alert', () => {
  const cooling = r740().cooling;
  const words = readings(cooling, trendOf(cooling.inlet, cooling.exhaust));
  assert.deepEqual(words.map((one) => one.value), ['23 °C', '38 °C', '15 °C']);
  assert.deepEqual(coolingPill(cooling), { word: 'Redundant', kind: 'ok' });
  assert.deepEqual(fanLine(cooling), { tone: 'ok', lead: 'Redundant: one fan can fail', rest: '6 of 6 turning' });
  assert.equal(fanRows(cooling).length, 6);
  assert.deepEqual(inletLimit(cooling), { value: 42, label: 'Inlet alert' });
  assert.equal(inletLimit({}), null);
});

test('the event log shows the sentence the server says, else the sensor and what happened', () => {
  const events = r740().events;
  assert.deepEqual(events.map(wordsOf), [
    'System Event: system powered on', 'PS Redundancy: redundancy lost', 'PS2 Status: the power supply lost its input power.',
    'DIMM A1: correctable ECC', 'Drive Slot 6: hot spare', 'Drive 4: the drive failed.',
  ]);
  assert.equal(wordsOf({ sensor: null, event: 'cover opened' }), 'cover opened');
  assert.equal(wordsOf({ said: null, sensor: 'Fan 1', event: 'stopped' }), 'Fan 1: stopped');
  assert.equal(wordsOf({ said: 'Fan 1 stopped.', sensor: 'Fan 1', event: 'stopped' }), 'Fan 1 stopped.');
});

test('the entry as recorded is the id in hex and decimal, the sensor and its number, the type, the event and its direction', () => {
  assert.deepEqual(recordedRows(r740().events[0]), [
    ['Record', '0x0009 (9)'], ['Sensor', 'System Event (number 1)'], ['Type', 'System Event'], ['Offset', 'system powered on'], ['Direction', 'asserted'],
  ]);
});

test('the log lists the newest first, by severity when asked, links a part and keeps the rest for a Show more', () => {
  const all = eventRows(r740().events, time, {});
  assert.equal(all.total, 6);
  assert.equal(all.left, 0);
  assert.equal(all.rows[0].words, 'Drive 4: the drive failed.');
  assert.deepEqual(all.rows[0].part, { name: 'Bay 4', href: '/storage#bays' });
  assert.deepEqual(eventRows(r740().events, time, { filter: 'critical' }).rows.map((row) => row.words), ['Drive 4: the drive failed.', 'PS2 Status: the power supply lost its input power.']);
  const some = eventRows(r740().events, time, { shown: 2 });
  assert.equal(some.rows.length, 2);
  assert.equal(some.left, 4);
  assert.equal(severityOf({ severity: 'critical' }).word, 'Critical');
  assert.equal(partOf({ sensor: 'Cover' }), null);
});

test('the log\'s fullness warns at 80 percent, and says when the page holds fewer entries than the log has', () => {
  assert.equal(fullness(r740().log).words, 'Log 34% full');
  assert.equal(fullness(r740().log).tone, null);
  assert.equal(fullness({ entries: 900, capacity: 1024 }).tone, 'warn');
  assert.equal(fullness({ entries: 1024, capacity: 1024, overflow: true }).tone, 'bad');
  assert.equal(fullness({}), null);
  assert.match(heldWords(r740().log, 6), /newest 6 of the 348 entries/);
  assert.equal(heldWords(qemu().log, 3), null);
  const file = saveFile(r740().events, 'critical', '2026-11-30T14:05:00Z');
  assert.equal(file.name, 'bmc-event-log.json');
  const saved = JSON.parse(file.text);
  assert.equal(saved.events.length, 2);
  assert.equal(saved.events[0].id, 14, 'newest first');
});

test('the controller card: whether it answers, its clock and watchdog, and the address that is typed', () => {
  assert.deepEqual(answersPill(r740().bmc, NOW_SECONDS, time), { word: 'Answers', kind: 'ok' });
  assert.equal(clockWords(bmc().clock), '2 s behind this machine');
  assert.match(watchdogWords(bmc().watchdog, time), /^Running, 60 s timeout/);
  assert.equal(controllerRows(r740().bmc, null, time)[0].label, 'Controller');
  assert.equal(isAddress('10.0.30.41'), true);
  assert.equal(isAddress('10.0.30'), false);
  assert.deepEqual(checkAddress({ mode: 'static', address: '10.0.30.42', prefix: '24', gateway: '10.0.30.1', check: true }), {
    mode: 'static', address: '10.0.30.42', prefix: 24, check: true, gateway: '10.0.30.1',
  });
  assert.equal(checkAddress({ mode: 'static', address: 'bad', prefix: '24', gateway: '', check: true }).field, 'address');
  assert.deepEqual(checkAddress({ mode: 'dhcp', check: true }), { mode: 'dhcp', check: true });
});

test('the accounts: what each may do, the factory password named, and a new account checked', () => {
  assert.equal(mayWords('administer'), 'Administer');
  assert.equal(mayWords('other 7'), 'Other (7)');
  assert.equal(mayWords('none'), 'No access');
  const rows = accountRows(users());
  assert.deepEqual(rows.map((row) => [row.name, row.may, row.state]), [
    ['root', 'Administer', 'Factory password'], ['ops', 'Operate', 'On'], ['monitor', 'Look only', 'On'], ['old', 'Look only', 'Off'],
  ]);
  assert.deepEqual(factoryNames(users()), ['root']);
  assert.equal(factoryWarning(users()).lead, 'root still has the factory password.');
  assert.equal(factoryWarning({ users: [] }), null);
  assert.deepEqual(checkNew(users(), 'ops2', 'operate'), { name: 'ops2', may: 'operate' });
  assert.equal(checkNew(users(), 'ops', 'operate').field, 'name');
  assert.equal(checkNew(users(), 'new', 'god').field, 'may');
  // A name starts with a letter or digit, as the action takes it, so that bmc never reads it as an option.
  for (const name of ['-x', '.hidden', '_x', 'a@b', 'lab ops', 'x'.repeat(17), '']) {
    assert.equal(checkNew(users(), name, 'look').field, 'name', name);
  }
  assert.deepEqual(checkNew(users(), ' 7lab.ops_2-dc ', 'look'), { name: '7lab.ops_2-dc', may: 'look' });
  // A BMC that does not say whether an account may sign in.
  const untold = accountRows({ users: [{ id: 2, name: 'root', privilege: 'administer', enabled: null, factory_password: true }] });
  assert.deepEqual(untold.map((row) => [row.state, row.on, row.factory]), [['Not told', false, false]]);
  assert.equal(passwordProblem(''), 'Type a password.');
  assert.match(passwordProblem('a'.repeat(21)), /at most 20/);
  assert.equal(passwordProblem('longenough1'), null);
  assert.match(passwordProblem('tab\there'), /letters, digits/);
});

test('the inventory: the firmware table, the service tag and the asset tag that is typed', () => {
  const rows = firmwareRows(firmware());
  assert.ok(Array.isArray(rows.rows) || rows.length > 0);
  assert.equal(serviceTag(fru()), '7XK2J93');
  assert.equal(serviceTag(null), null);
  assert.deepEqual(inventoryFacts(fru(), r740().machine).map((row) => row.label), ['Product', 'Service tag', 'Chassis serial', 'Board', 'Asset tag']);
  assert.deepEqual(checkTag('ABC'), { tag: 'ABC' });
  assert.match(checkTag('').error, /Remove the tag/);
  assert.match(checkTag('x'.repeat(100)).error, /1 to 63/);
});

test('the series each card reads: the watts, the energy by day, the temperatures and the sparklines', () => {
  assert.equal(powerPath(rangeOf('24h')), '/api/1/metrics/series?series=bmc.watts&since=24h&every=5m');
  assert.equal(energyPath(), '/api/1/metrics/series?series=bmc.watts&since=31d&every=1d');
  assert.equal(temperaturePath(r740().cooling, rangeOf('24h')), '/api/1/metrics/series?series=bmc.temp%7BInlet%20Temp%7D&series=bmc.temp%7BExhaust%20Temp%7D&since=24h&every=5m');
  assert.equal(sparksPath(['bmc.fan{Fan 1}']), '/api/1/metrics/series?series=bmc.fan%7BFan%201%7D&since=24h&every=15m');
  assert.equal(sparksPath([]), null);
  assert.equal(supplySeries(r740().supplies[0]), 'bmc.power{Pwr Consumption 1}');
  assert.equal(supplySeries({ name: 'PSU 9' }), null);
  assert.equal(fanSeries({ name: 'Fan 1' }), 'bmc.fan{Fan 1}');
  assert.equal(fanSeries({ name: 'Fan 1', series: 'Fan1A' }), 'bmc.fan{Fan1A}');
});

test('a line of the BMC event log finds its entry by number and time, and a cleared log\'s new numbers do not match', () => {
  const entries = [
    { id: 420, time: '2026-11-30T16:14:01Z', event: 'failure detected', said: 'A drive failed (Drive 4).' },
    { id: 421, time: null, since_start: 100, event: 'upper critical going high' },
    { id: 422, time: null, since_start: 90061, event: 'presence detected' },
    { id: 423, time: null, since_start: null, event: 'OEM record, type 0xC1' },
  ];
  assert.equal(entryOf(entries, 420, '2026-11-30T16:14:01Z'), entries[0]);
  assert.equal(entryOf(entries, '420', '2026-11-30T16:14:01Z'), entries[0]);
  assert.equal(entryOf(entries, 420, '2026-11-29T16:14:01Z'), null, 'the log was cleared and 420 came again');
  assert.equal(entryOf(entries, 421, 'start +00:01:40'), entries[1]);
  assert.equal(entryOf(entries, 422, 'start +1-01:01:01'), entries[2]);
  assert.equal(entryOf(entries, 423, 'no time'), entries[3]);
  assert.equal(entryOf(null, 420, '2026-11-30T16:14:01Z'), null);
  assert.equal(entryOf(entries, 999, 'no time'), null);
});
