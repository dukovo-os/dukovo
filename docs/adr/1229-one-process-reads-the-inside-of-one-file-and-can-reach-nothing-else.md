<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1229. One process reads the inside of one file, and can reach nothing else

- Status: Accepted
- Date: 2026-12-24

## Context

A file manager that shows small pictures and previews opens files that nobody
chose to open. It is enough that one lies in a folder that is looked at. The
index of what is inside files (ADR 1230) reads all of them, day and night. Such
files come from strangers, and what reads a photo, a document, a font or an
archive is large and full of rules. On other systems a single file has often
been enough to take over the service that made the small pictures, and with it
all the person's files.

Rust takes away most of the faults in memory. It does not take away a loop
without an end, a picture of a million by a million points, or an archive of 4 KB
that unpacks to 4 TB. An archive also says names, and one that says
`../../.config` has often been believed.

## Decision

- **No program that can reach a person's files reads the inside of one.** docd,
  findd, file-job and Atlas link no reader. They ask by way of the crate
  `file-inside`, which starts `file-worker`, hands it one open file and hears one
  answer. findd reads plain text itself, which has no format to go wrong in.

- **The worker lets go of everything before the file comes.** On Radix a process
  can do what its capabilities let it do. The worker deletes all but those of its
  own thread, its memory, random numbers and the socket to whoever asked. The one
  by which it controls itself goes where nobody can use it, since a process ends
  with the last one to it (radix-process(2)'s `keep`). It then has no root at
  which a path could begin, no network, and nothing to start a program or to
  signal another one with. There is no list of forbidden calls that could lack
  one.

- **It lives for one file.** A worker that a file took over never sees the next
  one. Starting it costs a few milliseconds, so up to two wait ready while files
  are read. The first file waits for the start of its own: a folder whose pictures
  are all kept starts none.

- **It has 384 MiB of memory and 4 seconds of a processor,** and whoever asked
  waits 10 seconds at the most. Radix keeps the limits of POSIX for programs to
  read and holds nobody to them, so the worker's own allocator ends it at the
  first byte over the one, and a timer of its processor time at the other. Both
  are for a file that asks for too much, which is what Rust does not take away.
  The largest picture that is read has 64 million
  points. A file that needs more has no preview. Unpacking has the same memory
  and no limit of time, since a large archive takes long and the person can stop
  it.

- **Its answer is checked as if the file had written it.** Every length, count
  and name in it is held against its limits before it is used. Pixels come along
  the socket into the memory of whoever asked, so they do not change after the
  check.

- **An archive is unpacked by two.** The worker says what the archive has, thing
  by thing, with its bytes. file-job makes the files. It takes no name that leads
  out of the folder, follows no link that is in the way, makes no device, and
  asks before it goes on with an archive that grows out of all proportion to its
  size. So the one that reads the format cannot write, and the one that writes
  does not read the format.

- **Packing needs no worker.** A packer reads bytes and no meaning. file-job packs
  ZIP, 7Z and TAR.ZST by itself.

- **What is packed as ZIP is read again.** The worker holds the whole list of a
  ZIP file at once, so the list is bounded: 1,000,000 members whose names are
  160 MiB together, which fit the worker's memory, as the table is read in
  pieces. file-job counts before it writes and packs no ZIP past either.

- **Small pictures are kept outside the home,** in
  `/system/state/files/UID/pictures`, up to 512 MB, for files of the drive that
  holds the system alone. A picture's name is made from the file's drive, number,
  size and time, so another version of a file never shows the old picture. For a
  stick or another computer none are kept, since what was on it is nobody's
  business once it is gone.

- **The preview is the system's own app for pictures, texts and archives.** It is
  an unlisted launcher whose program is Atlas, so the order of ADR 0760 holds for
  it as for any other: it opens what nobody chose an app for, a person can choose
  another, and an app may ask once to be the one. It names each kind that the
  worker can draw or unpack, and not their groups, so that nothing opens in it
  that it has nothing to show of.

- **The readers are Rust crates with licenses that `/system` allows.** For
  archives two licenses are new there: `bzip2-1.0.6`, of the decoder of bzip2, and
  `MIT-0`, of the one of PPMd in 7Z. Both are permissive and ask for no more than
  the MIT license does.

## Consequences

- A fault in a reader costs a preview. It reaches no other file and nobody else.
- A preview takes a few milliseconds longer than one that is read in place.
- Formats are added in one program, and only there.
- Archives that a rare or old packer made are not read: 7Z with deflate or
  Zstandard, RAR with a password, and those in several volumes. `docs/deferred.md`
  lists them.
- libarchive reads more formats. It is C, and it would have brought back what
  the walls are for.
