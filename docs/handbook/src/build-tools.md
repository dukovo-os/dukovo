<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Build tools from the catalog

These are the tools that builds of other programs run: CMake, Meson and
Ninja, the GNU build system, and the languages and small tools its
scripts are written for. make, m4, bison, flex and pkgconf are with the
other [command-line tools](tools.md).

Each is a bundle. Install what a project needs, for yourself or, as an
administrator, for everyone:

```
$ bundle install org.cmake.cmake
$ bundle install org.ninja-build.ninja
```

The tools find each other by name, on your `PATH`, so it does not matter
which of them are yours and which are everyone's. They run with your own
access, as on Linux. The first time each one runs, also when another
tool runs it, Dukovo asks, with a warning, whether it may; answer `A` to
allow it always.

A build file that treats systems differently sees Dukovo under the name
of its kernel, Radix:

| Where | What it says |
| --- | --- |
| CMake | `CMAKE_SYSTEM_NAME` is `Radix` |
| Meson | `host_machine.system()` is `'radix'` |
| configure scripts | `$host_os` is `radix`, in `x86_64-pc-radix` |
| Perl and Python | `$^O` and `sys.platform` are `radix` |
| `uname -s` | `Dukovo` |

<!-- guide: org.gnu.autoconf -->

## Autoconf

GNU Autoconf writes the `configure` script of a program from its
`configure.ac`. Most releases have the script ready made; a copy from a
project's repository does not, and `autoreconf` makes it, with whatever
else of the GNU build system the project uses:

```
$ bundle install org.perl.perl
$ bundle install org.gnu.m4
$ bundle install org.gnu.autoconf
$ autoreconf -fi
$ ./configure
```

`-f` writes files anew and `-i` adds those that are missing. That is also
what to run when a release's `configure` stops at "cannot guess build
type": its `config.guess` is older than Dukovo, and `autoreconf -fi` puts
in one that knows it. Or name the system yourself, with `./configure
--build=x86_64-pc-radix`.

A project that has `Makefile.am` files needs Automake too, and one that
says `LT_INIT` needs Libtool. `autoscan` writes a first `configure.ac`
for a program that has none. `man autoconf` lists the rest.

<!-- guide: org.gnu.automake -->

## Automake

GNU Automake writes a program's `Makefile.in` files from its
`Makefile.am` files, and its `aclocal` collects the macros that
`configure.ac` uses. `autoreconf` runs both when a project uses them:

```
$ bundle install org.perl.perl
$ bundle install org.gnu.autoconf
$ bundle install org.gnu.automake
$ autoreconf -fi
```

`aclocal` looks for macros in every bundle you can run, in its folder
`share/aclocal`: Libtool's and pkgconf's are found once they are
installed. Name other folders in the variable `ACLOCAL_PATH`. `man
automake` lists the rest.

<!-- guide: org.gnu.bash -->

## Bash

GNU Bash is the shell that most scripts on Linux are written for. Once
it is installed, a script that starts with `#!/usr/bin/env bash` runs as
it is:

```
$ bundle install org.gnu.bash
$ bash build.sh
$ bash
```

Your own shell stays Nukesh, and `/bin/sh` stays Dukovo's. A script that
starts with `#!/bin/bash` names a file that Dukovo does not have: run it
as `bash SCRIPT`, or change its first line. Bash reads `~/.bashrc` when
you start it by hand. `man bash` is its manual.

<!-- guide: org.cmake.cmake -->

## CMake

CMake makes the build files of a project from its `CMakeLists.txt`, for
Ninja or make, and then runs them. `ctest` runs the project's tests,
`cpack` packs it, and `ccmake` shows its settings to change them:

```
$ bundle install org.ninja-build.ninja
$ bundle install org.cmake.cmake
$ cmake -G Ninja -S . -B build
$ cmake --build build
$ ctest --test-dir build
```

`CMAKE_GENERATOR=Ninja` in your environment saves the `-G`. Without it
CMake writes files for make, from the bundle `org.gnu.make`. CMake
downloads with Dukovo's own certificates and has its manual built in:
`cmake --help-command add_custom_command`, `cmake --help-variable-list`.

