// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What the module reads of DER (X.690): a public key's SubjectPublicKeyInfo,
// a certificate's names and serial number, and an ECDSA signature. The bytes
// come from a card, so they are a stranger's: every length is checked against
// what is there, nothing is copied or allocated, and nothing recurses.

#ifndef DUKOVO_DER_H
#define DUKOVO_DER_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

// Bytes that somebody else owns.
struct bytes {
	const uint8_t *at;
	size_t length;
};

enum key_kind {
	KEY_RSA,
	KEY_P256,
	KEY_P384,
	KEY_ED25519,
};

struct public_key {
	enum key_kind kind;
	// An RSA key's numbers, without leading zeros.
	struct bytes modulus;
	struct bytes exponent;
	// The curve as the whole OBJECT IDENTIFIER, and the point.
	struct bytes curve;
	struct bytes point;
	// The modulus's or the curve's size.
	size_t bits;
};

// A certificate's fields as CKA_ISSUER, CKA_SERIAL_NUMBER and CKA_SUBJECT
// hold them: each a whole DER element.
struct certificate {
	struct bytes serial;
	struct bytes issuer;
	struct bytes subject;
};

// The bytes of an RSA modulus or signature, or of a number of the curve.
size_t key_bytes(const struct public_key *key);

// Reads a SubjectPublicKeyInfo. False for one that is malformed or of a kind
// no PIV key of this system has.
bool der_public_key(struct bytes spki, struct public_key *key);

bool der_certificate(struct bytes certificate, struct certificate *fields);

// Writes the signature `der`, a SEQUENCE of r and s, as r and s of `width`
// bytes each to `raw`.
bool der_ecdsa_raw(struct bytes der, uint8_t *raw, size_t width);

// The contents of `wrapped`, if it is one OCTET STRING and nothing more.
bool der_octet_string(struct bytes wrapped, struct bytes *contents);

#endif
