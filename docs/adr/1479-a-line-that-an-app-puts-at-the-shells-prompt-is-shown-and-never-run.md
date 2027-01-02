<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1479. A line that an app puts at the shell's prompt is shown and never run

- Status: Accepted
- Date: 2027-01-01

## Context

An app often knows the command that the person needs next, and some things are
better done in a shell than behind a button: the person sees what happens, can
change the command, and learns it. Copying it from the app works everywhere
and is three steps too many where the app shows a terminal itself.

A terminal has no such thing as "a line at the prompt". It has keys. The same
characters are a harmless line while the shell waits, and act at once in an
editor, over `ssh` or at the question "delete all? y/n". Only the program that
reads them knows which it is. An end of a line among them is Enter.

And a line that the person did not type is someone else's words where only
their own stand otherwise. They have to see that it is, whose it is, and all of
it, before it does anything.

## Decision

- **The shell puts the line there, and nobody else can.** Terminal starts
  nukesh with one end of a pair of sockets (`--lines-from`) and asks over it.
  The line is put into the editor as text, never as keys. nukesh takes it only
  at its own empty prompt. With a command running, in an editor, over `ssh`, at
  a question, in a search or a menu, or with a key waiting, the answer is that
  the terminal is busy, and the app offers to copy the command.
- **Only the system's own shell is asked**, at its exact path, as the shell that
  the person signs in to. It marks the connection to be closed on exec before it
  reads a startup file, so no program that it runs has it and `exec` ends it. It
  is named by an option and not in the environment, which goes on to every
  program.
- **Enter is the person's, and has to be meant.** It counts once no key came
  for half a second. An Enter in that time does nothing; any other key takes
  the line away and acts as at the empty prompt, so whoever types comes first.
  A line that went so is out of reach of undo, which is Ctrl+Z, a key that
  people press at a prompt for other reasons. The shell measures this while it
  waits for a key, so that one that came while it was slow is found. A held key
  may come for the second time later than half a second, so Terminal holds such
  keys back until one is pressed anew. Each prompt has a number, which a line
  names, so one that arrives late is not put at the next prompt.
- **The line is seen for what it is.** It has the color of what was not typed,
  and below it the shell says "Put here by" and the app's name. The name comes
  from the system, never from the app, and is shown without hidden characters and
  between quotes, as a name can be a sentence that says what Enter does.
- **A line that is not seen whole is not put there.** One function, in the
  crate `laid-line` that Terminal, nukesh and the window server share, refuses
  control characters, what hides, spaces at the ends and long runs of them,
  blanks that only look like a space, and what the history would change. The
  shell refuses besides what is no whole command, what an abbreviation of the
  person's would change, and what does not fit in the window with the words
  below it. If the window gets too small for it later, the line is taken away.
- **It never counts as typed by the person**, also after they changed it. A
  command that acts on the person's word when they typed it
  ([ADR 1099](1099-app-data-leaves-the-home-and-bundled-hands-it-to-each-app.md))
  asks here as it does for a program.
- **The app hears little**: whether the line is there, and each time a command
  ended, so that it can look again at what it shows. It does not hear which
  command or how it ended.

There is no permission for it. Nothing runs, and who may ask at all is decided
where an app is given a terminal to show.

## Consequences

- nukesh waits for two things at its prompt, the keyboard and the connection.
  reedline has no place for the second, so our patch of it grows by one trait.
  A shell without the option reads its keys as before.
- bash, and nukesh over `ssh` or started by hand, take no lines. Copying stays
  the way that works everywhere, and an app has to offer it.
- A program in the background can write over the line and the words below it, as
  over everything in a terminal. Ctrl+L draws both again, Enter runs only what
  the shell has, and Explain reads that.
- A line that looks harmless can do harm, as one from a web page can. It is
  shown whole, and Explain says what is known of it. The handbook says so.
- Whatever else puts lines at a prompt on the person's behalf uses the same
  crate and the same connection.

## Alternatives

- **Writing the characters to the terminal**, as a paste. It needs nothing of
  the shell, and acts at once wherever something other than a prompt reads.
- **Writing them only after the shell's mark of a prompt** (`ESC ] 133`). Any
  program can write the mark, and between the mark and the characters the person
  can start an editor.
- **Running the command after a question on a card.** The card would show what
  the prompt shows, without the person's means to change it, and a yes is given
  faster than a line is read.
- **A variable in the environment** that names a socket. Every program in the
  terminal would have it and could put lines there itself.
- **No half second, and a mark on the line alone.** People press Enter at an
  empty prompt to see that the shell still answers, and a line that appears in
  that moment would run unread.
