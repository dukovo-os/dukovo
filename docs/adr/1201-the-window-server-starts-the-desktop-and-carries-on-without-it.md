<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1201. The window server starts the desktop and carries on without it

- Status: Accepted
- Date: 2026-12-23

## Context

desktopd draws what a person needs to get anywhere: the taskbar and the
Super menu. If it ends, hangs or cannot start, a person with work in open
windows must still be able to reach and save it. What ended it may be there
again at the next start, such as an icon it cannot read.

A session should also not come up in pieces. The sign-in's picture would
give way to an empty screen, and the taskbar and the picture behind the
windows would follow one after the other.

## Decision

- **windowd starts desktopd in a session on a screen,** unless
  `session.shell` in windowd.json(5) is false. The setting is followed while
  the session runs. A desktop that desktop(1) started at a console, and one
  of the Server edition, have none.
- **The session is up when the desktop is drawn.** windowd says so to
  sessiond once desktopd has a panel and a picture on every screen, or after
  1.5 seconds without them. The sign-in's picture shows until then.
- **When desktopd ends, nothing else does.** The windows, the picture and
  the work area stay. windowd starts it again, three times in a minute at
  the most, then tells the person and tries once a minute. The second start
  within a minute that follows a fault has the argument `plain`: desktopd
  then does without the icons of bundles and the wallpaper that the
  settings name, one of which may have ended it.
- **When desktopd hangs, its keys work still.** windowd asks whether it runs
  with every key and press that goes to it. If a second passes without an
  answer, windowd does itself what it can for the key that waits: Super
  shows windowd's own list of the windows. After five seconds without an
  answer desktopd is killed and started again. Before its first word it has
  fifteen, as a machine that is just starting is slow.
- **At rest nobody is woken for this.** windowd asks at most once a minute
  otherwise, and only when something else wakes it.
- **It ends with the session.** It reads the end of its connection, and has
  a second to write its files.

## Consequences

- windowd keeps its own list of windows, its notifications and the keys that
  move windows. They are the way out when the desktop is away, and all that
  a bare window server has.
- desktopd keeps on disk what has to outlive it, and reads the list of the
  windows and the state of the session anew at each start.
- A fault at every start is said to the person after the third, in words
  that name the two ways on: Ctrl+Alt+T for a terminal, and signing out.
- The boot tests of the window server alone turn the setting off.
