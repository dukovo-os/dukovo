// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What the four apps of twin-qt share: their windows and the lines they write
// to standard output, which whatever drives them reads.

#pragma once

#include <QMainWindow>
#include <QString>

#include <functional>

// The size of every window's content, in points.
constexpr int TwinWidth = 800;
constexpr int TwinHeight = 600;

// Shows `window` at TwinWidth by TwinHeight. Once it has laid its content out
// and painted it, calls `places` and writes that the window is ready. Windows
// are numbered from 1 in the order they are given here.
void twinShow(QMainWindow *window, std::function<void()> places = {});

// Writes where `name` is: the point `at` of `widget`, or its middle, in the
// coordinates of the window's surface.
void twinPlace(const char *name, const QWidget *widget, QPoint at);
void twinPlace(const char *name, const QWidget *widget);

// Each opens the first window of its app.
void showCounter();
void showNotes();
void showEditor(const QString &file);
void showBusy();
