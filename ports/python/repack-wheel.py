#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

"""repack-wheel.py ORIGINAL TREE OUT: writes the wheel TREE holds as OUT.

build.sh patches pip's wheel by unpacking it, patching the files, and
packing them again (ports/python/patches-pip). The new wheel replaces the
one in ensurepip's folder, so it is the same file at each build of the same
sources: entries in sorted order, RECORD last as wheels have it, every entry
dated SOURCE_DATE_EPOCH (or 2026-01-01 without it), stored, as the build
machine's Python may have no zlib to compress with, and with the modes of
the original's entries. The hashes and sizes of RECORD are those of the
files in TREE.

ORIGINAL is only read for the names and modes of its entries: the patch must
not add a file to the wheel or take one away, and a wheel that differs in
that is refused.
"""

import base64
import hashlib
import io
import os
import sys
import time
import zipfile

# 2026-01-01 00:00:00 UTC, the time ob gives every port to build at.
FIXED_TIME = 1767225600
# Zip dates start in 1980.
EARLIEST_TIME = 315532800


def tree_names(tree):
    names = []
    for folder, folders, files in os.walk(tree):
        folders.sort()
        for file in files:
            path = os.path.join(folder, file)
            if os.path.islink(path):
                sys.exit(f"repack-wheel: {path} is a link, which a wheel does not hold")
            names.append(os.path.relpath(path, tree).replace(os.sep, "/"))
    return names


def digest(data):
    hashed = hashlib.sha256(data).digest()
    return "sha256=" + base64.urlsafe_b64encode(hashed).rstrip(b"=").decode("ascii")


def record_line(name, data):
    if "," in name or '"' in name or "\n" in name:
        sys.exit(f"repack-wheel: {name} cannot be written in RECORD without quotes")
    return f"{name},{digest(data)},{len(data)}\n"


def pack(original, tree):
    with zipfile.ZipFile(original) as wheel:
        modes = {info.filename: info.external_attr >> 16 for info in wheel.infolist()}

    names = tree_names(tree)
    if set(names) != set(modes):
        extra = sorted(set(names) - set(modes))
        missing = sorted(set(modes) - set(names))
        sys.exit(
            f"repack-wheel: the tree differs from the wheel's entries: "
            f"added {extra}, removed {missing}"
        )
    for name in names:
        if name.endswith((".pyc", ".pyo")) or "/__pycache__/" in name:
            sys.exit(f"repack-wheel: {name} is compiled code, which a wheel does not hold")

    records = [name for name in names if name.count("/") == 1
               and name.split("/")[0].endswith(".dist-info") and name.endswith("/RECORD")]
    if len(records) != 1:
        sys.exit(f"repack-wheel: the wheel has {len(records)} RECORD files, not one")
    record = records[0]

    contents = {}
    for name in names:
        with open(os.path.join(tree, name), "rb") as file:
            contents[name] = file.read()

    order = sorted(name for name in names if name != record)
    lines = [record_line(name, contents[name]) for name in order]
    lines.append(f"{record},,\n")
    contents[record] = "".join(lines).encode("utf-8")
    order.append(record)

    epoch = int(os.environ.get("SOURCE_DATE_EPOCH") or FIXED_TIME)
    date_time = time.gmtime(max(epoch, EARLIEST_TIME))[:6]
    out = io.BytesIO()
    with zipfile.ZipFile(out, "w", zipfile.ZIP_STORED) as wheel:
        for name in order:
            info = zipfile.ZipInfo(name, date_time)
            info.compress_type = zipfile.ZIP_STORED
            info.create_system = 3
            info.external_attr = (modes[name] or 0o100644) << 16
            wheel.writestr(info, contents[name])
    return out.getvalue(), record


def check(data, record):
    # What the installers read: every entry has the hash and size RECORD
    # gives it, and RECORD has no entry that the wheel does not.
    with zipfile.ZipFile(io.BytesIO(data)) as wheel:
        if wheel.testzip() is not None:
            sys.exit("repack-wheel: the new wheel has an entry that does not check")
        listed = {}
        for line in wheel.read(record).decode("utf-8").splitlines():
            name, hashed, size = line.split(",")
            listed[name] = (hashed, size)
        names = [info.filename for info in wheel.infolist()]
        if set(listed) != set(names):
            sys.exit("repack-wheel: RECORD does not list the files of the wheel")
        for name in names:
            if name == record:
                continue
            body = wheel.read(name)
            if listed[name] != (digest(body), str(len(body))):
                sys.exit(f"repack-wheel: RECORD is wrong for {name}")


def main(argv):
    if len(argv) != 4:
        sys.exit(__doc__)
    original, tree, out = argv[1:]
    data, record = pack(original, tree)
    check(data, record)
    with open(out, "wb") as file:
        file.write(data)


if __name__ == "__main__":
    main(sys.argv)
