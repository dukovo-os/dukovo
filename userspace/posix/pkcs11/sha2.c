// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// SHA-256, SHA-384 and SHA-512 (FIPS 180-4), checked against its examples in
// unit.c.

#include "sha2.h"

#include <string.h>

static const uint64_t K512[80] = {
	0x428a2f98d728ae22, 0x7137449123ef65cd, 0xb5c0fbcfec4d3b2f, 0xe9b5dba58189dbbc,
	0x3956c25bf348b538, 0x59f111f1b605d019, 0x923f82a4af194f9b, 0xab1c5ed5da6d8118,
	0xd807aa98a3030242, 0x12835b0145706fbe, 0x243185be4ee4b28c, 0x550c7dc3d5ffb4e2,
	0x72be5d74f27b896f, 0x80deb1fe3b1696b1, 0x9bdc06a725c71235, 0xc19bf174cf692694,
	0xe49b69c19ef14ad2, 0xefbe4786384f25e3, 0x0fc19dc68b8cd5b5, 0x240ca1cc77ac9c65,
	0x2de92c6f592b0275, 0x4a7484aa6ea6e483, 0x5cb0a9dcbd41fbd4, 0x76f988da831153b5,
	0x983e5152ee66dfab, 0xa831c66d2db43210, 0xb00327c898fb213f, 0xbf597fc7beef0ee4,
	0xc6e00bf33da88fc2, 0xd5a79147930aa725, 0x06ca6351e003826f, 0x142929670a0e6e70,
	0x27b70a8546d22ffc, 0x2e1b21385c26c926, 0x4d2c6dfc5ac42aed, 0x53380d139d95b3df,
	0x650a73548baf63de, 0x766a0abb3c77b2a8, 0x81c2c92e47edaee6, 0x92722c851482353b,
	0xa2bfe8a14cf10364, 0xa81a664bbc423001, 0xc24b8b70d0f89791, 0xc76c51a30654be30,
	0xd192e819d6ef5218, 0xd69906245565a910, 0xf40e35855771202a, 0x106aa07032bbd1b8,
	0x19a4c116b8d2d0c8, 0x1e376c085141ab53, 0x2748774cdf8eeb99, 0x34b0bcb5e19b48a8,
	0x391c0cb3c5c95a63, 0x4ed8aa4ae3418acb, 0x5b9cca4f7763e373, 0x682e6ff3d6b2b8a3,
	0x748f82ee5defb2fc, 0x78a5636f43172f60, 0x84c87814a1f0ab72, 0x8cc702081a6439ec,
	0x90befffa23631e28, 0xa4506cebde82bde9, 0xbef9a3f7b2c67915, 0xc67178f2e372532b,
	0xca273eceea26619c, 0xd186b8c721c0c207, 0xeada7dd6cde0eb1e, 0xf57d4f7fee6ed178,
	0x06f067aa72176fba, 0x0a637dc5a2c898a6, 0x113f9804bef90dae, 0x1b710b35131c471b,
	0x28db77f523047d84, 0x32caab7b40c72493, 0x3c9ebe0a15c9bebc, 0x431d67c49c100d4c,
	0x4cc5d4becb3e42b6, 0x597f299cfc657e2a, 0x5fcb6fab3ad6faec, 0x6c44198c4a475817,
};

static uint32_t rotate32(uint32_t word, unsigned bits) {
	return (word >> bits) | (word << (32 - bits));
}

static uint64_t rotate64(uint64_t word, unsigned bits) {
	return (word >> bits) | (word << (64 - bits));
}

static uint64_t big_endian(const uint8_t *bytes, size_t count) {
	uint64_t word = 0;
	for(size_t i = 0; i < count; i++)
		word = (word << 8) | bytes[i];
	return word;
}

// SHA-256's constants are the first halves of SHA-512's first 64.
static void block256(uint64_t state[8], const uint8_t *block) {
	uint32_t w[64], v[8];
	for(int i = 0; i < 16; i++)
		w[i] = (uint32_t)big_endian(block + 4 * i, 4);
	for(int i = 16; i < 64; i++) {
		uint32_t a = w[i - 15], b = w[i - 2];
		w[i] = w[i - 16] + w[i - 7] + (rotate32(a, 7) ^ rotate32(a, 18) ^ (a >> 3))
				+ (rotate32(b, 17) ^ rotate32(b, 19) ^ (b >> 10));
	}
	for(int i = 0; i < 8; i++)
		v[i] = (uint32_t)state[i];
	for(int i = 0; i < 64; i++) {
		uint32_t one = v[7] + (rotate32(v[4], 6) ^ rotate32(v[4], 11) ^ rotate32(v[4], 25))
				+ ((v[4] & v[5]) ^ (~v[4] & v[6])) + (uint32_t)(K512[i] >> 32) + w[i];
		uint32_t two = (rotate32(v[0], 2) ^ rotate32(v[0], 13) ^ rotate32(v[0], 22))
				+ ((v[0] & v[1]) ^ (v[0] & v[2]) ^ (v[1] & v[2]));
		memmove(v + 1, v, 7 * sizeof(v[0]));
		v[4] += one;
		v[0] = one + two;
	}
	for(int i = 0; i < 8; i++)
		state[i] = (uint32_t)(state[i] + v[i]);
}

