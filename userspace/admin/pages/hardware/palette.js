// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What the palette finds of the hardware: the check, with the state of its
// last result to filter by (`state:warning`), the temperatures, and, for an
// administrator, what uses power, the sleep, the restart and the shut down,
// each of which opens its card to ask first, and sharing a hardware profile,
// which opens its dialog.

// The states the last result is in, the ones to look at first.
export const STATES = ['failed', 'warning', 'passed'];

/**
 * The rows for the last check `last` (`GET /api/1/hardware/check`), whether
 * `admin` may restart, and whether `shares`, that is, report.toml lets a
 * hardware profile be sent.
 */
export function itemsOf(last, admin, shares = true) {
  const checks = Array.isArray(last?.checks) ? last.checks : [];
  const state = STATES.find((word) => checks.some((one) => one.result === word)) ?? null;
  return [
    {
      key: 'check', title: 'Check the hardware', detail: state ? `The last check ${state === 'passed' ? 'passed' : `has ${state === 'failed' ? 'a failure' : 'a warning'}`}` : 'Not checked yet', state, href: '/hardware#check',
    },
    {
      key: 'temps', title: 'Temperatures', detail: 'What the sensors and the disks read now, and the highest of 30 days', href: '/hardware#temps',
    },
    ...(admin ? [
      { key: 'use', title: 'What uses power', detail: 'The performance profile, what the machine draws and the programs that use it', href: '/hardware#use' },
      { key: 'sleep', title: 'Put this machine to sleep…', detail: 'Now, or when nobody has used it for a while', href: '/hardware#sleep' },
      { key: 'restart', title: 'Restart this machine…', detail: 'It restarts a minute after you ask', href: '/hardware#power' },
      { key: 'shutdown', title: 'Shut down this machine…', detail: 'It stays off until someone turns it on', href: '/hardware#power' },
    ] : []),
    ...(admin && shares ? [{ key: 'share', title: 'Share hardware profile', detail: 'You see every line before anything is sent', href: '/hardware#share' }] : []),
  ];
}

const read = (cx, path) => cx.cache(path, 5000, () => cx.api.get(path).catch(() => null));

/** A row for each memory slot (`map`, which only an unlocked administrator is told), PCIe slot and, of two or more, processor. */
export function partsOf(map, devices, processors) {
  const found = [];
  for (const group of map?.groups ?? []) {
    for (const slot of group.slots ?? []) {
      found.push({
        key: `dimm-${slot.slot}`, title: `Memory slot ${slot.slot}`, detail: slot.module ? 'Its module and errors' : 'Empty', href: '/hardware#memorymap',
      });
    }
  }
  for (const device of devices?.devices ?? []) {
    if (/^Slot /.test(device.place ?? '') && !found.some((one) => one.key === device.place)) {
      found.push({
        key: device.place, title: `PCIe ${device.place.toLowerCase()}`, detail: device.name ?? '', href: '/hardware#devices',
      });
    }
  }
  if (processors?.processors?.length > 1) {
    for (const one of processors.processors) {
      found.push({
        key: `processor-${one.processor}`, title: `Processor ${one.processor}`, detail: one.model ?? '', href: '/hardware#processors',
      });
    }
  }
  return found;
}

export const providers = [{
  group: 'Hardware',
  kind: 'hardware',
  filters: { state: STATES },
  items: async (cx) => {
    const admin = cx.session?.admin === true;
    // One that cannot be read offers the dialog, which says why it cannot draft.
    const [last, profiles] = await Promise.all([
      read(cx, '/api/1/hardware/check'), admin ? cx.api.get('/api/1/hardware/profiles').catch(() => null) : null,
    ]);
    return itemsOf(last, admin, profiles?.enabled !== false);
  },
}, {
  group: 'Hardware parts',
  kind: 'hardware-part',
  items: async (cx) => partsOf(...await Promise.all([
    cx.session?.admin === true ? read(cx, '/api/1/hardware/memory') : null, read(cx, '/api/1/hardware/devices'), read(cx, '/api/1/hardware/processors'),
  ])),
}];
