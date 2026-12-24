<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1202. The desktop speaks one private protocol with the window server

- Status: Accepted; it also names which pictures of windows show and where windows go in a view since [1215](1215-the-window-server-draws-the-pictures-of-windows-and-moves-them.md)
- Date: 2026-12-23

## Context

The taskbar, the Super menu and the desktop's other panels are drawn by
desktopd, a program of its own beside windowd. It has to put surfaces at
the edges of the screens, keep a part of a screen free of windows, have
the keyboard for a menu at the moment the person opens it, and give the
picture behind the windows. Whoever can do that can also cover the
screen, take what is typed, or imitate the window server.

Other desktops use wlr-layer-shell for the surfaces and further protocols
for the rest. Each of them is a global that any program may bind unless
the window server filters it, and none says what the keyboard is taken
for, what happens to keys that are typed before a menu shows, or what
stays when the panel's program ends.

## Decision

- **One protocol, `dukovo_shell_v1`, on one connection.** windowd starts
  desktopd with one end of a pair of sockets and offers the protocol's
  global on that connection alone. No program on the desktop's socket is
  told of it. Both sides ship in one image, so a version may change in
  any way from the last.
- **A panel is a surface on one screen, in one layer.** The desktop sets
  its size, its edges, its margins and what it reserves; all of it holds
  from the surface's next commit, as in wlr-layer-shell. windowd answers
  the first commit, and each change of the size, with `configure`, and a
  panel shows with its first buffer after it acknowledged one. There are
  at most 64 panels. One whose screen goes is closed.
- **The order is fixed.** From the front: windowd's own cards, prompts and
  banners, the magnifier's frame, `top`, a window that fills the screen,
  `panel`, the windows, `background`, and the picture. No panel can lie
  over anything windowd shows of its own. A window that fills the screen
  still goes to the screen from its program's memory (ADR 0728) while no
  `top` panel shows there.
- **What a panel reserves makes the work area.** Panels that reserve at one
  edge stack in the order they were made, and reserve at most a third of
  the screen in each direction. Maximized and snapped windows, new
  windows, dialogs, popups and windowd's own boxes keep to the rest.
  Windows that fill a part of the screen follow a change of it in the same
  frame, and another window moves only if its title bar is out of reach. A
  window that fills the screen has all of it, and dragging a window to
  snap it goes by the screen's own edges.
- **The keyboard is taken for something the person did.** A panel has it
  from a press on it, or asks with the serial of an input event of the
  last second, which is good for one request, and has two seconds to draw
  its first frame. The window the person works
  in stays the active one and has the keyboard again after: when the panel
  goes, or gives it back while it stays, as the taskbar does at Escape. A
  taskbar that was only pressed gives it back once the press, or the menu it
  opened, is over. What
  is typed between the event and the panel's first frame is held for at most
  250 ms and given to the panel in order, or to whoever has the keyboard
  then; windowd's own keys are never held.
- **windowd says when the person is done with a panel.** A press anywhere
  else, Alt+F4, or going to a window tells a panel that asked for it, once,
  and the press still reaches what it hit. Escape goes to the panel as any
  key does, since a search field clears before its menu closes.
- **The picture is windowd's once it is given.** It comes as a memory file
  sealed against growing, shrinking and writing, in the pixels of its
  screen. windowd reads it into a buffer of its own and maps nothing. The
  same picture for several desktops is held once, and the pictures of a
  screen that went are kept for a minute.
- **The windows are told as they are, once for each change.** desktopd has
  an object for each window that is no dialog and no utility window, with
  whose it is (ADR 1200), its title, its state, its place and how lately it
  was used. What changes together comes before one `done`. A title or a
  place is told at most once for each frame, however often a program changes
  it, and nothing is told while nothing changes.
- **desktopd says what is to be done, and windowd does it.** The requests are
  those of a window's own menu: show, minimize, maximize, close, and move to
  a desktop or have on all of them. Clearing the desk is one request, since
  a serial is good once; closing an app's windows is one for each, as one
  serial closes many (ADR 1200). A step of the wheel has no serial, and
  over a surface of desktopd's it lets one request in the next second: to
  go to another desktop, and nothing else.
- **The desktop's keys go to desktopd while it takes them:** Super, Super
  with S, X, T, B or a digit of the row above the letters, by the place of
  the key and not the letter it types, Super with W or Tab for its views, and
  Alt+F4 while no window has the keyboard. Each comes with its screen and a
  serial. The keys that move windows stay windowd's, and so does Super+D. A
  key that is held back for desktopd reaches no program.
- **A held switch between the windows is counted by both.** desktopd shows
  Alt+Tab's panel, and every key is that panel's once it has the keyboard.
  windowd counts the steps too, in the order desktopd lists the windows in,
  so that Alt let go before the panel is there, and a desktopd that hangs
  or ends in the middle, still lead to the window the person chose.
- **An app is started by its launcher's ID, never by a command.** desktopd
  names the launcher, one of its tasks and whose the app is to be. windowd
  holds that to the launchers there are, has the session start it, and
  answers with a word when it runs or why it does not. A command comes over
  the protocol for what is the person's own alone, one they typed or one of
  the launchers they made, and ADR 1203 says what holds it.
- **The session is told in bits:** whether it is locked, has the machine's
  screens, is new, and signs out. The last is windowd's word alone, since a
  sign-out may come from the desktop, from the secure screen or from the
  computer shutting down, and is canceled on windowd's own sheet. desktopd
  is told before any window is asked to close, so that it notes the apps
  that are open while they all are, and again when the sign-out is canceled.
- **What stays when desktopd ends** is the picture and the work area, until
  the next desktopd has a panel on that screen: no window moves for a
  desktop that is started again.
- **A panel is a window to the screen reader.** Version 3 of
  `dukovo_accessibility_v1` gives a panel an accessible object as a window
  has one (ADR 0880), and the reader is told of it by the name desktopd
  gave it. The reader reads the window with the keyboard, which a panel
  mostly is not when it has something to tell, as why an app did not start:
  desktopd gives such words to windowd, which has the reader say them.
- **Glass is windowd's to draw.** A panel that asks for it has what lies
  behind it blurred where it draws anything, as a title bar has (ADR 0879),
  where the person's look has transparency. The panel gets no picture of
  what is behind it. The taskbar asks for it; what opens over the windows,
  the Super menu and the dialogs, is solid, so that nothing behind it is
  mixed with what is read there. `set_blur` says how much of the blur there
  is, in thousandths, and takes effect with the next picture, so that a
  taskbar that the person made clearer has its blur and its colors change
  together. A panel that does not ask has all of it.
- **A panel hides at its edge by windowd's hand.** `set_auto_hide` asks for
  it, for a panel that lies along one edge. windowd knows where the pointer
  is, what has the keyboard and whether a window fills the screen, and moves
  the picture itself: no program draws a frame for it, and desktopd learns
  nothing of a pointer that is not on its panels. The panel comes when the
  pointer rests at the edge or when it is given the keyboard, stays while
  anything of the desktop's on that screen is in use, and does not come over
  a window that fills the screen. windowd keeps a menu or a tip of a bar 2
  points from it.

## Consequences

- A panel animates as a window does, with frame callbacks, presentation
  feedback and a frame clock, and is told when nobody sees it.
- A taskbar that hides by itself reserves nothing, and is drawn over the
  windows.
- A desktop that breaks the protocol loses its connection, and the person
  keeps their windows, windowd's own keys and the picture.
- A press on one panel of the desktop's counts as done with another. A menu
  that a second press on its button closes is told so before the button
  hears the press.
- A panel for other programs than desktopd would need another protocol.
