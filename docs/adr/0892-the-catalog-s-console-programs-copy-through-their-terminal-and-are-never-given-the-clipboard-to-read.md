<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0892. The catalog's console programs copy through their terminal, and are never given the clipboard to read

- Status: Accepted
- Date: 2026-11-30

## Context

micro and lazygit of the catalog are programs for a terminal (ADR
0600). Each reaches a clipboard by running a program of the display
server's: `xclip`, `wl-copy` and their kind. Dukovo has none, so both
took their modules' "unsupported" paths: micro kept its copies to
itself, and lazygit answered every copy with a message that names
programs to install.

The desktop now has one clipboard (ADR 0844), and its terminal takes a
program's copy by OSC 52 and answers no read (terminal(1)): a program
in a tab cannot take what a person copied elsewhere.

## Decision

- **A copy is given to the terminal.** micro's `clipboard` option is
  `terminal` unless a person sets it, which writes each copy as OSC
  52. lazygit, where its clipboard module finds no program to run and
  no command is set for the clipboard, gives a copy to the screen
  library it draws with, which writes OSC 52 in its own stream of
  output. In the desktop's terminal the copy is on the desktop's
  clipboard.
- **No terminal is asked for the clipboard.** The desktop's terminal
  would not answer, and a program that asks waits for the answer.
  micro keeps each copy in its own register as well, and its paste
  reads that register: what was copied in micro is pasted in micro as
  before, at once. lazygit's paste says that the terminal's own key
  pastes.
- **A paste of the desktop's clipboard is the terminal's.** Ctrl+V in
  the desktop's terminal sends the clipboard's text to the program as
  typed, between the marks of a paste (ADR 0863), which both programs
  take.
- **A text console has no clipboard.** consoled passes OSC 52 over,
  and nothing of it shows. micro's copy and paste work there from its
  register; lazygit's copy reaches nothing. Their pages say so.
- **The changes are patches of the two ports,** not of the modules
  they share: `ports/micro/patches` and `ports/lazygit/patches`. A
  person's own setting still wins in both: micro's `clipboard`, and
  lazygit's `os.copyToClipboardCmd` and `os.readFromClipboardCmd`.

## Alternatives

- **`wl-copy` and `wl-paste` for Dukovo,** which both programs would
  find and run. They work only inside the desktop, they need a
  program that reads the clipboard on behalf of any command a person
  runs, which is what the desktop's rule keeps from happening without
  a window in front, and over SSH they reach the wrong machine's
  clipboard. OSC 52 follows the terminal a person looks at.
- **The terminal answering a read of the clipboard,** asked for by
  the program. A read would give any program in a tab, a remote one
  too, whatever was copied last. Terminals that answer it keep it off
  unless set.
- **micro's `terminal` method as it is upstream,** which asks the
  terminal at each paste and waits 200 ms for an answer that Dukovo's
  terminals never give, and then pastes nothing.

## Consequences

- What is copied in micro or lazygit in the desktop's terminal is
  pasted in any window, and the other way with Ctrl+V.
- Over SSH from another system, a copy reaches that system's
  clipboard where its terminal takes OSC 52.
- micro started with `-clipboard external` or `internal` is as before.
- A copy longer than a terminal takes is the terminal's to cut:
  micro's screen library sends at most 74994 bytes.
- The boot test `go-commands` copies and pastes a line in micro on a
  console, where the sequence must show nothing; `desktop-terminal`
  writes a program's copy as micro's library does, the clipboard
  cleared and then set, and pastes it into a shell.
