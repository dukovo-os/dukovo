// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The sheet of Print that `cx.print` opens (drawing 25 of the design), a
//! component built from DukUI's own widgets: a strip of the pages, the one
//! looked at, and the person's choices. Saving opens the chooser over it and
//! writes the PDF beside the pages it still shows; it ends by handing the
//! runtime how it went (`Cx::print_done`).
//!
//! The job's work is done on the pools by a [`Setting`], the job with one
//! set of choices. A choice makes another one, whose number tells what still
//! arrives for the one before. `job.rs` holds it, `choices.rs` the choices
//! and their words, `view.rs` what shows and `layout.rs` where it stands.

mod choices;
mod job;
mod layout;
#[cfg(all(test, feature = "testing"))]
mod tests;
mod view;

use std::cell::Cell;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use choices::{Choices, Field, ONE_PAGE, SOME_PAGES};
use job::{Counted, Setting};

pub(crate) use job::Job;

use super::sheets::{NUMBER_MARGIN, Next};
use super::{PrintJob, PrintOutcome};
use crate::command::{Attributes, Commands, Keyed, KeyedMake, SetsValue};
use crate::document::paper;
use crate::element::Element;
use crate::file::service::Service;
use crate::file::{FileKind, FileRef};
use crate::text::{Reason, Text};
use crate::{CommandState, Component, Cx, FileRequest, Selection, SelectionChange};

/// How often the person is told how far the file is.
const OFTEN: Duration = Duration::from_millis(50);

/// What the page is made larger and smaller to, in percent of its own size.
const ZOOMS: [u16; 11] = [25, 33, 50, 67, 75, 100, 125, 150, 200, 300, 400];

/// What the sheet's controls and tasks send.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Cmd {
    Begin,
    /// What was found for the setting of that number.
    Counted(u64, Counted),
    /// The paper that the person chose in Settings, if they did.
    OfPerson(Option<file_work::apps::Paper>),
    Weighed(u64, Option<u64>),
    Look(SelectionChange<u32>),
    Back,
    Forward,
    First,
    Last,
    ZoomIn,
    ZoomOut,
    ZoomFit,
    Choose(Field, u32),
    Typed(String),
    Numbers(bool),
    /// Every choice, where the sheet has room for the first ones alone.
    More,
    Save,
    Chosen(Option<FileRef>),
    Went(usize, usize),
    /// The file was written, or the writing was called off before it was.
    Written(Result<bool, Text>),
    Stop,
    Cancel,
}

