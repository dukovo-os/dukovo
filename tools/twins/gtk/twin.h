// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What the four apps of twin-gtk share: their windows and the lines they
// write to standard output, which whatever drives them reads.

#pragma once

#include <gtk/gtk.h>

// The size of every window's content, in points.
#define TWIN_WIDTH 800
#define TWIN_HEIGHT 600

// A new window of `app` with a header bar titled `title`, whose content is
// `content`, TWIN_WIDTH by TWIN_HEIGHT.
GtkWindow *twin_window(GtkApplication *app, const char *title, GtkWidget *content);

// Calls `places` once `window` has laid its content out and painted it, then
// writes that the window is ready. Windows are numbered from 1 in the order
// they are given here.
typedef void (*TwinPlaces)(GtkWindow *window, gpointer data);
void twin_show(GtkWindow *window, TwinPlaces places, gpointer data);

// Writes where `name` is: the point (`x`, `y`) of `widget`, in the
// coordinates of the window's surface.
void twin_place_at(GtkWindow *window, const char *name, GtkWidget *widget, double x, double y);

// Writes where `name` is: the middle of `widget`.
void twin_place(GtkWindow *window, const char *name, GtkWidget *widget);

// Each opens the first window of its app.
void counter_activate(GtkApplication *app);
void notes_activate(GtkApplication *app);
void editor_activate(GtkApplication *app, const char *file);
void busy_activate(GtkApplication *app);
