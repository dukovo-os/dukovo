<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1271. What the desktop does for an AI client the person said yes to on a card of the window server's

- Status: Accepted
- Date: 2026-12-29

## Context

A person wants to say "put these three side by side" to their AI client. The
windows are the window server's, the taskbar and the names of the desktops are
desktopd's (ADR 1201), and the client's calls and the person's rules are
actionsd's (ADR 1048). A client's text can come from a web page, so each of the
three could be led to ask for what the person did not want, and desktopd has no
event of the person's to show for it: it would need either a way around the
serials of ADR 1202 or a serial that somebody made up.

## Decision

- **An act is data, and the card says it.** A card for the desktop's own app
  (`org.dukovo.desktop`) carries a list of `consent::Act`, at most 20: show,
  minimize, close or move a window, arrange windows, make, name or go to a
  desktop, open an app, lock, sign out, restart, shut down, and have the person
  choose a picture. The window server
  writes the sentence from the act, with the window's title as it has it, the
  app from the system's records, and the desktop's name. An arrangement has a
  small picture. What actionsd wrote beside it is not shown for it.
- **The yes makes a serial of the window server's own.** It comes from the
  counter that numbers the input events, so it is never one of those, and it
  goes to actionsd with the answer, to the desktop's app with the call, and back
  with one request, `act`. The window server does what stands under it: all or
  nothing, once, within ten seconds. No other request takes it.
- **desktopd names a serial and nothing else.** Eleven of the acts have no
  request that takes a serial, and a request that named its act again would have
  to be compared with it. What cannot be said cannot be wrong.
- **One function decides what no client may touch** (`Shell::allows`): before
  the card, while it shows, as it is answered and right before the act. A window
  that is private or elevated, or has such a dialog, a dialog itself, such as a
  chooser of files, a screen that is locked. Cards and panels are no windows and
  have no number.
- **"Don't ask again" is kept by actionsd and checked here.** The same acts come
  as a request, `loosened`. To close a window, to sign out, to restart, to shut
  down and to give a picture of the screen are always asked for, whatever
  actionsd says. An act that nobody was asked about just now does not take the
  keyboard from a person who types, and opens an app behind the others. It does
  nothing to windows under a hand that moves the pointer or holds a button, and
  the client hears that the person is busy, or it would try again at once. That
  tells it that a hand moved within two seconds and nothing more, in the thirty
  changes of a minute that need no card.
- **Stop is a key that nothing takes away**, Super+Shift+Escape, and a row of
  the corner's list. It tells actionsd, empties the table and answers each card
  with a no, in that order, so that a client hears of the Stop and not that the
  person declined. It holds until the person lets the clients go on. The
  person's word has a number, so that what an actionsd read on the disk before
  does not undo it.
- **Stop comes first, and the question what becomes of the work after it.** What
  a client is about to do does not wait for an answer. The window server asks, as
  its cards alone are answered by the person's own hand and hidden by the lock,
  and puts back only what the notes give the stopped clients since each began.
  A client is known in the notes by its key, which actionsd hands on as it names
  the client. The notes also say which clients worked before the window server was
  started again. No program that drives the desktop answers the question. A job of
  authd's stops between two of its parts, never within one:
  half a part would leave the system as nobody had asked for it. What a client
  asks of an administrator while the clients are stopped is refused with no
  prompt.
- **A text that a client puts on the clipboard says so.** It is a copy of the
  window server's own with one kind of data more, `application/x-dukovo-ai-client`,
  which holds the client's name. A program that offers that kind is not heard
  with it. What is pasted into a terminal can run, so *Terminal* says whose the
  text is and pastes it when the person pastes again.
  The history of copies never has such a text: desktopd would offer it again
  as its own, without the mark.
- **The window server makes the connection between actionsd and desktopd** and
  hands each an end. It started both, so there is no name to claim and nobody to
  check.
