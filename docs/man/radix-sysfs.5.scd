radix-sysfs(5) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

radix-sysfs - the kernel's view of the hardware and its settings, one
value per file in /kernel

# DESCRIPTION

A *sys* filesystem, which Spark mounts at _/kernel_ (*spark*(8)), with
_/sys_, Linux's name for it, a link to it (*radix-files*(7)), holds the
kernel's view of the hardware and its settings, one value per file, each
ending in a newline, but for the bytes of a HID device's report descriptor
and of the firmware's ACPI tables. Its files are read-only (*EROFS*), but for
the few that ask the kernel for something, such as a disk's _locate_ and
_remove_: root writes those, and services and apps have all of _/kernel_
read-only. Every file is made when it is opened, and its size in *stat* is
0 until then, so read a file to its end rather than by its size; an ACPI
table's file says its length.

Wherever Linux has the same thing, the path beneath the folder and the
format are Linux's, so that ported tools find it where they look through
the link: *lspci* reads _/sys/bus/pci/devices_, *lsblk* reads
_/sys/block_. The files at the top, _version_, _cmdline_ and _cpus_, are
Radix's own.

This page describes _/kernel_ as of Phase 11 of the roadmap; later phases
add devices and settings, and settings that can be changed.

# FILES

_/kernel/version_
	The kernel's name and version, and the Dukovo release it is part
	of: *Radix 1.0.0-alpha.2 (Dukovo Server 1.0.0-alpha.2)*. The C library gives the
	second word as the release, and the whole line as the version, in
	uname(3)'s *struct utsname*.

_/kernel/cmdline_
	The kernel command line the boot loader gave (*dukovo-boot*(7)).
	Under lockdown the flags it refused are left out, so that the
	programs that read their flags here do not take them either; the
	kernel log has the line whole.

_/kernel/security/lockdown_
	Whether the kernel is locked down under Secure Boot (*LOCKDOWN* in
	*dukovo-boot*(7)): the levels, with the kernel's in brackets, as
	Linux's file has them. *none [integrity]* under lockdown, *[none]
	integrity* otherwise. Radix has no *confidentiality* level, so
	Linux's third word is not there. The file is read only, since nothing
	lowers lockdown until the machine restarts; *spark*(8) reads it to
	decide which services may drive a card, and *secureboot*(8) shows it as
	the status's *Lockdown* line.

_/kernel/device_changes_
	How many times the devices the kernel shows have changed since it
	started (ADR 0821): a file of _/devices_ that came or went, such as
	a disk, a partition or a terminal; a medium that went into a drive
	or came out, and a drive's eject button; a USB device plugged in or
	unplugged, or what the files here say of one; a sound output that
	came or went; and a filesystem mounted or unmounted. A service
	waits on it in place of looking at its devices again and again:
	*poll*(2) finds the file readable while the count is not the one
	this open of it read last. So a program reads the count, looks at
	what it cares for, and polls; a change made at any time after the
	read ends the poll, and the count says that something changed, not
	what. A read gives the count as a line, and nothing, as at the end
	of a file, while the count is still the one it gave. The file
	cannot be written or sought in. *volumed*(8), *audiod*(8) and
	*brailled*(8) wait on it. Radix's own: Linux tells udev of each
	change in a message.

_/kernel/supply_changes_
	How many times a power supply has changed since the kernel started
	(ADR 1136): an AC adapter went online or offline, a battery's
	status (_Charging_, _Discharging_, _Full_ or _Not charging_) or
	whole percent changed, a battery came or went, or a UPS did one of
	these. Read and polled as _/kernel/device_changes_ is, with a count
	of its own: a program reads the count, reads the files of
	_/kernel/class/power_supply_, and polls, and a change made at any
	time after the read ends the poll. The first look at an adapter or
	a battery is not a change, and a look that finds the same status
	and percent counts nothing, so a notify of the firmware that
	changes nothing does not move it. The kernel looks at a battery
	again when the firmware notifies it, when it notifies an adapter
	(much firmware notifies only the adapter when the charger is
	pulled), and on a timer while a battery is charging or
	discharging: every 60 seconds, every 20 under 10 percent. A
	battery that is full or not charging has no timer. While the
	machine sleeps a battery is looked at every ten minutes. Radix's
	own.

_/kernel/test/acpi-method_
	Only in a kernel started with *selftest=acpi-method* (*radix-debug*(7)),
	which only boot tests do: a file of the root's, mode 200. The path of
	a method of the firmware's AML written to it, as _\_SB.TEST.LIDC_,
	is run in the thread _acpi-notify_, and the write ends once it has
	run. It fails with *ENOENT* for a path that names no method and with
	*EIO* for one that fails, or that does not end in five seconds. With
	a number of milliseconds after the path, as _\_SB.TEST.LIDO 3000_, the
	write ends at once and the method runs that much later, counted from
	when the machine sleeps if it is about to. Radix's own, for the
	*acpi-power* and *power-sleep* tests of *ob*(1).

_/kernel/test/ps2-pad_
	Only in a kernel started with *selftest=ps2-pad* (*radix-debug*(7)),
	which only boot tests do: a file of the root's, mode 200. What is
	written to it is a kind of simulated PS/2 device, as _synaptics-image_
	or _elantech-4_, which stands in for the device on the controller's
	second port and is probed as a real one would be; _play_ and the name
	of a stream of that device, as _play two-fingers_, which the device
	sends as its packets would come; or _device_, which gives the port
	back to the device that is really there and probes it. A write ends
	once the probe has ended or the stream has been read. It fails with
	*ENOENT* for a kind or stream that has no such name, with *EINVAL*
	for _play_ before a simulated device stands in, with *ENOTSUP* when
	no thread reads the port (the second port is off), and with *EIO*
	when the thread does not answer in five seconds. Radix's own, for the
	*input-ps2-pads* test of *ob*(1).

_/kernel/boot/times_
	How long starting took before Spark (ADR 0474), in nanoseconds, a line
	each, where it is known: *firmware_ns* and *loader_ns*, from the
	firmware's Basic Boot Performance Table (ACPI's FPDT), how long the
	firmware took to start the boot loader and how long the loader took,
	to the end of the firmware's boot services, which the kernel reads
	only where the UEFI memory map keeps the table for the firmware; and
	*spark_ns*, when the kernel started Spark, by its own clock, since the
	kernel started. A computer whose firmware keeps no such table shows
	the last line alone. *startup*(8) reads it. Linux shows the first two
	at _/sys/firmware/acpi/fpdt/boot/_.

_/kernel/boot/memtest_
	The result of the memory test that *memtest*=once ran at this start
	(*dukovo-boot*(7)), there only when it ran: a line each, *result
	passed* or *result errors*; *complete yes*, or *complete no* when it
	stopped after an hour; *tested* and *total*, the bytes it tested and
	the bytes the kernel manages; *errors*, the words that read back
	wrong; *seconds*; *retired*, the pages it took out of use; then a
	line *bad* _first_ _last_ _errors_ for each range of pages with
	errors, at most 64, the first and last byte in hexadecimal.
	*hardware*(8) records it and raises an alert when it found errors.

_/kernel/cpus_
	The CPUs online.

_/kernel/block/_*name*_/size_
	The size of a disk or partition in 512-byte sectors, whatever its
	block size, as on Linux.

_/kernel/block/_*name*_/ro_
	*1* if the device is read-only, *0* if not.

_/kernel/block/_*name*_/removable_
	For a disk: *1* for a drive whose medium comes and goes, such as a
	card reader's slot, a floppy drive or a USB stick that says its
	medium is removable, *0* for any other, as on Linux (ADR 0430). With
	no medium in it, the drive's _size_ is *0*.

_/kernel/block/_*name*_/diskseq_
	For a disk: a number that no other disk has had since the machine
	started, higher than that of each one found before it, as on Linux.
	A stick that is pulled out and plugged in again has another number,
	though its name be the same. Linux also moves it when a drive's medium
	changes, which _media_changes_ counts here.

_/kernel/block/_*name*_/media_changes_
	For a drive whose medium comes and goes: how many times a medium
	went in or came out since the drive was found. *volumed*(8) mounts
	and unmounts when it moves, and _/kernel/device_changes_ moves with
	it. Radix's own: Linux tells udev instead.

_/kernel/block/_*name*_/disc_
	For a CD, DVD or Blu-ray drive (ADR 0431): what is in it. *none*
	for no disc; *unreadable* for a disc the drive cannot read; or the
	disc's kind, as MMC's profiles name it (*cd-rom*, *cd-r*, *cd-rw*,
	*dvd-rom*, *dvd+r*, *dvd-r-dl*, *bd-rom*, *bd-re* and the others),
	and what it holds: *data*, *audio* for a music CD, *mixed* for a CD
	of both, or *blank*. Only a disc of data is read: with any other,
	the drive's _size_ is *0*, and *audiocd*(1) reads the tracks of a
	disc of audio. Radix's own: Linux's udev has it as
	_ID_CDROM_MEDIA_ and its kin.

_/kernel/block/_*name*_/formats_
	For a floppy drive, PC or USB (ADR 0436): the sizes of disk it
	formats, as *floppy*(1) names them, on one line: *1.44M 720K* for a
	3.5-inch high-density drive, *720K* for a double-density one.
	Radix's own.

_/kernel/block/_*name*_/eject_requests_
	For a CD, DVD or Blu-ray drive (ADR 0432): how many times its eject
	button was pressed while its disc was locked in, as the drive says
	in its media events. The drive keeps a mounted disc in when its
	button is pressed; *volumed*(8) unmounts the disc and ejects it when
	the count moves. Radix's own: Linux tells udev of a press as
	_DISK_EJECT_REQUEST_.

_/kernel/block/_*name*_/partition_, _start_
	For a partition: its number in its disk's table, the one its name
	ends in, and its first sector on the disk, in 512-byte sectors. A
	partition has these instead of a _queue_ directory, as on Linux,
	whose tools read the queue of the partition's disk.

_/kernel/block/_*name*_/parttype_
	For a partition: its type, as *lsblk*(8)'s PARTTYPE and *blkid*(8)
	give it: its MBR type byte in hexadecimal (*0x0c*, *0xef*), or its
	GPT type's GUID in lowercase
	(*c12a7328-f81f-11d2-ba4b-00a0c93ec93b* for an EFI system
	partition). Linux has it only through udev; Radix has it here.

_/kernel/block/_*name*_/partuuid_
	For a partition: what tells it apart from every other, as
	*lsblk*(8)'s PARTUUID and *blkid*(8) give it: a GPT partition's own
	GUID in lowercase, or for an MBR partition its disk's signature and
	its number in hexadecimal (*1c2a6bd5-01*). A UEFI device path names a
	partition's disk by it, so *sysupdate*(8) makes the firmware's entry
	for the boot manager from it and this folder's _partition_, _start_
	and _size_, holding the EFI system partition and not its disk. Linux
	has it only through udev; Radix has it here.

