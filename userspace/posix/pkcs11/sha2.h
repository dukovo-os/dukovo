// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// SHA-256, SHA-384 and SHA-512 (FIPS 180-4), for the mechanisms that hash in
// the module. A card signs a digest it is given.

#ifndef DUKOVO_SHA2_H
#define DUKOVO_SHA2_H

#include <stddef.h>
#include <stdint.h>

// The longest digest, SHA-512's.
#define SHA2_MAX 64

struct sha2 {
	// SHA-256 works in the low halves.
	uint64_t state[8];
	uint8_t block[128];
	size_t filled;
	// Bytes taken in all.
	uint64_t length;
	// 32, 48 or 64, which also says which function it is.
	size_t size;
};

// Starts the function whose digest is `size` bytes: 32, 48 or 64.
void sha2_init(struct sha2 *sha, size_t size);
void sha2_update(struct sha2 *sha, const void *bytes, size_t length);
// Writes `sha->size` bytes and wipes `sha`.
void sha2_final(struct sha2 *sha, uint8_t *digest);
void sha2_of(size_t size, const void *bytes, size_t length, uint8_t *digest);

#endif
