<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1447. Locales are compiled by glibc's localedef, built from the port's source

- Status: Accepted
- Date: 2027-01-01

## Context

The `locales` port compiled C.UTF-8 and English's locales with the build
machine's `localedef` (ADR 0073, 0194). Every system with glibc has one.
Dukovo has none, as its C library is mlibc, and a Linux with musl has
none either. What it writes is also that glibc's, whatever release it is
of, while the locale sources are of one pinned release.

## Decision

- **The port builds `localedef` first, from the same pinned source of
  glibc**, for the build machine, and compiles the locales with it.
- **Only its compiler of locales is built**: the files of
  `locale/programs` that read and write the categories. A main program of
  ours, which takes only what the port asks for, and a header that stands
  in for glibc's insides are in `ports/locales/localedef/`. They compile
  with any C library.
- **The image still has only data.** `localedef` runs during the build and
  is thrown away.

## Alternatives

- **Writing the format with a program of our own.** The collation tables
  alone are 4,000 lines of glibc's, and a mistake in them shows only as a
  wrong order.
- **Keeping the compiled files in the repository.** Megabytes that nobody can
  review, to be made again on Linux at each release.
- **Building all of glibc on Dukovo** for its `localedef`. Its build knows
  no system like Dukovo.

## Consequences

- The locales are the same files on every build machine. Against Ubuntu's
  `localedef` of glibc 2.39, and built on Dukovo itself, every one
  compared was identical.
- `ob` asks for no `localedef` on the machine any more.
- The port takes half a minute, most of it English's sorting order in 19
  countries.
