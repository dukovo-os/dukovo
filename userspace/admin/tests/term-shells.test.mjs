// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// Shells in containers and devboxes on the Terminal page (ADR 1151): opening
// one from the address, what a split and a new tab open, and the pane whose
// shell ended.

import assert from 'node:assert/strict';
import test from 'node:test';

import { setUnlockSeconds } from '../unlock.js';
import { settle } from './databases-view.mjs';
import { usePage } from './fake-dom.mjs';

const WEB = { container: { owner: 'mine', name: 'web' } };

/** A stand-in for admind's terminals: a POST opens a pane that runs what was asked. */
function server() {
  const state = { terminals: [], posts: [], next: 1 };
  const paneFor = (body) => {
    state.next += 1;
    return {
      id: state.next, admin: false, cols: 80, rows: 24, container: body.container ?? null, devbox: body.devbox ?? null,
    };
  };
  state.fetch = async (path, options) => {
    const body = options.body ? JSON.parse(options.body) : null;
    let answer = { terminals: state.terminals };
    if (options.method === 'POST') {
      state.posts.push([path, body]);
      const found = /^\/api\/1\/terminals\/(\d+)\/panes$/.exec(path);
      let terminal = found && state.terminals.find((one) => one.id === Number(found[1]));
      if (!terminal) {
        state.next += 1;
        terminal = {
          id: state.next, name: 'alice@duke-nas', used: 0, layout: 'one', sizes: [], panes: [],
        };
        state.terminals = [...state.terminals, terminal];
      }
      terminal.panes = [...terminal.panes, paneFor(body)];
      if (body.layout) terminal.layout = body.layout;
      answer = { terminal };
    }
    return { ok: true, status: 200, headers: new Headers(), json: async () => structuredClone(answer) };
  };
  return state;
}

/** A browser with the Terminal's needs, and the server behind `fetch`. */
function world(context) {
  const page = usePage(context);
  page.document.createTextNode = (text) => text;
  page.document.visibilityState = 'visible';
  const admind = server();
  const replaced = [];
  const names = {
    fetch: admind.fetch,
    WebSocket: class { send() {} close() {} },
    location: { protocol: 'https:', host: 'duke-nas' },
    history: { replaceState: (_, __, to) => replaced.push(to) },
    matchMedia: () => ({ matches: false, addEventListener() {}, removeEventListener() {} }),
    ResizeObserver: class { observe() {} disconnect() {} },
    requestAnimationFrame: () => 0,
    getComputedStyle: () => ({}),
  };
  const saved = Object.fromEntries(Object.keys(names).map((name) => [name, Object.getOwnPropertyDescriptor(globalThis, name)]));
  for (const [name, value] of Object.entries(names)) Object.defineProperty(globalThis, name, { value, configurable: true, writable: true });
  context.after(() => {
    setUnlockSeconds(null);
    for (const [name, was] of Object.entries(saved)) {
      if (was) Object.defineProperty(globalThis, name, was);
      else delete globalThis[name];
    }
  });
  return { ...page, admind, replaced };
}

/** A workspace with no page under it, which opens and splits as with one. */
async function workspace(context) {
  const made = world(context);
  const { Workspace } = await import('../pages/terminal/workspace.js');
  const ws = new Workspace({ csrf: 'token', admin: true });
  context.after(() => {
    clearTimeout(ws.refreshing);
    ws.dispose();
  });
  return { ...made, ws };
}

const focused = (ws) => ws.panes.get(ws.focused);

test('a tab with a shell in a container sends the container; a new tab is the person\'s own shell', async (context) => {
  const { ws, admind } = await workspace(context);
  assert.equal(await ws.newTerminal({ target: WEB }), true);
  assert.deepEqual(admind.posts[0][1].container, { owner: 'mine', name: 'web' });
  assert.equal(admind.posts[0][1].admin, false);
  assert.deepEqual(focused(ws).target, WEB);
  focused(ws).label({ title: 'alice@duke-nas', index: 0, count: 1 });
  assert.equal(focused(ws).name.textContent, 'web · 1');
  await ws.newTerminal();
  assert.ok(!('container' in admind.posts[1][1]) && !('devbox' in admind.posts[1][1]));
});

test('splitting a pane in a devbox opens the devbox\'s shell', async (context) => {
  const { ws, admind } = await workspace(context);
  await ws.newTerminal({ target: { devbox: 'work' } });
  await ws.split('right');
  const [path, body] = admind.posts[1];
  assert.match(path, /\/panes$/);
  assert.equal(body.devbox, 'work');
  assert.equal(body.layout, 'columns');
});

test('a shell that ends stays, says so, and is opened again in place of the pane', async (context) => {
  const { ws, admind } = await workspace(context);
  await ws.newTerminal({ target: WEB });
  const pane = focused(ws);
  // admind forgets the pane, and with it the terminal, as it tells of its end.
  admind.terminals = [];
  ws.paneEnded(pane, { why: 'exited', status: 0 });
  assert.equal(pane.ended, true);
  await settle();
  assert.match(pane.note.textContent, /^The shell in web ended/);
  await ws.refresh();
  assert.ok(ws.panes.has(pane.id), 'it is kept to be read');
  pane.note.querySelector('button').click();
  await settle();
  assert.deepEqual(admind.posts.at(-1)[1].container, WEB.container);
  assert.ok(!ws.panes.has(pane.id));
  assert.equal(ws.terminals.length, 1);
});

test('a shell that ends beside others is opened again in the same tab', async (context) => {
  const { ws, admind } = await workspace(context);
  await ws.newTerminal({ target: WEB });
  await ws.split('right');
  const pane = focused(ws);
  const [terminal] = admind.terminals;
  terminal.panes = terminal.panes.filter((one) => one.id !== pane.id);
  ws.paneEnded(pane, { why: 'exited' });
  await ws.refresh();
  await settle();
  pane.note.querySelector('button').click();
  await settle();
  assert.match(admind.posts.at(-1)[0], new RegExp(`/${terminal.id}/panes$`));
  assert.equal(admind.terminals.length, 1);
  assert.ok(!ws.panes.has(pane.id));
});

test('the person\'s own shell that ends closes at once, as before', async (context) => {
  const { ws, admind } = await workspace(context);
  await ws.newTerminal();
  const pane = focused(ws);
  admind.terminals = [];
  ws.paneEnded(pane, { why: 'exited' });
  await ws.refresh();
  assert.ok(!ws.panes.has(pane.id));
});

test('the address opens the shell once and is left clean', async (context) => {
  const { admind, replaced, document } = world(context);
  // The page keeps the workspace for a while after it is left.
  context.mock.timers.enable({ apis: ['setTimeout'] });
  setUnlockSeconds(900);
  const { show } = await import('../pages/terminal/page.js');
  const controller = new AbortController();
  const main = document.createElement('div');
  document.body.append(main);
  await show({
    rest: '', main, signal: controller.signal, session: { csrf: 'token', admin: true }, prefs: { terminal: {}, motion: 'normal' }, query: new URLSearchParams('container=machine:web'), head() {}, onPrefs: () => () => {}, problem: (error) => assert.fail(error), notice() {}, go() {},
  });
  await settle();
  controller.abort();
  context.mock.timers.tick(60_000);
  assert.deepEqual(replaced, ['/terminal']);
  assert.equal(admind.posts.length, 1);
  assert.deepEqual(admind.posts[0][1].container, { owner: 'machine', name: 'web' });
});
