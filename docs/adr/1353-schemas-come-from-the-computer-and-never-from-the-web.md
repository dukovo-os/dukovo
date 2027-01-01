<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1353. Schemas come from the computer and never from the web

- Status: Accepted
- Date: 2026-12-27

## Context

A JSON file can name its schema by an address, and other editors fetch it. Then
opening a file tells a server that this person opened it now, and the server
decides what the editor says about it.

## Decision

- **Nothing is fetched.** The editor has no network at all. A file that names a schema on
  the web gets a line in the foot that says so, with ways to copy the address and
  to choose a file.
- **The first that is found counts:** what the person chose for the file, Dukovo's
  own table (ADR 1352), then a path in the file that leads to a schema beside
  it.
- **A schema is a stranger's text too.** It has at most 2 MB, refers only to itself, is
  followed 64 levels deep and has a second for each check. What takes longer is
  ended, and the foot says so.
- **The checker is our own.** The two that Rust has grew without bound on schemas that
  were made to do so.

## Consequences

- A person who wants a schema of the web fetches it once, with a browser, and knows
  that they did.
- Parts of JSON Schema that our checker does not know are passed over. It never
  calls something a mistake because of a rule it does not understand.
