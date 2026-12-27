<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1231. Each person has their own `/network`, with no administrator and no sight of another's

- Status: Accepted
- Date: 2026-12-24

## Context

`smb mount` and `nfs mount` put a folder of another computer into the tree
for everyone here, so they take an administrator. A person who wants to open
a folder of the NAS at home needs none on other systems. There, either the
file manager keeps the folder to itself (KIO), or a program of the person's
mounts it where others see at least its name (gvfs in `/run/user`, macOS in
`/Volumes`), or it is a drive letter of the session (Windows).

A folder that only the file manager can open is no folder: the terminal and
other programs do not have it. One in the tree shows everybody which bank or
clinic somebody is connected to.

What is read comes from another computer: SMB, NFS and SSH are large
protocols, and whoever answers may not be who one thinks.

## Decision

- **`/network` is a folder of a person's view.** authd makes a FUSE
  connection for each person who signs in and serves it on a mount in no tree
  (ADR 0619), whose root it puts in every view that it builds for them, as
  it does their own `/tmp` (ADR 0255). Every program they start has it at a
  real path, `/network/nas/media`. No other account has a way to it, an
  administrator neither, and an app in a sandbox has it in no view: it gets
  single files by hand-over, like any other.
- **One program serves it, `remote-files`, as the person.** authd holds the
  connection beside it, waits on it while no server runs, and starts one at
  the first look. The folder outlives its servers: one that fails takes the
  calls it held with it, and the next one answers those after. The server
  has the network, the libraries and a folder for the list of places. It has
  no home, no other program's socket and no terminal.
- **It is told by the person's own programs what to connect to**, over a
  socket that only they reach. What an address means, what a computer asks
  back and why it failed are words they share (`file_work::network`).
- **Passwords are in the keyring** (ADR 0393). The server asks authd for them by
  the link it was started with, and authd gives it the entries whose names
  begin with `network ` or `ssh `, and no others. One that is not kept is held
  in the server's memory until the person signs out.
- **SSH keys are in another process.** The same program, started by authd
  with `~/.ssh`, without the network, reads the keys and the computers that were
  met, and signs. The server that talks to strangers holds no key and
  cannot read one.
- **A computer's key is asked about once.** A new one shows its fingerprint and
  waits. A changed one is refused, and no answer of the person's in that
  sheet goes past it.
- **Places that are kept are connected to when they are used**, not at sign-in.
  A computer that is away costs the first look a few seconds and the next
  ones nothing. To reach one takes 20 seconds at most, and so does each call
  to it after that.
- **Both kinds stay.** What `smb mount` and `nfs mount` do is for services and for
  everyone here. Both use the same clients, in the crates `smb` and `nfs`.

## Alternatives

- **Mounts in the tree, with rights that keep others out.** The names of the
  servers would show, each connection would need an administrator or a
  program with that right, and one that hangs would hang whoever walks by.
- **SMB and NFS in the kernel**, as Linux has them. What a stranger's server
  sends would be parsed with every right there is (ADR 0226).
- **An API of the file manager's.** Nothing but it would have the files.
- **The OpenSSH client for SFTP.** It is in every image, but its questions come
  on a terminal, in English, and its answers would have to be read from
  there; and it reads the keys in the process that talks to the network.

## Consequences

- A program that was started before authd was started again keeps the folder it
  has, with its server, but without the keyring. Later ones have a new one.
- NFS servers that take only ports below 1024 turn the person away: the
  server cannot have such a port. An administrator's `nfs mount`
  reaches them, and the message says so.
- `/processes/mounts` lists what is in the tree, and so neither `/network` nor
  `/phones`. A program that has to know which drive a file is on, as one that
  moves it does, asks `file_work::mounts`, which has both.
- A share, and a phone's storage, looks like a folder and is all that somebody
  gave. Atlas, docd and authd rename, move and delete none of them, and put
  nothing beside them, as with the system's own places (ADR 1235).
- What the person's own programs do with the folder is theirs to do: a
  program of theirs can read what they are connected to, as it can their
  home.
