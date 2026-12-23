// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The rows of the editor, over files the rows write themselves, and of
//! typing beside a drawing.

use std::fs::File;
use std::io::BufWriter;
use std::path::PathBuf;

use dukui_driver::command::Button;
use dukui_speed::editor::write_text;
use dukui_speed::{CANVAS, EDITOR};
use wire_times::Input;

use super::notes::letters;
use super::start::{self, FIRST_FRAME, Shown};
use super::{Asks, Pace, Play, Row, Step, Way};
use crate::report::Report;
use crate::stage::{Program, Stage};

const PROGRAM: Program = Program { file: "speed-editor", app_id: EDITOR };

const DRAWING: Program = Program { file: "speed-canvas", app_id: CANVAS };

const MB: u64 = 1_000_000;

/// The large file when timed.
const LARGE: u64 = 100 * MB;

/// The large file when counted: an instruction-counting machine reads the
/// whole file for each start, and the rest of a count does not depend on its
/// size.
const LARGE_COUNTED: u64 = 20 * MB;

/// The fewest paragraphs a frame has shaped once it shows the file's text: a
/// screen of lines, which an empty window comes nowhere near.
const SCREEN: u64 = 20;

/// The first screen of a file's text. The window is empty until the text is
/// read.
const FIRST_SCREEN: Shown =
    Shown { name: "first_screen", starts: 5, shows: |frame| frame.counts.shaped >= SCREEN };

pub(super) const ROWS: &[Row] = &[
    Row {
        name: "start_editor",
        about: "the editor from the start of its program to its first frame, with a file of 1 MB",
        play: Play::Own { ways: &[Way::Counted, Way::Timed], measure: start_editor },
    },
    Row {
        name: "open_file",
        about: "the editor from its start to the first screen of a file of 100 MB, counted with \
                20 MB",
        play: Play::Own { ways: &[Way::Counted, Way::Timed], measure: open_file },
    },
    Row {
        name: "typing_end",
        about: "a letter at the end of a file of 100 MB, counted with 20 MB",
        play: Play::Steps {
            counted: Some(Pace::counted(50)),
            timed: Some(Pace::timed(200)),
            wire: Some(Asks::Input(Input::Key)),
            set: typing_end,
        },
    },
    Row {
        name: "typing_canvas",
        about: "a letter in a text field beside a still drawing of 2,000 shapes",
        play: Play::Steps {
            counted: None,
            timed: Some(Pace::timed(200)),
            wire: None,
            set: typing_canvas,
        },
    },
];

/// A file of text in the folder for files that do not stay, removed when
/// this is dropped.
struct TextFile(PathBuf);

impl TextFile {
    fn new(bytes: u64) -> Result<TextFile, String> {
        let name = format!("speed-editor-{}-{bytes}.txt", std::process::id());
        let file = TextFile(std::env::temp_dir().join(name));
        File::create(&file.0)
            .and_then(|made| write_text(&mut BufWriter::new(made), bytes))
            .map_err(|why| format!("{}: {why}", file.0.display()))?;
        Ok(file)
    }

    fn path(&self) -> Result<&str, String> {
        self.0.to_str().ok_or_else(|| format!("{} is not UTF-8", self.0.display()))
    }
}

impl Drop for TextFile {
    fn drop(&mut self) {
        // The folder is emptied at the next start.
        let _ = std::fs::remove_file(&self.0);
    }
}

fn start_editor(stage: &mut Stage, way: Way, report: &mut Report) -> Result<(), String> {
    let file = TextFile::new(MB)?;
    start::measure(stage, way, report, PROGRAM, &[file.path()?], &FIRST_FRAME)
}

fn open_file(stage: &mut Stage, way: Way, report: &mut Report) -> Result<(), String> {
    let file = TextFile::new(large(way))?;
    start::measure(stage, way, report, PROGRAM, &[file.path()?], &FIRST_SCREEN)
}

/// The size of the large file when a row is measured in the way `way`. A
/// listing of frames is of the steps that are counted, so it takes their
/// file.
fn large(way: Way) -> u64 {
    if matches!(way, Way::Timed | Way::Wire) { LARGE } else { LARGE_COUNTED }
}

/// The cursor at the end of the large file.
fn typing_end(stage: &mut Stage) -> Result<Step, String> {
    let file = TextFile::new(large(stage.way()))?;
    let window = stage.open(PROGRAM, &[file.path()?])?;
    // The editor is there once the file is read, which the app then holds.
    let text = stage.find(window, "field", "Text")?;
    drop(file);
    stage.click(Button::Left, text)?;
    stage.wait_for_field(window, "Text")?;
    stage.press("Ctrl+End")?;
    Ok(letters())
}

fn typing_canvas(stage: &mut Stage) -> Result<Step, String> {
    let window = stage.open(DRAWING, &[])?;
    let field = stage.find(window, "field", "Text")?;
    stage.click(Button::Left, field)?;
    stage.wait_for_field(window, "Text")?;
    Ok(letters())
}
