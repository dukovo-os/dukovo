// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The cards only some machines have: Processors (two or more processors, or a
// BMC), Memory map (an unlocked administrator of a machine with memory slots)
// and Firmware (an administrator). Each has an empty place in the page's order
// and its own module, read with its first answer.

import { fill } from '../../dom.js';
import { isUnlocked } from '../../unlock.js';

const PROCESSORS = '/api/1/hardware/processors';
const MEMORY_MAP = '/api/1/hardware/memory';
const FIRMWARE = '/api/1/hardware/firmware';

/** `hosts` are the empty places of the three cards and `drawn` draws what else reads their data. */
export function makeExtras(ctx, hosts, drawn) {
  const { view, data, admin } = ctx;
  const cards = {};

  /** Puts the card `name` of `module` in its place, once. */
  function card(name, make) {
    if (!cards[name]) {
      cards[name] = make(ctx);
      hosts[name].append(cards[name].element);
    }
    return cards[name];
  }

  /** The module at `path` and the answer at `route`, or null when the page was left or the module did not load. */
  async function read(module, route) {
    const [loaded, found] = await Promise.allSettled([module, view.api.get(route)]);
    return view.signal.aborted || loaded.status !== 'fulfilled' ? null : { module: loaded.value, found };
  }

  /** A machine with no memory slot has no map. */
  async function map() {
    if (!admin || !isUnlocked()) return;
    const got = await read(import('./memory-map.js'), MEMORY_MAP);
    if (got === null) return;
    if (got.found.status === 'fulfilled') data.map = got.found.value;
    if (!(data.map?.groups?.some((group) => group.slots?.length > 0))) return;
    const memory = card('map', got.module.makeMemoryMap);
    hosts.map.hidden = false;
    memory.draw();
    drawn();
  }

  async function processors() {
    if (!(data.machine?.processor?.sockets > 1) && !data.inventory?.bmc) return;
    const got = await read(import('./processors.js'), PROCESSORS);
    if (got === null) return;
    const { found, module } = got;
    if (found.status === 'fulfilled') data.processors = found.value;
    else data.processors ??= undefined;
    const first = !cards.processors;
    const panels = card('processors', module.makeProcessors);
    hosts.processors.hidden = false;
    // Said once: a problem said again each minute would take the focus each time.
    if (found.status === 'fulfilled') fill(panels.errors);
    else if (first) view.problem(found.reason, { slot: panels.errors });
    panels.draw();
  }

  /** A machine that tells no firmware version has no card. */
  async function firmware() {
    if (!admin) return;
    const got = await read(import('./firmware.js'), FIRMWARE);
    if (got?.found.status !== 'fulfilled') return;
    data.firmware = got.found.value;
    if (card('firmware', got.module.makeFirmware).draw()) hosts.firmware.hidden = false;
  }

  return {
    map,
    processors,
    firmware,
    choose: (slot) => cards.map?.choose(slot),
  };
}
