<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1087. Only the person reaches past the app's window: shortcuts that work from anywhere are proposed by the app and kept by windowd, which sends only the command; a screen or a window is captured only after the person picks it in windowd's picker, with an indicator no app hides and `.private()` windows left out at composition

- Status: Accepted; built in part: shortcuts that work from anywhere (Phase 23a, 3a), and capture waits for Phase 26
- Date: 2026-12-19

## Context

Two things an app may want reach past its own window: a key that works
while another app is in front (push to talk, a quick-entry window, a
screenshot) and a picture of another window or the screen (a call that
shares one). Each is also what spyware does: a program that reads keys
typed in other programs is a keylogger, and one that reads the screen
sees everything. Neither can be an app's to take. Both must be the
person's choice, made where an app cannot fake or hide it.

## Decision

- **A shortcut that works from anywhere is proposed by the app and kept
  by windowd.** The app proposes a key for each such command through the
  Wayland protocol *dukovo_global_shortcuts_v1*
  (*dukovo-global-shortcuts*(7)). windowd keeps the keys itself, so that
  no app ever reads a key typed into another. When the key goes down
  windowd sends the app the command's ID, and *released* when the key or
  a modifier of it is let go, which a command held down uses. The app
  learns of its own commands alone.
- **The person decides, once.** A proposal that can be had is put to the
  person on a card drawn by windowd, which names the app, the command's
  label and the key, with Allow, Change key and Don't allow. The answer
  is kept in the person's settings for the app's bundle ID, so an app
  cannot claim another's answers. In a screen session authd vouches for the
  ID, and no program of the person's can claim them either (ADR 1098). On a
  desktop started at a console the runner of the app's sandbox does, and
  what runs outside a sandbox can pass for one there.
- **An app does not wear the person down.** After a card that was refused or
  that nobody answered, the app of that bundle ID has its next one only after
  a pause: a minute, and twice as long each time in a row, up to an hour.
  Allowing one forgets it. What the app proposes in the pause, and what it
  has waiting as the pause begins, is refused at once as declined, and
  nothing is kept of it. A card that the app takes back while it shows counts
  as unanswered from the second in a row on. The pauses are in windowd's
  memory alone.
- **A proposal cannot take a key the system keeps or another app holds.**
  Keys without Ctrl, Alt or Super are typed with and refused. So are the
  keys windowd and the desktop keep (the consoles' and the session's
  chords, Super's, Alt+Tab, the screen reader's), and a key another app
  holds. A refused key is answered at once, with the reason.
- **A shortcut fires only while the person's session is open and this
  desktop is in front.** The key reaches the app that proposed it and no
  window.
- **In a DukUI app** `#[command(global_shortcut = "Ctrl+Alt+Space")]` on
  a model's command proposes the key, `cx.global_shortcut(command)` gives
  the key the person chose, and the command arrives with the person as
  its origin.
- **A screen or a window is captured only after the person picks it in
  windowd's picker**, which windowd draws and no app can. An indicator
  that no app can hide shows while anything captures, and a `.private()`
  window is left out of every capture when windowd composes it.

## Built

- **Phase 23a, PR 3a: the shortcuts half.** The protocol, windowd's key
  path, card and store, and DukUI's `global_shortcut`,
  `cx.global_shortcut` and `app.press_global(..)`. The card ends after a
  minute: the app is told its shortcut was *declined* and nothing is
  kept, so the app may propose it again once its pause is over. A
  proposal that is typed with is refused at once. For one that the desktop
  keeps or that another app has, the card asks the person for another key,
  as it does when their own choice cannot be had.
- **Phase 23b, PR 1: an app that does not run.** A key the person
  allowed starts its app when the app does not run (ADR 1098: the
  session's own way of starting an app). The press waits for the app to
  propose the command again, for 30 seconds at the most, and is told to
  it then, so an app needs no code of its own for this.
- **Settings' list of every app's shortcuts.** The page Shortcuts shows
  the key of each command, and the person changes it there or leaves none
  (ADR 1213). windowd tells an app that runs at once, with the *changed* or
  *refused* that an answer on the card has.
- **Not built.** The capture half (the picker, the indicator and the
  composition rule) is Phase 26.

## Alternatives

- **Let an app read keys while it has no focus.** Is a keylogger by
  another name.
- **Let the app choose its key and tell the person afterward.** An app
  could take keys the person uses in other programs, and the person
  could only find out by it going wrong.
- **Keep the answers by the app's name.** Another app could take the
  name.

## Consequences

- No app can read a key typed in another, and none learns which keys
  other apps hold.
- A person who answers a card once is not asked again. A person who
  ignores one is asked again when the app proposes after its pause, as it
  does when it next starts.
- An app that proposes several shortcuts at once has the others refused with
  the first that is. It proposes them again later.
- windowd gains a first card of its own, drawn by the same code as the
  picker's, which later cards use.
