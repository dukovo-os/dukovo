// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The chooser: a small Atlas over the window of a program that asks the
//! person for a file (ADR 1226).
//!
//! docd has the desktop open the link `atlas://choose/N`, and says what
//! chooser `N` is for. Its window is an [`Atlas`] like any other, with one
//! tab and without what a chooser has no use for ([`Does::is_for_chooser`]):
//! what goes on in the folder is the same code. The [`Chooser`] beside it
//! holds what is asked for and the parts at the foot. `acts` has what
//! happens when the person is done, `view` the window.
//!
//! The program hears nothing of where the person looks. docd is told what
//! they chose and hands on that alone.
//!
//! [`Does::is_for_chooser`]: file_kit::menus::Does::is_for_chooser

mod acts;
mod looks;
#[cfg(test)]
mod tests;
mod view;

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use dukui::format;
use dukui::prelude::*;
use dukui::subscription::{self, Subscription};
use file_kit::kinds;
use file_kit::list::{Only, What};
use file_kit::names::Name;
use file_kit::places::Where;
use file_kit::views::View;
use file_kit::work::{Failure, Told, WithEnd};
use file_types::Class;
use file_work::apps::{Along, Choosing, How, Kind, NotInPlace};
use file_work::names::stem_and_ending;

use self::acts::Found;
use self::looks::Looks;
use crate::commands::AtlasCommand;
use crate::common::Common;
use crate::halves::Halves;
use crate::kept::Kept;
use crate::pane::{Left, Pane};
use crate::paths;
use crate::window::Atlas;

pub(crate) use view::window;

/// The host of the link that opens a chooser.
pub(crate) const LINK: &str = "choose";
/// How large the window opens, in points, and how small it can be made.
const SIZE: (f64, f64) = (640.0, 560.0);
const LEAST: (f64, f64) = (420.0, 320.0);
/// How long the window waits to hear what it is for. docd knows it before
/// the link is opened.
const WAITS: Duration = Duration::from_secs(1);

/// What is said in a chooser.
#[derive(Clone, Debug, PartialEq)]
pub enum OnChoosing {
    /// The files of the kind at this place in the list are to show.
    Shows(u32),
    /// The file is to be saved as the kind at this place in the list.
    Kind(u32),
    /// This was typed as the name to save under.
    Name(String),
    /// The person is done.
    Accept(Accepts),
    /// Escape, or Cancel: back from the question, or else nothing is
    /// chosen.
    Cancel,
    /// The file that has the name is to be replaced.
    Replace,
    /// It stays, and the new one gets this free name beside it.
    KeepBoth(String),
    /// Back from the question whether to replace a file.
    Back,
    /// What is where the choice with this number leads.
    Found(u64, Found),
    /// docd took it, or did not.
    Taken(u64, Result<(), Failure>),
    /// What goes along with the files at these paths.
    Along(Vec<String>, Vec<Along>),
    /// Whether the program may work in the folder at this path.
    May(String, Result<(), NotInPlace>),
    /// The program no longer waits.
    Gone,
    /// Nothing that changes the window.
    Heard,
}

/// What the button does that takes the choice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Accepts {
    /// The program gets what is chosen.
    Files,
    /// It gets the folder.
    Folder,
    /// It saves in the folder.
    Save,
}

impl OnChoosing {
    /// The words of the button that says it.
    #[must_use]
    pub fn words(&self) -> Option<Text> {
        Some(match self {
            OnChoosing::Accept(Accepts::Files) => t!("atlas-chooser-choose"),
            OnChoosing::Accept(Accepts::Folder) => t!("atlas-chooser-this-folder"),
            OnChoosing::Accept(Accepts::Save) => t!("atlas-chooser-save-here"),
            OnChoosing::Cancel => t!("atlas-reply-cancel"),
            OnChoosing::Replace => t!("atlas-chooser-replace-it"),
            OnChoosing::KeepBoth(_) => t!("atlas-chooser-keep-both"),
            OnChoosing::Back => t!("atlas-chooser-back"),
            OnChoosing::Kind(_) => t!("atlas-chooser-kind"),
            OnChoosing::Shows(_) => t!("atlas-chooser-show"),
            _ => return None,
        })
    }
}

/// An entry of the list of kinds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shown {
    /// The files of all the program's kinds.
    Together,
    /// Those of the kind at this place among them.
    Kind(usize),
    /// Every file.
    All,
}

/// What is at the foot.
#[derive(Clone, Debug, PartialEq)]
enum Foot {
    /// The buttons, and what the program gets.
    Buttons,
    /// Whether the file is to be replaced that has the name.
    Replace(acts::Taken),
    /// The buttons, while the choice is on its way to the program.
    Sent,
}

