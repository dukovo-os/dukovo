// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How the page looks: what is new on the phone, the photos by day, and at
//! its foot where they go.

use dukui::prelude::*;
use dukui::style::Token;
use dukui::time::Date;
use dukui::{GridColumns, Selecting, StatusPage, Weight, format, icon, menu};
use file_kit::names::{self, Name};
use file_kit::phones::words;
use file_kit::photos::{Folders, Shot};
use file_kit::pictures::print;
use file_kit::work;
use file_work::phones::Photo;

use super::{BringIn, Looking, PhotosCommand, Size, goal};
use crate::commands::{AtlasCommand, MenuOf};
use crate::listed::ListId;
use crate::look::{Face, Ground, Sign, foot, ground, press, sign, sized};
use crate::pane::{Pane, PaneId};
use crate::window::Atlas;
use crate::words::none;

/// The room between two photos, in points.
const GAP: f64 = 5.0;
/// The room around them.
const AROUND: f64 = 11.0;
/// How large the icon is that stands for a photo, beside its height.
const ICON: f64 = 0.6;
/// How large the icon is on the picture of a video, beside its height.
const MARK: f64 = 0.3;
/// How high the row is with the folder that they go to.
const ROW: f64 = 24.0;
/// How wide the list of folders is.
const FOLDERS: f64 = 164.0;

/// The page `photos` of `pane`.
pub fn page(atlas: &Atlas, pane: &Pane, photos: &BringIn) -> Element<AtlasCommand> {
    let page = Page { atlas, id: pane.id(), of: photos };
    if let Some(instead) = page.instead() {
        return instead.into_element();
    }
    let photos = page.grid(pane.list()).height(Length::Fill);
    col![page.head(), page.notice(), photos, page.goal()].spacing(0.0).into_element()
}

/// A page and where it stands.
struct Page<'a> {
    atlas: &'a Atlas,
    id: PaneId,
    of: &'a BringIn,
}

/// The page of the pane `id`, for a list that asks `atlas` for its rows.
fn of(atlas: &Atlas, id: PaneId) -> Option<Page<'_>> {
    Some(Page { atlas, id, of: atlas.photos(id)? })
}

