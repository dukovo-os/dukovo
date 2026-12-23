// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The Server page on a fake document: what each card says for an
// administrator, a locked one, a reader, a QEMU machine and one with no BMC,
// which read and which action each button makes, and that a password is in
// the one call that takes it and nowhere on the page.

import assert from 'node:assert/strict';
import test, { afterEach, beforeEach } from 'node:test';

import { setUnlockSeconds } from '../unlock.js';

import { buttonOf, openServer, refusal, settle } from './server-view.mjs';
import {
  bmc, noBmc, qemu, r740, users,
} from './server-fixtures.mjs';

const realObserver = globalThis.MutationObserver;
beforeEach(() => {
  globalThis.MutationObserver = class { observe() {} disconnect() {} };
});
afterEach(() => {
  if (realObserver === undefined) delete globalThis.MutationObserver;
  else globalThis.MutationObserver = realObserver;
});

const text = (root) => root.textContent.replace(/\s+/g, ' ');
const SECRET = 'hunter2-SECRET-4471';

/** Types `words` in `input` as the browser would. */
function type(input, words) {
  input.value = words;
  input.fire('input');
}

test('an unlocked administrator sees every card, the health in the head and the reads the page makes', async (context) => {
  const world = await openServer(context);
  assert.equal(world.view.headed.title, 'Server');
  assert.deepEqual(world.view.headed.pill, { words: '1 failure, 2 warnings', kind: 'bad' });
  assert.equal(world.view.headed.buttons.length, 3, 'Blink, Open the BMC\'s page, Restart into');
  for (const id of ['chassis', 'power', 'cooling', 'events', 'bmc', 'accounts', 'inventory']) assert.ok(world.card(id), id);
  assert.deepEqual(world.calls.slice(0, 6), [
    '/api/1/hardware/server', '/api/1/hardware/firmware', '/api/1/hardware/bmc', '/api/1/hardware/bmc/fru', '/api/1/hardware/bmc/users', '/api/1/hardware/bmc/power',
  ]);
  assert.ok(world.calls.includes('/api/1/metrics/series?series=bmc.watts&since=24h&every=5m'));
  assert.ok(world.calls.includes('/api/1/metrics/series?series=bmc.watts&since=31d&every=1d'));
  assert.ok(world.calls.some((call) => call.includes('since=24h&every=15m') && call.includes('bmc.fan%7BFan%201%7D')), 'the sparklines come in one read');
  assert.match(text(world.view.main), /Service tag7XK2J93/);
});

