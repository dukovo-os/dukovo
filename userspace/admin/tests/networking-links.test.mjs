// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What the Ports, Optics and Bonds panels say and decide, from the answers
// of the commands.

import assert from 'node:assert/strict';
import test from 'node:test';

import {
  bondState, bondsPill, carriesWords, errorWords, failoverWords, linkOf, newBondName, notOfferedWords, freePorts, partnerOf,
  portNames, problemWords, rateWords, shareOfPorts, stackedAreas, vlanNumbers, waitingWords,
  bondsOf,
} from '../pages/networking/links-model.js';
import {
  adviceOf, chartOf, detailOf, fallOf, gaugeOf, lightOf, opticsPill, past, receiveState,
} from '../pages/networking/optics-model.js';
import { setArgs } from '../pages/networking/bond-form.js';
import { triedWords } from '../pages/networking/tried.js';
import { triedBy } from '../lib/trial-model.js';
import {
  bonds, history, module, optics, ports, usage,
} from './networking-fixtures.mjs';

const port = (name) => ports().ports.find((one) => one.name === name);
const time = { when: (at) => `day ${at}` };

test('a link slower than the card can go says to check the cable, with the module it holds', () => {
  const link = linkOf(port('net4'), optics().modules[0]);
  assert.equal(link.kind, 'warn');
  assert.equal(link.word, '1 Gb/s of 25: check the cable or the switch port');
  assert.deepEqual(link.notes, ['It holds a 1 Gb module (1000BASE-SX)']);
});

test('a link at its fastest is fine, and a port of a bond that does not carry waits', () => {
  assert.deepEqual(linkOf(port('net0')), { kind: 'ok', word: '1 Gb/s of 1', notes: ['In bond1'] });
  assert.deepEqual(linkOf(port('net1')).notes, ['In bond1, waiting']);
  assert.deepEqual(linkOf(port('net2')), { kind: 'off', word: 'No link: no cable', notes: [] });
  assert.equal(linkOf(port('net5')).word, 'No link: no module');
  assert.equal(rateWords(2500), '2.5 Gb/s');
  assert.equal(rateWords(100), '100 Mb/s');
});

test('errors of a day are counted by kind, and a port nobody counted says nothing', () => {
  assert.equal(errorWords(undefined), null);
  assert.deepEqual(errorWords({ receive: 0, send: 0, dropped: 0 }), { kind: 'off', word: 'None' });
  assert.equal(errorWords({ receive: 3, send: 1, dropped: 0 }).word, '3 receive errors, 1 send error');
});

test('a bond on two switches is said to be, with what each port heard', () => {
  const [bond0, bond1] = bonds().bonds;
  assert.deepEqual(bondState(bond0), { kind: 'ok', word: 'Both ports carry traffic' });
  assert.deepEqual(bondState(bond1), { kind: 'warn', word: 'Partner mismatch' });
  assert.equal(bondsPill(bonds().bonds), '1 partner mismatch');
  assert.equal(carriesWords(bond1, bond1.ports[0]), 'Yes, all of it');
  assert.equal(carriesWords(bond1, bond1.ports[1]), 'No, it waits');
  assert.equal(partnerOf(bond0, bond0.ports[1], port('net7').neighbor).key, ', key 20: the same stack');
  assert.equal(partnerOf(bond1, bond1.ports[1], null).key, ', key 10: a different switch');
  const words = problemWords(bond1, (name) => port(name).neighbor);
  assert.equal(words.lead, 'Its ports answer to two switches that are not stacked.');
  assert.match(words.rest, /port 1 is answered by mgmt-b4 and .* port 2 by mgmt-b5, so only .* port 1 carries traffic and bond1 has no spare\./);
});

test('ports of one slot are named together, VLANs by number, failovers with their times', () => {
  assert.equal(portNames([port('net6'), port('net7')]), 'Slot 3, ports 1 and 2');
  assert.equal(portNames([port('net0'), port('net4')]), 'Integrated NIC 1, port 1 and Slot 2, port 1');
  assert.deepEqual(vlanNumbers(bonds().bonds[0]), [20]);
  assert.equal(failoverWords([], 0, time), 'None in 30 days');
  assert.equal(failoverWords([5, 9], 7, time), '2 in 30 days, day 5 and day 9');
  assert.equal(failoverWords(null, 2, time), '2 since this start');
});

test('the traffic of a bond is shared by port and stacked', () => {
  const share = shareOfPorts(usage(), [port('net6'), port('net7')]);
  assert.deepEqual(share.shares, [40, 60]);
  const areas = stackedAreas(share, 300, 72);
  assert.equal(areas.length, 2);
  // The upper port's area reaches the top of the box, since it is the whole.
  assert.match(areas[1], /^0,0 /);
});

test('a form offers the free ports and says why the others are not', () => {
  const all = ports().ports;
  const offered = freePorts(all);
  assert.deepEqual(offered.map((one) => one.name), ['net2', 'net4', 'net5']);
  assert.equal(notOfferedWords(all, offered), 'Not offered: Integrated NIC 1, ports 1 and 2 are in bond1, and Slot 3, ports 1 and 2 are in bond0. Ports of different speeds can be bonded, but the bond runs each at its own speed.');
  assert.deepEqual(waitingWords([port('net5')])[0], { lead: 'Slot 2, port 2 has no link yet:', rest: 'it joins the bond once a module and a cable are in.' });
  assert.equal(newBondName(bonds().bonds, all), 'bond2');
});

