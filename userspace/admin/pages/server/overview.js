// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What the Server page gives the Overview: the rows of its This server card
// (the service tag once the console is unlocked, the BMC with a link to its
// page, the power now with a warning for a supply) and the Power chart of the
// Usage card. Every read is the person's own except the FRU's, which only an
// unlocked administrator gets; a machine with no BMC gives nothing. The part
// imports only models, since the Overview reads it on every visit.

import { formatWatts } from '../../lib/chart-model.js';
import { hasBmc, needsOf } from './model.js';
import { serviceTag } from './inventory-model.js';
import { POWER_CHART } from './power-model.js';

const SERVER = '/api/1/hardware/server';
const FRU = '/api/1/hardware/bmc/fru';

const read = (cx, path) => cx.cache(path, 5000, () => cx.api.get(path).catch(() => null));

/** The BMC row's words: "Dell 3.40", the maker and the firmware. */
const bmcWords = (bmc) => [bmc.maker, bmc.firmware].filter(Boolean).join(' ');

/** What the Health card lists from this page: nothing; the navigation's badge counts what needs a look. */
export const needs = async () => [];

/** The rows of the server card for `server` and `fru` (null when it was not read), `{label, value, order, href, tone, mono}`. */
export function rowsOf(server, fru) {
  if (!hasBmc(server)) return [];
  const rows = [];
  const tag = serviceTag(fru);
  if (tag) rows.push({ label: 'Service tag', value: tag, order: 36, mono: true });
  const address = server.bmc.lan_address;
  rows.push({
    label: 'BMC', value: bmcWords(server.bmc), order: 37, ...(address ? { link: { text: address, href: `https://${address}/` } } : {}),
  });
  if (Number.isFinite(server.power?.watts)) {
    const warn = needsOf(server).find((one) => one.kind === 'supply');
    rows.push({
      label: 'Power now', value: warn ? `${formatWatts(server.power.watts)} · ${warn.words}` : formatWatts(server.power.watts), order: 38, ...(warn ? { tone: warn.tone } : {}),
    });
  }
  return rows;
}

/** The rows of the server card. */
export async function rows(cx) {
  const server = await read(cx, SERVER);
  if (!hasBmc(server)) return [];
  return rowsOf(server, cx.session?.admin === true ? await read(cx, FRU) : null);
}

/**
 * The extra chart of the Usage card, `{chart, link, badge}`, or null: a
 * machine whose BMC reads the power gets the Power chart. `link` is where
 * "Open Power" leads.
 */
export async function usage(cx) {
  const server = await read(cx, SERVER);
  if (!hasBmc(server) || !server.power) return null;
  return { chart: POWER_CHART, link: { href: '/server#power', text: 'Open Power' }, badge: 'New' };
}
