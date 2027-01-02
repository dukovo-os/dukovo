// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The little of DER that a card's keys and certificates take (RFC 5280,
// RFC 8017 A.1.1, RFC 5480, RFC 8410). Nothing is verified: who trusts a
// certificate does that.

#include "der.h"

#include <string.h>

enum {
	INTEGER = 0x02,
	BIT_STRING = 0x03,
	OCTET_STRING = 0x04,
	OBJECT = 0x06,
	SEQUENCE = 0x30,
	VERSION = 0xa0,
};

// An element: its tag, what it holds, and the whole of it.
struct element {
	uint8_t tag;
	struct bytes contents;
	struct bytes whole;
};

// Takes the first element off `rest`. Tags of more than one byte, lengths of
// no end and lengths past three bytes are refused, as nothing read here has
// them.
static bool next(struct bytes *rest, struct element *element) {
	if(rest->length < 2 || (rest->at[0] & 0x1f) == 0x1f)
		return false;
	size_t header = 2, length = rest->at[1];
	if(length >= 0x80) {
		size_t count = length & 0x7f;
		if(count == 0 || count > 3 || rest->length - header < count)
			return false;
		length = 0;
		for(size_t i = 0; i < count; i++)
			length = (length << 8) | rest->at[header + i];
		header += count;
	}
	if(length > rest->length - header)
		return false;
	element->tag = rest->at[0];
	element->contents = (struct bytes){rest->at + header, length};
	element->whole = (struct bytes){rest->at, header + length};
	rest->at += header + length;
	rest->length -= header + length;
	return true;
}

static bool expect(struct bytes *rest, uint8_t tag, struct element *element) {
	return next(rest, element) && element->tag == tag;
}

// An INTEGER that is not negative, without the zeros before it.
static bool number(struct bytes *rest, struct bytes *value) {
	struct element integer;
	if(!expect(rest, INTEGER, &integer) || integer.contents.length == 0
			|| (integer.contents.at[0] & 0x80))
		return false;
	*value = integer.contents;
	while(value->length > 0 && value->at[0] == 0) {
		value->at++;
		value->length--;
	}
	return true;
}

static bool is(struct bytes bytes, const uint8_t *expected, size_t length) {
	return bytes.length == length && memcmp(bytes.at, expected, length) == 0;
}

static bool rsa_key(struct bytes bits, struct public_key *key) {
	struct element pair;
	if(!expect(&bits, SEQUENCE, &pair) || bits.length != 0)
		return false;
	struct bytes rest = pair.contents;
	if(!number(&rest, &key->modulus) || !number(&rest, &key->exponent) || rest.length != 0)
		return false;
	// The sizes a PIV card has (SP 800-78 and YubiKey).
	size_t size = key->modulus.length;
	if((size != 256 && size != 384 && size != 512) || !(key->modulus.at[0] & 0x80)
			|| key->exponent.length == 0 || key->exponent.length > 8)
		return false;
	key->kind = KEY_RSA;
	key->bits = size * 8;
	return true;
}

static bool ec_key(struct bytes parameters, struct bytes point, struct public_key *key) {
	static const uint8_t p256[] = {0x06, 0x08, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07};
	static const uint8_t p384[] = {0x06, 0x05, 0x2b, 0x81, 0x04, 0x00, 0x22};
	if(is(parameters, p256, sizeof(p256))) {
		key->kind = KEY_P256;
		key->bits = 256;
	} else if(is(parameters, p384, sizeof(p384))) {
		key->kind = KEY_P384;
		key->bits = 384;
	} else {
		return false;
	}
	// Uncompressed, as a card gives it.
	if(point.length != 1 + 2 * key_bytes(key) || point.at[0] != 4)
		return false;
	key->curve = parameters;
	key->point = point;
	return true;
}

static bool ed25519_key(struct bytes object, struct bytes point, struct public_key *key) {
	if(point.length != 32)
		return false;
	key->kind = KEY_ED25519;
	key->bits = 255;
	key->curve = object;
	key->point = point;
	return true;
}

size_t key_bytes(const struct public_key *key) {
	return (key->bits + 7) / 8;
}

bool der_public_key(struct bytes spki, struct public_key *key) {
	static const uint8_t rsa[] = {0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x01};
	static const uint8_t ec[] = {0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01};
	static const uint8_t ed25519[] = {0x2b, 0x65, 0x70};
	memset(key, 0, sizeof(*key));
	struct element outer, identifier, string, object;
	if(!expect(&spki, SEQUENCE, &outer) || spki.length != 0)
		return false;
	struct bytes rest = outer.contents;
	if(!expect(&rest, SEQUENCE, &identifier) || !expect(&rest, BIT_STRING, &string)
			|| rest.length != 0)
		return false;
	struct bytes parameters = identifier.contents;
	// The first byte counts the bits that are not used; a key is whole bytes.
	if(!expect(&parameters, OBJECT, &object) || string.contents.length < 1
			|| string.contents.at[0] != 0)
		return false;
	struct bytes bits = {string.contents.at + 1, string.contents.length - 1};
	if(is(object.contents, rsa, sizeof(rsa)))
		return rsa_key(bits, key);
	if(is(object.contents, ec, sizeof(ec)))
		return ec_key(parameters, bits, key);
	if(is(object.contents, ed25519, sizeof(ed25519)))
		return ed25519_key(object.whole, bits, key);
	return false;
}

bool der_certificate(struct bytes certificate, struct certificate *fields) {
	struct element outer, signed_part, element;
	if(!expect(&certificate, SEQUENCE, &outer))
		return false;
	struct bytes rest = outer.contents;
	if(!expect(&rest, SEQUENCE, &signed_part))
		return false;
	rest = signed_part.contents;
	// A version 1 certificate leaves the version out.
	if(rest.length > 0 && rest.at[0] == VERSION && !next(&rest, &element))
		return false;
	if(!expect(&rest, INTEGER, &element))
		return false;
	fields->serial = element.whole;
	// The signature's algorithm.
	if(!expect(&rest, SEQUENCE, &element) || !expect(&rest, SEQUENCE, &element))
		return false;
	fields->issuer = element.whole;
	// The validity.
	if(!expect(&rest, SEQUENCE, &element) || !expect(&rest, SEQUENCE, &element))
		return false;
	fields->subject = element.whole;
	return true;
}

bool der_ecdsa_raw(struct bytes der, uint8_t *raw, size_t width) {
	struct element pair;
	if(!expect(&der, SEQUENCE, &pair) || der.length != 0)
		return false;
	struct bytes rest = pair.contents, r, s;
	if(!number(&rest, &r) || !number(&rest, &s) || rest.length != 0 || r.length > width
			|| s.length > width)
		return false;
	memset(raw, 0, 2 * width);
	memcpy(raw + width - r.length, r.at, r.length);
	memcpy(raw + 2 * width - s.length, s.at, s.length);
	return true;
}

bool der_octet_string(struct bytes wrapped, struct bytes *contents) {
	struct element string;
	if(!expect(&wrapped, OCTET_STRING, &string) || wrapped.length != 0)
		return false;
	*contents = string.contents;
	return true;
}
