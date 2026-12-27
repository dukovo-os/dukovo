<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1354. An AI client reads the text that the person shares and never a secret one

- Status: Accepted
- Date: 2026-12-27

## Context

Apps are open to AI clients by the rules of ADR 1045: off until wanted, a card for
each step, one undo. An editor holds any file at all: a recipe, the settings of a
service, a private key.

## Decision

- **Hidden files and the system's are not listed** to a client. The person can let clients
  use one such file, from its title, until the window closes.
- **Secret files stay closed, also then:** private keys, key stores, `.env`,
  `.netrc`, `credentials` and others by name, and any text whose first lines say that it
  is a private key. A text becomes one the moment such a key is pasted into it. The
  same files keep no earlier versions.
- **A client asks for a passage by its words** and says what to put there, up to 100 at once.
  All of them are done or none. The card shows the lines before and after.
- **What was read and what is changed must be the same text.** If it changed since, the
  client is told to read again.
- **What was allowed is one step of undo** with the client's name, and is marked beside
  its lines until the next save.
- **Never, whatever the person allows:** saving as an administrator, saving elsewhere,
  opening by a path, closing, and the editor's preferences.
- **What a file says is quoted** to the client as somebody else's words, so that a text
  cannot pass for an instruction of the person's.

## Consequences

- A client can help with a service's file, and the save remains the person's.
- The list of secret names is ours to keep. A key in a file with another name is known by
  its first lines alone.
