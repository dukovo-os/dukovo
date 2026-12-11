<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

<!-- guide: org.python.python -->

# Python

Python comes from the catalog as a bundle: CPython, the reference
interpreter, with its standard library and pip. Install it for yourself,
or, as an administrator, for everyone:

```
$ bundle install org.python.python
$ elevate bundle install --for-everyone org.python.python
```

Its commands are `python3` and `pip3`, also named `python` and `pip`.
The first time you run one, Dukovo asks whether it may run with your
access, as for any command of the catalog's that does; answer `A` to
allow it always.

```
$ python3 -c 'import sys; print(sys.platform, sys.version)'
radix 3.15.2 ...
$ python3
>>> 6 * 7
42
```

## Python 3.15 and 3.12

The catalog has two releases of Python, each a line of the bundle:
3.15, the newest, which `bundle install org.python.python` installs,
and 3.12, for projects and packages not yet tested on a newer one.
Install 3.12 beside 3.15 by its line:

```
$ bundle install org.python.python@3.12
```

Each line's commands are also named by its release, `python3.15` and
`pip3.15`, or `python3.12` and `pip3.12`, and those always run that
line. `python3` runs the line a project asks for in a `.python-version`
file, as pyenv's, in its folder or a folder above it; otherwise your
default line (`bundle default`), then everyone's, then the newest line
installed.

```
$ cd ~/projects/site && echo 3.12 > .python-version
$ python3 --version
Python 3.12.16
```

Python installed before it had lines becomes the 3.15 line at its next
update, by itself. Packages you installed with `pip install --user` are
kept for each release, so install them again for another line.

`sys.platform` is `radix`, the name of Dukovo's kernel: a program that
checks for `linux` to choose what to do takes another path on Dukovo.
Programs that check for a POSIX system, with `os.name == 'posix'`, work
as they do on Linux.

Ansible manages a Dukovo machine over SSH with this Python, from
ansible-core 2.22 on, the first release whose modules run under Python
3.15. Give it the path of the line,
`ansible_python_interpreter=/applications/python@3.15/bin/python3`,
in its inventory, for Python installed for everyone. Run by its path,
`python3` asks nothing; by its name, its first run asks at a console
whether it may run with your access, and Ansible's SSH session has no
console to ask at.

## Installing packages

The bundle's folder is sealed, so `pip install` installs a package for
you, in `~/.local`, and says so. For a project, make a virtual
environment, which has pip of its own and installs into itself:

```
$ python3 -m venv ~/projects/site/.venv
$ ~/projects/site/.venv/bin/pip install flask
```

A virtual environment made before the app's folders had short names
records the old path of the interpreter, which still leads there, since
bundled leaves a link at it when it moves the folder.

Packages written in Python alone install and work. A package with code
in C or Rust installs from a wheel built for Dukovo, whose platform tag
is `dukovo_1_0_x86_64`, and Python loads its compiled modules as it
does on Linux. pip never takes a wheel built for Linux, whose libraries
do not load on Dukovo, and Dukovo has no C compiler for pip to build one
from a package's source.

### Dukovo's wheels

Dukovo's catalog publishes the packages built for Dukovo as wheels, signed
with the same keys as its bundles. Each time bundled reads the catalog and
every signature checks, it writes an index of them that pip reads, in
`/system/state/catalogs/dukovo/python/simple/`. pip on Dukovo reads that
index beside PyPI, with nothing to set up, in a virtual environment as
anywhere, and says so. It takes each package from the index that has it:
here Jinja2, written in Python alone, from PyPI, and MarkupSafe, which
Jinja2 needs and which has code in C, from Dukovo's catalog:

