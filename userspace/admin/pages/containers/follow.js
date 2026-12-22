// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The client of `GET /api/1/containers/follow` (ADR 1150): what containers use
// every 5 seconds and, for one of them, the lines of its log. It is read with
// `fetch`, as the log's follow is, so that a refusal's words can be read and
// nothing opens the stream again by itself. How long it goes on while the tab
// is hidden is pages/logs/follow.js's.

import { ApiError } from '../../api.js';
import { makeEventReader, makeFollower } from '../logs/follow.js';
import { LOG_LINES } from './model.js';

/** The follow of `owner`'s containers, or of the one called `name`, with its use and its log as asked. */
export function followPath(owner, { name = null, logs = false } = {}) {
  const query = new URLSearchParams({ owner: owner.key });
  if (name !== null) query.set('name', name);
  query.set('stats', 'true');
  if (logs) {
    query.set('logs', 'true');
    query.set('lines', String(LOG_LINES));
  }
  return `/api/1/containers/follow?${query}`;
}

const text = (value) => (typeof value === 'string' ? value : '');

/** The event named `type` with the text `data`, or null for one that is not of the follow or does not read. */
export function containersEvent(type, data) {
  let value;
  try {
    value = JSON.parse(data);
  } catch {
    return null;
  }
  if (value === null || typeof value !== 'object') return null;
  if (type === 'command') return { kind: 'command', shown: text(value.shown) };
  if (type === 'stats') return Array.isArray(value.rows) ? { kind: 'stats', at: value.at, rows: value.rows } : null;
  if (type === 'line') return { kind: 'line', at: value.at, stream: value.stream === 'err' ? 'err' : 'out', text: text(value.text) };
  if (type === 'skipped') return Number.isSafeInteger(value.count) && value.count > 0 ? { kind: 'skipped', count: value.count } : null;
  if (type === 'ended') return typeof value.why === 'string' ? { kind: 'ended', why: value.why, error: text(value.error) } : null;
  return null;
}

/** The error of an answer that is no stream: admind's own words when it sent them. */
async function refusal(response) {
  const body = await response.json().catch(() => null);
  return new ApiError(body?.error?.title
    ? { ...body.error, status: response.status }
    : {
      title: 'The console got an answer it cannot read',
      detail: `The server answered with status ${response.status} and no explanation.`,
      fix: 'Try again. If it keeps happening, look at the server\'s log.',
      status: response.status,
    });
}

/**
 * Reads the follow at `path` to its end, calling `on(event)` for each event of
 * `containersEvent`'s kinds, and gives how it ended, as pages/logs/follow.js's
 * `openFollow` does: `{reason: 'ended', ended}`, `'refused'` with `error`,
 * `'broken'` or `'aborted'`.
 */
export async function openStream({ path, signal, on }) {
  const gone = () => ({ reason: signal.aborted ? 'aborted' : 'broken' });
  let response;
  try {
    response = await fetch(path, { headers: { Accept: 'text/event-stream' }, credentials: 'same-origin', cache: 'no-store', signal });
  } catch {
    return gone();
  }
  if (!response.ok || !response.body) return { reason: 'refused', error: await refusal(response) };
  let ended = null;
  const events = makeEventReader(({ type, data }) => {
    const event = ended ? null : containersEvent(type, data);
    if (!event) return;
    if (event.kind === 'ended') ended = event;
    on(event);
  });
  const reader = response.body.getReader();
  const decoder = new TextDecoder();
  try {
    while (!ended) {
      const { done, value } = await reader.read();
      if (done) break;
      events.push(decoder.decode(value, { stream: true }));
    }
  } catch {
    return gone();
  } finally {
    reader.cancel().catch(() => {});
  }
  return ended ? { reason: 'ended', ended } : gone();
}

/**
 * The follow of `path` for the page `view`: it stops when the page is left, and
 * while the tab stays hidden. `onEvent(event)` hears the events and
 * `onState(state, detail)` is makeFollower's. Gives the follower.
 */
export function keepFollow(view, { path, onEvent, onState }) {
  const hidden = () => document.visibilityState === 'hidden';
  const follower = makeFollower({
    open: (signal, on) => openStream({ path, signal, on }),
    // A follow that begins again gives the last lines again.
    readGap: () => {},
    onEvent,
    onState,
    visible: () => !hidden(),
  });
  const seen = () => (hidden() ? follower.hidden() : follower.shown());
  document.addEventListener('visibilitychange', seen);
  view.signal.addEventListener('abort', () => {
    document.removeEventListener('visibilitychange', seen);
    follower.dispose();
  }, { once: true });
  return follower;
}
