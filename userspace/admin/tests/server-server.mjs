// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The dev server of overview-server.mjs with the routes of the Server page,
// from server-fixtures.mjs, for looking at that page and the Overview's server
// card and Power chart in a browser (design 17: each page checked in dark and
// light, at 1280 and 390 wide). A stateful stand-in: a change updates what the
// reads give. Never installed.
//
//   node userspace/admin/tests/server-server.mjs [port] [r740|qemu|none]
//
// `state.server.machine` is `r740`, `qemu` or `none` (a machine with no BMC);
// the fixtures' "now" is Nov 30 2026, 14:05 UTC, which a browser that looks
// at the pages sets its clock to.

import { startOverview } from './overview-server.mjs';
import {
  bmc, firmware, fru, noBmc, powerRead, qemu, r740, series, users,
} from './server-fixtures.mjs';

const ACTIONS = [
  ['hardware.identify', 'Light the identify light', '/api/1/hardware/bmc/identify'],
  ['hardware.boot-next', 'Choose the next start', '/api/1/hardware/bmc/boot'],
  ['hardware.bmc-address', 'Change the BMC\'s address', '/api/1/hardware/bmc/address', true],
  ['hardware.bmc-clock', 'Set the BMC\'s clock', '/api/1/hardware/bmc/clock'],
  ['hardware.bmc-reset', 'Reset the BMC', '/api/1/hardware/bmc/reset', true],
  ['hardware.bmc-user-add', 'Add a BMC account', '/api/1/hardware/bmc/users'],
  ['hardware.bmc-user-password', 'Change a BMC account\'s password', '/api/1/hardware/bmc/users/{name}/password'],
  ['hardware.bmc-user-on', 'Turn on a BMC account', '/api/1/hardware/bmc/users/{name}/on'],
  ['hardware.bmc-user-off', 'Turn off a BMC account', '/api/1/hardware/bmc/users/{name}/off'],
  ['hardware.power-cap', 'Set the power cap', '/api/1/hardware/bmc/power-cap'],
  ['hardware.asset-tag', 'Set the asset tag', '/api/1/hardware/bmc/asset-tag'],
  ['hardware.bmc-events-clear', 'Clear the BMC\'s event log', '/api/1/hardware/bmc/events/clear'],
  ['hardware.server-rack', 'Set the rack location', '/api/1/hardware/server/rack'],
  ['hardware.server-rate', 'Set the electricity rate', '/api/1/hardware/server/rate'],
].map(([id, title, path, long = false]) => ({ id, title, area: 'hardware', changes: true, method: 'POST', path, runs: 'as-administrator', long }));

