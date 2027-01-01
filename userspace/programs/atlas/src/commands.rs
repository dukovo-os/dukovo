// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Everything that reaches a window of Atlas.
//!
//! What a person can do is a [`Does`] of file-kit, whichever way they ask for
//! it, and has the same name in the log, the palette and the window of keys:
//!
//! - A key is an [`AtlasCommand::Key`], and is about the folder in use. The
//!   window offers each of them ([`AtlasCommand::keyed`]); the table of keys
//!   is file-kit's.
//! - A line of a menu or a button of the command bar is an
//!   [`AtlasCommand::Line`], with the words it had there and what it is
//!   [`About`].
//!
//! The rest is what the parts of the window say when they are used: a row
//! was opened, a field was typed into, a reader found something.

use std::sync::LazyLock;

use dukui::prelude::*;
use dukui::{Attributes, ColumnLayout, Edit, Visible};
use file_kit::earlier::{Back, Past, Was};
use file_kit::list::News;
use file_kit::menus::{Around, Does, Line};
use file_kit::names::Name;
use file_kit::order::Column;
use file_kit::places::{Places, Where};
use file_kit::views;
use file_kit::work::{Failure, Step, Thrown};
use file_work::plan::{Act, Item as Planned};
use file_work::said::Why;
use settings_file::files::{Files, Look};
use uninstall::Data;

use crate::address::beneath::Beneath;
use crate::address::field::Astray;
use crate::app::Asked;
use crate::bring_in::PhotosCommand;
use crate::choosing::OnChoosing;
use crate::connecting::OnConnecting;
use crate::held::{Chosen, Held};
use crate::history::Along;
use crate::listed::ListId;
use crate::network::OnNetwork;
use crate::opening::OnOpening;
use crate::opening::install::{InstallFor, OnInstall};
use crate::opening::with::OnWith;
use crate::packing::{ArchiveKind, OnPacking};
use crate::pane::{Moments, PaneId};
use crate::preview::{OnPeek, OnPreview};
use crate::properties::PropertiesLevel;
use crate::questions::{Question, Reply};
use crate::recent_row::OnLately;
use crate::rename_many::OnNames;
use crate::searching::OnSearch;
use crate::sharing::{NetworkLevel, OnSharing};
use crate::sidebar::OnSidebar;
use crate::tabs::TabId;
use crate::uninstalling::OnUninstall;
use file_kit::paste::Came;

