// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// Notes: a million of them in a GtkListView with section headers, a search
// field above it, and the selected note's title and text beside it. Every
// window shares one library, and binds its rows and fields to a note's
// properties, so what is typed in one shows in all.

#include "library.h"
#include "twin.h"

typedef struct {
	TwinLibrary *library;
	GtkListView *list;
	GtkSingleSelection *selection;
	GtkWidget *list_scroll;
	GtkWidget *search;
	GtkStack *detail;
	GtkWidget *title;
	GtkWidget *pinned;
	GtkTextBuffer *text;
	// Binds the fields to the note that is open.
	GBindingGroup *open;
} Notes;

typedef struct {
	GtkWidget *pin;
	GtkWidget *title;
	GtkWidget *date;
	GtkWidget *preview;
	GBinding *bindings[4];
} Row;

static const char *shown_title(const char *title)
{
	char *stripped = g_strstrip(g_strdup(title));
	const char *shown = *stripped ? title : "Untitled";

	g_free(stripped);
	return shown;
}

static gboolean title_or_untitled(GBinding *binding, const GValue *from, GValue *to, gpointer data)
{
	(void)binding;
	(void)data;
	g_value_set_string(to, shown_title(g_value_get_string(from)));
	return TRUE;
}

static gboolean window_title(GBinding *binding, const GValue *from, GValue *to, gpointer data)
{
	const char *title = shown_title(g_value_get_string(from));

	(void)binding;
	(void)data;
	g_value_take_string(to, g_strdup_printf("%s - Notes", title));
	return TRUE;
}

static gboolean preview_of(GBinding *binding, const GValue *from, GValue *to, gpointer data)
{
	const char *text = g_value_get_string(from);

	(void)binding;
	(void)data;
	if (g_utf8_strlen(text, -1) > 300)
		g_value_take_string(to, g_utf8_substring(text, 0, 300));
	else
		g_value_set_string(to, text);
	return TRUE;
}

static GtkWidget *row_label(const char *style)
{
	GtkWidget *label = gtk_label_new(NULL);

	gtk_label_set_xalign(GTK_LABEL(label), 0);
	gtk_label_set_single_line_mode(GTK_LABEL(label), TRUE);
	gtk_label_set_ellipsize(GTK_LABEL(label), PANGO_ELLIPSIZE_END);
	if (style) {
		gtk_widget_add_css_class(label, style);
		gtk_widget_add_css_class(label, "dim-label");
	}
	return label;
}

static void set_up_row(GtkSignalListItemFactory *factory, GtkListItem *item)
{
	GtkWidget *box = gtk_box_new(GTK_ORIENTATION_VERTICAL, 7);
	GtkWidget *heading = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 7);
	Row *row = g_new0(Row, 1);

	(void)factory;
	row->pin = gtk_image_new_from_icon_name("view-pin-symbolic");
	row->title = row_label(NULL);
	row->date = row_label("caption");
	row->preview = row_label("caption");
	gtk_widget_set_hexpand(row->title, TRUE);
	gtk_box_append(GTK_BOX(heading), row->pin);
	gtk_box_append(GTK_BOX(heading), row->title);
	gtk_box_append(GTK_BOX(box), heading);
	gtk_box_append(GTK_BOX(box), row->date);
	gtk_box_append(GTK_BOX(box), row->preview);
	gtk_widget_add_css_class(box, "note-row");
	gtk_list_item_set_child(item, box);
	g_object_set_data_full(G_OBJECT(item), "row", row, g_free);
}

static void bind_row(GtkSignalListItemFactory *factory, GtkListItem *item)
{
	TwinNote *note = gtk_list_item_get_item(item);
	Row *row = g_object_get_data(G_OBJECT(item), "row");

	(void)factory;
	row->bindings[0] = g_object_bind_property(note, "pinned", row->pin, "visible",
						  G_BINDING_SYNC_CREATE);
	row->bindings[1] = g_object_bind_property_full(note, "title", row->title, "label",
						       G_BINDING_SYNC_CREATE, title_or_untitled,
						       NULL, NULL, NULL);
	row->bindings[2] = g_object_bind_property(note, "date", row->date, "label",
						  G_BINDING_SYNC_CREATE);
	row->bindings[3] = g_object_bind_property_full(note, "text", row->preview, "label",
						       G_BINDING_SYNC_CREATE, preview_of, NULL,
						       NULL, NULL);
}

