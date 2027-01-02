#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# The steps of the tests of the catalog's compilers, on a Dukovo machine:
# the boot test `compilers` (tools/xtask/src/test/cases/compilers.rs) and
# this folder's compilers.toml run it.
#
#   compilers.sh PART...
#
# For each PART it builds and runs small programs, each of a kind that
# Dukovo itself or an app for it is made of, in a folder of its own in
# /tmp, and prints ok-NAME for each check that held and FAIL-NAME for each
# that did not, with the end of what its commands printed, then how many
# held. It exits with 1 if one did not. With BUNDLES set to a folder of
# bundles, as /applications, the compilers are run by their paths in their
# bundles there, as a script runs them, which asks no question.
set -u

work=/tmp/compilers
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
		tail -n 8 "$log"
	fi
}

# prints TEXT COMMAND...: whether the command succeeds and prints a line
# that holds TEXT.
prints() {
	text=$1
	shift
	"$@" >"$log.printed" 2>&1 || {
		cat "$log.printed"
		return 1
	}
	cat "$log.printed"
	grep -q -F -e "$text" "$log.printed"
}

# A program in C with the library's functions and threads, one that loads
# a library, and the tools that take objects apart and put them together.
c_steps() {
	cat >hello.c <<'END'
#include <math.h>
#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#if !defined(__radix__) || !defined(__dukovo__) || defined(__linux__)
#error "not Dukovo"
#endif

static _Thread_local int mine;

static void *half(void *arg)
{
	double *value = arg;

	mine++;
	*value = sqrt(*value) + mine;
	return NULL;
}

int main(int argc, char **argv)
{
	char name[8] = "nobody";
	double value = 16;
	pthread_t thread;

	if (argc > 1)
		strncpy(name, argv[1], sizeof name - 1);
	if (pthread_create(&thread, NULL, half, &value) || pthread_join(thread, NULL))
		return EXIT_FAILURE;
	printf("hello %s %.1f %d\n", name, value, mine);
	return EXIT_SUCCESS;
}
END
	check cc-builds cc -std=c17 -O2 -g -Wall -Wextra -Werror -o hello hello.c -lm -lpthread
	check cc-made prints 'hello ann 5.0 0' ./hello ann
	check cc-static sh -c 'llvm-readelf -l hello >all && ! grep INTERP all'
	check cc-hardened cc -O2 -D_FORTIFY_SOURCE=2 -fstack-protector-strong -flto -o hard hello.c
	check cc-hard-made prints 'hello ann' ./hard ann
	printf 'int answer(void) { return 42; }\n' >answer.c
	printf '#include <stdio.h>\nint answer(void);\nint main(void) { printf("answer %%d\\n", answer()); }\n' >asks.c
	check cc-shared cc -shared -fPIC -o libanswer.so answer.c
	check cc-dynamic cc -dynamic -o asks asks.c -L. -lanswer -Wl,-rpath,"$PWD"
	check cc-dynamic-made prints 'answer 42' ./asks
	check cc-objects cc -c answer.c asks.c
	check ar ar rcs libanswer.a answer.o
	check ranlib ranlib libanswer.a
	check nm prints 'T answer' nm libanswer.a
	rm libanswer.so
	check cc-archive cc -o asks asks.o -L. -lanswer
	check cc-archive-made prints 'answer 42' ./asks
	check objdump prints 'retq' objdump -d answer.o
	check readelf prints 'DYN (Shared object file)' readelf -h hello
	check objcopy objcopy -O binary -j .text answer.o answer.bin
	check size prints answer.o size answer.o
	check addr2line prints 'hello.c' sh -c 'addr2line -e hello "$(nm hello | sed -n "s/ T main$//p")"'
	check strip strip hello
	check strip-made prints 'hello nobody' ./hello
	check cpp prints 'radix 1' sh -c 'echo "radix __radix__" | cpp -P'
	printf 'int main(void) { return x; }\n' >wrong.c
	check cc-says-wrong sh -c '! cc -c wrong.c 2>said && grep "undeclared identifier" said'
	check cc-make prints 'answer 42' sh -c 'rm asks && make asks LDLIBS=libanswer.a >/dev/null && ./asks'
}

