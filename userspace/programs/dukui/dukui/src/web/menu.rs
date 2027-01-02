// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The context menu of a page. The engine says what was under the pointer or
//! the cursor when the person asked for it, and the view opens the menu that
//! fits: what a link and a picture can be used for, then the edit commands
//! where there is text, and else where the page can go.

use std::any::Any;
use std::rc::Rc;
use std::sync::Arc;

use window_protocols::web::{Pick, menu as on};

use super::command::{Inside, WebCommand};
use super::link::Link;
use super::view::Around;
use crate::Standard;
use crate::controls::menu::{Collector, Menu, MenuArg, MenuSource, Spec, item, separator};

/// What a menu of the page's is on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct On {
    /// The engine's number for it, which goes back with what is picked.
    pub(super) number: u32,
    /// The bits of `window_protocols::web::menu`.
    pub(super) what: u32,
}

/// The menu of the page of `link`, built each time it opens.
pub(super) fn of(link: &Arc<Link>) -> MenuArg {
    MenuArg::from_source(Rc::new(Source(Arc::clone(link))))
}

struct Source(Arc<Link>);

impl MenuSource for Source {
    fn owner_type(&self) -> &'static str {
        "WebPage"
    }

    fn build(&self, _owner: &dyn Any) -> Option<Vec<Spec>> {
        let on = self.0.menu_on();
        Some(Menu::<Around>::untitled(|menu| fill(menu, on)).specs)
    }
}

fn fill(menu: &mut Collector<Around>, On { number, what }: On) {
    let pick = |pick| item(WebCommand::Inside(Inside::Pick(number, pick)));
    let standard = |standard| item(WebCommand::standard(standard));
    if what & on::LINK != 0 {
        menu.push(pick(Pick::OpenLink));
        menu.push(pick(Pick::CopyLink));
    }
    if what & on::PICTURE != 0 {
        menu.push(pick(Pick::CopyPicture));
        menu.push(pick(Pick::SavePicture));
    }
    if what & (on::LINK | on::PICTURE) != 0 && what & (on::FIELD | on::SELECTION) != 0 {
        menu.push(separator());
    }
    if what & on::FIELD != 0 {
        for command in [Standard::Cut, Standard::Copy, Standard::Paste, Standard::SelectAll] {
            menu.push(standard(command));
        }
    } else if what & on::SELECTION != 0 {
        menu.push(standard(Standard::Copy));
    } else if what == 0 {
        for command in [Standard::Back, Standard::Forward, Standard::Refresh, Standard::SelectAll] {
            menu.push(standard(command));
        }
    }
}
