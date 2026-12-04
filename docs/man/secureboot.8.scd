secureboot(8) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

secureboot - Secure Boot's keys and state on this machine

# SYNOPSIS

*secureboot status* [*--json*]

*secureboot add-microsoft-2023* [*--yes*]

*secureboot update-dbx* [*--yes*] [_file_]

*secureboot enroll* ...

*secureboot keys create* ...

*secureboot sign* ...

# DESCRIPTION

UEFI Secure Boot makes the firmware start only programs signed by a key
it holds. Dukovo's boot manager, each slot's startup image, the memory
test and Rescue are signed, so a machine starts them with Secure Boot on
in one of two ways: with Dukovo's certificate in the firmware's *db*
variable, or with keys of the owner's own. *secureboot* tells which, and
changes the firmware's variables.

The firmware keeps four key variables: *PK*, the platform key, the owner
of the machine; *KEK*, the keys that may change *db* and *dbx*; *db*, the
certificates and hashes of programs it starts; and *dbx*, those it
refuses, which win over *db*. A firmware with no PK is in _setup mode_
and takes any write; with a PK it is in _user mode_ and takes a change
of KEK, *db* or *dbx* only when a key it holds signed the change. Every
write goes through the kernel's platform capability and is read back
(*radix-platform*(2)).

Only root changes anything; *status* is for anyone. A command that
refuses says why and that nothing was changed.

# COMMANDS

*status*
	Says what the firmware and the kernel say, one line each:

```
Secure Boot: on, user mode (the firmware checks what it starts)
Started by: Dukovo's boot manager, signed by Dukovo Secure Boot signing
Keys: Dukovo's certificate in db; Microsoft's keys kept
  PK:  1 certificate (Dukovo machine key 2026-12-04, made on this machine)
  KEK: Microsoft Corporation KEK CA 2011, Dukovo Secure Boot CA 2026
  db:  Microsoft Windows Production PCA 2011, Dukovo Secure Boot CA 2026
  dbx: 431 hashes, 3 certificates (the revocation list of 2026-09-09)
Microsoft UEFI CA 2023: not in db
Lockdown: on (integrity)
```

	_Secure Boot_ is the firmware's *SecureBoot*, *SetupMode*, *AuditMode*
	and *DeployedMode*. _Started by_ is the boot loader that started the
	system, and for Dukovo's boot manager the certificates that signed
	_/system/boot/dukovo/boot.efi_ with a signature that vouches for it;
	the line says when the file is not there or is not signed. _Keys_ names
	the way the machine starts: *Dukovo's certificate in db*, *the owner's
	own keys* (the certificate in *db* is the one in
	_/system/state/secureboot/db.pem_), *firmware's keys only* (Dukovo
	cannot start with Secure Boot on: *db* lacks its certificate), or
	*setup mode*. Each variable follows with its certificates by common
	name and its entries by type. The date after *dbx* is the newest
	revocation list the release carries whose entries *dbx* holds whole;
	when it holds none, the line says it is older than the newest the
	release carries. _Lockdown_ is the kernel's
	_/kernel/security/lockdown_.

	With *--json*, the same facts as one JSON object with snake_case
	fields (*secure_boot*, *setup_mode*, *keys*, *manager*, *variables*,
	*dbx_list_date*, *lockdown* and the others), for the web console. The
	exit status is 0 whatever it finds.

*add-microsoft-2023*
	Adds Microsoft's 2023 authorities to *db*: Windows UEFI CA 2023,
	Microsoft UEFI CA 2023 and Microsoft Option ROM UEFI CA 2023, those of
	them *db* lacks. The release carries Microsoft's signed updates that add
	them, from Microsoft's secureboot_objects repository at a pinned
	commit, and the command checks each file against the SHA-256 in
	_manifest.json_ before it writes it. Microsoft signs the updates with
	Microsoft Corporation KEK CA 2011, so the command refuses unless *KEK*
	holds that certificate, by name and by the bytes the release carries; the
	firmware does not check the certificate's date. It says what it adds
	and asks, appends each update to *db* with
	*EFI_VARIABLE_APPEND_WRITE* and reads *db* back. Nothing is removed or
	revoked, and the command never runs by itself.

*update-dbx* [_file_]
	Appends a signed revocation list to *dbx*: the release's copy of
	Microsoft's UEFI revocation list for x64, or _file_, one of Dukovo's own
	signed updates (the release carries them in
	_/system/boot/secure-boot/updates/_, whose names start with _dbx-_). It refuses unless
	no program the firmware starts here is named by the list: each boot
	program of every EFI system partition (_EFI/Dukovo/boot.efi_,
	_EFI/BOOT/BOOTX64.EFI_, each slot's _startup.efi_ and _memtest.efi_,
	Rescue's _live.efi_ and its memory test) and the Windows Boot Manager
	(_EFI/Microsoft/Boot/bootmgfw.efi_) where there is one. A list names a
	program by the SHA-256 of its Authenticode hash, or by a certificate
	that signed it; the command lists each program it would stop and
	changes nothing. Otherwise it says what the list adds, asks, appends it
	and reads *dbx* back. It never runs by itself, and a firmware refuses a
	list whose signature no key in *KEK* makes.

*enroll*
	See *ENROLLING*.

*keys create*
	See *ENROLLING*.

*sign*
	See *ENROLLING*.

# ENROLLING

*enroll*
	Puts a machine whose firmware is in setup mode on Dukovo's certificate:
	Dukovo's certificate authority in *db* and *KEK*, Microsoft's
	certificates where the firmware lacks them, Dukovo's copy of the
	revocation list in an empty *dbx*, and last a platform key made on the
	machine, which ends setup mode. Where the firmware is not in setup mode
	it says how to get there in each common maker's menu, and that
	installing with Secure Boot off is fine.

*keys create*
	Makes the owner's own PK, KEK and db keys, with self-signed
	certificates, and keeps them in _/system/state/secureboot/_: the
	certificates as PEM and the private keys encrypted under one
	passphrase.

*sign*
	Adds the owner's *db* signature beside Dukovo's on each boot program of
	every EFI system partition, and verifies each against *db*.

# OPTIONS

*--yes*
	For *add-microsoft-2023* and *update-dbx*: do not ask before writing.

*--json*
	For *status*: JSON.

# EXIT STATUS

0
	It did what was asked, or *status* said what it found, or there was
	nothing to add.

1
	It did not: the firmware refused, a write did not read back, a carried
	file was not the one its manifest lists, a boot program is named by a
	revocation list, the answer to the question was no, or the command line
	was wrong.

# FILES

_/system/boot/secure-boot/microsoft/_
	Microsoft's public certificates, their signed updates of *db* and
	*dbx*, the repository's _License.txt_ (BSD-2-Clause-Patent) and
	_manifest.json_, which names the repository, the commit and each
	file's SHA-256.

_/system/boot/secure-boot/updates/_
	Dukovo's own signed updates of *dbx*.

_/system/boot/secure-boot/dukovo-ca.der_
	Dukovo's certificate authority.

_/system/state/secureboot/db.pem_
	The owner's *db* certificate, which tells *status* the owner's own
	keys are in use.

_/system/boot/dukovo/boot.efi_
	The boot manager of the running release, whose signer *status* names.

_/kernel/security/lockdown_
	The kernel's lockdown: *[none] integrity* is off and *none [integrity]*
	is on (*radix-sysfs*(5)).

# SEE ALSO

*boot-setup*(8), *efiboot*(8), *sysupdate*(8), *dukovo-boot*(7), *radix-platform*(2)
