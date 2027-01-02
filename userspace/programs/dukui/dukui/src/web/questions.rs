// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a page asks of the person, and what became of it.
//!
//! What a script or a server asks shows on a card over the page, one at a
//! time and always with the site that asks, since the words are its own.
//! Files and downloads go through the system's choosers, which need a window:
//! the view that shows the page has the page open them ([`Inside::Ask`]).
//! A question is answered once, and one that the engine closed not at all.

use std::collections::VecDeque;
use std::ffi::OsStr;
use std::fmt;
use std::fs::File;
use std::sync::Arc;

use dukui_platform::files::content_type;
use window_protocols::web::messages::{Ask, Told};
use window_protocols::web::{Dialog, HowMany, Reply, STRINGS_MOST, Transfer};

use super::command::{Inside, WebCommand};
use super::link::{Link, Wish};
use super::page::set;
use super::view::Navigation;
use super::{WebPage, clip};
use crate::file::{Access, FileError, FileKind, FileRef};
use crate::{ModelCx, Secret, Url, log};

/// The most downloads that are told of at once.
const MOST_DOWNLOADS: usize = 16;

/// The most questions that wait. The engine asks far fewer.
const MOST_QUESTIONS: usize = 64;

/// Something the page asks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Question {
    /// The engine's number for it.
    pub(super) number: u32,
    pub(super) what: What,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum What {
    /// A script's words, with a field where it is a prompt.
    Dialog {
        dialog: Dialog,
        origin: String,
        words: String,
        /// What a prompt's field begins with.
        given: String,
    },
    /// A server's demand for a name and a password.
    SignIn {
        origin: String,
        words: String,
    },
    Files {
        many: bool,
        types: String,
    },
    Download {
        name: String,
        size: u64,
    },
    /// Where it wants to go and may not by itself, and whether the person
    /// asked for that by a click or a key.
    Leave {
        address: String,
        by_person: bool,
    },
}

impl What {
    /// Whether a card over the page asks it.
    fn is_shown(&self) -> bool {
        matches!(self, What::Dialog { .. } | What::SignIn { .. })
    }
}

/// A download that the person allowed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Download {
    pub(super) number: u32,
    pub(super) name: String,
    /// All of it, or 0 where nobody knows.
    pub(super) size: u64,
    pub(super) has: u64,
    pub(super) state: Transfer,
}

/// The questions of a page and the downloads that came of them.
#[derive(Default)]
pub(super) struct Asked {
    waiting: VecDeque<Question>,
    /// The number of the question whose chooser is open.
    open: Option<u32>,
    /// The number of the question that the view was told of last.
    told_of: Option<u32>,
    /// What the person has typed into the card so far.
    pub(super) typed: String,
    pub(super) name: String,
    pub(super) password: Secret,
    pub(super) no_more: bool,
    /// How many questions of its scripts the page asked since it loaded: from
    /// the second on the person can have it ask no more.
    pub(super) dialogs: u32,
    pub(super) downloads: Vec<Download>,
}

impl fmt::Debug for Asked {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Neither what the person types nor their name is anybody's business.
        f.debug_struct("Asked").field("waiting", &self.waiting.len()).finish_non_exhaustive()
    }
}

impl Asked {
    /// The question that a card asks now.
    pub(super) fn shown(&self) -> Option<&Question> {
        self.waiting.iter().find(|question| question.what.is_shown())
    }

    /// The question whose answer needs a window, unless one is being
    /// answered.
    pub(super) fn needs_window(&self) -> Option<&Question> {
        if self.open.is_some() {
            return None;
        }
        self.waiting.iter().find(|question| !question.what.is_shown())
    }

    /// Has the view of the page, which is at `url`, see to what needs a
    /// window.
    pub(super) fn tell(&mut self, url: Option<&Url>, link: &Link) {
        let told_of = self.told_of;
        // Once: more news may come before the view's answer does.
        let next = self.needs_window().filter(|next| Some(next.number) != told_of);
        let Some(question) = next else { return };
        let wish = match &question.what {
            // HTML of the app's has no address, so the one that it would go to
            // stands for it.
            What::Leave { by_person, address } => {
                url.cloned().or_else(|| Url::parse(address).ok()).map(|page| {
                    let to = Navigation { address: address.clone(), clicked: *by_person };
                    Wish::Leave { question: question.number, page, to }
                })
            }
            // The person allows the rest or not, whoever began it.
            _ => None,
        };
        let number = question.number;
        link.ask_view(wish.unwrap_or(Wish::Ask));
        self.told_of = Some(number);
    }

