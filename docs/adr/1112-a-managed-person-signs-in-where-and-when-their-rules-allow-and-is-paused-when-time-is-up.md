<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1112. A managed person signs in where and when their rules allow, and is paused when time is up

- Status: Accepted
- Date: 2026-12-11

## Context

The rules of a managed account (ADR 1110) say where its person signs in
and when. Other systems sign a person out, or lock their screen, when
their time is up, and the work they had open is lost or left half done.
A person's processes run in their own resource domain (ADR 0630), which
the kernel can freeze (ADR 0941): every thread in it stops where it is,
and goes on, with nothing lost, once the domain is thawed.

## Decision

- Places: a managed person signs in at this machine (`screen`: the
  consoles and the desktop), over SSH (`ssh`) and to the shared folders
  (`shares`) where their rules allow; `screen` alone by default. authd
  checks it at each sign-in, and for SSH before the key's proof, so no
  proof is spent.
- Hours: windows of the week, such as `mon-fri 07:00-20:00`, in the
  machine's time zone; none means any time. A window ends by midnight. A
  local time the clock skips starts at the first moment after it, and one
  it repeats at its first moment. More time, from a manager or a yes to
  an ask, runs from the end of the window the person is in, or from now.
- A sign-in outside the hours, or from a place the rules leave out, is
  refused after the right password only, so that the refusal tells
  nothing to someone who does not know it, and it says when the person
  may sign in next (ACC-109).
- Ten and two minutes before the end, a notification says so. At the end,
  authd freezes the person's domain: their programs are paused, not
  closed. More time, or their next window, thaws it. The person cannot
  thaw it themselves: their sessions hold their domain without the
  control right (ADR 0630).
- authd looks at the time only while a managed person has a session: at
  the next warning, end or start that matters, and again whenever a rule
  changes, a manager answers, or someone's first session starts or their
  last one ends.
- A managed person's jobs (crontab, at) run within their hours only; one
  that does not is counted as missed, as one while they are signed out
  (ADR 0478).
- A file of rules that cannot be read refuses no sign-in, so that an
  administrator can still sign in to mend it; the log says so.

## Consequences

- A later step of the desktop covers a paused person's screen with a
  shield that says why; the other people of the machine sign in as
  before. In that step authd tells the person's session about a second
  before it pauses their programs, and again when they go on, so that
  each app is told it sleeps and wakes. An app that looks can still tell
  a pause from a suspend: its monotonic clock runs on through a pause,
  where a suspend stops it, and its connections stay open, as they do on
  a machine whose suspend keeps the network up. A monotonic clock that
  stops for a paused domain is a kernel step of its own
  (`docs/deferred.md`).
- A person who stays signed in past their hours keeps everything they
  had open, and finds it where they left it.
- The clock of the machine is the one the hours are kept by: whoever can
  set it is root.