static void block512(uint64_t state[8], const uint8_t *block) {
	uint64_t w[80], v[8];
	for(int i = 0; i < 16; i++)
		w[i] = big_endian(block + 8 * i, 8);
	for(int i = 16; i < 80; i++) {
		uint64_t a = w[i - 15], b = w[i - 2];
		w[i] = w[i - 16] + w[i - 7] + (rotate64(a, 1) ^ rotate64(a, 8) ^ (a >> 7))
				+ (rotate64(b, 19) ^ rotate64(b, 61) ^ (b >> 6));
	}
	memcpy(v, state, sizeof(v));
	for(int i = 0; i < 80; i++) {
		uint64_t one = v[7] + (rotate64(v[4], 14) ^ rotate64(v[4], 18) ^ rotate64(v[4], 41))
				+ ((v[4] & v[5]) ^ (~v[4] & v[6])) + K512[i] + w[i];
		uint64_t two = (rotate64(v[0], 28) ^ rotate64(v[0], 34) ^ rotate64(v[0], 39))
				+ ((v[0] & v[1]) ^ (v[0] & v[2]) ^ (v[1] & v[2]));
		memmove(v + 1, v, 7 * sizeof(v[0]));
		v[4] += one;
		v[0] = one + two;
	}
	for(int i = 0; i < 8; i++)
		state[i] += v[i];
}

static size_t block_size(const struct sha2 *sha) {
	return sha->size == 32 ? 64 : 128;
}

static void compress(struct sha2 *sha) {
	if(sha->size == 32)
		block256(sha->state, sha->block);
	else
		block512(sha->state, sha->block);
	sha->filled = 0;
}

void sha2_init(struct sha2 *sha, size_t size) {
	static const uint64_t start384[8] = {0xcbbb9d5dc1059ed8, 0x629a292a367cd507,
		0x9159015a3070dd17, 0x152fecd8f70e5939, 0x67332667ffc00b31, 0x8eb44a8768581511,
		0xdb0c2e0d64f98fa7, 0x47b5481dbefa4fa4};
	static const uint64_t start512[8] = {0x6a09e667f3bcc908, 0xbb67ae8584caa73b,
		0x3c6ef372fe94f82b, 0xa54ff53a5f1d36f1, 0x510e527fade682d1, 0x9b05688c2b3e6c1f,
		0x1f83d9abfb41bd6b, 0x5be0cd19137e2179};
	memset(sha, 0, sizeof(*sha));
	sha->size = size;
	memcpy(sha->state, size == 48 ? start384 : start512, sizeof(sha->state));
	// SHA-256 starts from the first halves of SHA-512's words.
	if(size == 32) {
		for(int i = 0; i < 8; i++)
			sha->state[i] >>= 32;
	}
}

void sha2_update(struct sha2 *sha, const void *bytes, size_t length) {
	const uint8_t *from = bytes;
	sha->length += length;
	while(length > 0) {
		size_t room = block_size(sha) - sha->filled;
		size_t take = length < room ? length : room;
		memcpy(sha->block + sha->filled, from, take);
		sha->filled += take;
		from += take;
		length -= take;
		if(sha->filled == block_size(sha))
			compress(sha);
	}
}

void sha2_final(struct sha2 *sha, uint8_t *digest) {
	size_t word = sha->size == 32 ? 4 : 8;
	// The length ends the last block, in two words of which the first is
	// zero for every length that fits in memory.
	size_t end = block_size(sha) - 2 * word;
	uint64_t bits = sha->length * 8;
	sha->block[sha->filled++] = 0x80;
	if(sha->filled > end) {
		memset(sha->block + sha->filled, 0, block_size(sha) - sha->filled);
		compress(sha);
	}
	memset(sha->block + sha->filled, 0, block_size(sha) - sha->filled);
	for(size_t i = 0; i < 8; i++)
		sha->block[block_size(sha) - 1 - i] = (uint8_t)(bits >> (8 * i));
	compress(sha);
	for(size_t i = 0; i < sha->size; i++)
		digest[i] = (uint8_t)(sha->state[i / word] >> (8 * (word - 1 - i % word)));
	explicit_bzero(sha, sizeof(*sha));
}

void sha2_of(size_t size, const void *bytes, size_t length, uint8_t *digest) {
	struct sha2 sha;
	sha2_init(&sha, size);
	sha2_update(&sha, bytes, length);
	sha2_final(&sha, digest);
}
