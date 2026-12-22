#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# The battery gate: what measure.sh and measure.ps1 found on one laptop,
# side by side.
#
#   compare.sh RESULT...
#
# Prints each run's draw in watts and how long a full battery lasts at it,
# for each system. Status 1 when Dukovo draws more than a Linux system in
# the same run, which fails the gate. Windows is shown and does not decide
# yet; README.md says when it does.
set -eu

[ $# -gt 0 ] || {
    echo "usage: compare.sh RESULT..." >&2
    exit 2
}

awk '
    function fault(what) {
        print "compare.sh: " what > "/dev/stderr"
        faulty = 1
        exit 2
    }

    # Ends the result read before.
    function done(    watts, hours, key) {
        if (!("run" in is)) return
        for (key in is) if (is[key] == "") fault(name ": it says no " key)
        if (is["seconds"] <= 0 || is["used_mwh"] <= 0) fault(name ": it counted nothing")
        if (machine != "" && machine != is["machine"])
            fault(name ": it is of another laptop, " is["machine"])
        machine = is["machine"]
        if (seen[is["run"], is["system"]]++)
            fault(name ": there is a result of " is["run"] " on " is["system"] " already")
        watts = is["used_mwh"] * 3.6 / is["seconds"]
        hours = is["full_mwh"] / 1000 / watts
        runs[++count] = is["run"]
        systems[count] = is["system"]
        draws[count] = watts
        lines[count] = sprintf("%-7s %-32s %6.2f W  %6.1f h", is["run"], is["system"], watts, hours)
        if (is["system"] ~ /^Dukovo/) {
            if (is["run"] in ours) fault(name ": there is a result of " is["run"] " on another Dukovo already")
            ours[is["run"]] = watts
        }
        delete is
    }

    FNR == 1 {
        done()
        name = FILENAME
        split("run system machine seconds used_mwh full_mwh", keys, " ")
        for (at in keys) is[keys[at]] = ""
    }
    {
        # A file written by Windows ends its lines with CR and LF.
        sub(/\r$/, "")
        at = index($0, " = ")
        if (at) is[substr($0, 1, at - 1)] = substr($0, at + 3)
    }
    END {
        if (!faulty) done()
        if (faulty) exit 2
        print machine
        for (at = 1; at <= count; at++) print lines[at]
        for (at = 1; at <= count; at++) {
            if (systems[at] ~ /^(Dukovo|Windows|Microsoft)/ || !(runs[at] in ours)) continue
            compared++
            if (ours[runs[at]] > draws[at]) {
                printf "FAILED: %s: Dukovo draws %.2f W, more than %s\n", runs[at], ours[runs[at]], systems[at]
                failed = 1
            }
        }
        if (!compared) print "Nothing to compare: it takes a run on Dukovo and the same on Linux."
        else if (!failed) print "Passed: Dukovo draws no more in any run."
        exit failed || !compared
    }
' "$@"
