// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// Networks (pages/containers/networks.js): the table, the spec that Make a
// network sends, what only the machine's may have, and Remove.

import assert from 'node:assert/strict';
import test from 'node:test';

import { MACHINE, openPage, typeIn } from './containers-more-fixtures.mjs';
import { buttonOf, fieldOf, refusal } from './databases-view.mjs';

const open = (context, more) => openPage(context, 'networks.js', { path: '/containers/networks', ...more });
const rows = (world) => world.view.main.querySelectorAll('tbody tr').map((row) => row.querySelectorAll('td').map((cell) => cell.textContent));
const make = async (world) => world.press(buttonOf(world.head, 'Make a network'));

test('each network has its kind, subnet, whether it is internal and how many containers are on it', async (context) => {
  const world = await open(context);
  assert.deepEqual(rows(world).map((row) => row.slice(0, 5)), [
    ['podman', 'Bridge', '10.88.0.0/16', 'No', '1'],
    ['blog_default', 'Bridge', '10.89.1.0/24', 'No', '2'],
    ['lan', 'macvlan on net0', 'From the LAN\'s DHCP', 'Yes', '0'],
  ]);
  assert.equal(rows(world)[0][5], '', 'Podman\'s own network is not removed');
});

test('a person\'s network is a name, a subnet and a gateway', async (context) => {
  const world = await open(context);
  await make(world);
  assert.equal(fieldOf(world.dialog(), 'Kind'), null);
  typeIn(fieldOf(world.dialog(), 'Name'), 'back');
  typeIn(fieldOf(world.dialog(), 'Subnet'), '10.89.5.0/24');
  typeIn(fieldOf(world.dialog(), 'Gateway'), '10.89.5.1');
  await world.submit();
  assert.deepEqual(world.ranOf('containers.network-create').map((args) => JSON.parse(args.spec)), [
    { name: 'back', subnet: '10.89.5.0/24', gateway: '10.89.5.1' },
  ]);
});

test('the machine\'s may be macvlan on its interface, and internal', async (context) => {
  const world = await open(context, { query: 'owner=machine' });
  await make(world);
  typeIn(fieldOf(world.dialog(), 'Name'), 'lan2');
  const kind = fieldOf(world.dialog(), 'Kind');
  assert.equal(fieldOf(world.dialog(), 'The machine\'s interface').closest('.field').hidden, true);
  kind.value = 'macvlan';
  kind.fire('change');
  assert.equal(fieldOf(world.dialog(), 'The machine\'s interface').closest('.field').hidden, false);
  typeIn(fieldOf(world.dialog(), 'The machine\'s interface'), 'eth0');
  world.dialog().querySelector('#ct-net-internal').checked = true;
  await world.submit();
  assert.deepEqual(world.ranOf('containers-machine.network-create').map((args) => JSON.parse(args.spec)), [
    { name: 'lan2', driver: 'macvlan', parent: 'eth0', internal: true },
  ]);
  assert.ok(world.calls.includes(`${MACHINE}/networks`));
});

test('the server\'s words about the spec go under the field they are about', async (context) => {
  const error = refusal('ADM-125', 'A value cannot work', 400, { field: 'spec', detail: 'the spec\'s subnet is not an address and a prefix length' });
  const world = await open(context, { world: { runs: { 'containers.network-create': error } } });
  await make(world);
  typeIn(fieldOf(world.dialog(), 'Name'), 'back');
  const subnet = fieldOf(world.dialog(), 'Subnet');
  typeIn(subnet, 'x');
  await world.submit();
  assert.match(subnet.closest('.field').textContent, /not an address and a prefix length/);
  assert.ok(world.dialog());
});

test('Remove asks and names the network', async (context) => {
  const world = await open(context);
  await world.press(world.view.main.querySelectorAll('button').find((one) => one.getAttribute('aria-label') === 'Remove blog_default'));
  assert.match(world.dialog().textContent, /Containers are on this network/);
  await world.submit();
  assert.deepEqual(world.ranOf('containers.network-remove'), [{ network: 'blog_default' }]);
});
