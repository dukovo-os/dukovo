#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# Builds CPython for Radix (ob(1), PORTS) into the bundle's folder
# ($PORT_BUNDLE, ADRs 0370 and 0495): bin/python3 with every module of
# the standard library that has its C code built in but _ctypes, the
# library itself in lib/pythonX.Y, compiled, with its test suite, and pip.
#
# One script builds every line of Python the catalog has: a port of
# another line links to it. The port that runs it gives the line, the
# version and the bundle's id in its recipe.toml and pip3 and the pip
# patches (patches-pip/) in its folder ($PORT_DIR). The scripts that check
# what the patches change, pack the wheel and take the build machine's
# paths out of sysconfig's data are in this script's own folder, which a
# link to it does not change.
#
# A cross build of CPython runs a Python of the same version on the build
# machine, to freeze modules and write the build's own files, so one is
# built first, for that machine, in host/. python3 is a dynamic program (the
# compiler wrapper's -dynamic, ADR 0071) that exports its symbols
# (-Wl,--export-dynamic, patch 0007), as the extension modules the dynamic
# linker loads call the interpreter through them, and as Debian builds it,
# for speed: no libpython. The standard library's modules are part of it
# (MODULE_BUILDTYPE=static), so importing them costs no dlopen. _ctypes is
# a file of its own, as libffi's static trampolines map their code from
# the file that holds libffi, and the modules of packages built for
# Dukovo are files too. Its prefix is the folder of an installation for
# everyone; Python finds its library from its own path, which the kernel
# gives (patch 0003), so a person's own installation, in ~/applications,
# finds its library as well.
set -eu

here=$(dirname "$(readlink -f "$0")")

# What the recipe says: the bundle's id, the version, and the line, which
# is the version's major and minor numbers. The folder of a bundle with a
# line has the line after an @ (ADR 0387).
recipe_value() {
	sed -n "s/^$1 = \"\\([^\"]*\\)\".*/\\1/p" "$PORT_DIR/recipe.toml" | head -n 1
}
id=$(recipe_value id)
full=$(recipe_value version)
line=$(echo "$full" | cut -d. -f1,2)
if [ -z "$id" ] || [ -z "$full" ] || [ "$line" != "$(recipe_value line)" ]; then
	echo "python: $PORT_DIR/recipe.toml has id '$id', version '$full' and line '$(recipe_value line)':" \
		"the line must be the version's major and minor numbers" >&2
	exit 1
fi
prefix="/applications/$id@$line"
# What the extension modules of this line are called: .cpython-315-x86_64-radix.so
# (patch 0008).
suffix=".cpython-$(echo "$line" | tr -d .)-x86_64-radix.so"

openssl="$PORT_INFO/../openssl/for-bundles"
if [ ! -f "$openssl/libraries/libssl.a" ]; then
	echo "python: no OpenSSL libraries in $openssl: build the openssl port again" >&2
	exit 1
fi
# The layout --with-openssl names: include/ and lib/.
ssl="$PORT_BUILD/openssl"
mkdir -p "$ssl"
ln -sfn "$openssl/include" "$ssl/include"
ln -sfn "$openssl/libraries" "$ssl/lib"

# The build machine's Python, with what the build machine has. Dukovo has
# no libraries for programs to be built with, so there it takes the ports',
# which are for it. config.guess does not know it.
mkdir -p "$PORT_BUILD/host"
cd "$PORT_BUILD/host"
if [ "$(uname -s)" = Dukovo ]; then
	set -- --build=x86_64-pc-none --with-openssl="$ssl" \
		CPPFLAGS="-I$SYSROOT/system/include" LDFLAGS="-L$SYSROOT/system/libraries"
else
	set -- PKG_CONFIG_LIBDIR= PKG_CONFIG_SYSROOT_DIR=
fi
env CC=cc CXX=c++ AR=ar RANLIB=ranlib NM=nm STRIP=strip CFLAGS=-O2 CONFIG_SITE= \
	"$PORT_SRC/configure" --prefix="$PORT_BUILD/host-install" --without-ensurepip \
	--disable-test-modules "$@" >configure.log 2>&1 || {
	tail -n 40 configure.log >&2
	exit 1
}
make -j"$JOBS" >make.log 2>&1 || {
	tail -n 60 make.log >&2
	exit 1
}
python="$PORT_BUILD/host/python"