static void unbind_row(GtkSignalListItemFactory *factory, GtkListItem *item)
{
	Row *row = g_object_get_data(G_OBJECT(item), "row");

	(void)factory;
	for (guint i = 0; i < G_N_ELEMENTS(row->bindings); i++)
		g_clear_pointer(&row->bindings[i], g_binding_unbind);
}

static void set_up_header(GtkSignalListItemFactory *factory, GtkListHeader *header)
{
	GtkWidget *label = gtk_label_new(NULL);

	(void)factory;
	gtk_label_set_xalign(GTK_LABEL(label), 0);
	gtk_list_header_set_child(header, label);
}

static void bind_header(GtkSignalListItemFactory *factory, GtkListHeader *header, Notes *notes)
{
	char *heading = twin_library_heading(notes->library, gtk_list_header_get_start(header));

	(void)factory;
	gtk_label_set_text(GTK_LABEL(gtk_list_header_get_child(header)), heading);
	g_free(heading);
}

static void open_selected(Notes *notes)
{
	TwinNote *note = gtk_single_selection_get_selected_item(notes->selection);

	gtk_stack_set_visible_child_name(notes->detail, note ? "note" : "none");
	// Another note's text is not something to undo.
	gtk_text_buffer_begin_irreversible_action(notes->text);
	g_binding_group_set_source(notes->open, note);
	gtk_text_buffer_end_irreversible_action(notes->text);
}

static void new_note(GSimpleAction *action, GVariant *value, gpointer data)
{
	Notes *notes = data;
	guint position = twin_library_add(notes->library);

	(void)action;
	(void)value;
	gtk_single_selection_set_selected(notes->selection, position);
	// The row below the new note is asked for, since GTK 4.14 leaves a
	// section header's height out of where it scrolls to.
	gtk_list_view_scroll_to(notes->list, position + 1, GTK_LIST_SCROLL_NONE, NULL);
	gtk_widget_grab_focus(notes->title);
}

static void open_window(GtkApplication *app, TwinLibrary *library);

static void new_window(GSimpleAction *action, GVariant *value, gpointer app)
{
	TwinLibrary *library = g_object_get_data(G_OBJECT(app), "library");

	(void)action;
	(void)value;
	open_window(app, library);
}

static void places(GtkWindow *window, gpointer data)
{
	Notes *notes = data;
	GtkWidget *stack = GTK_WIDGET(notes->detail);
	int check, height;

	// The list opens with its first row at the top, which puts the first
	// section's header above what shows.
	gtk_adjustment_set_value(
		gtk_scrolled_window_get_vadjustment(GTK_SCROLLED_WINDOW(notes->list_scroll)), 0);
	twin_place(window, "list", notes->list_scroll);
	// The title's field is not shown until a note is open: it will be at the
	// top of the pane beside the check box, inside a margin of 11.
	gtk_widget_measure(notes->pinned, GTK_ORIENTATION_HORIZONTAL, -1, NULL, &check, NULL,
			   NULL);
	gtk_widget_measure(notes->title, GTK_ORIENTATION_VERTICAL, -1, NULL, &height, NULL, NULL);
	twin_place_at(window, "title", stack,
		      11 + (gtk_widget_get_width(stack) - 22 - 7 - check) / 2.0,
		      11 + height / 2.0);
}

