<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0848. A window server that is started again puts the session back

- Status: Accepted; the file keeps each window's group too since [1216](1216-windows-snapped-side-by-side-are-a-group-in-six-layouts.md)
- Date: 2026-11-28

## Context

windowd keeps where each named window was, in a file of the person's
(ADR 0729): its screen, the place and size of its frame, and what of
the screen it filled. A window that shows with a name the file has is
shown there. The table also noted the window's desktop and whether it
was minimized, and used neither: a program the person starts by hand
should show where the person is, in front, whatever its window did
the last time it ran.

A window server that takes the place of one that ended (ADR 0847) is
a different case. The person did not close anything. The programs
connect again within a moment, and each window belongs where it was a
second ago: on its desktop, minimized if it was, beside the windows it
was snapped against. The rows of desktops (ADR 0726) and the splits of
the snapped zones (ADR 0727) were in the old window server's memory
alone.

The two cases need telling apart, and by something better than how
long ago the file was written.

## Decision

- **The keeper says which case it is.** A window server started with
  `--again` (ADR 0847) puts the session back. A desktop's first
  window server does not, and awaits no window.
- **The file keeps what a session is made of.** Beside each window's
  place: its desktop, whether it was minimized, and whether it was
  open (`open`). For each screen, how many desktops its row has and
  which showed (`screens`). For each desktop with snapped windows,
  where its zones meet (`splits`).
- **The rows and the splits are read at the start**, before any
  window shows, for the screens that are there. The rows of at most
  64 screens are read. A desktop's first window server reads them too
  (amended 2026-12-24), so that the desktops and the layout groups are
  there at the next sign-in; with `windows.keep_desktops` off, neither
  of the two does.
- **The windows that were open are awaited for 30 seconds.** One of
  them that shows within that time is put back: on its desktop, at
  its place and size, filling what it filled, minimized if it was. It
  is given the keyboard only if it shows on a desktop that shows; the
  last of them to show there is the one worked in, as with any
  windows that open one after another.
- **After the 30 seconds, and for a window that was not open, the
  first rule holds**: the window shows where the person is, on the
  desktop that shows, never minimized. A window that is put back,
  closed and shown again is the person's doing, and shows where they
  are too.
- **A window that is awaited counts as open** when the file is
  written meanwhile, so that a second window server started before
  the programs came back awaits the same windows.
- **The file is written a second after the windows last changed and
  when the window server ends**, whole and beside the old one, which
  it then takes the place of; it is on the disk before it does.

## Alternatives

- **Put every named window back on its desktop always.** A program
  started from a shell on desktop 2 would open on desktop 1, minimized,
  because that is how it was closed last week. The table had the
  fields and did not use them for this reason.
- **Tell the two cases apart by the file's age.** A machine that was
  restarted quickly, or a clock that was set, turns one case into the
  other. The keeper knows.
- **Keep the session in the keeper's memory**, handed to each window
  server. The keeper would then hold the window server's records in
  the window server's form, and the two would have to be updated
  together; the file is there already and a window server reads it in
  a millisecond.
- **Await the windows without a limit.** A program that never comes
  back would have its name put on a hidden desktop the next time the
  person starts it, hours later. Programs that connect again do so at
  once; 30 seconds covers a slow one.
- **Start the programs again from the window server.** windowd knows
  windows, not commands. Starting a session's programs is the desktop
  shell's (release 1.6).

## Consequences

- After an update of windowd the desktops, the snapped layouts and
  the windows of programs that connect again are as they were; a
  maximized window is asked for its maximized size in its first
  configure, as the boot test `desktop-session` checks twice.
- A program has to speak `dukovo_session_v1` and connect again to be
  put back. In release 1.1 the test client does; the terminal and the
  UI kit follow.
- Windows without a name are not put back, and show as new.
- The file grew three keys. One written by an older windowd reads as
  a session with no rows, no splits and no open windows.
- The file is still the person's alone to read and windowd's to
  write: it names the programs a person runs.
