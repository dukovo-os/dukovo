// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What a card does with its private keys, through keysd's `sign` and
// `decrypt`: signatures, RSA decryption and ECDH. The module makes the block
// the card computes on (the digest, the padding) and reads what comes back.

#include <errno.h>
#include <string.h>
#include <sys/random.h>

#include "keysd.h"
#include "objects.h"
#include "pad.h"

// The block of an RSA 4096 key, which no signature or result here is longer
// than.
#define BLOCK_MAX 512

static bool hashes(CK_MECHANISM_TYPE mechanism) {
	return mechanism == CKM_SHA256_RSA_PKCS || mechanism == CKM_ECDSA_SHA256;
}

static bool signs(CK_MECHANISM_TYPE mechanism, enum key_kind kind) {
	switch(mechanism) {
	case CKM_RSA_PKCS:
	case CKM_SHA256_RSA_PKCS:
	case CKM_RSA_PKCS_PSS:
		return kind == KEY_RSA;
	case CKM_ECDSA:
	case CKM_ECDSA_SHA256:
		return kind == KEY_P256 || kind == KEY_P384;
	default:
		return kind == KEY_ED25519;
	}
}

static size_t hash_size(CK_MECHANISM_TYPE hash) {
	if(hash == CKM_SHA256)
		return 32;
	if(hash == CKM_SHA384)
		return 48;
	return hash == CKM_SHA512 ? 64 : 0;
}

static size_t mgf_size(CK_ULONG mgf) {
	if(mgf == CKG_MGF1_SHA256)
		return 32;
	if(mgf == CKG_MGF1_SHA384)
		return 48;
	return mgf == CKG_MGF1_SHA512 ? 64 : 0;
}

// Takes the parameters of `mechanism`, which only PSS has.
static CK_RV parameters(struct operation *operation, const CK_MECHANISM *mechanism,
		const struct public_key *key) {
	if(mechanism->mechanism != CKM_RSA_PKCS_PSS)
		return mechanism->ulParameterLen == 0 ? CKR_OK : CKR_MECHANISM_PARAM_INVALID;
	const CK_RSA_PKCS_PSS_PARAMS *pss = mechanism->pParameter;
	if(!pss || mechanism->ulParameterLen != sizeof(*pss))
		return CKR_MECHANISM_PARAM_INVALID;
	operation->pss_hash = hash_size(pss->hashAlg);
	operation->pss_mgf = mgf_size(pss->mgf);
	// A key of 2048 bits or more leaves room for any digest and a salt.
	if(operation->pss_hash == 0 || operation->pss_mgf == 0
			|| pss->sLen > key_bytes(key) - operation->pss_hash - 2)
		return CKR_MECHANISM_PARAM_INVALID;
	operation->pss_salt = pss->sLen;
	return CKR_OK;
}

static CK_RV check_mechanism(CK_MECHANISM_TYPE type, bool decrypt, enum key_kind kind) {
	if(decrypt) {
		if(type != CKM_RSA_PKCS)
			return CKR_MECHANISM_INVALID;
		return kind == KEY_RSA ? CKR_OK : CKR_KEY_TYPE_INCONSISTENT;
	}
	if(type != CKM_RSA_PKCS && type != CKM_SHA256_RSA_PKCS && type != CKM_RSA_PKCS_PSS
			&& type != CKM_ECDSA && type != CKM_ECDSA_SHA256 && type != CKM_EDDSA)
		return CKR_MECHANISM_INVALID;
	return signs(type, kind) ? CKR_OK : CKR_KEY_TYPE_INCONSISTENT;
}

