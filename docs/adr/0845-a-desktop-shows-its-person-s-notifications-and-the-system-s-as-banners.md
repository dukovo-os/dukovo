<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0845. A desktop shows its person's notifications and the system's, as banners

- Status: Accepted
- Date: 2026-11-28

## Context

notifyd takes notifications from any program and passes them to the
programs that follow it (ADR 0212). Until now the one follower was
consoled, which shows each on a console's bottom line. A desktop
covers the console, so a notification sent while it showed was seen
by nobody.

A console is the machine's, and whoever sits at it reads its bottom
line. A desktop is one person's. notifyd does not ask who sends, and
every follower is sent everything: on a machine several people use, a
desktop that showed all of it would let any account put words on
another person's screens, in a place the person takes for the
system's.

A notification also competes with the window the person types in. It
must never take the keyboard, and one that covers what the person
works on has to go without a search for how.

## Decision

- **notifyd says whose a notification is.** With the sender's process
  and name it reads the account the sender acted for when it
  connected, from the kernel, and puts it on the notification as
  `user`. Nothing the request says changes it.
- **A desktop shows its own person's and the system's**: those whose
  `user` is the account windowd runs as, or root's. A line without
  `user` is not shown.
- **windowd follows notifyd as consoled does**, over one connection,
  asking for what comes from then on and for nothing kept from
  before. The connection is made without waiting and read without
  waiting. While notifyd is away windowd tries again after a tenth of
  a second, then after twice as long each time, up to a minute.
- **A notification shows as a banner**, windowd's own pixels over the
  windows: an icon, who it is from, the title in bold, and up to three
  lines of the body. How a banner looks is rows of the theme table
  (ADR 0719), and the frame library places and draws it, so the host's
  boot tests paint the same banner from the same code.
- **Banners stack from a corner of one screen**, the newest nearest
  the corner: the screen the pointer was on when the first of them
  came, and there until none is left. At most four show, and fewer on
  a screen too low for four. The others wait their turn, a critical
  one first. At most 64 wait; of more, the one that waited longest and
  is not critical is dropped.
- **A banner goes when its time is over or it is pressed on.** Its
  time is the sender's, if the sender said one (`timed`, which notifyd
  adds), and the person's setting otherwise, 5 seconds as built. A
  critical one, and one whose sender said 0 seconds, stays until it is
  pressed on.
- **A banner is no window.** It never has the keyboard. A press on it
  is the banner's and reaches no program, unless another button is
  held already, as in a drag that passes over it. The pointer over a
  banner is over no window.
- **Three settings** in windowd.json(5): `notifications.position`,
  one of the four corners; `notifications.timeout_seconds`, 1 to 60;
  and `notifications.do_not_disturb`, with which only critical ones
  show and the others are dropped.
- **While a banner shows, a full-screen window is not shown from its
  program's own memory** (ADR 0728): the screen is drawn as always, so
  that the banner is on it.

## Alternatives

- **Show every notification, as the consoles do.** One account then
  writes on another's desktop. The consoles keep doing so: a console
  belongs to no one person, and its line names the sending program.
- **Have notifyd send each follower only its own.** notifyd would
  have to know which follower is whose and what "the system's" means
  for each; the rule is the shower's, and the consoles' differs.
  notifyd says what the kernel says, and each shower decides.
- **Banners as windows of a helper program**, as desktops built from
  layer shells do. A helper is one more program that can take the
  keyboard by mistake, and its pixels are no more trustworthy than any
  window's. The password notice (ADR 0846) has to be windowd's own,
  and the two share one stack.
- **A banner on every screen, or on the screen the pointer is on at
  each moment.** The first shows one message several times; the
  second moves the stack under the pointer while the person reaches
  for it.
- **Actions, pictures and markup in a banner.** Nothing sends them
  yet, and each is a way for a sender to draw what looks like the
  system's. Plain text now; the rest with the desktop's shell.

## Consequences

- `notify-send` works in the desktop as at a console, and a service's
  warning reaches the person who is at the screens.
- A notification sent while do-not-disturb is on is not shown later;
  `notifications`(1) lists it. A list of missed notifications is the
  desktop shell's (release 1.6).
- notifyd's line gains `user` and `timed`. A follower that does not
  know them ignores them, and a line kept by an older notifyd reads as
  one of no account, which a desktop does not show.
- An app's and an elevated program's notifications show like any
  other, under the name the kernel gives the sender. No permission
  gates sending one; notifyd's limit of 10 in 10 seconds for each
  process does.
- The banners are drawn by the processor with everything else, and a
  desktop on which no banner shows is woken by none: the time a
  banner goes is one of the times windowd's wait ends at.
