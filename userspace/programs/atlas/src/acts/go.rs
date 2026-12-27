// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Going about: back, forward and up, and to an address that is typed.

use dukui::Cx;
use file_kit::places::{NETWORK, Where};
use file_work::split;

use crate::address::beneath::beneath;
use crate::address::field::{self, Field, Ground};
use crate::bring_in::PhotosCommand;
use crate::commands::{About, AtlasCommand, MenuOf, OnAddress, Said};
use crate::common::CommonCommand;
use crate::connecting::OnConnecting;
use crate::history::Along;
use crate::pane::{Left, Pane, PaneId};
use crate::window::Atlas;

/// The address of a pane as a field, and how often it was opened again
/// without being left.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FieldId(pub PaneId, pub u32);

/// The look at what the address of a pane could mean, or where it leads.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct LookId(PaneId);

impl Atlas {
    /// The pane in use goes to `to`.
    pub(crate) fn use_goes(&mut self, to: Where, coming: Left, cx: &mut Cx<Atlas>) {
        self.go(self.used().id(), to, coming, cx);
    }

    pub(super) fn walk(&mut self, along: Along, cx: &mut Cx<Atlas>) {
        let id = self.used().id();
        self.on_pane(id, |pane, with| pane.walk(along, 1, with, cx));
    }

    /// The place above the one in use, and the name it has there. Above the
    /// top of each drive are the drives.
    pub(crate) fn above(&self) -> Option<(Where, &str)> {
        self.above_of(self.used())
    }

