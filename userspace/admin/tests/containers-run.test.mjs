// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// Run a container (pages/containers/run.js, run-form.js and run-service.js):
// the fields and what they send, the secrets that go nowhere else, refusals,
// another container like one, and the service that starts at boot.

import assert from 'node:assert/strict';
import test from 'node:test';

import { openRun } from '../pages/containers/run.js';
import { OWNERS } from '../pages/containers/model.js';
import {
  ALPINE, detail, MACHINE, makeWorld, MINE, NGINX, settle, typeIn,
} from './containers-more-fixtures.mjs';
import { buttonOf, fieldOf, refusal } from './databases-view.mjs';

const PLAN = '/api/1/services/plan-container';

async function open(context, options = {}, more = {}) {
  context.mock.timers.enable({ apis: ['setTimeout'] });
  const world = makeWorld(context, { path: '/containers', ...more });
  openRun(world.view, options);
  await settle();
  return world;
}

/** Lets the waits after the last key pass. */
async function pause(context) {
  context.mock.timers.tick(1000);
  await settle();
}

const field = (world, label) => fieldOf(world.dialog(), label);
const labelled = (world, label) => [...world.dialog().querySelectorAll('input'), ...world.dialog().querySelectorAll('select')]
  .filter((one) => one.getAttribute('aria-label') === label);
const press = (world, words) => world.press(buttonOf(world.dialog(), words));

/** Ticks the box `input` as a press does, with the events it fires. */
async function tick(input, on = true) {
  input.checked = on;
  input.fire('change');
  input.closest('form').fire('input');
  await settle();
}

const task = (state, log = []) => ({ '/api/1/tasks/9': { id: 9, state, log } });
const ran = { ok: true, task: 9, result: { task: 9 } };

test('the dialog offers the owner\'s images and networks and suggests a name from the image', async (context) => {
  const world = await open(context);
  assert.equal(world.dialog().querySelector('h2').textContent, 'Run a container');
  assert.deepEqual(world.dialog().querySelectorAll('datalist option').map((one) => one.getAttribute('value')), [NGINX]);
  assert.ok(world.dialog().querySelectorAll('option').some((one) => one.textContent === 'blog_default'));
  typeIn(field(world, 'Image'), ALPINE);
  assert.equal(field(world, 'Name').value, 'alpine');
  typeIn(field(world, 'Name'), 'box');
  typeIn(field(world, 'Image'), NGINX);
  assert.equal(field(world, 'Name').value, 'box', 'a name the person typed stays');
  typeIn(field(world, 'Image'), 'nginx');
  assert.match(world.dialog().textContent, /A full name has its registry at the front/);
});

test('Run it sends the spec and the secrets, shows the task and links the container', async (context) => {
  const world = await open(context, { image: NGINX }, { world: { reads: task('done'), runs: { 'containers.run': ran } } });
  await press(world, 'Add a port');
  typeIn(labelled(world, 'Port on the machine')[0], '8080');
  typeIn(labelled(world, 'Port in the container')[0], '80');
  await press(world, 'Add a value');
  typeIn(labelled(world, 'Name of the value')[0], 'KEY');
  const value = labelled(world, 'Value')[0];
  const secret = world.dialog().querySelectorAll('label.check').find((one) => one.textContent === 'Secret').querySelector('input');
  await tick(secret);
  assert.equal(value.getAttribute('type'), 'password');
  typeIn(value, 's3cret');
  await world.submit();
  const [args] = world.ranOf('containers.run');
  assert.deepEqual(JSON.parse(args.spec), {
    image: NGINX, name: 'nginx', ports: [{ host: 8080, container: 80, protocol: 'tcp' }], secret_names: ['KEY'],
  });
  assert.equal(args.secrets, '{"KEY":"s3cret"}');
  assert.match(world.dialog().textContent, /nginx was started\./);
  assert.equal(world.dialog().querySelector('a').getAttribute('href'), '/containers/yours/nginx');
  assert.equal(value.value, '', 'the secret is let go once sent');
});

test('Show command shows the run without any secret value', async (context) => {
  const world = await open(context, { image: NGINX });
  await press(world, 'Add a value');
  typeIn(labelled(world, 'Name of the value')[0], 'KEY');
  await tick(world.dialog().querySelectorAll('label.check').find((one) => one.textContent === 'Secret').querySelector('input'));
  typeIn(labelled(world, 'Value')[0], 's3cret');
  await press(world, 'Show command');
  await pause(context);
  const [action, args] = world.panels.at(-1);
  assert.equal(action, 'containers.run');
  assert.deepEqual(Object.keys(args), ['spec']);
  assert.ok(!JSON.stringify(world.panels).includes('s3cret'));
  assert.match(world.dialog().textContent, /The secret values are not shown/);
});