_/kernel/block/_*name*_/device/model_, _serial_, _firmware_rev_
	For a SATA, NVMe or USB disk or an SD card: its model, serial number and firmware
	revision, as it gives them, without the padding. A virtio disk whose
	hypervisor gives it a serial number (QEMU's _serial=_) has that, up
	to 20 bytes, and an empty model and firmware. A USB disk's model
	is its SCSI vendor and product, its firmware its SCSI revision, and
	its serial number its USB device's, as udev's *ID_SERIAL_SHORT* has
	it, up to 64 bytes. An SD card's model is its product's name, its
	serial number the CID's in hex (_0xdeadbeef_) and its firmware the
	CID's revision (_1.0_), which Linux has as _name_, _serial_ and
	_prv_; an empty slot has none (ADR 0437). Linux has these for
	an NVMe disk; for a SATA disk it cuts the model to 16 characters and
	keeps the serial number elsewhere. A tool that must write to one
	particular disk should find it by its serial number, since disk names
	follow the order the controllers are found in.

_/kernel/block/_*name*_/transport_
	For a disk or a drive: how it is attached, in the words of lsblk's
	TRAN: *sata*, *ata*, *nvme*, *usb*, *mmc* for an SD card, *virtio*,
	and *scsi* for a disk of a hypervisor's SCSI adapter; *raid* for a
	volume of a RAID controller. Missing for a floppy drive, a partition
	and an unlocked volume. Linux has it only through udev; Radix has it
	here (ADR 0750).

_/kernel/block/_*name*_/queue/logical_block_size_, _physical_block_size_
	The sizes in bytes of the device's logical blocks, the least it
	reads or writes (*512*, or *4096* for a disk with 4 KiB sectors),
	and of the blocks it writes without reading first (*radix-block*(2)).
	Offsets and sizes elsewhere stay in 512-byte sectors, as on Linux.

_/kernel/block/_*name*_/queue/minimum_io_size_, _optimal_io_size_
	The smallest write it prefers, its physical block size, and the
	size it does best, *0* as it does not say.

_/kernel/block/_*name*_/queue/rotational_
	*1* for a hard disk, or a disk that does not say; *0* for a solid
	state disk.

_/kernel/block/_*name*_/queue/discard_granularity_, _discard_max_bytes_
	Its logical block size, and the most bytes one discard (TRIM)
	covers, if the device discards; *0* and *0* if not.

_/kernel/block/_*name*_/stat_
	For a disk: what it has done since it was found, as the 17 numbers
	of Linux's _/sys/block/_*name*_/stat_, in its order and widths:
	reads, reads merged, sectors read, milliseconds reading; the same
	four of writes; requests in flight, milliseconds with one or more in
	flight, and milliseconds of every request added up; the same four of
	discards; flushes and milliseconds flushing. Sectors are of 512
	bytes. Radix merges no requests, so those numbers are *0*; a call
	that moves many buffers at once counts as one request. *iostat*(1)
	reads it.

	Disks and partitions are named as Linux names them: _vda_, _vdb_ for
	virtio disks, _sda_, _sdb_ for SATA and USB disks, _nvme0n1_ for the first
	namespace of the first NVMe controller, _mmcblk0_ for the first SD
	card reader's first slot, _vda1_ for the first partition of _vda_ and _nvme0n1p1_ for the
	first of _nvme0n1_. Linux puts a
	partition's directory inside its disk's (_/sys/block/vda/vda1_) and
	lists both in _/sys/class/block_; Radix lists both here.

_/kernel/block/_*name*_/bay_
	For an NVMe or SATA disk: where it is and what can be done there, a
	word and its value a line. *slot* _number_ for an NVMe disk in a
	slot whose card may come and go, or *port* _number_ for a SATA disk
	(an NVMe disk elsewhere has neither); *controller* _address_, the
	PCI address of its controller; *light* *npem*, *slot*, *ahci* or
	*none*, whose light shows where it is; *locate* *1* while that light
	is on, else *0*; and *removable* *1* if the disk can be taken out
	while the machine runs, else *0*. Anyone may read it. Radix's own,
	as are the next two files. A disk behind a RAID controller has its
	bay in _/kernel/raid_.

_/kernel/block/_*name*_/locate_
	For a disk whose bay has a light: *1* while the light is on, else
	*0*. Root writes *1* to turn it on and *0* to turn it off. It stays
	on until it is turned off or the disk is out of its bay.

_/kernel/block/_*name*_/remove_
	For a disk that can be taken out: root writes *1*, and the kernel
	lets the disk go. It empties the disk's cache, stops it and takes it
	out of _/devices_; with an NVMe card, every disk on the card goes.
	The write ends when that is done, which may take a minute. It fails
	with EBUSY while something uses the disk, or another disk on its
	card; with ENOTSUP for a disk it cannot let go of; and with EIO when
	it did not work, and the log says why. *storage remove* (*storage*(8))
	writes it.

_/kernel/bus/pci/rescan_
	Root writes *1*, and the kernel looks again for cards in the slots
	and for disks on SATA ports, and sets up those that are not in use,
	such as one that was let go of and left in. The write ends when that
	is done.

_/kernel/bus/pci/slots/_*number*_/address_, _adapter_, _state_, _power_
	A slot whose card may come and go: the address of the card's place,
	as _ssss:bb:dd_; *1* while a card is in it, else *0*; what the slot
	is doing, *empty*, *off*, *starting*, *on*, *stopping* or *fault*;
	and *1* while the card is switched on, else *0*. Root writes *1* to
	_power_ to switch the card on and *0* to switch it off, which is
	refused while something uses a disk of the card or one behind a PCIe
	switch on it, and for a card whose driver cannot let go of it, as
	that of a switch cannot; the log names what kept it.

_/kernel/bus/pci/slots/_*number*_/latch_, _attention_
	Where the slot has them: *1* while the latch that holds the card is
	open, else *0*; and the slot's attention light, *0* off, *1* on or
	*2* blinking, which root may write.

_/kernel/bus/pci/devices/_*address*_/vendor_, _device_
	The PCI function's vendor and device IDs, in hexadecimal with four
	digits: *0x1af4* and *0x1001* for a virtio block device as QEMU
	offers it (*0x1042* when it has no legacy interface).

_/kernel/bus/pci/devices/_*address*_/class_
	Its class code, the base class, subclass and programming interface,
	in hexadecimal with six digits: *0x010000* for a SCSI-like storage
	controller, *0x010601* for an AHCI one, *0x010802* for an NVMe one.

_/kernel/bus/pci/devices/_*address*_/revision_
	Its revision, in hexadecimal with two digits: *0x02*.

_/kernel/bus/pci/devices/_*address*_/subsystem_vendor_, _subsystem_device_
	The vendor and model of the board around it, in hexadecimal with
	four digits: *0x1af4* and *0x1100* on QEMU. A bridge's are in its
	Subsystem ID capability; *0x0000* for a function that has none.

	A function's address is its PCI segment, bus, device and function,
	as Linux writes it: _0000:00:03.0_. Every function the kernel's scan
	found is listed, whether or not a driver uses it. *lspci*(8) reads
	them.

_/kernel/bus/pci/devices/_*address*_/numa_node_
	The NUMA node the function is closest to, in decimal, as Linux's
	file: *0* or *1* on a two-socket server. The firmware gives each
	PCI root bus a node (the proximity domain of its ACPI host bridge), and every
	function on that bus has it. The file reads *-1* when the node is not
	known: the firmware names none, the machine has no NUMA tables,
	ACPI is off (*aml=off*) or has not started. The scan finds every root
	bus, not only the first, so a second socket's devices are listed
	with the node they belong to.

_/kernel/bus/pci/devices/_*address*_/driver_, _/kernel/bus/pci/drivers/_*name*
	The kernel's driver that took the function, as Linux has it: a link to
	the driver's directory, which has a link back to each function it
	took. A driver has its crate's name, *radix-nvme* or *radix-ahci*, as
	in _/kernel/class/net/_*name*_/card_, a card left to a program has
	*program*, and a display that shows only the screen the firmware set
	up has *simple-framebuffer*, as on Linux. A function no driver took,
	or whose driver could not set it up, has no _driver_ (ADR 0668).

_/kernel/bus/pci/devices/_*address*_/bind_error_
	There only where a driver knows the function and could not set it up:
	the driver, a colon, a space and why, as _radix-ahci: its registers
	are not in memory_. The kernel's log tells of it too. Radix's own
	(ADR 0750).

_/kernel/bus/pci/devices/_*address*_/current_link_speed_, _current_link_width_, _max_link_speed_, _max_link_width_
	The PCIe link of the function, as Linux's files: the speed of a lane
	(*8.0 GT/s PCIe*, or *Unknown* for a link that is down) and how many
	lanes, as it runs now and the most the function can do. A card in a
	slot with fewer lanes, or of an older generation, runs below its most.
	A card may also slow its link while it has nothing to do. They are on
	each function with a link, not on those within the processor or the
	chipset.

_/kernel/bus/pci/devices/_*address*_/secondary_bus_number_, _subordinate_bus_number_
	On a PCI bridge, the first and the last bus behind it, in decimal: a
	function whose bus is between them is behind that bridge.

_/kernel/bus/pci/devices/_*address*_/error_state_
	*normal*, or *failed* after the function had a fatal PCIe error or a
	containment the kernel could not recover it from. A failed function's
	driver cannot use it until the machine restarts. Every function has
	it.

_/kernel/bus/pci/devices/_*address*_/aer_owner_
	Who handles the PCIe errors of a function that has the Advanced
	Error Reporting capability: *kernel*, when the firmware's \_OSC
	gave the kernel AER, or *firmware*, when the firmware kept it and
	reports them through its own error records (*/kernel/ras/errors*
	has them then, from the firmware).

_/kernel/bus/pci/devices/_*address*_/aer_dev_correctable_, _aer_dev_nonfatal_, _aer_dev_fatal_
	The errors the function reported since boot, as Linux's files of
	the same names: a line _Name count_ for each named bit of the
	error status register, in bit order (*RxErr*, *BadTLP*, *BadDLLP*,
	*Rollover*, *Timeout*, *NonFatalErr*, *CorrIntErr* and *HeaderOF*
	for the correctable ones; *DLP*, *SDES*, *TLP*, *FCP*, *CmpltTO*,
	*CmpltAbrt*, *UnxCmplt*, *RxOF*, *MalfTLP*, *ECRC*, *UnsupReq*,
	*ACSViol*, *UncorrIntErr* and the rest for the uncorrectable ones),
	a line _dev_cor_errs_bit[n] count_ (_dev_nonfatal_errs_bit[n]_,
	_dev_fatal_errs_bit[n]_) for a bit without a name, only when its
	count is not 0, and last _TOTAL_ERR_COR_, _TOTAL_ERR_NONFATAL_ or
	_TOTAL_ERR_FATAL_ with the number of reports. A report with
	several bits set counts each bit and the total once. They are on
	each function that has the capability. The errors the firmware
	reports through its own records are counted here too, from the
	record's registers.

_/kernel/bus/pci/devices/_*address*_/aer_rootport_total_err_cor_, _aer_rootport_total_err_nonfatal_, _aer_rootport_total_err_fatal_
	On a root port and a root complex event collector that has the
	capability: the number of error messages of each kind the port
	received from the devices below it since boot, as Linux's files,
	one number and a newline. *hardware*(8) shows each device's counts
	as _pcie_errors_ in *hardware devices --json*.

_/kernel/bus/pci/devices/_*address*_/label_, _index_
	On a function that the firmware's SMBIOS tables name as an enabled
	onboard device (their type 41), as Linux's files: the name the maker
	gives it, as *Integrated NIC 1 Port 1-1* or *Embedded SATA 1*, and
	which device of its kind it is, from *1*. Other functions have
	neither (ADR 0666). *hardware server* names a server's ports by
	them.

_/kernel/bus/usb/devices/_*name*_/idVendor_, _idProduct_, _bcdDevice_, _version_
	A USB device's vendor and product IDs and its release, in
	hexadecimal with four digits, and the USB version it speaks, as
	Linux writes it, with a space in front: *046d*, *c52b*, *1211* and
	*2.00*. Its device
	descriptor's other fields are in _bDeviceClass_, _bDeviceSubClass_,
	_bDeviceProtocol_ (two hexadecimal digits), _bMaxPacketSize0_ and
	_bNumConfigurations_; its configuration's in _bConfigurationValue_,
	_bNumInterfaces_, _bmAttributes_ and _bMaxPower_ (*100mA*).

	A device's _name_ is its bus and its ports from the root hub down, as
	Linux names it: _1-3.2_ for port 2 of the hub on root port 3 of bus 1.
	Each controller is a bus, numbered from 1 as the kernel finds them.

_/kernel/bus/usb/devices/_*name*_/busnum_, _devnum_, _devpath_, _speed_, _maxchild_
	Its bus; its number on the bus, from 2, each device set up taking
	the next one free, as on Linux; its ports, _3.2_; its speed in Mb/s,
	*1.5*, *12*, *480*, *5000* or *10000*; and a hub's ports, else *0*.

_/kernel/bus/usb/devices/_*name*_/power/runtime_status_
	*active*, or *suspended* while the kernel setting *usb.unused* has
	the device suspended as no driver runs it (*tune*(8), ADR 1184).

_/kernel/bus/usb/devices/_*name*_/removable_
	*removable*, *fixed* (soldered or built in) or *unknown*, as Linux's
	file: what the xHCI root port the device is on says, or its hub's
	descriptor. A device on a root port of an EHCI, OHCI or UHCI
	controller is *unknown*. Root hubs and interfaces have no such file.

_/kernel/bus/usb/devices/_*name*_/manufacturer_, _product_, _serial_
	Its strings, read when it was set up, for those it has.

_/kernel/bus/usb/devices/_*name*:*c*.*i*_/bInterfaceNumber_, _bInterfaceClass_, _driver_
	Interface _i_ of its configuration _c_: its descriptor's fields, as
	Linux shows them (_bInterfaceNumber_, _bAlternateSetting_,
	_bNumEndpoints_, _bInterfaceClass_, _bInterfaceSubClass_,
	_bInterfaceProtocol_), and _driver_, a link to the driver that took
	it in _/kernel/bus/usb/drivers_: *hub*, *usbhid*, *usb-storage*,
	*uas*, *cdc\_acm*, *ftdi\_sio*, *cdc\_ether*, *cdc\_ncm*,
	*ax88179\_178a* or *snd-usb-audio*.

_/kernel/bus/usb/devices/_*name*:*c*.*i*_/ttyUSB_*n*, _tty/ttyACM_*n*
	The terminal a serial port's interface is, where Linux shows it: an
	FTDI chip's, _/devices/ttyUSB_*n*, as a folder in the interface's
	own; a CDC-ACM device's, _/devices/ttyACM_*n*, in its _tty_ folder.
	*brailled*(8) finds a braille display's terminal so (ADR 0326).

_/kernel/bus/usb/devices/usb_*n*
	Bus _n_'s root hub: _busnum_; _devnum_ *1*; _devpath_ *0*; _speed_ and
	_version_, *5000* and *3.00* when some of its ports are USB 3's;
	_maxchild_, the controller's root ports; _bDeviceClass_ *09*;
	_product_, *xHCI Host Controller*; and _serial_, the controller's
	PCI address. Linux gives a root hub the Linux Foundation's IDs;
	Radix gives it none. *lsusb*(8) reads all of these (ADR 0230).

_/kernel/bus/hid/devices/BUS:VENDOR:PRODUCT.N/report_descriptor_, _place_, _input_
	A directory for each HID device whose report descriptor a driver
	keeps, named as Linux names a HID device: its bus (*0003* for USB,
	*0018* for I2C), its maker's number and its model's number, four
	upper-case hexadecimal digits each, and a number the kernel gave it,
	counted from *0001* and never given again, as *0018:04F3:30C4.0001*.
	_report_descriptor_ is the bytes the device gave to say what its
	reports hold, unchanged and with no newline after them, which anyone
	may read. _place_ is where it is plugged in: *i2c-1-002c* for the
	device at address 2c on I2C bus 1, *usb-1-2/0* for interface 0 of the
	USB device at port 2 of bus 1. _input_, only for a device the kernel
	reads input from, is the N of its input device, _/devices/input/N_.
	A device whose descriptor the kernel could not keep, for lack of
	memory or because it keeps those of 32 devices already, has no
	directory, and the log says so; the device works all the same. The
	directory goes with the device. *hardware inputs --hid* prints it.

_/kernel/bus/i2c/devices/i2c-0/name_
	When the kernel drives the chipset's SMBus controller (ADR 0206),
	its adapter's name, as Linux gives it: *SMBus I801 adapter at 0700*
	for Intel's, with its I/O port in hexadecimal, or *SMBus PIIX4
	adapter port 0 at 0b00* for that of AMD's FCH.

_/kernel/bus/i2c/devices/0-00_*nn*_/name_, _eeprom_
	A memory module's SPD EEPROM on the SMBus, at address *nn*
	(*50* to *57*), found as Linux finds them, by the memory's kind in
	the SMBIOS tables (ADR 0232): _name_ is the kind of EEPROM, as Linux
	names its driver, *spd* (DDR3 and older), *ee1004* (DDR4) or
	*spd5118* (DDR5); _eeprom_ is its bytes, 256, 512 or 1024 of them,
	read from the module the first time the file is opened, which takes
	up to a second, and kept. A read that fails is an I/O error.
	*hwinfo*(8) decodes them.

_/kernel/bus/i2c/devices/i2c-_*n*_/name_
	Each I2C bus of a DesignWare controller, Intel LPSS's or AMD's,
	numbered from *1* in the order the kernel found them (ADR 0234):
	*Synopsys DesignWare I2C adapter*, as Linux names it.

_/kernel/bus/i2c/devices/i2c-_*HID*:*nn*_/name_
	Each device the firmware names on one of those buses, by its ACPI
	name, as Linux names it: its _\_HID_ and its place among the devices
	of that _\_HID_ on the buses, in hexadecimal, as *PNP0C50:00*.

_/kernel/firmware/microcode_
	What became of the CPU microcode the boot loader gave the kernel,
	there only when it gave some (ADR 0468), a line each: *size*, the
	module's bytes; *vendor*, whose microcode this CPU reads from it:
	*intel*, *amd* or *other*; *updates*, how many Intel updates or AMD
	patches of that vendor it holds; *result*:
	*applied*, *current* (the processor runs that revision or a newer
	one), *unmatched* (no update is for this processor), *unsupported*
	(neither an Intel nor an AMD processor), *hypervisor* (the update did not take
	effect under a hypervisor, which keeps its own), *damaged* (data that
	failed its checks; none of it is used) or *refused* (the processor
	did not take it); *revision*, the revision the processor runs; and
	with *refused*, *refused*, the revision it was asked to take. The
	health check of *sysupdate*(8) reads it.

_/kernel/firmware/acpi/tables/_*signature*
	Where the firmware has ACPI tables, a file for each table its XSDT
	lists (its RSDT, when its RSDP names no XSDT), and for the DSDT
	and the FACS that the first FADT points to, as Linux's
	_/sys/firmware/acpi/tables_ has them: *APIC*, *DSDT*, *FACP*, *FACS*,
	*MCFG*, *SSDT*. A signature that more than one table has numbers each
	of them from *1*, *SSDT1*, *SSDT2*, in the order the firmware lists
	them. A file holds the table's bytes as the firmware gave them, its
	header and a checksum that does not add up included, read from the
	firmware's memory each time it is read; only root may read it, as
	Linux's are. A table whose address or length is not in memory the
	firmware's memory map lists, or whose signature is not four printable
	characters, is left out, and the log says how many. They are what a
	report of a machine's firmware needs.

_/kernel/firmware/slots_
	The system slots the firmware's SMBIOS tables list (their type 9),
	where there are tables (ADR 0666): a line for each, in their order,
	of five fields split by tabs: the slot's name on the case (*PCIe
	Slot 3*), its type as dmidecode names it (*PCI Express 3 x16*,
	*M.2 Socket 3*, *OCP NIC 3.0 Small Form Factor (SFF)*), its width
	(*x16*, *x8*, *32 bit*, *unknown*), its use when the machine started
	(*available*, *in-use*, *unavailable* or *unknown*) and the PCI
	address of the device in it (*0000:3b:00.0*). A field the tables do
	not give is *-*; a tab or other control character in a name is
	*?*. *hardware server* reads it to say which card is in which
	slot.

