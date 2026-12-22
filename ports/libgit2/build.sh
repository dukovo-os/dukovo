#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# Builds libgit2 for Radix (ob(1), PORTS) with CMake: the static library,
# position independent so that a shared object can link it in, and its
# headers, in $PORT_INFO/for-bundles, where the ports of bundles take them
# from, with zlib from the sysroot and OpenSSL from the openssl port's
# folder of the same name. SSH runs the ssh program, which has the user's
# keys, agent and known hosts, so libssh2 is not needed. NTLM, which rests
# on MD4 and DES, is left out. Its two test programs and an archive of the
# repositories they read go in /system/tests/libgit2 with run.sh, which
# runs them in the posix boot test.
set -eu

openssl="$PORT_INFO/../openssl/for-bundles"
if [ ! -f "$openssl/libraries/libssl.a" ]; then
	echo "libgit2: no OpenSSL libraries in $openssl: build the openssl port again" >&2
	exit 1
fi

cd "$PORT_BUILD"
# libgit2 keeps the commit git names in the folder it is built in, which
# would be Dukovo's own: GIT_DIR has git find none.
GIT_DIR=/nonexistent cmake -G Ninja -S "$PORT_SRC" -B . -Wno-dev \
	-DCMAKE_TOOLCHAIN_FILE="$CMAKE_TOOLCHAIN_FILE" \
	-DCMAKE_BUILD_TYPE=Release \
	-DCMAKE_INSTALL_PREFIX="$PREFIX" \
	-DCMAKE_INSTALL_LIBDIR=libraries \
	-DCMAKE_LIBRARY_PATH=/system/libraries \
	-DCMAKE_POSITION_INDEPENDENT_CODE=ON \
	-DCMAKE_SIZEOF_VOID_P=8 \
	-DBUILD_SHARED_LIBS=OFF -DBUILD_CLI=OFF \
	-DUSE_HTTPS=OpenSSL -DUSE_SSH=exec -DUSE_AUTH_NTLM=OFF \
	-DUSE_COMPRESSION=zlib -DUSE_REGEX=builtin \
	-DOPENSSL_INCLUDE_DIR="$openssl/include" \
	-DOPENSSL_SSL_LIBRARY="$openssl/libraries/libssl.a" \
	-DOPENSSL_CRYPTO_LIBRARY="$openssl/libraries/libcrypto.a" \
	-DCLAR_FIXTURES=/tmp/libgit2/resources/ \
	>configure.log 2>&1 || {
	tail -n 40 configure.log >&2
	exit 1
}
ninja -j"$JOBS" >build.log 2>&1 || {
	tail -n 60 build.log >&2
	exit 1
}
stage="$PORT_BUILD/stage"
DESTDIR="$stage" ninja install >install.log 2>&1 || {
	tail -n 40 install.log >&2
	exit 1
}
kept="$PORT_INFO/for-bundles"
rm -rf "$kept"
mkdir -p "$kept/libraries"
cp -R "$stage$PREFIX/include" "$kept/include"
cp "$stage$PREFIX/libraries/libgit2.a" "$kept/libraries/"

out="$SYSROOT/system/tests/libgit2"
rm -rf "$out"
mkdir -p "$out"
for program in libgit2_tests util_tests; do
	# The image's copy without symbols; the build's keeps them, for a debugger.
	"$STRIP" -o "$out/$program" "$program"
done
# The sources have the permissions that the umask of who unpacked them left;
# the archive's are the same whoever builds it.
tar -C "$PORT_SRC/tests" --sort=name --owner=0 --group=0 --numeric-owner --mode=u=rwX,go=rX \
	--mtime="@$SOURCE_DATE_EPOCH" -cf - resources | gzip -n -9 >"$out/resources.tar.gz"
install -m 0755 "$PORT_DIR/run.sh" "$out/run"
