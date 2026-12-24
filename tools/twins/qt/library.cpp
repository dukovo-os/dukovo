// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

#include "library.h"

#include <QLocale>
#include <QTimeZone>

namespace {

constexpr int Count = 1000000;
constexpr int PinEvery = 1000;
constexpr int Pinned = Count / PinEvery;
// Seconds between one note's change and the next's.
constexpr qint64 Apart = 10;
// 2026-01-01T00:00:00Z, when the note before the first changed.
constexpr qint64 First = 1767225600;
// The characters of a note's text its row shows.
constexpr int Preview = 300;

QString english(const QDateTime &when, const char *format)
{
    return QLocale(QLocale::English, QLocale::UnitedStates)
        .toString(when.date(), QLatin1String(format));
}

} // namespace

int Library::rowCount(const QModelIndex &parent) const
{
    return parent.isValid() ? 0 : Count + int(added.size());
}

quint32 Library::idAt(int row) const
{
    if (row < Pinned)
        return quint32(Pinned - row) * PinEvery;
    int rank = row - Pinned;
    if (rank < added.size())
        return added.at(added.size() - 1 - rank);
    rank -= int(added.size());
    return Count - 1 - rank / (PinEvery - 1) * PinEvery - rank % (PinEvery - 1);
}

Note Library::note(quint32 id) const
{
    const auto found = changed.constFind(id);

    if (found != changed.constEnd())
        return *found;
    return {QStringLiteral("Note %1").arg(id), QString(),
            QDateTime::fromSecsSinceEpoch(First + Apart * id, QTimeZone::utc()),
            id % PinEvery == 0};
}

QVariant Library::data(const QModelIndex &index, int role) const
{
    if (!index.isValid())
        return {};
    const quint32 id = idAt(index.row());

    switch (role) {
    case Qt::DisplayRole: {
        const QString title = note(id).title;
        return title.trimmed().isEmpty() ? QStringLiteral("Untitled") : title;
    }
    case IdRole:
        return id;
    case DateRole:
        return english(note(id).changed, "M/d/yy");
    case PreviewRole:
        return note(id).text.left(Preview).replace(QLatin1Char('\n'), QLatin1Char(' '));
    case PinnedRole:
        return note(id).pinned;
    }
    return {};
}

Note &Library::stored(const QModelIndex &index)
{
    const quint32 id = idAt(index.row());
    auto found = changed.find(id);

    if (found == changed.end())
        found = changed.insert(id, note(id));
    return *found;
}

void Library::setTitle(const QModelIndex &index, const QString &title)
{
    stored(index).title = title;
    emit dataChanged(index, index, {Qt::DisplayRole});
}

void Library::setText(const QModelIndex &index, const QString &text)
{
    stored(index).text = text;
    emit dataChanged(index, index, {PreviewRole});
}

void Library::setPinned(const QModelIndex &index, bool pinned)
{
    stored(index).pinned = pinned;
    emit dataChanged(index, index, {PinnedRole});
}

QModelIndex Library::add()
{
    const quint32 id = Count + quint32(added.size()) + 1;

    beginInsertRows({}, Pinned, Pinned);
    added.append(id);
    changed.insert(id, {QString(), QString(), QDateTime::currentDateTimeUtc(), false});
    endInsertRows();
    return index(Pinned);
}

QString Library::heading(int row) const
{
    if (row < Pinned)
        return QStringLiteral("Pinned");
    return english(note(idAt(row)).changed, "MMM d, yyyy");
}
