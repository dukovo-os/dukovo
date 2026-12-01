// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The Overview with the Server page's part under it: the rows it adds to
// This server, and the fifth chart of the Usage card, which only a machine
// with a BMC has.

import assert from 'node:assert/strict';
import test from 'node:test';

import { usePage } from './fake-dom.mjs';
import { makeTime } from '../lib/time.js';
import { show } from '../pages/overview/page.js';
import { makeParts } from '../shell/parts.js';
import { setUnlockSeconds } from '../unlock.js';
import { usage } from './overview-fixtures.mjs';
import {
  fru, NOW, noBmc, r740, series,
} from './server-fixtures.mjs';

const tick = () => new Promise((resolve) => setImmediate(resolve));

async function until(done) {
  for (let waited = 0; !done() && waited < 80; waited += 1) await tick();
}

const failure = (id) => Object.assign(new Error(id), { id, status: 404 });

/** The Overview of a machine whose Server read gives `server`; gives its `main` and the paths asked. */
async function overview(context, server) {
  const page = usePage(context);
  const make = page.document.createElement;
  page.document.createElement = (tag) => {
    const element = make(tag);
    element.style = { setProperty() {} };
    return element;
  };
  context.mock.method(Date, 'now', () => NOW);
  context.after(() => setUnlockSeconds(null));
  setUnlockSeconds(900);
  const asked = [];
  const get = async (path) => {
    asked.push(path);
    if (path === '/api/1/tasks') return { tasks: [] };
    if (path.startsWith('/api/1/changes?')) return { changes: [] };
    if (path === '/api/1/console/about') return { host: 'duke-nas', zone: 'UTC', up: 100, release: '1.0.0', machine: { model: 'PowerEdge R740' }, clock: { synchronized: true } };
    if (path === '/api/1/hardware/server') return server;
    if (path === '/api/1/hardware/bmc/fru') return fru();
    if (path.startsWith('/api/1/metrics/series')) {
      const url = new URL(path, 'http://localhost');
      return series(url.searchParams.getAll('series'), url.searchParams.get('since'), url.searchParams.get('every'));
    }
    if (path.startsWith('/api/1/metrics/usage/')) return usage({ span: 86_400, every: 900 });
    throw failure('ADM-123');
  };
  const session = { name: 'alice', admin: true };
  const time = makeTime('UTC', () => NOW);
  const parts = makeParts({
    pages: [{ id: 'server', parts: { overview: () => import('../pages/server/overview.js') } }],
    get,
    session: () => session,
    time: () => time,
    warn() {},
    note() {},
  });
  const main = page.document.createElement('div');
  const view = {
    main,
    query: new URLSearchParams(),
    session,
    time,
    signal: new AbortController().signal,
    head() {},
    on() {},
    every() {},
    notice() {},
    problem() {},
    api: { get },
    parts: parts.collect,
    forgetParts: parts.forget,
  };
  await show(view);
  await until(() => main.querySelector('#ov-server dl') !== null);
  await until(() => main.querySelectorAll('.usage-chart').length > 0);
  await tick();
  return { main, asked };
}

const words = (root) => root.textContent.replace(/\s+/g, ' ');

test('a machine with a BMC has the BMC with a link to its page, the power now in a warning tone and the service tag in This server', async (context) => {
  const { main } = await overview(context, r740());
  const card = main.querySelector('#ov-server');
  assert.match(words(card), /BMCDell 3\.40 · 10\.0\.30\.41/);
  const link = card.querySelectorAll('a').find((one) => one.textContent === '10.0.30.41');
  assert.equal(link.getAttribute('href'), 'https://10.0.30.41/');
  assert.match(words(card), /Power now312 W · PSU 2 has no power/);
  assert.ok(card.querySelectorAll('dd').some((dd) => dd.classList.contains('st-warn')));
  assert.match(words(card), /Service tag7XK2J93/);
});

test('a machine with no BMC has none of those rows, and no Power chart', async (context) => {
  const { main, asked } = await overview(context, noBmc());
  const card = main.querySelector('#ov-server');
  assert.doesNotMatch(words(card), /BMC|Power now/);
  assert.equal(main.querySelectorAll('.usage-chart').length, 4);
  assert.ok(!asked.some((path) => path.startsWith('/api/1/metrics/series')), 'no series is read');
});

test('a machine with a BMC has a fifth chart, Power, that reads its own series and links to the Server page', async (context) => {
  const { main, asked } = await overview(context, r740());
  const charts = main.querySelectorAll('.usage-chart');
  assert.equal(charts.length, 5);
  const power = charts.find((one) => one.getAttribute('data-chart') === 'power');
  assert.ok(power);
  assert.match(words(power), /Open Power/);
  assert.equal(power.querySelectorAll('a').find((one) => one.textContent === 'Open Power').getAttribute('href'), '/server#power');
  assert.match(words(power), /New/);
  assert.match(words(power), /W/);
  assert.ok(asked.some((path) => path.startsWith('/api/1/metrics/series?series=bmc.watts&since=24h&every=15m')), asked.filter((path) => path.includes('series')).join('\n'));
});
