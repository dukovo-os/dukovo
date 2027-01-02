// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Every menu about files, as lists of lines: what each line does, its
//! words, its picture, its key, and why it cannot be used now.
//!
//! One thing has one menu, whoever shows it: Atlas, the desktop, the chooser
//! or the results of a search. The program tells what is around in an
//! [`Around`], and [`made`] has a function for each menu. What a line does
//! is a [`Does`], which the program carries out on what is chosen or on what
//! the menu was opened on.
//!
//! - A line for something that does not exist here is left out: "Open in a
//!   new tab" on a file. A line that cannot be used now stays, dimmed, and
//!   [`Line::refusal`] says why.
//! - [`Does::keys`] is the one table of keys. A program that has them as
//!   attributes of its commands compares the two in a test.
//! - The lines that the person took out of a menu go in [`Menu::without`],
//!   which the program calls before it shows one. [`edited`] has the menus
//!   and lines that can be edited so.
//!
//! A line that is missing or dimmed for no reason is explained here, by
//! `Around::refusal`.

mod around;
mod chooser;
mod desktop;
pub mod edited;
pub mod made;
pub mod shown;
pub mod templates;
#[cfg(test)]
mod tests;

use dukui::{Standard, Text, t};
use settings_file::files::Look;

pub use around::{Around, Goal};
pub use templates::{Template, made_folder as made_templates_folder, own_templates};

use crate::opening::is_line;
use crate::order::{Column, Groups};
use crate::phones::words::Action;

/// Writes [`Does`] with the ID, the picture and the keys of what has no
/// more to say than that.
macro_rules! does {
    ($($(#[$doc:meta])* $does:ident, $id:literal, $icon:expr, [$($key:literal),*];)*) => {
        /// What a line of a menu, a button or a key does.
        #[derive(Clone, Debug, PartialEq, Eq, Hash)]
        pub enum Does {
            $($(#[$doc])* $does,)*
            /// Copies what is chosen into the folder with this path.
            CopyInto(String),
            /// Moves what is chosen into the folder with this path.
            MoveInto(String),
            /// Makes a new file as this template is, by its path.
            NewFrom(String),
            /// Shows the folder in this view.
            Look(Look),
            /// Sorts by this column.
            Sort(Column),
            /// Whether the last comes first.
            Down(bool),
            /// Makes these groups.
            Group(Groups),
            /// Shows this column, or takes it away.
            ShowColumn(Column),
            /// Goes to the folder with this path.
            Go(String),
            /// Opens what is chosen with this app, by its launcher.
            OpenWith(String),
        }

        impl Does {
            /// The keys that a menu shows for it: the first of its own, and
            /// in the menu of a drop those that do the same while they are
            /// held in a drag with the first button, which is the shorter
            /// way.
            #[must_use]
            pub fn key_shown(&self) -> Option<&'static str> {
                match self {
                    Does::DropCopy => Some("Ctrl"),
                    Does::DropMove => Some("Shift"),
                    Does::DropLink => Some("Ctrl+Shift"),
                    Does::NeverMind => Some("Escape"),
                    does => does.keys().first().copied(),
                }
            }

            /// The line's name in the settings, which never changes. Lines
            /// that differ only in a folder, a column or a view have one.
            #[must_use]
            pub fn id(&self) -> &'static str {
                match self {
                    $(Does::$does => $id,)*
                    Does::CopyInto(_) => "copy-to",
                    Does::MoveInto(_) => "move-to",
                    Does::NewFrom(_) => "new-from",
                    Does::Look(_) => "view",
                    Does::Sort(_) | Does::Down(_) => "sort",
                    Does::Group(_) => "group",
                    Does::ShowColumn(_) => "column",
                    Does::Go(_) => "go",
                    Does::OpenWith(app) if is_line(app) => "from-apps",
                    Does::OpenWith(_) => "open-with",
                }
            }

            /// The name of its command, by which a person gives it other
            /// keys, in Atlas and on the desktop at once: `files.new-tab`.
            /// A view has its own, `files.view-details`.
            #[must_use]
            pub fn command(&self) -> &'static str {
                match self {
                    $(Does::$does => concat!("files.", $id),)*
                    Does::CopyInto(_) => "files.copy-to",
                    Does::MoveInto(_) => "files.move-to",
                    Does::NewFrom(_) => "files.new-from",
                    Does::Look(look) => look_command(*look),
                    Does::Sort(_) | Does::Down(_) => "files.sort",
                    Does::Group(_) => "files.group",
                    Does::ShowColumn(_) => "files.column",
                    Does::Go(_) => "files.go",
                    Does::OpenWith(_) => "files.open-with",
                }
            }

            /// The line's picture, by its name in the system's set.
            #[must_use]
            pub fn icon(&self) -> Option<&'static str> {
                match self {
                    $(Does::$does => $icon,)*
                    Does::CopyInto(_) | Does::MoveInto(_) | Does::Go(_) => Some("folder"),
                    Does::NewFrom(_) => Some("folder-templates"),
                    Does::Look(_)
                    | Does::Sort(_)
                    | Does::Down(_)
                    | Does::Group(_)
                    | Does::ShowColumn(_)
                    | Does::OpenWith(_) => None,
                }
            }

            /// Its keys, the one that a menu shows first.
            #[must_use]
            pub fn keys(&self) -> &'static [&'static str] {
                match self {
                    $(Does::$does => &[$($key),*],)*
                    Does::Look(look) => look_keys(*look),
                    _ => &[],
                }
            }

            /// Everything that has no folder, column or view with it, in the
            /// order of the window with every key.
            pub const PLAIN: &'static [Does] = &[$(Does::$does),*];
        }
    };
}

