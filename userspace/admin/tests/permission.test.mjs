// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The permission dialog (ADR 1430): its words, the proof it sends with each
// way of proving, what it does with a refusal, and that what the server
// sends stays text. The server is a fetch of the test's own.

import assert from 'node:assert/strict';
import test from 'node:test';

import { askPermission } from '../permission.js';
import { usePage } from './fake-dom.mjs';

const settle = async () => {
  for (let at = 0; at < 20; at += 1) await new Promise((resolve) => setImmediate(resolve));
};

const WORDS = {
  id: 'io.podman.podman', name: 'Podman', version: '6.2.1', permission: 'runs-with-your-access',
  asks_to: 'run with everything you can reach, without a sandbox', warning: true, catalog: 'dukovo', publisher: 'The Podman project', key: 'RWQ', own: false, list: 'aa11',
};

/** Opens the question on a fresh page; `answer(path, body)` gives `[status, body]`. */
async function open(context, { whose = 'mine', kinds = [], words = WORDS, answer } = {}) {
  const page = usePage(context);
  const sent = [];
  context.mock.method(globalThis, 'fetch', async (path, { body }) => {
    const given = JSON.parse(body);
    sent.push([path, given]);
    const [status, reply] = answer?.(path, given) ?? (path.endsWith('/question') ? [200, words] : [200, { allowed: true }]);
    return new Response(JSON.stringify(reply), { status });
  });
  const controller = new AbortController();
  context.after(() => controller.abort());
  const view = { session: { name: 'alice', host: 'duke-nas', admin: true, kinds }, signal: controller.signal };
  const asked = askPermission(view, { whose, id: 'io.podman.podman', permission: 'runs-with-your-access', name: 'Podman' });
  await settle();
  const dialog = () => page.document.body.querySelector('dialog');
  const button = (label) => dialog().querySelectorAll('button').find((one) => one.textContent === label);
  return {
    ...page, asked, sent, dialog, button, controller,
    input: () => dialog().querySelector('input'),
    submit: async () => {
      dialog().querySelector('form').fire('submit');
      await settle();
    },
  };
}

const answers = (sent) => sent.filter(([path]) => path === '/api/1/permissions/answer').map(([, body]) => body);

test('the question says who asks for what, for whom and for how long, and the password field has focus', async (context) => {
  const q = await open(context);
  const text = q.dialog().textContent;
  assert.equal(q.dialog().querySelector('h2').textContent, 'Let Podman run with your access?');
  for (const words of [
    'Podman (io.podman.podman) asks to: run with everything you can reach, without a sandbox',
    'It can then read and change everything your account can: your files, your settings and your other apps\' data.',
    'alice, on duke-nas', 'The Podman project, in Dukovo\'s catalog', 'Until you take it away on Podman\'s page',
    'Your password, to show that it is you', 'This answers only this question. It does not unlock the console.',
  ]) assert.ok(text.includes(words), words);
  assert.equal(q.document.activeElement, q.input());
  assert.deepEqual(q.dialog().querySelectorAll('.dialog-foot button').map((one) => one.textContent), ['Cancel', 'Allow']);
  q.button('Cancel').click();
  assert.equal(await q.asked, false);
  assert.equal(q.dialog(), null);
  assert.deepEqual(answers(q.sent), []);
});

test('the machine\'s question is about root, and an app from no catalog or of one account says so', async (context) => {
  const q = await open(context, { whose: 'machine', words: { ...WORDS, catalog: null, own: true } });
  assert.equal(q.dialog().querySelector('h2').textContent, 'Let Podman run with the machine\'s access?');
  const text = q.dialog().textContent;
  assert.ok(text.includes('read and change everything on duke-nas.'));
  assert.ok(text.includes('root, for the machine\'s containers'));
  assert.ok(text.includes('did not come from a catalog'));
  assert.ok(text.includes('installed for your account alone'));
  assert.ok(text.includes('A key that is in no catalog: RWQ'));
});

test('a password is sent with the list that was read, and a yes closes the dialog', async (context) => {
  const q = await open(context);
  q.input().value = 'open sesame';
  await q.submit();
  assert.deepEqual(answers(q.sent), [{
    whose: 'mine', id: 'io.podman.podman', permission: 'runs-with-your-access', list: 'aa11', proof: { kind: 'password', password: 'open sesame' },
  }]);
  assert.equal(await q.asked, true);
});

test('an account with an app is asked its code first, and may use the password instead', async (context) => {
  const q = await open(context, { kinds: ['app'] });
  q.input().value = '123 456';
  await q.submit();
  assert.deepEqual(answers(q.sent)[0].proof, { kind: 'code', code: '123456' });
});

test('a passkey is offered first, signs this question alone, and Cancel ends its prompt', async (context) => {
  const was = { window: globalThis.window, key: globalThis.PublicKeyCredential, location: globalThis.location };
  globalThis.location = { hostname: 'duke-nas.example' };
  let signal = null;
  globalThis.window = { isSecureContext: true, PublicKeyCredential: {} };
  globalThis.PublicKeyCredential = { parseRequestOptionsFromJSON: (options) => options };
  context.after(() => { globalThis.window = was.window; globalThis.PublicKeyCredential = was.key; globalThis.location = was.location; });
  const q = await open(context, {
    kinds: ['passkey'],
    answer: (path) => (path.endsWith('/options') ? [200, { publicKey: { challenge: 'AAAA' } }] : undefined),
  });
  assert.equal(q.input(), null);
  globalThis.navigator.credentials = { get: (options) => { signal = options.signal; return new Promise(() => {}); } };
  q.submit();
  await settle();
  assert.deepEqual(q.sent.at(-1), ['/api/1/permissions/passkey/options', {
    whose: 'mine', id: 'io.podman.podman', permission: 'runs-with-your-access', list: 'aa11',
  }]);
  q.button('Cancel').click();
  assert.equal(signal.aborted, true);
  assert.equal(await q.asked, false);
  assert.deepEqual(answers(q.sent), []);
});

test('a wrong password is said in the dialog, which stays open', async (context) => {
  const q = await open(context, {
    answer: (path) => (path.endsWith('/answer') ? [403, { error: { title: 'That is not your password', detail: '' } }] : undefined),
  });
  q.input().value = 'no';
  await q.submit();
  assert.ok(q.dialog().querySelector('#permission-error').textContent.includes('That is not your password.'));
  assert.equal(q.input().getAttribute('aria-invalid'), 'true');
});

test('a list that changed is said, and the next press reads the words again and answers nothing', async (context) => {
  let list = 'aa11';
  const q = await open(context, {
    answer: (path) => {
      if (path.endsWith('/question')) return [200, { ...WORDS, list }];
      list = 'bb22';
      return [422, { error: { title: 'The command failed', detail: 'io.podman.podman changed since you were asked: read the question again' } }];
    },
  });
  q.input().value = 'pw';
  await q.submit();
  assert.ok(q.dialog().textContent.includes('changed since you were asked'));
  assert.ok(q.button('Read the question again'));
  await q.submit();
  assert.equal(answers(q.sent).length, 1);
  assert.ok(q.button('Allow'));
  q.input().value = 'pw';
  await q.submit();
  assert.equal(answers(q.sent)[1].list, 'bb22');
});

test('markup in an app\'s name stays text', async (context) => {
  const q = await open(context, { words: { ...WORDS, name: '<img src=x onerror=alert(1)>' } });
  assert.equal(q.dialog().querySelector('img'), null);
  assert.ok(q.dialog().textContent.includes('<img src=x onerror=alert(1)> (io.podman.podman) asks to:'));
});
