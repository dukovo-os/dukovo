// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a chooser shows: what is asked for, the way to the folder, the
//! sidebar and the files, and at the foot what the person says beside them.

use dukui::TextAlign;
use dukui::format;
use dukui::prelude::*;
use dukui::sheet;
use file_kit::menus::{Around, Does, Line, Part};
use file_types::Class;
use file_work::apps::{Along, How};
use file_work::names::stem_and_ending;

use super::acts::Taken;
use super::{Accepts, Chooser, Foot, OnChoosing, Shown, kind_words};
use crate::commands::{About, AtlasCommand};
use crate::common::Common;
use crate::history::Along as Way;
use crate::look::{Ground, ground};
use crate::menu::entry;
use crate::window::Atlas;
use crate::{parts, preview};

/// The field for the name, for the focus.
pub(super) const NAME: &str = "atlas.chooser.name";
/// The button that goes back to the name, for the focus.
pub(super) const ANOTHER: &str = "atlas.chooser.another";

/// How narrow a chooser is, in points, whose sidebar is a menu.
const NARROW: f64 = 540.0;
/// How wide the field for what to look for is in one.
const SEARCH: f64 = 110.0;
/// How wide the words before a field are.
const WORDS: f64 = 90.0;

fn says(said: OnChoosing) -> AtlasCommand {
    AtlasCommand::Choosing(said)
}

/// The window of the chooser `chooser`, which `atlas` is.
pub(crate) fn window(atlas: &Atlas, chooser: &Chooser) -> Element<AtlasCommand> {
    let title = title(chooser);
    let window = sheet(title.clone(), responsive(within))
        .window_title(title)
        .dialog(atlas.dialog())
        .offer(says(OnChoosing::Cancel));
    AtlasCommand::keyed_in_chooser().fold(window, |window, command| window.offer(command))
}

fn title(chooser: &Chooser) -> Text {
    match (&chooser.title, &chooser.how) {
        // No words of the program's stand over what it asks for here.
        (_, How::FolderInPlace) => t!("atlas-chooser-folder"),
        (Some(title), _) => Text::data(&format::file_name(title)),
        (None, How::One) => t!("atlas-chooser-one"),
        (None, How::Many) => t!("atlas-chooser-many"),
        (None, How::Folder | How::FolderToRead) => t!("atlas-chooser-folder"),
        (None, How::Save(_)) => t!("atlas-chooser-save"),
    }
}

fn within(atlas: &Atlas, room: dukui::Room) -> Element<AtlasCommand> {
    let Some(chooser) = atlas.chooser.as_deref() else { return Element::empty() };
    let is_wide = room.width() >= NARROW;
    let shown = atlas.used();
    let files = match shown.search() {
        Some(search) => parts::found(atlas, shown, search),
        None => parts::folder(atlas, shown),
    };
    let files = pane(files).min_width(200.0);
    let sidebar = is_wide.then(|| parts::sidebar(atlas).key("sidebar"));
    let preview = chooser.has_preview().then(|| {
        let preview = preview::pane(atlas).width(Length::Fixed(parts::PREVIEW_LEAST));
        pane(preview).min_width(parts::PREVIEW_LEAST).key("preview")
    });
    let sides = sidebar.into_iter().chain([files.key("folder")]).chain(preview);
    let sides = split(sides).id("atlas.chooser.sides");
    col![
        text(title(chooser)).heading().single_line(),
        way(atlas, is_wide),
        ground(Ground::Frame, sides).height(Length::Fill),
        parts::troubles(atlas),
        foot(atlas, chooser),
    ]
    .spacing(Space::Related)
    .into_element()
}

