// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// An account's picture (ADR 1127) on the Accounts pages: the avatars that ask
// for it, the section "Picture" that sets and removes it, what is checked of
// a file before it is sent, and what is sent: admind's picture route, with the
// file in base64.

import assert from 'node:assert/strict';
import test from 'node:test';

import { shown } from './accounts-fixtures.mjs';
import {
  control, openAccounts, refusal, settle,
} from './accounts-view.mjs';
import { PICTURE_MAX, base64Of, pictureProblem, pictureRoute } from '../pages/accounts/picture-model.js';

/** The first bytes of a PNG file. */
const PNG = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a];

/** A file as the browser gives it: what the page reads of it. */
const file = (bytes, more = {}) => ({
  name: 'me.png',
  type: 'image/png',
  size: bytes.length,
  arrayBuffer: async () => Uint8Array.from(bytes).buffer,
  ...more,
});

/** Chooses `chosen` in the picture section of `app`. */
async function choose(app, chosen) {
  const input = control(app.view.main.querySelector('#picture'), 'picture-file');
  input.files = [chosen];
  input.fire('change');
  await settle();
}

const sectionOf = (app) => app.view.main.querySelector('#picture');

// ---- the model --------------------------------------------------------------------------

test('a picture is a PNG or a JPEG file of at most 512 KiB, which is not empty', () => {
  assert.equal(PICTURE_MAX, 524_288);
  assert.equal(pictureProblem({ type: 'image/png', size: 1 }), '');
  assert.equal(pictureProblem({ type: 'image/jpeg', size: PICTURE_MAX }), '');
  assert.equal(pictureProblem({ type: 'image/jpeg', size: PICTURE_MAX + 1 }), 'A picture is at most 512 KiB. Choose a smaller one.');
  assert.equal(pictureProblem({ type: 'image/png', size: 0 }), 'That file is empty. Choose another.');
  for (const type of ['image/gif', 'image/svg+xml', 'text/plain', '']) {
    assert.equal(pictureProblem({ type, size: 10 }), 'A picture is a PNG or a JPEG file. Choose another.', type);
  }
});

test('the bytes go in base64, a large file as well as a small one', () => {
  assert.equal(base64Of(Uint8Array.from(PNG)), 'iVBORw0KGgo=');
  assert.equal(base64Of(new Uint8Array(0)), '');
  const large = new Uint8Array(PICTURE_MAX).fill(7);
  assert.equal(Buffer.from(base64Of(large), 'base64').equals(Buffer.from(large)), true);
});

test('the route is the account\'s own address, and removing it is under it', () => {
  assert.equal(pictureRoute('chase'), '/api/1/accounts/chase/picture');
  assert.equal(pictureRoute('a b', '/remove'), '/api/1/accounts/a%20b/picture/remove');
});

// ---- the section ------------------------------------------------------------------------

test('Your account has the Picture, which sends the file in base64 to the route of the person\'s own account', async (context) => {
  const app = await openAccounts(context, { route: 'account' });
  assert.ok(sectionOf(app).textContent.includes('Your picture is shown on the sign-in screen and beside your name.'));
  assert.ok(sectionOf(app).textContent.includes('A PNG or a JPEG file of at most 512 KiB.'));
  await choose(app, file(PNG));
  assert.deepEqual(app.posts, [['/api/1/accounts/chase/picture', { picture: 'iVBORw0KGgo=' }]]);
  assert.deepEqual(app.notices.map((one) => one[0]), ['Your picture is set.']);
});

test('an unlocked administrator sets another account\'s picture, and the account is read again', async (context) => {
  const app = await openAccounts(context, { rest: 'sam', unlocked: true });
  assert.ok(sectionOf(app).textContent.includes('sam\'s picture is shown on the sign-in screen'));
  const before = app.calls.filter((path) => path === '/api/1/accounts/sam').length;
  await choose(app, file(PNG, { type: 'image/jpeg', name: 'me.jpg' }));
  assert.deepEqual(app.posts.map((post) => post[0]), ['/api/1/accounts/sam/picture']);
  assert.equal(app.calls.filter((path) => path === '/api/1/accounts/sam').length, before + 1);
});

