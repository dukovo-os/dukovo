<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1048. The window server asks the person on a card of its own, that only their own input answers

- Status: Accepted; built in part: the cards, their queue, their words and
  the service's place in a session (Phase 23b, PR 1); the service itself,
  actionsd, comes with PR 3
- Date: 2026-12-22

## Context

An AI client acts on a person's apps through one service of the system,
actionsd (section 43 of the DukUI design). What a client may do is the
person's to say, often in the moment: this app or not, this message or
not. The client would like a yes, and may be steered by whoever wrote what
it read. So the question must be one that no program can word, cover,
answer or time.

consoled's prompt (ADR 0846) is no answer to this. It asks for a password,
before a program gets more rights than the person's, and takes the whole
screen. Here a program acts within the person's rights, many times a day,
beside the person's own work.

windowd reads the keyboard and the pointer itself, draws over every
program, and is out of reach of the person's programs in a screen session
(ADR 1120).

## Decision

- **windowd draws the card**, in front of every window, banner and mark. It
  draws it from data: who asks, which app, which values. The words around
  the data are windowd's own. Whatever a program chose stands apart as a
  name, a path or a quoted line, is cut where it is long, and is whole under
  Details. Nothing of it is dropped: a character that has no picture of its
  own is written as its escape, but where it has its use, as a joiner within
  an emoji has. An address is never cut, and every such character in one is
  written so. Who asks comes first, in the system's words.
- **One card at a time, by turns.** Each client's oldest card shows in its
  client's turn, so asking more holds nobody else back. A card waits five
  minutes at the most, shows for one, and unanswered is a no. A card that
  goes on from the person's yes to the same client may show first.
- **Only the person's input answers it.** A press counts when the card has
  been on the screen, unmoved, for half a second, or a second where another
  card or a banner just was; when it is no part of a double click; when the
  pointer came from beside the card onto it since it showed, or since it
  showed elsewhere under the pointer; and when it ends on the button it
  began on. Any other press starts the wait again. windowd has presses and
  keys from the machine's own devices, and a braille display's from
  consoled. Text from an input method, and whatever else a program sends,
  answers nothing.
- **Only a device of the machine's brings the pointer onto a card.** The
  place at which a program would have the pointer after a lock is not gone
  to where a card, a banner, a panel or a mark covers it. A pointer that the
  edge of a program's confines or a change of the screens puts on a card has
  not come onto it. While the pointer rests on a card without having come
  onto it, the buttons look off, unless the card has the keyboard.
- **The keyboard is never on a card by itself.** Super+A sends it there, onto
  a button that says no. It is a window's again after a press anywhere else,
  and as soon as another window has the focus or a panel of the desktop's
  opens. A key with Ctrl, Alt or Super held never presses a button nor steps
  to another: a chord of the desktop's does what it always does, and any
  other goes nowhere.
- **Nothing is allowed unread.** The buttons that say yes are off until every
  part of the card was on a screen, from its top to its end with none left
  out. A part counts once a frame that has it was drawn, and not where it
  fades at the edge of the view. A part that was jumped over, as by End, does
  not count, nor does what is below it: the person goes on from where they
  were. A page is what shows between the fades, and a turn of the wheel goes
  a page at the most.
- **Never while the person is away.** No card shows on a locked session or
  while another is in front. One that showed waits, and has its minute anew.
- **The screen reader** says a card when it appears, who asks first, and
  reads each part once the keyboard is on it. It never presses anything on a
  card.
- **One protocol, for one program.** *dukovo_consent_v1* is offered on the
  one connection windowd made for the actionsd it started. Nothing tells
  windowd that a program is actionsd but having started it. The same
  connection carries to the secure screen's prompt (ADR 1123) the name of
  the client that may be behind an app's ask for an administrator's rights.
- **An app may ask for the service, and get nothing else by it.** An app
  keeps work that came from a client until the person said yes, and only
  actionsd asks them. *dukovo_app_actions_v1*, offered to every program of
  the desktop's, has one request, for actionsd to connect to the app. windowd
  starts actionsd if need be and says which process asked, and actionsd asks
  bundled which app that is. A program that is none is passed over, and one
  request of a connection counts in ten seconds.
- **The service is the session's.** authd binds *actions-0*, the socket AI
  clients connect to, beside the desktop's own, where no program of the
  person's can replace it, and asks the kernel to keep who connects (ADR
  1097). windowd starts actionsd in the session's own domain when a client
  first connects, so a person with no AI client runs none. Each start is
  given what it needs as descriptors: the socket, its store, a connection to
  bundled made for the person, and the desktop's. The store is
  _/system/state/actionsd/_*uid*, the person's, in a folder of root's that
  no program of theirs walks into, and goes with the account.
- **The cards of global shortcuts** (ADR 1087) are these, under the same
  rules.

## Alternatives

- **A card drawn by actionsd or by the app.** A program can draw over or
  beside another's window, and a person could not tell a real question from
  a picture of one.
- **A dialog that takes the keyboard.** What the person types for their
  window would answer it.
- **Allow after a fixed delay alone.** A client that watches the clock can
  still put a card under a steady run of clicks.
- **A connection to bundled and a store that windowd holds for good.** A
  service started again would read answers meant for the one before, and
  bundled may have started again meanwhile. Both are made at each start.

## Consequences

- A client that asks often makes itself wait, and cannot fill the screen.
- A person whose pointer is where a card comes up moves it off the card and
  back to answer, or uses the keyboard.
- What a program types for the person, as an on-screen keyboard or
  dictation does, cannot allow anything. A person who works through one
  needs a pointer, a keyboard or a braille display for the answer; sticky
  keys, slow keys and mouse keys work on a card as anywhere.
- A desktop that *desktop*(1) starts has no actionsd: its window server is
  within reach of the person's programs.
- There are no touch screens yet. A touch will have to begin on the card,
  under the same rules.
