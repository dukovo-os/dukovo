<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Command-line tools from the catalog

The catalog has command-line tools that many people add to a server:
a pager with syntax highlighting, a disk table, a picker, git
interfaces, an editor, a search tool and SQLite's shell; and tools for
developers: Git LFS for large files, GitHub's and GitLab's command lines,
a formatter of shell scripts and QEMU. CMake, Meson, Autoconf and other tools
that builds run are on [a page of their own](build-tools.md). Each is a
bundle. Install one for yourself, or, as an administrator, for everyone:

```
$ bundle install io.github.burntsushi.ripgrep
$ elevate bundle install --for-everyone io.github.burntsushi.ripgrep
```

Its command is on your `PATH` at once. These tools run with your own
access, as on Linux, since reading your files is their job, so the
first time you run one, Dukovo asks, with a warning, whether it may;
answer `A` to allow it always. `bundle update` brings each to its newest
version, and `bundle remove ID` removes one (see
[Bundles](bundles.md)).

<!-- guide: io.github.sharkdp.bat -->

## bat

bat shows a file as `cat` does, with its syntax in color, line numbers,
and a pager when the file is longer than the screen:

```
$ bundle install io.github.sharkdp.bat
$ bat /shared/www/index.html
$ bat -p notes.txt
$ bat --list-languages
```

`-p` shows the text alone, without numbers or a frame, and `-pp` without
the pager too, as `cat` would. Piped into another command, bat writes
the text as it is. It pages with `less`, which `q` quits, and takes its
colors from a theme: `bat --list-themes` shows them, and `--theme NAME`
or the variable `BAT_THEME` picks one. `bat --config-file` names the file
of settings it reads, a line for each option it should always have.

It leaves out the marks of lines that git sees changed, and
`--diagnostic`.

<!-- guide: org.gnu.bison -->

## bison

GNU Bison is the GNU project's parser generator: it turns a grammar, in
the notation yacc reads, into a parser in C, C++, Java or D. With
`-Wcounterexamples` it shows, for each conflict in a grammar, an input
the grammar can read two ways. A parser it writes carries the Bison
exception, so it may be part of a program under any license.

```
$ bundle install org.gnu.m4
$ bundle install org.gnu.bison
$ bison --header -o parse.c parse.y
$ bison -Wcounterexamples parse.y
```

bison runs GNU m4 by its name, so install it too; the first time bison
runs it, m4 asks whether it may run with your access, as each of these
tools does. The variable `M4` names another m4. There is no `yacc`
command: give a Makefile that runs yacc `YACC='bison -y'`. `man bison`
lists the rest.

<!-- guide: io.github.muesli.duf -->

## duf

duf shows each mounted filesystem's size, use and free space, in a
table:

```
$ bundle install io.github.muesli.duf
$ duf
$ duf /shared
$ duf --all
```

Without a path it shows the disks; with one, the filesystem that holds
it. `--all` adds the filesystems that no disk is behind, and `--json`
prints the table as JSON for a script. A
network share appears as FUSE's, since Dukovo serves one through FUSE.

<!-- guide: io.github.westes.flex -->

## flex

flex is the fast lexical analyzer generator: from a description of a
scanner, in the notation lex reads, it writes the scanner in C or C++, a
function that reads its input by the patterns given and runs the code
given for each. With `-P` the scanner's names take another prefix than
`yy`, so that one program can hold two scanners. A scanner it writes is
under no license.

```
$ bundle install org.gnu.m4
$ bundle install io.github.westes.flex
$ flex -o scan.c scan.l
$ flex -Pcalc --header-file=calc.h -o calc.c calc.l
```

flex runs GNU m4 by its name, so install it too; the first time flex
runs it, m4 asks whether it may run with your access, as each of these
tools does. The variable `M4` names another m4. There is no `lex` or
`flex++` command: give a Makefile that runs lex `LEX=flex`, and use
`flex -+` for a C++ scanner. There is no `-lfl` library either, so a
scanner says `%option noyywrap` and has a main of its own. `man flex`
lists the rest.

<!-- guide: io.github.junegunn.fzf -->

## fzf

fzf reads a list of lines and lets you pick one by typing part of it:
the list narrows as you type, Enter picks the line and prints it, and
Esc gives up. With nothing piped into it, it lists the files under the
folder you are in:

