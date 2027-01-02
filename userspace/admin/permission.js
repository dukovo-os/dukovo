// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The question whether an app may have a permission (ADR 1430), in the
// words the server gives for it, with a proof of the person's own for this
// one answer. Loaded when it is first asked: most sessions never are.

import { post } from './api.js';
import { busy, clearError, errorSlot, h, sheet, showError } from './dom.js';
import { METHODS, methodsOf, proofField, proofOf } from './proof.js';
import { passkeyProblem } from './webauthn.js';

const YOUR_ACCESS = 'runs-with-your-access';

/** The label of the field for each way that has one. */
const LABELS = {
  password: 'Your password, to show that it is you',
  code: 'Six-digit code from your app, to show that it is you',
};

// What bundled says when another version is installed than the one read about.
const CHANGED = 'changed since you were asked';

const capital = (words) => words.charAt(0).toUpperCase() + words.slice(1);

let open = false;

function title(words, machine) {
  if (words.permission === YOUR_ACCESS) {
    return `Let ${words.name} run with ${machine ? 'the machine\'s' : 'your'} access?`;
  }
  return `Let ${words.name} ${words.asks_to}?`;
}

/** What the app can do after a yes, when there is more to say than what it asks. */
function reach(words, machine, host) {
  if (words.permission === YOUR_ACCESS) {
    return machine
      ? `It can then read and change everything on ${host}.`
      : 'It can then read and change everything your account can: your files, your settings and your other apps\' data.';
  }
  return words.warning ? `It reaches much of what ${machine ? 'the machine holds' : 'you have'}.` : null;
}

/** The question's words as the dialog's body shows them, every one as text. */
function question(words, machine, session) {
  const can = reach(words, machine, session.host);
  const signed = words.catalog
    ? `${words.publisher}, in ${capital(words.catalog)}'s catalog`
    : h('span', {}, 'A key that is in no catalog: ', h('span', { class: 'mono' }, words.key));
  const root = words.id === 'io.podman.podman' ? 'root, for the machine\'s containers' : 'root, for the machine';
  const row = (name, value) => [h('dt', {}, name), h('dd', {}, value)];
  return [
    h('div', { class: 'banner warn permission-asks', role: 'note' }, h('div', {},
      h('p', {}, h('b', {}, h('bdi', {}, words.name), ` (${words.id}) asks to: ${words.asks_to}`)),
      can && h('p', {}, can),
      !words.catalog && h('p', {}, 'This app did not come from a catalog. Allow it only if you trust where you got it.'),
      words.own && h('p', {}, 'This app is installed for your account alone, which any program of yours can do. Allow it only if you installed it.'))),
    h('dl', { class: 'rows' },
      row('For', machine ? root : `${session.name}, on ${session.host}`),
      row('Signed by', signed),
      row('Lasts', `Until you take it away on ${words.name}'s page`)),
  ];
}

/**
 * Asks the person of `view` the question about `asked`, `{whose, id,
 * permission, name}` with `whose` either 'mine' or 'machine', and resolves
 * with whether they allowed it. It closes when the page is left.
 */
export async function askPermission(view, asked) {
  // One press opens one question.
  if (open || view.signal?.aborted) return false;
  open = true;
  const { session } = view;
  const { whose, id, permission } = asked;
  const machine = whose === 'machine';
  await sheet('/dialogs.css');

  const dialog = h('dialog', { class: 'dialog medium', 'aria-labelledby': 'h-permission' });
  const gone = new AbortController();
  const methods = methodsOf(session);
  let words = null;
  // Each way of proving keeps the dialog's words; only what is under them changes.
  let method = methods[0];

  function show() {
    const problem = errorSlot('permission-error');
    const status = h('p', { class: 'hint', role: 'status' });
    const passkey = method === 'passkey';
    const { input, field } = words && !passkey ? proofField(method, { label: LABELS[method], autocomplete: 'off' }) : {};
    field?.append(h('span', { class: 'hint' }, 'This answers only this question. It does not unlock the console.'));
    const allow = words && h('button', { class: 'btn default', type: 'submit' }, passkey ? 'Allow with your passkey' : 'Allow');
    const others = words ? methods.filter((other) => other !== method).map((other) =>
      h('button', {
        class: 'btn link small', type: 'button', onclick: () => {
          method = other;
          show();
        },
      }, METHODS[other].link)) : [];
    const cancel = h('button', { class: 'btn', type: 'button', onclick: () => dialog.close() }, 'Cancel');
    const form = h('form', {},
      h('div', { class: 'dialog-head' },
        h('h2', { id: 'h-permission' }, words ? title(words, machine) : `Allow ${asked.name}`)),
      h('div', { class: 'dialog-body' },
        words && question(words, machine, session),
        field,
        problem,
        status,
        others.length > 0 && h('div', { class: 'btns' }, ...others)),
      h('div', { class: 'dialog-foot' }, cancel, allow));

    let stale = false;
    form.addEventListener('submit', (event) => {
      event.preventDefault();
      if (!allow) return;
      busy([allow, ...others], async () => {
        clearError(problem, input);
        if (stale) {
          await read();
          return;
        }
        const yes = { whose, id, permission, list: words.list };
        try {
          if (passkey) status.textContent = 'Follow the browser\'s prompt to use your passkey.';
          const proof = await proofOf(method, input, gone.signal, { path: '/api/1/permissions/passkey/options', body: yes });
          if (gone.signal.aborted) return;
          await post('/api/1/permissions/answer', { ...yes, proof });
          dialog.close('allowed');
        } catch (error) {
          if (gone.signal.aborted) return;
          stale = String(error.detail).includes(CHANGED);
          if (stale) allow.textContent = 'Read the question again';
          showError(problem, passkeyProblem(error), input);
        } finally {
          status.textContent = '';
        }
      });
    });
    dialog.replaceChildren(form);
    (input ?? allow ?? cancel).focus();
    return problem;
  }

  /** Fetches the question's words and shows them, or why there are none. */
  async function read() {
    try {
      words = await post('/api/1/permissions/question', { whose, id, permission });
    } catch (error) {
      words = null;
      if (!gone.signal.aborted) showError(show(), error);
      return;
    }
    if (!gone.signal.aborted) show();
  }

  const leave = () => dialog.close();
  return new Promise((resolve) => {
    dialog.addEventListener('close', () => {
      gone.abort();
      view.signal?.removeEventListener('abort', leave);
      dialog.remove();
      open = false;
      resolve(dialog.returnValue === 'allowed');
    });
    view.signal?.addEventListener('abort', leave, { once: true });
    document.body.append(dialog);
    dialog.showModal();
    show();
    read();
  });
}
