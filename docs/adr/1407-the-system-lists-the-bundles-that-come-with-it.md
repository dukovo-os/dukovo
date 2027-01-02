<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1407. The system lists the bundles that come with it

- Status: Accepted
- Date: 2026-12-28

## Context

A desktop is expected to open a web link right after it is installed, with no
network to fetch a browser from. The browser is an app: it is updated far more
often than the system, a person may want another one, and it is as large as the
system itself. Built into the image it could be neither replaced nor updated
alone, and servers would carry it too.

A bundle's file on the install medium is only a file. Its catalog, which says
whose it is, has not been read yet on a new computer, and may not be reachable.

## Decision

- **The signed system has a list, comes-with.toml(5)**: for each bundle its ID, the
  key that signs it, its catalog, which computers get it, and what it may do from
  the start. The release's signatures cover the list, so no other trust is
  needed for the files.
- **The files are beside the release on the install medium.** The installer copies
  those the edition gets into the new system's state, a piece at a time, and does
  not judge them. A file that is missing or damaged does not fail the install.
- **bundled installs them for everyone at its first start**, through the same
  unpacking, checks and records as any bundle. The key must be the listed one. The
  ID is bound to the listed catalog, from which all updates come.
- **Each is installed once.** bundled keeps the IDs it installed so. A bundle that
  is due and has no file is fetched from its catalog, two minutes after the start
  and then each hour until it is there: a computer updated to a release that
  lists a new one gets it that way.
- **It is removed as any other**, unless the list says that other parts of the
  system need it.
- **The list may give permissions that are asked on first use.** They hold for each
  person until that person says otherwise, and are shown and taken back where all
  others are. Those given with a warning cannot be listed.
- **The list may pin one of a bundle's launchers.** It stands after Atlas on the
  taskbar and in the Super menu of everyone who has not changed their pins. The pin
  is part of the settings as built, so it needs no write into anybody's file, and
  a pin of a bundle that was removed does not show.
- **What an image comes with is the builder's choice**, `image.comes_with` in
  dukovo.toml(5). Without it the image has neither files nor a list.

## Consequences

- A new desktop has its browser offline, and the image keeps its size.
- The install medium grows by the bundles' packed size, and a desktop install needs
  room for them.
- A person's first web page is not preceded by questions about the browser that
  the system itself chose. Whoever signs a release answers for that choice.
- The version on the medium is as old as the medium. It updates as any app does,
  once the computer is online.
