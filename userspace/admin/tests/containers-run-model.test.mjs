// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What the Run a container dialog makes of its form (pages/containers/
// run-model.js): the spec and the secrets, the form of another container
// like one, the hint for a short image name and the field of a refusal.

import assert from 'node:assert/strict';
import test from 'node:test';

import {
  emptyForm, fieldOf, formLike, imageHint, joinWords, secretsOf, specOf, splitWords, suggestedName,
} from '../pages/containers/run-model.js';
import {
  ALPINE, detail, environment, NGINX,
} from './containers-more-fixtures.mjs';

const form = (more) => ({ ...emptyForm(), image: NGINX, ...more });

test('a command is parted at spaces, with quotes and backslashes, and put together so that it parts the same', () => {
  assert.deepEqual(splitWords('nginx -g "daemon off;"'), ['nginx', '-g', 'daemon off;']);
  assert.deepEqual(splitWords('  sh  -c \'echo "$x"\' '), ['sh', '-c', 'echo "$x"']);
  assert.deepEqual(splitWords('a\\ b "c\\"d" ""'), ['a b', 'c"d', '']);
  assert.deepEqual(splitWords('"not closed'), ['not closed']);
  assert.deepEqual(splitWords(''), []);
  for (const words of [['nginx', '-g', 'daemon off;'], ['a"b', 'c\\d', '', 'e\'f']]) assert.deepEqual(splitWords(joinWords(words)), words);
});

test('a form with an image alone is a spec with an image alone', () => {
  assert.deepEqual(specOf(form()), { image: NGINX });
  assert.equal(secretsOf(form()), null);
});

test('every field of the form is in the spec, as containers(1) names it', () => {
  const full = form({
    name: ' web ',
    command: 'sleep 600',
    ports: [{ host: '8080', container: '80', protocol: 'tcp' }, { host: '', container: '', protocol: 'udp' }],
    folders: [{ source: '/shared/www', target: '/html', readOnly: true }, { source: 'data', target: '/data', readOnly: false }],
    environment: [{ name: 'TZ', value: 'Europe/Prague', secret: false }, { name: 'KEY', value: 's3cret', secret: true }],
    network: 'lan',
    restart: 'on-failure',
    cpus: '1.5',
    memory: '256',
    processes: '100',
    health: 'curl -f http://localhost',
    every: '30',
  });
  assert.deepEqual(specOf(full), {
    image: NGINX,
    name: 'web',
    command: ['sleep', '600'],
    ports: [{ host: 8080, container: 80, protocol: 'tcp' }],
    folders: [{ source: '/shared/www', target: '/html', read_only: true }, { volume: 'data', target: '/data', read_only: false }],
    environment: [{ name: 'TZ', value: 'Europe/Prague' }],
    secret_names: ['KEY'],
    network: 'lan',
    restart: 'on-failure',
    cpus: 1.5,
    memory: 268_435_456,
    processes: 100,
    health: { command: ['curl', '-f', 'http://localhost'], every: 30 },
  });
  assert.deepEqual(JSON.parse(secretsOf(full)), { KEY: 's3cret' });
  assert.ok(!JSON.stringify(specOf(full)).includes('s3cret'), 'no secret value is in the spec');
});

test('what is no number is sent as typed, for the server to refuse', () => {
  const spec = specOf(form({ ports: [{ host: 'web', container: '80', protocol: 'tcp' }], memory: 'lots' }));
  assert.equal(spec.ports[0].host, 'web');
  assert.equal(spec.memory, 'lots');
});

test('a service has no name, restart, health check, secret, processor limit or machine network in its spec', () => {
  const spec = specOf(form({
    service: true, name: 'blog', restart: 'always', health: 'true', cpus: '1', network: 'host', memory: '64',
    environment: [{ name: 'KEY', value: 'x', secret: true }],
  }));
  assert.deepEqual(spec, { image: NGINX, memory: 67_108_864 });
  assert.equal(secretsOf(form({ service: true, environment: [{ name: 'KEY', value: 'x', secret: true }] })), null);
});

