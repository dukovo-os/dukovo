<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1311. A box gives an AI client in a terminal the folders the person picked, and nothing else of theirs

- Status: Accepted; a folder with another name of a key or of a file that decides what starts is refused, and a box ends with a runner that is killed (2026-12-29; see Decision)
- Date: 2026-12-29

## Context

An app runs in a sandbox. An AI client that a person starts in a terminal
does not: it has each of their files, their keys, their sessions' sockets and
every command, and the cards of actionsd(8) stand between it and apps alone.
A client that writes code also needs programs, such as git, Python and node,
that come from bundles, and authd starts a bundle's program outside of
whatever asked for it (ADR 1098).

What the system could do already was tried first, by reading and by a test of
each part:

- A view holds a program that is no bundle. `make_view` and `attach` know
  nothing of bundles, and hull(1) starts programs of images in one.
- A view holds folders that the person picked, with places in them hidden or
  read alone (ADRs 0640 and 1214).
- A runner can start the program of a bundle inside its own view: the bundle's
  folder is sealed, and a Linux bundle's view is made of the one that its
  runner is in. The one part that is not in a view is the question which
  bundle a command is, which bundled(8) answers.
- A process can have a loopback of its own: a network space (ADR 0638).

## Decision

**`actions box --folder FOLDER PROGRAM` runs a program, or a shell, in a
box.** A box is a name, its folders, its program and whether it has the
internet. It is kept in `~/.local/state/actions/boxes/NAME`, with a home
folder of its own, and `actions box NAME` starts it again.

**The box has what is named, and nothing else.** It has the system and the
applications to read, its own home and `/tmp`, the picked folders at their
paths, and the devices that every program needs. It does not have the rest of
the home, `/shared`, the drives, or anything of `/system/live` but the file of
the network and the socket `actions-0`, which is how a client in it uses apps:
by the person's cards. There is no way to an SSH agent, a keyring, the
desktop, authd or a service, since their sockets are not in the view, and no
socket in a picked folder is reached (ADR 1482). The
environment is a clean one, as an app's is, since a token is often kept in
one.

**Every process of the box is in a resource domain of the run's.** The domain is
enclosed (ADR 1481): nothing in it signals or traces a program outside.
`/processes` has the domain's processes alone, and what is left in it ends with
its program. A box does not start where a domain cannot be made.

**The box has a network space.** 127.0.0.1 is its own. With `--internet` it is
on a segment of its own and reaches what is beyond the local networks, with
its gateway as the resolver. The space is made without the right to the
computer (ADR 0638), so a connection to an address of the computer's is
refused, the gateway's too, whatever listens there and on whichever address.
The resolver, port 53 of the gateway, is the one exception. The space is at
the descriptor of the network, and answers the question for a socket as the
network does, so the C library, and with it Python and git, and Linux programs
make theirs in it as anywhere else.

**The box has a session and a terminal of its own.** Its first program leads a
session on a pseudo-terminal, and the runner relays between that and the
person's. A signal from the box reaches the box alone, since ADR 0526 lets one
go to the sender's session and domain, and what a program does to its terminal
is done to the box's: its settings, its foreground group and what is typed
ahead. A descriptor of the runner's that is a pipe or a file is given as it is.

- The size is passed on as it changes, and the person's terminal is raw while
  the box runs, so each key is the box's terminal's to understand: Ctrl+C
  interrupts what is in front in the box, and the end of the input is a key.
- Ctrl+Z stops what is in front in the box. Where that is the box's program,
  nukesh above it in the box stops itself, and the runner sees that, gives the
  person their terminal back and stops as a job does. *fg* has all go on. The
  kernel drops Ctrl+Z's signal for a session's first program, as there is
  nobody to have it go on (POSIX), so a box without that shell would not stop.
- The box ends with the exit status of its program, or 128 and the number of
  the signal that ended it.

**What a box writes to the person's terminal is filtered.** A terminal acts on
what is written to it. Text, colors, the cursor, the screen's modes and the
questions that a full-screen program asks, which are answered with numbers,
pass. So do the title, links, words for the screen reader, how far a program
is, colors by number and the marks of a shell's prompt. What is held back:

