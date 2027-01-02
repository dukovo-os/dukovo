dukovo-boot(7) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

dukovo-boot - how Dukovo boots, and the kernel command line

# DESCRIPTION

This page describes the boot path as of Phase 7 of the roadmap: the Radix
kernel moves itself to a random address in the higher half of the address
space, brings up its consoles, builds its page tables, reads the ACPI
tables, hands the machine's memory to its frame allocator and heap,
programs the interrupt controllers and timers, sets up its capability
store, user mode and the root of the file tree, starts every CPU, finds
the disks on PCI, reports what it found, and starts the first program,
Spark. The page grows with every phase that changes how the system
starts.

*radix-debug*(7) describes what happens when something goes wrong: the
panic report, the crash log, the kernel debugger and trace points.

## Boot image

*ob image* builds the install stick's disk image, which starts on UEFI
and BIOS machines. Under UEFI the firmware starts Dukovo's boot manager,
a Rust UEFI program (ADR 0960); under a BIOS it starts GRUB 2.12, which
*ob* builds from its source with only the modules the image needs. The
image is a GPT of three partitions, with a protective MBR whose boot code
is GRUB's _boot.img_: a BIOS boot partition holding GRUB's _core.img_,
which a BIOS's GRUB starts from and which finds GRUB's files at
_(,gpt2)/boot/grub_; the EFI system partition, FAT32, holding the boot
manager as _EFI/BOOT/BOOTX64.EFI_, the files below and GRUB's files for
the BIOS; and DUKOVO_LIVE (GPT type
5894C662-AF90-4B47-BAAF-2E3396443B25, "Dukovo live"), a Btrfs whose
read-only subvolume _release_ holds the signed release of the system
that the installer installs (*system-release*(8), ADR 0308).

The boot manager starts the live system from _/boot/live.efi_, a startup
image (*dukovo-start*(5)) that names _/boot/radix_ and the boot archive by
SHA-256, and takes the stick's settings from _/boot/grub/start.env_. Its
menu has the entries of GRUB's, in the same order, and starts the live
system with *live* on the command line, Try first, then the installs,
then the rest (ADR 1063): *Try Dukovo (live console)*, the default,
gives a shell on every console; *Install Dukovo Desktop* adds *install* and
*edition=desktop*, so that tty1 shows the installer's screens
(*dukovo-install*(8), ADR 0310) with the Desktop edition picked;
*Install Dukovo Server* adds *install* and *edition=server*, with the
Server edition picked; *Install Dukovo with speech*, which the key *S*
starts at once, adds *install* and *speech*, so that the screen reader
says the installer's screens from the first (*readerd*(8), ADR 0324);
*Install Dukovo (serial console)* adds *install* and
*serial-console=any*, so that every serial port offers the screens,
which run on the port Enter is pressed on instead of tty1, for a
computer with no screen (*serial-console*(8), ADRs 0318 and 0481);
*Repair startup of an installed Dukovo*, which the key *R* starts at
once, adds *install* and *repair-startup*; and *Test the memory
(memtest86+)*, which *M* starts at once. Each entry
also gives *console-sign-in=off* and the flags *ob* gave the image. The
menu shows on the serial ports too, at 115200 baud on COM1 to COM4 and
Intel AMT's Serial-over-LAN port, which Intel boards that have it put at
PCI address 00:16.3, and at the firmware's speed on the port the firmware
sends its console to, if its ACPI table SPCR names one, as plain text on
each (ADR 0481). *Boot from first disk* starts the machine's own system as
if the stick were not there: under UEFI, the first active boot entry of
the firmware's boot order that starts a file on a partition of another
disk and starts (the firmware's own menu and shell, kept in its flash,
and the network are passed over, and an entry whose path starts at its
partition is found on the disk that holds it), and failing that the
_EFI/BOOT/BOOTX64.EFI_ of the first EFI system partition on another disk
that holds no _boot/live.efi_ as a stick does; under a
BIOS, the first sector of the disk after the stick. A BIOS's GRUB shows
the menu of _image/grub/live.cfg.in_, with the same entries, and plays a
short rising tune on the PC speaker before it shows, so that a person who
cannot see the screen knows to press *S*. The boot manager plays the tune
too, and Ctrl+Alt+S turns on the speech of its menu (*Speech in the boot
menu*, below).

The boot tests' live image starts *Try Dukovo* when nobody chooses, and
the cases that test the installer add *install* themselves.
*rgrub-setup*(8) puts GRUB on other disks.

*ob image --iso* builds an ISO for optical media instead, which El Torito
boots under either firmware, holding the same files, and the release in
its _release_ directory on a disc labelled *DUKOVO_LIVE*, which the live
system takes as the stick's DUKOVO_LIVE (ADR 0433). UEFI firmware reads
no ISO 9660, so the ISO's EFI image, _boot/grub/efi.img_, holds the boot
manager and the files below too. The boot tests' images start from
_/boot/tests.efi_ instead, which takes a Dukovo root from a disk if one
holds it, and some carry such a root (GPT type
90C9A303-3954-4174-8F8B-EE75A92A9EB0); under a BIOS they have the menu of
_image/grub/grub.cfg.in_. A test image's menu has its system with the
name and version and *(Radix)*, then its startup trouble entry, then the entries of the disk check. The files the
boot loader reads are:

_/boot/radix_
	The kernel, an ELF executable, without its debug information: the
	loader loads every section of the file into memory, and the debug
	information would be most of it. Backtraces need only the kernel's
	own symbol table; *ob*(1) keeps the debug information in
	_out/sysroot/boot/radix_, for *gdb*(1).

_/boot/live.efi_, _/boot/tests.efi_
	The startup image of a live or a test image, which the boot manager
	starts (*dukovo-start*(5)). It holds no kernel: it names _radix_ and
	the modules by their SHA-256.

_/boot/grub/start.env_
	What the partition starts and how long the menu waits
	(*dukovo-start*(5)).

_/boot/grub/grub.cfg_
	The menu a BIOS's GRUB shows, generated from _image/grub/live.cfg.in_.

_/boot/firmware/intel-ucode.bin_
	Intel updates and AMD containers, only when the image was built with
	*image.microcode* (see *dukovo.toml*(5)) or *ob image --microcode*.
	See *MICROCODE* below.

_/system/resources/licenses/_
	The license manifest. _dukovo.spdx_ lists every component of the
	image (the kernel's crates, the Rust standard library crates compiled
	into it, GRUB, and the microcode if any) with its SPDX license, in
	the SPDX 2.3 tag-value format; _README_ summarises it, _texts/_ holds
	the text of each license, and _notices/_ the copyright and license
	files that came with each component, such as the Spleen font
	license. See *ob*(1).

## Installed systems

An installed system's disk, as *ob image --installed* builds it and the
installer will leave it, has the same three partitions. Its EFI system
partition holds, under UEFI, the boot manager at _EFI/Dukovo/boot.efi_
and at _EFI/BOOT/BOOTX64.EFI_; the startup files of each slot in the
folders _EFI/Dukovo/a_ and _EFI/Dukovo/b_, a startup image, the kernel,
the startup archive and, where there is one, the memory test and the
firmware set's microcode (*dukovo-start*(5), ADRs 0307 and 0962); the
machine's start settings, _boot/grub/start.env_; the two copies of the
slot state, _boot/grub/state1_ and _boot/grub/state2_ (ADR 0452); and the
serial console's settings, _boot/grub/serial.env_ (ADR 0481). It holds
GRUB's files too, the configuration generated from
_image/grub/installed.cfg.in_ above all, for a BIOS machine, which starts
from the same disk. The system runs from one of two slots, _@system.a_
and _@system.b_ (*sysupdate*(8), ADR 0451). The boot manager finds
the slot by the slot state and starts the slot's startup image, which
reads the kernel and the startup archive from the same folder. The
kernel's command line carries *root=UUID=*_uuid_ and *slot=*_a_ or
*slot=*_b_, for Spark, which mounts that root and that slot and runs
everything else from it, *panic=10*, so that a machine nobody is at
restarts by itself, onto an update's next try, and *loader=dukovo* and
*image=*_version_, which the stub adds. The startup archive holds Spark
and *unlock-root*(8), with its font (ADR 0978).

A BIOS machine starts GRUB instead. GRUB finds the Dukovo root by its
Btrfs UUID, reads the slot state, and hands over to the boot menu of the
slot that starts, _startup/menu.cfg_, which loads the kernel and the
startup archive from the slot: _/@system.a/startup/radix_ and
_/@system.a/startup/archive_, which the running system sees as
_/system/startup_. The slot state, the entries and the words of its menu
are the boot manager's, and the two read and write the same files, so a
disk that moves from a BIOS machine to a UEFI one starts as it did.

While an update is being tried, the menu's Dukovo entry starts it, and
takes one of its three tries away before each start; with none left, it
starts the version before with *fallback=*_slot_, which puts the
settings from before the update back. Each start is marked as not yet
seen through until the health check sees it through; until then, the
menu shows at the next start, for 10 seconds or *boot.timeout* if
longer, then starts the Dukovo entry by itself. The menu also offers the
previous version, which starts once without becoming the default, and,
during a try, the version the update updates.

A try of *changes bisect* (*changes*(1), ADR 0475) is one start of the
default or the previous version with the boot options it names, which
the system writes in _boot/grub/trial_ beside the slot state. While no
update is being tried, the Dukovo entry starts it in place of the usual
start, with *trial=*_number_, and marks it taken before it starts it, so
that it starts once: a hang, a panic or a power cut during it leaves the
next start the usual one. It changes nothing in the slot state but the
start's mark, as an entry chosen by hand does. While a try waits, the
entry's title says so, *(changes bisect, try* _N_*)*. A block that is
torn or unreadable, whose check fails, or whose slot is neither the
default nor the previous version or has no kernel, is no try, and the
usual start follows; the block holds at most 400 bytes of options.

The boot manager hashes what it loads. A slot whose startup image names a
file that is not there, or whose file is not the one named, does not
start: the boot manager shows why, ten seconds later starts the other slot
when it holds a whole release, and when that fails too shows the menu with
Rescue chosen. It never waits for a key after a failed start. A slot folder that
cannot be read whole is not offered as the default, and the other slot is.

Each slot's startup folder also holds _memtest_, memtest86+ (ADR 0488),
copied to the slot's folder on the EFI system partition as _memtest.efi_,
which the menu's Troubleshooting starts as "Test the memory": under UEFI
as an EFI program, under a BIOS through the Linux boot protocol, with
*console=ttyS*_N_,_speed_ when the menu shows on COM1 to COM4. Rescue's
entry offers Rescue's copy when no slot is whole, and the install stick's
menu its own, _boot/memtest_.

An installed system starts quietly (ADR 0426). The menu stays hidden
for a second, in which Esc or F4 shows it, and shows at once, for
*boot.timeout* seconds, when Shift is held as the computer starts; on a
computer with Windows it always shows. A *boot.timeout* of 0 starts
Dukovo at once. In the hidden second nothing is drawn, so the firmware's
logo stays on the screen until the kernel draws. The menu's Dukovo entry
gives the kernel *quiet*, so the screen shows the mark and a ring that
fills as the kernel and then Spark's services start, until the console
service takes it over with the sign-in. The log is kept all the same:
Esc shows it, as does an error, or the boot going on for a minute
without the console service starting; the serial port and *dmesg*(1)
get all of it either way. The startup trouble entry is not quiet.

When the menu shows, it is drawn by the boot manager in Dukovo's look
(ADR 0964): the mark and the name on deep navy, Noto Sans, and the
chosen entry alone in a blue box with a light border, at the screen's own
resolution and scale. The screen's mode is kept as the firmware set it. The
serial ports and a computer whose firmware has no graphics output get the
menu as plain text. A BIOS's GRUB draws the same colors in the console's
font.

After a start that was not seen through, the boot manager shows a
screen in place of the menu: "Dukovo did not finish starting last time",
with *Start normally*, which the countdown starts, going back to the
previous version where there is one, *Start only the essentials*,
*Rescue: repair, restore or reinstall* and *More choices*, which shows
the whole menu. When an update has used up its tries, the screen says
that Start normally goes back to the version, or for a firmware update the
firmware, before it. After three such starts in a row Rescue is chosen,
and the countdown starts it. The boot manager's own time and the time the
menu waited for a person are kept apart, in two variables that
*startup*(8) reads.

The hidden second and the countdowns are timed with the processor's
time-stamp counter, so they last what they say on a firmware whose timer
ticks slowly: some keep the PC's old 18.2 Hz timer, which signals a wait
of 10 ms only every 55 ms.

The menu shows on the serial ports the serial console's settings name.
They are _boot/grub/serial.env_, a GRUB environment block on each EFI
system partition, which *serial*(8) and the installer write and the
menu reads, as the boot manager does from the partition's sectors, and
GRUB with *load_env*. It holds *dukovo_console*, the kernel flags
the menu puts on every kernel line, which take the place of the
*console=* the installer filled in (*console=ttyS1,57600n8*, *spcr=off*
and *serial-log=*, as below); and *serial_0* to *serial_3* with
*serial_0_speed* to *serial_3_speed*, up to four ports the menu is
shown on, as GRUB names them, *com0* to *com3* for COM1 to COM4 and
*pci,*_bus_*:*_device_*.*_function_ for the first port of a PCI function,
each at its speed in baud, as terminal input and output. GRUB runs only a
PCI function's first port, and only with 8 data bits and no parity, so
a console on another port, or at another format, has no menu there, and
*serial*(8) leaves it off the menu. A port the firmware's own console already writes to is not driven
a second time by the boot manager. Without the file, as on a system
installed before it, the menu shows on COM1 and on Intel AMT's
Serial-over-LAN port, each at 115200 baud, where the machine has them,
and the flags are those the installer filled in. Each slot's
_startup/menu.cfg_ puts *dukovo_console* on its kernel lines, so that a
slot from an older release follows the settings too. A change of the
settings takes effect at the next start.