test('the server\'s words about the spec go under their field, with the form back', async (context) => {
  const error = refusal('ADM-125', 'A value cannot work', 400, { field: 'spec', detail: 'the spec\'s ports publish 8080/tcp twice' });
  const world = await open(context, { image: NGINX }, { world: { runs: { 'containers.run': error } } });
  await press(world, 'Add a port');
  await world.submit();
  const input = labelled(world, 'Port on the machine')[0];
  assert.match(input.closest('.field').textContent, /publish 8080\/tcp twice/);
  assert.equal(world.dialog().querySelector('.ct-form').hidden, false);
  assert.equal(buttonOf(world.dialog(), 'Run it').hidden, false);
});

test('a refusal that names no field on the form leaves the focus on the button that runs it', async (context) => {
  const error = refusal('ADM-125', 'A value cannot work', 400, { field: 'spec', detail: 'the spec cannot be used' });
  const world = await open(context, { image: NGINX }, { world: { runs: { 'containers.run': error } } });
  await world.submit();
  const button = buttonOf(world.dialog(), 'Run it');
  assert.equal(button.document.activeElement, button);
});

test('a CTR refusal stays in the steps, with a way back to the form', async (context) => {
  const error = refusal('CTR-110', 'The folder is refused', 422, { detail: '/system/settings is a folder of the system (CTR-110)' });
  const world = await open(context, { image: NGINX }, { world: { runs: { 'containers.run': error } } });
  await world.submit();
  assert.match(world.dialog().textContent, /\/system\/settings is a folder of the system/);
  await press(world, 'Back to the form');
  assert.equal(world.dialog().querySelector('.ct-form').hidden, false);
});

test('a run whose task fails says why and that nothing was kept', async (context) => {
  const world = await open(context, { image: NGINX }, {
    world: { reads: task('failed', ['there is no such image (CTR-103)']), runs: { 'containers.run': ran } },
  });
  await world.submit();
  assert.match(world.dialog().textContent, /there is no such image/);
  assert.match(world.dialog().textContent, /Nothing was kept/);
});

test('Search a registry fills the full name', async (context) => {
  const world = await open(context, {}, {
    world: {
      reads: {
        [`${MINE}/search?term=nginx`]: [{
          name: 'docker.io/library/nginx', description: 'Web server', official: true, stars: 9, index: 'docker.io',
        }],
      },
    },
  });
  await press(world, 'Search a registry');
  typeIn(field(world, 'Search for'), 'nginx');
  await press(world, 'Search');
  await press(world, 'Use');
  assert.equal(field(world, 'Image').value, 'docker.io/library/nginx:latest');
  assert.equal(field(world, 'Name').value, 'nginx');
});

test('a person who is no administrator has only their own', async (context) => {
  const world = await open(context, {}, { session: { admin: false } });
  assert.deepEqual(field(world, 'Owner').querySelectorAll('option').map((one) => one.textContent), ['Yours']);
});

test('another container like one is filled from inspect and env, the secret without its value', async (context) => {
  const world = await open(context, { owner: OWNERS.mine, like: detail() });
  assert.deepEqual(world.posts, [[`${MINE}/container/web/env`, {}]]);
  assert.equal(field(world, 'Name').value, 'web-2');
  assert.equal(field(world, 'Command').value, 'nginx -g "daemon off;"');
  assert.deepEqual(labelled(world, 'Name of the value').map((one) => one.value), ['TZ', 'DB_PASSWORD']);
  assert.deepEqual(labelled(world, 'Value').map((one) => [one.value, one.getAttribute('type')]), [['Europe/Prague', 'text'], ['', 'password']]);
  assert.match(world.dialog().textContent, /do not come over.*the health check: give it again/);
});

