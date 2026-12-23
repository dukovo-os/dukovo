// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

#include "library.h"

#define COUNT 1000000u
#define PIN_EVERY 1000u
#define PINNED (COUNT / PIN_EVERY)
// Seconds between one note's change and the next's.
#define APART 10
// 2026-01-01T00:00:00Z, when the note before the first changed.
#define FIRST 1767225600
#define DAY_IDS (86400u / APART)

// What a note holds once it differs from the one its number gives.
typedef struct {
	char *title;
	char *text;
	gint64 changed;
	gboolean pinned;
} Record;

struct _TwinLibrary {
	GObject parent_instance;
	GHashTable *records; // id -> Record
	GHashTable *live;    // id -> TwinNote, not owned
	GArray *added;       // the ids of new notes, oldest first
};

struct _TwinNote {
	GObject parent_instance;
	TwinLibrary *library;
	guint id;
};

enum { PROP_0, PROP_TITLE, PROP_TEXT, PROP_DATE, PROP_PINNED, PROPS };

static GParamSpec *properties[PROPS];

static void twin_library_list_model_init(GListModelInterface *iface);
static void twin_library_section_model_init(GtkSectionModelInterface *iface);

G_DEFINE_FINAL_TYPE(TwinNote, twin_note, G_TYPE_OBJECT)
G_DEFINE_FINAL_TYPE_WITH_CODE(
	TwinLibrary, twin_library, G_TYPE_OBJECT,
	G_IMPLEMENT_INTERFACE(G_TYPE_LIST_MODEL, twin_library_list_model_init)
	G_IMPLEMENT_INTERFACE(GTK_TYPE_SECTION_MODEL, twin_library_section_model_init))

static void record_free(gpointer data)
{
	Record *record = data;

	g_free(record->title);
	g_free(record->text);
	g_free(record);
}

static gint64 changed_of(TwinLibrary *library, guint id)
{
	Record *record = g_hash_table_lookup(library->records, GUINT_TO_POINTER(id));

	return record ? record->changed : FIRST + (gint64)APART * id;
}

static Record *record_of(TwinLibrary *library, guint id)
{
	Record *record = g_hash_table_lookup(library->records, GUINT_TO_POINTER(id));

	if (!record) {
		record = g_new0(Record, 1);
		record->title = g_strdup_printf("Note %u", id);
		record->text = g_strdup("");
		record->changed = changed_of(library, id);
		record->pinned = id % PIN_EVERY == 0;
		g_hash_table_insert(library->records, GUINT_TO_POINTER(id), record);
	}
	return record;
}

static char *day_text(gint64 when, const char *format)
{
	GDateTime *time = g_date_time_new_from_unix_utc(when);
	char *text = g_date_time_format(time, format);

	g_date_time_unref(time);
	return text;
}

static void twin_note_get_property(GObject *object, guint property, GValue *value,
				   GParamSpec *spec)
{
	TwinNote *note = TWIN_NOTE(object);
	Record *record = g_hash_table_lookup(note->library->records, GUINT_TO_POINTER(note->id));

	(void)spec;
	switch (property) {
	case PROP_TITLE:
		if (record)
			g_value_set_string(value, record->title);
		else
			g_value_take_string(value, g_strdup_printf("Note %u", note->id));
		break;
	case PROP_TEXT:
		g_value_set_string(value, record ? record->text : "");
		break;
	case PROP_DATE:
		g_value_take_string(value, day_text(changed_of(note->library, note->id),
						    "%-m/%-d/%y"));
		break;
	case PROP_PINNED:
		g_value_set_boolean(value,
				    record ? record->pinned : note->id % PIN_EVERY == 0);
		break;
	}
}

static void twin_note_set_property(GObject *object, guint property, const GValue *value,
				   GParamSpec *spec)
{
	TwinNote *note = TWIN_NOTE(object);
	Record *record = record_of(note->library, note->id);
	char **string = property == PROP_TITLE ? &record->title : &record->text;

	if (property == PROP_PINNED) {
		if (record->pinned == g_value_get_boolean(value))
			return;
		record->pinned = g_value_get_boolean(value);
	} else {
		// A binding sets what it read, which changes nothing.
		if (g_strcmp0(*string, g_value_get_string(value)) == 0)
			return;
		g_free(*string);
		*string = g_value_dup_string(value);
	}
	g_object_notify_by_pspec(object, spec);
}

static void twin_note_finalize(GObject *object)
{
	TwinNote *note = TWIN_NOTE(object);

	g_hash_table_remove(note->library->live, GUINT_TO_POINTER(note->id));
	G_OBJECT_CLASS(twin_note_parent_class)->finalize(object);
}