```
$ pip install jinja2
Looking in indexes: https://pypi.org/simple, file:///system/state/catalogs/dukovo/python/simple/
Collecting jinja2
  Downloading jinja2-3.1.6-py3-none-any.whl.metadata (2.9 kB)
Collecting markupsafe>=2.0 (from jinja2)
  Downloading https://updates.dukovo.org/catalog/python/markupsafe-3.0.4-cp315-cp315-dukovo_1_0_x86_64.whl
...
Successfully installed jinja2-3.1.6 markupsafe-3.0.4
```

pip fetches each wheel from the catalog's server and checks it against
the SHA-256 that the index gives, so it installs only what the catalog
signed, whoever serves it. pip also prefers a wheel to a package's
source, so that it takes Dukovo's wheel of a package rather than a newer
source on PyPI that it cannot build. A package with compiled code that
the catalog does not have does not install yet: pip says that it could
not build it.

bundled writes the index when it reads the catalog, as it does when you
install the Python bundle, and reads it again daily; an index whose
signatures have expired, because the catalog could not be read for that
long, is taken away. With no index, pip reads PyPI alone, as elsewhere.

Your own index replaces Dukovo's. An `index-url`, `extra-index-url` or
`no-index` in pip's configuration, in `PIP_INDEX_URL`,
`PIP_EXTRA_INDEX_URL` or `PIP_NO_INDEX`, or on the command line
(`--index-url`, `--extra-index-url`, `--no-index`) leaves pip as it is
elsewhere, with only the indexes and links you name. To read Dukovo's
index with your own, name it too:

```
$ pip install --extra-index-url https://pypi.example.org/simple \
    --extra-index-url file:///system/state/catalogs/dukovo/python/simple/ flask
```

`prefer-binary` set in pip's configuration or in `PIP_PREFER_BINARY` is
kept as you set it. A requirements file keeps pip's own rules, and pip
reads it after its command line: an `--index-url` line in it replaces
every index, Dukovo's among them, and an `--extra-index-url` line adds
to Dukovo's. pip still prefers wheels then; set `PIP_PREFER_BINARY=0`
for it to choose as it does elsewhere.

A compiled module that cannot load, because a library it needs is
missing or lacks a symbol, fails its `import` with the reason, and the
program goes on:

```
>>> import broken
ImportError: libmissing.so: cannot open shared object file: No such file or directory
```

## What it has and what it lacks

The standard library is all there, with its modules in C:
`ssl` and `hashlib` with OpenSSL, `zlib`, `bz2`, `lzma` and
`compression.zstd` (3.15), `decimal`, `curses`, `socket`, `select`,
`multiprocessing`, `pyexpat`, `sqlite3`, `ctypes`, `readline` and the
rest. `ctypes` calls C functions of a library by name, and makes
callbacks, such as a key for `qsort`; `ctypes.util.find_library` finds
the system's libraries in `/system/libraries`. The interactive
interpreter edits lines and keeps its history with `readline`, which is
built on libedit. TLS checks
certificates against the system's root certificates
(dukovo-certificates(7)). `sqlite3` is built on the SQLite that Dukovo's
own programs link, with its FTS5, R-Tree and JSON functions but no
loadable extensions. The default rollback journal works between any
number of programs. WAL mode works only in exclusive locking mode, by one
connection (`PRAGMA locking_mode=EXCLUSIVE` before `PRAGMA
journal_mode=WAL`): SQLite shares a WAL database's index between
connections through a shared writable mapping of a file, which Radix does
not give yet (ADR 0511).

These modules are missing, as Dukovo does not have the library each
needs yet: `dbm.gnu` and `dbm.ndbm`, and `tkinter`, with IDLE and
`turtle`. `uuid` makes its identifiers in Python instead of with
libuuid.

## Its test suite

The bundle carries CPython's test suite, which runs as it does on any
system:

```
$ python3 -m test -j0 test_json test_os
```

Some tests fail on Dukovo for reasons that are known: the lab's test of
Python runs the whole suite and lists those it leaves out, each with its
reason, in `lab/tests/services/python-skips.txt` of Dukovo's repository.
