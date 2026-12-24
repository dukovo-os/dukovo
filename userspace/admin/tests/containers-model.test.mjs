// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What the Containers pages make of containers(1)'s JSON (pages/containers/
// model.js, list-model.js and detail-model.js): states, trouble, addresses,
// the words of an image, a port and memory, and whether a port opens.

import assert from 'node:assert/strict';
import test from 'node:test';

import {
  addSample, checkWords, commandWords, envRows, healthRows, limitsWords, networkRows, overviewRows, usageSeries,
} from '../pages/containers/detail-model.js';
import { containersEvent, followPath } from '../pages/containers/follow.js';
import {
  containerRows, filterRows, listAddress, projectsOf, queryOf, servicePort, serviceRows,
} from '../pages/containers/list-model.js';
import {
  actionId, addressOf, binaryWords, boundWords, countsOf, imageWords, inTrouble, isContainerName, openAddress, OWNERS, ownerOfSlug, portWords, shortId, statsFor, stateOf,
  terminalAddress,
} from '../pages/containers/model.js';
import { containerOf } from '../pages/containers/page.js';
import {
  env, firewall, idOf, inspected, listed, machine, mine, services, stat,
} from './containers-fixtures.mjs';
import { time } from './snapshots-fixtures.mjs';

test('the two owners give the addresses and action IDs of the contract', () => {
  assert.equal(actionId(OWNERS.mine, 'stop'), 'containers.stop');
  assert.equal(actionId(OWNERS.machine, 'restore-file'), 'containers-machine.restore-file');
  assert.equal(addressOf(OWNERS.mine, 'web'), '/containers/yours/web');
  assert.equal(addressOf(OWNERS.machine, 'db.json'), '/containers/machine/db%2Ejson');
  assert.equal(ownerOfSlug('yours'), OWNERS.mine);
  assert.equal(ownerOfSlug('images'), null);
});

test('an address names a container only with an owner and a name Podman takes', () => {
  assert.deepEqual(containerOf('yours/web'), { owner: OWNERS.mine, name: 'web' });
  assert.deepEqual(containerOf('machine/db%2Ejson'), { owner: OWNERS.machine, name: 'db.json' });
  for (const rest of ['yours', 'yours/', 'yours/a/b', 'theirs/web', 'yours/-x', 'yours/%2F', 'yours/%']) assert.equal(containerOf(rest), null, rest);
  assert.equal(isContainerName('a'.repeat(253)), true);
  assert.equal(isContainerName('a'.repeat(254)), false);
});

test('the words of a state are those of containers, in sentence case, with a kind', () => {
  const state = (more) => stateOf(listed('web', more));
  assert.deepEqual(state({}), { word: 'Running', kind: 'ok' });
  assert.deepEqual(state({ health: 'unhealthy' }), { word: 'Running', kind: 'warn' });
  for (const [name, word] of [['paused', 'Paused'], ['created', 'Created'], ['stopping', 'Stopping'], ['removing', 'Removing'], ['unknown', 'Unknown']]) {
    assert.equal(state({ state: name }).word, word);
  }
  assert.deepEqual(state({ state: 'exited', exit_code: 1 }), { word: 'Exited (status 1)', kind: 'bad' });
  assert.deepEqual(state({ state: 'exited', exit_code: 0 }), { word: 'Exited (status 0)', kind: 'off' });
  for (const code of [137, 143]) assert.deepEqual(state({ state: 'exited', exit_code: code, stopped_by_person: true }), { word: 'Stopped', kind: 'off' });
  assert.deepEqual(state({ state: 'exited', exit_code: 137 }), { word: 'Exited (status 137)', kind: 'bad' });
});

test('in trouble is unhealthy, or a failure that no person\'s stop explains', () => {
  const trouble = (more) => inTrouble(listed('web', more));
  assert.equal(trouble({ health: 'unhealthy' }), true);
  assert.equal(trouble({ state: 'exited', exit_code: 2 }), true);
  assert.equal(trouble({ state: 'exited', exit_code: 2, stopped_by_person: true }), false);
  assert.equal(trouble({ state: 'exited', exit_code: 143, stopped_by_person: true }), false);
  assert.equal(trouble({ state: 'exited', exit_code: 0, health: 'unhealthy' }), false);
  assert.equal(trouble({ state: 'created' }), false);
  assert.deepEqual(countsOf(machine()), { running: 3, stopped: 1, trouble: 2 });
});