test('a service turns off what it does not take and says what it may do', async (context) => {
  const world = await open(context, { owner: OWNERS.machine, image: NGINX }, {
    world: { posts: { [PLAN]: { changed: false, file: '', permissions: ['listens on port 8080', 'connects out'] } } },
  });
  await press(world, 'Add a value');
  typeIn(labelled(world, 'Name of the value')[0], 'KEY');
  const secret = world.dialog().querySelectorAll('label.check').find((one) => one.textContent === 'Secret').querySelector('input');
  await tick(secret);
  typeIn(labelled(world, 'Value')[0], 's3cret');
  await tick(world.dialog().querySelector('#ct-service'));
  await pause(context);
  assert.ok(buttonOf(world.dialog(), 'Make the service and start it'));
  for (const id of ['#ct-restart', '#ct-health', '#ct-every', '#ct-cpus']) assert.equal(world.dialog().querySelector(id).disabled, true, id);
  assert.equal(secret.disabled, true);
  assert.equal(secret.checked, false);
  assert.equal(labelled(world, 'Value')[0].value, '');
  assert.match(world.dialog().textContent, /a service file holds no secrets/);
  assert.match(world.dialog().textContent, /listens on port 8080.*connects out/);
  const [path, body] = world.posts.at(-1);
  assert.equal(path, PLAN);
  assert.equal(body.dry_run, undefined);
  assert.equal(body.name, 'nginx');
  assert.ok(!JSON.stringify(world.posts).includes('s3cret'));

  await tick(world.dialog().querySelector('#ct-reach'), false);
  await pause(context);
  assert.equal(world.posts.at(-1)[1].no_outbound, true);
});

test('the box sends no value of the environment, and asks again only when what it asks changes', async (context) => {
  const world = await open(context, { owner: OWNERS.machine, image: NGINX }, { world: { posts: { [PLAN]: { permissions: [] } } } });
  await press(world, 'Add a value');
  typeIn(labelled(world, 'Name of the value')[0], 'DB_PASSWORD');
  await tick(world.dialog().querySelector('#ct-service'));
  await pause(context);
  const asked = () => world.posts.filter(([path]) => path === PLAN);
  assert.equal(asked().length, 1);
  assert.deepEqual(JSON.parse(asked()[0][1].spec).environment, [{ name: 'DB_PASSWORD', value: '' }]);
  typeIn(labelled(world, 'Value')[0], 'hunter2');
  await pause(context);
  assert.equal(asked().length, 1);
  assert.ok(!JSON.stringify(world.posts).includes('hunter2'));
  assert.equal(world.ran.length, 0);
});

// The words are those of containers/spec.rs, rules.rs and errors.rs.
test('a run whose task fails over a field says so under it and above the form, back on the form', async (context) => {
  const line = 'containers: "nginx" is a short name: give the image\'s full name with its registry, such as docker.io/library/alpine:3.22 (CTR-104)';
  const world = await open(context, { image: 'nginx' }, { world: { reads: task('failed', [line]), runs: { 'containers.run': ran } } });
  await world.submit();
  await press(world, 'Back to the form');
  assert.match(field(world, 'Image').closest('.field').textContent, /is a short name/);
  const banner = world.dialog().querySelector('.banner.warn');
  assert.match(banner.textContent, /nginx did not run\..*is a short name/);
  const body = world.dialog().querySelector('.dialog-body').descendants;
  assert.ok(body.indexOf(banner) < body.indexOf(world.dialog().querySelector('.ct-form')), 'above the form');
});

/** Closes the dialog while its second step is under way, and then has that step end. */
async function closeDuring(context, action, end) {
  let finish;
  const held = new Promise((resolve) => { finish = resolve; });
  const world = await open(context, { owner: OWNERS.machine, image: NGINX }, {
    world: { posts: { [PLAN]: { permissions: [] } }, runs: { [action]: () => held } },
  });
  await tick(world.dialog().querySelector('#ct-service'));
  await world.submit();
  await press(world, 'Close');
  finish(end);
  await settle();
  return world;
}

test('a service that does not start after the dialog is closed is told in a notice', async (context) => {
  const world = await closeDuring(context, 'service.start', { ok: false, error: refusal('CTR-107', 'port 8080 is taken', 422) });
  assert.equal(world.ranOf('service.enable').length, 0);
  const [words, options] = world.notices.at(-1);
  assert.match(words, /Start nginx did not work\. The service is made\. It is not started, and does not start at boot\./);
  assert.equal(options.action.label, 'Open the service');
});

