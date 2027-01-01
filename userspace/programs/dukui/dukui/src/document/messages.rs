// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How the window of a document looks ([`DocumentWindow`]): the app's view
//! with what there is to say of the document under its command bar, the
//! question before the window closes, and the page in place of a document
//! that could not be read.

use super::commands::{Cmd, Way, message};
use super::contract::Document;
use super::desk::Stopped;
use super::open::{Saves, short_name};
use super::saving::Hold;
use super::title::TitleCmd;
use super::versions::VersionsCmd;
use super::window::{DocumentWindow, Note, Shown};
use crate::bar::close_mark;
use crate::command::label_message;
use crate::controls::strip;
use crate::element::{Act, Element, IntoElement};
use crate::format::{self, DateStyle};
use crate::layout::{Align, Arrangement, Length, arrange, spacer};
use crate::popover::Popover;
use crate::{
    Component, DateTime, Dialog, FileErrorKind, FileRef, InfoKind, Text, button, link, part,
    task_dialog, text,
};

/// How wide the words are of a document that could not be read, in logical
/// pixels.
const UNREAD_WIDTH: f64 = 420.0;

/// The gaps on that page.
const UNREAD_GAP: f64 = 10.0;

/// Where drives are that a person plugs in.
const DRIVES: &str = "/volumes";

impl<T: Document, C: Component> DocumentWindow<T, C> {
    pub(super) fn shows(&self) -> Element<Cmd> {
        let page = match &self.shown {
            Shown::Reading(_) => Element::empty(),
            Shown::Unread(name, why) => unread(name, why),
            Shown::Open(_) if self.versions.is_some() => self.earlier(),
            Shown::Open(open) => {
                let message = self.message().unwrap_or_else(Element::empty);
                part(&open.part, |this: &mut DocumentWindow<T, C>| this.shown.part())
                    .under_bar(message)
                    .into_element()
            }
        };
        let edited = self.saves(|saves| saves.saving.is_edited()).unwrap_or(false);
        page.width(Length::Fill)
            .height(Length::Fill)
            .window_title(self.title())
            .edited(edited && !self.is_blank())
            .dialog(self.question().or_else(|| self.asks_of_program()))
            .modified(|modifiers| {
                modifiers.popover = self.title_sheet().map(Box::new);
                modifiers.title_opens = Some(self.doc().is_some() && self.versions.is_none());
            })
    }

    /// The sheet below the title, while it is open.
    fn title_sheet(&self) -> Option<Popover> {
        let sheet = self.title.as_ref()?;
        let content = part(sheet, |this: &mut DocumentWindow<T, C>| this.title.as_mut())
            .on_command(|command| match command {
                TitleCmd::Rename => Some(Cmd::Titled),
                TitleCmd::Cancel => Some(Cmd::TitleLeft),
                TitleCmd::Elsewhere(true) => Some(Cmd::MoveTo),
                TitleCmd::Versions => Some(Cmd::Revert),
                TitleCmd::CopyAsNew => Some(Cmd::CopyAsNew),
                TitleCmd::Elsewhere(false) | TitleCmd::Name(_) | TitleCmd::Counted(..) => None,
            });
        Some(sheet.below(Popover::new(content.into_element().node, Act::own(Cmd::Titled))))
    }

    fn title(&self) -> Text {
        let name = match &self.shown {
            Shown::Reading(source) => match source.file() {
                Some(file) => file.shown_name(),
                None => message("untitled"),
            },
            Shown::Open(open) => open.doc.name(),
            Shown::Unread(name, _) => name.clone(),
        };
        if self.versions.is_some() { message("versions-of").arg("name", name) } else { name }
    }

    /// The view of earlier versions, in the app's place.
    fn earlier(&self) -> Element<Cmd> {
        let Some(versions) = &self.versions else { return Element::empty() };
        part(versions, |this: &mut DocumentWindow<T, C>| this.versions.as_mut())
            .on_command(|command| match command {
                VersionsCmd::Restore => Some(Cmd::Restore),
                VersionsCmd::CopyAsNew => Some(Cmd::CopyAsNew),
                VersionsCmd::Done => Some(Cmd::Versioned),
                _ => None,
            })
            .into_element()
    }

    /// What there is to say of the document. How something went that the
    /// person asked for comes first, then what keeps the file from being
    /// written.
    fn message(&self) -> Option<Element<Cmd>> {
        let dismiss = || close_mark(Act::own(Cmd::Dismiss));
        if let Some(Note::NotDone(what, why)) = &self.note {
            let lead = Some(what.clone());
            return Some(strip(InfoKind::Warning, lead, why.clone(), vec![dismiss()]));
        }
        if let Some(Note::Unfit(_, kind)) = &self.note {
            let [flatten, save] = unfit_ways(kind).map(|command| button(command).into_element());
            let (lead, rest) = unfit(kind);
            let buttons = vec![flatten, save, dismiss()];
            return Some(strip(InfoKind::Warning, Some(lead), rest, buttons));
        }
        if let Some(held) = self.saves(|saves| self.held(saves)).flatten() {
            return Some(held);
        }
        let of_system = || {
            let open = self.doc()?.0.get();
            Self::of_system(open.saves()?, open.told())
        };
        let Some(note) = &self.note else { return of_system() };
        match note {
            Note::Reloaded => {
                let undo = link(Cmd::Undo).words(Text::message("dukui-bar-undo"));
                let buttons = vec![undo.into_element(), dismiss()];
                Some(strip(InfoKind::Info, None, message("reloaded"), buttons))
            }
            Note::BroughtBack(when, stopped) => {
                let back = message(match stopped {
                    Stopped::Computer => "brought-back",
                    Stopped::App => "brought-back-app",
                });
                let back = back.arg("when", self.moment(*when));
                Some(strip(InfoKind::Info, None, back, vec![dismiss()]))
            }
            Note::NotDone(..) | Note::Unfit(..) => None,
        }
    }

