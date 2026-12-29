<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1252. A key of a person's other computer runs their apps from folders, and installs nothing

- Status: Accepted
- Date: 2026-12-23

## Context

bundled knows one developer key for each person, the one `bundle key`
made on this computer. It trusts that key for the person's own installs
(ADR 0223) and for the folders they run apps from (ADR 1244).

An app is often written on another computer than the one it runs on: a
laptop with another system and the SDK, and a Dukovo computer beside it.
The laptop signs with a key of its own. Copying one secret key to every
computer would make each of them as good as all, with no way to take one
back.

## Decision

- **A person has a list of added keys**, beside the developer key of this
  computer. `bundle develop --add-key --from NAME` reads a public key from
  its standard input and keeps it with the name of the computer it came
  from. Without `--from` that is the comment of the key's file, where
  `dukovo machine add` puts the name of the developer's computer. `--keys`
  lists them, this computer's first, and `--remove-key KEY`
  removes one.
- **An added key signs folders and nothing else.** An app of a folder it
  signed runs for the person who added it, for nobody else. An install or
  an update signed by it is what it would be from any key this computer
  does not know, with the same warning, and an ID that is bound to a key
  stays bound to it (ADR 0390 is as it was). The two lists are two files
  with two readers, and what decides an install never reads this one.
- **Only a program of the person's outside every app's sandbox adds one.**
  No app's view has bundled's socket. bundled also looks at the asking
  program and those above it, and refuses one that an app it follows
  started.
- **The person is told.** A notification says "NAME may now run apps here
  as yours" and how to undo it. Notifications have no buttons, so the words
  name the command that removes the key, whole. The audit log has the key,
  the name and the person.
- **Removing a key ends what it runs.** The running apps of folders it
  signed are ended, and none starts again. A command that runs with the
  person's access goes on until it ends, as bundled follows none.
- **Both are bounded.** A person adds at most 16 keys. A name is one line of
  at most 64 characters with no control character and none that turns the
  text around it, as it is shown in the notification.

## Alternatives

- **An added key that installs as well.** It would save a question where a
  developer installs their own build, and make a lost laptop a way to put
  a lasting app on this computer.
- **One key for all of a person's computers.** It is simpler to list, and
  removing it from one computer removes it from all.
- **SSH's own keys.** They say who may sign in. Whether a computer may run
  its builds here is another question, asked and answered apart.

## Consequences

- A program that runs with the person's own access can add a key. It could
  read their developer key too, so it gains no right it lacks; the
  notification is what tells the person.
- The tools on the laptop send the key's public half over the SSH
  connection they already have, and ask the person there first.
- An account that is removed takes its added keys and its apps in folders
  with it.
- The file `develop-keys` in `/system/state/bundled` outlives the removal
  of every app (ADR
  [0591](0591-removing-a-bundle-leaves-only-its-data-and-its-services-accounts-come-back-to-it.md)).
