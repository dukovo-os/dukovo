// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a page is told to do: by the app, by the person through the standard
//! commands and the bars around the page, and by the engine's news.

use window_protocols::web::Pick;

use crate::clipboard::ClipboardData;
use crate::command::{Attributes, uses};
use crate::drag::DropData;
use crate::file::FileRef;
use crate::web::page::WebPage;
use crate::{Commands, ModelCommands, Secret, SetsValue, Standard, Text, Url};

/// What an app has a [`WebPage`] do, sent from its `run`:
/// `cx.send(&self.page, WebCommand::Load(address))`.
///
/// Each of these can carry data to a site, so the command that sends one
/// names `link.open` in its `uses`. None is offered to scripts or clients.
/// To go back, load again, zoom and find, the person has the standard
/// commands, which a button or a key brings to the page.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum WebCommand {
    /// Goes to an `https` address.
    Load(Url),
    /// Shows HTML of the app's in the page's place, by the rules of the
    /// page's source.
    LoadHtml {
        /// The HTML.
        html: String,
        /// What its links are relative to.
        base: Option<Url>,
    },
    /// Hands a page that has the bridge a text, which its `dukui` hears as a
    /// `message` event.
    Post {
        /// The text, of at most a megabyte.
        message: String,
    },
    /// What DukUI's own parts of the view send.
    #[doc(hidden)]
    Inside(Inside),
}

/// What only the view and the engine tell a page.
#[doc(hidden)]
#[derive(Clone, Debug, PartialEq)]
pub enum Inside {
    /// The engine told something, which the link has.
    Heard,
    /// A standard command that reached the page.
    Standard(Standard),
    /// Load the page again after it failed.
    Reload,
    /// Load the pictures that were held back.
    LoadPictures,
    /// Load them, and tell the app that the person always wants them.
    AlwaysLoadPictures,
    /// Open the page in the person's browser, as no engine is there.
    OpenOutside(Url),
    /// Put the bar about them away.
    HidePictures,
    /// The words the find bar has.
    Find(String),
    /// Whether they are found only in their own case.
    MatchCase(bool),
    /// Put the find bar away.
    EndFind,
    /// Open what the page asked for that needs a window.
    Ask,
    /// What the person typed for a question of the page's.
    Type(String),
    /// The name they sign in to a site with.
    Name(String),
    /// Its password.
    Password(Secret),
    /// Whether the page is kept from asking again.
    NoMore(bool),
    /// Yes to the question that shows.
    Yes,
    /// No to it.
    No,
    /// The files the person chose for the question of this number: none if
    /// they canceled.
    Chosen(u32, Vec<FileRef>),
    /// Where they save the download of this number.
    Save(u32, Option<FileRef>),
    /// The file for the download of this number can't be written.
    NotSaved(u32),
    /// Stop the download of this number.
    StopDownload(u32),
    /// Say no more of it.
    HideDownload(u32),
    /// The person pressed the key that pastes.
    PasteKey,
    /// A form of what they paste, or none where one can't be had.
    Offer(Option<ClipboardData>),
    /// They dropped this on the page.
    Dropped(DropData),
    /// All of that is offered to the page.
    DropOffered,
    /// What the person chose in the page's context menu of this number.
    Pick(u32, Pick),
    /// The answer to a question that the view asked elsewhere.
    Answered(u32, bool),
}

impl WebCommand {
    /// The standard command that `standard` is on a page.
    pub(super) fn standard(standard: Standard) -> WebCommand {
        WebCommand::Inside(Inside::Standard(standard))
    }
}