test('an image is short in a table, a port is its two numbers, and memory is counted in binary units', () => {
  assert.equal(imageWords('docker.io/library/nginx:1.29.3'), 'nginx:1.29.3');
  assert.equal(imageWords('localhost:5000/web'), 'web');
  assert.equal(imageWords(`ghcr.io/a/b@sha256:${'c'.repeat(64)}`), `b@${'c'.repeat(12)}`);
  assert.equal(imageWords(''), '(no name)');
  assert.equal(shortId(`sha256:${idOf(4)}`), idOf(4).slice(0, 12));
  assert.equal(portWords({ host_ip: '', host: 8080, container: 80, protocol: 'tcp' }), '8080→80');
  assert.equal(portWords({ host_ip: '127.0.0.1', host: 53, container: 53, protocol: 'udp' }), '127.0.0.1:53→53/udp');
  assert.equal(portWords({ host_ip: '::1', host: 1, container: 2, protocol: 'tcp' }), '[::1]:1→2');
  assert.deepEqual(['', '0.0.0.0', '127.0.0.1', undefined].map((address) => boundWords({ host_ip: address })), ['All addresses', 'All addresses', '127.0.0.1', 'All addresses']);
  assert.deepEqual([0, 1023, 1024, 25_165_824, 1_610_612_736].map(binaryWords), ['0 B', '1023 B', '1 KiB', '24 MiB', '1.5 GiB']);
});

test('a port opens only when the firewall lets it in and it is not bound to this machine alone', () => {
  const open = (port, rules = firewall()) => openAddress({ host_ip: '', protocol: 'tcp', ...port }, rules, 'duke-nas');
  assert.equal(open({ host: 8080 }), 'http://duke-nas:8080/');
  assert.equal(open({ host: 2283 }), 'http://duke-nas:2283/');
  assert.equal(open({ host: 9000 }), null);
  assert.equal(open({ host: 8080, host_ip: '127.0.0.1' }), null);
  assert.equal(open({ host: 8080, host_ip: '::1' }), null);
  assert.equal(open({ host: 8080, host_ip: '192.168.1.5' }), 'http://192.168.1.5:8080/');
  assert.equal(open({ host: 8080, protocol: 'udp' }), null);
  const rule = (action, more) => ({ action, protocol: 'tcp', ports: [443, 443], from: null, on: null, program: null, ...more });
  assert.equal(open({ host: 443 }, { rules: [rule('allow')] }), 'https://duke-nas:443/');
  assert.equal(open({ host: 443 }, { rules: [rule('deny'), rule('allow')] }), null);
  assert.equal(open({ host: 443 }, { rules: [rule('deny', { from: '10.0.0.0/8' }), rule('allow')] }), 'https://duke-nas:443/');
  assert.equal(open({ host: 443 }, { rules: [rule('allow', { program: '/system/commands/nginx' })] }), null);
});

test('a shell is in the container, and a devbox of the person\'s own is entered as one', () => {
  assert.equal(terminalAddress(OWNERS.mine, listed('web')), '/terminal?container=mine:web');
  assert.equal(terminalAddress(OWNERS.machine, listed('web')), '/terminal?container=machine:web');
  assert.equal(terminalAddress(OWNERS.mine, listed('work', { devbox: true })), '/terminal?devbox=work');
});

test('the rows are by name, the filter is in the address, and Compose projects come first', () => {
  const rows = [...containerRows(OWNERS.mine, mine()), ...containerRows(OWNERS.machine, machine())];
  assert.deepEqual(rows.map((row) => row.name), ['db', 'scratch', 'ubuntu', 'blog-app-1', 'blog-web-1', 'cache', 'importer']);
  const names = (query) => filterRows(rows, {
    q: '', owner: 'any', state: 'any', ...query,
  }).map((row) => row.name);
  assert.deepEqual(names({ state: 'trouble' }), ['blog-app-1', 'importer']);
  assert.deepEqual(names({ owner: 'mine', state: 'running' }), ['ubuntu']);
  assert.deepEqual(names({ q: 'nginx' }), ['blog-web-1']);
  assert.deepEqual(projectsOf(containerRows(OWNERS.machine, machine())).map((one) => [one.project, one.rows.length]), [['blog', 2], [null, 2]]);
  assert.deepEqual(queryOf(new URLSearchParams('q=a&owner=machine&state=nope'), true), { q: 'a', owner: 'machine', state: 'any' });
  assert.equal(queryOf(new URLSearchParams('owner=machine'), false).owner, 'any');
  assert.equal(listAddress({ q: ' ', owner: 'any', state: 'any' }), '/containers');
  assert.equal(listAddress({ q: 'a b', owner: 'services', state: 'running' }), '/containers?q=a+b&owner=services&state=running');
});

test('only services that run a container have a row, with their ports read from the file\'s words', () => {
  const [row, ...more] = serviceRows(services(), 1_800_000_000);
  assert.equal(more.length, 0);
  assert.deepEqual([row.name, row.href, row.state.word, row.memory], ['photos', '/services/photos', 'Running', 671_088_640]);
  assert.deepEqual(row.ports, [{ host_ip: '', host: 2283, container: 2283, protocol: 'tcp' }]);
  assert.deepEqual(servicePort('127.0.0.1:53:53/udp'), { host_ip: '127.0.0.1', host: 53, container: 53, protocol: 'udp' });
  assert.equal(servicePort('80'), null);
  assert.deepEqual(serviceRows(null, 0), []);
});