/// What reaches a window.
#[derive(Clone, Debug, PartialEq)]
pub enum AtlasCommand {
    /// A key, for the folder in use.
    Key(Does),
    /// A line of a menu or a button, as it stood when it was drawn.
    Line(Box<Line>, About),
    /// A line that is made from what is there, such as a folder of a menu
    /// of the address.
    Choice(Box<Choice>),
    /// Atlas was opened with this from outside.
    Came(Opened),
    /// That is this.
    Show(Asked),
    /// Something about where a pane is.
    Pane(PaneId, Said),
    /// Something on the page of a pane that brings in photos.
    Photos(PaneId, PhotosCommand),
    /// Something in a list of files.
    List(ListId, OnList),
    /// Something in the row of recent files above the home folder.
    Lately(OnLately),
    /// Something with a tab.
    Tab(TabId, OnTab),
    /// Something in the sidebar.
    Sidebar(OnSidebar),
    /// A favorite was looked for that was pressed.
    ToFavorite {
        /// Its place.
        place: Where,
        /// The list that the person looked at then: at another one they
        /// have gone elsewhere meanwhile.
        from: ListId,
        /// Whether it is not there.
        is_gone: bool,
    },
    /// Files were dropped for this place.
    Dropped(Where, DropData),
    /// A tab is to open at this place, behind the one in front.
    OpenTab(Where),
    /// The work with this number in docd's list is to stop.
    StopWork(u64),
    /// docd took what was said to some work, or why it did not.
    Told(Result<(), Failure>),
    /// The menu of a part of the window is to open.
    Opens(MenuOf),
    /// Nothing: a row was let go of that stands for the place in use.
    Nothing,
    /// What docd says to the work with this number.
    Work(u64, Step),
    /// The files of the clipboard, or none, are to come into a folder.
    Pasted(Came),
    /// A menu or a dialog opened in front of the window, or none is there.
    Covered(bool),
    /// What was chosen goes to this folder, if one was chosen for it.
    SendTo(Act, Held, Option<String>),
    /// The link is to lead to the file at this path, if one was chosen.
    PointLink(Planned, Option<String>),
    /// An answer to the question in front.
    Reply(Reply),
    /// Something in the sheet with one field.
    Sheet(OnSheet),
    /// Something with the names of several files.
    Names(OnNames),
    /// Something in the sheet that packs files.
    Packing(OnPacking),
    /// The archives at these paths go into this folder, if one was chosen.
    Unpack(Vec<String>, Option<String>),
    /// Something in the sheet that uninstalls an app.
    Uninstalling(OnUninstall),
    /// Something of files that are opened, or of a sheet for that.
    Opening(OnOpening),
    /// Something of other computers.
    Network(OnNetwork),
    /// Something in the sheet that connects to one.
    Connecting(OnConnecting),
    /// Something in the sheet that shares a folder.
    Sharing(OnSharing),
    /// Something in the preview of a file.
    Previewed(OnPreview),
    /// Something came back from the look into the file that is chosen.
    Peek(OnPeek),
    /// The picture that was chosen is the wallpaper now, or why not.
    Papered(Result<(), Text>),
    /// Files are off the list of recent ones, or why not.
    Forgot(Result<(), Failure>),
    /// Opens this page of the settings.
    OpenSettings(&'static str),
    /// Something in the chooser of a program.
    Choosing(OnChoosing),
    /// The program with this number, which uses a drive that is to be
    /// ejected, has a window, or has none.
    HasWindow(u32, bool),
    /// This is to be asked, now that what it says is known.
    Ask(Question),
    /// docd was asked for this many names that the work with the number in
    /// its list needs and that are taken: the person is to say what becomes
    /// of them, unless they need not.
    AskNames {
        /// The number of the work.
        job: u64,
        /// How many names.
        count: u64,
        /// Whether docd has its answer.
        is_answered: bool,
    },
    /// Versions of files are to go back, by this work.
    Return(Result<Back, Text>),
    /// Undo in the bar at the bottom, for the act with this number.
    TakeBack(u64),
    /// Something that all windows share changed.
    Shared,
    /// The phone with this folder was let go of, or why it was not.
    Disconnected(String, Result<(), Why>),
    /// It is the next day.
    Day(DateTime),
    /// The person has read a line that shows once.
    Read(Notice),
}

/// A line of a menu that is made from what is there.
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    /// Its words.
    pub words: Text,
    /// Its icon, if it has one.
    pub icon: Option<&'static str>,
    /// What it does.
    pub then: AtlasCommand,
}

/// What a line of a menu is about.
#[derive(Clone, Debug, PartialEq)]
pub enum About {
    /// What is chosen in the folder in use.
    Chosen,
    /// What was chosen in a folder as its menu opened there, whichever is in
    /// use by the time that a line of the menu is.
    These(Chosen),
    /// The folder whose empty part the menu was opened on, whatever is chosen
    /// in it.
    Folder(ListId),
    /// The place that the menu was opened on.
    Place(Where),
    /// The tab that the menu was opened on.
    Tab(TabId),
    /// The drive that the menu was opened on, by its device.
    Drive(String),
    /// The file in the row above the home folder that the menu was opened
    /// on.
    Lately(Name),
}