<!-- guide: org.gnu.libtool -->

## Libtool

GNU Libtool gives a program that uses Autoconf one way to build
libraries on every system. Its `libtoolize` puts Libtool's files into
the program's source; `autoreconf` runs it when `configure.ac` says
`LT_INIT`:

```
$ bundle install org.gnu.libtool
$ libtoolize --copy --force
```

The `libtool` script that a project's Makefile runs is written by its
own `configure`, so there is no `libtool` command. On Dukovo it builds
static libraries.

<!-- guide: io.github.rust-lang.mdbook -->

## mdBook

mdBook makes a website of a book written in Markdown, as this handbook
is:

```
$ bundle install io.github.rust-lang.mdbook
$ mdbook init notes
$ mdbook build notes
$ mdbook serve notes
```

`build` writes the site into the folder `book`. `serve` shows it at
http://localhost:3000 and builds it again when you save a page.

<!-- guide: com.mesonbuild.meson -->

## Meson

Meson sets up a project's build from its `meson.build`, for Ninja. It is
a program in Python, so it needs the catalog's Python:

```
$ bundle install org.python.python
$ bundle install org.ninja-build.ninja
$ bundle install com.mesonbuild.meson
$ meson setup build
$ meson compile -C build
$ meson test -C build
```

`meson configure build` shows a project's options and `-DNAME=VALUE`
sets one. `man meson` lists the rest.

<!-- guide: org.gnu.mtools -->

## mtools

GNU mtools reads and writes FAT disks and images of them without
mounting them: `mformat` makes the file system, `mcopy` copies files in
and out, `mdir` lists a folder, and so on, one command for each thing:

```
$ bundle install org.gnu.mtools
$ truncate -s 64M boot.img
$ mformat -F -i boot.img ::
$ mmd -i boot.img ::/EFI
$ mcopy -i boot.img start.efi ::/EFI
$ mdir -i boot.img ::/EFI
```

`-i` names the image, and `::` stands for it in the names of files. `man
mtools` lists the commands.

<!-- guide: org.ninja-build.ninja -->

## Ninja

Ninja runs a build as fast as the machine allows: only what changed, and
as many jobs at once as there are CPUs. Its `build.ninja` files are
written by CMake, Meson and others, not by hand:

```
$ bundle install org.ninja-build.ninja
$ ninja -C build
$ ninja -C build -t clean
```

`-j 2` runs two jobs at most, `-v` shows each command and `-n` says what
it would do. `ninja -h` lists the rest.

<!-- guide: org.perl.perl -->

## Perl

Perl, the programming language, with its whole core library and manual.
Autoconf and Automake are written in it, and so are parts of many builds:

```
$ bundle install org.perl.perl
$ perl -MList::Util=sum -E 'say sum 1..10'
$ perldoc perlintro
$ perldoc -f sprintf
```

`prove` runs a project's tests, `pod2man` and `pod2text` turn Perl's
manual format into pages, and `json_pp` lays out JSON. A script that
starts with `#!/usr/bin/env perl` runs as it is; one that starts with
`#!/usr/bin/perl` runs as `perl SCRIPT`.

`cpan NAME` installs a module from CPAN. The bundle's own folder cannot
be changed, so it offers to put modules into a folder in your home the
first time; say yes, and add the lines it prints to your shell's
settings. Modules written in C need a C compiler.

<!-- guide: org.gnu.xorriso -->

## xorriso

GNU xorriso makes images of CDs and DVDs and reads them: the ISO files
that systems are installed from are of this kind.

```
$ bundle install org.gnu.xorriso
$ xorrisofs -J -R -V PHOTOS -o photos.iso photos
$ xorriso -indev photos.iso -find
$ osirrox -indev photos.iso -extract / copy
```

The first makes an image of a folder, with long names, the second lists
what is in it, and the third copies it all out. `xorrisofs` takes the
options of `mkisofs`, and `xorrecord` those of `cdrecord`. On Dukovo
xorriso works with image files and disks, and does not write to a CD or
DVD drive.
