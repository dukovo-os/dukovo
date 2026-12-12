<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1128. The session protocol `dukovo-session-v1` tells an app of signing out, of updates and of confirming the person

- Status: Accepted
- Date: 2026-12-12

## Context

A program on the desktop knows nothing of the person's session. It does
not know that the session is locked, that it is signing out, that a newer
version of the program was installed, or whether the person is at the
screens. Wayland tells a program of none of it, and only the window
server knows: windowd sees the screens, the keys and the focus, and
sessiond tells it the rest.

Without it, a sign-out closes each program's windows by xdg-shell's
`close` event, and a program with unsaved work cannot say so without
raising a dialog that nobody sees while the session is ending. An app
that was updated while it runs cannot offer to restart. A program that is
about to do something that deserves it, such as showing a saved password,
has no way to ask the person for their password that the program cannot
forge.

[ADR 0729](0729-a-program-names-its-windows-and-windowd-keeps-where-they-were.md)
made the global `dukovo_session_manager_v1` at version 1, with one
request, `name_window`.

## Decision

- **The protocol that already exists gets a version 2.** The manager
  stays `dukovo_session_manager_v1` and its `name_window` stays as it
  was. Version 2 of `dukovo-session-v1.xml` adds the request
  `get_session`, which makes a `dukovo_session_v1` object, an interface
  that is itself new at version 2. Programs that bind version 1 see
  nothing change.
- **What a program hears.** The session object is sent `state`
  (`locked`, `front`) when it is made and at each change; `signing_out`
  (`serial`, `forced`); `sign_out_canceled` (`serial`); `updated`
  (`version`); and `verified` (`id`, `result`, `reason`). A program may
  make as many objects as it has use for. Each hears every event and
  answers for itself.
- **What a program says.** `unsaved` (`serial`, `surface`) says that a
  window holds the sign-out, `done` (`serial`) says the program has said
  all it will, and `verify_person` (`id`, `surface`, `reason`,
  `within_ms`) asks the person to confirm they are there.
- **Signing out.** A program with a session object is sent
  `signing_out` instead of xdg-shell's `close` for its toplevels, and
  closes its windows itself. With `forced` 0 the person may cancel, and
  a window that holds unsaved work says `unsaved` before `done`. With
  `forced` 1 nothing can hold the sign-out, and the session ends a few
  seconds later whatever is open, so a program saves at once and asks
  nothing. A program with no session object has `close` sent to each
  toplevel, which is the program's old way. windowd waits at most 5
  seconds for every object's `done`. It ignores `unsaved` and `done` for
  a serial that is not the present one, and `unsaved` for a surface that
  is not a toplevel of the program that sent it.
- **An update.** `updated` is sent to the session objects of the
  programs that are a running copy of the app. It reaches them this way:
  bundled(8) tells sessiond `updated APP VERSION` on its socket after
  an update, sessiond tells each session's window server on the link,
  and the window server sends the event to the programs whose runner
  said, when it started them, that they are that app. windowd knows which
  app a program is by its runner (ADR 0841), never by what the program
  says, so a program cannot ask for another app's news.
- **Confirming the person.** windowd answers `verify_person` with
  `verified` and `unavailable` at once unless the surface is a toplevel
  of the asking program, that toplevel has the keyboard focus, and a key
  or a pointer button that a person pressed reached the program in the
  last 2 seconds. The record of real input is kept where windowd gives a
  key or a button press to a program, never from anything a program
  sent, so no request, script or synthetic input counts. A program whose
  last request the person canceled is answered `canceled` at once for 10
  seconds. windowd passes sessiond the app's name, from the bundle's ID
  its runner gave for an app, and the reason, which is plain text of at
  most 200 bytes with control characters shown as spaces. sessiond
  answers `unavailable` while the session is locked or signing out,
  while another confirming waits, and for the guest and an account whose
  password is empty, which have no password that only the person knows.
  `within_ms` is at most 300000, and a yes is kept for an app and never
  for a program that is not one. The program never sees the password,
  which is typed on sessiond's screen.

## Consequences

- An app saves its restorable windows when the session ends, and a
  forced sign-out costs a few seconds, not a lost draft.
- A program that makes no session object works as before. It is closed
  by xdg-shell, and a window with unsaved work cannot hold the sign-out.
- A program can ask the person for their password only while it is in
  front of them and they have just pressed a key in it, and it is told
  `canceled` for 10 seconds after they refuse.
- Each event is windowd's to decide by what windowd knows. A program that
  lies about its name gets nothing from `updated`, since the runner's
  word counts.
- Later versions only add. A window's lasting name for session restore,
  sleep and wake, and a background run are reserved for them.

## Alternatives considered

- **A new protocol, `dukovo-session-v2`.** The session's state and the
  window names belong to the same global, and a program that wants both
  would bind two.
- **Asking the program, by xdg-shell alone, to close.** It cannot say a
  window holds unsaved work, and gives windowd nothing to show the person.
- **Letting a program name itself in `updated` or `verify_person`.** A
  program would put on another app's name. windowd has the runner's word
  and the program's file name, and uses those.
