# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# The check of the `python-wheels` boot test (ADR 0915), run from its disk
# by each line of Python: `python3.N wheelchk.py ROUND` takes that line's
# list for the round (a round has one version of each project that has a
# wheel then, the test installing the rounds one after another over each
# other), checks that pip installed each wheel of it at its version, imports each
# module that a recipe of wheels/ names and runs the recipe's smoke check,
# prints `ok-<project>` for each wheel that held and `FAIL-<project>` for
# each that did not, and ends with `wheels 3.N passed N of N` if every one
# held, or `wheels 3.N FAILED n of N`. An empty list fails in the first
# round: the test must not pass having checked nothing; a later round that no
# project needs checks nothing, and passes. The lists are the test's own, made from what
# `ob wheels` built.

import importlib.metadata
import json
import sys
import traceback

LINE = "%d.%d" % sys.version_info[:2]
ROUND = int(sys.argv[1]) if len(sys.argv) > 1 else 0
ENTRIES = [e for e in json.loads(r"""@ENTRIES@""").get(LINE, []) if e["set"] == ROUND]


def holds(entry):
    namespace = {}
    try:
        installed = importlib.metadata.version(entry["project"])
        if installed != entry["version"]:
            print("%s is %s, not %s" % (entry["project"], installed, entry["version"]))
            return False
        for module in entry["imports"]:
            exec("import " + module, namespace)
        if entry["smoke"]:
            return bool(eval(entry["smoke"], namespace))
        return True
    except Exception:
        traceback.print_exc()
        return False


held = 0
for entry in ENTRIES:
    ok = holds(entry)
    held += ok
    print(("ok-" if ok else "FAIL-") + entry["project"], flush=True)

if (ENTRIES or ROUND > 0) and held == len(ENTRIES):
    print("wheels %s passed %d of %d" % (LINE, held, len(ENTRIES)), flush=True)
else:
    print("wheels %s FAILED %d of %d" % (LINE, held, len(ENTRIES)), flush=True)