- **actionsd takes acts over that connection alone.** Another app that names one
  loses its connection, also one that somebody signed with the desktop's ID. The
  acts are part of what the yes is held to, so the same act for another window
  has another card. actionsd neither reaches nor starts the desktop, and its
  launcher says so (`starts = false`): while the connection is away, a client
  hears that the desktop cannot be used now.
- **An act that needs a card has one, whatever the action's class is.** The
  desktop says what a call would do before it runs. If one of the acts is always
  asked for, so is the call, also where the person relaxed the action.
- **A relaxed answer is no blank one.** It holds for thirty changes of a client in
  a minute, and then a card asks again (ADR 1046). For what a list in the image
  names, such as the notifications, it holds for one conversation.
- **Who changed what is noted where it was changed.** Settings and the desktop
  note each change of a settings file, with the client's key beside its name,
  since two clients can have one name. Put back and a client's own undo go by
  the notes: a key goes back only while it has the value that the change left,
  and not past what somebody else chose between.
  Settings notes a change of the whole computer as well, with the administrator
  who allowed it. That one goes back on its page alone, where the system asks an
  administrator again (ADR 1272).
- **Four quick settings stand in no file of the person's, so none of them has
  such a note.** sessiond and notifyd hold how they are at the moment. For the
  power mode and do not disturb, which last, the service itself keeps who changed
  it last and from what: sessiond until it ends, notifyd on the disk with the
  setting. desktopd tells it which client asked. "Changed lately" asks both and
  lists the two among the notes, for as long as the change holds, and Put back
  has the service undo it. What desktopd says there is a name for the person to
  read: nothing is allowed by it, since any program of theirs could say one.
  The person changes the volume and the brightness many times a day with keys, so
  a value "from before" would soon be nobody's choice. The card of these two says
  that the person puts them back themselves, and that "Changed lately" does not
  list them.
- **A client asks for a picture, and the person makes it.** Its yes only starts
  the marking of ADR 1211, with a part, a window or a screen and nothing that
  copies or opens. The picture is then on a second card, as it would go, with
  *Send*, *Choose again…* and *Don't send*, on which the keyboard rests. Until
  the press on *Send* it is in the window server alone. It goes to actionsd over
  the connection of the cards, under the serial of the yes, and from there with
  the answer of that one call: desktopd hears that it was sent and never has it.
  No file of it is written and the person's clipboard does not get it. A program
  that drives the desktop, also an aid that presses for the person, can neither
  mark nor send for a client. Its longer edge is 2,000 pixels at the most, which
  a model reads as well as more.
- **Never in it** is what no app's capture has (ADR 1274), and a window in which
  the person is typing a password, for as long as they do. The first card says
  so. A person who leaves the marking or does not send gives no picture, and the
  client hears that and not why.
- **What is no act stays the desktop's.** The quick settings and the
  notifications touch no window: actionsd's card alone stands before them.
  `for_clients::QUICK` names how strictly each quick setting is asked about, and
  a test holds it against the list of Settings' rows. What notifyd is asked for a
  client is done once notifyd says so, and its refusal is what the client hears.
  Which notifications no client sees is one function
  (`for_clients::notes::may_tell`), over the sender and the words.

## Consequences

- An app that the person takes for the desktop's gets nothing: acts are refused
  for any other app as the card is read.
- Sessiond is asked by desktopd, as from its power menu, once the window server
  answers `yours`: the window server has no way to it for this, and the name of
  a desktop is desktopd's to keep.
- desktopd can minimize, move and arrange windows without a serial, as it has
  since ADR 1202. A client cannot reach that: its calls come as acts.
- A window has a second number, `number`, that is given once and never again
  while the machine runs. The ID that desktopd has is that of a connection.
- A picture that the person sent is with the client and with whoever runs its
  model. No Stop takes it back.
- A window server that cannot see a password field, as in a program that tells
  nothing of its fields, shows what the program itself shows there: dots.
- Two boot tests have a client work as the person allows it, by what the screen
  reader says of each card: `ai-desktop` on the windows and the quick settings,
  behind the lock and with Stop in the middle, and `ai-settings` on the
  settings, the computer's with the trusted prompt.
