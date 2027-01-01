tpm(8) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

tpm - show the TPM and what the start measured into it, and clear it

# SYNOPSIS

*tpm* [*--json*]++
*tpm pcrs* [*--json*]++
*tpm log* [*--json*]++
*tpm clear* [*--json*]

# DESCRIPTION

A TPM 2.0 is a chip, or a part of the processor, that keeps keys and
records what a computer started. Dukovo's boot stub measures the startup
files, the kernel's command line and the startup image into its platform
configuration registers, PCRs (*dukovo-start*(5)), and the firmware
measures itself and what it starts. A key sealed to those values is given
out only when the computer starts the same way.

*tpm*
	The TPM's version, maker, firmware and interface, whether a program
	holds it, and whether the start was measured. Every user may run it;
	only root can read the event log and so be told whether the start was
	measured.

*tpm pcrs*
	The 24 registers of the SHA-256 bank, and what each records. Only
	root may run it.

*tpm log*
	Every measurement of the event log in plain words, then, for each
	register the log names, whether the TPM's value is the one the log
	gives. PCR 11 agrees too when it was extended with
	*dukovo:root-open* after the log's last event, as it is as the system
	starts. A register that disagrees was extended with something that
	the log does not hold, or the log was changed. Only root may run it.

*tpm clear*
	Clears the TPM: everything sealed to its keys stops opening for good.
	That includes an encrypted disk that the TPM opens at the start, which
	then needs its passphrase or recovery key, and the keys that other
	systems on the computer keep in the TPM, such as Windows's BitLocker
	keys and PIN. It asks for *clear the TPM* to be typed. Only root may
	run it. After clearing it on a computer whose disk is encrypted, type
	the passphrase at the next start and run *encrypt tpm on*
	(*encrypt*(8)).

# OPTIONS

*--json*
	The answer as one JSON document.

# EXIT STATUS

0 on success, and for *tpm* alone also on a computer with no TPM. 1 on an
error, when *tpm log* finds no event log or a register that disagrees with
it, and when *tpm clear* is not confirmed.

# FILES

_/devices/tpm0_
	The TPM, which one program holds at a time (*radix-tpm*(4)).

_/kernel/tpm/_
	What the kernel says of the TPM, and the event log
	(*radix-sysfs*(5)).

# SEE ALSO

*radix-tpm*(4), *radix-sysfs*(5), *dukovo-start*(5), *encrypt*(8),
*unlock-root*(8), *systools*(1)