impl Commands for Cmd {
    fn id(&self) -> &'static str {
        match self {
            Cmd::Begin => "dukui-print.begin",
            Cmd::Counted(..) => "dukui-print.counted",
            Cmd::OfPerson(_) => "dukui-print.of-person",
            Cmd::Weighed(..) => "dukui-print.weighed",
            Cmd::Look(_) => "dukui-print.look",
            Cmd::Back => "dukui-print.back",
            Cmd::Forward => "dukui-print.forward",
            Cmd::First => "dukui-print.first",
            Cmd::Last => "dukui-print.last",
            Cmd::ZoomIn => "dukui-print.zoom-in",
            Cmd::ZoomOut => "dukui-print.zoom-out",
            Cmd::ZoomFit => "dukui-print.zoom-fit",
            Cmd::Choose(..) => "dukui-print.choose",
            Cmd::Typed(_) => "dukui-print.typed",
            Cmd::Numbers(_) => "dukui-print.numbers",
            Cmd::More => "dukui-print.more",
            Cmd::Save => "dukui-print.save",
            Cmd::Chosen(_) => "dukui-print.chosen",
            Cmd::Went(..) => "dukui-print.went",
            Cmd::Written(_) => "dukui-print.written",
            Cmd::Stop => "dukui-print.stop",
            Cmd::Cancel => "dukui-print.cancel",
        }
    }

    // The sheet is the person's own, so no client calls any of them, and what
    // a task or DukUI itself sends is internal. The others are not, since an
    // internal command is never dimmed.
    fn attributes(&self) -> Attributes {
        let attributes = Attributes::new().not_scriptable();
        match self {
            Cmd::Back => attributes.shortcuts(&["PageUp"]).icon("go-previous"),
            Cmd::Forward => attributes.shortcuts(&["PageDown"]).icon("go-next"),
            Cmd::First => attributes.shortcuts(&["Ctrl+Home"]),
            Cmd::Last => attributes.shortcuts(&["Ctrl+End"]),
            Cmd::ZoomIn => attributes.shortcuts(&["Ctrl+Plus"]).icon("zoom-in"),
            Cmd::ZoomOut => attributes.shortcuts(&["Ctrl+Minus"]).icon("zoom-out"),
            Cmd::ZoomFit => attributes.shortcuts(&["Ctrl+0"]),
            Cmd::Choose(..) | Cmd::Typed(_) | Cmd::Numbers(_) | Cmd::More | Cmd::Save => attributes,
            Cmd::Begin
            | Cmd::Counted(..)
            | Cmd::OfPerson(_)
            | Cmd::Weighed(..)
            | Cmd::Look(_)
            | Cmd::Chosen(_)
            | Cmd::Went(..)
            | Cmd::Written(_)
            | Cmd::Stop
            | Cmd::Cancel => Attributes::new().internal(),
        }
    }

    fn message(&self) -> Option<Text> {
        let name = match self {
            Cmd::Back => "back",
            Cmd::Forward => "forward",
            Cmd::ZoomIn => "zoom-in",
            Cmd::ZoomOut => "zoom-out",
            Cmd::Numbers(_) => "numbers",
            Cmd::More => "more",
            Cmd::Save => "save",
            Cmd::Stop => "stop",
            _ => return None,
        };
        Some(message(name))
    }

    fn keyed() -> Vec<Keyed<Cmd>> {
        let keyed = [
            Cmd::Back,
            Cmd::Forward,
            Cmd::First,
            Cmd::Last,
            Cmd::ZoomIn,
            Cmd::ZoomOut,
            Cmd::ZoomFit,
        ];
        keyed
            .into_iter()
            .map(|command| Keyed {
                keys: command.attributes().shortcuts,
                make: KeyedMake::Whole(command),
            })
            .collect()
    }
}

impl SetsValue<String> for Cmd {
    fn with_value(self, value: String) -> Cmd {
        match self {
            Cmd::Typed(_) => Cmd::Typed(value),
            other => other,
        }
    }
}

impl SetsValue<bool> for Cmd {
    fn with_value(self, value: bool) -> Cmd {
        match self {
            Cmd::Numbers(_) => Cmd::Numbers(value),
            other => other,
        }
    }
}

impl SetsValue<u32> for Cmd {
    fn with_value(self, value: u32) -> Cmd {
        match self {
            Cmd::Choose(field, _) => Cmd::Choose(field, value),
            other => other,
        }
    }
}

/// The message `dukui-print-{name}`.
fn message(name: &str) -> Text {
    Text::message(format!("dukui-print-{name}"))
}

/// The sheet's state.
pub(crate) struct Sheet {
    job: Job,
    /// What the job is called, read before another thread has the job: the UI
    /// thread does not wait for it while the pages are counted.
    name: Text,
    /// The window's title, which names a job that has no name.
    window: String,
    choices: Choices,
    /// The pages typed name none, so those before are still shown.
    unread: bool,
    setting: Arc<Setting>,
    counted: Option<Counted>,
    /// The sheets the strip shows, in order.
    rows: Vec<u32>,
    /// Counts what the strip's rows were made from.
    version: u64,
    strip: Selection<u32>,
    /// The page's size on the screen in percent, or none for as large as it
    /// fits.
    zoom: Option<u16>,
    /// How large it fits, as the view last found.
    fits: Cell<u16>,
    /// About how many bytes the file has, once they are known.
    weight: Option<u64>,
    more: bool,
    /// How many sheets are written, of how many, until the writing has said
    /// how it ended.
    saving: Option<(usize, usize)>,
    /// Set for the writing to stop, which it does unless the file is in its
    /// place already.
    called_off: Arc<AtomicBool>,
    /// Why nothing was saved.
    refused: Option<Text>,
    /// docd, which knows the paper that the person chose.
    service: Option<Arc<Service>>,
}

