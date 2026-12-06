#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

"""build-details.py FILE PREFIX EXT_SUFFIX MULTIARCH
build-details.py --self-test

Makes build-details.json (PEP 739) describe the Python of the bundle. The
build writes it with the build machine's Python, a cross build's, which
gives the names of extension modules that Python takes, Linux's, and
leaves out the name a module for this Python has: CPython gives it only
for a build with a libpython, which python3 has none of, as it has the
interpreter linked in (ADR 0911). A tool that builds a package for
another machine reads the file for that name, as maturin does, and stops
without it.

The file then says:

- base_interpreter: PREFIX/bin/python3, the bundle's interpreter (the
  install makes bin/python3.X, which the bundle does not keep);
- abi.extension_suffix: EXT_SUFFIX, and abi.stable_abi_suffix: .abi3.so;
- suffixes.extensions: the build machine's list with its multiarch made
  MULTIARCH, so that the first is EXT_SUFFIX;
- libpython: link_extensions false, as an extension module links no
  libpython, and no static library, which the bundle does not carry;
- no c_api: the headers are kept with the port's output, not in the
  bundle, as Dukovo has no compiler.
"""

import json
import sys


def fix(details, prefix, ext_suffix, multiarch):
    """Returns `details`, a build-details.json as a dictionary, fixed."""
    details = dict(details)
    details["base_interpreter"] = f"{prefix}/bin/python3"
    abi = dict(details.get("abi", {}))
    abi["extension_suffix"] = ext_suffix
    abi["stable_abi_suffix"] = ".abi3.so"
    details["abi"] = abi
    host = details.get("implementation", {}).get("_multiarch")
    suffixes = dict(details.get("suffixes", {}))
    extensions = []
    for suffix in suffixes.get("extensions", []):
        if suffix.startswith(".cpython-"):
            suffix = ext_suffix
        else:
            for name in {host, "x86_64-linux-gnu"} - {None, multiarch}:
                suffix = suffix.replace(f"-{name}.", f"-{multiarch}.")
        if suffix not in extensions:
            extensions.append(suffix)
    if not extensions or extensions[0] != ext_suffix:
        raise ValueError(f"the extension suffixes {extensions} do not start with {ext_suffix}")
    suffixes["extensions"] = extensions
    details["suffixes"] = suffixes
    details["libpython"] = {"link_extensions": False}
    details.pop("c_api", None)
    left = [s for s in extensions if "linux" in s]
    if left:
        raise ValueError(f"suffixes of Linux are left: {left}")
    return details


def self_test():
    before = {
        "base_interpreter": "/a/bin/python3.15",
        "implementation": {"_multiarch": "x86_64-radix"},
        "abi": {"flags": []},
        "suffixes": {
            "source": [".py"],
            "extensions": [
                ".cpython-315-x86_64-linux-gnu.so",
                ".abi3-x86_64-linux-gnu.so",
                ".abi3.so",
                ".abi3t-x86_64-linux-gnu.so",
                ".abi3t.so",
                ".so",
            ],
        },
        "libpython": {"static": "/a/lib/libpython3.15.a"},
        "c_api": {"headers": "/a/include/python3.15"},
    }
    after = fix(before, "/a", ".cpython-315-x86_64-radix.so", "x86_64-radix")
    assert after["base_interpreter"] == "/a/bin/python3", after
    assert after["abi"] == {
        "flags": [],
        "extension_suffix": ".cpython-315-x86_64-radix.so",
        "stable_abi_suffix": ".abi3.so",
    }, after
    assert after["suffixes"]["extensions"] == [
        ".cpython-315-x86_64-radix.so",
        ".abi3-x86_64-radix.so",
        ".abi3.so",
        ".abi3t-x86_64-radix.so",
        ".abi3t.so",
        ".so",
    ], after
    assert after["suffixes"]["source"] == [".py"], after
    assert after["libpython"] == {"link_extensions": False}, after
    assert "c_api" not in after, after
    try:
        fix({"suffixes": {"extensions": [".so"]}}, "/a", ".cpython-315-x86_64-radix.so", "x86_64-radix")
    except ValueError:
        pass
    else:
        raise AssertionError("a list without the suffix was taken")


def main(argv):
    if argv == ["--self-test"]:
        self_test()
        return 0
    if len(argv) != 4:
        print(__doc__, file=sys.stderr)
        return 2
    path, prefix, ext_suffix, multiarch = argv
    with open(path, encoding="utf-8") as file:
        details = json.load(file)
    try:
        details = fix(details, prefix, ext_suffix, multiarch)
    except ValueError as err:
        print(f"build-details.py: {path}: {err}", file=sys.stderr)
        return 1
    with open(path, "w", encoding="utf-8") as file:
        json.dump(details, file, indent=2)
        file.write("\n")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
