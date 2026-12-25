<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1209. Volume, power mode and eject go through the session

- Status: Accepted
- Date: 2026-12-23

## Context

The desktop's quick settings and the keyboard change the volume, choose a
power mode and eject a stick. The sound's settings, the performance
profile and `/volumes` are root's, and the desktop runs as a service's
account of its own that has no right to any of them. sessiond(8) already
knows who is in front, and changes the backlight for that person alone
(ADR 1135).

## Decision

The person in front asks sessiond, on its socket or through the window
server's link, and nobody behind or over SSH does.

- **Volume.** audiod(8) keeps the sound and takes root and the account
  `session` on a socket of its own. sessiond asks it without waiting.
  While a session is in front sessiond holds the volume keys, so that a
  press is one step and the level shows. On every other screen audiod
  reads the keyboard itself.
- **Power mode.** authd(8) runs `tune set` for sessiond and writes the
  audit log. `power-mode` in session.toml(5) keeps it to administrators,
  and a profile an administrator chose that is no mode's stays.
- **Eject.** authd unmounts a volume of volumed(8)'s list, as eject(1)
  does, and tells that person alone, in a notification, that it can be
  pulled out or which programs still use it. A USB disk is pulled out whole,
  so its other volumes go with the one that is named: "can be pulled out" is
  said of a disk with nothing mounted. One that is mounted elsewhere too, as
  the one that the system runs from is, is not ejected. Where a disk writes for more than a few seconds, the notification
  says to leave it plugged in, and changes once all is written.

## Consequences

- No program of the person's gains a right over the sound's settings, the
  profile or the disks: it can ask only what sessiond takes, while its
  person is in front.
- sessiond never waits for audiod or for a disk that still writes.
- sessiond's socket is open to every account, so an account has a bound on its
  connections, and some places are only for root and for the session in front:
  nobody behind can keep the volume or the lock from the person who is there.
- volumed's notice that a disk was pulled out too soon goes by what the
  kernel says of the mount, that the disk never saw some of its changes. It
  reads no other account's open files for it, and says nothing of a disk
  that had seen all.
