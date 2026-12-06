# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# The checks of the `python` boot test that are too long to type, run from
# its disk of bundles: `python3 checks.py GROUP` makes the checks of one
# group, prints `ok-<check>` for each that holds and `FAIL-<check>` for each
# that does not, and ends with `GROUP N of M`, N of its M checks having held.
# A group that stops before that line (an exception, or an interpreter that
# ended) says so by its absence.

import sys


made = []


def check(name, held):
    made.append(held)
    print(("ok-" if held else "FAIL-") + name, flush=True)


def import_fails_naming_nothere():
    try:
        import probe_missing
    except ImportError as error:
        return "libnothere.so" in str(error)
    return False


def in_ctypes():
    """What ctypes does with the C library and with a closure."""
    import ctypes

    libc = ctypes.CDLL(None)
    check("strlen", libc.strlen(b"radix") == 5)

    # A function of Python's that C calls back: a closure, which libffi
    # makes and the kernel must let run without memory that is both
    # writable and executable.
    compare = ctypes.CFUNCTYPE(
        ctypes.c_int, ctypes.POINTER(ctypes.c_int), ctypes.POINTER(ctypes.c_int)
    )
    libc.qsort.argtypes = [ctypes.c_void_p, ctypes.c_size_t, ctypes.c_size_t, compare]
    libc.qsort.restype = None
    by_value = compare(lambda a, b: a[0] - b[0])
    numbers = (ctypes.c_int * 5)(5, 3, 9, 1, 7)
    libc.qsort(numbers, len(numbers), ctypes.sizeof(ctypes.c_int), by_value)
    check("qsort", list(numbers) == [1, 3, 5, 7, 9])


def in_probes():
    """What the wheels pip installed from the disk do."""
    import os
    import platform

    import probe

    check("answer", probe.answer(7) == 42)
    check("version", probe.version().split()[0] == platform.python_version())

    # A module that needs a library no folder holds: the import fails,
    # naming the library, as it does again, and the line after it runs.
    check("missing-first", import_fails_naming_nothere())
    check("missing-again", import_fails_naming_nothere())
    check("went-on", True)

    # Two files of one file name, in two packages, each its own library.
    from probe_a import _same as same_a
    from probe_b import _same as same_b

    check("same-a", same_a.which() == "a")
    check("same-b", same_b.which() == "b")
    check(
        "same-name",
        os.path.basename(same_a.__file__) == os.path.basename(same_b.__file__)
        and same_a.__file__ != same_b.__file__,
    )


GROUPS = {"ctypes": in_ctypes, "probes": in_probes}

group = sys.argv[1]
GROUPS[group]()
print(group, sum(made), "of", len(made))
