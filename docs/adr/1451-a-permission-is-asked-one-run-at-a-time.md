<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1451. A permission is asked one run at a time

- Status: Accepted
- Date: 2027-01-01

## Context

A bundle's first run that wants a permission asks the person (ADR 0224).
bundled looked at what they had said before it asked, and not again.

Dukovo's first build on itself (ADR 1445) ended there. Cargo starts as
many linkers at once as there are processors. None was allowed yet, so
each asked whether LLVM may run with the person's access, and the console
showed the same words once for each of them. The first answer was *always*.
The next question looked like the one just answered, so nobody answered it;
after five minutes its time was up, its linker said that the person did not
allow it, and the build failed, with *always* on record.

On a machine with more processors it ended sooner: a question held one of
the 16 places for the connections that bundled answers at once until it was
answered, and the seventeenth linker was told that bundled is busy.

## Decision

- **bundled asks a person about one app's permission once at a time in
  each place**, a terminal or a screen session. The other runs that want
  the same wait behind the one that asks.
- **Each looks again at what was said when its turn comes.** *Always* and
  *don't allow* hold for all of them, and no second question shows. *Once*
  is for one run, so the next one asks.
- **A question that is closed, or whose time passes, is closed for the
  runs that waited behind it.** They are answered *cancelled*, as it is.
  A run that comes later asks.
- **A run that ended as it waited is passed over**: nobody is asked for it.
- **A run that waits for the person holds none of the 16 places.** How many
  wait is bounded with the other requests (ADR 1453).

## Alternatives

- **One question for all the runs, with one answer, *once* too.** *Once*
  would then allow runs that the person never saw asked, and a program that
  starts itself again in time would have them all.
- **Looking again only after a question was closed.** The person would
  still close or answer the same question many times.
- **authd or the console joins equal questions.** They know the words of a
  question, and not the grant that answers it.

## Consequences

- A question in another terminal of the same person waits for none of it:
  it is asked there, as each run is asked where it was started.
- A large build that is allowed *once* asks once for each of its runs, as
  that answer says.
