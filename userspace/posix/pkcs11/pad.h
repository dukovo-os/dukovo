// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The padding of RSA (RFC 8017), which a card leaves to its user: a PIV card
// computes the bare RSA operation on a block as long as the modulus.

#ifndef DUKOVO_PAD_H
#define DUKOVO_PAD_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#include "der.h"

// PKCS #1 v1.5 for a signature: `block` of `size` bytes takes `prefix` and
// then `data`. False if they do not fit with the 11 bytes of padding.
bool pad_signature(uint8_t *block, size_t size, struct bytes prefix, struct bytes data);

// The DigestInfo that stands before a SHA-256 digest (RFC 8017, 9.2).
extern const uint8_t SHA256_PREFIX[19];

// EMSA-PSS (RFC 8017, 9.1.1) of `digest` into `block`, as long as the
// modulus, whose first byte is `top`. The digest, the mask's hash and the
// salt: `hash` and `mgf_hash` are digest sizes, and `salt` is the salt.
bool pad_pss(uint8_t *block, size_t size, uint8_t top, struct bytes digest, size_t hash,
		size_t mgf_hash, struct bytes salt);

// Takes the PKCS #1 v1.5 padding of an encryption off `block`: the message
// is `*length` bytes from `*start`.
bool unpad_decrypted(const uint8_t *block, size_t size, size_t *start, size_t *length);

#endif
