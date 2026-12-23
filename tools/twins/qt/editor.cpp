// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The editor: a QPlainTextEdit over a file, read whole and set in it.

#include "twin.h"

#include <QFile>
#include <QFileInfo>
#include <QPlainTextEdit>

#include <cstdio>

void showEditor(const QString &path)
{
    auto *window = new QMainWindow;
    auto *editor = new QPlainTextEdit;
    QFile file(path);

    if (file.open(QIODevice::ReadOnly)) {
        // The file's text is not something to undo.
        editor->setUndoRedoEnabled(false);
        editor->setPlainText(QString::fromUtf8(file.readAll()));
        editor->setUndoRedoEnabled(true);
    } else {
        std::fprintf(stderr, "twin-qt: %s: %s\n", qPrintable(path),
                     qPrintable(file.errorString()));
    }
    window->setWindowTitle(QFileInfo(path).fileName());
    window->setCentralWidget(editor);
    editor->setFocus();
    twinShow(window, [editor] { twinPlace("text", editor); });
}
