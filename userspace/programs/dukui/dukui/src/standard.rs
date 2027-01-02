// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The standard commands (section 9.6 of the design): the verbs that
//! every app means the same by, which the desktop style gives a label, an
//! icon and keys. An app handles one with `#[command(standard = Name)]`;
//! DukUI's own controls and the command palette send them by this type.
//!
//! The names are those of the `[standard]` table of
//! `interface/reserved.toml`, which the derives check an app against. A
//! unit test holds this enum to that table both ways, so a name cannot be
//! in one and not the other. Each command's label is the Fluent message
//! `dukui-standard-<group>-<name>` of `i18n/en-US/dukui.ftl`, and its keys
//! are the entries of `interface/keymap.toml`.

use crate::{Attributes, Commands, Text};

/// The standard commands, one for each name of the reserved table.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Standard {
    /// `app.quit`.
    Quit,
    /// `app.new-window`.
    NewWindow,
    /// `app.close`.
    Close,
    /// `app.preferences`.
    Preferences,
    /// `app.about`.
    About,
    /// `app.help`.
    Help,
    /// `app.show-shortcuts`.
    ShowShortcuts,
    /// `app.restart`.
    Restart,
    /// `file.new`.
    New,
    /// `file.open`.
    Open,
    /// `file.open-recent`.
    OpenRecent,
    /// `file.save`.
    Save,
    /// `file.save-as`.
    SaveAs,
    /// `file.move-to`.
    MoveTo,
    /// `file.revert`.
    Revert,
    /// `file.import`.
    Import,
    /// `file.export`.
    Export,
    /// `file.print`.
    Print,
    /// `file.share`.
    Share,
    /// `edit.undo`.
    Undo,
    /// `edit.redo`.
    Redo,
    /// `edit.cut`.
    Cut,
    /// `edit.copy`.
    Copy,
    /// `edit.paste`.
    Paste,
    /// `edit.paste-as-text`.
    PasteAsText,
    /// `edit.delete`.
    Delete,
    /// `edit.duplicate`.
    Duplicate,
    /// `edit.select-all`.
    SelectAll,
    /// `edit.select-none`.
    SelectNone,
    /// `edit.find`.
    Find,
    /// `edit.find-next`.
    FindNext,
    /// `edit.find-previous`.
    FindPrevious,
    /// `edit.replace`.
    Replace,
    /// `edit.rename`.
    Rename,
    /// `edit.emoji-and-symbols`.
    EmojiAndSymbols,
    /// `view.zoom-in`.
    ZoomIn,
    /// `view.zoom-out`.
    ZoomOut,
    /// `view.zoom-reset`.
    ZoomReset,
    /// `view.refresh`.
    Refresh,
    /// `view.stop-loading`.
    StopLoading,
    /// `view.full-screen`.
    FullScreen,
    /// `view.picture-in-picture`.
    PictureInPicture,
    /// `view.toggle-sidebar`.
    ToggleSidebar,
    /// `navigate.back`.
    Back,
    /// `navigate.forward`.
    Forward,
    /// `navigate.up`.
    Up,
    /// `navigate.home`.
    Home,
    /// `object.properties`.
    Properties,
    /// `window.minimize`.
    Minimize,
    /// `window.maximize`.
    Maximize,
    /// `window.close-all`.
    CloseAll,
    /// `window.new-tab`.
    NewTab,
    /// `window.show-next-tab`.
    ShowNextTab,
    /// `window.show-previous-tab`.
    ShowPreviousTab,
    /// `window.move-tab-to-new-window`.
    MoveTabToNewWindow,
    /// `window.merge-all-windows`.
    MergeAllWindows,
    /// `format.bold`.
    Bold,
    /// `format.italic`.
    Italic,
    /// `format.underline`.
    Underline,
    /// `format.strikethrough`.
    Strikethrough,
    /// `format.code`.
    Code,
    /// `format.link`.
    Link,
    /// `format.text-color`.
    TextColor,
    /// `format.style`.
    Style,
    /// `format.heading`.
    Heading,
    /// `format.list`.
    List,
    /// `format.quote`.
    Quote,
    /// `format.code-block`.
    CodeBlock,
    /// `format.indent`.
    Indent,
    /// `format.outdent`.
    Outdent,
    /// `format.clear-formatting`.
    ClearFormatting,
    /// `code.go-to-line`.
    GoToLine,
    /// `code.go-to-definition`.
    GoToDefinition,
    /// `code.show-completions`.
    ShowCompletions,
    /// `code.toggle-comment`.
    ToggleComment,
    /// `code.fold`.
    Fold,
    /// `code.unfold`.
    Unfold,
    /// `code.fold-all`.
    FoldAll,
    /// `code.unfold-all`.
    UnfoldAll,
    /// `code.add-cursor-above`.
    AddCursorAbove,
    /// `code.add-cursor-below`.
    AddCursorBelow,
    /// `code.add-next-match`.
    AddNextMatch,
    /// `code.move-line-up`.
    MoveLineUp,
    /// `code.move-line-down`.
    MoveLineDown,
    /// `code.delete-line`.
    DeleteLine,
    /// `code.next-problem`.
    NextProblem,
    /// `code.previous-problem`.
    PreviousProblem,
    /// `code.next-change`.
    NextChange,
    /// `code.previous-change`.
    PreviousChange,
    /// `code.show-details`.
    ShowDetails,
    /// `media.play`.
    Play,
    /// `media.pause`.
    Pause,
    /// `media.play-pause`.
    PlayPause,
    /// `media.stop`.
    Stop,
    /// `media.next`.
    Next,
    /// `media.previous`.
    Previous,
    /// `media.seek`.
    Seek,
    /// `media.skip-forward`.
    SkipForward,
    /// `media.skip-back`.
    SkipBack,
    /// `media.set-volume`.
    SetVolume,
    /// `media.set-rate`.
    SetRate,
    /// `media.set-muted`.
    SetMuted,
    /// `media.set-loop`.
    SetLoop,
    /// `media.set-shuffle`.
    SetShuffle,
    /// `media.set-shuffle-order`.
    SetShuffleOrder,
    /// `media.set-pause-at-end`.
    SetPauseAtEnd,
    /// `media.set-captions`.
    SetCaptions,
    /// `media.set-audio-track`.
    SetAudioTrack,
    /// `media.set-queue`.
    SetQueue,
    /// `media.insert-in-queue`.
    InsertInQueue,
    /// `media.move-in-queue`.
    MoveInQueue,
    /// `media.remove-from-queue`.
    RemoveFromQueue,
    /// `media.play-item`.
    PlayItem,
    /// `media.set-effect`.
    SetEffect,
    /// `media.choose-output`.
    ChooseOutput,
}

