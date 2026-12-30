<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# What AI clients may do

An AI client is a program that acts for you in your apps: an assistant in
a terminal, an app with an assistant in it, or a script. It can do in an
app what the app offers to clients, and nothing it was not let do. The
references are actionsd(8), actions(1) and ADRs 1045 to 1047.

## Connecting one

A client that speaks the Model Context Protocol and starts its servers as
programs is set up with this command:

```
actions mcp
```

A script calls one thing at a time with `actions call`. Both work in the
desktop at the screen. A program that signed in from outside, over SSH for
example, is refused until you run `actions remote on` at your desk and say
yes on the card.

## What you are asked

Nothing is on until you turn it on. The first time a client asks for
something, a card asks whether it may use your apps at all, and then a
card for each app. The client learns only of the apps you let it use.

After that, what only shows something goes without a card. A change is
asked about, and so is reading what is yours, such as the text of a note.
You may choose not to be asked again for that one thing from that one
client. Deleting for good, sending, and using the camera, the microphone
or your location are asked about every time.

Once a client has read from an app, it could carry what it read out
through another. So a change that takes something from the client into an
app that can send data out is asked about again, even where you said not
to ask, and the card says where the client read.

The card shows who asks. A program you run in a terminal is shown as that
terminal's, and you are asked again for the next one. An app that is a
client itself keeps what you allowed until you take it back or it goes 90
days without using it.

## Your files

A client that you let use Atlas can find files, tell you about them, open and
show them, and tidy up: make folders, rename, copy, move, pack, and put files in
the Trash and back. Each look and each change is asked about, on a card that
names the files and the folders they are in.

It works in your home folder, in the folder For everyone and on your drives.
Some things stay with you:

- Hidden files and folders, where programs keep keys, passwords and settings.
  A folder that you hide is kept from clients too.
- Files on other computers and on phones.
- What is written in a file, but for the lines that a search finds: a client
  that looks for words gets each line that has them. The rest only the app that
  opens the file can give, if it offers it, and the card then names that app.
  The [Text editor](text-editor.md#ai-clients) does so for the texts you have
  open.
- Emptying the Trash, deleting for good, sharing, and who may use a file.

When a client opens a file, the card says with which app. A client that is an app
itself is not handed a file in this way: Atlas opens one with that app only if you
gave the app that file before, and puts nothing among the files that it has.

No file is replaced: where a name is taken, the new one gets a number behind it.
What a client did can be undone in Atlas with Ctrl+Z, as your own work can. The
line in the menu says whose work it was.

## Seeing and taking back

While a client acts, its name shows on the window it acts in and in a
corner of the screen ([The desktop](desktop.md)). At the prompt of a
terminal:

```
$ actions                      what each client may do, and what you refused
$ actions remove "NAME"        take it all back from a client
$ actions remove "NAME" Notes  take one app back
$ actions log                  what clients did in the last 30 days
```

Name a client as the list shows it. Listing and the log work only when you
type them yourself: a client cannot read what others did, or clear its own
refusals.

## Saying no

*Don't allow* refuses once. *Don't allow, and stop asking* keeps the no,
which `actions` lists and takes back. After three noes in a row the client
is not asked about for a while.

## Accounts with managers

The managers of a managed account say whether its person may let AI
clients act: freely, only after asking a manager, or never. They set it on
the account's page of the web console, or with
`user rules NAME ai-actions allowed|ask|never`.
