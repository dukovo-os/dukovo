// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The head of the Server page: its buttons (Blink, with the lengths of
// model.js, Open the BMC's page, Restart into) and the row of facts under it
// (the model, the service tag once unlocked, the BMC, how long the machine
// has run, and the rack location with Change). What they say is model.js's.

import { h } from '../../dom.js';
import { openFormDialog } from '../../lib/form-dialog.js';
import { menu } from '../../shell/menus.js';
import { upWords } from '../hardware/model.js';
import { closingButton, button, textField } from './cards.js';
import {
  BLINK_CHOICES, BOOT_CHOICES, checkRack, factRows,
} from './model.js';
import { serviceTag } from './inventory-model.js';

const IDENTIFY = 'hardware.identify';
const RACK = 'hardware.server-rack';

/** A menu button drawn as the console's other buttons. */
function menuButton(label, name, items) {
  const made = menu({ label, content: [name, h('span', { 'aria-hidden': 'true' }, ' ▾')], items });
  made.button.setAttribute('class', 'btn');
  return made.element;
}

/** The buttons of the head for `server`, an administrator's only; `restartInto(device)` sets the next start and restarts. */
export function headButtons(ctx, server, { restartInto }) {
  const address = server.bmc?.lan_address;
  const link = address && h('a', { class: 'btn', href: `https://${address}/`, target: '_blank', rel: 'noopener noreferrer' }, 'Open the BMC\'s page');
  if (!ctx.admin) return [link].filter(Boolean);
  const blink = menuButton('Blink the identify light', 'Blink', () => BLINK_CHOICES.map((choice) => ({
    label: choice.label,
    onSelect: () => ctx.change(IDENTIFY, { length: choice.length }, {
      where: { slot: ctx.view.slot },
      words: { unlock: 'light the identify light', running: 'Setting the identify light', busy: 'Setting…', done: choice.done },
    }),
  })));
  const into = menuButton('Restart into', 'Restart into…', () => BOOT_CHOICES.map((choice) => ({ label: choice.label, onSelect: () => restartInto(choice.device) })));
  return [blink, link, into].filter(Boolean);
}

async function openRack(ctx) {
  const current = ctx.data.server.machine?.rack ?? '';
  const field = textField('Rack location', { hint: 'Where the server sits, such as Rack B4, U12.', value: current });
  const remove = current !== '' && closingButton('Remove the location', async (one) => (await ctx.change(RACK, {}, {
    button: one, where: { slot: ctx.view.slot }, words: { unlock: 'remove the rack location', running: 'Removing the location', busy: 'Removing…', done: 'The rack location is removed.' },
  })).ok);
  await openFormDialog(ctx.view, {
    title: 'Set the rack location',
    icon: 'info',
    lead: 'The console keeps the location on this machine, in its settings.',
    fields: [field.element, remove],
    label: 'Set the location',
    command: () => {
      const found = checkRack(field.input.value);
      return found.error ? null : { action: RACK, args: { rack: found.rack } };
    },
    submit: async (one, slot) => {
      const found = checkRack(field.input.value);
      if (found.error) {
        field.fail(found.error);
        return false;
      }
      return (await ctx.change(RACK, { rack: found.rack }, {
        button: one, where: { slot }, words: { unlock: 'set the rack location', running: 'Setting the location', busy: 'Setting…', done: 'The rack location is set.' },
      })).ok;
    },
  });
}

/** What the facts' row says, from `ctx.data`. */
export function factsOf(ctx) {
  const { server, fru } = ctx.data;
  return factRows(server, { tag: serviceTag(fru), admin: ctx.admin, up: upWords(server.machine?.up_seconds) });
}

/** The facts' row of `rows` (`factsOf`). */
export function makeFacts(ctx, rows) {
  return h('dl', { class: 'sv-factrow' }, rows.map((row) => h('div', {},
    h('dt', {}, row.label),
    h('dd', { class: row.mono ? 'mono' : null }, row.muted ? h('span', { class: 'muted' }, row.value) : row.value,
      row.change && [' ', button('Change', () => openRack(ctx), 'link small', 'rack')]))));
}
