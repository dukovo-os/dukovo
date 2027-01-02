// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The objects of a token: for each of the card's keys a certificate, if the
// card has one, a public key and a private key, which are found by the CKA_ID
// they share, the PIV key slot; and the secrets that C_DeriveKey made. A
// private key is seen only while the card takes this person's requests.

#include <string.h>

#include "objects.h"

// An attribute's value, with room for those that no object keeps as bytes.
struct value {
	const void *at;
	size_t length;
	union {
		CK_ULONG number;
		CK_BBOOL yes;
		// A label, and an EC point in its OCTET STRING.
		uint8_t bytes[2 + 1 + 2 * SECRET_MAX];
	} held;
};

static CK_RV number(struct value *value, CK_ULONG number) {
	value->held.number = number;
	value->at = &value->held.number;
	value->length = sizeof(number);
	return CKR_OK;
}

static CK_RV boolean(struct value *value, bool yes) {
	value->held.yes = yes ? CK_TRUE : CK_FALSE;
	value->at = &value->held.yes;
	value->length = sizeof(value->held.yes);
	return CKR_OK;
}

static CK_RV view(struct value *value, const void *at, size_t length) {
	value->at = at;
	value->length = length;
	return CKR_OK;
}

static CK_RV label(struct value *value, uint8_t slot) {
	static const char digits[] = "0123456789abcdef";
	memcpy(value->held.bytes, "PIV slot ", 9);
	value->held.bytes[9] = (uint8_t)digits[slot >> 4];
	value->held.bytes[10] = (uint8_t)digits[slot & 0x0f];
	return view(value, value->held.bytes, 11);
}

// CKA_EC_POINT is the point in a DER OCTET STRING. A point is at most 97
// bytes, so its length takes one byte.
static CK_RV wrapped_point(struct value *value, struct bytes point) {
	value->held.bytes[0] = 0x04;
	value->held.bytes[1] = (uint8_t)point.length;
	memcpy(value->held.bytes + 2, point.at, point.length);
	return view(value, value->held.bytes, point.length + 2);
}

static CK_KEY_TYPE key_type(enum key_kind kind) {
	if(kind == KEY_RSA)
		return CKK_RSA;
	return kind == KEY_ED25519 ? CKK_EC_EDWARDS : CKK_EC;
}

static CK_RV certificate_attribute(const struct key *key, CK_ATTRIBUTE_TYPE type,
		struct value *value) {
	switch(type) {
	case CKA_CERTIFICATE_TYPE:
		return number(value, CKC_X_509);
	case CKA_TRUSTED:
		return boolean(value, false);
	case CKA_VALUE:
		return view(value, key->certificate, key->certificate_length);
	case CKA_SUBJECT:
		return view(value, key->fields.subject.at, key->fields.subject.length);
	case CKA_ISSUER:
		return view(value, key->fields.issuer.at, key->fields.issuer.length);
	case CKA_SERIAL_NUMBER:
		return view(value, key->fields.serial.at, key->fields.serial.length);
	default:
		return CKR_ATTRIBUTE_TYPE_INVALID;
	}
}

// What a public and a private key say alike.
static CK_RV key_attribute(const struct key *key, CK_ATTRIBUTE_TYPE type, struct value *value) {
	const struct public_key *public = &key->public;
	bool rsa = public->kind == KEY_RSA;
	bool ec = public->kind == KEY_P256 || public->kind == KEY_P384;
	switch(type) {
	case CKA_KEY_TYPE:
		return number(value, key_type(public->kind));
	case CKA_LOCAL:
		return boolean(value, false);
	case CKA_DERIVE:
		return boolean(value, ec);
	case CKA_SUBJECT:
		if(!key->certificate)
			return view(value, NULL, 0);
		return view(value, key->fields.subject.at, key->fields.subject.length);
	case CKA_PUBLIC_KEY_INFO:
		return view(value, key->spki, key->spki_length);
	case CKA_MODULUS:
		return rsa ? view(value, public->modulus.at, public->modulus.length)
				   : CKR_ATTRIBUTE_TYPE_INVALID;
	case CKA_MODULUS_BITS:
		return rsa ? number(value, public->bits) : CKR_ATTRIBUTE_TYPE_INVALID;
	case CKA_PUBLIC_EXPONENT:
		return rsa ? view(value, public->exponent.at, public->exponent.length)
				   : CKR_ATTRIBUTE_TYPE_INVALID;
	case CKA_EC_PARAMS:
		return rsa ? CKR_ATTRIBUTE_TYPE_INVALID
				   : view(value, public->curve.at, public->curve.length);
	case CKA_EC_POINT:
		return rsa ? CKR_ATTRIBUTE_TYPE_INVALID : wrapped_point(value, public->point);
	default:
		return CKR_ATTRIBUTE_TYPE_INVALID;
	}
}

static CK_RV public_attribute(const struct key *key, CK_ATTRIBUTE_TYPE type,
		struct value *value) {
	switch(type) {
	case CKA_VERIFY:
		return boolean(value, true);
	case CKA_ENCRYPT:
		return boolean(value, key->public.kind == KEY_RSA);
	case CKA_WRAP:
	case CKA_VERIFY_RECOVER:
		return boolean(value, false);
	default:
		return key_attribute(key, type, value);
	}
}