# The same Python, installed, is what `ob wheels` builds packages with
# (ADR 0915): its virtual environments run it, and it must have what the
# build backends and pip ask of a Python (zlib, TLS, ctypes, bz2 and
# lzma), which the build machine's -dev packages give it (the
# Containerfile's). It is kept in $PORT_INFO/build-python, which CI's
# cache holds as it holds the rest of out/ports, and run from there: it
# finds its library by where its program is, so that the folder may be
# moved. Both lines of the catalog keep one, whose version is the line's.
make install >install-host.log 2>&1 || {
	tail -n 60 install-host.log >&2
	exit 1
}
rm -rf "$PORT_INFO/build-python"
cp -R "$PORT_BUILD/host-install" "$PORT_INFO/build-python"
# Without what only a program built against it needs (its static library
# and configuration), the test suite, IDLE and Tk's module: about 100 MB
# less in the cache.
rm -rf "$PORT_INFO/build-python/lib/python$line"/config-* \
	"$PORT_INFO/build-python/lib/python$line/test" \
	"$PORT_INFO/build-python/lib/python$line/idlelib" \
	"$PORT_INFO/build-python/lib/python$line/tkinter" \
	"$PORT_INFO/build-python/lib/libpython$line.a"
if ! "$PORT_INFO/build-python/bin/python3" -I -c \
	'import bz2, ctypes, lzma, ssl, sys, zlib; sys.exit(0 if sys.base_prefix.endswith("/build-python") else 1)'; then
	echo "python: the build machine's Python lacks zlib, ssl, ctypes, bz2 or lzma" \
		"(install zlib1g-dev libssl-dev libffi-dev libbz2-dev liblzma-dev)" >&2
	exit 1
fi

