// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The Networking page opened on a fake document, with a view that answers its
// reads from networking-fixtures.mjs and keeps what it was asked to run. Not
// a test itself, and never installed.

import { ApiError } from '../api.js';
import { setUnlockSeconds } from '../unlock.js';
import { usePage } from './fake-dom.mjs';
import {
  bonds, history, optics, ports, usage,
} from './networking-fixtures.mjs';

export const settle = async () => {
  for (let at = 0; at < 40; at += 1) await new Promise((resolve) => setImmediate(resolve));
};

const reads = () => ({
  '/api/1/network': { cards: [] },
  '/api/1/network/connections': [],
  '/api/1/network/ports': ports(),
  '/api/1/network/bonds': bonds(),
  '/api/1/network/optics': optics(),
  '/api/1/network/optics-history': history(),
  '/api/1/metrics/usage/24h': usage(),
  '/api/1/metrics/usage/1h': [],
  '/api/1/services': { services: [], trials: [], undone: [] },
  '/api/1/changes?limit=100': { changes: [] },
  '/api/1/console/fresh/network': { fresh: true },
});

/** Opens the page; `runs` collects `[action, args]` of each change. */
export async function openNetworking(context, { admin = true, unlocked = true, reads: replaced = {} } = {}) {
  const page = usePage(context);
  const create = page.document.createElement;
  page.document.createElement = (tag) => Object.assign(create(tag), { dataset: {} });
  setUnlockSeconds(admin && unlocked ? 600 : null);
  const was = globalThis.MutationObserver;
  globalThis.MutationObserver = class { observe() {} disconnect() {} };
  globalThis.matchMedia = () => ({ matches: false });
  globalThis.location = {
    pathname: '/networking', search: '', hash: '', hostname: 'duke',
  };
  globalThis.history = { state: null, replaceState() {} };
  const controller = new AbortController();
  context.after(() => {
    controller.abort();
    setUnlockSeconds(null);
    globalThis.MutationObserver = was;
    delete globalThis.matchMedia;
    delete globalThis.location;
    delete globalThis.history;
  });
  const answers = { ...reads(), ...replaced };
  const runs = [];
  const heads = [];
  const timers = [];
  const view = {
    main: page.document.createElement('main'),
    slot: page.document.createElement('div'),
    signal: controller.signal,
    session: {
      name: 'alice', admin, terminal: true, kinds: [], host: 'duke-nas',
    },
    host: 'duke-nas',
    time: { clock: () => '14:07', when: (at) => `day ${at}` },
    path: '/networking',
    rest: '',
    query: new URLSearchParams(),
    prefs: { commands: 'hidden' },
    head: (options) => {
      heads.push(options);
      page.document.body.append(...(options.buttons ?? []));
    },
    on: () => {},
    onPrefs: () => {},
    every: (ms, fn) => timers.push([ms, fn]),
    notice: () => {},
    problem: (error, { slot } = {}) => slot?.append(page.document.createElement('p')),
    api: {
      get: async (path) => {
        const value = typeof answers[path] === 'function' ? answers[path]() : answers[path];
        if (value === undefined) {
          throw new ApiError({
            id: 'ADM-404', title: `no answer for ${path}`, detail: '', fix: '', status: 404,
          });
        }
        return value;
      },
      run: async (action, args, { where } = {}) => {
        runs.push([action, args]);
        if (answers[action] !== undefined) {
          view.problem(answers[action], where);
          return { ok: false };
        }
        return { ok: true, result: {} };
      },
      panel: () => page.document.createElement('div'),
    },
  };
  page.document.body.append(view.main, view.slot);
  const { show } = await import('../pages/networking/page.js');
  await show(view);
  await settle();
  return {
    ...page,
    view,
    runs,
    heads,
    /** Lets the time between two reads of `ms` pass. */
    tick: async (ms) => {
      for (const [every, fn] of timers) if (every === ms) await fn();
      await settle();
    },
    /** The section whose heading has the id `id`. */
    section: (id) => view.main.querySelector(`section[aria-labelledby="${id}"]`),
    /** The button with the words `words`, the first under `root`. */
    button: (words, root = page.document.body) => root.querySelectorAll('button').find((one) => one.textContent === words),
  };
}
