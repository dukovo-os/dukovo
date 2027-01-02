#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# Builds QEMU for Radix (ob(1), PORTS) into the bundle's folder
# ($PORT_BUNDLE, ADR 0370): its two programs, each static, in bin, and in
# share/qemu, where they look from their own place, the firmware and the
# keyboard layouts of an x86-64 computer. GLib, with PCRE2 inside, comes
# first and is installed for QEMU alone. QEMU's source brings the Meson
# both are built with.
set -eu

run() {
	log="$1.log"
	shift
	"$@" >"$log" 2>&1 || {
		tail -n 60 "$log" >&2
		exit 1
	}
}

cd "$PORT_BUILD"
mkdir -p meson
python3 -m zipfile -e "$PORT_SRC"/python/wheels/meson-*.whl meson
cat >meson/meson.py <<'END'
import sys
from mesonbuild.mesonmain import main
sys.exit(main())
END

# GLib takes its two subprojects from its tree: PCRE2, and gettext's
# calls, which Dukovo's C library does not have (intl/).
glib="$PORT_SRC/glib"
rm -rf "$glib"/subprojects/*.wrap "$glib/subprojects/intl"
cp -R "$PORT_DIR/intl" "$glib/subprojects/intl"
wrap() {
	printf '[wrap-file]\ndirectory = %s\n[provide]\n%s\n' "$1" "$2" >"$glib/subprojects/$1.wrap"
}
wrap intl 'intl = intl_dep'
wrap pcre2 'libpcre2-8 = libpcre2_8_dep'
# Where its dependencies and iconv's header are, and what its checks would
# run programs on Radix to learn.
cat >glib.ini <<END
[binaries]
pkg-config = 'pkg-config'
[properties]
have_c99_vsnprintf = true
have_c99_snprintf = true
have_unix98_printf = true
[built-in options]
c_args = ['-I$SYSROOT/system/include/libiconv']
cpp_args = ['-I$SYSROOT/system/include/libiconv']
END
run glib-configure python3 -B meson/meson.py setup glib "$glib" \
	--cross-file "$CROSS_FILE" --cross-file glib.ini --wrap-mode nodownload \
	--prefix="$PREFIX" --libdir=libraries --includedir=include \
	--buildtype=release -Ddefault_library=static \
	-Dselinux=disabled -Dlibmount=disabled -Dxattr=false -Dlibelf=disabled \
	-Dintrospection=disabled -Dnls=disabled -Dman-pages=disabled -Ddocumentation=false \
	-Ddtrace=disabled -Dsystemtap=disabled -Dsysprof=disabled \
	-Dglib_debug=disabled -Dtests=false
run glib-build ninja -C glib -j "$JOBS"
DESTDIR="$PORT_BUILD/libraries" run glib-install ninja -C glib install

# pkg-config puts PKG_CONFIG_SYSROOT_DIR before every folder it prints, so
# what QEMU links is in one folder like the sysroot: GLib and its parts,
# and links to the sysroot's own.
for kind in include libraries; do
	for file in "$SYSROOT/system/$kind"/*; do
		name=$(basename "$file")
		[ "$name" = pkgconfig ] || [ -e "libraries$PREFIX/$kind/$name" ] ||
			ln -s "$file" "libraries$PREFIX/$kind/$name"
	done
done
for name in libffi pixman-1 zlib libzstd; do
	cp "$SYSROOT/system/libraries/pkgconfig/$name.pc" "libraries$PREFIX/libraries/pkgconfig/"
done
export PKG_CONFIG_LIBDIR="$PORT_BUILD/libraries$PREFIX/libraries/pkgconfig"
export PKG_CONFIG_SYSROOT_DIR="$PORT_BUILD/libraries"
# The build machine's pkg-config, in place of one named for Radix.
export PKG_CONFIG=pkg-config

# What QEMU's wraps add to the sources they name.
for name in berkeley-softfloat-3 berkeley-testfloat-3; do
	cp -R "$PORT_SRC/subprojects/packagefiles/$name/." "$PORT_SRC/subprojects/$name/"
done
mkdir -p qemu
cd qemu
# Everything QEMU can leave out is left out, and then named: what it needs
# for a computer with a network, a screen seen over VNC, a monitor to type
# at and each kind of disk image that `ob` writes. Its disk drivers wait
# in coroutines, which switch stacks with sigaltstack, as the C library has
# no swapcontext.
unset CFLAGS CXXFLAGS
run ../configure "$PORT_SRC/configure" \
	--cross-prefix=x86_64-radix- --cc="$CC" --cxx="$CXX" --host-cc=cc --cpu=x86_64 \
	--prefix=/qemu --static --enable-pie -Ddefault_library=static \
	--disable-download --disable-werror --without-default-features \
	--target-list=x86_64-softmmu --enable-system --enable-tools --enable-tcg --enable-hmp \
	--with-coroutine=sigaltstack --enable-trace-backends=nop \
	--enable-fdt=internal --enable-slirp --enable-pixman --enable-vnc --enable-zstd \
	--enable-tpm --enable-hv-balloon --enable-vhdx --enable-vmdk --enable-vpc
run ../build ninja -j "$JOBS" qemu-system-x86_64 qemu-img
cd ..

mkdir -p "$PORT_BUNDLE/bin" "$PORT_BUNDLE/share/qemu/keymaps"
for program in qemu-system-x86_64 qemu-img; do
	$STRIP -o "$PORT_BUNDLE/bin/$program" "qemu/$program"
done

# The firmware: SeaBIOS with its programs for each display, iPXE for each
# network card, QEMU's own small ones for starting a kernel it is given,
# and EDK II, which is UEFI.
firmware="$PORT_BUNDLE/share/qemu"
for name in bios.bin bios-256k.bin bios-microvm.bin \
	vgabios.bin vgabios-ati.bin vgabios-bochs-display.bin vgabios-cirrus.bin \
	vgabios-ramfb.bin vgabios-stdvga.bin vgabios-virtio.bin vgabios-vmware.bin \
	efi-e1000.rom efi-e1000e.rom pxe-eepro100.rom efi-ne2k_pci.rom efi-pcnet.rom \
	efi-rtl8139.rom efi-virtio.rom efi-vmxnet3.rom \
	kvmvapic.bin linuxboot_dma.bin multiboot_dma.bin pvh.bin; do
	install -m 0644 "$PORT_SRC/pc-bios/$name" "$firmware/$name"
done
for name in edk2-x86_64-code.fd edk2-x86_64-secure-code.fd; do
	bzip2 -dc "$PORT_SRC/pc-bios/$name.bz2" >"$firmware/$name"
done
python3 "$PORT_DIR/empty-variables.py" "$firmware/edk2-i386-vars.fd"
for map in "$PORT_SRC"/pc-bios/keymaps/*; do
	[ "${map##*/}" = meson.build ] || install -m 0644 "$map" "$firmware/keymaps/"
done

# The programs must not look for anything in the folders of this build.
if grep -lI -r -e "$PORT_BUILD" -e "$PORT_SRC" "$PORT_BUNDLE" >&2 ||
	grep -la -e "$PORT_BUILD" "$PORT_BUNDLE"/bin/* >&2; then
	echo "qemu: the files above name folders of the build machine" >&2
	exit 1
fi