mkdir -p "$PORT_BUILD/radix/Modules"
cd "$PORT_BUILD/radix"
# The modules that are files of their own. configure leaves a Setup.local
# that is there as it is, and makesetup takes the first rule for a module:
# this one comes before the standard library's, which would make _ctypes
# part of python3. The flags and the libraries of the module are
# configure's (MODULE__CTYPES_CFLAGS and MODULE__CTYPES_LDFLAGS: libffi's,
# which is a static library of the sysroot).
cat >Modules/Setup.local <<'EOF'
*shared*
_ctypes _ctypes/_ctypes.c _ctypes/callbacks.c _ctypes/callproc.c _ctypes/stgdict.c _ctypes/cfield.c
EOF
# What configure cannot find out without running a program for Radix, or
# would find out differently than Radix has it:
# - /dev/ptmx is there, and /dev/ptc, AIX's, is not. getaddrinfo answers
#   as the standard says. The C library's backtrace(3) looks for libgcc_s,
#   which a program of the bundle has not, and says so on standard error
#   each time Python calls it as it starts: without execinfo.h, Python
#   does not. The select module's kqueue names EVFILT_TIMER, which Radix's
#   kqueue(2) does not have (radix-posix(7)), so it is left out, and
#   `selectors` waits with poll;
# - the C library has epoll, eventfd, timerfd and memfd_create (ADR 0612
#   to 0614), and configure is told it has none of them until a boot test
#   runs asyncio and the os module over them: the functions by their
#   answers, and --disable-epoll for the lines whose configure has it;
# - configure links what it tests as a static program, as the compiler
#   wrapper does unless it is told -dynamic, and a static program has no
#   dlopen to find. python3 is dynamic and has it in libc.so, so configure
#   is told it is there. Left to find none, it would make every module a
#   stub that cannot be imported, which the checks below look for;
# - aligned access is not required on x86-64, and configure, which cannot
#   run a program to ask, takes it to be, which gives string hashing the
#   slower FNV in place of SipHash13; computed gotos work with Clang,
#   which --with-computed-gotos says as configure cannot run the test;
# - libffi's complex double works, as it does on x86-64 from libffi 3.3 on.
# What the build is given, and what it asks configure for:
# - readline is built on libedit, the port's static library; ncurses'
#   terminal library, which libedit.pc names as a private library only, is
#   named here, as a static link needs it;
# - --with-lto needs LLVM's archiver by an absolute name, which the
#   toolchain's wrapper is, and the build writes it into sysconfig, from
#   where it is taken out below. The flags of LTO are given to every line:
#   3.12's configure adds them for a compiler with clang in its name only,
#   and the wrapper's has not. Whether ThinLTO links the interpreter with
#   the wrapper's static libraries, and the modules, is a question for the
#   first build; the build does not go on without it;
# - the modules that other packages are built with get
#   -fno-semantic-interposition in the flags sysconfig gives them, so that
#   what a module exports is called directly inside it. configure adds it
#   only with --enable-optimizations, which runs a profile build that
#   cannot run here.
MODULE_BUILDTYPE=static PREFIX="$prefix" \
	LLVM_AR="$TOOLCHAIN/bin/x86_64-radix-ar" \
	CFLAGS_NODIST=-flto=thin LDFLAGS_NODIST=-flto=thin \
	LIBEDIT_LIBS="-ledit -lncurses" \
	ac_cv_file__dev_ptmx=yes ac_cv_file__dev_ptc=no ac_cv_buggy_getaddrinfo=no \
	ac_cv_header_execinfo_h=no ac_cv_func_kqueue=no \
	ac_cv_func_eventfd=no ac_cv_func_timerfd_create=no ac_cv_func_memfd_create=no \
	ac_cv_func_epoll_create=no ac_cv_func_epoll_create1=no \
	ac_cv_func_dlopen=yes ac_cv_aligned_required=no \
	ac_cv_ffi_complex_double_supported=yes \
	x86_64-radix-configure "$PORT_SRC" --bindir="$prefix/bin" --libdir="$prefix/lib" \
	--datarootdir="$prefix/share" --sysconfdir="$prefix/etc" --localstatedir="$prefix/var" \
	CFLAGS="$CFLAGS -fno-semantic-interposition" \
	--with-build-python="$python" --disable-shared --without-ensurepip \
	--with-openssl="$ssl" --without-system-libmpdec --without-mimalloc --enable-ipv6 \
	--disable-epoll --with-computed-gotos --with-lto=thin --with-readline=editline \
	--with-dukovo-abi=1.0 \
	>configure.log 2>&1 || {
	tail -n 40 configure.log >&2
	exit 1
}
# What configure was to find and did not, which the build would go on
# without: a Python that cannot load a module, one without line editing,
# without _ctypes, or with a wheel platform of the generic name.
configured() {
	if ! grep -q -e "$1" "$2"; then
		echo "python: $3" >&2
		exit 1
	fi
}
configured '^#define HAVE_DLOPEN 1' pyconfig.h "configure did not find dlopen"
configured '^DYNLOADFILE=.*dynload_shlib\.o' Makefile "the build does not load modules from files (DYNLOADFILE)"
configured '^LINKFORSHARED=.*-dynamic' Makefile "python3 is not linked as a dynamic program (LINKFORSHARED)"
configured "^EXT_SUFFIX=.*$suffix\$" Makefile "the extension modules are not named $suffix (patch 0008)"
configured '^DUKOVO_ABI=.*1\.0' Makefile "the build has no Dukovo ABI for the platform of wheels"
configured '^checking how to link readline\.\.\. edit ' configure.log "readline is not built on libedit"
configured '^checking for stdlib extension module _ctypes\.\.\. yes' configure.log "_ctypes is not built: libffi is not found"
configured '^checking for stdlib extension module readline\.\.\. yes' configure.log "the readline module is not built"
configured '^MODULE__CTYPES_STATE=yes' Makefile "_ctypes is not part of the build"
configured '-flto=thin' Makefile "the build does not link with LTO"
make -j"$JOBS" >make.log 2>&1 || {
	tail -n 60 make.log >&2
	exit 1
}
make install DESTDIR="$PORT_BUILD/dest" >install.log 2>&1 || {
	tail -n 60 install.log >&2
	exit 1
}

