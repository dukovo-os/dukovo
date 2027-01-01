tpm(8) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

tpm - show the TPM, seal the secrets on the disk, and clear it

# SYNOPSIS

*tpm* [*--json*]++
*tpm pcrs* [*--json*]++
*tpm log* [*--json*]++
*tpm clear* [*--json*]++
*tpm secrets* [*status*] [*--json*]++
*tpm secrets on* [*--yes*]++
*tpm secrets off* [*--yes*] [*--forget*]++
*tpm secrets open*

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

# SEALED SECRETS

The secrets of services (*service*(8)) and the keys of backups
(*backup*(8)) are files that only root reads. The TPM can seal them, so
that a disk that was taken out, sold or thrown away does not hold them.
Each file is then encrypted where it is, and its plain copy is in memory,
under _/system/live/secrets_. The service *secrets* opens them as the
system starts, before the services that read them.

The TPM asks for no state of the start, so updates and Secure Boot changes
lose nothing. For the same reason, somebody who starts another system on
the computer can still open them: only an encrypted disk keeps that out
(*encrypt*(8)). On a computer whose system disk is encrypted, the secrets
are encrypted already and are not sealed.

Plain copies from before they were sealed stay on the disk, in its
snapshots and in its free space. Change afterwards the secrets that matter
most.

If the TPM is cleared or changed, or the disk is moved to another
computer, the sealed secrets are lost and have to be set again. The
recovery key of each backup destination still reads its backups. A backup
of /system holds the sealed files.

*tpm secrets status*
	Whether they are sealed, whether the TPM has opened them, why they
	cannot be sealed on this computer, and the files.

*tpm secrets on*
	Seals them, after saying what that loses in which case and asking.
	It also says when the previous version of the system cannot read
	sealed secrets. Secrets set later are sealed as they are set.
	Services read their secrets when they start, so restart those that
	have secrets.

*tpm secrets off*
	Keeps them as plain files again. When the TPM does not open them, it
	offers to remove the sealed files, which nothing can read again.
	*--yes* alone never removes them: *--forget* does.

*tpm secrets open*
	What the service *secrets* runs. It does nothing while they are not
	sealed.

All of them need root. With *--json*, *status* gives the members
*sealed*, *locked* (sealed and not opened), *why_not* (or null) and
*files*.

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

_/system/state/secrets/key_
	The key of the sealed files, sealed by the TPM.

_/system/live/secrets/_
	The plain copies while the secrets are sealed, in memory.

_/kernel/tpm/_
	What the kernel says of the TPM, and the event log
	(*radix-sysfs*(5)).

# SEE ALSO

*radix-tpm*(4), *radix-sysfs*(5), *dukovo-start*(5), *encrypt*(8),
*service*(8), *backup*(8),
*unlock-root*(8), *systools*(1)
