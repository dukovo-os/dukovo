dukovo-start(5) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

dukovo-start - the startup image, the start request and the startup files

# DESCRIPTION

Under UEFI, Dukovo's boot manager starts a system by loading a small
program from the EFI system partition, the *startup image*, and telling
it what to start in a *start request* (ADRs 0960 and 0961). This page is
the format of both, of the files beside them, and of the folders they are
in. The formats are promises of the system: a newer boot manager starts
an older image and an older one a newer image, because each ignores keys
it does not know and refuses a format number it does not know.
*dukovo-boot*(7) says how the boot goes as a whole, and *boot-setup*(8)
and *sysupdate*(8) write the files.

# THE STARTUP IMAGE

A startup image is a PE32+ EFI application, the boot stub, with four
sections added by *ob*: _.about_, _.flags_, _.modules_ and _.sbat_. Each
added section is read only data, never writable or executable. The image
holds no kernel and no archive: it names them by SHA-256, and the stub
reads them from beside it, checking each as it reads and stopping the
start with the file's name and *missing* or *damaged* when one is not the
file named. The stub loads Radix through its Multiboot2 entry, with the
boot information GRUB gives it, and adds *loader=dukovo* and
*image=*_version_ to the kernel's command line (*dukovo-boot*(7)).

_.about_
	Text, one *key=value* line each:

	*format=1*
		The format of this section. A reader refuses any other
		number.

	*kind=*_kind_
		What the image starts: *slot*, a system of an installed
		machine; *live*, the live system of Rescue, an install stick
		or a DVD; or *tests*, a boot test's image.

	*name=*_name_
		The system's name, as the menu names it ("Dukovo Server").

	*version=*_version_
		The system's version. The boot manager's titles and the
		kernel's *image=* word take it from here.

	*date=*_YYYY-MM-DD_
		The release's date, which the menu shows beside the previous
		version ("Dec 20").

	A key that is not listed is kept and ignored.

_.flags_
	The kernel words the image always starts with, on one line. A
	slot's is empty in a release; a live image's is *live*; a test
	image's is the words the image was built with.