impl Sheet {
    /// The sheet for `job`. `service` knows the paper that the person chose.
    pub(crate) fn new(job: Box<dyn PrintJob>, service: Option<Arc<Service>>) -> Sheet {
        let choices = Choices::new(job.numbered());
        let name = job.name();
        let job = Job::new(job);
        let printing = choices.printing().unwrap_or_else(|| {
            unreachable!("a sheet opens with every page chosen, which names some")
        });
        let mut strip = Selection::default();
        strip.select(0);
        Sheet {
            setting: Arc::new(Setting::new(job.clone(), printing)),
            job,
            name,
            window: String::new(),
            choices,
            unread: false,
            counted: None,
            rows: vec![0],
            version: 0,
            strip,
            zoom: None,
            fits: Cell::new(100),
            weight: None,
            more: false,
            saving: None,
            called_off: Arc::default(),
            refused: None,
            service,
        }
    }

    /// The job, for a test that looks at its pages by itself.
    #[cfg(any(test, feature = "testing"))]
    pub(crate) fn job(&self) -> Job {
        self.job.clone()
    }

    /// Takes `title` for the title of the window the sheet is over.
    pub(crate) fn over_window(&mut self, title: &str) {
        if self.window != title {
            title.clone_into(&mut self.window);
        }
    }

    /// The sheet of paper looked at, counted from 0.
    fn page(&self) -> usize {
        self.strip.first().map_or(0, |row| *row as usize)
    }

    /// How many sheets are printed, once they are counted.
    fn sheets(&self) -> Option<usize> {
        self.counted.map(|counted| self.setting.printing.sheets(counted.pages))
    }

    fn look_at(&mut self, page: usize) {
        let last = self.rows.len().saturating_sub(1);
        self.strip.select(self.rows.get(page.min(last)).copied().unwrap_or(0));
    }

    /// Shows the sheet `page` and says which it is.
    fn go(&mut self, page: usize, cx: &mut Cx<Sheet>) {
        self.look_at(page);
        cx.reveal("strip", self.page() as u32);
        cx.announce(self.page_words(self.page()));
    }

    /// The person chose something: the pages are those of the choices.
    fn chose(&mut self, cx: &mut Cx<Sheet>) {
        self.refused = None;
        let Some(printing) = self.choices.printing() else {
            self.unread = true;
            return;
        };
        self.unread = false;
        // The job has as many pages on the same paper, whichever of them are
        // printed.
        let same = printing.paper == self.setting.printing.paper;
        let page = self.page();
        self.setting = Arc::new(Setting::new(self.job.clone(), printing));
        if !same {
            self.counted = None;
        }
        self.arrange();
        self.look_at(page);
        if same && self.counted.is_some() { self.weigh(cx) } else { self.count(cx) }
    }

    /// Lists the sheets there are now.
    fn arrange(&mut self) {
        let sheets = self.sheets().unwrap_or(1);
        self.rows = (0..u32::try_from(sheets).unwrap_or(u32::MAX)).collect();
        self.version += 1;
        self.weight = None;
    }

    fn count(&self, cx: &mut Cx<Sheet>) {
        let setting = Arc::clone(&self.setting);
        cx.spawn_compute(
            move || (setting.number, setting.count()),
            |(number, counted)| Cmd::Counted(number, counted),
        )
        .replacing("count");
    }

    /// Finds out how large the file comes out, after all that is looked at.
    fn weigh(&self, cx: &mut Cx<Sheet>) {
        let Some(counted) = self.counted.filter(|counted| counted.pages > 0) else { return };
        let setting = Arc::clone(&self.setting);
        cx.spawn_compute(
            move || (setting.number, setting.weigh(counted.pages)),
            |(number, weight)| Cmd::Weighed(number, weight),
        )
        .replacing("weigh")
        .priority(crate::Priority::Utility);
    }

    /// What the PDF is called: the job's name, or the window's title.
    fn title(&self, cx: &Cx<Sheet>) -> String {
        let name = cx.words(&self.name);
        if name.trim().is_empty() { self.window.clone() } else { name }
    }

    /// Asks where to save the PDF.
    fn ask_where(&mut self, cx: &mut Cx<Sheet>) {
        self.refused = None;
        let name = file_name(&self.title(cx)).unwrap_or_else(|| cx.words(&message("untitled")));
        let request = FileRequest::save(format!("{name}.pdf")).kinds([FileKind::Pdf]);
        cx.save_file(request, Cmd::Chosen);
    }

