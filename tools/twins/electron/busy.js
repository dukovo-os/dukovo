// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The busy page: a mark that goes 200 points and back, a turn each second, and
// a spinner beside it, over a list of 50 rows. The compositor moves both.

'use strict';

{
  const mark = document.getElementById('mark');
  const rows = document.getElementById('rows');

  for (let row = 0; row < 50; row++) {
    rows.appendChild(document.createElement('li')).textContent = `Row ${row}`;
  }
  report({ mark });
  // The first turn begins after the mark's place at rest has been read.
  requestAnimationFrame(() =>
    requestAnimationFrame(() => {
      mark.classList.add('far');
      setInterval(() => mark.classList.toggle('far'), 1000);
    }),
  );
}
