<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1270. An app asks for the screen, control and fonts while it runs, and only after the person's press

- Status: Accepted
- Date: 2026-12-27

## Context

Most permissions are given as an app starts, and its sandbox holds it to them
(ADR 0224). A question for the screen or for the mouse and keys means nothing
then: the person can judge it when they press "Share screen", and not before.
Nor does a sandbox hold an app to it, as a service does what is asked for.

Phones and the web ask at that moment, and their experience is known. Apps ask
as they open, ask again after each no, and put words into the question that
read as the system's. People then press yes to be rid of it.

Whoever asks is taken for hostile here: an app, the page in its window, or a
client that drives it.

## Decision

- **Three permissions are given at use**: `screen.capture`, `input.control` and
  `fonts`. An app starts without a word of them, even if it requires them. One
  that its manifest does not name is refused, and nobody is asked.
- **windowd asks.** It alone knows which press an app was sent and which window
  is in front, and draws where no app can. It brings the question up only for a
  press or a key that the person made in one of the app's windows a moment ago,
  and one press brings up one question.
- **bundled keeps the answers**, beside the others, and knows which app a
  process is. windowd names the process that the kernel gives for the app's
  connection, and never what the app says of itself. What holds an app to a
  permission asks bundled at each use.
- **The two speak on a link of their own.** bundled takes it only from the window
  server of a screen session, by what the kernel says of who started the process
  that connects (ADR 1266).
- **The system says what is asked for, and the app only why.** Its reason stands
  under the system's sentence, in quotation marks and cut to a length.
- **How long a yes holds is the permission's.** The screen: until it is taken
  back, or this time. The mouse and keys: never beyond the run. Fonts: until it is
  taken back. "This time" ends with the app and as the session locks.
- **A no is asked about once.** The app hears no from then on, until the person
  changes it. A card that nobody answers is no answer, and the app waits before
  its next one.
- **An app is told where it stands and nothing more**: that the person decided,
  or "not now", without which rule it met.
- **What is taken back ends at once, and the app goes on.** An app that nobody
  opened for 90 days loses each yes of this kind, and keeps each no.

## Alternatives

- **The reason from the manifest**, as for the other permissions. It cannot say
  what the person just did. The words are bounded and quoted either way.
- **bundled asks at the trusted prompt**, as for the other permissions. The
  prompt covers the desktop, and bundled does not know the press.
- **windowd keeps the answers**, as it does for shortcuts (ADR 1087). Fonts and
  later the camera are not windowd's, and each service would have a list.
- **The app says that the person pressed.** Then it always does.
- **A code from the press that the app hands on.** The press's own serial does
  that already, and windowd knows to whom it sent it.
- **Whatever process of an app asks.** authd vouches for the first process of a
  run alone, so a helper process of an app cannot ask.

## Consequences

- `fonts` stays reserved (ADR 0842) until bundled lists the fonts that a person
  installed: until then a yes would give nothing, so nobody is asked.
- In a desktop that a person starts at a console with desktop(1), no app gets
  any of these, as any program of theirs can pass for another there.
- An app asks from its button's action, and not as it opens.
- `bundle grant` of `input.control` gives nothing: it takes back a no, so that
  the app may ask again.
- bundled keeps the hour in which each app was last opened and last used each of
  these, in a file for each person that is root's alone.
- Settings shows all that the person's apps may do, takes any of it back, and
  gives back what they had refused. For that and for keeping what an idle app
  was allowed, the press in Settings' window has to be one that windowd saw, as
  for an app's own question.
