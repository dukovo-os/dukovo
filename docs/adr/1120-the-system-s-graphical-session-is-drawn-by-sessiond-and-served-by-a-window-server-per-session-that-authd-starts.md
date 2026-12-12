<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1120. The system's graphical session: consoled lends a graphical console to sessiond, and authd starts a window server for each session

- Status: Accepted
- Date: 2026-12-12

## Context

Until now a person's desktop was a program the person started. A person
signed in at a text console and typed `desktop` (ADR 0713), which started
a window server as the person, in the person's own domain and session, and
borrowed the screens from consoled (ADR 0702). It worked, and it has a
wall with a gap in it. The window server is the person's own process, so
the person's other programs may trace it, signal it, replace it, or type
into it, and the elevated-window wall of ADR 0843 is as strong as the
person's start files allow. A password for a sign-in or a lock would have
to be typed into a program of the person's.

Windows keeps the sign-in, lock and secure screens in a desktop that only
the system draws, and runs one window server for each session. Radix has
the parts for the same shape: the display layer's stack of holders (ADR
0702), the secure key (ADR 0708), input tied to the holder in front (ADR
0707), and resource domains that a program of the person cannot signal
(ADR 0526).

## Decision

- **A graphical console.** consoled started with `--graphical N` (N from 7
  to 12) draws nothing on console N. It lends the screens to sessiond, the
  service that draws the sign-in, lock and secure screens, and sessiond
  asks for the console at `/system/live/consoled/display` as a desktop
  does. Only the account `session`, numbered as a service's (100 to 999),
  may ask for it; the name is reserved (`check_not_reserved`). At start
  consoled waits up to 10 seconds for sessiond with the screen blank, so
  that the boot picture goes straight to the sign-in, and then shows
  console 1 with a line that says the graphical sign-in did not start.
  sessiond's request is answered `lent N` with a holder of its own, and
  the front is lent when consoled has the screens and the console is
  asked for.
- **The display group.** sessiond runs as its account, and Spark opens
  the files its service file names as that account. The display's
  `control` file is root's and group 13's, `display`, mode 0660, and the
  input layer's `control` file, which tells the devices and the time of
  the last input but nothing typed, root's and the same group's, mode
  0640; every other display and input file stays root's alone. authd
  makes the group with the account, with the account its one member,
  and refuses a group of that name with another number; the name is
  reserved, and the service file names the group.
- **A window server for each session, started by the system.** When a
  person signs in at the graphical console, sessiond sends authd the
  person's name and password with a display holder and one end of a link.
  authd checks them as for any sign-in and starts a keeper, `windowd
  --keep-screen`, as the person. The keeper starts the window server,
  `windowd --serve --screen`, and starts it again after a fault (the keeper
  of ADR 0847, in a new mode). sessiond lends the front to the window
  server and, once it is in front, authd starts the person's first
  program, `login --screen`.
- **A domain of its own.** The keeper and the window server run in
  `people/=screen-NAME`, or `=screen-UID` for a name too long for a domain
  name: a sibling of the person's own `people/NAME` (ADR 0630), named with
  a character no account name may hold. The person's programs cannot
  signal it (ADR 0526), a freeze of `people/NAME` leaves it drawing, and
  Spark's stop of sessiond's domain does not reach it. The domain is named
  by the person and made before the keeper starts, because the keeper's
  process number numbers the session. authd holds no capability to it
  after the keeper has started.
- **Sockets in root's folder.** authd binds `wayland-0` and
  `wayland-0.apps` in `/system/live/authd/screens/N/`, a folder of root's,
  mode 0755, each socket the person's, mode 0600, and hands the listening
  sockets to the keeper as descriptors 5 and 6. No program of the person
  can remove or replace them. `WAYLAND_DISPLAY` is that absolute path. An
  elevated command asked for from a screen session gets that session's
  path whatever `elevate` sent, which amends the check of ADR 0843 that a
  socket the person made in a folder of theirs would pass.
- **A keeper's descriptors.** `/devices/null` as 0 to 2, the holder as 3,
  the link as 4 and the sockets as 5 and 6. The keeper hands all four to
  each window server it starts, so the sockets and the link outlast one
  window server.
- **Runtime folders.** Every program authd starts as a person, but an NFS
  worker, gets `XDG_RUNTIME_DIR=/system/live/authd/run/UID`: the person's,
  mode 0700, in a folder of root's. authd removes it when the person has no
  session left.
- **Login sessions** (ADR 1121) number each screen session, and the
  display layer gains RECALL and ATTENTION_PASS (ADR 1122), which sessiond
  needs to lock a desktop whose window server does not give the screens
  back.

## What this closes, and what it leaves

Closed: a program of the person cannot stop, trace, replace or type into
the window server, so the wall of ADR 0843 is whole. A program cannot draw
the sign-in, lock or secure screen, because only sessiond has the screens
then. A password typed at sign-in, unlock or a password change reaches
sessiond and authd and no window server, console or program.

Left:

- The window server can still be attacked through the Wayland protocol.
  An attack through it gains that person's session only.
- A program can draw a full-screen look-alike while its session is
  unlocked. Ctrl+Alt+Delete always reaches the real secure screen.
- A screen session authd takes back after authd restarts may not be ended
  by signals, because its processes are no longer below authd
  (`docs/deferred.md`).

## Consequences

- Where consoled is started without `--graphical`, as on a Server install,
  nothing changes: it boots to the text console.
- At most 8 screen sessions exist at once (SES-101), and a person has one.
  A session whose keeper ends, or whose desktop does not start, ends and
  says SES-102.
- who(1), w(1) and users(1) list a screen session as `screen N`.
- authd, consoled, windowd and login(1) document the new requests,
  options and folders in their pages.
- This record covers authd, consoled, the keeper and the window server's
  new mode, and the kernel's calls. sessiond's own program, and the
  sign-in, lock and secure screens it draws, come in a later change.

## Alternatives considered

| Shape | Who has it | Why not |
| --- | --- | --- |
| One window server for everyone, run by the system | macOS | One fault in a window server that every person shares exposes every person's windows to the one who found it. |
| A window server for each person, run by the person, with a greeter of its own | GNOME, KDE | It is the shape Dukovo 1.1 has, whose wall ADR 0843 calls incomplete, and the unlock password is typed into the person's own process. |
| A window server for each session, run by the system, with credentials typed on a screen only the system draws | Windows (a window server for each session, and the secure desktop) | **Taken**, on Radix's own mechanisms: the display stack, the secure key and tied input. |
