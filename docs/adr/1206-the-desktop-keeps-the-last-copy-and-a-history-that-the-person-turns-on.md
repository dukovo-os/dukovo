<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1206. The desktop keeps the last copy, and a history of copies that the person turns on

- Status: Accepted
- Date: 2026-12-23

## Context

A copy is its program's own data until another program pastes it (ADR 0844).
A person who copies an address and closes the browser pastes nothing, and one
who copies twice has lost the first. Both need a program that reads every copy.
Every copy includes passwords, what stands in an administrator's window, and
what a person would never have written down anywhere, so the question is who
that program is, what it is not told, and how long it remembers.

## Decision

- **desktopd keeps the copies, and windowd decides which ones it hears of.**
  The rights of a clipboard manager of the desktop are desktopd's connection
  alone, over `dukovo_shell_manager_v1` (ADR 1202). windowd still holds no
  bytes of a copy.
- **windowd tells one of four states,** each as it happens: `held`, with a
  number, the app and what can be read of it; `hidden`; `cleared`; and
  `program_ended`. A newer copy of any kind, and a program that takes its own
  copy back, drop what was kept: nothing comes back in the place of a copy
  that the person or the program has done away with.
- **A secret is `hidden`.** An offer with the type
  `x-kde-passwordManagerHint`, which DukUI's `.sensitive()` and the password
  managers of other desktops set, and every copy of an elevated program.
  desktopd is given neither the bytes, the types nor the app, by this protocol
  or as a program whose panel has the keyboard. It learns that there was a
  copy, so that a person who looks for it reads that it was left out.
- **While the session is locked** nothing is told, read, offered or pasted.
- **A copy is read into pipes beside the thread that draws,** as text, HTML,
  a PNG and a list of files, all at once. It has 10 seconds and 32 MiB in all.
  A program that never closes its pipe costs the kind it holds back, and one
  that is over the size is not kept. The next copy ends the read.
- **desktopd offers the last copy only once its program ended.** Until then the
  program serves its own data, in all its types. The request names the number of
  the copy it takes the place of, and windowd refuses it when anything else was
  copied since. A copy that is longer than a pipe holds and whose program ended
  within a second of the read may have a part missing, and is not offered.
- **The history is off until the person turns it on,** in the panel that
  Super+V opens or in Settings. It has 50 copies and 64 MiB, for
  `clipboard.hours`, and the oldest that is not pinned goes first. Turning it
  off empties it at once. The same content copied twice is one entry.
- **It is in desktopd's memory alone.** It has no file, the log has no word
  of a copy, and it ends with the session. Bytes are shared, not copied, between the last copy, the history
  and what is offered. They are not overwritten when they are let go: a program
  that can read desktopd's memory is one that could read the clipboard, and the
  copies a kernel's pipes and an app's own heap have stay in any case.
- **A paste from the panel is one key press that windowd makes.** `paste` hands
  over the copy and the serial of the person's press in one request. windowd
  takes the serial if it is a panel's, was not used before and is fresh, gives
  the keyboard back to the window that had it, and presses the Paste key there
  once, with no other key held. It is a key of its own because Ctrl+V is not
  Paste in a terminal, and can be anything in another program.
- **No key is pressed in an elevated window.** desktopd runs as the person, and
  the person's programs can reach it. The copy is made, and a notice says to
  press Ctrl+V.

## Alternatives

- **`ext_data_control_v1` for desktopd.** It tells a manager the types and gives
  it the bytes of everything, secrets included, and leaves to the manager
  whether it honors the hint. It says nothing of why a selection went.
- **windowd reading every copy.** The process that every program talks to would
  hold every password (ADR 0844).
- **Letting desktopd type into any window.** A virtual keyboard is a right to act
  as the person in every program. One Paste key for one press of theirs is not.
- **Typing Ctrl+V.** Programs that have another key for it, a terminal first
  among them, would take it as something else.
- **A history on the disk,** as some systems have it, encrypted or not. A copy is
  made without a thought of where it is kept, and nobody looks for it there.
- **Offering each copy at once from desktopd.** Then no program could end too
  early, but every copy would lose the types that desktopd does not keep, and a
  picture would be written twice for a paste in the same program.

## Consequences

- What was copied outlives its program, but for the types that desktopd does not
  read: a cell range of a spreadsheet is pasted as its text.
- A program that destroys its source as it quits, which some toolkits do, has
  taken its copy back as far as windowd can tell, and the clipboard is empty.
- A program that marks no secret has its passwords kept like any text. The
  bound on hours is there for those, and "Clear all".
- A program that does not know the Paste key takes nothing from a pick in the
  panel, though the copy is made and its own key pastes it. DukUI and the
  terminal know it.
- The panel says that something was left out and not whether it was a secret or
  the administrator's, as windowd does not say.