// The private key `handle` of the session's card, as of now.
static CK_RV private_key(struct session *session, CK_OBJECT_HANDLE handle, struct key **key) {
	CK_SESSION_HANDLE before = session->handle;
	(void)tokens_refresh();
	if(session->handle != before)
		return CKR_DEVICE_REMOVED;
	struct object object;
	CK_RV rv = object_find(session, handle, &object);
	if(rv == CKR_OBJECT_HANDLE_INVALID)
		return CKR_KEY_HANDLE_INVALID;
	if(rv != CKR_OK)
		return rv;
	if(object.class != CKO_PRIVATE_KEY)
		return CKR_KEY_FUNCTION_NOT_PERMITTED;
	*key = object.key;
	return CKR_OK;
}

static CK_RV start(CK_SESSION_HANDLE handle, CK_MECHANISM *mechanism, CK_OBJECT_HANDLE key_handle,
		bool decrypt) {
	struct session *session;
	CK_RV rv = session_enter(handle, &session);
	if(rv != CKR_OK)
		return rv;
	if(!mechanism)
		return module_leave(CKR_ARGUMENTS_BAD);
	struct operation *operation = decrypt ? &session->decrypt : &session->sign;
	if(operation->active)
		return module_leave(CKR_OPERATION_ACTIVE);
	struct key *key = NULL;
	rv = private_key(session, key_handle, &key);
	if(rv == CKR_OK)
		rv = check_mechanism(mechanism->mechanism, decrypt, key->public.kind);
	if(rv == CKR_OK)
		rv = parameters(operation, mechanism, &key->public);
	if(rv != CKR_OK)
		return module_leave(rv);
	operation->active = true;
	operation->mechanism = mechanism->mechanism;
	operation->key = key->serial;
	if(hashes(mechanism->mechanism))
		sha2_init(&operation->sha, 32);
	return module_leave(CKR_OK);
}

CK_RV C_SignInit(CK_SESSION_HANDLE hSession, CK_MECHANISM *pMechanism, CK_OBJECT_HANDLE hKey) {
	return start(hSession, pMechanism, hKey, false);
}

CK_RV C_DecryptInit(CK_SESSION_HANDLE hSession, CK_MECHANISM *pMechanism, CK_OBJECT_HANDLE hKey) {
	return start(hSession, pMechanism, hKey, true);
}

// Has the card's `key` compute on `input` with keysd's request `name`.
static CK_RV card_computes(struct token *token, const struct key *key, const char *name,
		struct bytes input, struct bytes pin, struct keysd_result *result) {
	struct bytes fields[3] = {{key->id, KEY_ID_SIZE}, input, pin};
	struct keysd_request request = {.name = name, .fields = fields, .field_count = 3};
	CK_RV rv = keysd_call(&request, NULL, NULL, result);
	if(rv == CKR_PIN_INCORRECT)
		token->pin_flags |= CKF_USER_PIN_COUNT_LOW;
	if(rv == CKR_PIN_LOCKED)
		token->pin_flags |= CKF_USER_PIN_LOCKED;
	// Another card is in, or none: the keys at hand are not its keys.
	if(rv == CKR_DEVICE_REMOVED)
		token->loaded = false;
	return rv;
}

static size_t signature_length(const struct public_key *key) {
	if(key->kind == KEY_RSA)
		return key_bytes(key);
	return key->kind == KEY_ED25519 ? 64 : 2 * key_bytes(key);
}

// The block an RSA key computes on for `data`.
static CK_RV rsa_block(const struct operation *operation, const struct public_key *key,
		struct bytes data, uint8_t *block) {
	size_t size = key_bytes(key);
	if(operation->mechanism != CKM_RSA_PKCS_PSS) {
		struct bytes prefix = {NULL, 0};
		if(operation->mechanism == CKM_SHA256_RSA_PKCS)
			prefix = (struct bytes){SHA256_PREFIX, sizeof(SHA256_PREFIX)};
		return pad_signature(block, size, prefix, data) ? CKR_OK : CKR_DATA_LEN_RANGE;
	}
	if(data.length != operation->pss_hash)
		return CKR_DATA_LEN_RANGE;
	uint8_t salt[BLOCK_MAX];
	for(size_t done = 0; done < operation->pss_salt;) {
		ssize_t got = getrandom(salt + done, operation->pss_salt - done, 0);
		if(got < 0 && errno != EINTR)
			return CKR_DEVICE_ERROR;
		done += got > 0 ? (size_t)got : 0;
	}
	bool padded = pad_pss(block, size, key->modulus.at[0], data, operation->pss_hash,
			operation->pss_mgf, (struct bytes){salt, operation->pss_salt});
	return padded ? CKR_OK : CKR_DATA_LEN_RANGE;
}