does! {
    /// Opens a new window.
    NewWindow, "new-window", None, ["Ctrl+N"];
    /// Opens a new tab.
    NewTab, "new-tab", None, ["Ctrl+T"];
    /// Closes the tab.
    CloseTab, "close-tab", None, ["Ctrl+W"];
    /// Closes every other tab.
    CloseOthers, "close-others", None, [];
    /// Opens the tab that was closed last.
    Reopen, "reopen", None, ["Ctrl+Shift+T"];
    /// Goes to the next tab.
    NextTab, "next-tab", None, ["Ctrl+Tab"];
    /// Goes to the tab before.
    TabBefore, "tab-before", None, ["Ctrl+Shift+Tab"];
    /// Keeps the tab at the start of the row, or lets it go again.
    PinTab, "pin", Some("pin"), [];
    /// Opens a tab at the same place.
    DuplicateTab, "duplicate-tab", None, [];
    /// Has the tab change places with the one before it.
    TabLeft, "tab-left", None, [];
    /// Has the tab change places with the one after it.
    TabRight, "tab-right", None, [];
    /// Gives the tab a window of its own.
    TabToWindow, "tab-to-window", None, [];
    /// Shows the tab beside the one in front.
    TabBeside, "tab-beside", None, [];
    /// Gives each of the two sides a tab of its own.
    SidesToTabs, "sides-to-tabs", None, [];

    /// Goes back to where the tab was before.
    Back, "back", Some("go-previous"), ["Alt+Left", "Backspace"];
    /// Goes forward again.
    Forward, "forward", Some("go-next"), ["Alt+Right"];
    /// Goes to the folder above.
    Up, "up", Some("go-up"), ["Alt+Up"];
    /// Goes to the home folder.
    Home, "home", Some("go-home"), ["Alt+Home"];
    /// Turns the address into a field with the path.
    EditPath, "edit-path", None, ["Ctrl+L", "F4"];
    /// Goes to the field for what to look for.
    Search, "search", Some("edit-find"), ["Ctrl+F", "F3"];

    /// Opens what is chosen.
    Open, "open", Some("document-open"), ["Enter"];
    /// Shows what is in the files that are chosen, one after the other.
    Preview, "preview", None, ["Space"];
    /// Asks for the app that is to open what is chosen.
    OpenWithOther, "open-with-other", None, [];
    /// Shows what would be installed, and installs it.
    Install, "install", Some("package-x-bundle"), [];
    /// Unpacks the archive into the folder it is in.
    ExtractHere, "extract-here", Some("package-x-generic"), [];
    /// Unpacks the archive into a folder that a window asks for.
    ExtractTo, "extract-to", None, [];
    /// Packs what is chosen into an archive, after a window asked how.
    Compress, "compress", Some("package-x-generic"), [];
    /// Shares the folder with people here or on the network.
    Share, "share", Some("share"), [];
    /// Shares it with people of this computer.
    ShareWithPeople, "share-with-people", Some("system-users"), [];
    /// Shares it with computers on the network.
    ShareOnNetwork, "share-on-network", Some("network-workgroup"), [];
    /// Shows the file or the folder as it was before.
    EarlierVersions, "previous-versions", Some("clock"), [];
    /// Opens the folder in a new tab.
    OpenInTab, "open-in-tab", None, ["Ctrl+Enter"];
    /// Opens the folder in a new window.
    OpenInWindow, "open-in-window", None, ["Shift+Enter"];
    /// Opens the folder on the other side of the window.
    OpenBeside, "open-beside", None, [];
    /// Opens the folder that the file is in, with the file chosen.
    OpenItsFolder, "open-its-folder", Some("folder-open"), [];
    /// Takes what is chosen off the list of recent files.
    TakeOffList, "take-off-list", None, [];
    /// Forgets which files were opened lately.
    ClearList, "clear-list", None, [];
    /// Opens a terminal in the folder.
    OpenInTerminal, "open-in-terminal", Some("utilities-terminal"), [];
    /// Has the desktop show the picture behind the windows.
    Wallpaper, "wallpaper", Some("image-x-generic"), [];
    /// Runs the program or script.
    Run, "run", Some("utilities-terminal"), [];
    /// Opens the folder of an app and does not start it.
    LookInside, "look-inside", Some("folder-open"), [];
    /// Removes an app.
    Uninstall, "uninstall", Some("edit-delete"), [];
    /// Goes to what the link leads to.
    ShowTarget, "show-target", Some("insert-link"), [];
    /// Has the link lead somewhere else.
    PointElsewhere, "point-elsewhere", Some("insert-link"), [];

    /// Takes what is chosen to be pasted elsewhere.
    Cut, "cut", Some("edit-cut"), ["Ctrl+X"];
    /// Copies what is chosen to be pasted.
    Copy, "copy", Some("edit-copy"), ["Ctrl+C"];
    /// Pastes into the folder shown.
    Paste, "paste", Some("edit-paste"), ["Ctrl+V"];
    /// Pastes into the folder chosen.
    PasteInto, "paste-into", Some("edit-paste"), [];
    /// Makes links to what was copied.
    PasteLink, "paste-link", Some("insert-link"), [];
    /// Copies the path as text.
    CopyPath, "copy-path", None, ["Ctrl+Shift+C"];
    /// Copies to a folder that a window asks for.
    CopyTo, "copy-to", Some("folder-copy"), [];
    /// Moves to a folder that a window asks for.
    MoveTo, "move-to", None, [];
    /// Copies what is chosen into the folder on the other side.
    CopyBeside, "copy-beside", Some("folder-copy"), [];
    /// Moves what is chosen into the folder on the other side.
    MoveBeside, "move-beside", None, [];
    /// Makes a copy beside it.
    Duplicate, "duplicate", None, ["Ctrl+D"];
    /// Makes a link beside it.
    MakeLink, "make-link", Some("insert-link"), [];
    /// Makes a link in the Desktop folder.
    PutOnDesktop, "put-on-desktop", Some("user-desktop"), [];

    /// Makes a folder.
    NewFolder, "new-folder", Some("folder-new"), ["Ctrl+Shift+N"];
    /// Makes a folder and moves what is chosen into it.
    NewFolderWithThese, "new-folder-with-these", Some("folder-new"), [];
    /// Puts a copy of the file among the templates.
    UseAsTemplate, "use-as-template", Some("folder-templates"), [];
    /// Opens the folder with the person's templates.
    OpenTemplates, "open-templates", None, [];
    /// Changes the name, or the names of several.
    Rename, "rename", Some("edit-rename"), ["F2"];
    /// Moves what is chosen to the Trash.
    Trash, "trash", Some("user-trash"), ["Delete"];
    /// Deletes what is chosen for good.
    DeleteForGood, "delete-for-good", Some("edit-delete"), ["Shift+Delete"];
    /// Puts back what is chosen in the Trash.
    PutBack, "put-back", Some("edit-undo"), [];
    /// Puts back what is chosen in the Trash into a folder that a window
    /// asks for.
    PutBackTo, "put-back-to", None, [];
    /// Deletes all that is in the Trash for good.
    EmptyTrash, "empty-trash", Some("edit-delete"), [];
    /// Undoes what was done last.
    Undo, "undo", Some("edit-undo"), ["Ctrl+Z"];
    /// Does again what was undone last.
    Redo, "redo", Some("edit-redo"), ["Ctrl+Y", "Ctrl+Shift+Z"];

    /// Chooses all.
    SelectAll, "select-all", None, ["Ctrl+A"];
    /// Chooses what is not chosen, and nothing else.
    SelectOthers, "select-others", None, ["Ctrl+Shift+I"];
    /// Chooses all of the kinds that what is chosen has.
    SelectKind, "select-kind", None, [];
    /// Chooses by a part of the name.
    SelectByName, "select-by-name", None, ["Ctrl+Shift+S"];

    /// Makes the icons larger.
    Larger, "larger", Some("zoom-in"), ["Ctrl++"];
    /// Makes the icons smaller.
    Smaller, "smaller", Some("zoom-out"), ["Ctrl+-"];
    /// Gives the icons the size that the view has.
    UsualSize, "usual-size", None, ["Ctrl+0"];
    /// Shows hidden files, or hides them again.
    ShowHidden, "hidden-files", None, ["Ctrl+H"];
    /// Uses the view of this folder for every folder.
    ViewForAll, "view-for-all", None, [];
    /// Makes the column as wide as what is in it.
    FitColumn, "fit-column", None, [];
    /// Makes every column as wide as what is in it.
    FitColumns, "fit-columns", None, [];
    /// Shows the columns that a folder has at first.
    ColumnsBack, "columns-back", None, [];
    /// Shows or hides the sidebar.
    Sidebar, "sidebar", None, ["F9"];
    /// Shows or hides the pane with what is known of a file.
    Details, "details", None, ["Ctrl+Shift+D"];
    /// Shows or hides the pane with what is in a file.
    PreviewPane, "preview-pane", None, ["F7"];
    /// Shows or hides the row of recent files above the home folder.
    RecentRow, "recent-row", None, [];
    /// Shows two folders side by side, or one again.
    TwoSides, "two-sides", None, ["Ctrl+\\"];
    /// Goes to the other side.
    OtherSide, "other-side", None, ["F6"];
    /// Fills the screen with the window, or not.
    FullScreen, "full-screen", None, ["F11"];
    /// Reads the folder again.
    ReadAgain, "read-again", Some("view-refresh"), ["F5"];
    /// Opens the menu of what is chosen.
    ShowMenu, "menu", None, ["Shift+F10"];

    /// Puts it among the favorites.
    AddFavorite, "add-favorite", Some("starred"), [];
    /// Takes it out of the favorites.
    RemoveFavorite, "remove-favorite", Some("list-remove"), [];
    /// Gives it another name in the sidebar alone.
    RenameHere, "rename-here", Some("edit-rename"), [];
    /// Leaves it out of the sidebar.
    HideFromSidebar, "hide-from-sidebar", None, [];

    /// Makes the drive ready to be taken out.
    Eject, "eject", Some("media-eject"), [];
    /// Asks for the password of a locked drive.
    Unlock, "unlock", Some("lock"), [];
    /// Changes the name of the drive.
    RenameDrive, "rename-drive", Some("edit-rename"), [];
    /// Opens the drive with its largest folders first.
    WhatUsesSpace, "what-uses-space", None, [];
    /// Shows the photos of the phone by day, to bring some in.
    BringIn, "bring-in", Some("camera-photo"), [];
    /// Lets go of the phone, so that it can be unplugged, or of the place on
    /// another computer.
    Disconnect, "disconnect", Some("media-eject"), [];

    /// Asks for the address of a folder on another computer.
    Connect, "connect", Some("network-workgroup"), ["Ctrl+Shift+K"];
    /// Has the place on another computer there again after the next sign-in.
    KeepPlace, "keep-place", Some("starred"), [];
    /// Leaves the place on another computer, and forgets its password.
    Forget, "forget", Some("list-remove"), [];
    /// Copies the address that other computers know it by.
    CopyAddress, "copy-address", Some("edit-copy"), [];
    /// Looks for the largest files in the folder and below.
    LargestFiles, "largest-files", None, [];

    /// Shows what is known of it.
    Properties, "properties", Some("document-properties"), ["Alt+Enter"];
    /// Shows what is known of the folder that is open.
    FolderProperties, "folder-properties", Some("document-properties"), [];
    /// Turns the menu into a list of its lines to choose from.
    EditMenu, "edit-menu", None, [];
    /// Shows the work that is under way.
    ShowWork, "show-work", Some("folder-copy"), [];
    /// Opens the settings of Atlas.
    Settings, "settings", Some("preferences-system"), [];
    /// Shows every key.
    EveryKey, "every-key", None, ["Ctrl+?"];
    /// Looks for a command by its name.
    FindCommand, "find-command", None, [];
    /// Opens the handbook's chapter about files.
    Handbook, "handbook", Some("help-browser"), [];

    /// Copies what was dropped here.
    DropCopy, "drop-copy", Some("edit-copy"), [];
    /// Moves what was dropped here.
    DropMove, "drop-move", None, [];
    /// Makes links here to what was dropped.
    DropLink, "drop-link", Some("insert-link"), [];
    /// Leaves what was dropped where it is.
    NeverMind, "never-mind", None, [];
}