# A program in C++ with what the library and its run-time support do:
# exceptions, threads, streams, files and ranges.
cxx_steps() {
	cat >shapes.cpp <<'END'
#include <algorithm>
#include <filesystem>
#include <format>
#include <iostream>
#include <map>
#include <memory>
#include <ranges>
#include <stdexcept>
#include <string>
#include <thread>
#include <vector>

struct Shape {
  virtual ~Shape() = default;
  virtual double area() const = 0;
};
struct Square : Shape {
  double side;
  explicit Square(double s) : side(s) {
    if (s < 0) throw std::invalid_argument("a side below zero");
  }
  double area() const override { return side * side; }
};

int main() {
  std::vector<std::unique_ptr<Shape>> shapes;
  for (int n : std::views::iota(1, 4)) shapes.push_back(std::make_unique<Square>(n));
  double sum = 0;
  std::jthread([&] { for (auto &shape : shapes) sum += shape->area(); }).join();
  try {
    Square(-1);
  } catch (const std::exception &error) {
    std::cout << std::format("sum {} files {} caught {}\n", sum,
      std::ranges::distance(std::filesystem::directory_iterator(".")) > 0, error.what());
  }
}
END
	check cxx-builds c++ -std=c++23 -O2 -Wall -Werror -o shapes shapes.cpp
	check cxx-made prints 'sum 14 files true caught a side below zero' ./shapes
	check cxx-dynamic c++ -std=c++23 -dynamic -o shapes shapes.cpp
	check cxx-dynamic-made prints 'caught a side below zero' ./shapes
	check clang-format prints 'int main() { return 0; }' sh -c \
		'printf "int main(){return 0;}\n" | clang-format --style=LLVM'
	# As an editor asks it, with the flags a project without CMake names.
	echo -std=c++23 >compile_flags.txt
	check clangd prints 'All checks completed, 0 errors' clangd --check=shapes.cpp
	cat >CMakeLists.txt <<'END'
cmake_minimum_required(VERSION 4.0)
project(shapes LANGUAGES C CXX)
set(CMAKE_CXX_STANDARD 23)
find_package(Threads REQUIRED)
add_library(answer STATIC answer.c)
add_executable(shapes2 shapes.cpp)
target_link_libraries(shapes2 PRIVATE answer Threads::Threads)
enable_testing()
add_test(NAME runs COMMAND shapes2)
END
	printf 'int answer(void) { return 42; }\n' >answer.c
	check cmake-finds prints 'The CXX compiler identification is Clang 23' cmake -G Ninja -S . -B build
	check cmake-builds cmake --build build
	check cmake-tests prints '100% tests passed' ctest --test-dir build
	mkdir meson && cd meson || return
	printf "project('asks', 'c', 'cpp')\ntest('runs', executable('shapes3', '../shapes.cpp', override_options: ['cpp_std=c++23']))\n" >meson.build
	sed -i "s,'../shapes.cpp','shapes.cpp'," meson.build && cp ../shapes.cpp .
	check meson-finds prints 'C++ linker for the host machine: c++ ld.lld 23' meson setup build
	check meson-tests meson test -C build
	cd ..
}

# Programs for no system, as a kernel and a boot loader are.
bare_steps() {
	cat >start.c <<'END'
__attribute__((noreturn)) void _start(void) { for (;;) ; }
END
	printf 'SECTIONS { . = 0x100000; .text : { *(.text*) } }\n' >kernel.ld
	for target in x86_64 aarch64 riscv64; do
		check "$target-builds" clang --target="$target-unknown-none-elf" -ffreestanding \
			-nostdlib -static -fuse-ld=lld -Wl,-T,kernel.ld -o "$target.elf" start.c
		check "$target-made" prints 0x100000 readelf -h "$target.elf"
	done
	cat >boot.c <<'END'
unsigned long efi_main(void *image, void *system) { (void)image; (void)system; return 0; }
END
	check uefi-builds clang --target=x86_64-unknown-windows -ffreestanding -fshort-wchar \
		-nostdlib -fuse-ld=lld-link -Wl,-entry:efi_main -Wl,-subsystem:efi_application \
		-o boot.efi boot.c
	check uefi-made prints 'IMAGE_SUBSYSTEM_EFI_APPLICATION' llvm-readobj --file-headers boot.efi
	printf '.text\n.globl f\nf:\tret\n' >f.s
	check assembles clang --target=x86_64-unknown-none-elf -c f.s
}