// Signs `data`, the digest already for the mechanisms that hash, and writes
// signature_length() bytes.
static CK_RV sign_data(struct token *token, const struct key *key,
		const struct operation *operation, struct bytes data, uint8_t *signature) {
	const struct public_key *public = &key->public;
	struct bytes input = data;
	uint8_t block[BLOCK_MAX];
	if(public->kind == KEY_RSA) {
		CK_RV rv = rsa_block(operation, public, data, block);
		if(rv != CKR_OK)
			return rv;
		input = (struct bytes){block, key_bytes(public)};
	} else if(public->kind != KEY_ED25519) {
		// The card takes a digest's leftmost bytes, up to SHA-512's.
		if(data.length < 1 || data.length > SHA2_MAX)
			return CKR_DATA_LEN_RANGE;
	} else if(data.length > KEYSD_FIELD_MAX) {
		return CKR_DATA_LEN_RANGE;
	}
	uint8_t answer[BLOCK_MAX];
	struct keysd_result result = {.at = answer, .capacity = sizeof(answer)};
	struct bytes pin = {operation->pin, operation->pin_length};
	CK_RV rv = card_computes(token, key, "sign", input, pin, &result);
	if(rv != CKR_OK)
		return rv;
	if(public->kind == KEY_P256 || public->kind == KEY_P384) {
		struct bytes der = {answer, result.length};
		return der_ecdsa_raw(der, signature, key_bytes(public)) ? CKR_OK : CKR_DEVICE_ERROR;
	}
	if(result.length != signature_length(public))
		return CKR_DEVICE_ERROR;
	memcpy(signature, answer, result.length);
	return CKR_OK;
}

// Ends a signature: C_Sign with `data`, or C_SignFinal without.
static CK_RV finish_signature(struct session *session, const struct bytes *data,
		CK_BYTE *signature, CK_ULONG *length) {
	struct operation *operation = &session->sign;
	struct token *token = &module.tokens[session->token];
	struct key *key = token_key(token, operation->key);
	if(!key) {
		operation_end(operation);
		return CKR_DEVICE_REMOVED;
	}
	// Asking how long the signature is, or with too little room for it, ends
	// nothing.
	size_t needed = signature_length(&key->public);
	if(!signature || *length < needed) {
		*length = needed;
		return signature ? CKR_BUFFER_TOO_SMALL : CKR_OK;
	}
	struct bytes input = data ? *data : (struct bytes){NULL, 0};
	uint8_t digest[SHA2_MAX];
	if(hashes(operation->mechanism)) {
		if(data)
			sha2_update(&operation->sha, data->at, data->length);
		sha2_final(&operation->sha, digest);
		input = (struct bytes){digest, 32};
	}
	CK_RV rv = sign_data(token, key, operation, input, signature);
	if(rv == CKR_OK)
		*length = needed;
	operation_end(operation);
	return rv;
}

// The session whose signature is under way; on CKR_OK the caller leaves.
static CK_RV signing(CK_SESSION_HANDLE handle, struct session **session) {
	CK_RV rv = session_enter(handle, session);
	if(rv != CKR_OK)
		return rv;
	return (*session)->sign.active ? CKR_OK : module_leave(CKR_OPERATION_NOT_INITIALIZED);
}

