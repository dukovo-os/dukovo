// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// How a person shows that it is them: the ways the session offers, the field
// each asks for, and the proof that is sent. The unlock dialog and the
// permission dialog both ask this way.

import { post } from './api.js';
import { h } from './dom.js';
import { canUsePasskeys, getAssertion } from './webauthn.js';

/** What the link to each way of proving says, and the label of its field. */
export const METHODS = {
  passkey: { link: 'Use your passkey' },
  code: { link: 'Use the code from your app', label: 'Six-digit code' },
  password: { link: 'Use your password', label: 'Password' },
};

/** The ways this session can prove it, in the order they are offered. */
export function methodsOf({ kinds }) {
  return [
    kinds.includes('passkey') && canUsePasskeys() && 'passkey',
    kinds.includes('app') && 'code',
    'password',
  ].filter(Boolean);
}

/** The field for a password or a code: `{input, field}`. */
export function proofField(method, { label = METHODS[method].label, autocomplete = 'current-password' } = {}) {
  const isCode = method === 'code';
  const input = h('input', {
    id: 'proof', class: isCode ? 'input mono code' : 'input', required: true,
    type: isCode ? 'text' : 'password', inputmode: isCode ? 'numeric' : null,
    autocomplete: isCode ? 'one-time-code' : autocomplete,
  });
  return { input, field: h('div', { class: 'field' }, h('label', { for: 'proof' }, label), input) };
}

/**
 * The proof to send for `method`, with the passkey prompt for it done
 * first: `options` is the address and body that give what the passkey
 * signs. `signal` ends the prompt when the dialog goes.
 */
export async function proofOf(method, input, signal, options) {
  if (method === 'passkey') {
    const { publicKey } = await post(options.path, options.body);
    return { kind: 'passkey', credential: await getAssertion(publicKey, signal) };
  }
  if (method === 'code') return { kind: 'code', code: input.value.replace(/\s/g, '') };
  return { kind: 'password', password: input.value };
}