# rustc by itself: a program with threads, files and a panic it catches,
# and libraries of each kind.
rustc_steps() {
	cat >hello.rs <<'END'
use std::collections::HashMap;
use std::sync::mpsc;

fn main() {
    let (tx, rx) = mpsc::channel();
    let threads: Vec<_> = (1..=4).map(|n| {
        let tx = tx.clone();
        std::thread::spawn(move || tx.send(n * n).unwrap())
    }).collect();
    drop(tx);
    let sum: i32 = rx.iter().sum();
    threads.into_iter().for_each(|thread| thread.join().unwrap());
    std::panic::set_hook(Box::new(|_| ()));
    let caught = std::panic::catch_unwind(|| panic!("oh")).is_err();
    let words: HashMap<_, _> = std::env::args().skip(1).map(|word| (word.len(), word)).collect();
    println!("{} sum {sum} caught {caught} word {}", std::env::consts::OS, words[&3]);
}
END
	check rustc-host prints 'host: x86_64-unknown-radix' rustc -vV
	check rustc-builds rustc --edition 2024 -O -D warnings hello.rs
	check rustc-made prints 'radix sum 30 caught true word ann' ./hello ann
	check rustc-debug rustc --edition 2024 -g hello.rs
	check rustc-debug-made prints 'word ann' ./hello ann
	check rustc-cc rustc --edition 2024 -C linker=cc -C linker-flavor=gcc hello.rs
	check rustc-cc-made prints 'word ann' ./hello ann
	cat >answer.rs <<'END'
#[unsafe(no_mangle)]
pub extern "C" fn answer() -> i32 { vec![40, 2].iter().sum() }
END
	printf '#include <stdio.h>\nint answer(void);\nint main(void) { printf("answer %%d\\n", answer()); }\n' >asks.c
	check rustc-archive rustc --crate-type staticlib -o libanswer.a answer.rs
	check rustc-archive-made prints 'answer 42' sh -c 'cc -o asks asks.c libanswer.a && ./asks'
	check rustc-shared rustc --crate-type cdylib -C target-feature=-crt-static \
		-o libanswer.so answer.rs
	check rustc-shared-made prints 'answer 42' sh -c \
		'cc -dynamic -o asks asks.c -L. -l:libanswer.so -Wl,-rpath,"$PWD" && ./asks'
	printf 'fn main() { let x: i32 = "a"; }\n' >wrong.rs
	check rustc-says-wrong sh -c '! rustc wrong.rs 2>said && grep "expected .i32., found" said'
}