_/kernel/firmware/memmap/_*n*_/start_, _end_, _type_
	The firmware's memory map, as the boot loader gave it to the kernel,
	a directory a range numbered from *0* in its order, as Linux's
	_/sys/firmware/memmap_: the range's first and last byte, in
	hexadecimal (*0x0* and *0x9fbff*), and its type, in Linux's names:
	*System RAM*, *Reserved*, *ACPI Tables*, *ACPI Non-volatile Storage*
	or *Unusable memory*. *lsmem*(1) reads it.

_/kernel/fs/btrfs/_*uuid*_/label_, _disks_, _missing_, _missing\_disks_, _behind_, _profiles_, _devices_
	A directory for each Btrfs filesystem mounted, named by its ID as
	Linux's _/sys/fs/btrfs_ names it (*2f3c9a61-0b7e-4d2a-9c11-5e8f0a7d4b23*),
	and read anew each time a file is opened (ADR 0484): its label, or an
	empty line; how many disks it has; how many of them are missing,
	missing at the mount or failed since (ADR 0153), so that it holds a
	second copy of nothing they held until each is replaced; the device
	ID of each of those, one a line, by which *replace*(8) takes it; how
	many missed changes, which are read last until a scrub catches them up;
	how its block groups keep their copies; and the disks and partitions
	it is on now, a name of _/devices_ a line, as Linux's _devices_
	folder has them, so that anyone may tell which disks a volume uses
	without opening them. *metricsd*(8) watches the counts, and raises an
	alert when a disk is missing. *storage*(8) reads all of them.

	*profiles* has a line for each kind of block group the filesystem
	has: *data*, *metadata* and *system*, in that order, and after the
	kind the profile of its chunks: *single* (one copy), *dup* (two
	copies on one disk), *raid0*, *raid1*, *raid1c3*, *raid1c4*, *raid10*,
	*raid5* or *raid6*, as *btrfs filesystem df* names them. While a
	balance (*balance*(8)) converts a kind from one profile to another, some
	of its chunks have the old profile and some the new, and the line has
	both: always in the order *single*, *raid0*, *raid1*, *dup*,
	*raid10*, *raid5*, *raid6*, *raid1c3*, *raid1c4*, which is not the
	order of the conversion. A kind with no chunk has no line.

