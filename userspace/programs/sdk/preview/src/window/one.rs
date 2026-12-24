// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The preview that shows, alive, on its stage; and over it what Dukovo
//! shows for an app outside of the app's own window: its notifications and
//! the question for a permission.

use dukui::Weight;
use dukui::icon::decorative;
use dukui::prelude::*;
use dukui::style::{Border, Corner};
use dukui_host::wire::Notice;
use window_parts::ground::{ground, measured};

use super::Window;
use super::command::PreviewCommand;
use super::live::{Sends, live};
use crate::session::scene::{Question, Scene};
use crate::session::screen::Starts;

/// The room around the picture.
const MARGIN: Space = Space::Section;
/// How much of a picture there is of code that does not build.
const DIMMED: f64 = 0.45;
/// How wide what stands over the picture is.
const CARD: f64 = 300.0;

impl<S: Starts + 'static> Window<S> {
    /// The preview, or what there is in its place.
    pub(super) fn one(&self) -> Element<PreviewCommand> {
        if self.is_without_previews() {
            return self.no_previews();
        }
        col![self.trouble_bar(), self.stage().height(Length::Fill), self.compiler_said()]
            .spacing(0.0)
    }

    /// The stage with the picture.
    pub(super) fn stage(&self) -> Element<PreviewCommand> {
        let scene = self.session.screen().scene();
        let scene = scene.filter(|scene| !scene.picture.is_empty());
        let shown = scene.map_or_else(|| self.waits(), |scene| self.live(scene));
        let filled = shown.width(Length::Fill).height(Length::Fill);
        let shown = measured(Token::Sunken, PreviewCommand::Staged, filled);
        ground(Token::Sunken, None, shown.padding(MARGIN))
    }

    fn live(&self, scene: &Scene) -> Element<PreviewCommand> {
        let Some(fitted) = self.fitted() else { return Element::empty() };
        let size = fitted.drawn_of(&scene.picture);
        let sends = Sends {
            input: |input| PreviewCommand::Input(Carried::new(input)),
            leave: || PreviewCommand::LeavePicture,
        };
        let name = t!("one-picture-name", title = scene.title.as_str());
        let picture = live(&scene.picture, size, scene.cursor, name, sends)
            .width(Length::Fixed(size.width))
            .height(Length::Fixed(size.height))
            .id("picture");
        let picture = if self.session.is_dimmed() { picture.opacity(DIMMED) } else { picture };
        let framed = picture.clip(Outline::Rounded(Corner::Window)).border(Border::Normal);
        let is_larger = self.stage.is_some_and(|stage| {
            size.width > stage.size.width + 0.5 || size.height > stage.size.height + 0.5
        });
        let placed = if is_larger { scroll(framed).both().into_element() } else { framed.center() };
        placed.overlay(notices(&self.name, &scene.notices), Anchor::BottomEnd).overlay(
            scene.question.as_ref().map(|question| self.question(question)),
            Anchor::Center,
        )
    }

    /// What there is until the first picture.
    fn waits(&self) -> Element<PreviewCommand> {
        let builds = self.session.builds();
        if self.session.is_dimmed() {
            return Element::empty();
        }
        let is_built = builds.now.is_none() && self.session.previews().is_some();
        let words = if is_built { t!("one-starts") } else { t!("one-builds") };
        let said = (!builds.said.is_empty() && !is_built)
            .then(|| text(Text::data(&builds.said)).caption().single_line());
        col![spacer(), progress::ring(), text(words), said, spacer()]
            .spacing(Space::Related)
            .align(Align::Center)
    }

    /// The question for a permission, as Dukovo asks it.
    fn question(&self, question: &Question) -> Element<PreviewCommand> {
        let app = self.name.as_str();
        let permission = question.permission.as_str();
        let kind = permission.replace('.', "-");
        let reason = (!question.reason.is_empty()).then(|| text(Text::data(&question.reason)));
        let content = col![
            text(t!("one-asks", app = app, kind = kind, permission = permission)).group_header(),
            reason,
            text(t!("one-asks-preview")).caption(),
            button_row![
                button(PreviewCommand::Refuse),
                button(PreviewCommand::AllowOnce),
                button(PreviewCommand::Allow).primary(),
            ],
        ];
        card(content.spacing(Space::Related)).width(Length::Fixed(CARD + 80.0))
    }
}

/// The notifications of `app`, the newest last, as many as fit.
fn notices(app: &str, notices: &[Notice]) -> Element<PreviewCommand> {
    /// How many are shown.
    const SHOWN_MOST: usize = 3;
    let from = notices.len().saturating_sub(SHOWN_MOST);
    col(notices[from..].iter().map(|one| notice(app, one)))
        .spacing(Space::Related)
        .padding(Space::Margin)
}

/// A notification of `app` where Dukovo shows it, which says that it is a preview's.
fn notice(app: &str, notice: &Notice) -> Element<PreviewCommand> {
    /// The height of its buttons.
    const BUTTONS: f64 = 24.0;
    let id = || notice.id.clone();
    let has_buttons = !notice.buttons.is_empty();
    let buttons = notice.buttons.iter().zip(0..).map(|(words, number)| {
        button(PreviewCommand::PressNoticeButton(id(), number))
            .content(text(Text::data(words)))
            .accessible_name(Text::data(words))
    });
    let head = row![
        decorative("notifications"),
        text(Text::data(app)).caption().single_line().width(Length::Fill),
        text(t!("one-notice-preview")).caption(),
    ];
    let bold = TextStyle::body().weight(Weight::Bold);
    let content = col![
        head.spacing(Space::Related).align(Align::Center),
        text(Text::data(&notice.title)).style(bold).max_lines(2),
        text(Text::data(&notice.body)).max_lines(4),
        has_buttons.then(|| spacer().height(Length::Fixed(BUTTONS))),
    ];
    // They are over it and not in it, since it is a button itself and the
    // screen reader reads that as one.
    let buttons = has_buttons.then(|| row(buttons).spacing(Space::Related).padding(Space::Margin));
    card(content.spacing(Space::Related))
        .on_activate(PreviewCommand::PressNotice(id()))
        .width(Length::Fixed(CARD))
        .overlay(buttons, Anchor::BottomStart)
        .key(id())
}