impl Does {
    /// Whether it does something with files or with which are chosen, so that
    /// its key does nothing while a person types a name or an address.
    #[must_use]
    pub fn is_for_files(&self) -> bool {
        matches!(
            self,
            Does::Open
                | Does::OpenInTab
                | Does::OpenInWindow
                | Does::Preview
                | Does::Cut
                | Does::Copy
                | Does::Paste
                | Does::PasteLink
                | Does::CopyPath
                | Does::Duplicate
                | Does::NewFolder
                | Does::Rename
                | Does::Trash
                | Does::DeleteForGood
                | Does::Undo
                | Does::Redo
                | Does::SelectAll
                | Does::SelectOthers
                | Does::SelectKind
                | Does::SelectByName
                | Does::Properties
        )
    }

    /// The standard command that the line is, if it is one that every app
    /// has: the keys that a person gives to that are the line's too, and
    /// its files go through the clipboard as an answer to the person.
    #[must_use]
    pub fn standard(&self) -> Option<Standard> {
        Some(match self {
            Does::Cut => Standard::Cut,
            Does::Copy => Standard::Copy,
            Does::Paste => Standard::Paste,
            Does::MoveTo => Standard::MoveTo,
            Does::Duplicate => Standard::Duplicate,
            Does::Rename => Standard::Rename,
            Does::Trash => Standard::Delete,
            Does::SelectAll => Standard::SelectAll,
            _ => return None,
        })
    }
}

