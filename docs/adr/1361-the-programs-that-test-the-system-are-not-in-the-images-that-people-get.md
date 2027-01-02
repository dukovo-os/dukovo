<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1361. The programs that test the system are not in the images that people get

- Status: Accepted
- Date: 2026-12-27

## Context

The boot archive had the programs, services and files that test the system, in
`/system/tests`: 81 MiB of its 471, a sixth. Every image was made from that one
archive, so each stick, each installed system, twice with its two slots, and
each update carried them. Nobody but a boot test and the lab runs them. Some
crash on purpose, and others change disks that they are pointed at.

The lab has an image of its own already, with routes that no other image has
(ADR 0514).

## Decision

- **`ob` builds the boot archive for people, for the tests or for the lab**
  (`userspace::For`). The programs are the same ones, from one build; the
  archive for people is the tests' without what is in `/system/tests`.
- **People get theirs in every image and release**: the stick, the ISO, the
  installed and the cloud image, the SDK's test machine, and what `ob release`
  publishes.
- **The tests' is what boots under `ob run`, `ob test boot` and `ob bench`.**
  The lab's image has them too, and so has an image with `--disk-check`, whose
  check is one of these programs.
- **The folder stays, and the folders in it, empty.** reportd's service names
  `/system/tests`, for the names of a test's functions, and a service with a
  folder in its view that is not there does not start (service.toml(5)). The
  others stay for sysupdate(8): up to 1.0.0-alpha.1 it stops at a release that
  lacks a folder of the running system with files in it, and it is the running
  system's that stages the next. They can go once no release is updated from
  that is older than 1.0.0-alpha.2, which mended it.
- **The boot tests that update from an old release** stage a system without
  what is in these folders, as people get it.

## Consequences

- The boot archive for people takes 389 MiB, 81 less, and an update to the first
  such release removes the files from the slot it writes.
- The archive that people get is not byte for byte the one the boot tests ran:
  it lacks these files, and has every other as it was.
- A machine that was installed from a release has none of the test programs. A
  test that needs one there runs on the lab's image, or brings it.
