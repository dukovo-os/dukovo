// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// Notes: a million of them in a QTableView of one column, a search field above
// it, and the selected note's title and text beside it. Every window shares one
// model, so what is typed in one shows in all. The table is Qt's view for this
// many rows of one height: a QListView lays out every row again at each change
// of any.

#include "library.h"
#include "twin.h"

#include <QApplication>
#include <QAction>
#include <QCheckBox>
#include <QHBoxLayout>
#include <QHeaderView>
#include <QLabel>
#include <QLineEdit>
#include <QMenuBar>
#include <QPainter>
#include <QPersistentModelIndex>
#include <QPlainTextEdit>
#include <QScrollBar>
#include <QSignalBlocker>
#include <QSplitter>
#include <QStackedWidget>
#include <QStyledItemDelegate>
#include <QTableView>
#include <QVBoxLayout>

namespace {

constexpr int RowHeight = 65;
constexpr int Gap = 7;
constexpr int Margin = 11;
constexpr int PinSide = 16;

// Paints a note's row: its title, after a pin if it is pinned, the day it
// changed, and the start of its text.
class NoteDelegate : public QStyledItemDelegate {
public:
    using QStyledItemDelegate::QStyledItemDelegate;

    QSize sizeHint(const QStyleOptionViewItem &, const QModelIndex &) const override
    {
        return {0, RowHeight};
    }

    void paint(QPainter *painter, const QStyleOptionViewItem &option,
               const QModelIndex &index) const override
    {
        const bool selected = option.state & QStyle::State_Selected;
        const QPalette::ColorRole ink = selected ? QPalette::HighlightedText : QPalette::Text;
        QRect line = option.rect;
        const int tall = option.fontMetrics.height();

        option.widget->style()->drawPrimitive(QStyle::PE_PanelItemViewItem, &option, painter,
                                              option.widget);
        painter->save();
        painter->setPen(option.palette.color(ink));
        line.setHeight(tall);
        QRect title = line;
        if (index.data(Library::PinnedRole).toBool()) {
            paintPin(painter, QRect(line.topLeft(), QSize(PinSide, tall)));
            title.setLeft(line.left() + PinSide + Gap);
        }
        elided(painter, title, option.fontMetrics, index.data(Qt::DisplayRole).toString());

        QFont caption = option.font;
        caption.setPointSizeF(caption.pointSizeF() * 12 / 13);
        painter->setFont(caption);
        painter->setOpacity(0.65);
        line.translate(0, tall + Gap);
        elided(painter, line, painter->fontMetrics(), index.data(Library::DateRole).toString());
        line.translate(0, tall + Gap);
        elided(painter, line, painter->fontMetrics(),
               index.data(Library::PreviewRole).toString());
        painter->restore();
    }

private:
    static void elided(QPainter *painter, const QRect &line, const QFontMetrics &metrics,
                       const QString &text)
    {
        painter->drawText(line, Qt::AlignLeft | Qt::AlignVCenter,
                          metrics.elidedText(text, Qt::ElideRight, line.width()));
    }

    static void paintPin(QPainter *painter, const QRect &at)
    {
        const QPoint middle = at.center();

        painter->save();
        painter->setRenderHint(QPainter::Antialiasing);
        painter->setBrush(painter->pen().color());
        painter->drawEllipse(middle - QPoint(0, 3), 3, 3);
        painter->drawLine(middle, middle + QPoint(0, 6));
        painter->restore();
    }
};

class NotesWindow : public QMainWindow {
public:
    explicit NotesWindow(Library *library);

    void reportPlaces();

private:
    QWidget *listPane();
    QWidget *detailPane();
    void addMenus();
    void open(const QModelIndex &index);
    void newNote();
    void refresh(const QModelIndex &first, const QModelIndex &last);
    void nameWindow();
    void showHeading();

