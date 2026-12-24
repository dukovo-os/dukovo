// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The Management controller card: what the BMC is and where it answers, its
// clock and watchdog (an unlocked administrator reads those), and the three
// changes: its address, checked from this machine before it is kept, its
// clock set from this machine's, and a reset. What each says is
// controller-model.js's. The address change is a task that runs for up to
// two minutes, which the Tasks drawer follows.

import { fill, h } from '../../dom.js';
import { openFormDialog } from '../../lib/form-dialog.js';
import { stable } from '../../lib/redraw.js';
import { button, makeCard, textField } from './cards.js';
import {
  answersPill, CHECK_NOTE, checkAddress, controllerRows, LOCKED_NOTE, NO_CHECK_WARNING, RESET_LEAD,
} from './controller-model.js';

const ADDRESS = 'hardware.bmc-address';
const CLOCK = 'hardware.bmc-clock';
const RESET = 'hardware.bmc-reset';

/** A set of radio buttons that choose one of `choices` (`{value, label}`) and give it with `value()`; `changed` is called when the choice moves. */
function choose(name, choices, current, changed) {
  const inputs = choices.map((choice) => h('input', { type: 'radio', name, value: choice.value, checked: choice.value === current }));
  for (const one of inputs) one.addEventListener('change', changed);
  return {
    element: h('div', { class: 'field', role: 'radiogroup', 'aria-label': 'How the BMC gets its address' },
      ...choices.map((choice, at) => h('label', { class: 'sv-choice' }, inputs[at], choice.label))),
    value: () => inputs.find((one) => one.checked)?.value ?? current,
  };
}

/** The card, drawn from `ctx` (see page.js). Gives `{element, errors, draw, openAddress, openReset}`. */
export function makeController(ctx) {
  const { view } = ctx;
  const card = makeCard('bmc', 'Management controller');
  const set = stable(card.body);

  function draw() {
    const { server, bmc } = ctx.data;
    const now = Math.floor(Date.now() / 1000);
    card.head(answersPill(server.bmc, now, view.time));
    const rows = controllerRows(bmc, server.bmc, view.time);
    set([rows, bmc === null], () => [
      h('p', { class: 'small muted' }, 'Read inside this machine over IPMI, so it needs no BMC cable or password.'),
      h('dl', { class: 'rows' }, rows.flatMap((row) => [h('dt', {}, row.label), h('dd', { class: row.mono ? 'mono wrap' : null }, row.value)])),
      ctx.admin && bmc !== null && button('Set the BMC\'s clock from this machine', (one) => setClock(one), 'link small', 'clock'),
      ctx.admin && bmc !== null && ctx.view.api.inline(CLOCK, {}),
      ctx.admin && bmc === null && h('p', { class: 'small muted' }, LOCKED_NOTE),
      ctx.admin && h('p', { class: 'small muted' }, CHECK_NOTE),
      ctx.admin && h('div', { class: 'btns' },
        button('Change the address…', () => openAddress(), '', 'address'),
        button('Reset the BMC…', () => openReset(), '', 'reset'))]);
  }

  async function setClock(one) {
    await ctx.change(CLOCK, {}, {
      button: one, where: { slot: card.errors }, words: { unlock: 'set the BMC\'s clock', running: 'Setting the BMC\'s clock', busy: 'Setting…', done: 'The BMC\'s clock is set.' },
    }, ['server', 'admin']);
  }

  async function openAddress() {
    const { lan } = ctx.data.bmc ?? {};
    const mode = choose('bmc-mode', [{ value: 'static', label: 'A fixed address' }, { value: 'dhcp', label: 'From a DHCP server' }], lan?.source === 'dhcp' ? 'dhcp' : 'static', () => show());
    const address = textField('Address', { value: lan?.address ?? '', hint: 'Such as 10.0.30.41.' });
    const prefix = textField('Prefix length', { value: lan?.prefix ? String(lan.prefix) : '24', inputmode: 'numeric', hint: 'Such as 24 for 255.255.255.0.' });
    const gateway = textField('Gateway', { value: lan?.gateway ?? '', hint: 'The router, or empty.' });
    const fixed = h('div', {}, address.element, prefix.element, gateway.element);
    const check = h('input', { type: 'checkbox', id: 'sv-check', checked: true });
    const warning = h('p', { class: 'hint', role: 'status' });
    const fields = { address, prefix, gateway };
    const show = () => {
      fixed.hidden = mode.value() === 'dhcp';
    };
    const sync = () => {
      fill(warning, check.checked ? '' : NO_CHECK_WARNING);
    };
    check.addEventListener('change', sync);
    show();
    const read = () => checkAddress({
      mode: mode.value(), address: address.input.value, prefix: prefix.input.value, gateway: gateway.input.value, check: check.checked,
    });
    await openFormDialog(view, {
      title: 'Change the BMC\'s address',
      icon: 'info',
      lead: [CHECK_NOTE, 'It takes up to two minutes; the Tasks drawer shows how it goes.'],
      fields: [mode.element, fixed,
        h('div', { class: 'field' }, h('label', { class: 'sv-choice' }, check, 'Check the new address from this machine'), warning)],
      label: 'Change the address',
      command: () => {
        const found = read();
        return found.error ? null : { action: ADDRESS, args: found };
      },
      submit: async (one, slot) => {
        const found = read();
        if (found.error) {
          fields[found.field].fail(found.error);
          return false;
        }
        return (await ctx.change(ADDRESS, found, {
          button: one,
          where: { slot },
          words: { unlock: 'change the BMC\'s address', running: 'Changing the BMC\'s address', busy: 'Starting…', done: 'The BMC\'s address is changed.' },
        }, ['server', 'admin'])).ok;
      },
    });
  }

  async function openReset() {
    await openFormDialog(view, {
      title: 'Reset the BMC',
      icon: 'warn',
      lead: RESET_LEAD,
      label: 'Reset the BMC',
      danger: true,
      command: { action: RESET, args: {} },
      submit: async (one, slot) => (await ctx.change(RESET, {}, {
        button: one,
        where: { slot },
        words: { unlock: 'reset the BMC', running: 'Resetting the BMC', busy: 'Starting…', done: 'The BMC is reset.' },
      }, ['server', 'admin'])).ok,
    });
  }

  return {
    element: card.element, errors: card.errors, draw, openAddress, openReset,
  };
}
