<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1350. The Text editor saves by itself only what no program reads

- Status: Accepted
- Date: 2026-12-27

## Context

Documents of DukUI's save by themselves (ADR 1250). For a letter that is right.
A settings file is read by a program, sometimes the moment it changes, and half
of a changed line in it can stop a service. Other editors have one rule for
everything, and people learn it the hard way.

## Decision

- **The editor knows kinds of text.** The kind comes from the name, then the first
  line, then the first bytes. The person can say another, which is remembered
  for the file.
- **Plain text and Markdown** are saved as Settings, Apps, Documents says, which is
  by themselves unless the person changed it.
- **Every other kind waits for Save**, and closing asks. So does a file of the
  system's, one of which some could not be read, and one whose letters or line
  ends would come back as others.
- **Drafts are kept of all of them,** so nothing is lost when the computer stops.
- **The foot of the window says which it is:** "Saves by itself" or "Not saved".
- **The bytes stay.** A save changes the lines that the person changed. The encoding, the
  ends of the lines and the end of the file stay as they were.

## Consequences

- A person who calls a text file TOML has it wait for Save from then on.
- Two windows of one app can behave differently. The foot says so before anything is
  lost, and a draft catches what is overlooked.
