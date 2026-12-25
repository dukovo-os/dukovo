<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1232. Phones and cameras are reached through a driver that only passes packets

- Status: Accepted
- Date: 2026-12-24

## Context

Android phones, iPhones and cameras show their photos over USB with PTP
(ISO 15740), or MTP, which adds to it. Both travel on the still-image
class: a bulk pipe each way for the messages, and an interrupt pipe for
events. Neither shows a disk: the device keeps its filesystem to itself and
answers questions about its files, one at a time.

On Linux these protocols are spoken by libmtp and libgphoto2, in C, over
usbfs, which gives a program the whole device, and gvfs shows what they
find. The protocols are old and wide, every maker breaks them somewhere,
and what a phone sends is chosen by the phone. A program that speaks them
parses what a stranger's device says, and holds a person's photos.

Radix has no way for a program to reach a USB device, and ADR 0146 wants
none that is general.

## Decision

- **The kernel drives the class and nothing above it.** Each still-image
  interface is a file, `/devices/image0` and on. A read is one transfer on
  the bulk pipe from the device and a write is one on the pipe to it, whole
  packets, up to 512 KiB; `control` takes the packets of the interrupt pipe
  and makes the class's requests (radix-image(4)). The kernel does not look
  at a byte of what passes: MTP, PTP, their containers and their errors are
  a program's.
- **It finds the interface as the devices show it.** The class's own numbers
  (6, 1, 1) say it for cameras, iPhones and Android from version 8 on. Older
  Android gives MTP a vendor's class, and only the interface's name, "MTP",
  tells it from others, as libmtp and Windows know it.
- **A program reaches the interface, not the device.** The kernel fills in
  the interface's number in every class request, and there is no way to
  ask anything of the rest of the device: its descriptors, its other
  interfaces, its debugging port.
- **A file is root's alone, and one program at a time has it open.** authd
  opens it for the person at the screen and hands it to that person's
  `phone-files`, which has that device and nothing else: no home, no
  network, no other device. The protocols are parsed there, in Rust, as the
  person and not as root.
- **The person at the screen has the phone until it is unplugged or their
  work on it is done**, as a drive that is plugged in is theirs (ADR 1223).
  authd reads who that is where volumed does.
- **No transfer outlives the call that asked for it.** A read waits as long
  as the phone takes, or as TIME_LIMIT says. When its time is up or a signal
  comes, the kernel stops the transfer on the controller and only then
  returns. The buffers are the kernel's, made at open; if a controller does
  not answer when it is told to stop, they are never given back.
- **A pipe works again after a failure.** The kernel clears a halt before the
  program hears of it. What the protocol then needs, the device's status
  and a cancel, is the program's to ask for.
- **Events are not lost.** The kernel asks the interrupt pipe for a packet
  only while it has room to keep one, sixteen of them, so a phone keeps
  the rest.
- **What was brought in is remembered here, not on the phone.** Photos are
  brought in by a job of the person's file service (ADR 1220), which writes
  each one down once it is whole on this computer, and only then takes it
  from the phone, if that was asked for. A photo is known by its name, its
  size and its day, whichever phone it is on, so a new phone with the old
  one's photos has none that are new.

## Alternatives

- **A general way to a USB device, as usbfs is.** It would run libmtp as it
  is. It also gives whoever holds it the phone's debugging port and its
  tethering, and makes each program a driver.
- **MTP in the kernel, as a filesystem.** The kernel would parse what a
  stranger's phone sends, and MTP is no filesystem: a file cannot be
  written in the middle, or renamed while another is read.
- **libmtp or libgphoto2 in the program.** 200,000 lines of C and tables of
  thousands of devices, to read what a phone says of itself. The part of the
  protocol that shows and moves files is small.

## Consequences

- A camera that speaks something else than PTP, as some action cameras and
  very old ones do, is not reached. Most of them take their card out.
- Phones and cameras need a USB port of an xHCI controller, as USB serial
  ports and network adapters do. Machines from before 2012 have only the
  older ones; the log says so when a phone is plugged in there.
- Remote control of a camera, and changing settings of a phone, would be
  another program on the same file.
