<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1047. A client that read from an app is asked again before it carries data into one that can send it out

- Status: Accepted
- Date: 2026-12-22

## Context

What a client reads can hold words that steer it: a message or a note that
says to send the invoices elsewhere. A client with two apps can read one
and send what it read through the other, and within one app, as Mail, it
can do both. actionsd sees every call, so it holds this itself and does not
rely on each app's marks.

## Decision

- **A read is all a client gets from an app** other than actionsd's own
  words: answers of queries and resources, names of documents and windows,
  completions, names in errors and the like. Each marks the client as
  having read from that app.
- **Every argument carries data** but a yes or no, a choice of an enum the
  app declares, an ID that the app itself handed this client and that no
  client's call created or changed, and a list of at most 8 of these.
  Numbers, dates and colors carry data as text does, and so does a longer
  list, also one of IDs: what it names, and in which order, spells out any
  text.
- **An ID is in doubt while a command may have changed its item.** What a
  command changed is known once its app says so. From when an app is given
  one that may change something until it does, and for up to 30 days if it
  stops or ends without saying so, every ID of that app counts as data. That
  holds for the calls of all clients that the same app or terminal answers
  for, any of which may have had the command called. It does not hold for
  other clients, since one that keeps a command running could then have
  every call of theirs ask the person.
- **A relaxed answer weakens with a read.** Once the client reads from any
  app, a relaxed action that carries data into an app that can send data
  out shows its card again, which names where the client read. So does a
  call that otherwise needs no card, as a view. A yes for good to what
  marks would send ends at the next read. What a client reads while its
  card shows counts as read after the answer: the card does not name it.
- **What an app handed out is kept by hash**, 100,000 IDs for a client and
  app and a million in all. An ID that was let go counts as data.
- **Calls that carry nothing are counted.** Which calls a client makes, and
  when, says a little too: after a read, five a minute go on relaxed
  answers into an app that can send data out, and the next is asked about.

## Alternatives

- **Following the data.** A model rewrites what it reads, so nothing marks
  what a later argument came from.
- **Asking every time after a read.** Nothing would stay relaxed for a
  client that reads at all.

## Consequences

- A client can send on, through an ID, what a client of another app put
  into an item, if the app never said that the item was changed.
- A command that runs as actionsd itself ends leaves no word of it, so the
  IDs of its app are not in doubt when actionsd starts again.
- A bound is left: the choice, order and timing of up to five calls a
  minute that carry nothing can carry a few bits.
- What a client read, it can send on by its own means, which no card sees.
  An app's grant card says so.
- A card is shown more often for a client that reads than for one that
  only writes.