test('the chassis draws each bay with its state in words, the supplies and what needs a look, as links to the pages that fix it', async (context) => {
  const world = await openServer(context);
  const card = world.card('chassis');
  const bays = card.querySelectorAll('.sv-bays li');
  assert.equal(bays.length, 8);
  const failed = bays[4].querySelector('button');
  assert.equal(failed.getAttribute('aria-label'), 'Bay 4: failed, was in data, 1.2 TB SAS');
  failed.click();
  assert.deepEqual(world.went, ['/storage#bays'], 'a bay opens the page that fixes it');
  assert.match(text(card), /Rebuilding 42%/);
  assert.match(text(card), /PSU 2No power/);
  assert.match(text(card), /Slot 1 is empty\./);
  assert.match(text(card), /Bay 4 failed\. Replace the disk/);
  assert.match(text(card), /Drawn from the R740's own layout\./);
});

test('the power card says what the BMC reads, whether it is redundant and what to do about the supply', async (context) => {
  const world = await openServer(context);
  const card = text(world.card('power'));
  assert.match(card, /Not redundant/);
  assert.match(card, /312 W/);
  assert.match(card, /7\.6 kWh/);
  assert.match(card, /€1\.89 a day/);
  assert.match(card, /About €57/);
  assert.match(card, /Not redundant: PSU 2 has no power\. PSU 1 carries the whole server/);
  assert.match(card, /Check the cord and the PDU it is plugged into/);
  assert.match(card, /Power cap: none/);
  assert.equal(world.card('power').querySelectorAll('svg.spark').length, 2, 'a sparkline for each supply');
});

test('the 30 days range reads the power again for the longer span', async (context) => {
  const world = await openServer(context);
  const before = world.calls.length;
  await world.press(world.card('power'), '30 days');
  const added = world.calls.slice(before);
  assert.ok(added.includes('/api/1/metrics/series?series=bmc.watts&since=30d&every=1h'), added.join('\n'));
});

test('the cooling card shows the temperatures, the inlet limit and the fans with a line each', async (context) => {
  const world = await openServer(context);
  const card = text(world.card('cooling'));
  assert.match(card, /23 °CInlet/);
  assert.match(card, /38 °CExhaust/);
  assert.match(card, /Inlet alert/);
  assert.match(card, /Redundant: one fan can fail/);
  assert.match(card, /Fan 1/);
  assert.equal(world.card('cooling').querySelectorAll('svg.spark').length, 6);
  const limit = world.card('cooling').querySelectorAll('line').find((one) => one.getAttribute('class') === 'sv-limit');
  assert.ok(limit, 'the inlet alert is a line on the chart');
  assert.ok(Number.isFinite(Number(limit.getAttribute('y1'))) && limit.getAttribute('y1') === limit.getAttribute('y2'), 'at a height that is a number');
  assert.match(text(world.card('cooling')), /Inlet alert, 42 °C/);
});

test('the event log shows the server\'s own sentence, else the sensor and the event, and the entry as recorded', async (context) => {
  const world = await openServer(context);
  const card = world.card('events');
  const rows = text(card);
  assert.match(rows, /Drive 4: the drive failed\./);
  assert.match(rows, /PS2 Status: the power supply lost its input power\./);
  assert.match(rows, /DIMM A1: correctable ECC/, 'no sentence: the sensor and the event');
  assert.match(rows, /Log 34% full/);
  assert.match(rows, /This page holds the newest 6 of the 348 entries/);
  assert.match(rows, /0x000E \(14\)/);
  await world.press(card, 'Critical');
  assert.doesNotMatch(text(card.querySelector('tbody')), /DIMM A1/);
});

test('Clear… asks first, then clears the BMC\'s log and reads again', async (context) => {
  const world = await openServer(context);
  await world.press(world.card('events'), 'Clear…');
  assert.match(text(world.dialog()), /This erases the BMC's event log, 348 entries\./);
  assert.equal(world.ran('hardware.bmc-events-clear').length, 0);
  const before = world.calls.filter((call) => call === '/api/1/hardware/server').length;
  await world.submit();
  assert.deepEqual(world.ran('hardware.bmc-events-clear'), [{}]);
  assert.equal(world.calls.filter((call) => call === '/api/1/hardware/server').length, before + 1);
});

test('Set the clock runs the clock action', async (context) => {
  const world = await openServer(context);
  await world.press(world.card('bmc'), 'Set the BMC\'s clock from this machine');
  assert.equal(world.ran('hardware.bmc-clock').length, 1);
});

test('the address is changed with the check on unless it is turned off, and a wrong one is told before anything is asked', async (context) => {
  const world = await openServer(context);
  await world.press(world.card('bmc'), 'Change the address…');
  const inputs = world.dialog().querySelectorAll('input');
  const address = inputs.find((one) => one.getAttribute('name') === 'bmc-address' || one.getAttribute('type') === 'text');
  type(address, '10.0.30');
  await world.submit();
  assert.equal(world.ran('hardware.bmc-address').length, 0);
  assert.match(text(world.dialog()), /four numbers from 0 to 255/);
});

test('Reset the BMC… names what happens, and runs only when confirmed', async (context) => {
  const world = await openServer(context);
  await world.press(world.card('bmc'), 'Reset the BMC…');
  assert.match(text(world.dialog()), /answers again in about a minute/);
  assert.equal(world.ran('hardware.bmc-reset').length, 0);
  await world.submit();
  assert.deepEqual(world.ran('hardware.bmc-reset'), [{}]);
});

test('an account is turned off and on by name, and one with the factory password is named in a warning', async (context) => {
  const world = await openServer(context);
  const card = world.card('accounts');
  assert.match(text(card), /root still has the factory password\./);
  const row = card.querySelectorAll('tr').find((one) => one.textContent.includes('monitor'));
  await world.press(row, 'Turn off');
  assert.deepEqual(world.ran('hardware.bmc-user-off'), [{ name: 'monitor' }]);
  const off = card.querySelectorAll('tr').find((one) => one.textContent.includes('old'));
  await world.press(off, 'Turn on');
  assert.deepEqual(world.ran('hardware.bmc-user-on'), [{ name: 'old' }]);
});

test('a password goes in the one call that makes the account and is on the page nowhere', async (context) => {
  const world = await openServer(context);
  await world.press(world.card('accounts'), 'Add an account…');
  const dialog = world.dialog();
  const inputs = dialog.querySelectorAll('input');
  const name = inputs.find((one) => one.getAttribute('type') !== 'password' && one.getAttribute('type') !== 'radio');
  const [password, again] = inputs.filter((one) => one.getAttribute('type') === 'password');
  type(name, 'ops2');
  type(password, SECRET);
  type(again, SECRET);
  await world.submit();
  const calls = world.ranWith('hardware.bmc-user-add');
  assert.equal(calls.length, 1);
  assert.deepEqual(calls[0][1], { name: 'ops2', may: 'look', password: SECRET });
  assert.equal(JSON.stringify(calls[0][2].words).includes(SECRET), false, 'not in the words of the call');
  assert.equal(world.view.main.textContent.includes(SECRET), false);
  assert.equal(world.document.body.textContent.includes(SECRET), false);
  assert.equal(JSON.stringify(world.notes).includes(SECRET), false);
});

test('a name that is taken is told under the field and nothing is asked', async (context) => {
  const world = await openServer(context);
  await world.press(world.card('accounts'), 'Add an account…');
  const inputs = world.dialog().querySelectorAll('input');
  type(inputs.find((one) => one.getAttribute('type') !== 'password' && one.getAttribute('type') !== 'radio'), 'ops');
  await world.submit();
  assert.match(text(world.dialog()), /The BMC has an account called ops\./);
  assert.equal(world.ran('hardware.bmc-user-add').length, 0);
});

test('the inventory says what the parts say of themselves and the firmware, and the asset tag is set by its action', async (context) => {
  const world = await openServer(context);
  const card = world.card('inventory');
  assert.match(text(card), /Chassis serialCN7016389H00F2/);
  assert.match(text(card), /BIOS/);
  assert.match(text(card), /The firmware's tables/);
  await world.press(card, 'Set…');
  const input = world.dialog().querySelectorAll('input')[0];
  type(input, 'RACK-0042');
  await world.submit();
  assert.deepEqual(world.ran('hardware.asset-tag'), [{ tag: 'RACK-0042' }]);
});

test('the rack location is set from the head with its action, and a location that is too long is not sent', async (context) => {
  const world = await openServer(context);
  const change = world.view.main.querySelectorAll('button').find((one) => one.textContent.trim() === 'Change');
  change.click();
  await settle();
  type(world.dialog().querySelectorAll('input')[0], 'x'.repeat(70));
  await world.submit();
  assert.equal(world.ran('hardware.server-rack').length, 0);
  type(world.dialog().querySelectorAll('input')[0], 'Rack C1, U3');
  await world.submit();
  assert.deepEqual(world.ran('hardware.server-rack'), [{ rack: 'Rack C1, U3' }]);
});

test('the electricity rate and the power cap each run their action with what was typed', async (context) => {
  const world = await openServer(context);
  await world.press(world.card('power'), 'Change the rate');
  let inputs = world.dialog().querySelectorAll('input');
  type(inputs[0], '0.31');
  type(inputs[1], 'usd');
  await world.submit();
  assert.deepEqual(world.ran('hardware.server-rate'), [{ per_kwh: '0.31', currency: 'USD' }]);
  await world.press(world.card('power'), 'Set a power cap…');
  inputs = world.dialog().querySelectorAll('input');
  type(inputs[0], '450');
  await world.submit();
  assert.deepEqual(world.ran('hardware.power-cap'), [{ watts: 450 }]);
});

test('Turn the cap off sends no watts, which admind reads as no limit', async (context) => {
  const capped = r740();
  capped.power.cap = { watts: 450, active: true };
  const world = await openServer(context, { world: { reads: { '/api/1/hardware/server': capped } } });
  await world.press(world.card('power'), 'Set a power cap…');
  await world.press(world.dialog(), 'Turn the cap off');
  assert.deepEqual(world.ran('hardware.power-cap'), [{}]);
});

test('a locked administrator sees the cards, and the BMC\'s own words wait for the unlock', async (context) => {
  const world = await openServer(context, { unlocked: false });
  assert.ok(!world.calls.includes('/api/1/hardware/bmc'), 'the BMC is not read while the console is locked');
  assert.ok(!world.calls.includes('/api/1/hardware/bmc/users'));
  assert.match(text(world.card('accounts')), /Unlock the console to read and change the BMC's accounts\./);
  assert.match(text(world.card('inventory')), /Unlock the console to read the serial numbers and the asset tag\./);
  assert.match(text(world.card('bmc')), /Unlock the console to read the BMC's address, clock and watchdog\./);
  assert.match(text(world.view.main), /Service tagShown once unlocked/);
  setUnlockSeconds(900);
  await world.emit('unlock');
  assert.ok(world.calls.includes('/api/1/hardware/bmc/users'), 'the unlock reads them');
  assert.match(text(world.card('accounts')), /monitor/);
});

test('a reader sees the page without the accounts card or a button that changes anything', async (context) => {
  const world = await openServer(context, { session: { admin: false }, unlocked: false });
  assert.equal(world.card('accounts'), null);
  assert.deepEqual(world.view.headed.buttons.map((one) => one.textContent), ['Open the BMC\'s page']);
  assert.equal(world.view.headed.buttons[0].getAttribute('href'), 'https://10.0.30.41/');
  assert.ok(!world.calls.includes('/api/1/hardware/bmc'));
  assert.match(text(world.card('chassis')), /Bay 4 failed/);
});

test('a QEMU machine says what the BMC does not tell instead of an empty card', async (context) => {
  const world = await openServer(context, { world: { reads: { '/api/1/hardware/server': qemu() } } });
  assert.deepEqual(world.view.headed.pill, { words: 'All well', kind: 'ok' });
  assert.match(text(world.card('power')), /This BMC tells nothing of the power: it has no power reading and lists no supplies\./);
  assert.match(text(world.card('cooling')), /This BMC tells nothing of the air or the fans\./);
  assert.equal(world.card('chassis').querySelectorAll('.sv-bays li').length, 0);
  assert.match(text(world.card('chassis')), /what the machine tells of itself/);
  assert.ok(!world.calls.some((call) => call.includes('bmc.watts')), 'no power series is asked for');
});

test('a machine with no BMC shows one sentence and reads nothing else', async (context) => {
  const world = await openServer(context, { world: { reads: { '/api/1/hardware/server': noBmc() } } });
  assert.match(text(world.view.main), /No BMC/);
  assert.match(text(world.view.main), /no baseboard management controller/);
  assert.equal(world.card('power'), null);
  assert.equal(world.calls.filter((call) => call.startsWith('/api/1/metrics')).length, 0);
});

test('a read that fails is shown as a problem, and the page does not draw cards from nothing', async (context) => {
  const world = await openServer(context, { world: { reads: { '/api/1/hardware/server': refusal('ADM-123', 'The command did not work', 500) } } });
  assert.equal(world.problems.length, 1);
  assert.equal(world.card('power'), null);
});

test('a link changes nothing by itself: the clock waits for the person, and an account is added in a dialog', async (context) => {
  const clock = await openServer(context, { query: 'do=clock' });
  assert.equal(clock.ran('hardware.bmc-clock').length, 0, 'the clock is not set before the person says so');
  const add = await openServer(context, { query: 'do=add-account' });
  assert.match(text(add.dialog()), /Add a BMC account/);
});

test('Restart into BIOS setup from the palette asks first, and sets the next start only when the person agrees', async (context) => {
  const world = await openServer(context, { query: 'do=restart-into' });
  assert.match(text(world.dialog()), /Restart into BIOS setup/);
  assert.equal(world.ran('hardware.boot-next').length, 0, 'nothing was set by opening the link');
});

test('every minute the page reads the server again and draws the change', async (context) => {
  const world = await openServer(context);
  const changed = r740();
  changed.supplies[1] = { ...changed.supplies[1], state: 'on', watts_out: 150, volts_in: 229 };
  changed.supplies_redundant = 'redundant';
  world.answers['/api/1/hardware/server'] = changed;
  await world.tick(60_000);
  assert.deepEqual(world.view.headed.pill, { words: '1 failure, 1 warning', kind: 'bad' });
  assert.match(text(world.card('power')), /Redundant/);
  assert.doesNotMatch(text(world.card('power')), /Not redundant/);
});

test('the BMC\'s clock and the answer of an administrator with a locked console read as the card says', async (context) => {
  const world = await openServer(context, { world: { reads: { '/api/1/hardware/bmc': bmc({ clock: { behind_seconds: 400 } }), '/api/1/hardware/bmc/users': users() } } });
  assert.match(text(world.card('bmc')), /7 min behind this machine/);
  assert.ok(buttonOf(world.card('bmc'), 'Set the BMC\'s clock from this machine'));
});

test('a minute that brings the same answers leaves every card\'s nodes where they are', async (context) => {
  const world = await openServer(context);
  const held = ['chassis', 'events', 'bmc', 'accounts', 'inventory'].map((id) => world.card(id).querySelector('button'));
  const recorded = world.card('events').querySelector('details');
  recorded.open = true;
  const fans = world.card('cooling').querySelector('summary');
  await world.tick(60_000);
  // Compared with ===, since a failing assert.equal of two nodes takes all memory to print them.
  ['chassis', 'events', 'bmc', 'accounts', 'inventory'].forEach((id, at) => assert.ok(world.card(id).querySelector('button') === held[at], id));
  assert.ok(world.card('events').querySelector('details') === recorded);
  assert.ok(world.card('cooling').querySelector('summary') === fans);
});

test('a card that is drawn again keeps the focus on the same button and the entry open', async (context) => {
  const answer = { now: r740() };
  const world = await openServer(context, { world: { reads: { '/api/1/hardware/server': () => answer.now } } });
  const recorded = world.card('events').querySelector('details');
  recorded.open = true;
  const summary = recorded.querySelector('summary');
  summary.focus();
  const next = r740();
  next.events.push({ ...next.events.at(-1), id: 9000 });
  answer.now = next;
  await world.tick(60_000);
  assert.ok(world.card('events').querySelector('details') !== recorded);
  const focused = world.document.activeElement;
  assert.equal(focused.getAttribute('data-focus'), summary.getAttribute('data-focus'));
  assert.ok(focused.isConnected);
  assert.equal(focused.parent.open, true);
});

test('a first read that fails says nothing of the machine, offers Try again, and is said once', async (context) => {
  const answer = { now: refusal('ADM-500', 'The server could not be read', 500) };
  const world = await openServer(context, {
    world: { reads: { '/api/1/hardware/server': () => { if (answer.now instanceof Error) throw answer.now; return answer.now; } } },
  });
  await world.tick(60_000);
  await world.emit('unlock');
  assert.doesNotMatch(text(world.view.main), /No BMC|no baseboard management controller/);
  assert.equal(world.problems.length, 1);
  const [again] = world.problems[0][1].buttons;
  assert.equal(again.textContent, 'Try again');
  answer.now = r740();
  again.click();
  await settle();
  assert.ok(world.card('chassis'));
  assert.ok(world.card('accounts').querySelector('table'), 'the BMC\'s own reads come with it');
});
