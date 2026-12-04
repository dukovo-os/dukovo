secureboot(8) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

secureboot - Secure Boot's keys and state on this machine

# SYNOPSIS

*secureboot status* [*--json*]

*secureboot add-microsoft-2023* [*--yes*]

*secureboot update-dbx* [*--yes*] [_file_]

*secureboot enroll dukovo* [*--microsoft* | *--no-microsoft*] [*--yes*]

*secureboot enroll file* _cert_ [*--microsoft* | *--no-microsoft*] [*--yes*]

*secureboot enroll own* [*--keep-microsoft*] [*--keep-dukovo*] [*--yes*] [*--passphrase-file* _file_]

*secureboot keys create* [*--passphrase-file* _file_]

*secureboot sign* [*--passphrase-file* _file_]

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
	system, and for Dukovo's boot manager the certificates that signed it
	with a signature that vouches for it: for root, the copy on the EFI
	system partition that the firmware starts, which carries the owner's
	signature once *sign* added it; for anyone else, the release's copy,
	_/system/boot/dukovo/boot.efi_. The line says when the file is not
	there or is not signed. _Keys_ names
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

*enroll dukovo*, *enroll file*, *enroll own*
	See *ENROLLING*.

*keys create*
	See *OWN KEYS*.

*sign*
	See *OWN KEYS*.

# ENROLLING

*enroll* puts a machine whose firmware is in setup mode on a way of
starting Dukovo with Secure Boot on. Only root runs it. It never writes
unless the firmware is in setup mode: in user mode, in audit mode, or on
a machine that did not start through UEFI it says why and that nothing
was changed, and in user mode it also says how to put the firmware in
setup mode in each common maker's menu (Dell, Lenovo, HP) and that
installing and running Dukovo with Secure Boot off is fine.

*enroll dukovo*
	Enrolls Dukovo's certificate authority, which the release carries in
	_/system/boot/secure-boot/dukovo-ca.der_. A build that carries none
	says so and changes nothing.

*enroll file* _cert_
	The same with the certificate in _cert_ (DER or PEM) in place of
	Dukovo's, for an owner who signs boot programs with a company's
	authority elsewhere.

*enroll own*
	Enrolls the owner's own keys, which *keys create* made. See *OWN KEYS*.

Each way works in the same order:

. It reads the firmware's *db*. If it holds no certificate that starts
  other systems' loaders and graphics cards' option ROMs (Microsoft
  Corporation UEFI CA 2011 or Microsoft UEFI CA 2023), or none that
  starts Windows (Microsoft Windows Production PCA 2011 or Windows UEFI
  CA 2023), as a firmware whose keys were all deleted does not, it says
  which and that without them graphics cards' option ROMs and Windows may
  not start, and asks "Add Microsoft's certificates too?", whose default
  answer is yes. The certificates are the ones the release carries
  (_microsoft/_); a system that carries none says so and goes on without.
. It takes the newest revocation list the release carries for *dbx* and
  checks it against the boot programs of every EFI system partition, as
  *update-dbx* does. A list that would stop one of them is left out, with
  the reason and that *secureboot update-dbx* applies it once those files
  are replaced; so is a list that cannot be checked. A *dbx* that holds
  something already is not written.
. It says what it will write, in order, naming each certificate, and asks
  "Write them?". The answer no changes nothing.
. It writes *db*, then *KEK*, then *dbx*, then *PK*, reading each back.
  *db*, *KEK* and *dbx* are written as appends, which keep what the
  firmware holds, and skip each certificate it holds already. *PK* is
  last because writing it ends setup mode: after it, the others would
  need a signature. For *enroll dukovo* and *enroll file* it is a new
  key made on this machine, whose private half is dropped, so that nobody
  holds this machine's PK; the firmware's own menu takes it away when the
  owner wants to.
. It says to restart, and to turn Secure Boot on in the firmware's menu if
  it is off. Most firmware turns it on when *PK* is set.

