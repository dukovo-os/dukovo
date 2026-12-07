// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What the Server page gives the shell: its entry in the navigation, listed
// only on a machine with a BMC, with its badge; the rows and the Power chart
// it adds to the Overview; and the palette's rows. Each part is read with a
// fake `cx` that answers the reads and counts them.

import assert from 'node:assert/strict';
import test from 'node:test';

import { PAGES } from '../pages.js';
import * as badge from '../pages/server/badge.js';
import * as overview from '../pages/server/overview.js';
import * as palette from '../pages/server/palette.js';
import { POWER_CHART } from '../pages/server/power-model.js';
import { createNav } from '../shell/nav.js';
import { navEntries, phoneTabs } from '../shell/nav-model.js';
import { usePage } from './fake-dom.mjs';
import {
  fru, noBmc, qemu, r740, time,
} from './server-fixtures.mjs';

const ENTRY = PAGES.find((one) => one.id === 'server');
const ADMIN = { name: 'chase', admin: true, terminal: true };

/** A `cx` that answers `GET` of each path in `answers`, and counts the calls. */
function fakeCx(answers, session = { admin: true }) {
  const calls = [];
  const kept = new Map();
  return {
    calls,
    time,
    session,
    api: { get: async (path) => { calls.push(path); if (answers[path] instanceof Error) throw answers[path]; return answers[path]; } },
    cache: (key, ms, make) => {
      if (!kept.has(key)) kept.set(key, Promise.resolve().then(make));
      return kept.get(key);
    },
  };
}

const SERVER = '/api/1/hardware/server';
const FRU = '/api/1/hardware/bmc/fru';

test('the entry sits after Hardware and before Updates, and is hidden until its badge part says it is shown', () => {
  assert.equal(ENTRY.path, '/server');
  assert.equal(ENTRY.nav.order, 145);
  assert.equal(ENTRY.nav.hidden, true);
  assert.deepEqual(Object.keys(ENTRY.parts).sort(), ['badge', 'overview', 'palette']);
  assert.ok(ENTRY.css.includes('pages/server/server.css'));
  const ids = (list) => navEntries(list, ADMIN).main.map((one) => one.id);
  assert.ok(ids(PAGES).includes('server'), 'the model lists what it is given');
  assert.deepEqual(ids(PAGES.filter((one) => !one.nav?.hidden)).filter((id) => ['hardware', 'server', 'updates'].includes(id)), ['hardware', 'updates']);
  assert.deepEqual(ids(PAGES).filter((id) => ['hardware', 'server', 'updates'].includes(id)), ['hardware', 'server', 'updates']);
});

test('the badge part lists the page and counts what needs a person on a machine with a BMC, and lists nothing on one without', async () => {
  assert.deepEqual(await badge.count(fakeCx({ [SERVER]: r740() })), {
    count: 2, label: 'need a look', kind: 'info', show: true,
  });
  assert.deepEqual(await badge.count(fakeCx({ [SERVER]: qemu() })), { count: 0, show: true });
  assert.equal(await badge.count(fakeCx({ [SERVER]: noBmc() })), null);
  assert.equal(await badge.count(fakeCx({ [SERVER]: new Error('down') })), null, 'a read that fails lists nothing');
  const cx = fakeCx({ [SERVER]: r740() });
  await badge.count(cx);
  await badge.count(cx);
  assert.deepEqual(cx.calls, [SERVER], 'the read is shared');
});

/** The side navigation's links as `[title, href, badge text]`. */
const links = (nav) => nav.side.querySelectorAll('a').map((link) => [link.textContent.replace(/\s+/g, ' ').trim(), link.getAttribute('href')]);

