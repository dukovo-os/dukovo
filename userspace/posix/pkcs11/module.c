// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// dukovo-cards.so, a PKCS #11 2.40 module for the PIV smart cards and
// security keys that keysd holds (dukovo-pkcs11(7)): its start and end,
// slots, sessions and login. The objects are in objects.c, what a card does
// with them in operations.c. Nothing here is printed: keysd's log says what
// it refused. The boot test is `security-keys` (userspace/posix/pkcs11test.c).
//
// Login is keysd's `unlock`, which the card holds for the person and not for
// a process. So a card that the person unlocked elsewhere counts as logged
// in, and only a process that unlocked the card itself locks it.

#include <pthread.h>
#include <stdatomic.h>
#include <string.h>
#include <sys/types.h>
#include <unistd.h>

#include "keysd.h"
#include "state.h"

struct module module;
static pthread_mutex_t mutex = PTHREAD_MUTEX_INITIALIZER;
// The process that called C_Initialize, 0 for none. A child of a fork has
// another number, and must start again.
static atomic_long owner;

void pad_text(void *field, size_t size, const char *text) {
	size_t length = strlen(text);
	memset(field, ' ', size);
	memcpy(field, text, length < size ? length : size);
}

CK_RV module_enter(void) {
	if(atomic_load(&owner) != (long)getpid())
		return CKR_CRYPTOKI_NOT_INITIALIZED;
	pthread_mutex_lock(&mutex);
	// Another thread may have called C_Finalize meanwhile.
	if(atomic_load(&owner) != (long)getpid()) {
		pthread_mutex_unlock(&mutex);
		return CKR_CRYPTOKI_NOT_INITIALIZED;
	}
	return CKR_OK;
}

CK_RV module_leave(CK_RV rv) {
	pthread_mutex_unlock(&mutex);
	return rv;
}

CK_RV session_enter(CK_SESSION_HANDLE handle, struct session **session) {
	CK_RV rv = module_enter();
	if(rv != CKR_OK)
		return rv;
	for(size_t i = 0; handle != 0 && i < SESSIONS_MAX; i++) {
		if(module.sessions[i].handle == handle) {
			*session = &module.sessions[i];
			return CKR_OK;
		}
	}
	return module_leave(CKR_SESSION_HANDLE_INVALID);
}

void operation_end(struct operation *operation) {
	explicit_bzero(operation, sizeof(*operation));
}

static void forget_secrets(const struct session *session) {
	for(size_t i = 0; i < SECRETS_MAX; i++) {
		if(module.secrets[i].serial != 0 && module.secrets[i].session == session->handle)
			explicit_bzero(&module.secrets[i], sizeof(module.secrets[i]));
	}
}

void session_close(struct session *session) {
	forget_secrets(session);
	explicit_bzero(session, sizeof(*session));
}

// The application's own locking is not used: the module locks with pthread's,
// so one that gives functions and forbids those cannot be served.
static CK_RV check_arguments(const CK_C_INITIALIZE_ARGS *arguments) {
	if(!arguments)
		return CKR_OK;
	int given = !!arguments->CreateMutex + !!arguments->DestroyMutex
			+ !!arguments->LockMutex + !!arguments->UnlockMutex;
	if(arguments->pReserved || (given != 0 && given != 4))
		return CKR_ARGUMENTS_BAD;
	if(given == 4 && !(arguments->flags & CKF_OS_LOCKING_OK))
		return CKR_CANT_LOCK;
	return CKR_OK;
}

CK_RV C_Initialize(void *pInitArgs) {
	CK_RV rv = check_arguments(pInitArgs);
	if(rv != CKR_OK)
		return rv;
	long before = atomic_load(&owner);
	if(before != 0 && before != (long)getpid()) {
		// A child of a fork: a thread of the parent may have held the mutex.
		// The parent's sessions and unlocked cards stay the parent's.
		pthread_mutex_init(&mutex, NULL);
		tokens_clear();
		explicit_bzero(&module, sizeof(module));
		atomic_store(&owner, 0);
	}
	pthread_mutex_lock(&mutex);
	if(atomic_load(&owner) != 0)
		return module_leave(CKR_CRYPTOKI_ALREADY_INITIALIZED);
	atomic_store(&owner, (long)getpid());
	return module_leave(CKR_OK);
}

