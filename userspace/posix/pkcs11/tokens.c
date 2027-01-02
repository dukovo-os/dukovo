// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The cards as keysd tells of them (state.h): `list` says what each reader
// holds, `card-keys` what keys its card has. A reader keeps its place, and so
// its slot number, for as long as the module is initialized.

#include <stdlib.h>
#include <string.h>

#include "keysd.h"
#include "state.h"

// What `list` said of each reader, by place.
struct seen {
	enum card_state state[SLOTS_MAX];
};

// The keys that `card-keys` gave, to take the places of the old ones.
struct loading {
	struct key keys[SLOTS_MAX][KEYS_MAX];
	size_t count[SLOTS_MAX];
};

static struct token *token_named(const char *reader) {
	for(size_t i = 0; i < module.token_count; i++) {
		if(strcmp(module.tokens[i].reader, reader) == 0)
			return &module.tokens[i];
	}
	return NULL;
}

static enum card_state state_of(const char *word) {
	if(strcmp(word, "empty") == 0)
		return CARD_EMPTY;
	if(strcmp(word, "locked") == 0)
		return CARD_LOCKED;
	if(strcmp(word, "mine") == 0)
		return CARD_MINE;
	return CARD_UNKNOWN;
}

// `card NAME STATE`
static void take_reader(void *context, char **words, size_t count) {
	struct seen *seen = context;
	if(count != 3 || strcmp(words[0], "card") != 0)
		return;
	struct token *token = token_named(words[1]);
	if(!token) {
		if(module.token_count == SLOTS_MAX
				|| strlen(words[1]) >= sizeof(module.tokens[0].reader))
			return;
		token = &module.tokens[module.token_count++];
		memcpy(token->reader, words[1], strlen(words[1]) + 1);
	}
	seen->state[token - module.tokens] = state_of(words[2]);
}

static void forget_keys(struct token *token) {
	for(size_t i = 0; i < token->key_count; i++)
		free(token->keys[i].certificate);
	memset(token->keys, 0, sizeof(token->keys));
	token->key_count = 0;
	token->loaded = false;
}

// The card of `token` is gone, and with it everything that was of it.
static void card_gone(struct token *token) {
	size_t place = (size_t)(token - module.tokens);
	for(size_t i = 0; i < SESSIONS_MAX; i++) {
		if(module.sessions[i].handle != 0 && module.sessions[i].token == place)
			session_close(&module.sessions[i]);
	}
	forget_keys(token);
	token->unlocked_here = false;
	token->pin_flags = 0;
}

CK_RV tokens_refresh(void) {
	struct seen seen;
	for(size_t i = 0; i < SLOTS_MAX; i++)
		seen.state[i] = CARD_NO_READER;
	struct keysd_request request = {.name = "list"};
	CK_RV rv = keysd_call(&request, take_reader, &seen, NULL);
	for(size_t i = 0; i < module.token_count; i++) {
		struct token *token = &module.tokens[i];
		token->state = rv == CKR_OK ? seen.state[i] : CARD_NO_READER;
		if(token->state != CARD_MINE)
			token->unlocked_here = false;
		if(token->state != CARD_LOCKED && token->state != CARD_MINE)
			card_gone(token);
	}
	return rv;
}

// Points the key's views at its own bytes. False for a key that this module
// cannot use.
static bool key_read(struct key *key) {
	if(!der_public_key((struct bytes){key->spki, key->spki_length}, &key->public))
		return false;
	struct bytes certificate = {key->certificate, key->certificate_length};
	// A certificate that cannot be read is left out, and its key kept.
	if(key->certificate && !der_certificate(certificate, &key->fields)) {
		free(key->certificate);
		key->certificate = NULL;
		key->certificate_length = 0;
	}
	return true;
}

static bool slot_number(const char *word, uint8_t *slot) {
	char *end = NULL;
	unsigned long number = strtoul(word, &end, 16);
	if(strlen(word) != 2 || *end != '\0')
		return false;
	if(number != 0x9a && number != SIGNATURE_SLOT && number != 0x9d && number != 0x9e
			&& (number < 0x82 || number > 0x95))
		return false;
	*slot = (uint8_t)number;
	return true;
}

