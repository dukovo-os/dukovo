// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The dialog of the Power use card: the performance profile, and from which
// charge a low battery saves power. Read when it is opened.

import { openFormDialog } from '../../lib/form-dialog.js';
import { choiceField } from './choice-field.js';
import { profileCall, profileChoices, saverChoices } from './use-model.js';

/** Changes the profile that `report`, `tune --json`'s answer, says is chosen. Resolves with whether a change was made. */
export function openProfile(view, report) {
  const profile = choiceField('Profile', profileChoices(report), report.chosen);
  const saver = report.battery
    ? choiceField('A low battery saves power', saverChoices(report.saver_below), report.saver_below, 'Whatever the profile is, until the machine is plugged in.')
    : null;
  const wanted = () => ({ profile: profile.value(), ...(saver && { saver_below: saver.value() }) });
  return openFormDialog(view, {
    title: 'Performance profile',
    icon: 'power',
    lead: [`It counts at once, for everything ${view.host} does. Nothing restarts.`],
    fields: [profile.element, saver?.element].filter(Boolean),
    label: 'Save',
    // The words of a profile are a line of their own.
    wide: true,
    command: () => profileCall(report, wanted()),
    async submit(confirm, slot) {
      const call = profileCall(report, wanted());
      if (call === null) {
        view.notice('This machine is set so already.', { kind: 'ok' });
        return true;
      }
      const done = await view.api.run(call.action, call.args, {
        button: confirm,
        where: { slot },
        words: { unlock: 'change the performance profile', busy: 'Saving…', done: 'Saved.' },
      });
      return done.ok;
    },
  });
}
