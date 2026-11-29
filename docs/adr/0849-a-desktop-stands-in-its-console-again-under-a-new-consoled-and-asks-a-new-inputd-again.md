<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0849. A desktop stands in its console again under a new consoled, and asks a new inputd again

- Status: Accepted
- Date: 2026-11-28

## Context

A desktop has the screens by a loan of consoled and its devices by
descriptors inputd handed it (ADRs 0713, 0715). Both are services
Spark starts again when they end. The desktop outlived each already:
it kept the screens when consoled went (ADR 0716) and read on from the
devices it had when inputd went. What it lost was the connection, and
with it what the connection was for:

- The new consoled stood under the desktop and knew of no console the
  desktop stood in. Ctrl+Alt+F1 to F12 showed no console until the
  desktop ended.
- The new inputd knew of no desktop. A keyboard plugged in afterwards
  was not handed over.

Both were rows of `docs/deferred.md` that waited for the desktop as a
session.

What consoled lends the screens to is a holder of the display layer,
and the holder is the desktop's: the new consoled never had it. And
consoled may not take a program's word for which console is its own.

## Decision

- **The desktop asks again by itself.** When its connection to
  consoled or to inputd ends, windowd goes on, and tries that service
  again a second later. After each try that fails it waits twice as
  long as before, up to a minute. Nothing else wakes a still desktop.
- **A borrower asks consoled to stand in its console again**, on a
  socket of its own, `/system/live/consoled/stands`, with one line,
  `stands N`, and a descriptor of its holder. consoled answers with
  the same line, with `busy` if another program stands in a console,
  or with `refused`.
- **consoled decides by what the kernel says of the asker**, as for a
  loan: root's program may stand in the console it names, and another
  person's program only in the console whose session it is of.
  windowd asks no more after `refused`.
- **From the answer on the connection is the loan's**: the borrower
  says which console it gives the screens back for, consoled lends
  them again when its console is chosen, and tells it of prompts
  (ADR 0846). Nothing is lent by the answer itself, unless that
  console shows and consoled has the screens.
- **The descriptor lets consoled read the holder and pass it on, and
  nothing else.** The display layer lends the front only to a holder
  its lender may read, so a descriptor that could only be passed on,
  as inputd's is, would not do. consoled opens no holder for such a
  borrower: it lends to the one it was handed, and a file that is no
  holder is refused by the layer when the front is lent.
- **One program asks at a time.** consoled keeps one connection that
  has not spoken yet; the next to connect takes its place.
- **windowd asks a new inputd with its holder, as at its start**, and
  is sent every device anew. It reads the devices it had until the
  new inputd first answers with anything but a refusal, then lets
  them go and reads the new ones, so that no key is lost between and
  none is heard twice. Keys and buttons that were down are let up for
  the programs first. A refusal because 16 programs are connected is
  tried again; any other refusal is not.

## Alternatives

- **consoled finds the borrower itself**, by asking the display layer
  who is in front. The layer says that a holder is, not whose, and
  consoled would still need the holder to lend to.
- **Ask on the loan's own socket.** There, connecting is the request
  and consoled answers at once with a holder it opened. A second kind
  of request on the same socket would have every borrower wait to
  learn which kind it is.
- **A descriptor consoled can only pass on**, as inputd is given. The
  display layer refuses to lend to it: found by reading the kernel's
  check, as no host test has a display layer to refuse.
- **Let the old devices go as soon as inputd is back.** Between
  connecting and inputd's answer the desktop would have no keyboard,
  and a key typed then would be lost.
- **Try again at a steady second.** A service that stays away would
  wake every desktop every second for ever. The times thin out, and a
  desktop at rest stays at rest (ADR 0714).

## Consequences

- Root's desktop survives a restart of consoled whole: the boot test
  `desktop-window` switches to a console and back under the new
  consoled.
- A person's desktop is of their console's session, which ends when
  the consoled that started it does: the terminal hangs up and the
  session's programs are told to end. For it this decision covers a
  consoled that dropped the connection and is still there. A session
  that outlives consoled is its own piece of work
  (`docs/deferred.md`).
- A keyboard plugged in after inputd was started again is heard, as
  the same boot test checks with the next key.
- consoled has a second socket, and takes in only root's programs and
  programs of a console's session on it.
- The desktop logs when it stands again and when inputd is back, so a
  person who reads the log sees that the services went and came.