    /// Writes the PDF to `file`, which is as it was until all of it is done.
    /// The task answers whether it wrote it.
    fn write(&mut self, file: FileRef, cx: &mut Cx<Sheet>) {
        let (setting, title) = (Arc::clone(&self.setting), self.title(cx));
        let sender = cx.sender();
        self.saving = Some((0, self.sheets().unwrap_or(1)));
        self.called_off = Arc::default();
        let called_off = Arc::clone(&self.called_off);
        cx.spawn_blocking_with_progress(
            move |progress| {
                let mut told = Instant::now();
                let called_off = || called_off.load(Ordering::Relaxed) || progress.is_canceled();
                let written = setting.write(title, |done, all| {
                    if called_off() {
                        return Next::Nothing;
                    }
                    if told.elapsed() >= OFTEN {
                        told = Instant::now();
                        sender.send(Cmd::Went(done, all));
                    }
                    Next::Sheet
                });
                match written.map_err(|error| error.reason())? {
                    Some(bytes) => {
                        file.write_unless(&bytes, called_off).map_err(|error| error.reason())
                    }
                    None => Ok(false),
                }
            },
            Cmd::Written,
        )
        .replacing("save");
    }

    /// Whether the person stopped the writing and it has not answered yet.
    fn is_stopping(&self) -> bool {
        self.saving.is_some() && self.called_off.load(Ordering::Relaxed)
    }

    /// Asks the writing to end. What became of the file is said when it
    /// answers. One that waits for a drive may not answer for long, so the
    /// second time the sheet goes at once.
    fn stop(&self, cx: &mut Cx<Sheet>) {
        if self.called_off.swap(true, Ordering::Relaxed) {
            cx.print_done(PrintOutcome::Canceled);
        } else {
            cx.announce(message("stopping"));
        }
    }

    /// The next of [`ZOOMS`] past the page's size now, or the one before.
    fn zoom_past(&self, larger: bool) -> Option<u16> {
        let now = self.zoom.unwrap_or(self.fits.get());
        if larger {
            ZOOMS.into_iter().find(|zoom| *zoom > now)
        } else {
            ZOOMS.into_iter().rev().find(|zoom| *zoom < now)
        }
    }

    /// The person chose the one at `place`.
    fn choose(&mut self, field: Field, place: u32, cx: &mut Cx<Sheet>) {
        if (field, place) == (Field::Which, ONE_PAGE) {
            self.choices.one = self.first_on_it();
        }
        self.choices.choose(field, place);
        if (field, place) == (Field::Which, SOME_PAGES) {
            cx.focus("typed");
        }
        self.chose(cx);
    }

    /// The first of the job's pages on the sheet looked at.
    fn first_on_it(&self) -> usize {
        let pages = self.counted.map_or(1, |counted| counted.pages);
        self.setting.printing.on_sheet(self.page(), pages).first().copied().unwrap_or(0)
    }
}

/// What a file of the document `title` is called, without its extension:
/// "Lake trip.md" is saved as "Lake trip". None where nothing is left.
fn file_name(title: &str) -> Option<String> {
    let title = title.trim();
    let path = Path::new(title);
    let ends_as_a_file =
        path.extension().and_then(|ending| ending.to_str()).is_some_and(|ending| {
            ending.len() <= 5
                && ending.chars().all(|letter| letter.is_ascii_alphanumeric())
                && ending.chars().any(|letter| letter.is_ascii_alphabetic())
        });
    let stem = path.file_stem().and_then(|stem| stem.to_str()).filter(|_| ends_as_a_file);
    let name: String = stem
        .unwrap_or(title)
        .chars()
        .map(|letter| if letter == '/' { '-' } else { letter })
        .collect();
    let name = name.trim_start_matches('.').trim();
    (!name.is_empty()).then(|| name.to_owned())
}

impl Component for Sheet {
    type Command = Cmd;

    fn view(&self) -> Element<Cmd> {
        self.whole()
    }

    fn start(&self, cx: &mut Cx<Sheet>) {
        cx.sender().send(Cmd::Begin);
        if let Some(service) = self.service.clone() {
            let ask = move || service.settings().ok().and_then(|settings| settings.paper);
            cx.spawn_blocking(ask, Cmd::OfPerson).replacing("paper");
        }
    }