/// A part of the window whose menu a press opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MenuOf {
    /// The arrow behind the step with this number of a pane's address; the
    /// arrow before the first step is 0.
    Arrow(PaneId, usize),
    /// The dots in place of the steps that a pane's address has no room for.
    Dots(PaneId),
    /// How a pane's folder is sorted.
    Sort(PaneId),
    /// The kinds that a pane can look for.
    Kinds(PaneId),
    /// The days that it can look for.
    Days(PaneId),
    /// The sizes that it can look for.
    Sizes(PaneId),
    /// What becomes of files that were dropped with the other button.
    Dropped,
    /// Which photos of a phone show in a pane.
    PhotosShown(PaneId),
    /// What the folders are for that they go into.
    PhotosFolders(PaneId),
}

/// What is said of a tab.
#[derive(Clone, Debug, PartialEq)]
pub enum OnTab {
    /// The drag of it ended: taken where it was let go, or not.
    Dragged(bool),
    /// It was let go off the windows, to have a window of its own.
    LetGo,
    /// It is to show.
    Show,
    /// It is to close.
    Close,
    /// It is to stand at this place in the row.
    MoveTo(usize),
    /// Files were dropped on it.
    Dropped(DropData),
}

/// What is said in the sheet with one field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OnSheet {
    /// This was typed.
    Typed(String),
    /// Enter, or the first button.
    Done,
    /// Escape, or Cancel.
    Leave,
}

/// A line above the folder that the person can close.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Notice {
    /// What the keys do, for somebody new here.
    Greeting,
    /// Something was not written.
    Unwritten,
    /// Something could not be done.
    Trouble,
}

/// What is said of a pane.
#[derive(Clone, Debug, PartialEq)]
pub enum Said {
    /// The person turned to it.
    Turned,
    /// The icons are to have this size, in points.
    Sized(f64),
    /// It is to go there.
    Go(Where),
    /// It is to go so many places along its history.
    Walk(Along, usize),
    /// The folder does not answer, and the person waits no longer.
    Stop,
    /// The folder with this path, which is gone, is this in the Trash.
    Thrown(Option<(String, Thrown)>),
    /// The folder that is gone is to be put back out of the Trash.
    PutBack,
    /// It is this late while it looks as administrator.
    LookedUntil(DateTime),
    /// The person looks as administrator no longer.
    StopLooking,
    /// Its address is to be written, or was.
    Address(OnAddress),
    /// It is to look for something.
    Search(OnSearch),
    /// The folder at this path is to show as it was last.
    LookBack(String),
    /// The past of that folder, or why it cannot be read.
    Past(Result<Past<Was>, Text>),
    /// The folder that it shows as it was is to show as of this moment.
    TurnTime(Was),
    /// The moments that it can show its folder at, if they can be read.
    Moments(Option<Moments>),
}

/// What is said in a list of files.
#[derive(Clone, Debug, PartialEq)]
pub enum OnList {
    /// Its reader found something.
    News(News),
    /// These rows are on the screen.
    Seen(Visible<Name>),
    /// The person turned to it.
    Turned,
    /// The arrow key toward the column before it was pressed, or toward the
    /// one behind it.
    Across(bool),
    /// Other rows were chosen.
    Select(SelectionChange<Name>),
    /// A row was opened.
    Open(Name),
    /// A row was pressed with the middle button.
    OpenBehind(Name),
    /// The order was changed with a header.
    Sorted(Sorts<Column>),
    /// The columns were moved, taken away or made wider.
    Columns(ColumnLayout),
    /// A row was given this name.
    Renamed(Name, String),
    /// The field for the name of a row closed with nothing done.
    KeptName(Name),
    /// Files were dropped on a row or beside them all.
    Dropped(DropData),
    /// The wheel was turned with Ctrl held, by so many steps.
    Zoomed(i32),
}

/// What is said in the field of the address.
#[derive(Clone, Debug, PartialEq)]
pub enum OnAddress {
    /// The steps become a field.
    Edit,
    /// This was typed.
    Typed(String),
    /// The arrow behind the step with this number was pressed, to list the
    /// folders in this one.
    Beneath(usize, Where),
    /// What it lists.
    Listed(usize, Vec<Beneath>),
    /// Enter: go there.
    Enter,
    /// Escape, or a press elsewhere: the steps come back.
    Leave,
    /// What the folders hold that the typed path is in, for this text.
    Found(String, Vec<String>),
    /// Where the typed path leads, or why nowhere.
    Leads(Result<Arrived, Astray>),
    /// Why it leads nowhere was read. What was typed stays, to be mended.
    Read,
}

