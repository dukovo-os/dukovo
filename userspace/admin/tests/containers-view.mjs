// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// A view that answers as admind does for the Containers pages: what each read
// gives, what each action answers, the follows, which a test feeds, and a
// record of what was asked. Not a test itself, and never installed.

import { ApiError } from '../api.js';
import { errorView } from '../lib/problem.js';
import { setUnlockSeconds } from '../unlock.js';
import {
  firewall, machine, mine, services,
} from './containers-fixtures.mjs';
import { usePage } from './fake-dom.mjs';
import { heldToSchema } from './schemas.mjs';
import { NOW, time } from './snapshots-fixtures.mjs';

export { NOW };

/** Lets what waits on a promise, an import or a stream run. */
export const settle = async () => {
  for (let at = 0; at < 60; at += 1) await new Promise((resolve) => setImmediate(resolve));
};

/** An admind refusal, as `api.js` raises it. */
export const refusal = (id, title, status = 422, more = {}) => new ApiError({
  id, title, detail: '', fix: '', status, ...more,
});

/** The button of `root` that says `words`, or has them as its name. */
export const buttonOf = (root, words) => root.querySelectorAll('button')
  .find((one) => one.textContent.trim() === words || one.getAttribute('aria-label') === words);

/** The link of `root` that says `words`. */
export const linkOf = (root, words) => root.querySelectorAll('a').find((one) => one.textContent.trim() === words);

/** The checkbox or radio of `root` whose label says `words`. */
export const boxOf = (root, words) => root.querySelectorAll('label').find((one) => one.textContent.trim() === words)?.querySelector('input');

/** The dialogs open on `document`. */
export const dialogsOf = (document) => document.body.querySelectorAll('dialog').filter((dialog) => dialog.open);

/** A follow that the test writes to: `send(type, data)` and `end(why)`. */
function makeFeed(path, signal) {
  let feed;
  const body = new ReadableStream({ start(controller) { feed = controller; } });
  const encoder = new TextEncoder();
  const found = {
    path,
    signal,
    closed: false,
    /** Writes `text`, events as they go over the wire, in one piece. */
    async raw(text) {
      feed.enqueue(encoder.encode(text));
      await settle();
    },
    async send(type, data) {
      feed.enqueue(encoder.encode(`event: ${type}\ndata: ${JSON.stringify(data)}\n\n`));
      await settle();
    },
    end(why) {
      return found.send('ended', { why });
    },
  };
  signal.addEventListener('abort', () => {
    found.closed = true;
    try {
      feed.close();
    } catch {
      // Closed already.
    }
  });
  return { found, response: new Response(body, { headers: { 'Content-Type': 'text/event-stream' } }) };
}

/**
 * Opens the Containers page for `rest` and `query` on a fresh document.
 * `session` is who looks and `unlocked` whether the console is unlocked;
 * `world.reads` replaces what `GET` answers (a value, a function of the path,
 * or an error to raise) and `world.runs` what an action answers
 * (`{ok, result, task}`, a function of `(args, options)`, or an error).
 */
