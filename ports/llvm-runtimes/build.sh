#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# Builds LLVM's C++ runtime for Radix (ob(1), PORTS; ADR 0090) with
# CMake, as LLVM's runtimes build does on its own, and installs it into
# the sysroot's /system/libraries: libc++, libc++abi and libunwind as
# static libraries, as every program in /system is static, with
# libc++abi on libunwind and all three on compiler-rt's builtins rather
# than GCC's. Threads are
# POSIX threads. The time zone database of std::chrono is left out until
# the system has tzdata (Phase 12). CMake is told that the C++ compiler
# works: it would check by linking a program, which x86_64-radix-c++
# links with libc++, not there until this has built it.
#
# A second build makes libc++ a shared library, libc++.so.1, with
# libc++abi and libunwind in it (ADR 0900), the C++ runtime of the
# system (ADR 0919): the sysroot's /system/libraries has the file under
# its soname, which the recipe's image list puts in the image, for C++
# code in shared libraries, as the modules of Python's wheels. The
# unversioned libc++.so link, which -lc++ looks for, goes into
# $PORT_INFO/for-bundles with a copy of the file, for the catalog's
# bundles that link it, and never into the sysroot: x86_64-radix-c++
# links -lc++ after -Bdynamic in its -dynamic and -shared modes, so a
# libc++.so in /system/libraries would be taken by every dynamic C++
# link of the image's ports. Both builds take the same settings but the
# ones that say what is shared, so both have the same ABI and the same
# headers.
set -eu

# Configures and builds the runtimes in the folder $1 with the settings
# both builds take, then the rest of the arguments.
build_in() {
	folder=$1
	shift
	mkdir -p "$folder"
	cmake -G Ninja -S "$PORT_SRC/runtimes" -B "$folder" -Wno-dev \
		-DCMAKE_TOOLCHAIN_FILE="$CMAKE_TOOLCHAIN_FILE" \
		-DCMAKE_BUILD_TYPE=Release \
		-DCMAKE_INSTALL_PREFIX="$PREFIX" \
		-DLIBUNWIND_INSTALL_LIBRARY_DIR=libraries \
		-DLIBCXXABI_INSTALL_LIBRARY_DIR=libraries \
		-DLIBCXX_INSTALL_LIBRARY_DIR=libraries \
		-DLIBCXX_INSTALL_MODULES_DIR=resources/libc++/v1 \
		-DCMAKE_CXX_COMPILER_WORKS=ON \
		-DLLVM_ENABLE_RUNTIMES="libunwind;libcxxabi;libcxx" \
		-DLLVM_INCLUDE_TESTS=OFF \
		-DLLVM_INCLUDE_DOCS=OFF \
		-DLIBUNWIND_ENABLE_SHARED=OFF \
		-DLIBUNWIND_USE_COMPILER_RT=ON \
		-DLIBUNWIND_INCLUDE_TESTS=OFF \
		-DLIBCXXABI_ENABLE_SHARED=OFF \
		-DLIBCXXABI_USE_LLVM_UNWINDER=ON \
		-DLIBCXXABI_USE_COMPILER_RT=ON \
		-DLIBCXXABI_INCLUDE_TESTS=OFF \
		-DLIBCXXABI_HAS_PTHREAD_API=ON \
		-DLIBCXX_CXX_ABI=libcxxabi \
		-DLIBCXX_USE_COMPILER_RT=ON \
		-DLIBCXX_INCLUDE_TESTS=OFF \
		-DLIBCXX_INCLUDE_BENCHMARKS=OFF \
		-DLIBCXX_HAS_PTHREAD_API=ON \
		-DLIBCXX_ENABLE_TIME_ZONE_DATABASE=OFF \
		"$@" >"$folder/configure.log" 2>&1 || {
		tail -n 40 "$folder/configure.log" >&2
		exit 1
	}
	ninja -C "$folder" -j"$JOBS" >"$folder/build.log" 2>&1 || {
		tail -n 60 "$folder/build.log" >&2
		exit 1
	}
}

# Nothing of an earlier build's headers in the way of this one's.
rm -rf "$SYSROOT/system/include/c++"
build_in "$PORT_BUILD/static" -DLIBCXX_ENABLE_SHARED=OFF
DESTDIR="$SYSROOT" ninja -C "$PORT_BUILD/static" install >"$PORT_BUILD/static/install.log" 2>&1

# libc++abi and libunwind go into libc++.so.1 whole, and export their
# functions from it (__cxa_throw, _Unwind_RaiseException), as a program
# linked with the static libraries has them: there is one unwinder and
# one copy of the exception runtime in a process, whichever of its
# libraries throws and catches.
build_in "$PORT_BUILD/shared" \
	-DLIBUNWIND_HIDE_SYMBOLS=OFF \
	-DLIBCXXABI_ENABLE_STATIC_UNWINDER=ON \
	-DLIBCXX_ENABLE_SHARED=ON \
	-DLIBCXX_ENABLE_STATIC=OFF \
	-DLIBCXX_ENABLE_STATIC_ABI_LIBRARY=ON
# The system's copy, under its soname, and no link to it.
rm -f "$SYSROOT/system/libraries/libc++.so"
install -m 0755 "$PORT_BUILD/shared/lib/libc++.so.1.0" "$SYSROOT/system/libraries/libc++.so.1"
kept="$PORT_INFO/for-bundles/libraries"
rm -rf "$PORT_INFO/for-bundles"
mkdir -p "$kept"
# libc++.so.1 is the soname every library linked with it asks for, and
# the file itself, as a bundle has no links; libc++.so is the name -lc++
# looks for, in this folder only.
cp "$PORT_BUILD/shared/lib/libc++.so.1.0" "$kept/libc++.so.1"
ln -s libc++.so.1 "$kept/libc++.so"