    /// What keeps the file from being written, if anything does, with what
    /// the person can do.
    fn held(&self, saves: &Saves) -> Option<Element<Cmd>> {
        let press = |command: Cmd| button(command).into_element();
        let warns = |lead: Text, rest: Text, buttons: Vec<Cmd>| {
            let buttons = buttons.into_iter().map(press).collect();
            strip(InfoKind::Warning, Some(lead), rest, buttons)
        };
        let tells = |text: Text| {
            strip(InfoKind::Info, None, text, vec![button(Cmd::SaveOwn).into_element()])
        };
        let trouble = saves.trouble.as_ref();
        let reason = || trouble.map_or_else(|| message("not-written"), |why| why.reason.clone());
        Some(match saves.saving.hold()? {
            Hold::Conflict => {
                let lead = match saves.theirs {
                    Some(when) => message("conflict").arg("when", self.moment(when)),
                    None => message("conflict-some-time"),
                };
                // What cannot be read cannot be used.
                let theirs = trouble.is_none().then_some(Cmd::UseTheirs);
                let ways = [Some(Cmd::KeepBoth), theirs, Some(Cmd::KeepMine)];
                let rest = message("conflict-rest");
                let rest = match self.unkept() {
                    Some(why) => message("lost").arg("before", rest).arg("why", why),
                    None => rest,
                };
                warns(lead, rest, ways.into_iter().flatten().collect())
            }
            Hold::Gone if saves.in_trash => {
                warns(message("in-trash"), message("last-copy"), vec![Cmd::PutBack, Cmd::Close])
            }
            Hold::Gone => {
                warns(message("gone"), message("last-copy"), vec![Cmd::SaveAgain, Cmd::Close])
            }
            Hold::Failed => {
                let why = trouble.and_then(|why| why.file);
                let lead = match (why, saves.file.as_ref().and_then(|file| drive(&file.place()))) {
                    (Some(FileErrorKind::Gone), Some(name)) => {
                        message("drive-gone").arg("name", name)
                    }
                    (Some(FileErrorKind::Full), _) => message("full"),
                    _ => reason(),
                };
                let rest = message(match why {
                    _ if !saves.saving.is_edited() => "as-it-was",
                    _ if !trouble.is_some_and(|why| why.in_draft) => "kept-in-memory",
                    Some(FileErrorKind::Gone) => "kept-until-back",
                    _ => "kept-here",
                });
                warns(lead, rest, vec![Cmd::SaveOwn])
            }
            Hold::Refused if saves.is_respelled && trouble.is_none() => {
                warns(message("respelled"), message("respelled-rest"), Vec::new())
            }
            Hold::Refused => {
                let kept = trouble.is_some_and(|why| why.in_draft);
                let rest = message(if kept { "kept-here" } else { "kept-in-memory" });
                let fixes = trouble.map_or(&[][..], |why| &why.fixes);
                let fixes = fixes.iter().enumerate();
                let ways = fixes.map(|(at, fix)| Cmd::Fix(at, label_message(&**fix)));
                warns(reason(), rest, ways.chain([Cmd::SaveOwn]).collect())
            }
            Hold::Lossy => {
                let what = saves.lossy.clone().unwrap_or_else(|| message("lossy"));
                warns(what, message("lossy-rest"), Vec::new())
            }
            Hold::Unfit => match saves.kind.and_then(short_name) {
                Some(kind) => {
                    let (lead, rest) = unfit(&kind);
                    warns(lead, rest, unfit_ways(&kind).into())
                }
                None => tells(message("only-read-kind")),
            },
            Hold::ReadOnly => {
                let owner = || saves.file.as_ref().and_then(FileRef::owner);
                tells(match saves.why_only_read() {
                    Some(why) => why,
                    None => match owner() {
                        Some(owner) => message("only-read-of").arg("owner", Text::data(&owner)),
                        None => message("only-read"),
                    },
                })
            }
        })
    }

    /// Why what the person leaves out would be gone, if it would be.
    fn unkept(&self) -> Option<Text> {
        self.doc()?.0.get().unkept()
    }

