<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1046. The person grants each app to each client, may relax single actions, and a kept no follows whoever answers for the client

- Status: Accepted
- Date: 2026-12-22

## Context

A client that may do everything once it is let in is too much to say yes
to, and one that asks before every step teaches the person to press Allow
without reading. People also press Allow to make cards stop, and a program
can start itself anew as often as it likes.

## Decision

- **Three yeses.** A client is let use apps at all, then each app, and
  then each change and each read of the person's content is asked about.
  What shows or reads nothing of the person's content goes with the app's
  grant.
- **A change may be relaxed**, action by action and client by client.
  What is destructive, what the app confirms or marks as always asked, and
  what uses the camera, the microphone, location, screen capture or
  elevation is asked about each time. A relaxed answer is kept against what
  the action was, so an update that changes its risk, what it uses, its
  description or its arguments asks again.
- **An update tells what it added.** One that adds a way to send data out
  asks for the app again. After any other, the next card of the client in
  that app names the actions it may call since.
- **Grants last as long as the client.** An app's last until taken back,
  and lapse after 90 days without a call. A process's end with it. What the
  person typing relaxed ends when the session locks, or after 12 hours.
  While a grant that lapsed, or that an update ended, waits for the person,
  lists tell the client what the app offers and nothing of what is open in
  it.
- **A card never says what is installed.** A client that asks for an app
  hears the same words whether nothing matched, the person declined or
  nobody answered.
- **A kept no is against whoever would come back**: an app, a plug-in by
  the name its app gives it, and for a process, the app or terminal that
  answers for it, so a new process gains nothing. A no about an app also
  ends a grant of it that another process has and that no longer holds.
- **A plug-in under a new name is asked about again**, as after an update
  that puts its version into its name. An app that renames its plug-ins to
  be asked about gains little: the pauses and the first cards of all of its
  plug-ins and processes are counted together.
- **Cards stop by themselves.** Three refusals in a row pause the cards
  for a minute, then 10 minutes, then an hour, and then until the service
  ends; one owner's clients get three first cards an hour, which does not
  bind what the person types. What the person says to a process or a
  plug-in counts for its owner too. What they say to their own typed line,
  or to an app that is a client itself, counts for that one alone, so a yes
  to it lets no script ask again. A client may call each app 50 times a
  second.
- **The pauses are kept in the service's memory** and end with it, also
  when it starts again within one sign-in. Nothing it has tells one sign-in
  from another: a login session has the number of its first process, and
  the numbers of processes begin anew at each start of the machine. A pause
  that was stored with such a number could stop a client on another day.
- **The managers' rule** of a managed account (ADR 1110) holds over the
  person's yes: *ask* has a manager asked before a client is let in, and
  *never* offers nothing. A client hears what a person's answer would give.
  A manager is asked about, and their yes is looked up by, the client's
  name and the ID of the app that a no to it is kept against, such as
  `Mail (org.example.mail)`: an app chooses its name, and one that takes
  another's gets no yes that was given to that one. A manager's yes to what
  the person types ends with that shell.
- **What the person decided is theirs to see and take back** with
  *actions*. Listing, the log, taking back a no and letting remote clients
  in need the person typing. Taking a grant back only makes less, so any
  program may. It hears the same words whatever there was, so that it does
  not learn which clients and apps there are, a kept no stays, and the log
  names the program.

## Alternatives

- **One grant for every app.** A client let in for one app would reach the
  person's mail.
- **Relaxing by risk, for all actions at once.** The person would allow
  actions they have not seen.

## Consequences

- A script that the person runs often is asked about its app at each run.
- A grant that was not saved, as on a full disk, is asked for again.
- A program can take back what other clients may do, and the person is then
  asked about it again.