```
$ bundle install io.github.junegunn.fzf
$ fzf
$ rg --files | fzf
$ micro "$(fzf)"
$ fzf --preview 'bat --color=always {}'
```

`-m` lets Tab mark several lines, which Enter prints a line each, and
`--preview` shows what a command prints of the line under the cursor
beside the list. fzf's key bindings and completion for bash, zsh and fish,
and `fzf-tmux`, are left out: Dukovo's shell is Nukesh.

<!-- guide: org.gnu.gawk -->

## gawk

GNU Awk is the GNU project's awk: the POSIX language, with functions and
options of its own. `--csv` splits each line into fields as a spreadsheet
writes them, quotes and all, `gensub` replaces the Nth match of a regular
expression, `asort` sorts an array, and `strftime` formats a time.

```
$ bundle install org.gnu.gawk
$ gawk --csv '{ print $2 }' people.csv
$ gawk 'BEGIN { print strftime("%Y-%m-%d %H:%M") }'
```

Its command is `gawk`; `awk` stays the system's own, the One True Awk, so
a script that needs GNU Awk names `gawk`. It is built without extensions,
so `-l` and `@load` find none. `man gawk` lists the rest.

<!-- guide: com.git-lfs.git-lfs -->

## Git LFS

Git LFS keeps large files, such as images, recordings and data sets, out
of a git repository's history: git commits a small pointer for each, and
the files themselves go to a store of their own, which GitHub, GitLab and
other git hosts keep beside the repository. Set it up once for yourself,
then name the kinds of file it keeps in each repository:

```
$ bundle install com.git-lfs.git-lfs
$ git lfs install
$ cd ~/projects/site
$ git lfs track '*.psd'
$ git add .gitattributes
```

