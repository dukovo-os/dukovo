dukui-print(7) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

dukui-print - print from a DukUI app, and save its pages as a PDF

# DESCRIPTION

An app prints a value, a job: what it prints, how many pages that is on a
given paper, and each page drawn. DukUI has the jobs most apps need, for
text, tables, pictures and views, and an app can write its own.

A job goes one of two ways. _cx.print_ shows its pages to the person, who
chooses the paper and saves them. _pdf::write_ gives the bytes of a PDF at
once. The pages are the same in both.

Dukovo drives no printer. What a person prints is saved as a PDF, which any
computer with a printer prints.

# PRINTING

```
/// Prints the day's orders.
#[command(standard = Print)]
Print,
#[command(internal)]
Printed(PrintOutcome),
```

A command marked *standard = Print* has Ctrl+P and the icon of Print, and may
print. Another command that prints says *uses("print")* in its attributes. The
job is handed over where the command runs:

```
OrdersCommand::Print => {
    let orders = self.orders.clone();
    cx.print(print::View::new(move |_: &Paper| sheet(&orders)), OrdersCommand::Printed);
}
```

The app hears how it ended:

_Printed_
	The pages were saved.

_Canceled_
	The person closed the sheet. It is also the answer, at once and with
	no sheet, to a command that an AI client or a web page began, and to
	a second print while the window's sheet is open.

_Failed(reason)_
	A printer did not print them. The reason is a sentence for the person.

A job without a name is called as the window it is printed from.

# THE JOBS

_print::Text::new(&document)_
	A _TextDocument_, its paragraphs flowing from page to page.

_print::Table::new(headers, rows)_
	Rows with the headers over each page. The columns share the page's
	width by what is in them, and a column of numbers stands at its end. A
	row stays on one page. A table with more columns than fit side by side,
	each half an inch wide at the least, is drawn smaller as a whole, to a
	quarter of its size at the least, and the sheet says so.

_print::Picture::new(source)_
	One picture on one page, as large as fits. *.description(..)* says
	what is on it to who cannot see it; without it the job's name is read,
	or else the title of the PDF.

_print::View::new(make)_
	A view, as a window would show it: see below.

Each has *.name(..)*. It is the title of the PDF, and the sheet offers a file
of that name.

# A VIEW ON PAPER

_make_ builds the view when a page is asked for, on whatever thread draws it,
so it owns what it shows:

```
fn sheet(orders: &[Order]) -> Element<Static> {
    let rows = orders
        .iter()
        .map(|order| row![text(order.who.clone()), spacer(), text(order.cakes.to_string())]);
    col![text(t!("orders-title")).heading(), col(rows)].spacing(Space::Unrelated)
}
```

An _Element<Static>_ is a view that sends no command. A button in it does not
compile. A window shows the same view with *.in_window()*.

The view is as wide as the paper between its margins, and a logical pixel is
1/96 of an inch. It is drawn in the light look, in black on white.

It goes on over the next page at the edge of a row, a paragraph or a list
item, and never through a line of text. *.keep_together()* on an element
keeps it whole, if a page has room for it.

A view that is wider than the paper is made smaller until it fits, to a
quarter of its size at the least. The sheet says so.

Each page waits for its pictures, however long they take to be read. Where one
of a page that is written cannot be read, and *.failed(..)* gives nothing in its
place, no PDF is made, and the error names the picture.

# A JOB OF YOUR OWN

```
impl PrintJob for Labels {
    fn name(&self) -> Text {
        t!("orders-labels")
    }

    fn pages(&self, _paper: &Paper) -> usize {
        self.orders.len()
    }

    fn draw(&self, page: usize, painter: &mut Painter<'_>, paper: &Paper) {
        let area = paper.printable();
        let who =
            paper.layout_text(&self.orders[page].who, &TextStyle::display(), Some(area.width()));
        who.draw(painter, area.origin, paper.ink(Token::Text));
    }
}
```

DukUI calls it on another thread, for one page at a time and in any order: the
page that the person looks at comes first. A job without pages cannot be
saved: the sheet says that there is nothing to print, and _pdf::write_ gives
an error.

A page is measured in points, 72 to the inch, from its top left corner.

*Paper::printable*()
	The page within its margins.

*Paper::layout_text*(_text_, _style_, _width_)
	Text for this page, with its height and its lines.

*Paper::ink*(_token_)
	A color of the light look.

*Paper::color*()
	Whether the person prints in color. DukUI turns colors to gray by
	itself.

