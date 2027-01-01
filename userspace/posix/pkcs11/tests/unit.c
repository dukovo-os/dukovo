// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// Host tests of dukovo-cards.so, which `ob`'s own tests build with
// AddressSanitizer and UndefinedBehaviorSanitizer and run: the hashes, what
// is read of a card's bytes, the paddings, and the module against a keysd
// that answers from a script, hostile answers included. The program is run
// in a folder of its own, where the socket is made (KEYSD_SOCKET).

#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <sys/wait.h>
#include <unistd.h>

#include "../der.h"
#include "../keysd.h"
#include "../pad.h"
#include "../pkcs11.h"
#include "../sha2.h"

#define CHECK(condition) \
	do { \
		if(!(condition)) { \
			printf("FAILED: %s:%d: %s\n", __FILE__, __LINE__, #condition); \
			failures++; \
		} \
	} while(0)

static int failures;

// A P-256 key and its self-signed certificate, as keysd sends them.
#define SPKI "MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAE2hCuSM8Xxlc2iSOxJ1UnIMY9R9-U1WElR-BUMxn5TAPVBiDT8zrNzno2elQUirhrdtpGNuBqnEWaXVCuKZ72Pw"
#define CERT "MIIBbTCCAROgAwIBAgIUG6XaQ_IUfW7l37FkQBNJaiXSqaAwCgYIKoZIzj0EAwIwDDEKMAgGA1UEAwwBdTAeFw0yNzAxMDExNTQwMTBaFw0zNjEyMjkxNTQwMTBaMAwxCjAIBgNVBAMMAXUwWTATBgcqhkjOPQIBBggqhkjOPQMBBwNCAATaEK5IzxfGVzaJI7EnVScgxj1H35TVYSVH4FQzGflMA9UGINPzOs3OejZ6VBSKuGt22kY24GqcRZpdUK4pnvY_o1MwUTAdBgNVHQ4EFgQU5dlxutmqVgZwcC_ue5eXsfeiD0YwHwYDVR0jBBgwFoAU5dlxutmqVgZwcC_ue5eXsfeiD0YwDwYDVR0TAQH_BAUwAwEB_zAKBggqhkjOPQQDAgNIADBFAiAWzGSHSIuGOi_V0IJjM26oQmmpFn6O-kEKCC0XIEV1vgIhALsm2iB3Z2_iAHiXUFkymDESxLij9CY1v_-9OIRVchpT"

// What the keysd of the script answers.
static const char *card = "locked";
static const char *keys = "key card0 9a p256 " SPKI " " CERT "\nok\n";
static const char *signs = "no pin-needed Unlock the card first.\n";
static const char *unlocks = "ok\n";
static char requests[4096];
static pthread_mutex_t script = PTHREAD_MUTEX_INITIALIZER;

static void answer(int fd) {
	static char line[KEYSD_LINE_MAX];
	size_t filled = 0;
	while(filled < sizeof(line) - 1 && !memchr(line, '\n', filled)) {
		ssize_t got = read(fd, line + filled, sizeof(line) - 1 - filled);
		if(got <= 0)
			return;
		filled += (size_t)got;
	}
	line[filled] = '\0';
	line[strcspn(line, " \n")] = '\0';
	pthread_mutex_lock(&script);
	if(strlen(requests) + strlen(line) + 2 < sizeof(requests)) {
		strcat(requests, line);
		strcat(requests, " ");
	}
	char list[128];
	snprintf(list, sizeof(list), "card card0 %s\nok\n", card);
	const char *reply = "ok\n";
	if(strcmp(line, "list") == 0)
		reply = list;
	else if(strcmp(line, "card-keys") == 0)
		reply = keys;
	else if(strcmp(line, "sign") == 0)
		reply = signs;
	else if(strcmp(line, "unlock") == 0) {
		reply = unlocks;
		if(strcmp(unlocks, "ok\n") == 0)
			card = "mine";
	} else if(strcmp(line, "lock") == 0) {
		card = "locked";
	}
	// The module may hang up on an answer it has had enough of.
	(void)send(fd, reply, strlen(reply), MSG_NOSIGNAL);
	pthread_mutex_unlock(&script);
}

static void *serve(void *argument) {
	int listener = *(int *)argument;
	for(;;) {
		int fd = accept(listener, NULL, NULL);
		if(fd < 0)
			return NULL;
		answer(fd);
		close(fd);
	}
}

static void tell(const char **what, const char *answers) {
	pthread_mutex_lock(&script);
	*what = answers;
	requests[0] = '\0';
	pthread_mutex_unlock(&script);
}

static bool asked(const char *name) {
	pthread_mutex_lock(&script);
	bool found = strstr(requests, name) != NULL;
	pthread_mutex_unlock(&script);
	return found;
}

static void hex(const uint8_t *bytes, size_t length, char *out) {
	for(size_t i = 0; i < length; i++)
		snprintf(out + 2 * i, 3, "%02x", bytes[i]);
}

// The examples of FIPS 180-4, and a message whose length takes another block.
static void hashes(void) {
	static const char two[] = "abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq";
	static const struct {
		size_t size;
		const char *message, *digest;
	} examples[] = {
		{32, "", "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"},
		{32, "abc", "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"},
		{32, two, "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"},
		{48, "abc",
				"cb00753f45a35e8bb5a03d699ac65007272c32ab0eded1631a8b605a43ff5bed"
				"8086072ba1e7cc2358baeca134c825a7"},
		{64, "abc",
				"ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a"
				"2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f"},
	};
	for(size_t i = 0; i < sizeof(examples) / sizeof(examples[0]); i++) {
		uint8_t digest[SHA2_MAX];
		char text[2 * SHA2_MAX + 1];
		sha2_of(examples[i].size, examples[i].message, strlen(examples[i].message), digest);
		hex(digest, examples[i].size, text);
		CHECK(strcmp(text, examples[i].digest) == 0);
	}
	// A million letters a, in pieces that do not fit the block.
	struct sha2 sha;
	uint8_t digest[SHA2_MAX];
	char text[2 * SHA2_MAX + 1], letters[997];
	memset(letters, 'a', sizeof(letters));
	sha2_init(&sha, 32);
	for(size_t left = 1000000; left > 0;) {
		size_t take = left < sizeof(letters) ? left : sizeof(letters);
		sha2_update(&sha, letters, take);
		left -= take;
	}
	sha2_final(&sha, digest);
	hex(digest, 32, text);
	CHECK(strcmp(text, "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0") == 0);
}

// Every shortened and every damaged form of a key and a certificate is read
// without a byte past its end, which the sanitizer watches.
static void card_bytes(void) {
	uint8_t spki[200], certificate[600];
	size_t spki_length = 0, length = 0;
	CHECK(keysd_decode(SPKI, spki, sizeof(spki), &spki_length));
	CHECK(keysd_decode(CERT, certificate, sizeof(certificate), &length));
	struct public_key key;
	struct certificate fields;
	CHECK(der_public_key((struct bytes){spki, spki_length}, &key));
	CHECK(key.kind == KEY_P256 && key.point.length == 65);
	CHECK(der_certificate((struct bytes){certificate, length}, &fields));
	CHECK(fields.subject.length == 14 && fields.issuer.length == 14);
	for(size_t short_of = 0; short_of < spki_length; short_of++) {
		uint8_t *copy = malloc(short_of + 1);
		memcpy(copy, spki, short_of);
		CHECK(!der_public_key((struct bytes){copy, short_of}, &key));
		free(copy);
	}
	for(size_t at = 0; at < length; at++) {
		uint8_t *copy = malloc(length);
		memcpy(copy, certificate, length);
		copy[at] ^= 0x85;
		(void)der_certificate((struct bytes){copy, length}, &fields);
		(void)der_certificate((struct bytes){copy, at}, &fields);
		free(copy);
	}
	// A length that runs past everything.
	static const uint8_t huge[] = {0x30, 0x84, 0xff, 0xff, 0xff, 0xff, 0x00};
	CHECK(!der_public_key((struct bytes){huge, sizeof(huge)}, &key));
}

static void signatures(void) {
	// r has a zero before it, s is short.
	static const uint8_t der[] = {0x30, 0x08, 0x02, 0x03, 0x00, 0x90, 0x01, 0x02, 0x01, 0x05};
	static const uint8_t raw[] = {0, 0, 0x90, 0x01, 0, 0, 0, 0x05};
	uint8_t out[8];
	CHECK(der_ecdsa_raw((struct bytes){der, sizeof(der)}, out, 4));
	CHECK(memcmp(out, raw, sizeof(raw)) == 0);
	// Wider than the curve, and with something after it.
	CHECK(!der_ecdsa_raw((struct bytes){der, sizeof(der)}, out, 1));
	CHECK(!der_ecdsa_raw((struct bytes){der, sizeof(der) - 1}, out, 4));
}

static void paddings(void) {
	uint8_t block[256], data[245] = {0};
	struct bytes none = {NULL, 0};
	CHECK(pad_signature(block, sizeof(block), none, (struct bytes){data, sizeof(data)}));
	CHECK(block[0] == 0 && block[1] == 1 && block[9] == 0xff && block[10] == 0);
	CHECK(!pad_signature(block, sizeof(block), none, (struct bytes){data, 246}));
	CHECK(!pad_signature(block, sizeof(block), (struct bytes){data, 19},
			(struct bytes){data, 240}));
	uint8_t digest[32] = {1}, salt[222] = {2};
	CHECK(pad_pss(block, sizeof(block), 0x80, (struct bytes){digest, 32}, 32, 32,
			(struct bytes){salt, 222}));
	CHECK(block[255] == 0xbc && !(block[0] & 0x80));
	CHECK(!pad_pss(block, sizeof(block), 0x80, (struct bytes){digest, 32}, 32, 32,
			(struct bytes){salt, 223}));
	size_t start = 0, length = 0;
	memset(block, 0x11, sizeof(block));
	block[0] = 0;
	block[1] = 2;
	block[10] = 0;
	CHECK(unpad_decrypted(block, sizeof(block), &start, &length));
	CHECK(start == 11 && length == 245);
	// Fewer than eight bytes of padding, no end of it, the wrong type.
	block[9] = 0;
	CHECK(!unpad_decrypted(block, sizeof(block), &start, &length));
	memset(block + 2, 0x11, sizeof(block) - 2);
	CHECK(!unpad_decrypted(block, sizeof(block), &start, &length));
	block[100] = 0;
	block[1] = 1;
	CHECK(!unpad_decrypted(block, sizeof(block), &start, &length));
}

static void wire(void) {
	uint8_t bytes[4] = {0xfb, 0xff, 0x00, 0x7f}, back[4];
	struct bytes fields[] = {{bytes, sizeof(bytes)}, {NULL, 0}};
	struct keysd_request request = {.name = "sign", .fields = fields, .field_count = 2};
	char line[64] = {0};
	size_t length = keysd_encode(&request, line, sizeof(line));
	CHECK(length == 14 && memcmp(line, "sign -_8Afw -\n", length) == 0);
	CHECK(keysd_encode(&request, line, 13) == 0);
	CHECK(keysd_decode("-_8Afw", back, sizeof(back), &length) && length == 4);
	CHECK(memcmp(bytes, back, 4) == 0);
	CHECK(!keysd_decode("-_8Afw", back, 3, &length));
	CHECK(!keysd_decode("AA=A", back, sizeof(back), &length));
	CHECK(!keysd_decode("A", back, sizeof(back), &length));
}

static CK_OBJECT_HANDLE object(CK_FUNCTION_LIST *p11, CK_SESSION_HANDLE session,
		CK_OBJECT_CLASS class) {
	CK_ATTRIBUTE wanted = {CKA_CLASS, &class, sizeof(class)};
	CK_OBJECT_HANDLE found = 0;
	CK_ULONG count = 0;
	CHECK(p11->C_FindObjectsInit(session, &wanted, 1) == CKR_OK);
	CHECK(p11->C_FindObjects(session, &found, 1, &count) == CKR_OK);
	CHECK(p11->C_FindObjectsFinal(session) == CKR_OK);
	return count == 1 ? found : 0;
}

static CK_SESSION_HANDLE open_session(CK_FUNCTION_LIST *p11) {
	CK_SESSION_HANDLE session = 0;
	CK_SLOT_ID slot = 9;
	CK_ULONG count = 1;
	CHECK(p11->C_GetSlotList(CK_TRUE, &slot, &count) == CKR_OK && count == 1);
	CHECK(p11->C_OpenSession(slot, CKF_SERIAL_SESSION, NULL, NULL, &session) == CKR_OK);
	return session;
}

static void login(CK_FUNCTION_LIST *p11) {
	CK_SESSION_HANDLE session = open_session(p11);
	CK_UTF8CHAR pin[] = "123456";
	CHECK(object(p11, session, CKO_PRIVATE_KEY) == 0);
	// A PIN no card could have costs none of its tries.
	tell(&unlocks, "no pin-wrong Wrong PIN.\n");
	CHECK(p11->C_Login(session, CKU_USER, pin, 9) == CKR_PIN_LEN_RANGE);
	CHECK(!asked("unlock"));
	CHECK(p11->C_Login(session, CKU_USER, pin, 6) == CKR_PIN_INCORRECT);
	CK_TOKEN_INFO info;
	CHECK(p11->C_GetTokenInfo(0, &info) == CKR_OK);
	CHECK(info.flags & CKF_USER_PIN_COUNT_LOW);
	tell(&unlocks, "ok\n");
	CHECK(p11->C_Login(session, CKU_USER, pin, 6) == CKR_OK);
	CHECK(object(p11, session, CKO_PRIVATE_KEY) != 0);
	tell(&unlocks, "ok\n");
	CHECK(p11->C_Logout(session) == CKR_OK && asked("lock"));
	// Unlocked elsewhere: logged in already, and not this process's to lock.
	tell(&card, "mine");
	CHECK(p11->C_Login(session, CKU_USER, pin, 6) == CKR_USER_ALREADY_LOGGED_IN);
	CHECK(p11->C_Logout(session) == CKR_OK);
	CHECK(p11->C_CloseSession(session) == CKR_OK);
	CHECK(!asked("lock") && !asked("unlock"));
	tell(&card, "locked");
}

// What a keysd or a card that cannot be trusted may say.
static void hostile(CK_FUNCTION_LIST *p11) {
	static char endless[KEYSD_LINE_MAX + 2];
	memset(endless, 'A', sizeof(endless) - 1);
	static const char *const answers[] = {
		"key card0 9a p256 AAAA " CERT "\nok\n",
		"key card0 9a\nkey card9 9a p256 " SPKI " -\nkey card0 ff p256 " SPKI " -\nok\n",
		"nonsense\n\n   \nok\n",
		endless,
		"ok",
		"no\n",
	};
	for(size_t i = 0; i < sizeof(answers) / sizeof(answers[0]); i++) {
		CK_SESSION_HANDLE session = open_session(p11);
		tell(&keys, answers[i]);
		CK_RV rv = p11->C_FindObjectsInit(session, NULL, 0);
		CK_OBJECT_HANDLE found;
		CK_ULONG count = 0;
		if(rv == CKR_OK) {
			CHECK(p11->C_FindObjects(session, &found, 1, &count) == CKR_OK);
			CHECK(count == 0);
		} else {
			CHECK(rv == CKR_DEVICE_ERROR);
		}
		CHECK(p11->C_CloseSession(session) == CKR_OK);
	}
	tell(&keys, "no refused You are not at the screen.\n");
	CK_SESSION_HANDLE session = open_session(p11);
	CHECK(p11->C_FindObjectsInit(session, NULL, 0) == CKR_FUNCTION_REJECTED);
	CHECK(p11->C_CloseSession(session) == CKR_OK);
	tell(&keys, "key card0 9a p256 " SPKI " -\nok\n");
}

static void signing(CK_FUNCTION_LIST *p11) {
	CK_SESSION_HANDLE session = open_session(p11);
	tell(&card, "mine");
	CK_OBJECT_HANDLE key = object(p11, session, CKO_PRIVATE_KEY);
	CK_MECHANISM mechanism = {CKM_ECDSA, NULL, 0}, rsa = {CKM_RSA_PKCS, NULL, 0};
	CK_BYTE digest[32] = {1}, signature[64];
	CK_ULONG length = 0;
	CHECK(p11->C_SignInit(session, &rsa, key) == CKR_KEY_TYPE_INCONSISTENT);
	CHECK(p11->C_SignInit(session, &mechanism, key + 100) == CKR_KEY_HANDLE_INVALID);
	CHECK(p11->C_SignInit(session, &mechanism, key) == CKR_OK);
	// Asking for the length, and too little room, end nothing.
	CHECK(p11->C_Sign(session, digest, 32, NULL, &length) == CKR_OK && length == 64);
	length = 63;
	CHECK(p11->C_Sign(session, digest, 32, signature, &length) == CKR_BUFFER_TOO_SMALL);
	// A signature that is no DER is the device's failure, not the caller's.
	tell(&signs, "ok AAAA\n");
	CHECK(p11->C_Sign(session, digest, 32, signature, &length) == CKR_DEVICE_ERROR);
	CHECK(p11->C_Sign(session, digest, 32, signature, &length)
			== CKR_OPERATION_NOT_INITIALIZED);
	tell(&signs, "touch\nok MAYCAQECAQI\n");
	CHECK(p11->C_SignInit(session, &mechanism, key) == CKR_OK);
	CHECK(p11->C_Sign(session, digest, 32, signature, &length) == CKR_OK);
	CHECK(length == 64 && signature[31] == 1 && signature[63] == 2);
	// The card leaves: its sessions and handles end with it.
	tell(&card, "empty");
	CHECK(p11->C_SignInit(session, &mechanism, key) == CKR_DEVICE_REMOVED);
	CHECK(p11->C_SignInit(session, &mechanism, key) == CKR_SESSION_HANDLE_INVALID);
	tell(&card, "locked");
}

static void forked(CK_FUNCTION_LIST *p11) {
	pid_t child = fork();
	if(child == 0) {
		failures = 0;
		CK_INFO info;
		CHECK(p11->C_GetInfo(&info) == CKR_CRYPTOKI_NOT_INITIALIZED);
		CHECK(p11->C_Initialize(NULL) == CKR_OK);
		CHECK(p11->C_Finalize(NULL) == CKR_OK);
		fflush(stdout);
		_exit(failures ? 1 : 0);
	}
	int status = 0;
	CHECK(waitpid(child, &status, 0) == child);
	CHECK(WIFEXITED(status) && WEXITSTATUS(status) == 0);
}

static void module_against_keysd(void) {
	struct sockaddr_un address = {.sun_family = AF_UNIX};
	snprintf(address.sun_path, sizeof(address.sun_path), "%s", KEYSD_SOCKET);
	int listener = socket(AF_UNIX, SOCK_STREAM, 0);
	pthread_t server;
	unlink(KEYSD_SOCKET);
	CHECK(listener >= 0
			&& bind(listener, (struct sockaddr *)&address, sizeof(address)) == 0
			&& listen(listener, 4) == 0
			&& pthread_create(&server, NULL, serve, &listener) == 0);
	CK_FUNCTION_LIST *p11 = NULL;
	CHECK(C_GetFunctionList(&p11) == CKR_OK);
	CHECK(p11->C_Initialize(NULL) == CKR_OK);
	CHECK(p11->C_Initialize(NULL) == CKR_CRYPTOKI_ALREADY_INITIALIZED);
	login(p11);
	hostile(p11);
	signing(p11);
	forked(p11);
	CHECK(p11->C_Finalize(NULL) == CKR_OK);
	CHECK(p11->C_Finalize(NULL) == CKR_CRYPTOKI_NOT_INITIALIZED);
}

int main(void) {
	hashes();
	card_bytes();
	signatures();
	paddings();
	wire();
	module_against_keysd();
	if(failures == 0)
		printf("dukovo-cards: every check passed\n");
	return failures ? 1 : 0;
}
