// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// Server: the chassis drawn, power with energy and cost, cooling, the BMC's
// event log, the management controller, its accounts and the inventory with
// the firmware, on a machine that has a BMC. The page reads `hardware server`
// and `hardware firmware` as the person, and the metrics it draws, when it
// opens and `hardware server` again every minute; an administrator whose
// console is unlocked also reads the BMC itself (its address, clock and
// watchdog, its FRU, its accounts and its power cap). Each card is a module
// of its own with a model that holds its words. A machine with no BMC gets
// one line that says so.

import { fill, h } from '../../dom.js';
import { openFormDialog } from '../../lib/form-dialog.js';
import { stable } from '../../lib/redraw.js';
import { askToUnlock, isUnlocked } from '../../unlock.js';
import { factsOf, headButtons, makeFacts } from './header.js';
import {
  energyPath, fanSeries, powerPath, rangeOf, sparksPath, supplySeries, temperaturePath,
} from './metrics-model.js';
import { bootWords, hasBmc, healthOf } from './model.js';

const READS = { server: '/api/1/hardware/server', firmware: '/api/1/hardware/firmware' };
const ADMIN = {
  bmc: '/api/1/hardware/bmc', fru: '/api/1/hardware/bmc/fru', users: '/api/1/hardware/bmc/users', bmcPower: '/api/1/hardware/bmc/power',
};
const MINUTE_MS = 60_000;