test('the navigation has no Server entry until a machine with a BMC says so, then lists it after Hardware with its badge', async (context) => {
  usePage(context);
  globalThis.document.visibilityState = 'visible';
  let value = null;
  const nav = createNav({
    pages: PAGES,
    session: () => ADMIN,
    host: 'duke-nas',
    parts: async (name) => (name === 'badge' ? [{ entry: ENTRY, value }] : []),
    openMore: () => {},
  });
  nav.update('/');
  assert.ok(!links(nav).some(([, href]) => href === '/server'), 'not before the read');
  value = badge.badgeFor(r740());
  await nav.readBadges('start');
  const listed = links(nav).map(([title]) => title);
  assert.equal(listed[listed.indexOf('Hardware') + 1].startsWith('Server'), true, listed.join(', '));
  assert.match(links(nav).find(([, href]) => href === '/server')[0], /2/);
  value = null;
  await nav.readBadges('start');
  assert.ok(!links(nav).some(([, href]) => href === '/server'), 'a machine that has no BMC lists nothing');
  assert.ok(phoneTabs(PAGES.filter((one) => !one.nav?.hidden), ADMIN).tabs.every((one) => one.id !== 'server'));
});

test('the Overview\'s This server card gets the BMC with a link to its page and the power now, a supply that has no power in a warning tone', async () => {
  const rows = await overview.rows(fakeCx({ [SERVER]: r740(), [FRU]: fru() }));
  assert.deepEqual(rows.map((row) => row.label), ['Service tag', 'BMC', 'Power now']);
  assert.deepEqual(rows[1].link, { text: '10.0.30.41', href: 'https://10.0.30.41/' });
  assert.equal(rows[1].value, 'Dell 3.40');
  assert.equal(rows[2].value, '312 W · PSU 2 has no power');
  assert.equal(rows[2].tone, 'warn');
  assert.equal(rows[0].mono, true);
});

test('the card has no service tag for a reader or a locked console, and no rows at all for a machine with no BMC', async () => {
  const locked = await overview.rows(fakeCx({ [SERVER]: r740(), [FRU]: new Error('locked') }));
  assert.deepEqual(locked.map((row) => row.label), ['BMC', 'Power now']);
  assert.deepEqual(overview.rowsOf(qemu(), null).map((row) => row.label), ['BMC']);
  assert.deepEqual(overview.rowsOf(noBmc(), null), []);
  assert.deepEqual(await overview.rows(fakeCx({ [SERVER]: noBmc() })), []);
  const reader = fakeCx({ [SERVER]: r740(), [FRU]: fru() }, { admin: false });
  await overview.rows(reader);
  assert.ok(!reader.calls.includes(FRU), 'only an administrator asks for the FRU');
});

test('the fifth chart is the Power chart with a link to its page and a New badge, only on a machine with a BMC', async () => {
  const one = await overview.usage(fakeCx({ [SERVER]: r740() }));
  assert.equal(one.chart, POWER_CHART);
  assert.equal(one.chart.kind, 'watts');
  assert.deepEqual(one.link, { href: '/server#power', text: 'Open Power' });
  assert.equal(one.badge, 'New');
  assert.equal(await overview.usage(fakeCx({ [SERVER]: noBmc() })), null);
  assert.equal(await overview.usage(fakeCx({ [SERVER]: qemu() })), null, 'a BMC that reads no power draws no chart');
  assert.deepEqual(await overview.needs(), []);
});

test('the palette lists the log, the clock, the parts and, for an administrator, Blink, Restart into and Add an account; none for a machine with no BMC', async () => {
  const keys = (server, admin) => palette.itemsOf(server, admin).map((one) => one.key);
  assert.deepEqual(keys(r740(), false).slice(0, 2), ['events', 'part-Bay 0']);
  assert.deepEqual(keys(r740(), true).slice(0, 5), ['blink', 'bios', 'events', 'clock', 'account']);
  assert.ok(keys(r740(), true).includes('part-PSU 2'));
  assert.deepEqual(palette.itemsOf(noBmc(), true), []);
  assert.deepEqual(palette.itemsOf(null, true), []);
  const [provider] = palette.providers;
  assert.deepEqual([provider.group, provider.kind], ['Server', 'server']);
  const cx = fakeCx({ [SERVER]: r740() });
  assert.ok((await provider.items(cx)).length > 5);
  assert.deepEqual((await provider.items(fakeCx({ [SERVER]: new Error('down') }))), []);
});

test('no palette row changes anything: each is an address, and the ones with ?do= only point at the page', () => {
  for (const item of palette.itemsOf(r740(), true)) {
    assert.match(item.href, /^\/server(\?do=[a-z-]+|#[a-z]+)$/, item.title);
  }
});
