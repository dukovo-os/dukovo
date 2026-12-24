// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The dialogs "Add a bond" and "Change" a bond: its ports, how they share
// the work and, for LACP, how traffic is spread and how often the switch is
// spoken to. Both are tried (trial-run.js). The words are links-model.js's.

import { fill, h, icon } from '../../dom.js';
import { openFormDialog } from '../../lib/form-dialog.js';
import {
  freePorts, HASHES, labelOf, MODES, modeName, newBondName, notOfferedWords, portChoiceWords, portsOf, bondsOf, waitingWords,
} from './links-model.js';
import { TRY_SECONDS, tryChange } from './trial-run.js';

const NAME_HINT = 'A bond is tried first. If this browser loses the console, it is undone after 2 minutes, unless you keep it.';

/** A radio or check box in the console's boxed form, with `title` over `note`. */
function boxed(className, input, title, note) {
  const label = h('label', { class: className }, input, h('span', { class: 'net-choice' }, h('b', {}, title), note && h('span', { class: 'small muted' }, note)));
  return label;
}

/** Keeps the box's look in step with what is chosen. */
const mark = (inputs) => {
  for (const input of inputs) input.closest('label').classList.toggle('on', input.checked);
};

/**
 * The fields of a bond's form. `ports` are offered, with `chosen` ticked;
 * `bond` is the bond being changed, or null for a new one.
 */
function fieldsOf(all, ports, bond, name) {
  const chosen = new Set(bond ? bond.ports.map((one) => one.name) : []);
  const boxes = ports.map((port) => {
    const input = h('input', { type: 'checkbox', name: 'port', value: port.name, checked: chosen.has(port.name) });
    return {
      port,
      input,
      label: boxed('check boxed', input, labelOf(port), [h('span', { class: 'mono' }, port.name), ` · ${portChoiceWords(port)}`]),
    };
  });
  const offered = notOfferedWords(all, ports);
  const waiting = h('div', {});
  const portsBox = h('fieldset', { class: 'choices net-choices' }, h('legend', {}, 'Ports'),
    boxes.map((one) => one.label), offered && h('p', { class: 'hint' }, offered), waiting);

  const modes = MODES.map((mode) => {
    const input = h('input', { type: 'radio', name: 'mode', value: mode.id, checked: mode.id === (bond?.mode ?? 'active-backup') });
    return { id: mode.id, input, label: boxed('radio-card', input, mode.name, mode.note) };
  });
  // A bond in a mode the console does not make keeps it unless one is chosen here.
  const kept = bond && !MODES.some((mode) => mode.id === bond.mode)
    ? h('p', { class: 'hint' }, `It is in the mode "${modeName(bond.mode)}" now, and stays in it unless you choose one above.`)
    : null;
  const modeBox = h('fieldset', { class: 'choices net-choices' }, h('legend', {}, 'How the ports share the work'),
    modes.map((one) => one.label), kept,
    h('details', {}, h('summary', {}, 'Other modes'),
      h('p', { class: 'small muted' }, 'Each port in turn, by a fixed rule, or every port at once. They are for special cases, and most switches handle them badly.')));

  const hash = h('select', { id: 'bond-hash', class: 'input', 'aria-describedby': 'bond-hash-hint' },
    HASHES.map((one) => h('option', { value: one.id }, one.name)));
  hash.value = bond?.hash ?? 'layer3+4';
  const rates = [['fast', 'Fast: a word with the switch every second'], ['slow', 'Slow: every 30 seconds']].map(([id, words]) => {
    const input = h('input', { type: 'radio', name: 'rate', value: id, checked: id === (bond?.rate ?? 'fast') });
    return { id, input, label: h('label', { class: 'net-inline' }, input, words) };
  });
  const primary = h('select', { id: 'bond-primary', class: 'input', 'aria-describedby': 'bond-primary-hint' });
  const lacpBox = h('fieldset', { class: 'choices net-choices' }, h('legend', {}, 'For LACP'),
    h('div', { class: 'net-two' },
      h('div', { class: 'field' }, h('label', { for: hash.id }, 'Spread traffic by'), hash,
        h('span', { class: 'hint', id: 'bond-hash-hint' }, 'Address and port spreads most traffic evenly. By hardware address, everything through one router goes over one port.')),
      h('fieldset', { class: 'choices net-rate' }, h('legend', {}, 'LACP rate'), rates.map((one) => one.label),
        h('span', { class: 'hint' }, 'Fast notices a dead port in 3 seconds, slow in 90. Set the switch the same.'))),
    h('div', { class: 'field net-primary' }, h('label', { for: primary.id }, 'Primary port'), primary,
      h('span', { class: 'hint', id: 'bond-primary-hint' }, 'Only for one active, the others wait.')));

  const picked = () => boxes.filter((one) => one.input.checked).map((one) => one.port);
  const mode = () => modes.find((one) => one.input.checked)?.id ?? bond.mode;

  let drawn = false;

  /** Draws what depends on the choices: the ports with no link, the fields a mode has and the primary port's choices. */
  function follow() {
    mark([...boxes, ...modes].map((one) => one.input));
    fill(waiting, waitingWords(picked()).map((words) => h('p', {},
      h('span', { class: 'st warn' }, words.lead), ' ', h('span', { class: 'small' }, words.rest))));
    const lacp = mode() === '802.3ad';
    hash.disabled = !(lacp || mode() === 'balance-xor');
    for (const one of rates) one.input.disabled = !lacp;
    const backup = mode() === 'active-backup';
    // The bond's own when the form opens, then what is chosen here.
    const before = drawn ? primary.value : bond?.primary ?? '';
    drawn = true;
    fill(primary, h('option', { value: '' }, 'None'), picked().map((port) => h('option', { value: port.name }, labelOf(port))));
    primary.value = picked().some((port) => port.name === before) ? before : '';
    primary.disabled = !backup;
  }

  const nameField = bond ? null : h('input', { id: 'bond-name', class: 'input mono', type: 'text', value: name, autocomplete: 'off', spellcheck: 'false' });
  const nodes = [
    nameField && h('div', { class: 'field net-name' }, h('label', { for: nameField.id }, 'Name'), nameField),
    portsBox, modeBox, lacpBox,
    h('div', { class: 'banner info' }, icon('info'), h('div', {}, h('p', {}, NAME_HINT))),
  ].filter(Boolean);
  // Drawn once the boxes are in place, and again at each choice.
  for (const node of nodes) node.addEventListener('change', follow);

  return {
    nodes,
    follow,
    nameField,
    values() {
      const now = mode();
      return {
        name: bond?.name ?? nameField.value.trim(),
        ports: picked().map((port) => port.name),
        mode: now,
        hash: hash.disabled ? null : hash.value,
        rate: now === '802.3ad' ? rates.find((one) => one.input.checked)?.id ?? null : null,
        primary: now === 'active-backup' ? primary.value || 'none' : null,
      };
    },
  };
}

