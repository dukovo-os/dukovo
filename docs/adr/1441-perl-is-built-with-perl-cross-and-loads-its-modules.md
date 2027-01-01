<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1441. Perl is built with perl-cross and loads its compiled modules from files

- Status: Accepted
- Date: 2027-01-01

## Context

Autoconf and Automake are Perl scripts, and the builds of OpenSSL,
PostgreSQL and Git run Perl. So building Dukovo on Dukovo needs Perl
(ADR 1440).

Perl's own `Configure` finds out what the system has by running programs
on it. To build for another system it runs them there over ssh, so a
Dukovo machine would have to be up while `ob ports` runs.

Perl also has modules with compiled code, `List::Util`, `POSIX` and
`Digest::SHA` among them, which it either loads from files or has built
into the program.

## Decision

- **Perl is built with perl-cross**, a configure script and Makefiles
  laid over Perl's source, which find out by compiling and linking
  alone. Buildroot builds Perl with it too. It is pinned by commit, as
  the port's second source (`[[extra]]`), and covers the Perl release
  the port has.
- **What it cannot find out is in a file of hints** for Radix, as it has
  for other systems (patch 0002). Everything it finds out is checked by
  the boot test's use of it.
- **Perl is dynamic, and loads its modules from files**, as Python is
  and does (ADR 0911). So a module with C that a person builds or that
  the catalog adds later can be loaded; a static Perl could never load
  one.
- **Its library is found from where the program is**
  (`-Duserelocatableinc`), with the program's path from the auxiliary
  vector (patch 0001).
- **The whole core library is in the bundle**, with the documentation
  `perldoc` shows. Left out are the library for programs that build in
  Perl, which is static, and the tests.
- **The compression modules use Dukovo's zlib and bzip2**, not the copies
  in Perl's source.

## Alternatives

- **Perl's `Configure` with its answers written down** (a `config.sh`
  kept in the repository). About 1,200 answers, to be looked through at
  each release, and Perl's own build still wants to run what it built.
- **`miniperl`, or Perl with a part of its library.** Enough for
  OpenSSL's build, not for Automake or for a person who asks for Perl.
- **Rewriting what needs Perl.** It is other projects' build files, and
  they change with each release.

## Consequences

- perl-cross follows each Perl release by some weeks. A release of Perl
  that it does not cover yet has to wait, or its checks have to be
  brought over.
- Modules from CPAN install into a person's own folder, as a bundle's
  cannot be written: `cpan` offers that the first time (local::lib). One
  with C needs a compiler.
- PostgreSQL's PL/Perl wants Perl as a shared library, which this is not;
  it stays in docs/deferred.md.
