// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The half of the Run a container dialog that makes a service (service(8),
// `add --container`): the box that says what the service may do, asked of
// `service.plan-container` a moment after a change of what it depends on, and
// the three steps that make it, start it and have it start at boot.

import { fill, h } from '../../dom.js';
import { askToUnlock, isUnlocked } from '../../unlock.js';
import { unlockLine } from './run-form.js';
import { specOf } from './run-model.js';

/** How long after the last change the permissions are asked again. */
const ASK_MS = 600;

const PLAN = '/api/1/services/plan-container';

/** The arguments of `service.add-container` for `form`, with the network turned off when `outbound` is false. */
export const addArgs = (form, outbound) => ({
  name: form.name.trim(), spec: JSON.stringify(specOf(form)), ...(outbound ? {} : { no_outbound: true }),
});

/**
 * The arguments of `service.plan-container` for `form`: those of the service,
 * with each value of the environment left out. The permissions do not depend
 * on a value, and a value may be a password.
 */
function planArgs(form, outbound) {
  const environment = form.environment.map((row) => ({ ...row, value: '' }));
  return addArgs({ ...form, environment }, outbound);
}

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
  // What the box answers, so that a change that cannot change the answer asks nothing.
  let asked = null;
  view.signal.addEventListener('abort', () => clearTimeout(timer), { once: true });

  const quiet = (words) => fill(may, h('p', { class: 'muted' }, words));

  async function plan() {
    const form = read();
    if (!form.service) return;
    if (form.name.trim() === '' || form.image.trim() === '') {
      latest += 1;
      asked = null;
      quiet('Give the image and the name, and it says here.');
      return;
    }
    if (!isUnlocked()) {
      latest += 1;
      asked = null;
      fill(may, unlockLine('Unlock to see what it may do.', async () => {
        if (await askToUnlock(view.session, 'see what the service may do')) plan();
      }));
      return;
    }
    const args = planArgs(form, reach.checked);
    const key = JSON.stringify(args);
    if (key === asked) return;
    asked = key;
    latest += 1;
    const mine = latest;
    try {
      const answer = await view.api.post(PLAN, args);
      if (mine !== latest) return;
      const words = answer.permissions ?? [];
      fill(may, words.length === 0 ? h('p', {}, 'It runs its container, and nothing more.') : h('ul', {}, words.map((one) => h('li', {}, one))));
    } catch (error) {
      if (mine !== latest || error?.name === 'AbortError') return;
      // A refusal stands for these arguments; no answer is asked for again.
      if (error.id !== 'ADM-125') asked = null;
      // Said here and not moved to: the person is still typing.
      fill(may, h('p', { class: 'msg' }, `${error.title}. ${error.detail ?? ''}`.trim()));
    }
  }

  function ask() {
    clearTimeout(timer);
    timer = setTimeout(plan, ASK_MS);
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
