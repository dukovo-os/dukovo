// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What the palette finds of the server: Blink this server, Restart into BIOS
// setup, the BMC's event log, the BMC's clock, a new BMC account, and the
// parts by name ("Bay 4", "PSU 2", "Slot 3"). Only a machine with a BMC has
// any, and the changes only for an administrator. A change opens the Server
// page with `do=` in its address, which asks the page to open that dialog.

import { backOf, frontOf, layoutOf } from './chassis-model.js';
import { hasBmc } from './model.js';

const SERVER = '/api/1/hardware/server';

/** The rows for `server` (`hardware server --json`) and whether `admin` may change things. */
export function itemsOf(server, admin) {
  if (!hasBmc(server)) return [];
  const layout = layoutOf(server.machine);
  const items = [
    {
      key: 'events', title: 'Show the BMC\'s event log', detail: 'What the server\'s controller has recorded', href: '/server#events',
    },
  ];
  if (admin) {
    items.unshift(
      { key: 'blink', title: 'Blink this server', detail: 'Light the identify light to find it in a rack', href: '/server?do=blink' },
      { key: 'bios', title: 'Restart into BIOS setup', detail: 'The next start opens the firmware\'s setup', href: '/server?do=restart-into' },
    );
    items.push(
      { key: 'clock', title: 'Show the BMC\'s clock', detail: 'Where it is set from this machine\'s clock', href: '/server?do=clock' },
      { key: 'account', title: 'Add a BMC account', detail: 'Someone who signs in to the BMC itself', href: '/server?do=add-account' },
    );
  }
  const front = frontOf(server, layout);
  const back = backOf(server, layout);
  const parts = [
    ...front.bays.filter((bay) => !bay.empty).map((bay) => ({ name: bay.name, detail: bay.label, href: '/server#chassis' })),
    ...back.supplies.filter((one) => !one.empty).map((one) => ({ name: one.name, detail: one.label, href: '/server#power' })),
    ...back.slots.filter((slot) => !slot.empty).map((slot) => ({ name: slot.name, detail: `${slot.device}`, href: '/server#chassis' })),
  ];
  for (const part of parts) items.push({ key: `part-${part.name}`, title: part.name, detail: part.detail, href: part.href });
  return items;
}

export const providers = [{
  group: 'Server',
  kind: 'server',
  filters: {},
  items: async (cx) => itemsOf(await cx.cache(SERVER, 5000, () => cx.api.get(SERVER).catch(() => null)), cx.session?.admin === true),
}];