/// The key of a view: Ctrl+1 to Ctrl+9, in the order of the menu.
fn look_keys(look: Look) -> &'static [&'static str] {
    match look {
        Look::ExtraLarge => &["Ctrl+1"],
        Look::Large => &["Ctrl+2"],
        Look::Medium => &["Ctrl+3"],
        Look::Small => &["Ctrl+4"],
        Look::List => &["Ctrl+5"],
        Look::Details => &["Ctrl+6"],
        Look::Tiles => &["Ctrl+7"],
        Look::Content => &["Ctrl+8"],
        Look::Columns => &["Ctrl+9"],
    }
}

/// The name of a view's command.
fn look_command(look: Look) -> &'static str {
    match look {
        Look::ExtraLarge => "files.view-extra-large",
        Look::Large => "files.view-large",
        Look::Medium => "files.view-medium",
        Look::Small => "files.view-small",
        Look::List => "files.view-list",
        Look::Details => "files.view-details",
        Look::Tiles => "files.view-tiles",
        Look::Content => "files.view-content",
        Look::Columns => "files.view-columns",
    }
}

/// The words of a view: "Large icons".
#[must_use]
pub fn look_words(look: Look) -> Text {
    match look {
        Look::ExtraLarge => t!("file-kit-look-extra-large"),
        Look::Large => t!("file-kit-look-large"),
        Look::Medium => t!("file-kit-look-medium"),
        Look::Small => t!("file-kit-look-small"),
        Look::List => t!("file-kit-look-list"),
        Look::Details => t!("file-kit-look-details"),
        Look::Tiles => t!("file-kit-look-tiles"),
        Look::Content => t!("file-kit-look-content"),
        Look::Columns => t!("file-kit-look-columns"),
    }
}

