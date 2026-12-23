// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The busy page: a mark that goes 200 points and back, a turn each second, and
// a spinner beside it, over a list of 50 rows. The mark moves by a CSS
// transition of its transform, which redraws it without a new layout.

#include "twin.h"

#define ROWS 50

static gboolean turn(gpointer mark)
{
	if (gtk_widget_has_css_class(mark, "far"))
		gtk_widget_remove_css_class(mark, "far");
	else
		gtk_widget_add_css_class(mark, "far");
	return G_SOURCE_CONTINUE;
}

static void set_up_row(GtkSignalListItemFactory *factory, GtkListItem *item)
{
	GtkWidget *label = gtk_label_new(NULL);

	(void)factory;
	gtk_label_set_xalign(GTK_LABEL(label), 0);
	gtk_list_item_set_child(item, label);
}

static void bind_row(GtkSignalListItemFactory *factory, GtkListItem *item)
{
	GtkStringObject *row = gtk_list_item_get_item(item);

	(void)factory;
	gtk_label_set_text(GTK_LABEL(gtk_list_item_get_child(item)),
			   gtk_string_object_get_string(row));
}

static void places(GtkWindow *window, gpointer mark)
{
	twin_place(window, "mark", mark);
	g_timeout_add_seconds(1, turn, mark);
	turn(mark);
}

void busy_activate(GtkApplication *app)
{
	GtkWidget *column = gtk_box_new(GTK_ORIENTATION_VERTICAL, 7);
	GtkWidget *top = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 7);
	GtkWidget *mark = gtk_label_new("Moving");
	GtkWidget *spinner = gtk_spinner_new();
	GtkStringList *rows = gtk_string_list_new(NULL);
	GtkListItemFactory *factory = gtk_signal_list_item_factory_new();
	GtkWidget *list, *scrolled;

	for (int i = 0; i < ROWS; i++)
		gtk_string_list_take(rows, g_strdup_printf("Row %d", i));
	g_signal_connect(factory, "setup", G_CALLBACK(set_up_row), NULL);
	g_signal_connect(factory, "bind", G_CALLBACK(bind_row), NULL);
	list = gtk_list_view_new(GTK_SELECTION_MODEL(gtk_no_selection_new(G_LIST_MODEL(rows))),
				 factory);
	scrolled = gtk_scrolled_window_new();
	gtk_scrolled_window_set_child(GTK_SCROLLED_WINDOW(scrolled), list);
	gtk_widget_set_vexpand(scrolled, TRUE);

	gtk_widget_add_css_class(mark, "mark");
	gtk_widget_set_size_request(mark, 80, -1);
	gtk_spinner_start(GTK_SPINNER(spinner));
	gtk_box_append(GTK_BOX(top), mark);
	// The room the mark moves in, with the spinner after it.
	gtk_widget_set_margin_start(spinner, 200);
	gtk_box_append(GTK_BOX(top), spinner);
	gtk_box_append(GTK_BOX(column), top);
	gtk_box_append(GTK_BOX(column), scrolled);
	gtk_widget_set_margin_top(column, 11);
	gtk_widget_set_margin_start(column, 11);
	gtk_widget_set_margin_end(column, 11);
	gtk_widget_set_margin_bottom(column, 11);

	twin_show(twin_window(app, "Motion", column), places, mark);
}