CK_RV C_Finalize(void *pReserved) {
	if(pReserved)
		return CKR_ARGUMENTS_BAD;
	CK_RV rv = module_enter();
	if(rv != CKR_OK)
		return rv;
	for(size_t i = 0; i < module.token_count; i++)
		token_lock(&module.tokens[i]);
	tokens_clear();
	// The numbers go on, so that an old handle stays no handle.
	CK_ULONG serial = module.serial;
	explicit_bzero(&module, sizeof(module));
	module.serial = serial;
	atomic_store(&owner, 0);
	return module_leave(CKR_OK);
}

CK_RV C_GetInfo(CK_INFO *pInfo) {
	CK_RV rv = module_enter();
	if(rv != CKR_OK)
		return rv;
	if(!pInfo)
		return module_leave(CKR_ARGUMENTS_BAD);
	memset(pInfo, 0, sizeof(*pInfo));
	pInfo->cryptokiVersion = (CK_VERSION){2, 40};
	pad_text(pInfo->manufacturerID, sizeof(pInfo->manufacturerID), "Dukovo");
	pad_text(pInfo->libraryDescription, sizeof(pInfo->libraryDescription),
			"Dukovo smart cards");
	pInfo->libraryVersion = (CK_VERSION){1, 0};
	return module_leave(CKR_OK);
}

static bool has_card(const struct token *token) {
	return token->state == CARD_LOCKED || token->state == CARD_MINE;
}

CK_RV C_GetSlotList(CK_BBOOL tokenPresent, CK_SLOT_ID *pSlotList, CK_ULONG *pulCount) {
	CK_RV rv = module_enter();
	if(rv != CKR_OK)
		return rv;
	if(!pulCount)
		return module_leave(CKR_ARGUMENTS_BAD);
	// Without keysd there is no slot, which is no failure of the caller's.
	(void)tokens_refresh();
	CK_ULONG count = 0;
	CK_SLOT_ID slots[SLOTS_MAX];
	for(size_t i = 0; i < module.token_count; i++) {
		const struct token *token = &module.tokens[i];
		if(token->state != CARD_NO_READER && (!tokenPresent || has_card(token)))
			slots[count++] = (CK_SLOT_ID)i;
	}
	if(pSlotList && *pulCount < count)
		rv = CKR_BUFFER_TOO_SMALL;
	else if(pSlotList)
		memcpy(pSlotList, slots, count * sizeof(slots[0]));
	*pulCount = count;
	return module_leave(rv);
}

CK_RV C_GetSlotInfo(CK_SLOT_ID slotID, CK_SLOT_INFO *pInfo) {
	CK_RV rv = module_enter();
	if(rv != CKR_OK)
		return rv;
	if(!pInfo)
		return module_leave(CKR_ARGUMENTS_BAD);
	(void)tokens_refresh();
	if(slotID >= module.token_count)
		return module_leave(CKR_SLOT_ID_INVALID);
	const struct token *token = &module.tokens[slotID];
	memset(pInfo, 0, sizeof(*pInfo));
	pad_text(pInfo->slotDescription, sizeof(pInfo->slotDescription), token->reader);
	pad_text(pInfo->manufacturerID, sizeof(pInfo->manufacturerID), "Dukovo");
	pInfo->flags = CKF_REMOVABLE_DEVICE | CKF_HW_SLOT;
	if(has_card(token) || token->state == CARD_UNKNOWN)
		pInfo->flags |= CKF_TOKEN_PRESENT;
	return module_leave(CKR_OK);
}

// Whether the slot holds a card that can be used, as of now.
static CK_RV card_in(CK_SLOT_ID slot) {
	(void)tokens_refresh();
	if(slot >= module.token_count)
		return CKR_SLOT_ID_INVALID;
	if(module.tokens[slot].state == CARD_UNKNOWN)
		return CKR_TOKEN_NOT_RECOGNIZED;
	return has_card(&module.tokens[slot]) ? CKR_OK : CKR_TOKEN_NOT_PRESENT;
}