/// The group a standard command belongs to, which is the prefix of its ID.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StandardGroup {
    /// The app as a whole: `app.*`.
    App,
    /// Documents and files: `file.*`.
    File,
    /// Editing: `edit.*`.
    Edit,
    /// How the content is shown: `view.*`.
    View,
    /// Moving between places: `navigate.*`.
    Navigate,
    /// The selected object: `object.*`.
    Object,
    /// Windows and tabs: `window.*`.
    Window,
    /// Text formatting: `format.*`.
    Format,
    /// Code editing: `code.*`.
    Code,
    /// Media playback: `media.*`.
    Media,
}

/// What the table below says of one command.
struct Entry {
    standard: Standard,
    group: StandardGroup,
    id: &'static str,
    icon: Option<&'static str>,
}

/// Every standard command, in the order of the enum, so that a command's
/// discriminant is its index.
const ENTRIES: [Entry; 115] = [
    Entry { standard: Standard::Quit, group: StandardGroup::App, id: "app.quit", icon: None },
    Entry {
        standard: Standard::NewWindow,
        group: StandardGroup::App,
        id: "app.new-window",
        icon: None,
    },
    Entry { standard: Standard::Close, group: StandardGroup::App, id: "app.close", icon: None },
    Entry {
        standard: Standard::Preferences,
        group: StandardGroup::App,
        id: "app.preferences",
        icon: Some("preferences-system"),
    },
    Entry {
        standard: Standard::About,
        group: StandardGroup::App,
        id: "app.about",
        icon: Some("help-about"),
    },
    Entry {
        standard: Standard::Help,
        group: StandardGroup::App,
        id: "app.help",
        icon: Some("help-browser"),
    },
    Entry {
        standard: Standard::ShowShortcuts,
        group: StandardGroup::App,
        id: "app.show-shortcuts",
        icon: None,
    },
    Entry { standard: Standard::Restart, group: StandardGroup::App, id: "app.restart", icon: None },
    Entry {
        standard: Standard::New,
        group: StandardGroup::File,
        id: "file.new",
        icon: Some("text-x-generic"),
    },
    Entry {
        standard: Standard::Open,
        group: StandardGroup::File,
        id: "file.open",
        icon: Some("document-open"),
    },
    Entry {
        standard: Standard::OpenRecent,
        group: StandardGroup::File,
        id: "file.open-recent",
        icon: Some("text-x-log"),
    },
    Entry {
        standard: Standard::Save,
        group: StandardGroup::File,
        id: "file.save",
        icon: Some("document-save"),
    },
    Entry {
        standard: Standard::SaveAs,
        group: StandardGroup::File,
        id: "file.save-as",
        icon: Some("edit-copy"),
    },
    Entry {
        standard: Standard::MoveTo,
        group: StandardGroup::File,
        id: "file.move-to",
        icon: Some("edit-rename"),
    },
    Entry {
        standard: Standard::Revert,
        group: StandardGroup::File,
        id: "file.revert",
        icon: Some("folder-snapshots"),
    },
    Entry { standard: Standard::Import, group: StandardGroup::File, id: "file.import", icon: None },
    Entry {
        standard: Standard::Export,
        group: StandardGroup::File,
        id: "file.export",
        icon: Some("share"),
    },
    Entry {
        standard: Standard::Print,
        group: StandardGroup::File,
        id: "file.print",
        icon: Some("document-print"),
    },
    Entry {
        standard: Standard::Share,
        group: StandardGroup::File,
        id: "file.share",
        icon: Some("share"),
    },
    Entry {
        standard: Standard::Undo,
        group: StandardGroup::Edit,
        id: "edit.undo",
        icon: Some("edit-undo"),
    },
    Entry {
        standard: Standard::Redo,
        group: StandardGroup::Edit,
        id: "edit.redo",
        icon: Some("edit-redo"),
    },
    Entry {
        standard: Standard::Cut,
        group: StandardGroup::Edit,
        id: "edit.cut",
        icon: Some("edit-cut"),
    },
    Entry {
        standard: Standard::Copy,
        group: StandardGroup::Edit,
        id: "edit.copy",
        icon: Some("edit-copy"),
    },
    Entry {
        standard: Standard::Paste,
        group: StandardGroup::Edit,
        id: "edit.paste",
        icon: Some("edit-paste"),
    },
    Entry {
        standard: Standard::PasteAsText,
        group: StandardGroup::Edit,
        id: "edit.paste-as-text",
        icon: None,
    },
    Entry {
        standard: Standard::Delete,
        group: StandardGroup::Edit,
        id: "edit.delete",
        icon: Some("edit-delete"),
    },
    Entry {
        standard: Standard::Duplicate,
        group: StandardGroup::Edit,
        id: "edit.duplicate",
        icon: None,
    },
    Entry {
        standard: Standard::SelectAll,
        group: StandardGroup::Edit,
        id: "edit.select-all",
        icon: None,
    },
    Entry {
        standard: Standard::SelectNone,
        group: StandardGroup::Edit,
        id: "edit.select-none",
        icon: None,
    },
    Entry {
        standard: Standard::Find,
        group: StandardGroup::Edit,
        id: "edit.find",
        icon: Some("edit-find"),
    },
    Entry {
        standard: Standard::FindNext,
        group: StandardGroup::Edit,
        id: "edit.find-next",
        icon: None,
    },
    Entry {
        standard: Standard::FindPrevious,
        group: StandardGroup::Edit,
        id: "edit.find-previous",
        icon: None,
    },
    Entry {
        standard: Standard::Replace,
        group: StandardGroup::Edit,
        id: "edit.replace",
        icon: None,
    },
    Entry {
        standard: Standard::Rename,
        group: StandardGroup::Edit,
        id: "edit.rename",
        icon: Some("edit-rename"),
    },
    Entry {
        standard: Standard::EmojiAndSymbols,
        group: StandardGroup::Edit,
        id: "edit.emoji-and-symbols",
        icon: None,
    },
    Entry {
        standard: Standard::ZoomIn,
        group: StandardGroup::View,
        id: "view.zoom-in",
        icon: Some("zoom-in"),
    },
    Entry {
        standard: Standard::ZoomOut,
        group: StandardGroup::View,
        id: "view.zoom-out",
        icon: Some("zoom-out"),
    },
    Entry {
        standard: Standard::ZoomReset,
        group: StandardGroup::View,
        id: "view.zoom-reset",
        icon: None,
    },
    Entry {
        standard: Standard::Refresh,
        group: StandardGroup::View,
        id: "view.refresh",
        icon: Some("view-refresh"),
    },
    Entry {
        standard: Standard::StopLoading,
        group: StandardGroup::View,
        id: "view.stop-loading",
        icon: None,
    },
    Entry {
        standard: Standard::FullScreen,
        group: StandardGroup::View,
        id: "view.full-screen",
        icon: None,
    },
    Entry {
        standard: Standard::PictureInPicture,
        group: StandardGroup::View,
        id: "view.picture-in-picture",
        icon: None,
    },
    Entry {
        standard: Standard::ToggleSidebar,
        group: StandardGroup::View,
        id: "view.toggle-sidebar",
        icon: None,
    },
    Entry {
        standard: Standard::Back,
        group: StandardGroup::Navigate,
        id: "navigate.back",
        icon: Some("go-previous"),
    },
    Entry {
        standard: Standard::Forward,
        group: StandardGroup::Navigate,
        id: "navigate.forward",
        icon: Some("go-next"),
    },
    Entry {
        standard: Standard::Up,
        group: StandardGroup::Navigate,
        id: "navigate.up",
        icon: Some("go-up"),
    },
    Entry {
        standard: Standard::Home,
        group: StandardGroup::Navigate,
        id: "navigate.home",
        icon: Some("go-home"),
    },
    Entry {
        standard: Standard::Properties,
        group: StandardGroup::Object,
        id: "object.properties",
        icon: Some("document-properties"),
    },
    Entry {
        standard: Standard::Minimize,
        group: StandardGroup::Window,
        id: "window.minimize",
        icon: None,
    },
    Entry {
        standard: Standard::Maximize,
        group: StandardGroup::Window,
        id: "window.maximize",
        icon: None,
    },
    Entry {
        standard: Standard::CloseAll,
        group: StandardGroup::Window,
        id: "window.close-all",
        icon: None,
    },
    Entry {
        standard: Standard::NewTab,
        group: StandardGroup::Window,
        id: "window.new-tab",
        icon: None,
    },
    Entry {
        standard: Standard::ShowNextTab,
        group: StandardGroup::Window,
        id: "window.show-next-tab",
        icon: None,
    },
    Entry {
        standard: Standard::ShowPreviousTab,
        group: StandardGroup::Window,
        id: "window.show-previous-tab",
        icon: None,
    },
    Entry {
        standard: Standard::MoveTabToNewWindow,
        group: StandardGroup::Window,
        id: "window.move-tab-to-new-window",
        icon: None,
    },
    Entry {
        standard: Standard::MergeAllWindows,
        group: StandardGroup::Window,
        id: "window.merge-all-windows",
        icon: None,
    },
    Entry { standard: Standard::Bold, group: StandardGroup::Format, id: "format.bold", icon: None },
    Entry {
        standard: Standard::Italic,
        group: StandardGroup::Format,
        id: "format.italic",
        icon: None,
    },
    Entry {
        standard: Standard::Underline,
        group: StandardGroup::Format,
        id: "format.underline",
        icon: None,
    },
    Entry {
        standard: Standard::Strikethrough,
        group: StandardGroup::Format,
        id: "format.strikethrough",
        icon: None,
    },
    Entry { standard: Standard::Code, group: StandardGroup::Format, id: "format.code", icon: None },
    Entry { standard: Standard::Link, group: StandardGroup::Format, id: "format.link", icon: None },
    Entry {
        standard: Standard::TextColor,
        group: StandardGroup::Format,
        id: "format.text-color",
        icon: None,
    },
    Entry {
        standard: Standard::Style,
        group: StandardGroup::Format,
        id: "format.style",
        icon: None,
    },
    Entry {
        standard: Standard::Heading,
        group: StandardGroup::Format,
        id: "format.heading",
        icon: None,
    },
    Entry { standard: Standard::List, group: StandardGroup::Format, id: "format.list", icon: None },
    Entry {
        standard: Standard::Quote,
        group: StandardGroup::Format,
        id: "format.quote",
        icon: None,
    },
    Entry {
        standard: Standard::CodeBlock,
        group: StandardGroup::Format,
        id: "format.code-block",
        icon: None,
    },
    Entry {
        standard: Standard::Indent,
        group: StandardGroup::Format,
        id: "format.indent",
        icon: None,
    },
    Entry {
        standard: Standard::Outdent,
        group: StandardGroup::Format,
        id: "format.outdent",
        icon: None,
    },
    Entry {
        standard: Standard::ClearFormatting,
        group: StandardGroup::Format,
        id: "format.clear-formatting",
        icon: None,
    },
    Entry {
        standard: Standard::GoToLine,
        group: StandardGroup::Code,
        id: "code.go-to-line",
        icon: None,
    },
    Entry {
        standard: Standard::GoToDefinition,
        group: StandardGroup::Code,
        id: "code.go-to-definition",
        icon: None,
    },
    Entry {
        standard: Standard::ShowCompletions,
        group: StandardGroup::Code,
        id: "code.show-completions",
        icon: None,
    },
    Entry {
        standard: Standard::ToggleComment,
        group: StandardGroup::Code,
        id: "code.toggle-comment",
        icon: None,
    },
    Entry { standard: Standard::Fold, group: StandardGroup::Code, id: "code.fold", icon: None },
    Entry { standard: Standard::Unfold, group: StandardGroup::Code, id: "code.unfold", icon: None },
    Entry {
        standard: Standard::FoldAll,
        group: StandardGroup::Code,
        id: "code.fold-all",
        icon: None,
    },
    Entry {
        standard: Standard::UnfoldAll,
        group: StandardGroup::Code,
        id: "code.unfold-all",
        icon: None,
    },
    Entry {
        standard: Standard::AddCursorAbove,
        group: StandardGroup::Code,
        id: "code.add-cursor-above",
        icon: None,
    },
    Entry {
        standard: Standard::AddCursorBelow,
        group: StandardGroup::Code,
        id: "code.add-cursor-below",
        icon: None,
    },
    Entry {
        standard: Standard::AddNextMatch,
        group: StandardGroup::Code,
        id: "code.add-next-match",
        icon: None,
    },
    Entry {
        standard: Standard::MoveLineUp,
        group: StandardGroup::Code,
        id: "code.move-line-up",
        icon: None,
    },
    Entry {
        standard: Standard::MoveLineDown,
        group: StandardGroup::Code,
        id: "code.move-line-down",
        icon: None,
    },
    Entry {
        standard: Standard::DeleteLine,
        group: StandardGroup::Code,
        id: "code.delete-line",
        icon: None,
    },
    Entry {
        standard: Standard::NextProblem,
        group: StandardGroup::Code,
        id: "code.next-problem",
        icon: None,
    },
    Entry {
        standard: Standard::PreviousProblem,
        group: StandardGroup::Code,
        id: "code.previous-problem",
        icon: None,
    },
    Entry {
        standard: Standard::NextChange,
        group: StandardGroup::Code,
        id: "code.next-change",
        icon: None,
    },
    Entry {
        standard: Standard::PreviousChange,
        group: StandardGroup::Code,
        id: "code.previous-change",
        icon: None,
    },
    Entry {
        standard: Standard::ShowDetails,
        group: StandardGroup::Code,
        id: "code.show-details",
        icon: None,
    },
    Entry { standard: Standard::Play, group: StandardGroup::Media, id: "media.play", icon: None },
    Entry { standard: Standard::Pause, group: StandardGroup::Media, id: "media.pause", icon: None },
    Entry {
        standard: Standard::PlayPause,
        group: StandardGroup::Media,
        id: "media.play-pause",
        icon: None,
    },
    Entry { standard: Standard::Stop, group: StandardGroup::Media, id: "media.stop", icon: None },
    Entry { standard: Standard::Next, group: StandardGroup::Media, id: "media.next", icon: None },
    Entry {
        standard: Standard::Previous,
        group: StandardGroup::Media,
        id: "media.previous",
        icon: None,
    },
    Entry { standard: Standard::Seek, group: StandardGroup::Media, id: "media.seek", icon: None },
    Entry {
        standard: Standard::SkipForward,
        group: StandardGroup::Media,
        id: "media.skip-forward",
        icon: None,
    },
    Entry {
        standard: Standard::SkipBack,
        group: StandardGroup::Media,
        id: "media.skip-back",
        icon: None,
    },
    Entry {
        standard: Standard::SetVolume,
        group: StandardGroup::Media,
        id: "media.set-volume",
        icon: None,
    },
    Entry {
        standard: Standard::SetRate,
        group: StandardGroup::Media,
        id: "media.set-rate",
        icon: None,
    },
    Entry {
        standard: Standard::SetMuted,
        group: StandardGroup::Media,
        id: "media.set-muted",
        icon: None,
    },
    Entry {
        standard: Standard::SetLoop,
        group: StandardGroup::Media,
        id: "media.set-loop",
        icon: None,
    },
    Entry {
        standard: Standard::SetShuffle,
        group: StandardGroup::Media,
        id: "media.set-shuffle",
        icon: None,
    },
    Entry {
        standard: Standard::SetShuffleOrder,
        group: StandardGroup::Media,
        id: "media.set-shuffle-order",
        icon: None,
    },
    Entry {
        standard: Standard::SetPauseAtEnd,
        group: StandardGroup::Media,
        id: "media.set-pause-at-end",
        icon: None,
    },
    Entry {
        standard: Standard::SetCaptions,
        group: StandardGroup::Media,
        id: "media.set-captions",
        icon: None,
    },
    Entry {
        standard: Standard::SetAudioTrack,
        group: StandardGroup::Media,
        id: "media.set-audio-track",
        icon: None,
    },
    Entry {
        standard: Standard::SetQueue,
        group: StandardGroup::Media,
        id: "media.set-queue",
        icon: None,
    },
    Entry {
        standard: Standard::InsertInQueue,
        group: StandardGroup::Media,
        id: "media.insert-in-queue",
        icon: None,
    },
    Entry {
        standard: Standard::MoveInQueue,
        group: StandardGroup::Media,
        id: "media.move-in-queue",
        icon: None,
    },
    Entry {
        standard: Standard::RemoveFromQueue,
        group: StandardGroup::Media,
        id: "media.remove-from-queue",
        icon: None,
    },
    Entry {
        standard: Standard::PlayItem,
        group: StandardGroup::Media,
        id: "media.play-item",
        icon: None,
    },
    Entry {
        standard: Standard::SetEffect,
        group: StandardGroup::Media,
        id: "media.set-effect",
        icon: None,
    },
    Entry {
        standard: Standard::ChooseOutput,
        group: StandardGroup::Media,
        id: "media.choose-output",
        icon: None,
    },
];

