// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The PKCS #11 module (dukovo-pkcs11(7)) as a program uses it: loaded with
// dlopen, a card's objects listed, logged in with the PIN of the first
// argument, a signature by each private key but the key management key, an
// agreement by that one, and a fork. The second argument is the module's path, if it is
// not the system's. keysd must be running with a PIV card in a reader, and
// the caller must be at the screen or be root. Run by the `security-keys`
// boot test; it says a line beginning "pkcs11test: OK" for each thing done.

#include <dlfcn.h>

#include "check.h"
#include "pkcs11/pkcs11.h"

#define MODULE "/system/libraries/pkcs11/dukovo-cards.so"
#define OBJECTS_MAX 32

static CK_FUNCTION_LIST *p11;

static void ok(const char *what, const char *detail) {
	printf("pkcs11test: OK %s%s%s\n", what, detail ? " " : "", detail ? detail : "");
	fflush(stdout);
}

static CK_ULONG find(CK_SESSION_HANDLE session, CK_OBJECT_CLASS class, const CK_BYTE *id,
		CK_OBJECT_HANDLE *objects) {
	CK_ATTRIBUTE wanted[] = {
		{CKA_CLASS, &class, sizeof(class)},
		{CKA_ID, (void *)id, 1},
	};
	CK_ULONG count = 0;
	CHECK(p11->C_FindObjectsInit(session, wanted, id ? 2 : 1) == CKR_OK);
	CHECK(p11->C_FindObjects(session, objects, OBJECTS_MAX, &count) == CKR_OK);
	CHECK(p11->C_FindObjectsFinal(session) == CKR_OK);
	return count;
}

static CK_ULONG attribute(CK_SESSION_HANDLE session, CK_OBJECT_HANDLE object,
		CK_ATTRIBUTE_TYPE type, void *value, CK_ULONG size) {
	CK_ATTRIBUTE wanted = {type, value, size};
	CK_RV rv = p11->C_GetAttributeValue(session, object, &wanted, 1);
	CHECK(rv == CKR_OK);
	return rv == CKR_OK ? wanted.ulValueLen : 0;
}

// Signs 32 bytes with the mechanism that the key's kind takes, giving the PIN
// again to a key that asks for it before each signature.
static void sign(CK_SESSION_HANDLE session, CK_OBJECT_HANDLE key, const char *label,
		const char *pin) {
	CK_KEY_TYPE type = 0;
	CK_BBOOL again = CK_FALSE;
	attribute(session, key, CKA_KEY_TYPE, &type, sizeof(type));
	attribute(session, key, CKA_ALWAYS_AUTHENTICATE, &again, sizeof(again));
	CK_MECHANISM mechanism = {CKM_ECDSA_SHA256, NULL, 0};
	if(type == CKK_RSA)
		mechanism.mechanism = CKM_SHA256_RSA_PKCS;
	else if(type == CKK_EC_EDWARDS)
		mechanism.mechanism = CKM_EDDSA;
	CK_BYTE data[32] = "signed by dukovo-cards.so";
	CK_BYTE signature[512];
	CK_ULONG length = sizeof(signature);
	CHECK(p11->C_SignInit(session, &mechanism, key) == CKR_OK);
	if(again)
		CHECK(p11->C_Login(session, CKU_CONTEXT_SPECIFIC, (CK_UTF8CHAR *)pin, strlen(pin))
				== CKR_OK);
	CK_RV rv = p11->C_Sign(session, data, sizeof(data), signature, &length);
	CHECK(rv == CKR_OK);
	if(rv == CKR_OK) {
		CHECK(length >= 64);
		ok("signed with", label);
	}
}

// An agreement of the key with its own public point, which any holder of the
// public key could offer: enough to see that the card answers.
static void derive(CK_SESSION_HANDLE session, CK_OBJECT_HANDLE key, const CK_BYTE *id,
		const char *label) {
	CK_OBJECT_HANDLE publics[OBJECTS_MAX];
	CK_BYTE point[128];
	if(find(session, CKO_PUBLIC_KEY, id, publics) != 1)
		return;
	CK_ULONG length = attribute(session, publics[0], CKA_EC_POINT, point, sizeof(point));
	CK_ECDH1_DERIVE_PARAMS parameters = {CKD_NULL, 0, NULL, length, point};
	CK_MECHANISM mechanism = {CKM_ECDH1_DERIVE, &parameters, sizeof(parameters)};
	CK_OBJECT_HANDLE secret = 0;
	CK_BYTE value[48];
	CHECK(p11->C_DeriveKey(session, &mechanism, key, NULL, 0, &secret) == CKR_OK);
	if(secret != 0) {
		CK_ULONG size = attribute(session, secret, CKA_VALUE, value, sizeof(value));
		CHECK(size == 32 || size == 48);
		CHECK(p11->C_DestroyObject(session, secret) == CKR_OK);
		ok("agreed with", label);
	}
}