CK_RV C_Sign(CK_SESSION_HANDLE hSession, CK_BYTE *pData, CK_ULONG ulDataLen,
		CK_BYTE *pSignature, CK_ULONG *pulSignatureLen) {
	struct session *session;
	CK_RV rv = signing(hSession, &session);
	if(rv != CKR_OK)
		return rv;
	if(!pulSignatureLen || (!pData && ulDataLen > 0) || session->sign.updated) {
		rv = session->sign.updated ? CKR_OPERATION_ACTIVE : CKR_ARGUMENTS_BAD;
		operation_end(&session->sign);
		return module_leave(rv);
	}
	struct bytes data = {pData, ulDataLen};
	return module_leave(finish_signature(session, &data, pSignature, pulSignatureLen));
}

CK_RV C_SignUpdate(CK_SESSION_HANDLE hSession, CK_BYTE *pPart, CK_ULONG ulPartLen) {
	struct session *session;
	CK_RV rv = signing(hSession, &session);
	if(rv != CKR_OK)
		return rv;
	if((!pPart && ulPartLen > 0) || !hashes(session->sign.mechanism)) {
		rv = hashes(session->sign.mechanism) ? CKR_ARGUMENTS_BAD : CKR_MECHANISM_INVALID;
		operation_end(&session->sign);
		return module_leave(rv);
	}
	sha2_update(&session->sign.sha, pPart, ulPartLen);
	session->sign.updated = true;
	return module_leave(CKR_OK);
}

CK_RV C_SignFinal(CK_SESSION_HANDLE hSession, CK_BYTE *pSignature, CK_ULONG *pulSignatureLen) {
	struct session *session;
	CK_RV rv = signing(hSession, &session);
	if(rv != CKR_OK)
		return rv;
	if(!pulSignatureLen || !hashes(session->sign.mechanism)) {
		rv = pulSignatureLen ? CKR_MECHANISM_INVALID : CKR_ARGUMENTS_BAD;
		operation_end(&session->sign);
		return module_leave(rv);
	}
	return module_leave(finish_signature(session, NULL, pSignature, pulSignatureLen));
}

// Decrypts and takes the padding off. Room for the message is known only after
// the card was asked, so too little of it leaves the operation to be tried
// again.
static CK_RV decrypt_block(struct session *session, struct bytes data, CK_BYTE *out,
		CK_ULONG *length) {
	struct operation *operation = &session->decrypt;
	struct token *token = &module.tokens[session->token];
	struct key *key = token_key(token, operation->key);
	if(!key)
		return CKR_DEVICE_REMOVED;
	size_t size = key_bytes(&key->public);
	// The longest message the padding leaves room for.
	if(!out) {
		*length = size - 11;
		return CKR_OK;
	}
	if(data.length != size)
		return CKR_ENCRYPTED_DATA_LEN_RANGE;
	uint8_t plain[BLOCK_MAX];
	struct keysd_result result = {.at = plain, .capacity = sizeof(plain)};
	struct bytes pin = {operation->pin, operation->pin_length};
	CK_RV rv = card_computes(token, key, "decrypt", data, pin, &result);
	size_t start = 0, message = 0;
	if(rv == CKR_OK && result.length != size)
		rv = CKR_DEVICE_ERROR;
	if(rv == CKR_OK && !unpad_decrypted(plain, size, &start, &message))
		rv = CKR_ENCRYPTED_DATA_INVALID;
	if(rv == CKR_OK) {
		if(*length < message)
			rv = CKR_BUFFER_TOO_SMALL;
		else if(message > 0)
			memcpy(out, plain + start, message);
		*length = message;
	}
	explicit_bzero(plain, sizeof(plain));
	return rv;
}

