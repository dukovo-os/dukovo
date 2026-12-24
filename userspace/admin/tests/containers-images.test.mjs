// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// Images (pages/containers/images.js): the table and its cards, whose they
// are, the lock, and pull, remove, prune and the check for known flaws.

import assert from 'node:assert/strict';
import test from 'node:test';

import { setUnlockSeconds } from '../unlock.js';
import {
  flaws, images, MACHINE, MINE, NGINX, openPage, settle, typeIn,
} from './containers-more-fixtures.mjs';
import { buttonOf, fieldOf, refusal } from './databases-view.mjs';

const open = (context, more) => openPage(context, 'images.js', more);
const rows = (world) => world.view.main.querySelectorAll('tbody tr').map((row) => row.querySelectorAll('td').map((cell) => cell.textContent));
const action = (world, label) => world.view.main.querySelectorAll('button').find((one) => one.getAttribute('aria-label') === label);

test('the table says each image\'s name, ID of 8 digits, size, use and that its flaws are not checked', async (context) => {
  const world = await open(context);
  assert.equal(world.view.headed.title, 'Images');
  assert.equal(world.view.headed.commands, true);
  const [first, second] = rows(world);
  assert.equal(first[0], NGINX);
  assert.equal(first[1], '4f1c9be2');
  assert.equal(first[2], '71 MB');
  assert.equal(first[4], '1');
  assert.equal(first[5], 'Check now');
  assert.equal(second[0], '(no name)');
  assert.deepEqual(world.calls.sort(), [`${MINE}/images`, `${MINE}/trust`, `${MINE}/usage`]);
});

test('the disk use and the signature rules are read-only cards', async (context) => {
  const { view } = await open(context);
  const text = view.main.textContent;
  assert.match(text, /728 MB, 158 MB of it unused/);
  assert.match(text, /Any registryAccept any image/);
  assert.match(text, /ghcr\.io\/exampleSigned by sigstore key example\.pub/);
  assert.match(text, /r\.io\/aSigned by GPG key 0123ABCD/);
  assert.match(text, /r\.io\/bSigned by sigstore key(?! N\/A)/);
  assert.match(text, /Anything from docker-daemonAccept any image/);
  assert.match(text, /Changed with podman image trust set; see Containers in the handbook\./);
});

test('a disk use or rules that cannot be read leave the images', async (context) => {
  const world = await open(context, { world: { reads: { [`${MINE}/usage`]: refusal('CTR-114', 'no'), [`${MINE}/trust`]: refusal('CTR-114', 'no') } } });
  assert.equal(rows(world).length, 2);
  assert.doesNotMatch(world.view.main.textContent, /Disk use/);
});

test('the machine\'s are read at its address once chosen, which the page\'s address holds', async (context) => {
  const world = await open(context);
  await world.press(buttonOf(world.view.main, 'The machine\'s'));
  assert.ok(world.calls.includes(`${MACHINE}/images`));
  assert.deepEqual(world.replaced, ['/containers/images?owner=machine']);
  assert.equal(buttonOf(world.view.main, 'The machine\'s').getAttribute('aria-pressed'), 'true');
});

