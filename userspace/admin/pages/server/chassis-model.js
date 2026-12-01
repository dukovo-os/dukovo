// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The chassis drawing as plain values (design 8, "pictures with states"): the
// front, with the health light and the bays, and the back, with the PCIe
// slots and their ports, the onboard network cards, the BMC's port and the
// power supplies. Each part is a button that opens its own card, and has the
// words a screen reader needs, so the drawing is also a list. A machine the
// layout table knows (by the product name DMI gives) is drawn in that
// machine's order; any other has the same groups in the order they were
// found.

import {
  bayInfo, hasBmc, needsOf, portInfo, supplyInfo,
} from './model.js';

/**
 * The layouts, by a word the product name holds. `bays` is how many bays the
 * front has in a row, numbered from `first`; `slots` the back's PCIe slots in
 * order; `supplies` how many; `front` and `back` the plain connectors the
 * drawing shows and nothing reads.
 */
export const LAYOUTS = Object.freeze([
  {
    match: 'PowerEdge R740',
    name: 'R740',
    first: 0,
    bays: 8,
    slots: ['Slot 1', 'Slot 2', 'Slot 3'],
    supplies: ['PSU 1', 'PSU 2'],
    front: ['USB', 'VGA'],
    back: ['VGA', 'Serial', 'USB', 'USB'],
  },
]);

/** The layout for `machine` (`hardware server`'s member), or null for the generic one. */
export const layoutOf = (machine) => LAYOUTS.find((one) => String(machine?.model ?? '').includes(one.match)) ?? null;

const list = (value) => (Array.isArray(value) ? value : []);

/** The identify light in words: "Identify light off", "Identify light on"; empty when the BMC does not say. */
export function identifyWords(identify) {
  if (identify === 'off') return 'Identify light off';
  if (identify === 'on' || identify === 'timed') return 'Identify light on';
  return '';
}

/** The health light of the front's ear: `{kind, words}`, amber while something needs a look. */
export function healthLight(server) {
  const need = needsOf(server).filter((one) => one.kind !== 'port');
  if (need.some((one) => one.tone === 'bad')) return { kind: 'bad', words: 'Health: needs attention' };
  if (need.length > 0) return { kind: 'amber', words: 'Health: needs a look' };
  return { kind: 'ok', words: 'Health: well' };
}

/**
 * The front: `{light, bays, connectors}`. A bay is `{key, number, name,
 * empty, kind, word, sub, disk, percent, label, href}`; with a layout the
 * bays are those of the table in order and a bay that holds nothing is drawn
 * empty, without one they are the ones found.
 */
export function frontOf(server, layout) {
  const found = new Map(list(server?.bays).map((bay) => [bay.slot, bay]));
  let slots = list(server?.bays).map((bay) => bay.slot);
  if (layout) slots = Array.from({ length: layout.bays }, (_, index) => layout.first + index);
  const bays = slots.map((slot) => {
    const bay = found.get(slot);
    if (!bay) {
      return {
        key: `bay-${slot}`, number: slot, name: `Bay ${slot}`, empty: true, kind: 'off', word: 'Empty', sub: null, disk: '', percent: null, label: `Bay ${slot}: empty`, href: null,
      };
    }
    return {
      key: `bay-${slot}`, number: slot, name: bay.bay, empty: false, ...bayInfo(bay), href: '/storage#bays',
    };
  });
  return { light: healthLight(server), bays, connectors: layout?.front ?? [] };
}

/** A port as a jack of the drawing: `{key, number, name, kind, words, label, href}`; `number` is its place on its card. */
function jackOf(port, number, card) {
  const info = portInfo(port);
  const name = port?.label ?? `${card}, port ${number}`;
  return {
    key: `port-${port?.name ?? `${card}-${number}`}`,
    number,
    name,
    kind: info.kind,
    words: info.words,
    label: `${name}: ${info.kind === 'down' ? 'no link' : `linked at ${info.words}`}`,
    href: '/networking',
  };
}

const portsOf = (names, ports, card) => {
  const byName = new Map(list(ports).map((port) => [port.name, port]));
  return list(names).map((name, index) => jackOf(byName.get(name) ?? { name, link: false, label: `${card}, port ${index + 1}` }, index + 1, card));
};

/**
 * The back: `{slots, onboard, bmc, supplies, connectors, emptySlots}`. A slot
 * is `{key, name, empty, device, width, jacks, href}`; with a layout the
 * slots are the table's and one the answer does not name is empty; without
 * one they are the slots found. `bmc` is the BMC's port, when the snapshot
 * has its address, or null.
 */
export function backOf(server, layout) {
  // A layout's slot is the firmware's slot of the same number, whatever the
  // firmware calls it: "Slot 3", "PCIe Slot 3" or "SLOT 3".
  const keyOf = (name) => (layout ? (/(\d+)\s*$/.exec(String(name))?.[1] ?? name) : name);
  const found = new Map(list(server?.slots).map((slot) => [keyOf(slot.name), slot]));
  const names = layout ? layout.slots : list(server?.slots).map((slot) => slot.name);
  const slots = names.map((name) => {
    const slot = found.get(keyOf(name));
    const empty = !slot || slot.usage !== 'in-use';
    return {
      key: `slot-${name}`,
      name,
      empty,
      device: empty ? null : slot.device,
      width: slot?.width ?? null,
      jacks: empty ? [] : portsOf(slot.ports, server.ports, name),
      href: '/hardware#devices',
    };
  });
  const onboard = list(server?.onboard).map((card) => ({
    key: `onboard-${card.name}`, name: card.name, device: card.device, jacks: portsOf(card.ports, server.ports, card.name),
  }));
  const address = server?.bmc?.lan_address ?? null;
  const supplies = (layout ? layout.supplies : list(server?.supplies).map((one) => one.name)).map((name) => {
    const one = list(server?.supplies).find((supply) => supply.name === name);
    return one ? { key: `supply-${name}`, name, empty: false, ...supplyInfo(one), href: '#power' } : {
      key: `supply-${name}`, name, empty: true, kind: 'off', tone: 'off', word: 'Not there', line: 'Not there', label: `${name}: not there`, href: null,
    };
  });
  return {
    slots,
    onboard,
    bmc: hasBmc(server) && address ? { name: 'BMC port', address, label: `BMC port, address ${address}`, href: '#bmc' } : null,
    supplies,
    connectors: layout?.back ?? [],
    emptySlots: slots.filter((slot) => slot.empty).map((slot) => slot.name),
  };
}

/** The line under the back that names the slots that hold nothing: "Slot 1 is empty."; empty for none. */
export function emptySlotsWords(names) {
  if (names.length === 0) return '';
  if (names.length === 1) return `${names[0]} is empty.`;
  return `${names.slice(0, -1).join(', ')} and ${names.at(-1)} are empty.`;
}

/** The legend of the drawing's colors, `[{kind, words}]`; `kind` is the class of its swatch. */
export const LEGEND = Object.freeze([
  { kind: 'use', words: 'In use' },
  { kind: 'rebuild', words: 'Rebuilding, or a slow link' },
  { kind: 'fail', words: 'Failed, or no power' },
  { kind: 'ready', words: 'Ready' },
  { kind: 'off', words: 'Empty, or no link' },
]);

/** The words under the legend that say where a part leads. */
export const CHASSIS_HINT = 'Choose a bay, port, slot or supply to open its card.';

/** Which layout drew the picture, for the note under it: "Drawn from the R740's own layout." or the generic words. */
export const layoutWords = (layout) => (layout ? `Drawn from the ${layout.name}'s own layout.` : 'Drawn from what the machine tells of itself: the order may differ from the case.');