/** The words of `network bond add` for `values`, as the trial's banner reads them. */
const addArgs = (values) => {
  const args = { name: values.name, ports: values.ports.join(' '), mode: values.mode };
  if (values.hash) args.hash = values.hash;
  if (values.rate) args.rate = values.rate;
  if (values.primary && values.primary !== 'none') args.primary = values.primary;
  return args;
};

/** Only what differs from `bond`, for `network bond set`. */
export function setArgs(bond, values) {
  const args = { name: bond.name };
  // The bond and the port answers may name the ports in different orders.
  const set = (names) => [...names].sort().join(' ');
  if (set(bond.ports.map((one) => one.name)) !== set(values.ports)) args.ports = values.ports.join(' ');
  if (values.mode !== bond.mode) args.mode = values.mode;
  if (values.hash && values.hash !== bond.hash) args.hash = values.hash;
  if (values.rate && values.rate !== bond.rate) args.rate = values.rate;
  if (values.primary && values.primary !== (bond.primary ?? 'none')) args.primary = values.primary;
  return args;
}

/** A problem said in the dialog, where the server would say one. */
function refuse(slot, words) {
  fill(slot, h('p', { class: 'msg', role: 'alert' }, icon('warn'), h('span', {}, words)));
  return false;
}

/** "Add a bond". `page` is `{banner, reread}`; `answers` are the port and bond answers. */
export function addBond(view, page, { ports, bonds }) {
  const all = portsOf(ports);
  const form = fieldsOf(all, freePorts(all), null, newBondName(bondsOf(bonds), all));
  const opened = openFormDialog(view, {
    title: 'Add a bond',
    wide: true,
    lead: [h('p', { class: 'small muted' }, 'A bond joins ports into one link, for more speed, a spare, or both.')],
    fields: form.nodes,
    label: 'Try the bond',
    command: () => ({ action: 'network.bond-add', args: { ...addArgs(form.values()), try: TRY_SECONDS } }),
    submit: (button, slot) => {
      const values = form.values();
      if (values.ports.length === 0) return refuse(slot, 'Choose at least one port for the bond.');
      return tryChange(view, page, {
        id: 'network.bond-add',
        args: addArgs(values),
        argv: ['network', 'bond', 'add', values.name],
        button,
        where: { slot, fields: { name: form.nameField } },
        words: { unlock: `add the bond ${values.name}`, running: `Adding ${values.name}` },
        touches: values.ports,
      });
    },
  });
  form.follow();
  return opened;
}

/** "Change" the bond `bond`. */
export function changeBond(view, page, bond, { ports }) {
  const all = portsOf(ports);
  const form = fieldsOf(all, freePorts(all, bond.name), bond, bond.name);
  const opened = openFormDialog(view, {
    title: `Change ${bond.name}`,
    wide: true,
    fields: form.nodes,
    label: 'Try the change',
    command: () => ({ action: 'network.bond-set', args: { ...setArgs(bond, form.values()), try: TRY_SECONDS } }),
    submit: (button, slot) => {
      const values = form.values();
      if (values.ports.length === 0) return refuse(slot, 'A bond has at least one port. To take the bond away, use Remove.');
      const args = setArgs(bond, values);
      if (Object.keys(args).length === 1) return refuse(slot, 'Nothing is changed yet.');
      return tryChange(view, page, {
        id: 'network.bond-set',
        args,
        argv: ['network', 'bond', 'set', bond.name],
        button,
        where: { slot },
        words: { unlock: `change ${bond.name}`, running: `Changing ${bond.name}` },
        touches: [bond.name, ...bond.ports.map((one) => one.name), ...values.ports],
      });
    },
  });
  form.follow();
  return opened;
}