/// Back, Forward and the address, with a new folder, the views, the preview
/// and the field for what to look for behind them, and before them the
/// places if there is no sidebar.
fn way(atlas: &Atlas, has_sidebar: bool) -> Element<AtlasCommand> {
    let common = atlas.common.get();
    let pane = atlas.used();
    let around = atlas.around(&common, pane, &[], &[]);
    let places = (!has_sidebar).then(|| parts::places(atlas).icon("sidebar-pane").icon_only());
    let new = entry(&Part::Line(around.line(Does::NewFolder)), &About::Chosen).icon_only();
    let views = views(&around).icon("view-list-details").icon_only();
    let preview = Line { icon: Some("preview-pane"), ..around.line(Does::PreviewPane) };
    let preview = entry(&Part::Line(preview), &About::Chosen).icon_only();
    let search = parts::field(atlas, pane);
    let search = if has_sidebar { search } else { search.width(Length::Fixed(SEARCH)) };
    row![
        parts::ball(atlas, pane, Way::Back),
        parts::ball(atlas, pane, Way::Forward),
        parts::address(atlas, pane),
        command_bar![places, new, views, preview].inline(),
        search,
    ]
    .spacing(Space::Related)
    .align(Align::Center)
    .into_element()
}

/// The menu of views, without what is for all of Atlas.
fn views(around: &Around<'_>) -> menu::Entry<AtlasCommand> {
    menu::submenu_of(t!("atlas-views"), |entries| {
        crate::menu::put(&around.views().for_chooser().parts, &About::Chosen, entries);
    })
}

/// What stands under the files.
fn foot(atlas: &Atlas, chooser: &Chooser) -> Element<AtlasCommand> {
    let common = atlas.common.get();
    let name = chooser.saves().then(|| {
        let (stem, _) = stem_and_ending(&chooser.name);
        let field = text_field(&chooser.name, |name| says(OnChoosing::Name(name)))
            .selected_to(stem.len())
            .on_submit(says(OnChoosing::Accept(Accepts::Save)))
            .into_element()
            .id(NAME)
            .accessible_name(t!("atlas-chooser-name"))
            .initial_focus();
        line(t!("atlas-chooser-name"), field)
    });
    let kinds = (!chooser.list.is_empty()).then(|| {
        let words =
            if chooser.saves() { t!("atlas-chooser-kind") } else { t!("atlas-chooser-show") };
        let label = |at: &u32| match chooser.list.get(*at as usize) {
            Some(Shown::Together) => t!("atlas-chooser-together"),
            Some(&Shown::Kind(at)) if chooser.saves() => kind_words(&chooser.kinds[at]),
            Some(&Shown::Kind(at)) => Text::data(&format::file_name(&chooser.kinds[at].name)),
            Some(Shown::All) | None => t!("atlas-chooser-all"),
        };
        let saves = chooser.saves();
        let shows =
            move |at| says(if saves { OnChoosing::Kind(at) } else { OnChoosing::Shows(at) });
        let list = choice(chooser.shows as u32, shows).of(0..chooser.list.len() as u32);
        let list = list.label(label).combo().into_element().accessible_name(words.clone());
        line(words, list)
    });
    let last = match &chooser.foot {
        Foot::Replace(taken) => question(atlas, taken),
        Foot::Buttons | Foot::Sent => {
            let gets = lines(atlas, chooser, &common).into_iter().enumerate();
            let gets = col(gets.map(|(at, line)| text(line).caption().key(at)));
            let accepts = match chooser.how {
                How::One | How::Many => Accepts::Files,
                How::Folder | How::FolderToRead | How::FolderInPlace => Accepts::Folder,
                How::Save(_) => Accepts::Save,
            };
            let accept = button(says(OnChoosing::Accept(accepts))).primary();
            let cancel = button(says(OnChoosing::Cancel));
            if chooser.how == How::FolderInPlace {
                // What there is to read has the whole width, above the press.
                let buttons = row![spacer(), accept, cancel].spacing(Space::Related);
                let foot = col![gets, buttons].spacing(Space::Related);
                return foot.accessible_name(t!("atlas-chooser-means"));
            }
            row![gets.width(Length::Fill), accept, cancel]
                .spacing(Space::Related)
                .align(Align::Center)
                .into_element()
        }
    };
    col![name, kinds, last].spacing(Space::Related).into_element()
}

/// `field` with `words` before it.
fn line(words: Text, field: Element<AtlasCommand>) -> Element<AtlasCommand> {
    let words = text(words).caption().text_align(TextAlign::End).width(Length::Fixed(WORDS));
    row![words, field.width(Length::Fill)]
        .spacing(Space::Related)
        .align(Align::Center)
        .into_element()
}

