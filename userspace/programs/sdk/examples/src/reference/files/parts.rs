// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Documents that are not one piece of memory: a sound that is read and
//! written in parts, and a scrapbook that is a folder of files.

use std::fs;
use std::io::{self, Read as _};

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;
use dukui::{DocumentReader, DocumentWriter, Package, PackageWriter};

const SOUND: FileKind = FileKind::named("application/x-sound").ending("sound");
const SCRAPBOOK: FileKind =
    FileKind::named("application/x-scrapbook").ending("scrapbook").package();

/// How many bytes of a sound are in memory at once.
const PART: usize = 64 << 10;

/// How loud a long sound is, part by part.
#[derive(Clone, Debug, Default, PartialEq)]
struct Loudness(Vec<u8>);

impl Document for Loudness {
    fn reads() -> Vec<FileKind> {
        vec![SOUND]
    }

    fn writes() -> Vec<FileKind> {
        vec![SOUND]
    }

    fn read(bytes: &[u8], _kind: &FileKind) -> Result<Loaded<Loudness>, DocumentError> {
        Ok(Loaded::new(Loudness(bytes.chunks(PART).map(loudest).collect())))
    }

    fn write(&self, _kind: &FileKind) -> Result<Vec<u8>, DocumentError> {
        Ok(self.0.clone())
    }

    // ANCHOR: DocumentReader
    /// Reads an hour of sound without having it in memory.
    fn read_from(
        reader: &mut DocumentReader,
        _kind: &FileKind,
    ) -> Result<Loaded<Loudness>, DocumentError> {
        let mut parts = Vec::new();
        let mut part = Vec::with_capacity(PART);
        while reader.by_ref().take(PART as u64).read_to_end(&mut part)? > 0 {
            parts.push(loudest(&part));
            part.clear();
        }
        Ok(Loaded::new(Loudness(parts)))
    }
    // ANCHOR_END: DocumentReader

    // ANCHOR: DocumentWriter
    /// Writes a sound that is as loud, part by part.
    fn write_to(
        &self,
        writer: &mut DocumentWriter<'_>,
        _kind: &FileKind,
        _previous: Option<&mut DocumentReader>,
    ) -> Result<(), DocumentError> {
        for loud in &self.0 {
            io::copy(&mut io::repeat(*loud).take(PART as u64), writer)?;
        }
        Ok(())
    }
    // ANCHOR_END: DocumentWriter
}

fn loudest(part: &[u8]) -> u8 {
    part.iter().copied().max().unwrap_or_default()
}

/// Pages, each in a file of its own.
#[derive(Clone, Default)]
struct Scrapbook {
    pages: Vec<Page>,
}

#[derive(Clone)]
struct Page {
    /// The name of its file.
    name: String,
    words: String,
    is_changed: bool,
}

impl Document for Scrapbook {
    fn reads() -> Vec<FileKind> {
        vec![SCRAPBOOK]
    }

    fn writes() -> Vec<FileKind> {
        vec![SCRAPBOOK]
    }

    fn read(_bytes: &[u8], _kind: &FileKind) -> Result<Loaded<Scrapbook>, DocumentError> {
        Err(DocumentError::damaged())
    }

    fn write(&self, _kind: &FileKind) -> Result<Vec<u8>, DocumentError> {
        Err(DocumentError::damaged())
    }

    // ANCHOR: Package
    fn read_package(
        package: &Package,
        _kind: &FileKind,
    ) -> Result<Loaded<Scrapbook>, DocumentError> {
        let mut pages = Vec::new();
        for name in package.names()? {
            let words = String::from_utf8_lossy(&package.read(name.as_str())?).into_owned();
            pages.push(Page { name: name.to_string(), words, is_changed: false });
        }
        Ok(Loaded::new(Scrapbook { pages }))
    }
    // ANCHOR_END: Package