/// What a chooser is for, and what the person said beside the files.
#[derive(Debug)]
pub struct Chooser {
    /// Its number, by which docd knows it.
    number: u64,
    how: How,
    /// What the program would have it called.
    title: Option<String>,
    /// The ID of the program, if it is confined: then it sees nothing but
    /// what is chosen.
    app: Option<String>,
    kinds: Vec<Kind>,
    /// The list of kinds, and which of them is chosen there.
    list: Vec<Shown>,
    shows: usize,
    looks: Looks,
    /// Whether the preview shows beside the files.
    preview: bool,
    /// The name to save under.
    name: String,
    foot: Foot,
    /// The number of what the person chose last, which is another one as soon
    /// as they turn to something else. What was looked up for the one before
    /// comes too late then.
    choice: u64,
    /// The place and the rows in it that this is about.
    about: (Where, Keys<Name>),
    /// What goes along with what is chosen, once docd said that.
    along: Vec<Along>,
    /// Why the program may not work in the folder that it would get.
    kept: Option<NotInPlace>,
    /// What the window was made of, which goes on until the program waits no
    /// longer.
    waits: Rc<RefCell<Option<WithEnd<Choosing>>>>,
}

impl Chooser {
    fn new(number: u64, asked: Choosing, begins: Where, common: &Common) -> Chooser {
        let Choosing { choose, app, .. } = asked;
        let each = (0..choose.kinds.len()).map(Shown::Kind);
        let list: Vec<_> = match &choose.how {
            How::Folder | How::FolderToRead | How::FolderInPlace => Vec::new(),
            How::Save(_) => each.collect(),
            How::One | How::Many => {
                let together = (each.len() > 1).then_some(Shown::Together);
                let all = (each.len() > 0).then_some(Shown::All);
                together.into_iter().chain(each).chain(all).collect()
            }
        };
        let name = match &choose.how {
            How::Save(name) => name.clone(),
            _ => String::new(),
        };
        let of_name = choose.kinds.iter().position(|kind| has_ending(&name, kind));
        let is_pictures = class(&choose.kinds) == Some(Class::Picture);
        Chooser {
            number,
            looks: Looks::new(common, is_pictures && !matches!(choose.how, How::Save(_))),
            preview: false,
            how: choose.how,
            title: choose.title,
            app,
            kinds: choose.kinds,
            list,
            shows: of_name.unwrap_or(0),
            name,
            foot: Foot::Buttons,
            choice: 0,
            about: (begins, Keys::new()),
            along: Vec::new(),
            kept: None,
            waits: Rc::default(),
        }
    }

    /// How it shows the files of `place`.
    #[must_use]
    pub fn view(&self, place: &Where) -> &View {
        self.looks.of(place)
    }

    /// The same, to be changed.
    pub fn view_mut(&mut self, place: &Where) -> &mut View {
        self.looks.of_mut(place)
    }

    /// Whether the preview shows beside the files. Another chooser begins
    /// without it, whatever the person has in the windows of Atlas, since
    /// there is little room beside the files.
    #[must_use]
    pub fn has_preview(&self) -> bool {
        self.preview
    }

    /// Shows the preview, or hides it.
    pub fn toggle_preview(&mut self) {
        self.preview = !self.preview;
    }

    /// Which files it shows.
    #[must_use]
    pub fn only(&self) -> Only {
        let endings = |kinds: &[Kind]| {
            Only::Endings(kinds.iter().flat_map(|kind| kind.endings.iter().cloned()).collect())
        };
        match (&self.how, self.list.get(self.shows)) {
            (How::Folder | How::FolderToRead | How::FolderInPlace, _) => Only::Folders,
            // What is there already is seen, whatever is saved.
            (How::Save(_), _) | (_, None | Some(Shown::All)) => Only::All,
            (_, Some(Shown::Together)) => endings(&self.kinds),
            (_, Some(&Shown::Kind(at))) => endings(&self.kinds[at..=at]),
        }
    }

    /// Whether there is one choice at the most.
    #[must_use]
    pub fn takes_one(&self) -> bool {
        self.how != How::Many
    }

    /// Whether the person gives a new file its name here.
    fn saves(&self) -> bool {
        matches!(self.how, How::Save(_))
    }

    /// The kind to save as.
    fn kind(&self) -> Option<&Kind> {
        match self.list.get(self.shows) {
            Some(&Shown::Kind(at)) => self.kinds.get(at),
            _ => None,
        }
    }

    /// The name that was typed, with the ending of its kind if it has none.
    fn full_name(&self) -> String {
        let name = self.name.trim();
        let ending = self.kind().and_then(|kind| kind.endings.first());
        match ending {
            Some(ending) if !name.is_empty() && stem_and_ending(name).1.is_empty() => {
                format!("{name}.{ending}")
            }
            _ => name.to_owned(),
        }
    }

    /// The person is at something else than what they chose: no question about
    /// that is left. What is on its way to the program goes there.
    fn thinks_again(&mut self) {
        self.choice += 1;
        if self.foot != Foot::Sent {
            self.foot = Foot::Buttons;
        }
    }