CK_RV C_Decrypt(CK_SESSION_HANDLE hSession, CK_BYTE *pEncryptedData, CK_ULONG ulEncryptedDataLen,
		CK_BYTE *pData, CK_ULONG *pulDataLen) {
	struct session *session;
	CK_RV rv = session_enter(hSession, &session);
	if(rv != CKR_OK)
		return rv;
	if(!session->decrypt.active)
		return module_leave(CKR_OPERATION_NOT_INITIALIZED);
	struct bytes data = {pEncryptedData, ulEncryptedDataLen};
	if(!pulDataLen || (!pEncryptedData && ulEncryptedDataLen > 0))
		rv = CKR_ARGUMENTS_BAD;
	else
		rv = decrypt_block(session, data, pData, pulDataLen);
	if(!(rv == CKR_BUFFER_TOO_SMALL || (rv == CKR_OK && !pData)))
		operation_end(&session->decrypt);
	return module_leave(rv);
}

// What a template says of the secret to be derived.
struct wanted {
	CK_KEY_TYPE type;
	// 0 for the whole shared secret.
	CK_ULONG length;
};

// One attribute of the template. A secret is kept for the session and can be
// read, as nothing here could use one that cannot.
static CK_RV wanted_attribute(const CK_ATTRIBUTE *attribute, struct wanted *wanted) {
	CK_ULONG number = 0;
	CK_BBOOL yes = CK_FALSE;
	switch(attribute->type) {
	case CKA_CLASS:
	case CKA_KEY_TYPE:
	case CKA_VALUE_LEN:
		if(!attribute->pValue || attribute->ulValueLen != sizeof(number))
			return CKR_ATTRIBUTE_VALUE_INVALID;
		memcpy(&number, attribute->pValue, sizeof(number));
		break;
	case CKA_TOKEN:
	case CKA_SENSITIVE:
	case CKA_EXTRACTABLE:
		if(!attribute->pValue || attribute->ulValueLen != sizeof(yes))
			return CKR_ATTRIBUTE_VALUE_INVALID;
		memcpy(&yes, attribute->pValue, sizeof(yes));
		if((yes != CK_FALSE) != (attribute->type == CKA_EXTRACTABLE))
			return CKR_TEMPLATE_INCONSISTENT;
		return CKR_OK;
	default:
		// Labels and what the secret may be used for say nothing here.
		return CKR_OK;
	}
	if(attribute->type == CKA_CLASS && number != CKO_SECRET_KEY)
		return CKR_TEMPLATE_INCONSISTENT;
	if(attribute->type == CKA_KEY_TYPE)
		wanted->type = number;
	if(attribute->type == CKA_VALUE_LEN) {
		if(number == 0 || number > SECRET_MAX)
			return CKR_ATTRIBUTE_VALUE_INVALID;
		wanted->length = number;
	}
	return CKR_OK;
}

static CK_RV wanted_secret(const CK_ATTRIBUTE *template, CK_ULONG count, struct wanted *wanted) {
	*wanted = (struct wanted){.type = CKK_GENERIC_SECRET};
	for(CK_ULONG i = 0; i < count; i++) {
		CK_RV rv = wanted_attribute(&template[i], wanted);
		if(rv != CKR_OK)
			return rv;
	}
	if(wanted->type == CKK_AES) {
		if(wanted->length != 16 && wanted->length != 24 && wanted->length != 32)
			return CKR_TEMPLATE_INCONSISTENT;
	} else if(wanted->type != CKK_GENERIC_SECRET) {
		return CKR_TEMPLATE_INCONSISTENT;
	}
	return CKR_OK;
}

// The other side's point of the mechanism's parameters: the point itself, or
// in an OCTET STRING as CKA_EC_POINT has it.
static CK_RV other_point(const CK_MECHANISM *mechanism, const struct public_key *key,
		struct bytes *point) {
	const CK_ECDH1_DERIVE_PARAMS *ecdh = mechanism->pParameter;
	if(!ecdh || mechanism->ulParameterLen != sizeof(*ecdh) || ecdh->kdf != CKD_NULL
			|| ecdh->ulSharedDataLen != 0 || !ecdh->pPublicData)
		return CKR_MECHANISM_PARAM_INVALID;
	size_t length = 1 + 2 * key_bytes(key);
	struct bytes given = {ecdh->pPublicData, ecdh->ulPublicDataLen};
	if(given.length != length && !der_octet_string(given, &given))
		return CKR_MECHANISM_PARAM_INVALID;
	if(given.length != length || given.at[0] != 4)
		return CKR_MECHANISM_PARAM_INVALID;
	*point = given;
	return CKR_OK;
}