    /// The question before the window closes over what no file has.
    fn question(&self) -> Option<Dialog<Cmd>> {
        let open = self.doc().filter(|_| self.asks)?;
        self.saves(|saves| {
            let way = match saves.saving.hold() {
                Some(Hold::Conflict) => Way::KeepBoth,
                _ if saves.asks_where() => Way::SaveAs,
                _ => Way::Save,
            };
            let untitled = saves.file.is_none();
            let (title, content) = if untitled {
                let content = match open.get().summary() {
                    Some(holds) => message("ask-untitled-holds").arg("holds", holds),
                    None => message("ask-untitled-rest"),
                };
                (message("ask-untitled"), content)
            } else {
                let since = match saves.written {
                    Some(when) => message("ask-since").arg("when", self.moment(when)),
                    None => message("ask-changed"),
                };
                let content = match self.unkept() {
                    Some(why) => message("lost").arg("before", since).arg("why", why),
                    None => message("ask-kept").arg("since", since),
                };
                (message("ask").arg("name", open.name()), content)
            };
            task_dialog(title)
                .icon("dialog-question")
                .content(content)
                .button(Cmd::SaveAndClose(way))
                .primary()
                .button(Cmd::LeaveOut { untitled })
                .on_cancel(Cmd::Back)
                .cancel_words(message("back"))
        })
    }

    /// The time of `when`, with its day if that is not the day it is now.
    fn moment(&self, when: DateTime) -> Text {
        let time = format::time(when.time());
        if self.looked.is_none_or(|now| now.date() == when.date()) {
            return time;
        }
        let day = format::date(when.date(), DateStyle::Medium);
        message("moment").arg("day", day).arg("time", time)
    }
}

/// The page in place of the document `name`, which could not be read.
fn unread(name: &Text, why: &Text) -> Element<Cmd> {
    let buttons =
        vec![button(Cmd::Open).primary().into_element(), button(Cmd::Close).into_element()];
    let page = vec![
        spacer(),
        text(message("unread").arg("name", name.clone())).heading().into_element(),
        text(why.clone()).into_element().max_width(UNREAD_WIDTH),
        arrange(Arrangement::Row, buttons).spacing(UNREAD_GAP),
        spacer(),
    ];
    arrange(Arrangement::Col, page).spacing(UNREAD_GAP).align(Align::Center)
}

/// What to say of a file of `kind`, which cannot hold the document.
fn unfit(kind: &Text) -> (Text, Text) {
    (message("unfit").arg("kind", kind.clone()), message("unfit-rest"))
}

/// What the person can do about it.
fn unfit_ways(kind: &Text) -> [Cmd; 2] {
    [Cmd::Flatten(kind.clone()), Cmd::SaveOwn]
}

/// The name of the drive that `path` is on, if a person plugged it in.
fn drive(path: &std::path::Path) -> Option<String> {
    let name = path.strip_prefix(DRIVES).ok()?.iter().next()?;
    Some(format::file_name(&name.to_string_lossy()).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Translations;

    /// The words that the documents' windows ask for, each file as its author
    /// wrote it.
    const SOURCES: [&str; 3] =
        [include_str!("commands.rs"), include_str!("messages.rs"), include_str!("window.rs")];

    /// The calls whose words are the name of a message.
    const CALLS: [&str; 3] = ["message(", "not_done(", "when("];

    /// What stands between the parentheses that `rest` begins within.
    fn within(rest: &str) -> &str {
        let mut open = 1;
        let end = rest.find(|letter| {
            open += i32::from(letter == '(') - i32::from(letter == ')');
            open == 0
        });
        &rest[..end.unwrap_or(rest.len())]
    }

    #[test]
    fn every_message_a_documents_window_shows_has_its_english() {
        let english = include_str!("../../i18n/en-US/dukui.ftl");
        let mut names = 0;
        for source in SOURCES {
            let source = source.split("#[cfg(test)]").next().unwrap_or_default();
            // Those are named in full.
            let source = source.replace("Text::message(", "");
            for rest in CALLS.iter().flat_map(|call| source.split(call).skip(1)) {
                for name in within(rest).split('"').skip(1).step_by(2) {
                    let line = format!("\ndukui-document-{name} =");
                    assert!(english.contains(&line), "{name} has no English");
                    names += 1;
                }
            }
        }
        assert!(names > 50, "{names} names were found");
        let translations = Translations::english();
        let offers = [
            Cmd::KeepBoth,
            Cmd::UseTheirs,
            Cmd::KeepMine,
            Cmd::PutBack,
            Cmd::SaveAgain,
            Cmd::SaveOwn,
            Cmd::Open,
            Cmd::Close,
            Cmd::Undo,
            Cmd::Dismiss,
            Cmd::Back,
            Cmd::Flatten(Text::verbatim("TXT")),
            Cmd::SaveAndClose(Way::Save),
            Cmd::SaveAndClose(Way::SaveAs),
            Cmd::SaveAndClose(Way::KeepBoth),
            Cmd::LeaveOut { untitled: true },
            Cmd::LeaveOut { untitled: false },
        ];
        for offer in offers {
            let label = translations.format(&label_message(&offer));
            assert!(!label.contains("dukui-document"), "{label}");
        }
    }
}
