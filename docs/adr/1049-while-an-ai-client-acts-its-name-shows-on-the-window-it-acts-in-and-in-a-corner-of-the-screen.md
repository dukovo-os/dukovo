<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1049. While an AI client acts, its name shows on the window it acts in and in a corner of the screen

- Status: Accepted
- Date: 2026-12-22

## Context

Most of what an AI client does asks nothing: the person allowed it, for an
app or for good (ADR 1048). A person who looks at a window should still see
that something other than their own hand works in it, and one who looks at
none should see that a client is at work at all, and what it does. An app
could draw such a mark, or leave it out.

Dukovo has no taskbar until Phase 25, and so no place where the system says
how things stand.

## Decision

- **On the window.** While a call of a client is for a window, from the
  moment it arrives, the window's title bar has a mark with the client's
  name. windowd draws it as part of the frame: after the title, or over the
  end of the part of the bar that the app draws, which it covers. It takes
  half that room at the most, and a longer name is cut. Where the app's part
  is too narrow for a name, the mark takes half of the whole bar's room, and
  where no name fits there either, it is the client's sign alone: no window
  with a bar is without its mark. A modal dialog fastened to its window has
  no bar, and its client is marked on the bar of that window.
- **A press on it is windowd's.** windowd knows where it drew the mark, so
  a press there opens the list and never reaches the app under it, and the
  pointer over it is the arrow. A person who presses it to learn more
  cannot press a control of the app's that they do not see.
- **Which name.** A bar names, of the clients whose call goes on, the one
  that acted last, and otherwise the one that acted last of all, with how
  many more acted there: one that has finished hides none that works.
- **In a corner.** While any client acts, a mark with its name is at the
  bottom right of the first screen, in front of every window, a full-screen
  one too, and of every banner. Of several clients it has the first one's
  name and how many more there are. It takes a third of the screen's width
  at the most, or what its sign needs, and the name is cut before the count
  is. Where banners have that corner it is at the bottom left. While the
  magnifier enlarges the whole of that screen, the mark is in the corner of
  the part that shows, and a card that appears is brought into that part
  once.
- **What each does.** A press on that mark, or Super+A while no card asks,
  opens a list of the clients that act and what each does now, in actionsd's
  words, on a line under its name: name and words are written apart, so
  that neither turns the other's direction round. The list opens at its
  first row and scrolls by the keys, the wheel and a drag. Its last line
  opens the log of what they did.
- **It stays.** Each mark stays for ten seconds after what it shows is over,
  so that a call that took no time is seen. When actionsd ends, they go.
- **The same sign everywhere.** The marks have the sign of the AI client's
  card, always with the name, in a frame of the accent; in high contrast in
  a wider frame of the words' color. No mark is told by color alone.
- **The screen reader** says that a client is acting once, as it begins, a
  second client of the same name too, and reads the list.
- **Not on a locked session**, whose screen is not the person's alone. The
  marks show again after the unlock.

## Alternatives

- **A light, as a camera's.** It says that a client acts and not which, and
  a person who runs two could not tell them apart.
- **A mark in the list of windows,** as the battery has until there is a
  taskbar. It shows only to a person who opens the list, and this one is for
  a person who did not think to look.
- **A banner.** It goes by itself, can be turned off, and says nothing about
  now.

## Consequences

- The corner mark lies over a few rows of whatever is there, for as long as
  a client acts. It moves into the taskbar with Phase 25.
- A full-screen window's own picture is not shown by itself while a client
  acts, which costs a copy of each frame.
- On a bar that an app draws in, the mark may lie over a control of the
  app's at that end, which cannot be pressed while the mark shows. The
  window menu and the app's own menus are not under it.