static CK_RV derive(struct session *session, const CK_MECHANISM *mechanism,
		CK_OBJECT_HANDLE base, const struct wanted *wanted, CK_OBJECT_HANDLE *handle) {
	struct key *key = NULL;
	CK_RV rv = private_key(session, base, &key);
	if(rv != CKR_OK)
		return rv;
	if(key->public.kind != KEY_P256 && key->public.kind != KEY_P384)
		return CKR_KEY_TYPE_INCONSISTENT;
	struct bytes point = {NULL, 0};
	rv = other_point(mechanism, &key->public, &point);
	if(rv != CKR_OK)
		return rv;
	size_t shared = key_bytes(&key->public);
	size_t length = wanted->length ? wanted->length : shared;
	if(length > shared)
		return CKR_ATTRIBUTE_VALUE_INVALID;
	struct secret *secret = NULL;
	for(size_t i = 0; i < SECRETS_MAX && !secret; i++) {
		if(module.secrets[i].serial == 0)
			secret = &module.secrets[i];
	}
	if(!secret)
		return CKR_DEVICE_MEMORY;
	uint8_t agreed[BLOCK_MAX];
	struct keysd_result result = {.at = agreed, .capacity = sizeof(agreed)};
	rv = card_computes(&module.tokens[session->token], key, "decrypt", point,
			(struct bytes){NULL, 0}, &result);
	if(rv == CKR_OK && result.length != shared)
		rv = CKR_DEVICE_ERROR;
	if(rv == CKR_OK) {
		// A shorter secret loses bytes from the front (PKCS #11, ECDH).
		memcpy(secret->value, agreed + shared - length, length);
		secret->length = length;
		secret->type = wanted->type;
		secret->session = session->handle;
		secret->serial = ++module.serial;
		*handle = SECRET_HANDLE | secret->serial;
	}
	explicit_bzero(agreed, sizeof(agreed));
	return rv;
}

CK_RV C_DeriveKey(CK_SESSION_HANDLE hSession, CK_MECHANISM *pMechanism, CK_OBJECT_HANDLE hBaseKey,
		CK_ATTRIBUTE *pTemplate, CK_ULONG ulAttributeCount, CK_OBJECT_HANDLE *phKey) {
	struct session *session;
	CK_RV rv = session_enter(hSession, &session);
	if(rv != CKR_OK)
		return rv;
	if(!pMechanism || !phKey || (!pTemplate && ulAttributeCount > 0))
		return module_leave(CKR_ARGUMENTS_BAD);
	if(pMechanism->mechanism != CKM_ECDH1_DERIVE)
		return module_leave(CKR_MECHANISM_INVALID);
	struct wanted wanted;
	rv = wanted_secret(pTemplate, ulAttributeCount, &wanted);
	if(rv == CKR_OK)
		rv = derive(session, pMechanism, hBaseKey, &wanted, phKey);
	return module_leave(rv);
}

CK_RV C_GenerateRandom(CK_SESSION_HANDLE hSession, CK_BYTE *pRandomData, CK_ULONG ulRandomLen) {
	struct session *session;
	CK_RV rv = session_enter(hSession, &session);
	if(rv != CKR_OK)
		return rv;
	if(!pRandomData && ulRandomLen > 0)
		return module_leave(CKR_ARGUMENTS_BAD);
	while(ulRandomLen > 0) {
		ssize_t got = getrandom(pRandomData, ulRandomLen, 0);
		if(got < 0 && errno != EINTR)
			return module_leave(CKR_DEVICE_ERROR);
		if(got > 0) {
			pRandomData += got;
			ulRandomLen -= (CK_ULONG)got;
		}
	}
	return module_leave(CKR_OK);
}