/// The words of groups: "By day".
#[must_use]
pub fn groups_words(groups: Groups) -> Text {
    match groups {
        Groups::No => t!("file-kit-groups-no"),
        Groups::Name => t!("file-kit-groups-name"),
        Groups::Kind => t!("file-kit-groups-kind"),
        Groups::Day => t!("file-kit-groups-day"),
        Groups::Size => t!("file-kit-groups-size"),
        Groups::Found => t!("file-kit-groups-found"),
    }
}

/// The words of what has the same ones wherever it is.
fn plain_words(does: &Does) -> Text {
    match does {
        Does::NewWindow => t!("file-kit-line-new-window"),
        Does::NewTab => t!("file-kit-line-new-tab"),
        Does::CloseTab => t!("file-kit-line-close-tab"),
        Does::CloseOthers => t!("file-kit-line-close-others"),
        Does::Reopen => t!("file-kit-line-reopen"),
        Does::NextTab => t!("file-kit-line-next-tab"),
        Does::TabBefore => t!("file-kit-line-tab-before"),
        Does::DuplicateTab => t!("file-kit-line-duplicate-tab"),
        Does::TabLeft => t!("file-kit-line-tab-left"),
        Does::TabRight => t!("file-kit-line-tab-right"),
        Does::TabToWindow => t!("file-kit-line-tab-to-window"),
        Does::TabBeside => t!("file-kit-line-tab-beside"),
        Does::SidesToTabs => t!("file-kit-line-sides-to-tabs"),
        Does::Back => t!("file-kit-line-back"),
        Does::Forward => t!("file-kit-line-forward"),
        Does::Up => t!("file-kit-line-up"),
        Does::Home => t!("file-kit-line-home"),
        Does::EditPath => t!("file-kit-line-edit-path"),
        Does::Search => t!("file-kit-line-search"),
        Does::Open => t!("file-kit-line-open"),
        Does::Preview => t!("file-kit-line-preview"),
        Does::OpenWithOther => t!("file-kit-line-open-with-other"),
        Does::Install => t!("file-kit-line-install"),
        Does::ExtractHere => t!("file-kit-line-extract-here"),
        Does::ExtractTo => t!("file-kit-line-extract-to"),
        Does::Compress => t!("file-kit-line-compress"),
        Does::Share => t!("file-kit-line-share-it"),
        Does::ShareWithPeople => t!("file-kit-line-share-with-people"),
        Does::ShareOnNetwork => t!("file-kit-line-share-on-network"),
        Does::EarlierVersions => t!("file-kit-line-earlier-versions"),
        Does::OpenInTab => t!("file-kit-line-open-in-tab"),
        Does::OpenInWindow => t!("file-kit-line-open-in-window"),
        Does::OpenBeside => t!("file-kit-line-open-beside"),
        Does::OpenItsFolder => t!("file-kit-line-open-its-folder"),
        Does::TakeOffList => t!("file-kit-line-take-off-list"),
        Does::ClearList => t!("file-kit-line-clear-list"),
        Does::OpenInTerminal => t!("file-kit-line-open-in-terminal"),
        Does::Wallpaper => t!("file-kit-line-wallpaper"),
        Does::Run => t!("file-kit-line-run"),
        Does::LookInside => t!("file-kit-line-look-inside"),
        Does::Uninstall => t!("file-kit-line-uninstall"),
        Does::ShowTarget => t!("file-kit-line-show-target"),
        Does::PointElsewhere => t!("file-kit-line-point-elsewhere"),
        Does::Cut => t!("file-kit-line-cut"),
        Does::Copy => t!("file-kit-line-copy"),
        Does::Paste => t!("file-kit-line-paste"),
        Does::PasteInto => t!("file-kit-line-paste-into"),
        Does::PasteLink => t!("file-kit-line-paste-link"),
        Does::CopyTo => t!("file-kit-line-copy-to"),
        Does::MoveTo => t!("file-kit-line-move-to"),
        Does::CopyBeside => t!("file-kit-line-copy-beside"),
        Does::MoveBeside => t!("file-kit-line-move-beside"),
        Does::Duplicate => t!("file-kit-line-duplicate"),
        Does::MakeLink => t!("file-kit-line-make-link"),
        Does::PutOnDesktop => t!("file-kit-line-put-on-desktop"),
        Does::NewFolder => t!("file-kit-line-new-folder"),
        Does::NewFolderWithThese => t!("file-kit-line-new-folder-with-these"),
        Does::UseAsTemplate => t!("file-kit-line-use-as-template"),
        Does::OpenTemplates => t!("file-kit-line-open-templates"),
        Does::Trash => t!("file-kit-line-trash"),
        Does::DeleteForGood => t!("file-kit-line-delete-for-good"),
        Does::PutBack => t!("file-kit-line-put-back"),
        Does::PutBackTo => t!("file-kit-line-put-back-to"),
        Does::EmptyTrash => t!("file-kit-line-empty-trash"),
        Does::SelectAll => t!("file-kit-line-select-all"),
        Does::SelectOthers => t!("file-kit-line-select-others"),
        Does::SelectKind => t!("file-kit-line-select-kind"),
        Does::SelectByName => t!("file-kit-line-select-by-name"),
        Does::Larger => t!("file-kit-line-larger"),
        Does::Smaller => t!("file-kit-line-smaller"),
        Does::UsualSize => t!("file-kit-line-usual-size"),
        Does::ShowHidden => t!("file-kit-line-show-hidden"),
        Does::ViewForAll => t!("file-kit-line-view-for-all"),
        Does::FitColumn => t!("file-kit-line-fit-column"),
        Does::FitColumns => t!("file-kit-line-fit-columns"),
        Does::ColumnsBack => t!("file-kit-line-columns-back"),
        Does::Sidebar => t!("file-kit-line-sidebar"),
        Does::Details => t!("file-kit-line-details"),
        Does::PreviewPane => t!("file-kit-line-preview-pane"),
        Does::RecentRow => t!("file-kit-line-recent-row"),
        Does::TwoSides => t!("file-kit-line-two-sides"),
        Does::OtherSide => t!("file-kit-line-other-side"),
        Does::FullScreen => t!("file-kit-line-full-screen"),
        Does::ReadAgain => t!("file-kit-line-read-again"),
        Does::ShowMenu => t!("file-kit-line-show-menu"),
        Does::AddFavorite => t!("file-kit-line-add-favorite"),
        Does::RemoveFavorite => t!("file-kit-line-remove-favorite"),
        Does::RenameHere => t!("file-kit-line-rename-here"),
        Does::HideFromSidebar => t!("file-kit-line-hide-from-sidebar"),
        Does::Eject => t!("file-kit-line-eject"),
        Does::Unlock => t!("file-kit-line-unlock"),
        Does::RenameDrive => t!("file-kit-line-rename-drive"),
        Does::WhatUsesSpace => t!("file-kit-line-what-uses-space"),
        Does::BringIn => t!("file-kit-line-bring-in"),
        Does::Disconnect => Action::Disconnect.words(),
        Does::Connect => t!("file-kit-line-connect"),
        Does::KeepPlace => t!("file-kit-line-keep-place"),
        Does::Forget => t!("file-kit-line-forget"),
        Does::CopyAddress => t!("file-kit-line-copy-address"),
        Does::LargestFiles => t!("file-kit-line-largest-files"),
        Does::Properties => t!("file-kit-line-properties"),
        Does::FolderProperties => t!("file-kit-line-folder-properties"),
        Does::EditMenu => t!("file-kit-line-edit-menu"),
        Does::ShowWork => t!("file-kit-line-show-work"),
        Does::Settings => t!("file-kit-line-settings"),
        Does::EveryKey => t!("file-kit-line-every-key"),
        Does::FindCommand => t!("file-kit-line-find-command"),
        Does::Handbook => t!("file-kit-line-handbook"),
        Does::DropCopy => t!("file-kit-line-drop-copy"),
        Does::DropMove => t!("file-kit-line-drop-move"),
        Does::DropLink => t!("file-kit-line-drop-link"),
        Does::NeverMind => t!("file-kit-line-never-mind"),
        // These say what they are about, in `Around::words`.
        Does::Undo
        | Does::Redo
        | Does::PinTab
        | Does::Rename
        | Does::CopyPath
        | Does::CopyInto(_)
        | Does::MoveInto(_)
        | Does::NewFrom(_)
        | Does::Look(_)
        | Does::Sort(_)
        | Does::Down(_)
        | Does::Group(_)
        | Does::ShowColumn(_)
        | Does::Go(_)
        | Does::OpenWith(_) => Text::from(String::new()),
    }
}

