// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The menu of columns that a header opens (`.column_menu`, section 13.2
//! of the design): every column with a mark beside those that show, and
//! the ways to fit the columns and to put them back.
//!
//! It is built each time it opens, as what "Fit this one" does depends on
//! the rows in view then.

use std::any::Any;
use std::rc::Rc;

use crate::controls::menu::{Check, MenuArg, MenuSource, Spec, context_menu_of};
use crate::element::Element;
use crate::text::Text;
use crate::{CommandState, log};

use super::columns::{ColumnLayout, Meta};
use super::shared::Shared;

/// The menu of the header of the column `column`.
struct ColumnMenu {
    shared: Rc<Shared>,
    column: usize,
}

/// `header`, the header of the column `column`, with its menu when the
/// table offers one.
pub(super) fn offered<C>(header: Element<C>, shared: &Rc<Shared>, column: usize) -> Element<C> {
    if !shared.has_menu() {
        return header;
    }
    let menu = ColumnMenu { shared: Rc::clone(shared), column };
    context_menu_of(header, &MenuArg::from_source(Rc::new(menu)))
}

/// Says that a table of the component `owner` offers a menu that has
/// nothing to change.
pub(super) fn warn_of_no_layout(owner: &'static str) {
    log::bug(format_args!(
        "a table in the view of {owner} has a `.column_menu` and no `.columns(value, make)`: the \
         menu has no layout to change, and does not open"
    ));
}

impl MenuSource for ColumnMenu {
    fn owner_type(&self) -> &'static str {
        "table"
    }

    fn build(&self, _owner: &dyn Any) -> Option<Vec<Spec>> {
        let (rare, usual): (Vec<&Meta>, Vec<&Meta>) =
            self.shared.columns.iter().partition(|column| column.rare);
        let mut items: Vec<Spec> = usual.into_iter().filter_map(|meta| self.tick(meta)).collect();
        if !rare.is_empty() {
            items.push(Spec::Submenu {
                label: Text::message("dukui-table-more-columns"),
                mark: None,
                items: Rc::new(rare.into_iter().filter_map(|meta| self.tick(meta)).collect()),
            });
        }
        items.push(Spec::Separator);
        let shown = self.shared.arrange();
        items.extend([
            self.change("dukui-table-fit-column", self.shared.fitted(&[self.column]))?,
            self.change("dukui-table-fit-columns", self.shared.fitted(&shown))?,
            self.change("dukui-table-reset-columns", ColumnLayout::new())?,
        ]);
        Some(items)
    }
}

impl ColumnMenu {
    /// The item that shows or hides the column of `meta`.
    fn tick(&self, meta: &Meta) -> Option<Spec> {
        let layout = self.shared.layout();
        let shows = layout.shows(meta);
        let state = meta
            .required
            .then(|| CommandState::unavailable(Text::message("dukui-table-column-always-shows")));
        Some(Spec::Command {
            act: self.shared.act_for(layout.with_hidden(&meta.id, shows))?,
            label: Some(meta.title.clone()),
            check: Check::Mark(shows),
            beside: None,
            state,
            own: Rc::default(),
        })
    }

    /// The item titled `label` that gives the table the layout `next`.
    fn change(&self, label: &'static str, next: ColumnLayout) -> Option<Spec> {
        let state = (next == self.shared.layout())
            .then(|| CommandState::unavailable(Text::message("dukui-table-columns-are-so")));
        Some(Spec::Command {
            act: self.shared.act_for(next)?,
            label: Some(Text::message(label)),
            check: Check::None,
            beside: None,
            state,
            own: Rc::default(),
        })
    }
}
