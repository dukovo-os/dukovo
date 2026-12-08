#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# Makes the Secure Boot test keys with OpenSSL: run it in this directory,
# and commit what it writes. `ob` signs test builds with them, the QEMU
# Secure Boot cases enroll the CA in OVMF's db, and the `authenticode`
# crate's tests sign and check with them (ADR 0966, design 1.2 step 1b).
# Every key here is for the tests alone and protects nothing: a machine
# that trusts this CA starts anything signed with a key everyone has.
#
#   ca          the test authority, RSA 2048: what a test machine's db
#               (and PK and KEK) holds
#   signing     the key test builds are signed with, certified by ca for
#               code signing
#
# Each key is in DER PKCS #8 (*.pk8, as `KeyFile` reads it) and each
# certificate in DER (*.der, as db holds it) and PEM (*.pem, for the
# tools the tests compare with). Each certificate lasts 20 years from the
# day this ran.
set -eu

days=7300
make_key() {
	openssl genpkey -algorithm RSA -pkeyopt rsa_keygen_bits:2048 -outform DER -out "$1-key.pk8" 2>/dev/null
}
finish() {
	openssl x509 -in "$1.pem" -outform DER -out "$1.der"
}

make_key ca
openssl req -x509 -new -key ca-key.pk8 -keyform DER -out ca.pem -days "$days" -sha256 \
	-subj "/O=Dukovo/CN=Dukovo Secure Boot test CA" -set_serial 0x44554b4f5445535443410001 \
	-addext "basicConstraints=critical,CA:TRUE,pathlen:0" \
	-addext "keyUsage=critical,keyCertSign,cRLSign"
finish ca

make_key signing
openssl req -new -key signing-key.pk8 -keyform DER -subj "/O=Dukovo/CN=Dukovo Secure Boot test signing" \
	-out signing.csr
cat >signing.ext <<'EXT'
basicConstraints = critical, CA:FALSE
keyUsage = critical, digitalSignature
extendedKeyUsage = codeSigning
subjectKeyIdentifier = hash
authorityKeyIdentifier = keyid
EXT
openssl x509 -req -in signing.csr -CA ca.pem -CAkey ca-key.pk8 -CAkeyform DER -out signing.pem \
	-days "$days" -sha256 -set_serial 0x44554b4f5445535453490001 -extfile signing.ext 2>/dev/null
rm signing.csr signing.ext
finish signing
