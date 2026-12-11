// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The dialog of the password policy (ADR 1116): a switch for the policy, the
// least length and the two lists it refuses from. What is typed is checked
// as the command checks it before it is asked. Resolves with whether a
// change was made. Read when it is opened.

import { formSwitch, textField } from './fields.js';
import { LEAST, leastProblem, policyCall } from './model.js';
import { openForm } from './open.js';

/** Opens the dialog of the password policy. `policy` is what `user policy --json` says now. */
export async function openPolicy(view, { policy }) {
  const on = formSwitch({
    label: 'Turn the password policy on',
    hint: 'A new password that does not meet it is refused. Off, a new password gets a warning if it is empty, short or common, and its person decides.',
    on: policy.on === true,
  });
  const least = textField({
    label: 'Least length',
    mono: true,
    value: String(policy.least ?? LEAST.usual),
    hint: `From ${LEAST.min} to ${LEAST.max} characters. ${LEAST.usual} is what a password needs when it is the only step of a sign-in.`,
  });
  const common = formSwitch({
    label: 'Refuse common passwords',
    hint: 'The passwords that are tried first, from a list that Dukovo keeps.',
    on: policy.common !== false,
  });
  const name = formSwitch({
    label: 'Refuse passwords that hold the account\'s name',
    hint: 'A name of three letters or more, in capitals or not.',
    on: policy.name !== false,
  });
  /** The fields that only a policy that is on has. */
  const rules = [least.element, common.element, name.element];
  const showRules = () => rules.forEach((one) => { one.hidden = !on.input.checked; });
  on.input.addEventListener('change', showRules);
  showRules();

  const callOf = () => {
    if (!on.input.checked) return policyCall(null);
    if (leastProblem(least.input.value) !== '') return null;
    return policyCall({
      least: Number(least.input.value.trim()), common: common.input.checked, name: name.input.checked,
    });
  };
  return openForm(view, {
    title: 'Password policy',
    icon: 'key',
    lead: ['The policy is checked when a password is set: when someone changes theirs, an administrator sets one, or an account is made with one. Passwords that are set already stay as they are.'],
    fields: [on.element, ...rules],
    label: 'Save',
    command: callOf,
    async submit(confirm, errors) {
      const fault = on.input.checked ? leastProblem(least.input.value) : '';
      if (fault !== '') {
        least.fault(fault);
        return false;
      }
      const call = callOf();
      const done = await view.api.run(call.action, call.args, {
        button: confirm,
        words: {
          unlock: 'change the password policy',
          running: 'Saving the policy',
          done: on.input.checked ? 'The password policy is on.' : 'The password policy is off.',
          unchanged: 'The policy is this already.',
        },
        where: { slot: errors, fields: { least: least.input } },
      });
      return done.ok;
    },
  });
}
