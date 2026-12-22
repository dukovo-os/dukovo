// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// Shells in containers and devboxes (ADR 1151): the one the address asks for
// (`?container=mine:NAME`, `?devbox=NAME`), the unlock that one of the machine's takes, and Open it again on a
// pane whose shell ended. The workspace reads this file when one is first
// asked for, so that a person's own shell never loads it.

import { post } from '../../api.js';
import { h } from '../../dom.js';
import { askToUnlock } from '../../unlock.js';
import { dismiss } from './ending.js';
import { targetWords } from './workspace-model.js';

const API = '/api/1/terminals';

/**
 * What `?container=mine:NAME`, `?container=machine:NAME` or `?devbox=NAME`
 * asks for: `{container: {owner, name}}`, `{devbox}` or null. The name is
 * admind's to check.
 */
export function targetOfQuery(query) {
  const [, owner, name] = /^(mine|machine):(.+)$/.exec(query.get('container') ?? '') ?? [];
  if (owner) return { container: { owner, name } };
  return query.get('devbox') ? { devbox: query.get('devbox') } : null;
}

/** Opens what the address asks for. The address is left clean first, so that a reload opens no second shell. */
export async function openFromAddress(ws, query) {
  history.replaceState(null, '', '/terminal');
  const target = targetOfQuery(query);
  if (target) await ws.newTerminal({ target });
  else if (ws.terminals.length === 0) await ws.newTerminal();
}

/** A shell in one of the machine's containers runs as root, which takes an unlock. */
export async function mayOpen(ws, target) {
  return target.container?.owner !== 'machine' || askToUnlock(ws.session, `open a shell in ${targetWords(target)}`);
}

/**
 * The shell of `pane` again: beside the other panes of its tab while that
 * still has some and room for one more, else in a new tab. The pane that
 * ended goes once the new one is open.
 */
async function openAgain(ws, pane) {
  const listed = ws.listed.find((one) => one.id === pane.terminal);
  const { target } = pane;
  if (listed && listed.panes.length < 4) {
    if (!(await mayOpen(ws, target))) return;
    try {
      await ws.opened((await post(`${API}/${listed.id}/panes`, { ...ws.room(), layout: listed.layout, ...target })).terminal);
    } catch (error) {
      ws.view?.problem(error);
      return;
    }
  } else if (!(await ws.newTerminal({ target }))) {
    return;
  }
  dismiss(ws, pane);
  ws.panes.get(ws.focused)?.focus();
}

/** Says that the shell of `pane` ended, beside Open it again. */
export function ended(ws, pane) {
  pane.note.textContent = `The shell in ${targetWords(pane.target)} ended`;
  pane.note.append(' ', h('button', { class: 'btn small', type: 'button', onclick: () => openAgain(ws, pane) }, 'Open it again'));
}
