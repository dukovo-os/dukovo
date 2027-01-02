// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The list of containers (pages/containers/list.js and rows.js): the groups,
// what a locked or a plain account sees, the numbers of the follow, the
// project's buttons, the filter, the reads and a Podman that is not there.

import assert from 'node:assert/strict';
import test from 'node:test';

import { usePage } from './fake-dom.mjs';

import { setUnlockSeconds } from '../unlock.js';
import {
  idOf, listed, machine, stat,
} from './containers-fixtures.mjs';
import {
  buttonOf, linkOf, openContainers, refusal, settle,
} from './containers-view.mjs';

const groups = (root) => root.querySelectorAll('tr.ct-group').map((row) => row.textContent);
const names = (root) => root.querySelectorAll('tr[data-key] th a').map((link) => link.textContent).filter((text) => text !== 'Open in Terminal');
const lineOf = (root, key) => root.querySelector(`tr[data-key="${key}"]`);

test('an unlocked administrator sees their own, the machine\'s and the services, each with its count', async (context) => {
  const { view } = await openContainers(context);
  assert.deepEqual(groups(view.main), ['Yours · 3 containers', 'The machine\'s · 4 containers', 'Services · 1 container service']);
  assert.deepEqual(names(view.main), ['db', 'scratch', 'ubuntu', 'blog-app-1', 'blog-web-1', 'cache', 'importer', 'photos']);
  assert.equal(view.headed.title, 'Containers');
  assert.equal(view.headed.commands, true);
  assert.equal(linkOf(view.main, 'blog-web-1').getAttribute('href'), '/containers/machine/blog-web-1');
  assert.equal(linkOf(view.main, 'photos').getAttribute('href'), '/services/photos');
  assert.match(lineOf(view.main, 'mine:db').textContent, /Stopped/);
  assert.match(lineOf(view.main, 'machine:importer').textContent, /Exited \(status 1\)/);
  assert.match(lineOf(view.main, 'machine:blog-app-1').textContent, /Unhealthy/);
  const code = lineOf(view.main, 'machine:blog-web-1').querySelector('code');
  assert.deepEqual([code.textContent, code.getAttribute('title')], ['nginx:1.29.3', 'docker.io/library/nginx:1.29.3']);
  for (const cell of view.main.querySelectorAll('tbody tr[data-key] td')) assert.ok(cell.getAttribute('data-label'));
});