/// Every standard command, in the order of the enum.
const ALL: [Standard; 115] = [
    Standard::Quit,
    Standard::NewWindow,
    Standard::Close,
    Standard::Preferences,
    Standard::About,
    Standard::Help,
    Standard::ShowShortcuts,
    Standard::Restart,
    Standard::New,
    Standard::Open,
    Standard::OpenRecent,
    Standard::Save,
    Standard::SaveAs,
    Standard::MoveTo,
    Standard::Revert,
    Standard::Import,
    Standard::Export,
    Standard::Print,
    Standard::Share,
    Standard::Undo,
    Standard::Redo,
    Standard::Cut,
    Standard::Copy,
    Standard::Paste,
    Standard::PasteAsText,
    Standard::Delete,
    Standard::Duplicate,
    Standard::SelectAll,
    Standard::SelectNone,
    Standard::Find,
    Standard::FindNext,
    Standard::FindPrevious,
    Standard::Replace,
    Standard::Rename,
    Standard::EmojiAndSymbols,
    Standard::ZoomIn,
    Standard::ZoomOut,
    Standard::ZoomReset,
    Standard::Refresh,
    Standard::StopLoading,
    Standard::FullScreen,
    Standard::PictureInPicture,
    Standard::ToggleSidebar,
    Standard::Back,
    Standard::Forward,
    Standard::Up,
    Standard::Home,
    Standard::Properties,
    Standard::Minimize,
    Standard::Maximize,
    Standard::CloseAll,
    Standard::NewTab,
    Standard::ShowNextTab,
    Standard::ShowPreviousTab,
    Standard::MoveTabToNewWindow,
    Standard::MergeAllWindows,
    Standard::Bold,
    Standard::Italic,
    Standard::Underline,
    Standard::Strikethrough,
    Standard::Code,
    Standard::Link,
    Standard::TextColor,
    Standard::Style,
    Standard::Heading,
    Standard::List,
    Standard::Quote,
    Standard::CodeBlock,
    Standard::Indent,
    Standard::Outdent,
    Standard::ClearFormatting,
    Standard::GoToLine,
    Standard::GoToDefinition,
    Standard::ShowCompletions,
    Standard::ToggleComment,
    Standard::Fold,
    Standard::Unfold,
    Standard::FoldAll,
    Standard::UnfoldAll,
    Standard::AddCursorAbove,
    Standard::AddCursorBelow,
    Standard::AddNextMatch,
    Standard::MoveLineUp,
    Standard::MoveLineDown,
    Standard::DeleteLine,
    Standard::NextProblem,
    Standard::PreviousProblem,
    Standard::NextChange,
    Standard::PreviousChange,
    Standard::ShowDetails,
    Standard::Play,
    Standard::Pause,
    Standard::PlayPause,
    Standard::Stop,
    Standard::Next,
    Standard::Previous,
    Standard::Seek,
    Standard::SkipForward,
    Standard::SkipBack,
    Standard::SetVolume,
    Standard::SetRate,
    Standard::SetMuted,
    Standard::SetLoop,
    Standard::SetShuffle,
    Standard::SetShuffleOrder,
    Standard::SetPauseAtEnd,
    Standard::SetCaptions,
    Standard::SetAudioTrack,
    Standard::SetQueue,
    Standard::InsertInQueue,
    Standard::MoveInQueue,
    Standard::RemoveFromQueue,
    Standard::PlayItem,
    Standard::SetEffect,
    Standard::ChooseOutput,
];

