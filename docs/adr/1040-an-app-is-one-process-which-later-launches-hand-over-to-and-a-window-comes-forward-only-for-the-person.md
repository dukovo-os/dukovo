<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1040. An app is one process, which later launches hand over to, and a window comes forward only for the person

- Status: Accepted
- Date: 2026-12-22

## Context

A person who opens a second document, or picks an app that runs already,
expects one app with one more window, one set of settings and one undo
of each document. Two processes of one app would each write its stored
files ([1041](1041-dukui-keeps-an-app-s-state-in-files-of-its-own-and-opens-its-windows-again-from-them.md))
over the other's.

A launch that reaches a running app must also bring the right window in
front, and nothing else may. A program that can raise its window whenever
it likes takes the next key the person types, which may be the end of a
password.

## Decision

- **One process per app and person.** `App::launch` first joins the app.
  Two files in `$XDG_RUNTIME_DIR/dukui`, a folder only the person's own
  programs enter, say who is the app: `ID.lock`, which the app holds
  locked for as long as it lives, and `ID.sock`, on which it listens. In
  a bundle that folder is the sandbox's own.
- **A second launch hands over and ends.** It sends the files and links it
  was started with and its activation token, and passes each file it can
  open as a descriptor, so that the app reads what the launch was given. It
  ends once the app's UI thread has taken the request. An app that quits
  meanwhile answers nothing, and the launch becomes the app as soon as the
  old process has written its files and ended. An app that does not answer
  for half a minute fails the launch with an error.
- **The app hears its own person and the system.** The kernel names the
  user at the other end; any but the app's own and root is refused. A
  request of another version of the message is not answered.
- **What a launch opens is the app's to say.** `App::opens_files` gives
  each file a window, in front of any kind; `App::on_open` sends the rest,
  or everything, as one command to the window used last that takes it, or
  to a model. A launch with neither opens a new window, or brings the one
  window of an `App::single_window` forward. A first launch with files
  opens those and not the first window.
- **A window comes forward by an activation token** (*xdg-activation-v1*).
  windowd counts a token as the person's only when the program that asked
  for it had a press or a key in the last second, or in the last second
  got what the person did in another way: its global shortcut, a drop, a
  close from the taskbar, an action of the screen reader. It works once, for 30
  seconds, and no longer after the person presses something in a third
  program or goes to a window of one, as with Alt+Tab, whatever they press
  then. A menu of the desktop's that they type in keeps the keyboard, and the
  window has it once that is closed. An event from
  before they went is no reason for a new token: the window with a long
  copy's progress, which comes a moment after the paste, does not take the
  keyboard from the app they went to. A window shown with any other token opens behind the active one
  and does not take the keyboard. A window that names no token opens in
  front, as before.
- **DukUI asks on behalf of who began the work.** A window opened or
  brought forward in a chain the person began asks as the person's. One of
  the app's own, a client's or a web page's comes up behind.

## Consequences

- A stored file has one writer, and needs no lock of its own.
- A link followed in one app opens in another in front, since the first
  passes on the token of the press. An app in a sandbox passes it to docd(8),
  and the desktop asks the window server what it is worth before it starts
  the other app (`open_for`): only a token that was given to that very app
  counts, so that no app opens windows in front with the press in another.
- What the person starts in the desktop has a token as well, which the window
  server makes for that press and hands down with the start (`launch`, `run`,
  and `open_here` for what the desktop starts itself): the process that is
  started may only hand over to the app that runs, whose window the press was
  for. A terminal gets none, as all that is typed in it would find it.
- A program can still open a new window in front by naming no token, as
  any Wayland program can. Taking that away waits until every toolkit in
  the catalog names one.
- A system service can hand an app a request over the same socket.

## Alternatives

- **A name on a message bus.** Dukovo has none, and the lock and the
  socket need no other program to be running.
- **Two processes that agree over each file.** Makes every stored file a
  protocol, and shows two of each window and model.
- **windowd raising whatever asks.** What a program raises itself for is
  mostly its own sake.
