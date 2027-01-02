#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# The steps of the tests of the catalog's QEMU, on a Dukovo machine: the
# boot test `qemu` (tools/xtask/src/test/cases/qemu.rs) and this folder's
# qemu.toml run it.
#
#   qemu.sh PART...
#   qemu.sh dukovo IMAGE
#
# For each PART it uses QEMU as `ob` and a person do, in a folder of its own
# in /tmp, and prints ok-NAME for each check that held and FAIL-NAME for
# each that did not, with the end of what its commands printed, then how
# many held. It exits with 1 if one did not. QEMU is run by its name, as
# only `bundle` gives it the right to make machine code (ADR 1443); so
# whoever runs this has allowed it before. `dukovo` starts the disk image
# IMAGE, which is Dukovo's, and waits for it to come up.
set -u

work=/tmp/qemu
log=$work/log
failed=0

# check NAME COMMAND...: whether the command succeeds.
check() {
	name=$1
	shift
	checked=$((checked + 1))
	if "$@" >"$log" 2>&1; then
		held=$((held + 1))
		echo "ok-$name"
	else
		failed=1
		echo "FAIL-$name"
		tail -n 12 "$log"
	fi
}

# The program each small guest runs: a sector that a BIOS loads at 0x7c00,
# from a disk or from the network. It writes a line to the screen and to the
# serial port, then 16 to port 0xf4, with which QEMU ends with status 33.
#
#	xorw %ax, %ax; movw %ax, %ds; movw $msg, %si; movw $0x3f8, %dx; cld
# 1:	lodsb; testb %al, %al; jz 2f; outb %al, %dx
#	movb $0x0e, %ah; movw $7, %bx; int $0x10; jmp 1b
# 2:	movb $0x10, %al; outb %al, $0xf4
# 3:	hlt; jmp 3b
# msg:	.asciz "the guest runs\r\n"
sector() {
	printf '\061\300\216\330\276\041\174\272\370\003\374\254\204\300\164\012'
	printf '\356\264\016\273\007\000\315\020\353\361\260\020\346\364\364\353\375'
	printf 'the guest runs\r\n'
	dd if=/dev/zero bs=1 count=461 2>/dev/null
	printf '\125\252'
}

# ends STATUS COMMAND...: whether the command ends with this status.
ends() {
	wanted=$1
	shift
	"$@"
	status=$?
	[ "$status" -eq "$wanted" ] || {
		echo "it ended with $status"
		return 1
	}
}

# The sector at the start of a disk, which a BIOS reads only from one that
# has a cylinder at least.
disk() {
	sector
	dd if=/dev/zero bs=1024 count=1023 2>/dev/null
}

# A guest without a screen, whose serial port is the file serial.
guest() {
	rm -f serial
	timeout 600 qemu-system-x86_64 -M q35 -m 64M -display none -monitor none -serial file:serial \
		-device isa-debug-exit,iobase=0xf4,iosize=0x04 -no-reboot "$@"
}

# waits SECONDS TEXT FILE: waits for the file to hold the text, while the
# process $guest runs. Else it prints the end of the file, and of what QEMU
# said of its own.
waits() {
	end=$(($(date +%s) + $1))
	until grep -a -q -F -e "$2" "$3" 2>/dev/null; do
		if ! kill -0 "$guest" 2>/dev/null || [ "$(date +%s)" -gt "$end" ]; then
			tail -n 6 "$3"
			[ ! -e said ] || { echo "QEMU said:" && tail -n 5 said; }
			return 1
		fi
		sleep 1
	done
}

# tells COMMAND: gives the monitor of QEMU a command, if QEMU still runs.
tells() {
	(
		trap '' PIPE
		echo "$1" >&3
	) 2>/dev/null
}

# Images of disks: each kind that `ob` and the cloud images are written in,
# made from the same bytes and read back.
images_steps() {
	{
		sector
		dd if="$(command -v sh)" bs=1024 count=300 2>/dev/null
	} >disk.raw
	dd if=/dev/zero of=disk.raw bs=1024 count=0 seek=4096 2>/dev/null
	check create qemu-img create -f qcow2 empty.qcow2 20G
	check info sh -c 'qemu-img info empty.qcow2 | grep "virtual size: 20 GiB"'
	check resize sh -c 'qemu-img resize empty.qcow2 30G && qemu-img info empty.qcow2 | grep "30 GiB"'
	for kind in qcow2 vmdk vhdx vpc; do
		options=
		[ "$kind" = vpc ] && options='-o force_size=on'
		check "$kind" sh -c "qemu-img convert -f raw -O $kind $options disk.raw disk.$kind &&
			qemu-img compare -f raw -F $kind disk.raw disk.$kind"
	done
	check overlay sh -c 'qemu-img create -f qcow2 -b disk.raw -F raw over.qcow2 &&
		qemu-img check over.qcow2 && qemu-img compare over.qcow2 disk.raw'
}

