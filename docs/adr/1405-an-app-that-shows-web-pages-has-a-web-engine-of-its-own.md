<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1405. An app that shows web pages has a web engine of its own

- Status: Accepted
- Date: 2026-12-28

## Context

Apps show web pages: a message with pictures, a help page, a map. A web engine
is the largest program on a computer and takes the most hostile input there is.
It is updated every few weeks, often for a hole that is being used, so an app
must not bring its own.

One engine for all apps, as a service, would hold the network rights, the
cookies and the pages of every app, and would have to be right about who is
asking at each request. Who takes over its browser process has them all. As a
library in the app, a page that breaks out has what the app has.

## Decision

- **One engine is installed, the bundle `org.dukovo.web-engine`, and each app that
  shows pages runs it for itself**, in a second sandbox beside its own. The
  kernel stands between the pages of two apps, and between an app and its pages.
- **The app's manifest uses the interface `dukovo.web/1`.** `bundle run` then
  offers a socket at `/system/live/web/engine` of the app's view, and starts the
  engine when the app first connects. An app that shows no page costs nothing.
- **The engine's sandbox holds** its own bundle and the folder `web` of the app's
  bundle, both to read; the folder `web` in the app's data folder, to change; a
  `/tmp`; and the app's network rights as they were given. It has neither the
  person's files nor the desktop, and the app's other data is not there.
  It runs in a resource domain of its own, as the app does (ADR 1481): a page
  signals nothing of the app's, nor of the person's.
- **A process of its own waits at the socket**, `bundle run-web`, started by the
  runner before the app. Building a view takes slots that no other thread may
  open anything in, so it is no thread of the runner's. Its standard input is a
  connection to the runner, and it ends the engine when that closes, however the
  runner ended.
- **An engine that ends by a fault is started again** at the next connection. Three
  faults in a minute are followed by a minute's rest.
- **The app and the engine speak `dukovo-web-v1`**, in Wayland's wire format,
  whose tables, versions and passing of descriptors both sides have. Each side
  checks what the other sends. Pages are drawn into memory files that the app
  shows in its own window. What needs the person or the desktop, such as a
  chooser, a question or the clipboard, the engine asks the app for.
- **The engine is not in the system's image.** It is a bundle, so that a fix reaches
  people without a release of the system. The next engine started is the newest
  one installed.

## Consequences

- A page that takes over the engine's browser process has the cookies and the
  network of one app, and nothing of the person's.
- Each app that shows pages has a browser and a network process. Program pages
  are shared between them, data is not.
- An app cannot tell what is in its pages from another app's, nor share a sign-in
  with one: cookies are per app.
- What pages keep is in the app's own folder, so it goes with the app, and is
  not encrypted beyond what the disk is.
- Pages make no sound yet: a sandbox has no way to audiod.
- Without the engine installed an app has its own words in the page's place
  (`.fallback`).