/// What stands before a line's words in place of a picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ticked {
    /// A tick when it is on: it is turned on and off by itself.
    Tick(bool),
    /// A dot when it is the one of several that counts.
    Dot(bool),
}

/// A line of a menu, or a button.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    /// What it does.
    pub does: Does,
    /// Its words.
    pub words: Text,
    /// Whose it is, for one that an app added, as the app is called: it
    /// shows beside the words, and the reader says it after them.
    pub app: Option<Text>,
    /// Its picture, by its name in the system's set.
    pub icon: Option<&'static str>,
    /// Its tick or dot, if it has one.
    pub ticked: Option<Ticked>,
    /// Why it cannot be used now: it is dimmed, and this is its tip.
    pub refusal: Option<Text>,
}

impl Line {
    /// The key that does the same, as a menu shows it.
    #[must_use]
    pub fn key(&self) -> Option<&'static str> {
        self.does.keys().first().copied()
    }
}

/// A part of a menu.
#[derive(Clone, Debug, PartialEq)]
pub enum Part {
    /// A line that does something.
    Line(Line),
    /// A rule between two groups of lines.
    Rule,
    /// A line that opens a menu of its own.
    More {
        /// Its name in the settings, as [`Does::id`] is a line's.
        id: &'static str,
        /// Its words.
        words: Text,
        /// Its picture, by its name in the system's set.
        icon: Option<&'static str>,
        /// What the menu holds.
        parts: Vec<Part>,
    },
}

