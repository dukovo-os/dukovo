<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1130. A session behind is muted: the interface and its order come first

- Status: Accepted
- Date: 2026-12-12

## Context

A session not in front keeps running, locked, and its music goes on
(ADR 1125). When another person comes in front, they should not hear the
first person's sound. The service that would know which sound is whose is
audiod, and it must hear from sessiond which login session is in front.

The muting itself cannot be built yet. The kernel's audio has one player
for each output, and programs write the OSS files directly, so audiod has
no streams of its own to mute. The row for it is in
[deferred.md](../deferred.md).

What can be decided now is how a service hears of the sessions, and in
what order, so that the service that mutes later is written once.

## Decision

- **A request, `follow`, on sessiond's socket.** It is root's, so
  system services that run as root may ask. After `ok`, sessiond keeps the
  connection and says a line for each session as it stands: `unlocked N`
  or `locked N` for each open session, then `front N` for the one in
  front, if one is. After that it says each change as it happens:
  `front N` when session N comes in front, `locked N`, `unlocked N` and
  `ended N`.
- **The order is part of the interface.** A follower is told the
  sessions' states before the front, so that when it reads `front N` it
  knows every session `N` is among. A change is said after it is made,
  never before, in the order the changes happened.
- **At most 8 followers**, and sessiond never waits for one. A follower
  that does not take a line at once, or has gone, is let go and may ask
  again; its next `follow` begins with the sessions as they stand. A ninth
  is answered `no sessiond has 8 followers, the most it takes`.
- **`session follow`** prints the lines until sessiond ends the
  connection, then says that it ended and exits with a failure. It is how
  the interface is tried by hand.
- **Muting waits.** audiod does not follow yet. When it does, it mutes
  the login sessions that are not the one in front, and unmutes one when
  it comes in front.

## Consequences

- Nothing is muted. The sound of a session behind goes on, which
  sessiond(8) says.
- A service that follows must read lines as they come and keep up. One
  that is slow loses its connection, and its state with it, which it gets
  again by asking again.
- The lines carry session numbers, which are login session numbers, and
  nothing about the person. A follower learns who is signed in only by
  asking authd, which decides what it may ask.
- When the kernel's audio mixes streams, or audiod takes over the writes,
  the muting is a consumer of lines that already exist.

## Alternatives considered

- **Waiting to build the interface with the muting.** The order and the
  limits would be chosen by what one consumer happened to need.
- **A service that polls `session list`.** It would miss the moment of a
  switch, and the sound of the person who left would play to the one who
  arrived until the next poll.
- **Telling services over the link of each window server.** The link is
  between sessiond and one session; a service of the whole machine would
  need to reach each.
