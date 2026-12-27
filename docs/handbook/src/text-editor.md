<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Text editor

The **Text editor** is for everything that is written as plain text: notes,
lists, scripts, logs, and the settings files of programs. It comes with Dukovo.
Open the Super menu and choose **Text editor**, or press a text file twice in
Atlas. Its manual page is text-editor(1).

## The window

- At the top are the **menus**, Undo and Redo.
- Under them, a **bar** shows only when there is something to know, such as that
  a file is only for reading.
- In the middle is your text.
- At the bottom, the **foot** says how the file is: whether it is saved, how
  many mistakes it has, where the cursor stands, what kind of file it is, and how it
  is written on the disk. Each of these is a button that changes it.

Files open in tabs. Under **Edit > Preferences** you choose windows instead, the
size of the letters, and what the editor does by itself. A file that is open
already shows where it is, so you never have it twice.

**Ctrl+Shift+P** lists everything that the window can do. Type a part of a name
to find it.

## Saving

Plain text and Markdown save themselves a moment after you pause. In Settings,
Apps, Documents you can have them wait for you instead. Everything else, such as
a settings file, waits for **Ctrl+S**, since a program may read it at once. The
foot says "Saves by itself" or "Not saved".

Nothing is lost when the computer stops: what was open comes back, saved or
not. What you did not touch stays byte for byte as it was, also in
files from other systems and from long ago.

When another program changed the file, the window shows what it holds now. If
you changed it too, the editor asks whose text to keep.

## When a text looks wrong

A file does not say in which **encoding** it was written, and the editor finds
out from the text. If letters look wrong, press the name of the encoding in the
foot, open **Read again as** and choose another one. The file on the disk stays
as it is.

## Mistakes

JSON, TOML and other kinds with rules are checked while you write. A mistake is
underlined; rest on it to read what is wrong. **F8** goes to the next one, and
the foot opens the list of them all. Where there is only one right way, the list
offers to mend it.

**Tidy up** (Alt+Shift+F) puts JSON and TOML in order. It moves spaces and line
breaks, and nothing else.

A program may come with a **schema**, a file that says what its settings may
hold. Choose it under the kind in the foot, and the editor holds your file to
it. A file can name the one beside it too: a line `#:schema shop.json` in TOML,
or `$schema` in JSON and YAML. A schema that a file names on the web is not fetched, since that would tell
somebody that you opened it.

## Large files and logs

A file of more than 200 MB asks which part you want: the end, the beginning, or
all of it if there is memory for it. For a log, the end is mostly the one.

**View > Follow** keeps a log going: what is written to it shows as it comes. It
holds still while you read further up, and says how many lines are new.

## AI clients

An app that you let use the Text editor ([What AI clients may
do](ai-clients.md)) can read the texts that are open, find mistakes in them and
change passages. A card asks you, with the lines before and after. The changed
lines are marked, and **Ctrl+Z** takes a change back whole. Saving is asked
about each time.

Hidden files and files of the system are kept from clients. To get help with one
of them, choose **File > Let AI clients use this file**; it counts until you
close the file. A file that holds keys or passwords stays closed to them, also
then.

## In a terminal

`text-editor notes.md` opens a file, and `text-editor --line 12 notes.md` shows
its twelfth line. A file that is not there yet is made by its first save.

Git and other programs have you write a text and wait for it. `--wait` ends when
you close the file:

```
$ git config --global core.editor "text-editor --wait"
```
