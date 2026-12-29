<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1227. A drag goes from one program to another, and files go by a ticket

- Status: Accepted
- Date: 2026-12-24

## Context

A drag stayed within the windows of one program (ADR 0844). A person expects
to drag a file from Atlas onto the desktop, a letter or an app's button, and a
picture out of a page. On the way the pointer passes over windows that have no
business with what is dragged.

Files are harder than text: a path is of no use to a confined app, and one that
is handed a path must not get at the file by it.

## Decision

- **A drag between programs is plain Wayland data** (`wl_data_device`), so that
  programs that know nothing of Dukovo can take part.
- **What is carried is told late.** The program under the pointer hears which
  kinds of data there are, of those that are for other programs at all. windowd
  passes on the data itself only after the person let go there.
- **Files go by a ticket.** The data of `application/x-dukovo-files` is a
  secret that docd made when it was read. Whoever brings it to docd is handed the
  files (ADR 1225), once and within 30 seconds. A confined app can offer the
  files that it holds. The clipboard passes files on in the same way.
- **The desktop is told of a copy what any other program is.** It keeps the
  copies of the clipboard for the person, and windowd tells it and gives it the
  same kinds of data: a list of files from an app in its sandbox is told to
  nobody. Files that the desktop offers again go by a ticket as well.
- **Only the person's own programs say what a move is about.** That files were cut,
  and that they lie on the main disk, are marks of their own beside the files. The
  same marks from a confined app are told to nobody, or it could have a paste move
  what it may only read.
- **They come to be read.** Only while the person holds Alt as they let go is
  the source asked for a ticket by which the files can be changed as well, and
  it may refuse.
- **A drop from another program copies**, unless the person holds Shift. A move
  is docd's work, with an undo, and never the source's.
- **Programs of an administrator's, the lock screen and the trusted prompt take
  part in no drag.** A lock ends one.
- **What a drop will do is said at the pointer**, by the program it is over
  (`dukovo_drag_v1`): that one is told which modifiers are held, which it would
  not hear without the keyboard, and where the drag's picture lies.
- **Holding still opens what is under the pointer** after 600 ms: a folder, a
  tab, an app's window by its button on the taskbar, one of several by its
  preview, all windows, or the next desktop at the edge of the screen.
- **The desktop may act for the person during a drag.** It raises a window or
  opens an app only with the serial of something that the person has just done
  (ADR 1203). A step of a drag over one of its own surfaces counts as such for
  what only shows something, and letting go counts as a press.

## Alternatives

- **Paths as `text/uri-list` for files.** Every program under the pointer could
  read them, and a confined app could do nothing with them.
- **The ticket when the drag begins.** It would lie in reach for as long as the
  drag lasts, and be spent by whoever asks first.
- **Holding over the screen's corner for all windows.** Corners are the
  person's to give a meaning; a card on the taskbar already says what it does.

## Consequences

- Atlas types paths into Terminal, which is no confined app, as quoted text.
- A program that promises a file which it makes only at the drop, as a mail
  program does with an attachment, has no way to do so yet.
- What takes the kind of a foreign file is known only after the drop. An app
  that does not take it gets nothing, and Atlas asks what to open it with.