    Library *library;
    QTableView *list = new QTableView;
    QLabel *heading = new QLabel;
    QStackedWidget *detail = new QStackedWidget;
    QLineEdit *title = new QLineEdit;
    QCheckBox *pinned = new QCheckBox(QStringLiteral("Pinned"));
    QPlainTextEdit *text = new QPlainTextEdit;
    QPersistentModelIndex opened;
};

NotesWindow::NotesWindow(Library *library) : library(library)
{
    auto *panes = new QSplitter;
    auto *page = new QWidget;
    auto *column = new QVBoxLayout(page);

    panes->addWidget(listPane());
    panes->addWidget(detailPane());
    panes->setChildrenCollapsible(false);
    panes->setStretchFactor(0, 1);
    panes->setStretchFactor(1, 1);
    panes->setSizes({(TwinWidth - 1) / 2, TwinWidth / 2});
    column->setContentsMargins(0, Gap, 0, 0);
    column->addWidget(panes);
    setCentralWidget(page);
    setWindowTitle(QStringLiteral("Notes"));
    setAttribute(Qt::WA_DeleteOnClose);
    addMenus();

    connect(list->selectionModel(), &QItemSelectionModel::currentChanged, this,
            [this](const QModelIndex &current) { open(current); });
    connect(list->verticalScrollBar(), &QScrollBar::valueChanged, this,
            [this] { showHeading(); });
    connect(library, &QAbstractItemModel::dataChanged, this,
            [this](const QModelIndex &first, const QModelIndex &last) { refresh(first, last); });
    connect(title, &QLineEdit::textEdited, this,
            [this](const QString &typed) { this->library->setTitle(opened, typed); });
    connect(pinned, &QCheckBox::clicked, this,
            [this](bool checked) { this->library->setPinned(opened, checked); });
    connect(text, &QPlainTextEdit::textChanged, this,
            [this] { this->library->setText(opened, text->toPlainText()); });
}

QWidget *NotesWindow::listPane()
{
    auto *pane = new QWidget;
    auto *column = new QVBoxLayout(pane);
    auto *search = new QLineEdit;

    search->setPlaceholderText(QStringLiteral("Search notes"));
    search->setClearButtonEnabled(true);
    list->setModel(library);
    list->setItemDelegate(new NoteDelegate(list));
    list->verticalHeader()->setSectionResizeMode(QHeaderView::Fixed);
    list->verticalHeader()->setDefaultSectionSize(RowHeight);
    list->verticalHeader()->hide();
    list->horizontalHeader()->setStretchLastSection(true);
    list->horizontalHeader()->hide();
    list->setShowGrid(false);
    list->setTabKeyNavigation(false);
    list->setSelectionMode(QAbstractItemView::SingleSelection);
    list->setVerticalScrollMode(QAbstractItemView::ScrollPerPixel);
    list->setHorizontalScrollBarPolicy(Qt::ScrollBarAlwaysOff);
    list->setEditTriggers(QAbstractItemView::NoEditTriggers);
    list->setFrameShape(QFrame::NoFrame);
    heading->setText(library->heading(0));
    column->setContentsMargins(0, 0, 0, 0);
    column->setSpacing(0);
    column->addWidget(search);
    column->addSpacing(Gap);
    column->addWidget(heading);
    column->addWidget(list);
    pane->setMinimumWidth(220);
    return pane;
}

QWidget *NotesWindow::detailPane()
{
    auto *none = new QLabel(QStringLiteral("Pick a note, or make a new one"));
    auto *note = new QWidget;
    auto *column = new QVBoxLayout(note);
    auto *top = new QHBoxLayout;

    none->setAlignment(Qt::AlignCenter);
    none->setWordWrap(true);
    title->setPlaceholderText(QStringLiteral("Untitled"));
    top->setSpacing(Gap);
    top->addWidget(title);
    top->addWidget(pinned);
    column->setContentsMargins(Margin, Margin, Margin, Margin);
    column->setSpacing(Gap);
    column->addLayout(top);
    column->addWidget(text);
    detail->addWidget(none);
    detail->addWidget(note);
    return detail;
}

void NotesWindow::addMenus()
{
    QMenu *file = menuBar()->addMenu(QStringLiteral("File"));
    QAction *create = file->addAction(QStringLiteral("New Note"));
    create->setShortcut(QKeySequence::New);
    connect(create, &QAction::triggered, this, [this] { newNote(); });
    QAction *window = file->addAction(QStringLiteral("New Window"));
    window->setShortcut(QKeySequence(Qt::CTRL | Qt::SHIFT | Qt::Key_N));
    connect(window, &QAction::triggered, this, [this] {
        auto *other = new NotesWindow(library);
        twinShow(other, [other] { other->reportPlaces(); });
    });
    file->addAction(QStringLiteral("Close"), this, &QWidget::close);

    QMenu *edit = menuBar()->addMenu(QStringLiteral("Edit"));
    edit->addAction(QStringLiteral("Cut"), text, &QPlainTextEdit::cut);
    edit->addAction(QStringLiteral("Copy"), text, &QPlainTextEdit::copy);
    edit->addAction(QStringLiteral("Paste"), text, &QPlainTextEdit::paste);
    menuBar()->addMenu(QStringLiteral("Note"))->addAction(create);
    menuBar()->addMenu(QStringLiteral("Help"))->addAction(QStringLiteral("About Notes"));
}

void NotesWindow::open(const QModelIndex &index)
{
    opened = index;
    detail->setCurrentIndex(index.isValid() ? 1 : 0);
    nameWindow();
    if (!index.isValid())
        return;
    const Note note = library->note(index.data(Library::IdRole).toUInt());
    const QSignalBlocker quiet(text);

    title->setText(note.title);
    pinned->setChecked(note.pinned);
    text->setPlainText(note.text);
}

// Names the window for the open note.
void NotesWindow::nameWindow()
{
    const QString notes = QStringLiteral("Notes");

    setWindowTitle(opened.isValid()
                       ? QStringLiteral("%1 - %2").arg(opened.data().toString(), notes)
                       : notes);
}

// Shows in the fields what another window changed of the open note.
void NotesWindow::refresh(const QModelIndex &first, const QModelIndex &last)
{
    if (!opened.isValid() || opened.row() < first.row() || opened.row() > last.row())
        return;
    const Note note = library->note(opened.data(Library::IdRole).toUInt());

    nameWindow();
    if (title->text() != note.title)
        title->setText(note.title);
    pinned->setChecked(note.pinned);
    if (text->toPlainText() != note.text) {
        const QSignalBlocker quiet(text);
        text->setPlainText(note.text);
    }
}

void NotesWindow::newNote()
{
    const QModelIndex made = library->add();

    list->setCurrentIndex(made);
    list->scrollTo(made);
    title->setFocus();
}

void NotesWindow::showHeading()
{
    const QModelIndex top = list->indexAt(QPoint(0, 0));

    if (top.isValid())
        heading->setText(library->heading(top.row()));
}

void NotesWindow::reportPlaces()
{
    twinPlace("list", list->viewport());
    // The title's field is not shown until a note is open: it will be at the
    // top of the pane beside the check box, inside the margin.
    const int wide = detail->width() - 2 * Margin - Gap - pinned->sizeHint().width();
    twinPlace("title", detail,
              QPoint(Margin + wide / 2, Margin + title->sizeHint().height() / 2));
}

} // namespace

void showNotes()
{
    auto *window = new NotesWindow(new Library(qApp));

    twinShow(window, [window] { window->reportPlaces(); });
}
