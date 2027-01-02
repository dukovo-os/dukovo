// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How the sheet that shares a folder looks: who of this computer may do what
//! with it, what that takes of the folders above, and how it stands on the
//! network.

use dukui::format;
use dukui::icon;
use dukui::prelude::*;
use file_work::plan::{May, Whom};
use file_work::split;

use super::{NetworkLevel, OnSharing, Sharing, bad_name, says};
use crate::commands::{AtlasCommand, Choice};
use crate::look::sized;
use crate::properties::PropertiesLevel;
use crate::properties::parts::framed;
use file_kit::sharing::Folder;

/// How wide the sheet is, in points.
const WIDTH: f64 = 616.0;
/// How large the icon of a person or a group is, and one beside a line, in
/// points.
const WHO: f64 = 20.0;
const SIGN: f64 = 16.0;
/// The narrowest the choice of a line is, in points.
const LEVEL: f64 = 150.0;
/// The narrowest the column of the names of the fields is, in points.
const LABEL: f64 = 120.0;
/// How wide the field for the name is, in points.
const NAME: f64 = 220.0;

/// One row of a frame.
fn boxed(row: impl IntoElement<AtlasCommand>) -> Element<AtlasCommand> {
    row.padding(Inset::vertical(8.0).horizontal(10.0))
}

/// The name of a folder, as it is shown.
fn name_of(folder: &Folder) -> String {
    format::file_name(split(&folder.path).map_or("/", |(_, name)| name)).into_owned()
}

/// `words` beside the picture `sign`, with `beside` at the end.
fn line(
    sign: &'static str,
    words: impl IntoElement<AtlasCommand>,
    beside: Option<Element<AtlasCommand>>,
) -> Element<AtlasCommand> {
    let words = words.into_element().width(Length::Fill);
    row![sized(icon::decorative(sign), SIGN), words, beside]
        .spacing(Space::Related)
        .align(Align::Center)
        .into_element()
}

impl Sharing {
    /// The sheet's window.
    #[must_use]
    pub fn dialog(&self) -> Dialog<AtlasCommand> {
        let title = text(t!("atlas-share-title", folder = name_of(&self.found.folder))).heading();
        let trouble = self.trouble.clone().map(|why| line("dialog-warning", text(why), None));
        let here = col![text(t!("atlas-share-people")).group_header(), self.with_people()];
        let on = row![
            text(t!("atlas-share-network")).group_header(),
            toggle(self.wanted.on, |on| says(OnSharing::On(on))),
        ];
        let there = col![
            on.spacing(Space::Related).align(Align::Center),
            self.wanted.on.then(|| self.on_network()),
        ];
        let content = col![
            title,
            here.spacing(Space::Related),
            there.spacing(Space::Related),
            trouble,
            line("shield", text(t!("atlas-share-administrator")).caption(), None),
        ];
        dialog(content.spacing(Space::Unrelated))
            .width(WIDTH)
            .button(says(self.go()))
            .on_cancel(says(OnSharing::Leave))
    }

    /// Who here may do what with it, or why nobody can be chosen.
    fn with_people(&self) -> Element<AtlasCommand> {
        if !self.is_for_people() {
            let why = if self.managed {
                t!("atlas-share-managed")
            } else if self.without_rights {
                t!("atlas-properties-no-rights")
            } else {
                let owner = self.found.people.person(self.found.folder.rights.uid);
                t!("atlas-share-not-yours", owner = owner)
            };
            return framed([boxed(line("dialog-information", text(why), None))]);
        }
        let people = self.wanted.people.iter();
        let mut rows: Vec<Element<AtlasCommand>> =
            people.map(|&(whom, may)| self.person(whom, may)).collect();
        if !self.to_add().is_empty() {
            let add = menu_button(t!("atlas-share-add"), self.whom_to_add());
            rows.push(boxed(row![add]).key("add"));
        } else if rows.is_empty() {
            rows.push(boxed(text(t!("atlas-share-alone"))).key("alone"));
        }
        col![framed(rows), self.way_there()].spacing(Space::Related).into_element()
    }

    /// One line of the list.
    fn person(&self, whom: Whom, may: May) -> Element<AtlasCommand> {
        let (icon, below) = match whom {
            Whom::People(gid) => {
                let count = self.found.people.count(gid);
                ("system-users", t!("atlas-share-group", count = count))
            }
            _ => ("avatar-default", t!("atlas-share-person")),
        };
        let name = self.name_of(whom);
        let of = whom.into();
        let level =
            choice(PropertiesLevel::of(Some(may)), move |level| says(OnSharing::Level(of, level)))
                .of([PropertiesLevel::Look, PropertiesLevel::Change, PropertiesLevel::Nothing])
                .label(|level| match level {
                    PropertiesLevel::Nothing => t!("atlas-share-take-away"),
                    level => level.words(),
                })
                .combo()
                .into_element()
                .accessible_name(name.clone())
                .min_width(LEVEL);
        let who = col![text(name), text(below).caption()].spacing(0.0).width(Length::Fill);
        let line = row![sized(icon::decorative(icon), WHO), who, level];
        let line = line.spacing(Space::Related).align(Align::Center);
        boxed(line).key(match whom {
            Whom::Person(uid) => format!("person {uid}"),
            Whom::People(gid) => format!("group {gid}"),
            Whom::Owner | Whom::Group | Whom::Others => String::new(),
        })
    }

