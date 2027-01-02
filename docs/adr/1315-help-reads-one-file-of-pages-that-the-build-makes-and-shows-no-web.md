<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1315. Help reads one file of pages that the build makes, and shows no web

- Status: Accepted
- Date: 2026-12-28

## Context

The system has a handbook, a manual page for every command, and people who
know neither exists. F1 in a window opened a manual page in a terminal. A
person asks "how do I get a deleted file back", not `trash(1)`.

The sources are three: the handbook in Markdown, Dukovo's manual pages in
scdoc(5), and the pages of the ports in man(7) and mdoc(7). DukUI draws long
Markdown (`rich_text`) and lays out only what is in view.

## Decision

- **The build makes one file** (`/system/resources/help/pages.help`,
  `help-pack`): all pages as Markdown, with a header that lists them and an index of
  their words. Help reads it as it starts, so each page and each search is there
  at once and without a task. Header and pages are compressed, each page on its
  own, with DEFLATE, which other programs of the system have in them. They take
  a third of their size, in the image and in Help's memory. Pages and
  programs are of one version, since both are in one image.
- **Every source becomes Markdown in the build**, not in the app: scdoc by a
  reader in `help-pack`, man(7) and mdoc(7) from the HTML that mandoc(1) writes.
  The app has one kind of page, and a page that does not read stops the build
  and not the person.
- **Answers are pages of their own** (`docs/help/answers`): a title in the words
  of a person, a few steps, the words that people ask with, and a button that
  opens the page of Settings. The button changes nothing itself.
- **The search takes a question.** A word counts by how rare it is and by what it
  says about the page; everyday words do not count, a mistyped word counts for
  the ones it is near, and no page needs to have all words. Its measure is a
  list of real questions with the page that answers each
  (`help-pack/tests/real.rs`), and 5 ms for the slowest in a release build.
- **docd(8) opens Help**, for F1 and for `cx.open_manual`, as it opens Settings:
  the app names a page and not a program. A name that has no page is
  searched for.
- **There is no web in Help.** It needs no permission for the network, works
  without one, and nobody learns what a person looks for. A link to a page of
  the web opens in the person's browser.
- **AI clients search and read the same pages** by two queries that give text and
  change nothing. They cannot press an answer's button.

## Consequences

- The text of all pages, about 8 MB without the ports', is in Help's memory while
  it is open. A file of an index and pages read one by one would take less, and
  a task for each page; that is worth it when the pages are several times as
  many.
- A new answer is a file. The test holds its links and its button to pages that
  exist, and its icon to the icon set.
- The index knows the endings of English words. The pages are in English; a
  translated handbook needs its own.
- A file that is cut short or missing shows in Help's window, with what to do.