test('a step whose answer was lost says nothing about what stands', async (context) => {
  const world = await open(context, { image: NGINX }, {
    world: { runs: { 'containers.run': () => ({ ok: false, lost: true, error: refusal(null, 'No answer', 0) }) } },
  });
  await world.submit();
  assert.match(world.dialog().textContent, /The answer did not come back/);
  assert.doesNotMatch(world.dialog().textContent, /Nothing was kept/);
});

test('a task that was stopped says nothing about what stands', async (context) => {
  const world = await open(context, { image: NGINX }, { world: { reads: task('stopped'), runs: { 'containers.run': ran } } });
  await world.submit();
  assert.doesNotMatch(world.dialog().textContent, /Nothing was kept/);
});

test('what a copy cannot take over is named', async (context) => {
  const like = {
    ...detail(), health: '', user: 'nginx', working_dir: '/app', entrypoint: ['/start.sh'],
    ports: [{ host_ip: '127.0.0.1', host: 8080, container: 80, protocol: 'tcp' }],
    mounts: [{ type: 'tmpfs', source: 'tmpfs', destination: '/run', read_only: false }],
    networks: ['blog_default', 'lan'],
  };
  const world = await open(context, { owner: OWNERS.mine, like });
  const words = world.dialog().textContent;
  for (const one of [/127\.0\.0\.1 of port 8080/, /the user nginx/, /the entrypoint \/start\.sh/, /the working folder \/app/, /the folder in memory \/run/, /the network lan/]) assert.match(words, one);
  assert.doesNotMatch(words, /the health check/);
});

test('a row added to a service is as the others are', async (context) => {
  const world = await open(context, { owner: OWNERS.machine, image: NGINX }, { world: { posts: { [PLAN]: { permissions: [] } } } });
  await tick(world.dialog().querySelector('#ct-service'));
  await press(world, 'Add a value');
  assert.equal(world.dialog().querySelectorAll('label.check').find((one) => one.textContent === 'Secret').querySelector('input').disabled, true);
});

test('Make the service and start it runs add-container, start and enable', async (context) => {
  const world = await open(context, { owner: OWNERS.machine, image: NGINX }, { world: { posts: { [PLAN]: { permissions: [] } } } });
  await tick(world.dialog().querySelector('#ct-service'));
  await world.submit();
  assert.deepEqual(world.ran.map(([action]) => action), ['service.add-container', 'service.start', 'service.enable']);
  assert.deepEqual(world.ran[0][1], { name: 'nginx', spec: JSON.stringify({ image: NGINX }) });
  assert.match(world.dialog().textContent, /nginx is made, started and starts at boot\./);
  assert.equal(world.dialog().querySelector('a').getAttribute('href'), '/services/nginx');
});

test('a service that does not start says at which step it stopped', async (context) => {
  const world = await open(context, { owner: OWNERS.machine, image: NGINX }, {
    world: { posts: { [PLAN]: { permissions: [] } }, runs: { 'service.start': refusal('CTR-114', 'It did not start', 422) } },
  });
  await tick(world.dialog().querySelector('#ct-service'));
  await world.submit();
  assert.equal(world.ranOf('service.enable').length, 0);
  assert.match(world.dialog().textContent, /The service is made\. It is not started/);
  assert.deepEqual(world.dialog().querySelectorAll('li.flow-step').map((one) => one.getAttribute('data-state')), ['done', 'failed', 'skipped']);
  assert.ok(world.dialog().querySelectorAll('a').some((one) => one.getAttribute('href') === '/services/nginx'));
});

test('choosing the machine\'s reads its images; only it offers a service', async (context) => {
  const world = await open(context, { image: NGINX });
  assert.equal(world.dialog().querySelector('#ct-service').closest('label').hidden, true);
  const owner = field(world, 'Owner');
  owner.value = 'machine';
  owner.fire('change');
  await settle();
  assert.equal(world.dialog().querySelector('#ct-service').closest('label').hidden, false);
  assert.ok(world.calls.includes(`${MACHINE}/images`));
});

test('the dialog closes when the page is left', async (context) => {
  const world = await open(context);
  world.leave();
  assert.equal(world.dialog(), undefined);
});

test('a copy is not run with a secret left empty, and says which to give', async (context) => {
  const world = await open(context, { owner: OWNERS.mine, like: detail() });
  assert.match(world.dialog().textContent, /The values of the secrets do not come over: give DB_PASSWORD again\./);
  await world.submit();
  assert.deepEqual(world.ran, []);
  assert.match(world.dialog().textContent, /Give the value of the secret DB_PASSWORD\./);
});
