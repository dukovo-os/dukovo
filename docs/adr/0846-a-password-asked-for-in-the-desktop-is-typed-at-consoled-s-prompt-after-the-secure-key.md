<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0846. A password asked for in the desktop is typed at consoled's prompt, after the secure key

- Status: Accepted
- Date: 2026-11-28

## Context

consoled asks for the passwords elevate needs and for the answers to
bundled's questions, on a console's bottom line (ADRs 0224, 0251), and
the kernel gives Ctrl+Alt+Delete to consoled alone (ADR 0708). With a
desktop in front, that line is covered. Until now a person typed
`elevate -v` at the console before starting the desktop, and a prompt
asked for later waited where nobody saw it.

The desktop must not become a second place where passwords are typed.
windowd runs as the person (ADR 0713): a prompt it drew would be one
that any program of the person's could draw as well, pixel for pixel,
and a person cannot tell the two apart. What a program cannot do is
receive the secure key or keep consoled from coming to the front after
it.

A program in the desktop that asks for a password may also run on a
terminal of its own, as every command in a terminal window does. authd
names the terminal a prompt is for, and consoled knew only the
consoles' own.

## Decision

- **consoled stays the one prompt.** Nothing in the desktop reads a
  password or an answer. windowd never sees either.
- **consoled tells the program that has the screens what waits.** On
  the loan's connection (ADR 0713) it writes `prompt password`,
  `prompt question` or `prompt none` when what the prompt of that
  program's console asks for first changes. It writes the line before
  the screens go back to the program, so that the program's first
  frame shows no notice of a prompt that was answered. Both ends read
  the connection's lines strictly: what is no line of the loan's ends
  the hearing.
- **windowd shows a notice of its own while one waits**: a banner
  nearest the corner the notifications stack from (ADR 0845), in
  colours no notification has, which says that a password is asked
  for and to press Ctrl+Alt+Delete to type it at the system's own
  prompt. For a question it says that an answer is asked for. No
  program can send the notice, a press on it does nothing, and it has
  no time.
- **The person presses the secure key.** The kernel puts consoled in
  front; consoled shows the console with the prompt on its bottom
  line, takes the answer, and gives the front back when the prompt is
  answered or closed. No request of any program raises consoled.
- **windowd gives the key to no program.** The kernel keeps the third
  key of the chord from every reader. windowd also holds back a
  Delete pressed with a Ctrl and an Alt down from the window that has
  the keyboard, for a keyboard whose events reached it all the same.
- **A terminal made in the desktop is the desktop's console's.**
  consoled takes a prompt for a terminal that is no console's own as
  one for the console a program that has the screens stands in, if
  the session on that terminal was started from that console: the
  session's leader descends, by `parent:` in `/processes/N/status`,
  from a process of the console's own session, within 32 steps. The
  kernel writes those files. A terminal opened over the network
  descends from sshd, and a process whose parent ended from the first
  process: neither is the console's, and elevate asks there itself as
  before.
- **An administrator may require the key before every password.**
  `/system/settings/console/prompt.toml` has one key, `secure-key`,
  `"optional"` (as with no file) or `"required"`. With `required` a
  password prompt takes no character until Ctrl+Alt+Delete was pressed
  while it showed. Its line says so, with the keys that work, and the
  screen reader says the prompt again when its words change. Until the
  key, every key typed is still the prompt's and reaches no program;
  Esc and Ctrl+C close it. A question waits for no key. A mistake in
  the file is logged and leaves the key optional. The setting holds
  for prompts asked from then on.

## Alternatives

- **A prompt window drawn by windowd**, dimming the rest, as other
  systems do. It is a picture a program of the person's can make too,
  and windowd would hold the password in a process any such program
  can trace. The secure key is what a program cannot fake, and it is
  there already.
- **Raise consoled when a prompt comes, without a key.** Then a
  program decides when the console comes to the front, and can do so
  at the moment the person types into a window. ADR 0708 let no
  request raise consoled for that reason.
- **Tell the borrower how many prompts wait, or their words.** The
  notice needs to know whether to say password or answer and nothing
  else; the words of a prompt name a command, which is not the
  desktop's to show beside a program's windows.
- **Take a terminal for the console's if its session's leader
  descends from the program that holds the loan.** That is the
  desktop's own process, which a program of the person's can stand in
  for. The console's session is consoled's own to know.
- **Require the key always.** It is the stronger default and one more
  step at every `elevate` on a server's console, where no program
  draws. The setting is there for a machine with a desktop.

## Consequences

- `elevate` works in the desktop without a step taken before it. The
  password is typed where no program reads keys, after a key no
  program can send.
- The notice for a question is a second wording in the look approved
  for the password's: the same banner, "An answer is asked for" and
  "to give it".
- A person who has learned to press the key first is safe from a
  window that draws the notice or the prompt: after the key, what
  shows is consoled's. With `required`, the prompt itself teaches it.
- The prompt is the console's own line, in the console's font, over
  the console's text and not over the desktop's picture. The
  graphical prompt comes with the lock screen (release 1.3), behind
  the same key.
- consoled reads `/processes/N/status` of at most 33 processes for a
  prompt on a terminal that is no console's, and only while a program
  has the screens.
