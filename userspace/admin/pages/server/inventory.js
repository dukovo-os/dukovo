// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The Inventory and firmware card: what the parts say of themselves (the
// BMC's FRU, with serial numbers, read once the console is unlocked) with the
// asset tag, which an administrator sets, and the firmware table every reader
// sees. Save as a file keeps both as JSON. What the card says is
// inventory-model.js's.

import { h } from '../../dom.js';
import { stable } from '../../lib/redraw.js';
import { openFormDialog } from '../../lib/form-dialog.js';
import { saveText } from '../../lib/save-file.js';
import {
  button, closingButton, makeCard, textField,
} from './cards.js';
import {
  checkTag, factRows, FACTS_HEAD, firmwareCaption, firmwareRows, FIRMWARE_SHOWN, LOCKED_NOTE, moreFirmwareWords, saveFile,
} from './inventory-model.js';

const TAG = 'hardware.asset-tag';

/** The card, drawn from `ctx` (see page.js). Gives `{element, errors, draw}`. */
export function makeInventory(ctx) {
  const { view } = ctx;
  const card = makeCard('inventory', 'Inventory and firmware');
  const set = stable(card.body);
  let shown = FIRMWARE_SHOWN;

  function facts() {
    const { fru, server } = ctx.data;
    if (fru === null) return h('div', {}, h('h3', {}, FACTS_HEAD), h('p', { class: 'muted' }, ctx.admin ? LOCKED_NOTE : 'An administrator who has unlocked the console sees the serial numbers.'));
    const rows = factRows(fru, server.machine);
    return h('div', {}, h('h3', {}, FACTS_HEAD),
      h('dl', { class: 'rows' }, rows.flatMap((row) => [
        h('dt', {}, row.label),
        h('dd', { class: row.mono ? 'mono wrap' : null },
          row.tag ? [row.value === '' ? h('span', { class: 'muted' }, 'None') : row.value, ctx.admin && [' ', button('Set…', () => openTag(row.value), 'link small', 'tag')]] : row.value),
      ])));
  }

  function firmware() {
    const { rows, total, left } = firmwareRows(ctx.data.firmware, shown);
    return h('div', {}, h('h3', {}, 'Firmware'),
      rows.length === 0
        ? h('p', { class: 'muted' }, ctx.data.firmware === null ? 'The firmware versions could not be read.' : 'The machine tells no firmware versions.')
        : h('div', { class: 'tbl-box' }, h('table', { class: 'tbl stack' },
          h('caption', { class: 'sr-only' }, firmwareCaption(rows.length, total)),
          h('thead', {}, h('tr', {}, ['Part', 'Version', 'Read from'].map((name) => h('th', { scope: 'col' }, name)))),
          h('tbody', {}, rows.map((row) => h('tr', {},
            h('td', { 'data-label': 'Part' }, row.part),
            h('td', { 'data-label': 'Version', class: 'mono' }, row.version),
            h('td', { 'data-label': 'Read from' }, row.from)))))),
      left > 0 && button(moreFirmwareWords(left), () => { shown = total; draw(); }, 'link small', 'more'));
  }

  function draw() {
    card.head();
    const { fru, server, firmware: versions } = ctx.data;
    set([fru === null ? null : factRows(fru, server.machine), versions === null ? null : firmwareRows(versions, shown)], () => [
      h('div', { class: 'sv-inventory' }, facts(), firmware()),
      h('div', { class: 'btns' }, button('Save as a file', () => {
        const file = saveFile(ctx.data.fru, ctx.data.server.machine, ctx.data.firmware, new Date().toISOString());
        saveText(file.name, file.text);
      }, 'small', 'save'))]);
  }

  async function openTag(current) {
    const field = textField('Asset tag', { hint: '1 to 63 letters, digits and signs.', value: current });
    const remove = current !== '' && closingButton('Remove the tag', async (one) => (await ctx.change(TAG, {}, {
      button: one, where: { slot: card.errors }, words: { unlock: 'remove the asset tag', running: 'Removing the asset tag', busy: 'Removing…', done: 'The asset tag is removed.' },
    }, ['admin'])).ok);
    await openFormDialog(view, {
      title: 'Set the asset tag',
      icon: 'info',
      lead: 'The tag your organization gave this server. The BMC keeps it.',
      fields: [field.element, remove],
      label: 'Set the tag',
      command: () => {
        const found = checkTag(field.input.value);
        return found.error ? null : { action: TAG, args: { tag: found.tag } };
      },
      submit: async (one, slot) => {
        const found = checkTag(field.input.value);
        if (found.error) {
          field.fail(found.error);
          return false;
        }
        return (await ctx.change(TAG, { tag: found.tag }, {
          button: one, where: { slot }, words: { unlock: 'set the asset tag', running: 'Setting the asset tag', busy: 'Setting…', done: 'The asset tag is set.' },
        }, ['admin'])).ok;
      },
    });
  }

  return { element: card.element, errors: card.errors, draw };
}