test('a published port opens only when the firewall lets it in, and a devbox opens in the Terminal', async (context) => {
  const { view } = await openContainers(context);
  const link = lineOf(view.main, 'machine:blog-web-1').querySelector('.ct-portline a');
  assert.equal(link.getAttribute('href'), 'http://duke-nas:8080/');
  assert.match(lineOf(view.main, 'machine:cache').textContent, /127\.0\.0\.1:6380→6379 Allowed only on this machine/);
  assert.match(lineOf(view.main, 'mine:ubuntu').textContent, /Devbox/);
  assert.equal(linkOf(lineOf(view.main, 'mine:ubuntu'), 'Open in Terminal').getAttribute('href'), '/terminal?devbox=ubuntu');
  assert.match(lineOf(view.main, 'mine:ubuntu').textContent, /The machine's network/);
});

test('a firewall that cannot be read claims nothing of a port', async (context) => {
  const { view } = await openContainers(context, { world: { reads: { '/api/1/firewall': refusal('ADM-123', 'no') } } });
  assert.doesNotMatch(view.main.textContent, /Allowed only|Open port/);
  assert.match(view.main.textContent, /8080→80/);
});

test('a locked administrator sees one line for the machine\'s, which is not read until they unlock', async (context) => {
  const world = await openContainers(context, { unlocked: false });
  assert.deepEqual(groups(world.view.main), ['Yours · 3 containers', 'The machine\'s · hidden', 'Services · 1 container service']);
  assert.match(world.view.main.textContent, /Unlock to see the machine's containers\./);
  assert.ok(buttonOf(world.view.main, 'Unlock'));
  assert.equal(world.calls.includes('/api/1/containers/machine'), false);
  assert.equal(world.follows.some((follow) => follow.path.includes('owner=machine')), false);
  setUnlockSeconds(900);
  await world.emit('unlock');
  assert.ok(world.calls.includes('/api/1/containers/machine'));
  assert.deepEqual(groups(world.view.main)[1], 'The machine\'s · 4 containers');
  setUnlockSeconds(null);
  await world.emit('unlock');
  assert.deepEqual(groups(world.view.main)[1], 'The machine\'s · hidden');
  assert.equal(world.follow('machine'), undefined);
});

test('a person who is no administrator sees no group of the machine\'s and is not offered it', async (context) => {
  // An administrator's address, opened by someone who is none, shows what they can see.
  const world = await openContainers(context, { query: 'owner=machine', session: { admin: false }, unlocked: false });
  assert.deepEqual(world.view.main.querySelector('#ct-owner').querySelectorAll('option').map((one) => one.textContent), ['Any owner', 'Yours', 'Services']);
  assert.deepEqual(groups(world.view.main), ['Yours · 3 containers', 'Services · 1 container service']);
  assert.equal(world.calls.includes('/api/1/containers/machine'), false);
});

test('one follow for each owner writes what the containers use into their rows', async (context) => {
  const world = await openContainers(context);
  assert.deepEqual(world.follows.map((follow) => follow.path).sort(), [
    '/api/1/containers/follow?owner=machine&stats=true', '/api/1/containers/follow?owner=mine&stats=true',
  ]);
  const link = linkOf(world.view.main, 'blog-web-1');
  await world.follow('machine').send('stats', {
    at: '2026-11-14T10:12:00Z',
    rows: [stat(idOf(4)), stat(idOf(5), { memory_limit: 16_000_000_000, memory_bytes: 222_298_112 }), stat(idOf(6))],
  });
  const cells = (key) => lineOf(world.view.main, key).querySelectorAll('td.num').map((cell) => cell.textContent);
  assert.deepEqual(cells('machine:blog-web-1'), ['1.8 %', '24 MiB of 256 MiB']);
  assert.deepEqual(cells('machine:blog-app-1'), ['1.8 %', '212 MiB']);
  assert.deepEqual(cells('machine:importer'), ['', '']);
  assert.deepEqual(cells('services:photos'), ['', '640 MiB']);
  assert.equal(linkOf(world.view.main, 'blog-web-1'), link, 'the row is not drawn again');
});

test('a container that the follow does not know has the list read again, once', async (context) => {
  const world = await openContainers(context);
  const reads = () => world.calls.filter((path) => path === '/api/1/containers/machine').length;
  const rows = [stat(idOf(4)), stat(idOf(5)), stat(idOf(6)), stat('ff'.repeat(32))];
  await world.follow('machine').send('stats', { at: 't', rows });
  assert.equal(reads(), 2);
  await world.follow('machine').send('stats', { at: 't', rows });
  assert.equal(reads(), 2);
});

test('nothing is read on a timer, and a task or a change reads again', async (context) => {
  const world = await openContainers(context);
  assert.equal(world.timers.length, 0);
  const reads = () => world.calls.filter((path) => path === '/api/1/containers/mine').length;
  await world.emit('task', { id: 1, action: 'containers.stop', state: 'done' });
  assert.equal(reads(), 2);
});

test('a task that runs, or has nothing to do with containers, reads nothing', async (context) => {
  context.mock.timers.enable({ apis: ['setTimeout'] });
  const world = await openContainers(context, { world: { reads: { '/api/1/tasks/3': { id: 3, args: { id: 'org.example.editor' } } } } });
  const reads = () => world.calls.filter((path) => path === '/api/1/containers/machine').length;
  const after = async (event) => {
    await world.emit('task', event);
    context.mock.timers.tick(60_000);
    await settle();
  };
  await after({ id: 1, action: 'containers.pull', state: 'running' });
  await after({ id: 2, action: 'updates.check', state: 'done' });
  await after({ id: 3, action: 'apps.install', state: 'done' });
  assert.equal(reads(), 1);
  world.reads['/api/1/tasks/3'] = { id: 3, args: { id: 'io.podman.podman' } };
  await after({ id: 3, action: 'apps.install', state: 'done' });
  assert.equal(reads(), 2);
});

test('a hidden tab reads nothing until it is seen, and then once', async (context) => {
  const world = await openContainers(context);
  const reads = () => world.calls.filter((path) => path === '/api/1/containers/machine').length;
  world.document.visibilityState = 'hidden';
  await world.emit('change');
  await world.emit('change');
  assert.equal(reads(), 1);
  await world.shown();
  assert.equal(reads(), 2);
});

test('a container that comes and goes is a reason to read at most once a minute', async (context) => {
  context.mock.timers.enable({ apis: ['setTimeout'] });
  const world = await openContainers(context);
  let now = Date.now();
  context.mock.method(Date, 'now', () => now);
  const reads = () => world.calls.filter((path) => path === '/api/1/containers/machine').length;
  const up = machine().filter((one) => one.state === 'running' || one.state === 'paused').map((one) => stat(one.id));
  const loop = [...up, stat('f'.repeat(64))];
  const send = async (rows, later) => {
    now += later;
    await world.follow('machine').send('stats', { at: 't', rows });
    context.mock.timers.tick(10_000);
    await settle();
  };
  await send(loop, 0);
  assert.equal(reads(), 2);
  await send(up, 5000);
  await send(loop, 5000);
  assert.equal(reads(), 2);
  await send(loop, 60_000);
  assert.equal(reads(), 3);
});

test('a locked list of the machine\'s says to unlock and nothing about the filter', async (context) => {
  const world = await openContainers(context, { query: 'owner=machine', unlocked: false });
  assert.match(world.view.main.textContent, /Unlock to see the machine's containers\./);
  assert.doesNotMatch(world.view.main.textContent, /No container matches the filter/);
});

test('a follow that ends for another window says so and can be begun again', async (context) => {
  const world = await openContainers(context);
  await world.follow('mine').end('replaced');
  assert.match(world.view.main.textContent, /Yours: CPU and memory are no longer read\. Following stopped: you began following in another window\./);
  await world.press(buttonOf(world.view.main, 'Read them again'));
  assert.ok(world.follow('mine'));
  assert.doesNotMatch(world.view.main.textContent, /no longer read/);
});

test('leaving the page closes the follows', async (context) => {
  const world = await openContainers(context);
  world.leave();
  await settle();
  assert.equal(world.follows.every((follow) => follow.closed), true);
});

test('each project has Start all, Stop all and Restart all, with its command', async (context) => {
  const world = await openContainers(context);
  await world.press(buttonOf(world.view.main, 'Stop all in blog'));
  assert.deepEqual(world.argsOf('containers-machine.project-stop'), [{ project: 'blog' }]);
  assert.ok(buttonOf(world.view.main, 'Start all in blog'));
  assert.ok(buttonOf(world.view.main, 'Restart all in blog'));
  const inline = world.view.main.querySelectorAll('[data-inline]').map((node) => node.getAttribute('data-inline'));
  assert.deepEqual(inline, ['containers-machine.project-start', 'containers-machine.project-stop', 'containers-machine.project-restart']);
});

test('the filter is kept in the address and a filter that leaves nothing can be undone', async (context) => {
  const world = await openContainers(context, { query: 'owner=machine' });
  assert.deepEqual(groups(world.view.main), ['The machine\'s · 4 containers']);
  const input = world.view.main.querySelector('input');
  // The fake document's select has no value until it is given one.
  const [owner, state] = world.view.main.querySelectorAll('select');
  owner.value = 'machine';
  state.value = 'any';
  input.value = 'zzz';
  input.fire('input');
  assert.equal(world.addresses.at(-1), '/containers?q=zzz&owner=machine');
  assert.match(world.view.main.textContent, /No container matches the filter\./);
  await world.press(buttonOf(world.view.main, 'Show every container'));
  assert.equal(world.addresses.at(-1), '/containers');
  assert.equal(names(world.view.main).length, 8);
});

test('with no container anywhere the page offers to run one', async (context) => {
  const { view } = await openContainers(context, {
    world: { reads: { '/api/1/containers/mine': [], '/api/1/containers/machine': [], '/api/1/services': { services: [] } } },
  });
  assert.match(view.main.textContent, /No containers yet\./);
  assert.ok(buttonOf(view.main.querySelector('.svc-none'), 'Run a container'));
});

test('Podman that is not installed is said once, with the way to install it', async (context) => {
  const missing = refusal('CTR-101', 'Podman is not installed');
  const { view } = await openContainers(context, {
    world: { reads: { '/api/1/containers/mine': missing, '/api/1/containers/machine': missing, '/api/1/services': { services: [] } } },
  });
  assert.equal(view.main.querySelectorAll('.ct-podman').length, 1);
  assert.equal(linkOf(view.main, 'Install Podman').getAttribute('href'), '/apps/io.podman.podman');
  assert.doesNotMatch(view.main.textContent, /No containers yet/);
});

test('an account that may not run Podman is offered the question', async (context) => {
  const { view } = await openContainers(context, {
    session: { admin: false }, world: { reads: { '/api/1/containers/mine': refusal('CTR-102', 'Podman is not allowed') } },
  });
  assert.equal(view.headed.buttons[0].hidden, true, 'nothing is offered that can only fail');
  assert.match(view.main.textContent, /Podman needs your permission before it first runs with your access\./);
  assert.equal(view.main.querySelector('.ct-podman button').textContent, 'Allow Podman…');
});

test('another failure is said in its owner\'s group, and what was drawn of it stays', async (context) => {
  let broken = false;
  const world = await openContainers(context, {
    world: { reads: { '/api/1/containers/mine': () => (broken ? refusal('ADM-123', 'The command failed') : machine().slice(0, 1).map(() => listed('web'))) } },
  });
  broken = true;
  await world.emit('online');
  assert.equal(world.problems.length, 0);
  assert.match(world.view.main.textContent, /Yours · could not be read/);
  assert.match(world.view.main.textContent, /The command failed\./);
  assert.ok(linkOf(world.view.main, 'web'));
});

test('a machine\'s list that cannot be read leaves the person\'s own containers on the page', async (context) => {
  const world = await openContainers(context, { world: { reads: { '/api/1/containers/machine': refusal('CTR-114', 'The store is broken') } } });
  assert.equal(world.problems.length, 0);
  assert.match(world.view.main.textContent, /The machine's · could not be read/);
  assert.match(world.view.main.textContent, /The store is broken\./);
  assert.equal(groups(world.view.main)[0], 'Yours · 3 containers');
});

test('the note that the numbers stopped is the same node however often the page draws', async (context) => {
  const world = await openContainers(context);
  await world.follow('mine').end('replaced');
  const note = () => world.view.main.querySelectorAll('p').find((one) => one.textContent.includes('no longer read'));
  const first = note();
  await world.follow('machine').send('stats', { at: 't', rows: [] });
  assert.ok(note() === first);
});

test('the Unlock button of the machine\'s line keeps the focus when the list is read again', async (context) => {
  let rows = machine();
  const world = await openContainers(context, { unlocked: false, world: { reads: { '/api/1/containers/mine': () => rows } } });
  const before = buttonOf(world.view.main, 'Unlock');
  before.focus();
  rows = rows.slice(1);
  await world.emit('change');
  assert.ok(buttonOf(world.view.main, 'Unlock') !== before, 'the table was drawn again');
  assert.ok(world.document.activeElement === buttonOf(world.view.main, 'Unlock'));
});

test('the machine\'s Podman is an administrator\'s to allow', async (context) => {
  usePage(context);
  const { podmanWords } = await import('../pages/containers/gate.js');
  const error = refusal('CTR-102', 'Podman is not allowed');
  const admin = podmanWords(error, { session: { admin: true } }, 'machine');
  assert.match(admin.textContent, /first runs with the machine's access\./);
  assert.equal(admin.querySelector('button').textContent, 'Allow Podman…');
  assert.equal(podmanWords(error, { session: { admin: false } }, 'machine').querySelector('button'), null);
});