test('the follow\'s address and events are the contract\'s', () => {
  assert.equal(followPath(OWNERS.mine), '/api/1/containers/follow?owner=mine&stats=true');
  assert.equal(followPath(OWNERS.machine, { name: 'web', logs: true }), '/api/1/containers/follow?owner=machine&name=web&stats=true&logs=true&lines=200');
  assert.deepEqual(containersEvent('line', '{"at":"t","stream":"err","text":"x"}'), { kind: 'line', at: 't', stream: 'err', text: 'x' });
  assert.equal(containersEvent('ended', '{}'), null);
  assert.equal(containersEvent('stats', 'not json'), null);
  assert.equal(containersEvent('other', '{}'), null);
  assert.equal(statsFor([stat(idOf(4))], idOf(4)).cpu_percent, 1.8);
  assert.equal(statsFor([stat(idOf(4))], idOf(5)), null);
  assert.equal(statsFor([stat(idOf(4))], ''), null);
});

test('the Overview card says what inspect gives, and why it cannot be checkpointed', () => {
  const rows = overviewRows(inspected(mine()[0]), time);
  const value = (label) => rows.find((row) => row.label === label);
  assert.equal(value('Checkpoint').value, 'It cannot be checkpointed: it is on the machine\'s network.');
  assert.equal(value('Restart').value, 'On failure, while the machine runs');
  assert.equal(value('Command').code, 'nginx -g "daemon off;"');
  assert.equal(value('Limits').value, '1 CPU · 256 MiB · 512 processes');
  assert.equal(limitsWords({ cpus: null, memory: null, processes: null }), 'None');
  assert.equal(commandWords(['echo', '', 'a"b']), 'echo "" "a\\"b"');
});

test('a secret\'s value is never shown, and a health result says how long it took', () => {
  const names = inspected(mine()[1]).environment;
  assert.deepEqual(envRows(names).map((row) => row.value), [null, null]);
  assert.deepEqual(envRows(names, env()).map((row) => [row.name, row.value, row.secret]), [['TZ', 'Europe/Prague', false], ['API_TOKEN', null, true]]);
  const [last, first] = healthRows([
    { start: '2026-11-14T10:00:00Z', end: '2026-11-14T10:00:00.009Z', exit_code: 0, output: '' },
    { start: '2026-11-14T10:01:00Z', end: '2026-11-14T10:01:02Z', exit_code: 7, output: 'no route\n' },
  ]);
  assert.deepEqual([last.words, last.output], ['Failed (status 7) in 2.0 s', 'no route']);
  assert.equal(first.words, 'Passed in 9 ms');
});

test('a network says its addresses and names while the container has some, and a check how often it runs', () => {
  const details = [
    { name: 'a', addresses: ['10.0.0.2', 'fd00::2'], names: ['web'] }, { name: 'b', addresses: ['10.1.0.2'], names: [] }, { name: 'c', addresses: [], names: ['web'] },
  ];
  assert.deepEqual(networkRows({ networks: ['a', 'b', 'c', 'd'], network_details: details }).map((row) => row.words), ['10.0.0.2 · fd00::2 · name web', '10.1.0.2', '', '']);
  assert.deepEqual(networkRows({}), []);
  const check = (command, every) => Object.values(checkWords({ command, every }));
  assert.deepEqual(check(['test -f "/run/up"'], 90), ['test -f "/run/up"', 'every 90 s']);
  assert.deepEqual(check(['curl', '-H', 'a b'], 300), ['curl -H "a b"', 'every 5 min']);
  assert.deepEqual(check(['true'], null), ['true', 'only when asked']);
  assert.equal(checkWords(null), null);
});

test('the Usage card keeps five minutes and makes rates of the counters', () => {
  let samples = [];
  const at = (seconds) => new Date(1_800_000_000_000 + seconds * 1000).toISOString();
  samples = addSample(samples, at(0), stat(idOf(1), { net_in: 100 }));
  samples = addSample(samples, at(5), stat(idOf(1), { net_in: 600 }));
  assert.deepEqual(usageSeries(samples).netIn.map((point) => point.value), [100]);
  // A counter that fell began again.
  samples = addSample(samples, at(10), stat(idOf(1), { net_in: 10 }));
  assert.equal(usageSeries(samples).netIn.length, 1);
  samples = addSample(samples, at(306), stat(idOf(1)));
  assert.equal(samples.length, 2);
  assert.equal(addSample(samples, 'never', stat(idOf(1))), samples);
});
