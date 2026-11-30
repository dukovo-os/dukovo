#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# Builds Ollama for Radix (ob(1), PORTS) into the bundle's folder
# ($PORT_BUNDLE, ADR 0902):
# - lib/ollama/: the engine, llama.cpp's llama-server, built by Ollama's
#   own CMake (llama/server) from the llama.cpp tree beside it, with
#   llama.cpp and ggml as shared libraries, ggml's CPU backends as one
#   plug-in for each level of the x86-64 instruction set, which ggml
#   loads the best of the processor's from the program's folder, and
#   libc++.so.1, which they all link, from the llvm-runtimes port, which
#   keeps it for bundles (ADR 0900). Each file is there under its soname,
#   as a bundle has no links, and finds the others through its run path,
#   $ORIGIN; packing checks that ld.so would (ADR 0900).
# - bin/ollama, with cgo (ADR 0901): Ollama finds lib/ollama beside its
#   own folder. bin/ollama-service, the service; conf/ollama.conf, its
#   settings; and the manual page, which Ollama has none of upstream.
# Lists the modules the program links for the bundle's SBOM and licenses
# (ADR 0600), and runs the test of patch 0005's meminfo reader on this
# machine, as it is the only code of the patches a host can run.
set -eu

cxx="$PORT_INFO/../llvm-runtimes/for-bundles/libraries"
if [ ! -f "$cxx/libc++.so.1" ]; then
	echo "ollama: no libc++.so.1 in $cxx: build the llvm-runtimes port again" >&2
	exit 1
fi
version=$(sed -n 's/^version = "\(.*\)"$/\1/p' "$PORT_DIR/recipe.toml")

# The engine. CMake configures from llama/server, which takes llama.cpp
# from the tree FETCHCONTENT_SOURCE_DIR_LLAMA_CPP names, applies Ollama's
# compatibility patch to it, and installs into the stage. The build's run
# paths are the install's, $ORIGIN alone: CMake copies the CPU plug-ins
# from the build's folder, and a build run path would name it. Links
# with libc++.so.1: -dynamic makes the programs dynamic, and -L lets
# -lc++, which x86_64-radix-c++ adds, find libc++.so before the static
# libc++.a. No OpenMP: ggml's own threads.
engine="$PORT_BUILD/engine"
stage="$PORT_BUILD/stage"
cmake -G Ninja -S "$PORT_SRC/llama/server" -B "$engine" -Wno-dev \
	-DCMAKE_TOOLCHAIN_FILE="$CMAKE_TOOLCHAIN_FILE" \
	-DCMAKE_BUILD_TYPE=Release \
	-DCMAKE_INSTALL_PREFIX="$stage" \
	-DCMAKE_BUILD_WITH_INSTALL_RPATH=ON \
	-DCMAKE_EXE_LINKER_FLAGS="-dynamic -L$cxx" \
	-DCMAKE_SHARED_LINKER_FLAGS="-L$cxx" \
	-DCMAKE_MODULE_LINKER_FLAGS="-L$cxx" \
	-DFETCHCONTENT_SOURCE_DIR_LLAMA_CPP="$PORT_SRC/llama.cpp" \
	-DFETCHCONTENT_FULLY_DISCONNECTED=ON \
	-DBUILD_SHARED_LIBS=ON \
	-DGGML_BACKEND_DL=ON \
	-DGGML_CPU_ALL_VARIANTS=ON \
	-DGGML_NATIVE=OFF \
	-DGGML_OPENMP=OFF \
	-DGGML_CCACHE=OFF \
	>"$PORT_BUILD/engine-configure.log" 2>&1 || {
	tail -n 40 "$PORT_BUILD/engine-configure.log" >&2
	exit 1
}
ninja -C "$engine" -j"$JOBS" >"$PORT_BUILD/engine-build.log" 2>&1 || {
	tail -n 60 "$PORT_BUILD/engine-build.log" >&2
	exit 1
}
ninja -C "$engine" install >"$PORT_BUILD/engine-install.log" 2>&1 || {
	tail -n 40 "$PORT_BUILD/engine-install.log" >&2
	exit 1
}

# lib/ollama: each ELF file of the stage's under its soname, or its own
# name when it has none (llama-server, the CPU plug-ins), stripped; the
# links to them and llama-quantize, which Ollama does not run, left out.
lib="$PORT_BUNDLE/lib/ollama"
mkdir -p "$lib"
for file in "$stage/lib/ollama"/*; do
	name=${file##*/}
	[ -L "$file" ] && continue
	case $name in
	*LICENSE)
		install -m 0644 "$file" "$lib/$name"
		continue
		;;
	llama-quantize | libllama-quantize-impl.so) continue ;;
	esac
	soname=$(x86_64-radix-readelf -d "$file" | sed -n 's/.*(SONAME)[^[]*\[\(.*\)\]/\1/p')
	$STRIP -o "$lib/${soname:-$name}" "$file"
done
install -m 0644 "$cxx/libc++.so.1" "$lib/libc++.so.1"

# The program. cgo builds the MLX glue's C, which Ollama links on every
# system, as Go for Radix does with --cgo.
mkdir -p "$PORT_BUNDLE/bin" "$PORT_BUNDLE/conf" "$PORT_BUNDLE/man/man1"
cd "$PORT_SRC"
"$GO_RADIX" --host test -count=1 -run TestParseRadixMeminfo ./discover/ \
	>"$PORT_BUILD/test.log" 2>&1 || {
	cat "$PORT_BUILD/test.log" >&2
	exit 1
}
"$GO_RADIX" --cgo build -p "$JOBS" \
	-ldflags "-s -w -X=github.com/ollama/ollama/version.Version=$version \
		-X=github.com/ollama/ollama/server.mode=release" \
	-o "$PORT_BUNDLE/bin/ollama" .
"$GO_RADIX" version -m "$PORT_BUNDLE/bin/ollama" >"$PORT_INFO/modules.txt"

install -m 0755 "$PORT_DIR/ollama-service" "$PORT_BUNDLE/bin/ollama-service"
install -m 0644 "$PORT_DIR/ollama.conf" "$PORT_BUNDLE/conf/ollama.conf"
scdoc <"$PORT_DIR/ollama.1.scd" >"$PORT_BUNDLE/man/man1/ollama.1"