```
data raid1
metadata raid1
system raid1
```

```
data single raid1
metadata dup
system dup
```

_/kernel/fs/space_
	How full each filesystem mounted is (ADR 0484), a line each in the
	order of _/processes/mounts_: where it is mounted, escaped as there;
	the size of its blocks in bytes; how many blocks it has and how many
	are free; and how many files it can hold and how many more, *0* for a
	filesystem that keeps no count, such as FAT. The kernel's own
	filesystems and FUSE ones are left out. A service's view holds
	_/kernel_ but not every mount, so *metricsd*(8) reads the space of
	each here rather than by *statvfs*(3).

	```
	/ 4096 7864320 5242880 0 0
	/volumes/backup 4096 488378646 401235117 0 0
	```

_/kernel/tpm/version_, _maker_, _firmware_, _interface_
	On a machine whose TPM 2.0 the kernel drives (*radix-tpm*(4)):
	*2.0*; its maker's four characters, as *INTC*; its firmware's
	version, as *403.1.0.0*; and *crb* or *tis*.

_/kernel/tpm/held_
	*1* while an open file of _/devices/tpm0_ holds the TPM, else *0*.

_/kernel/tpm/event-log_
	The firmware's event log of the start, as the startup stub left it:
	a TCG2 crypto-agile log, empty when there is none. Only root reads
	it.

_/kernel/raid/_*n*_/controller_
	Radix's own (ADR 0664): a RAID controller the kernel drives
	(*megaraid*(4)), *n* its number, 0 first, in PCI order. The folder is
	there only when there is a controller. Every file but _control_ and
	those in _health_ and _test_ shows what the controller last said,
	which its thread asks again after each change, after each burst of
	events and every 30 seconds while a task runs, so reading never waits
	on the controller. All but _control_ are read-only.

	Two forms of line are used. A key line is a key, a space and a value,
	which is the rest of the line and may hold spaces. A record line is
	one record, its fields separated by a TAB, each *key*=*value*. A
	field the kernel does not know is *-*. A reader ignores keys it does
	not know and does not depend on the order of fields. Numbers are
	decimal, sizes are in bytes and temperatures in whole degrees C.

	_controller_ has key lines: *model*, the product name (*PERC H740P
	Mini*); *serial*; *package*, the firmware package version, and
	*firmware*, its application version or *-*; *interface*, *mfi* or
	*fusion*; *chip*, from *SAS1078* to *SAS3908*; *pci*, the PCI
	address; *numa*, the NUMA node or *-*; *cache*, the bytes of cache
	memory or *-*; *mode*, *raid* (volumes and no pass-through disks),
	*hba* (pass-through disks only, or nothing) or *mixed*; *battery*,
	*none*, *battery*, or *other* for a module of a type the kernel does
	not know (a CacheVault among them); *temperature*, the
	controller's own, or *-*; *state*, *operational* or *fault*; *fault*,
	the firmware's fault code in hexadecimal when the state is *fault*,
	else *-*; *volumes*, *degraded* and *offline*, how many volumes there
	are, how many are degraded or partly so and how many are offline;
	*disks*, *critical* and *failed*, how many physical disks are there,
	how many the controller calls critical (predicted to fail) and how
	many have failed; and *commands*, how many commands the driver keeps
	in flight. What a volume can be made of: *levels*, the levels the
	controller makes, comma-separated, as _volumes_ names them; *jbod*,
	*yes* when it passes disks through beside its volumes, else *no*;
	*max-disks*, the most disks in one span; *max-spans*; *max-volumes*;
	and *stripe-min* and *stripe-max*, in bytes; each or *-*. And
	*foreign*, how many setups of other controllers its disks hold, or
	*-*.

	```
	model PERC H740P Mini
	interface fusion
	chip SAS3508
	pci 0000:3b:00.0
	mode mixed
	battery battery
	state operational
	fault -
	volumes 1
	```

_/kernel/raid/_*n*_/volumes_
	A record line for each volume, by target. Fields: *target*, the
	volume's target ID; *name*, or *-* when it has none; *level*, one of
	*raid0*, *raid1*, *raid5*, *raid6*, *raid00*, *raid10*, *raid50*,
	*raid60*, *raid1e* and *other*; *size*; *stripe*, the stripe size or
	*-*; *state*, *optimal*, *partly-degraded*, *degraded* or *offline*;
	*write*, the write policy in force, *back* or *through*;
	*default-write*, the policy set for the volume (*back* set while
	*write* is *through* means the battery forces it); *read*, *ahead* or
	*none*; *disk-cache*, *on*, *off* or *default*; *disks*, the device
	IDs of its member disks, comma-separated, in span order; *os*, the
	*sd* name it has, or *-*; *task*, *none*, *check*, *init*,
	*background-init* or *reconstruct*; *percent* and *elapsed*, the
	task's progress, 0 to 100, and the seconds it has run, or *-*; and
	*consistent*, *yes* when the parity or the copies are known to match,
	*no* when not, or *-*.

_/kernel/raid/_*n*_/disks_
	A record line for each physical disk, by device ID. Fields: *id*, the
	device ID; *enclosure*, the enclosure's device ID, or *-* for a disk
	attached directly; *index*, the enclosure's index, 0 first, or *-*;
	*slot*, in its enclosure; *state*, one of *unconfigured-good*,
	*unconfigured-bad*, *hot-spare*, *offline*, *failed*, *rebuilding*,
	*online*, *copyback*, *jbod* and *other*; *interface*, *sas*, *sata*,
	*nvme* or *-*; *media*, *hdd*, *ssd* or *-*; *vendor*, *model*,
	*serial* and *revision*, as INQUIRY gives them; *size*, as the
	controller uses it, and *raw-size*; *media-errors*, *other-errors*
	and *predictive*, counts; *smart-alert*, *yes* when the controller
	flags the drive's own failure prediction, else *no*; *temperature*,
	or *-*; *volume*, the target ID of the volume it is in, or *-*;
	*spare*, *global*, *dedicated* or *-*; *os*, the *sd* name when the
	disk is passed through, or *-*; *task*, *none*, *rebuild*, *patrol*,
	*clear* or *copyback*; *percent* and *elapsed*, as in _volumes_;
	*foreign*, *yes* when it holds another controller's setup, else *no*;
	*spun-down*, *yes* when it was spun down to be taken out, else *no*,
	each or *-*; and *blink*, *on* while its bay's light blinks because
	_control_ was asked for it, else *off*.

	```
	id=0	enclosure=32	index=0	slot=0	state=online	interface=sas	media=hdd	volume=0	os=-
	id=4	enclosure=32	index=0	slot=4	state=jbod	interface=sata	media=ssd	volume=-	os=sdb
	```

_/kernel/raid/_*n*_/battery_
	The battery or flash module that keeps the controller's cache,
	absent when the controller's *battery* is *none*. Key lines: *type*,
	*battery* or *other*, as in _controller_; *state*, *optimal*, *charging*,
	*discharging*, *learning*, *degraded*, *failed* or *missing*;
	*charge*, in percent, or *-*; *temperature*, *voltage* in millivolts
	and *current* in milliamps (negative while it discharges), each or
	*-*; *learn*, *none*, *active*, *requested*, *failed* or *timed-out*;
	*write-through*, *yes* when a volume set to write back writes through
	now because of the battery, else *no*; and *flags*, the firmware's
	status bits that are set, comma-separated (*pack-missing*,
	*voltage-low*, *temperature-high*, *charging*, *discharging*,
	*learn-requested*, *learn-active*, *learn-failed*, *learn-timeout*,
	*i2c-errors*), or *-*.

_/kernel/raid/_*n*_/patrol_
	The controller's patrol reads, which look for blocks that have gone
	bad while the disks are idle; absent when it does not tell of them.
	Key lines: *mode*, *auto*, *manual* (only when asked) or *off*;
	*every*, the seconds from one to the next, *continuous* or *-*;
	*next-in*, the seconds to the next, or *-*; *state*, *stopped*,
	*ready*, *active* or *aborted*; and *runs*, how many have run, or *-*.

_/kernel/raid/_*n*_/foreign_
	A record line for each volume that the disks hold in a setup of
	another controller's, as disks moved here from another server do.
	Fields: *config*, which setup it is in, from 0; *name*, or *-*;
	*level* and *size*, as in _volumes_; *disks*, the device IDs of its
	disks that are here, comma-separated; *members*, how many it was made
	of, and *missing*, how many of them are not here; and *after*, the
	state an import would leave it in, *optimal*, *partly-degraded*,
	*degraded* or *offline*, by the controller's own reckoning, or *-*.

_/kernel/raid/_*n*_/events_
	The last 256 events the controller told of, a record line each,
	oldest first. Fields: *seq*, the sequence number; *time*, seconds
	since 2000-01-01 by the controller's clock, or *boot+N* when the
	controller counted N seconds since its own start; *class*, *debug*,
	*progress*, *info*, *warning*, *critical*, *fatal* or *dead*;
	*locale*, a comma-separated list of *volume*, *disk*, *enclosure*,
	*battery*, *sas*, *controller*, *config* and *cluster*; *code*, the
	event code in hexadecimal (*0x0051*); *volume*, *disk*, *enclosure*
	and *slot*, what the event names, each or *-*; *percent*, the
	progress it carries, or *-*; and *text*, the firmware's own
	description, or *-*. *text* is always last and may hold *=*.