# What the bundle keeps of the install: the interpreter, without its
# symbols, and the library, without what serves only a program built
# against Python's C library (libpython, its headers, python3-config),
# which nothing on Radix could load, and Tk's modules and IDLE, as
# Dukovo has no Tk.
from="$PORT_BUILD/dest$prefix"
# The headers are kept beside the port's other records, for building
# packages for this Python elsewhere than in the bundle, which has no
# compiler to build them with.
if [ ! -f "$from/include/python$line/pyconfig.h" ]; then
	echo "python: the install has no include/python$line/pyconfig.h" >&2
	exit 1
fi
# The stable ABI's names, which ob wheels (ADR 0915) holds an abi3 wheel to.
cp "$PORT_SRC/Misc/stable_abi.toml" "$PORT_INFO/stable_abi.toml"
rm -rf "$PORT_INFO/include/python$line"
mkdir -p "$PORT_INFO/include"
cp -R "$from/include/python$line" "$PORT_INFO/include/python$line"
lib="$PORT_BUNDLE/lib/python$line"
mkdir -p "$PORT_BUNDLE/bin" "$PORT_BUNDLE/lib"
$STRIP -o "$PORT_BUNDLE/bin/python3" "$from/bin/python$line"
cp -R "$from/lib/python$line" "$lib"
rm -rf "$lib/config-$line"* "$lib/idlelib" "$lib/tkinter" "$lib/turtledemo" "$lib/turtle.py" \
	"$lib/test/test_tkinter" "$lib/test/test_ttk" "$lib/test/test_idle"

# A module calls the interpreter through its program's dynamic symbols,
# which --export-dynamic keeps in the program, where LTO and --gc-sections
# drop what nothing in the program itself calls.
if ! $NM -D --defined-only "$PORT_BUNDLE/bin/python3" | grep -q ' PyModule_Create2$'; then
	echo "python: python3 does not export PyModule_Create2, which an extension module calls" >&2
	exit 1
fi

# The modules that are files: each that the build means to have is looked
# for. They are stripped as python3 is, but for a link, which is not a
# file of its own.
dynload="$lib/lib-dynload"
for module in _ctypes _ctypes_test; do
	if [ ! -f "$dynload/$module$suffix" ]; then
		echo "python: $dynload/$module$suffix is not in the build" >&2
		exit 1
	fi
done
find "$dynload" -name '*.so' -type f -exec "$STRIP" {} +
# Python finds its platform's library by lib-dynload, where other systems
# keep extension modules; the folder has the modules that are files.
printf '%s\n' "The extension modules that python3 loads from files are in this folder." \
	"The others are part of python3, which has them built in, and Python finds" \
	"its library by this folder." >"$dynload/README"

# build-details.json (PEP 739, which the lines before 3.14 do not have)
# is written by the build machine's Python: it names the interpreter
# python$line, which the bundle does not keep, Linux's names of extension
# modules, and not this Python's, which a tool that builds packages for
# Dukovo reads from it (build-details.py).
details="$lib/build-details.json"
if [ -f "$details" ]; then
	"$python" -I -B "$here/build-details.py" --self-test
	"$python" -I -B "$here/build-details.py" "$details" "$prefix" "$suffix" x86_64-radix
fi

