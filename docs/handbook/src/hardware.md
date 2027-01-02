<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Supported hardware

Dukovo 1.0 runs on 64-bit Intel and AMD PCs, servers, virtual machines
and clouds. Disks, wired networks and USB work. Graphics
acceleration, Wi-Fi and Bluetooth, and full audio come in later releases.

<div class="hwkinds">
<div><span class="hwpill hw-ok">Works</span><h3>Virtual machines and clouds</h3><p>QEMU and KVM, VMware, Hyper-V and Azure, AWS, Google Cloud and VirtualBox. Every paravirtual disk and network card they offer has a driver.</p></div>
<div><span class="hwpill hw-ok">Works</span><h3>Desktops on a wired network</h3><p>NVMe and SATA disks, Intel, Realtek, Broadcom and Killer Ethernet up to 10 Gb/s, and every kind of USB port. After signing in at the text console, `desktop` starts the desktop; see [The desktop](desktop.md).</p></div>
<div><span class="hwpill hw-part">Partly</span><h3>Servers</h3><p>One- and two-socket Xeon and EPYC servers work with their onboard SATA and NVMe disks and 1 to 10 Gb/s ports, every PCIe slot found and each device on its NUMA node, and with the disks behind a Broadcom MegaRAID controller (Dell PERC). The BMC's sensors, event log, watchdog and identify light work through IPMI, and the firmware's hardware error reports are read, with a failing memory module named by its slot. The console's Hardware page shows each processor with its power and temperature, a map of the memory slots with their errors by day, and each card's slot, link and driver. Disks are replaced while the server runs, found by the light at their bay, and an NVMe disk runs on after a PCIe error reset its link. Other RAID and SAS controllers (Broadcom HBAs, HPE Smart Array from Gen8), 10 to 100 Gb/s cards (Intel, Broadcom, QLogic, Mellanox), storage networks over iSCSI and NVMe over TCP, installs over the network and firmware updates come before 1.0.</p></div>
<div><span class="hwpill hw-part">Partly</span><h3>Laptops</h3><p>Everything a desktop has, plus SD card readers and USB-C port status. Connect with an Ethernet port, a USB Ethernet adapter or a phone's USB tethering until Wi-Fi arrives.</p></div>
<div><span class="hwpill hw-plan">Planned</span><h3>Gaming and graphics work</h3><p>Every graphics card shows a picture through the firmware's framebuffer. Acceleration for AMD, Intel and NVIDIA comes later, and so do several monitors and HDR.</p></div>
</div>

## Check your machine

Start the computer from any Linux live USB, such as Linux Mint or
Ubuntu, open a terminal and run:

```
lspci -nn
```

Paste everything it prints into the box below. The check runs in your
browser; nothing you paste is sent anywhere. It knows the PCI IDs of
every network card the drivers take, and the kind of every other part.

<div class="hwcheck" data-hwcheck></div>

On Dukovo itself, `dmesg | grep PCI` lists every part the kernel found,
and each driver logs the card it took.

