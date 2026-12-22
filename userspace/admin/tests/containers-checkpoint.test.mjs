// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The checkpoint and restore dialogs (pages/containers/checkpoint.js): what
// each sends, that both are followed as tasks in the dialog, and that a
// refusal stays where it was asked for, with what it means.

import assert from 'node:assert/strict';
import test from 'node:test';

import {
  checkpoints, inspected, machine, mine,
} from './containers-fixtures.mjs';
import {
  boxOf, buttonOf, openContainers,
} from './containers-view.mjs';

const WEB = '/api/1/containers/machine/container/blog-web-1';
const DB = '/api/1/containers/mine/container/db';
const started = { ok: true, task: 7 };
const task = (state, log = []) => ({ id: 7, state, log });

async function openWeb(context, { end = task('done'), action = 'containers-machine.checkpoint' } = {}) {
  const world = await openContainers(context, {
    rest: 'machine/blog-web-1',
    world: { reads: { [WEB]: inspected(machine()[0]), '/api/1/tasks/7': end }, runs: { [action]: started } },
  });
  await world.press(buttonOf(world.view.main, 'Checkpoint…'));
  return world;
}

async function openDb(context, { files = checkpoints(), checkpointed = true, end = task('done'), runs = {} } = {}) {
  const world = await openContainers(context, {
    rest: 'yours/db',
    world: {
      reads: {
        [DB]: inspected(mine()[2], { checkpointed }), '/api/1/containers/mine/checkpoints': files, '/api/1/tasks/7': end,
      },
      runs: { 'containers.restore': started, 'containers.restore-file': started, ...runs },
    },
  });
  await world.press(buttonOf(world.view.main, 'Restore…'));
  return world;
}

test('a checkpoint keeps the container running unless told otherwise, and sends only what is chosen', async (context) => {
  const world = await openWeb(context);
  const dialog = world.dialog();
  assert.equal(boxOf(dialog, 'Keep it running').checked, true);
  assert.equal(boxOf(dialog, 'Save to a file').checked, false);
  assert.match(dialog.textContent, /holds the container's memory, including any passwords in it\. Only you can read it\./);
  assert.match(dialog.textContent, /\/shared\/checkpoints/);
  await world.submit(dialog);
  assert.deepEqual(world.argsOf('containers-machine.checkpoint'), [{ name: 'blog-web-1', leave_running: true }]);
  assert.equal(world.dialog(), undefined);
  assert.match(world.notices[0][0], /^blog-web-1 was checkpointed\./);
});

test('a checkpoint to a file says where it went', async (context) => {
  const world = await openWeb(context, { end: task('done', ['Saved to /shared/checkpoints/blog-web-1.tar.gz']) });
  boxOf(world.dialog(), 'Keep it running').checked = false;
  boxOf(world.dialog(), 'Save to a file').checked = true;
  boxOf(world.dialog(), 'Include open connections').checked = true;
  await world.submit();
  assert.deepEqual(world.argsOf('containers-machine.checkpoint'), [{ name: 'blog-web-1', tcp_established: true, to_file: true }]);
  assert.match(world.notices[0][0], /Saved to \/shared\/checkpoints\/blog-web-1\.tar\.gz/);
});

test('a checkpoint that fails leaves the dialog open with the command\'s words', async (context) => {
  const world = await openWeb(context, { end: task('failed', ['The kernel cannot do this (CTR-108)']) });
  await world.submit();
  assert.ok(world.dialog());
  assert.match(world.dialog().textContent, /The kernel cannot do this/);
  assert.equal(world.notices.length, 0);
});

test('a stopped container with a checkpoint is restored from it', async (context) => {
  const world = await openDb(context);
  assert.equal(boxOf(world.dialog(), 'db\'s last checkpoint').checked, true);
  assert.equal(world.dialog().querySelector('.ct-file-fields').hidden, true);
  assert.match(world.dialog().textContent, /volume .* has to be removed first/);
  assert.match(world.dialog().textContent, /Restore only files you trust/);
  await world.submit();
  assert.deepEqual(world.argsOf('containers.restore'), [{ name: 'db' }]);
  assert.equal(world.dialog(), undefined);
});

test('a file is chosen by its name, with its size and time, and may give a new name', async (context) => {
  const world = await openDb(context, { checkpointed: false });
  const dialog = world.dialog();
  assert.equal(boxOf(dialog, 'db\'s last checkpoint'), undefined);
  assert.equal(dialog.querySelector('.ct-file-fields').hidden, false);
  assert.match(dialog.querySelector('option').textContent, /^web-20261113-221003\.tar\.gz · 48 MB · /);
  dialog.querySelector('input[type="text"]').value = ' web2 ';
  await world.submit(dialog);
  assert.deepEqual(world.argsOf('containers.restore-file'), [{ file: 'web-20261113-221003.tar.gz', name: 'web2' }]);
});

test('with no file there is nothing to send, and the dialog says where to put one', async (context) => {
  const world = await openDb(context, { files: [], checkpointed: false });
  assert.match(world.dialog().textContent, /There is no checkpoint file in the checkpoints folder in your home\./);
  await world.submit();
  assert.equal(world.ran.length, 0);
  assert.ok(world.dialog());
});

test('a refusal for a volume in the way says what to do about it, and that its data goes with it', async (context) => {
  const line = 'containers: the volume db_data exists already, and the file has a db_data of its own (CTR-106)';
  const world = await openDb(context, { end: task('failed', [line]) });
  await world.submit();
  assert.ok(world.dialog());
  assert.match(world.dialog().textContent, /The volume db_data is still here, and.*Its data is deleted with it/);
});

test('a refusal for a name that is taken never says to delete a volume', async (context) => {
  const line = 'containers: creating container storage: the container name "db" is already in use by 0123 (CTR-106)';
  const world = await openDb(context, { end: task('failed', [line]) });
  await world.submit();
  assert.match(world.dialog().textContent, /db is still here: give a new name, or remove it first\./);
  assert.doesNotMatch(world.dialog().textContent, /Volumes page/);
});