*painter.tagged*(_tag_, _key_, _draw_)
	Says what _draw_ draws: a heading, a paragraph, a list, a table or a
	figure with its description. A program that reads the PDF aloud goes
	by it. A paragraph that goes on over the next page has the same _key_
	on both. The jobs above do all this by themselves.

*PrintJob::numbered*
	Whether each page has its number at its foot unless the person says
	otherwise. A job of your own has none unless this gives _true_.

# PAPER

_Paper::default()_ is the person's own paper, with a margin of an inch: the one
they chose in Settings, or else Letter where the region set there uses it, and
A4 elsewhere. _Paper::A4_,
_Paper::LETTER_ and _Paper::sized_ are others, and these change one:

- *.landscape()* turns it;
- *.margins(*_points_*)* sets what is free at each edge;
- *.scaled(*_scale_*)* draws all of it larger or smaller;
- *.in_gray()* takes the colors out;
- *.page_numbers(*_shown_*)* has the last word on the numbers.

# A PDF WITHOUT PRINTING

_pdf::write_ gives a PDF for an Export, a Share or a file that the app keeps.
Call it in a task, since a long job takes a while:

```
async fn export(orders: Vec<Order>, file: FileRef) -> Result<(), Text> {
    let headers = [t!("orders-who"), t!("orders-cakes")];
    let rows = orders.into_iter().map(|order| [order.who, order.cakes.to_string()]);
    let job = print::Table::new(headers, rows).name(t!("orders-title"));
    let bytes = pdf::write(&job, &Paper::default()).map_err(|error| error.reason())?;
    file.write(bytes).await.map_err(|error| error.reason())
}
```

The text of a PDF stays text: it can be searched, copied and read aloud. It
brings the glyphs that it uses of each font, so it looks the same everywhere.
Lines and curves stay sharp at any size. The same job gives the same bytes.

# A PICTURE OF A VIEW

_render::picture_ draws a view without a window, for a thumbnail, a share or
an export as a picture. It may be called on any thread:

```
fn cover(orders: Vec<Order>) -> Image {
    let options = PictureOptions::new(Size::new(400.0, 300.0)).scale(2.0);
    render::picture(move || sheet(&orders), options)
}
```

It is drawn in the look the person has set, or in the one that *.scheme(..)*
names, with nothing behind it unless *.background(..)* says what. A picture
in the view that has not been read after five seconds, and any after it, is
left to its placeholder.

# WHAT THE PERSON SEES

The sheet lies over the window that prints. It has the pages at one side, the
page looked at in the middle, and the choices at the other: which pages, the
paper, how it is turned, the margins, the size, how many pages go on a sheet,
color or gray, and page numbers. A line below them says how large the file
will be. In a small window, or with large text, the choices stand alone.

[[ *Key*
:[ *What it does*
|  Page Up, Page Down
:  the page before, and the next
|  Ctrl+Home, Ctrl+End
:  the first page, and the last
|  Ctrl+Plus, Ctrl+Minus, Ctrl+0
:  the page larger, smaller, and as large as fits
|  Enter
:  asks where to save the file
|  Escape
:  stops the saving, or closes the sheet; a second time, closes it at once

_Some of them_ takes pages and ranges, in the digits of any script: _1-3, 5_.
Where all of them are past the last page, the sheet says how many there are.
With no margins there is no room for page numbers, and their box is dimmed.

Only the pages in sight are drawn, so a document of thousands of pages opens
as quickly as a short one. A save shows how far it is and can be stopped. The
file is there once all of it is written, and one that is stopped or fails
leaves what was there before. A stop that comes when the file is in its place
already changes nothing, and the print ends as saved.

# TESTING

```
let mut app = TestApp::new(shop());
app.click(Role::Button, "Print…");
let dialog = app.print_dialog();
assert_eq!(dialog.name(), "Orders of the day");
assert_eq!(dialog.pages(&Paper::A4), 1);
snapshot_image("orders", &dialog.render(0));
app.answer_print(PrintOutcome::Printed);
```

_TestApp::print_dialog_ gives what the app printed, and _render_ draws one of
its pages, counted from 0, which _snapshot_image_ compares with a golden
picture. _TestApp::answer_print_ closes the sheet as if the person had. A test
can also use the sheet itself: choose the paper, press Save, and answer the
chooser.

# SEE ALSO

*dukovo*(1), *dukui-commands*(5), *manifest.json*(5), *dukui*(7),
*dukui-documents*(7)