static GtkWidget *list_pane(Notes *notes)
{
	GtkListItemFactory *rows = gtk_signal_list_item_factory_new();
	GtkListItemFactory *headers = gtk_signal_list_item_factory_new();
	GtkWidget *pane = gtk_box_new(GTK_ORIENTATION_VERTICAL, 7);
	GtkWidget *list;

	g_signal_connect(rows, "setup", G_CALLBACK(set_up_row), NULL);
	g_signal_connect(rows, "bind", G_CALLBACK(bind_row), NULL);
	g_signal_connect(rows, "unbind", G_CALLBACK(unbind_row), NULL);
	g_signal_connect(headers, "setup", G_CALLBACK(set_up_header), NULL);
	g_signal_connect(headers, "bind", G_CALLBACK(bind_header), notes);

	notes->selection = gtk_single_selection_new(G_LIST_MODEL(g_object_ref(notes->library)));
	gtk_single_selection_set_autoselect(notes->selection, FALSE);
	gtk_single_selection_set_can_unselect(notes->selection, TRUE);
	gtk_single_selection_set_selected(notes->selection, GTK_INVALID_LIST_POSITION);
	list = gtk_list_view_new(GTK_SELECTION_MODEL(notes->selection), rows);
	gtk_list_view_set_header_factory(GTK_LIST_VIEW(list), headers);
	g_object_unref(headers);
	gtk_widget_add_css_class(list, "notes");
	notes->list = GTK_LIST_VIEW(list);
	g_signal_connect_swapped(notes->selection, "notify::selected-item",
				 G_CALLBACK(open_selected), notes);

	notes->search = gtk_search_entry_new();
	gtk_search_entry_set_key_capture_widget(GTK_SEARCH_ENTRY(notes->search), NULL);
	g_object_set(notes->search, "placeholder-text", "Search notes", NULL);
	notes->list_scroll = gtk_scrolled_window_new();
	gtk_scrolled_window_set_child(GTK_SCROLLED_WINDOW(notes->list_scroll), list);
	gtk_widget_set_vexpand(notes->list_scroll, TRUE);
	gtk_box_append(GTK_BOX(pane), notes->search);
	gtk_box_append(GTK_BOX(pane), notes->list_scroll);
	gtk_widget_set_size_request(pane, 220, -1);
	return pane;
}

static GtkWidget *detail_pane(Notes *notes)
{
	GtkWidget *stack = gtk_stack_new();
	GtkWidget *note = gtk_box_new(GTK_ORIENTATION_VERTICAL, 7);
	GtkWidget *top = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 7);
	GtkWidget *scrolled = gtk_scrolled_window_new();
	GtkWidget *view = gtk_text_view_new();
	GtkWidget *none = gtk_label_new("Pick a note, or make a new one");

	notes->detail = GTK_STACK(stack);
	notes->title = gtk_entry_new();
	gtk_entry_set_placeholder_text(GTK_ENTRY(notes->title), "Untitled");
	gtk_widget_set_hexpand(notes->title, TRUE);
	notes->pinned = gtk_check_button_new_with_label("Pinned");
	notes->text = gtk_text_view_get_buffer(GTK_TEXT_VIEW(view));
	gtk_text_view_set_wrap_mode(GTK_TEXT_VIEW(view), GTK_WRAP_WORD_CHAR);
	gtk_text_view_set_left_margin(GTK_TEXT_VIEW(view), 6);
	gtk_text_view_set_top_margin(GTK_TEXT_VIEW(view), 4);
	gtk_scrolled_window_set_child(GTK_SCROLLED_WINDOW(scrolled), view);
	gtk_scrolled_window_set_has_frame(GTK_SCROLLED_WINDOW(scrolled), TRUE);
	gtk_widget_set_vexpand(scrolled, TRUE);
	gtk_box_append(GTK_BOX(top), notes->title);
	gtk_box_append(GTK_BOX(top), notes->pinned);
	gtk_box_append(GTK_BOX(note), top);
	gtk_box_append(GTK_BOX(note), scrolled);
	gtk_widget_set_margin_top(note, 11);
	gtk_widget_set_margin_bottom(note, 11);
	gtk_widget_set_margin_start(note, 11);
	gtk_widget_set_margin_end(note, 11);
	gtk_label_set_wrap(GTK_LABEL(none), TRUE);
	gtk_widget_add_css_class(none, "dim-label");
	gtk_stack_add_named(notes->detail, none, "none");
	gtk_stack_add_named(notes->detail, note, "note");
	return stack;
}