*reboot --into* (*reboot*(8)) restarts once into the firmware's settings,
Windows, the previous version or Rescue. The boot manager takes the choice
from _boot/grub/once_, and the firmware takes its settings from its own
variable. A computer GRUB starts refuses Windows, the previous version and
Rescue, and restarts into the firmware's settings as any computer does.

## Speech in the boot menu

The boot manager speaks (ADR 0971). Ctrl+Alt+S on the computer's keyboard
turns speech on in any screen of the menu, the install stick's included,
and turns it off again. It says what the screen shows, in the screen
reader's voice (*readerd*(8)), recorded from eSpeak NG and played through
the computer's Intel HD Audio controller, so that a person who cannot see
the screen hears the menu from power-on, before any system runs. What it
says is the screen's own sentences, in words where the screen uses
symbols: the hint "↑ ↓ choose · Enter start · E edit" is said "Up and down
choose. Enter starts. E edits." A new thing to say cuts off what is being
said, except the words before a start.

[[ *When*
:[ *What is said*
|  Speech is turned on
:  "Speech on.", on an installed system "Speech stays on at each start.",
   and then the screen, as below.
|  A screen appears
:  Its name ("Boot menu", "Startup trouble", "Install stick" or
   "Troubleshooting"), what it says above its list (the start-trouble
   screen's "Dukovo did not finish starting last time", or a notice), the
   chosen entry and its place in the list ("Start normally, 1 of 5"), the
   keys, and the countdown ("Starts normally in 10 seconds", or "Starts
   in 10 seconds" when it starts another choice). The
   could-not-start screen says what could not start, the reason, and what
   starts next and when.
|  Up or Down
:  The entry now chosen and its place.
|  Right, Left or Esc into or out of Troubleshooting
:  The list's name and its chosen entry.
|  The countdown reaches 5 seconds
:  "5 seconds", if no key was pressed.
|  Enter, or the countdown ends
:  "Starting" and the entry, said to its end, but for no more than 4
   seconds, before the start.
|  E
:  "Edit line", then each character typed, deleted or moved onto, by
   name.
|  Speech is turned off
:  "Speech off."

With speech on, the menu always shows, also where *boot.timeout* is 0 or
the quiet start would hide it, and its countdown is at least 10 seconds
and starts when the first announcement has ended, so that a person who
cannot see the screen hears what starts and has time to choose. A voice
that never ends holds the countdown for 60 seconds at most. A key stops
the countdown, as it does with speech off. An entry that was edited with E
starts with the words as edited.

On an installed system Ctrl+Alt+S keeps its choice: it writes
*start_speech=on*, or removes it, in _boot/grub/start.env_
(*dukovo-start*(5)), so that speech is on at each start of the machine,
and the menu speaks without a key. *boot-setup settings --speech on* or
*off* (*boot-setup*(8)) does the same from the system, and the installer
turns it on for a system that was installed with speech. On an install
stick or DVD nothing is kept: speech lasts for that start, and the
entries that start the live system, the two *Install Dukovo* entries,
*Repair startup*,
*Try Dukovo* and the serial console's, add the kernel word *speech*, as
*Install Dukovo with speech* does, so that the installer and the live
system's screen reader go on speaking.

The boot manager opens the sound card when speech is first turned on or,
with *start_speech=on*, when the menu first shows, and never before: a
machine whose speech is off never touches it. It takes the first HD Audio
controller that has an analog output and that no firmware driver has open.
Before it starts anything (a system, Windows, the firmware's settings or
a restart) it stops the stream, holds the controller in reset, frees its
memory and puts the device's settings back, so that the kernel finds the
controller as the firmware left it. The recordings are the file
_speech-HASH.dat_ in _EFI/Dukovo_ on the partition the boot manager
started from, where HASH is the first 16 hexadecimal digits of the file's
SHA-256. The boot manager has been built with the hash, and checks the
whole file against it before it reads it.

A computer with no HD Audio controller that plays, one whose controller a
firmware driver has open, and one whose partition has no speech file of
this boot manager cannot speak. Ctrl+Alt+S then plays two low tones on the
PC speaker, falling, and shows the line *Speech cannot play:* and the
reason below the menu, and the start goes on as before. A controller that
stops answering while speech is on stops speech for that start, with the
line *Speech stopped: the sound card did not answer.*

The serial ports tell the same. When speech plays, the line *speech:
playing through* and the codec's vendor and device in hexadecimal, such as
*10ec:0269*, comes below the menu; when it cannot, the line *Speech cannot
play:* comes, with one of these reasons: *no HD Audio controller*, *a
firmware driver drives the HD Audio controller*, the sound driver's own
reason, *this boot manager was built without its recordings*, or that
_EFI/Dukovo/speech-HASH.dat_ is not there, cannot be read, or is not the
file this boot manager was built with. The last means that whatever wrote
the boot manager did not write the file beside it, as *boot-setup put*
does. Speech is English, as the menu's words are (ADR 0964).

## Sequence

. The firmware loads the boot manager from the boot medium (under a BIOS,
  GRUB).
. The boot manager reads the slot state and the start settings, shows
  its menu for *boot.timeout* seconds when it shows, on the screen and on
  the serial ports (COM1 unless the serial console's settings say
  otherwise), and starts the slot's startup image with a request that
  carries the kernel's words (*dukovo-start*(5)). A BIOS's GRUB shows its
  menu for *boot.timeout* seconds in the same way: Dukovo Server, then the
  same with *startup-trouble*, for a lost administrator's password.
. The startup image's stub reads _radix_, the boot archive
  (the programs the system starts with) as a module with the word
  *bootfs*, the microcode file as a module if there is one, and, on a
  test image, the self-tests' programs as a module with the word
  *usertests*, checking each against the SHA-256 the image names. GRUB
  does the same under a BIOS: it loads _/boot/radix_ through the
  Multiboot2 protocol and the modules. The kernel's header asks for a
  linear framebuffer of any size with 32 bits per pixel. Under UEFI the
  boot manager and the stub keep the firmware's graphics mode, which is
  normally the screen's native resolution; under BIOS GRUB sets a VESA
  mode. The stub builds the Multiboot2 boot information as GRUB does,
  exits the firmware's boot services, and from a page of its own
  switches to the state Multiboot2 gives.
. The boot loader jumps to *\_start*, the kernel's 32-bit entry point at
  physical address 16 MiB, in protected mode with paging off, with the
  Multiboot2 magic value in EAX and the address of the boot information in
  EBX. The kernel is linked at 16 MiB because firmware keeps memory of its
  own below it, ACPI's non-volatile storage at 8 MiB on OVMF.
. The trampoline checks that the CPU supports 64-bit long mode (it halts
  silently if not), maps the first 4 GiB of physical memory with 2 MiB
  pages at 0 and at 0xFFFF800000000000, and the first GiB at the kernel's
  link address, and enables long mode. It seeds the random number
  generator (see *RANDOM NUMBERS* below). Unless the *nokaslr* flag is
  given it then moves the kernel (see *KASLR* below): it picks a random slide,
  maps the image a second time that much higher, and adds the slide to
  every absolute address in the image, using the relocation table *ob
  build* wrote into it. It calls *radix_arch_entry* at the kernel's new
  address.
. *radix_arch_entry*, the first Rust function, belongs to the x86-64
  layer. It starts the serial port, loads the boot CPU's GDT, TSS and IDT
  (so every exception from here on gives a panic report), checks the magic
  value and parses the boot information. It starts recording trace points
  if the *trace* flag is given, picks random places for the direct map
  and the mapping window, sets aside the memory the kernel must not
  reuse, applies early microcode, then replaces the trampoline's page
  tables with the kernel's own (see *Address space* below), checks that
  no page is both writable and executable, and calls
  *radix_kernel_main*.
. *radix_kernel_main* is architecture-independent. It starts the
  framebuffer console, which replays everything logged so far, and the
  crash log, then reports the version, boot loader, firmware, command
  line, memory map, the kernel's reservations and the address-space
  layout. If memory held the log of a previous boot, it shows how that
  boot ended and its last lines.
. The x86-64 layer then identifies the CPU, reads the ACPI tables (RSDP,
  RSDT or XSDT, MADT, FADT, HPET, MCFG, and the SRAT and SLIT that
  describe NUMA nodes), masks the legacy 8259 PICs, enables the local
  APIC in x2APIC mode where available (xAPIC otherwise), and masks every
  I/O APIC input. It hands the free RAM to the frame allocator (see
  *MEMORY* below), from which the kernel heap and everything after it
  allocate. It calibrates the time-stamp counter and the local APIC
  timer against the HPET, the ACPI PM timer or the 8254 PIT, in that
  order of preference. The periodic timer interrupt then runs at
  100 Hz, and the kernel reports the frame allocator's zones. Last,
  before any driver starts a device, it takes over the IOMMU's DMA
  remapping units that the ACPI DMAR table lists, or the AMD IOMMUs the
  IVRS table lists (see *IOMMU* below).
. The kernel sets up the root resource domain, *system*, and the
  scheduler: from here on the boot code runs as the thread *kmain*, and
  the *Scheduler:* line names the classes, the timer, how idle CPUs wait
  and which extended processor state every switch saves. The *Lock
  checker:* line says whether the lock checker runs (see *lockdep*
  below). The kernel then turns interrupts on.
. The kernel sets up its capability store (see *radix-capabilities*(7))
  and reports its limits on a *Capabilities: ready* line.
. The kernel sets up user mode: the *User mode:* line gives the system
  call entry, the user half of every address space and whether SMEP and
  SMAP protect the kernel from it, and the *User:* line the size of the
  *usertests* image, if the boot loader loaded one, which only the self-tests start
  programs from (see *radix-debug*(7)).
. The kernel makes the root of the file tree, an empty tmpfs, which Spark
  builds the directory hierarchy on (*Files:* line; see
  *radix-files*(7)).
. The other CPUs listed in the MADT are started one at a time with INIT
  and start-up IPIs. Each loads its own GDT, TSS and IDT, applies
  microcode, enables its local APIC and timer, and idles.
. The kernel prints the CPU list. Every CPU then runs threads: each gets
  its run queue and its idle thread, and the kernel starts its own
  threads, one *work/*_N_ worker per CPU, the *reaper* that frees the
  stacks of threads that have exited, the out-of-memory *supervisor*
  (see *radix-scheduling*(7)) and the *writeback* thread that syncs the
  filesystems every five seconds (see *radix-files*(7)).
. The kernel walks PCI through the windows of the ACPI MCFG table, logs
  every function it finds on a *PCI:* line, with its vendor and device
  IDs and class, and sets up each disk: a *Disk:* line names it (_vda_
  for a virtio block device, _sda_ for a SATA disk, _nvme0n1_ for an NVMe
  namespace, ...) and its size, and the next lines its partition table
  and partitions. The functions are listed in
  _/kernel/bus/pci/devices_ (*radix-sysfs*(5)).
. Unless *aml=off*, uACPI then runs the firmware's AML, and the kernel
  hears the power button through it; see *ACPI*. The kernel then drives
  the chipset's GPIO controllers, its SMBus controller, if it has one,
  its I2C controllers and Framework's embedded controller; see *GPIO*,
  *SMBUS*, *I2C* and *EMBEDDED CONTROLLER*.
. Each CPU then picks its own speed where it can; see *CPU FREQUENCY*.
  The firmware's thermal zones are watched from then on; see *ACPI*.
  The kernel then looks for the CPUs' temperature sensors; see
  *SENSORS*.
. It checks that every CPU takes timer
  interrupts and answers an inter-processor interrupt, runs the self-test
  named by *selftest* if any, and prints *Boot complete.*
. Unless a self-test ran, the kernel starts the first program: it checks
  the boot archive, finds the program *init* names in it
  (_/system/commands/spark_ by default) and starts it in a process of its
  own, with the words after *--* on the command line as its arguments.
  The *Init:* lines name the program and its process. That program,
  Spark, starts every other one, and the kernel stops if it ends; see
  *spark*(8) and *radix-processes*(7).
. With the *kdb* flag the kernel then waits for debugger commands;
  otherwise *kmain* exits and the CPUs idle until a thread has work.

A boot on QEMU with four CPUs and one virtio disk ends like this (times in
seconds since the kernel started; messages before timer calibration show
0):

```
[    0.254500] Time: TSC at 2807.603 MHz (measured against the HPET); APIC timer input 1004.640 MHz; tick 100 Hz
[    0.383220] Scheduler: EEVDF fair class (3 ms slices) and FIFO and round-robin real-time classes; timer APIC one-shot, idle with HLT; extended state XSAVEOPT on every switch: x87, SSE, AVX, PKRU; 2696-byte areas
[    0.419834] Lock checker: off (the lockdep flag turns it on)
[    0.445393] Capabilities: ready; 32 object kinds, 15 rights, spaces of up to 65536 slots, derivations up to 64 deep
[    0.469304] User mode: SYSCALL/SYSRET entry, user half 0x10000-0x7ffffffff000; SMEP on, SMAP on (lifted for user copies only)
[    0.494239] Files: the root is a tmpfs; Spark mounts the rest
[    0.520196] User: the usertests image is 183 KiB
[    0.613107] CPUs: 4 of 4 online:
[    0.634020]   cpu0: APIC ID 0, boot CPU, online
[    0.655178]   cpu1: APIC ID 1, online
[    0.676009]   cpu2: APIC ID 2, online
[    0.696883]   cpu3: APIC ID 3, online
[    0.720307] Scheduler: 4 CPUs run threads, on 1 NUMA node
[    0.745062] PCI: 0000:00:00.0 8086:29c0 class 060000: host bridge
[    0.769244] PCI: 0000:00:01.0 1234:1111 class 030000: display controller
[    0.792540] PCI: 0000:00:02.0 1b36:000d class 0c0330: USB controller
[    0.828349] PCI: 0000:00:03.0 1af4:1001 class 010000: SCSI controller, virtio
[    0.864507] Disk: vda is a virtio block device of 32 MiB at 0000:00:03.0, 512 bytes a block, write cache, MSI-X vector 0x50
[    0.893952] Disk: vda has no partition table; it is used whole
[    0.916262] PCI: 0000:00:1f.0 8086:2918 class 060100: ISA bridge
[    0.941169] PCI: 0000:00:1f.2 8086:2922 class 010601: SATA controller
[    0.964452] PCI: 0000:00:1f.3 8086:2930 class 0c0500: SMBus controller
[    0.985756] PCI: 7 functions on 1 segment; 1 virtio disk
[    0.998358] ACPI: successfully loaded 1 AML blob, 1712 ops in 46ms (avg 36859/s)
[    1.000531] ACPI: namespace initialization done in 11ms: 37 devices, 0 thermal zones
[    1.002013] ACPI: uACPI 7.0.0 runs the firmware's AML
[    1.004611] Power: the ACPI power button (through uACPI) asks Spark to power the machine off
[    1.005920] ACPI: enabled 2 GPEs in block _GPE@[0->64]
[    1.006700] Timer: all 4 CPUs take timer interrupts at 100 Hz (cpu0 27, cpu1 44, cpu2 42, cpu3 41)
[    1.028489] IPI: all 3 other CPUs answered a ping (xAPIC)
[    1.049978] Boot complete.
[    1.073162] Init: the boot archive is 206 KiB with 9 entries; starting /system/commands/spark
[    1.150677] Init: /system/commands/spark is process 1
```

## Address space

The kernel's page tables map, in the higher half:

- the kernel image at 0xFFFFFFFF80000000 plus its physical address plus
  the KASLR slide, with 4 KiB pages: text read-only and executable,
  read-only data and the symbol and relocation tables read-only, and
  data writable but not executable;
- every RAM range of the memory map in the direct map, at a random 1 GiB
  boundary between 0xFFFF800000000000 and 0xFFFFC00000000000, plus the
  physical address: writable but not executable, in 1 GiB pages where
  the CPU and the range allow, 2 MiB pages next and 4 KiB pages at the
  edges. The kernel image's own text and read-only data are read-only
  there too;
- the mapping window, 512 GiB at a random 1 GiB boundary between
  0xFFFFC00000000000 and 0xFFFFE00000000000, where device registers, the
  framebuffer and the CPUs' stacks are mapped on demand, each with an
  unmapped guard page below it.

The lower half, below 0x0000800000000000, belongs to address spaces,
which hold programs from Phase 5 on; a program may use it from 0x10000 to
one page below its end (see *radix-ipc*(7)). Nothing is mapped at address
0, so a null pointer faults.

No page is ever writable and executable at once (W^X); the kernel checks
this by walking its finished page tables and reports it at boot. Where
the CPU has them, SMEP stops the kernel from running code in a user page,
and SMAP from reading or writing one except where it says it means to;
PCIDs tag TLB entries by address space, so switching between them does
not flush the TLB (the *nopcid* flag turns that off), and a kernel thread
runs on the tables of the program that ran before it, so a switch back
to that program loads nothing. When the kernel
removes a mapping that other CPUs may have cached, it sends them an
inter-processor interrupt and waits until each has flushed it (a TLB
shootdown).

Each CPU's stack has an unmapped guard page below it, and double faults,
NMIs and machine checks run on separate stacks, so a stack overflow still
produces a panic report, which says that the stack overflowed.

A boot reports the layout and the protections like this:

```
KASLR: kernel moved by 0x20200000 (one of 509 places, 2612 addresses patched); direct map one of 65533 places, mapping window one of 32257
Layout: kernel at 0xffffffffa0300000, direct map at 0xffff962340000000, mapping window at 0xffffd0de40000000
Paging: W^X holds: none of 1025 MiB of kernel mappings is writable and executable
Paging: SMEP on, SMAP on, PCID on; direct map in 1 GiB pages
```

## Reserved memory

Before it allocates anything the kernel sets aside, and lists at boot: the
first MiB (firmware data and the page that starts the other CPUs), the
kernel image, the boot information, boot modules, and the 2 MiB crash log,
whose first MiB is the log and whose second holds the crash dump.
The crash log goes at the first 2 MiB boundary above 4 GiB where there is
RAM, or else at the first one from 64 MiB, clear of the kernel image and
the modules, so it is in the same place on every boot of the same machine;
see *radix-debug*(7). Until the frame allocator starts, a
simple allocator hands out frames for page tables and stacks; those stay
allocated, and the rest of RAM goes to the frame allocator.

# KASLR

Kernel address space layout randomization places the kernel at a
different address on every boot, so that an attacker who finds a bug
cannot rely on knowing where kernel code and data are. Three things move:

- the kernel image, by a whole number of 2 MiB pages within the top GiB
  of the address space (about 500 places);
- the direct map, on a 1 GiB boundary (about 65,000 places);
- the mapping window, on a 1 GiB boundary (about 32,000 places).

The random numbers come from the kernel's random number generator (see
*RANDOM NUMBERS* below), which is seeded before the kernel moves. To move
the image, *ob build* links the kernel with its
relocation records kept, lists every absolute address that points into
the image in the image's _.krelocs_ section (format in the
*radix-relocs* crate), and removes the records, which GRUB refuses to
load. The trampoline adds the slide to each listed address before the
kernel runs. A kernel built without *ob* has an empty table and stays
where it was linked, and says so.

The boot log shows the layout (see *Address space* above), and kernel
addresses in panic reports and *kdb* are run-time addresses; symbol
lookups subtract the slide (*radix-debug*(7)). The *nokaslr* flag keeps
everything at fixed addresses: the image where it was linked, the direct
map at 0xFFFF800000000000 and the mapping window at 0xFFFFC00000000000.
*ob run --gdb* adds it, so that GDB's symbols match.

# RANDOM NUMBERS

The kernel has one cryptographically secure random number generator,
ChaCha20 with fast key erasure: each request replaces the key, so the
numbers it already gave out cannot be worked out from the generator's
state afterwards. It is seeded first thing at boot, before KASLR picks
the kernel's address, from every source the machine has: on x86-64, 256
bits from the CPU's *RDSEED* instruction, 256 bits from *RDRAND*, and
4096 readings of the time-stamp counter around a small piece of work,
whose timing varies (jitter). All of it is hashed together with BLAKE2s,
so the seed is unpredictable if any one source is; no source is trusted
alone.

Each source also gets a health test: a hardware word that is zero, all
ones or a repeat fails it, and so does timing that changes too rarely.
A source that fails is still mixed in, but the boot log stops counting on
it. The boot log names the sources the seed rests on:

```
Random: ChaCha20 seeded before KASLR from RDSEED, RDRAND and timing jitter (4096 samples, 37 stuck)
```

In a virtual machine the time-stamp counter is the host's, and on some
hosts the timing jitter fails its test while *RDSEED* and *RDRAND* pass.
The line then says so, and the seed is as unpredictable as the CPU's
generators.

A line that says no source passed means the kernel's random numbers, and
so its layout, may be predictable on that machine. Programs get random
numbers from the same generator through the random capability every one
of them receives (see *radix-random*(2)).

A virtual machine that is taken up from a snapshot has the generator's
key as it was, and so has every other machine taken up from it. The host
tells them apart with the VM Generation ID, a number it writes into the
machine's memory each time (QEMU's device *vmgenid*, and Hyper-V's own).
The kernel compares it with the last one before it makes random numbers,
and seeds the generator anew when it differs, with the number, *RDSEED*,
*RDRAND* and the time-stamp counter. The boot log says that it does:

```
Random: seeded anew whenever this virtual machine is taken up from a snapshot
```

On a virtual machine without the device, whatever takes it up can write a
seed of its own to _/devices/urandom_: what a program writes there is
mixed into the generator, and never makes its numbers easier to guess.

# MEMORY

Physical memory is managed in 4 KiB frames by a buddy allocator, which
hands out blocks of 1 to 1024 contiguous frames (4 KiB to 4 MiB). Every
frame has a 16-byte record, about 0.4% of RAM, which the boot log
reports. RAM is divided into zones: each NUMA node has a *DMA32* zone,
its RAM below 4 GiB for devices that can only address 32 bits, and a
*Normal* zone for the rest. The ACPI SRAT says which node each range of
RAM and each CPU belongs to, and the SLIT how far apart the nodes are;
machines without them have one node. An allocation takes memory from the
calling CPU's node first and falls back to the nearest other nodes.

Every zone keeps a small reserve, between 64 KiB and 4 MiB, that only
allocations made where the kernel cannot wait (interrupt handlers, code
holding a spin lock) may take. On machines with memory above 4 GiB,
allocations that can use it leave part of each DMA32 zone for the devices
that need it.

The kernel heap serves smaller objects from 32 size classes, 16 bytes to
8 KiB, each a cache of slabs with a per-CPU cache of free objects in
front, so most allocations never take a shared lock. Larger requests get
frames of their own. Every allocation in the kernel says whether it may
wait and which memory it needs, and running out of memory is an error the
caller handles, never a panic. Freed objects are filled with a pattern
that is checked when they are handed out again, so a write to freed
memory is caught and reported as heap corruption (a panic).

The boot log reports the frame allocator's zones:

```
Memory: frame allocator took 7 regions on 2 NUMA nodes, 1009 MiB free; 4068 KiB of frame records
Memory: 1009 MiB free of 1009 MiB in the frame allocator's zones:
  node 0 DMA32  0x000000100000-0x00001fffffff   502 MiB managed,   502 MiB free, 4020 KiB reserve
  node 1 DMA32  0x000020000000-0x00003fedbfff   507 MiB managed,   507 MiB free, 4056 KiB reserve
```

*kdb*'s *mem* and *heap* commands show the same at any time
(*radix-debug*(7)).

# CONSOLES

The kernel writes every message to all of these at once:

*Serial ports*
	COM1, I/O port 0x3F8, at 115200 baud, 8 data bits, no parity, 1 stop
	bit, or the line *console=ttyS0* gives, or the firmware's, when the
	port exists; then
	COM2 to COM4 and the 16550s on PCI cards and of Intel AMT, as they
	are found. Each is a terminal named as on Linux: COM1 to COM4 are
	_/devices/ttyS0_ to _ttyS3_ and the PCI ports follow from _ttyS4_
	(ADRs 0480 and 0481). *serial-log=* chooses which carry the log; all do
	unless it says otherwise. The kernel debugger also runs on them.
	Each is sent the log at its own pace, so a slow port never holds up
	another, and one that stops taking bytes, as AMT's port can with no
	management console open, is skipped until it takes them again,
	when it resumes at the last screenful (about 2 KiB). While a program
	has a port open, as *serial-console*(8) does, the log stays off it
	(ADR 0318), once all of what it had not sent before the opening
	that the ring still holds has gone out (ADRs 0908 and 0909), until
	a shutdown begins: from then on it goes out on every port, so that
	a console with a sign-in on it shows the machine shutting down
	(ADR 0932). The log names each port as it is found:

```
Serial: COM2 at I/O port 0x2f8 is the terminal /devices/ttyS1, at 57600 baud, 8N1; the kernel log is not on it; typing by ISA interrupt 3
Serial: the Intel AMT Serial-over-LAN port at 0000:00:16.3, I/O port 0xf0e0, is the terminal /devices/ttyS4, at 115200 baud, 8N1; the kernel log and kdb are on it; typing by MSI
```

	The port the firmware sends its console to, as the ACPI table SPCR
	names it, runs at the firmware's speed, 8N1, from boot when no
	*console=* is given, COM1 included, and its line says so with *, the
	firmware's console (ACPI SPCR)* after *8N1* (*uart*(4), ADR 0481).

*Framebuffer*
	The linear framebuffer the boot loader set up, under UEFI and BIOS. Text is drawn
	with one of the built-in Spleen fonts (8x16, 12x24 or 16x32 pixels):
	by default the largest that still gives at least 100 columns and 40
	rows, so 12x24 on a 1920x1080 screen. The *font* flag chooses one.
	When the screen is full the text scrolls. Messages are coloured by
	level. On machines without a serial port this is the only console, so
	it starts first and replays the messages logged before it. With
	*quiet*, the startup screen shows in its place until the log is
	shown.

*VGA text screen*
	Used instead of the framebuffer when GRUB could not set a graphics
	mode and left the BIOS text mode, which only a BIOS has.

*Crash log*
	A copy of everything, debug messages included, kept in reserved
	memory for the next boot; see *radix-debug*(7).

Each line starts with the time since the kernel started. The consoles show
messages of level info and above unless *loglevel* says otherwise.

# KERNEL COMMAND LINE

The boot loader passes the kernel its command line through Multiboot2's
command line tag: under UEFI the boot manager builds it from the entry,
the machine's settings and the startup image's own flags
(*dukovo-start*(5)); GRUB passes everything after the kernel path on the
*multiboot2* line.
*ob* fills it from *boot.cmdline* in _dukovo.toml_, or from
*--cmdline* on *ob image* and *ob run*. Flags are separated by spaces and
are either a bare name or _name_=_value_. The kernel warns about unknown
flags and otherwise ignores them. A lone *--* ends the kernel's flags:
the words after it are the first program's arguments, as Linux passes
them to *init*, and the kernel does not read them.

*init*=_path_
	Start the program at _path_ in the boot archive as the first
	program, instead of _/system/commands/spark_. See *spark*(8).
	Refused under Secure Boot (see *LOCKDOWN*).

*--* _arguments_...
	Pass _arguments_ to the first program, after its path; at most 32
	are passed. For example *-- /system/tests/hello one two* has Spark
	start _/system/tests/hello_ with the arguments *one* and *two*, where
	the system has the test programs, as under *ob run* (*ob*(1)).

*loglevel*=_level_
	The lowest level of message shown on the serial port and the screen:
	*error*, *warn*, *info* (the default) or *debug*. The crash log and
	the in-memory log always keep every level.

*kdb*
	Start the kernel debugger on the debug console (the serial ports that
	carry the log, and the Debug Capability with *dbc*) at the end of boot, at every
	breakpoint, and after a panic. See *radix-debug*(7).
	Refused under Secure Boot (see *LOCKDOWN*).

*dbc*
	Put the console on the Debug Capability of the first USB controller
	that has one, for a second computer joined to one of its USB 3 ports
	with a debug cable: the log, the panic report and *kdb* go there too.
	See *USB* and *radix-debug*(7).

*trace*
	Record trace points from the start of *radix_arch_entry*. See
	*radix-debug*(7).

*lockdep*[=on|off]
	Turn the lock checker on (*lockdep* or *lockdep=on*) or off
	(*lockdep=off*). It watches every spin lock and mutex and reports
	locks taken in orders that can deadlock, locks an interrupt handler
	shares with code that runs with interrupts on, and sleeping where
	that is not allowed. It is on by default in debug builds and off in
	release builds, since it adds work to every lock taken. See
	*radix-debug*(7) and *radix-scheduling*(7).

*panic*=_seconds_
	After a panic, restart the machine after this many seconds instead of
	waiting for a key press. *panic=0* restarts at once.

*nosmp*
	Start only the boot CPU.

*nokaslr*
	Keep the kernel, the direct map and the mapping window at fixed
	addresses instead of random ones (see *KASLR*). For debugging; *ob
	run --gdb* adds it.
	Refused under Secure Boot (see *LOCKDOWN*).

*norandmaps*
	Put every program's stack, its image (if it is position-independent)
	and its anonymous memory in the same places every boot, the top or
	the start of each one's window, instead of random ones: Linux's flag
	of the same name. For measuring; *ob bench --instructions* adds it,
	so that a fork builds the same page tables every run.
	Refused under Secure Boot (see *LOCKDOWN*).

*nopcid*
	Do not tag TLB entries with process-context identifiers (PCIDs), even
	when the CPU has them: every switch between address spaces then
	flushes the TLB, and so does every entry to the kernel and exit from
	it where the kernel isolates itself (*pti*). For debugging and for
	comparison.

*noinvpcid*
	Do not use INVPCID, even when the CPU has it: where the kernel
	isolates itself under PCIDs (*pti*), a program's pages that were
	unmapped are then flushed by flushing its whole view on its next
	return, as on CPUs without INVPCID. As Linux's flag of the same name;
	for debugging and for comparison.

*nox2apic*
	Drive the local APICs in xAPIC mode (registers in memory) even when
	the CPUs support x2APIC mode (registers as MSRs). Ignored, with a
	warning, when the firmware already switched to x2APIC mode, because
	the hardware cannot switch back without a reset.

*mce*=off
	Do not turn machine-check reporting on: the CPUs' banks are not
	read, and a hardware error that would raise a machine check shuts
	the CPU down instead. See *MACHINE CHECKS*.

*mce-poll*=_seconds_
	Read the CPUs' machine-check banks this often for errors the
	hardware corrected, instead of every 300 seconds. *ob test* uses 1.

*memtest*=once
	Test the memory before the first program starts: the kernel takes
	every free page but 64 MiB, writes each word's own address, then
	two patterns that move through the memory, then random words, and
	reads each back twice. A page that reads back wrong is taken out of
	use until the next restart, and the result is
	_/kernel/boot/memtest_ (*radix-sysfs*(5)). The test stops after an
	hour. *hardware memtest --next-start* sets it for the next start
	alone (*hardware*(8)).
	*memtest*=fault runs the same test and flips one bit after the
	first step, so that the boot tests see a page taken out of use.

*memreserve*=_start_,_length_
	Keep the kernel off this range of physical memory: it is never given
	to the frame allocator, so nothing in the kernel or in a program
	uses it. Each number is decimal or hex (*0x*...), with an optional
	*K*, *M* or *G* (powers of 1024); the range is rounded outward to
	whole pages. Give several ranges by separating them with *;* or by
	repeating the flag, up to 8 (fewer when many boot modules were loaded;
	the kernel warns of each it has no room for). A value that is not written this way is
	refused with a warning, and none of its ranges is kept. The kernel
	logs each range kept. Use it to keep the kernel off memory known to
	be bad, or off memory something else fills before boot, as the boot
	tests do. Example: *memreserve=0x20000000,4M*.

*usb*=off
	Leave the USB controllers as the firmware left them: none is reset
	or driven, and no USB device is found. See *USB*.

*i2c-hid.touchpads*=off
	Leave each touchpad on an I2C bus (HID over I2C, see *I2C*) unbound
	and unpowered: it is not woken or reset, its interrupt is not taken
	and it has no input device, so that a pad that also answers on PS/2
	can be tried there. A device is a touchpad if its report descriptor
	has the Touch Pad application; its descriptor is still shown in
	_/kernel/bus/hid/devices_, and the log says why the device is left.
	Mice, keyboards and touchscreens on I2C are used as always.

*tpm*=off
	Leave the TPM alone: the kernel sends it nothing, and there is no
	_/devices/tpm0_ and no _/kernel/tpm_ (*radix-tpm*(4)).

*aml*=off
	Run none of the firmware's AML: uACPI does not start, and the
	kernel hears the ACPI power button and powers the machine off by
	itself, as before Phase 11c. For firmware whose AML misbehaves. See
	*ACPI*.

*backlight*=*video*|*native*
	Which backlight dims the laptop panel, where the kernel's choice is
	not the one a machine needs. The kernel drives one at most: Intel's
	panel PWM (*native*) whenever the firmware left it on, else the
	firmware's ACPI video (*video*) when its _\_BCL_ lists two levels or
	more and its _\_BQC_ follows _\_BCM_, else none. *video* uses ACPI
	video whenever _\_BCL_ lists two levels or more, though _\_BQC_ does
	not follow; *native* uses the PWM only if it is on. A name the
	machine cannot serve gives no backlight. The log's *Backlight:* line
	says what was chosen and why (*radix-sysfs*(5), ADR 1135).

*sleep.firmware*=*off*
	Do not tell the firmware's power engine (_PNP0D80_) that the machine
	sleeps (see *SLEEP*). For a machine that does not wake, or wakes at
	once, by its firmware's fault; it uses more power asleep.

*idle*=_mode_
	How idle CPUs wait (see *IDLE STATES*). *halt* keeps them in C1,
	with HLT, and uses no deeper state, as Linux's *idle=halt* does;
	*nomwait* uses no MWAIT: C1 is HLT, the firmware hears that the
	kernel has no MWAIT, and of the deeper states only those entered
	by reading an I/O port are used, as with Linux's *idle=nomwait*.
	For a machine whose firmware or processor misbehaves in a deeper
	state.

*max_cstate*=_count_
	Use at most _count_ idle states, C1 included: *max_cstate=1* is C1
	alone, *max_cstate=2* C1 and the shallowest deeper state, and so on.
	As Linux's *processor.max_cstate*, which counts the same way.

*pstate*=off
	Leave the CPUs' speed to the firmware, though they have Intel's HWP
	or AMD's CPPC, or P-states the kernel could choose, as Linux's
	*intel_pstate=disable* and *amd_pstate=disable* do. See *CPU
	FREQUENCY*.

*i8042.aux*=on|off
	Turn the PS/2 controller's second port, and the interrupt of the
	mouse on it, on or off. By default the kernel turns it on only when
	the firmware's ACPI tables name a present PS/2 mouse (a \_HID or
	\_CID of PNP0F03, PNP0F13 or another PS/2-style mouse ID, whose
	\_STA says it is there), as Linux decides: firmware of a
	laptop whose touchpad is on I2C hides the pad's legacy PS/2 path by
	naming no mouse, and probing it anyway can give a phantom pointer.
	*on* probes the port whatever ACPI says, for a machine whose
	firmware names no mouse, and *off* leaves it alone. The kernel's
	log lines that begin with _Mouse:_ say what it found.

*i8042.touchpad*=mouse
	Read every device on the PS/2 controller's second port as a mouse,
	and skip the questions that ask whether it is a Synaptics or an
	Elantech touchpad, for a pad that misbehaves in its own protocol:
	it then moves the pointer and clicks, and reports no fingers. By
	default the kernel asks, and a pad it can read in its own protocol
	is a touchpad (*hardware*(8)). The log says _a touchpad on the
	second PS/2 port is read as a mouse_ when the setting is in force.

*ups*=show
	Show the UPSes plugged in by USB in _/kernel/class/power_supply_
	(*radix-sysfs*(5)), but do not shut the machine down when one runs
	it on a low battery, for a machine that another program or another
	machine shuts down. The kernel says so in its log when it finds the
	UPS.

*hybrid*=off
	Place threads on a processor's performance and efficient cores
	alike, as on a processor whose cores are all of one kind. By
	default, on Intel's processors with cores of both kinds, a waking
	thread goes to an idle performance core first, then to an idle
	efficient core, then to a busy performance core's second hardware
	thread, and a thread running alone on a slower core moves to a
	faster one that goes idle; the boot log says which. For comparing
	the two, or for a workload that does better spread alike.

*tick*=always
	Keep the timer's tick on idle CPUs, a hundred times a second, as
	Linux's *nohz=off* does. By default a CPU that halts with nothing
	to run pauses its tick until it next has a thread to run, and is
	woken only by a device, another CPU, or the next sleeper's time.
	For telling whether a fault comes from the pause.

*epp*=_preference_
	Ask the CPUs for this energy preference, by Linux's names:
	*performance*, *balance_performance*, *balance_power* or *power*.
	By default the firmware's stays. Once the machine runs, *tune*(8)
	changes it, and its default profile puts it back to this value. See
	*CPU FREQUENCY*.

*iommu*=off
	Leave the IOMMU's DMA remapping off, so that every device reaches
	all memory, as before Phase 11d. See *IOMMU*.
	*off* is refused under Secure Boot (see *LOCKDOWN*).

*ip*=_address_/_prefix_
	Give the first network card this IPv4 address, such as
	*10.0.2.15/24*; without a prefix it is a /32. Until *netd* configures
	the network (Phase 12a), this is the only way a card gets an
	address. See *NETWORK*.

*gateway*=_address_
	Send the first network card's IPv4 packets for other networks
	through this router, such as *10.0.2.2*. See *NETWORK*.

*e1000*=program | kernel
	With *program*, leave each Intel e1000 and e1000e network card that
	the IOMMU confines to its own memory, with interrupt remapping on,
	to a driver program, *e1000d*(8), which Spark starts (ADR 0198); the
	kernel drives the cards it cannot confine itself, and says why. With
	*kernel*, the default, the kernel drives them all. The images *ob
	image* builds boot with *e1000=program* (*features.userspace-e1000*
	in *dukovo.toml*(5)). See *NETWORK*.

*font*=_size_
	Draw the kernel's console with the Spleen font of this size:
	*8x16*, *12x24* or *16x32*.

*virtio-gpu*=store | shared
	How a virtio graphics card is driven (ADR 0704). With *store*, each
	picture the card keeps, such as a text console's, has memory of its
	own the size of the picture, in place of the card's text band of a
	quarter of a mebibyte: for a host found to read a picture's memory
	differently from the virtio specification. With *shared*, a host
	that offers to shows a program's pages where they are and copies
	nothing; it is off unless asked for, and is for the lab. Both may
	be given, with a comma between.

*quiet*
	Show the startup screen on the framebuffer in place of the log: the
	system's name and a bar that fills as the boot goes on. The log is
	kept, and shows when Esc is pressed, when an error is logged, when
	a program such as *consoled*(8) takes the screen and gives it back,
	or a minute after the boot began if no program has taken the screen.
	The serial ports that carry the log get the whole log either way. An installed system's
	boot menu gives it (ADR 0426).

*crashlog*=off
	Do not reserve the crash log, and do not show a previous boot's log.
	With no crash log there is no crash dump either.

*crashdump*=off
	Write no crash dump when the kernel panics. The report and the crash
	log are kept as before. A dump costs 1 MiB of the crash log's
	region, which is reserved either way. See *radix-debug*(7) and
	*dumps*(8).

*crashrecords*=off
	Make no record of a program that crashes, so that
	_/devices/crashes_ stays empty and *reportd*(8) keeps no crash of
	a program but a service's panic and the kernel's dumps. The kernel
	still logs one line for each crash. See *radix-crashes*(4).

*selftest*=_name_
	Run a self-test at the end of boot: *page-fault*, *crash-reboot*,
	*breakpoint*, *mm-stress*, *stack-overflow*, *smep*, *smap*, *tlb*,
	*msr*, *caps*, *fpu*, *sched-fair*, *sched-rt*, *sched-pi*, *sched-balance*,
	*sched-hand-on*, *lockdep*, *rcu*, *oom*, *user*, *ipc*, *fuzz*, *iommu*,
	*net*, *bench*, *ps2-pad*, *stuck-end* or *slow-end*.
	See *radix-debug*(7). *ob test* uses these. The first program does
	not start after a self-test, unless *init-after-selftest* is given.
	Refused under Secure Boot (see *LOCKDOWN*).

*init-after-selftest*
	Start the first program after the self-test of *selftest*, as after a
	boot without one. It is not process 1 then, but takes the next number
	after the test's programs. The boot entry of the disk check
	(*ob image --disk-check*) runs *selftest=bench* this way before its
	program.
	Refused under Secure Boot (see *LOCKDOWN*).

*fuzz-seed*=_number_
	Give the programs of *selftest=fuzz* the seeds from _number_ on, to
	repeat a run whose log named that first seed. Random by default.
	Refused under Secure Boot (see *LOCKDOWN*).

*qemu-exit*
	When boot finishes, or when the kernel panics, leave QEMU through its
	*isa-debug-exit* device at I/O port 0xF4. QEMU then exits with status
	33 on success and 35 after a panic. *ob test* boots its test images
	with this flag. On real hardware the flag has no effect.
	Refused under Secure Boot (see *LOCKDOWN*).

*console-sign-in*=*off*
	Read by *consoled*(8), not the kernel: each console runs root's
	shell with no sign-in, as before sign-in came (ADR 0250), as
	systemd's *systemd.debug_shell* gives a root shell on Linux. The
	boot tests that type commands at a console use it. It opens nothing
	that the command line could not open already: the words after *--*
	start any program as root.

*console*=*ttyS*_n_[,_options_]
	A console on serial port _/devices/ttyS_n_, as on Linux: COM1 to
	COM4 are *ttyS0* to *ttyS3*, and the ports of PCI cards and of
	Intel AMT follow from *ttyS4* (ADRs 0318 and 0480). The kernel runs
	the port at _options_ from its first use, and *serial-console*(8)
	keeps a sign-in on it, or root's shell with *console-sign-in=off*,
	as well as on the screen's consoles. It may be given for several
	ports, as *console=ttyS1,57600 console=ttyS4*; the last *console=*
	is the primary console, which runs the installer's screens with
	*install*, in place of tty1, and Rescue's with *rescue=*. A system
	installed over a serial port, or set with *serial*(8), has the
	flags in its boot menu, from _boot/grub/serial.env_ (ADR 0481). With
	no *console=* at all, the port the firmware sends its console to is
	the console, as *spcr=* below says. _options_ are Linux's: the speed, 300
	to 115200, then optionally the parity, *n*, *o* or *e*, and the data
	bits, *7* or *8*, as in *115200n8*, the line's setting when none are
	given; a final *r*, for flow control, is passed over, as a 16550 has
	none. A speed above 115200, past what a 16550 runs at, or options
	the kernel does not read are warned about at boot, and the port runs
	at 115200n8. Other *console=* flags, as *console=tty0*, are passed
	over by the kernel, but the last of all still names the primary
	console.

*serial-log*=_ports_
	The serial ports that carry the kernel log, *kdb* and a panic
	report: *all*, the default; *none*; or a list of names, as
	*serial-log=ttyS0,ttyS4* (ADR 0480). A port left out is sent nothing
	by the kernel and is not read by *kdb*, for a port with a UPS or a
	modem on it; it is still a terminal, and *console=* can still give
	it a sign-in. It counts from the kernel's first line, COM1's
	included. A name that is no serial port's is warned about at boot.

*spcr*=*off*
	With no *console=* flag, the port the firmware sends its own console
	to, as the ACPI table SPCR names it, is a console: the kernel runs it
	at the firmware's speed from boot, and *serial-console*(8) keeps a
	sign-in on it, as Linux takes the firmware's console on Arm servers
	(ADR 0481). *spcr=off* keeps it from being one, so that the port runs
	as any other and no console is chosen by the firmware. Any
	*console=* flag, a screen's *console=tty0* too, has the same effect,
	so that what a person gives is the whole answer. The primary
	console, which runs the installer and Rescue, is never the
	firmware's. Any other value is warned about at boot.

*serial-console*=*any*
	Read by *serial-console*(8), not the kernel: every serial port has a
	console, and with *install* each offers the installer, which runs on
	the port Enter is pressed on, as the install stick's *Install Dukovo
	(serial console)* entry starts the live system (ADR 0481). It
	takes the place of *console=* for choosing the ports, and *rescue=*
	passes it over.

*netlog*=_host_[:_port_]
	Read by *netlog*(8), not the kernel: send the log over UDP to this
	computer as it is written, to port 6666 when no port is given, as
	Linux's *netconsole=* does, for one boot of a machine whose screen
	shows nothing (ADR 0196). An IPv6 address goes in brackets when it
	has a port. It names the target in place of *netlog*(5)'s.

*root*=*UUID=*_uuid_
	Read by *spark*(8), not the kernel: the Btrfs UUID of the Dukovo
	root to run the system from, which an installed system's boot menu
	gives (ADR 0307). Spark mounts that root and no other disk's, so
	that a second disk with Dukovo on it, or an install stick, never
	becomes the system the boot loader did not start; when no disk holds it, Spark
	says so, starts nothing, and restarts the machine 30 seconds later,
	so that the boot menu starts Rescue after three such starts (ADR
	0460). Without it, Spark takes the first disk that holds a Dukovo
	root. The last one given counts.

*live*
	Read by *spark*(8), not the kernel: the live system, as the install
	stick's boot menu starts it (ADR 0308). _/system_ stays the boot
	archive, in memory, whatever disks hold a Dukovo root, and the only
	disk Spark mounts is the stick's DUKOVO_LIVE, read-only: the
	machine's disks are the owner's, for the installer or *mount*(8).

*rescue*=_uuid_
	Read by *spark*(8), *consoled*(8), *serial-console*(8) and
	*dukovo-rescue*(8), not the kernel: with *live*, this is Rescue, as
	the Rescue entry of an installed system's boot menu starts it from
	the EFI system partition, for the Dukovo root of Btrfs UUID _uuid_
	(ADR 0460). Spark starts only the log, the firewall, notices, the
	screen reader and the consoles, so that networking stays off until
	the owner turns it on, and every console runs *dukovo-rescue*(8),
	again whenever it ends, in place of a sign-in or a shell.

*install*
	Read by *consoled*(8), not the kernel: tty1 runs
	*dukovo-install*(8)'s screens as root, with no sign-in, as the
	install stick's *Install Dukovo* entries start them, and root's shell
	once they end, as Live console on their first page or the end of
	the install leaves them. The install stick's entry gives
	*console-sign-in=off* with it, so that the other consoles have
	root's shell for a look around during the install. When the primary
	console, the last *console=*, is a serial port, as *console=ttyS0*,
	or with *serial-console=any*, *serial-console*(8) runs the screens on
	that port, or on the port Enter is pressed on, instead, and tty1 has
	the shell (ADRs 0318, 0480 and 0481).

*speech*
	Read by *readerd*(8), not the kernel: the screen reader speaks from
	the first screen, whatever *reader.toml*(5) says, as the install
	stick's *Install Dukovo with speech* entry starts it (ADR 0324).

*reader-log*
	Read by *readerd*(8), not the kernel: log what the screen reader
	says, for the boot tests. The log may then hold what the screen
	showed.

*slot*=_slot_
	Read by *spark*(8), not the kernel: the system slot the boot loader
	started, *a* or *b*, which Spark mounts on _/system_ (ADR 0451). Slot A
	without it.

*loader*=_name_
	Read by *spark*(8) and *reboot*(8), not the kernel: the boot loader
	that started the system, *dukovo* for Dukovo's boot manager. A system
	GRUB started has none.

*image*=_version_
	Read by *spark*(8), not the kernel: the version of the startup image
	the boot manager started the system from. If the slot's
	_startup/slot.env_ names another version, Spark stops the start before
	any service runs, and the start counts as not seen through.

*fallback*=_slot_
	Read by *spark*(8), not the kernel: the update in _slot_ ran out of
	tries or failed its health check, so the version before started.
	Spark puts the settings from before the update back before any
	service starts (ADR 0454).

*trial*=_number_
	Read by *spark*(8) and the health check, not the kernel: the boot
	menu started try _number_ of *changes bisect* (*changes*(1), ADR
	0475) in place of the usual start, and starts it only once. Spark
	leaves out the services the try lists, and the health check judges
	the start as a try, which never counts as the last good start. The
	menu puts it first on the command line, with the try's slot and the
	boot options the try names in place of the slot's own.

*test-hang*
	Read by *spark*(8), not the kernel: Spark stops responding at every
	start, as an update that hangs does, so that the hardware watchdog
	restarts the machine. For the *update-hang* boot test.
	Refused under Secure Boot (see *LOCKDOWN*).

*startup-trouble*
	Read by *login*(1) and *authd*(8), not the kernel: the sign-in at
	each console first shows the startup-trouble menu, which resets an
	administrator's password, restarts or powers off (ADR 0253), as
	Ubuntu's recovery mode does. The boot menu's second entry,
	*Dukovo Server* _version_*: startup trouble*, starts the computer
	with it, as the first word of the command line. Every administrator is told of a reset at their next
	sign-in, and the audit log keeps it. Like *console-sign-in=off*, it
	gives no one more than the boot menu does already.

*essentials*
	Read by *spark*(8), not the kernel: only the system's own services
	start, those with a file among the defaults the system brings; those
	an app or an administrator added stay off until *service*(8) starts
	them (ADR 0501), as Windows' safe mode starts only its own. The boot
	menu's Troubleshooting entry *Start only the essentials* gives it.

*no-desktop*
	Read by *desktop*(1), not the kernel: no desktop starts at a
	sign-in. A person who set theirs to start when they sign in at a
	console is told so in a line and has their prompt, where *desktop*
	starts it by hand (ADR 0891), as Windows' safe mode with a command
	prompt leaves the desktop out. The boot menu's Troubleshooting entry
	*Start without the desktop (text consoles only)* gives it, for a
	desktop that does not show.

*firmware-from*=_slot_
	Read by the health check, not the kernel: the boot menu's
	Troubleshooting entry *Start with the previous firmware* started this
	slot with the CPU microcode of the firmware set that slot _slot_
	names (ADR 0501). The start's record keeps it among the boot options,
	for *changes*(1).

# SECURE BOOT

With Secure Boot on, the firmware starts a program only when a
certificate in its *db* vouches for the program's signature
(*secureboot*(8)). Four files of the system are signed: the boot
manager, each startup image (*dukovo-start*(5)) and the memory test. The
signatures are Authenticode's, which UEFI firmware checks (ADR 0966).
*ob* signs the boot programs of every build it makes with a test key, which only
machines that enrolled the test certificate trust; the project signs its
releases on its YubiKeys, once the builds agree, and *ob release
verify-build* checks that a signed release is the build of its commit
with the signatures taken off; and *secureboot sign* adds an owner's own
signature beside the project's on a machine with the owner's own keys.

The boot manager keeps the same rules it has without Secure Boot, and
adds these:

- Its editor is shut: pressing *E* says that start options cannot be
  changed while Secure Boot is on, so the flags a start has are those of
  its entry. It takes a *SecureBoot* it cannot read as on.
- A file the firmware refuses, because a byte of it changed or its
  signature is not one *db* trusts, fails to load, and the could-not-start
  screen names the file and the firmware's own words for it, *Security
  Violation*; the usual fall-back follows.
- It refuses a startup image whose stub has been revoked, and one with no
  readable _.sbat_ section (*dukovo-start*(5)).

# LOCKDOWN

When the firmware's Secure Boot is on, the kernel locks itself down, as
Linux does at its *integrity* level: nothing, root included, may change
the running kernel (ADR 0968). The startup stub reads the firmware's
*SecureBoot*, *SetupMode* and *DeployedMode* before boot services end
and hands the kernel what it found in a boot information tag of
Dukovo's own, from code the firmware checked and in memory no disk
reaches, so no file or flag can change it. The tag has type
*0x4B55_4400* (the letters DUK and a zero byte, far from Multiboot2's
numbers) and 16 bytes, each a little-endian 32-bit word:

[[ *Word*
:[ *Holds*
|  0
:  The type, *0x4B55_4400*
|  1
:  The size, 16
|  2
:  The flags: bit 0 Secure Boot is on, bit 1 the firmware is in setup mode,
   bit 2 it is in deployed mode, bit 3 the stub could not read them
|  3
:  Reserved, 0

A stub that cannot read *SecureBoot* sets bit 3, and the kernel locks down
as if it were on. A kernel started without the tag, as by GRUB, takes the
firmware's word when its runtime services work: the kernel then reads
*SecureBoot* itself, and locks down if the firmware says on where the
boot loader said nothing. Nothing lifts lockdown until the machine
restarts.

Under lockdown the command line's flags that would weaken the kernel
are ignored: those marked *Refused under Secure Boot* above, and the
values marked refused. A stronger value of the same flag is taken, such
as *mitigations=auto,nosmt* or *tsx=off*. The log names each flag
ignored (*Lockdown: ignored the flag kdb: it weakens the kernel under
Secure Boot*), and _/kernel/cmdline_ leaves them out, so that the
programs that read their flags there do not take them either. The boot
manager's editor is shut under Secure Boot, so the flags are those of
the entry. *spark*(8) gives device cards only to the system's own
drivers: a service whose file names cards, run by no account from a
program under _/system_; any other is not started, and the audit log
says so.

*dbc*, *trace*, crash dumps and crash records stay as they are: the
Debug Capability is a console, and only *kdb* reads the kernel's memory
through it; trace points record what the kernel chose to record; a
crash dump writes the kernel's state to disk and changes nothing in
it.

The kernel's log says *Lockdown: on (integrity): Secure Boot is on*,
and its description says *Secure Boot: on*, with *setup mode* or
*deployed mode* where the firmware is in one.
_/kernel/security/lockdown_ reads *none [integrity]* under lockdown and
*[none] integrity* otherwise, as Linux's file does (*radix-sysfs*(5)).

# MICROCODE

Processors run microcode that the vendor fixes with updates. Firmware
applies some; an operating system applies newer ones as early as possible.
The updates are closed firmware, so Dukovo never includes them itself:
the builder adds a file of them to an image with *image.microcode* or *ob
image --microcode*, naming a file or a directory of Intel updates such as
_/lib/firmware/intel-ucode_ from the *intel-microcode* package, of AMD
containers such as _/lib/firmware/amd-ucode_ from the *amd64-microcode*
package or linux-firmware, or of both. A directory that holds
_intel-ucode_ and _amd-ucode_ is read one level down, and signatures
beside the files (names that end in .asc or .md5) are skipped. One file serves every
machine: each CPU reads the pieces for its own vendor. *ob* checks every
update and container and fails if it finds none.

The boot loader loads the file as a module with the word *microcode* on
its command line. Under UEFI the stub does, from a slot folder's
_microcode_, the firmware set's, which the boot manager's request names,
or from the test image's own modules; the file needs no hash, as the
processor checks the vendor's signature on each update. Each CPU, the
boot CPU before it builds the kernel's page tables and every other CPU as
it starts, picks the newest update for its signature
(on Intel, and platform) and writes it to the processor if it is newer
than the running revision. An AMD patch is for a processor whose
signature the container's equivalence table maps to the patch's
equivalence ID. The boot CPU logs the revision before and after, or why nothing
was loaded; the count of other CPUs that loaded the update follows the CPU
list. Hyper-threads share microcode, so the second thread of a core finds
the update already applied. Nothing is loaded after boot. Dukovo does not
check AMD patches against a list of known ones: the firmware set that
carries the file is signed, and the processor checks the patch's own
signature.

# CPU FLAWS

Processors that run ahead of what a program asked for can be made to leak
what the program may not read: Spectre, Meltdown, Retbleed, MDS and the
flaws that followed. The kernel finds out which flaws the CPU has from its
identification and capability registers, decides how to close each one, and
patches the entry and exit paths at boot to match (ADR 0790). The kernel is
built with every indirect branch and return going through a thunk, and at
boot it rewrites each one for the CPU: plain where the CPU needs nothing,
through a retpoline or a return thunk where it does (ADR 0793). On a CPU
with Meltdown, programs run on page tables that leave the kernel out (ADR
0794). Without a flag
every protection is on where the CPU needs it (*auto*), as Linux's default
is. *ob bench* compares Radix with Linux booted the same way.

The flags below follow Linux's flags of the same names and take the same
values. A later flag wins over an earlier one. A value a flag does not take
is reported and the flag is ignored.
_/kernel/devices/system/cpu/vulnerabilities/_ has one file for each flaw,
with Linux's wording: whether the CPU has it and what the kernel does about
it.

*mitigations*=_mode_
	*auto* closes every flaw the CPU has, the default. *off* closes none,
	except what another flag asks for with *on*, *ibrs*, *ibpb*,
	*retpoline*, *unret* or *safe-ret*.
	*auto,nosmt* is *auto*, and turns the second hardware threads off on
	CPUs where a flaw reaches from one thread to the other and nothing
	else closes it.
	*off* is refused under Secure Boot (see *LOCKDOWN*).

*nosmt*
	Keep every core's second hardware thread off, whatever the CPU has.

*pti*=_mode_
	Whether programs run on page tables of their own that map almost
	none of the kernel, against Meltdown, which lets a program read the
	kernel's memory. *auto*, the default, isolates the kernel on CPUs with
	Meltdown and not on others; *on* isolates it on any CPU, even with
	*mitigations=off*; *off* never does. Each entry to the kernel and exit
	from it then switches page tables, which costs most on CPUs without
	PCIDs (see *nopcid*).
	*off* is refused under Secure Boot (see *LOCKDOWN*).

*nopti*
	The same as *pti=off*.
	Refused under Secure Boot (see *LOCKDOWN*).

*nospectre_v1*
	Leave out the fence after the interrupt entry's *swapgs* choice. The
	fence in copies from programs and the bounds of the indices they
	name stay, as they cost almost nothing.
	Refused under Secure Boot (see *LOCKDOWN*).

*spectre_v2*=_mode_
	How programs are kept from steering the kernel's indirect branches.
	*auto* picks enhanced or automatic IBRS where the CPU has it, IBRS
	while in the kernel on an Intel CPU without it whose returns need it
	too (Retbleed), and retpolines otherwise, as on AMD's Zen 1 to 3: each
	indirect call and jump goes through a thunk that the CPU cannot
	predict anywhere but into a trap. *retpoline* and
	*retpoline,generic* use retpolines even where the CPU's own
	protection would do. *off* uses none, and the kernel's indirect
	branches are plain. *on* picks as *auto* does and also turns on
	*spectre_v2_user*'s *on*. *ibrs* sets IBRS on every entry to the
	kernel and clears it on every exit.
	*off* is refused under Secure Boot (see *LOCKDOWN*).

*nospectre_v2*
	The same as *spectre_v2=off*.
	Refused under Secure Boot (see *LOCKDOWN*).

*spectre_v2_user*=_mode_
	How programs are kept from steering each other's indirect branches.
	*auto* keeps STIBP on where the CPU asks for it always on, or where
	AMD's returns need it, and *spectre_v2* is not off; programs cannot
	yet ask for IBPB for themselves, as Linux's *prctl* lets them. *off*
	uses neither. *on* uses STIBP and IBPB between every two programs,
	and so costs more.
	*off* is refused under Secure Boot (see *LOCKDOWN*).

*spec_store_bypass_disable*=_mode_
	Whether loads wait for the address of every older store (SSBD).
	*auto* and *off* leave it off, as Linux's default does; *on* sets
	it in the kernel and in every program.
	*off* is refused under Secure Boot (see *LOCKDOWN*).

*nospec_store_bypass_disable*
	The same as *spec_store_bypass_disable=off*.
	Refused under Secure Boot (see *LOCKDOWN*).

*retbleed*=_mode_
	How returns are kept from being predicted from the branch target
	buffer. *auto* uses the IBRS that *spectre_v2* chose on Intel. On
	AMD's Zen 1 and 2 every return goes through one return thunk, whose
	predictions the kernel clears on every entry from a program, so that
	what a program trained cannot steer it; where
	*spec_rstack_overflow*'s safe return is on, it serves for both.
	*unret* asks for that thunk as *auto* does,
	even with *mitigations=off*, and changes nothing on Intel. *off* uses
	none. *ibpb* makes an AMD CPU flush its branch predictions on every
	entry to the kernel, and returns stay plain.
	*off* is refused under Secure Boot (see *LOCKDOWN*).

*spec_rstack_overflow*=_mode_
	How the return stack overflow of AMD's Zen 1 to 4 is closed. *auto*
	sends every return through a safe return, whose predictions the
	kernel resets on every entry from a program. On Zen 3 and 4 the reset
	and the safe return run from a second mapping of their code, at
	addresses that the processor's predictor takes for each other. On Zen 1 and 2 running one thread a core the flaw is
	closed already. *safe-ret* asks for the safe return as *auto* does,
	even with *mitigations=off*. *off* uses none. *ibpb* flushes on every
	entry to the kernel, if the microcode's flush covers return
	predictions.
	*off* is refused under Secure Boot (see *LOCKDOWN*).

*indirect_target_selection*=_mode_
	On the Intel CPUs with indirect target selection, which predicts an
	indirect branch or return that ends in the lower half of a 64-byte
	cache line from the wrong history, *on*, the default, moves each of
	the kernel's indirect branches and returns within its site so that it
	ends in the upper half, or sends it through a thunk that does where
	it cannot be moved. It needs *spectre_v2* to be on. *off* leaves them
	where the compiler put them.
	*off* is refused under Secure Boot (see *LOCKDOWN*).

*tsx*=_mode_
	Whether Intel's transactional memory is on. *auto* and *off* turn it
	off on CPUs that can, which closes TSX asynchronous abort without
	clearing buffers; *on* leaves it on.
	*on* is refused under Secure Boot (see *LOCKDOWN*).

*mds*=_mode_
	Whether the CPU's buffers are cleared with *verw* before returning to
	a program, against microarchitectural data sampling. *auto* clears
	where the CPU has the flaw; *off* leaves the flaw alone. One clearing
	serves every flaw below that asks for it.
	*off* is refused under Secure Boot (see *LOCKDOWN*).

*tsx_async_abort*=_mode_
	As *mds*, for TSX asynchronous abort. Nothing is cleared when TSX is
	off.
	*off* is refused under Secure Boot (see *LOCKDOWN*).

*mmio_stale_data*=_mode_
	As *mds*, for stale data left by reads of device memory.
	*off* is refused under Secure Boot (see *LOCKDOWN*).

*reg_file_data_sampling*=_mode_
	As *mds*, for register file data sampling, on CPUs whose microcode
	clears the register file.
	*off* is refused under Secure Boot (see *LOCKDOWN*).

*tsa*=_mode_
	As *mds*, for AMD's transient scheduler attacks.
	*off* is refused under Secure Boot (see *LOCKDOWN*).

*srbds*=_mode_
	Whether the microcode's control against special register buffer data
	sampling, a flaw of the random number instructions, is set. *auto*
	sets it where the CPU has the flaw; *off* does not.
	*off* is refused under Secure Boot (see *LOCKDOWN*).

*gather_data_sampling*=_mode_
	Whether the microcode's control against gather data sampling, a flaw
	of vector gathers, is set. *auto* sets it where the CPU has the flaw;
	*off* does not.
	*off* is refused under Secure Boot (see *LOCKDOWN*).

# MACHINE CHECKS

x86-64 processors report hardware errors (in their caches, TLBs, buses
and the memory they read) in machine-check banks, each holding the last
error it saw. Each CPU turns reporting on for every bank as it starts,
unless *mce=off*; the log says how many banks there are, or that the CPU
has none. At the end of boot the kernel reads every CPU's banks, which
finds what an earlier boot left there (the banks keep their errors across
a restart), and again every 300 seconds (*mce-poll*), logging each error
with its CPU and bank: a warning for one the hardware corrected, an error
for one it did not but the CPU went on after. For example:

	Machine check: CPU 1 bank 2: corrected data read error in the level 0
	data cache, address 0x12345000 (status 0x9c00000000000134, misc 0x86)

Where the CPU interrupts for corrected errors, the banks are also read as
soon as it does, and the log's line about the banks says through what:
Intel's CMCI, from the first corrected error, or AMD's error thresholds,
once a bank's counter has counted 4095. Where the bank counts its
corrected errors (both do), its line ends with how many there were since
it was last read, such as *; 12 of them since the bank was read*. More than
15 such interrupts in a second are a storm: the kernel says so, masks
them, and reads the banks every second until 30 seconds go by without a
corrected error, then unmasks them.

AMD's Zen has banks of a scalable kind, which the log's line about the
banks names (ADR 0204): each belongs to one block of the chip, which its
errors name, with the block's extended code, its MCA_IPID and its
MCA_SYND:

	Machine check: CPU 0 bank 15: corrected error without an error code in
	the unified memory controller on channel 1, a DRAM ECC error, address
	0x12340 (status 0x8420000000000000, ipid 0x9600150f00, synd 0x5a00000000000001)

An error that Zen could not correct but that nothing has used yet is
logged as *deferred*. A memory controller's address is its own, not a
physical one, so its errors retire no page.

An uncorrected error raises a machine check. On a CPU that recovers from
them (Intel's Xeons, with software error recovery, and AMD's Zen, with
SUCCOR), bad memory that a program reads ends only that program, with
SIGBUS (*radix-posix*(7)); the error is logged at once. Any other error
the CPU cannot go on after, in the kernel above all, makes the kernel
panic with the bank's error: see *radix-debug*(7). Linux decodes the same
status with *mcelog* or *rasdaemon*.

The page of memory an uncorrected error names leaves use for good: at
once if it is free, or else when it is freed, and the program that read
it no longer maps it. The log says so:

	Machine check: the page at 0x7000000 is out of use for good

and _/processes/meminfo_ counts it (*radix-proc*(5)).

The memory controllers' errors are counted by the bank and channel they
were on (on Zen, the channel a memory controller's bank serves), in
Linux's EDAC files under _/kernel/devices/system/edac_
(*radix-sysfs*(5)). Counts by DIMM, which need each chipset's map of
addresses to DIMMs, come later (ADR 0169).

# ACPI

The firmware describes much of a PC only in AML, the bytecode in the
ACPI DSDT and SSDTs that an operating system runs: batteries, lids,
thermal zones, buttons of the ACPI namespace, the embedded controller's
events, and what to do before a sleep state. The kernel runs it with
uACPI 7.0.0, built into the kernel (ADR 0200). Once the PCI scan is done,
unless *aml=off*, uACPI reads the tables, takes the machine into ACPI
mode, routes the System Control Interrupt to the boot CPU, loads the AML
and runs the devices' _\_STA_ and _\_INI_ methods, and the kernel says
so after uACPI's own lines:

	ACPI: successfully loaded 1 AML blob, 1712 ops in 46ms (avg 36859/s)
	ACPI: namespace initialization done in 11ms: 37 devices, 0 thermal zones
	ACPI: uACPI 7.0.0 runs the firmware's AML

The kernel then hears the power button through uACPI where it is a fixed
feature, and turns on the general-purpose events the AML has methods
for, which two kernel threads run: _acpi-events_, on the boot CPU, for
the events' methods, and _acpi-notify_ for what they notify. uACPI's
errors and warnings start with *ACPI: error:* and *ACPI: warning:*.
Powering off goes through uACPI too: it runs _\_PTS(5)_, then enters S5,
and the kernel's own way is tried if that fails:

	Power: powering off (ACPI S5, through uACPI)

Once the namespace is loaded, and before its _\_STA_ and _\_INI_ methods
run, which often read it, the kernel takes over the laptop's embedded
controller (_PNP0C09_), through which the AML reaches the battery, the
AC adapter and the lid: each access goes through its two ports, one at a
time, and its events run their _\_Qxx_ methods in _acpi-events_
(ADR 0201). The log says where it is:

	ACPI: an embedded controller, at ports 0x62 and 0x66, GPE 0x17

The kernel then finds the batteries (_PNP0C0A_), AC adapters
(_ACPI0003_), lids (_PNP0C0D_) and power buttons of the namespace
(_PNP0C0C_), and says what each is:

	Power: BAT0: a Li-ion battery of 48000 mWh (50000 mWh new), 75 % charged, discharging
	Power: ADP1: an AC adapter, unplugged
	Lid: LID0 is open
	Power: the ACPI power button and PWRB (through uACPI) asks Spark to power the machine off

A press of a namespace button is a press of the power button. Plugging
the adapter in or out and opening or closing the lid are logged when the
firmware notifies them (*Power: ADP1 is plugged in*, *Lid: LID0
closed*). The batteries and adapters are in _/kernel/class/power_supply_
and the lids in _/processes/acpi/button/lid_, as on Linux
(*radix-sysfs*(5), *radix-proc*(5)).

Each lid is also an input device, _Lid Switch_ on the host bus, with the
switch SW_LID (1 is closed), whose first state is read from _\_LID_;
a notify reads it again and reports only a change (ADR 1134). The
kernel counts the changes of the adapters and batteries in
_/kernel/supply_changes_, reads a battery again when the firmware
notifies it or an adapter, and every 60 seconds (every 20 under 10
percent) while a battery charges or discharges (ADR 1136). What a closed
lid does is *sessiond*(8)'s to say, and one that opens wakes a machine
that sleeps (see *SLEEP*).

It then finds the thermal zones (ADR 0203), up to eight, and says what
each is: its temperature, its trip points, and how often it is looked at
(_\_TZP_), or that it is looked at when the firmware notifies a change:

	Thermal: TZ00 is at 45 °C; critical at 80 °C; hot at 70 °C; passive at 60 °C; looked at every 1.0 s

Once the CPUs' speed is set, the _thermal_ thread watches them, as
Linux's step-wise governor does. At or past the passive trip point and
warming, each look caps every CPU's highest level a fifth lower, up to
three steps; below it and cooling, a step is undone at each look, which
comes every _\_TSP_ meanwhile. Where the firmware picks the CPUs' speed,
which the kernel cannot lower, the log says so. At the hot trip point
the kernel warns, having no hibernation. At the critical one Spark is
asked to power the machine off, as for a press of the power button, and
the kernel powers it off itself if it is still on 30 seconds later:

	Thermal: TZ00 is at 80 °C, at or past its critical trip point, 80 °C: powering off
	Power: TZ00 is too hot; asking Spark to power the machine off

The zones are in _/kernel/class/thermal_, as on Linux (*radix-sysfs*(5)).

Then it finds the firmware's USB-C ports, if the namespace has a UCSI
device (_USBC000_, ADR 0248): it resets the firmware's port manager
behind it and logs each port, what is plugged into it and the power the
machine takes or gives by it:

```
USB-C: the firmware's UCSI 1.2 interface at \_SB_.UBTC: 2 ports, USB Power Delivery
USB-C: port 1: a charger; the machine takes 20 V at 3 A (60 W) by USB Power Delivery; charging
USB-C: port 2: nothing is plugged in
```

From then on the _usb-c_ thread logs a port again each time the firmware
says it changed. The ports are in _/kernel/class/typec_, and the power
each takes in _/kernel/class/power_supply_, as on Linux; nothing on them
is set (*radix-sysfs*(5)).

With *aml=off*, or if uACPI cannot start, which the kernel logs, no AML
runs; the kernel hears a fixed power button by itself and powers off
with the sleep types of the DSDT's _\_S5_ (ADR 0142), and no battery,
adapter, lid, thermal zone or USB-C port is found.

# SLEEP

The machine sleeps with its power on and nothing running (ADR 1180), as
Linux does with *s2idle*. The kernel writes the filesystems back, stops
every program where it is, and has the devices rest: the backlight goes
off, the sound outputs and the network cards' receive side stop, disks
write back their caches and stop turning, and touchpads sleep. Every CPU
then waits in its deepest idle state, and the kernel's clock stands
still (ADR 1181), so that no timer wakes it. The machine needs no
support of the firmware's for this. S3, in which the firmware turns off
all but the memory, is not used: it needs a graphics driver to light the
screen again.

At the first sleep the kernel says whether the firmware has a power engine,
which it tells of each sleep so that the whole chipset can rest, and at
each sleep it says when it began and what ended it:

	Sleep: \_SB_.PEPD is told, which has the functions 0x79
	Power: going to sleep
	Power: woken by the lid after 25933.1 s of sleep; the clock stood for 25901.8 s of it

The two times are close on a machine that sleeps well. If the clock stood
for much less, something kept interrupting the machine:
_/kernel/interrupts_ counts every device's interrupts, and what grew the
most is the one. *sleep.firmware=off* leaves the power engine alone.

*power*(8) puts the machine to sleep, through *spark*(8), and
*sessiond*(8) does when the lid closes.

# IDLE STATES

An idle CPU first polls for a moment, for work that comes at once (ADR
0037, ADR 0551), and then waits in an idle state: C1, with MWAIT where
the processor has it and the machine is no virtual one, or HLT, or one
of the deeper states the firmware describes in each processor object's
_\_CST_, which save more power and take longer to leave (ADR 0795). Before
reading them, the kernel tells the firmware, through the processor
objects' _\_OSC_ or _\_PDC_, that it enters C1 with HLT and deeper states
with MWAIT, each CPU its own; many firmwares describe the deeper states
only then.

A deeper state is used only where the processor lists its MWAIT hint
(CPUID leaf 5), or, for one entered by reading an I/O port, where the
machine is no virtual one and the state needs no bus-master arbitration
(ACPI type 1 or 2, or any type on AMD's Zen processors), and only on a
processor whose local APIC timer runs in every state and whose TSC is
invariant. Where the firmware lists C1E as a state of its own, the
kernel turns off Intel's promotion of C1 to C1E, so that C1 is short and
C1E is chosen when it pays.

Each time a CPU goes idle, the governor picks the deepest state whose
target residency (three times its exit latency) the time until the
CPU's next timer reaches, unless most of its recent idle periods were
ended sooner by something else, interrupts or other CPUs' wake-ups: it
then picks the state that the middle of those early ends allows. The log
says what the CPUs have:

	Idle: C1 (ACPI FFH MWAIT 0x0, 0 µs), C2 (ACPI FFH MWAIT 0x1, 2 µs), C3 (ACPI FFH MWAIT 0x20, 85 µs)

and on machines whose firmware describes none, QEMU's among them:

	Idle: C1 only; the firmware describes no deeper state the CPUs can use (4 processor objects)

Each CPU's states, how often it entered each and how long it stayed, are
in _/kernel/devices/system/cpu/cpu_*n*_/cpuidle_, as on Linux
(*radix-sysfs*(5)); cpupower and powertop read them. *idle* and
*max_cstate* limit the states the CPUs use.

# CPU FREQUENCY

Intel's CPUs from Skylake on and most of AMD's from Zen 3 on pick their
own speed, within a range of performance levels and an energy preference
the kernel asks for: Intel's hardware P-states (HWP) and AMD's CPPC
(ADR 0202). Once the machine checks are on, unless *pstate=off*, each
CPU's work thread turns its control on and asks for every level from its
most efficient to its highest, at the CPU's own choice, with the
firmware's energy preference or the one *epp* names, as Linux's
_intel_pstate_ and _amd-pstate-epp_ drivers do (ADR 0557). The kernel
settings *cpu.boost* and *cpu.speed* keep the CPUs at or below their base
frequency, or hold them at one speed (*tune*(8)). The log says what the
CPUs can do:

	CPU frequency: Intel's HWP on 8 CPUs, 400 to 3400 MHz, base 1800 MHz, energy preference balance_performance

Each CPU's policy is in _/kernel/devices/system/cpu/cpufreq_, as on Linux
(*radix-sysfs*(5)).

CPUs with neither control, Intel's from before Skylake and those whose
firmware keeps HWP off, and AMD's Zen 1 and 2 and those whose firmware
offers no CPPC, run at one of the P-states their firmware's _\_PSS_
describes, where _\_PCT_ says the processor's own register chooses them:
Intel's Enhanced SpeedStep or AMD's hardware P-states (ADR 0796). The
kernel picks the state then, as Linux's _acpi-cpufreq_ with its
_schedutil_ governor does: at each tick, from how busy the CPU was since
the last and how fast it ran, the slowest state at which the same work
would keep it busy four fifths of the time, and the fastest allowed at
once when it was busy throughout. _\_PPC_ keeps the fastest states off
limits, and *cpu.boost*, *cpu.speed* and passive cooling apply as above.
The log says so:

	CPU frequency: the firmware's P-states on 8 CPUs, 800 to 3900 MHz, base 3400 MHz

CPUs with none of these, as QEMU's even under KVM, keep the firmware's
setting:

	CPU frequency: left to the firmware: the CPUs have neither Intel's HWP nor AMD's CPPC, nor P-states from the firmware that the kernel can choose

# SENSORS

The CPUs' own temperature sensors are read as Linux's _k10temp_ and
_coretemp_ drivers read them (ADR 0205). AMD's Zen processors keep their
control temperature, Tctl, and on most desktop and server models each
core complex die's, in their System Management Unit, which the kernel
reaches through the root complex; Intel's count each core's and each
package's in registers every CPU reads for itself. The log says which:

```
Sensors: AMD's processor sensors (k10temp) read Tctl, Tccd1 and Tccd2
Sensors: Intel's digital thermal sensors (coretemp) read 1 package and 4 cores, up to 100 °C
```

QEMU's CPUs have neither, even under KVM:

	Sensors: the CPUs have no temperature sensor the kernel reads

The sensors, and the thermal zones of *ACPI*, are in
_/kernel/class/hwmon_, as on Linux (*radix-sysfs*(5)).

# EMBEDDED CONTROLLER

Framework's machines have a Chromium embedded controller, which runs
their fans and power LEDs (ADR 0207). Once uACPI has started, the kernel
looks for the ACPI device that names it (*FRMWC004*, or Chromebooks'
*GOOG0004*), checks that the EC answers, and logs its firmware, fans,
sensors and LEDs, and which of the controls programs set it takes
(*radix-platform*(2), ADR 0208):

```
EC: Framework's embedded controller (FRMWC004), firmware dogwood-0.0.11 (read-write image), with 3 fans, 5 temperature sensors and 2 LEDs; it takes fan duties, fan curves, LEDs and ARGB colors
```

A program that takes a fan from the EC, with *ectool*(8), or gives it
back, is logged once for each change:

	EC: `ectool` took fan 0 from the EC, at 50%

A device with no EC behind it is a warning:

	EC: the firmware names FRMWC004, but its memory map does not say EC at port 0xe00; it is not used

The fans and sensors are in _/kernel/class/hwmon_ as *cros_ec*
(*radix-sysfs*(5)).

# GPIO

A GPIO controller's pins are the lines a laptop's touchpad and other
small devices signal on, and the firmware's own events, as a lid or a
dock. The kernel drives AMD's controller (ACPI _AMDI0030_) and Intel
Sunrise Point-LP's (_INT344B_), once the firmware's AML runs (ADR 0233).
It turns every pin's interrupt off, routes the controller's own, and
logs it:

```
GPIO: AMD's controller \_SB_.GPIO: 184 pins, interrupt 7 (level, low)
GPIO: Intel Sunrise Point-LP's controller \_SB_.PCI0.GPI0: 152 pins, interrupt 14 (level, low)
```

The pins the controller's _\_AEI_ lists then run the firmware's methods
when they interrupt: _\_Exx_ for an edge on pin _xx_ (in hexadecimal),
_\_Lxx_ for a level, else _\_EVT_, in the thread _gpio-events_:

```
GPIO: the firmware's events on \_SB_.GPIO: pins 9 (_E09), 42 (_EVT)
```

A controller the kernel cannot use is a warning that says why: its
registers read all ones, or are not laid out as the driver knows them,
or its interrupt cannot be routed.

# SMBUS

The SMBus is the chipset's slow bus to the memory modules' SPD EEPROMs
and sensor chips. The kernel drives Intel's controller and that of AMD's
FCH (ADR 0206), and the log says where it is and which EEPROMs answer:

```
SMBus: Intel's controller (8086:2930) at port 0x700 (SMBus I801 adapter at 0700); memory modules' EEPROMs answer at 0x50, 0x51, 0x52, 0x53, 0x54, 0x55, 0x56, 0x57
SMBus: the FCH's controller (revision 0x61) at port 0xb00 (SMBus PIIX4 adapter port 0 at 0b00); no memory module's EEPROM answers
```

A controller the kernel leaves alone is a warning: Intel's without an
I/O base, or the FCH's switched off. Otherwise:

	SMBus: none the kernel drives

Then the kernel looks for the memory modules' SPD EEPROMs on it, as the
SMBIOS tables say how many slots are filled and with which kind of
memory (ADR 0232), and says which answered and what kind they are; or
that the memory's kind has none it reads:

```
SMBus: the DDR4 memory modules' SPD EEPROMs (ee1004) at 0x50, 0x51
SMBus: RAM memory (kind 0x07) has no SPD EEPROM the kernel reads
```

Once the firmware's AML reads or writes the controller's ports, the
kernel leaves it to the firmware, as Linux does. The adapter is named in
_/kernel/bus/i2c/devices/i2c-0/name_ (*radix-sysfs*(5)), and each EEPROM
found is _/kernel/bus/i2c/devices/0-00<address>_; *hwinfo*(8) decodes
them.

# I2C

A laptop's touchpad sits on one of the chipset's I2C buses. The kernel
drives the DesignWare I2C controllers of Intel Sunrise Point's LPSS (PCI
functions, or ACPI _INT3442_ to _INT3447_) and of AMD's FCH (ACPI
_AMDI0010_, _AMD0010_), once the firmware's AML runs (ADR 0234). The
devices on a bus are those the firmware names with an _I2cSerialBus_
resource; the bus runs in fast mode if all of them allow 400 kHz, else
in standard mode, with the firmware's counts for its clock if it has
them (_SSCN_, _FMCN_). Each bus, from _i2c-1_, and each device on it is
logged:

```
I2C: Intel Sunrise Point's controller \_SB_.PCI0.I2C1 (0000:00:15.1) is i2c-2: fast mode (400 kHz), 64-byte FIFOs, the firmware's counts
I2C: i2c-2 has \_SB_.PCI0.I2C1.TPD0 (PNP0C50) at 0x2c, up to 400 kHz
```

A controller the kernel cannot use is a warning that says why: its
registers cannot be mapped or read all ones, or it is not a DesignWare
controller. An LPSS function that is a UART or an SPI controller is left
alone. The buses and devices are named in _/kernel/bus/i2c/devices_
(*radix-sysfs*(5)).

A device whose _\_HID_ or _\_CID_ is _PNP0C50_ is HID over I2C: a
touchpad, a keyboard or a touchscreen (ADR 0235). The thread _i2c-hid_
reads its HID descriptor from the register its _\_DSM_ gives, asks for
the GPIO pin its resources name as its interrupt, resets it and reads
its report descriptor; then each report it interrupts for goes where a
USB device's go, keys to _/devices/kbd_ and the pointer to
_/devices/mouse_. A touchpad is read as the mouse it is until told to
report its fingers, which the kernel does not yet tell it:

```
I2C-HID: \_SB_.PCI0.I2C1.TPD0 (06cb:7e7e) on i2c-2 at 0x2c: a touchpad, read as a mouse into /devices/mouse
```

A mouse that has Resolution Multiplier features is asked, with the HID
over I2C requests GET_REPORT and SET_REPORT, to count its wheels finer
than a notch, as over USB; the log says when it took the request:

```
I2C-HID: \_SB_.PCI0.I2C1.MOU0: its wheel counts finer than a notch
```

With *i2c-hid.touchpads=off* a device whose report descriptor has the
Touch Pad application is read no further than that descriptor, which
stays in _/kernel/bus/hid/devices_:

```
I2C-HID: \_SB_.PCI0.I2C1.TPD0 on i2c-2 at 0x2c: it is a touchpad, and i2c-hid.touchpads=off leaves it unpowered
```

A device that cannot be used is a warning that says why, such as a HID
descriptor that could not be read or no interrupt pin; one whose reads
keep failing says it stopped reporting.

# IOMMU

An Intel VT-d unit sits between a group of PCI devices and memory and
translates every address they read or write by DMA. At the end of the
x86-64 layer's start, unless *iommu=off*, the kernel takes over each
unit the ACPI DMAR table lists: it switches off what the firmware left
on, gives the unit empty tables and turns translation on (ADR 0164). From
then on a device reaches no memory but what its driver gave it: its DMA
memory, the buffers of its requests in flight, which are taken back
when the device is done, and what the firmware reserved for it (RMRRs).
Each unit says what it translates and how:

	IOMMU: VT-d 1.0 unit 0 at 0xfed90000 translates 10 devices: 3-level page tables, 65536 domains, queued invalidation

A unit that translates every device on its PCI segment says so instead
of a count. A unit that translates only the display controller is left
off, which the log says, as no graphics driver hands it memory yet.
Each device gets a domain of its own the first time its driver asks for
DMA memory, and the kernel logs it:

	IOMMU: 0000:00:04.0 reaches only what is mapped for it (domain 2)

A device that reaches for memory it was not given is stopped, and the
unit records a fault; the kernel logs at most 10 of them in each 5 s:

	IOMMU: 0000:00:03.0 was stopped writing to 0x3f89e000: the page is not mapped for it to write

On AMD machines the IOMMU (AMD-Vi) does the same (ADR 0165). It is a PCI
function of its own, which the ACPI IVRS table names along with the
device IDs it translates and the memory the firmware keeps for devices
(IVMD blocks). The kernel takes each one over, every device blocked
until its domain is made, maps each IVMD block's memory for the devices
it names, and turns translation on:

	IOMMU: AMD-Vi unit 0 at 0xfed80000 translates 11 device IDs: 4-level page tables, 65536 domains, command buffer invalidation, caching absent entries

A device whose requests carry another's ID, as behind a PCIe-to-PCI
bridge, shares that device's domain, and the log says so. The IOMMU logs
a stopped access in its event log, whose interrupt the kernel points at
a handler of its own, and the kernel logs it as above.

Both remap interrupts too (ADR 0166): each interrupt vector a device or
an I/O APIC input is given gets an interrupt entry that only that
device's requests match, and every other interrupt is blocked, so a
device raises only its own interrupts, at the CPU the kernel chose. On
VT-d every unit must be able to, with queued invalidation, and every I/O
APIC must be one a unit names; on AMD-Vi every I/O APIC must be one an
IVHD block names. The unit's line then ends in *interrupt remapping*
(*to 32-bit APIC IDs* on VT-d in x2APIC mode, when any CPU can be
named); otherwise the kernel says why not:

	IOMMU: interrupts are not remapped; a device can raise any interrupt

An interrupt the IOMMU blocks is logged as a stopped access is:

	IOMMU: 0000:00:05.0 was stopped raising an interrupt: the interrupt is not one given to it

VT-d devices behind a PCIe-to-PCI bridge come later in Phase 11d.
Devices behind a unit left off, and every device with *iommu=off*, reach
all memory and raise any interrupt. The *iommu* and *iommu-amd* boot
cases of *ob*(1) test it under QEMU's VT-d unit and AMD IOMMU.

# USB

The PCI scan hands each xHCI controller, and each older one (below), to
the USB driver, unless
*usb=off*, which gives it a kernel thread, _usb1_, _usb2_ and on. The
thread takes the controller from the firmware, resets and starts it, and
logs what it is, its ports (USB 3 and USB 2 ones apart) and its interrupt:

	USB: bus 1 is the xHCI 1.0 controller at 0000:00:02.0: 8 ports (USB 3
	on 1-4, USB 2 on 5-8), 64 device slots, MSI-X vector 0x50

Each device plugged into a root port or a hub, at boot or later, is
reset, addressed and named with its bus, its root port and the hub ports
it is behind, as Linux names them: its product, vendor and product IDs,
maker, class and speed. It is then configured, with the endpoints of its
first configuration. A hub says how many ports it has, and the devices
on them follow. Unplugging a device is logged, and unplugging a hub lets
go of everything behind it:

	USB: 1-6: QEMU USB Keyboard (0627:0001, QEMU), keyboard, high speed
	USB: 1-7: QEMU USB Hub (0409:55aa, QEMU), hub, full speed
	USB: 1-7: a hub of 8 ports
	USB: 1-7.1: QEMU USB Mouse (0627:0001, QEMU), mouse, full speed
	USB: 1-7: QEMU USB Hub was unplugged
	USB: 1-7.1: QEMU USB Mouse was unplugged

A device pulled out while it is being set up is logged as unplugged too,
once it has been named. A device that cannot be set up twice is left
alone until it is unplugged.
Hub ports past 15 and hubs more than five deep are not used. Before the
machine is powered off or restarted, every controller is halted.
Keyboards, mice and tablets are read through their HID reports (ADR
0148).

A UPS that speaks USB's HID power device class, as APC's, CyberPower's
and Eaton's do, is read through its Feature reports every 2 seconds (ADR
0741) and shown as _/kernel/class/power_supply/ups0_ (*radix-sysfs*(5)).
When it runs the machine on its battery and the battery is low, Spark is
asked to power the machine off, as for the power button, unless
*ups=show*. The log says when it is found, when the mains goes and
comes back, and when its battery should be replaced:

	USB: 1-3: interface 0: a UPS, read every 2 s into /kernel/class/power_supply
	UPS: ups0 is CP1500PFCLCD by CPS; the machine shuts down cleanly when its battery is low
	UPS: ups0: the mains is gone; the machine runs on its battery, at 100%
	Power: ups0's battery is low; asking Spark to power the machine off

A USB stick, card reader or USB disk speaking the Bulk-Only Transport
gets a kernel thread, _usb-storage_, which finds the disks behind it and
serves them (ADR 0161). Each disk takes the lowest _sd_ letter free after
the SATA disks', and is logged with where it is, its SCSI vendor,
product and revision, its block size, and whether it is removable,
write-protected or has a write cache; its partitions follow, as for any
disk (*radix-files*(7)). The boot waits up to 5 s, before Spark starts,
for the devices plugged in at boot to be set up, so that their disks
take letters in the order they were found and Spark mounts them.
Unplugged, a stick's disks go:

	USB: 1-1: QEMU USB HARDDRIVE (46f4:0001, QEMU), mass storage, SuperSpeed
	USB: 1-2: QEMU USB HARDDRIVE (46f4:0001, QEMU), mass storage, SuperSpeed
	Disk: sda is a USB disk of 151.3 MiB on 1-1: QEMU QEMU HARDDISK 2.5+, 512 bytes a block, removable, write cache
	Disk: sda has a GPT with 4 partitions
	Disk: sdb is a USB disk of 1.4 MiB on 1-2: QEMU QEMU HARDDISK 2.5+, 512 bytes a block, write cache
	Disk: sdb has no partition table; it is used whole
	USB: 1-2: QEMU USB HARDDRIVE was unplugged
	Disk: sdb is gone with its USB device

A USB 3 disk that speaks USB Attached SCSI (UAS) is driven over it, many
commands at once, when it is at SuperSpeed on a controller with streams,
or below SuperSpeed (ADR 0162). Its thread finds its logical units with
REPORT LUNS; its disks' lines end in _USB Attached SCSI_, and when it has
more than one unit each is named after its place:

	Disk: sdb is a USB disk of 1.4 MiB on 1-2 LUN 0: QEMU QEMU HARDDISK 2.5+, 512 bytes a block, write cache, USB Attached SCSI
	Disk: sdc is a USB disk of 32.0 MiB on 1-2 LUN 1: QEMU QEMU HARDDISK 2.5+, 512 bytes a block, write cache, USB Attached SCSI

A device that speaks both is driven over the Bulk-Only Transport when its
controller has no streams, which the log says; one that speaks UAS alone
is then not used. A UAS device that does not answer a request in 30 s,
or breaks the protocol, is reset, and its requests in flight go again:

	Disk: USB 1-2: it did not answer in time; it is reset

The older controllers are driven too (ADR 0243): EHCI for USB 2.0's
high speed, and the OHCI and UHCI controllers that carry low and full
speed, on their own or as an EHCI controller's companions. Each gets a
thread of its own and is polled every 10 ms. They are bound after the
xHCI ones, an EHCI controller before its companions; on an Intel chipset
with both, the USB 2.0 ports go to the xHCI controller first, as far as
the firmware allows, and come back at power-off:

	USB: the chipset's USB 2.0 ports 0x3fff and USB 3 ports 0xf go to the xHCI controller at 0000:00:14.0
	USB: bus 2 is the EHCI 1.0 controller at 0000:00:1d.7: 6 ports, 3 companion controllers, polled
	USB: bus 3 is the UHCI controller at 0000:00:1d.0: 2 ports, polled
	USB: bus 6 is the OHCI 1.0 controller at 0000:00:12.0: 3 ports, polled, taken from the firmware

An EHCI controller keeps the high-speed devices and hands the others to
its companion, whose bus then names them; one with no companion leaves
them:

	USB: 2-3: a low- or full-speed device, handed to the companion controller
	USB: 4-1: QEMU USB Hub (0409:55aa, QEMU), hub, full speed
	USB: 2-3: the device could not be set up: it is a low- or full-speed device, and the controller has no companion for it

Hubs, keyboards, mice and tablets work on them as on xHCI. USB disks on
them are not read yet, and say so:

	USB: 2-1: interface 0: disks on EHCI controllers are not read yet

With the *dbc* flag the first controller with a Debug Capability turns
it on, and the console goes there as well (ADR 0160); each controller
says what it did with its own:

	USB: bus 1 has no Debug Capability, so the console is not on it
	USB: bus 2: the Debug Capability is on, waiting for a debug host
	USB: bus 2: a debug host is connected
	USB: bus 2: the debug host on port 3 reads the console

See *DEBUG CAPABILITY CONSOLE* in *radix-debug*(7).

# NETWORK

The PCI scan hands each virtio network card to its driver, which gives
it a kernel thread, _net0_, _net1_ and on, up to eight cards. Each card
has a TCP/IP stack of its own in the kernel, on smoltcp (ADR 0180). The
driver copies each frame between the stack and slots of DMA memory that
belong to the card, 256 for receiving and 256 for sending (ADR 0181), and
lets the host make checksums and cut and join large packets if it can
(ADR 0674). The card's queues raise one MSI-X interrupt, which wakes the
thread; the thread also wakes when the stack has a timer due, and every
10 ms otherwise.

	Net: net0 is a virtio network card at 0000:00:03.0, MAC 52:54:00:12:34:56, 256 receive and 256 transmit slots, MSI-X vector 0x52
	Net: net0 has the address 10.0.2.15/24, through the router 10.0.2.2

So far the stack answers ARP and pings, and the kernel's own code pings
with it: there are no sockets for programs yet (Phase 12a). The first
card takes the address of the *ip* and *gateway* flags, and the others
none. *selftest=net* pings the router four times from the first card,
giving it QEMU's user-network address, 10.0.2.15/24 through 10.0.2.2,
when the flags gave it none. The *net* boot case of *ob*(1) runs it
behind QEMU's VT-d unit:

	Net: 10.0.2.2 answered ping 1 in 7.792 ms
	selftest net: passed; the router answered 4 pings, the fastest in 1.390 ms

With *e1000=program*, an e1000 or e1000e card behind the IOMMU gets its
interface at boot, down, and is left for *e1000d*(8). Its bus mastering
stays off until Spark opens it for e1000d; then e1000d runs the kernel's own
driver for it, and the card's frames go through a link the two share
(*radix-device*(2)). If e1000d ends, the kernel stops the card before
it frees the card's memory, and the interface is down until Spark has
started e1000d again:

	Net: net1 is an Intel 82540EM network card at 0000:00:04.0, left for a driver program (e1000=program)
	Device: 0000:00:04.0 is open for spark
	Net: net1 is attached to its driver, e1000d, MAC 52:54:00:12:34:57

# REAL HARDWARE

The reference machine is a Dell Inspiron 15 5570. Before booting Dukovo on
it, set *SATA Operation* to *AHCI* and turn *Secure Boot* off in the
firmware setup (F2), or put the firmware in setup mode and enroll Dukovo's
certificate (*secureboot*(8)), then choose the USB stick in the one-time boot menu
(F12). It has no serial port: the boot log appears on the screen under
UEFI and under legacy BIOS boot, and after a crash the next boot shows the
end of the previous one. The handbook chapter "Supported hardware" lists
the steps of a smoke test and its results.

# SEE ALSO

*spark*(8), *sysupdate*(8), *secureboot*(8), *dukovo-start*(5), *radix-sysfs*(5), *radix-processes*(7), *radix-debug*(7), *radix-crashes*(4), *dumps*(8), *radix-capabilities*(7), *radix-scheduling*(7), *ob*(1), *dukovo.toml*(5), *rgrub-setup*(8), *serial*(8), *serial-console*(8)

The Multiboot2 specification:
https://www.gnu.org/software/grub/manual/multiboot2/

The ACPI specification, version 6.5: https://uefi.org/specifications

The Intel Virtualization Technology for Directed I/O Architecture
Specification, revision 4.1:
https://www.intel.com/content/www/us/en/content-details/774206/intel-virtualization-technology-for-directed-i-o-architecture-specification.html
and the AMD I/O Virtualization Technology (IOMMU) Specification, 48882,
revision 3.10: https://www.amd.com/content/dam/amd/en/documents/processor-tech-docs/specifications/48882_IOMMU.pdf