A write that does not take stops the enrollment, names the variables
written before it, and leaves the firmware in setup mode with them:
*status* shows what it holds, and enrolling again skips what is there and
completes it.

# OWN KEYS

A machine can start with keys of the owner's own, which no one else
holds, in place of Dukovo's certificate. The three commands below are run
in this order: *keys create*, *sign*, then, with the firmware in setup
mode, *enroll own*.

*keys create*
	Makes three RSA-2048 keys: PK and KEK (for writes of the firmware's key
	variables) and db (for boot programs), each with a self-signed
	certificate named _host_ *Secure Boot PK*, *KEK* or *db* _date_, the
	host name cut where a long one needs it. It refuses, naming the
	folder, when _/system/state/secureboot/_ holds any of the files below:
	it never overwrites a key. It asks a passphrase twice with the echo
	off, and refuses an empty one or two that differ. Each key is
	encrypted with the *age* format under the passphrase, at a cost that
	takes 256 MiB of memory and about half a second to make and to open. It makes the folder
	readable by root alone if it is not there, and writes each file whole or
	not at all, taking away what it wrote if one fails. It prints the paths,
	and that *sign* and *enroll own* ask for the passphrase.

*sign*
	Asks the passphrase once and opens the db key; a wrong passphrase is
	told and nothing is changed. For each EFI system partition it reads the
	boot programs (_EFI/Dukovo/boot.efi_, _EFI/BOOT/BOOTX64.EFI_, each
	slot's _startup.efi_ and _memtest.efi_, Rescue's _live.efi_ and its
	memory test); the Windows Boot Manager is never touched. A program
	that a signature of the owner's db key vouches for already is skipped.
	To any other it adds the owner's signature beside those it has, never
	removing one, so that Dukovo's signature still starts it if db holds
	Dukovo's certificate. Each file is written beside the old one under a
	name ending _.NEW_, read back, and the old one removed and the new one
	renamed, so that the firmware has a whole file at every moment; then
	the file is read again and checked against the owner's db certificate.
	_EFI/BOOT/BOOTX64.EFI_ is signed only when it is Dukovo's boot manager,
	the same file as _EFI/Dukovo/boot.efi_ without its signatures; another
	loader there (GRUB, Windows, one the owner put) is left alone and named.
	One line is said for each file: signed, already signed, left alone and
	why, or that it cannot be signed. A boot program whose headers do not
	read is damaged and cannot be signed: the others are still signed, and
	*sign* then fails naming it, since a machine whose db holds only the
	owner's certificate would not start it. Repair startup, on the install
	stick's menu, writes the boot manager and the slots' startup files
	again. A failure stops at that file and says which files were signed
	before it; running *sign* again completes the rest.

	On a machine whose db holds the owner's certificate without Dukovo's,
	an update, a newer boot manager and a newer Rescue wait for the
	owner's signature (*sysupdate*(8) says which). *sign* finishes them in
	this order: it writes the Rescue that waited, signs every boot program
	as above while no update or Rescue write may change the partitions,
	signs the boot manager that waited and writes it, and last offers the
	update that waited, which the next start tries. Each says a line. A
	failure stops there; what did not finish still waits, and running
	*sign* again finishes it. A Rescue that cannot be written, as when its
	signed metadata must come from the update server and the server does
	not answer, is said and stops nothing: the Rescue there, which the
	owner signed, stays and starts, and it still waits for the next *sign*.

