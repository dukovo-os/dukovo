<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0988. The kernel passes the packets of smart cards and security keys

- Status: Accepted
- Date: 2027-01-01

## Context

Security keys (FIDO2) are spoken to in reports of a HID interface, and
smart cards in the messages of a reader's interface of its own class
(CCID). A YubiKey or a Nitrokey is a keyboard, a security key and a reader
with its card in it, all in one device. On Linux their protocols are spoken
by libfido2 over hidraw, and by pcscd and libccid over usbfs.

What a card or a key says is chosen by whoever made it, and by whoever
plugged it in. A program that may send it anything can use up the tries of
its PIN, after which it is locked for good.

Radix reaches phones through a driver that passes packets and knows nothing
of what they hold (ADR 1232), and ADR 0146 wants no general way to a USB
device.

## Decision

- **The same driver carries them.** Each reader's interface is a file,
  `/devices/keys/card0` and on, and each security key's
  `/devices/keys/fido0` and on, with the calls and requests of
  `/devices/image0` (radix-keys(4)). CCID, the cards' own protocols, CTAP and
  PIV are a program's, in Rust.
- **A reader is known by its class, a security key by what its reports
  are.** The HID interface of a key has no class of its own: its report
  descriptor says that it holds an authenticator of FIDO's usage page. The
  HID driver reads that, hands the interface over, and reads no input from
  it. A device may have one of each, beside its keyboard.
- **A card's messages are bulk transfers, one for each read and write. A
  key's reports are packets**: a write sends one, and those that come wait
  until they are taken, sixteen of them, while the key keeps the rest.
- **The reader's class descriptor goes to the program**, which needs it to
  know what the reader does by itself. The class's one request that a program
  needs, ABORT, names a slot and a message in wValue, so the program gives
  that; the interface's number stays the kernel's to fill in.
- **The files are in a folder of their own, root's alone, one opener at a
  time.** The one service that speaks to cards and keys is given the folder
  and nothing else of `/devices`. No program of a person's gets a file, open
  or not: it asks that service.

## Alternatives

- **hidraw and usbfs, for libfido2 and pcscd as they are.** Both give a
  program any device of the kind, keyboards included, and bring several
  daemons and libraries in C that parse what a stranger's device says.
- **A driver of its own for each.** The transfers, their limits, what
  happens when a program is stopped or a device unplugged, are the same as a
  phone's, and were found out with phones.
- **CCID in the kernel, with a file for each card.** The kernel would parse
  a card's answers and hold PINs, and gain nothing.

## Consequences

- Readers with more than one slot or more than one interface show the
  first interface; the program sees its slots.
- Cards with USB of their own and no reader (ICCD) are not carried.
- Cards and keys need a USB port of an xHCI controller, as phones do. On an
  older controller the log says so.
