// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The Ports, Optics and Bonds panels of the Networking page: what they read,
// when, and the buttons that open the dialogs. The ports, the bonds and what
// metricsd keeps are everyone's to read; the modules are read with an
// administrator's rights, since only root may read a module.

import { h } from '../../dom.js';
import { askToUnlock, isUnlocked } from '../../unlock.js';
import { makeBonds } from './bonds.js';
import { portsOf } from './links-model.js';
import { makeOptics } from './optics.js';
import { modulesOf } from './optics-model.js';
import { makePorts } from './ports.js';
import { triedWords } from './tried.js';

/** How often the history and the modules are read again: metricsd writes them once a step and once an hour. */
const SLOW_MS = 60_000;

/** The dialogs are read when one is first opened. */
const forms = () => Promise.all([import('./bond-form.js'), import('./vlan-form.js')]).then(([bond, vlan]) => ({ ...bond, ...vlan }));

/**
 * The panels. `page` is `{banner, reread}`. Gives `{elements, add(what),
 * read(), tried(argv)}`: the panels in order, what the head's buttons open
 * ('bond' or 'vlan'), a function that reads and draws, and one that says
 * which change is being tried (null when none is).
 */
export function makeLinks(view, page) {
  const admin = view.session.admin === true;
  const answers = { ports: null, bonds: null, optics: null, history: null, usage: null };
  let trying = null;
  let slowAt = 0;
  let latest = 0;

  const open = async (run) => {
    const made = await forms();
    if (view.signal.aborted || answers.ports === null || answers.bonds === null) return;
    run(made);
  };
  const actions = {
    change: (bond) => open((made) => made.changeBond(view, page, bond, answers)),
    vlan: (parent) => open((made) => made.addVlan(view, page, answers, parent)),
    remove: (bond) => open((made) => made.removeBond(view, page, bond)),
    removeVlan: (name) => open((made) => made.removeVlan(view, page, name)),
  };

  const ports = makePorts(view);
  const optics = makeOptics(view);
  const bonds = makeBonds(view, actions);
  ports.element.hidden = true;

  const unlock = h('button', { class: 'btn', type: 'button' }, 'Read the modules');
  unlock.addEventListener('click', async () => {
    if (await askToUnlock(view.session, 'read the modules')) {
      slowAt = 0;
      read();
    }
  });

  function draw() {
    const modules = modulesOf(answers.optics);
    if (answers.ports !== null) {
      const found = portsOf(answers.ports);
      ports.element.hidden = found.length === 0;
      ports.set({
        ports: answers.ports, history: answers.history, usage: answers.usage, trying,
        modules: new Map(modules.map((module) => [module.port, module])),
      });
    }
    if (answers.bonds !== null && answers.ports !== null) {
      bonds.set({ bonds: answers.bonds, ports: answers.ports, history: answers.history, usage: answers.usage, trying });
    }
    if (!admin) return;
    if (answers.optics !== null) optics.set({ modules, history: answers.history, ports: answers.ports });
    else if (!isUnlocked() && portsOf(answers.ports).some((port) => port.cage)) optics.locked(unlock);
  }

  /** One read into `answers[name]`; a problem goes to `slot`. A read that fails keeps what was drawn. */
  async function get(name, path, slot, mine) {
    try {
      const found = await view.api.get(path);
      if (mine !== latest) return;
      answers[name] = found;
      slot?.replaceChildren();
    } catch (error) {
      // metrics says it has no points on a machine that has kept none, which is no failure.
      if (mine === latest && error?.name !== 'AbortError' && error?.id !== 'ADM-123' && slot) view.problem(error, { slot });
    }
  }

  async function read() {
    latest += 1;
    const mine = latest;
    const reads = [
      get('ports', '/api/1/network/ports', ports.unread, mine),
      get('bonds', '/api/1/network/bonds', bonds.errors, mine),
    ];
    if (Date.now() - slowAt >= SLOW_MS) {
      slowAt = Date.now();
      reads.push(get('history', '/api/1/network/optics-history', null, mine));
      reads.push(get('usage', '/api/1/metrics/usage/24h', null, mine));
      if (admin && isUnlocked()) reads.push(get('optics', '/api/1/network/optics', optics.errors, mine));
    }
    await Promise.all(reads);
    if (mine === latest) draw();
  }

  return {
    elements: [ports.element, optics.element, bonds.element],
    add: (what) => open((made) => (what === 'bond' ? made.addBond : made.addVlan)(view, page, answers)),
    read,
    tried(argv) {
      // Only a tried MTU is marked beside the value it changes.
      trying = argv?.[1] === 'mtu' ? triedWords(argv).name : null;
      if (answers.ports !== null) draw();
    },
  };
}