/// Whether the file that has the name is to be replaced.
fn question(atlas: &Atlas, taken: &Taken) -> Element<AtlasCommand> {
    let name = format::file_name(&taken.name).into_owned();
    let size = format::file_size(taken.seen.size);
    let words = match taken.changed {
        Some(changed) => {
            let when = format::when(changed, atlas.now);
            t!("atlas-chooser-replace", name = name, when = when, size = size)
        }
        None => t!("atlas-chooser-replace-size", name = name, size = size),
    };
    let both = taken.beside.clone().map(|path| button(says(OnChoosing::KeepBoth(path))));
    let content = row![
        dukui::icon::decorative("dialog-question"),
        text(words).width(Length::Fill),
        button(says(OnChoosing::Replace)).primary(),
        both,
        button(says(OnChoosing::Back)).into_element().id(ANOTHER),
    ];
    let content = content.spacing(Space::Related).align(Align::Center);
    ground(Ground::Asks, content.padding(Inset::vertical(7.0).horizontal(12.0)))
}

/// What stands beside the buttons. Before a program works in a folder of the
/// person's they read what that means, or why it cannot.
fn lines(atlas: &Atlas, chooser: &Chooser, common: &Common) -> Vec<Text> {
    let gets = gets(atlas, chooser, common);
    if chooser.how != How::FolderInPlace {
        return gets.into_iter().collect();
    }
    if let Some(why) = atlas.cannot_accept() {
        return vec![why];
    }
    gets.into_iter().chain([t!("atlas-chooser-runs-later"), t!("atlas-chooser-keeps")]).collect()
}

/// What the program gets, if it sees nothing else.
fn gets(atlas: &Atlas, chooser: &Chooser, common: &Common) -> Option<Text> {
    let id = chooser.app.as_ref()?;
    let app = common.apps().by_id(id).map_or(&**id, |app| &app.name);
    let app = format::file_name(app).into_owned();
    if chooser.how.is_folder() {
        let folder = atlas.folder_to_give().map(|path| common.places().words(&path));
        return Some(match folder {
            Some(folder) if chooser.how == How::FolderToRead => {
                t!("atlas-chooser-reads-folder", app = app, folder = folder)
            }
            Some(folder) => t!("atlas-chooser-gets-folder", app = app, folder = folder),
            None => t!("atlas-chooser-gets-choice", app = app),
        });
    }
    let chosen = atlas.used().chosen_items();
    Some(match (&chosen[..], &chooser.along[..]) {
        _ if chooser.saves() => t!("atlas-chooser-gets-one", app = app, class = "file"),
        ([], _) => t!("atlas-chooser-gets-choice", app = app),
        ([one], _) if one.is_folder() => t!("atlas-chooser-gets-choice", app = app),
        ([one], []) => {
            t!("atlas-chooser-gets-one", app = app, class = class_word(one.kind.class()))
        }
        (files, []) => t!("atlas-chooser-gets-many", app = app, count = files.len()),
        (files, along) => gets_along(app, files.len(), along),
    })
}

/// The same with what goes along with `count` files.
fn gets_along(app: String, count: usize, along: &[Along]) -> Text {
    let name = |along: &Along| {
        let name = file_work::split(&along.path).map_or(&*along.path, |(_, name)| name);
        format::file_name(name).into_owned()
    };
    match along.iter().find(|along| along.folder) {
        Some(folder) => {
            t!("atlas-chooser-gets-its-folder", app = app, count = count, folder = name(folder))
        }
        None => match along {
            [one] => t!("atlas-chooser-gets-with", app = app, count = count, name = name(one)),
            _ => t!("atlas-chooser-gets-with-more", app = app, count = count, more = along.len()),
        },
    }
}

/// The word by which the line at the foot knows files of the class `class`.
fn class_word(class: Class) -> &'static str {
    match class {
        Class::Picture => "picture",
        Class::Song => "song",
        Class::Video => "video",
        _ => "file",
    }
}
