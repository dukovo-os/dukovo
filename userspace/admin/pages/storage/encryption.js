// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// Storage's page of the system's disk (ADR 0978): /storage/encryption, with
// one card: whether the disk is encrypted, how far that is, what opens it at
// the start, and the changes to that. It reads `encrypt status system
// --json`, which is root's, so an administrator unlocks to see it, and reads
// it again while it is shown, so that the progress moves.

import { h, icon, sheet } from '../../dom.js';
import { capital } from '../../lib/hold-words.js';
import { adminReader, makeCard, unlocked } from '../security/card.js';
import {
  keyServersOf, opensIt, progressOf, securityKeysOf, stateWords,
} from './encryption-model.js';
import { copyBox } from '../snapshots/copy-box.js';

/** The command that adds a security key, for a terminal at the computer. */
const KEY_COMMAND = 'elevate encrypt security-key add';

/** How often the state is read again while the page is shown. */
const READ_MS = 5_000;

export async function show(view) {
  view.head({ title: 'Encryption', crumbs: [{ title: 'Storage', path: '/storage' }], commands: true });
  // The cards' frame is the Security page's.
  await sheet('/pages/security/sec.css');
  const card = makeCard('disk', 'This computer\'s disk');
  let reader = null;

  /** The dialogs are read when the first is asked for. */
  const dialogs = () => import('./encryption-dialogs.js');

  /** Asks to unlock, then runs `open` of the dialogs. */
  const opening = (words, open) => async (event) => {
    const where = { button: event.currentTarget, errors: card.errors };
    if (!(await unlocked(view, words))) return;
    await open(await dialogs(), where);
  };

  const button = (action, label, words, open) => h('button', {
    class: 'btn', type: 'button', 'data-action': action, onclick: opening(words, open),
  }, label);

  async function restart() {
    const { restartNow } = await import('../../lib/restart.js');
    await restartNow(view, { why: 'The disk is encrypted from this start on.' });
  }

  function bar(progress) {
    const meter = h('div', {
      class: 'meter', role: 'progressbar', 'aria-label': 'Encrypting the disk', 'aria-valuemin': '0', 'aria-valuemax': '100', 'aria-valuenow': String(progress.percent),
    }, h('i'));
    meter.style.setProperty('--v', String(progress.percent));
    return [
      meter,
      h('p', {}, progress.words),
      progress.stopped && h('div', { class: 'banner warn' }, icon('warn'), h('div', {}, h('p', {}, `It stopped until the next start: ${progress.stopped}`))),
    ];
  }

  function openingRows(report) {
    return [
      h('dl', { class: 'rows' }, ...opensIt(report).flatMap(([label, words]) => [h('dt', {}, label), h('dd', {}, words)])),
      report.tpm_problem && h('div', { class: 'banner warn' }, icon('warn'), h('div', {}, h('p', {}, `The next start asks for the passphrase: ${report.tpm_problem}`))),
      h('div', { class: 'btns' },
        button('encryption-passphrase', 'Change the passphrase…', 'change the disk\'s passphrase', (d) => d.openPassphrase(view, reader)),
        button('encryption-key', 'New recovery key…', 'make a new recovery key', (d, where) => d.newRecoveryKey(view, reader, where)),
        button('encryption-tpm-on', report.tpm ? 'Change the PIN…' : 'Turn the TPM on…', 'turn the TPM on', (d) => d.openTpm(view, reader)),
        report.tpm && button('encryption-tpm-off', 'Turn the TPM off', 'turn the TPM off', (d, where) => d.turnTpmOff(view, reader, where))),
    ];
  }

  /** What opens the disk besides the passphrase, each with its words, what is wrong with it if anything is, and Remove. */
  function openers(caption, rows) {
    return h('div', { class: 'tbl-box' }, h('table', { class: 'tbl' },
      h('caption', { class: 'sr-only' }, caption),
      h('tbody', {}, rows.map(({ name, words, problem, action, remove }) => h('tr', {},
        h('td', {}, h('b', {}, name), h('small', {}, words), problem && h('small', { class: 'warn' }, icon('warn'), ` ${problem}`)),
        h('td', { class: 'end' }, h('button', {
          class: 'btn small', type: 'button', 'data-action': action, 'aria-label': `Remove ${name}`, onclick: remove,
        }, 'Remove…')))))));
  }

  function keyServerRows(report) {
    const servers = keyServersOf(report);
    return [
      h('h3', {}, 'Key servers'),
      h('p', {}, servers.length
        ? 'While one of them answers, the disk opens at the start without a passphrase.'
        : 'Another computer on the wired network can open the disk at the start. It then needs no passphrase while that computer answers.'),
      servers.length > 0 && openers('Key servers', servers.map(([url, words, silent]) => ({
        name: url,
        words,
        problem: silent && 'It has not answered for a week.',
        action: 'encryption-key-server-remove',
        remove: opening('remove a key server', (d, where) => d.removeKeyServer(view, reader, url, where)),
      }))),
      h('div', { class: 'btns' }, button('encryption-key-server-add', 'Add a key server…', 'add a key server', (d) => d.openKeyServer(view, reader))),
    ];
  }

  /** A key is added at the computer, where it is plugged in and touched. */
  function securityKeyRows(report) {
    const keys = securityKeysOf(report, view.time.zone);
    return [
      h('h3', {}, 'Security keys'),
      h('p', {}, keys.length
        ? 'With one of them plugged in, the start asks for its PIN and a touch instead of the passphrase.'
        : 'A security key and its PIN can open the disk at the start instead of the passphrase.'),
      keys.length > 0 && openers('Security keys', keys.map((key) => ({
        name: key.name,
        words: capital(key.words),
        problem: key.idle && 'Remove it and add it again.',
        action: 'encryption-security-key-remove',
        remove: opening('remove a security key', (d, where) => d.removeSecurityKey(view, reader, key, where)),
      }))),
      h('p', { class: 'muted' }, 'To add one, plug it into this computer and run this in a terminal there:'),
      copyBox(KEY_COMMAND, 'The command that adds a security key'),
    ];
  }

  function draw(report) {
    const disks = Array.isArray(report.disks) ? report.disks.join(' and ') : '';
    const head = h('p', {}, h('b', {}, stateWords(report.state)), disks && h('span', { class: 'muted' }, ` (${disks})`));
    switch (report.state) {
      case 'plain':
        return [
          head,
          report.refusal
            ? h('p', {}, `It stays so: ${report.refusal}`)
            : h('div', { class: 'btns' }, button('encryption-encrypt', 'Encrypt this computer…', 'encrypt this computer', (d) => d.openEncrypt(view, reader))),
        ];
      case 'prepared':
        return [
          head,
          h('p', {}, 'Restart to begin. The start asks for the passphrase, and the disk is encrypted while you use the computer.'),
          h('div', { class: 'btns' },
            h('button', { class: 'btn default', type: 'button', 'data-action': 'encryption-restart', onclick: restart }, 'Restart…'),
            button('encryption-cancel', 'Take it back', 'take the encryption back', (d, where) => d.cancelEncryption(view, reader, where))),
        ];
      default: {
        const progress = report.state === 'encrypting' ? progressOf(report.progress) : null;
        return [head, ...(progress ? bar(progress) : []), ...openingRows(report), ...securityKeyRows(report), ...keyServerRows(report)];
      }
    }
  }

  reader = adminReader(view, card, {
    action: 'encryption.show',
    every: READ_MS,
    words: {
      unlock: 'see how the disk is encrypted',
      reader: 'Administrators see how the disk is encrypted.',
      locked: 'Unlock to see how the disk is encrypted.',
      failed: 'How the disk is encrypted could not be read.',
      missing: 'This server encrypts its disk with a later update of Dukovo.',
    },
    draw,
  });
  const secrets = secretsCard(view, dialogs);
  view.main.append(h('div', { class: 'sec' }, card.element, secrets.card.element));
  await Promise.all([reader.load(), secrets.reader.load()]);
}

