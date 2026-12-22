// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// How a change of the bonds and VLANs is made from the console: tried for 2
// minutes, which Spark undoes unless it is kept, with the page's banner of
// the trial. A change that may take away the card this browser comes by is
// given up after a while, since its answer has no way back.

/** How long a change from the dialogs is tried for, as the dialogs say. */
export const TRY_SECONDS = 120;

/**
 * Runs the action `id` with `args` as a trial; gives whether it was made.
 * `touches` are the interfaces the change moves; `page` is `{banner,
 * reread}`, `words` the run's words and `where` its problems' place.
 */
export async function tryChange(view, page, {
  id, args, argv, button, where, words, touches = [],
}) {
  const cutsOff = touches.includes(view.session.via?.card);
  if (cutsOff) await page.banner.read();
  const result = await view.api.run(id, { ...args, try: TRY_SECONDS }, {
    button,
    words: { busy: 'Trying…', done: 'The change is applied for a trial.', ...words },
    where,
    cutsOff,
  });
  if (cutsOff && result.lost) {
    page.banner.lost({ seconds: TRY_SECONDS, sentAt: result.sentAt, card: argv });
    return true;
  }
  if (!result.ok) return false;
  page.banner.begin({ seconds: TRY_SECONDS, card: argv });
  page.reread();
  return true;
}