static CK_RV private_attribute(const struct key *key, CK_ATTRIBUTE_TYPE type,
		struct value *value) {
	switch(type) {
	case CKA_SIGN:
	case CKA_SENSITIVE:
	case CKA_ALWAYS_SENSITIVE:
	case CKA_NEVER_EXTRACTABLE:
		return boolean(value, true);
	case CKA_DECRYPT:
		return boolean(value, key->public.kind == KEY_RSA);
	case CKA_EXTRACTABLE:
	case CKA_UNWRAP:
	case CKA_SIGN_RECOVER:
		return boolean(value, false);
	case CKA_ALWAYS_AUTHENTICATE:
		return boolean(value, key->slot == SIGNATURE_SLOT);
	case CKA_VALUE:
		return CKR_ATTRIBUTE_SENSITIVE;
	default:
		return key_attribute(key, type, value);
	}
}

static CK_RV secret_attribute(const struct secret *secret, CK_ATTRIBUTE_TYPE type,
		struct value *value) {
	switch(type) {
	case CKA_CLASS:
		return number(value, CKO_SECRET_KEY);
	case CKA_KEY_TYPE:
		return number(value, secret->type);
	case CKA_VALUE:
		return view(value, secret->value, secret->length);
	case CKA_VALUE_LEN:
		return number(value, secret->length);
	case CKA_EXTRACTABLE:
		return boolean(value, true);
	case CKA_TOKEN:
	case CKA_SENSITIVE:
	case CKA_PRIVATE:
		return boolean(value, false);
	default:
		return CKR_ATTRIBUTE_TYPE_INVALID;
	}
}

static CK_RV attribute(const struct object *object, CK_ATTRIBUTE_TYPE type,
		struct value *value) {
	if(object->secret)
		return secret_attribute(object->secret, type, value);
	const struct key *key = object->key;
	switch(type) {
	case CKA_CLASS:
		return number(value, object->class);
	case CKA_TOKEN:
		return boolean(value, true);
	case CKA_PRIVATE:
		return boolean(value, object->class == CKO_PRIVATE_KEY);
	case CKA_MODIFIABLE:
	case CKA_COPYABLE:
	case CKA_DESTROYABLE:
		return boolean(value, false);
	case CKA_ID:
		return view(value, &key->slot, 1);
	case CKA_LABEL:
		return label(value, key->slot);
	default:
		break;
	}
	if(object->class == CKO_CERTIFICATE)
		return certificate_attribute(key, type, value);
	if(object->class == CKO_PUBLIC_KEY)
		return public_attribute(key, type, value);
	return private_attribute(key, type, value);
}

static CK_OBJECT_HANDLE key_handle(const struct key *key, CK_OBJECT_CLASS class) {
	return (key->serial << 2) | class;
}

static struct secret *secret_of(const struct session *session, CK_ULONG serial) {
	for(size_t i = 0; i < SECRETS_MAX; i++) {
		struct secret *secret = &module.secrets[i];
		if(secret->serial == serial && serial != 0 && secret->session == session->handle)
			return secret;
	}
	return NULL;
}

CK_RV object_find(const struct session *session, CK_OBJECT_HANDLE handle, struct object *object) {
	memset(object, 0, sizeof(*object));
	if(handle & SECRET_HANDLE) {
		object->class = CKO_SECRET_KEY;
		object->secret = secret_of(session, handle & ~SECRET_HANDLE);
		return object->secret ? CKR_OK : CKR_OBJECT_HANDLE_INVALID;
	}
	struct token *token = &module.tokens[session->token];
	CK_RV rv = token_keys(token);
	if(rv != CKR_OK)
		return rv;
	object->class = handle & 3;
	object->key = token_key(token, handle >> 2);
	if(!object->key || object->class == 0
			|| (object->class == CKO_CERTIFICATE && !object->key->certificate))
		return CKR_OBJECT_HANDLE_INVALID;
	if(object->class == CKO_PRIVATE_KEY && token->state != CARD_MINE)
		return CKR_USER_NOT_LOGGED_IN;
	return CKR_OK;
}

CK_RV C_GetAttributeValue(CK_SESSION_HANDLE hSession, CK_OBJECT_HANDLE hObject,
		CK_ATTRIBUTE *pTemplate, CK_ULONG ulCount) {
	struct session *session;
	CK_RV rv = session_enter(hSession, &session);
	if(rv != CKR_OK)
		return rv;
	if(!pTemplate && ulCount > 0)
		return module_leave(CKR_ARGUMENTS_BAD);
	struct object object;
	rv = object_find(session, hObject, &object);
	if(rv != CKR_OK)
		return module_leave(rv);
	// Every attribute is answered; the return value says one of the failures.
	for(CK_ULONG i = 0; i < ulCount; i++) {
		CK_ATTRIBUTE *wanted = &pTemplate[i];
		struct value value;
		CK_RV one = attribute(&object, wanted->type, &value);
		if(one == CKR_OK && wanted->pValue && wanted->ulValueLen < value.length)
			one = CKR_BUFFER_TOO_SMALL;
		if(one != CKR_OK) {
			wanted->ulValueLen = CK_UNAVAILABLE_INFORMATION;
			rv = one;
			continue;
		}
		if(wanted->pValue && value.length > 0)
			memcpy(wanted->pValue, value.at, value.length);
		wanted->ulValueLen = value.length;
	}
	return module_leave(rv);
}

