<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1188. A session's screen reader is heard through sessiond, while the session is in front

- Status: Accepted
- Date: 2026-12-24

## Context

A desktop's screen reader speaks, and writes a braille display, on the
connection its window server keeps to the program that lent it the
screens (ADR 0882). A desktop that `desktop(1)` starts at a text console
borrows them from consoled, so consoled hears it.

A session that signed in at the screen does not borrow from consoled.
sessiond borrows the screens once, for its own screens and for every
session, and lends them to one session at a time (ADR 1120). consoled
knows of one borrower, sessiond, and tells it who reads. A session's
window server has no connection of its own to consoled, so nothing tells
it that somebody listens, and nothing would carry what its reader says.

Several sessions run at once (ADR 1125): behind the one a person sees,
another person's programs go on writing. And a session can be behind the
lock screen, where nothing of it is shown.

## Decision

- **sessiond carries it.** While something reads the screens to the
  person, each session's window server has a second connection to
  sessiond, for its reader alone. sessiond makes the pair of sockets and
  passes one end with the line *reader comes* on the session's link. The
  window server uses that end as it uses the loan's: the lines, their
  limits and their parser are ADR 0882's, without a loan behind them.
- **There only while something reads.** The connection comes when consoled
  says that the voice or a braille display reads, and is hung up when
  neither does. A session nobody reads to has nothing to write to.
- **Only a reader's lines.** sessiond hangs up on a connection that says
  anything else a borrower may say to consoled: another console, the
  machine's power, the reader's service. The session's reader is silent
  from then on: only a window server that was started again is given
  another connection.
- **Only the session in front is heard.** What another session's reader
  says is read off its connection and dropped, so that it neither waits
  nor is heard later. When another session, sessiond's own screens or a
  text console comes to the front, what was still being said ends at
  once. The text screen a session last wrote for a braille display is
  kept, and shown again when the session comes back, as its reader does
  not write it a second time. While the screens are off for idle, the
  session that shows when they turn on again is heard on, since who listens
  needs no picture, until it locks.
- **sessiond reads its own screens itself.** The sign-in, the lock screen
  and the secure screen are said and shown in braille by sessiond, the
  whole page as they come to the front. No session has a say while they
  show, so nothing behind a lock is heard or felt. A password field says
  how many characters it holds.
- **A braille display's keys go where the keyboard's go**: to the session
  in front, or to sessiond's own fields. They count as the person's input,
  and one that finds the screens off turns them on and does nothing else.
- **One switch.** The reader is on when a person turned it on, at the
  sign-in, in Settings, with `session reader` or with Super+Ctrl+S, and
  when readerd runs for the whole computer. windowd has no switch of its
  own: it passes Super+Ctrl+S on to sessiond, which counts it from the
  session in front alone.

## Alternatives

- **Each session's window server connects to consoled.** consoled would
  have to know the sessions, which one is in front and which are locked,
  all of which only sessiond knows, and a program of a person's own would
  gain a way to consoled.
- **The reader's lines on the session's link.** One connection less. The
  link has its own framing and limits, and is read only while its own
  messages keep up; a reader that says much would hold up a sign-out or a
  prompt. On a connection of its own it can be hung up on alone.
- **sessiond tells a window server when it comes to the front and trusts
  it to be silent behind.** A window server runs as the person. Another
  person's session would then decide whether it is heard over this one's.

## Consequences

- The words of a session's desktop take one more hop, a line between two
  programs that are awake for the key already.
- The system's own words stay the system's: no line asks for the trusted
  sound, and consoled's prompt and menu are said as before (ADR 0882).
- A window server that is started again after a fault gets a new
  connection, and its reader starts anew.
- sessiond reads what every session's reader says, also those behind, at
  most eight reads of a connection in a turn of its loop.
