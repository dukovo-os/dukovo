// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The jobs that are ready made, by the papers of a music school, and
//! pictures drawn apart from a window.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::print::Orientation;
use dukui::render::{Background, PictureOptions, Static, picture};
use dukui::testing::{PrintDialog, TestApp, snapshot_image};
use dukui::{TextDocument, pdf};

use crate::shown;

struct School {
    letter: TextDocument,
    failed: Option<Text>,
}

impl Default for School {
    fn default() -> School {
        School { letter: TextDocument::from("Lessons begin in May."), failed: None }
    }
}

#[derive(Commands)]
enum SchoolCommand {
    /// Prints the letter to the parents.
    #[command(standard = Print)]
    Print,
    /// Takes how the print ended.
    #[command(internal)]
    Printed(PrintOutcome),
}

impl Component for School {
    type Command = SchoolCommand;

    fn view(&self) -> Element<SchoolCommand> {
        col![button(SchoolCommand::Print), self.failed.clone().map(text)]
            .padding(Space::Margin)
            .window_title(t!("school-letter"))
    }

    // ANCHOR: PrintOutcome
    fn run(&mut self, command: SchoolCommand, cx: &mut Cx<Self>) {
        match command {
            SchoolCommand::Print => {
                cx.print(print::Text::new(&self.letter), SchoolCommand::Printed);
            }
            SchoolCommand::Printed(outcome) => match outcome {
                PrintOutcome::Printed => self.failed = None,
                PrintOutcome::Canceled => {}
                PrintOutcome::Failed(reason) => self.failed = Some(reason),
            },
        }
    }
    // ANCHOR_END: PrintOutcome
}

// ANCHOR: print-Text
fn letter(words: &TextDocument) -> print::Text {
    print::Text::new(words).name(t!("school-letter"))
}
// ANCHOR_END: print-Text

// ANCHOR: print-Table
fn lessons(lessons: &[(String, u32)]) -> print::Table {
    let headers = [t!("school-instrument"), t!("school-pupils")];
    let rows = lessons.iter().map(|(name, pupils)| [name.clone(), pupils.to_string()]);
    print::Table::new(headers, rows).name(t!("school-lessons"))
}
// ANCHOR_END: print-Table

// ANCHOR: print-Picture
fn poster(file: &FileRef) -> print::Picture {
    print::Picture::new(ImageSource::file(file)).description(t!("school-poster"))
}
// ANCHOR_END: print-Picture

// ANCHOR: print-View
// ANCHOR: render-Static
/// The view of a certificate, which a window can show too.
fn certificate(pupil: &str) -> Element<Static> {
    col![text(t!("school-certificate")).heading(), text(pupil.to_owned())]
        .align(Align::Center)
        .spacing(Space::Section)
}
// ANCHOR_END: render-Static

fn certificates(pupils: Vec<String>) -> print::View {
    print::View::new(move |_: &Paper| {
        col(pupils.iter().map(|pupil| certificate(pupil).keep_together()))
    })
}
// ANCHOR_END: print-View

fn read(job: &impl PrintJob) -> usize {
    // ANCHOR: Paper
    // ANCHOR: print-Orientation
    // The person's own paper, wide and with half an inch left free.
    let paper = Paper::default().turned(Orientation::Landscape).margins(36.0);
    let pages = job.pages(&paper);
    // ANCHOR_END: print-Orientation
    // ANCHOR_END: Paper
    pages
}

// ANCHOR: pdf-write
// ANCHOR: pdf-Error
fn attached(job: &print::Table) -> Result<Vec<u8>, Text> {
    pdf::write(job, &Paper::A4).map_err(|error: pdf::Error| error.reason())
}
// ANCHOR_END: pdf-Error
// ANCHOR_END: pdf-write

// ANCHOR: render-picture
// ANCHOR: render-PictureOptions
// ANCHOR: render-Background
fn shared(pupil: String) -> Image {
    let options = PictureOptions::new(Size::new(320.0, 120.0))
        .scale(2.0)
        .scheme(Scheme::Light)
        .background(Background::Window);
    picture(move || certificate(&pupil), options)
}
// ANCHOR_END: render-Background
// ANCHOR_END: render-PictureOptions
// ANCHOR_END: render-picture

#[test]
fn the_letter_is_one_page_with_its_name() {
    let mut app = TestApp::new(shown(School::default, 320.0, 160.0));
    app.click(Role::Button, "Print…");
    // ANCHOR: PrintDialog
    let dialog: PrintDialog = app.print_dialog();
    assert_eq!(dialog.name(), "Letter to the parents");
    assert_eq!(dialog.pages(&Paper::A4), 1);
    app.answer_print(PrintOutcome::Printed);
    // ANCHOR_END: PrintDialog
}

#[test]
fn a_print_that_failed_says_why() {
    let mut app = TestApp::new(shown(School::default, 320.0, 160.0));
    app.click(Role::Button, "Print…");
    app.answer_print(PrintOutcome::Failed(Text::data("The paper is out.")));
    app.expect(Role::Label, "The paper is out.");
}

#[test]
fn each_job_has_its_pages() {
    assert_eq!(read(&letter(&TextDocument::from("Lessons begin in May."))), 1);
    let table = lessons(&[("Cello".to_owned(), 12), ("Oboe".to_owned(), 3)]);
    assert_eq!(read(&table), 1);
    assert!(attached(&table).is_ok_and(|file| file.starts_with(b"%PDF")));
    assert_eq!(read(&certificates(vec!["Dana".to_owned(), "Eli".to_owned()])), 1);
    assert_eq!(read(&poster(&FileRef::at("/pictures/poster.png"))), 1);
}

#[test]
fn a_certificate_is_shared_as_a_picture() {
    // ANCHOR: snapshot_image
    snapshot_image("certificate", &shared("Dana".to_owned()));
    // ANCHOR_END: snapshot_image
}
