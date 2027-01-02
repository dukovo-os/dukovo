// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// RSA's paddings (RFC 8017). The signatures they make are checked against
// OpenSSL's verifier; unit.c has the shapes.

#include "pad.h"

#include <string.h>

#include "sha2.h"

const uint8_t SHA256_PREFIX[19] = {0x30, 0x31, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01,
	0x65, 0x03, 0x04, 0x02, 0x01, 0x05, 0x00, 0x04, 0x20};

bool pad_signature(uint8_t *block, size_t size, struct bytes prefix, struct bytes data) {
	if(size < 11 || prefix.length > size - 11 || data.length > size - 11 - prefix.length)
		return false;
	size_t message = prefix.length + data.length;
	block[0] = 0;
	block[1] = 1;
	memset(block + 2, 0xff, size - message - 3);
	block[size - message - 1] = 0;
	if(prefix.length > 0)
		memcpy(block + size - message, prefix.at, prefix.length);
	if(data.length > 0)
		memcpy(block + size - data.length, data.at, data.length);
	return true;
}

// MGF1 (RFC 8017, B.2.1), XORed into `out`.
static void mask(uint8_t *out, size_t length, struct bytes seed, size_t hash) {
	uint8_t digest[SHA2_MAX];
	size_t done = 0;
	for(uint32_t counter = 0; done < length; counter++) {
		uint8_t count[4] = {(uint8_t)(counter >> 24), (uint8_t)(counter >> 16),
			(uint8_t)(counter >> 8), (uint8_t)counter};
		struct sha2 sha;
		sha2_init(&sha, hash);
		sha2_update(&sha, seed.at, seed.length);
		sha2_update(&sha, count, sizeof(count));
		sha2_final(&sha, digest);
		for(size_t i = 0; i < hash && done < length; i++)
			out[done++] ^= digest[i];
	}
}

bool pad_pss(uint8_t *block, size_t size, uint8_t top, struct bytes digest, size_t hash,
		size_t mgf_hash, struct bytes salt) {
	// The encoded message has one bit less than the modulus.
	unsigned top_bits = 0;
	for(unsigned bit = 0; bit < 8; bit++) {
		if(top >> bit)
			top_bits = bit + 1;
	}
	if(top_bits == 0)
		return false;
	// A modulus of 8n+1 bits leaves the block's first byte for a zero.
	uint8_t *encoded = block;
	size_t length = size;
	if(top_bits == 1) {
		*encoded++ = 0;
		length--;
	}
	if(digest.length != hash || length < hash + 2 || salt.length > length - hash - 2)
		return false;
	// H = Hash(eight zeros, digest, salt).
	static const uint8_t zeros[8];
	uint8_t *h = encoded + length - hash - 1;
	struct sha2 sha;
	sha2_init(&sha, hash);
	sha2_update(&sha, zeros, sizeof(zeros));
	sha2_update(&sha, digest.at, digest.length);
	sha2_update(&sha, salt.at, salt.length);
	sha2_final(&sha, h);
	size_t db = length - hash - 1;
	memset(encoded, 0, db);
	encoded[db - salt.length - 1] = 1;
	if(salt.length > 0)
		memcpy(encoded + db - salt.length, salt.at, salt.length);
	mask(encoded, db, (struct bytes){h, hash}, mgf_hash);
	if(top_bits > 1)
		encoded[0] &= (uint8_t)(0xff >> (9 - top_bits));
	encoded[length - 1] = 0xbc;
	return true;
}

// 1 for a byte that is zero, with no branch on what was decrypted.
static size_t is_zero(uint8_t byte) {
	return ((size_t)byte - 1) >> (sizeof(size_t) * 8 - 1);
}

bool unpad_decrypted(const uint8_t *block, size_t size, size_t *start, size_t *length) {
	if(size < 11)
		return false;
	// 00 02, at least eight bytes that are not zero, 00, the message. The
	// whole block is read whatever it holds, so that the time says nothing
	// of where the padding ends.
	size_t found = 0, end = 0;
	for(size_t i = 2; i < size; i++) {
		size_t first = is_zero(block[i]) & (found ^ 1);
		end |= i & (0 - first);
		found |= first;
	}
	size_t good = is_zero(block[0]) & is_zero((uint8_t)(block[1] ^ 2)) & found & (end >= 10);
	if(!good)
		return false;
	*start = end + 1;
	*length = size - end - 1;
	return true;
}
