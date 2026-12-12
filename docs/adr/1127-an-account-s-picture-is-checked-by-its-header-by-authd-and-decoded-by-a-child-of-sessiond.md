<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1127. An account's picture is checked by its header by authd and decoded by a child of sessiond

- Status: Accepted
- Date: 2026-12-12

## Context

The sign-in screen shows a picture in the circle on each person's tile,
on their panel and on their lock screen. The picture is a file a person
chose, and a PNG or a JPEG decoder given a hostile file may crash, loop
or ask for all the memory there is. The sign-in screen is the one
program that must keep running while the machine is unattended, and it
is also the program that holds the passwords as they are typed.

Two programs touch a picture. authd keeps the accounts, so it is the one
that takes a picture from a person and says whose it is. sessiond draws
it, and runs as the account `session`, which has no right to read authd's
own folder, which is mode 0700. The sign-in screen shows each picture to
anyone at the machine anyway, so a picture needs no secrecy, only a place
that sessiond can read and that only authd can write.

## Decision

- **A place both can use.** authd keeps each account's picture as
  `/system/state/pictures/NUMBER`, root's, mode 0644, in a folder of mode
  0755 that authd makes when it starts, so that the service views of
  sessiond and admind have it. It is not under authd's own folder, which
  sessiond could not read as the account `session`.
- **authd checks the header and never decodes.** `SetPicture` is the
  person's for their own account and root's for any, and is refused for
  the guest. It takes at most 512 KiB that start as a PNG or a JPEG, and
  reads the width and height from the header (a PNG's IHDR, a JPEG's
  start of frame). A side of zero or above 4096 is refused, so a file
  that says it is larger than 4096 by 4096 pixels never reaches a
  decoder. The file is written to a temporary file of the same folder
  and renamed over the picture, so that no one reads half of one. The
  rules are in one module, `accounts::picture`, which authd and the
  decoding child both use.
- **Set and removed in the places accounts are.** `user picture NAME
  FILE` sets it and `user picture NAME --remove` takes it away. The web
  console's Accounts page does the same with `GET` and `POST` on
  `/api/1/accounts/{name}/picture` and `POST` on
  `/api/1/accounts/{name}/picture/remove`. Removing an account removes its
  picture, as erasing the guest does.
- **sessiond decodes in a child, never itself.** `sessiond --decode SIDE`
  is sessiond started again as the account `session`, with the file on
  its standard input and a pipe for its standard output. The child limits
  its own address space to 192 MiB before it decodes: a picture of 4096
  by 4096 pixels is 64 MiB decoded, and a decoder holds the rows and the
  four-byte pixels made of them at once, so a limit near the picture's
  size would end the child on a picture the rules allow. sessiond's own
  limit, 256 MiB, holds its frames and one child, which its domain is
  charged for. The child then lets go of the root of its view, so that
  whatever a picture makes a decoder do opens no file and reaches no
  socket: not authd's, which trusts the account `session`. It checks the
  size again, decodes with `png` and `zune-jpeg`, which are memory-safe
  Rust, crops the middle square, scales it by area to the side that is
  drawn, and writes SIDE by SIDE pixels of four bytes. The parent waits 2
  seconds at most and kills the child after that. A crash or a panic in a
  decoder ends only the child.
- **Decoded once for each side, and only what is shown.** Tiles draw the
  picture at 112 points and the panel at 144. sessiond keeps each
  decoded picture for each account and side, keyed by the file's inode,
  size and time of change, so a picture that is replaced or removed shows
  at the next draw. It decodes only the tiles that show (6 at most) and
  the panel's person, one picture a draw, so that keys are heard between
  decodes, and drops the pictures the last draw did not ask for.
- **A picture that does not decode shows the default, once in the log.**
  The screens draw the person's initials in the circle. sessiond says
  `sessiond: the picture of NAME does not decode` once, and does not try
  the file again until its stamp changes.

## Consequences

- A decoder's bug costs the child, at most for 2 seconds and 192 MiB of
  address space, and the sign-in screen goes on. What it can read is the
  one file it was given on its standard input, and it can reach nothing
  by a path.
- A picture that passes authd's check can still fail to decode: a header
  can be right and the data after it wrong. The person sees their initials,
  and the log says which account's picture it was.
- Anyone at the machine can read every picture in `/system/state/pictures`,
  as anyone at the sign-in screen sees them. A picture is not a place for
  anything private.
- The sign-in screen's draw waits for a decode that is not yet done only
  as long as the child takes, which is at most 2 seconds for one picture,
  and a draw decodes one: six tiles of slow pictures show over six draws.
- sessiond is started again for each decode, which costs a process for
  each picture and side. With 6 tiles and one panel that is at most seven
  small processes, and only when the file changed.

## Alternatives considered

- **Decoding in sessiond's own process.** One decoder bug would give
  whoever chose the picture the sign-in screen and the passwords typed
  on it.
- **Decoding in authd.** authd is root, and holds every password and key.
  It checks the header and nothing more, as it checks nothing else a
  person sends it by content.
- **Keeping the pictures under authd's own folder.** sessiond runs as
  `session` and could not read them without a request to authd for each
  draw, with the picture's bytes in the answer.
- **Storing a scaled picture.** The sides drawn depend on each screen's
  scale, and a stored copy would need a decoder in authd or in whoever
  scaled it. Decoding the original in a child each time its file changes
  keeps one file for each person.
