// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The Ports, Optics and Bonds panels and their dialogs on a fake document.

import assert from 'node:assert/strict';
import test from 'node:test';

import { bonds, optics } from './networking-fixtures.mjs';
import { openNetworking, settle } from './networking-view.mjs';

test('the three panels say what the board says of this server', async (context) => {
  const world = await openNetworking(context);
  const words = (id) => world.section(id).textContent;
  assert.match(words('ports-h'), /1 slow link/);
  assert.match(words('ports-h'), /1 Gb\/s of 25: check the cable or the switch port/);
  assert.match(words('ports-h'), /switch core-b4, port Te1\/0\/12, VLAN 20/);
  assert.match(words('ports-h'), /3 receive errors/);
  assert.match(words('ports-h'), /Nothing heard/);
  assert.match(words('optics-h'), /1 falling/);
  assert.match(words('optics-h'), /Its receive light fell 2\.1 dB in 30 days/);
  assert.match(words('optics-h'), /Warning below −9\.9 · alarm below −11\.9/);
  assert.match(words('bonds-h'), /1 partner mismatch/);
  assert.match(words('bonds-h'), /20 Gb\/s in all/);
  assert.match(words('bonds-h'), /Its ports answer to two switches that are not stacked\./);
  assert.match(words('bonds-h'), /None in 30 days/);
});

test('the module that is picked is the one drawn in full', async (context) => {
  const world = await openNetworking(context);
  world.section('optics-h').querySelector('[data-pick="net6"]').click();
  assert.equal(world.section('optics-h').querySelector('[data-detail="net6"]') !== null, true);
});

test('Blink flashes a port for 5 minutes and Stop ends it', async (context) => {
  const world = await openNetworking(context);
  const blink = () => world.section('ports-h').querySelector('[data-blink="net2"]');
  blink().click();
  await settle();
  blink().click();
  await settle();
  assert.deepEqual(world.runs, [['network.blink', { port: 'net2', seconds: 300 }], ['network.blink', { port: 'net2', seconds: 0 }]]);
});

test('a reader reads ports and bonds and is offered no change, and the modules are not read', async (context) => {
  const world = await openNetworking(context, { admin: false });
  assert.equal(world.heads[0].buttons.length, 0);
  assert.equal(world.button('Blink'), undefined);
  assert.equal(world.button('Change…'), undefined);
  assert.equal(world.section('optics-h').hidden, true);
});

test('a locked administrator is offered to read the modules', async (context) => {
  const world = await openNetworking(context, { unlocked: false });
  assert.notEqual(world.button('Read the modules'), undefined);
});

test('Add a bond sends the ticked ports and the mode, tried for 2 minutes', async (context) => {
  const world = await openNetworking(context);
  world.button('Add a bond').click();
  await settle();
  const dialog = world.document.body.querySelector('dialog');
  const boxes = dialog.querySelectorAll('input[name="port"]');
  // Only free ports are offered.
  assert.deepEqual(boxes.map((box) => box.getAttribute('value')), ['net2', 'net4', 'net5']);
  for (const box of boxes.slice(1)) {
    box.checked = true;
    box.closest('fieldset').fire('change');
  }
  const lacp = dialog.querySelectorAll('input[name="mode"]')[1];
  for (const one of dialog.querySelectorAll('input[name="mode"]')) one.checked = one === lacp;
  lacp.closest('fieldset').fire('change');
  assert.match(dialog.textContent, /Slot 2, port 2 has no link yet:/);
  dialog.querySelector('form').fire('submit');
  await settle();
  assert.deepEqual(world.runs, [['network.bond-add', {
    name: 'bond2', ports: 'net4 net5', mode: '802.3ad', hash: 'layer3+4', rate: 'fast', try: 120,
  }]]);
});

test('a bond\'s primary port can be given up in its form', async (context) => {
  const answer = bonds();
  Object.assign(answer.bonds[0], { mode: 'active-backup', primary: 'net6', rate: null });
  const world = await openNetworking(context, { reads: { '/api/1/network/bonds': answer } });
  world.button('Change…').click();
  await settle();
  const dialog = world.document.body.querySelector('dialog');
  const primary = dialog.querySelector('#bond-primary');
  assert.equal(primary.value, 'net6');
  primary.value = '';
  primary.closest('fieldset').fire('change');
  assert.equal(primary.value, '', 'the choice stays when the form is drawn again');
  dialog.querySelector('form').fire('submit');
  await settle();
  assert.deepEqual(world.runs, [['network.bond-set', { name: 'bond0', primary: 'none', try: 120 }]]);
});

test('the line that offers to read the modules is not drawn again by a new read', async (context) => {
  const world = await openNetworking(context, { unlocked: false });
  const line = world.section('optics-h').querySelector('p');
  await world.tick(10_000);
  assert.ok(world.section('optics-h').querySelector('p') === line);
});

test('the module that is picked keeps the focus when a temperature changes', async (context) => {
  let warmer = 0;
  const changed = () => {
    const answer = optics();
    for (const module of answer.modules) if (module.temperature) module.temperature.now += warmer;
    return answer;
  };
  const world = await openNetworking(context, { reads: { '/api/1/network/optics': changed } });
  const pick = () => world.section('optics-h').querySelectorAll('button').find((one) => one.getAttribute('data-pick'));
  const before = pick();
  before.focus();
  warmer = 7;
  // The modules are read less often than the ports, by the clock.
  const later = Date.now() + 3_600_000;
  context.mock.method(Date, 'now', () => later);
  await world.tick(10_000);
  assert.ok(pick() !== before, 'the table was drawn again');
  assert.ok(world.document.activeElement === pick());
});

test('a refused blink is still said after the ports are read again', async (context) => {
  const world = await openNetworking(context, { reads: { 'network.blink': new Error('refused') } });
  const card = world.section('ports-h');
  card.querySelectorAll('button').find((one) => one.getAttribute('data-blink')).click();
  await settle();
  const said = () => card.querySelectorAll('p').filter((one) => one.textContent === '').length;
  assert.equal(said(), 1);
  await world.tick(10_000);
  assert.equal(said(), 1);
});