`git lfs install` adds Git LFS's filter to your `~/.gitconfig`: git then
runs it whenever it adds or checks out a file it tracks, which
`.gitattributes` lists. `git lfs ls-files` lists the files it keeps,
`git push` sends them to the host's store with the commits, and `git
clone` and `git pull` fetch the ones a checkout needs. `git lfs help`
lists its commands and `git lfs help track` explains one; `man git-lfs`
says the same in brief. Its messages are in English.

<!-- guide: com.github.cli.gh -->

## GitHub CLI

GitHub CLI, `gh`, works with GitHub from the command line: pull
requests, issues, releases, Actions runs and repositories. Sign in once,
then run it in a repository that is on GitHub:

```
$ bundle install com.github.cli.gh
$ gh auth login
$ cd ~/projects/site
$ gh pr list
$ gh pr create
$ gh run watch
```

`gh auth login` asks how to sign in: with a web browser, it prints a
one-time code and the address of the page to enter it on, from any
device; or paste a token. Dukovo has no keyring gh can reach, so gh
keeps the token in its own settings, `~/.config/gh/hosts.yml`, which
only you can read; `GH_TOKEN` gives one for a single command or a script
instead. gh runs the system's `git`. `gh help` lists its commands, and
each has a manual page: `man gh-pr-create`.

gh sends GitHub no telemetry until you turn it on, with `gh config set
telemetry enabled`.

<!-- guide: com.gitlab.cli.glab -->

## GitLab CLI

GitLab CLI, `glab`, works with GitLab from the command line, on
GitLab.com or your own instance: merge requests, issues, pipelines,
releases and repositories. Sign in once, then run it in a repository
that is on GitLab:

```
$ bundle install com.gitlab.cli.glab
$ glab auth login
$ cd ~/projects/site
$ glab mr list
$ glab mr create
$ glab ci status
```

`glab auth login` asks which instance to sign in to and how: paste a
personal access token, made on the instance's Access tokens page. glab
keeps it in its own settings, `~/.config/glab-cli/config.yml`, which only
you can read, as Dukovo has no keyring it can reach; `GITLAB_TOKEN` gives
one for a single command or a script instead. glab runs the system's `git`. `glab
help` lists its commands, and each has a manual page: `man glab-mr-create`.

glab sends no telemetry, and does not ask GitLab.com each day whether a
newer glab is out, until you turn them on: `glab config set telemetry
true` and `glab config set check_update true`. `bundle update` brings
its new versions.

<!-- guide: io.github.jesseduffield.lazygit -->

## lazygit

lazygit is a terminal interface to git: the changes, branches, commits
and stashes of a repository in panels, with a key for each thing you do
to them. It runs the system's `git`. Run it in a repository:

```
$ bundle install io.github.jesseduffield.lazygit
$ cd ~/projects/site
$ lazygit
```

The arrows move between the panels and the lines, Space stages or
unstages a file, `c` commits what is staged, `P` pushes and `p` pulls,
`?` lists every key of the panel you are in, and `q` quits. A file
another program changes while lazygit runs shows when lazygit is next
focused, or at once with `R`, which refreshes it.

<!-- guide: org.gnu.m4 -->

## m4

GNU m4 is the macro processor Autoconf, Bison and flex run, and it fills
in text templates too: it copies its input to its output, replacing each
macro defined with `define` in its input, or with `-D` on its command
line, by its text. `syscmd` runs a command through `/bin/sh`.

```
$ bundle install org.gnu.m4
$ echo "Hello, NAME." | m4 -D NAME=Dukovo
Hello, Dukovo.
$ m4 -D VERSION=1.0 page.html.in > page.html
```

`man m4` lists the rest.

<!-- guide: org.gnu.make -->

## make

GNU Make is the build tool most C projects use: it reads a Makefile and
runs the recipe of each target that is missing or older than one of its
prerequisites, each line of a recipe through `/bin/sh`. `-j` runs
several recipes at once, and `-n` prints the commands it would run
without running them.

```
$ bundle install org.gnu.make
$ make -j4
$ make -n install
```

`man make` lists the rest.

<!-- guide: io.github.zyedidia.micro -->

## micro

micro is a text editor for the terminal whose keys are those of other
programs: Ctrl-S saves, Ctrl-Q quits, Ctrl-Z undoes, Ctrl-F finds,
Ctrl-C and Ctrl-V copy and paste, and the mouse selects.

```
$ bundle install io.github.zyedidia.micro
$ micro notes.txt
$ elevate micro /shared/www/index.html
```

Ctrl-E opens its command bar, where `set tabsize 4` changes a setting
and `help` shows its help, as Ctrl-G does. Its settings are in
`~/.config/micro/settings.json`. Its clipboard is its own, since Dukovo
has no display server for it to share one with. A file another program
changes while micro has it open is not noticed: open it again with
`reopen` in the command bar.

<!-- guide: io.github.pkgconf.pkgconf -->

## pkgconf

pkgconf tells a build the compiler and linker flags a library needs, from
the library's `.pc` file; it is what build systems run as pkg-config. It
looks in /system/libraries/pkgconfig and /system/resources/pkgconfig, and
PKG_CONFIG_PATH adds folders. Its command answers to pkg-config too, the
name that configure scripts, Meson and CMake run.

```
$ bundle install io.github.pkgconf.pkgconf
$ pkgconf --cflags --libs zlib
$ pkgconf --modversion zlib
$ pkgconf --variable pc_path pkg-config
$ PKG_CONFIG_PATH=~/lib/pkgconfig pkgconf --libs mylib
```

`man pkgconf` lists the rest.

<!-- guide: org.qemu.qemu -->

## QEMU

QEMU emulates a whole x86-64 computer, so that you can start another
system, or a Dukovo you are working on, without a second machine:

```
$ bundle install org.qemu.qemu
$ qemu-img create -f qcow2 disk.qcow2 20G
$ qemu-system-x86_64 -m 2G -smp 2 -drive file=disk.qcow2,if=virtio \
    -cdrom install.iso -nic user,model=virtio -display vnc=localhost:0
