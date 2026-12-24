// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The editor: a GtkTextView over a file, read whole and set in its buffer.

#include <string.h>

#include "twin.h"

static void places(GtkWindow *window, gpointer view)
{
	twin_place(window, "text", gtk_widget_get_parent(view));
}

void editor_activate(GtkApplication *app, const char *file)
{
	GtkWidget *view = gtk_text_view_new();
	GtkWidget *scrolled = gtk_scrolled_window_new();
	GtkTextBuffer *buffer = gtk_text_view_get_buffer(GTK_TEXT_VIEW(view));
	GtkTextIter start;
	GError *error = NULL;
	char *name = g_path_get_basename(file);
	char *text, *valid;
	gsize length;
	GtkWindow *window;

	gtk_text_view_set_wrap_mode(GTK_TEXT_VIEW(view), GTK_WRAP_WORD_CHAR);
	gtk_text_view_set_left_margin(GTK_TEXT_VIEW(view), 6);
	gtk_text_view_set_right_margin(GTK_TEXT_VIEW(view), 6);
	gtk_text_view_set_top_margin(GTK_TEXT_VIEW(view), 4);
	gtk_scrolled_window_set_child(GTK_SCROLLED_WINDOW(scrolled), view);
	window = twin_window(app, name, scrolled);

	if (g_file_get_contents(file, &text, &length, &error)) {
		// A text buffer takes only UTF-8.
		if (!g_utf8_validate(text, (gssize)length, NULL)) {
			valid = g_utf8_make_valid(text, (gssize)length);
			g_free(text);
			text = valid;
			length = strlen(text);
		}
		// The file's text is not something to undo.
		gtk_text_buffer_begin_irreversible_action(buffer);
		gtk_text_buffer_set_text(buffer, text, (int)length);
		gtk_text_buffer_end_irreversible_action(buffer);
		g_free(text);
		gtk_text_buffer_get_start_iter(buffer, &start);
		gtk_text_buffer_place_cursor(buffer, &start);
	} else {
		g_printerr("twin-gtk: %s\n", error->message);
		g_clear_error(&error);
	}
	g_free(name);
	gtk_widget_grab_focus(view);
	twin_show(window, places, view);
}
