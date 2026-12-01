// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What the Server page tells the navigation (design 3.5): its entry is listed
// only on a machine with a BMC (`show`), and its badge counts the supplies,
// fans, bays and the log that need a person. The read is the person's own,
// and the shell makes it at its start and when an event may have changed it.
// The part imports only the model, since the shell reads it on every visit.

import { badgeOf, hasBmc } from './model.js';

const SERVER = '/api/1/hardware/server';

/** The badge of an answer of `hardware server`, with `show: true` on a machine that has a BMC; null on one that has none or could not be read. */
export function badgeFor(server) {
  return hasBmc(server) ? { count: 0, ...badgeOf(server), show: true } : null;
}

export async function count(cx) {
  return badgeFor(await cx.cache(SERVER, 5000, () => cx.api.get(SERVER).catch(() => null)));
}
