// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The half of the Run a container dialog that makes a service (service(8),
// `add --container`): the box that says what the service may do, asked of a
// dry run a moment after each change, and the three steps that make it, start
// it and have it start at boot.

import { fill, h } from '../../dom.js';
import { askToUnlock, isUnlocked } from '../../unlock.js';
import { unlockLine } from './run-form.js';
import { specOf } from './run-model.js';

/** How long after the last change the permissions are asked again. */
const ASK_MS = 600;

const ADD = '/api/1/services/add-container';

/** The arguments of `service.add-container` for `form`, with the network turned off when `outbound` is false. */
export const addArgs = (form, outbound) => ({
  name: form.name.trim(), spec: JSON.stringify(specOf(form)), ...(outbound ? {} : { no_outbound: true }),
});

/**
 * The box "What this service may do". `read()` gives the form and `changed()` is
 * called when the network is allowed or not. Gives `{element, outbound(),
 * ask()}`: `ask` reads the permissions again, a moment after the last call.
 */
export function makeServiceBox(view, { read, changed }) {
  const reach = h('input', { id: 'ct-reach', type: 'checkbox', checked: true });
  reach.checked = true;
  const may = h('div', { role: 'status' });
  const element = h('div', { class: 'banner info ct-review', hidden: true }, h('div', {},
    h('p', {}, h('b', {}, 'What this service may do')),
    may,
    h('label', { class: 'check', for: reach.id }, reach, 'Let it reach the network'),
    h('p', { class: 'small' }, 'Secrets, Restart and Health are off for a service: Spark restarts it, and a service file holds no secrets yet. Values here are readable by every service.')));
  let timer = null;
  let latest = 0;
  view.signal.addEventListener('abort', () => clearTimeout(timer), { once: true });

  const quiet = (words) => fill(may, h('p', { class: 'muted' }, words));

  async function dryRun() {
    latest += 1;
    const mine = latest;
    const form = read();
    if (!form.service) return;
    if (form.name.trim() === '' || form.image.trim() === '') {
      quiet('Give the image and the name, and it says here.');
      return;
    }
    if (!isUnlocked()) {
      fill(may, unlockLine('Unlock to see what it may do.', async () => {
        if (await askToUnlock(view.session, 'see what the service may do')) dryRun();
      }));
      return;
    }
    try {
      const answer = await view.api.post(ADD, { ...addArgs(form, reach.checked), dry_run: true });
      if (mine !== latest) return;
      const words = answer.answer?.permissions ?? [];
      fill(may, words.length === 0 ? h('p', {}, 'It runs its container, and nothing more.') : h('ul', {}, words.map((one) => h('li', {}, one))));
    } catch (error) {
      if (mine !== latest || error?.name === 'AbortError') return;
      // Said here and not moved to: the person is still typing.
      fill(may, h('p', { class: 'msg' }, `${error.title}. ${error.detail ?? ''}`.trim()));
    }
  }

  function ask() {
    clearTimeout(timer);
    timer = setTimeout(dryRun, ASK_MS);
  }

  reach.addEventListener('change', changed);
  quiet('Reading…');
  return { element, outbound: () => reach.checked, ask };
}

/** The steps that make the service `name` from `form`, start it and have it start at boot. */
export function serviceSteps(form, outbound) {
  const args = addArgs(form, outbound);
  const { name } = args;
  const unlock = `make the service ${name}`;
  return [{
    title: `Make the service ${name}`,
    action: 'service.add-container',
    args,
    words: { unlock, done: `The service ${name} is made.`, stands: 'No service was made.' },
  }, {
    title: `Start ${name}`,
    action: 'service.start',
    args: { name },
    words: { unlock, done: `${name} is started.`, stands: 'The service is made. It is not started, and does not start at boot.' },
  }, {
    title: `Start ${name} at boot`,
    action: 'service.enable',
    args: { name },
    words: { unlock, done: `${name} starts at boot.`, stands: 'The service is made and started. It does not start at boot.' },
  }];
}
