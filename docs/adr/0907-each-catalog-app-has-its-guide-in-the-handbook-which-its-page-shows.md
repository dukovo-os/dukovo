<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0907. Each catalog app has its guide in the handbook, which its page shows

- Status: Accepted
- Date: 2026-11-30

## Context

dukovo.org has a page for each app of the catalog, written from the
signed catalog and the app's recipe: what it is, how to install it and
what it asks for. What comes after the install is not there: that
Hollama needs a password before it serves, where Caddy's settings are,
how to reach Ollama from another machine. The handbook says it for most
of the service bundles, in a section each, but nothing ties an app to
its section, so a new port can arrive without one and its page cannot
find it. Caddy and the command-line tools had none.

A field in each recipe could name the section, but a port's folder is
what decides when it is built again: a line added to sixteen recipes
would rebuild sixteen bundles and run their boot tests for a change to
the docs alone.

## Decision

- **The handbook marks each app's guide**: a line `<!-- guide: ID -->`,
  with the bundle's ID, above the heading of the section, or of the
  chapter, that says how to set it up and start using it. The line is a
  comment, which neither the handbook nor the support center shows, and
  the section keeps its mark when its heading changes or it moves.
- **Every bundle has one.** `ob docs --check` fails when a bundle of
  `ports/` has no guide or more than one, when a mark names no bundle,
  and when a mark is not above a heading.
- **The guide says how to set the app up and start using it**: the
  install, what to do before it serves, a first use, and then its
  settings, HTTPS and limits in subsections. Services have a section of
  the services chapter, or a chapter of their own; the command-line tools
  have a chapter together, *Command-line tools from the catalog*.
- **dukovo.org shows the section's opening on the app's page**, up to its
  first subsection, under *Get started*, with a link to each subsection
  in the support center's copy of `main`'s docs. The site's sync reads
  the guides from the same checkout as the recipes, so the page follows
  the handbook by itself.

## Consequences

- A port of an app is not done until its guide is written, and the guide
  is written once, in the handbook, which ships with the system and is in
  the support center.
- The opening of a section is written to stand alone: it is what a
  visitor to the app's page reads first.
- The guide is in the handbook only; the bundle's manifest and its sheet
  do not carry it.
