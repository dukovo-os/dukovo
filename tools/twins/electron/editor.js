// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The editor: the browser's own editing of plain text, over a file which the
// main process reads. The text is put in as one block for each run of lines,
// so that Chromium can leave the blocks out of view alone: a <textarea> lays
// out its whole value, which for a large file takes gigabytes.

'use strict';

{
  const LINES = 200;
  const text = document.getElementById('text');

  // Where the run of LINES lines that begins at `from` ends.
  function runEnd(content, from) {
    let end = from;
    for (let line = 0; line < LINES; line++) {
      end = content.indexOf('\n', end) + 1;
      if (end === 0) return content.length;
    }
    return end;
  }

  window.twin.onFile((content) => {
    const blocks = document.createDocumentFragment();
    for (let from = 0, end = 0; from < content.length; from = end) {
      end = runEnd(content, from);
      blocks.appendChild(document.createElement('div')).textContent = content.slice(from, end);
    }
    text.appendChild(blocks);
    text.focus();
    getSelection().collapse(text.firstChild ?? text, 0);
    report({ text });
  });
}
