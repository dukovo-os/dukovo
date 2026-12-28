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
- **What the person said is kept by the app's ID and its maker, apart from the app**: in the
  settings of the desktop, of the window server and of the notices. An ID belongs to one key at a
  time, and can go to another once the app is gone. So bundled numbers the makers that an ID had on
  the computer, by their keys, for good. The first has its words under the ID alone and each later
  one under a name of its own, `org.example.chat~2`: it starts with nothing allowed. An update takes
  its entries from its own manifest and finds the person's word again, as does the app of a key that
  the old one vouched for, and that of an earlier key that comes back. An app that is gone has no
  entries, so its word does nothing.
- **Whoever starts an app names a way and never the arguments.** `@sign-in` stands where the ID
  of a task does, and the arguments come from the manifest of the version that runs, as it
  starts. So neither a settings file nor a program can say what an app is started with. A line of
  the menu of files is `@file-ID` in the same way, and only the person chooses one: docd refuses
  an app that asks for another's, and hands over no file that the line is not for.
- **A kind of notices is turned off beside the app's own choice, never in its place.** Settings
  lists the kinds of the manifest. A notice of a kind that is not there is held by the app's own
  choice alone, so the person can always turn it off.
- **Links of an app's own scheme are items of `opens`**, which holds schemes already. A
  second `links` would say the same twice.
- **What the code says is not written twice.** A command whose code asks for a key everywhere
  has its item in `shortcuts` by itself, with the command's label as its name, so that the
  person reads what the key does before the app ever ran.
- **Names and meanings of version 2 stay.** A test keeps every field of `entries`, `data`
  and a translation in a file beside it, so that a change is made knowingly.
- **A system refuses a manifest with a field it does not know**, and says so in words.

## Ways not taken

- **bundled deletes the words as an ID goes to another key.** They stand in files of the person's
  that other programs write, some in homes that are locked then, so one would be missed; and the
  first maker's app would come back to nothing.
- **The key beside each word.** A person who writes `windowd.json` by hand would have to find it out.
- **Calls that register at run time.** Nothing to show before the install.
- **Skipping what a system does not know.** An app would be installed without what it
  says it needs to be of use, and nobody told.
