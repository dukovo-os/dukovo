<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1269. What the desktop opens by itself opens behind the window in use

- Status: Accepted
- Date: 2026-12-25

## Context

A person can have a stick, a disc or a phone opened in Atlas as soon as it is
plugged in. Other systems open that window in front, with the keyboard. Drives
are plugged in by people who are typing: a sentence ends in the list of files,
where letters choose a file, Delete moves it to the Trash and Enter opens it.

What is on the drive may be a stranger's. A window that comes to the front at
the moment the stranger chooses is also a way to catch a key that was meant for
another.

DukUI has a program start another only for something the person pressed. A
drive is no press.

## Decision

- **It opens behind the window in use,** without the keyboard, and its button on
  the taskbar calls until the person goes to it. Where no other window is open
  nothing covers it.
- **Nothing opens while the person is away, the screen is locked or a window
  fills it.** The notification is there afterwards, with the button that
  opens the drive.
- **The desktop alone starts something so.** It is the start "without a
  press" that apps of the person's session begin with. A program that asks for
  it is refused as before.
- **Nothing on the drive is run**, whatever is set, and no setting changes that.

## Alternatives

- **In front, once no key was pressed for a while.** A person who reads what
  they wrote is about to type.
- **Only the notification.** It is what is set as built. Who plugs in twenty
  cards a day asks for one step less.

## Consequences

- With "Open it in Atlas" the person presses the taskbar once, or
  Alt+Tab, to be in the window.
