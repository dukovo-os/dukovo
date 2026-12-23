// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The counter: a count, a button that adds one and one that takes one away,
// and the two in a menu on the count.

#include "twin.h"

typedef struct {
	GtkLabel *label;
	GtkWidget *decrement;
	GtkWidget *increment;
	GtkWidget *menu;
	long count;
} Counter;

static void show_count(Counter *counter)
{
	char *text = g_strdup_printf("Count: %ld", counter->count);

	gtk_label_set_text(counter->label, text);
	g_free(text);
}

static void step(GSimpleAction *action, GVariant *value, gpointer data)
{
	Counter *counter = data;

	(void)value;
	counter->count += g_str_equal(g_action_get_name(G_ACTION(action)), "increment") ? 1 : -1;
	show_count(counter);
}

static void menu_asked(GtkGestureClick *click, int presses, double x, double y, Counter *counter)
{
	GdkRectangle at = { (int)x, (int)y, 1, 1 };

	(void)click;
	(void)presses;
	gtk_popover_set_pointing_to(GTK_POPOVER(counter->menu), &at);
	gtk_popover_popup(GTK_POPOVER(counter->menu));
}

static void unparent_menu(GtkWidget *window, Counter *counter)
{
	(void)window;
	gtk_widget_unparent(counter->menu);
}

static void places(GtkWindow *window, gpointer data)
{
	Counter *counter = data;

	twin_place(window, "decrement", counter->decrement);
	twin_place(window, "increment", counter->increment);
}

static GtkWidget *count_button(const char *label, const char *action)
{
	GtkWidget *button = gtk_button_new_with_label(label);

	gtk_widget_set_size_request(button, 75, -1);
	gtk_actionable_set_action_name(GTK_ACTIONABLE(button), action);
	return button;
}

void counter_activate(GtkApplication *app)
{
	static const GActionEntry actions[] = {
		{ .name = "increment", .activate = step },
		{ .name = "decrement", .activate = step },
	};
	Counter *counter = g_new0(Counter, 1);
	GtkWidget *column = gtk_box_new(GTK_ORIENTATION_VERTICAL, 7);
	GtkWidget *row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 7);
	GtkWidget *label = gtk_label_new(NULL);
	GMenu *entries = g_menu_new();
	GtkGesture *click = gtk_gesture_click_new();
	GtkWindow *window;

	counter->label = GTK_LABEL(label);
	show_count(counter);
	gtk_widget_add_css_class(label, "title-3");
	gtk_widget_set_halign(label, GTK_ALIGN_START);
	counter->decrement = count_button("Decrement", "win.decrement");
	counter->increment = count_button("Increment", "win.increment");
	gtk_box_append(GTK_BOX(row), counter->decrement);
	gtk_box_append(GTK_BOX(row), counter->increment);
	gtk_box_append(GTK_BOX(column), label);
	gtk_box_append(GTK_BOX(column), row);
	gtk_widget_set_margin_top(column, 11);
	gtk_widget_set_margin_start(column, 11);
	gtk_widget_set_margin_end(column, 11);
	gtk_widget_set_margin_bottom(column, 11);

	g_menu_append(entries, "Increment", "win.increment");
	g_menu_append(entries, "Decrement", "win.decrement");
	counter->menu = gtk_popover_menu_new_from_model(G_MENU_MODEL(entries));
	g_object_unref(entries);
	gtk_popover_set_has_arrow(GTK_POPOVER(counter->menu), FALSE);
	gtk_widget_set_parent(counter->menu, label);
	gtk_gesture_single_set_button(GTK_GESTURE_SINGLE(click), GDK_BUTTON_SECONDARY);
	g_signal_connect(click, "pressed", G_CALLBACK(menu_asked), counter);
	gtk_widget_add_controller(label, GTK_EVENT_CONTROLLER(click));

	window = twin_window(app, "Counter", column);
	g_action_map_add_action_entries(G_ACTION_MAP(window), actions, G_N_ELEMENTS(actions),
					counter);
	g_signal_connect(window, "unrealize", G_CALLBACK(unparent_menu), counter);
	g_object_set_data_full(G_OBJECT(window), "counter", counter, g_free);
	twin_show(window, places, counter);
}
