// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The counter: a count, a button that adds one and one that takes one away,
// and the two in a menu on the count.

#include "twin.h"

#include <QAction>
#include <QHBoxLayout>
#include <QLabel>
#include <QPushButton>
#include <QVBoxLayout>

#include <memory>

void showCounter()
{
    auto *window = new QMainWindow;
    auto *page = new QWidget;
    auto *column = new QVBoxLayout(page);
    auto *row = new QHBoxLayout;
    auto *label = new QLabel;
    auto *decrement = new QPushButton(QStringLiteral("Decrement"));
    auto *increment = new QPushButton(QStringLiteral("Increment"));
    auto count = std::make_shared<long>(0);

    auto step = [label, count](long by) {
        *count += by;
        label->setText(QStringLiteral("Count: %1").arg(*count));
    };
    step(0);
    QObject::connect(increment, &QPushButton::clicked, label, [step] { step(1); });
    QObject::connect(decrement, &QPushButton::clicked, label, [step] { step(-1); });
    for (QPushButton *button : {increment, decrement}) {
        auto *action = new QAction(button->text(), label);
        QObject::connect(action, &QAction::triggered, button, &QPushButton::click);
        label->addAction(action);
        button->setMinimumWidth(75);
    }
    label->setContextMenuPolicy(Qt::ActionsContextMenu);
    QFont heading = label->font();
    heading.setPointSizeF(heading.pointSizeF() * 16 / 13);
    label->setFont(heading);

    row->setSpacing(7);
    row->addWidget(decrement);
    row->addWidget(increment);
    row->addStretch();
    column->setContentsMargins(11, 11, 11, 11);
    column->setSpacing(7);
    column->addWidget(label);
    column->addLayout(row);
    column->addStretch();

    window->setWindowTitle(QStringLiteral("Counter"));
    window->setCentralWidget(page);
    twinShow(window, [decrement, increment] {
        twinPlace("decrement", decrement);
        twinPlace("increment", increment);
    });
}