CK_RV C_GetTokenInfo(CK_SLOT_ID slotID, CK_TOKEN_INFO *pInfo) {
	CK_RV rv = module_enter();
	if(rv != CKR_OK)
		return rv;
	if(!pInfo)
		return module_leave(CKR_ARGUMENTS_BAD);
	rv = card_in(slotID);
	if(rv != CKR_OK)
		return module_leave(rv);
	const struct token *token = &module.tokens[slotID];
	memset(pInfo, 0, sizeof(*pInfo));
	pad_text(pInfo->label, sizeof(pInfo->label), "PIV card");
	pad_text(pInfo->manufacturerID, sizeof(pInfo->manufacturerID), "Dukovo");
	pad_text(pInfo->model, sizeof(pInfo->model), "PIV");
	pad_text(pInfo->serialNumber, sizeof(pInfo->serialNumber), token->reader);
	pInfo->flags = CKF_RNG | CKF_USER_PIN_INITIALIZED | CKF_TOKEN_INITIALIZED
			| token->pin_flags;
	// A card that takes requests already asks nobody for its PIN.
	if(token->state == CARD_LOCKED)
		pInfo->flags |= CKF_LOGIN_REQUIRED;
	pInfo->ulMaxSessionCount = SESSIONS_MAX;
	pInfo->ulMaxRwSessionCount = SESSIONS_MAX;
	for(size_t i = 0; i < SESSIONS_MAX; i++) {
		const struct session *session = &module.sessions[i];
		if(session->handle != 0 && session->token == slotID) {
			pInfo->ulSessionCount++;
			pInfo->ulRwSessionCount += session->rw;
		}
	}
	pInfo->ulMaxPinLen = PIN_MAX;
	pInfo->ulMinPinLen = PIN_MIN;
	pInfo->ulTotalPublicMemory = CK_UNAVAILABLE_INFORMATION;
	pInfo->ulFreePublicMemory = CK_UNAVAILABLE_INFORMATION;
	pInfo->ulTotalPrivateMemory = CK_UNAVAILABLE_INFORMATION;
	pInfo->ulFreePrivateMemory = CK_UNAVAILABLE_INFORMATION;
	return module_leave(CKR_OK);
}

#define RSA_SIZES 2048, 4096
#define EC_SIZES 256, 384
#define EC_FLAGS (CKF_EC_F_P | CKF_EC_NAMEDCURVE | CKF_EC_UNCOMPRESS)

static const struct {
	CK_MECHANISM_TYPE type;
	CK_MECHANISM_INFO info;
} mechanisms[] = {
	{CKM_RSA_PKCS, {RSA_SIZES, CKF_HW | CKF_SIGN | CKF_DECRYPT}},
	{CKM_SHA256_RSA_PKCS, {RSA_SIZES, CKF_HW | CKF_SIGN}},
	{CKM_RSA_PKCS_PSS, {RSA_SIZES, CKF_HW | CKF_SIGN}},
	{CKM_ECDSA, {EC_SIZES, CKF_HW | CKF_SIGN | EC_FLAGS}},
	{CKM_ECDSA_SHA256, {EC_SIZES, CKF_HW | CKF_SIGN | EC_FLAGS}},
	{CKM_EDDSA, {255, 255, CKF_HW | CKF_SIGN}},
	{CKM_ECDH1_DERIVE, {EC_SIZES, CKF_HW | CKF_DERIVE | EC_FLAGS}},
};

#define MECHANISMS (sizeof(mechanisms) / sizeof(mechanisms[0]))

CK_RV C_GetMechanismList(CK_SLOT_ID slotID, CK_MECHANISM_TYPE *pList, CK_ULONG *pulCount) {
	CK_RV rv = module_enter();
	if(rv != CKR_OK)
		return rv;
	if(!pulCount)
		return module_leave(CKR_ARGUMENTS_BAD);
	rv = card_in(slotID);
	if(rv != CKR_OK)
		return module_leave(rv);
	if(pList && *pulCount < MECHANISMS)
		rv = CKR_BUFFER_TOO_SMALL;
	for(size_t i = 0; rv == CKR_OK && pList && i < MECHANISMS; i++)
		pList[i] = mechanisms[i].type;
	*pulCount = MECHANISMS;
	return module_leave(rv);
}