test('a file that is no PNG or JPEG, or is too large, is refused in the page and nothing is sent', async (context) => {
  const app = await openAccounts(context, { route: 'account' });
  await choose(app, file(PNG, { type: 'image/gif' }));
  assert.ok(sectionOf(app).textContent.includes('A picture is a PNG or a JPEG file. Choose another.'));
  await choose(app, file(PNG, { size: PICTURE_MAX + 1 }));
  assert.ok(sectionOf(app).textContent.includes('A picture is at most 512 KiB. Choose a smaller one.'));
  assert.deepEqual(app.posts, []);
});

test('a refusal of the command is shown under the button and the notice does not say it was set', async (context) => {
  const refused = refusal('ACC-109', 'A picture is a PNG or a JPEG file', 400);
  const app = await openAccounts(context, { route: 'account', world: { posts: { '/api/1/accounts/chase/picture': refused } } });
  await choose(app, file(PNG));
  assert.equal(app.problems[0][0], refused);
  assert.deepEqual(app.notices, []);
});

test('Remove the picture asks the route for it, and is not offered to an account that has none', async (context) => {
  const app = await openAccounts(context, { route: 'account' });
  control(sectionOf(app), 'picture-remove').click();
  await settle();
  assert.deepEqual(app.posts, [['/api/1/accounts/chase/picture/remove', {}]]);
  assert.deepEqual(app.notices.map((one) => one[0]), ['Your picture is removed.']);
  const none = await openAccounts(context, { route: 'account', world: { reads: { '/api/1/account/show': { ...shown('chase'), account: { ...shown('chase').account, picture: false } } } } });
  assert.equal(control(sectionOf(none), 'picture-remove'), null);
});

// ---- the avatars ------------------------------------------------------------------------

/** The pictures the page asks for: the addresses of its images. */
const imagesOf = (app) => app.view.main.querySelectorAll('img').map((one) => one.getAttribute('src').split('?')[0]);

test('the list asks for the pictures of every account to an administrator and for the person\'s own to a reader', async (context) => {
  const admin = await openAccounts(context, { unlocked: true });
  assert.deepEqual(imagesOf(admin), ['chase', 'alice', 'sam', 'backup', 'old'].map((name) => `/api/1/accounts/${name}/picture`));
  const reader = await openAccounts(context, { session: { name: 'sam', admin: false } });
  assert.deepEqual(imagesOf(reader), ['/api/1/accounts/sam/picture']);
});

test('an account that user list says has no picture is not asked for one', async (context) => {
  const people = (await import('./accounts-fixtures.mjs')).people().map((one) => (one.name === 'sam' ? { ...one, picture: false } : one));
  const app = await openAccounts(context, { unlocked: true, world: { reads: { '/api/1/accounts/list/all': people } } });
  assert.ok(!imagesOf(app).includes('/api/1/accounts/sam/picture'));
});

test('a picture covers the letter once it has loaded, and an account with none keeps its letter', async (context) => {
  const app = await openAccounts(context, { route: 'account' });
  const [image] = app.view.main.querySelectorAll('img');
  const mark = image.parent;
  assert.equal(image.hasAttribute('hidden'), true);
  image.fire('load');
  assert.equal(image.hasAttribute('hidden'), false);
  assert.ok(mark.classList.contains('has-picture'));
  const missing = await openAccounts(context, { route: 'account' });
  const [gone] = missing.view.main.querySelectorAll('img');
  const letter = gone.parent;
  gone.fire('error');
  assert.equal(letter.querySelectorAll('img').length, 0);
  assert.ok(!letter.classList.contains('has-picture'));
  assert.equal(letter.textContent, 'C');
});
