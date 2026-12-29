// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the ready-made jobs put on pages, read back from the PDFs they are
//! written to.

use std::iter;
use std::time::Duration;

use dukui_pdf::read::Pdf;
use dukui_render::geometry::Rect;
use dukui_render::image::{Alpha, Image};
use dukui_render::scene::Scene;
use sysapi::time::thread_cpu_ns;

use super::{Next, Picture, Printing, Table};
use crate::prelude::*;
use crate::{TextDocument, pdf, print};

/// The size of the words of `print::Text` as lines: how many go on a page of
/// Letter with the usual margins.
const LINES: usize = 40;

fn written(job: &impl PrintJob, paper: &Paper) -> Pdf {
    Pdf::read(&pdf::write(job, paper).expect("the job is written"))
}

fn numbered_lines(count: usize) -> String {
    (1..=count).map(|line| format!("Line {line}")).collect::<Vec<_>>().join("\n")
}

#[test]
fn a_document_flows_from_page_to_page_with_each_page_s_number() {
    let document = TextDocument::from(numbered_lines(100));
    let job = print::Text::new(&document).name(Text::data("Lines"));
    let file = written(&job, &Paper::LETTER);
    assert_eq!((file.title().as_deref(), file.pages()), (Some("Lines"), 3));
    let mut shown = Vec::new();
    for page in 0..3 {
        let mut lines = file.lines(page);
        assert_eq!(lines.pop(), Some((page + 1).to_string()), "the number is last");
        shown.push(lines.len());
        assert_eq!(lines[0], format!("Line {}", shown[..page].iter().sum::<usize>() + 1));
    }
    assert_eq!(shown, [LINES, LINES, 20]);
    let number = file.artifacts(0).pop().map(|(_, number)| number);
    assert_eq!(number.as_deref(), Some("1"));
}

#[test]
fn a_paragraph_is_cut_between_its_lines_and_stays_one_paragraph() {
    let words = "word ".repeat(2000);
    let job = print::Text::new(&TextDocument::from(words.clone()));
    let file = written(&job, &Paper::LETTER);
    assert!(file.pages() > 1);
    assert_eq!(file.tree().matches("P").count(), 1, "{}", file.tree());
    let read: Vec<String> = (0..file.pages())
        .flat_map(|page| {
            let mut lines = file.lines(page);
            lines.pop();
            lines
        })
        .collect();
    assert_eq!(read.join(" ").split_whitespace().count(), 2000);
}

#[test]
fn the_first_page_is_drawn_before_the_others_are_counted() {
    let job = print::Text::new(&TextDocument::from(numbered_lines(5000)));
    let paper = Paper::LETTER.supplied();
    let mut scene = Scene::new(1.0);
    let whole = Rect::new(Point::new(0.0, 0.0), paper.size());
    job.draw(0, &mut Painter::new(&mut scene, whole), &paper);
    assert!(job.counted() < 5000, "{}", job.counted());
    assert_eq!(job.pages(&paper), 5000 / LINES);
}

#[test]
fn a_smaller_print_has_more_lines_and_wider_paper_longer_ones() {
    let job = print::Text::new(&TextDocument::from("word ".repeat(4000)));
    let pages = |paper: Paper| job.pages(&paper.supplied());
    let usual = pages(Paper::LETTER);
    assert!(pages(Paper::LETTER.scaled(0.5)) < usual);
    assert!(pages(Paper::LETTER.margins(18.0)) < usual);
    assert_eq!(pages(Paper::LETTER), usual, "counted again for the first paper");
}

#[test]
fn an_empty_document_is_one_page() {
    let job = print::Text::new(&TextDocument::from("\n\n   \n".to_owned()));
    let file = written(&job, &Paper::A4);
    assert_eq!((file.pages(), file.lines(0)), (1, vec!["1".to_owned()]));
}

fn rain(rows: usize) -> Table {
    let rows = (0..rows).map(|row| [format!("Day {row}"), format!("{row} mm")]);
    Table::new(["Day".to_owned(), "Rain".to_owned()], rows)
}

#[test]
fn a_table_has_its_headers_over_every_page_and_they_are_read_once() {
    let file = written(&rain(100), &Paper::LETTER);
    assert_eq!(file.pages(), 4);
    let mut rows = 0;
    for page in 0..file.pages() {
        let lines = file.lines(page);
        assert_eq!(lines[..2], ["Day", "Rain"], "page {page}");
        assert_eq!(lines[2], format!("Day {rows}"));
        rows += (lines.len() - 3) / 2;
    }
    assert_eq!(rows, 100);
    let tree = file.tree();
    assert_eq!(tree.matches("Table").count(), 1);
    assert_eq!(tree.matches("TH").count(), 2, "{tree}");
    assert_eq!(tree.matches("TD").count(), 200);
}

