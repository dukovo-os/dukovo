// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// A view that answers as admind does for the Server page: what each read
// gives (the series by their names), what each action answers, and a record
// of what was asked, so that a test can press a button and see which call it
// made. Every action is held to the input schema admind's registry gives it,
// so a page that sends what admind would refuse fails its test. Not a test
// itself, and never installed.

import assert from 'node:assert/strict';
import { checkArgs, formFor } from '../lib/schema-model.js';
import { setUnlockSeconds } from '../unlock.js';
import { usePage } from './fake-dom.mjs';
import { settle, refusal } from './hardware-view.mjs';
import {
  bmc, firmware, fru, NOW, powerRead, r740, series, time, users,
} from './server-fixtures.mjs';
import { inputSchemas } from './registry.mjs';

export { buttonOf, refusal, settle } from './hardware-view.mjs';

const SERIES = '/api/1/metrics/series';

/** The input schema of each action, from admind's registry. */
const SCHEMAS = inputSchemas();

/** Fails the test unless `args` are what admind takes for `action`. */
function heldToSchema(action, args) {
  const form = formFor(SCHEMAS.get(action));
  assert.ok(form.ok, `${action} has a schema the console reads: ${form.why}`);
  assert.deepEqual(checkArgs(form, args ?? {}).map((one) => one.words), [], `${action} ${JSON.stringify(args)}`);
}

/** The answer of a series read: the series the address names, as the fixtures make them. */
function seriesAnswer(path) {
  const url = new URL(path, 'http://localhost');
  return series(url.searchParams.getAll('series'), url.searchParams.get('since'), url.searchParams.get('every'));
}

/** What the reads answer when a test does not say otherwise: an R740 that is read as an administrator. */
export const reads = () => ({
  '/api/1/hardware/server': r740(),
  '/api/1/hardware/firmware': firmware(),
  '/api/1/hardware/bmc': bmc(),
  '/api/1/hardware/bmc/users': users(),
  '/api/1/hardware/bmc/fru': fru(),
  '/api/1/hardware/bmc/power': powerRead(),
  '/api/1/tasks': { tasks: [] },
});

/**
 * Opens the Server page on a fresh document. `world.reads` replaces what a
 * read answers (a value, a function or an error to raise); `world.answers`
 * what an action answers, by action. `session` is who looks; `unlocked`
 * whether the console is unlocked; `query` is the address's `?`.
 */
export async function openServer(context, {
  session = {}, unlocked = true, world = {}, query = '', hash = '',
} = {}) {
  const page = usePage(context);
  context.mock.method(Date, 'now', () => NOW);
  setUnlockSeconds(unlocked ? 900 : null);
  const controller = new AbortController();
  context.after(() => {
    controller.abort();
    setUnlockSeconds(null);
    delete globalThis.location;
  });
  if (hash) globalThis.location = { hash };
  const who = {
    name: 'chase', admin: true, terminal: true, kinds: [], host: 'duke-nas', ...session,
  };
  const answers = { ...reads(), ...world.reads };
  const calls = [];
  const ran = [];
  const problems = [];
  const notes = [];
  const listeners = {};
  const timers = [];
  const went = [];
  const view = {
    main: page.document.createElement('main'),
    slot: page.document.createElement('div'),
    signal: controller.signal,
    session: who,
    host: 'duke-nas',
    time,
    path: '/server',
    rest: '',
    query: new URLSearchParams(query),
    prefs: { theme: 'dark', zone: 'UTC', commands: 'hidden' },
    head: (options) => { view.headed = options; },
    on: (event, listener) => { (listeners[event] ??= []).push(listener); },
    every: (ms, fn) => timers.push([ms, fn]),
    go: (to) => went.push(to),
    notice: (words, options) => notes.push([words, options]),
    problem: (error, where) => problems.push([error, where]),
    expectRestart: () => {},
    api: {
      get: async (path) => {
        calls.push(path);
        if (path.startsWith(SERIES) && answers[path] === undefined) return seriesAnswer(path);
        const value = answers[path];
        if (value === undefined) throw refusal('ADM-404', `no answer for ${path}`, 404);
        if (value instanceof Error) throw value;
        return typeof value === 'function' ? value(path) : value;
      },
      run: async (action, args, options = {}) => {
        heldToSchema(action, args);
        ran.push([action, args, options]);
        const value = world.answers?.[action];
        if (value instanceof Error) {
          view.problem(value, options.where ?? {});
          return { ok: false, error: value };
        }
        return typeof value === 'function' ? value(args) : (value ?? { ok: true, result: { done: true, changed: true } });
      },
      panel: (action, args) => {
        const panel = page.document.createElement('div');
        panel.setAttribute('data-panel', `${action} ${JSON.stringify(args)}`);
        return panel;
      },
      inline: () => page.document.createElement('div'),
    },
  };
  page.document.body.append(view.main, view.slot);
  const { show: showPage } = await import('../pages/server/page.js');
  await showPage(view);
  await settle();
  return {
    ...page,
    view,
    calls,
    problems,
    notes,
    went,
    listeners,
    answers,
    ran: (action) => ran.filter((call) => call[0] === action).map((call) => call[1]),
    ranWith: (action) => ran.filter((call) => call[0] === action),
    /** Lets the minute pass `ms` long, as the shell does for a page that is seen. */
    tick: async (ms) => {
      for (const [every, fn] of timers) if (every === ms) await fn();
      await settle();
    },
    emit: async (event, data) => {
      for (const listener of listeners[event] ?? []) await listener(data);
      await settle();
    },
    card: (id) => view.main.querySelector(`#${id}`),
    dialog: () => page.document.body.querySelector('dialog'),
    submit: async () => {
      page.document.body.querySelector('dialog').querySelector('form').fire('submit');
      await settle();
    },
    press: async (root, words) => {
      const one = root.querySelectorAll('button').find((found) => found.textContent.trim() === words);
      if (!one) throw new Error(`no button "${words}" in ${root.textContent.slice(0, 200)}`);
      one.click();
      await settle();
    },
  };
}
