// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Containers page.

use dukui::prelude::*;

use crate::code::LookCommand;

use super::scenery::{hills, later_evening};
use super::{beside, shown};

pub struct Containers {
    tab: Side,
    path: Vec<u32>,
    open: bool,
    shared: bool,
    /// The page that the pane of groups has chosen.
    place: Side,
    /// The picture that the pager shows, whether it is large, and how it is
    /// zoomed there.
    picture: u32,
    large: bool,
    zoom: Transform,
    pictures: [Image; 3],
    /// The evening with one thing changed in it, and what that is.
    later: Image,
    difference: PictureDifference,
    /// How the compared pictures are zoomed, and where their line is.
    compare_view: Transform,
    compare_line: f64,
}

impl Default for Containers {
    fn default() -> Containers {
        let pictures = [0, 1, 2].map(hills);
        // The gallery's pictures are small; an app does this in a task.
        let later = later_evening();
        let difference = PictureDifference::of(&pictures[1], &later);
        Containers {
            tab: Side::First,
            path: vec![1],
            open: false,
            shared: true,
            place: Side::First,
            picture: 1,
            large: false,
            zoom: Transform::default(),
            pictures,
            later,
            difference,
            compare_view: Transform::default(),
            compare_line: 0.5,
        }
    }
}

#[derive(Commands)]
#[commands(uses(LookCommand))]
pub enum ContainersCommand {
    /// Shows one tab.
    Tab(Side),
    /// Moves between the pages.
    Path(Vec<u32>),
    /// Shows a folder of the path.
    Crumbs(Vec<Folder>),
    /// Shows or hides the details.
    Open(bool),
    /// Goes to a page of the pane of groups.
    Place(Side),
    /// Turns the pager.
    #[command(view)]
    Picture(u32),
    /// Shows the picture large.
    #[command(view)]
    Large,
    /// Goes back from the large picture.
    #[command(view)]
    Small,
    /// Zooms the large picture.
    #[command(view)]
    Zoom(Transform),
    /// Zooms the compared pictures.
    #[command(view)]
    CompareZoom(Transform),
    /// Moves the line between the compared pictures.
    #[command(view)]
    CompareLine(f64),
    /// Shares the folder.
    Share(bool),
    /// Shows an unavailable disclosure.
    LockedOpen(bool),
    /// Shows unavailable tabs.
    LockedTab(Side),
    /// Shows an unavailable breadcrumb.
    LockedCrumbs(Vec<Folder>),
}

#[derive(CommandArg, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    First,
    Second,
}

#[derive(CommandArg, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Folder {
    Home,
    Music,
}

#[allow(clippy::unused_self, reason = "an adaptive layout takes methods of this shape")]
impl Containers {
    fn picture(&self, index: u32) -> Element<ContainersCommand> {
        let held = ImageSource::held(self.pictures[index as usize % 3].clone());
        image(held, t!("containers-hills")).into_element()
    }

    fn large_picture(&self, index: u32) -> Element<ContainersCommand> {
        zoomable(self.picture(index), &self.zoom, ContainersCommand::Zoom).into_element()
    }

    /// The pictures one at a time, or the one that shows as large as there is
    /// room.
    fn pictures(&self) -> Element<ContainersCommand> {
        let row = pager(self.picture, 3, ContainersCommand::Picture, Containers::picture)
            .dots(true)
            .opens(ContainersCommand::Large);
        let large = self.large.then(|| {
            let one = ContainersCommand::Picture;
            let pictures = pager(self.picture, 3, one, Containers::large_picture).dots(true);
            full_view(pictures, ContainersCommand::Small).describe(t!("containers-hills"))
        });
        stack![row, large].height(Length::Fixed(200.0))
    }

    // ANCHOR: compare
    /// Two pictures under one line that the person drags, and what differs
    /// between two that are nearly the same.
    fn compared(&self) -> Element<ContainersCommand> {
        let [day, evening, _] = &self.pictures;
        let view = &self.compare_view;
        col![
            picture_compare(day, evening, view, ContainersCommand::CompareZoom)
                .slider(self.compare_line, ContainersCommand::CompareLine)
                .into_element()
                .height(Length::Fixed(160.0)),
            picture_compare(evening, &self.later, view, ContainersCommand::CompareZoom)
                .difference(Some(&self.difference))
                .into_element()
                .height(Length::Fixed(190.0)),
        ]
        .width(Length::Fill)
    }
    // ANCHOR_END: compare

