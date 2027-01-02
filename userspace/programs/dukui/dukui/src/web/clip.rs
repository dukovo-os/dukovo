// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What goes between a page and the clipboard.
//!
//! A page never reads the clipboard by itself. When the person pastes, by a
//! command or by the key for it, each form that the clipboard holds is
//! offered to the page first, and what else they do with the page waits
//! behind that ([`Link::hold`]). What a page copies is put on the clipboard
//! only shortly after the person's input, as all that an app does by itself.

use std::fs::File;
use std::sync::Arc;

use window_protocols::web::messages::Ask;
use window_protocols::web::{OFFER_MOST, STRING_MOST};

use super::command::{Inside, WebCommand};
use super::link::Link;
use super::{WebPage, files};
use crate::clipboard::{self, ClipboardData, DataKind, PasteError};
use crate::file::{Access, FileRef};
use crate::{ModelCx, log};

/// The forms that a page can be offered.
const FORMS: [DataKind; 4] = [DataKind::Files, DataKind::Image, DataKind::Rich, DataKind::Text];

/// A page's end of the clipboard.
#[derive(Default)]
pub(super) struct Clip {
    /// How many forms of a paste are still being read.
    left: usize,
    /// The command that pastes, and whether it pastes the text alone. The
    /// page pastes by itself where a key asked.
    pastes: Option<bool>,
}

impl Clip {
    /// Offers the page what the clipboard holds, for a command that pastes
    /// or, with none, for the key that waits behind this.
    pub(super) fn paste(
        &mut self,
        command: Option<bool>,
        link: &Arc<Link>,
        cx: &mut ModelCx<WebPage>,
    ) {
        // Of two pastes at once the second has what the first is reading.
        if self.left > 0 {
            return;
        }
        link.hold();
        let held = clipboard::current();
        let plain = command == Some(true);
        let forms = FORMS.into_iter().filter(|form| held.has(*form));
        let forms: Vec<_> = forms.filter(|form| !plain || *form == DataKind::Text).collect();
        (self.left, self.pastes) = (forms.len(), command);
        for form in forms {
            cx.paste(&[form], |data: Result<ClipboardData, PasteError>| {
                let data = data.inspect_err(|why| {
                    log::info(format_args!("a page does not get what is pasted: {why}"));
                });
                WebCommand::Inside(Inside::Offer(data.ok()))
            });
        }
        if self.left == 0 {
            self.finish(link);
        }
    }

    /// Offers `data`, or counts a form that is done with none.
    pub(super) fn offer(
        &mut self,
        data: Option<ClipboardData>,
        link: &Arc<Link>,
        cx: &mut ModelCx<WebPage>,
    ) {
        if let Some(files) = data.as_ref().and_then(ClipboardData::as_files) {
            let link = Arc::clone(link);
            // A disk may be slow.
            let offer = move || {
                for (name, file) in files.iter().filter_map(opened) {
                    link.ask_first(Ask::OfferFile { name, file });
                }
            };
            cx.spawn_blocking(offer, |()| WebCommand::Inside(Inside::Offer(None)));
            return;
        }
        if let Some(data) = data {
            offer(&data, |ask| link.ask_first(ask));
        }
        self.left = self.left.saturating_sub(1);
        if self.left == 0 {
            self.finish(link);
        }
    }

    fn finish(&mut self, link: &Link) {
        if let Some(plain) = self.pastes.take() {
            link.ask_first(Ask::Paste { plain });
        }
        link.let_go();
    }
}

/// Hands `ask` each form of `data` but its files.
fn offer(data: &ClipboardData, ask: impl FnMut(Ask)) {
    let forms = [
        ("image/png", data.as_image()),
        ("text/html", data.as_rich().map(str::as_bytes)),
        ("text/plain", data.as_text().map(str::as_bytes)),
    ];
    offer_forms(forms, ask);
}

/// Hands `ask` each of `forms` that there is, by its media type.
pub(super) fn offer_forms<const N: usize>(
    forms: [(&'static str, Option<&[u8]>); N],
    mut ask: impl FnMut(Ask),
) {
    for (kind, bytes) in forms {
        let Some(bytes) = bytes else { continue };
        match files::put(bytes, OFFER_MOST) {
            Ok((file, size)) => ask(Ask::Offer { kind: kind.to_owned(), file, size }),
            Err(why) => log::info(format_args!("a page does not get the {kind}: {why}")),
        }
    }
}

/// The name of `file` and the file itself, which a page may read.
pub(super) fn opened(file: &FileRef) -> Option<(String, File)> {
    let mut name = file.name();
    name.truncate(name.floor_char_boundary(STRING_MOST));
    match file.open_blocking(Access::Read).and_then(|open| Ok(open.into_std()?)) {
        Ok(open) => Some((name, open)),
        Err(why) => {
            log::info(format_args!("a page does not get a file: {why}"));
            None
        }
    }
}
