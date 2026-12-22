<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1093. An installed update is a notice and a Restart command, never a forced restart

- Status: Accepted; built in part: the update notice (Phase 23a, 5a); what an app shows of the rest of the world, such as previews of links, is recorded here as it is built
- Date: 2026-12-22

## Context

A new version of an app is installed while the old one runs. The old one
goes on working, from files the store keeps for it, but without the
new one's fixes. A program that restarts itself loses what the person is
in the middle of, and one that says nothing runs old code for weeks.

## Decision

- **The session tells the app** that a newer version of it is installed
  (`updated` of *dukovo_session_v1*).
- **Every window shows a bar over the others** that says so, with Restart
  and a close button. Closing it keeps it away until a still newer version
  is installed.
- **`Standard::Restart` is offered while an update waits** and at no other
  time, in the menus and the palette, with no shortcut.
- **A restart saves like a sign-out**
  ([1041](1041-dukui-keeps-an-app-s-state-in-files-of-its-own-and-opens-its-windows-again-from-them.md)):
  each window gets its Close command and may ask about unsaved work, the
  windows are saved, and the new version opens them again. The restart
  waits while a window asks, and is over if the person cancels.
- **The new version is started from outside the sandbox.** A bundle's
  sandbox holds the version it was made for, so the app ends with a status
  of its own (`START_AGAIN`, in the `manifest` crate), and the `bundle`
  that runs it looks the bundle up again and starts what is installed now,
  with the options it was given and without the files. For a person's app
  that is the runner authd started
  ([1098](1098-authd-starts-every-app-and-every-terminal-of-a-session.md)).
  It does so only for an app that has the desktop.
- **The app hears of it too** (`SystemEvent::Updated`), for one that has a
  better moment to say so. Nothing restarts it. The event comes with the
  subscriptions to system events.

## Consequences

- An app needs no code for updates.
- A security fix takes effect when the person restarts the app or signs
  out, which an administrator who needs it sooner can bring about.

## Alternatives

- **Restarting while the app is not in front.** The person may have left
  work in it that no app can judge.
- **Replacing the code of a running process.** Nothing in the platform
  could check that the old state fits the new code.
