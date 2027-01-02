#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# Builds LLVM's compilers and tools to run on Dukovo (ob(1), PORTS; ADR
# 1442), as LLVM builds itself for another system: its table generators
# for the build machine first, with that machine's compiler, and then
# everything for Radix. Nearly all of it is one program, bin/llvm, which is
# Clang, LLD, ar, nm and the rest by the name it is run by, so that the
# code they share is in the bundle once; clangd and clang-format are
# programs of their own.
#
# The bundle carries what a program for Dukovo is built with, in sysroot/:
# the headers and libraries of the C library and of libc++, and the kernel's
# headers, as this build has them. Clang looks for it beside its own folder,
# wherever the bundle is.
#
# The libraries the tools are made of, and llvm-config, go to
# $PORT_INFO/for-rust: ports/rust builds its compiler with them.
set -eu

libraries="$SYSROOT/system/libraries"
version=23

# What ob sets for Radix would reach the build machine's own programs, which
# CMake configures on its own, through the environment.
toolchain=$CMAKE_TOOLCHAIN_FILE
unset CC CXX CFLAGS CXXFLAGS CMAKE_TOOLCHAIN_FILE

# CLANG_LINKS_TO_CREATE has the tools by the names other systems' build files
# use (cc, c++, cpp), which the one program must know; it knows the others.
# No program loads a library of the bundle, so none has a run path: LLVM's
# own would end in an empty entry, which ob refuses.
cmake -G Ninja -S "$PORT_SRC/llvm" -B "$PORT_BUILD/llvm" -Wno-dev \
	-DCMAKE_TOOLCHAIN_FILE="$toolchain" \
	-DCROSS_TOOLCHAIN_FLAGS_NATIVE="-DCMAKE_C_COMPILER=cc;-DCMAKE_CXX_COMPILER=c++" \
	-DCMAKE_BUILD_TYPE=Release \
	-DCMAKE_INSTALL_PREFIX="$PORT_BUILD/installed" \
	-DCMAKE_SKIP_RPATH=ON \
	-DLLVM_ENABLE_PROJECTS="clang;clang-tools-extra;lld" \
	-DLLVM_TARGETS_TO_BUILD="X86;AArch64;RISCV" \
	-DLLVM_HOST_TRIPLE=x86_64-unknown-radix \
	-DLLVM_DEFAULT_TARGET_TRIPLE=x86_64-unknown-radix \
	-DLLVM_TOOL_LLVM_DRIVER_BUILD=ON \
	-DLLVM_TOOL_LTO_BUILD=OFF \
	-DLLVM_TOOL_REMARKS_SHLIB_BUILD=OFF \
	-DCLANG_LINKS_TO_CREATE="clang++;clang-cl;clang-cpp;cc;c++;cpp" \
	-DDEFAULT_SYSROOT=../sysroot \
	-DLLVM_ENABLE_ASSERTIONS=OFF \
	-DLLVM_ENABLE_PLUGINS=OFF \
	-DCLANG_PLUGIN_SUPPORT=OFF \
	-DLLVM_ENABLE_ZLIB=FORCE_ON \
	-DZLIB_LIBRARY="$libraries/libz.a" \
	-DLLVM_ENABLE_ZSTD=FORCE_ON \
	-DLLVM_USE_STATIC_ZSTD=ON \
	-Dzstd_LIBRARY="$libraries/libzstd.a" \
	-DLLVM_ENABLE_LIBXML2=OFF \
	-DCLANG_ENABLE_LIBXML2=OFF \
	-DLLVM_ENABLE_LIBEDIT=OFF \
	-DLLVM_ENABLE_LIBPFM=OFF \
	-DLLVM_ENABLE_HTTPLIB=OFF \
	-DLLVM_ENABLE_BINDINGS=OFF \
	-DLLVM_INCLUDE_TESTS=OFF \
	-DLLVM_INCLUDE_BENCHMARKS=OFF \
	-DLLVM_INCLUDE_EXAMPLES=OFF \
	-DLLVM_INCLUDE_DOCS=OFF \
	${CCACHE_DIR:+-DLLVM_CCACHE_BUILD=ON} \
	>"$PORT_BUILD/configure.log" 2>&1 || {
	tail -n 60 "$PORT_BUILD/configure.log" >&2
	exit 1
}
ninja -C "$PORT_BUILD/llvm" -j"$JOBS" llvm-driver clangd clang-format \
	clang-resource-headers llvm-libraries NativeLLVMConfig \
	>"$PORT_BUILD/build.log" 2>&1 || {
	grep -A 30 '^FAILED' "$PORT_BUILD/build.log" | head -n 80 >&2
	exit 1
}

# The programs, and Clang's own headers.
mkdir -p "$PORT_BUNDLE/bin" "$PORT_BUNDLE/lib/clang/$version/lib/x86_64-unknown-radix"
for program in llvm clangd clang-format; do
	"$STRIP" -o "$PORT_BUNDLE/bin/$program" "$PORT_BUILD/llvm/bin/$program"
	chmod 755 "$PORT_BUNDLE/bin/$program"
done
cp -R "$PORT_BUILD/llvm/lib/clang/$version/include" "$PORT_BUNDLE/lib/clang/$version/"
# compiler-rt's builtins, which every program for Radix is linked with: the
# build machine's, as in Dukovo's own programs.
cp "$BUILTINS" "$PORT_BUNDLE/lib/clang/$version/lib/x86_64-unknown-radix/libclang_rt.builtins.a"

# What programs are built with. Only the C and C++ libraries' files and the
# kernel's headers: the sysroot has those of other ports too.
sysroot="$PORT_BUNDLE/sysroot"
for port in mlibc llvm-runtimes; do
	sed -n 's,^system/,&,p' "$PORT_INFO/../$port.files"
done | while read -r file; do
	case $file in
	# The system has these two; no program is linked with them by name.
	*/ld.so | *.so.1) continue ;;
	esac
	mkdir -p "$sysroot/${file%/*}"
	cp "$SYSROOT/$file" "$sysroot/$file"
done
cp -R "$SYSROOT/system/include/radix" "$sysroot/system/include/"

# For ports/rust: the libraries, their headers and llvm-config, which finds
# both from where it is.
rust="$PORT_INFO/for-rust"
rm -rf "$rust" "$PORT_BUILD/installed"
ninja -C "$PORT_BUILD/llvm" install-llvm-headers install-llvm-libraries \
	>"$PORT_BUILD/install.log" 2>&1 || {
	tail -n 40 "$PORT_BUILD/install.log" >&2
	exit 1
}
mkdir -p "$PORT_BUILD/installed/bin"
cp "$PORT_BUILD/llvm/NATIVE/bin/llvm-config" "$PORT_BUILD/installed/bin/"
mv "$PORT_BUILD/installed" "$rust"
sh "$PORT_DIR/source-sum.sh" "$PORT_SRC" >"$rust/source.sum"

# Nothing may name the folders it was built in.
if grep -rlF "$PORT_BUILD" "$PORT_BUNDLE"; then
	echo "llvm: the files above name the build's folder" >&2
	exit 1
fi