    // ANCHOR: PackageWriter
    /// Writes the pages that changed. A page that is neither written nor
    /// kept is gone from the folder afterwards.
    fn write_package(
        &self,
        writer: &mut PackageWriter,
        _kind: &FileKind,
    ) -> Result<(), DocumentError> {
        for page in &self.pages {
            if page.is_changed || !writer.keep(&page.name)? {
                writer.write(&page.name, page.words.as_bytes())?;
            }
        }
        Ok(())
    }
    // ANCHOR_END: PackageWriter
}

struct Leaves {
    book: Doc<Scrapbook>,
}

#[derive(Commands)]
#[commands(prefix = "scrapbook")]
enum ScrapbookCommand {
    /// Dates the first page.
    DateFirst,
    #[command(internal)]
    Put(String),
}

impl Leaves {
    /// Gives the first page other words, and says which it had.
    fn put(&mut self, words: String) -> Option<String> {
        let mut book = self.book.edit();
        let page = book.pages.first_mut()?;
        page.is_changed = true;
        Some(std::mem::replace(&mut page.words, words))
    }
}

impl Component for Leaves {
    type Command = ScrapbookCommand;

    fn view(&self) -> Element<ScrapbookCommand> {
        let book = self.book.get();
        let pages = book.pages.iter().map(|page| text(Text::data(&page.words)));
        col![col(pages), button(ScrapbookCommand::DateFirst)].padding(Space::Margin)
    }

    fn run(&mut self, command: ScrapbookCommand, cx: &mut Cx<Self>) {
        let words = match command {
            ScrapbookCommand::DateFirst => "June 12".to_owned(),
            ScrapbookCommand::Put(words) => words,
        };
        if let Some(before) = self.put(words) {
            cx.undo(ScrapbookCommand::Put(before));
        }
    }
}

struct Meter {
    sound: Doc<Loudness>,
}

#[derive(Commands)]
#[commands(prefix = "meter")]
enum MeterCommand {
    /// Makes the whole sound half as loud.
    Soften,
    #[command(internal)]
    PutBack(Vec<u8>),
}

impl Component for Meter {
    type Command = MeterCommand;

    fn view(&self) -> Element<MeterCommand> {
        let parts = self.sound.get().0.len();
        col![text(t!("meter-parts", count = parts)), button(MeterCommand::Soften)]
            .padding(Space::Margin)
    }

    fn run(&mut self, command: MeterCommand, cx: &mut Cx<Self>) {
        let parts = match command {
            MeterCommand::Soften => self.sound.get().0.iter().map(|loud| loud / 2).collect(),
            MeterCommand::PutBack(parts) => parts,
        };
        let before = std::mem::replace(&mut self.sound.edit().0, parts);
        cx.undo(MeterCommand::PutBack(before));
    }
}

#[test]
fn a_sound_is_read_and_written_in_parts() {
    let meter = App::new("org.example.meter").documents(|sound: Doc<Loudness>| Meter { sound });
    let mut app = TestApp::new(meter);
    let file = app.open_document("rain.sound", [vec![8; PART], vec![200; PART]].concat());
    app.expect(Role::Label, "2 parts");
    app.click(Role::Button, "Soften");
    app.advance(Duration::from_secs(3));
    assert_eq!(file.bytes(), [vec![4; PART], vec![100; PART]].concat());
}

#[test]
fn a_page_that_did_not_change_stays_as_it_is() {
    let book = App::new("org.example.scrapbook").documents(|book: Doc<Scrapbook>| Leaves { book });
    let mut app = TestApp::new(book);
    let folder = app.test_folder().folder("home/lake.scrapbook");
    let page = |name: &str| folder.path().join(name);
    for (name, words) in [("1.txt", "Undated"), ("2.txt", "The canoe")] {
        fs::write(page(name), words).expect("the page is written");
    }
    let written = |name| fs::metadata(page(name)).and_then(|page| page.modified()).ok();
    let before = written("2.txt");
    app.open_files([&folder]);
    app.settle();
    app.expect(Role::Label, "The canoe");
    app.click(Role::Button, "Date the first page");
    app.advance(Duration::from_secs(3));
    assert_eq!(fs::read(page("1.txt")).ok().as_deref(), Some(&b"June 12"[..]));
    assert_eq!(written("2.txt"), before);
}
