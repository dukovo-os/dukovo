// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The Permissions row of an app's page (ADR 1430): each permission a person
// is asked about, what was said of it and when, and the button that gives it
// or takes it away. An administrator also sees the machine's access, which
// is root's.

import { post } from '../../api.js';
import { h } from '../../dom.js';
import { askedOf, asksMachine, saidWords } from './app-model.js';
import { onPress } from './list.js';

const YOUR_ACCESS = 'runs-with-your-access';

/**
 * `(info, admin)` gives the row's nodes for the app of `info`. `act` reads the
 * page again, unlocks and runs an action; `focus(action)` puts focus on a
 * button of the page.
 */
export function makePermissions(view, act, focus) {
  // Root's answer is in no app's facts. It is asked of the server once, and
  // again after a change here: each read starts a program.
  let machine = null;
  let info = null;
  const line = h('div', { class: 'apps-permission' });
  // Closes the notice of what was taken away, which a yes outdates.
  let closeNotice = null;

  function answerOf({ whose, permission, who, said, ms }) {
    const key = `${whose}-${permission}`;
    const words = `${who}: ${saidWords(said, ms, view.time)}`;
    if (said !== 'allow') {
      const allow = h('button', { class: 'btn small', type: 'button', 'data-action': `allow-${key}` }, 'Allow…');
      onPress(allow, () => ask(whose, permission));
      return [h('div', {}, words), allow];
    }
    const take = h('button', { class: 'btn link small', type: 'button', 'data-action': `take-${key}` }, 'Take away');
    onPress(take, () => takeAway(take, whose, permission));
    const action = whose === 'machine' ? 'apps.revoke-machine' : 'apps.revoke';
    return [h('div', {}, words, h('span', { class: 'apps-gap' }, ' '), take), view.api.inline(action, { id: info.id, permission })];
  }

  function paintMachine(answer) {
    line.replaceChildren(...answer ? answerOf({
      whose: 'machine', permission: YOUR_ACCESS, who: 'The machine (root)', said: answer.said, ms: answer.since * 1000,
    }).filter(Boolean) : []);
  }

  /** Reads what root said; a question that cannot be asked leaves the line out. */
  function readMachine() {
    machine = post('/api/1/permissions/question', { whose: 'machine', id: info.id, permission: YOUR_ACCESS }).catch(() => null);
    return machine.then(paintMachine);
  }

  /** Shows what changed, and puts focus on the button that now stands there. */
  async function changed(whose, permission, button) {
    await (whose === 'machine' ? readMachine() : act.reread());
    focus(`${button}-${whose}-${permission}`);
  }

  async function ask(whose, permission) {
    const { askPermission } = await import('../../permission.js');
    if (await askPermission(view, { whose, id: info.id, permission, name: info.name })) {
      closeNotice?.();
      await changed(whose, permission, 'take');
    } else {
      focus(`allow-${whose}-${permission}`);
    }
  }

  async function takeAway(button, whose, permission) {
    const words = `take a permission of ${info.name} away`;
    if (whose === 'machine' && !(await act.unlock(words))) return;
    const call = { action: whose === 'machine' ? 'apps.revoke-machine' : 'apps.revoke', args: { id: info.id, permission } };
    const { ok, result } = await act.run(call, button, { unlock: words, done: '', busy: 'Taking it away…' });
    if (!ok) return;
    if (result?.changed !== false) closeNotice = view.notice(`${info.name} no longer has the permission.`, { kind: 'ok' });
    await changed(whose, permission, 'allow');
  }

  return (next, admin) => {
    info = next;
    return askedOf(info).map(({ name, title }) => {
      const grant = (info.grants ?? []).find((one) => one.permission === name);
      const forMachine = admin && name === YOUR_ACCESS && asksMachine(info);
      if (forMachine) {
        if (machine === null) readMachine();
        else machine.then(paintMachine);
      }
      return h('div', { class: 'apps-permission' },
        h('b', {}, title),
        answerOf({ whose: 'mine', permission: name, who: `You (${view.session.name})`, said: grant?.said, ms: Date.parse(grant?.since) }),
        forMachine && line);
    });
  };
}
