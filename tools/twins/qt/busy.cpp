// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The busy page: a mark that goes 200 points and back, a turn each second, and
// a busy indicator beside it, over a list of 50 rows.

#include "twin.h"

#include <QHBoxLayout>
#include <QLabel>
#include <QListView>
#include <QProgressBar>
#include <QPropertyAnimation>
#include <QSequentialAnimationGroup>
#include <QStringListModel>
#include <QVBoxLayout>

namespace {

constexpr int Rows = 50;
constexpr int Mark = 80;
constexpr int Far = 200;

} // namespace

void showBusy()
{
    auto *window = new QMainWindow;
    auto *page = new QWidget;
    auto *column = new QVBoxLayout(page);
    auto *top = new QHBoxLayout;
    // The room the mark moves in: the mark is in no layout, so that moving it
    // lays nothing out.
    auto *room = new QWidget;
    auto *mark = new QLabel(QStringLiteral("Moving"), room);
    auto *spinner = new QProgressBar;
    auto *list = new QListView;
    auto *turns = new QSequentialAnimationGroup(mark);
    QStringList rows;

    mark->resize(Mark, mark->sizeHint().height());
    room->setFixedSize(Mark + Far, mark->height());
    for (int far : {Far, 0}) {
        auto *turn = new QPropertyAnimation(mark, "pos");
        turn->setDuration(1000);
        turn->setEasingCurve(QEasingCurve::InOutQuad);
        turn->setStartValue(QPoint(Far - far, 0));
        turn->setEndValue(QPoint(far, 0));
        turns->addAnimation(turn);
    }
    turns->setLoopCount(-1);
    spinner->setRange(0, 0);
    spinner->setTextVisible(false);
    spinner->setFixedWidth(Mark);

    for (int row = 0; row < Rows; ++row)
        rows.append(QStringLiteral("Row %1").arg(row));
    list->setModel(new QStringListModel(rows, list));
    list->setUniformItemSizes(true);
    list->setEditTriggers(QAbstractItemView::NoEditTriggers);

    top->setSpacing(7);
    top->addWidget(room);
    top->addWidget(spinner);
    top->addStretch();
    column->setContentsMargins(11, 11, 11, 11);
    column->setSpacing(7);
    column->addLayout(top);
    column->addWidget(list);

    window->setWindowTitle(QStringLiteral("Motion"));
    window->setCentralWidget(page);
    twinShow(window, [mark, turns] {
        twinPlace("mark", mark);
        turns->start();
    });
}