test('a locked console says so for the machine\'s and asks nothing; unlocking reads them', async (context) => {
  const world = await open(context, { query: 'owner=machine', unlocked: false });
  assert.match(world.view.main.textContent, /Unlock to see the machine's images\./);
  assert.deepEqual(world.calls, []);
  setUnlockSeconds(900);
  await settle();
  assert.ok(world.calls.includes(`${MACHINE}/images`));
  assert.equal(rows(world).length, 2);
});

test('an account that may not run Podman is offered no image to pull, until it may', async (context) => {
  let allowed = false;
  const world = await open(context, {
    world: {
      reads: {
        [`${MINE}/images`]: () => {
          if (!allowed) throw refusal('CTR-102', 'Podman is not allowed');
          return images();
        },
      },
    },
  });
  const [pull] = world.view.headed.buttons;
  assert.equal(pull.hidden, true);
  allowed = true;
  await world.press(buttonOf(world.view.main, 'The machine\'s'));
  assert.equal(pull.hidden, false);
  await world.press(buttonOf(world.view.main, 'Yours'));
  assert.equal(pull.hidden, false);
});

test('a person who is no administrator has no choice of whose, whatever the address says', async (context) => {
  const world = await open(context, { query: 'owner=machine', session: { admin: false } });
  assert.equal(buttonOf(world.view.main, 'The machine\'s'), undefined);
  assert.ok(world.calls.every((path) => path.startsWith(MINE)));
});

test('a missing Podman is said in words', async (context) => {
  const world = await open(context, { world: { reads: { [`${MINE}/images`]: refusal('CTR-101', 'Podman is not installed') } } });
  assert.match(world.view.main.textContent, /Podman is not installed for everyone/);
});

test('Pull an image says what a short name lacks and sends the name', async (context) => {
  const world = await open(context);
  await world.press(buttonOf(world.head, 'Pull an image'));
  const input = fieldOf(world.dialog(), 'Image');
  typeIn(input, 'nginx');
  assert.match(world.dialog().textContent, /A full name has its registry/);
  typeIn(input, ` ${NGINX} `);
  await world.submit();
  assert.deepEqual(world.ranOf('containers.pull'), [{ image: NGINX }]);
  assert.equal(world.dialog(), undefined);
});

test('a refusal of the name goes under the field, and the dialog stays', async (context) => {
  const error = refusal('ADM-125', 'A value cannot work', 400, { field: 'image', detail: 'It is not a full name.' });
  const world = await open(context, { world: { runs: { 'containers.pull': error } } });
  await world.press(buttonOf(world.head, 'Pull an image'));
  const input = fieldOf(world.dialog(), 'Image');
  typeIn(input, 'x');
  await world.submit();
  assert.ok(world.dialog());
  assert.match(input.closest('.field').textContent, /It is not a full name\./);
});

test('removing an image in use can take its containers too', async (context) => {
  const world = await open(context);
  await world.press(action(world, `Remove ${NGINX}`));
  assert.match(world.dialog().textContent, /1 container uses it, so it is not removed unless that container is too\./);
  const force = world.dialog().querySelector('input');
  force.checked = true;
  await world.submit();
  assert.deepEqual(world.ranOf('containers.image-remove'), [{ id: images()[0].id, force: true }]);
});

test('Remove unused images asks, and takes the named ones only when ticked', async (context) => {
  const world = await open(context);
  await world.press(buttonOf(world.view.main, 'Remove unused images'));
  await world.submit();
  await world.press(buttonOf(world.view.main, 'Remove unused images'));
  world.dialog().querySelector('input').checked = true;
  await world.submit();
  assert.deepEqual(world.ranOf('containers.image-prune'), [{}, { all: true }]);
});

test('Check now runs image-check, reads the flaws, keeps what was found and lists it on demand', async (context) => {
  const id = images()[0].id;
  const world = await open(context, {
    world: {
      reads: { [`${MINE}/image/${id}/flaws`]: flaws(), '/api/1/tasks/7': { id: 7, state: 'done', log: [] } },
      runs: { 'containers.image-check': { ok: true, task: 7, result: { task: 7 } } },
    },
  });
  await world.press(action(world, `Check now: ${NGINX}`));
  assert.match(world.dialog().textContent, /up to 1 GB/);
  await world.submit();
  assert.deepEqual(world.ranOf('containers.image-check'), [{ id }]);
  assert.equal(world.dialog(), undefined);
  assert.match(rows(world)[0][5], /1 high.*1 medium.*checked/);
  assert.match(world.notices.at(-1)[0], /1 high, 1 medium\./);
  await world.press(action(world, `List: ${NGINX}`));
  assert.match(world.dialog().textContent, /openssl.*3\.5\.0.*high.*3\.5\.1.*DSA-1/);
  assert.match(world.dialog().textContent, /zlib.*No fix yet/);
});

test('an image with no known flaw says None found', async (context) => {
  const id = images()[0].id;
  const world = await open(context, {
    world: {
      reads: { [`${MINE}/image/${id}/flaws`]: { ...flaws(), flaws: [] }, '/api/1/tasks/7': { id: 7, state: 'done', log: [] } },
      runs: { 'containers.image-check': { ok: true, task: 7 } },
    },
  });
  await world.press(action(world, `Check now: ${NGINX}`));
  await world.submit();
  assert.match(rows(world)[0][5], /None found by the list of \w/);
});

test('an image checked against a list that could not be renewed says so beside None found', async (context) => {
  const id = images()[0].id;
  const report = flaws();
  report.flaws = [];
  report.osv = { ...report.osv, made: '2025-11-01T00:00:00Z', not_fetched: 'no network' };
  const world = await open(context, {
    world: {
      reads: { [`${MINE}/image/${id}/flaws`]: report, '/api/1/tasks/7': { id: 7, state: 'done', log: [] } },
      runs: { 'containers.image-check': { ok: true, task: 7 } },
    },
  });
  await world.press(action(world, `Check now: ${NGINX}`));
  await world.submit();
  assert.match(rows(world)[0][5], /None found by the list of .*2025; a newer one could not be fetched/);
});

test('a check whose task fails leaves the dialog with the reason', async (context) => {
  const world = await open(context, {
    world: {
      reads: { '/api/1/tasks/7': { id: 7, state: 'failed', log: ['no network (CTR-114)'] } },
      runs: { 'containers.image-check': { ok: true, task: 7 } },
    },
  });
  await world.press(action(world, `Check now: ${NGINX}`));
  await world.submit();
  assert.match(world.dialog().textContent, /no network/);
});

test('a change or a task has the images read again', async (context) => {
  const world = await open(context);
  const before = world.calls.length;
  await world.emit('change', {});
  assert.ok(world.calls.length > before);
});

test('the question to remove an image no container uses says nothing of containers', async (context) => {
  const world = await open(context);
  const unused = images().find((image) => image.containers === 0);
  await world.press(action(world, `Remove ${unused.names[0] ?? '(no name)'}`));
  assert.doesNotMatch(world.dialog().textContent, /uses? it/);
});

test('a check whose dialog is closed while it runs is still kept and said', async (context) => {
  const id = images()[0].id;
  let finish;
  const task = new Promise((resolve) => { finish = resolve; });
  const world = await open(context, {
    world: {
      reads: { [`${MINE}/image/${id}/flaws`]: flaws(), '/api/1/tasks/7': () => task },
      runs: { 'containers.image-check': { ok: true, task: 7 } },
    },
  });
  await world.press(action(world, `Check now: ${NGINX}`));
  await world.submit();
  await world.press(buttonOf(world.dialog(), 'Cancel'));
  assert.equal(world.dialog(), undefined);
  finish({ id: 7, state: 'done', log: [] });
  await settle();
  assert.match(world.notices.at(-1)[0], /1 high, 1 medium\./);
  assert.match(rows(world)[0][5], /checked/);
});