- the clipboard, to set it and to ask for it (OSC 52 and others');
- what a terminal answers with text of the asker's or the person's choice, as
  if it was typed: the title, a setting, a checksum of the screen, ENQ;
- the strings for the terminal itself (DCS, APC, PM and SOS), which name files
  or wrap another sequence;
- to move, size or lower the window, to print, and to leave UTF-8;
- any command to the terminal (OSC) that is not named above, and a sequence of
  over 4 KiB.

A new command is held back until it is known, which is the safe side of the
two: a program draws a picture less, and does not put words at the prompt.

**In a box, bundle(1) runs a bundle's program in place.** It asks nothing and
makes no sandbox, as the program has nothing that the box does not have. The
runner serves a socket at bundled's place, which passes on the question which
bundle to run, and no other.

**What decides what starts is not written from a box,** also where a picked
folder holds it or a link leads there: the places of ADR 1214, what the shells
read as they start, the folders whose settings a shell trusts, and git's own
settings are read alone. Keys (`.ssh`, `.gnupg`, age's, keyrings, `.netrc`, the
key that signs the person's bundles) and the boxes' records are hidden. A folder
that is such a place or that a link of one leads to, the home, a folder that
holds the home, one of the system's and a link are refused with the reason. At
each start the folders are checked again, and the runner opens each a step at a
time and through no link.

**A folder with another name of such a file is refused.** A hard link to
`~/.ssh/id_ed25519` in a picked folder is the key, whatever the view does with
the name in `~/.ssh`. So where a guarded file has more than one name, the picked
folders are looked through for it, up to 400,000 names, and past that the box
does not start either. The person hears both names, and chooses which goes.

**A box ends with its runner, however that ends.** A process beside the runner
holds the run's domain and one end of a pipe, whose other end is the runner's
alone. When the pipe closes it ends the domain. So `kill -9` on `actions box`
leaves nothing running that the person does not see.

**`.git/hooks` in a picked folder is written.** A repository's own `config`
names programs too (`core.fsmonitor`, `core.hooksPath`, aliases), and so do a
Makefile, `build.rs` and the scripts of `package.json`. git in the box has to
write in `.git`. Holding the hooks alone would look like safety and be none.
What a box writes in a picked folder is run by the person if they build, start
or use git there later, and the manual and the handbook say so.

**actionsd keeps what is allowed for the box,** by its name, folders, program
and internet together. The process of `actions box`, which the person typed,
tells actionsd of the box and becomes its runner, and the kernel's report
shows that process above every client in the box (ADR 1097). Such a client is
called "PROGRAM in the box NAME". A box that a program started has no name
there, or that program could take the grants of one that has. A change to any
of the four is another client, which is asked about from the start.

## Alternatives

- **A question for each file.** A client that writes code opens thousands, and
  the person learns to press yes.
- **The sandbox of an app, with a bundle made for the client.** The person's
  own tools would have to be in it, and each project's folder in its manifest.
- **authd starts the bundles in the box's view.** authd would take a view from
  a program of the person's, with root's rights beside it.
- **bundled's own socket in the box.** bundled takes who connects for the
  person, who installs, removes and allows.
- **The person's terminal in the box, with some of its calls refused.** The
  session would still be theirs, and a signal goes by the session.
- **A filter that knows what is bad.** Terminals differ, and each has commands
  that the others do not.

## Consequences

- A box can still draw anything while it runs: a prompt that looks like the
  shell's or like *elevate*'s, a false title, and a link whose text says
  another place than it leads to. The terminal shows where a link goes, and a
  question that counts is asked by a card or by the trusted prompt.
- Colors and modes that a box leaves behind stay in the person's terminal, as
  with any program. `reset` puts them back.
- What goes to a pipe or a file is not filtered. A file that is shown later
  with `cat` is shown as anybody else's is.
- A box with the internet does not reach a server that the person runs on the
  same computer. That server is started in the box.
- A program of the C library's that listens without naming an address first is
  refused in a space, as `listen` asks the network for one there. Servers name
  theirs.
- Another program of the person's, outside, may still change a box's record,
  its home and its folders. The box holds what is in it, and no other program.
- A Linux program in a box is not given a picked folder in which a guarded
  place lies, and says so: such a folder is of the view's making, and one view
  does not go into another.
- Add-ons that are installed in a box (`npm install -g`, `pip install`) stay in
  its home.
- The `box-programs` boot test tries each way out, by files, processes and the
  network, has the terminal's keys do their work, and runs git, Python and
  node. The catalog has no bundle with cargo. What is held back of a box's
  writing is tested beside the filter (`bundles/boxed/written.rs`).
