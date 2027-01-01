// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What a handle names (objects.c).

#ifndef DUKOVO_OBJECTS_H
#define DUKOVO_OBJECTS_H

#include "state.h"

struct object {
	CK_OBJECT_CLASS class;
	// Of a certificate, a public or a private key.
	struct key *key;
	// Of a secret key.
	struct secret *secret;
};

// The object that `handle` names in `session`, whose card's keys are read if
// they are not at hand.
CK_RV object_find(const struct session *session, CK_OBJECT_HANDLE handle, struct object *object);

#endif