static void twin_note_class_init(TwinNoteClass *class)
{
	GObjectClass *object = G_OBJECT_CLASS(class);
	GParamFlags flags = G_PARAM_READWRITE | G_PARAM_EXPLICIT_NOTIFY | G_PARAM_STATIC_STRINGS;

	object->get_property = twin_note_get_property;
	object->set_property = twin_note_set_property;
	object->finalize = twin_note_finalize;
	properties[PROP_TITLE] = g_param_spec_string("title", NULL, NULL, "", flags);
	properties[PROP_TEXT] = g_param_spec_string("text", NULL, NULL, "", flags);
	properties[PROP_DATE] = g_param_spec_string("date", NULL, NULL, "",
						    G_PARAM_READABLE | G_PARAM_STATIC_STRINGS);
	properties[PROP_PINNED] = g_param_spec_boolean("pinned", NULL, NULL, FALSE, flags);
	g_object_class_install_properties(object, PROPS, properties);
}

static void twin_note_init(TwinNote *note)
{
	(void)note;
}

// The position, among the notes that are not pinned and were not added, of the
// note `id`, which is not pinned.
static guint rank_of(guint id)
{
	guint below = COUNT - 1 - id;

	return below / PIN_EVERY * (PIN_EVERY - 1) + below % PIN_EVERY;
}

static guint id_at(TwinLibrary *library, guint position)
{
	guint rank;

	if (position < PINNED)
		return (PINNED - position) * PIN_EVERY;
	rank = position - PINNED;
	if (rank < library->added->len)
		return g_array_index(library->added, guint, library->added->len - 1 - rank);
	rank -= library->added->len;
	return COUNT - 1 - rank / (PIN_EVERY - 1) * PIN_EVERY - rank % (PIN_EVERY - 1);
}

static GType get_item_type(GListModel *model)
{
	(void)model;
	return TWIN_TYPE_NOTE;
}

static guint get_n_items(GListModel *model)
{
	return COUNT + TWIN_LIBRARY(model)->added->len;
}

static gpointer get_item(GListModel *model, guint position)
{
	TwinLibrary *library = TWIN_LIBRARY(model);
	TwinNote *note;
	guint id;

	if (position >= get_n_items(model))
		return NULL;
	id = id_at(library, position);
	note = g_hash_table_lookup(library->live, GUINT_TO_POINTER(id));
	if (note)
		return g_object_ref(note);
	note = g_object_new(TWIN_TYPE_NOTE, NULL);
	note->library = library;
	note->id = id;
	g_hash_table_insert(library->live, GUINT_TO_POINTER(id), note);
	return note;
}

static void twin_library_list_model_init(GListModelInterface *iface)
{
	iface->get_item_type = get_item_type;
	iface->get_n_items = get_n_items;
	iface->get_item = get_item;
}

static void get_section(GtkSectionModel *model, guint position, guint *start, guint *end)
{
	TwinLibrary *library = TWIN_LIBRARY(model);
	guint added = library->added->len;
	guint items = COUNT + added;
	guint day, first, last;

	if (position >= items) {
		*start = items;
		*end = G_MAXUINT;
	} else if (position < PINNED) {
		*start = 0;
		*end = PINNED;
	} else if (position < PINNED + added) {
		// New notes are of the day the twin runs, after every other's.
		*start = PINNED;
		*end = PINNED + added;
	} else {
		day = id_at(library, position) / DAY_IDS;
		first = MAX(day * DAY_IDS, 1);
		last = MIN(day * DAY_IDS + DAY_IDS - 1, COUNT - 1);
		if (first % PIN_EVERY == 0)
			first++;
		if (last % PIN_EVERY == 0)
			last--;
		*start = PINNED + added + rank_of(last);
		*end = PINNED + added + rank_of(first) + 1;
	}
}

static void twin_library_section_model_init(GtkSectionModelInterface *iface)
{
	iface->get_section = get_section;
}

static void twin_library_finalize(GObject *object)
{
	TwinLibrary *library = TWIN_LIBRARY(object);

	g_hash_table_unref(library->records);
	g_hash_table_unref(library->live);
	g_array_unref(library->added);
	G_OBJECT_CLASS(twin_library_parent_class)->finalize(object);
}

static void twin_library_class_init(TwinLibraryClass *class)
{
	G_OBJECT_CLASS(class)->finalize = twin_library_finalize;
}

static void twin_library_init(TwinLibrary *library)
{
	library->records = g_hash_table_new_full(NULL, NULL, NULL, record_free);
	library->live = g_hash_table_new(NULL, NULL);
	library->added = g_array_new(FALSE, FALSE, sizeof(guint));
}

TwinLibrary *twin_library_new(void)
{
	return g_object_new(TWIN_TYPE_LIBRARY, NULL);
}

guint twin_library_add(TwinLibrary *library)
{
	guint id = COUNT + library->added->len + 1;
	Record *record = record_of(library, id);

	g_free(record->title);
	record->title = g_strdup("");
	record->changed = g_get_real_time() / G_USEC_PER_SEC;
	record->pinned = FALSE;
	g_array_append_val(library->added, id);
	g_list_model_items_changed(G_LIST_MODEL(library), PINNED, 0, 1);
	return PINNED;
}

char *twin_library_heading(TwinLibrary *library, guint position)
{
	if (position < PINNED)
		return g_strdup("Pinned");
	return day_text(changed_of(library, id_at(library, position)), "%b %-d, %Y");
}
