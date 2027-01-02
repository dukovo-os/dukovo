#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT
"""Writes an empty store of UEFI variables for EDK II's 4 MiB firmware.

A computer's firmware is two flash chips to QEMU: the code, which QEMU
brings, and the variables, which each computer writes to a copy of its
own. Of the second, QEMU 11.2 brings no template for x86-64, though its
description of the firmware names one. This is that file: what EDK II's
OvmfPkg/Include/Fdf/VarStore.fdf.inc lays out for a 4 MiB image, a
firmware volume with an empty store in it and the header of the area
where a write that was cut short is found again.

usage: empty-variables.py FILE
"""

import struct
import sys
import uuid
import zlib

SIZE = 0x84000
BLOCK = 0x1000
# The store and its log of events, which the area of a write in progress
# follows: a working block, and room for a copy of what is written.
VARIABLES = 0x40000
LOG = 0x1000
WORKING = 0x1000

SYSTEM_NV_DATA = uuid.UUID("fff12b8d-7696-4c8b-a985-2747075b4f50")
AUTHENTICATED_VARIABLES = uuid.UUID("aaf32c78-947b-439a-a180-2e144ec37792")
WORKING_BLOCK = uuid.UUID("9e58292b-7c68-497d-a0ce-6500fd9f1b95")


def volume_header():
    """EFI_FIRMWARE_VOLUME_HEADER: one run of blocks, no extended header."""
    attributes = 0x0004FEFF

    def header(checksum):
        fixed = struct.pack("<16x16sQ4sIHHHBB", SYSTEM_NV_DATA.bytes_le, SIZE, b"_FVH",
                            attributes, 0x48, checksum, 0, 0, 2)
        return fixed + struct.pack("<IIII", SIZE // BLOCK, BLOCK, 0, 0)

    words = struct.unpack("<36H", header(0))
    return header(-sum(words) & 0xFFFF)


def store_header(room):
    """VARIABLE_STORE_HEADER: formatted and healthy."""
    return struct.pack("<16sIBBHI", AUTHENTICATED_VARIABLES.bytes_le, room, 0x5A, 0xFE, 0, 0)


def working_header():
    """EFI_FAULT_TOLERANT_WORKING_BLOCK_HEADER: valid, with no write in it.

    Its checksum is taken with the checksum and the state erased.
    """

    def header(checksum, state):
        return WORKING_BLOCK.bytes_le + struct.pack("<IIQ", checksum, state, WORKING - 0x20)

    return header(zlib.crc32(header(0xFFFFFFFF, 0xFFFFFFFF)), 0xFFFFFFFE)


def main():
    if len(sys.argv) != 2:
        sys.exit(__doc__.rsplit("\n\n", 1)[1].strip())
    volume = volume_header()
    image = bytearray(b"\xff" * SIZE)
    image[:len(volume)] = volume
    store = store_header(VARIABLES - len(volume))
    image[len(volume):len(volume) + len(store)] = store
    working = working_header()
    at = VARIABLES + LOG
    image[at:at + len(working)] = working
    with open(sys.argv[1], "wb") as out:
        out.write(image)


if __name__ == "__main__":
    main()
