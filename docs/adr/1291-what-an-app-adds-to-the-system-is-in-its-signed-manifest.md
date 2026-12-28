<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1291. What an app adds to the system is in its signed manifest

- Status: Accepted
- Date: 2026-12-28

## Context

An app adds icons, kinds of files, lines in menus, keys, notices and more. Where it can
add them as it runs, the person cannot know before installing what they get, and finds
remains after the app is gone.

## Decision

- **Everything stands in `entries` of the signed manifest**, is bounded, and goes with the
  app. Nothing is added while an app runs.
- **None of it gives a right.** A start at sign-in and a key that works everywhere are off
  until the person says so.
- **Links of an app's own scheme are items of `opens`**, which holds schemes already. A
  second `links` would say the same twice.
- **What the code says is not written twice.** A command whose code asks for a key everywhere
  has its item in `shortcuts` by itself, with the command's label as its name, so that the
  person reads what the key does before the app ever ran.
- **Names and meanings of version 2 stay.** A test keeps every field of `entries`, `data`
  and a translation in a file beside it, so that a change is made knowingly.
- **A system refuses a manifest with a field it does not know**, and says so in words.

## Ways not taken

- **Calls that register at run time.** Nothing to show before the install.
- **Skipping what a system does not know.** An app would be installed without what it
  says it needs to be of use, and nobody told.
