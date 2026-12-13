// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The marks that the Accounts pages share: an account's letter in a circle,
// which its picture (ADR 1127) covers once it has loaded, and the grey bars
// that stand where something is being read.

import { h } from '../../dom.js';
import { initialOf, shadeOf } from '../../lib/account-model.js';

/** Counts the changes of pictures made here, so that the address of a picture that changed is a new one and the browser asks for it again. */
let pictureEdits = 0;

/** Says that a picture was set or removed: the pictures drawn after this are asked for again. */
export const pictureChanged = () => { pictureEdits += 1; };

/** How many pictures were changed from this page, for a page that draws again when one was. */
export const pictureEditsMade = () => pictureEdits;

/** The address of `account`'s picture. */
export const pictureAddress = (name) => `/api/1/accounts/${encodeURIComponent(name)}/picture?v=${pictureEdits}`;

/**
 * A letter in a circle, which stands for the account and is not read: its
 * name is beside it. With `picture`, the account's picture is asked for and
 * covers the letter when it arrives; an account that has none (404) keeps
 * its letter. `user list` says `picture: false` for an account with none,
 * which is not asked for.
 */
export function avatar(account, big = false, picture = false) {
  const mark = h('span', {
    class: `acc-avatar shade-${shadeOf(account)}${big ? ' big' : ''}`, 'aria-hidden': 'true',
  }, initialOf(account));
  if (picture && account.picture !== false) {
    const image = h('img', {
      class: 'acc-picture', src: pictureAddress(account.name), alt: '', hidden: true,
    });
    image.addEventListener('load', () => {
      image.removeAttribute('hidden');
      mark.classList.add('has-picture');
    });
    image.addEventListener('error', () => image.remove());
    mark.append(image);
  }
  return mark;
}

/** `count` grey bars. They are still, and nothing reads them. */
export const bars = (count = 5) => Array.from({ length: count }, () => h('span', { class: 'acc-bar' }));
