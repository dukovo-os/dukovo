// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// Networking's page of the key server (ADR 0983): /networking/key-server,
// one card: whether it is on, the addresses to give another computer, its
// keys, and turning it on and off, making new keys and removing old ones. It
// reads `key-server status --json`, which is an administrator's.

import { h, icon, sheet } from '../../dom.js';
import { COPIED, PRESS_CTRL_C, copyText } from '../../lib/copy.js';
import { openFormDialog } from '../../lib/form-dialog.js';
import { capital } from '../../lib/hold-words.js';
import { counted } from '../../lib/size-words.js';
import { ask } from '../../shell/dialogs.js';
import {
  adminReader, listBox, makeCard, unlocked,
} from '../security/card.js';

/** The Unix seconds of a time the command says. */
const seconds = (text) => Math.floor(Date.parse(text) / 1000);

/** How often the state is read again while the page is shown. */
const READ_MS = 15_000;

export async function show(view) {
  view.head({ title: 'Key server', crumbs: [{ title: 'Networking', path: '/networking' }], commands: true });
  // The cards' frame is the Security page's.
  await sheet('/pages/security/sec.css');
  const card = makeCard('keys', 'Disks of other computers');
  let reader = null;

  /** Asks to unlock, asks again where something is lost, and runs the action. */
  const change = (words, id, args, done, question = null) => async (event) => {
    const { currentTarget: button } = event;
    if (!(await unlocked(view, words))) return;
    if (question !== null) {
      const choice = await ask({
        title: question.title,
        words: question.words,
        iconName: 'warn',
        choices: [{ label: 'Cancel', value: 'no', kind: 'default', safe: true }, { label: question.yes, value: 'yes', kind: question.kind }],
      });
      if (choice !== 'yes') return;
    }
    const result = await view.api.run(id, args, { button, where: { slot: card.errors }, words: { unlock: words, done } });
    if (result.ok) reader.read();
  };

  const button = (action, label, run, kind = '') => h('button', {
    class: `btn ${kind}`.trim(), type: 'button', 'data-action': action, onclick: run,
  }, label);

  /** Turns the server on, on the port the person types or the one it has. */
  async function turnOn(port) {
    if (!(await unlocked(view, 'turn the key server on'))) return;
    const input = h('input', { type: 'number', id: 'ks-port', min: '1', max: '65535', value: String(port) });
    const done = await openFormDialog(view, {
      title: 'Turn the key server on',
      icon: 'key',
      lead: ['Other computers on your network can then open their encrypted disks by themselves while this one answers.'],
      fields: [h('div', { class: 'field' }, h('label', { for: 'ks-port' }, 'Port'), input)],
      label: 'Turn on',
      async submit(submitButton, slot) {
        const result = await view.api.run('key-server.on', { port: Number(input.value) }, {
          button: submitButton, where: { slot }, words: { unlock: 'turn the key server on', done: 'The key server is on.' },
        });
        return result.ok;
      },
    });
    if (done) reader.read();
  }

  function addressRow(address) {
    const shown = h('code', {}, address);
    const said = h('span', { class: 'muted', role: 'status' });
    const copy = h('button', { class: 'btn small', type: 'button', 'aria-label': `Copy ${address}` }, 'Copy');
    copy.addEventListener('click', async () => {
      said.textContent = (await copyText(address, shown)) ? COPIED : PRESS_CTRL_C;
    });
    return [[shown, ' ', said], copy];
  }

  function keyRow(key) {
    const words = [
      key.since && `since ${view.time.when(seconds(key.since))}`,
      key.last_used ? `last used ${view.time.relative(seconds(key.last_used))}` : 'never used',
      key.asked_today > 0 && `asked ${counted(key.asked_today, 'time')} today`,
    ].filter(Boolean).join(' · ');
    return [
      [h('code', {}, key.thumbprint), h('small', {}, capital(words))],
      !key.in_use && button('key-server-forget', 'Remove…', change('remove an old key', 'key-server.forget', { thumbprint: key.thumbprint }, 'The key is removed.', {
        title: 'Remove this old key?',
        words: 'A computer that still uses it asks for its passphrase at its next start.',
        yes: 'Remove it',
        kind: 'danger',
      }), 'small'),
    ];
  }

  function keys(status) {
    const now = status.keys.filter((key) => key.in_use);
    const old = status.keys.filter((key) => !key.in_use);
    return [
      now.length > 0 && h('h3', {}, 'Key in use'),
      now.length > 0 && h('p', {}, 'Compare this with what the other computer shows.'),
      now.length > 0 && listBox('Key in use', now.map(keyRow)),
      old.length > 0 && h('h3', {}, 'Old keys that still answer'),
      old.length > 0 && listBox('Old keys that still answer', old.map(keyRow)),
    ];
  }

  function draw(status) {
    const state = status.running ? 'On' : status.on ? 'On, but it does not answer. Look at its log.' : 'Off';
    return [
      h('p', {}, h('b', {}, state), status.on || status.running ? h('span', { class: 'muted' }, ` (port ${status.port})`) : null),
      (status.on || status.running) && h('h3', {}, 'Address to give another computer'),
      (status.on || status.running) && (status.addresses.length > 0
        ? listBox('Addresses', status.addresses.map(addressRow))
        : h('div', { class: 'banner warn' }, icon('warn'), h('div', {}, h('p', {}, 'This computer is on no network now.')))),
      ...keys(status),
      h('div', { class: 'btns' },
        status.on
          ? button('key-server-off', 'Turn off…', change('turn the key server off', 'key-server.off', {}, 'The key server is off.', {
            title: 'Turn the key server off?',
            words: 'Other computers that use it ask for their passphrase at their next start.',
            yes: 'Turn it off',
            kind: 'danger',
          }))
          : button('key-server-on', 'Turn on…', () => turnOn(status.port), 'default'),
        status.keys.length > 0 && button('key-server-rotate', 'Make new keys…', change('make new keys', 'key-server.rotate', {}, 'The server has new keys.', {
          title: 'Make new keys?',
          words: 'New computers use the new keys. The old ones still answer for computers set up with them.',
          yes: 'Make new keys',
        }))),
      h('p', { class: 'muted small' }, 'A key server does not protect against somebody who takes a computer and also sits on your network. Encrypt this computer\'s own disk too.'),
    ];
  }

  reader = adminReader(view, card, {
    action: 'key-server.show',
    every: READ_MS,
    words: {
      unlock: 'see the key server',
      reader: 'Administrators see the key server.',
      locked: 'Unlock to see the key server.',
      failed: 'The key server could not be read.',
      missing: 'This server gets a key server with a later update of Dukovo.',
    },
    draw,
  });
  view.main.append(h('div', { class: 'sec' }, card.element));
  await reader.load();
}
