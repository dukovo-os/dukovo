// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// One connection to keysd for one request (keysd.h): nothing is held open,
// so a fork or a keysd that started again leaves nothing behind. A line may
// hold a PIN or a decrypted secret, so every buffer of one is wiped. keysd
// logs what it refuses; the module itself says nothing.

#include "keysd.h"

#include <errno.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/time.h>
#include <sys/un.h>
#include <unistd.h>

// Only a test build answers elsewhere. No variable of the environment names
// the socket, as whoever sets it would be told the PIN.
#ifndef KEYSD_SOCKET
#define KEYSD_SOCKET "/system/live/keysd/socket"
#endif

// How long one read or write may take: longer than keysd waits for a person.
#define SECONDS_MAX 90
// More lines than any answer has: a key line for each slot of eight readers,
// and what a person is waited for.
#define LINES_MAX 512

static const char ALPHABET[] =
		"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

static size_t encoded_length(size_t length) {
	return (length * 4 + 2) / 3;
}

static void encode(const struct bytes bytes, char *out) {
	uint32_t held = 0;
	unsigned bits = 0;
	for(size_t i = 0; i < bytes.length; i++) {
		held = (held << 8) | bytes.at[i];
		bits += 8;
		while(bits >= 6) {
			bits -= 6;
			*out++ = ALPHABET[(held >> bits) & 0x3f];
		}
	}
	if(bits > 0)
		*out = ALPHABET[(held << (6 - bits)) & 0x3f];
}

bool keysd_decode(const char *word, uint8_t *out, size_t capacity, size_t *length) {
	*length = 0;
	if(strcmp(word, "-") == 0)
		return true;
	size_t letters = strlen(word);
	if(letters == 0 || letters % 4 == 1)
		return false;
	uint32_t held = 0;
	unsigned bits = 0;
	for(size_t i = 0; i < letters; i++) {
		const char *found = memchr(ALPHABET, word[i], sizeof(ALPHABET) - 1);
		if(!found)
			return false;
		held = (held << 6) | (uint32_t)(found - ALPHABET);
		bits += 6;
		if(bits >= 8) {
			bits -= 8;
			if(*length == capacity)
				return false;
			out[(*length)++] = (uint8_t)(held >> bits);
		}
	}
	return true;
}

size_t keysd_encode(const struct keysd_request *request, char *line, size_t capacity) {
	size_t length = strlen(request->name);
	if(length >= capacity)
		return 0;
	memcpy(line, request->name, length);
	for(size_t i = 0; i < request->field_count; i++) {
		struct bytes field = request->fields[i];
		if(field.length > KEYSD_FIELD_MAX)
			return 0;
		size_t word = field.length == 0 ? 1 : encoded_length(field.length);
		// The space before it and the newline after the last.
		if(word + 2 > capacity - length)
			return 0;
		line[length++] = ' ';
		if(field.length == 0)
			line[length] = '-';
		else
			encode(field, line + length);
		length += word;
	}
	if(length == capacity)
		return 0;
	line[length++] = '\n';
	return length;
}

static int connected(void) {
	struct sockaddr_un address = {.sun_family = AF_UNIX};
	struct timeval limit = {.tv_sec = SECONDS_MAX};
	int fd = socket(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0);
	if(fd < 0)
		return -1;
	snprintf(address.sun_path, sizeof(address.sun_path), "%s", KEYSD_SOCKET);
	// Without the limits a keysd that hangs is waited for, which is no reason
	// not to ask one that answers.
	(void)setsockopt(fd, SOL_SOCKET, SO_RCVTIMEO, &limit, sizeof(limit));
	(void)setsockopt(fd, SOL_SOCKET, SO_SNDTIMEO, &limit, sizeof(limit));
	if(connect(fd, (struct sockaddr *)&address, sizeof(address)) != 0) {
		close(fd);
		return -1;
	}
	return fd;
}

