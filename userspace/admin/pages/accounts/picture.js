// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The section "Picture" of an account (ADR 1127): the picture the sign-in
// screen and this page show beside the name, which the person sets for their
// own account and an administrator sets for another's. The file is checked
// here before it is sent (a PNG or a JPEG of at most 512 KiB) and again by
// `user picture`, which admind runs on it.

import {
  clearError, errorSlot, h, showError,
} from '../../dom.js';
import { pictureChanged } from './avatar.js';
import { base64Of, pictureProblem, pictureRoute } from './picture-model.js';

/**
 * The section "Picture". `ctx` is `{view, name, own, account, reload}`:
 * `reload()` reads the account again once a picture was set or removed.
 */
export function pictureSection(ctx) {
  const {
    view, name, own, account, reload,
  } = ctx;
  const slot = errorSlot('acc-picture-error');
  const chosen = h('input', {
    type: 'file', accept: 'image/png,image/jpeg', hidden: true, 'aria-label': 'Choose a picture', 'data-action': 'picture-file',
  });
  const choose = h('button', { class: 'btn', type: 'button', 'data-action': 'picture-choose' }, 'Choose a picture…');
  const remove = account.picture === false
    ? null
    : h('button', { class: 'btn', type: 'button', 'data-action': 'picture-remove' }, 'Remove the picture');

  /** Sends `file` or asks for the picture to be removed, and draws the account again. */
  async function change(call, words) {
    clearError(slot, null);
    try {
      await call();
    } catch (error) {
      view.problem(error, { slot });
      return;
    }
    pictureChanged();
    view.notice(words, { kind: 'ok' });
    reload();
  }

  choose.addEventListener('click', () => chosen.click());
  chosen.addEventListener('change', async () => {
    const [file] = chosen.files ?? [];
    if (!file) return;
    const fault = pictureProblem(file);
    if (fault !== '') {
      showError(slot, { title: fault, detail: '' }, choose);
      chosen.value = '';
      return;
    }
    await change(async () => {
      const picture = base64Of(new Uint8Array(await file.arrayBuffer()));
      await view.api.post(pictureRoute(name), { picture });
    }, own ? 'Your picture is set.' : `The picture of ${name} is set.`);
    chosen.value = '';
  });
  remove?.addEventListener('click', () => change(
    () => view.api.post(pictureRoute(name, '/remove'), {}),
    own ? 'Your picture is removed.' : `The picture of ${name} is removed.`,
  ));

  return h('section', { class: 'acc-section', id: 'picture', 'aria-labelledby': 'acc-picture-h' },
    h('h3', { id: 'acc-picture-h' }, 'Picture'),
    h('p', {}, own
      ? 'Your picture is shown on the sign-in screen and beside your name.'
      : `${name}'s picture is shown on the sign-in screen and beside their name.`),
    h('p', { class: 'small muted' }, 'A PNG or a JPEG file of at most 512 KiB.'),
    h('div', { class: 'btns' }, choose, chosen, remove),
    slot);
}
