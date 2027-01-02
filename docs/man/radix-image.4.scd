radix-image(4) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

radix-image - the packets of phones and cameras on USB

# DESCRIPTION

Android phones, iPhones and cameras show their photos over USB with the
Picture Transfer Protocol (PTP, ISO 15740) or the Media Transfer Protocol
(MTP), which adds to it. Both travel on USB's still-image class. The Radix
kernel drives that class and passes its packets on: it knows nothing of the
protocols, which *phone-files*(8) speaks (ADR 1232).

The kernel logs one line for each phone or camera that is plugged in, after
the line that names it:

```
USB: 1-3: Pixel 9 (18d1:4ee1, Google), camera, high speed
USB: 1-3: interface 0: a phone or camera, /devices/image0
```

It takes an interface of the class (6, subclass 1, protocol 1), and one of
a vendor's class whose name is *MTP*, as Android up to version 7 has. A
device on a USB 2 or USB 1.1 controller (EHCI, OHCI or UHCI) is named in
the log and not carried yet.

# THE DEVICE

_/devices/image0_ and on (_/dev/image0_ through the link) are root's alone
(mode 0600). One program at a time has one open: another open fails with
*EBUSY*. The number is the first that is free, and goes with the device.

*read*(2)
	Makes one transfer from the device and waits for it. It ends at a
	packet of the device's that is not full, or once the buffer is; a
	longer one goes on with the next read. Only whole packets are asked
	for: a buffer shorter than one fails with *EINVAL*, and at most 524288
	bytes come at once. A read of 0 bytes is an empty packet, not the
	file's end.

*write*(2)
	Makes one transfer to the device, of at most 524288 bytes. The device
	takes a packet that is not full as the end of what it is sent, so
	each piece of a message but the last must be a multiple of the packet
	size, which *RADIX_STILL_IMAGE_ABOUT* gives.

*poll*(2)
	Finds the file readable while an event waits, and in error once the
	device is unplugged. It says nothing of what a *read*(2) would find,
	since the device sends only what it is asked for.

The rest goes by *ioctl*(2), with the requests of _radix/still_image.h_, on
a description that is open to write:

*RADIX_STILL_IMAGE_ABOUT*
	Fills in a *struct radix_still_image_about*: the maker's and the device's USB
	numbers, and the bytes of a full packet from the device, to it, and
	of its events, 0 for a device that tells of none.

*RADIX_STILL_IMAGE_TAKE_EVENT*
	Takes the oldest packet of the interrupt pipe that waits, and returns
	its length. It fails with *EAGAIN* when none waits, and with
	*EMSGSIZE*, leaving it, when the buffer is too small. An event longer
	than a packet is several, in order. The kernel keeps 16 and asks the
	device for no more until one is taken, so none is lost.

*RADIX_STILL_IMAGE_TIME_LIMIT*
	Has each transfer from now on fail with *ETIMEDOUT* after as many
	milliseconds as the argument says; 0, as at first, for no limit.

*RADIX_STILL_IMAGE_END_TRANSFER*
	Sends an empty packet, which ends a message whose length is a multiple
	of the packet size.

*RADIX_STILL_IMAGE_SEND_REQUEST*, *RADIX_STILL_IMAGE_RECEIVE_REQUEST*
	Makes the class's request whose number (bRequest) the argument is,
	with up to 256 bytes to the device or from it: Cancel, Get Extended
	Event Data, Device Reset and Get Device Status. The kernel fills in
	the interface's number, so nothing else of the device is reached.

*RADIX_STILL_IMAGE_CLEAR_PIPES*
	Clears both bulk pipes' halts, on both sides.

# ERRORS

A transfer that fails brings nothing, whatever had moved, and the pipe works
again at once.

*EPIPE*
	The device refused it (a stall). What it says of itself is then in
	its status, by the class's request Get Device Status.

*ETIMEDOUT*
	The time that *RADIX_STILL_IMAGE_TIME_LIMIT* set was up. The transfer was
	stopped.

*EINTR*
	A signal came. The transfer was stopped.

*EBUSY*
	Another thread's transfer or request goes on, or, from *open*(2),
	another program has the file open.

*EIO*
	The device or its controller did not answer properly.

*ENXIO*
	The device was unplugged.

# SEE ALSO

*phone-files*(8), *radix-files*(7), *radix-keys*(4), *lsusb*(1)
