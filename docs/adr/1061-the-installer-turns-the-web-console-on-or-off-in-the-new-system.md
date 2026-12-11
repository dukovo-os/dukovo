<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1061. The installer turns the web console on or off in the new system

- Status: Accepted
- Date: 2026-12-10

## Context

ADR 0317 put the web console's switch on the Software page before Dukovo
Admin existed: the installer kept the choice in the saved answers, and
release 0.16 was to turn the console on at its first start when the
answers said so. Release 0.16 brought admind on in the release's own
settings instead, and nothing read the answers' choice. Every install
ran the web console, Minimal and Cloud and VM included, though their
review said *web console off*: a Minimal install answered on port 9090.

## Decision

- The install writes the choice into the new system's settings, as it
  writes a feature's services (ADR 0317): admind's file from the new
  slot, with `enabled` as the answers say, which Spark keeps over the
  release's at the first boot, as `service disable admind` would.
- It writes the file only when the answers differ from the release's
  own admind. A Server install keeps the release's file, so that a later
  release's changes to admind reach it.
- The Software page's note, the review and the help say what the switch
  does now, without *from release 0.16*.
- The lab's install tests check the installed system: install/with-reader,
  a Minimal install, finds admind inactive, and install/erase-disk, a
  Server one, finds it running.

## Consequences

- A Minimal or Cloud and VM install listens on no web console port.
- An answers file that sets `web_console = false` with the Server profile
  installs a server without the console; `service enable admind` turns it
  on later.
- The install log names the change: *web console: admind turned off*.