static void use_keys(CK_SESSION_HANDLE session, const char *pin) {
	CK_OBJECT_HANDLE keys[OBJECTS_MAX];
	CK_ULONG count = find(session, CKO_PRIVATE_KEY, NULL, keys);
	CHECK(count > 0);
	for(CK_ULONG i = 0; i < count; i++) {
		CK_BYTE id = 0, secret[16];
		char label[32] = {0};
		CK_BBOOL derives = CK_FALSE;
		attribute(session, keys[i], CKA_ID, &id, 1);
		attribute(session, keys[i], CKA_LABEL, label, sizeof(label) - 1);
		attribute(session, keys[i], CKA_DERIVE, &derives, sizeof(derives));
		CK_ATTRIBUTE value = {CKA_VALUE, secret, sizeof(secret)};
		CHECK(p11->C_GetAttributeValue(session, keys[i], &value, 1)
				== CKR_ATTRIBUTE_SENSITIVE);
		// By PIV (SP 800-73-4) the key management key, 9d, agrees and the
		// others sign.
		if(id != 0x9d)
			sign(session, keys[i], label, pin);
		else if(derives)
			derive(session, keys[i], &id, label);
	}
}

// A child must initialize the module again, and may.
static void forked(void) {
	pid_t child = fork();
	CHECK(child >= 0);
	if(child == 0) {
		CK_ULONG count = 0;
		check_failures = 0;
		CHECK(p11->C_GetSlotList(CK_TRUE, NULL, &count) == CKR_CRYPTOKI_NOT_INITIALIZED);
		CHECK(p11->C_Initialize(NULL) == CKR_OK);
		CHECK(p11->C_GetSlotList(CK_TRUE, NULL, &count) == CKR_OK);
		CHECK(count > 0);
		CHECK(p11->C_Finalize(NULL) == CKR_OK);
		_exit(check_failures ? 1 : 0);
	}
	int status = 0;
	CHECK(waitpid(child, &status, 0) == child);
	CHECK(WIFEXITED(status) && WEXITSTATUS(status) == 0);
	ok("fork", NULL);
}

static void card(CK_SLOT_ID slot, const char *pin) {
	CK_SESSION_HANDLE session = 0;
	CK_OBJECT_HANDLE objects[OBJECTS_MAX];
	CK_BYTE random[32];
	CHECK(p11->C_OpenSession(slot, CKF_SERIAL_SESSION, NULL, NULL, &session) == CKR_OK);
	CHECK(find(session, CKO_PUBLIC_KEY, NULL, objects) > 0);
	ok("listed", NULL);
	CK_RV rv = p11->C_Login(session, CKU_USER, (CK_UTF8CHAR *)pin, strlen(pin));
	CHECK(rv == CKR_OK || rv == CKR_USER_ALREADY_LOGGED_IN);
	ok("logged in", NULL);
	use_keys(session, pin);
	forked();
	CHECK(p11->C_GenerateRandom(session, random, sizeof(random)) == CKR_OK);
	ok("random", NULL);
	CHECK(p11->C_Logout(session) == CKR_OK);
	CHECK(p11->C_CloseSession(session) == CKR_OK);
	ok("logged out", NULL);
}

int main(int argc, char **argv) {
	check_name = "pkcs11test";
	if(argc < 2) {
		fprintf(stderr, "usage: pkcs11test PIN [MODULE]\n");
		return 2;
	}
	void *module = dlopen(argc > 2 ? argv[2] : MODULE, RTLD_NOW | RTLD_LOCAL);
	if(!module) {
		printf("pkcs11test: FAILED: %s\n", dlerror());
		return 1;
	}
	CK_RV (*list)(CK_FUNCTION_LIST **) = NULL;
	*(void **)&list = dlsym(module, "C_GetFunctionList");
	CHECK(list != NULL);
	if(!list || list(&p11) != CKR_OK || p11->C_Initialize(NULL) != CKR_OK) {
		printf("pkcs11test: FAILED: the module does not start\n");
		return 1;
	}
	ok("loaded", NULL);
	CK_SLOT_ID slots[8];
	CK_ULONG count = 8;
	CHECK(p11->C_GetSlotList(CK_TRUE, slots, &count) == CKR_OK);
	CHECK(count > 0);
	if(check_failures == 0 && count > 0)
		card(slots[0], argv[1]);
	CHECK(p11->C_Finalize(NULL) == CKR_OK);
	CHECK(dlclose(module) == 0);
	if(check_failures == 0)
		printf("pkcs11test: every check passed\n");
	return check_failures;
}
