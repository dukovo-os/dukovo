// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// Drawing again without taking things from under the person's hands. A card
// that is read on a timer is filled only when what it shows has changed, and
// one that is filled keeps the focus and what was opened. The element with
// the focus is found again by its `data-focus`, or its id, and a `details`
// keeps whether it is open by its `data-keep`.

import { fill } from '../dom.js';

const keyOf = (node) => node.getAttribute('data-focus') || node.id || null;

/** Fills `box` with what `make()` gives, with the focus and the open parts where they were. `make` may move or replace what is in the box. */
export function refill(box, make) {
  const active = document.activeElement;
  const held = active && active !== box && box.contains(active) ? keyOf(active) : null;
  const opened = new Map([...box.querySelectorAll('details[data-keep]')].map((one) => [one.getAttribute('data-keep'), one.open]));
  fill(box, make());
  for (const one of box.querySelectorAll('details[data-keep]')) {
    const was = opened.get(one.getAttribute('data-keep'));
    if (was !== undefined) one.open = was;
  }
  if (held) [...box.querySelectorAll('[data-focus]'), ...box.querySelectorAll('[id]')].find((node) => keyOf(node) === held)?.focus();
}

/**
 * A place that holds what `make(model)` makes, drawn again only when `model`
 * is not what it last drew; a `model` of null leaves it empty. Gives
 * `set(model, make)`. `model` holds everything that shows, as JSON keeps it.
 */
export function stable(box) {
  let last;
  return (model, make) => {
    const key = JSON.stringify(model);
    if (key === last) return;
    last = key;
    refill(box, () => (model === null ? null : make(model)));
  };
}
