<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1092. Middle-click paste is off unless the person turns it on, and a custom widget's text goes through text-input-v3

- Status: Accepted; built in part: the primary selection, its setting and a custom widget's text input (Phase 23a, 3b); every key reaching a remote desktop or a virtual machine only after the person's yes, with Ctrl+Alt+Esc always kept to release it, waits for the remote desktop and the games' rewrite after Phase 24
- Date: 2026-12-20

## Context

Selecting text and pasting it with the middle button is a habit of Linux
desktops, and a surprise elsewhere: a middle click meant to scroll or
close a tab can paste what was selected a minute ago into the wrong
place. The primary selection is also a second clipboard that every
program of the person's reads, so what is selected in a password field or
a private window must never reach it.

A custom widget that edits text, such as a terminal or a code view an app
draws itself, still needs the input methods, dead keys and password
managers that DukUI's own fields get.

## Decision

- **Middle-click paste is off.** `pointer.middle_click_paste` in
  windowd.json(5) is `false` as built. While it is off, windowd offers
  the primary selection's global and refuses it: every device is told that
  nothing is selected, a selection a program makes is canceled and a paste
  is closed with nothing written. Turning it on or off takes effect when
  the settings are read again, with no restart, and turning it off drops
  the selection that is held. The global is always offered, since a
  global that comes and goes is told to no program that is connected
  already.
- **The primary selection follows the clipboard's rule.** While it is on,
  only the devices of the program whose window has the keyboard are told
  what is selected; a program sets it only with the serial of a key or
  button event it was sent in the last second; and a paste is served only
  to a program whose window has the keyboard and was sent a key or button
  press in that second. What an elevated program selected is sent to
  elevated programs only. No byte of a selection passes through windowd.
  windowd writes the primary selection's server side itself, as it does
  the clipboard's, because the compositor library's module serves an
  input method client.
- **DukUI's text controls take part by themselves.** Selecting text in a
  text control offers it as the primary selection when the window's
  platform has it; a middle press in a text control places the caret and,
  while the setting is on, pastes the primary selection there, read off
  the UI thread as a paste is. A middle press places the caret even while
  the setting is off. A selection in a password field is never offered; a private
  window's will not be either, once windows can be private
  (docs/deferred.md).
- **A custom widget's text takes the same path.** A widget gives the
  window its text input state (`set_text_input`) and receives the input
  method's commit, composition and deletion around the caret as events, so
  its text is one path with DukUI's own fields (ADR 1034), and a password
  manager fills it as it fills a field. The widget API has no
  `set_text_input` yet (docs/deferred.md): until it does, a custom widget
  takes typed text alone.

## Alternatives

- **On by default, as on other Linux desktops.** The middle button also
  scrolls, closes and opens, and a paste that nobody asked for is a data
  loss as well as a leak.
- **The global offered only while the setting is on.** Programs that bound
  it before the setting changed would hold a dead device until the
  desktop restarted.
- **A second input path for custom widgets.** Each would need its own
  composition and its own password manager support.

## Consequences

- An app built with DukUI offers its selections to the primary selection
  whatever the setting, as the global is always there; while the setting
  is off windowd cancels each one, so nothing is selected.
- A program that is not DukUI's reads the primary selection under the
  same rule as the clipboard: no program in the background reads what the
  person selected.
- The remote desktop's side of this record (every key reaching a remote
  session only after the person's yes) is written with the remote
  desktop.