    /// Takes what the engine told of its questions. Returns whether a view
    /// would show it.
    pub(super) fn take(&mut self, told: Told) -> bool {
        let (number, what) = match told {
            Told::Dialog { question, dialog, origin, words, given } => {
                self.dialogs += 1;
                (question, What::Dialog { dialog, origin, words, given })
            }
            Told::WantsName { question, origin, words } => {
                (question, What::SignIn { origin, words })
            }
            Told::WantsFiles { question, files, types } => {
                (question, What::Files { many: files == HowMany::Many, types })
            }
            Told::WantsDownload { question, name, size, .. } => {
                (question, What::Download { name, size })
            }
            Told::Navigates { question, address, person, .. } => {
                (question, What::Leave { address, by_person: person })
            }
            Told::Closed { question } => return self.close(question),
            Told::Download { question, transfer, size } => {
                let mut downloads = self.downloads.iter_mut();
                let Some(download) = downloads.find(|download| download.number == question) else {
                    return false;
                };
                return set(&mut download.has, size) | set(&mut download.state, transfer);
            }
            _ => return false,
        };
        if self.waiting.len() >= MOST_QUESTIONS {
            return false;
        }
        let is_shown = what.is_shown();
        let is_first = is_shown && self.shown().is_none();
        self.waiting.push_back(Question { number, what });
        if is_first {
            self.begin_card();
        }
        is_shown
    }

    /// Drops the question `number`, whose answer nobody waits for any more.
    fn close(&mut self, number: u32) -> bool {
        self.open.take_if(|open| *open == number);
        let shown = self.shown().map(|question| question.number);
        self.waiting.retain(|question| question.number != number);
        if shown == Some(number) {
            self.begin_card();
        }
        shown == Some(number)
    }

    /// Has the card begin with nothing of the last question's in it.
    fn begin_card(&mut self) {
        self.typed = match self.shown().map(|question| &question.what) {
            Some(What::Dialog { given, .. }) => given.clone(),
            _ => String::new(),
        };
        self.name.clear();
        self.password = Secret::default();
        self.no_more = false;
    }

    /// Does what the person said to a question or a download.
    pub(super) fn run(&mut self, inside: Inside, link: &Arc<Link>, cx: &mut ModelCx<WebPage>) {
        match inside {
            Inside::Type(text) => self.typed = fitting(text),
            Inside::Name(text) => self.name = fitting(text),
            Inside::Password(text) => self.password = text,
            Inside::NoMore(value) => self.no_more = value,
            Inside::Yes => self.answer(link, true),
            Inside::No => self.answer(link, false),
            Inside::Ask => self.ask(link, cx),
            Inside::Chosen(number, files) => self.chosen(number, files, link, cx),
            Inside::Save(number, file) => self.save(number, file, link, cx),
            Inside::Answered(number, answer) => {
                self.close(number);
                let answer = if answer { Reply::Yes } else { Reply::No };
                link.ask(Ask::Answer { question: number, answer });
            }
            Inside::NotSaved(number) => {
                let mut downloads = self.downloads.iter_mut();
                if let Some(download) = downloads.find(|download| download.number == number) {
                    download.state = Transfer::Failed;
                }
            }
            Inside::StopDownload(number) => {
                self.downloads.retain(|download| download.number != number);
                link.ask(Ask::Answer { question: number, answer: Reply::No });
            }
            Inside::HideDownload(number) => {
                self.downloads.retain(|download| download.number != number);
            }
            other => log::debug(format_args!("{other:?} is no answer to a web page")),
        }
    }

    /// Answers the question that shows.
    fn answer(&mut self, link: &Link, yes: bool) {
        let Some(question) = self.shown() else { return };
        let number = question.number;
        let ask = match &question.what {
            _ if !yes => {
                let answer = if self.no_more { Reply::NoMore } else { Reply::No };
                Ask::Answer { question: number, answer }
            }
            // A page that is not to ask again hears no, whatever it asked.
            _ if self.no_more => Ask::Answer { question: number, answer: Reply::NoMore },
            What::Dialog { dialog: Dialog::Prompt, .. } => {
                Ask::AnswerText { question: number, text: self.typed.clone() }
            }
            What::SignIn { .. } => Ask::AnswerName {
                question: number,
                name: self.name.clone(),
                password: self.password.expose_secret().to_owned(),
            },
            _ => Ask::Answer { question: number, answer: Reply::Yes },
        };
        self.close(number);
        link.ask(ask);
    }

    /// Opens what the first question that needs a window needs.
    fn ask(&mut self, link: &Arc<Link>, cx: &mut ModelCx<WebPage>) {
        let Some(Question { number, what }) = self.needs_window().cloned() else { return };
        match what {
            What::Files { many, types } => {
                self.open = Some(number);
                cx.choose_files(kinds_of(&types), many, move |files| {
                    WebCommand::Inside(Inside::Chosen(number, files))
                });
            }
            What::Download { name, .. } => {
                self.open = Some(number);
                cx.save_file(name, move |file| WebCommand::Inside(Inside::Save(number, file)));
            }
            What::Leave { address, by_person } => {
                self.close(number);
                match Url::parse(&address) {
                    Ok(url) if by_person => cx.open_followed(&url),
                    Ok(url) => cx.open_url(&url),
                    Err(why) => {
                        log::info(format_args!("a page's link goes nowhere: {why}"));
                    }
                }
                link.ask(Ask::Answer { question: number, answer: Reply::No });
            }
            What::Dialog { .. } | What::SignIn { .. } => {}
        }
    }