_/kernel/raid/_*n*_/health/*id*_
	One file for each physical disk the controller has, in a volume or
	not, binary: the disk's health record, as *GET_HEALTH* writes it
	(*radix-block*(2)), 1032 bytes: a kind, 32 bits little-endian (1 for
	ATA, 2 for NVMe, 3 for SCSI), flags, 32 bits, and the record of 1024
	bytes. Unlike the others it is read anew at each open: the driver
	asks the disk through the controller. Only root may read it. Opening
	it fails with *ENOTSUP* for a disk that keeps no record (QEMU's
	disks keep none), with *EIO* when the controller is lost and with
	*ENOENT* for a disk that is no longer there. *diskhealth*(8) reads
	it.

_/kernel/raid/_*n*_/test/*id*_
	One file for each physical disk, binary: how the tests it runs of
	itself go, as *SELF_TEST* writes it (*radix-block*(2)), 528 bytes: a
	kind, 32 bits little-endian (1 for ATA, 3 for SCSI), whether a test
	runs, how much of it is left, how long each takes, and the disk's log
	(ADR 0671). It is read anew at each open, as _health_ is, by root
	only, and fails to open in the same way; *ENOTSUP* means that the disk
	runs no test. _control_'s *test* starts and stops one.

_/kernel/raid/_*n*_/control_
	Takes a change to the controller, from root only (ADR 0670). A write
	is one request: a verb and its fields, each *key*=*value*, all
	separated by a TAB, at most 1024 bytes, a newline at its end or not.
	The write returns when the controller has made the change and the
	kernel's own disks have followed, and fails if it was not made: with
	*EINVAL* for a request the kernel does not take, *ENOENT* for a disk
	or volume that is not there, *EBUSY* when what it would change is in
	use or its state forbids it, *EIO* when the controller refuses, and
	*ETIMEDOUT* when it does not answer.

	Reading the same open file from its start then gives one record line:
	*result*=*done* and the facts below, or *result*=*failed* and *why*,
	in words, which is last. *disk* is a device ID and *volume* a target
	ID.

	- *blink*: *disk*, one or more, comma-separated; *to*, *on* or *off*.
	- *create*: *level*; *disks*, span after span; *spans*, for RAID 10,
	  50 and 60; *size*, in bytes, or *max*; *stripe*, in bytes; *write*,
	  *back* or *through*; *read*, *ahead* or *none*; *start*, *fast*
	  (its ends are cleared, and the parity is made while it is used) or
	  *full* (every block is written first); and *name*, up to 15
	  characters, last. Gives *volume* and *os*, its *sd* name.
	- *delete*: *volume*, and *size* and *name* as _volumes_ has them,
	  *name* last. What is on it is lost.
	- *set*: *volume* and any of *write*, *read*, *disk-cache* (*on*,
	  *off* or *default*) and *name*, last.
	- *spare*: *disk*, *serial*, and *volume* for a spare of that volume
	  alone. *unspare*: *disk*, *serial*.
	- *disk*: *disk*; *serial*; *to*, one of *offline*, *online*, *rebuild*, *ready*
	  (free for a volume) and *jbod* (passed through; gives *os*).
	- *power*: *disk*; *serial*; *to*, *off* to spin a disk down before it is taken
	  out, or *on*.
	- *test*: *disk*; *kind*, *short*, *extended* or *stop*.
	- *patrol*: *to*, *start* or *stop*; or *mode*, as in _patrol_, with
	  *every* and *next* in seconds, the second from now.
	- *import*: takes over every foreign setup. Gives *volumes*, how many
	  came, and *os*, their names. *clear-foreign*: forgets them, and what
	  is on them is lost.
	- *scan*: changes nothing; the kernel asks the controller again.

	The *size* and *name* of *delete*, and every *serial*, which is a
	disk's as _disks_ has it, may be left out. Where they are given, the
	kernel compares them with what the controller says at that moment, and
	refuses the request with ENOENT if the number is another volume's or
	disk's by then.

	*storage*(8) and the console ask for changes through this file, and
	have the name of a volume typed before it is deleted; the file does
	not ask.

_/kernel/class/dmi/id/sys_vendor_, _product_name_, _product_version_, _product_family_, _product_sku_
	Where the firmware has SMBIOS tables (ADR 0231), what it calls the
	machine: who made it, its product name, version, family and SKU, as
	Linux's _/sys/class/dmi/id_ has them. A file the firmware gives no
	string for is not there. The machine's serial number and UUID, which
	Linux shows to root alone, are not here: *hwinfo*(8) reads them
	through the platform capability (*radix-platform*(2)).

_/kernel/class/dmi/id/board_vendor_, _board_name_, _board_version_, _board_asset_tag_
	Its main board's maker, name, version and asset tag.

_/kernel/class/dmi/id/chassis_type_, _chassis_vendor_, _chassis_version_, _chassis_asset_tag_
	Its chassis's type, a number of the specification's (DSP0134's
	7.4.1: *3* a desktop, *10* a notebook), maker, version and asset tag.

_/kernel/class/dmi/id/bios_vendor_, _bios_version_, _bios_date_, _bios_release_, _ec_firmware_release_
	Its firmware's vendor, version and date (_MM/DD/YYYY_), and the
	releases of the firmware and of the embedded controller's, as
	_major.minor_.

_/kernel/class/watchdog/watchdog0/identity_
	The hardware watchdog the kernel drives, if any (*spark*(8)'s
	*WATCHDOG*): _the Intel 6300ESB watchdog_, _the Intel ICH9 TCO
	timer_, _the Intel ICH10 TCO timer_, _the Intel PCH TCO timer_, _the
	AMD FCH watchdog_ or _the BMC's watchdog (IPMI)_. Without one, a battery or AC adapter, or SMBIOS
	tables, _/kernel/class_ is not there.

_/kernel/class/watchdog/watchdog0/state_
	*active* while it runs, else *inactive*: also when Spark started it and
	a server's BMC has not taken that yet (*radix-ipmi*(4)).

_/kernel/class/watchdog/watchdog0/timeout_, _min_timeout_, _max_timeout_
	Its timeout in seconds, as last set (0 before it first runs), and the
	shortest and longest it takes.

_/kernel/class/watchdog/watchdog0/bootstatus_
	*32*, Linux's WDIOF_CARDRESET, if it restarted the machine at the end
	of the boot before this one; *0* if not.

_/kernel/class/tty/ttyS_*n*_/port_, _console_
	Each serial port the kernel found, by its terminal's name, as
	Linux's _/sys/class/tty_ shows them (ADR 0480): COM1 to COM4 are
	*ttyS0* to *ttyS3*, and the ports of PCI cards and Intel AMT follow
	from *ttyS4*. _port_ is its first I/O port, as *0x2F8*; _console_ is
	*Y* if it carries the kernel log, *kdb* and a panic report, as the
	kernel flag *serial-log=* chooses, and *N* if not (*dukovo-boot*(7)).
	Without a serial port, _/kernel/class/tty_ is not there.

_/kernel/class/tty/ttyS_*n*_/kind_, _pci_, _interrupt_
	Radix's own. _kind_ is *com1* to *com4*; *amt-sol* for Intel AMT's
	Serial-over-LAN port; *ax99100* for a port of an ASIX AX99100 card;
	*qemu* for QEMU's *pci-serial*; or *pci* for any other PCI 16550.
	_pci_, only for a port on PCI, is its function's address, as
	*0000:00:16.3*. _interrupt_ is how typing reaches the kernel: *isa 3*
	or *isa 4*, the ISA interrupt; *msi*; or *polled*, every 10 ms while
	the terminal is open, for COM3, whose interrupt is COM1's, and a PCI
	port without MSI.

_/kernel/class/tty/ttyS_*n*_/firmware_console_
	Only on the port the firmware sends its console to, as the ACPI
	table SPCR names it (ADR 0481; *uart*(4)): the line the firmware
	gives it, as Linux's console options and a newline, *57600n8*. It is
	there whatever the kernel's command line says, and whether or not
	the port is a console; *serial*(8) and *serial-console*(8) read it.

_/kernel/class/power_supply/_*name*_/type_, _online_
	For each AC adapter of the firmware's (_ACPI0003_, through uACPI;
	*dukovo-boot*(7)'s *ACPI*), by its name in the ACPI namespace, as
	*ADP1*: *Mains*, and *1* while it is plugged in, else *0*.

_/kernel/class/power_supply/_*name*_/type_, _present_, _status_
	For each battery of the firmware's (_PNP0C0A_), by its name, as
	*BAT0*, as Linux's ACPI battery shows it: *Battery*; *1* while it is
	in its bay, else *0*; and *Charging*, *Discharging*, *Full* or *Not
	charging*. Its state is read again when a file is read a second
	after the last read, after the firmware notifies a change of it or
	of an adapter, and while it charges or discharges every 60 seconds,
	every 20 under 10 percent; _/kernel/supply_changes_ counts what
	the reads find.

_/kernel/class/power_supply/_*name*_/capacity_, _capacity_level_
	What it has left, in percent of its last full charge (or, without
	one, of its design capacity), and *Critical*, *Low*, *Full* or
	*Normal*.

_/kernel/class/power_supply/_*name*_/energy_full_design_, _energy_full_, _energy_now_, _power_now_
	For a battery that counts in watts: its design capacity, its last
	full charge and what it has left, in µWh, and the rate it charges or
	discharges at, in µW. A battery that counts in amperes has
	_charge_full_design_, _charge_full_ and _charge_now_ (µAh) and
	_current_now_ (µA) instead.

_/kernel/class/power_supply/_*name*_/voltage_min_design_, _voltage_now_, _cycle_count_, _technology_
	Its design and present voltage, in µV; how many times it has been
	charged; and *Li-ion*, *Li-poly*, *NiMH*, *NiCd* or *Unknown*.

_/kernel/class/power_supply/_*name*_/model_name_, _manufacturer_, _serial_number_
	What the battery says it is.

	A value the battery does not know, and any but _type_ and _present_
	while its bay is empty, fails to read with EIO, as Linux's fail with
	ENODEV.

_/kernel/class/backlight/_*name*_/type_, _max_brightness_, _brightness_, _actual_brightness_
	The one backlight the kernel drives the laptop panel with (ADR 1135),
	as Linux's _/sys/class/backlight_ shows it: *acpi_video0*, the
	firmware's ACPI video (_type_ *firmware*), or *intel_backlight*,
	Intel's panel PWM when the firmware left it on (_type_ *raw*). A
	machine has one at most, and none when neither works: the kernel
	logs which it chose and why in one *Backlight:* line, and the boot
	setting *backlight*=*video* or *native* overrides the choice
	(*dukovo-boot*(7)). _max_brightness_ is the highest level: the
	number of levels less one for *acpi_video0*, whose levels are the
	firmware's _\_BCL_ list after its first two entries, sorted and
	without repeats, and the PWM's period for *intel_backlight*.
	_brightness_ is the level last set, or the level at boot.
	_actual_brightness_ is the level the hardware says it has now, read
	with _\_BQC_ or from the PWM's register, which differs when the
	firmware changed it; it fails to read (EIO) when the hardware does not
	say. The files are read-only: a level is set
	through _/devices/backlight/_*name* (*radix-files*(7)), root's and
	the *display* group's, mode 0660, with the request *BACKLIGHT_SET*,
	which returns at once and is written soon after on the ACPI notify
	thread. *sessiond*(8) owns the level.

_/kernel/class/typec/port_*n*_/data_role_, _power_role_, _port_type_, _power_operation_mode_
	For each USB-C port the firmware's UCSI device (_USBC000_, through
	uACPI) runs, from *port0*, as Linux's _/sys/class/typec_ shows them:
	the data role, *[host] device* or *host [device]*; the power role,
	*[source] sink* or *source [sink]*; what the port can be, as *[dual]
	source sink*; and the power agreed on it, *default*, *1.5A*, *3.0A*,
	*5.0A* or *usb_power_delivery*. They are read again when the firmware
	says the port changed. Radix sets none of them, so none can be
	written.

_/kernel/class/power_supply/ucsi-source-psy-USBC000:_*nnn*_/type_, _online_, _voltage_now_, _current_now_, _current_max_
	For each of those ports, from *001*, as Linux's UCSI driver names
	them: *USB*; *1* while the machine takes power through it, else *0*;
	and, while it does, the voltage agreed, in µV, the current agreed and
	the most the charger offers at that voltage, in µA (else *0*).

_/kernel/class/power_supply/ups_*n*_/type_, _scope_, _status_, _online_
	For each UPS plugged in by USB (ADR 0741), from *ups0*, while it is
	plugged in: *UPS*; *System*; what its battery is doing, *Charging*,
	*Discharging*, *Full* or *Not charging*; and *1* while the mains is
	there, else *0*. The USB controller's thread reads the UPS's reports
	every 2 seconds; each file says what it last read. A UPS's directory
	is listed while it is plugged in, and the directory
	_/kernel/class/power_supply_ is there on every machine, as a UPS may
	be plugged in at any time.

_/kernel/class/power_supply/ups_*n*_/capacity_, _capacity_level_, _time_to_empty_now_, _load_
	Its charge in percent; *Critical* when the machine shuts down for
	it, *Low* at or under _capacity_alert_min_, *Full* or *Normal*; how
	long the charge lasts at the load now, in seconds; and what the load
	draws, in percent of what the UPS gives (Dukovo's own).

_/kernel/class/power_supply/ups_*n*_/capacity_alert_min_, _time_to_empty_alert_min_, _shuts_down_
	The charge in percent, and the run time in seconds (Dukovo's own),
	at or under which its battery is low: the limits the UPS sets, else
	10% and 120 seconds. While the UPS runs the machine on its battery
	and it is that low, or the UPS says itself that it is low or that it
	will turn its outlets off, two reads in a row, Spark is asked to
	power the machine off, as for the power button, and the kernel
	powers it off itself 60 seconds later if it is still on.
	_shuts_down_ is *1*, or *0* when the kernel was started with
	*ups=show* (*dukovo-boot*(7)), which only shows the UPS.

_/kernel/class/power_supply/ups_*n*_/health_, _model_name_, _manufacturer_
	*Dead* when the UPS says its battery should be replaced, else
	*Good*; and its USB product and manufacturer strings.

	A value the UPS does not say, and every one until its reports are
	first read, fails to read with EIO; so does every file of a UPS
	unplugged since its directory was opened.

_/kernel/class/thermal/thermal_zone_*n*_/type_, _temp_
	For each thermal zone of the firmware's (*dukovo-boot*(7)'s *ACPI*),
	in the order the namespace has them, as Linux's ACPI thermal driver
	shows it: *acpitz*, and its temperature in thousandths of a degree
	Celsius, read from the zone's _\_TMP_ when the file is opened. It
	fails to read with EIO if _\_TMP_ fails. The sensors program of
	lm-sensors and the desktops' widgets read these.

_/kernel/class/thermal/thermal_zone_*n*_/mode_, _policy_, _available_policies_
	*enabled*, and *step_wise*, the only governor of the passive
	cooling.

_/kernel/class/thermal/thermal_zone_*n*_/trip_point_*k*_type_, _trip_point_*k*_temp_, _trip_point_*k*_hyst_
	Its trip points, in Linux's order: *critical*, *hot* and *passive*,
	each where the zone has one; its temperature, in thousandths of a
	degree Celsius, as the firmware last said it; and *0*.

_/kernel/class/thermal/cooling_device_*n*_/type_, _max_state_, _cur_state_
	Where the CPUs pick their own speed (*dukovo-boot*(7)'s *CPU
	FREQUENCY*), one for each: *Processor*; *3*; and how many steps,
	each a fifth of their highest level, passive cooling slows them by.

_/kernel/class/hwmon/hwmon_*n*_/name_
	The temperature sensors, as Linux's hwmon class shows them, numbered
	in this order: *acpitz*, the thermal zones, if the firmware has any;
	*k10temp*, the sensors of AMD's Zen processors; a *coretemp* for
	each package of Intel's processors (*dukovo-boot*(7)'s *SENSORS*);
	and *cros_ec*, the fans and sensors of Framework's embedded
	controller (*dukovo-boot*(7)'s *EMBEDDED CONTROLLER*). The sensors
	program of lm-sensors reads these.

_/kernel/class/hwmon/hwmon_*n*_/temp_*k*_input_, _temp_*k*_label_
	A sensor's temperature, in thousandths of a degree Celsius, read
	when the file is opened, and its name. For *acpitz*, the _k_-th
	zone's, without a label. For *k10temp*, *Tctl* (_temp1_), the
	temperature the processor's cooling acts on, and on models whose
	dies' registers Linux knows *Tccd1*, *Tccd2*... (from _temp3_), each
	core complex die's. For *coretemp*, *Package id* _p_ (_temp1_) and
	*Core* _c_ (_temp_*c+2*), read on a CPU of that package or core at
	most once a second. For *cros_ec*, each sensor the EC's memory map
	has, _temp1_ for its first place, with the name the EC gives it
	(*power-f75303*, *amd-apu*...). A sensor that gives no reading, as
	Intel's below the temperature they can measure, fails to read with
	EIO.

_/kernel/class/hwmon/hwmon_*n*_/temp_*k*_fault_, _fan_*k*_input_, _fan_*k*_fault_
	For *cros_ec*: *1* while the EC says the sensor failed, is not
	powered or not calibrated, else *0*; each fan's speed, in
	revolutions a minute, *0* when it is stopped or stalled; and *1*
	while an older EC says the fan stalled, else *0*.

_/kernel/class/hwmon/hwmon_*n*_/temp_*k*_crit_, _temp_*k*_max_, _temp_*k*_crit_alarm_
	For *acpitz*, a zone's critical trip point, where it has one. For
	*coretemp*: TjMax, where the processor's thermal control starts (100
	°C where it does not say); where it gives one, the temperature the
	control aims to keep below; and *1* once the critical temperature
	was reached, else *0*.

_/kernel/class/powercap/intel-rapl:_*package*_/name_, _energy_uj_, _max_energy_range_uj_
	The energy a processor package has used, from the counter Intel's
	processors and AMD's Zen ones have, under Linux's names for both: the
	package (*package-0*), the energy in millionths of a joule, and where
	the count starts over at 0. The power is the difference between two
	readings divided by the time between them; one reading lasts 100 ms.
	Only the superuser may read _energy_uj_, as in Linux: read often, it
	gives away what the processor works on (CVE-2020-8694). Nothing sets
	a limit on the power here. There is no directory for a package
	without a counter, as in most virtual machines (ADR 0668).
	*metricsd*(8) keeps each package's power, and *power*(8)'s *usage*
	shows what the packages use together.

_/kernel/class/powercap/intel-rapl:_*package*:*n*_/name_, _energy_uj_, _max_energy_range_uj_
	The same for each part of a package that counts its own, on Intel's
	processors: *core*, *uncore* (on most, the graphics), *dram* (the
	memory) and *psys* (the whole machine but its screen and disks).

_/kernel/class/powercap/intel-rapl:_*package*_/constraint_0_name_, _constraint_0_max_power_uw_
	*long_term*, and the power the package is rated for (its thermal
	design power) in millionths of a watt, where the processor says it.

_/kernel/class/net/_*name*_/ifindex_, _iflink_
	The network interfaces, *lo* and the cards (*net0*, *net1*...),
	then the bridges, bonds and VLANs *ip*(8) or *netd*(8) made and the tunnels *wgd*(8)
	made, each a directory of its
	name, with its number as Linux numbers interfaces: *lo* is 1 and the
	cards follow from 2, in the order the kernel found them (ADR 0190).
	_iflink_ is the same, but for a VLAN, whose _iflink_ is its
	parent's number, as on Linux. The C library's *if_nametoindex* and
	*if_nameindex* read these, and *ip*(8) the rest.

_/kernel/class/net/_*name*_/made_
	How many times the interface was made: *1*, or more for a bridge,
	bond, VLAN or tunnel that was taken away and made again, which has
	its number again but none of its addresses. Linux gives such a one
	another number.

_/kernel/class/net/_*name*_/address_, _broadcast_, _addr_len_
	Its MAC address, as _52:54:00:12:34:56_, and the one that reaches
	every card on its network, all zeros for *lo*; and 6, their length.
	A tunnel has none: both are empty, and _addr_len_ 0.

_/kernel/class/net/_*name*_/min_mtu_, _max_mtu_
	The least and the most its MTU can be told to be (ADR 0676), as
	Linux's netlink says of a card.

_/kernel/class/net/_*name*_/mtu_, _type_, _flags_
	The longest packet it sends; *1* (ARPHRD_ETHER) for a card, *772*
	(ARPHRD_LOOPBACK) for *lo* or *65534* (ARPHRD_NONE) for a tunnel, as
	Linux numbers a tun; and Linux's flags, in hexadecimal: IFF_UP, with
	IFF_BROADCAST and IFF_MULTICAST for a card, IFF_LOOPBACK for *lo*, or
	IFF_POINTOPOINT and IFF_NOARP for a tunnel (ADR 0339).

_/kernel/class/net/_*name*_/operstate_, _carrier_
	*up*, *down* for a card whose driver says its link is down, as with
	no cable or the other end off, a card the kernel stopped after an
	error, or a tunnel no program has open, or *unknown* for *lo* and an
	open tunnel, which have no link; and *1* while it is not down, else
	*0*.

_/kernel/class/net/_*name*_/ipv4_
	Radix's own: its IPv4 addresses with their prefixes, a line each,
	as _10.0.2.15/24_, the first the one it sends from; nothing for a
	card not set up. *lo* shows 127.0.0.1/8, though it answers each
	card's addresses too. Linux gives these only over netlink; the C
	library's *getifaddrs* and Go's net package read them here.

_/kernel/class/net/_*name*_/ipv6_
	Radix's own: what its IPv6 has (ADR 0331), a line each: each
	address with its prefix, what it is (*link-local*, *stable*,
	*temporary* or *given*) and how many seconds it is preferred and
	valid for, *tentative* at the end while it is tested
	(_address 2001:db8::5/64 temporary preferred 86000 valid 172000_);
	the routers that advertised themselves (_router fe80::1 lifetime
	1800_) and the one it was given (_router fe80::1 given_); the DNS
	servers they advertised (_dns 2001:db8::53 lifetime 600_); the MTU
	(_mtu 1500_); and whether DHCPv6 is to give addresses (_dhcp
	managed_) or other settings (_dhcp other_). *ip*(8), *netd*(8), the
	C library's *getifaddrs* and Go's net package read it.

_/kernel/class/net/_*name*_/link_
	Radix's own: what the interface is (ADR 0333), on its first line:
	*card*, *loopback*, *bridge*, *bond*, *vlan 7 on net0* or *tunnel*.
	For a bond, a line for each port, and for a bond's port its bond
	(_master bond0_). For a bridge, a
	line for each port (_port net0_) and one for each machine it heard
	in the last five minutes, the port and how many seconds ago
	(_heard 52:54:00:12:34:56 on net0 12_); for a bridge's port, its
	bridge (_master br0_); and how many frames were lost to its full
	queues, if any (_lost 3_).

_/kernel/class/net/_*name*_/statistics/rx_bytes_, _rx_packets_, _tx_bytes_, _tx_packets_, _tx_dropped_
	What it received and sent since boot, and what it could not send
	for want of room. TCP data that went or came as one large packet
	counts as the frames it was on the wire (ADR 0674). _rx_errors_ are
	the frames whose TCP or UDP checksum was wrong, or that came in
	fragments, which the stack does not put together, and those the card
	found damaged, which _rx_crc_errors_ counts alone; _rx_dropped_ are
	those the driver dropped or the card lost, and _tx_errors_ are 0.

_/kernel/class/net/_*name*_/speed_, _duplex_
	What the card negotiated, as Linux's: its speed in megabits a
	second, or *-1* while its link is down or the card does not say, as
	a virtio card does not, and *full*, *half* or *unknown*; *-1* and
	*unknown* for a bridge, a VLAN, a tunnel and *lo*, which have no wire
	(ADR 0341). *nic*(8) reads them.

_/kernel/class/net/_*name*_/card_
	Radix's own: what the kernel knows of a card it drives, a line each,
	as ethtool's _-i_ and _-g_ show Linux's (ADR 0341): its driver
	(_driver radix-intel-net_), its model (_model Intel 82574L_), its PCI
	address (_bus 0000:00:03.0_), how many frames it holds each way
	(_receive_slots 256_, _transmit_slots 256_), how it interrupts
	(_interrupt MSI vector 0x31_), and how many received frames its
	driver dropped, damaged, too short or with no slot for them
	(_dropped 0_), when the driver counts them. For a card a program
	drives, only _driver program_, and for a USB adapter _driver
	radix-usb_; nothing for the others. A card whose driver knows its
	fastest link also says _fastest_ and the megabits a second, and one
	whose driver knows the version of its firmware _firmware_ and that
	(_firmware 9.53_).

_/kernel/class/net/_*name*_/features_
	Radix's own: who makes the checksums of what it sends
	(_checksum-send card_ or _kernel_) and cuts large packets into frames
	(_cut card_ or _kernel_; ADR 0674), and _blink card_ if its light can
	be made to blink (ADR 0678).

_/kernel/class/net/_*name*_/queues_
	Radix's own: for a card with several receive queues, a line each:
	the frames it took and dropped (_rx0 frames 1200 dropped 0_;
	ADR 0675). Empty for the others.

_/kernel/class/net/_*name*_/lldp_
	Radix's own: what the card heard over LLDP of what it is plugged into
	(ADR 0678): a line for each of up to four neighbors, the seconds
	since its newest message and the whole frame in hexadecimal.
	*network*(8) reads it.

_/kernel/class/net/_*name*_/module_
	Radix's own, for a card with a cage for an SFP+ or QSFP module, which
	only root reads: the module's memory, 256 or 384 bytes, as SFF-8472
	and SFF-8636 lay it out, and nothing while no module is in.

_/kernel/class/net/_*name*_/bonding/_
	For a bond, as Linux's (ADR 0677): _mode_, _xmit_hash_policy_ and
	_lacp_rate_, each by name and number (*802.3ad 4*); _slaves_,
	_primary_ and _active_slave_ by name; _mii_status_; _ad_partner_mac_
	and _ad_partner_key_, the switch LACP agreed with, *N/A* otherwise;
	and Radix's _failovers_, how often another port became the active
	one.

_/kernel/class/net/_*name*_/bonding_slave/_
	For a bond's port, as Linux's: _state_ (*active* while the bond sends
	on it, else *backup*), _mii_status_, _link_failure_count_,
	_perm_hwaddr_ (the card's own address, as _address_ is the bond's),
	_ad_aggregator_id_, _ad_actor_oper_port_state_ and
	_ad_partner_oper_port_state_ (IEEE 802.1AX's bits as a number), and
	Radix's _ad_partner_system_ and _ad_partner_key_. The _ad\__ files
	say *N/A* outside *802.3ad*.

_/kernel/class/display/serials_
	Radix's own, and root's alone to read: the serial numbers the
	monitors plugged in give, one a line, the number of a monitor's
	data and its text where it has them. *reportd*(8) holds the texts
	of a problem report and of a hardware profile against them.

_/kernel/class/display/state_
	Radix's own: what the display layer has, written when it is read.
	The first line says who has the screens: _front log_ while the
	kernel's log does, _front process_ and the number of the process
	that made the last change of the program in front, _front holder_
	for a program that has opened the screens and made no change yet,
	and _front last_ while the last picture of a program that ended
	stays. Then a line for each graphics card, each of its screens with
	the modes it offers, the one it prefers first, and each of its
	pipes, which make the frames: what the line is of, that thing's
	number in the layer, and _key=value_ words. A value that may hold
	spaces, a card's model and a monitor's name, is the last of its
	line and runs to the line's end.

	```
	front process 41
	card 1 name=virtio0 kind=virtio hot_plug=1 mirrors=0 sets_modes=1 shared_pages=0 wakes=977 model=Virtio graphics card
	screen 6 card=1 index=0 plugged=1 failed=0 hdr=0 variable_refresh=0 pipe=2 depth=8 width_mm=527 height_mm=296 refresh_min_mhz=0 refresh_max_mhz=0 luminance_max=0 product=4660 maker=EXM name=Example 24
	mode 6 width=1920 height=1080 refresh_mhz=60000 preferred=1
	pipe 2 card=1 index=0 active=1 width=1920 height=1080 refresh_mhz=60000 beat_ns=16666667 beat_count=58211 mode_sets=1
	```

	A card's _kind_ is *firmware*, *virtio* or *other*, and _wakes_
	counts how often its thread has woken, which a screen that stands
	still does not add to. A screen's _pipe_ is the pipe that feeds it,
	or 0, and the mode it shows is that pipe's; a number the monitor
	does not say is 0. A pipe's _beat_ns_ is the nanoseconds from one
	of its frames to the next, or 0 while it makes none, _beat_count_
	the number of its latest, and _mode_sets_ how often its card was
	asked to give it another mode, to start it or to stop it: screens
	handed from one program to another in the mode they show add
	nothing to it. A monitor's serial number is not here, so that
	everyone may read the file and its words can go in a report as
	they are (the administrator reads them from _serials_ beside it); the program that has the screens reads it from the layer
	itself.
	*hardware*(8)'s *screens* reads the file. With no graphics card it
	is its first line alone.

_/kernel/class/input/state_
	Radix's own: what the kernel's input hub has, written when it is
	read. The first line is the hub's: how many times an input file is
	open, _/devices/kbd_ and _/devices/mouse_ among them (_readers_),
	and whether Ctrl+Alt+Delete has the consoles in front, so that no
	program but them reads a key (_hold_). Then a line for each input
	device, the lowest number first: _device_, the N of its file
	_/devices/input/N_, and _key=value_ words. The device's name is the
	last of its line and runs to the line's end.

	```
	hub readers=3 hold=0
	device 2 bus=usb vendor=1234 product=abcd version=0111 rate=125 readers=1 place=usb-1-2/0 key=0000000000000000000000000000000000000000000000000000000000000000000007 rel=0308 abs= sw= led= prop= slots=0 size= name=Example Optical Mouse
	```

	_bus_ is *usb*, *ps2*, *i2c*, *virtual*, *host* (the machine's own,
	as the lid) or the number of a bus with no name here; _vendor_, _product_ and _version_ are four
	hexadecimal digits each; _rate_ is how many times a second the
	device asks to be read, 0 for one that sends when it likes;
	_readers_ how many times its own file is open; and _place_ where it
	is plugged in. _key_, _rel_, _abs_, _sw_ and _led_ are the codes of
	each kind the device has, as *radix-input*(2)'s INPUT_BITS answers:
	a bit for each code, each byte as two hexadecimal digits, the first
	byte first and without the zero bytes at the end; _prop_ is its
	INPUT_PROPS the same way (*1* a touchpad, *5* a clickpad). _slots_
	is how many fingers it tells apart, 0 for a device without
	multi-touch, and _size_ its surface's width and height in whole
	millimeters, as *102x68*, from ABS_X's and ABS_Y's range and
	resolution: empty when it has no such axes or does not say their
	resolution. A device's serial
	number is not here, so that everyone may read the file and its
	words can go in a report as they are; a program that is handed the
	device's own file asks that for it.
	*hardware*(8)'s *inputs* reads the file.

_/kernel/devices/system/cpu/possible_, _present_, _online_
	The CPUs the machine has, and those that run threads, as Linux's
	lists: *0-7*, which util-linux's lscpu reads.

_/kernel/devices/system/cpu/cpu_*n*_/topology/physical_package_id_, _core_id_
	The package (socket) the CPU is in and its core within the package, in
	decimal, as the processor numbers them (ADR 0668).

_/kernel/devices/system/cpu/cpu_*n*_/topology/core_cpus_list_, _package_cpus_list_
	The CPUs of the same core and of the same package, itself among them,
	as Linux's lists: *0,44* and *0-21,44-65*. _thread_siblings_list_ and
	_core_siblings_list_ are Linux's older names for the same.

_/kernel/devices/system/cpu/cpu_*n*_/node_*m*
	A link to the CPU's NUMA node in _/kernel/devices/system/node_.

_/kernel/devices/system/cpu/cpu_*n*_/microcode/version_
	The revision of the microcode the CPU runs, in hexadecimal
	(*0x2007006*), on Intel's and AMD's processors.

_/kernel/devices/system/node/possible_, _online_, _has_cpu_, _has_memory_
	The machine's NUMA nodes, and those with CPUs and with memory, as
	lists: *0-1* on most two-socket servers, *0* on a machine with one
	node.

_/kernel/devices/system/node/node_*m*_/cpulist_, _distance_, _meminfo_
	The node's CPUs, as a list; its distance to each node in turn, *10*
	to itself and more to one farther away (*10 21*); and how much memory
	it has, how much of that is free and how much is used, as the lines
	*Node 0 MemTotal:*, *MemFree:* and *MemUsed:* of Linux's file, in kB.

_/kernel/devices/system/cpu/vulnerabilities/_*flaw*
	How the processor stands against a speculative-execution flaw, one
	file for each, named as Linux's files are: *gather_data_sampling*,
	*itlb_multihit*, *l1tf*, *mds*, *meltdown*, *mmio_stale_data*,
	*reg_file_data_sampling*, *retbleed*, *spec_rstack_overflow*,
	*spec_store_bypass*, *spectre_v1*, *spectre_v2*, *srbds*, *tsa*,
	*tsx_async_abort* and the others the kernel knows (ADR 0790). Each
	holds one line, in Linux's words: *Not affected*; *Vulnerable*, with
	what is missing; *Mitigation:* and what the kernel does about it; or
	*Unknown:* where the processor gives no way to tell. The kernel
	decides at boot, from the processor's model and what its firmware and
	microcode say. *Vulnerable* usually means that the processor needs a
	newer microcode. There is no directory on a machine that is not
	x86-64. util-linux's lscpu reads them, as does *lscpu*(1).

_/kernel/devices/system/cpu/cpuidle/current_driver_
	*acpi_idle* where the CPUs have idle states deeper than C1 from the
	firmware's _\_CST_ (*dukovo-boot*(7)'s *IDLE STATES*), as Linux's
	driver for them is named; *none* where C1 is all they use.

_/kernel/devices/system/cpu/cpu_*n*_/cpuidle/state_*k*_/name_, _desc_
	CPU _n_'s idle state _k_, shallowest first from *state0*: its name,
	*C1*, *C2* and so on, and how it is entered, as Linux's acpi_idle
	describes it: *ACPI FFH MWAIT 0x20* for MWAIT with that hint, *ACPI
	IOPORT 0x414* for a read of that I/O port, *ACPI HLT* for HLT.

_/kernel/devices/system/cpu/cpu_*n*_/cpuidle/state_*k*_/latency_, _residency_
	How long leaving it takes, as the firmware gives it, and how long
	the CPU must stay in it for it to save power, in microseconds.

_/kernel/devices/system/cpu/cpu_*n*_/cpuidle/state_*k*_/usage_, _time_
	How many times the CPU entered it since boot, and the microseconds
	it stayed there in all.

_/kernel/devices/system/cpu/cpu_*n*_/cpuidle/state_*k*_/disable_
	*0*: no state can be turned off while the system runs; the boot
	flags *idle* and *max_cstate* limit them.

_/kernel/devices/system/cpu/cpufreq/policy_*n*_/scaling_driver_
	Where CPU _n_'s speed is the kernel's to set (*dukovo-boot*(7)'s
	*CPU FREQUENCY*): the Linux driver for its control, *intel_pstate*
	for Intel's HWP, *amd-pstate-epp* for AMD's CPPC, or *acpi-cpufreq*
	for the P-states its firmware describes. Each CPU has a policy, as
	with those drivers, and _/kernel/devices/system/cpu/cpu_*n*_/cpufreq_
	is a link to it. Linux's cpupower and powertop read these.

_/kernel/devices/system/cpu/cpufreq/policy_*n*_/affected_cpus_, _related_cpus_
	The CPU, *n*.

_/kernel/devices/system/cpu/cpufreq/policy_*n*_/cpuinfo_min_freq_, _cpuinfo_max_freq_
	Its lowest and highest frequency, in kHz.

_/kernel/devices/system/cpu/cpufreq/policy_*n*_/scaling_min_freq_, _scaling_max_freq_
	Those it is asked to stay between, in kHz: by default, all of them.

_/kernel/devices/system/cpu/cpufreq/policy_*n*_/scaling_cur_freq_
	The frequency it runs at, in kHz, measured over 10 ms when the file
	is read (or in the last 100 ms), from its APERF and MPERF counters;
	the base frequency if it slept throughout.

_/kernel/devices/system/cpu/cpufreq/policy_*n*_/scaling_governor_, _scaling_available_governors_
	*powersave*: the CPU picks its speed within the range itself, which
	Linux's drivers call so; *performance* while the CPUs are held at
	the top of the range (*cpu.speed* *highest*, ADR 0557).
	_scaling_available_governors_ lists *performance powersave*, as
	Linux's intel_pstate does. With the firmware's P-states the kernel
	picks the speed from the load, which Linux's schedutil governor
	does: *schedutil* takes the place of *powersave* in both files.

_/kernel/devices/system/cpu/cpufreq/policy_*n*_/energy_performance_preference_
	Where the CPU takes one, the energy preference it is asked for:
	*performance*, *balance_performance*, *balance_power* or *power*, or
	the number from 0 to 255 for another (*dukovo-boot*(7)'s *epp*).
	_energy_performance_available_preferences_ lists the names, and
	*default*, as Linux's.

_/kernel/devices/system/cpu/cpufreq/policy_*n*_/base_frequency_
	Intel's: the frequency it can keep up, in kHz.

_/kernel/devices/system/cpu/cpufreq/policy_*n*_/amd_pstate_highest_perf_, _amd_pstate_max_freq_, _amd_pstate_lowest_nonlinear_freq_
	AMD's: its highest level, its highest frequency, and its most
	efficient frequency (kHz).

	The files are read-only: the range and the preference are set at
	boot.

_/kernel/devices/system/edac/mc/mc0/ce_count_, _ue_count_
	While the CPUs' machine-check banks are read (*dukovo-boot*(7)'s
	*MACHINE CHECKS*), or the firmware's error reports are (ADR 0662):
	how many memory errors were corrected, and how many were not, since
	boot, as Linux's EDAC counts them. Radix shows them as one memory
	controller, whose DIMMs are the memory devices and the banks'
	channels.

_/kernel/devices/system/edac/mc/mc0/ce_noinfo_count_, _ue_noinfo_count_
	Those that named no channel and no memory device.

_/kernel/devices/system/edac/mc/mc0/mc_name_, _seconds_since_reset_
	*Machine check banks*, *Firmware reports* or *Machine check banks and
	firmware reports*, by which are read, and the seconds since the counts
	began: since boot.

_/kernel/devices/system/edac/mc/mc0/dimm_*n*_/dimm_label_, _dimm_location_
	Each populated memory device the SMBIOS tables list, numbered from 0
	in their order, labelled with its locator (such as _DIMM_A1_); then
	each bank and channel that had an error, such as _bank 7 channel 1_,
	numbered on from there in the order they first did. Linux's
	*ras-mc-ctl --error-count* and *edac-util* read these.

_/kernel/devices/system/edac/mc/mc0/dimm_*n*_/dimm_ce_count_, _dimm_ue_count_
	Its corrected and uncorrected errors. A memory device's are those the
	firmware's error reports named it for (_/kernel/ras/counts_ has
	them too), a bank and channel's those the bank said.

_/kernel/ras/errors_
	A line for each of the last 256 hardware errors reported, and of those
	before them for the last 32 that were not corrected or that ended the
	last boot, the oldest first, by the CPUs' machine-check banks or by the
	firmware (ADR 0662). A line has, apart by spaces: the error's number
	(the boot's first is 1); its time in seconds since boot, to the
	millisecond; who
	reported it, *mce* (a machine-check bank), *ghes*_n_ (the firmware's
	error source _n_), *bert* (the firmware's record of an error that ended
	the last boot) or *aer* (a PCIe device); how bad it was,
	*informational*, *corrected*, *recoverable* (not corrected, and the
	machine went on) or *fatal*; its kind, *memory*, *pcie*, *processor*
	or *other*; *x*_count_, the errors it stands for; *dimm=*_handle_, the
	SMBIOS handle of the memory device it names, or _-_; the part, by the
	name on the board where it is known (_DIMM_A1_, _PCIe 0000:3b:00.0_,
	_CPU 3 bank 7 channel 1_); then a colon and what the error was. The
	record takes every error. The log does not: each part has at most ten
	lines of corrected errors a minute, and the first line after that
	says how many were left out. Errors that were not corrected always
	have a line.

_/kernel/ras/counts_
	The errors counted since boot, a line each: *corrected* and
	*uncorrected* in all; *severity* and *kind* with each name above and
	its count; *recorded* (all the record has taken) and *dropped* (those
	it no longer holds); and a *dimm* line for each populated memory
	device the tables list, with its SMBIOS handle, locator and size
	(_16384M_) where they say, and its *corrected* and *uncorrected*
	counts, then one for any other device an error named. *dimm other*
	counts those of devices past the 64 the kernel keeps apart. Last is
	a *package* line for each processor package, with its number and the
	*corrected* and *uncorrected* errors of the processor itself: its
	caches and buses, not the memory it reads.

_/kernel/settings/_*name*
	The value of one of the kernel's settings (*radix-kernel-settings*(2),
	ADR 0476), one file for each, named as the setting is: *cpu.energy_preference*
	(*firmware*, *performance*, *balance_performance*, *balance_power* or
	*power*), *cpu.boost* (*on* or *off*: whether the CPUs may run above
	their base frequency), *cpu.speed* (*chosen* or *highest*: whether
	each CPU picks its speed or is held at the top of its range),
	*sched.slice_us* (the fair scheduling class's base slice in
	microseconds), *pci.link_power* (*firmware*, *performance* or
	*save*), *sata.link_power* and *nvme.idle_power* (*performance* or
	*save*: whether links and drives rest while they are idle),
	*usb.unused* (*on* or *suspended*), *disk.read_ahead_kib* (how far ahead the page cache
	reads, in KiB) and *net.congestion* (*cubic* or *reno*, for new TCP
	sockets). Everyone reads them. Radix's own, and, as everything of
	_/kernel_, read-only here: a setting is changed with the kernel
	settings capability, which *tune*(8) uses.

# EXAMPLES

In the *storage* boot test (*ob*(1)), the 32 MiB disk _vdb_ has
_/kernel/block/vdb/size_ of *65536*, and the boot test's program finds a
virtio function for each of its four disks in _/kernel/bus/pci/devices_.

# SEE ALSO

*radix-proc*(5), *hardware*(8), *metricsd*(8), *radix-block*(2), *radix-kernel-settings*(2), *radix-files*(7),
*dukovo-boot*(7), *secureboot*(8), *ob*(1), *tune*(8), *spark*(8), *watchdog*(8), *lspci*(8), *lsmem*(1), *ip*(8), *megaraid*(4), *storage*(8), *diskhealth*(8)