```

It has no window on Dukovo. `-display vnc=localhost:0` shows the screen to
a VNC viewer at port 5900, and `-nographic` puts the computer's serial
console into your terminal, where Ctrl-A, then X ends QEMU.

It emulates the processor too, as Dukovo has no KVM, so the computer runs
many times slower than yours. To do that it writes machine code into
memory as it goes, which is a permission that Dukovo asks you for. The
firmware comes with it: computers start with a BIOS, and with UEFI
when you give them OVMF, `edk2-x86_64-code.fd` in the bundle's
`share/qemu`. With `snapshot=on`, a disk's image stays as it is, and what
the computer writes is kept in `/tmp`, which is in memory: for more than a
little, set `TMPDIR` to a folder of yours. `qemu-system-x86_64 -help` lists
the rest.

<!-- guide: io.github.burntsushi.ripgrep -->

## ripgrep

ripgrep, `rg`, searches the files of a folder, and those of its
folders, for lines that match a regular expression, and leaves out what
`.gitignore` files, hidden files and binary files leave out:

```
$ bundle install io.github.burntsushi.ripgrep
$ rg TODO
$ rg -i 'server_name' ~/projects
$ rg -t py 'import requests'
$ rg --files | rg config
```

`-i` ignores case, `-t py` searches Python's files alone (`rg
--type-list` names the types), `-l` lists the files that match instead
of the lines, `-w` matches whole words, and `-F` takes the pattern as
plain text. `-uu` searches the hidden and ignored files too. Searching a
folder that is not yours, such as a service's, takes `elevate`.

<!-- guide: site.srht.sircmpwn.scdoc -->

## scdoc

scdoc turns a manual page written in its own small syntax, which reads
much as Markdown does, into the roff that `man` reads: it reads the page
on its standard input and writes the roff on its standard output. A page
starts with its name and section, as `hello(1)`; `#` starts a heading,
and `*bold*` and `_underlined_` mark words. Dukovo's own manual pages
are written in it.

```
$ bundle install site.srht.sircmpwn.scdoc
$ scdoc < hello.1.scd > hello.1
$ man -l hello.1
$ SOURCE_DATE_EPOCH=0 scdoc < hello.1.scd > hello.1
```

A page is dated with the day it is made, or with the day the variable
`SOURCE_DATE_EPOCH` names, so that a build makes the same page each
time. An error names the line and column where the page goes wrong.
`scdoc -v` says its version; there is no `--version`. `man scdoc` tells
how to run it, and `man 5 scdoc` describes its syntax.

<!-- guide: io.github.mvdan.shfmt -->

## shfmt

shfmt formats shell scripts, POSIX shell, Bash and mksh, as `gofmt`
formats Go: one way to indent and space them, and a syntax error named
by its line:

```
$ bundle install io.github.mvdan.shfmt
$ shfmt -d deploy.sh
$ shfmt -w deploy.sh
$ shfmt -l -w .
$ shfmt -i 2 -ci deploy.sh
```

`-d` shows what it would change as a diff, `-w` writes the change to the
file, and `-l` lists the files that need it; given a folder, it formats
the shell scripts in it and its folders. It indents with tabs unless `-i
N` asks for N spaces; given no such choices, it reads them from an
`.editorconfig` file. `man shfmt` lists the rest.

<!-- guide: org.sqlite.sqlite -->

## SQLite

`sqlite3` is SQLite's shell. It opens a database file, made when it is
not there, runs the SQL you type, and shows the results:

```
$ bundle install org.sqlite.sqlite
$ sqlite3 notes.db
sqlite> CREATE TABLE notes (id INTEGER PRIMARY KEY, text TEXT);
sqlite> INSERT INTO notes (text) VALUES ('hello');
sqlite> .mode table
sqlite> SELECT * FROM notes;
sqlite> .quit
```

Commands that start with a dot look at the database and move data in
and out of it: `.tables` and `.schema` show what it holds, `.mode` picks
tables, CSV, JSON or Markdown for the results, `.import --csv FILE TABLE`
reads a CSV file into a table, `.backup FILE` copies the database
while it is in use, and `.help` lists the rest. The shell runs the same
SQLite as Dukovo's own programs.

The default rollback journal and WAL mode (`PRAGMA journal_mode=WAL;`)
both work between any number of programs. In WAL mode programs read the
database while another writes it. It keeps two more files beside the
database while a program has it open, `-wal` and `-shm`.

<!-- guide: io.github.jonas.tig -->

## tig

tig is a text-mode interface to git: it shows a repository's history as
a list of commits, and Enter opens the selected commit's diff. It runs
the system's `git`. Run it in a repository:

```
$ bundle install io.github.jonas.tig
$ cd ~/projects/site
$ tig
```

Up and Down, or `j` and `k`, move through the lines, Enter opens the
commit, `s` shows the status view, where `u` stages or unstages a file,
`/` searches, `h` lists every key, and `q` closes a view, the last one
quitting tig. It reads its settings from `~/.tigrc` (`man tigrc`).