    fn chosen(
        &mut self,
        number: u32,
        files: Vec<FileRef>,
        link: &Arc<Link>,
        cx: &mut ModelCx<WebPage>,
    ) {
        if !self.answers(number) {
            return;
        }
        if files.is_empty() {
            return link.ask(Ask::Answer { question: number, answer: Reply::No });
        }
        let link = Arc::clone(link);
        // A disk may be slow, so the files are opened on another thread.
        let offer = move || {
            for (name, file) in files.iter().filter_map(clip::opened) {
                link.ask(Ask::OfferFile { name, file });
            }
            link.ask(Ask::AnswerFiles { question: number });
        };
        cx.spawn_blocking(offer, |()| WebCommand::Inside(Inside::Heard));
    }

    fn save(
        &mut self,
        number: u32,
        file: Option<FileRef>,
        link: &Arc<Link>,
        cx: &mut ModelCx<WebPage>,
    ) {
        let what = self.waiting.iter().find(|question| question.number == number);
        let size = match what.map(|question| &question.what) {
            Some(What::Download { size, .. }) => *size,
            _ => 0,
        };
        if !self.answers(number) {
            return;
        }
        let Some(file) = file else {
            return link.ask(Ask::Answer { question: number, answer: Reply::No });
        };
        let name = file.name();
        self.downloads.push(Download { number, name, size, has: 0, state: Transfer::Running });
        if self.downloads.len() > MOST_DOWNLOADS {
            let ended = self.downloads.iter().position(|of| of.state != Transfer::Running);
            self.downloads.remove(ended.unwrap_or(0));
        }
        let link = Arc::clone(link);
        let begin = move || match writable(&file) {
            Ok(file) => {
                link.ask(Ask::AnswerDownload { question: number, file });
                true
            }
            Err(why) => {
                log::info(format_args!("a download can't be saved: {why}"));
                link.ask(Ask::Answer { question: number, answer: Reply::No });
                false
            }
        };
        cx.spawn_blocking(begin, move |opened| {
            WebCommand::Inside(if opened { Inside::Heard } else { Inside::NotSaved(number) })
        });
    }

    /// The person answered the chooser of the question `number`. Returns
    /// whether the page still waits for it.
    fn answers(&mut self, number: u32) -> bool {
        self.open = None;
        let waits = self.waiting.iter().any(|question| question.number == number);
        self.waiting.retain(|question| question.number != number);
        waits
    }
}

/// The file that a download is written into, from its start.
fn writable(file: &FileRef) -> Result<File, FileError> {
    let open = file.open_blocking(Access::ReadWrite)?.into_std()?;
    open.set_len(0)?;
    Ok(open)
}

/// The kinds of files that a form's `accept` names: none, which is all of
/// them, where it names one that the chooser does not know.
fn kinds_of(types: &str) -> Vec<FileKind> {
    let kind = |named: &str| match named {
        "image/*" => Some(FileKind::Image),
        "video/*" => Some(FileKind::Video),
        "audio/*" => Some(FileKind::Audio),
        ending if ending.starts_with('.') => {
            content_type(OsStr::new(&format!("file{ending}"))).map(FileKind::named)
        }
        named => [
            FileKind::Text,
            FileKind::Markdown,
            FileKind::Html,
            FileKind::Pdf,
            FileKind::Csv,
            FileKind::Json,
            FileKind::Png,
            FileKind::Jpeg,
        ]
        .into_iter()
        .find(|kind| kind.id() == named),
    };
    let named = types.split(',').map(|one| one.trim().to_ascii_lowercase());
    named
        .filter(|one| !one.is_empty())
        .map(|one| kind(&one))
        .collect::<Option<_>>()
        .unwrap_or_default()
}

/// `text` as far as a message holds it.
fn fitting(mut text: String) -> String {
    text.truncate(text.floor_char_boundary(STRINGS_MOST));
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_form_s_types_are_the_chooser_s_kinds() {
        assert_eq!(kinds_of("image/*, .PDF"), [FileKind::Image, FileKind::Pdf]);
        assert_eq!(kinds_of("text/csv,"), [FileKind::Csv]);
    }

    #[test]
    fn a_type_that_the_chooser_does_not_know_has_it_show_all() {
        assert_eq!(kinds_of("image/*, application/x-lessons"), []);
        assert_eq!(kinds_of(""), []);
    }

    #[test]
    fn a_long_answer_ends_at_a_whole_letter() {
        let fits = fitting(format!("a{}", "\u{e9}".repeat(STRINGS_MOST)));
        assert!(fits.len() <= STRINGS_MOST && fits.ends_with('\u{e9}'));
    }
}