static void notes_free(gpointer data)
{
	Notes *notes = data;

	g_object_unref(notes->open);
	g_free(notes);
}

static void open_window(GtkApplication *app, TwinLibrary *library)
{
	Notes *notes = g_new0(Notes, 1);
	GtkWidget *panes = gtk_paned_new(GTK_ORIENTATION_HORIZONTAL);
	GActionEntry actions[] = { { .name = "new", .activate = new_note } };
	GBindingFlags both = G_BINDING_BIDIRECTIONAL | G_BINDING_SYNC_CREATE;
	GtkWindow *window;

	notes->library = library;
	notes->open = g_binding_group_new();
	gtk_paned_set_start_child(GTK_PANED(panes), list_pane(notes));
	gtk_paned_set_end_child(GTK_PANED(panes), detail_pane(notes));
	g_binding_group_bind(notes->open, "title", notes->title, "text", both);
	g_binding_group_bind(notes->open, "pinned", notes->pinned, "active", both);
	g_binding_group_bind(notes->open, "text", notes->text, "text", both);
	gtk_paned_set_shrink_start_child(GTK_PANED(panes), FALSE);
	gtk_paned_set_shrink_end_child(GTK_PANED(panes), FALSE);
	gtk_paned_set_position(GTK_PANED(panes), (TWIN_WIDTH - 1) / 2);
	gtk_widget_set_margin_top(panes, 7);
	gtk_widget_set_vexpand(panes, TRUE);

	window = twin_window(app, "Notes", panes);
	g_binding_group_bind_full(notes->open, "title", window, "title", G_BINDING_SYNC_CREATE,
				  window_title, NULL, NULL, NULL);
	gtk_application_window_set_show_menubar(GTK_APPLICATION_WINDOW(window), TRUE);
	g_action_map_add_action_entries(G_ACTION_MAP(window), actions, G_N_ELEMENTS(actions),
					notes);
	g_object_set_data_full(G_OBJECT(window), "notes", notes, notes_free);
	twin_show(window, places, notes);
}

static GMenu *menu_of(const char *const *entries)
{
	GMenu *menu = g_menu_new();

	for (; entries[0]; entries += 2)
		g_menu_append(menu, entries[0], entries[1]);
	return menu;
}

static void set_menubar(GtkApplication *app)
{
	static const char *const file[] = { "New Note", "win.new", "New Window", "app.new-window",
					    "Close", "window.close", NULL };
	static const char *const edit[] = { "Cut", "clipboard.cut", "Copy", "clipboard.copy",
					    "Paste", "clipboard.paste", NULL };
	static const char *const note[] = { "New Note", "win.new", NULL };
	static const char *const help[] = { "About Notes", "app.about", NULL };
	static const struct {
		const char *name;
		const char *const *entries;
	} menus[] = { { "File", file }, { "Edit", edit }, { "Note", note }, { "Help", help } };
	GMenu *bar = g_menu_new();

	for (guint i = 0; i < G_N_ELEMENTS(menus); i++) {
		GMenu *menu = menu_of(menus[i].entries);

		g_menu_append_submenu(bar, menus[i].name, G_MENU_MODEL(menu));
		g_object_unref(menu);
	}
	gtk_application_set_menubar(app, G_MENU_MODEL(bar));
	g_object_unref(bar);
}

void notes_activate(GtkApplication *app)
{
	static const GActionEntry actions[] = { { .name = "new-window", .activate = new_window } };
	static const char *const new_keys[] = { "<Control>n", NULL };
	static const char *const window_keys[] = { "<Control><Shift>n", NULL };
	TwinLibrary *library = twin_library_new();

	g_object_set_data_full(G_OBJECT(app), "library", library, g_object_unref);
	g_action_map_add_action_entries(G_ACTION_MAP(app), actions, G_N_ELEMENTS(actions), app);
	gtk_application_set_accels_for_action(app, "win.new", new_keys);
	gtk_application_set_accels_for_action(app, "app.new-window", window_keys);
	set_menubar(app);
	open_window(app, library);
}