# A guest that a BIOS starts from a disk of each kind of controller, and
# over the network, from QEMU's own server.
bios_steps() {
	disk >disk.raw
	sector >sector.bin
	qemu-img convert -f raw -O qcow2 disk.raw disk.qcow2
	check virtio ends 33 guest -nic none -drive file=disk.qcow2,if=virtio
	check virtio-says grep 'the guest runs' serial
	check ahci ends 33 guest -nic none -drive file=disk.raw,format=raw,snapshot=on
	check nvme ends 33 guest -nic none -drive file=disk.raw,format=raw,if=none,id=d \
		-device nvme,drive=d,serial=one
	check usb ends 33 guest -nic none -device qemu-xhci \
		-drive file=disk.raw,format=raw,if=none,id=d -device usb-storage,drive=d
	check network ends 33 guest -boot n -netdev user,id=net,tftp="$PWD",bootfile=sector.bin \
		-device e1000,netdev=net
	check network-says grep 'the guest runs' serial
}

# The screen: the picture of it that QEMU's monitor writes, and VNC.
screen_steps() {
	disk >disk.raw
	mkfifo monitor
	timeout 600 qemu-system-x86_64 -M q35 -m 64M -nic none -drive file=disk.raw,format=raw,snapshot=on \
		-serial file:serial -monitor stdio -display vnc=127.0.0.1:77 <monitor >said 2>&1 &
	guest=$!
	exec 3>monitor
	check screen-starts waits 120 'the guest runs' serial
	check vnc sh -c 'curl --silent --max-time 5 telnet://127.0.0.1:5977 </dev/null | grep "RFB 003.008"'
	tells "screendump $PWD/screen.ppm"
	check screendump waits 60 P6 screen.ppm
	tells quit
	exec 3>&-
	check monitor-quits ends 0 wait "$guest"
}

# Sets $firmware to the folder with QEMU's own, of those QEMU says it looks
# in, and gives the guest an empty file of UEFI's variables, which it may
# write, as it may not in the bundle.
find_firmware() {
	firmware=$(qemu-system-x86_64 -L help | while read -r folder; do
		[ -e "$folder/edk2-i386-vars.fd" ] && echo "$folder"
	done | head -n 1)
	cat "$firmware/edk2-i386-vars.fd" >variables.fd
}

# UEFI, which finds nothing to start and says so, and keeps its settings in
# the file of variables it was given.
uefi_steps() {
	find_firmware
	guest -m 256M -nic none -drive if=pflash,format=raw,readonly=on,file="$firmware/edk2-x86_64-code.fd" \
		-drive if=pflash,format=raw,file=variables.fd &
	guest=$!
	check uefi-starts waits 300 'No bootable option or device was found' serial
	kill "$guest"
	wait "$guest"
	check uefi-keeps ends 1 cmp -s "$firmware/edk2-i386-vars.fd" variables.fd
}

# Dukovo itself, in a computer as `ob run` makes it where there is no KVM:
# its services start, and its power button ends it.
dukovo_steps() {
	find_firmware
	mkfifo monitor
	timeout 1800 qemu-system-x86_64 -M q35 -m 1G -smp 2 -accel tcg -cpu max -nic none -display none \
		-drive if=pflash,format=raw,readonly=on,file="$firmware/edk2-x86_64-code.fd" \
		-drive if=pflash,format=raw,file=variables.fd -device qemu-xhci \
		-drive file="$image",format=raw,snapshot=on,if=none,id=boot \
		-device usb-storage,drive=boot,bootindex=0 \
		-serial file:serial -monitor stdio -no-reboot <monitor >said 2>&1 &
	guest=$!
	exec 3>monitor
	check kernel-starts waits 300 'Radix' serial
	check services-start waits 900 'spark: started consoled' serial
	tells system_powerdown
	check powers-off waits 300 'syncing the filesystems' serial
	check ends ends 0 wait "$guest"
	exec 3>&-
}

rm -rf "$work"
mkdir -p "$work" || exit
if [ "${1-}" = dukovo ]; then
	image=${2:?the image to start}
	set -- dukovo
fi
for part; do
	held=0 checked=0
	mkdir "$work/$part" && cd "$work/$part" || exit
	"${part}_steps"
	echo "$part $held of $checked"
done
exit "$failed"
