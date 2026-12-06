#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

"""scrub-sysconfig.py [--map FROM=TO]... [--forbid TEXT]... FILE...
scrub-sysconfig.py --self-test

Takes the paths of the build machine out of the files that hold what
sysconfig knows of the build: Python writes down the Makefile's variables
(_sysconfigdata*.py, _sysconfig_vars*.json), and a build outside the
source's folder names the source, the build folder, the sysroot and the
compilers by where they are. A bundle built on another machine, or from
another checkout, would then differ from this one in those files alone
(ADR 0535), and they name nothing that the machine the bundle runs on has.

Each FROM becomes TO, the longest first, wherever it is in a file. What
remains is then read for the paths that name a build machine, and the
script fails and lists them if there are any: a --forbid text, which is
a path the caller knows, or a path of a home folder, a source folder or
an out/ folder.
"""

import os
import re
import sys

# Paths that no Python on Dukovo has: where the checkout and the account
# of whoever builds it are, and a source or build folder that is in neither.
LEFTOVER = re.compile(r"/(?:home|root|src|tmp)/|(?<![A-Za-z0-9_.])out/")


def scrub(text, maps):
    for source, target in sorted(maps, key=lambda pair: len(pair[0]), reverse=True):
        text = text.replace(source, target)
    return text


def leftovers(text, forbidden):
    found = []
    for number, line in enumerate(text.splitlines(), 1):
        if any(path in line for path in forbidden) or LEFTOVER.search(line):
            found.append((number, line.strip()[:200]))
    return found


def self_test():
    maps = [("/a/out/toolchain/bin/", ""), ("/a/out", "/build"), ("/a/out/ports/p/src", "/build/source"),
            ("/a/out/sysroot", "")]
    text = "AR = '/a/out/toolchain/bin/x86_64-radix-ar'\nI = '-I/a/out/sysroot/system/include'\n" \
           "S = '/a/out/ports/p/src/Include'\nB = '/a/out/work'\n"
    done = scrub(text, maps)
    want = "AR = 'x86_64-radix-ar'\nI = '-I/system/include'\n" \
           "S = '/build/source/Include'\nB = '/build/work'\n"
    assert done == want, done
    assert leftovers(done, ["/a"]) == [], leftovers(done, ["/a"])
    assert leftovers("x = '/home/u/dukovo'", []) == [(1, "x = '/home/u/dukovo'")]
    assert leftovers("x = '-I/work/src/Include'", [])
    assert leftovers("x = 'cache/out/y'", [])
    assert leftovers("x = '/a/b'", ["/a/"]) and not leftovers("x = '/a/b'", ["/c/"])
    for fine in ("x = '/applications/org.python.python@3.15/lib'", "x = '-I/system/include'",
                 "x = 'layout/out'", "x = 'without/it'", "x = '/build/source/Include'",
                 "x = 'srcdir/Modules'", "x = '-fno-semantic-interposition'"):
        assert not leftovers(fine, []), fine


def main(argv):
    if argv[1:] == ["--self-test"]:
        self_test()
        return
    maps, forbidden, files = [], [], []
    args = iter(argv[1:])
    for arg in args:
        if arg == "--map":
            source, separator, target = next(args, "").partition("=")
            if not source or not separator:
                sys.exit("scrub-sysconfig: --map needs FROM=TO")
            maps.append((source, target))
        elif arg == "--forbid":
            forbidden.append(next(args, ""))
        elif arg.startswith("-"):
            sys.exit(__doc__)
        else:
            files.append(arg)
    if not files or "" in forbidden:
        sys.exit(__doc__)

    failed = False
    for path in files:
        if os.path.islink(path):
            sys.exit(f"scrub-sysconfig: {path} is a link")
        with open(path, encoding="utf-8") as file:
            text = file.read()
        done = scrub(text, maps)
        if done != text:
            with open(path, "w", encoding="utf-8") as file:
                file.write(done)
        for number, line in leftovers(done, forbidden):
            failed = True
            print(f"scrub-sysconfig: {path}:{number}: {line}", file=sys.stderr)
    if failed:
        sys.exit("scrub-sysconfig: a path of the build machine is left in what sysconfig keeps")


if __name__ == "__main__":
    main(sys.argv)
