<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0840. windowd knows each program by what the kernel says of its connection

- Status: Accepted
- Date: 2026-11-28

## Context

Until now every program that connected to the desktop was the same to
it. Release 1.1 gives programs different rights: a bundle's program
shows windows only with a permission, reads the clipboard behind
another window only with a second one, and a program that runs as root
has its windows kept apart from the rest (ADRs 0841, 0843 and 0844).
Each of those rules needs the desktop to know which program it is
speaking to.

A Wayland client says a good deal about itself: an application id, a
title, a process number in some protocols. All of it is the program's
own word. A rule that rests on it is a rule the program can talk its
way around.

## Decision

- **windowd asks the kernel who is at the other end of a connection**
  when it takes the connection in: the account the program runs as and
  its process (`radix_abi::file::socket_state`). It keeps both, with
  the socket the program came through, for as long as the program is
  connected (`clients::Who`).
- **A program is one of three kinds**, decided once, from those facts
  alone:
  - *the person's own*: the account the desktop runs as, through the
    desktop's own socket. It runs with all the person can reach, as a
    command typed in a shell does.
  - *an app*: the same account, through the socket a bundle's runner
    brought (ADR 0841). It carries the bundle's ID and its grants.
  - *elevated*: root's, in a desktop that is not root's, through
    whichever socket. In root's own desktop every program is root's,
    and none is elevated.
- **A connection of any other account is closed at once.** The folder
  the sockets are in is the person's alone and keeps such a program
  out already. The check costs one call and does not depend on the
  folder's mode staying right.
- **What a program may do that another may not follows from its kind
  and from nothing it says.** An app's application, for the choice of
  title bar (ADR 0720) and for its named windows' places (ADR 0729),
  is its bundle's ID, whatever application id it sets.
- **The set of globals a program is offered depends on its kind in two
  places**: the global for watching the clipboard (ADR 0844), and the one
  by which a program has the desktop's keys at its own window, which none in
  a sandbox is offered (ADR 1213). A test holds every other global to be
  offered to all three kinds.

## Alternatives

- **Believe the application id.** It is how most desktops group
  windows. It is also a string the program writes.
- **A credential the program presents**, as a token its starter gave
  it. A token can be handed on or copied out of a process's memory by
  anything that runs as the same account; the socket a connection came
  through cannot.
- **Decide the kind at each request.** The facts do not change while a
  connection lasts, and a kind that could change would have to be
  checked for at every place that had acted on the old one.

## Consequences

- The rules of ADRs 0841, 0843 and 0844 are each one comparison of
  kinds.
- A program that changes its account after it connected keeps the kind
  it connected with. A program cannot make itself root, and one that
  gives root up keeps an elevated window's frame, which errs on the
  side of saying so.
- On the host, where the tests of the window server run, there is no
  such call: a test says the kind of each program it starts, and the
  boot test `desktop-apps` holds the kernel's side.
