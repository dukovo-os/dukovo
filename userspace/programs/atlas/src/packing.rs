// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Packing files into an archive and unpacking one. A sheet asks how files
//! are packed: the name, the kind, a password, and whether the files go to
//! the Trash after.
//!
//! The name and the kind follow each other: another kind gives the name its
//! ending, and an ending that is typed chooses its kind.

use dukui::format;
use dukui::prelude::*;
use file_kit::archives;
use file_kit::naming::{self, wrong};
use file_work::archive::{Format, Pack, Password};
use file_work::join;
use file_work::names::Names;
use file_work::plan::Item as Planned;

use crate::commands::AtlasCommand;
use crate::window::{Atlas, Sheet};

/// How wide the sheet is, and how wide the words before a field are at least.
const WIDTH: f64 = 467.0;
const LABEL: f64 = 87.0;

/// The kinds of archives, as the sheet offers them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, CommandArg)]
pub enum ArchiveKind {
    /// ZIP.
    Zip,
    /// TAR.ZST.
    TarZst,
    /// 7Z.
    SevenZ,
}

impl From<Format> for ArchiveKind {
    fn from(format: Format) -> ArchiveKind {
        match format {
            Format::Zip => ArchiveKind::Zip,
            Format::TarZst => ArchiveKind::TarZst,
            Format::SevenZ => ArchiveKind::SevenZ,
        }
    }
}

impl From<ArchiveKind> for Format {
    fn from(kind: ArchiveKind) -> Format {
        match kind {
            ArchiveKind::Zip => Format::Zip,
            ArchiveKind::TarZst => Format::TarZst,
            ArchiveKind::SevenZ => Format::SevenZ,
        }
    }
}

/// What is said in the sheet.
#[derive(Clone, Debug, PartialEq)]
pub enum OnPacking {
    /// The archive is to have this name.
    Name(String),
    /// It is to be of this kind.
    Kind(ArchiveKind),
    /// It is to open with this password, or without one if it is empty.
    Password(Secret),
    /// Whether what goes into it goes to the Trash after.
    Throw(bool),
    /// The first button.
    Go,
    /// Escape, or Cancel.
    Leave,
}

impl OnPacking {
    /// The words of the button or the field that says it.
    #[must_use]
    pub fn words(&self) -> Text {
        match self {
            OnPacking::Name(_) => t!("atlas-pack-name"),
            OnPacking::Kind(_) => t!("atlas-pack-kind"),
            OnPacking::Password(_) => t!("atlas-pack-password"),
            OnPacking::Throw(_) => t!("atlas-pack-throw"),
            OnPacking::Go => t!("atlas-pack-go"),
            OnPacking::Leave => t!("atlas-reply-cancel"),
        }
    }
}

/// The sheet while it is open.
#[derive(Clone, Debug)]
pub struct Packing {
    /// The paths of what goes into the archive.
    paths: Vec<String>,
    /// The same as the rows showed them, with what was seen of each.
    seen: Vec<Planned>,
    /// The name of the first of them.
    first: String,
    /// The folder that the archive goes into.
    folder: String,
    /// The names that are there, and which ones its drive takes.
    there: Vec<String>,
    rules: Names,
    name: String,
    format: Format,
    password: Secret,
    throw: bool,
}

impl Packing {
    /// The name of the field for the name, for the focus.
    pub const FIELD: &'static str = "atlas.packing";

    /// The sheet for what is at `paths`, whose first is called `first`, into
    /// an archive in `folder` that is called `stem`, or the next free name
    /// after that among those `there`.
    fn new(paths: Vec<String>, first: String, folder: String, stem: &str) -> Packing {
        let format = Format::Zip;
        Packing {
            paths,
            seen: Vec::new(),
            first,
            folder,
            there: Vec::new(),
            rules: Names::Any,
            name: format!("{stem}{}", format.ending()),
            format,
            password: Secret::default(),
            throw: false,
        }
    }

    /// The same in a folder with these names, on a drive with these `rules`.
    fn among(mut self, there: Vec<String>, rules: Names) -> Packing {
        self.there = there;
        self.rules = rules;
        while self.is_there(&self.name) {
            self.name = file_work::names::next(&self.name, false);
        }
        self
    }

    fn is_there(&self, name: &str) -> bool {
        self.there.iter().any(|there| there == name)
    }

    /// The name of the archive, whose ending may not be typed.
    fn whole_name(&self) -> String {
        if Format::of(&self.name) == Some(self.format) {
            self.name.clone()
        } else {
            archives::named(&self.name, self.format)
        }
    }

    /// Why the archive cannot be called as it says.
    fn wrong(&self) -> Option<Text> {
        if self.name.trim().is_empty() {
            return wrong("", self.rules);
        }
        let name = self.whole_name();
        let taken = || self.is_there(&name).then(|| naming::is_there(false));
        wrong(&name, self.rules).or_else(taken)
    }

    /// Whether `said` can be said now.
    #[must_use]
    pub fn state(&self, said: &OnPacking) -> CommandState {
        let refusal = match said {
            OnPacking::Password(_) if !self.format.locks() => Some(t!("atlas-pack-no-password")),
            OnPacking::Go => self.wrong(),
            _ => None,
        };
        refusal.map_or_else(CommandState::available, CommandState::unavailable)
    }

