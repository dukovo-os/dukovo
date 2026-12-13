// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What the Accounts page decides about an account's picture (ADR 1127): what
// a file must be to be sent, which `user picture` checks again, and how it is
// sent, in base64 in the body of admind's picture route.

/** The most bytes of a picture: 512 KiB. */
export const PICTURE_MAX = 512 * 1024;

/** The types of file a picture may be. */
export const PICTURE_TYPES = Object.freeze(['image/png', 'image/jpeg']);

/**
 * Why `file`, as the person chose it (`{name, size, type}`), cannot be a
 * picture, in words for under the button; empty words when it can.
 */
export function pictureProblem(file) {
  if (!PICTURE_TYPES.includes(file.type)) return 'A picture is a PNG or a JPEG file. Choose another.';
  if (file.size > PICTURE_MAX) return 'A picture is at most 512 KiB. Choose a smaller one.';
  if (file.size === 0) return 'That file is empty. Choose another.';
  return '';
}

/** The bytes in base64, as the route takes them. */
export function base64Of(bytes) {
  let text = '';
  for (let at = 0; at < bytes.length; at += 0x8000) {
    text += String.fromCharCode(...bytes.subarray(at, at + 0x8000));
  }
  return btoa(text);
}

/** The address of the route that sets (`''`) or removes (`'/remove'`) account `name`'s picture. */
export const pictureRoute = (name, tail = '') => `/api/1/accounts/${encodeURIComponent(name)}/picture${tail}`;
