// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// twin-qt: the counter, Notes, the editor and a busy page in Qt 6 Widgets,
// started as `twin-qt APP [FILE]`.

#include "twin.h"

#include <QApplication>
#include <QEvent>
#include <QTimer>
#include <QWindow>

#include <cstdio>

namespace {

// Reports a window as ready once its first paint has been dealt with.
class Ready : public QObject {
public:
    Ready(QMainWindow *window, int number, std::function<void()> places)
        : QObject(window), window(window), number(number), places(std::move(places))
    {
        window->setProperty("number", number);
        window->installEventFilter(this);
    }

    bool eventFilter(QObject *, QEvent *event) override
    {
        if (event->type() == QEvent::Paint) {
            window->removeEventFilter(this);
            QTimer::singleShot(0, this, [this] {
                if (places)
                    places();
                std::printf("TWIN ready %d\n", number);
                std::fflush(stdout);
            });
        }
        return false;
    }

private:
    QMainWindow *window;
    int number;
    std::function<void()> places;
};

} // namespace

void twinShow(QMainWindow *window, std::function<void()> places)
{
    static int windows;

    new Ready(window, ++windows, std::move(places));
    window->resize(TwinWidth, TwinHeight);
    window->show();
}

void twinPlace(const char *name, const QWidget *widget, QPoint at)
{
    const QWidget *window = widget->window();
    // A frame Qt draws itself is part of the surface; the window server's is
    // not, and then the margins are zero.
    const QMargins frame = window->windowHandle()->frameMargins();
    const QPoint point = widget->mapTo(window, at) + QPoint(frame.left(), frame.top());

    std::printf("TWIN place %d %s %d %d\n", window->property("number").toInt(), name, point.x(),
                point.y());
}

void twinPlace(const char *name, const QWidget *widget)
{
    twinPlace(name, widget, widget->rect().center());
}

int main(int argc, char **argv)
{
    QApplication app(argc, argv);
    const QStringList args = app.arguments();
    const QString which = args.value(1);

    QApplication::setCursorFlashTime(0);
    if (which == QLatin1String("counter")) {
        showCounter();
    } else if (which == QLatin1String("notes")) {
        showNotes();
    } else if (which == QLatin1String("editor") && args.size() > 2) {
        showEditor(args.at(2));
    } else if (which == QLatin1String("busy")) {
        showBusy();
    } else {
        std::fputs("usage: twin-qt counter|notes|busy, or twin-qt editor FILE\n", stderr);
        return 2;
    }
    return app.exec();
}
