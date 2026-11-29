<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0863. The terminal's keys are Windows Terminal's, and Ctrl+C copies what is selected

- Status: Accepted
- Date: 2026-11-29

## Context

A terminal emulator has keys of its own, for its tabs, its clipboard
and its scrolling, and every one of them is a key the program in the
tab does not get. The sets in use differ. xterm's descendants on Linux
keep Ctrl+C and Ctrl+V for the program and copy with Ctrl+Shift+C;
Windows Terminal copies with Ctrl+C when text is selected and sends
the interrupt otherwise; macOS has a key of its own for the purpose.

Dukovo's desktop is laid out for people who come from Windows
(`docs/design/`): the window keys, the snapping and the title bars
are the ones they know. Ctrl+C that does not copy is the first thing
such a person meets in a terminal, and Ctrl+V that prints `^V` the
second.

## Decision

- **The terminal's own keys are Windows Terminal's**: Ctrl+Shift+T
  and Ctrl+Shift+W for a tab, Ctrl+Shift+N for a window, Ctrl+Tab and
  Ctrl+Shift+Tab between tabs, Ctrl+Alt+1 to 9 for a tab by its
  place, Ctrl+Shift+PageUp and PageDown to move a tab; Shift+PageUp
  and PageDown, Ctrl+Shift+Home and End for the lines kept; Ctrl with
  plus, minus and 0 for the text's size. `terminal(1)` lists them.
- **Ctrl+C copies when text is selected, and is the program's
  otherwise.** Copying takes the selection away, so that the next
  Ctrl+C is the interrupt: a person who selected by accident presses
  it twice, and is never left with a key that does nothing.
- **Ctrl+V pastes.** A program that wants the control character gets
  it by Ctrl+Shift+V nowhere: both paste. Ctrl+Shift+C, Ctrl+Insert
  and Shift+Insert copy and paste too, as on Linux.
- **The right button copies what is selected, and pastes when nothing
  is**, as in Windows' terminals.
- **A letter of these keys is the key's Latin letter**, whatever the
  layout types: Ctrl+Shift+T is one key on a Greek layout and on a
  Latin one. The digits of Ctrl+Alt+1 to 9 are the keys' places, as
  a French layout types other characters there.
- **Every other key goes to the program as xterm sends it**, which is
  what `TERM=xterm-256color` promises.
- **A program that asked for the mouse gets it**, and Shift with a
  button or the wheel keeps it for the terminal, as in xterm.
- **A paste is typed text and nothing else.** Control characters
  other than tabs and line ends are left out, and the paste goes
  between the marks of a bracketed paste when the program asked for
  them. A paste larger than the terminal holds for a program that
  does not read, a megabyte, is not pasted.

## Alternatives

- **Linux's set**: Ctrl+C always the interrupt. Consistent with a
  remote shell's habits, and wrong for the person the desktop is laid
  out for. Both sets' copy and paste keys work here; only an
  unselected Ctrl+C differs from neither.
- **Keep the selection after Ctrl+C**, as Windows Terminal can be set
  to. The interrupt would then need the selection cleared by hand,
  and a forgotten selection would swallow it.
- **Keys from a settings file.** A settings file for the terminal is
  later work (`docs/deferred.md`); a set that needs no settings
  comes first.

## Consequences

- A program that reads Ctrl+V as a key (a shell's quoted insert, an
  editor's block selection) does not get it. Bash and Vim take Ctrl+Q
  in its place, and the settings file will let a person give the key
  back.
- With text selected, Ctrl+C does not interrupt. The selection shows,
  and the second press does.
- The keys are in one table of the terminal (`keys.rs`), by action,
  for the settings file to lay a person's own over.