    fn stacked(&self) -> Element<ContainersCommand> {
        col![text(t!("side-first")), text(t!("side-second"))]
    }

    /// A square as high as its room.
    fn cover(&self, room: Room) -> Element<ContainersCommand> {
        let side = Length::Fixed(room.size().height);
        row![card(text(t!("folder-music"))).width(side).height(side)]
    }

    fn side_by_side(&self) -> Element<ContainersCommand> {
        row![text(t!("side-first")), text(t!("side-second"))]
    }

    /// The longest sentence that has room in `width`.
    fn sentence(width: f64) -> Element<ContainersCommand> {
        first_fit([text(t!("fit-whole")), text(t!("fit-short"))]).width(Length::Fixed(width))
    }
}

impl Component for Containers {
    type Command = ContainersCommand;

    fn view(&self) -> Element<ContainersCommand> {
        let folders = [Folder::Home, Folder::Music];
        col![
            shown(
                t!("caption-tabs"),
                tabs(
                    &self.tab,
                    ContainersCommand::Tab,
                    [
                        tab(t!("side-first"), || text(t!("side-first")).into_element()),
                        tab(t!("side-second"), || text(t!("side-second")).into_element()).badge(2),
                    ]
                ),
            ),
            shown(
                t!("caption-tabs-off"),
                tabs(
                    &self.tab,
                    ContainersCommand::LockedTab,
                    [
                        tab(t!("side-first"), || text(t!("side-first")).into_element()),
                        tab(t!("side-second"), || text(t!("side-second")).into_element()),
                    ]
                ),
            ),
            shown(
                t!("caption-shelf"),
                shelf(
                    t!("shelf-title"),
                    (1..=6).map(|number: u32| {
                        card(text(t!("containers-page", number = number)))
                            .width(Length::Fixed(150.0))
                    }),
                ),
            ),
            shown(t!("caption-pager"), self.pictures(),),
            shown(t!("caption-compare"), self.compared()).width(Length::Fill),
            shown(
                t!("caption-pages"),
                pages(&self.path, ContainersCommand::Path, |_: &Containers, depth: &u32| {
                    Page::new(t!("containers-page", number = *depth), text(t!("containers-pages")))
                })
                .height(Length::Fixed(100.0)),
            ),
            shown(
                t!("caption-groups"),
                nav_pane_within(
                    120.0,
                    &self.place,
                    ContainersCommand::Place,
                    [nav_group(
                        "preferences-system",
                        t!("containers-form"),
                        [
                            nav_item("folder", t!("side-first"), Side::First),
                            nav_item("folder", t!("side-second"), Side::Second),
                        ],
                    )],
                )
                .width(Length::Fixed(210.0))
                .height(Length::Fixed(120.0)),
            ),
            shown(
                t!("caption-window-of-pages"),
                nav_pane(
                    &self.place,
                    ContainersCommand::Place,
                    [nav_section(
                        t!("containers-form"),
                        [
                            nav_item("folder", t!("side-first"), Side::First),
                            nav_item("folder", t!("side-second"), Side::Second),
                        ],
                    )],
                )
                .beside(col![
                    text(match self.place {
                        Side::First => t!("side-first"),
                        Side::Second => t!("side-second"),
                    })
                    .title(),
                    text(t!("containers-pages")),
                ])
                .height(Length::Fixed(140.0)),
            ),
            shown(
                t!("caption-split"),
                split![
                    pane(text(t!("side-first")))
                        .min_width(100.0)
                        .collapsible()
                        .title(t!("side-first")),
                    text(t!("side-second")).min_width(100.0)
                ]
                .height(Length::Fixed(60.0)),
            ),
            beside(
                t!("caption-disclosure"),
                disclosure(t!("containers-disclosure"), self.open, ContainersCommand::Open, || {
                    text(t!("side-second")).into_element()
                }),
                disclosure(
                    t!("containers-disclosure"),
                    false,
                    ContainersCommand::LockedOpen,
                    || { text(t!("side-second")).into_element() }
                ),
            ),
            shown(
                t!("caption-form"),
                form![section![
                    t!("containers-form"),
                    labeled(t!("grid-owner"), text(t!("grid-owner-value"))),
                    form_row(
                        toggle(self.shared, ContainersCommand::Share).switch(),
                        text(t!("grid-size-value")).caption(),
                    ),
                ]]
            ),
            shown(
                t!("caption-ends"),
                row_ends(
                    text(t!("containers-pages")),
                    toggle(self.shared, ContainersCommand::Share).as_button(),
                )
                .width(Length::Fill),
            )
            .width(Length::Fill),
            shown(
                t!("caption-spacer"),
                row![text(t!("side-first")), spacer(), text(t!("side-second"))]
                    .width(Length::Fill)
                    .height(Length::Fixed(24.0)),
            )
            .width(Length::Fill),
            shown(
                t!("caption-scroll"),
                scroll(col((1..=9u32).map(|n| text(t!("containers-page", number = n)).key(n))))
                    .id("scroll")
                    .height(Length::Fixed(72.0)),
            ),
            beside(
                t!("caption-crumbs"),
                breadcrumb(&folders, ContainersCommand::Crumbs),
                breadcrumb(&folders, ContainersCommand::LockedCrumbs),
            ),
            beside(
                t!("caption-address-bar"),
                address_bar("folder", &folders, ContainersCommand::Crumbs),
                address_bar("folder", &folders, ContainersCommand::LockedCrumbs),
            ),
            shown(
                t!("caption-grid"),
                grid([Length::Fixed(120.0), Length::Fill]).rows([
                    [text(t!("grid-owner")), text(t!("grid-owner-value"))],
                    [text(t!("grid-size")), text(t!("grid-size-value"))],
                ]),
            ),
            shown(
                t!("caption-tiles"),
                grid_auto(
                    140.0,
                    (1..=5u32).map(|n| card(text(t!("containers-page", number = n))).key(n)),
                ),
            ),
            shown(
                t!("caption-adaptive"),
                adaptive(Containers::stacked).regular(Containers::side_by_side),
            ),
            shown(
                t!("caption-responsive"),
                responsive(Containers::cover)
                    .width(Length::Fixed(240.0))
                    .height(Length::Fixed(90.0)),
            ),
            shown(
                t!("caption-first-fit"),
                col![Containers::sentence(400.0), Containers::sentence(100.0)].spacing(6.0),
            ),
        ]
    }