/** Whether the TPM seals the secrets kept on the disk (ADR 0985). */
function secretsCard(view, dialogs) {
  const card = makeCard('secrets', 'Secrets on this disk');
  let reader = null;
  const button = (on, label) => h('button', {
    class: 'btn', type: 'button', 'data-action': `encryption-secrets-${on ? 'on' : 'off'}`,
    onclick: async (event) => {
      const where = { button: event.currentTarget, errors: card.errors };
      if (!(await unlocked(view, on ? 'seal the secrets' : 'stop sealing the secrets'))) return;
      await (await dialogs()).sealSecrets(view, reader, on, where);
    },
  }, label);

  function draw(report) {
    if (!report.sealed) {
      return [
        h('p', {}, 'The secrets of services and the keys of backups are files that only root reads.'),
        report.why_not
          ? h('p', {}, `The TPM does not seal them: ${report.why_not}`)
          : h('div', { class: 'btns' }, button(true, 'Seal them with the TPM…')),
      ];
    }
    return [
      h('p', {}, 'The TPM seals the secrets of services and the keys of backups.'),
      report.locked
        ? h('div', { class: 'banner warn' }, icon('warn'), h('div', {}, h('p', {}, 'This computer\'s TPM has not opened them, so their services do not start. If they are lost, run "tpm secrets off --forget" in a terminal, then set them again.')))
        : h('div', { class: 'btns' }, button(false, 'Stop sealing…')),
    ];
  }

  reader = adminReader(view, card, {
    action: 'encryption.secrets',
    words: {
      unlock: 'see how the secrets are kept',
      reader: 'Administrators see how the secrets are kept.',
      locked: 'Unlock to see how the secrets are kept.',
      failed: 'How the secrets are kept could not be read.',
      missing: 'This server seals its secrets with a later update of Dukovo.',
    },
    draw,
  });
  return { card, reader };
}
