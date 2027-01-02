// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The module's side of keysd's socket: a request is one line, its answer some
// lines, of which the last is `ok` or `no`. The wire is in
// userspace/programs/keysd/src/protocol.rs.

#ifndef DUKOVO_KEYSD_H
#define DUKOVO_KEYSD_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#include "der.h"
#include "pkcs11.h"

// The longest line, either way.
#define KEYSD_LINE_MAX (64 * 1024)
// The longest value of a request's field: what leaves its line, with two more
// fields, under KEYSD_LINE_MAX.
#define KEYSD_FIELD_MAX (32 * 1024)

// Takes a line of the answer before its last, cut into `words` of which
// there are `count`.
typedef void (*keysd_line)(void *context, char **words, size_t count);

struct keysd_request {
	const char *name;
	// The fields, sent as base64url; each at most KEYSD_FIELD_MAX bytes.
	const struct bytes *fields;
	size_t field_count;
};

// Where the one field of an `ok` goes, decoded.
struct keysd_result {
	uint8_t *at;
	size_t capacity;
	size_t length;
};

// Sends `request` and reads the answer. `line` takes the lines before the
// last and `result` the field of the `ok`; either may be NULL. A `no` comes
// back as the return value that says the same; CKR_DEVICE_ERROR is a keysd
// that is not there or answers what cannot be read.
CK_RV keysd_call(const struct keysd_request *request, keysd_line line, void *context,
		struct keysd_result *result);

// Decodes a field of a line: base64url without padding, or `-` for nothing.
bool keysd_decode(const char *word, uint8_t *out, size_t capacity, size_t *length);

// Writes the request's line and returns its length, 0 if it does not fit.
size_t keysd_encode(const struct keysd_request *request, char *line, size_t capacity);

#endif