    fn run(&mut self, command: ContainersCommand, _cx: &mut Cx<Containers>) {
        match command {
            ContainersCommand::Tab(tab) => self.tab = tab,
            ContainersCommand::Path(path) => self.path = path,
            ContainersCommand::Open(open) => self.open = open,
            ContainersCommand::Share(shared) => self.shared = shared,
            ContainersCommand::Place(place) => self.place = place,
            ContainersCommand::Picture(picture) => {
                self.picture = picture;
                self.zoom = Transform::default();
            }
            ContainersCommand::Large => self.large = true,
            ContainersCommand::Small => {
                self.large = false;
                self.zoom = Transform::default();
            }
            ContainersCommand::Zoom(zoom) => self.zoom = zoom,
            ContainersCommand::CompareZoom(zoom) => self.compare_view = zoom,
            ContainersCommand::CompareLine(line) => self.compare_line = line,
            ContainersCommand::Crumbs(_)
            | ContainersCommand::LockedOpen(_)
            | ContainersCommand::LockedTab(_)
            | ContainersCommand::LockedCrumbs(_) => {}
        }
    }

    fn command_state(&self, command: &ContainersCommand) -> CommandState {
        match command {
            ContainersCommand::LockedOpen(_)
            | ContainersCommand::LockedTab(_)
            | ContainersCommand::LockedCrumbs(_) => {
                CommandState::unavailable(t!("unavailable-reason"))
            }
            _ => CommandState::available(),
        }
    }
}