impl Page<'_> {
    /// What does `command` on this page.
    fn does(&self, command: PhotosCommand) -> AtlasCommand {
        AtlasCommand::Photos(self.id, command)
    }

    fn size(&self) -> Size {
        self.atlas.kept.get().photos.size
    }

    /// What stands in place of everything while the phone shows no photos,
    /// or has none.
    fn instead(&self) -> Option<StatusPage<AtlasCommand>> {
        let common = self.atlas.common.get();
        let Some(phone) = &self.of.phone else {
            // It is not known yet who is there.
            common.phones_there()?;
            let page = status_page("phone", t!("atlas-photos-gone", name = self.name()));
            return Some(page.description(t!("atlas-photos-gone-why")));
        };
        let icon = self.icon();
        if !phone.is_open {
            let (title, why) = words::closed(phone)
                .unwrap_or_else(|| (Text::data(&words::name(phone)), t!("atlas-photos-no-card")));
            return Some(status_page(icon, title).description(why));
        }
        let photos = &self.of.photos;
        if photos.new_ones().photos + photos.came_before().photos > 0 {
            return None;
        }
        match &self.of.looking {
            Looking::GoesOn => None,
            Looking::Done => Some(status_page(icon, words::no_photos(phone))),
            Looking::AllBut(unread) => Some(self.unreadable(not_read(*unread))),
            Looking::Failed(why) => Some(self.unreadable(work::words::why(why))),
        }
    }

    /// What stands in place of everything when no photo could be read,
    /// because of `why`.
    fn unreadable(&self, why: Text) -> StatusPage<AtlasCommand> {
        let page = status_page("dialog-warning", t!("atlas-photos-unreadable"));
        page.description(why).command(self.does(PhotosCommand::LookAgain))
    }

    /// The icon of the phone or camera.
    fn icon(&self) -> &'static str {
        self.atlas.common.get().places().icon(&self.of.path)
    }

    /// The name of the phone, that of its folder once it is gone.
    fn name(&self) -> String {
        match &self.of.phone {
            Some(phone) => words::name(phone),
            None => names::shown(file_work::split(&self.of.path).map_or("", |(_, name)| name))
                .into_owned(),
        }
    }

    /// The name of the phone, what is new on it, and which photos show.
    fn head(&self) -> Element<AtlasCommand> {
        let name = text(Text::data(&self.name())).category().color(Token::Instruction);
        let line = text(self.line()).caption().single_line().width(Length::Fill);
        let shows_all = self.of.photos.shows_all();
        let shown = PhotosCommand::ShowAll(shows_all).words().unwrap_or_else(none);
        let shown = t!("atlas-photos-show", which = shown);
        let menu = MenuOf::PhotosShown(self.id);
        let shown = opens(menu, shown.clone(), text(shown).caption().link());
        let shown = shown.context_menu(menu::Menu::untitled(|entries| {
            for all in [false, true] {
                let does = self.does(PhotosCommand::ShowAll(all));
                entries.push(menu::radio_item(shows_all == all, does));
            }
        }));
        let below = row![line, shown].spacing(Space::Related).align(Align::End);
        let head = col![name.into_element().heading_level(1), below].spacing(Space::Tight);
        let room = Inset::vertical(8.0).horizontal(AROUND).bottom(6.0);
        ground(Ground::Head, head.padding(room))
    }

    /// "38 new since December 1, 164 MB · 1,204 came in before".
    fn line(&self) -> Text {
        let photos = &self.of.photos;
        let (new, before) = (photos.new_ones(), photos.came_before().photos);
        if self.of.looking == Looking::GoesOn {
            return t!("atlas-photos-looking", count = new.photos + before);
        }
        let size = names::size(new.bytes, self.atlas.common.get().units());
        match (new.photos, photos.since()) {
            (0, _) => t!("atlas-photos-nothing-new", before = before),
            (count, Some(day)) => t!(
                "atlas-photos-new-since",
                count = count,
                day = names::day(day, self.atlas.now.date()),
                size = size,
                before = before
            ),
            (count, None) => {
                t!("atlas-photos-new", count = count, size = size, before = before)
            }
        }
    }

    /// What went wrong, over the photos.
    fn notice(&self) -> Option<Element<AtlasCommand>> {
        let words = match (&self.of.trouble, &self.of.looking) {
            (Some(trouble), _) => trouble.clone(),
            (None, Looking::AllBut(unread)) => not_read(*unread),
            (None, Looking::Failed(why)) => {
                t!("atlas-photos-not-all", why = work::words::why(why))
            }
            _ => return None,
        };
        let again = self.of.trouble.is_none();
        let again = again.then(|| button(self.does(PhotosCommand::LookAgain)));
        let words = text(words).width(Length::Fill);
        let line = row![sized(icon::decorative("dialog-warning"), 16.0), words, again];
        let line = line.spacing(Space::Related).align(Align::Center);
        Some(ground(Ground::Head, line.padding(Inset::vertical(7.0).horizontal(AROUND))))
    }

    /// The photos by day.
    fn grid(&self, name: ListId) -> Element<AtlasCommand> {
        let id = self.id;
        let does = move |command| AtlasCommand::Photos(id, command);
        let (width, _) = self.size().points();
        let photos =
            move |atlas: &Atlas| of(atlas, id).map_or_default(|page| page.of.photos.keys());
        let cell = move |atlas: &Atlas, key: &Name| {
            of(atlas, id).map_or_else(Element::empty, |page| page.cell(key))
        };
        let days = move |atlas: &Atlas| {
            of(atlas, id).map_or_default(|page| page.of.photos.days().to_vec())
        };
        let heading = move |atlas: &Atlas, day: &Option<Date>| {
            of(atlas, id).map_or_else(Element::empty, |page| page.heading(*day))
        };
        grid_list(photos, cell)
            .columns(GridColumns::Spread(width))
            .gap(GAP)
            .selection(self.of.photos.selection(), move |change| {
                does(PhotosCommand::Select(change))
            })
            .selecting(Selecting::new().by_frame().by_header().by_check_boxes())
            .row_name(move |atlas: &Atlas, key: &Name| {
                of(atlas, id).map_or_else(none, |page| page.spoken(key))
            })
            .on_visible(move |seen| does(PhotosCommand::Seen(seen)))
            .on_zoom(move |steps| does(PhotosCommand::Zoomed(steps)))
            .inset(AROUND)
            .empty(self.nothing_new())
            .sections(days, heading)
            .accessible_name(t!("atlas-photos-photos"))
            .id(name)
            .initial_focus()
    }

    /// What shows when all came in before: how many, and the folder that
    /// they went to from here.
    fn nothing_new(&self) -> Element<AtlasCommand> {
        if self.of.looking == Looking::GoesOn {
            return Element::empty();
        }
        let title = match self.of.looking {
            Looking::Done => t!("atlas-photos-all-here"),
            _ => t!("atlas-photos-no-more-found"),
        };
        let page = status_page(self.icon(), title);
        let before = self.of.photos.came_before().photos;
        let page = page.description(t!("atlas-photos-came-before", count = before));
        let next = match self.of.went_to.clone().filter(|_| !self.of.brings) {
            Some(folder) => PhotosCommand::Open(folder),
            None => PhotosCommand::ShowAll(true),
        };
        page.command(self.does(next)).into_element()
    }

    /// "Sunday, December 20" and "12 photos".
    fn heading(&self, day: Option<Date>) -> Element<AtlasCommand> {
        let words = match day {
            Some(day) => day_words(day, self.atlas.now.date()),
            None => t!("atlas-photos-no-day"),
        };
        let photos = &self.of.photos;
        let all = photos.days().iter().find(|(other, _)| *other == day);
        let all = all.map_or(0, |(_, count)| *count);
        let videos = photos.videos_on(day);
        let count = match (all - videos, videos) {
            (photos, 0) => t!("atlas-photos-count", count = photos),
            (0, videos) => t!("atlas-photos-count-videos", count = videos),
            (photos, videos) => t!("atlas-photos-count-both", photos = photos, videos = videos),
        };
        let style = TextStyle::body().weight(Weight::Semibold);
        let count = text(count).color(Token::Muted);
        let rule = ground(Ground::Rule, Element::empty().height(Length::Fixed(1.0)));
        let line = row![
            text(words).style(style).color(Token::Instruction),
            count,
            rule.width(Length::Fill)
        ];
        let line = line.spacing(Space::Related).align(Align::Center);
        line.padding(Inset::default().bottom(2.0))
    }

    /// The photo with the key `key`.
    fn cell(&self, key: &Name) -> Element<AtlasCommand> {
        let Some(shot) = self.of.photos.get(key) else { return Element::empty() };
        let (width, height) = self.size().points();
        let (wide, high) = (Length::Fixed(width), Length::Fixed(height));
        let pictured = self.atlas.pictured.get();
        let photo = match pictured.get(&shot.photo.path) {
            Some(picture) => {
                let picture = print(picture).fit(Fit::Cover).width(wide).height(high);
                if shot.photo.video {
                    // Its picture alone looks like a photo's.
                    let film = icon::decorative(icon_of(&shot.photo));
                    picture.overlay(sized(film, (height * MARK).round()), Anchor::BottomEnd)
                } else {
                    picture
                }
            }
            None => {
                let icon = sized(icon::decorative(icon_of(&shot.photo)), (height * ICON).round());
                let icon = in_the_middle(icon).width(wide).height(high);
                ground(Ground::Field { past: false }, icon)
            }
        };
        photo.tooltip(self.tip(shot))
    }

    /// The name, the size and the time of a photo, and that it came in
    /// before.
    fn tip(&self, shot: &Shot) -> Text {
        let size = names::size(shot.photo.size, self.atlas.common.get().units());
        let name = Text::data(&names::shown(shot.name()));
        let when = shot.photo.taken.map(|seconds| {
            names::when_in_full(names::instant(file_work::plan::Moment(seconds, 0)))
        });
        let before = (!shot.is_new).then(|| t!("atlas-photos-came-in"));
        let lines = [Some(size), when, before].into_iter().flatten();
        lines.fold(name, |above, below| t!("atlas-tip", above = above, below = below))
    }

    fn spoken(&self, key: &Name) -> Text {
        let Some(shot) = self.of.photos.get(key) else { return none() };
        let name = Text::data(&names::shown(shot.name()));
        if shot.is_new { name } else { t!("atlas-photos-spoken-before", name = name) }
    }

    /// Where the photos go, and the button that brings them in.
    fn goal(&self) -> Element<AtlasCommand> {
        let (id, common, kept) = (self.id, self.atlas.common.get(), self.atlas.kept.get());
        let does = move |command| AtlasCommand::Photos(id, command);
        let (places, habits) = (common.places(), &kept.photos);
        let offered = habits.offered(places).into_iter().map(Some);
        let to = move |folder| does(PhotosCommand::To(folder));
        let folder = choice(Some(habits.folder(places)), to)
            .of(offered.chain([None]).collect::<Vec<_>>())
            .label(|folder| match folder {
                Some(folder) => goal::words(folder, places),
                None => t!("atlas-photos-elsewhere"),
            })
            .combo()
            .into_element()
            .accessible_name(t!("atlas-photos-to"))
            .width(Length::Fixed(FOLDERS));
        let count = self.of.photos.chosen().photos;
        let delete =
            toggle(self.of.delete_after, move |delete| does(PhotosCommand::DeleteAfter(delete)));
        let buttons = row![
            button(does(PhotosCommand::BringIn(count))).primary(),
            button(does(PhotosCommand::Cancel))
        ];
        let buttons = buttons.spacing(Space::Related).align(Align::Center);
        let above = wrap![folder, self.folders(habits.folders)].spacing(Space::Related);
        let rows =
            col![above, row_ends(delete, buttons)].spacing(Space::Related).width(Length::Fill);
        // The word stands beside the first of the rows, which begin behind it.
        let to = row![text(t!("atlas-photos-to"))].align(Align::Center);
        let to = to.height(Length::Fixed(ROW));
        foot(row![to, rows].spacing(Space::Related).align(Align::Start))
    }

    /// Whether the photos go into a folder for each month, or for each day.
    fn folders(&self, folders: Folders) -> Element<AtlasCommand> {
        let id = self.id;
        let in_folders =
            move |kind, is_on| AtlasCommand::Photos(id, PhotosCommand::InFolders(kind, is_on));
        let kind = if folders == Folders::Day { Folders::Day } else { Folders::Month };
        let box_ = toggle(folders != Folders::None, move |is_on| in_folders(kind, is_on));
        let menu = MenuOf::PhotosFolders(self.id);
        let other = opens(menu, t!("atlas-photos-folders"), Element::empty());
        let other = other.context_menu(menu::Menu::untitled(|entries| {
            for each in [Folders::Month, Folders::Day] {
                entries.push(menu::radio_item(folders == each, in_folders(each, true)));
            }
        }));
        row![box_, other].spacing(Space::Label).align(Align::Center).into_element()
    }
}

