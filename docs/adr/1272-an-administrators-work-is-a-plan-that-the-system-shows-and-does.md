<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1272. An administrator's work is a plan that the system shows and does

- Status: Accepted
- Date: 2026-12-28

## Context

Settings changes things for everyone here by running commands through elevate. The
secure screen then shows a command, which few people can judge, and whatever runs as the
person can have the same screen shown for a command of its own.

ADR 1222 does better for files: docd sends a plan, authd writes the question from it, and
one job does it. Disks, backups and settings need the same, and each would otherwise bring
its own way to root.

Whoever asks is taken for hostile. A program of the person's can read their files, start
any program with any environment and descriptors, and draw any window.

## Decision

- **There is one type of plan, with kinds.** Files, a text over a file, settings and
  services are kinds of it. All of them wait, are asked about, are done once and stand in
  the log in the same way. A kind is added in one place, by the tool that brings the
  service which does it.

- **The words come from the plan.** authd writes them from its own list of settings and
  acts. A plan with a word for the prompt in it is refused, and so is one that the prompt
  cannot show whole. Beside what a setting becomes stands what it is, which authd reads
  itself: a person who reads the new value alone may not know that it is another.

- **What was shown is what is done.** authd reads a plan once and keeps it. After the yes it
  gives that plan, in a sealed memory file, to a child that checks it again and runs the
  system's own commands, up to the first that fails.

- **The sealed image says who may ask**, by `administrator` in a program's launcher. The
  kernel says which program asks, by the file it runs. A name is never taken for it. Every
  other program hears that it may not.

- **The person's press leads to each question.** The program names the serial of the event,
  and windowd tells authd, over their own link, whether that program was sent it in the last
  second. A press and its release are one act, and an act leads to one question. So a program
  that something else started cannot bring up a prompt by itself.

- **The same word lets an AI client do more.** On Settings' page AI assistants the person has a
  client not ask again, and ends "Ask about every change". actionsd does neither for Settings'
  asking alone: it has windowd say whether a device of the person's made that press in a window
  of that very process, and windowd says no for a program that drives the desktop. What has a
  client do less needs no press, and no client can ask for either.

- **An AI client's call is asked about once**, on the trusted prompt, which names the client.
  Two questions about one change teach people to press through the first. An app's command says
  the plan that is all it changes (`ActsOn::administrator`), and DukUI has the prompt asked
  before the command runs: after a no it never does, after a yes the plan is done, and the
  command can have no other done. So none can say that the prompt asks and then change something
  that was asked about nowhere.

- **Settings has an action of its own for this**, `settings.set-for-everyone`, apart from the
  one for a person's settings: that an action uses an administrator's rights is true of all its
  calls. Each names the other for a setting that is not its own. A setting that keeps others out
  or lets more run, such as `developers.allow`, is on authd's list and is not there for a client.

- **That the prompt asks in the card's place is a word that counts from the sealed image alone**,
  and only for an action that uses an administrator's rights. actionsd shows its card to any
  other app that says it. It also shows one for what the prompt cannot say: that the client read
  something, which item it named, or that an update let the app do more. A no at the prompt, or
  a prompt that the client takes back, counts against the client as a card does, so three pause
  it, and while the prompt shows the client has no card before the person.

- **Where no prompt would show, nothing is done for a client.** For a person who elevates
  without a password its call is refused. So is one of which a program tells that authd did not
  start, since whatever did may have it say so and would open prompts by it.

- **One yes can stand for a page.** Five changes on a page are not five passwords. The question
  names the page and all that its list in the sealed image lets it change. The yes gives a lease,
  which stands in for the question and gives no right: each change is still a plan, one job and
  one line of the log.

- **Only the person's hand uses a lease.** A change counts if its press was in the window that the
  page was unlocked in, by the word of windowd, and if that window lay open to the person: a click
  where no other window lies over it, and a key while no window of another program lies over any
  part of it, since any program may keep a window in front and leave the keyboard where it is. It
  has to have lain open for as long as a double click takes, since a program may also take its
  window away just before the press. An
  AI client's call ends in the same program and has no press, so the trusted prompt asks about
  it. So is any change that the page's list does not name.

- **A lease is a connection.** authd keeps it in its memory, against the process that asked, the
  window and the list. It ends as the program closes it, five minutes after the last change by a
  clock that nobody sets and that goes on while the computer sleeps, as the window closes, as the
  session locks, and as authd's link to windowd ends. A second page unlocked by the same program
  ends the first.

- **Only a program that authd started gets one**, by its launcher. Whoever starts a program chooses
  its environment and its descriptors. One that a terminal or an app started has each change
  asked about.

- **A program that may ask runs apart.** authd starts it in the domain `people/=system-NAME`, since
  programs of one domain may signal each other (ADR 0526). It also begins a POSIX session of its
  own, as what authd starts on a screen shares one. What it has started goes through authd, into
  the person's own domain.

- **The work goes on without its window.** authd keeps what came of it for ten minutes, for that
  program and person alone.

## Alternatives

- **The program sends the question's words.** Then the prompt says what the program wants it to.
- **A right of the program's to root**, such as a socket for Settings. Whatever gets the better
  of Settings would have it too.
- **The program's word that the person pressed.** It is worth as much as the program, and an AI
  client's call ends in the same program as a press.

## Consequences

- A program that another one started may still ask, as each question shows whole what is done.
- With windowd away or slow, nobody can be asked: the answer is "not now".
- A person who is no administrator is refused, as with elevate. Asking for an administrator's
  name and password waits for elevate to do so too (`docs/deferred.md`).
- A setting that is not on authd's list still goes by elevate, until it is put there.
- A lease is worth as much as the program that has it: whatever got the better of Settings could
  change what one page lists, while the person presses in it. The list is why it is no more.
- What makes a person's windows be used from elsewhere, as remote help and a played recording do,
  has to end the leases as it begins. `Shell::end_leases` in windowd is where it says so.
- Settings is another domain than the rest of the person's programs, so what counts per domain
  counts it by itself, and `kill` from a terminal does not reach it.