test('another container like one has its values, its secrets by name alone and no anonymous volume', () => {
  const like = formLike('machine', detail(), environment());
  assert.equal(like.owner, 'machine');
  assert.equal(like.image, NGINX);
  assert.equal(like.name, 'web-2');
  assert.equal(like.command, 'nginx -g "daemon off;"');
  assert.deepEqual(like.ports, [{ host: '8080', container: '80', protocol: 'tcp' }]);
  assert.deepEqual(like.folders.map((row) => row.source), ['/shared/www', 'blog_db']);
  assert.deepEqual(like.environment, [{ name: 'TZ', value: 'Europe/Prague', secret: false }, { name: 'DB_PASSWORD', value: '', secret: true }]);
  assert.equal(like.network, 'blog_default');
  assert.equal(like.restart, 'always');
  assert.deepEqual([like.cpus, like.memory, like.processes], ['1.5', '256', '']);
  assert.equal(formLike('mine', { ...detail(), network_mode: 'host' }).network, 'host');
});

test('a name is offered from the image', () => {
  assert.equal(suggestedName(NGINX), 'nginx');
  assert.equal(suggestedName('registry.example:5000/a/b@sha256:abc'), 'b');
  assert.equal(suggestedName(''), '');
});

test('a short name is told what is missing, and a full or local one nothing', () => {
  assert.match(imageHint('nginx'), /registry at the front.*tag at the end/);
  assert.match(imageHint('nginx:1.29'), /registry at the front/);
  assert.doesNotMatch(imageHint('nginx:1.29'), /tag at the end/);
  assert.match(imageHint('docker.io/library/nginx'), /tag at the end/);
  for (const full of [ALPINE, 'localhost/a:1', 'r.io:5000/a@sha256:abc', '4f1c9be20000', '']) assert.equal(imageHint(full), '', full);
  assert.equal(imageHint('mine:latest', ['mine:latest']), '');
});

// The words are those of containers/spec.rs, containers/rules.rs and service/container.rs.
test('the words of a refusal of the spec say which field it is about', () => {
  const refused = (detail, field = 'spec', id = 'ADM-125') => fieldOf({
    id, title: 'That value is not allowed', detail, field,
  });
  assert.equal(refused('the spec\'s ports publish 8080/tcp twice'), 'ports');
  assert.equal(refused('the spec\'s folder target "s" is not a clean full path other than /'), 'folders');
  assert.equal(refused('the spec\'s environment has the name "A B": use letters, digits and _'), 'environment');
  assert.equal(refused('the spec\'s memory is below 6291456 bytes'), 'memory');
  assert.equal(refused('the spec\'s health every is not 1 to 86400 seconds'), 'health');
  assert.equal(refused('the spec\'s image is an ID, and a service names its image in full'), 'image');
  assert.equal(refused('the spec\'s name is not taken: the service\'s container is called service-a'), 'name');
  assert.equal(refused('"-x" is no container name: give letters, digits, `_`, `.` and `-`'), 'name');
  assert.equal(refused('"a b" is no network name: give letters, digits, `_`, `.` and `-`'), 'network');
  assert.equal(refused('"a b" is no volume name: give letters, digits, `_`, `.` and `-`'), 'folders');
  assert.equal(refused('"docker.io/A/b" is no image name (CTR-104)'), 'image');
  assert.equal(refused('"r.io/a:-x" has a tag that is not letters, digits, `_`, `.` and `-` (CTR-104)'), 'image');
  assert.equal(refused('the spec is wrong: invalid type: string "abc", expected u16 at line 1 column 57'), 'ports');
  assert.equal(refused('the spec is wrong: invalid type: string "lots", expected u64 at line 1 column 57'), 'memory');
  assert.equal(refused('not a name', 'name'), 'name');
  assert.equal(refused('the spec is wrong: missing field `image` at line 1 column 2'), null);
  // A task's refusal is the command's last line, without the ID it ends with.
  assert.equal(refused('containers: /system/settings may not be given to a container: it is the system\'s own', null, 'CTR-110'), 'folders');
  assert.equal(refused('containers: port 80 on the machine is below 1024', null, 'CTR-107'), 'ports');
  assert.equal(refused('containers: the spec\'s environment names A twice', null, null), 'environment');
  assert.equal(refused('the spec\'s ports', null, 'CTR-106'), null);
});