# What sysconfig keeps of the build is the Makefile's variables, and a
# build outside the source's folder writes the build machine's paths into
# them: the source's, the build folder's, the sysroot's, the checkout's,
# the compilers' (LLVM's archiver, which --with-lto names by where it is)
# and the home folder of the build's account, which the user base is under
# (ADR 0535). None of them names anything on the machine the bundle runs
# on, and each differs from one build machine to the next. The compilers
# become the names that the build gives configure everywhere else, which
# is how a program that needs one finds it; the sysroot's files get the
# paths they have on Dukovo, and the other folders names of their own. The
# build stops if a path of the build machine is left: one of the folders
# above, or a path in a home folder, a source folder or an out/ folder.
physical() {
	(cd "$1" && pwd -P)
}
root=${PORT_DIR%/ports/*}
set -- --map "$TOOLCHAIN/bin/=" --map "$(physical "$TOOLCHAIN")/bin/=" \
	--map "$SYSROOT=" --map "$(physical "$SYSROOT")=" \
	--map "$PORT_SRC=/build/source" --map "$(physical "$PORT_SRC")=/build/source" \
	--map "$PORT_BUILD=/build" --map "$(physical "$PORT_BUILD")=/build" \
	--map "$root=/dukovo" --map "$(physical "$root")=/dukovo" \
	--forbid "$PORT_SRC" --forbid "$PORT_BUILD" --forbid "$SYSROOT" --forbid "$TOOLCHAIN" \
	--forbid "$root" --forbid "$(physical "$root")"
if [ -n "${HOME:-}" ] && [ "$HOME" != / ]; then
	set -- "$@" --map "$HOME=~"
fi
found=
for file in "$lib"/_sysconfigdata_*.py "$lib"/_sysconfig_vars_*.json "$details"; do
	if [ -f "$file" ]; then
		set -- "$@" "$file"
		found=yes
	fi
done
if [ -z "$found" ]; then
	echo "python: $lib has no _sysconfigdata_*.py" >&2
	exit 1
fi
"$python" -I -B "$here/scrub-sysconfig.py" --self-test
"$python" -I -B "$here/scrub-sysconfig.py" "$@"
set -- "$lib"/_sysconfigdata_*.py
if ! grep -q "'DUKOVO_ABI': '1.0'" "$1"; then
	echo "python: $1 has no DUKOVO_ABI of 1.0, which names the platform of wheels" >&2
	exit 1
fi

install -m 0755 "$PORT_DIR/pip3" "$PORT_BUNDLE/bin/pip3"
# pip, from the wheel CPython carries for ensurepip: python3 -m pip
# installs for the person, in ~/.local, as the bundle's folder is sealed.
# The wheel is unpacked, patched and packed again, and the patched wheel
# takes the place of the original, so that a virtual environment gets
# the same pip. CMake unpacks the wheel, a ZIP archive: the build
# machine's Python has no zlib where the build machine has no zlib
# headers, as in ob's container. It reads and writes a ZIP archive of
# stored entries, which needs none, so the wheel is packed again that
# way (repack-wheel.py), the same at each build.
#
# The patches are not in patches/, which ob applies to CPython's source
# alone, and they are against the wheel's files (pip's own tree, with
# its license), not CPython's.
set -- "$lib"/ensurepip/_bundled/pip-*.whl
if [ $# -ne 1 ] || [ ! -f "$1" ]; then
	echo "python: $lib/ensurepip/_bundled has no pip wheel, or more than one" >&2
	exit 1
fi
wheel=$1
tree="$PORT_BUILD/pip-tree"
rm -rf "$tree"
mkdir -p "$tree"
(cd "$tree" && cmake -E tar xf "$wheel")
# A line whose pip is another has patches of its own in its folder.
patches="$PORT_DIR/patches-pip"
[ -d "$patches" ] || patches="$here/patches-pip"
set -- "$patches"/*.patch
if [ ! -f "$1" ]; then
	echo "python: no pip patches in $patches" >&2
	exit 1
fi
for patch in "$@"; do
	(cd "$tree" && patch -p1 --batch --forward --quiet <"$patch") || {
		echo "python: $patch does not apply to $wheel" >&2
		exit 1
	}
done
"$python" -I -B "$here/check-pip.py" "$tree" 2>"$PORT_BUILD/check-pip.log" || {
	cat "$PORT_BUILD/check-pip.log" >&2
	exit 1
}
"$python" -I -B "$here/repack-wheel.py" "$wheel" "$tree" "$PORT_BUILD/pip.whl"
install -m 0644 "$PORT_BUILD/pip.whl" "$wheel"
(cd "$lib/site-packages" && cmake -E tar xf "$wheel")

# Compiled once here, as nobody may write beside the bundle's modules: a
# hash that is not checked, as the files of a sealed bundle do not change
# and keep no times of their own; the test suite is left to compile as it
# runs, which keeps the bundle smaller.
find "$lib" -name __pycache__ -type d -prune -exec rm -rf {} +
"$python" -I -m compileall -q -j "$JOBS" --invalidation-mode unchecked-hash \
	-s "$PORT_BUNDLE" -p "$prefix" -x "/python$line/test/" "$lib" >/dev/null