*enroll own* [*--keep-microsoft*] [*--keep-dukovo*]
	Asks the passphrase once and opens the PK and KEK keys. It refuses
	unless every program *sign* signs verifies against the owner's db
	certificate, with "run *secureboot sign* first" and the first file that
	does not. Then *db* is the owner's certificate, with Dukovo's authority
	too under *--keep-dukovo* and Microsoft's db certificates under
	*--keep-microsoft*; *KEK* is the owner's KEK, with Microsoft's KEKs
	under *--keep-microsoft*; *PK* is the owner's PK. Without
	*--keep-microsoft*, *db* and *KEK* are written whole, holding the
	owner's certificates alone, and what the firmware came with is taken
	out: graphics cards' option ROMs and Windows will not start, which the
	command says. The writes are signed as a firmware that checks them in
	setup mode wants: *db* and *dbx* by the owner's KEK, *KEK* by the owner's
	PK, and *PK* by itself. *dbx* is handled, and the question asked, as in
	*ENROLLING*. After the writes took it leaves the note _own_ in
	_/system/state/secureboot/_, which says whether Dukovo's certificate
	stayed in db.

With own keys and without *--keep-dukovo*, Dukovo's signature alone no
longer starts anything, so a system update that *sysupdate*(8) stages is
staged but not offered at the next start until *secureboot sign* has
signed it; *sysupdate status* and a notification say so. *--keep-dukovo*
is recommended for a machine that takes automatic updates: Dukovo's
signature still starts what it signs, and an update needs nothing more.

# OPTIONS

*--yes*
	For *add-microsoft-2023* and *update-dbx*: do not ask before writing.
	For *enroll*: take the default of each question, which is to add
	Microsoft's certificates where the firmware lacks them, and do not ask
	"Write them?".

*--microsoft*, *--no-microsoft*
	For *enroll dukovo* and *enroll file*: add Microsoft's certificates, or
	leave them out, without asking. They may not be given together.

*--keep-microsoft*
	For *enroll own*: keep what the firmware holds in *db* and *KEK*, and add
	Microsoft's certificates the release carries.

*--keep-dukovo*
	For *enroll own*: keep Dukovo's certificate authority in *db*.

*--passphrase-file* _file_
	For *keys create*, *sign* and *enroll own*: read the passphrase from the
	first line of _file_, without its newline, in place of asking, and do not
	ask twice. It is meant for tests and automation that have no terminal.
	It is refused, and nothing is changed, unless the file is owned by root
	and neither its group nor others may read or write it (mode 0600 or
	0400): a passphrase anyone can read protects nothing.

*--json*
	For *status*: JSON.

# EXIT STATUS

0
	It did what was asked, or *status* said what it found, or there was
	nothing to add.

1
	It did not: the firmware refused, a write did not read back, a carried
	file was not the one its manifest lists, a boot program is named by a
	revocation list, a key was not enrolled for lack of a signed program, the
	passphrase was wrong, the answer to the question was no, or the command
	line was wrong.

# FILES

_/system/boot/secure-boot/microsoft/_
	Microsoft's public certificates, their signed updates of *db* and
	*dbx*, the repository's _License.txt_ (BSD-2-Clause-Patent) and
	_manifest.json_, which names the repository, the commit and each
	file's SHA-256.

_/system/boot/secure-boot/updates/_
	Dukovo's own signed updates of *dbx*.

_/system/boot/secure-boot/dukovo-ca.der_
	Dukovo's certificate authority, which *enroll dukovo* writes to the
	firmware.

_/system/state/secureboot/_
	The owner's own keys, readable by root alone: _pk.pem_, _kek.pem_ and
	_db.pem_, their certificates in PEM, and _pk.key.age_, _kek.key.age_
	and _db.key.age_, each private key (PKCS #8) encrypted with *age*'s
	passphrase recipient, in a file of mode 0600; and _own_, the note
	*enroll own* leaves, which says _keep-dukovo_ or _alone_. _db.pem_ also
	tells *status* the owner's own keys are in use.

_/system/boot/dukovo/boot.efi_
	The boot manager of the running release, whose signer *status* names.

_/kernel/security/lockdown_
	The kernel's lockdown: *[none] integrity* is off and *none [integrity]*
	is on (*radix-sysfs*(5)).

# SEE ALSO

*boot-setup*(8), *efiboot*(8), *sysupdate*(8), *dukovo-boot*(7), *radix-platform*(2)