impl Commands for WebCommand {
    fn id(&self) -> &'static str {
        match self {
            WebCommand::Load(_) => "dukui-web.load",
            WebCommand::LoadHtml { .. } => "dukui-web.load-html",
            WebCommand::Post { .. } => "dukui-web.post",
            WebCommand::Inside(inside) => inside.id(),
        }
    }

    fn attributes(&self) -> Attributes {
        let plain = Attributes::new().not_scriptable();
        match self {
            WebCommand::Load(_) | WebCommand::LoadHtml { .. } | WebCommand::Post { .. } => {
                Attributes::new().internal().uses(&[uses::LINK_OPEN])
            }
            WebCommand::Inside(Inside::Standard(standard)) => {
                let its = standard.attributes();
                // The find bar's two arrows.
                let icon = match standard {
                    Standard::FindPrevious => Some("chevron-up"),
                    Standard::FindNext => Some("chevron-down"),
                    _ => its.icon,
                };
                Attributes { icon, standard: its.standard, ..plain }
            }
            WebCommand::Inside(Inside::OpenOutside(_)) => plain.uses(&[uses::LINK_OPEN]),
            // Among what a page asks for is a link to open.
            WebCommand::Inside(Inside::Ask) => {
                Attributes::new().internal().uses(&[uses::LINK_OPEN])
            }
            WebCommand::Inside(inside) if inside.has_words() => plain,
            WebCommand::Inside(_) => Attributes::new().internal(),
        }
    }

    fn message(&self) -> Option<Text> {
        match self {
            WebCommand::Inside(Inside::Standard(standard)) => standard.message(),
            WebCommand::Inside(inside) if inside.has_words() => {
                Some(Text::message(inside.id().replace('.', "-")))
            }
            _ => None,
        }
    }
}

impl ModelCommands for WebCommand {
    type Model = WebPage;
}

/// Writes how a control changes the value of the commands it is made with.
macro_rules! sets {
    ($kind:ty: $($name:ident)|+) => {
        impl SetsValue<$kind> for WebCommand {
            fn with_value(self, value: $kind) -> WebCommand {
                match self {
                    $(WebCommand::Inside(Inside::$name(_)) => {
                        WebCommand::Inside(Inside::$name(value))
                    })+
                    other => other,
                }
            }
        }
    };
}

sets!(String: Find | Type | Name);
sets!(Secret: Password);
sets!(bool: MatchCase | NoMore);

impl Inside {
    /// Whether a button or a field shows it.
    fn has_words(&self) -> bool {
        matches!(
            self,
            Inside::Reload
                | Inside::LoadPictures
                | Inside::AlwaysLoadPictures
                | Inside::OpenOutside(_)
                | Inside::HidePictures
                | Inside::Find(_)
                | Inside::MatchCase(_)
                | Inside::EndFind
                | Inside::Type(_)
                | Inside::Name(_)
                | Inside::Password(_)
                | Inside::NoMore(_)
                | Inside::StopDownload(_)
                | Inside::HideDownload(_)
                | Inside::Yes
                | Inside::No
                | Inside::Pick(..)
        )
    }

    fn id(&self) -> &'static str {
        match self {
            Inside::Heard => "dukui-web.heard",
            Inside::Standard(standard) => standard.id(),
            Inside::Reload => "dukui-web.reload",
            Inside::LoadPictures => "dukui-web.load-pictures",
            Inside::AlwaysLoadPictures => "dukui-web.always-load-pictures",
            Inside::OpenOutside(_) => "dukui-web.open-outside",
            Inside::HidePictures => "dukui-web.hide-pictures",
            Inside::Find(_) => "dukui-web.find",
            Inside::MatchCase(_) => "dukui-web.match-case",
            Inside::EndFind => "dukui-web.end-find",
            Inside::Ask => "dukui-web.ask",
            Inside::Type(_) => "dukui-web.type",
            Inside::Name(_) => "dukui-web.name",
            Inside::Password(_) => "dukui-web.password",
            Inside::NoMore(_) => "dukui-web.no-more",
            Inside::Yes => "dukui-web.yes",
            Inside::No => "dukui-web.no",
            Inside::Chosen(..) => "dukui-web.chosen",
            Inside::Save(..) => "dukui-web.save",
            Inside::NotSaved(_) => "dukui-web.not-saved",
            Inside::StopDownload(_) => "dukui-web.stop-download",
            Inside::HideDownload(_) => "dukui-web.hide-download",
            Inside::PasteKey => "dukui-web.paste-key",
            Inside::Offer(_) => "dukui-web.offer",
            Inside::Dropped(_) => "dukui-web.dropped",
            Inside::DropOffered => "dukui-web.drop-offered",
            Inside::Pick(_, Pick::OpenLink) => "dukui-web.open-link",
            Inside::Pick(_, Pick::CopyLink) => "dukui-web.copy-link",
            Inside::Pick(_, Pick::CopyPicture) => "dukui-web.copy-picture",
            Inside::Pick(_, Pick::SavePicture) => "dukui-web.save-picture",
            Inside::Answered(..) => "dukui-web.answered",
        }
    }
}
