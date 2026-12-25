// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What an account's page says of managing (ADRs 1110 to 1113), for an
// administrator who has unlocked: who manages the account, and the Rules
// board with each rule in a row and a control to change it, more time, and
// the buttons that make the account managed or a Standard one again. A
// managed account never signs in to this console, so these are the
// administrator's to do, and authd keeps the rules.

import { h } from '../../dom.js';
import {
  aiActionsWords, connectingWords, hoursWords, installsWords, mayBeManaged, moreWords, namesLine, nowWords, placesWords, presetWords, sharingWords,
} from '../../lib/managed-model.js';
import { unmanageCall } from './model.js';
import { openForm } from './open.js';

/** One row of the board: `label` and what it says. */
const row = (label, ...content) => [h('dt', {}, label), h('dd', {}, ...content)];

/** A button with `words` that calls `ask` when pressed. */
function button(words, ask, label, action) {
  const one = h('button', {
    class: 'btn small', type: 'button', 'aria-label': label, 'data-action': action,
  }, words);
  one.addEventListener('click', ask);
  return one;
}

/** The rules board of the managed account `name`, whose rules are `rules`, as `user rules --json` gives them. */
function board(ctx, rules) {
  const { view, name } = ctx;
  const open = (which) => async () => {
    const { rulesDialog } = await import('./rules.js');
    await rulesDialog(ctx, which, rules);
  };
  const now = nowWords(rules, view.time);
  const more = moreWords(rules, view.time);
  return h('dl', { class: 'rows acc-rules-board' },
    ...row('Installs', installsWords(rules.installs), ' ',
      button('Change…', open('installs'), `Change what ${name} installs`, 'rules-installs')),
    ...row('AI clients', aiActionsWords(rules.ai_actions), ' ',
      button('Change…', open('ai-actions'), `Change what AI clients may do for ${name}`, 'rules-ai-actions')),
    ...row('Connecting', connectingWords(rules.connecting), ' ',
      button('Change…', open('connecting'), `Change whether ${name} connects to other computers`, 'rules-connecting')),
    ...row('Sharing', sharingWords(rules.sharing), ' ',
      button('Change…', open('sharing'), `Change whether ${name} shares folders`, 'rules-sharing')),
    ...row('Signs in', placesWords(rules.places), ' ',
      button('Change…', open('places'), `Change where ${name} signs in`, 'rules-places')),
    ...row('Hours', hoursWords(rules.hours), ' ',
      button('Change…', open('hours'), `Change the hours ${name} signs in`, 'rules-hours')),
    ...row(now.label, now.value, ' ',
      button('Give more time…', open('more'), `Give ${name} more time`, 'rules-more'),
      more && [' ', h('span', { class: 'muted' }, more), ' ', button('Take it away', open('no-more'), `Take away the more time of ${name}`, 'rules-no-more')]),
    ...row('Preset', presetWords(rules), ' ',
      button('Use a preset…', open('preset'), `Give ${name} the rules of a preset`, 'rules-preset')));
}

/** The question before a managed account is a Standard one again. */
function askStandard({ view, name, reload }) {
  return async () => {
    const call = unmanageCall({ name });
    const done = await openForm(view, {
      title: `Make ${name} a Standard account again?`,
      icon: 'warn',
      lead: [`${name}'s managers and rules go, and their asks that wait lapse. ${name} keeps the account and its files, and is no longer held to hours or to where they sign in.`],
      label: 'Make Standard again',
      danger: true,
      command: call,
      submit: async (confirm, errors) => (await view.api.run(call.action, call.args, {
        button: confirm, words: { unlock: `make ${name} a Standard account again`, done: `${name} is a Standard account.` }, where: { slot: errors },
      })).ok,
    });
    if (done) reload();
  };
}

/**
 * The section of an account that is managed, or that could be: for a managed
 * account the managers, the Rules board and the buttons that change who
 * manages it or make it Standard again; for a Standard one, a button that
 * makes it managed; nothing for an administrator's, which is never managed.
 * `ctx` is `{view, name, account, rules, reload}`; `rules` is `user rules
 * --json`'s answer, or null when it could not be read.
 */
export function managedSection(ctx) {
  const {
    view, name, account, rules, reload,
  } = ctx;
  if (account.managed === true) {
    const managers = account.managers ?? rules?.managers ?? [];
    const change = button('Change managers…', async () => {
      const { managersDialog } = await import('./rules.js');
      await managersDialog(ctx);
    }, `Change who manages ${name}`, 'managers');
    const standard = button('Make Standard again…', askStandard(ctx), `Make ${name} a Standard account again`, 'unmanage');
    return h('section', { class: 'acc-section acc-managed', id: 'managed', 'aria-labelledby': 'acc-managed-h' },
      h('h3', { id: 'acc-managed-h' }, managers.length > 0 ? `Managed by ${namesLine(managers)}` : 'Managed'),
      h('p', { class: 'muted' }, `${name} signs in only where and when the rules below let them. Managers set the rules and answer the asks, here or with `, h('code', {}, 'user rules'), '.'),
      rules === null
        ? h('p', { class: 'muted' }, 'The rules could not be read just now.')
        : board(ctx, rules),
      h('div', { class: 'btns' }, change, standard));
  }
  if (!mayBeManaged(account)) return null;
  const make = h('button', { class: 'btn', type: 'button', 'data-action': 'manage' }, 'Make managed…');
  make.addEventListener('click', async () => {
    const { managersDialog } = await import('./rules.js');
    await managersDialog(ctx);
  });
  return h('section', { class: 'acc-section acc-managed', id: 'managed', 'aria-labelledby': 'acc-managed-h' },
    h('h3', { id: 'acc-managed-h' }, 'Managed account'),
    h('p', { class: 'muted' }, `Make ${name}'s account managed to let its managers set what ${name} installs, where they sign in and when. A managed account never signs in to this console.`),
    h('div', { class: 'btns' }, make));
}