/// Where a path that was typed leads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Arrived {
    /// The place.
    pub at: Where,
    /// The file in it that was named, to be chosen.
    pub chosen: Option<Name>,
}

impl AtlasCommand {
    /// A line of a menu with the words `words` that does `then`.
    #[must_use]
    pub fn choice(
        words: Text,
        icon: impl Into<Option<&'static str>>,
        then: AtlasCommand,
    ) -> AtlasCommand {
        AtlasCommand::Choice(Box::new(Choice { words, icon: icon.into(), then }))
    }

    /// The line `line`, about `about`.
    #[must_use]
    pub fn line(line: &Line, about: &About) -> AtlasCommand {
        AtlasCommand::Line(Box::new(line.clone()), about.clone())
    }

    /// Everything that has a key, for the window to offer.
    pub fn keyed() -> impl Iterator<Item = AtlasCommand> {
        let looks = Look::WORDS.map(|(_, look)| Does::Look(look));
        let all = Does::PLAIN.iter().cloned().chain(looks);
        all.filter(|does| !does.keys().is_empty()).map(AtlasCommand::Key)
    }

    /// The same for the window of a chooser.
    pub fn keyed_in_chooser() -> impl Iterator<Item = AtlasCommand> {
        AtlasCommand::keyed().filter(|key| key.does().is_some_and(Does::is_for_chooser))
    }

    /// What it does, if it is something a person can ask for by name.
    fn does(&self) -> Option<&Does> {
        match self {
            AtlasCommand::Key(does) => Some(does),
            AtlasCommand::Line(line, _) => Some(&line.does),
            _ => None,
        }
    }
}