CK_RV C_GetMechanismInfo(CK_SLOT_ID slotID, CK_MECHANISM_TYPE type, CK_MECHANISM_INFO *pInfo) {
	CK_RV rv = module_enter();
	if(rv != CKR_OK)
		return rv;
	if(!pInfo)
		return module_leave(CKR_ARGUMENTS_BAD);
	rv = card_in(slotID);
	if(rv != CKR_OK)
		return module_leave(rv);
	for(size_t i = 0; i < MECHANISMS; i++) {
		if(mechanisms[i].type == type) {
			*pInfo = mechanisms[i].info;
			return module_leave(CKR_OK);
		}
	}
	return module_leave(CKR_MECHANISM_INVALID);
}

static bool in_use(size_t token) {
	for(size_t i = 0; i < SESSIONS_MAX; i++) {
		if(module.sessions[i].handle != 0 && module.sessions[i].token == token)
			return true;
	}
	return false;
}

CK_RV C_OpenSession(CK_SLOT_ID slotID, CK_FLAGS flags, void *pApplication, CK_NOTIFY Notify,
		CK_SESSION_HANDLE *phSession) {
	// Nothing is ever told to the application.
	(void)pApplication;
	(void)Notify;
	CK_RV rv = module_enter();
	if(rv != CKR_OK)
		return rv;
	if(!phSession)
		return module_leave(CKR_ARGUMENTS_BAD);
	if(!(flags & CKF_SERIAL_SESSION))
		return module_leave(CKR_SESSION_PARALLEL_NOT_SUPPORTED);
	rv = card_in(slotID);
	if(rv != CKR_OK)
		return module_leave(rv);
	// Another card may have taken this one's place unseen.
	if(!in_use(slotID))
		module.tokens[slotID].loaded = false;
	for(size_t i = 0; i < SESSIONS_MAX; i++) {
		struct session *session = &module.sessions[i];
		if(session->handle != 0)
			continue;
		session->handle = ++module.serial;
		session->token = slotID;
		session->rw = (flags & CKF_RW_SESSION) != 0;
		*phSession = session->handle;
		return module_leave(CKR_OK);
	}
	return module_leave(CKR_SESSION_COUNT);
}

// Closes `session`; the application's last one of a token logs it out.
static void close_one(struct session *session) {
	size_t token = session->token;
	session_close(session);
	if(!in_use(token))
		token_lock(&module.tokens[token]);
}

CK_RV C_CloseSession(CK_SESSION_HANDLE hSession) {
	struct session *session;
	CK_RV rv = session_enter(hSession, &session);
	if(rv != CKR_OK)
		return rv;
	close_one(session);
	return module_leave(CKR_OK);
}

CK_RV C_CloseAllSessions(CK_SLOT_ID slotID) {
	CK_RV rv = module_enter();
	if(rv != CKR_OK)
		return rv;
	if(slotID >= module.token_count)
		return module_leave(CKR_SLOT_ID_INVALID);
	for(size_t i = 0; i < SESSIONS_MAX; i++) {
		if(module.sessions[i].handle != 0 && module.sessions[i].token == slotID)
			close_one(&module.sessions[i]);
	}
	return module_leave(CKR_OK);
}

// Asks again what the session's reader holds: a card that left took the
// session with it.
static CK_RV still_there(struct session *session) {
	CK_SESSION_HANDLE handle = session->handle;
	(void)tokens_refresh();
	return session->handle == handle ? CKR_OK : CKR_DEVICE_REMOVED;
}

CK_RV C_GetSessionInfo(CK_SESSION_HANDLE hSession, CK_SESSION_INFO *pInfo) {
	struct session *session;
	CK_RV rv = session_enter(hSession, &session);
	if(rv != CKR_OK)
		return rv;
	if(!pInfo)
		return module_leave(CKR_ARGUMENTS_BAD);
	rv = still_there(session);
	if(rv != CKR_OK)
		return module_leave(rv);
	memset(pInfo, 0, sizeof(*pInfo));
	pInfo->slotID = (CK_SLOT_ID)session->token;
	if(module.tokens[session->token].state == CARD_MINE)
		pInfo->state = session->rw ? CKS_RW_USER_FUNCTIONS : CKS_RO_USER_FUNCTIONS;
	else
		pInfo->state = session->rw ? CKS_RW_PUBLIC_SESSION : CKS_RO_PUBLIC_SESSION;
	pInfo->flags = CKF_SERIAL_SESSION | (session->rw ? CKF_RW_SESSION : 0);
	return module_leave(CKR_OK);
}

