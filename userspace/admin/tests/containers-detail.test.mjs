// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// A container's page (pages/containers/detail.js and detail-*.js): the header's
// buttons and what each runs, the cards, the one follow, the values that are
// read only on request, and a container that goes away.

import assert from 'node:assert/strict';
import test from 'node:test';

import { setUnlockSeconds } from '../unlock.js';
import {
  env, inspected, machine, mine, stat, idOf,
} from './containers-fixtures.mjs';
import {
  boxOf, buttonOf, linkOf, openContainers, refusal, settle,
} from './containers-view.mjs';

const web = () => inspected(machine()[0]);
const reads = (container, more = {}, owner = 'machine') => ({ [`/api/1/containers/${owner}/container/${container.name}`]: container, ...more });
const open = (context, options = {}) => openContainers(context, {
  rest: 'machine/blog-web-1', ...options, world: { ...options.world, reads: reads(web(), options.world?.reads) },
});
const card = (root, title) => root.querySelectorAll('section').find((one) => one.querySelector('h2')?.textContent.startsWith(title));
const buttons = (root) => root.querySelector('.ct-controls').querySelectorAll('button').map((button) => button.textContent.trim()).filter(Boolean);

test('the page reads the container and follows it, with its numbers and its log', async (context) => {
  const world = await open(context);
  assert.equal(world.view.headed.title, 'blog-web-1');
  assert.ok(world.calls.includes('/api/1/containers/machine/container/blog-web-1'));
  assert.deepEqual(world.follows.map((follow) => follow.path), ['/api/1/containers/follow?owner=machine&name=blog-web-1&stats=true&logs=true&lines=200']);
  for (const title of ['Overview', 'Usage', 'Ports', 'Networks', 'Storage', 'Environment', 'Health', 'Processes', 'Logs']) assert.ok(card(world.view.main, title), title);
  assert.match(card(world.view.main, 'Storage').textContent, /\/shared\/www\/blog/);
  assert.equal(card(world.view.main, 'Ports').querySelector('dl').textContent, '8080 → 80 TCPAll addresses · Open');
  await world.follow().send('line', { at: '2026-11-14T10:11:00Z', stream: 'err', text: 'listen failed' });
  await world.follow().send('stats', { at: '2026-11-14T10:12:00Z', rows: [stat(idOf(4))] });
  assert.match(card(world.view.main, 'Logs').textContent, /listen failed/);
  assert.match(card(world.view.main, 'Logs').querySelector('time').textContent, /^\d\d:\d\d:00$/, 'a line\'s time has its seconds');
  assert.match(card(world.view.main, 'Usage').textContent, /24 MiB/);
});

test('a running container can be stopped, restarted and paused, under the owner\'s own actions', async (context) => {
  const world = await open(context);
  assert.deepEqual(buttons(world.view.main), ['Stop', 'Restart', 'Pause', 'Checkpoint…', 'Restore…', 'More ▾']);
  assert.equal(world.view.main.querySelector('.ct-controls').querySelectorAll('a').find((link) => link.textContent === 'Open a shell').getAttribute('href'), '/terminal?container=machine:blog-web-1');
  await world.press(buttonOf(world.view.main, 'Stop'));
  await world.press(buttonOf(world.view.main, 'Restart'));
  await world.press(buttonOf(world.view.main, 'Pause'));
  assert.deepEqual(world.ran.map(([action, args]) => [action, args]), [
    ['containers-machine.stop', { name: 'blog-web-1' }], ['containers-machine.restart', { name: 'blog-web-1' }], ['containers-machine.pause', { name: 'blog-web-1' }],
  ]);
});

test('a stopped container can be started, and restored from its last checkpoint', async (context) => {
  const db = inspected(mine()[2], { checkpointed: true });
  const world = await openContainers(context, { rest: 'yours/db', world: { reads: reads(db, {}, 'mine') } });
  assert.ok(buttonOf(world.view.main, 'Start'));
  assert.ok(buttonOf(world.view.main, 'Restore…'));
  assert.equal(buttonOf(world.view.main, 'Stop'), undefined);
  assert.equal(buttonOf(world.view.main, 'Checkpoint…'), undefined);
  await world.press(buttonOf(world.view.main, 'Start'));
  assert.deepEqual(world.argsOf('containers.start'), [{ name: 'db' }]);
});