impl Commands for AtlasCommand {
    fn id(&self) -> &'static str {
        match self {
            AtlasCommand::Key(does) => does.command(),
            AtlasCommand::Line(line, _) => line.does.command(),
            AtlasCommand::Choice(_) => "atlas.choice",
            AtlasCommand::Came(_) => "atlas.came",
            AtlasCommand::Show(_) => "atlas.show",
            AtlasCommand::Pasted(_) => "atlas.pasted",
            AtlasCommand::Covered(_) => "atlas.covered",
            AtlasCommand::SendTo(..) => "atlas.send-to",
            AtlasCommand::PointLink(..) => "atlas.point-link",
            AtlasCommand::Reply(..) => "atlas.reply",
            AtlasCommand::Sheet(_) => "atlas.sheet",
            AtlasCommand::Names(_) => "atlas.names",
            AtlasCommand::Packing(_) => "atlas.packing",
            AtlasCommand::Unpack(..) => "atlas.unpack",
            AtlasCommand::Uninstalling(_) => "atlas.uninstalling",
            AtlasCommand::Photos(..) => "atlas.photos",
            AtlasCommand::Opening(_) => "atlas.opening",
            AtlasCommand::Network(_) => "atlas.network",
            AtlasCommand::Connecting(_) => "atlas.connecting",
            AtlasCommand::Sharing(_) => "atlas.sharing",
            AtlasCommand::Previewed(_) => "atlas.previewed",
            AtlasCommand::Peek(_) => "atlas.peek",
            AtlasCommand::Papered(_) => "atlas.papered",
            AtlasCommand::Forgot(_) => "atlas.forgot",
            AtlasCommand::OpenSettings(_) => "atlas.open-settings",
            AtlasCommand::Choosing(_) => "atlas.choosing",
            AtlasCommand::Pane(..) => "atlas.pane",
            AtlasCommand::List(..) => "atlas.list",
            AtlasCommand::Lately(_) => "atlas.lately",
            AtlasCommand::Tab(..) => "atlas.tab",
            AtlasCommand::Sidebar(_) => "atlas.sidebar",
            AtlasCommand::ToFavorite { .. } => "atlas.to-favorite",
            AtlasCommand::Dropped(..) => "atlas.dropped",
            AtlasCommand::OpenTab(_) => "atlas.open-tab",
            AtlasCommand::StopWork(_) => "atlas.stop-work",
            AtlasCommand::Told(_) => "atlas.told",
            AtlasCommand::Opens(_) => "atlas.opens",
            AtlasCommand::Nothing => "atlas.nothing",
            AtlasCommand::HasWindow(..) => "atlas.has-window",
            AtlasCommand::Ask(_) => "atlas.ask",
            AtlasCommand::Work(..) => "atlas.work",
            AtlasCommand::TakeBack(_) => "atlas.take-back",
            AtlasCommand::AskNames { .. } => "atlas.ask-names",
            AtlasCommand::Return(_) => "atlas.return",
            AtlasCommand::Shared => "atlas.shared",
            AtlasCommand::Disconnected(..) => "atlas.disconnected",
            AtlasCommand::Day(_) => "atlas.day",
            AtlasCommand::Read(_) => "atlas.read",
        }
    }

    fn attributes(&self) -> Attributes {
        if let AtlasCommand::Choice(choice) = self {
            let attributes = Attributes::new().internal();
            return match choice.icon {
                Some(icon) => attributes.icon(icon),
                None => attributes,
            };
        }
        if let AtlasCommand::Reply(reply) = self
            && reply.is_for_good()
        {
            return Attributes::new().internal().destructive();
        }
        // A command of DukUI's own is never asked whether it can run: the
        // buttons that wait for something typed are not such.
        if matches!(
            self,
            AtlasCommand::Sheet(OnSheet::Done)
                | AtlasCommand::Names(OnNames::Done(_))
                | AtlasCommand::Photos(_, PhotosCommand::BringIn(_))
        ) {
            return Attributes::new();
        }
        match self {
            AtlasCommand::Uninstalling(OnUninstall::Go { everyones: true }) => {
                return Attributes::new().icon("shield");
            }
            AtlasCommand::Uninstalling(OnUninstall::Go { .. } | OnUninstall::Leave) => {
                return Attributes::new();
            }
            AtlasCommand::Opening(said) if said.words().is_some() => {
                let asks = matches!(said, OnOpening::Install(OnInstall::Go(InstallFor::Everyone)));
                let attributes = Attributes::new();
                return if asks { attributes.icon("shield") } else { attributes };
            }
            AtlasCommand::Packing(_) => return Attributes::new(),
            AtlasCommand::Connecting(said) if said.words().is_some() => return Attributes::new(),
            AtlasCommand::Sharing(said) if said.words().is_some() => {
                let attributes = Attributes::new();
                let asks = said.asks_administrator();
                return if asks { attributes.icon("shield") } else { attributes };
            }
            AtlasCommand::Choosing(OnChoosing::Cancel) => {
                return Attributes::new().shortcuts(&["Escape"]);
            }
            AtlasCommand::Choosing(said) if said.words().is_some() => return Attributes::new(),
            _ => {}
        }
        if let AtlasCommand::Line(line, _) = self {
            return line.attributes();
        }
        let Some(does) = self.does() else { return Attributes::new().internal() };
        let attributes = Attributes::new().shortcuts(does.keys());
        let attributes =
            if does.is_for_files() { attributes.not_while_typing() } else { attributes };
        let attributes = match does.icon() {
            Some(icon) => attributes.icon(icon),
            None => attributes,
        };
        match does.standard() {
            Some(standard) => attributes.standard(standard.id()),
            None => attributes,
        }
    }

    fn message(&self) -> Option<Text> {
        match self {
            AtlasCommand::Key(does) => Some(words(does)),
            AtlasCommand::Line(line, _) => Some(line.words.clone()),
            AtlasCommand::Choice(choice) => Some(choice.words.clone()),
            AtlasCommand::Sheet(OnSheet::Done) => Some(t!("atlas-sheet-done")),
            AtlasCommand::Sheet(OnSheet::Leave) => Some(t!("atlas-reply-cancel")),
            AtlasCommand::Names(said) => said.words(),
            AtlasCommand::Packing(said) => Some(said.words()),
            AtlasCommand::Photos(_, said) => said.words(),
            AtlasCommand::Uninstalling(said) => said.words(),
            AtlasCommand::Opening(said) => said.words(),
            AtlasCommand::Connecting(said) => said.words(),
            AtlasCommand::Sharing(said) => said.words(),
            AtlasCommand::Choosing(said) => said.words(),
            AtlasCommand::StopWork(_) => Some(t!("atlas-stop")),
            AtlasCommand::TakeBack(_) => Some(t!("atlas-take-back")),
            AtlasCommand::Read(_) => Some(t!("atlas-read")),
            AtlasCommand::Pane(_, Said::StopLooking) => Some(t!("atlas-end-now")),
            AtlasCommand::Pane(_, Said::Sized(_)) => Some(t!("atlas-icon-size")),
            _ => None,
        }
    }
}