    /// Those who can still come into the list.
    fn whom_to_add(&self) -> ContextMenu<AtlasCommand> {
        let to_add: Vec<(Whom, Text)> =
            self.to_add().into_iter().map(|whom| (whom, self.name_of(whom))).collect();
        ContextMenu::untitled(|entries| {
            for (whom, name) in &to_add {
                let icon = match whom {
                    Whom::People(_) => "system-users",
                    _ => "avatar-default",
                };
                let then = says(OnSharing::Add((*whom).into(), name.clone()));
                let words = name.clone();
                entries.push(item(AtlasCommand::Choice(Box::new(Choice {
                    words,
                    icon: Some(icon),
                    then,
                }))));
            }
        })
    }

    /// What is said of folders above that are closed to those in the list.
    fn way_there(&self) -> Option<Element<AtlasCommand>> {
        let (mine, others) = self.found.closed(&self.wanted.people);
        let whom = |folders: &[&Folder]| {
            if self.found.keeps_all_out(folders, &self.wanted.people) { "all" } else { "some" }
        };
        let folders =
            |folders: &[&Folder]| dukui::format::list(folders.iter().map(|folder| name_of(folder)));
        let through = (!mine.is_empty()).then(|| {
            let (count, whom, folders) = (mine.len(), whom(&mine), folders(&mine));
            let said = t!("atlas-share-closed", folders = folders, count = count, whom = whom);
            let let_them = toggle(self.wanted.through, |on| says(OnSharing::Through(on)));
            line("dialog-information", col![text(said), let_them].spacing(Space::Tight), None)
        });
        let shut = (!others.is_empty()).then(|| {
            let (count, whom, folders) = (others.len(), whom(&others), folders(&others));
            let said = t!("atlas-share-shut", folders = folders, count = count, whom = whom);
            line("dialog-warning", text(said), None)
        });
        let is_any = through.is_some() || shut.is_some();
        is_any.then(|| col![through, shut].spacing(Space::Related).into_element())
    }

    /// How it stands on the network.
    fn on_network(&self) -> Element<AtlasCommand> {
        let network = &self.wanted.network;
        let trouble = self.found.trouble(&network.name).map(bad_name);
        let name = text_field(&network.name, |name| says(OnSharing::Name(name)))
            .error(trouble)
            .on_submit(says(self.go()))
            .into_element()
            .accessible_name(t!("atlas-share-name"))
            .width(Length::Fixed(NAME));
        let sign_in = col![
            text(t!("atlas-share-accounts-may")).caption(),
            row![button(says(OnSharing::Password))],
        ]
        .spacing(Space::Tight);
        let level = if network.read_only { NetworkLevel::Look } else { NetworkLevel::Change };
        let can = choice(level, |level| says(OnSharing::Can(level)))
            .combo()
            .into_element()
            .accessible_name(t!("atlas-share-can"))
            .width(Length::Fill);
        let kinds = row![
            toggle(network.smb, |on| says(OnSharing::Smb(on))),
            toggle(network.nfs, |on| says(OnSharing::Nfs(on))),
        ]
        .spacing(Space::Unrelated);
        let trusts = network.nfs.then(|| {
            let said = text(t!("atlas-share-nfs-trusts")).caption();
            vec![row![].into_element(), said.into_element()]
        });
        let field = |words: Text, field: Element<AtlasCommand>| {
            vec![text(words).into_element().min_width(LABEL), field]
        };
        // What stands under a field has a row of its own, so that the label is
        // on one line with the field.
        let rows = [
            field(t!("atlas-share-name"), row![name].into_element()),
            field(t!("atlas-share-who"), text(t!("atlas-share-accounts")).into_element()),
            vec![row![].into_element(), sign_in.into_element()],
            field(t!("atlas-share-can"), can),
            field(t!("atlas-share-for"), kinds.into_element()),
        ];
        let fields = grid([Length::Shrink, Length::Fill])
            .rows(rows.into_iter().chain(trusts))
            .into_element()
            .spacing(Space::Related);
        let mut rows = vec![boxed(fields).key("fields")];
        rows.extend(self.addresses().into_iter().map(|address| {
            let words = wrap![text(t!("atlas-share-address")), text(Text::data(&address)).mono()];
            let copy = button(says(OnSharing::CopyAddress(address.clone())))
                .into_element()
                .accessible_name(t!("atlas-share-copy-it", address = Text::data(&address)));
            boxed(line("dialog-information", words.spacing(4.0), Some(copy))).key(address)
        }));
        let is_shut = self.found.is_shut_here();
        if is_shut {
            let open_it = toggle(self.wanted.here, |on| says(OnSharing::Here(on)));
            let words = col![text(t!("atlas-share-not-here")), open_it].spacing(Space::Tight);
            rows.push(boxed(line("dialog-warning", words, None)).key("not here"));
        }
        let with_it = self.found.open_with_it(&self.wanted);
        // What is shared here already has opened it.
        if self.found.shares.shares.is_empty() || is_shut && self.wanted.here || !with_it.is_empty()
        {
            let too = (!with_it.is_empty()).then(|| {
                let folders = dukui::format::list(with_it.iter().map(|share| &share.name));
                text(t!("atlas-share-opens-too", folders = folders, count = with_it.len()))
            });
            let words = col![text(t!("atlas-share-firewall")), too].spacing(Space::Tight);
            rows.push(boxed(line("shield", words, None)).key("firewall"));
        }
        framed(rows)
    }

    /// What people type on the other computers.
    fn addresses(&self) -> Vec<String> {
        let network = &self.wanted.network;
        if self.found.trouble(&network.name).is_some() {
            return Vec::new();
        }
        let (computer, name) = (&self.computer, &network.name);
        let smb = network.smb.then(|| format!(r"\\{computer}\{name}"));
        let nfs = network.nfs.then(|| format!("{computer}:/{name}"));
        smb.into_iter().chain(nfs).collect()
    }
}
