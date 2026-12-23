// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// A million notes as a GListModel with sections, and one note as a GObject
// whose properties the windows bind to. A note's object is made when the list
// asks for its position and lives while something holds it; the notes nobody
// changed are not stored, since their number says what they hold.
//
// The order is that of DukUI's Notes: the pinned notes (every thousandth),
// then the rest, newest first, in a section for each day.

#pragma once

#include <gtk/gtk.h>

#define TWIN_TYPE_NOTE (twin_note_get_type())
G_DECLARE_FINAL_TYPE(TwinNote, twin_note, TWIN, NOTE, GObject)

#define TWIN_TYPE_LIBRARY (twin_library_get_type())
G_DECLARE_FINAL_TYPE(TwinLibrary, twin_library, TWIN, LIBRARY, GObject)

TwinLibrary *twin_library_new(void);

// Makes an empty note, newer than every other, and returns its position.
guint twin_library_add(TwinLibrary *library);

// The text of a section's header: "Pinned", or the day. The caller frees it.
char *twin_library_heading(TwinLibrary *library, guint position);