test('a change of a bond sends only what differs', () => {
  const bond = bonds().bonds[0];
  const same = { name: 'bond0', ports: ['net6', 'net7'], mode: '802.3ad', hash: 'layer3+4', rate: 'fast', primary: null };
  assert.deepEqual(setArgs(bond, same), { name: 'bond0' });
  assert.deepEqual(setArgs(bond, { ...same, mode: 'active-backup', hash: null, rate: null, primary: 'net6', ports: ['net6'] }),
    { name: 'bond0', ports: 'net6', mode: 'active-backup', primary: 'net6' });
});

test('a light that fell 2 dB in a week of history is falling, and one past a limit is past it', () => {
  const [, steady, falling] = optics().modules;
  const kept = lightOf(history(), 'net7');
  assert.equal(Math.round(fallOf(falling, kept) * 10) / 10, 2.1);
  assert.equal(fallOf(falling, kept.slice(-6)), null);
  assert.equal(fallOf(steady, lightOf(history(), 'net6')), null);
  assert.deepEqual(receiveState(falling, kept), { kind: 'warn', word: 'Falling' });
  assert.deepEqual(receiveState(module('x', 'x', -10), []), { kind: 'warn', word: 'Past the warning limit' });
  assert.deepEqual(receiveState(module('x', 'x', -13), []), { kind: 'bad', word: 'Past the alarm limit' });
  assert.equal(past({ now: 80, limits: { low_alarm: -13, low_warning: -8, high_warning: 70, high_alarm: 75 } }), 'alarm');
  assert.equal(past({ now: 80, limits: null }), null);
  assert.equal(opticsPill(optics().modules, history()), '1 falling');
  assert.equal(detailOf(optics().modules, history(), null).port, 'net7');
  assert.equal(detailOf(optics().modules, history(), 'net6').port, 'net6');
});

test('the advice says how far the light fell and how far the warning is', () => {
  const advice = adviceOf(optics().modules[2], lightOf(history(), 'net7'), 'switch core-b4, port Te2/0/12');
  assert.equal(advice.lead, 'Its receive light fell 2.1 dB in 30 days, and is 1.2 dB above the warning limit.');
  assert.match(advice.rest, /change the patch cable to switch core-b4, port Te2\/0\/12\.$/);
  assert.equal(adviceOf(optics().modules[1], lightOf(history(), 'net6'), null), null);
});

test('a gauge draws the zones of the module\'s limits on a scale that holds them', () => {
  const lane = optics().modules[2].lanes[0];
  const gauge = gaugeOf('receive', lane.receive);
  assert.deepEqual(gauge.zones.map((zone) => [zone.kind, zone.from, zone.to]), [
    ['alarm', 0, 22.8], ['warning', 22.8, 33.9], ['ok', 33.9, 83.3], ['warning', 83.3, 91.7], ['alarm', 91.7, 100]]);
  assert.equal(gauge.mark, 40.6);
  assert.deepEqual(gaugeOf('temperature', { now: 39, limits: null }).zones, [{ kind: 'ok', from: 0, to: 100 }]);
  assert.equal(chartOf([{ at: 1, receive: -3 }], null, 300, 72), null);
});

test('a tried change is told from the words of its command', () => {
  assert.deepEqual(triedWords(['network', 'bond', 'add', 'bond2', 'net4']), { name: 'bond2', what: 'A new bond, bond2.' });
  assert.deepEqual(triedWords(['network', 'vlan', 'add', 'bond0', '30']), { name: 'bond0.30', what: 'VLAN 30 on bond0.' });
  assert.equal(triedWords(['network', 'mtu', 'bond0', '9000']).what, 'bond0\'s MTU, to 9000.');
  assert.deepEqual(triedWords(null), { name: null, what: null });
  const row = (action, argv) => ({ action, status: 0, argv, who: 'alice', how: 'console', files: [] });
  const argv = ['network', 'bond', 'remove', 'bond0', '--try', '120'];
  assert.deepEqual(triedBy([row('network.bond-remove', argv)], 'network'), { who: 'alice', how: 'console', seconds: 120, card: argv });
  assert.equal(triedBy([row('network.lldp', ['network', 'lldp', 'net0', 'yes'])], 'network'), null);
});

test('a bond with no spare says which port has no link and which the switch has not agreed to', () => {
  const [bond] = bonds().bonds;
  const [first, second] = bond.ports;
  const said = (port) => problemWords({ ...bond, problem: 'no-spare', ports: [first, { ...second, carries: false, ...port }] }, () => null).rest;
  assert.equal(said({ up: false }), 'Slot 3, port 2 has no link. Check the cable and the switch port.');
  assert.equal(said({ lacp: 'silent' }), 'Slot 3, port 2 is not agreed with the switch. Set the switch port up for LACP, in one group with the others.');
});

test('a bond whose ports come in another order is not changed', () => {
  const [bond] = bondsOf(bonds());
  const names = bond.ports.map((one) => one.name);
  const values = {
    name: bond.name, ports: [...names].reverse(), mode: bond.mode, hash: bond.hash, rate: bond.rate, primary: null,
  };
  assert.deepEqual(setArgs(bond, values), { name: bond.name });
});
