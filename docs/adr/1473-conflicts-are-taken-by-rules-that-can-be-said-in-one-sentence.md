<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1473. Conflicts are taken by rules that can be said in one sentence

- Status: Accepted
- Date: 2027-01-01

## Context

Two people change one text: a document on two computers, a settings file that
an update changes as well, code. Git's way of merging three texts leaves a
conflict wherever the changes touch. Many of these need no thought: both made
the same change, or one only indented the lines. Others look as easy and are
not: `a || b` and `b && c` beside each other are two right changes and one
wrong line.

A program that settles conflicts by itself is worth little if nobody can tell
what it did. A wrong line that was taken without a word is found weeks later,
by someone else.

## Decision

- **Without a rule, a merge is Git's.** The crate `text-compare` finds the
  same changed lines as `git diff --histogram` and the same conflicts as Git,
  and a test holds both to Git itself. What people know from Git stays true,
  and every difference from it has a rule's name.
- **Each rule can be said in one sentence**, which an app shows at the place:
  - Both sides made the same change.
  - One side changed only spaces.
  - The sides changed neighboring lines.
  - The sides changed different words of one line.
  - Both added to a list whose order has no meaning.
  - One side moved the lines and the other changed them.

  A way of merging that cannot be explained so, such as a score or a guess of
  what was meant, is not added. Each rule can be switched off by itself.
- **Only the first two are taken without a look**, as they cannot change a
  meaning: every word of the result is a word that a side wrote there. Where
  the space at the start of a line may have a meaning, as in Python, or the
  language is not known, the second waits for a look as well. A line that is
  no UTF-8, as in an old file of letters of one byte, is never held to differ
  in spaces alone: nobody can tell its letters apart.
- **What both did is taken out of a larger place only if the rest makes sense
  without it.** Two entries of a table may differ in their name alone. If
  their other lines were taken once, neither would be an entry. So the rest
  has to close its brackets and its blocks, and stands apart by a blank line
  or is of the same kind, as one `use` line is beside another. What only one
  side changed there counts as neighboring lines and waits for a look.
- **How a file is stored goes with the whole file.** If one side changed the
  ends of all lines, or put the mark of UTF-8 at the start, the merged text
  has it so everywhere, and the app can say so.
- **What the other rules fill in waits to be looked over.** The text is there
  and is right most of the time. The merge counts these places apart from the
  open ones, so that an app can hold the last step until they were seen.
- **A rule that is not sure leaves the place open**: a list that may have an
  order, one key with two values, operators that bind differently, the same
  word changed by both, a line put in beside lines that are gone, one line that
  both put in at two points, one name that both import in two ways or from two
  places, lines that both put in between the same two lines. So does one thing
  that both did, each in its own way: if half of the names that are new on one
  side are new on the other too and the joined text has them twice, it may be one
  call made twice. An open place costs a minute, a wrong one a day.
- **A grammar may take back what a rule filled in.** An app that can read the
  language gives the merge a count of errors. If the result has more of them
  than it has with one side in each place that a rule filled in, whichever side
  is better, the places that brought them are open again.
- **What a language's lists are is written beside its grammar.** code-parser(8)
  has a table for each language in `src/tables/`: which parts of its tree are
  lists, what their items are and what stands between them, whether the order has
  a meaning, and which parts define or use a name. Each row says why it is as it
  is. A list is without order only where the language says so, or where nothing
  but the look depends on it, as in the `use` lines of Rust; a list that no row
  names keeps its order. What a grammar cannot tell apart, such as the methods of
  two types, is told as a name that is used, so that an app stays quiet about it.
  An app asks for both through `dukui-code` and links no grammar. To add a
  language is to add its grammar and its queries (ADR 1358), a table in that
  folder, its name in `src/tables.rs`, and a file of examples in
  `tests/samples/merges/`, where a person reads what three texts come to. A
  language without a table is merged by the rules that need none.
- **Nothing is learned in secret.** A place has a key made from its three
  texts, and an app may offer the answer that was given to the same key
  before. It is the person's answer, not a rule. If the same three texts got
  two answers and it is not plain which belongs here, the place stays open.

## Consequences

- Of the conflicts that Git leaves in three thousand made-up merges, the rules
  that need no grammar settle two in five. None is settled without a rule's
  name.
- In 1,442 files that both sides of 34 merges of this repository changed, what
  the rules that wait for a look filled in is what people made of it in 19 places
  of 20. In all the others but one people chose or wrote something else though
  the text is right as well. Of the 31 lists that were joined, 29 are as people
  have them. No file came out with more errors than its better side, with the one
  side in each open place.
- In that one place the two changes, in two lines, meant the opposite of each
  other, which no comparison sees. That is why a place that joins two sides is
  always to be looked over.
- A rule reads what the comparison of lines gives it. Where a text has the same
  line many times, such as a brace, the comparison may take one for another,
  and a filled place may hold a line a little off. That is why these wait for a
  look.
- An app shows three states of a place, not two: open, to be looked over, and
  settled.
- Keeping to Git's lines means an own histogram, written after the idea of
  JGit's, from which Git has its own, as the one of the crate `imara-diff`
  marks other lines in some texts. The crate numbers the lines,
  compares words, and compares lines where the histogram gives up.
- A rule that changes a meaning in practice though it was held to be safe is a
  reason to come back to this record: it then waits for a look, or goes.
