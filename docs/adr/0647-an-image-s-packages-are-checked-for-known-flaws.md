<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0647. An image's packages are checked for known flaws

- Status: Accepted
- Date: 2026-12-05

## Context

An image is a root file system that someone else made, with packages in it
at the versions of the day it was built. The catalog's bundles are checked
against OSV's advisories every day (ADR 0389), and `bundle list` says
which have a known flaw; an image a person pulls has nothing like it, and
the roadmap's Phase 18 asks that the vulnerability check read images too.

The packages are in the image's own databases: Alpine's `lib/apk/db/installed`
and, for Debian and Ubuntu, dpkg's `var/lib/dpkg/status`, with a file for
each package in `var/lib/dpkg/status.d` in a distroless image. OSV holds
the advisories of those distributions by ecosystem and release
(`Alpine:v3.22`, `Debian:13`, `Ubuntu:24.04:LTS`), each range of versions
ordered as the distribution's package manager orders them, which is not
semantic versioning's order, and OSV names a package by the source package
it is built from, not by the package the image installs.

A list of an image's packages sent to a server tells its owner what the
machine runs.

## Decision

- **`hull image flaws IMAGE|FOLDER [--json] [--refresh] [--osv FILE]`** is a
  command of Hull, beside `image unpack`, since Podman is upstream's (ADR
  0641). A *folder* (a path that starts with `/`, `./` or `../`, or `.` or
  `..`) is an image's or a container's root folder; anything else is the
  name or ID of an image Podman knows. For a name Hull asks Podman,
  `podman image inspect`, for `GraphDriver.Data.Dir`, which the storage
  driver (ADR 0642) gives as the image's top layer: each layer is the
  snapshot of its parent, so that folder holds the whole image. That is the
  one place Hull runs Podman; without the Podman bundle, a name is refused
  with "give a folder, or install Podman".
- **The image's packages and release are read from its files, and no file
  is read through a link.** Each is opened beneath the folder one part at a
  time with no link followed, since a link in an image can point anywhere on
  this machine; so `etc/os-release` may be a link to `usr/lib/os-release`
  and it is `usr/lib/os-release` that is read. A file is read to 64 MiB, and
  `status.d` to 100,000 files. The release is the `ID` and `VERSION_ID` of
  `os-release`: Alpine's 3.22.1 is `Alpine:v3.22`, Debian's is
  `Debian:13` and Ubuntu's 24.04 is `Ubuntu:24.04`, which matches OSV's
  `Ubuntu:24.04:LTS`. Another distribution is refused with its name, and so
  is a release with no `VERSION_ID`. The rpm database is not read.
- **A package is asked about by its source.** Alpine's is the origin (the
  `o:` line, `curl` for `libcurl`) and a package of Debian or Ubuntu is its
  `Source:` and that source's version when it differs. The report names
  the source and says in brackets which packages of the image it built.
- **Versions are ordered as the distributions order them.** `dkv`, the
  catalog's reader of OSV (ADR 0389), gains `apk`'s order, which `apk-tools`'
  `version.c` defines, and `dpkg`'s, which Ubuntu uses too, each its own
  module with host tests: the comparisons from the tools' own test data,
  and a few of the same kinds. A package matches only the advisories of its own
  release.
- **The machine sends nothing about the image.** OSV's export for the
  ecosystem (`https://osv-vulnerabilities.storage.googleapis.com/ECOSYSTEM/all.zip`)
  is downloaded whole over HTTPS, kept in the person's cache as
  `~/.cache/hull/osv/ECOSYSTEM.zip` (root's is `/system/state/hull/osv`) and
  matched here. The zip's central directory is read and each advisory
  inflated as it is needed, so the 1 GB of Ubuntu's export is never in
  memory. A copy under a day old is used as it is, `--refresh` fetches a
  new one anyway, and with no network an older copy is used and the output
  says its date; with none at all the command fails. `--osv FILE` reads an
  export given and never fetches, for a machine with no network and for
  tests.
- **The output is `bundle list`'s.** A table of each package with a flaw:
  its package, its version, the newest version that fixes its advisories
  (`-` if one has no fix), the worst severity (a CVSS 3 rating, `unknown`
  where OSV gives none) and the advisories' IDs; withdrawn advisories are
  left out. `--json` prints one object of the same, with each advisory's
  aliases, severity, summary and fix, and the date and the number of advisories of
  the export used. The exit status is 0 for no known flaw, 3 for some, as `bundle
  list` says flaws, and 1 for a failure.

## Consequences

- A person types `hull image flaws alpine` or `hull image flaws
  ./rootfs` and sees which packages of the image have an advisory and what
  fixes them, with no list of the machine's images or packages going
  anywhere.
- The first run for an ecosystem downloads its whole export (about 1 GB
  for Ubuntu's); the next runs of the day use the copy.
- The check is only as good as OSV's records for the release: an advisory
  OSV does not hold, a package an image added by hand outside the
  databases, and a distribution that is not Alpine, Debian or Ubuntu are not
  found.
- The host tests cover the two version orders, the package databases, a
  small export in a zip and the rows made from them. The boot case
  `containers-images` runs the command on the Alpine and Debian images
  against two exports made by hand on the test disk, each with one advisory
  for a package the image has, one the installed version already fixes and
  one for another release, and checks the first of them with its fix,
  its severity and exit status 3.
- **Not yet:** rpm's database, so an image of Fedora, Red Hat, SUSE or Amazon
  Linux is refused with its distribution's name (`docs/deferred.md`).