impl Standard {
    /// The group of this command.
    #[must_use]
    pub fn group(&self) -> StandardGroup {
        self.entry().group
    }

    /// Every standard command, grouped as the enum is.
    #[must_use]
    pub fn all() -> &'static [Standard] {
        &ALL
    }

    /// The standard command with the ID `id` (`edit.select-all`), if
    /// there is one.
    #[must_use]
    pub fn from_id(id: &str) -> Option<Standard> {
        ENTRIES.iter().find(|entry| entry.id == id).map(|entry| entry.standard)
    }

    fn entry(self) -> &'static Entry {
        &ENTRIES[self as usize]
    }
}

impl Commands for Standard {
    fn id(&self) -> &'static str {
        self.entry().id
    }

    fn attributes(&self) -> Attributes {
        let attributes = Attributes::new().standard(self.entry().id);
        match self.entry().icon {
            Some(icon) => attributes.icon(icon),
            None => attributes,
        }
    }

    fn message(&self) -> Option<Text> {
        Some(Text::message(format!("dukui-standard-{}", self.entry().id.replace('.', "-"))))
    }
}

/// Its ID.
impl crate::recording::kept::Own for Standard {
    fn keep(&self) -> Result<serde_json::Value, crate::recording::kept::Unkept> {
        Ok(self.entry().id.into())
    }

    fn back(from: &serde_json::Value) -> Option<Standard> {
        Standard::from_id(from.as_str()?)
    }
}

#[cfg(test)]
mod tests;