#[test]
fn a_row_higher_than_a_page_goes_on_over_the_next() {
    let rows = [["Short".to_owned(), "word ".repeat(3000)], ["After".to_owned(), "end".to_owned()]];
    let job = Table::new(["Name".to_owned(), "Words".to_owned()], rows);
    let file = written(&job, &Paper::LETTER);
    let all: Vec<String> = (0..file.pages()).flat_map(|page| file.lines(page)).collect();
    let words = all.iter().map(|line| line.matches("word").count()).sum::<usize>();
    assert_eq!(words, 3000);
    assert!(file.pages() > 2);
    assert!(all.contains(&"After".to_owned()));
}

#[test]
fn a_table_with_no_rows_still_shows_its_headers() {
    let file = written(&rain(0), &Paper::LETTER);
    assert_eq!(file.lines(0), ["Day", "Rain", "1"]);
}

fn colors(width: u16, height: u16) -> Image {
    let pixels = [0x33, 0x66, 0x99, 0xff].repeat(usize::from(width) * usize::from(height));
    Image::new(width, height, pixels, Alpha::Straight).expect("a picture")
}

#[test]
fn a_picture_is_a_figure_with_its_description() {
    let job = Picture::new(colors(40, 60)).description(Text::data("A lake at noon"));
    let file = written(&job, &Paper::LETTER);
    assert_eq!((file.pages(), file.drawn(0).1), (1, 1));
    assert!(file.tree().contains("A lake at noon"), "{}", file.tree());
    assert!(file.lines(0).is_empty(), "one page needs no number");
}

#[test]
fn a_picture_that_is_not_there_says_so_on_its_page() {
    let file = written(&Picture::new(ImageSource::asset("nowhere")), &Paper::LETTER);
    assert_eq!(file.lines(0).len(), 1, "{:?}", file.lines(0));
}

#[test]
fn two_pages_on_a_sheet_and_some_of_the_pages_are_what_was_asked() {
    let job = print::Text::new(&TextDocument::from(numbered_lines(5 * LINES)));
    let paper = Paper::LETTER.supplied();
    let some = Printing {
        pages: Some(iter::once(2..=4).collect()),
        on_a_sheet: 2,
        ..Printing::whole(paper)
    };
    let mut told = Vec::new();
    let file = some.write(&job, String::new(), |done, all| {
        told.push((done, all));
        Next::Sheet
    });
    let file = Pdf::read(&file.expect("it is written").expect("nothing stops it"));
    assert_eq!(told, [(0, 2), (1, 2)]);
    assert_eq!(file.pages(), 2);
    assert_eq!(file.lines(0)[0], format!("Line {}", LINES + 1));
    assert_eq!(file.lines(1).last(), Some(&"4".to_owned()));
}

#[test]
fn a_print_that_is_stopped_writes_nothing() {
    let job = print::Text::new(&TextDocument::from(numbered_lines(500)));
    let printing = Printing::whole(Paper::LETTER.supplied());
    let file = printing
        .write(&job, String::new(), |done, _| if done < 3 { Next::Sheet } else { Next::Nothing });
    assert_eq!(file.expect("nothing is broken"), None);
}

#[test]
fn the_same_job_gives_the_same_file() {
    let make = || pdf::write(&rain(80), &Paper::A4).expect("the job is written");
    assert!(make() == make());
}

/// Pages of text such as a report has, no paragraph as the one before it.
fn report(pages: usize) -> TextDocument {
    const WORDS: [&str; 16] = [
        "river", "the", "old", "road", "is", "slower", "and", "a", "bakery", "stands", "by", "its",
        "bridge", "where", "nobody", "stops",
    ];
    let mut at = 7_usize;
    let mut line = || {
        let words = (0..14).map(|_| {
            at = at.wrapping_mul(1_103_515_245).wrapping_add(12_345) % 2_147_483_648;
            WORDS[at / 65_536 % WORDS.len()]
        });
        words.collect::<Vec<_>>().join(" ") + "\n"
    };
    TextDocument::from((0..pages * LINES).map(|_| line()).collect::<String>())
}

#[test]
fn a_hundred_pages_of_text_are_a_small_file_and_soon_written() {
    let job = print::Text::new(&report(100));
    // The time that this thread ran, whatever else keeps the computer busy.
    let began = thread_cpu_ns();
    let file = pdf::write(&job, &Paper::LETTER).expect("the job is written");
    let took = Duration::from_nanos(thread_cpu_ns() - began);
    assert!(Pdf::read(&file).pages() >= 100);
    assert!(file.len() < 1_000_000, "{} bytes", file.len());
    // The limit is for a release build; a test's own is many times slower.
    let limit = Duration::from_millis(if cfg!(debug_assertions) { 20_000 } else { 1000 });
    assert!(took < limit, "{took:?}");
}