// Copies the certificate of a line, which is `-` for none.
static void take_certificate(struct key *key, const char *word) {
	uint8_t *certificate = malloc(CERTIFICATE_MAX);
	size_t length = 0;
	if(certificate && keysd_decode(word, certificate, CERTIFICATE_MAX, &length) && length > 0) {
		key->certificate = certificate;
		key->certificate_length = length;
	} else {
		free(certificate);
	}
}

// `key READER SLOT ALGORITHM SPKI CERT`. The kind is read from the public key
// itself.
static void take_key(void *context, char **words, size_t count) {
	struct loading *loading = context;
	if(count != 6 || strcmp(words[0], "key") != 0)
		return;
	struct token *token = token_named(words[1]);
	if(!token)
		return;
	size_t place = (size_t)(token - module.tokens);
	if(loading->count[place] == KEYS_MAX)
		return;
	struct key *key = &loading->keys[place][loading->count[place]];
	memset(key, 0, sizeof(*key));
	if(!slot_number(words[2], &key->slot)
			|| !keysd_decode(words[4], key->spki, sizeof(key->spki), &key->spki_length))
		return;
	take_certificate(key, words[5]);
	if(!key_read(key)) {
		free(key->certificate);
		return;
	}
	sha2_of(KEY_ID_SIZE, key->spki, key->spki_length, key->id);
	loading->count[place]++;
}

// Puts the new keys in `token`'s place. A key that was there keeps its number,
// so that the application's handles still name it.
static void keep_keys(struct token *token, struct key *keys, size_t count) {
	for(size_t i = 0; i < count; i++) {
		for(size_t old = 0; old < token->key_count; old++) {
			struct key *before = &token->keys[old];
			if(before->slot == keys[i].slot
					&& memcmp(before->id, keys[i].id, KEY_ID_SIZE) == 0)
				keys[i].serial = before->serial;
		}
		if(keys[i].serial == 0)
			keys[i].serial = ++module.serial;
	}
	forget_keys(token);
	memcpy(token->keys, keys, count * sizeof(*keys));
	token->key_count = count;
	// The views moved with the keys.
	for(size_t i = 0; i < count; i++)
		(void)key_read(&token->keys[i]);
	token->loaded = true;
}

CK_RV token_keys(struct token *token) {
	if(token->loaded)
		return CKR_OK;
	struct loading *loading = calloc(1, sizeof(*loading));
	if(!loading)
		return CKR_HOST_MEMORY;
	struct keysd_request request = {.name = "card-keys"};
	CK_RV rv = keysd_call(&request, take_key, loading, NULL);
	for(size_t place = 0; place < module.token_count; place++) {
		struct token *each = &module.tokens[place];
		if(rv == CKR_OK && (each->state == CARD_LOCKED || each->state == CARD_MINE)) {
			keep_keys(each, loading->keys[place], loading->count[place]);
		} else {
			for(size_t i = 0; i < loading->count[place]; i++)
				free(loading->keys[place][i].certificate);
		}
	}
	free(loading);
	return rv;
}

struct key *token_key(struct token *token, CK_ULONG serial) {
	for(size_t i = 0; i < token->key_count; i++) {
		if(token->keys[i].serial == serial)
			return &token->keys[i];
	}
	return NULL;
}

void tokens_clear(void) {
	for(size_t i = 0; i < module.token_count; i++)
		forget_keys(&module.tokens[i]);
	module.token_count = 0;
}

void token_lock(struct token *token) {
	if(!token->unlocked_here)
		return;
	struct keysd_request request = {.name = "lock"};
	// A card that cannot be locked is one that keysd or the card let go of.
	(void)keysd_call(&request, NULL, NULL, NULL);
	token->unlocked_here = false;
	token->state = CARD_LOCKED;
}
