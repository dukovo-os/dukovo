// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// A sparkline: one series over 24 hours as a small inline SVG polyline, in a
// table cell or beside a name. It is `role="img"` with its words, since the
// line alone says nothing to a screen reader. What it draws and says is
// lib/spark-model.js's; the colors are pages/server/server.css's, which
// gives the line the text's color in forced colors.

import { SPARK, sparkLine } from './spark-model.js';

const SVG = 'http://www.w3.org/2000/svg';

/**
 * A sparkline that is drawn again with `update({points, from, to, words})`:
 * `points` are lib/spark-model.js's `pointsOf`, `from` and `to` the span in
 * Unix seconds and `words` what a screen reader is told. Gives `{element,
 * update}`. Before its first update it is hidden from a screen reader,
 * since an image is named in words.
 */
export function makeSpark() {
  const picture = document.createElementNS(SVG, 'svg');
  picture.setAttribute('class', 'spark');
  picture.setAttribute('viewBox', `0 0 ${SPARK.width} ${SPARK.height}`);
  picture.setAttribute('preserveAspectRatio', 'none');
  picture.setAttribute('aria-hidden', 'true');
  return {
    element: picture,
    update({ points, from, to, words }) {
      const line = document.createElementNS(SVG, 'polyline');
      line.setAttribute('points', sparkLine(points, from, to));
      picture.replaceChildren(line);
      picture.removeAttribute('aria-hidden');
      picture.setAttribute('role', 'img');
      picture.setAttribute('aria-label', words);
    },
  };
}