/** Starts the server; gives what `startOverview` gives. `machine` is `r740`, `qemu` or `none`. */
export async function startServerPage({ port = 0, machine = 'r740' } = {}) {
  const started = await startOverview({ port });
  const { server, state } = started;
  state.actions.push(...ACTIONS);
  const answer = { r740: r740, qemu, none: noBmc }[machine]();
  state.server = {
    machine, answer, firmware: firmware(), bmc: bmc(), users: users(), fru: fru(), power: powerRead(),
  };
  const original = server.listeners('request');
  server.removeAllListeners('request');

  const json = (response, status, body) => {
    response.writeHead(status, { 'Content-Type': 'application/json', 'Cache-Control': 'no-store' });
    response.end(JSON.stringify(body));
    return true;
  };
  const error = (response, status, id, title, detail = '') => json(response, status, { error: { id, title, detail } });

  /** Answers the routes of the Server page, and gives true when it did. `data` is the request's body. */
  function mine(request, response, data) {
    const url = new URL(request.url, 'http://localhost');
    const { pathname } = url;
    if (!pathname.startsWith('/api/1/') || !state.signedIn || state.offline) return false;
    const mem = state.server;
    const get = request.method === 'GET';
    if (get && pathname === '/api/1/hardware/server') return json(response, 200, mem.answer);
    if (get && pathname === '/api/1/hardware/firmware') return json(response, 200, mem.firmware);
    if (get && pathname === '/api/1/metrics/series') {
      const names = url.searchParams.getAll('series');
      return json(response, 200, series(names, url.searchParams.get('since'), url.searchParams.get('every')));
    }
    const locked = () => !state.session.admin || !state.session.unlock_seconds;
    const reads = { '/api/1/hardware/bmc': 'bmc', '/api/1/hardware/bmc/users': 'users', '/api/1/hardware/bmc/fru': 'fru', '/api/1/hardware/bmc/power': 'power' };
    if (get && reads[pathname]) {
      if (locked()) return error(response, 403, 'ADM-106', 'The console is locked', 'Unlock it to read the BMC.');
      return json(response, 200, mem[reads[pathname]]);
    }
    if (get && pathname === '/api/1/hardware/bmc/boot') return json(response, 200, { next: null, flags: [] });
    if (request.method !== 'POST' || !pathname.startsWith('/api/1/hardware/')) return false;
    if (locked()) return error(response, 403, 'ADM-106', 'The console is locked', 'Unlock it to make changes.');
    const done = () => json(response, 200, { done: true, changed: true, output: [] });
    const { answer: server_ } = mem;
    if (pathname === '/api/1/hardware/bmc/identify') {
      server_.identify = data.length === 'off' ? 'off' : 'on';
      return done();
    }
    if (pathname === '/api/1/hardware/bmc/clock') {
      mem.bmc.clock.behind_seconds = 0;
      return done();
    }
    if (pathname === '/api/1/hardware/bmc/power-cap') {
      mem.power.cap = data.watts === undefined ? { ...mem.power.cap, active: false, watts: null } : { ...mem.power.cap, watts: data.watts, active: true };
      server_.power.cap = { watts: mem.power.cap.watts, active: mem.power.cap.active };
      return done();
    }
    if (pathname === '/api/1/hardware/bmc/asset-tag') {
      mem.fru.product.asset_tag = data.tag ?? '';
      return done();
    }
    if (pathname === '/api/1/hardware/bmc/events/clear') {
      server_.events = [];
      server_.log = { ...server_.log, entries: 0 };
      return done();
    }
    if (pathname === '/api/1/hardware/server/rack') {
      server_.machine.rack = data.rack ?? null;
      return done();
    }
    if (pathname === '/api/1/hardware/server/rate') {
      server_.machine.rate = data.per_kwh ? { per_kwh: Number(data.per_kwh), currency: data.currency } : null;
      return done();
    }
    if (pathname === '/api/1/hardware/bmc/users') {
      mem.users.users.push({ id: 6 + mem.users.users.length, name: data.name, privilege: data.may, enabled: true, factory_password: false });
      return done();
    }
    const user = /^\/api\/1\/hardware\/bmc\/users\/([^/]+)\/(password|on|off)$/.exec(pathname);
    if (user) {
      const found = mem.users.users.find((one) => one.name === decodeURIComponent(user[1]));
      if (!found) return error(response, 404, 'ADM-120', 'No such account');
      if (user[2] === 'password') found.factory_password = false;
      else found.enabled = user[2] === 'on';
      return done();
    }
    // The boot choice, the address, the reset and the Hardware page's own actions change nothing the page reads back.
    return done();
  }

  server.on('request', async (request, response) => {
    const { pathname } = new URL(request.url, 'http://localhost');
    // Only a hardware change has a body to read here; the others reach devserver's listener with theirs unread.
    if (request.method === 'POST' && pathname.startsWith('/api/1/hardware/') && state.signedIn && !state.offline) {
      let body = '';
      for await (const chunk of request) body += chunk;
      let data = {};
      try { data = body ? JSON.parse(body) : {}; } catch { data = {}; }
      if (mine(request, response, data)) return;
      return;
    }
    if (mine(request, response, {})) return;
    for (const listener of original) listener.call(server, request, response);
  });
  return started;
}

if (import.meta.url === `file://${process.argv[1]}`) {
  const { port } = await startServerPage({ port: Number(process.argv[2] ?? 8099), machine: process.argv[3] ?? 'r740' });
  console.log(`The console's pages are at http://127.0.0.1:${port}/`);
}
