// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// twin-gtk: the counter, Notes, the editor and a busy page in GTK 4, started
// as `twin-gtk APP [FILE]`.

#include <stdio.h>
#include <string.h>

#include "twin.h"

typedef struct {
	const char *app;
	const char *file;
} Launch;

typedef struct {
	TwinPlaces places;
	gpointer data;
	int number;
} Pending;

static const char STYLE[] =
	/* Fields and buttons are 24 points tall, as the layout they share has
	 * them. */
	"searchentry, entry, button { min-height: 22px; }"
	"menubar > item { min-height: 16px; padding-top: 4px; padding-bottom: 4px; }"
	".note-row { min-height: 65px; }"
	"listview.notes > row { padding: 0; }"
	"listview.notes > header { padding: 0; min-height: 19px; }"
	".mark { transition: transform 1s ease-in-out; }"
	".mark.far { transform: translateX(200px); }";

GtkWindow *twin_window(GtkApplication *app, const char *title, GtkWidget *content)
{
	GtkWidget *window = gtk_application_window_new(app);
	GtkWidget *header = gtk_header_bar_new();
	int bar;

	gtk_window_set_title(GTK_WINDOW(window), title);
	gtk_window_set_titlebar(GTK_WINDOW(window), header);
	gtk_window_set_child(GTK_WINDOW(window), content);
	// The default size counts the header bar, not the shadow around the
	// window.
	gtk_widget_measure(header, GTK_ORIENTATION_VERTICAL, TWIN_WIDTH, NULL, &bar, NULL, NULL);
	gtk_window_set_default_size(GTK_WINDOW(window), TWIN_WIDTH, TWIN_HEIGHT + bar);
	return GTK_WINDOW(window);
}

void twin_place_at(GtkWindow *window, const char *name, GtkWidget *widget, double x, double y)
{
	graphene_point_t in_widget = GRAPHENE_POINT_INIT((float)x, (float)y);
	graphene_point_t in_window;
	double surface_x, surface_y;

	if (!gtk_widget_compute_point(widget, GTK_WIDGET(window), &in_widget, &in_window)) {
		g_printerr("twin-gtk: %s is not in its window\n", name);
		return;
	}
	gtk_native_get_surface_transform(GTK_NATIVE(window), &surface_x, &surface_y);
	printf("TWIN place %d %s %.0f %.0f\n",
	       GPOINTER_TO_INT(g_object_get_data(G_OBJECT(window), "number")), name,
	       in_window.x + surface_x, in_window.y + surface_y);
}

void twin_place(GtkWindow *window, const char *name, GtkWidget *widget)
{
	twin_place_at(window, name, widget, gtk_widget_get_width(widget) / 2.0,
		      gtk_widget_get_height(widget) / 2.0);
}

static void painted(GdkFrameClock *clock, GtkWindow *window)
{
	Pending *pending = g_object_get_data(G_OBJECT(window), "pending");

	g_signal_handlers_disconnect_by_func(clock, painted, window);
	if (pending->places)
		pending->places(window, pending->data);
	printf("TWIN ready %d\n", pending->number);
	fflush(stdout);
}

static void realized(GtkWindow *window)
{
	GdkFrameClock *clock = gtk_widget_get_frame_clock(GTK_WIDGET(window));

	g_signal_connect(clock, "after-paint", G_CALLBACK(painted), window);
}

void twin_show(GtkWindow *window, TwinPlaces places, gpointer data)
{
	static int windows;
	Pending *pending = g_new(Pending, 1);

	*pending = (Pending){ places, data, ++windows };
	g_object_set_data_full(G_OBJECT(window), "pending", pending, g_free);
	g_object_set_data(G_OBJECT(window), "number", GINT_TO_POINTER(pending->number));
	g_signal_connect_after(window, "realize", G_CALLBACK(realized), NULL);
	gtk_window_present(window);
}

static void startup(GtkApplication *app)
{
	GtkCssProvider *style = gtk_css_provider_new();

	(void)app;
	gtk_css_provider_load_from_string(style, STYLE);
	gtk_style_context_add_provider_for_display(gdk_display_get_default(),
						   GTK_STYLE_PROVIDER(style),
						   GTK_STYLE_PROVIDER_PRIORITY_APPLICATION);
	g_object_unref(style);
	g_object_set(gtk_settings_get_default(), "gtk-cursor-blink", FALSE, NULL);
}

static void activate(GtkApplication *app, const Launch *launch)
{
	if (strcmp(launch->app, "counter") == 0)
		counter_activate(app);
	else if (strcmp(launch->app, "notes") == 0)
		notes_activate(app);
	else if (strcmp(launch->app, "editor") == 0)
		editor_activate(app, launch->file);
	else
		busy_activate(app);
}

int main(int argc, char **argv)
{
	Launch launch = { argc > 1 ? argv[1] : "", argc > 2 ? argv[2] : NULL };
	GtkApplication *app;
	int status;

	if (strcmp(launch.app, "counter") != 0 && strcmp(launch.app, "notes") != 0 &&
	    strcmp(launch.app, "busy") != 0 &&
	    !(strcmp(launch.app, "editor") == 0 && launch.file)) {
		g_printerr("usage: twin-gtk counter|notes|busy, or twin-gtk editor FILE\n");
		return 2;
	}
	// Non-unique, so that no session bus is asked whether one runs already.
	app = gtk_application_new("org.dukovo.twin.gtk", G_APPLICATION_NON_UNIQUE);
	g_signal_connect(app, "startup", G_CALLBACK(startup), NULL);
	g_signal_connect(app, "activate", G_CALLBACK(activate), &launch);
	// The arguments are the twin's own, not GApplication's.
	status = g_application_run(G_APPLICATION(app), 1, argv);
	g_object_unref(app);
	return status;
}
