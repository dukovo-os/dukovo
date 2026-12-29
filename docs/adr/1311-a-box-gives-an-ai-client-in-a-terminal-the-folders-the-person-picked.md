<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1311. A box gives an AI client in a terminal the folders the person picked, and nothing else of theirs

- Status: Accepted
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
desktop, authd or a service, since their sockets are not in the view. The
environment is a clean one, as an app's is, since a token is often kept in
one.

**Every process of the box is in a resource domain of the run's.**
`/processes` has the domain's processes alone, and what is left in it ends
with its program. A box does not start where a domain cannot be made.

**The box has a network space.** 127.0.0.1 is its own, so what listens on the
computer's own address is out of reach. With `--internet` it is on a segment
of its own and reaches what is beyond the local networks, with its gateway as
the resolver.

**In a box, bundle(1) runs a bundle's program in place.** It asks nothing and
makes no sandbox, as the program has nothing that the box does not have. The
runner serves a socket at bundled's place, which passes on the question which
bundle to run, and no other.

**What decides what starts is not written from a box,** also where a picked
folder holds it or a link leads there: the places of ADR 1214, what the shells
read as they start, and git's own settings are read alone. Keys (`.ssh`,
`.gnupg`, age's, keyrings, `.netrc`) and the boxes' records are hidden. A
folder that is such a place, the home, a folder that holds the home, one of
the system's and a link are refused with the reason. At each start the
folders are checked again, and the runner opens each a step at a time and
through no link.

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

## Consequences

- A box that has the internet reaches what listens on every address of the
  computer, as anything on the network does: the gateway of its segment passes
  such a connection on. A space that reaches the internet and not its own
  computer needs the kernel to tell the two apart.
- A process of the box may signal the processes of the login terminal it was
  started in, which are of one session (ADR 0526). It does not see them and
  cannot read, write or trace them. A session of the box's own needs a
  pseudo-terminal, which `join` gives a process that has not started (ADR
  1158), and a runner that passes on what goes through it.
- Another program of the person's, outside, may still change a box's record,
  its home and its folders. The box holds what is in it, and no other program.
- A Linux program in a box is not given a picked folder in which a guarded
  place lies, and says so: such a folder is of the view's making, and one view
  does not go into another.
- Add-ons that are installed in a box (`npm install -g`, `pip install`) stay in
  its home.
- The `box-programs` boot test tries each way out and runs git, Python and
  node. The catalog has no bundle with cargo.