/// The words of `does` where nothing is around, as the palette and the
/// window of keys have them.
pub(crate) fn words(does: &Does) -> Text {
    static NOWHERE: LazyLock<(Places, Where, views::View)> = LazyLock::new(|| {
        let places = Places::new("/");
        let view = views::first(&Where::Computer, &Files::default(), &places);
        (places, Where::Computer, view)
    });
    let (places, at, view) = &*NOWHERE;
    Around::new(places, at, view).line(does.clone()).words
}

impl SetsValue<String> for AtlasCommand {
    fn with_value(self, value: String) -> AtlasCommand {
        match self {
            AtlasCommand::Pane(pane, Said::Address(OnAddress::Typed(_))) => {
                AtlasCommand::Pane(pane, Said::Address(OnAddress::Typed(value)))
            }
            AtlasCommand::Pane(pane, Said::Search(OnSearch::Typed(_))) => {
                AtlasCommand::Pane(pane, Said::Search(OnSearch::Typed(value)))
            }
            AtlasCommand::Sheet(OnSheet::Typed(_)) => AtlasCommand::Sheet(OnSheet::Typed(value)),
            AtlasCommand::Names(OnNames::Typed(field, _)) => {
                AtlasCommand::Names(OnNames::Typed(field, value))
            }
            AtlasCommand::Packing(OnPacking::Name(_)) => {
                AtlasCommand::Packing(OnPacking::Name(value))
            }
            AtlasCommand::Opening(OnOpening::With(OnWith::Find(_))) => {
                AtlasCommand::Opening(OnOpening::With(OnWith::Find(value)))
            }
            AtlasCommand::Connecting(OnConnecting::Typed(_)) => {
                AtlasCommand::Connecting(OnConnecting::Typed(value))
            }
            AtlasCommand::Connecting(OnConnecting::Name(_)) => {
                AtlasCommand::Connecting(OnConnecting::Name(value))
            }
            AtlasCommand::Sharing(_) => AtlasCommand::Sharing(OnSharing::Name(value)),
            AtlasCommand::Choosing(_) => AtlasCommand::Choosing(OnChoosing::Name(value)),
            other => other,
        }
    }
}

impl SetsValue<Edit> for AtlasCommand {
    fn with_value(self, value: Edit) -> AtlasCommand {
        match self {
            AtlasCommand::Peek(OnPeek::Read(_)) => AtlasCommand::Peek(OnPeek::Read(value)),
            other => other,
        }
    }
}

