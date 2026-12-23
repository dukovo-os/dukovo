// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// A million notes as a QAbstractListModel. The notes nobody changed are not
// stored, since their number says what they hold.
//
// The order is that of DukUI's Notes: the pinned notes (every thousandth),
// then the rest, newest first.

#pragma once

#include <QAbstractListModel>
#include <QDateTime>
#include <QHash>
#include <QList>

struct Note {
    QString title;
    QString text;
    QDateTime changed;
    bool pinned;
};

class Library : public QAbstractListModel {
public:
    // What the delegate and the windows read besides Qt::DisplayRole, which is
    // the title.
    enum Role { IdRole = Qt::UserRole, DateRole, PreviewRole, PinnedRole };

    using QAbstractListModel::QAbstractListModel;

    int rowCount(const QModelIndex &parent = {}) const override;
    QVariant data(const QModelIndex &index, int role) const override;

    // The note `id`, as it is now.
    Note note(quint32 id) const;
    void setTitle(const QModelIndex &index, const QString &title);
    void setText(const QModelIndex &index, const QString &text);
    void setPinned(const QModelIndex &index, bool pinned);

    // Makes an empty note, newer than every other, and returns its index.
    QModelIndex add();

    // What a section's header says above `row`: "Pinned", or the day.
    QString heading(int row) const;

private:
    quint32 idAt(int row) const;
    Note &stored(const QModelIndex &index);

    QHash<quint32, Note> changed;
    QList<quint32> added;
};