/// What opens the menu `of`: `shown` with an arrow behind it, called `name`.
fn opens(of: MenuOf, name: Text, shown: impl IntoElement<AtlasCommand>) -> Element<AtlasCommand> {
    let shown = row![shown, sign(Sign::Below, 8.0, Token::Link)];
    press(Face::Step, name, AtlasCommand::Opens(of))
        .opens(false)
        .holds(shown.spacing(Space::Label).align(Align::Center))
        .id(of)
}

/// `content` in the middle of the room it is given.
fn in_the_middle(content: impl IntoElement<AtlasCommand>) -> Element<AtlasCommand> {
    let across = row![spacer(), content, spacer()].spacing(0.0);
    col![spacer(), across, spacer()].spacing(0.0).into_element()
}

/// "3 could not be read".
fn not_read(unread: u64) -> Text {
    t!("atlas-photos-not-read", count = unread)
}

fn icon_of(photo: &Photo) -> &'static str {
    if photo.video { "video-x-generic" } else { "image-x-generic" }
}

/// The day over its photos: "Yesterday", "Sunday, December 20" within the
/// last week, and "December 14" before that.
fn day_words(day: Date, today: Date) -> Text {
    match day.days_until(today) {
        2..=6 => t!(
            "atlas-photos-weekday",
            weekday = format::weekday(day.weekday(), format::Width::Long),
            day = names::day(day, today)
        ),
        _ => names::day(day, today),
    }
}