/// A menu.
#[derive(Clone, Debug, PartialEq)]
pub struct Menu {
    /// Its name in the settings, which never changes.
    pub name: &'static str,
    /// The row of pictures at its top, whose words are their tips.
    pub row: Vec<Line>,
    /// What is below.
    pub parts: Vec<Part>,
}

impl Menu {
    /// Every line with what it does, those in menus of their own too.
    pub fn lines(&self) -> impl Iterator<Item = &Line> {
        self.row.iter().chain(lines_of(&self.parts))
    }
}

fn lines_of(parts: &[Part]) -> Box<dyn Iterator<Item = &Line> + '_> {
    Box::new(parts.iter().flat_map(|part| match part {
        Part::Line(line) => Box::new(std::iter::once(line)) as Box<dyn Iterator<Item = &Line>>,
        Part::Rule => Box::new(std::iter::empty()),
        Part::More { parts, .. } => lines_of(parts),
    }))
}

/// Keeps the lines of `parts` that `stays` says. A menu goes with its last
/// line.
fn keep(parts: &mut Vec<Part>, stays: fn(&Does) -> bool) {
    parts.retain_mut(|part| match part {
        Part::Line(line) => stays(&line.does),
        Part::Rule => true,
        Part::More { parts, .. } => {
            keep(parts, stays);
            !parts.is_empty()
        }
    });
    tidy(parts);
}

/// Takes out rules that stand at an end or beside another.
fn tidy(parts: &mut Vec<Part>) {
    let mut after_rule = true;
    parts.retain(|part| {
        let is_rule = *part == Part::Rule;
        let stays = !(is_rule && after_rule);
        after_rule = is_rule;
        stays
    });
    if parts.last() == Some(&Part::Rule) {
        parts.pop();
    }
}
