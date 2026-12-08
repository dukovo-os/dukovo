<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0884. The consoles and the desktop read by one set of rules

- Status: Accepted
- Date: 2026-11-29

## Context

consoled reads the consoles to a person (ADR 0324): it says what a
program writes a line at a time, what a key moved the cursor onto
when the program wrote nothing, and with the reader keys the lines,
words and characters around a review cursor. It keeps a burst of
output short, waits for a program to fall quiet before it says the
rest of a line, and leaves a program that names what it shows with
`OSC 7700` to name it (ADR 0325). Those rules were written inside
consoled, against its own grid of cells.

The desktop's reader (ADR 0881) reads a terminal in a window, and the
person in front of it is the same person, with the same shell. Rules
written a second time drift: one reader would say a prompt the other
leaves out, and a person would learn two.

## Decision

- **The rules are a library, `reading`,** which consoled and
  desktop-reader both build on. Neither speaks in it. Each gives it
  the page it reads, as rows of text with a cursor, and its way to
  the voice, and decides itself what is a page: consoled a console,
  the desktop's reader a terminal's rows or a thing in a window.
- **What it holds:** the reader key, Caps Lock or Insert, held or
  pressed twice; what is said of text as a program writes it, and of
  a key that moved the cursor; the review cursor and its keys; how a
  character is said by itself; and what a window holds as its program
  says it (ADR 0880), with what is said of one thing in it.
- **A key is what the rules are told of it, and no more.** Both
  readers hand a key for a program to the rules as one of four words
  (ADR 0881). consoled, which sees every key, makes the word itself;
  the desktop's reader is told the word by the window server and
  never the key.
- **consoled's own reader is the library's first user.** Its rules
  moved out as they were, with their tests, and the `screen-reader`
  and `braille` boot tests pass unchanged.

## Alternatives

- **The desktop's reader asks consoled to read a terminal.** consoled
  would need every terminal's text, and the desktop's windows are no
  business of the program that holds the consoles.
- **A copy of the rules in the desktop's reader.** Less to move now,
  and two sets of rules to keep the same from then on.

## Consequences

- A shell reads the same in a terminal's tab as on a console: the
  same lines, the same pause before a prompt is said, the same cap on
  a burst, the same keys.
- A rule changed for one reader changes for both, with one set of
  tests.
- The library has no unsafe code and no system calls: it is tested
  on the machine that builds it.
