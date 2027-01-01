// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What the module holds between two calls: a PKCS #11 slot for each card
// reader, the public halves of its card's keys, the application's sessions
// and the secrets derived in them. One mutex guards all of it (module.c).

#ifndef DUKOVO_STATE_H
#define DUKOVO_STATE_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#include "der.h"
#include "pkcs11.h"
#include "sha2.h"

#define SLOTS_MAX 8
// The key slots of PIV: 9a, 9c, 9d, 9e and 82 to 95.
#define KEYS_MAX 24
#define SESSIONS_MAX 64
#define SECRETS_MAX 16
// A certificate, a public and a private key for each key, and the secrets.
#define FOUND_MAX (KEYS_MAX * 3 + SECRETS_MAX)
// PIV's certificate objects are under 3 KiB and YubiKey's at most 3052
// bytes.
#define CERTIFICATE_MAX (16 * 1024)
// An RSA 4096 key's SubjectPublicKeyInfo is 550 bytes.
#define SPKI_MAX 600
#define KEY_ID_SIZE 32
// A PIV PIN (SP 800-73-4, 2.4.3) is at most 8 bytes.
#define PIN_MAX 8
#define PIN_MIN 6
// A shared secret of P-384.
#define SECRET_MAX 48

// The slot whose key a PIV card takes the PIN for before every signature.
#define SIGNATURE_SLOT 0x9c

// The handle of a card's object is its key's number and which of the three it
// is; a derived secret's has this bit.
#define SECRET_HANDLE 0x40000000UL

enum card_state {
	CARD_NO_READER,
	CARD_EMPTY,
	CARD_UNKNOWN,
	// A PIV card that wants its PIN.
	CARD_LOCKED,
	// A PIV card that takes this person's requests.
	CARD_MINE,
};

struct key {
	// Never given twice, so that an old handle names nothing.
	CK_ULONG serial;
	uint8_t slot;
	// The SHA-256 of the public half, which is how keysd knows the key.
	uint8_t id[KEY_ID_SIZE];
	uint8_t spki[SPKI_MAX];
	size_t spki_length;
	uint8_t *certificate;
	size_t certificate_length;
	// Views of `spki` and `certificate`.
	struct public_key public;
	struct certificate fields;
};

struct token {
	// keysd's name of the reader.
	char reader[32];
	enum card_state state;
	// Whether `keys` are those of the card that is in.
	bool loaded;
	// Whether this process gave the card its PIN, and so locks it again.
	bool unlocked_here;
	// CKF_USER_PIN_COUNT_LOW and CKF_USER_PIN_LOCKED, from keysd's answers.
	CK_FLAGS pin_flags;
	struct key keys[KEYS_MAX];
	size_t key_count;
};

// A signature or a decryption that was started.
struct operation {
	bool active;
	// C_SignUpdate was called, so C_Sign may not end it.
	bool updated;
	CK_MECHANISM_TYPE mechanism;
	CK_ULONG key;
	struct sha2 sha;
	// RSA PSS: the sizes of the digest, the mask's digest and the salt.
	size_t pss_hash, pss_mgf, pss_salt;
	// The PIN of a CKU_CONTEXT_SPECIFIC login, for this operation alone.
	uint8_t pin[PIN_MAX];
	size_t pin_length;
};

struct session {
	// 0 for a free place.
	CK_SESSION_HANDLE handle;
	size_t token;
	bool rw;
	struct operation sign, decrypt;
	bool finding;
	CK_OBJECT_HANDLE found[FOUND_MAX];
	size_t found_count, found_next;
};

// A secret that C_DeriveKey made, which ends with its session.
struct secret {
	// 0 for a free place.
	CK_ULONG serial;
	CK_SESSION_HANDLE session;
	CK_KEY_TYPE type;
	uint8_t value[SECRET_MAX];
	size_t length;
};

struct module {
	struct token tokens[SLOTS_MAX];
	size_t token_count;
	struct session sessions[SESSIONS_MAX];
	struct secret secrets[SECRETS_MAX];
	// The last number given to a session, a key or a secret.
	CK_ULONG serial;
};

extern struct module module;

// Takes the mutex, if C_Initialize was called in this process.
CK_RV module_enter(void);
// Lets it go and returns `rv`.
CK_RV module_leave(CK_RV rv);
// Takes the mutex and finds the session; on CKR_OK the caller leaves.
CK_RV session_enter(CK_SESSION_HANDLE handle, struct session **session);

// Asks keysd what each reader holds, and forgets what was of a card that is
// gone, its sessions included.
CK_RV tokens_refresh(void);
// Reads the keys of the cards, unless `token`'s are at hand.
CK_RV token_keys(struct token *token);
// The key of `token` that `serial` names, or NULL.
struct key *token_key(struct token *token, CK_ULONG serial);
// Drops every key and certificate.
void tokens_clear(void);
// Locks the card again if this process unlocked it.
void token_lock(struct token *token);
// Ends a session: its operations' PINs and its secrets are wiped.
void session_close(struct session *session);
void operation_end(struct operation *operation);

// Writes `text` into a field of `size` bytes, filled up with spaces.
void pad_text(void *field, size_t size, const char *text);

#endif