# A workspace with a build script, a procedural macro and tests, with
# Cargo and the tools that come with it.
cargo_steps() {
	check cargo-new cargo new --quiet --vcs none app
	check cargo-lib cargo new --quiet --vcs none --lib app/answers
	printf '\n[lib]\nproc-macro = true\n' >>app/answers/Cargo.toml
	cat >app/answers/src/lib.rs <<'END'
//! Makes the answer.

/// The answer, as a number.
#[proc_macro]
pub fn answer(_: proc_macro::TokenStream) -> proc_macro::TokenStream {
    "42".parse().unwrap()
}
END
	printf 'answers = { path = "answers" }\n\n[workspace]\nmembers = ["answers"]\n' >>app/Cargo.toml
	cat >app/build.rs <<'END'
fn main() {
    let target = std::env::var("TARGET").unwrap();
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rustc-env=BUILT_FOR={target}");
}
END
	cat >app/src/main.rs <<'END'
fn main() {
    println!("answer {} for {}", answers::answer!(), env!("BUILT_FOR"));
}

#[test]
fn answers() {
    assert_eq!(answers::answer!(), 42);
}
END
	cd app || return
	check cargo-builds cargo build --offline
	check cargo-runs prints 'answer 42 for x86_64-unknown-radix' cargo run --offline --release
	check cargo-tests prints 'test result: ok. 1 passed' cargo test --offline
	check cargo-fmt cargo fmt --check
	check rustfmt rustfmt --edition 2024 --check src/main.rs
	check cargo-clippy cargo clippy --offline --all-targets -- -D warnings
	check cargo-doc cargo doc --offline --workspace --no-deps
	check cargo-doc-made grep -q 'The answer, as a number' target/doc/answers/macro.answer.html
	check rust-analyzer prints 'Total:' rust-analyzer analysis-stats --no-sysroot --disable-build-scripts .
	cd ..
	cargo new --quiet --vcs none --lib bare
	printf '#![no_std]\npub fn add(a: u32, b: u32) -> u32 { a + b }\n' >bare/src/lib.rs
	cd bare || return
	check cargo-aarch64 cargo build --offline --target aarch64-unknown-none
	check cargo-uefi cargo build --offline --target x86_64-unknown-uefi
	# A kernel's own target, with the library's core built for it, from the
	# crates that come with the library's source.
	check cargo-build-std cargo build --offline -Z build-std=core,alloc \
		--target riscv64gc-unknown-none-elf \
		--config "source.crates-io.replace-with='library'" --config \
		"source.library.directory='$(rustc --print sysroot)/lib/rustlib/src/rust/library/vendor'"
	cd ..
}

# Every command of the compilers by its name, and every other name LLVM's
# one program answers to: each says what version it is, or what it is. lld
# alone is told which of its linkers to be, as rustc tells rust-lld.
names_steps() {
	for name in clangd clang-format $llvm_names; do
		check "$name" prints 23.1.3 "$name" --version
	done
	check llvm prints 'OVERVIEW: llvm toolchain' llvm --help
	check llvm-lib prints 'OVERVIEW: LLVM Lib' llvm-lib '/?'
	for name in lld rust-lld; do
		check "$name" prints 'LLD 23.1.3' "$name" -flavor gnu --version
	done
	for name in rustc rustdoc cargo; do
		check "$name" prints 1.101.0-nightly "$name" --version
	done
	for name in rustfmt cargo-fmt; do
		check "$name" prints 'rustfmt 1.' "$name" --version
	done
	check clippy-driver prints 'clippy 0.1.101' clippy-driver --version
	check cargo-clippy prints 'clippy 0.1.101' cargo-clippy --version
	check rust-analyzer prints 'rust-analyzer 1.101.0-nightly' rust-analyzer --version
}

llvm_names='addr2line ar c++ c++filt cc clang clang++ clang-cl clang-cpp clang-scan-deps cpp ld
	ld.lld lld-link llvm-addr2line llvm-ar llvm-cxxfilt llvm-dwp llvm-nm
	llvm-objcopy llvm-objdump llvm-ranlib llvm-readelf llvm-readobj llvm-size llvm-strip
	llvm-symbolizer nm objcopy objdump ranlib readelf size strip'

rm -rf "$work"
mkdir -p "$work/.links" || exit
if [ -n "${BUNDLES-}" ]; then
	for bundle in cmake llvm make meson ninja pkgconf python rust; do
		PATH=$BUNDLES/$bundle/bin:$PATH
	done
	for name in lld llvm-lib rust-lld $llvm_names; do
		ln -s "$BUNDLES/llvm/bin/llvm" "$work/.links/$name"
	done
	PATH=$work/.links:$PATH
	export PATH
fi
for part; do
	held=0 checked=0
	mkdir "$work/$part" && cd "$work/$part" || exit
	"${part}_steps"
	echo "$part $held of $checked"
done
exit "$failed"
