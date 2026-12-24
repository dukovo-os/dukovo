// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The counter: a count, a button that adds one and one that takes one away,
// and the two in a menu on the count.

'use strict';

{
  const label = document.getElementById('count');
  const decrement = document.getElementById('decrement');
  const increment = document.getElementById('increment');
  let count = 0;
  const step = (by) => {
    count += by;
    label.textContent = `Count: ${count}`;
  };

  decrement.addEventListener('click', () => step(-1));
  increment.addEventListener('click', () => step(1));
  label.addEventListener('contextmenu', () => window.twin.counterMenu());
  window.twin.onStep(step);
  report({ decrement, increment });
}
