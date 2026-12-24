<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0882. The desktop speaks and shows braille through consoled, and never as the system's own word

- Status: Accepted; a session signed in at the screen speaks through sessiond since [1188](1188-a-session-s-screen-reader-is-heard-through-sessiond-while-the-session-is-in-front.md)
- Date: 2026-11-29

## Context

consoled is the one program that speaks to the person. It tells
readerd what to say (ADR 0324) and serves the braille display's
driver the screen it shows (ADR 0326). Before its own words, such as
the password prompt and the Ctrl+Alt+Delete menu, readerd plays two
rising tones that nothing else can have played: a person who hears
them knows the system itself speaks.

A desktop borrows the screens from consoled and keeps the connection
it asked on (ADR 0713). consoled already writes it a line there when
a prompt waits (ADR 0846). While the desktop has the screens, the
consoles are not read, and the reader and the display fall silent.

The desktop's screen reader (ADR 0881) needs a voice and a display.
If it opened readerd's socket itself, a second program could speak
over consoled's prompt, and whichever spoke could say anything.

## Decision

- **A borrower speaks on the connection it kept.** The loan's lines
  gain the reader's, each parsed strictly on both ends:

  | From | Line | Meaning |
  |---|---|---|
  | consoled | `reader none`, `speech`, `braille` or `both` | who reads the screens to the person |
  | consoled | `key NAME [shift] [ctrl] [alt]` | a key the braille display typed |
  | consoled | `console N` | the braille display asks for this console |
  | borrower | `say TEXT`, `now TEXT` | say this, after what waits or at once |
  | borrower | `stop`, `faster`, `slower` | as `reader(1)`'s words |
  | borrower | `braille COLUMNS ROWS X Y`, then `row TEXT` for each row | a text screen for the display, with its cursor |

- **consoled says who reads, first.** A borrower that was never told
  of a reader sends none of these lines, so a desktop nobody reads to
  writes nothing. windowd starts its reader on `speech`, `braille` or
  `both` and ends it on `none`.
- **consoled passes the lines on while the borrower is in front.**
  What a borrower has said goes to readerd as any program's words do;
  its text screen is what the display's driver is served in place of
  the console's. With a console or consoled's own prompt in front,
  they are the console's again: a borrower behind them is not heard.
- **Never the system's own word.** No line asks for the trusted
  sound. Whatever a desktop has said is said in the plain voice, and
  consoled's prompt is still the only thing a person hears after the
  two tones.
- **Bounded on every side.** A text is at most 4000 bytes on one
  line, a screen at most 400 columns by 100 rows. A line that is none
  of a borrower's, or longer than the longest, ends what consoled
  hears of that borrower, as nothing says where its next line would
  start. windowd keeps at most 64 things to say and 64 changes of
  rate that consoled has not taken; `now` and `stop` drop what waits
  to be said, and a new screen replaces one that waits.
- **The display's keys are typed where the keyboard types.** consoled
  sends each key the display's driver types to the borrower in front,
  which gives it to the window with the keyboard as if the keyboard
  had typed it. A character is typed by the key of the person's
  layout that types it.

## Alternatives

- **The reader opens readerd's socket.** One hop less. Then two
  programs speak at once with nobody between them, and the rule that
  only consoled speaks to the person, which the trusted sound rests
  on, is gone.
- **A second connection from windowd to consoled for the reader.**
  The loan's connection already says which borrower speaks and
  whether it is in front, and ends with the loan.

## Consequences

- readerd and the braille driver did not change: they are told and
  served by consoled as before.
- The desktop's words reach the person a hop later than a console's.
  The hop is one line on a socket between two programs that are
  awake for the keys already.
- A character no key of the layout types cannot be typed from a
  braille display in the desktop yet; it is dropped, and logged in
  `docs/deferred.md` with the text input it waits for.
- ADR 0713's and ADR 0846's connection carries more kinds of line
  than a prompt's; consoled(8) lists them all in one place.