test('a container that cannot be checkpointed has no button for it, and says why', async (context) => {
  const devbox = inspected(mine()[0]);
  const world = await openContainers(context, { rest: 'yours/ubuntu', world: { reads: reads(devbox, {}, 'mine') } });
  assert.equal(buttonOf(world.view.main, 'Checkpoint…'), undefined);
  assert.match(card(world.view.main, 'Overview').textContent, /It cannot be checkpointed: it is on the machine's network\./);
  // Without a health check there is no card for one.
  assert.equal(card(world.view.main, 'Health').hidden, true);
});

test('the values of the variables are read on request, never shown for a secret, and hidden on lock', async (context) => {
  const world = await open(context, { world: { runs: { 'containers-machine.env': { ok: true, result: env() } } } });
  const environment = card(world.view.main, 'Environment');
  assert.doesNotMatch(environment.textContent, /Europe\/Prague/);
  assert.equal(world.ran.length, 0);
  await world.press(buttonOf(environment, 'Show values'));
  assert.deepEqual(world.argsOf('containers-machine.env'), [{ name: 'blog-web-1' }]);
  assert.match(environment.textContent, /Europe\/Prague/);
  setUnlockSeconds(null);
  await world.emit('unlock');
  assert.doesNotMatch(world.view.main.textContent, /Europe\/Prague/);
});

test('the processes are read when asked for', async (context) => {
  const path = '/api/1/containers/machine/container/blog-web-1/processes';
  const world = await open(context, {
    world: { reads: { [path]: [{ pid: 1, user: 'root', elapsed: '1h', command: 'nginx: master' }] } },
  });
  assert.equal(world.calls.includes(path), false);
  await world.press(buttonOf(world.view.main, 'Show processes'));
  assert.ok(world.calls.includes(path));
  assert.match(card(world.view.main, 'Processes').textContent, /nginx: master/);
});

const liveWords = (root) => card(root, 'Usage').querySelector('h2').querySelector('.more');

test('the usage card calls its numbers live only while the container runs', async (context) => {
  let answer = web();
  const world = await open(context, { world: { reads: { '/api/1/containers/machine/container/blog-web-1': () => answer } } });
  await world.follow().send('stats', { at: '2026-11-14T10:12:00Z', rows: [stat(idOf(4))] });
  assert.equal(liveWords(world.view.main).hidden, false);
  answer = inspected(machine()[0], { state: 'exited', exit_code: 1 });
  await world.follow().end('container-stopped');
  assert.equal(liveWords(world.view.main).hidden, true);
});

test('a container that stops says so and is read again, and one that is removed goes to the list', async (context) => {
  let answer = web();
  const world = await open(context, { world: { reads: { '/api/1/containers/machine/container/blog-web-1': () => answer } } });
  answer = inspected(machine()[0], { state: 'exited', exit_code: 1 });
  await world.follow().end('container-stopped');
  assert.match(world.view.main.textContent, /blog-web-1 stopped\./);
  assert.match(card(world.view.main, 'Overview').textContent, /Exited \(status 1\)/);
  answer = refusal('CTR-103', 'No such container');
  await world.emit('change');
  assert.equal(world.view.main.querySelector('.ct').hidden, true);
  assert.equal(world.problems[0][0].id, 'CTR-103');
});

test('removing a running container asks first, stops it, and can take its volumes, and returns to the list', async (context) => {
  let gone = false;
  const world = await open(context, {
    world: {
      reads: { '/api/1/containers/machine/container/blog-web-1': () => (gone ? refusal('CTR-103', 'No such container') : web()) },
      runs: { 'containers-machine.remove': () => { gone = true; return { ok: true, result: { done: true } }; } },
    },
  });
  await world.press(buttonOf(world.view.main, 'More ▾'));
  await world.press(buttonOf(world.document.body, 'Remove…'));
  assert.equal(world.ran.length, 0);
  const dialog = world.dialog();
  assert.match(dialog.textContent, /Stop and remove/);
  boxOf(dialog, 'Also remove its unnamed volumes').checked = true;
  await world.submit(dialog);
  assert.deepEqual(world.argsOf('containers-machine.remove'), [{ name: 'blog-web-1', force: true, volumes: true }]);
  await settle();
  assert.deepEqual(world.went, ['/containers']);
  assert.match(world.notices[0][0], /blog-web-1 was removed\./);
});

test('the networks say where the container is on them, and the health card what it runs', async (context) => {
  const at = '/api/1/containers/machine/container/blog-web-1';
  let answer = web();
  const world = await open(context, { world: { reads: { [at]: () => answer } } });
  const networks = card(world.view.main, 'Networks');
  assert.equal(networks.querySelector('dl').textContent, 'default10.89.1.4 · names web, blog-web-1 · Disconnect');
  assert.match(card(world.view.main, 'Health').textContent, /Runs curl -fs http:\/\/localhost\/ every 60 s\./);
  answer = inspected(machine()[0], { network_mode: 'host', networks: [] });
  await world.emit('change');
  assert.equal(buttonOf(networks, 'Connect…').hidden, true, 'one on the machine\'s network joins no other');
});

test('another network is connected from the list of networks', async (context) => {
  const world = await open(context, { world: { reads: { '/api/1/containers/machine/networks': [{ name: 'default' }, { name: 'web' }] } } });
  await world.press(buttonOf(card(world.view.main, 'Networks'), 'Connect…'));
  world.dialog().querySelector('select').value = 'web';
  await world.submit();
  assert.deepEqual(world.ran.map(([action, args]) => [action, args]), [['containers-machine.connect', { name: 'blog-web-1', network: 'web' }]]);
});

test('a locked administrator is asked to unlock, and a plain account may not look at the machine\'s', async (context) => {
  const locked = await open(context, { unlocked: false });
  assert.ok(buttonOf(locked.view.main, 'Unlock'));
  assert.equal(locked.calls.length, 0);
});

test('a container that is not there says so', async (context) => {
  const world = await openContainers(context, { rest: 'yours/nothing', world: { reads: { '/api/1/containers/mine/container/nothing': refusal('CTR-103', 'No such container') } } });
  assert.equal(world.view.main.querySelector('.ct').hidden, true);
  assert.equal(world.problems[0][0].id, 'CTR-103');
  assert.ok(linkOf(world.view.slot, 'Open the list'));
  assert.equal(world.follows.length, 0);
});

const LOG = '.ct-log';
const lines = (world) => world.view.main.querySelector(LOG).querySelectorAll('.ct-line').filter((row) => !row.hidden).map((row) => row.querySelectorAll('span').at(-1).textContent);
const followSwitch = (world) => world.view.main.querySelector('.ct-follow');
const line = (second, text) => ({ at: `2026-11-14T10:11:${String(second).padStart(2, '0')}Z`, stream: 'out', text });

test('a follow that begins again adds what is new, whether Follow is on or off, and empties nothing', async (context) => {
  const world = await open(context);
  const feed = world.follow();
  await feed.send('command', { shown: 'containers follow' });
  await feed.send('line', line(1, 'one'));
  await feed.send('line', line(2, 'two'));
  await world.press(followSwitch(world));
  await feed.end('time');
  const next = world.follow();
  await next.send('command', { shown: 'containers follow' });
  for (const one of [line(1, 'one'), line(2, 'two'), line(2, 'two again'), line(3, 'three')]) await next.send('line', one);
  assert.deepEqual(lines(world), ['one', 'two'], 'what is drawn does not move while Follow is off');
  await world.press(followSwitch(world));
  assert.deepEqual(lines(world), ['one', 'two', 'two again', 'three']);
});

test('lines that were left out are a line of the log, and a gap between two follows is said', async (context) => {
  const world = await open(context);
  await world.follow().send('command', {});
  await world.follow().send('line', line(1, 'one'));
  await world.follow().send('skipped', { count: 40 });
  assert.deepEqual(lines(world), ['one', '40 lines were left out because more than 100 came in a second.']);
  await world.follow().end('time');
  await world.follow().send('command', {});
  await world.follow().send('line', line(9, 'much later'));
  assert.deepEqual(lines(world).slice(2), ['Some lines may be missing here.', 'much later']);
});

test('no more than 5,000 lines are held, and a person who scrolled up keeps their place', async (context) => {
  const world = await open(context);
  const feed = world.follow();
  const batch = (from, count) => Array.from({ length: count }, (_, at) => `event: line\ndata: ${JSON.stringify(line(0, `line ${from + at}`))}\n\n`).join('');
  await feed.raw(batch(0, 5000));
  const box = world.view.main.querySelector(LOG);
  // A box that shows 200 of its rows, each 10 high.
  Object.defineProperty(box, 'scrollHeight', { get: () => box.querySelectorAll('.ct-line').length * 10, configurable: true });
  box.clientHeight = 200;
  box.scrollTop = 1000;
  await feed.raw(batch(5000, 3));
  assert.equal(box.querySelectorAll('.ct-line').length, 5000);
  assert.equal(box.scrollTop, 970);
  await world.press(followSwitch(world));
  await feed.raw(batch(5003, 6000));
  assert.equal(box.querySelectorAll('.ct-line').length, 5000);
  assert.equal(lines(world)[0], 'line 3');
});

test('a search hides the rows without a match, a moment after the last key', async (context) => {
  context.mock.timers.enable({ apis: ['setTimeout'] });
  const world = await open(context);
  await world.follow().send('line', line(1, 'GET /a'));
  await world.follow().send('line', line(2, 'listen failed'));
  const before = world.view.main.querySelector(LOG).querySelectorAll('.ct-line');
  const search = world.view.main.querySelector('#ct-find');
  search.value = 'listen';
  search.fire('input');
  assert.equal(lines(world).length, 2);
  context.mock.timers.tick(600);
  assert.deepEqual(lines(world), ['listen failed']);
  assert.deepEqual(world.view.main.querySelector(LOG).querySelectorAll('.ct-line'), before);
  assert.match(card(world.view.main, 'Logs').textContent, /1 line has these words/);
});

test('after Stop, Pause or Start the focus stays on the buttons', async (context) => {
  let answer = web();
  const world = await open(context, { world: { reads: { '/api/1/containers/machine/container/blog-web-1': () => answer } } });
  buttonOf(world.view.main, 'Stop').focus();
  answer = inspected(machine()[0], { state: 'exited', exit_code: 143 });
  await world.press(buttonOf(world.view.main, 'Stop'));
  await world.emit('change');
  assert.equal(world.document.activeElement, buttonOf(world.view.main, 'Start'));
});

test('an account that is no administrator is told whose the container is', async (context) => {
  const world = await open(context, { session: { admin: false } });
  assert.equal(world.calls.length, 0);
  assert.match(world.view.slot.textContent, /Only an administrator sees the machine's containers/);
  assert.doesNotMatch(world.view.slot.textContent, /could not be shown|can look but not change/);
});

test('a read that fails after a button was pressed is said again', async (context) => {
  let down = false;
  const world = await open(context, { world: { reads: { '/api/1/containers/machine/container/blog-web-1': () => (down ? refusal('ADM-123', 'The command failed') : web()) } } });
  down = true;
  await world.emit('online');
  await world.press(buttonOf(world.view.main, 'Restart'));
  await world.emit('online');
  assert.match(world.view.slot.textContent, /The command failed/);
});

test('a container that restarts in a loop is read for that at most once a minute', async (context) => {
  context.mock.timers.enable({ apis: ['setTimeout'] });
  let started = 0;
  const path = '/api/1/containers/machine/container/blog-web-1';
  const world = await open(context, { world: { reads: { [path]: () => inspected(machine()[0], { started: `2026-11-14T10:0${started}:00Z` }) } } });
  const reads = () => world.calls.filter((one) => one === path).length;
  const stops = async () => {
    started += 1;
    await world.follow().end('container-stopped');
    context.mock.timers.tick(5000);
    await settle();
  };
  await stops();
  assert.equal(reads(), 2);
  await stops();
  assert.equal(reads(), 2);
  context.mock.timers.tick(60_000);
  await settle();
  assert.equal(reads(), 3);
});
