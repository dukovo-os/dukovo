<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1158. A process's maker gives it a session on a terminal before it runs

- Status: Accepted; amends [0634](0634-the-linux-table-answers-system-v-ipc-host-names-credentials-and-namespace-links-as-a-container-has-them.md)
- Date: 2026-12-22

## Context

A terminal sends Ctrl+C, Ctrl+Z and a new window size to the foreground
process group of the session it controls (ADR 0066), and a shell has job
control only on the terminal of its own session. A session's leader takes a
terminal itself, with `setsid` and then an open or TIOCSCTTY.

Hull makes a container's processes from outside, in the keeper (ADR 0635),
and runs the image's own program in them at once. On Linux, runc runs code of
its own in the new process first, which makes the session and takes the
terminal. Hull has no such step: nothing of Hull's runs inside a container.
So every process of a container was in the keeper's session, which has no
terminal. In `podman run -it` and `podman exec -it`, Ctrl+C went nowhere, a
shell said that it had no job control, an editor did not learn of a new
window size, and `/dev/tty` did not open.

## Decision

- **radix-process(2)'s `join` takes a terminal.** The maker of a process that
  has not run joins it to a terminal it holds, as it joins it to a number
  space or a user map (ADR 0634). When the process first runs, the kernel
  puts it in a new session and process group, which it leads, and the terminal
  becomes that session's controlling terminal, by the rule for a leader that
  opens one: a terminal that another session has by then stays that one's.
- **Hull joins a process with a terminal to it,** process 1 and those of
  `exec` alike. A process with no terminal stays in the keeper's session.

## Consequences

- Ctrl+C, Ctrl+Z, job control, a new window size and `/dev/tty` work in a
  container's terminal, in the web console's too (ADR 1151).
- When the terminal goes, the kernel hangs up its foreground process group, as
  for any terminal.
- The process's number in the container is its session's too, and a checkpoint
  keeps both.
- `join` keeps its form, so no program is built again for it.

## Alternatives considered

- **A small program of Hull's that runs first in the process,** as runc's
  does. It would run with the container's rights on files the container
  reaches, the place where escapes from runc were found.
- **The keeper takes the terminal for its own session.** It keeps many `exec`
  processes, each with its own terminal, and a session has one.