_.modules_
	The kernel and the modules, one line each. The kernel comes first,
	and there are at most 8 modules, loaded in this order:

	```
	kernel <sha256> <name>
	module <word> <sha256> <name>
	```

	_sha256_ is 64 lowercase hex digits. _word_ is what the kernel
	finds the module by on its Multiboot2 command line, 1 to 16 of *a*
	to *z*, *0* to *9* and *-*; the words are *bootfs*, the startup
	archive or the live system's, *usertests* and *microcode*. _name_
	is the file's path from the folder the image is in, with */*
	between parts, of at most 128 bytes, each part of letters, digits,
	dots, underscores and hyphens, with no empty part, no *.* or *..*
	part and no leading */*. The three kinds of image:

	*slot*
		*kernel* is _radix_ and *module bootfs* is _archive_, both in
		the slot's folder.

	*live*
		*kernel* is _radix_ and *module bootfs* is the live system's
		archive, beside the image on a stick or a DVD. Rescue's
		image names its archive _system_, which is not beside it:
		the request gives its path.

	*tests*
		*kernel* is _radix_, with the modules the test needs.

_.sbat_
	Two lines of shim's SBAT format, comma-separated with six fields: the
	header *sbat,1,SBAT Version,...*, and the stub's own entry,
	*dukovo-stub,*_generation_*,Dukovo,dukovo-stub,*_version_*,https://dukovo.org*.
	The generation is a whole number that *ob* writes, from
	*STUB_SBAT_GENERATION* in its source, which is 1; a release raises it
	when a flaw in the stub means that no image made before it should
	start again (ADR 0969). A line of another length, a generation that is
	not a whole number or a first line that is not the header makes the
	section unreadable; when several lines name the stub, the lowest
	generation counts.

	The boot manager reads the section before it starts a startup image,
	whether a slot's, Rescue's or a test image's, and refuses an image
	whose generation is below the machine's level (see *VARIABLES*), as a
	start that did not happen, with the reason *revoked: this version's
	startup image has a known flaw* on the could-not-start screen; the usual
	fall-back follows. An image with no readable _.sbat_ or no
	*dukovo-stub* line is refused while Secure Boot is on, with the reason
	*refused: this startup image's .sbat section cannot be read, which
	Secure Boot needs*, and started otherwise. A boot manager that cannot
	read *SecureBoot* takes it as on. The memory test and the Windows Boot
	Manager are not startup images, and the check does not read them.

	The firmware checks an image's signature before any of this
	(*dukovo-boot*(7), *SECURE BOOT*): the section says how old the stub
	is, and the signature that it is Dukovo's.

# THE START REQUEST

The boot manager starts the image with the firmware's *LoadImage* and
*StartImage*, and gives it the request in the child's load options:
UTF-16LE text, one *key=value* line each, separated by line feeds, the
first line *dukovo-start=1*. The length is the load options' size, and
trailing NULs are dropped, as a firmware shell's command line has one.

Load options that do not begin with that line are no request: none at
all, a firmware shell's command line, a boot entry's own data. The stub
then starts the kernel with the image's own flags alone, as a person
starts it by hand, and writes any failure to the console too. A request
that has another format number, or a line with no *=*, is refused, and
the stub does not start with words it cannot read.

*dukovo-start=1*
	The format. It is the first line.

*before=*_words_
	Kernel words before the image's flags. The stub adds
	*loader=dukovo* and *image=*_version_ after them.

*after=*_words_
	Kernel words after the image's flags. They may hold a lone *--*,
	after which the kernel's words are a program's arguments.

*image-flags=no*
	Leave the image's _.flags_ out of the command line. A try of
	*changes bisect* starts so (*changes*(1)).

*file.*_word_*=*_path_
	Read the module _word_, or the kernel for *file.kernel*, from
	_path_ and not from beside the image. _path_ is from the
	partition's root, with *\\* between parts. The hash still comes
	from _.modules_. Rescue's archive is given this way:
	*file.bootfs=\\boot\\rescue\\system*.

*microcode=*_path_
	An unsigned microcode module, loaded after the image's modules as
	the module *microcode*. The processor checks the vendor's own
	signature on every update, so the image names no hash for it. A
	slot's is its folder's _microcode_, the firmware set's.

*manager=*_version_
	The boot manager's version. A start with no request has none.

A key that is not listed is ignored. The kernel's command line is *before*,
then *loader=dukovo* and *image=*_version_, then the image's flags
(unless *image-flags=no*), then *after*, joined by single spaces with the
empty parts left out. For the starts the boot manager makes:

*A slot*
	*before* is the entry's own word if it has one (*fallback=*_slot_,
	*startup-trouble*, *essentials*, *no-desktop* or
	*firmware-from=*_slot_), then *root=UUID=*_uuid_, *slot=*_a_ or
	*slot=*_b_, *panic=10*, *quiet* when the startup screen shows, and the
	serial console's flag. *after* is the machine's own flags.

*A try of changes bisect*
	*before* is *trial=*_number_, *root=UUID=*_uuid_, *slot=*_slot_,
	*panic=10* and the try's options, with *image-flags=no* and no
	*after*.

*Rescue*
	*after* is *rescue=*_uuid_, the serial console's flag and the
	machine's flags, on the live image's own flags.

*The install stick*
	*after* is the entry's words, *console-sign-in=off* and the flags
	*ob* gave the image.

# THE EFI SYSTEM PARTITION

On an installed system:

_EFI/Dukovo/boot.efi_
	The boot manager, which the firmware's entry "Dukovo" starts.

_EFI/BOOT/BOOTX64.EFI_
	The same boot manager, at the path firmware starts a disk by when it
	has no entry of its own. Until a machine moves from GRUB, it is
	GRUB's (*sysupdate*(8)).

_EFI/Dukovo/a/_, _EFI/Dukovo/b/_
	A slot's startup files. _startup.efi_ is its startup image; _radix_
	and _archive_ are the kernel and the startup archive it names;
	_memtest.efi_ is memtest86+, where the slot has it; and
	_firmware.env_ and _microcode_ are there when the slot names a
	firmware set and the set has CPU microcode, _firmware.env_ giving
	the set's name for the menu's titles. The stage writes a slot's
	folder before the slot state names the slot, and reads each file
	back (*sysupdate*(8)).

_boot/grub/start.env_
	The machine's start settings, below.

_EFI/Dukovo/speech-HASH.dat_
	The boot menu's recorded voice, a file the boot manager reads as data
	when speech is turned on (*dukovo-boot*(7)). HASH is the first 16
	hexadecimal digits of the file's SHA-256, which the boot manager was
	built with: it reads only the file of that name, and only if the whole
	file has that hash, so a boot manager finds its own file beside an
	older or newer boot manager's. Whatever writes the boot manager writes
	this file first, and afterwards removes speech files that no boot
	manager on the partition names (*boot-setup*(8), *sysupdate*(8)). An
	install stick, a DVD and a boot test's image hold it in the same
	folder.

_boot/grub/state1_, _boot/grub/state2_
	The slot state, two checked copies (*sysupdate*(8)).

_boot/grub/trial_, _boot/grub/rescue.env_, _boot/grub/grubenv_, _boot/grub/serial.env_
	The try of *changes bisect*, Rescue's count of starts not seen
	through, the entry chosen last (*dukovo* or *windows*) and the
	serial console's settings (*serial*(8)). GRUB's own files in the
	same folder are for a BIOS machine's GRUB.

_boot/grub/once_
	One start's choice, below.

_boot/rescue/_
	Rescue: _startup/live.efi_, _startup/radix_, _startup/memtest_ and
	_system_ (*dukovo-rescue*(8)). While a new copy is switched in, the
	old one is _boot/rescue.old_.

All of the _boot/grub_ files except those that GRUB alone reads are
GRUB environment blocks: 1024 bytes, a first line *# GRUB Environment
Block*, a line *name=value* for each variable, and *#* to the end. The
boot manager reads them with the partition's own sectors and writes them
in place, through the firmware's Block I/O, never through the firmware's
file system: the file must already be there at its full size. A block that
is torn or not GRUB's is read as missing.

An install stick, a DVD or a boot test's image holds the boot manager at
_EFI/BOOT/BOOTX64.EFI_, the startup image as _boot/live.efi_ or
_boot/tests.efi_ beside _boot/radix_ and its modules, and _boot/grub/start.env_.

# start.env

The machine's start settings, in _boot/grub/start.env_. Written whole by
*boot-setup*(8) *settings* on an installed system and by *ob* on an image.
A block that is missing, is not GRUB's or holds a value that cannot be
used shows the menu with Rescue chosen and the line *This computer's
start settings are missing: Repair startup on an install stick puts them
back*.

*start_kind*
	*installed*, *live* or *tests*: what the partition starts. An
	installed system's partition holds the slot folders; a live or tests
	partition holds _boot/live.efi_ or _boot/tests.efi_.

*start_root*
	The root's Btrfs UUID. Required when the kind is *installed*.

*start_console*
	The serial console's kernel flag with the space before it, such as
	*" console=ttyS0"*, or empty. A _serial.env_ that is there wins.

*start_cmdline*
	The machine's own kernel flags.

*start_timeout*
	The seconds the menu waits, 0 to 3600. 0 starts at once, with no
	hidden second.

*start_default*
	On a stick: *install* (the default) or *try*, the entry that starts
	when nobody chooses.

*start_speech*
	*on* for a menu that speaks from the start, with no key pressed, and
	always shows, whatever the timeout (*dukovo-boot*(7), *Speech in the
	boot menu*). Absent, or any other value, is off. Ctrl+Alt+S in the
	menu of an installed system writes or removes it in place, and
	*boot-setup settings --speech on* or *off* does the same from the
	system (*boot-setup*(8)), which keeps what the block holds when it is
	not given *--speech*. A stick's block may hold it, and its menu then
	speaks, but the menu never writes it there.

*start_extra1_title* to *start_extra4_title*, *start_extra1_flags* to *start_extra4_flags*
	On a test image: up to four more entries of the menu, each a title
	and the kernel words it adds after the image's flags. The disk
	check's.

# once

_boot/grub/once_ holds one start's choice, for *reboot --into*
(*reboot*(8)). It has two variables:

*once_entry*
	*previous*, *rescue* or *windows*, or empty. A word the boot manager
	does not know is no choice.

*once_serial*
	A count of the choices the system has written, so that the log can
	tell an old block from a new one. The boot manager reads only
	*once_entry*.

The system writes it in place just before it asks Spark to restart. The
boot manager writes it back empty and flushes it before it acts on the
choice, so a choice that fails to start is never made again at the next
power-on. If it cannot write the block back, it does not take the choice
and shows the line *The start chosen by reboot --into is not taken: it
could not be cleared.*

# VARIABLES

The boot manager sets two volatile UEFI variables under Dukovo's vendor
GUID, *96c96c7b-f041-4575-9b13-5ab2e0f528ae*, just before it starts an
image. Each is 8 bytes, a little-endian number of microseconds, and
neither outlives the boot. *startup*(8) reads them.

*StartMenuWaitUSec*
	How long the menu waited for a key or its countdown, the hidden
	second included.

*StartLoaderUSec*
	The rest of the boot manager's own time before the start.

The boot manager also keeps one persistent variable under the same GUID,
which only boot services can read and write, so that no program that runs
afterward can lower it:

*SbatLevel*
	The lowest generation of a startup image's _.sbat_ *dukovo-stub* line
	that the machine starts, 4 bytes, a little-endian number. The boot
	manager starts an image only at or above the higher of this variable
	and the generation it was built with, and raises the variable to its
	own generation, before it starts anything, when that is higher. A
	boot manager that is older than another that ran on the machine thus
	refuses what the newer one refused. The variable's attributes are
	non-volatile and boot services' access, so after the boot manager no
	program can read or change it, and the kernel's platform capability
	does not write it (*radix-platform*(2)); the firmware's own menu can
	still clear it, as it can any variable. A boot manager that cannot read the variable, or write
	it, takes its own generation as the level.

# MEASUREMENTS

On a computer with a TPM 2.0 the boot stub measures what it starts into
the TPM's platform configuration registers (PCRs), before it leaves the
firmware's boot services (ADR 0973). What is sealed in the TPM to these
values opens only while they come out the same, so what goes into each
is a promise of the system. Each measurement is a TCG event of type
*EV_IPL* in the firmware's log; *tpm*(8) shows it.

*PCR 9*
	Each file the stub loads from beside the image, in this order: the
	kernel, the modules, the microcode. The digest is of the file's
	bytes; the event's data is its path.

*PCR 8*
	The kernel's whole command line. The digest is of the line; the
	event's data is the line.

*An encrypted system disk* (*encrypt*(8)) that the TPM opens is sealed to
PCRs 4, 7 and 11 as they will be for each slot's startup files: PCR 4 holds
the boot manager and the startup image, PCR 7 the Secure Boot keys and
lists. *unlock-root*(8) reads the secret before Spark extends
*dukovo:root-open*. A change of any of them, or an odd word on the kernel's
line, and the start asks for the passphrase.

*PCR 11*
	The image's _.about_, _.flags_, _.modules_ and _.sbat_ sections, then
	*words*, one event each. A digest is of the name, a zero byte and
	the bytes; the event's data is the name. *words* is the words of the
	start request that are not ordinary, joined by single spaces, and is
	measured when there are none too.

Every event's data ends with a zero byte. The digests of PCR 9 and PCR 8
do not include it.

The ordinary words of a request are *fallback=a* and *b*, *essentials*,
*no-desktop*, *firmware-from=a* and *b*, *root=UUID=*_uuid_, *slot=a* and
*b*, *panic=10*, *quiet* and *console=tty*_name_ (letters, digits and
commas). Each but *console=* is ordinary only the first time it is given.
Every other word is measured: among them *startup-trouble*, whose menu
resets a password, and any flag from the files of the EFI system partition
or the menu's editor, which anyone with the disk can write. A request with
*image-flags=no* is measured as if *image-flags=no* were its first odd
word, because the image's own flags are in the register whether they were
used or not.

As the system starts, before it mounts any disk, *spark*(8) extends
*dukovo:root-open* into PCR 11 after these, so that a secret sealed to the
stub's value is no longer given out.

The stub gives the kernel a copy of the firmware's event log, with the
events of leaving the boot services appended, as the module *tpm-log*,
which the kernel shows in _/kernel/tpm/event-log_. A firmware with no TPM
measures nothing. A measurement that fails is said on the console and
the start goes on.

# SEE ALSO

*dukovo-boot*(7), *boot-setup*(8), *sysupdate*(8), *reboot*(8), *startup*(8),
*serial*(8), *spark*(8), *dukovo-rescue*(8), *secureboot*(8), *tpm*(8),
*encrypt*(8), *unlock-root*(8), *changes*(1)
