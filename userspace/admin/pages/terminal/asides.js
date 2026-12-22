// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What the workspace asks of admind now and then: why a socket was refused,
// and more time for an administrator pane. Read when one is first asked for.

import { get, post } from '../../api.js';
import { setUnlockSeconds } from '../../unlock.js';

/** A browser hides why a socket was refused: admind's own answer to the list says it. */
export async function explain(ws) {
  try {
    const { sockets } = await get('/api/1/terminals');
    if (sockets && sockets.open >= sockets.most) ws.view?.notice(`This browser has the Terminal open in ${sockets.open} tabs, as many as it may. Close one.`, { kind: 'warn' });
  } catch (error) {
    ws.view?.problem(error);
  }
}

/** Reset to 15 min, in the head of an administrator pane that is about to end. */
export async function extend(ws) {
  try {
    setUnlockSeconds((await post('/api/1/unlock/extend')).unlock_seconds);
  } catch (error) {
    ws.view?.notice(error.title, { kind: 'warn' });
  }
}