The web console's **Hardware** page shows what any machine is and how it
fares, whatever its make: its model and processor, the last check, the
temperatures, the disks, the memory and the devices with the driver that took
each. See [Hardware](web-console.md#hardware).

What other people run Dukovo on, and the devices they miss a driver for the
most, is on <https://dukovo.org/hardware/>. An administrator can add a machine
to its counts with **Share hardware profile** on the Hardware page or
`hardware share`, which show everything first and send nothing on their own;
see [Sharing a hardware profile](web-console.md#sharing-a-hardware-profile).

## Hardware by category

Each status is one of: **Works**; **Partly**, which says what is
missing; **Planned**, with the release that brings it; or **Not yet**,
for hardware no release plans for so far. The driver's manual page lists
the exact chips.

<div class="hwfilter" data-hwfilter></div>

### Storage

| Device | Status | Driver |
| --- | --- | --- |
| NVMe SSDs, every drive, with a queue and interrupt for each CPU | Works | nvme |
| SATA disks and SSDs on every AHCI controller | Works | ahci |
| Intel VMD (Intel RST, "RAID On" on recent laptops): its NVMe and SATA disks, with no firmware change | Works | vmd |
| IDE and legacy SATA mode, on older machines | Works | ide |
| USB sticks and disks: bulk-only, UAS and USB floppy drives | Works | usb-storage |
| SD card readers on PCI and in chipsets, and Realtek's RTS5209, RTS5227, RTS5229, RTS522A, RTS5249, RTS525A, RTL8402, RTL8411 and RTL8411B | Works | sdhci, rtsx |
| PC floppy drives | Works | fdc |
| Broadcom MegaRAID RAID controllers: Dell PERC 9 to 11 (H740P included), Lenovo, and Broadcom 93xx to 95xx; volumes are made and disks replaced while the machine runs | Works | megaraid |
| Broadcom SAS HBAs: Dell HBA330 and HBA355i, LSI 9207, 9211 and 9300 to 9500 | Planned, 1.0 | |
| HPE Smart Array Gen10 and later, Microchip SmartRAID and SmartHBA | Planned, 1.0 | |
| Dell PERC 12 and Broadcom 9600 | Planned, 1.0 | |
| Hot-swap of NVMe disks in PCIe hot-plug slots, of SATA disks on AHCI controllers and of disks behind MegaRAID controllers, with the drive bay lights | Works | nvme, ahci, megaraid |
| Hot-swap and bay lights behind SAS HBAs and other RAID controllers | Planned, 1.0 | |
| HPE Gen8 and Gen9 Smart Array: P420i, P440ar, P840, H240 and the rest | Planned, 1.0 | |
| Disk health behind MegaRAID controllers: SMART, temperatures, predicted failures, the disks' own tests, degraded volumes and the cache battery | Works | megaraid |
| Disk health behind SAS HBAs and other RAID controllers | Planned, 1.0 | |
| Adaptec RAID | Planned | |
| Intel firmware RAID on SATA (Intel RST and VROC SATA volumes, Dell S140 and S150) | Planned | |
| LTO tape drives | Planned | |
| SES enclosure management beyond the drive bay lights | Planned | |
| UFS storage, in a few laptops from 2022 | Not yet | |

### Wired network

| Device | Status | Driver |
| --- | --- | --- |
| Intel 82540 to 82547 and 82571 to 82583 gigabit, and the chipset Ethernet from the 6 series to Nova Lake (82579, I217, I218, I219) | Works | e1000(4) |
| Intel I210, I211, I350, 82576 and 82580 | Works | igb(4) |
| Intel I225 and I226, 2.5 Gb/s | Works | igc(4) |
| Intel 82599, X540 and X550, 10 Gb/s | Works | ixgbe(4) |
| Intel X552 and X553 (Xeon D, Atom C3000), 10 Gb/s | Partly: not yet tried on hardware; no XFI or QSFP ports | ixgbe(4) |
| Intel E610, 2.5 and 10 Gb/s | Partly: not yet tried on hardware; no port lights | ixgbe(4) |
| Realtek RTL8111, RTL8168, RTL8169 and RTL810x | Works | re(4) |
| Realtek RTL8125, RTL8126 and RTL8127, 2.5, 5 and 10 Gb/s, and Killer E3000 and E5000 | Works | rge(4) |
| Atheros AR813x, AR815x, AR816x and AR817x, Killer E2200, E2400 and E2500 | Works | alc(4) |
| Broadcom NetXtreme: BCM5717 to BCM5720 in servers, BCM5761, BCM5762, the BCM57765 family and BCM57780 | Works | bge(4) |
| USB Ethernet adapters and docks (CDC ECM and NCM), ASIX AX88179 and AX88179A, and phones' USB tethering | Works | cdc_ether(4) |
| Intel X710, XL710, XXV710 and X722, 10 to 40 Gb/s | Partly: not yet tried on hardware; no port lights on the X710-T4 | i40e(4) |
| Intel E810, 10 to 100 Gb/s | Planned, 1.0 | |
| Broadcom NetXtreme-E, 10 to 200 Gb/s | Planned, 1.0 | |
| NVIDIA Mellanox ConnectX-4 Lx to ConnectX-7 | Planned, 1.0 | |
| SFP+ modules, direct-attach cables and fiber ports on the Intel 82599 | Works | ixgbe(4) |
| The same on the Intel X552, X553 and E610, and SFP+, SFP28 and QSFP+ ones on the X710 family | Partly: not yet tried on hardware | ixgbe(4), i40e(4) |
| SFP+ modules and fiber ports on other cards | Planned, 1.0 | |
| Broadcom and QLogic 57800, 57810 and 57840, 1 and 10 Gb/s (many Dell 13th and 14th generation and HPE Gen8 and Gen9 servers) | Planned, 1.0 | |
| Marvell FastLinQ 41000 and 45000 | Planned | |
| NVIDIA Mellanox ConnectX-3 and ConnectX-3 Pro | Planned | |
| Cisco UCS virtual interface cards | Planned | |
| Marvell AQtion | Planned | |
| SR-IOV virtual functions, used inside a guest | Planned | |

### Wireless

| Device | Status | Driver |
| --- | --- | --- |
| Wi-Fi: Intel, Realtek, MediaTek (Wi-Fi 7 included) and Qualcomm chips | Planned | |
| Bluetooth: Intel, Realtek, MediaTek and Qualcomm controllers | Planned | |

### USB and ports

| Device | Status | Driver |
| --- | --- | --- |
| USB 3 and USB-C ports (xHCI) | Works | xhci |
| USB 2 and USB 1.1 ports (EHCI, OHCI, UHCI), with Intel's switch of ports to xHCI | Works | usbhc |
| USB keyboards and mice | Works | usb-hid |
| USB serial: CDC-ACM boards such as Arduino and Raspberry Pi Pico, FTDI chips | Works | usb-serial |
| USB-C port status: what is connected and its power role (UCSI) | Works | ucsi |
| Phones, tablets and cameras on USB 3 and USB-C ports (MTP and PTP): their files and photos | Works | radix-image(4) |
| Smart card readers (CCID) and security keys (FIDO) on USB 3 and USB-C ports | Works | [Security keys and smart cards](security-keys.md), radix-keys(4) |
| USB4 and Thunderbolt docks: displays, PCIe and network through the cable | Planned | |
| Webcams (USB Video Class) and the Camera app | Planned | |

### Input

| Device | Status | Driver |
| --- | --- | --- |
| Built-in PS/2 keyboards | Works | i8042 |
| PS/2 mice, with a wheel and five buttons | Works | i8042 |
| A virtual machine's virtio keyboard, mouse and tablet | Works | virtio |
| Touchpads on I2C-HID (Precision Touchpads): taps, two-finger scrolling, gestures, palm and typing rejection | Works | i2c-hid |
| Synaptics and Elantech touchpads and TrackPoints on PS/2 | Works | i8042 |
| ALPS touchpads and touchscreens | Planned | |
| A laptop's lid, brightness keys and sleep key | Works | acpi |
| Fingerprint readers and the Fingerprint app | Planned | |

### Graphics and displays

| Device | Status | Driver |
| --- | --- | --- |
| Any graphics card: one screen at its native resolution through the firmware's framebuffer, without acceleration | Partly | |
| A virtual machine's virtio graphics card: up to 16 screens, each plugged in, resized and pulled out while the system runs, without acceleration | Works | virtio |
| AMD Radeon, every GCN and RDNA card and APU, with Vulkan | Planned | |
| Intel graphics from Haswell, with Vulkan and OpenGL | Planned | |
| NVIDIA RTX 20 series and later, and older cards through NVK | Planned | |
| A laptop panel's brightness, through the firmware (ACPI video) or Intel's panel PWM on 100 to 300 series chipsets | Works | acpi, intel-backlight |
| Several monitors and HDR | Planned | |

### Audio

| Device | Status | Driver |
| --- | --- | --- |
| Built-in audio (HD Audio) on Intel and AMD chipsets: stereo output to speakers, headphones and line out | Partly | hda |
| USB headsets, speakers and DACs (USB Audio Class 1 and 2): output | Partly | usb-audio |
| Microphones, HDMI and DisplayPort audio, laptops' smart amplifiers | Planned | |

### Printing and power

| Device | Status | Driver |
| --- | --- | --- |
| Printers and scanners: driverless IPP Everywhere, AirPrint and eSCL, and drivers for older models | Planned | |
| UPSes on USB (the HID power device class of APC, CyberPower, Eaton and Tripp Lite): charge, run time, and a clean shutdown when the battery is low | Works | usb-hid |
| Laptop batteries and chargers: the charge, the time left, and warnings when it runs low | Works | acpi |
| Sleep, woken by the power button, a key, the lid or a time (suspend to idle) | Works | power(8) |
| Hibernation, S3 sleep, battery health and charge limits | Planned | |

### Platform

| Device | Status | Driver |
| --- | --- | --- |
| 64-bit Intel and AMD processors, every core, with microcode updates | Works | |
| IOMMU: Intel VT-d and AMD-Vi, which keep every device to its own memory | Works | vtd, amdvi |
| Serial ports: every 16550, PCI serial cards, Intel AMT Serial-over-LAN | Works | uart(4) |
| Watchdogs (Intel TCO, AMD FCH), SMBus, GPIO and I2C controllers | Works | watchdog, smbus, i2c |
| Framework and ChromeOS embedded controllers: fans, LEDs and sensors | Works | crosec |
| 64-bit ARM | Planned | |
| RISC-V | Planned | |

### Servers

| Device | Status | Driver |
| --- | --- | --- |
| Two or more sockets (Xeon, EPYC): every PCI root bus is scanned and each device shows its NUMA node. Up to 256 CPU threads are used; more come in 1.0 | Partly | |
| More than 256 CPU threads and more than 8 NUMA nodes | Planned, 1.0 | |
| Each processor's use, power, temperature, memory and errors; the power on Intel processors from Sandy Bridge and AMD processors from Zen | Works | hardware(8), radix-sysfs(5) |
| Where a card sits: its slot, its NUMA node, and its PCIe link's width and speed beside the most it can do, with a warning for a link that got less | Works | hardware(8), radix-sysfs(5) |
| A map of the memory slots with each module and its errors by day, and advice: about a processor with no memory and, on a board Dukovo knows (today the Dell PowerEdge R740), about empty or uneven channels; laid out by processor and channel on such a board, as the firmware names the slots on every other machine | Works | hardware(8) |
| Serial-over-LAN on a BMC (iDRAC, iLO and any BMC that offers a serial port as COM2) | Works | uart(4) |
| IPMI: BMC sensors, event log, watchdog and the identify light | Works | radix-ipmi(4) |
| Hardware errors the firmware reports (APEI): memory, PCIe and processor errors, a failing memory module named by its slot, the errors that ended the last boot, and a bad page taken out of use | Works | `/kernel/ras`, radix-sysfs(5) |
| PCIe errors (AER): the kernel takes the errors from the firmware when it is offered them, counts them for each device and root port, logs each with the device that sent it, records it in the error log, and marks a device that had a fatal error as failed | Works | `/kernel/bus/pci/devices`, radix-sysfs(5), hardware(8) |
| Containment (DPC): where the firmware offers it, a port shuts the link when a device below it has a fatal error, and the kernel resets the link; an NVMe disk below it then runs on without a restart, and any other device is marked as failed until the next one | Partly | `/kernel/bus/pci/devices`, radix-sysfs(5) |
| Memory modules named by slot where the firmware reports no errors | Planned, 1.0 | |
| Link aggregation (LACP and active-backup) and LLDP | Works | network(8), [Networking](networking.md#two-cables-as-one-a-bond) |
| Jumbo frames, a queue per CPU, and checksums and segmentation on the card | Works | on the cards listed under [Wired network](#wired-network) as having them |
| Disks on a storage network over iSCSI and NVMe over TCP | Planned, 1.0 | |
| Multipath: several paths to one storage network disk, kept up when one goes down | Planned, 1.0 | |
| Installs over the network: the installer started by PXE or UEFI HTTP boot, with its answers fetched from a server | Planned, 1.0 | |
| Firmware updates for the BIOS, the BMC, RAID controllers, network cards and NVMe drives: through UEFI capsules, the BMC's Redfish update service over the Redfish host interface, and NVMe's own commands | Planned, 1.0 | |
| Fibre Channel | Planned | |
| SR-IOV physical functions and device passthrough to virtual machines | Planned | |
| RDMA and PTP | Planned | |

### Virtual machines and clouds

| Device | Status | Driver |
| --- | --- | --- |
| QEMU and KVM: virtio disk, network, SCSI, console, sound and graphics | Works | virtio |
| VMware: VMXNET3, PVSCSI and the VMware Tools features | Works | vmxnet3(4), pvscsi(4), vmware(4) |
| Hyper-V and Azure: VMBus network and storage, Azure MANA | Works | hyperv, mana(4) |
| Amazon Web Services: ENA network and NVMe disks | Works | ena(4) |
| Google Cloud: gVNIC network, NVMe and virtio disks | Works | gve(4) |
| VirtualBox: its Intel network card and AHCI disks | Works | e1000(4) |
| Xen and XCP-ng paravirtual disks and network | Planned | |

## How drivers reach a machine

The drivers that start the computer, for disks, USB, the keyboard and
wired networks, are built into Dukovo and never downloaded. In a later release,
other drivers come from the Dukovo catalog, reviewed and signed:
Settings › Devices › Drivers lists each device and offers a missing
driver with one click, showing its license and what it can reach.
Drivers are matched on the machine, so finding one sends no hardware ID.
Some chips need firmware from their maker, which comes in the optional
firmware package.

## Common questions

**My laptop has only Wi-Fi. Can I use Dukovo now?** Yes, with a wired
connection: a USB Ethernet adapter (most use the standard CDC protocols
or an ASIX chip, which work), a dock, or a phone's USB tethering.

**Does my graphics card work?** Every graphics card shows the console
and, once it arrives, the desktop, through the picture the firmware sets
up: one screen at its native resolution, with no 3D acceleration. Native
drivers come later. A virtual machine with a virtio graphics card has
up to 16 screens already; see [Screens](screens.md).

**My disks are in "RAID On" or Intel RST mode.** Intel VMD, the mode
recent laptops ship in, works as it is. On older machines, set SATA
Operation to AHCI in the firmware setup, as for the Dell below. Broadcom
MegaRAID cards, such as Dell's PERC 9 to 11, work as they are. Other
hardware RAID cards come before 1.0; until then, use disks on NVMe slots or
on the board's own SATA controller in AHCI mode, and Btrfs RAID across
plain disks covers most uses.

**Do I need to turn off Secure Boot?** To start the install stick, yes,
unless the firmware is in setup mode, which checks nothing: Dukovo's boot
programs are signed, and a firmware trusts them only once Dukovo's
certificate is in it. After installing, Dukovo can put its certificate
in the firmware and start with Secure Boot on ([Secure Boot](secure-boot.md)).
Cloud images start with it on.

**A part of mine is not listed.** Open an issue with the output of
`lspci -nn` and `lsusb`, as [Reporting a problem](reporting-a-problem.md)
describes. What people report decides which driver comes next.

## Reference machines

Three systems are tested on every change or release:

- **QEMU** (q35 machine, UEFI through OVMF and BIOS through SeaBIOS), in
  every CI run;
- the **Dell Inspiron 15 5570**, the reference laptop, before every
  release;
- the **Framework Desktop**, the reference desktop and bare-metal server
  (ADR 0079), before every release once it is set up.

### Dell Inspiron 15 5570

This is the reference machine as it is: Dell's parts list for its
service tag, with the two SSDs it has now in place of the factory disks.

| Component | Part | Dukovo support |
| --- | --- | --- |
| Processor | Intel Core i7-8550U (4 cores, 8 threads) | All 8 threads; early microcode with the optional firmware |
| Memory | 8 GB DDR4-2400, one module | Managed by the frame allocator and kernel heap (one NUMA node) |
| Graphics | Intel UHD Graphics 620 | Firmware framebuffer console; no native GPU driver in 1.0 |
| SSD | 128 GB Samsung PM871b, M.2 SATA (the factory part was an SK hynix SC311) | AHCI driver; Dukovo installs here |
| Second SSD | 512 GB TEAM T253, 2.5" SATA (in place of the factory 1 TB hard disk) | AHCI driver; kept for `/shared` |
| USB | Intel xHCI | xHCI driver |
| Keyboard | Built-in, PS/2 (i8042) | i8042 driver |
| Touchpad | I2C-HID (Intel Serial IO) | I2C-HID driver: taps, scrolling and gestures |
| Wired network | Realtek RTL810xE Fast Ethernet (PCI ID `10ec:8136`) | Realtek driver |
| Wi-Fi and Bluetooth | Qualcomm QCA9377 (Dell Wireless 1810) | After 1.0; needs closed firmware |
| Audio | Realtek ALC3246 | HDA driver in 1.0 |
| Serial port | None | Kernel output goes to the screen, and to the crash log for the next boot |

#### Firmware settings

Open the firmware setup by pressing **F2** at the Dell logo, and set:

- **System Configuration > SATA Operation: AHCI.** The laptop ships with
  "RAID On" for Intel Rapid Storage, which hides the disks from standard
  AHCI drivers. Windows on the SSD will not boot after this change unless
  it was prepared for it; Dukovo replaces Windows on this machine anyway.
- **Secure Boot > Secure Boot Enable: off,** until Dukovo's certificate is
  in the firmware: the firmware refuses programs it has no certificate
  for ([Secure Boot](secure-boot.md)).
- To test legacy BIOS boot as well, enable **Legacy Option ROMs** and the
  legacy boot list under **General > Boot Sequence**, if your firmware
  version offers them. UEFI is the normal way to boot Dukovo.

Press **F12** at the Dell logo for the one-time boot menu.

#### Smoke test

The latest USB image is booted on the laptop at the end of Phases 1, 2, 6
and 9, and of every later phase. Each run does these steps, with the
checks of every phase so far:

1. Build the image, with the laptop's microcode if the build host has
   Intel's (the `intel-microcode` package on Debian and Ubuntu; AMD's is
   the `amd64-microcode` package, whose `/lib/firmware/amd-ucode` the same
   option takes), and write
   it to a USB stick as in [Creating USB install media](usb-media.md):

   ```sh
   ./ob image --microcode /lib/firmware/intel-ucode
   ```

2. Boot it from the F12 menu in UEFI mode. The boot log must appear on the
   screen and end with `Boot complete.` Check, and photograph:
   - `Firmware: UEFI` and a framebuffer of the panel's resolution, drawn
     with the 12x24 font;
   - the memory map, about 8 GB usable;
   - `CPUs: 8 of 8 online`, and the timer and IPI lines saying every CPU
     answered;
   - the `Time:` line (TSC rate, and which timer measured it);
   - the `microcode:` line: updated, or already current;
   - the `APIC:` line: x2APIC mode is expected on this processor.

   From Phase 2, also:
   - the `Random:` line: seeded from RDSEED, RDRAND and timing jitter
     (the i7-8550U has both instructions), with nothing failing its
     health test;
   - the `KASLR:` line: the kernel moved, and a different `Layout:` line
     on each boot;
   - `Paging: W^X holds`, and `SMEP on, SMAP on, PCID on; direct map in
     1 GiB pages` (the i7-8550U has all four);
   - the frame allocator's zones: one node, a `DMA32` zone below 4 GiB and
     a `Normal` zone above, about 7.8 GB free in all.
3. If the firmware offers legacy boot, repeat in BIOS mode.
4. Panic test: boot again with the `selftest=page-fault` flag. At the
   boot menu, press an arrow key to stop the countdown, press **E**, add
   ` selftest=page-fault` to the end of the line, and press **Enter**.
   Under legacy BIOS, GRUB's menu takes **e**, the flag at the end of the
   `multiboot2` line, and **Ctrl-X**. (Or build a second image with
   `./ob image --cmdline selftest=page-fault`.) The screen must show the
   panic report with a backtrace naming `radix::selftest::fault`.
5. Press a key to restart, press **F12** again and boot the stick, since
   the restart otherwise boots the internal disk. This boot must start by
   showing the panic of the previous one from the crash log.
6. From Phase 2: boot with `selftest=mm-stress` the same way. With 8
   CPUs it allocates and frees about 50 million objects, and the log must
   end with `selftest mm-stress: passed` before `Boot complete.` Note the
   time it reports.
7. From Phase 3: boot with `selftest=caps` the same way. The log must end
   with `selftest caps: passed` before `Boot complete.`, and the line
   before it must say how many derivations the 7 other CPUs tried during
   the revoke.
8. From Phase 4: check that the first `Scheduler:` line says `idle with
   MWAIT` (the i7-8550U has it) and the second `8 CPUs run threads, on 1
   NUMA node`. Then boot with `selftest=sched-rt`, then with
   `selftest=sched-balance`. Each log must end with `passed` before `Boot
   complete.`; note the timer latency `sched-rt` reports.
9. From Phase 5: check that the `User mode:` line says `SMEP on, SMAP on`.
   Then boot with `selftest=user`, then with `selftest=ipc`. Each log must
   end with `passed` before `Boot complete.` Then boot with
   `selftest=bench` and note the `BENCH` lines, which are the first
   numbers from real hardware.
10. In Phases 6 to 8: the log must end with Spark's lines, from `spark:
    Spark v1 is process 1` to `spark: nothing more to do; waiting`, with
    `hello` exiting with code `0x0` and all of its memory coming back.
11. From Phase 7: Spark must say `built the hierarchy of 10 directories
    and mounted 10 filesystems`. Photograph the `PCI:` lines, which list
    every PCI function with its vendor and device IDs and class: they
    name the SATA controller (class `0106xx`) and the Ethernet controller
    (class `0200xx`) that Phases 10 and 12 drive. No `Disk:` line is
    expected, since the laptop has no virtio disks and its SATA drives
    wait for the AHCI driver, so `/volumes` stays empty.
12. From Phase 9: the log gives way to the first virtual console, which
    shows `Dukovo` and `(tty1)` and a `#` prompt. Type `echo hello` on
    the built-in keyboard and check that `hello` comes back; press Caps
    Lock and check its light; press Alt+F2 for tty2 and Alt+F1 to come
    back. Run `dmesg | grep Keyboard`, which must say `PS/2 keyboard on
    the i8042 controller`, and `service --status-all`, which must list
    `[ + ]  consoled`. Then run `poweroff`: the screen shows the log
    again, ending with `Power: powering off (ACPI S5`, and the laptop
    must turn itself off.

Record the result in the table below, with the commit tested, and open an
issue for anything that fails, with the photos.

| Phase | Date | Commit | UEFI | Legacy BIOS | Notes |
| --- | --- | --- | --- | --- | --- |
| 6 | 2026-10-22 | `daa2682` | not recorded | not recorded | It booted without issue. Which firmware mode, and the individual checks above, were not recorded. |

#### Disk check

From Phase 10, each sub-phase also ends with the disk check on the
machine's disks (ADR 0122), which also measures the benchmarks of
`ob bench` on Dukovo and on Linux in turn (ADR 0124). It writes over the
disk it checks, so it checks only the disk whose serial number it is
given, and the image is built for that one disk. On this laptop both disks may be checked, one
at a time. Two USB sticks are needed: one for Dukovo, and one with a
Linux live system, Linux Mint or Ubuntu 22.04 or later.

1. Boot the Linux live stick and list the disks with their serial
   numbers:

   ```sh
   lsblk -d -o NAME,MODEL,SERIAL,SIZE
   ```

2. Build the image for the disk to check, and write it to the Dukovo
   stick as in [Creating USB install media](usb-media.md):

   ```sh
   ./ob image --disk-check SERIAL
   ```

3. Boot the Dukovo stick from the F12 menu and choose **Dukovo disk
   check: erases the disk with serial SERIAL**. The kernel's benchmarks
   run first, then the check, then the POSIX benchmarks: a few minutes
   in all. Photograph the `disktest:` lines. The last one must say
   `disktest: passed; the report is saved on the disk`.
4. Restart into the Linux live system with the Dukovo stick plugged in.
   Linux measures with its default protections against CPU
   vulnerabilities, as Dukovo does: at the live stick's boot menu, press
   **Enter** on the Linux entry as it is.
5. Open a terminal and run Linux's side, which reads back what Dukovo
   wrote, measures the same transfers on Linux, and asks before it
   writes:

   ```sh
   sudo sh /media/$USER/DUKOVO_*/crosscheck/run.sh
   ```

   It prints the comparison and saves it as `dukovo-disk-check.md` in
   the terminal's directory. Then it measures the benchmarks on Linux,
   and saves both systems' numbers as `dukovo-bench.txt` beside it. Send
   both files with the photos. While it measures, Linux runs as Dukovo
   does (ADR 0124): the processor's turbo off, no idle state deeper than
   C1, and the SATA links at full power; it puts each setting back at the
   end.
6. On the build machine, the benchmarks' report comes from that file:

   ```sh
   ./ob bench --from dukovo-bench.txt
   ```

### Framework Desktop

The second reference machine, from Framework's published specifications.
The parts get confirmed with `lspci -nn` and `lsusb` from a Linux live
USB when the machine is set up.

| Component | Part | Dukovo support |
| --- | --- | --- |
| Processor | AMD Ryzen AI Max+ 395 (Zen 5, 16 cores, 32 threads) | All 32 threads; AMD-Vi and machine checks |
| Memory | 128 GB LPDDR5x-8000, shared with the GPU | Frame allocator and kernel heap |
| Storage | Two M.2 NVMe PCIe 4.0 slots | NVMe driver, with a queue and an interrupt for each of up to 16 CPUs; Btrfs RAID1 across both |
| Wired network | Realtek RTL8126 5 GbE | Realtek driver |
| Platform | AMD FCH, SMU sensors, Framework embedded controller (open source) | Fans, LEDs, sensors and the watchdog |
| USB | Two USB4 Type-C, two USB-A 3.2 Gen 2 | xHCI; USB4 tunneling after 1.0 |
| Graphics | Radeon 8060S (RDNA 3.5) | Firmware framebuffer console; GPU driver after 1.0 |
| Audio | Realtek ALC623 | HDA driver in 1.0; full audio later |
| Wi-Fi and Bluetooth | MediaTek MT7925 | After 1.0; needs closed firmware |
| Firmware | Insyde UEFI, UEFI boot only | Turn Secure Boot off; boot the USB stick from the F12 menu |
| Serial port | None | Screen, crash log, and later netlog and the xHCI debug console |

This machine also serves other work, so Phase 10's checks run on the Dell.
The [disk check](#disk-check) runs on this machine too, on the one NVMe
drive agreed for testing; the other drive is written only by agreement.

## Serial ports

Every 16550-compatible serial port is a terminal, named as Linux names
it, so a `console=` line from a server's manual or a Linux system works
unchanged
([ADR 0480](https://github.com/dukovo-os/dukovo/blob/main/docs/adr/0480-every-16550-is-a-terminal-with-linux-s-name-and-serial-log-chooses-the-log-s-ports.md)):

| Port | Name | Where it is found |
| --- | --- | --- |
| COM1 | `ttyS0` | I/O port 0x3F8, ISA interrupt 4 |
| COM2 | `ttyS1` | I/O port 0x2F8, ISA interrupt 3; most servers' BMC Serial-over-LAN |
| COM3 | `ttyS2` | I/O port 0x3E8; read every 10 ms, as its interrupt is COM1's |
| COM4 | `ttyS3` | I/O port 0x2E8, ISA interrupt 3, shared with COM2 |
| PCI cards and Intel AMT's Serial-over-LAN | `ttyS4` on | PCI, in the order found; MSI where the card has it |

`ls /kernel/class/tty` lists the ports a machine has, and each port's
folder says where it is and how it is read (radix-sysfs(5)). The
kernel's log, `kdb` and a panic report go to every port unless
`serial-log=` names the ones to use: `serial-log=ttyS0` keeps a UPS or a
modem on COM2 free of the kernel's text. `console=ttyS1,57600n8` runs a
port at another speed from boot and gives it a sign-in; it may be given
for more than one port. uart(4) and serial-console(8) have the details.

`serial` lists the ports with what each does at this start: its name, what
it is, whether it carries the kernel log, and its console. It also sets what
the next start does, so that no file on the boot partition is edited:

```sh
serial                           # the ports, and what the next start does
elevate serial console ttyS1,57600   # a BMC on COM2 at 57600 baud, also the boot menu's port
elevate serial console ttyS0 ttyS4   # COM1 and AMT's port, the last is the primary console
elevate serial log ttyS0,ttyS4       # keep the kernel's text off COM2
elevate serial console auto          # the firmware's console port again
```

A server whose firmware redirects its console to a serial port, as most
BMCs' settings do, says so in an ACPI table, SPCR. With no `console=` the
kernel takes that port as a console at the firmware's speed, so the
sign-in is there with no setting, and `serial` names the port. A
`console=` of any kind, or `spcr=off`, keeps the firmware's port from
being a console. The boot menu shows on a computer's serial ports as
the settings say: on the install stick on COM1 to COM4, AMT's port and
the firmware's port; on an installed system on the ports `serial console`
names, at their speeds, which the menu runs only on a PCI card's first
port and only at 8 data bits and no parity, as GRUB does. A change takes effect at the next
start ([ADR 0481](https://github.com/dukovo-os/dukovo/blob/main/docs/adr/0481-the-boot-menu-follows-the-serial-console-and-the-stick-installs-on-any-port.md)).
serial(8) has the details.

## Disk temperatures

`hardware sensors` lists every temperature the machine reads: each sensor of
the hardware monitors, each thermal zone of the firmware and each disk, with
its limits where it has them. diskhealth looks at each disk
every 10 minutes, and metricsd keeps the reading as the series
`temp{disk/NAME}`, so that `metrics show 'temp{disk/NAME}' --since 30d`
shows how hot a disk ran.

A look never wakes a disk. Before the system reads a SATA disk's health
record, it asks the disk which power mode it is in, with a command that no
disk spins up for, and reads nothing from a disk in standby. A disk that
sleeps keeps what was last read of it, and `hardware sensors` says so,
**sdb asleep since 08:15, not read**; its series has a gap for the time and
never a made-up point. A disk that gives no temperature says that.

A disk's limits are its own where it says them: an NVMe drive's come from its
health log, and a SATA disk's critical limit from the threshold of its airflow
temperature attribute where that counts down as the disk warms. Where it gives
none, the usual for its kind is used: a hard disk is warm at 50 °C and hot at
60 °C, a solid-state disk at 65 °C and 70 °C, and an NVMe drive at 70 °C and
80 °C. metricsd warns of a disk at its warning temperature after 5 readings in
a row ([MET-108](../../errors/MET-108.md)), the same way it warns of a hot
sensor, and the warning is critical at the second limit. It clears when the
disk is 3 degrees below the line it was raised at. The alert is of the kind
Hardware (see "Which alerts go where" in [Alerts: email, ntfy and
webhooks](alerts.md#which-alerts-go-where)). The web console shows each disk's
temperature, its highest in 30 days and its limit under **Temperatures and
fans** on the Hardware page (see [Temperatures and
fans](web-console.md#temperatures-and-fans)).
