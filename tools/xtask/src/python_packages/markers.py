# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# Run by ob (ob(1), PORTS; ADR 0934) with the build Python of a line:
#   python -I markers.py '<json>'
# The argument is {"line": "3.12", "environment": {...}, "markers": [...]}.
# It prints one JSON list, whether each marker holds on Radix. The evaluation
# is pip's own, with the `packaging` it carries, so that the markers mean what
# they mean to pip; the environment is the one the argument gives, completed
# with the version of this Python, and nothing of the build machine's.

import json
import platform
import sys

from pip._vendor.packaging.markers import Marker

request = json.loads(sys.argv[1])
full = platform.python_version()
if ".".join(full.split(".")[:2]) != request["line"]:
    sys.exit(f"this is Python {full}, not a Python {request['line']}")
environment = dict(request["environment"])
environment["python_version"] = request["line"]
environment["python_full_version"] = full
environment["implementation_version"] = full
environment["extra"] = ""
print(json.dumps([Marker(text).evaluate(environment) for text in request["markers"]]))
