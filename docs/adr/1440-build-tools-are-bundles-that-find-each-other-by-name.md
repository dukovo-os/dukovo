<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1440. Build tools are bundles that find each other by name, and call the system Radix

- Status: Accepted
- Date: 2027-01-01

## Context

Dukovo is built on Linux. To build it on Dukovo, and to build other
programs there, the machine needs the tools a build runs before and
around the compiler: CMake, Ninja, Meson, GNU Autoconf, Automake and
Libtool, bash, mtools, xorriso, Perl (ADR 1441) and mdBook. make, m4,
bison, flex, patch and pkgconf are in the catalog already.

Four things about these tools are not as they are on Linux:

- **Where their files are.** A Linux distribution puts every tool into
  one tree, `/usr`, and a build tool has the folders of that tree written
  into it. A bundle's folder is `/applications/NAME`, or the same in a
  person's own applications folder (ADR 0370), and one tool knows nothing
  of another's folder.
- **What they look for in it.** aclocal finds the macros of other
  packages, such as Libtool's, in the one folder `/usr/share/aclocal`.
- **What they call the system.** Each has a table of systems. A project's
  own build files then ask for the name, and compilers, Rust and Python
  already say Radix, the kernel's name (ADR 0070), while `uname -s` says
  Dukovo.
- **That many are scripts.** Meson is a program in Python; Autoconf and
  Automake are in Perl.

## Decision

- **Each tool is a bundle of its own**, with its maker's identifier
  (`org.cmake.cmake`, `org.gnu.autoconf`), none of them in the image. A
  person installs what their work needs, and each gets its updates and
  its security advisories by itself.
- **They find each other by name on PATH.** automake runs `autoconf`,
  autoconf runs `m4`, CMake runs `ninja`. So a bundle for one person works
  with one for everyone, and no bundle names another's folder. The
  guide of each tool says what to install with it.
- **They find their own files from where they are.** A compiled program
  asks the auxiliary vector for its path, as bison does; a script looks
  beside itself. Each port's `build.sh` fails if a file of the bundle
  still names the folder it was built for.
- **aclocal looks in every bundle.** Its `dirlist` names
  `~/applications/*/share/aclocal` and `/applications/*/share/aclocal`.
  A bundle that has macros for configure scripts puts them in its
  `share/aclocal`, as Libtool's and pkgconf's do.
- **The system is called Radix in build files.** CMake's
  `CMAKE_SYSTEM_NAME` is `Radix`, Meson's `host_machine.system()` is
  `radix`, and `config.guess` says `x86_64-pc-radix`, which
  `config.sub` takes. `uname -s` stays Dukovo, and each of the three
  turns it into the name. These are the names a build for Dukovo on
  Linux uses already, so a project needs one case for both.
- **CMake uses Dukovo's libraries**, not the copies in its source:
  libarchive, curl with the system's certificates, libuv, zlib and
  ncurses. A fault in one is mended in one place.
- **xorriso uses GNU libiconv**, a port of its own, as Dukovo's C library
  has no `iconv`. Its header is in a folder that a port must name to use
  it, so that no other port's configure script finds it by chance.
- **Scripts run with the Perl or Python on PATH**, started by
  `/usr/bin/env` or, for Meson, by a short script that says which bundle
  to install when there is none. Meson carries its modules' bytecode for
  the catalog's newest Python, since a bundle's folder cannot be written.
- **pkgconf answers to pkg-config too**, as an alias of its command (ADR
  0492): build files run that name.

## Alternatives

- **One bundle with all build tools**, as `build-essential` is on
  Debian. One thing to install, but an update of one tool would be an
  update of all, and a person who only needs Ninja would get Perl. The
  catalog can suggest sets later.
- **Needs between bundles**, so that automake brings autoconf. The
  bundle's manifest has no such thing, and adding it means deciding what
  happens when one is removed. The guides say it in words until then.
- **Calling the system Dukovo in build files.** It is what people call
  it, but the compilers' target, Rust's `target_os` and Python's
  `sys.platform` are Radix, and projects that have taken a case for it
  have it under that name.
- **iconv in the C library.** More programs could use it, but its tables
  of characters would be in every bundle with a C library of its own, and
  xorriso is the first that cannot do without.
- **A Linux machine's tools in a container.** They work (Hull runs Linux
  programs), and a devbox stays the way to use a tool that is not
  ported. Building Dukovo on Dukovo should not need Linux.

## Consequences

- The tools work without a compiler: a project with no C can be
  configured and built. The compilers come as bundles of their own.
- A configure script from a release made before this decision has its
  own `config.guess`, which does not know Dukovo: `autoreconf -fi` puts
  the new one in, or `--build=x86_64-pc-radix` names the system.
- A `libtool` script builds static libraries alone on Dukovo, as on any
  system it does not know.
- The first time one tool runs another, Dukovo asks whether that one may
  run with the person's access, once for each, as for every bundle.
- The changes to CMake, Meson and the GNU tools are Dukovo's own patches.
