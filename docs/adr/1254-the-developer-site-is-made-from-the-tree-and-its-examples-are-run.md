<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1254. The developer site is made from the tree, and its examples are run

- Status: Accepted
- Date: 2026-12-24

## Context

Who writes an app reads its toolkit's pages more than anything else of the
system. Such pages go wrong in known ways: an example that no longer
compiles, a picture of last year's look, a name with no example at all, a
list of features that leaves out what is missing. They go wrong because
somebody has to remember them when the code changes.

All that the pages have to say is in the tree already: the doc comments, the
handbook's chapters on DukUI, the manual pages, the permissions that a
manifest may name, and the samples. DukUI draws an app without a screen, and
the same picture each time.

An app is written with one SDK, which may not be the newest, and by people
who read on a train. More and more of its code is written by programs that
read the pages as text.

## Decision

- **`ob docs developer` makes the whole site from the tree**, and the same
  tree gives the same bytes. The handbook's chapters are its guides, so none
  is written twice. The reference is made from rustdoc's own description of
  the crates (its JSON), and sorted by what a person looks for, by the list
  in `docs/developer/reference.toml`: a name that no group takes is an error.
- **Code on a page is part of a file that is built and tested.** The package
  `dukui-examples` has a piece for every public name of the SDK, in an app
  that somebody could have, and the pages take the piece by its name, or a
  function, a type or a message. A `bundle.toml` on a page is one that the
  SDK's reader of it is tested with, and a line that names `dukovo` is
  looked up in the program. Code that is typed into a page fails the check.
- **A picture on a page is one that the code beside it drew**, dark and
  light, as its preview. A design page has a right and a wrong one, and both
  are apps.
- **What an app can use of the system is one table**, made beside the
  manifest's list of permissions. A permission without a row fails, and so
  does a row that says a thing is there when its permission is not granted
  yet. What is not there yet says what an app does until then, and no date.
- **Each SDK keeps its pages**, below its number. An address without one is
  the newest SDK's. The same pages are in the SDK's package `dev`, so that
  `dukovo docs` shows those of the SDK the app is built with, and without a
  network.
- **A page is there as Markdown too**, at its address with `.md`, and
  `llms.txt` lists them. `dukovo mcp` gives an AI client the same from the
  disk.
- **Search runs in the page**, over an index that the maker writes. The
  search box and `dukovo docs` follow the same rules in two languages, and
  the check asks both the same questions and compares the answers.
- **The site asks nothing of anybody.** No script, font or picture comes from
  elsewhere, nothing is counted and no cookie is set. It reads without a
  script; search, the copy button and the switch between dark and light need
  one. The front page takes at most 200 kB with all it loads.
- **`--check` is what CI runs**: the tests of all that code, every link, a
  group and an example for each name, a row for each permission, that each
  page is found by its title, and the two sizes.

## Alternatives

- **rustdoc's own pages.** They are complete, and they are sorted by module:
  a person has to know the name to find it, and sees no picture. The guides,
  the samples and the manual pages would be elsewhere. docs.rs has them for
  whoever wants them.
- **A site generator such as mdBook or Docusaurus.** The handbook is an
  mdBook, and its chapters stay in it. Neither takes pictures, checks names
  against a crate or has a version for each SDK, so most of the maker would
  be written all the same, as plugins of somebody else's program.
- **Examples in the doc comments alone.** Doc tests compile them, and most
  are written to be compiled: they have no window, no words and no picture,
  and hide their first lines. Those that say something stay, and the site
  shows them where a name has no better one.
- **A search service.** It would know what everybody looks for. The index is
  some hundred kilobytes, and is asked for only when somebody searches.

## Consequences

- A new public name of the SDK needs a line in the reference's list and an
  example, in the same pull request, or CI says no.
- The check builds every sample and takes some 800 pictures, which costs CI
  some minutes in the job of the unit tests.
- A change to rustdoc's JSON, whose form belongs to its nightly, is dealt
  with when the toolchain is raised.
- The pages are put out by the website's job. Nothing in the tree puts them
  online.