static bool send_all(int fd, const char *bytes, size_t length) {
	while(length > 0) {
		ssize_t sent = send(fd, bytes, length, MSG_NOSIGNAL);
		if(sent < 0 && errno == EINTR)
			continue;
		if(sent <= 0)
			return false;
		bytes += sent;
		length -= (size_t)sent;
	}
	return true;
}

// What a `no` says, for the program that asked.
static CK_RV refusal(const char *why) {
	static const struct {
		const char *word;
		CK_RV rv;
	} whys[] = {
		{"pin-wrong", CKR_PIN_INCORRECT},
		{"pin-blocked", CKR_PIN_LOCKED},
		{"pin-unset", CKR_USER_PIN_NOT_INITIALIZED},
		{"pin-needed", CKR_USER_NOT_LOGGED_IN},
		{"absent", CKR_DEVICE_REMOVED},
		{"timeout", CKR_FUNCTION_CANCELED},
		{"refused", CKR_FUNCTION_REJECTED},
	};
	for(size_t i = 0; i < sizeof(whys) / sizeof(whys[0]); i++) {
		if(strcmp(why, whys[i].word) == 0)
			return whys[i].rv;
	}
	return CKR_FUNCTION_FAILED;
}

// The most words a line has: `key` and its five fields.
#define WORDS_MAX 6

// Reads one line of the answer. True if it was the last, with `*rv` set.
static bool take_line(char *text, keysd_line line, void *context,
		struct keysd_result *result, CK_RV *rv) {
	// A `no` ends in a sentence, which is not for a program.
	bool no = strncmp(text, "no ", 3) == 0;
	char *words[WORDS_MAX];
	size_t count = 0;
	char *save = NULL;
	for(char *word = strtok_r(text, " ", &save); word && count < WORDS_MAX;
			word = strtok_r(NULL, " ", &save))
		words[count++] = word;
	if(no) {
		*rv = count >= 2 ? refusal(words[1]) : CKR_DEVICE_ERROR;
		return true;
	}
	if(count == 0 || strcmp(words[0], "ok") != 0) {
		if(line && count > 0)
			line(context, words, count);
		return false;
	}
	*rv = CKR_OK;
	if(result && (count != 2 || !keysd_decode(words[1], result->at, result->capacity,
			&result->length)))
		*rv = CKR_DEVICE_ERROR;
	return true;
}

// Reads lines into `buffer`, of KEYSD_LINE_MAX bytes, until the last.
static CK_RV read_answer(int fd, char *buffer, keysd_line line, void *context,
		struct keysd_result *result) {
	size_t filled = 0, lines = 0;
	CK_RV rv = CKR_DEVICE_ERROR;
	for(;;) {
		char *end = memchr(buffer, '\n', filled);
		if(end) {
			*end = '\0';
			if(++lines > LINES_MAX)
				return CKR_DEVICE_ERROR;
			if(take_line(buffer, line, context, result, &rv))
				return rv;
			size_t used = (size_t)(end - buffer) + 1;
			memmove(buffer, end + 1, filled - used);
			filled -= used;
			continue;
		}
		if(filled == KEYSD_LINE_MAX)
			return CKR_DEVICE_ERROR;
		ssize_t got = recv(fd, buffer + filled, KEYSD_LINE_MAX - filled, 0);
		if(got < 0 && errno == EINTR)
			continue;
		if(got <= 0)
			return CKR_DEVICE_ERROR;
		filled += (size_t)got;
	}
}

CK_RV keysd_call(const struct keysd_request *request, keysd_line line, void *context,
		struct keysd_result *result) {
	// One buffer for the request and then the answer.
	char *buffer = malloc(KEYSD_LINE_MAX);
	if(!buffer)
		return CKR_HOST_MEMORY;
	CK_RV rv = CKR_DEVICE_ERROR;
	size_t length = keysd_encode(request, buffer, KEYSD_LINE_MAX);
	int fd = length > 0 ? connected() : -1;
	if(fd >= 0) {
		if(send_all(fd, buffer, length))
			rv = read_answer(fd, buffer, line, context, result);
		close(fd);
	}
	explicit_bzero(buffer, KEYSD_LINE_MAX);
	free(buffer);
	return rv;
}
