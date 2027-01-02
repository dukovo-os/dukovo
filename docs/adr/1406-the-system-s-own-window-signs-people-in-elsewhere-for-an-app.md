<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1406. The system's own window signs people in elsewhere for an app

- Status: Accepted
- Date: 2026-12-28

## Context

An app for a calendar or for photographs signs the person in with the company
that has them. The company shows a page for that, and sends the person back to
an address of the app's (RFC 8252). An app that shows this page itself can read
the password as it is typed, whatever it says. Handing the address to the
browser keeps the password from the app, but leaves the person in another
window, and the app without an answer when they turn away.

## Decision

- **An app asks with `cx.authenticate`, and a program of the system shows the
  page**: *sign-in-window*(1), started by the desktop at docd's word and never by
  the app. The app is told the address at which the page went back to it, and
  nothing else.
- **docd keeps each sign-in and its number.** It names the app from who asked, not
  from what the app says of itself, and takes an answer only from the window it
  had started. An app has one at a time, and its end closes the window.
- **The address back is the app's own scheme.** docd looks up whether the app is
  the one that opens it, and looks once more at the address that the window
  gives. The page is stopped there and nothing is loaded. The app holds the
  address as a secret.
- **The window says whose page it is** by the host that the certificate was checked
  for, always whole, and which app asks. Only `https` is shown, and there is no
  way past a certificate that does not hold.
- **The window is private.** It is left out of pictures and recordings, and no AI
  client reaches it.
- **The page runs in an engine of the window's own** (ADR 1405), with one store for
  the sign-ins of all apps in the person's home folder. A site that knows the
  person from one app knows them for the next. An app may ask for a window that
  knows nobody and keeps nothing.

## Consequences

- An app never has the password, the page or the cookies. It has what the company
  gives to it at its address, as it would by the browser.
- A person can be sent from one company's page to another's in this window, as
  many do. The name in the window follows, and it is for the person to read.
- An app outside a sandbox has the person's files, and so could read the store.
- Passkeys and security keys are not there yet, and the page is told so
  (docs/deferred.md).
- A window that a page opens takes that page's place.