export async function show(view) {
  const admin = view.session.admin === true;
  const data = {
    server: null, firmware: null, bmc: null, fru: null, users: null, bmcPower: null, series: { power: null, energy: null, temps: null, sparks: null },
  };
  const state = { powerRange: '24h', coolingRange: '24h' };
  let line = null;
  const latest = { server: 0, series: 0 };
  const say = h('p', { class: 'sr-only', role: 'status' });

  const ctx = {
    view,
    admin,
    data,
    state,
    say: (words) => { say.textContent = words; },
    show(id) {
      const target = view.main.querySelector(`#${id}`);
      target?.scrollIntoView?.();
      target?.querySelector('h2')?.focus();
    },
    /** Runs a change and, when it was made, reads again what it may have changed (`server`, `admin`, `series`). */
    async change(action, args, options, reads = ['server']) {
      const result = await view.api.run(action, args, options);
      if (result.ok) await readAgain(reads);
      return result;
    },
    async setPowerRange(id) {
      state.powerRange = id;
      await readSeries(['power']);
      power?.draw();
    },
    async setCoolingRange(id) {
      state.coolingRange = id;
      await readSeries(['temps']);
      cooling?.draw();
    },
    /** The pending restart's line, made once. */
    async pending() {
      if (line === null) {
        const { pendingRestart } = await import('../../lib/pending-restart.js');
        line = pendingRestart(view);
        view.slot.append(line.element);
      }
      return line;
    },
  };

  view.head({ title: 'Server', commands: true });
  // A read that fails says so here, apart from what an action says.
  const unread = h('div', {});
  let failed = false;
  const host = h('div', { class: 'sv' });
  view.main.append(unread, host, say);

  let cards = null;
  let power = null;
  let cooling = null;
  let accounts = null;
  let controller = null;
  let events = null;
  let headKey = null;
  let setFacts = null;

  function head() {
    const pill = healthOf(data.server);
    const key = JSON.stringify([pill, data.server.bmc.lan_address]);
    if (key === headKey) return;
    headKey = key;
    view.head({ title: 'Server', commands: true, pill, buttons: headButtons(ctx, data.server, { restartInto }) });
  }

  // The cards are read when the first answer says there is a BMC, so that a machine with none does not load them.
  let make = null;
  async function loadCards() {
    if (make !== null) return;
    const [accountsCard, chassisCard, controllerCard, coolingCard, eventsCard, inventoryCard, powerCard] = await Promise.all([
      import('./accounts.js'), import('./chassis.js'), import('./controller.js'), import('./cooling.js'), import('./events.js'), import('./inventory.js'), import('./power.js'),
    ]);
    make = {
      accounts: accountsCard.makeAccounts, chassis: chassisCard.makeChassis, controller: controllerCard.makeController, cooling: coolingCard.makeCooling,
      events: eventsCard.makeEvents, inventory: inventoryCard.makeInventory, power: powerCard.makePower,
    };
  }

  function build() {
    const chassis = make.chassis(ctx);
    power = make.power(ctx);
    cooling = make.cooling(ctx);
    events = make.events(ctx);
    controller = make.controller(ctx);
    accounts = admin ? make.accounts(ctx) : null;
    const inventory = make.inventory(ctx);
    cards = [chassis, power, cooling, events, controller, accounts, inventory].filter(Boolean);
    const wide = (card) => { card.element.classList.add('sv-wide'); return card.element; };
    const facts = h('div', { class: 'sv-facts' });
    setFacts = stable(facts);
    fill(host,
      facts,
      wide(chassis), wide(power), wide(cooling), wide(events), controller.element, accounts?.element, wide(inventory));
  }

  function drawAll() {
    // Nothing is said of the machine before it has been read once.
    if (data.server === null) return;
    if (!hasBmc(data.server)) {
      fill(host, h('div', { class: 'card' }, h('h2', {}, 'No BMC'), h('p', {}, 'This machine has no baseboard management controller that Dukovo reaches, so there is nothing to show here.')));
      cards = null;
      return;
    }
    if (cards === null) {
      if (make === null) {
        loadCards().then(() => { if (!view.signal.aborted) drawAll(); });
        return;
      }
      build();
    }
    const rows = factsOf(ctx);
    setFacts([rows], () => makeFacts(ctx, rows));
    head();
    for (const card of cards) card.draw();
  }

  async function readServer() {
    latest.server += 1;
    const mine = latest.server;
    const [server, firmware] = await Promise.allSettled([view.api.get(READS.server), view.api.get(READS.firmware)]);
    if (mine !== latest.server || view.signal.aborted) return;
    if (server.status === 'rejected') {
      // What is drawn stays; only a machine that was never read has nothing to show, and that is said once.
      if (data.server === null && !failed) {
        failed = true;
        view.problem(server.reason, { slot: unread, retry: refresh, buttons: [h('button', { class: 'btn small', type: 'button', onclick: again }, 'Try again')] });
      }
      return;
    }
    if (failed) {
      failed = false;
      fill(unread);
    }
    data.server = server.value;
    if (firmware.status === 'fulfilled') data.firmware = firmware.value;
  }

  /** Reads the BMC itself, which only an administrator whose console is unlocked may; `ask` lets a locked console be asked to unlock. */
  async function readAdmin(ask) {
    if (!admin) return false;
    if (!isUnlocked() && !(ask && await askToUnlock(view.session, 'read the BMC'))) {
      Object.assign(data, { bmc: null, fru: null, users: null, bmcPower: null });
      return false;
    }
    const names = Object.keys(ADMIN);
    const found = await Promise.allSettled(names.map((name) => view.api.get(ADMIN[name])));
    names.forEach((name, at) => {
      if (found[at].status === 'fulfilled') data[name] = found[at].value;
    });
    return true;
  }

  /** The series each card draws: `names` are `power`, `temps` and `sparks`; the energy comes with the power. */
  async function readSeries(names) {
    latest.series += 1;
    const mine = latest.series;
    if (!hasBmc(data.server)) return;
    const { server } = data;
    const wanted = {
      power: server.power ? powerPath(rangeOf(state.powerRange)) : null,
      energy: server.power ? energyPath() : null,
      temps: temperaturePath(server.cooling, rangeOf(state.coolingRange)),
      sparks: sparksPath([...server.cooling.fans.map(fanSeries), ...server.supplies.map(supplySeries).filter(Boolean)]),
    };
    const keys = names.flatMap((name) => (name === 'power' ? ['power', 'energy'] : [name])).filter((key) => wanted[key] !== null);
    const found = await Promise.allSettled(keys.map((key) => view.api.get(wanted[key])));
    if (mine !== latest.series || view.signal.aborted) return;
    keys.forEach((key, at) => {
      if (found[at].status === 'fulfilled') data.series[key] = found[at].value;
    });
  }

  async function readAgain(reads) {
    if (reads.includes('server')) await readServer();
    if (reads.includes('admin')) await readAdmin(false);
    if (reads.includes('series')) await readSeries(['power', 'temps', 'sparks']);
    if (!view.signal.aborted) drawAll();
  }

  /** Sets the next start's boot device and restarts: `device` is `setup`, `network` or `disk`. */
  async function restartInto(device) {
    const words = bootWords(device);
    const result = await view.api.run('hardware.boot-next', { device }, {
      where: { slot: view.slot }, words: { unlock: `restart into ${words.into}`, running: 'Setting the next start', busy: 'Setting…', done: `The next start goes to ${words.into}.` },
    });
    if (!result.ok) return;
    const lib = await import('../../lib/restart.js');
    const done = await lib.restartNow(view, { why: words.why, pending: await ctx.pending() });
    if (!done) {
      view.notice(`The next start still goes to ${words.into}.`, {
        kind: 'warn',
        action: { label: 'Undo', run: () => view.api.run('hardware.boot-next', { device: 'none' }, { words: { unlock: 'undo the boot choice', done: 'The next start is the usual one.' } }) },
      });
    }
  }

  /** A link changes nothing by itself: the palette's Restart into asks first. */
  function confirmRestartInto(device) {
    const words = bootWords(device);
    return openFormDialog(view, {
      title: `Restart into ${words.into}`,
      icon: 'info',
      lead: ['This sets the next start and then restarts the server.', words.why],
      label: 'Restart',
      danger: true,
      submit: async () => {
        await restartInto(device);
        return true;
      },
    });
  }

  ctx.restartInto = restartInto;

  /** Reads the machine and draws it; the first answer brings the cards, the BMC's own reads and the series with it. */
  async function refresh() {
    const first = data.server === null;
    await readServer();
    if (data.server === null || view.signal.aborted) return;
    if (first) {
      if (admin && isUnlocked()) await readAdmin(false);
      if (hasBmc(data.server)) await loadCards();
      drawAll();
    } else if (admin && !isUnlocked() && data.users !== null) {
      await readAdmin(false);
    }
    await readSeries(['power', 'temps', 'sparks']);
    if (!view.signal.aborted) drawAll();
  }

  function again() {
    failed = false;
    fill(unread);
    return refresh();
  }

  await refresh();

  view.on('unlock', async () => {
    if (await readAdmin(false)) drawAll();
  });
  view.on('online', refresh);
  view.every(MINUTE_MS, refresh);
  view.on('power', async (event) => {
    if (event?.shutdown) (await ctx.pending()).set(event.shutdown);
  });

  const wanted = globalThis.location?.hash?.slice(1);
  if (wanted) ctx.show(wanted);
  const todo = view.query?.get('do');
  if (todo && hasBmc(data.server)) {
    if (todo === 'blink') ctx.show('chassis');
    else if (todo === 'restart-into') confirmRestartInto('setup');
    else if (todo === 'clock') ctx.show('bmc');
    else if (todo === 'add-account') accounts?.openAdd();
  }
}
