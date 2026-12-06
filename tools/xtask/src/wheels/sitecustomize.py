# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# Written by ob (ob(1), WHEELS) into the virtual environment that builds
# wheels for Dukovo (ADR 0915). The build backend runs on the build
# machine's Python, as it must, and this makes it see the system it builds
# for, as crossenv and cibuildwheel's Android builds do: the platform is
# Radix, `platform.system()` says Dukovo, and sysconfig is the one of
# Python as built for Dukovo, which names the compilers, the flags, the
# extension suffix and the wheel platform.
#
# Only a build that ob starts sets DUKOVO_CROSS; pip, which installs the
# build requirements, and every other use of the environment see the build
# machine as it is.

import os
import sys

if os.environ.get("DUKOVO_CROSS") == "1":
    sys.platform = "radix"
    sys.implementation._multiarch = "x86_64-radix"

    _uname = os.uname

    def _dukovo_uname():
        host = _uname()
        return os.uname_result(
            ("Dukovo", host.nodename, os.environ["DUKOVO_RELEASE"], "Dukovo", "x86_64")
        )

    os.uname = _dukovo_uname

    # Where the Radix build's _sysconfigdata__radix_x86_64-radix.py is: a
    # folder of those files alone, so that no other module of the target's
    # shadows the build machine's. Python 3.13 and later look in the folder
    # of _PYTHON_SYSCONFIGDATA_PATH; the others import the module.
    sys.path.insert(0, os.environ["DUKOVO_SYSCONFIGDATA_DIR"])

    import sysconfig

    # The headers are the target's, which the python port keeps for this:
    # the build machine's would say it is Linux.
    _vars = sysconfig.get_config_vars()
    _vars["INCLUDEPY"] = _vars["CONFINCLUDEPY"] = os.environ["DUKOVO_INCLUDE"]