export async function openContainers(context, {
  rest = '', query = '', session = {}, unlocked = true, world = {}, prefs = {},
} = {}) {
  const controller = new AbortController();
  // Registered before the page's own, so that the follows are closed while
  // there is still a document.
  let restore = () => {};
  context.after(async () => {
    controller.abort();
    await settle();
    restore();
  });
  const page = usePage(context);
  context.mock.method(Date, 'now', () => NOW * 1000);
  // The fake document keeps no listeners of its own; a tab that is seen again is one the pages wait for.
  const onSeen = new Set();
  page.document.addEventListener = (type, listener) => type === 'visibilitychange' && onSeen.add(listener);
  page.document.removeEventListener = (type, listener) => onSeen.delete(listener);
  const before = { observer: globalThis.MutationObserver, history: globalThis.history, fetch: globalThis.fetch };
  globalThis.MutationObserver = class { observe() {} disconnect() {} };
  const addresses = [];
  globalThis.history = { state: null, replaceState: (state, title, address) => addresses.push(address) };
  const follows = [];
  globalThis.fetch = async (path, options) => {
    const { found, response } = makeFeed(path, options.signal);
    follows.push(found);
    return response;
  };
  setUnlockSeconds(unlocked ? 900 : null);
  restore = () => {
    setUnlockSeconds(null);
    globalThis.MutationObserver = before.observer;
    globalThis.history = before.history;
    globalThis.fetch = before.fetch;
  };

  const reads = {
    '/api/1/containers/mine': mine(),
    '/api/1/containers/machine': machine(),
    '/api/1/services': services(),
    '/api/1/firewall': firewall(),
    ...world.reads,
  };
  const calls = [];
  const posts = [];
  const ran = [];
  const problems = [];
  const notices = [];
  const went = [];
  const listeners = [];
  const timers = [];
  const cx = { path: `/containers/${rest}`, time: { full: () => 'now' }, hasPage: () => false };

  const view = {
    main: page.document.createElement('div'),
    slot: page.document.createElement('div'),
    signal: controller.signal,
    session: {
      name: 'alice', admin: true, terminal: true, ...session,
    },
    rest,
    path: `/containers/${rest}`,
    query: new URLSearchParams(query),
    host: 'duke-nas',
    time,
    prefs: { commands: 'hidden', ...prefs },
    head: (options) => { view.headed = options; },
    onPrefs: () => {},
    on: (event, listener) => {
      listeners.push([event, listener]);
      return () => {};
    },
    every: (ms, fn) => {
      timers.push([ms, fn]);
      return () => {};
    },
    go: (path) => went.push(path),
    notice: (words, options) => {
      notices.push([words, options]);
      return () => {};
    },
    problem: (error, where = {}) => {
      problems.push([error, where]);
      errorView(error, where, cx, where.slot ?? view.slot);
    },
    openTask: () => {},
    api: {
      get: async (path) => {
        calls.push(path);
        const value = reads[path];
        if (value === undefined) throw refusal('ADM-123', 'The command failed');
        const answer = typeof value === 'function' ? value(path) : value;
        if (answer instanceof Error) throw answer;
        return answer;
      },
      post: async (path, body) => {
        posts.push([path, body]);
        return {};
      },
      run: async (action, args, options = {}) => {
        heldToSchema(action, args);
        ran.push([action, args, options]);
        const way = world.runs?.[action];
        const value = typeof way === 'function' ? await way(args, options) : way;
        if (value instanceof Error) {
          view.problem(value, options.where ?? {});
          return { ok: false, error: value };
        }
        return value ?? { ok: true, result: { done: true, changed: true } };
      },
      panel: (action, args) => {
        heldToSchema(action, args);
        const element = page.document.createElement('div');
        element.setAttribute('data-panel', action);
        element.textContent = JSON.stringify(args);
        return element;
      },
      inline: (action, args) => {
        const element = page.document.createElement('span');
        element.setAttribute('data-inline', action);
        element.setAttribute('data-args', JSON.stringify(args));
        return element;
      },
    },
  };
  page.document.body.append(view.slot, view.main);

  const opened = {
    ...page, view, reads, calls, posts, ran, problems, notices, went, follows, addresses, listeners, timers,
    /** The follow that is open, the last begun for `owner`. */
    follow: (owner = 'machine') => follows.filter((one) => !one.closed && one.path.includes(`owner=${owner}`)).at(-1),
    /** The hidden tab is looked at again. */
    shown: async () => {
      page.document.visibilityState = 'visible';
      for (const listener of onSeen) listener();
      await settle();
    },
    /** Tells the page of the shell's event `event`. */
    emit: async (event, data) => {
      listeners.filter(([name]) => name === event).forEach(([, listener]) => listener(data));
      await settle();
    },
    /** What was run of `action`, as their arguments. */
    argsOf: (action) => ran.filter((call) => call[0] === action).map(([, args]) => args),
    dialog: () => dialogsOf(page.document)[0],
    press: async (node) => {
      node.click();
      await settle();
    },
    submit: async (dialog = dialogsOf(page.document)[0]) => {
      dialog.querySelector('form').fire('submit');
      await settle();
    },
    leave: () => controller.abort(),
  };
  const { show } = await import('../pages/containers/page.js');
  await show(view);
  await settle();
  return opened;
}