static bool matches(const struct object *object, const CK_ATTRIBUTE *wanted, CK_ULONG count) {
	for(CK_ULONG i = 0; i < count; i++) {
		struct value value;
		if(attribute(object, wanted[i].type, &value) != CKR_OK
				|| value.length != wanted[i].ulValueLen
				|| (value.length > 0 && memcmp(value.at, wanted[i].pValue, value.length) != 0))
			return false;
	}
	return true;
}

static void find_objects(struct session *session, const CK_ATTRIBUTE *wanted, CK_ULONG count) {
	static const CK_OBJECT_CLASS classes[] = {CKO_CERTIFICATE, CKO_PUBLIC_KEY,
		CKO_PRIVATE_KEY};
	struct token *token = &module.tokens[session->token];
	session->found_count = 0;
	session->found_next = 0;
	for(size_t i = 0; i < token->key_count; i++) {
		for(size_t c = 0; c < 3; c++) {
			struct object object = {.class = classes[c], .key = &token->keys[i]};
			if((classes[c] == CKO_CERTIFICATE && !object.key->certificate)
					|| (classes[c] == CKO_PRIVATE_KEY && token->state != CARD_MINE)
					|| !matches(&object, wanted, count))
				continue;
			session->found[session->found_count++] = key_handle(object.key, classes[c]);
		}
	}
	for(size_t i = 0; i < SECRETS_MAX; i++) {
		struct object object = {.class = CKO_SECRET_KEY, .secret = &module.secrets[i]};
		if(object.secret->serial != 0 && object.secret->session == session->handle
				&& matches(&object, wanted, count))
			session->found[session->found_count++] = SECRET_HANDLE | object.secret->serial;
	}
}

CK_RV C_FindObjectsInit(CK_SESSION_HANDLE hSession, CK_ATTRIBUTE *pTemplate, CK_ULONG ulCount) {
	struct session *session;
	CK_RV rv = session_enter(hSession, &session);
	if(rv != CKR_OK)
		return rv;
	if(!pTemplate && ulCount > 0)
		return module_leave(CKR_ARGUMENTS_BAD);
	for(CK_ULONG i = 0; i < ulCount; i++) {
		if(!pTemplate[i].pValue && pTemplate[i].ulValueLen > 0)
			return module_leave(CKR_ARGUMENTS_BAD);
	}
	if(session->finding)
		return module_leave(CKR_OPERATION_ACTIVE);
	(void)tokens_refresh();
	if(session->handle != hSession)
		return module_leave(CKR_DEVICE_REMOVED);
	rv = token_keys(&module.tokens[session->token]);
	if(rv != CKR_OK)
		return module_leave(rv);
	find_objects(session, pTemplate, ulCount);
	session->finding = true;
	return module_leave(CKR_OK);
}

CK_RV C_FindObjects(CK_SESSION_HANDLE hSession, CK_OBJECT_HANDLE *phObject,
		CK_ULONG ulMaxObjectCount, CK_ULONG *pulObjectCount) {
	struct session *session;
	CK_RV rv = session_enter(hSession, &session);
	if(rv != CKR_OK)
		return rv;
	if(!pulObjectCount || (!phObject && ulMaxObjectCount > 0))
		return module_leave(CKR_ARGUMENTS_BAD);
	if(!session->finding)
		return module_leave(CKR_OPERATION_NOT_INITIALIZED);
	CK_ULONG count = 0;
	while(count < ulMaxObjectCount && session->found_next < session->found_count)
		phObject[count++] = session->found[session->found_next++];
	*pulObjectCount = count;
	return module_leave(CKR_OK);
}

CK_RV C_FindObjectsFinal(CK_SESSION_HANDLE hSession) {
	struct session *session;
	CK_RV rv = session_enter(hSession, &session);
	if(rv != CKR_OK)
		return rv;
	if(!session->finding)
		return module_leave(CKR_OPERATION_NOT_INITIALIZED);
	session->finding = false;
	return module_leave(CKR_OK);
}

// Only a derived secret can be destroyed: nothing on a card is changed.
CK_RV C_DestroyObject(CK_SESSION_HANDLE hSession, CK_OBJECT_HANDLE hObject) {
	struct session *session;
	CK_RV rv = session_enter(hSession, &session);
	if(rv != CKR_OK)
		return rv;
	if(!(hObject & SECRET_HANDLE))
		return module_leave(CKR_FUNCTION_NOT_SUPPORTED);
	struct secret *secret = secret_of(session, hObject & ~SECRET_HANDLE);
	if(!secret)
		return module_leave(CKR_OBJECT_HANDLE_INVALID);
	explicit_bzero(secret, sizeof(*secret));
	return module_leave(CKR_OK);
}
