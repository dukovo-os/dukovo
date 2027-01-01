radix-keys(4) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

radix-keys - the packets of smart card readers and security keys on USB

# DESCRIPTION

A smart card reader has a USB interface of its own class (CCID), and a
security key a HID interface for FIDO's messages (CTAP). Many keys have both,
and a keyboard beside them. The Radix kernel passes their packets on, as it
does those of phones (*radix-image*(4)), and knows nothing of what they hold:
neither the protocols nor a PIN (ADR 0988).

The kernel logs one line for each interface, after the line that names the
device:

```
USB: 1-4: YubiKey OTP+FIDO+CCID (1050:0407, Yubico), keyboard and HID and smart card reader, full speed
USB: 1-4: interface 1: a security key, /devices/keys/fido0
USB: 1-4: interface 2: a smart card reader, /devices/keys/card0
```

It takes the first interface of a device that is of class 11 with protocol
0, and the first whose report descriptor says that it is an authenticator of
FIDO's usage page (0xF1D0). What a security key's interface sends is never
read as input. A device on a USB 2 or USB 1.1 controller (EHCI, OHCI or UHCI)
is named in the log and not carried yet.

# THE DEVICES

_/devices/keys/card0_ and _/devices/keys/fido0_ and on are root's alone (mode
0600). One program at a time has one open: another open fails with *EBUSY*.
The number is the first that is free, and goes with the device. A poll of
_/kernel/device_changes_ tells of those that come and go.

They take the calls of *radix-image*(4), with its *ioctl*(2) requests and
errors, and this that differs:

## A smart card reader

*read*(2), *write*(2)
	Make one transfer each, of at most 20480 bytes: a message of the class
	is one, and so is its answer. A longer one goes in pieces, as there.
	*RADIX_STILL_IMAGE_TIME_LIMIT* bounds how long a read waits for the
	card.

*RADIX_STILL_IMAGE_TAKE_EVENT*
	Takes a packet of the interrupt pipe, which tells of a card put in or
	taken out. A reader whose card never leaves it may have none.

*RADIX_STILL_IMAGE_CLASS_DESCRIPTOR*
	Copies the 54 bytes of the reader's class descriptor, and returns
	their number: what the reader does by itself, and how long its messages
	may be. A smaller buffer fails with *EINVAL*.

*RADIX_STILL_IMAGE_SEND_REQUEST*
	Makes a request of the class. Its number is the low 8 bits of the
	argument, and its wValue the 16 bits above: for ABORT (1), the slot and
	the message's number.

## A security key

*write*(2)
	Sends one report. It must be as long as the reports are, which
	*RADIX_STILL_IMAGE_ABOUT* gives as the packet size to the device, 64
	bytes for most; another length fails with *EINVAL*.

*RADIX_STILL_IMAGE_TAKE_EVENT*
	Takes the oldest report that came, or fails with *EAGAIN*. *poll*(2)
	waits for one. The kernel keeps 16 and asks the key for no more until
	one is taken, so none is lost while the file is open. Those that come
	while nobody has it open are dropped.

*read*(2), and the requests for an empty packet and of the class, fail with
*EINVAL*.

# SEE ALSO

*radix-image*(4), *radix-files*(7), *lsusb*(1)