impl SetsValue<bool> for AtlasCommand {
    fn with_value(self, value: bool) -> AtlasCommand {
        AtlasCommand::Opening(match self {
            AtlasCommand::Photos(pane, said) => {
                return AtlasCommand::Photos(pane, said.with_tick(value));
            }
            AtlasCommand::Packing(OnPacking::Throw(_)) => {
                return AtlasCommand::Packing(OnPacking::Throw(value));
            }
            AtlasCommand::Connecting(OnConnecting::Keep(_)) => {
                return AtlasCommand::Connecting(OnConnecting::Keep(value));
            }
            AtlasCommand::Connecting(OnConnecting::Remember(_)) => {
                return AtlasCommand::Connecting(OnConnecting::Remember(value));
            }
            AtlasCommand::Sharing(said) => {
                return AtlasCommand::Sharing(match said {
                    OnSharing::Through(_) => OnSharing::Through(value),
                    OnSharing::On(_) => OnSharing::On(value),
                    OnSharing::Here(_) => OnSharing::Here(value),
                    OnSharing::Smb(_) => OnSharing::Smb(value),
                    OnSharing::Nfs(_) => OnSharing::Nfs(value),
                    other => other,
                });
            }
            AtlasCommand::Opening(OnOpening::With(OnWith::Always(_, words))) => {
                OnOpening::With(OnWith::Always(value, words))
            }
            AtlasCommand::Opening(OnOpening::Install(OnInstall::Trash(_))) => {
                OnOpening::Install(OnInstall::Trash(value))
            }
            other => return other,
        })
    }
}

impl SetsValue<Option<String>> for AtlasCommand {
    fn with_value(self, value: Option<String>) -> AtlasCommand {
        match self {
            AtlasCommand::Photos(pane, PhotosCommand::To(_)) => {
                AtlasCommand::Photos(pane, PhotosCommand::To(value))
            }
            other => other,
        }
    }
}

impl SetsValue<ArchiveKind> for AtlasCommand {
    fn with_value(self, value: ArchiveKind) -> AtlasCommand {
        AtlasCommand::Packing(OnPacking::Kind(value))
    }
}

impl SetsValue<Secret> for AtlasCommand {
    fn with_value(self, value: Secret) -> AtlasCommand {
        match self {
            AtlasCommand::Connecting(_) => AtlasCommand::Connecting(OnConnecting::Password(value)),
            _ => AtlasCommand::Packing(OnPacking::Password(value)),
        }
    }
}

impl SetsValue<PropertiesLevel> for AtlasCommand {
    fn with_value(self, value: PropertiesLevel) -> AtlasCommand {
        match self {
            AtlasCommand::Sharing(OnSharing::Level(whom, _)) => {
                AtlasCommand::Sharing(OnSharing::Level(whom, value))
            }
            other => other,
        }
    }
}

impl SetsValue<NetworkLevel> for AtlasCommand {
    fn with_value(self, value: NetworkLevel) -> AtlasCommand {
        AtlasCommand::Sharing(OnSharing::Can(value))
    }
}

impl SetsValue<InstallFor> for AtlasCommand {
    fn with_value(self, value: InstallFor) -> AtlasCommand {
        AtlasCommand::Opening(OnOpening::Install(OnInstall::Whose(value)))
    }
}

impl SetsValue<Data> for AtlasCommand {
    fn with_value(self, value: Data) -> AtlasCommand {
        AtlasCommand::Uninstalling(OnUninstall::Data(value))
    }
}

impl SetsValue<f64> for AtlasCommand {
    fn with_value(self, value: f64) -> AtlasCommand {
        match self {
            AtlasCommand::Pane(pane, Said::Sized(_)) => {
                AtlasCommand::Pane(pane, Said::Sized(value))
            }
            other => other,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use dukui::Commands;

    use super::AtlasCommand;

    #[test]
    fn no_two_commands_have_one_key() {
        let mut keys = HashMap::new();
        for command in AtlasCommand::keyed() {
            for key in command.attributes().shortcuts {
                let before = keys.insert(*key, command.id());
                assert_eq!(before, None, "{key} has two meanings");
            }
        }
        assert!(keys.len() > 45, "{} keys", keys.len());
    }
}
