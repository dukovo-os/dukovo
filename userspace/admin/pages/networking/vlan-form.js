// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The dialogs "Add a VLAN", and the questions that take a VLAN or a bond
// away. Each change is tried (trial-run.js).

import { h, icon } from '../../dom.js';
import { openFormDialog } from '../../lib/form-dialog.js';
import { bondsOf, labelOf, portsOf } from './links-model.js';
import { TRY_SECONDS, tryChange } from './trial-run.js';

const TRIED = 'The change is tried first. If this browser loses the console, it is undone after 2 minutes, unless you keep it.';

const tried = () => h('div', { class: 'banner info' }, icon('info'), h('div', {}, h('p', {}, TRIED)));

/** "Add a VLAN", on `parent` when the button was a bond's own. */
export function addVlan(view, page, { ports, bonds }, parent = null) {
  const choices = [
    ...bondsOf(bonds).map((bond) => ({ name: bond.name, words: bond.name })),
    ...portsOf(ports).filter((port) => !port.bond && !port.bridge)
      .map((port) => ({ name: port.name, words: port.label ? `${labelOf(port)} (${port.name})` : port.name })),
  ];
  const on = h('select', { id: 'vlan-parent', class: 'input' }, choices.map((one) => h('option', { value: one.name }, one.words)));
  on.value = parent ?? choices[0]?.name ?? '';
  const number = h('input', { id: 'vlan-number', class: 'input mono', type: 'text', inputmode: 'numeric', autocomplete: 'off', 'aria-describedby': 'vlan-number-hint' });
  const args = () => ({ parent: on.value, number: Number(number.value) });
  return openFormDialog(view, {
    title: 'Add a VLAN',
    lead: ['A VLAN is a network of its own on the same cable. The switch\'s port must carry it, tagged.'],
    fields: [
      h('div', { class: 'field' }, h('label', { for: on.id }, 'On'), on),
      h('div', { class: 'field' }, h('label', { for: number.id }, 'VLAN number'), number,
        h('span', { class: 'hint', id: 'vlan-number-hint' }, 'From 1 to 4094, as the switch numbers it.')),
      tried(),
    ],
    label: 'Try the VLAN',
    command: () => (/^\d+$/.test(number.value) ? { action: 'network.vlan-add', args: { ...args(), try: TRY_SECONDS } } : null),
    submit: (button, slot) => {
      if (!/^\d+$/.test(number.value)) {
        slot.replaceChildren(h('p', { class: 'msg', role: 'alert' }, icon('warn'), h('span', {}, 'A VLAN number is from 1 to 4094.')));
        return false;
      }
      const { parent: under, number: tag } = args();
      return tryChange(view, page, {
        id: 'network.vlan-add',
        args: args(),
        argv: ['network', 'vlan', 'add', under, String(tag)],
        button,
        where: { slot, fields: { number, parent: on } },
        words: { unlock: `add VLAN ${tag} on ${under}`, running: `Adding VLAN ${tag}` },
      });
    },
  });
}

/** The question before the bond or VLAN `name` is taken away. */
function removeAsk(view, page, { id, name, argv, lead, touches }) {
  return openFormDialog(view, {
    title: `Remove ${name}`,
    icon: 'warn',
    lead: [lead],
    fields: [tried()],
    label: 'Try removing',
    danger: true,
    command: { action: id, args: { name, try: TRY_SECONDS } },
    submit: (button, slot) => tryChange(view, page, {
      id, args: { name }, argv, button, where: { slot }, words: { unlock: `remove ${name}`, running: `Removing ${name}` }, touches,
    }),
  });
}

export const removeBond = (view, page, bond) => removeAsk(view, page, {
  id: 'network.bond-remove',
  name: bond.name,
  argv: ['network', 'bond', 'remove', bond.name],
  lead: `Its ports become cards of their own again, and ${bond.name}'s addresses and VLANs go with it.`,
  touches: [bond.name, ...bond.ports.map((one) => one.name)],
});

export const removeVlan = (view, page, name) => removeAsk(view, page, {
  id: 'network.vlan-remove',
  name,
  argv: ['network', 'vlan', 'remove', name],
  lead: `${name} and its addresses are taken away. The interface under it is not touched.`,
  touches: [name],
});
