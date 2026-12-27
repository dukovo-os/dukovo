// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What dukui-print(7) and the guide to printing show, by the orders of a
//! small shop.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::render::{PictureOptions, Static};
use dukui::testing::{TestApp, snapshot_image};
use dukui::{TextStyle, render};

#[derive(Clone)]
struct Order {
    who: String,
    cakes: u32,
}

struct Orders {
    orders: Vec<Order>,
    failed: Option<Text>,
}

#[derive(Commands)]
#[commands(prefix = "orders")]
enum OrdersCommand {
    // ANCHOR: command
    /// Prints the day's orders.
    #[command(standard = Print)]
    Print,
    #[command(internal)]
    Printed(PrintOutcome),
    // ANCHOR_END: command
    /// Prints a label for each box.
    #[command(uses("print"))]
    PrintLabels,
    /// Saves the day's orders as a PDF.
    Export,
    #[command(internal)]
    ExportTo(Option<FileRef>),
    #[command(internal)]
    Exported(Result<(), Text>),
}

impl Component for Orders {
    type Command = OrdersCommand;

    fn view(&self) -> Element<OrdersCommand> {
        row![
            button(OrdersCommand::Print),
            button(OrdersCommand::PrintLabels),
            button(OrdersCommand::Export),
        ]
        .padding(Space::Margin)
        .window_title(t!("orders-title"))
    }

    fn run(&mut self, command: OrdersCommand, cx: &mut Cx<Self>) {
        match command {
            // ANCHOR: run
            OrdersCommand::Print => {
                let orders = self.orders.clone();
                cx.print(print::View::new(move |_: &Paper| sheet(&orders)), OrdersCommand::Printed);
            }
            OrdersCommand::Printed(PrintOutcome::Failed(reason)) => self.failed = Some(reason),
            OrdersCommand::Printed(_) => {}
            // ANCHOR_END: run
            OrdersCommand::PrintLabels => {
                cx.print(Labels { orders: self.orders.clone() }, OrdersCommand::Printed);
            }
            OrdersCommand::Export => {
                let request = FileRequest::save("Orders.pdf").kinds([FileKind::Pdf]);
                cx.save_file(request, OrdersCommand::ExportTo);
            }
            OrdersCommand::ExportTo(Some(file)) => {
                cx.spawn(export(self.orders.clone(), file), OrdersCommand::Exported);
            }
            OrdersCommand::ExportTo(None) => {}
            OrdersCommand::Exported(result) => self.failed = result.err(),
        }
    }
}

// ANCHOR: sheet
fn sheet(orders: &[Order]) -> Element<Static> {
    let rows = orders
        .iter()
        .map(|order| row![text(order.who.clone()), spacer(), text(order.cakes.to_string())]);
    col![text(t!("orders-title")).heading(), col(rows)].spacing(Space::Unrelated)
}
// ANCHOR_END: sheet

// ANCHOR: labels
/// A label for the box of each order.
struct Labels {
    orders: Vec<Order>,
}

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
// ANCHOR_END: labels

// ANCHOR: export
async fn export(orders: Vec<Order>, file: FileRef) -> Result<(), Text> {
    let headers = [t!("orders-who"), t!("orders-cakes")];
    let rows = orders.into_iter().map(|order| [order.who, order.cakes.to_string()]);
    let job = print::Table::new(headers, rows).name(t!("orders-title"));
    let bytes = pdf::write(&job, &Paper::default()).map_err(|error| error.reason())?;
    file.write(bytes).await.map_err(|error| error.reason())
}
// ANCHOR_END: export

// ANCHOR: picture
/// The picture of the orders that another app shows for them.
fn cover(orders: Vec<Order>) -> Image {
    let options = PictureOptions::new(Size::new(400.0, 300.0)).scale(2.0);
    render::picture(move || sheet(&orders), options)
}
// ANCHOR_END: picture

fn shop() -> App {
    App::new("org.example.shop").window(|| {
        let order = |who: &str, cakes| Order { who: who.to_owned(), cakes };
        Orders { orders: vec![order("Dana", 2), order("Eli", 1)], failed: None }
    })
}

// ANCHOR: test
#[test]
fn the_orders_fit_on_one_page() {
    let mut app = TestApp::new(shop());
    app.click(Role::Button, "Print…");
    let dialog = app.print_dialog();
    assert_eq!(dialog.name(), "Orders of the day");
    assert_eq!(dialog.pages(&Paper::A4), 1);
    snapshot_image("orders", &dialog.render(0));
    app.answer_print(PrintOutcome::Printed);
}
// ANCHOR_END: test

#[test]
fn there_is_a_label_for_each_order() {
    let mut app = TestApp::new(shop());
    app.click(Role::Button, "Print labels…");
    assert_eq!(app.print_dialog().pages(&Paper::default()), 2);
}

#[test]
fn the_orders_are_saved_as_a_pdf() {
    let mut app = TestApp::new(shop());
    let folder = app.test_folder();
    app.click(Role::Button, "Export…");
    app.answer_file_chooser([folder.path().join("Orders.pdf")]);
    app.settle();
    let file = std::fs::read(folder.path().join("Orders.pdf")).unwrap();
    assert!(file.starts_with(b"%PDF"));
}

#[test]
fn the_cover_is_drawn_off_the_window() {
    let orders = vec![Order { who: "Dana".to_owned(), cakes: 2 }];
    let picture = std::thread::spawn(|| cover(orders)).join().unwrap();
    assert_eq!((picture.width(), picture.height()), (800, 600));
}

/// What the page shows is what is built here, line for line.
#[test]
fn the_manual_page_shows_this_code() {
    let page = include_str!("../../../../../../docs/man/dukui-print.7.scd");
    super::shows_only(page, include_str!("printing.rs"));
}
