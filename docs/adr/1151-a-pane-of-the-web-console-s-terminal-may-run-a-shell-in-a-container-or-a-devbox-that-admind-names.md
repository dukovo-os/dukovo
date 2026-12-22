<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1151. A pane of the web console's terminal may run a shell in a container or a devbox that admind names

- Status: Accepted
- Date: 2026-12-22

## Context

The Containers page offers **Open a shell** in a container and in a devbox.
The console has terminals (ADR 0517): admind holds each pane's terminal and
authd starts on it a person's login shell, or root's. admind sends authd no
command there, and it must not: admind is the program that faces the
network, and a request that named a command would let a fault in it run
anything as the person or as root.

## Decision

- **admind names a container or a devbox, and authd writes the command.** The
  `console terminal` request carries what the pane runs: a login shell, a
  container by its name, or a devbox by its name. The owner is the request's
  own or administrator's kind. authd checks the name as `containers` checks
  one and writes `containers shell NAME` or `devbox enter NAME` itself. No
  request carries a command, no address carries words, and nothing is typed
  into a shell.
- **`POST /api/1/terminals` and `/terminals/{id}/panes`** take `container`
  (`owner`, `mine` or `machine`, and `name`) or `devbox`, one of them alone.
  A pane in the answers says which it has.
- **The owner decides who it runs as.** A container of the person's own and a
  devbox run as the person, as an SSH session runs a command on a terminal. A
  container of the machine's runs as root, for an administrator whose session
  is unlocked. A devbox is a person's own and is never opened as root.
- **Every rule of a pane holds** (ADRs 0517 and 0946): who may have a
  terminal (`[terminal] allowed`), an account with a shell (ADM-132), the
  limits (ADM-130), a sign-in record for a person's own pane, the person's
  resource domain, and, for root's, the audit lines and the end at the lock,
  when the unlock runs out or when the session ends. A token never opens one.
- **The shell ends with its terminal.** The program on the pane's terminal is
  Podman's client; the shell is the container's, on a terminal that
  hull-monitor holds, and an exec session of conmon's outlives its clients. So
  `containers shell` and `devbox enter` give Podman a variable for the
  process, `HULL_EXEC_HANGS_UP=1`, which hull takes out of the shell's
  environment. When the last client of a session with it has gone, the monitor
  closes the terminal, which hangs up the program in its foreground (ADR 1158),
  and the container's keeper sends SIGHUP to every process of the shell's
  session; a shell that is there 5 seconds later is killed. The keeper does the
  same once the shell has ended, by its terminal or by itself, for what it
  left in the background, which the kernel's hang-up does not reach. Podman
  is left as it is, and so is every other exec session. The two commands also
  give Podman no keys that detach, so that Ctrl+P is the shell's own.

## Consequences

- A fault in admind can at most open a shell in a container that the asker
  could open: it cannot run a command of its choosing.
- `containers shell` runs `/bin/sh` in a running container (CTR-113
  otherwise), so an image with no `/bin/sh` has no shell in the console.
- When the shell ends, the pane ends, and the page offers to open another.
- When the pane ends, by its page or at the lock, so does the shell, root's in
  a container of the machine's too. A program started in a session of its own,
  as with `setsid`, goes on, as it does after any terminal.
- A pane in a container counts as a pane like any other, also in the limits
  and on the **Sessions** page.

## Alternatives considered

- **A command in the request,** checked against a list. The check would have
  to hold for every word a command takes, in a program that runs as root, for
  a request from the program that faces the network.
- **Typing the command into the person's login shell.** The page would send
  keys, which the shell may be busy with, or not be at a prompt for, and a
  name with a shell's characters would be run.
- **Leaving the shell as conmon does.** Each pane that is closed would leave a
  shell in the container for as long as it runs, and after a lock root's shell
  would still be there with whatever it was doing.
- **A change to Podman, to end its exec sessions with their clients.** Its
  callers count on a session that goes on, as `podman exec` on Linux does, and
  Podman runs as it is released (ADR 0636).
- **A page of its own with `podman exec` over a socket.** It would be a second
  terminal beside the console's, without its limits, records and end at the
  lock.