// A PIN that a card could have: what is not is refused here, so that it costs
// none of the card's tries.
static CK_RV check_pin(const CK_UTF8CHAR *pin, CK_ULONG length) {
	if(!pin)
		return CKR_ARGUMENTS_BAD;
	if(length < 1 || length > PIN_MAX)
		return CKR_PIN_LEN_RANGE;
	for(CK_ULONG i = 0; i < length; i++) {
		if(pin[i] < 0x20 || pin[i] > 0x7e)
			return CKR_PIN_INVALID;
	}
	return CKR_OK;
}

// Keeps the PIN for the operation that is under way.
static CK_RV login_operation(struct session *session, const CK_UTF8CHAR *pin, CK_ULONG length) {
	struct operation *operation = session->sign.active ? &session->sign : &session->decrypt;
	if(!operation->active)
		return CKR_OPERATION_NOT_INITIALIZED;
	memcpy(operation->pin, pin, length);
	operation->pin_length = length;
	return CKR_OK;
}

static CK_RV login_card(struct session *session, const CK_UTF8CHAR *pin, CK_ULONG length) {
	struct token *token = &module.tokens[session->token];
	if(token->state == CARD_MINE)
		return CKR_USER_ALREADY_LOGGED_IN;
	struct bytes field = {pin, length};
	struct keysd_request request = {.name = "unlock", .fields = &field, .field_count = 1};
	CK_RV rv = keysd_call(&request, NULL, NULL, NULL);
	if(rv == CKR_PIN_INCORRECT)
		token->pin_flags |= CKF_USER_PIN_COUNT_LOW;
	if(rv == CKR_PIN_LOCKED)
		token->pin_flags |= CKF_USER_PIN_LOCKED;
	if(rv != CKR_OK)
		return rv;
	token->pin_flags = 0;
	// keysd's `unlock` names no reader, so what it unlocked is asked.
	rv = still_there(session);
	if(rv != CKR_OK)
		return rv;
	token->unlocked_here = true;
	if(token->state == CARD_MINE)
		return CKR_OK;
	token_lock(token);
	return CKR_FUNCTION_FAILED;
}

CK_RV C_Login(CK_SESSION_HANDLE hSession, CK_USER_TYPE userType, CK_UTF8CHAR *pPin,
		CK_ULONG ulPinLen) {
	struct session *session;
	CK_RV rv = session_enter(hSession, &session);
	if(rv != CKR_OK)
		return rv;
	// A card has no security officer that this module could be.
	if(userType != CKU_USER && userType != CKU_CONTEXT_SPECIFIC)
		return module_leave(CKR_USER_TYPE_INVALID);
	rv = check_pin(pPin, ulPinLen);
	if(rv != CKR_OK)
		return module_leave(rv);
	if(userType == CKU_CONTEXT_SPECIFIC)
		return module_leave(login_operation(session, pPin, ulPinLen));
	rv = still_there(session);
	if(rv == CKR_OK)
		rv = login_card(session, pPin, ulPinLen);
	return module_leave(rv);
}

CK_RV C_Logout(CK_SESSION_HANDLE hSession) {
	struct session *session;
	CK_RV rv = session_enter(hSession, &session);
	if(rv != CKR_OK)
		return rv;
	rv = still_there(session);
	if(rv != CKR_OK)
		return module_leave(rv);
	struct token *token = &module.tokens[session->token];
	if(token->state != CARD_MINE)
		return module_leave(CKR_USER_NOT_LOGGED_IN);
	// A card that the person unlocked elsewhere stays as they left it.
	if(!token->unlocked_here)
		return module_leave(CKR_OK);
	token_lock(token);
	for(size_t i = 0; i < SESSIONS_MAX; i++) {
		struct session *other = &module.sessions[i];
		if(other->handle != 0 && other->token == session->token) {
			operation_end(&other->sign);
			operation_end(&other->decrypt);
			// What was derived with the card's key ends with the login.
			forget_secrets(other);
		}
	}
	return module_leave(CKR_OK);
}