    /// `name` was typed. The kind follows an ending that is one of a kind.
    fn named(&mut self, name: String) {
        let has =
            |shown: &Shown| matches!(shown, Shown::Kind(at) if has_ending(&name, &self.kinds[*at]));
        if !self.kind().is_some_and(|kind| has_ending(&name, kind))
            && let Some(at) = self.list.iter().position(has)
        {
            self.shows = at;
        }
        self.name = name;
        self.thinks_again();
    }

    /// The entry at `at` of the list of kinds was chosen. The ending of the
    /// name follows it.
    fn turn_to(&mut self, at: usize) {
        self.shows = at.min(self.list.len().saturating_sub(1));
        let ending = self.kind().and_then(|kind| Some((kind, kind.endings.first()?)));
        if self.saves()
            && let Some((kind, ending)) = ending
            && !has_ending(&self.name, kind)
            && !self.name.trim().is_empty()
        {
            let (stem, _) = stem_and_ending(&self.name);
            self.name = format!("{stem}.{ending}");
        }
        self.thinks_again();
    }
}

/// Whether the name `name` has one of the endings of `kind`.
fn has_ending(name: &str, kind: &Kind) -> bool {
    kind.endings.iter().any(|ending| file_kit::list::ends(name, ending))
}

/// What all files with the endings of `kinds` are for, if that is one thing.
fn class(kinds: &[Kind]) -> Option<Class> {
    let endings = kinds.iter().flat_map(|kind| &kind.endings);
    let mut classes =
        endings.map(|ending| kinds::of(&format!("a.{ending}"), What::File, None).class());
    let first = classes.next()?;
    classes.all(|class| class == first).then_some(first)
}

/// Where the person begins: in the folder that docd names, if it is still
/// there, or else in the one that what is asked for is usually in.
fn begins(asked: &Choosing, common: &Common) -> Where {
    let word = match class(&asked.choose.kinds) {
        Some(Class::Picture) => "pictures",
        Some(Class::Song) => "music",
        Some(Class::Video) => "videos",
        _ => "documents",
    };
    let folder = asked.folder.clone().filter(|path| paths::is_folder(path));
    let folder =
        folder.or_else(|| common.places().of_word(word).filter(|path| paths::is_folder(path)));
    Where::Folder(folder.unwrap_or_else(|| common.places().home().to_owned()))
}

impl Atlas {
    /// The window that `asked`, chooser `number`, is to show, until `waits`
    /// ends.
    fn choosing(
        common: Shared<Common>,
        kept: Shared<Kept>,
        number: u64,
        asked: Choosing,
        waits: Told<Choosing>,
    ) -> Window<Atlas> {
        let over = asked.choose.window.clone();
        let (place, chooser) = {
            let common = common.get();
            let place = begins(&asked, &common);
            (place.clone(), Chooser::new(number, asked, place, &common))
        };
        *chooser.waits.borrow_mut() = Some(waits.with_end());
        let pane = Pane::at(place, Left::default(), &common.get());
        let halves = Halves::of(pane);
        let atlas = Atlas::made(common, kept, halves, Some(Box::new(chooser)));
        Window::new(atlas).size(SIZE.0, SIZE.1).min_size(LEAST.0, LEAST.1).over(over)
    }

    /// Whether the keyboard is in the files as the window opens, and not in
    /// the name of one to save.
    pub(crate) fn begins_in_files(&self) -> bool {
        self.chooser.as_ref().is_none_or(|chooser| !chooser.saves())
    }

    /// Hears of it when the program waits no longer.
    pub(crate) fn chooser_waits(&self) -> Option<Subscription<AtlasCommand>> {
        let chooser = self.chooser.as_ref()?;
        let (waits, number) = (Rc::clone(&chooser.waits), chooser.number);
        let docd = self.common.get().docd().clone();
        let waits = move || waits.take().unwrap_or_else(|| docd.choosing(number).with_end());
        let news = subscription::stream(("atlas.chooser", number), waits);
        Some(news.map(|asked: Option<Choosing>| {
            AtlasCommand::Choosing(asked.map_or(OnChoosing::Gone, |_| OnChoosing::Heard))
        }))
    }
}

/// The window of the chooser that `link` names, if a program waits for it.
pub(crate) fn of_link(link: &dukui::Url) -> Option<Window<Atlas>> {
    of_number(link.path().trim_matches('/').parse().ok()?)
}

fn of_number(number: u64) -> Option<Window<Atlas>> {
    let common = Shared::<Common>::of_app();
    let mut waits = common.get().docd().choosing(number);
    let asked = waits.wait(WAITS)?;
    Some(Atlas::choosing(common, Shared::of_app(), number, asked, waits))
}

/// What the kind `kind` is called where a file is saved: "Text document
/// (.txt)".
fn kind_words(kind: &Kind) -> Text {
    let endings: Vec<_> = kind.endings.iter().map(|ending| format!(".{ending}")).collect();
    let name = format::file_name(&kind.name).into_owned();
    t!("atlas-chooser-kind-endings", name = name, endings = endings.join(", "))
}
