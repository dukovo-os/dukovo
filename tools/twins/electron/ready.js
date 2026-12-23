// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// Tells the main process where things are once the page has been laid out and
// painted: the middle of each element, or the point given for it.

'use strict';

function report(things) {
  requestAnimationFrame(() =>
    requestAnimationFrame(() => {
      const places = Object.entries(things).map(([name, element]) => {
        const box = element.getBoundingClientRect();
        return [name, box.left + box.width / 2, box.top + box.height / 2];
      });
      window.twin.ready(places);
    }),
  );
}