    fn command_state(&self, command: &Cmd) -> CommandState {
        let unavailable = |name: &str| CommandState::unavailable(message(name));
        let last = self.rows.len().saturating_sub(1);
        match command {
            Cmd::Back | Cmd::First if self.page() == 0 => unavailable("at-first"),
            Cmd::Forward | Cmd::Last if self.page() >= last => unavailable("at-last"),
            Cmd::ZoomIn if self.zoom_past(true).is_none() => unavailable("at-largest"),
            Cmd::ZoomOut if self.zoom_past(false).is_none() => unavailable("at-smallest"),
            Cmd::Save | Cmd::More if self.saving.is_some() => unavailable("busy"),
            Cmd::Numbers(_) if self.setting.printing.paper.margin() < NUMBER_MARGIN => {
                unavailable("no-room-for-numbers")
            }
            Cmd::Save if self.unread => unavailable("which-unread"),
            Cmd::Save if self.sheets() == Some(0) => {
                let pages = self.counted.map_or(0, |counted| counted.pages);
                if pages == 0 {
                    unavailable("nothing")
                } else {
                    let pages = i64::try_from(pages).unwrap_or(i64::MAX);
                    CommandState::unavailable(message("past-end").arg("pages", pages))
                }
            }
            Cmd::Choose(..) | Cmd::Typed(_) | Cmd::Numbers(_) if self.saving.is_some() => {
                unavailable("busy")
            }
            _ => CommandState::available(),
        }
    }

    fn run(&mut self, command: Cmd, cx: &mut Cx<Sheet>) {
        match command {
            // Sent once by `start`, which takes `&self`.
            Cmd::Begin => self.count(cx),
            Cmd::OfPerson(Some(chosen)) => {
                let before = self.choices.size;
                self.choices.is_of_person(&paper(chosen));
                if self.choices.size != before {
                    self.chose(cx);
                }
            }
            Cmd::OfPerson(None) => {}
            Cmd::Counted(number, counted) if number == self.setting.number => {
                self.counted = Some(counted);
                let page = self.page();
                self.arrange();
                self.look_at(page);
                self.weigh(cx);
            }
            Cmd::Weighed(number, weight) if number == self.setting.number => self.weight = weight,
            Cmd::Counted(..) | Cmd::Weighed(..) => {}
            Cmd::Look(change) => self.strip.apply(change),
            Cmd::Back => self.go(self.page().saturating_sub(1), cx),
            Cmd::Forward => self.go(self.page() + 1, cx),
            Cmd::First => self.go(0, cx),
            Cmd::Last => self.go(self.rows.len(), cx),
            Cmd::ZoomIn => self.zoom = self.zoom_past(true).or(self.zoom),
            Cmd::ZoomOut => self.zoom = self.zoom_past(false).or(self.zoom),
            Cmd::ZoomFit => self.zoom = None,
            Cmd::Choose(field, place) => self.choose(field, place, cx),
            Cmd::Typed(typed) => {
                self.choices.typed = typed;
                self.chose(cx);
            }
            Cmd::Numbers(numbers) => {
                self.choices.numbers = numbers;
                self.chose(cx);
            }
            Cmd::More => self.more = true,
            Cmd::Save => self.ask_where(cx),
            Cmd::Chosen(Some(file)) => self.write(file, cx),
            Cmd::Chosen(None) => {}
            Cmd::Went(done, all) => {
                if self.saving.is_some() {
                    self.saving = Some((done, all));
                }
            }
            Cmd::Written(Ok(true)) => {
                if self.saving.take().is_some() {
                    cx.print_done(PrintOutcome::Printed);
                }
            }
            Cmd::Written(Ok(false)) => {
                self.saving = None;
                cx.announce(message("stopped"));
                self.refused = Some(message("stopped"));
            }
            Cmd::Written(Err(reason)) => {
                self.saving = None;
                cx.announce(reason.clone());
                self.refused = Some(reason);
            }
            // Escape ends the writing first, and the sheet stays.
            Cmd::Stop | Cmd::Cancel if self.saving.is_some() => self.stop(cx),
            Cmd::Stop => {}
            Cmd::Cancel => cx.print_done(PrintOutcome::Canceled),
        }
    }
}