    /// The sheet's window.
    #[must_use]
    pub fn dialog(&self) -> Dialog<AtlasCommand> {
        let count = self.paths.len();
        let title = t!(
            "atlas-pack-title",
            count = count,
            name = format::file_name(&self.first).into_owned()
        );
        let says = AtlasCommand::Packing;
        let stem = self.name.len() - Format::of(&self.name).map_or(0, |its| its.ending().len());
        let name = text_field(&self.name, move |name| says(OnPacking::Name(name)))
            .selected_to(stem)
            .error(self.wrong())
            .on_submit(says(OnPacking::Go))
            .into_element()
            .id(Packing::FIELD);
        let kind = ArchiveKind::from(self.format);
        let kind = choice(kind, move |kind| says(OnPacking::Kind(kind))).radio_row();
        // A kind that cannot be locked keeps what was typed for another.
        let locks = self.format.locks();
        let password = if locks { self.password.clone() } else { Secret::default() };
        let password = password_field(&password, move |typed| says(OnPacking::Password(typed)))
            .content(Content::NewPassword)
            .placeholder(t!("atlas-pack-none"))
            .on_submit(says(OnPacking::Go))
            .into_element();
        let row = |said: OnPacking, field: Element<AtlasCommand>| {
            let words = said.words();
            let label = text(words.clone()).into_element().min_width(LABEL);
            vec![label, field.accessible_name(words).width(Length::Fill)]
        };
        let rows = [
            row(OnPacking::Name(String::new()), name),
            row(OnPacking::Kind(self.format.into()), kind.into_element()),
            vec![row![].into_element(), text(t!("atlas-pack-kinds")).caption().into_element()],
            row(OnPacking::Password(Secret::default()), password),
        ];
        let fields = grid([Length::Shrink, Length::Fill])
            .rows(rows)
            .into_element()
            .spacing(Space::Related)
            .align(Align::Center);
        let throw = toggle(self.throw, move |throw| says(OnPacking::Throw(throw)));
        dialog(col![text(title).heading(), fields, throw].spacing(Space::Unrelated))
            .width(WIDTH)
            .button(says(OnPacking::Go))
            .on_cancel(says(OnPacking::Leave))
    }

    /// What docd is asked for: the archive, as the sheet has it.
    fn pack(&self) -> Pack {
        let locks = self.format.locks() && !self.password.is_empty();
        Pack {
            format: self.format,
            locked: locks,
            password: locks.then(|| Password(self.password.expose_secret().to_owned())),
            throw: self.throw,
        }
    }
}

impl Atlas {
    /// Opens the sheet that asks how what is chosen is packed.
    pub(crate) fn compress(&mut self, cx: &mut Cx<Atlas>) {
        let pane = self.used();
        let chosen = pane.own().chosen_rows();
        let Some(first) = chosen.first() else { return };
        let Some(folder) = pane.own().folder_of(first).map(str::to_owned) else { return };
        let stem = archives::name_for(&first.name, first.is_folder(), chosen.len());
        let stem = cx.words(&stem);
        // What a search found is not all that is there: docd takes the next
        // free name then.
        let there = pane.keys().iter().map(ToString::to_string).collect();
        let rules = self.common.get().names_at(&folder);
        let sheet = Packing::new(self.chosen_paths(), first.name.to_string(), folder, &stem);
        let seen = self.held().planned(|_| None);
        self.sheet = Some(Sheet::Pack(Packing { seen, ..sheet.among(there, rules) }));
        cx.focus(Packing::FIELD);
    }

    /// Something was said in the sheet.
    pub(crate) fn in_packing(&mut self, said: OnPacking, cx: &mut Cx<Atlas>) {
        let Some(Sheet::Pack(sheet)) = &mut self.sheet else { return };
        match said {
            OnPacking::Name(name) => {
                sheet.format = Format::of(&name).unwrap_or(sheet.format);
                sheet.name = name;
            }
            OnPacking::Kind(kind) => {
                sheet.format = kind.into();
                sheet.name = archives::named(&sheet.name, sheet.format);
            }
            OnPacking::Password(password) => sheet.password = password,
            OnPacking::Throw(throw) => sheet.throw = throw,
            OnPacking::Go if sheet.wrong().is_some() => {}
            OnPacking::Go => {
                let to = join(&sheet.folder, &sheet.whole_name());
                let (act, mut items) = archives::packing(sheet.pack(), &sheet.paths, &to);
                for item in &mut items {
                    let row = sheet.seen.iter().find(|row| row.path == item.path);
                    item.seen = row.and_then(|row| row.seen);
                }
                self.sheet = None;
                self.ask(&act, items, cx);
            }
            OnPacking::Leave => self.sheet = None,
        }
    }

    /// Unpacks the archives at `paths` into the folder `into`, or each into
    /// the one that it is in.
    pub(crate) fn unpack(&mut self, paths: &[String], into: Option<&str>, cx: &mut Cx<Atlas>) {
        let (act, items) = archives::unpacking(paths, into);
        if !items.is_empty() {
            self.ask(&act, items, cx);
        }
    }

    /// Asks for the folder that what is at `paths` is unpacked into.
    pub(crate) fn ask_where_to_unpack(paths: Vec<String>, cx: &mut Cx<Atlas>) {
        let request = FolderRequest::new().title(t!("atlas-choose-extract"));
        cx.choose_folder(request, move |folder| {
            AtlasCommand::Unpack(paths, folder.as_ref().and_then(file_kit::paste::path_of))
        });
    }
}
