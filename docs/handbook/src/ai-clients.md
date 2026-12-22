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
