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

## Stop everything

`actions stop` ends every call of every client at once and closes the cards
that wait. Copies and moves that a client started pause, and nothing is
taken of any client, also after a restart, until you type `actions stop off`.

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

## A box for a client in a terminal

An app runs in a sandbox. A client that you start in a terminal does not: it
has all of your files and every command. A box gives it the folders you pick
and nothing else of yours:

```
actions box --folder ~/Code agent
```

With no program you get a shell in the box, and `Code:` before each line says
that you are in it. git, Python, node and the other programs of your bundles
work there. Your keys, your other files, your desktop and `elevate` do not,
and there is no internet unless you say `--internet`. The box is called after
its folder. `actions box Code` starts it again, and `actions box list` and
`actions box remove Code` do what they say.

What you allow the client is kept for the box, so it does not ask the same
each day. If you change the box's folders, its program or its internet, it
asks again.

Two things to know:

- What a program writes in your folders is run by you, if you build or start
  it later. Look at the changes before you do, and before you use git there,
  as a repository can name programs that git runs.
- A question in the box's terminal is the box's, also when it looks like one of
  the system's. Do not type your password there.

With the internet, a box reaches neither your computer's own services nor
your home network. Start a server that the client is to use in the box. The
terminal is one of its own too: Ctrl+C, Ctrl+Z and `fg` work as you know them,
and a program in the box cannot read or change your clipboard through it.

ADR 1311 says how it is made.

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

## Your desktop

A client that you let use _The desktop_ can see which windows and apps there
are, open apps, move and arrange windows, go to another desktop, lock the
screen, change the volume, brightness, power mode, dark theme and do not
disturb, and tell you what notifications came. Window titles, desktop names
and notifications are read only after you say yes, each on a card of its own
kind. Closing a window, signing out, restarting and shutting down are asked
about every time, and you still see what is not saved.

**Changed lately** on Home in Settings says which client turned do not disturb,
the dark theme or the power mode last, and puts it back. The volume and the
brightness you change back yourself.

A client cannot see your screen. It can ask you for a picture, and says why.
Choose *Choose what to show…*, and mark a part, a window or a screen as with
[Print](desktop.md#pictures-of-the-screen). A card then shows you the picture
as the client would get it: *Send* it, *Choose again…*, or *Don't send*. Nothing
goes to the client before you press *Send*, and Esc while you mark gives it
none. A private window, one of the administrator, one in which you are typing a
password, your notifications and the system's own questions are a plain plate in
the picture.

No client is shown a private window's title, or a notification with a code to
sign in or pay with, or one about passwords, permissions or your managers. The
card says how many notifications were left out.

## Your settings

A client that you let use Settings can find a setting, change it, and show it to
you on its page. Ask it for "bigger text and a light theme", and one card lists
both, each with what it is and what it becomes. If you choose *Don't ask again*,
later changes of how things look come without a card. After 30 changes in a
minute a card asks all the same, and says that this is why.

You are asked each time, whatever you chose, before a client:

- turns off or weakens an aid that you use, such as larger text, high contrast
  or the magnifier. You may need it to read the next question
- changes what the keys of your keyboard do, or turns the touchpad off
- has files or earlier versions kept for a shorter time
- has more kept of what you copy and search for

A client asks before it reads which aids you use. It cannot find or change
which apps start when you sign in, the programs you added, when your screen
locks, or what the page For developers has. For those it hears that there is no
such setting.

A client can take back what it changed itself, unless you or somebody else
changed the setting since.

## Seeing and taking back

While a client acts, its name shows on the window it acts in and in a
corner of the screen ([The desktop](desktop.md)).

**Settings**, **AI assistants** lists the clients, with what each may do in
each app, since when and until when, and what it did last. You stop one or all
there, take an app back or everything, and choose for each app what need not be
asked again. **Ask about every change, also those I loosened** has every client
ask each time for as long as it is on. No client can press there: what lets one
do more counts only when you press it yourself, with a mouse, a touchpad or a
keyboard of yours.

At the prompt of a terminal:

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
