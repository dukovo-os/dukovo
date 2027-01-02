<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1452. stat says when a file was made

- Status: Accepted
- Date: 2027-01-01

## Context

Every filesystem Dukovo writes keeps when a file was made, and the kernel
says it with the rest it knows of a file (ADR 0135). The C library's *struct
stat* is Linux's, which has no place for it, so neither a program in C nor
Rust's `Metadata::created` had it.

Dukovo's unit tests, run on Dukovo (ADR 1445), showed what that costs.
DukUI tells a file that another program renamed from a new one that got its
number by when it was made (ADR 1042). Without the time a file that the app
keeps by a token, or that it holds no handle of, counted as gone once it had
a new name. The text editor did not see that a log it follows had been
replaced by a longer one, and the accounts page had no day for an account.

## Decision

- **Radix's *struct stat* has the time as *st_birthtim***, in two of the
  three words that Linux keeps free at its end. Its size and every other
  place in it stay Linux's, so a program built before reads what it did.
- **The name is FreeBSD's**, with *st_birthtime* for the seconds, since
  programs that want the time look for it by that name as they are
  configured.
- **It is 0 where the time is not known**, as the kernel says it. Programs
  that read the field take 0 for that, as some of FreeBSD's filesystems
  give it.
- **Rust's `Metadata::created` gives it**, and an error of the kind
  `Unsupported` for 0, as on Linux for a filesystem that keeps none.

## Alternatives

- ***statx*, as on Linux.** It is a second call with a struct of its own.
  Rust's library would have to choose it for Radix too, and a program that
  has no code for Linux would still find nothing.
- **DukUI asks the kernel itself**, as the file manager does for its column.
  Each program that wants the time would need the same code.

## Consequences

- Programs from elsewhere that are configured with the field show when a
  file was made, as Python's `os.stat` does.
- The free words at the end of the struct are one now.