    /// The same for `pane`.
    pub(crate) fn above_of<'a>(&self, pane: &'a Pane) -> Option<(Where, &'a str)> {
        let common = self.common.get();
        match pane.place() {
            Where::Computer
            | Where::Trash
            | Where::Recent
            | Where::Shared
            | Where::Network
            | Where::Search(_) => None,
            Where::Earlier(was) => {
                let (_, name) = split(was.path())?;
                Some((Where::Earlier(was.parent()?), name))
            }
            Where::Photos(path) => Some((Where::Folder(path.clone()), "")),
            place @ (Where::Folder(path) | Where::Administrator(path)) => {
                let Some((above, name)) = split(path).filter(|_| !common.is_top(path)) else {
                    return Some((Where::Computer, ""));
                };
                // The card of a place has its path for a key.
                if above == NETWORK {
                    return Some((Where::Network, path));
                }
                let above = above.to_owned();
                Some(match place {
                    Where::Administrator(_) => (Where::Administrator(above), name),
                    _ => (Where::Folder(above), name),
                })
            }
        }
    }

    /// Goes to the folder above, and chooses the one it was in.
    pub(super) fn up(&mut self, cx: &mut Cx<Atlas>) {
        let Some((above, name)) = self.above() else { return };
        let coming = if name.is_empty() { Left::default() } else { Left::on(name.into()) };
        self.use_goes(above, coming, cx);
    }

    pub(super) fn home(&mut self, cx: &mut Cx<Atlas>) {
        let home = self.common.get().places().home().to_owned();
        self.go_to(home, cx);
    }

    pub(super) fn go_to(&mut self, path: String, cx: &mut Cx<Atlas>) {
        self.use_goes(Where::Folder(path), Left::default(), cx);
    }

    pub(super) fn read_again(&mut self, cx: &mut Cx<Atlas>) {
        if self.used().photos.is_some() {
            self.on_photos(self.used().id(), PhotosCommand::LookAgain, cx);
        }
        if let Some(rows) = self.halves_mut().used_mut().rows_mut() {
            rows.read_again();
        }
        cx.send(&self.common, CommonCommand::Opened(self.used().place().clone()));
    }

    /// Turns the address into a field with the path of `about`, or of the
    /// folder in use.
    pub(super) fn edit_path(&mut self, about: &About, cx: &mut Cx<Atlas>) {
        let place = match about {
            About::Place(place) => place.clone(),
            _ => self.used().place().clone(),
        };
        let text = field::written(&place, |words| cx.words(words));
        let pane = self.halves_mut().used_mut();
        let field = Field::opened(text, pane.field.as_ref());
        cx.focus(FieldId(pane.id(), field.again));
        pane.field = Some(field);
    }

    /// The path that is typed begins with `text`.
    pub(crate) fn write_address(&mut self, text: String, cx: &mut Cx<Atlas>) {
        self.edit_path(&About::Chosen, cx);
        let id = self.used().id();
        if let Some(field) = &mut self.halves_mut().used_mut().field {
            field.is_begun = true;
        }
        self.addressed(id, OnAddress::Typed(text), cx);
    }

    /// What was typed, or found for it, in the address of the pane `id`.
    pub(crate) fn addressed(&mut self, id: PaneId, said: OnAddress, cx: &mut Cx<Atlas>) {
        match said {
            OnAddress::Edit => self.edit_path(&About::Chosen, cx),
            OnAddress::Typed(text) => self.typed(id, text, cx),
            OnAddress::Beneath(step, above) => {
                let ground = self.ground(id, cx);
                cx.spawn_blocking(
                    move || beneath(&above, &ground),
                    move |found| {
                        AtlasCommand::Pane(id, Said::Address(OnAddress::Listed(step, found)))
                    },
                )
                .latest(MenuOf::Arrow(id, step));
            }
            OnAddress::Listed(step, found) => {
                if let Some(pane) = self.pane_mut(id) {
                    pane.beneath = Some((step, found));
                    cx.show_menu(MenuOf::Arrow(id, step));
                }
            }
            OnAddress::Enter => {
                let Some(text) = self.field(id).map(|field| field.text.clone()) else { return };
                let ground = self.ground(id, cx);
                cx.spawn_blocking(
                    move || field::look(&text, &ground),
                    move |leads| AtlasCommand::Pane(id, Said::Address(OnAddress::Leads(leads))),
                )
                .latest(LookId(id));
            }
            OnAddress::Leave => {
                if let Some(pane) = self.pane_mut(id) {
                    pane.field = None;
                    cx.focus(pane.list());
                }
            }
            OnAddress::Read => {
                if let Some(field) = self.field(id) {
                    field.wrong = None;
                }
            }
            OnAddress::Found(text, found) => {
                if let Some(field) = self.field(id).filter(|field| field.text == text) {
                    field.found = found;
                }
            }
            OnAddress::Leads(Ok(there)) => {
                let coming = there.chosen.map_or_default(Left::on);
                self.go(id, there.at, coming, cx);
            }
            OnAddress::Leads(Err(wrong)) if wrong.is_elsewhere => {
                let Some(pane) = self.pane_mut(id) else { return };
                let Some(typed) = pane.field.take().map(|field| field.text) else { return };
                self.connecting(OnConnecting::To(id, typed), cx);
            }
            OnAddress::Leads(Err(wrong)) => {
                if let Some(field) = self.field(id) {
                    cx.announce(wrong.said().clone());
                    field.wrong = Some(wrong);
                }
            }
        }
    }

    fn field(&mut self, id: PaneId) -> Option<&mut Field> {
        self.pane_mut(id)?.field.as_mut()
    }

    /// Takes in what was typed and looks for the folders it could mean.
    fn typed(&mut self, id: PaneId, text: String, cx: &mut Cx<Atlas>) {
        let ground = self.ground(id, cx);
        let Some(field) = self.field(id) else { return };
        field.typed(text.clone());
        cx.spawn_blocking(
            move || {
                let found = field::complete(&text, &ground);
                (text, found)
            },
            move |(text, found)| {
                AtlasCommand::Pane(id, Said::Address(OnAddress::Found(text, found)))
            },
        )
        .latest(LookId(id));
    }

    /// What an address in the pane `id` is read against.
    fn ground(&self, id: PaneId, cx: &Cx<Atlas>) -> Ground {
        let common = self.common.get();
        let folder = self.pane(id).and_then(Pane::path).unwrap_or_else(|| common.places().home());
        Ground::of(&common, folder, self.shows_hidden(), |words| cx.words(words))
    }
}
