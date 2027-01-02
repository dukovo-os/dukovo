// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `web_view(&page, description)`: the page and what stands around it.
//!
//! The page itself is one widget (`surface.rs`). The bar about held back
//! pictures, the find bar, the downloads, a question of the page's and what
//! shows where it failed are ordinary controls whose commands are the page's
//! own, so a screen reader, the keyboard and the theme treat them as any
//! other. What a page says is data here, with the site it is from.

use std::rc::Rc;

use window_protocols::web::{Dialog as Asks, Transfer};

use super::command::{Inside, WebCommand};
use super::dragging;
use super::engine;
use super::page::{STANDARDS, WebPage};
use super::questions::{Download, Question, What};
use super::surface::{Navigates, surface};
use super::{Find, RemotePictures, menu};
use crate::command::{Attributes, Route, Uses};
use crate::controls::menu::context_menu_of;

use crate::bar::close_mark;
use crate::controls::{
    InfoKind, button, link, password_field, progress, search_field, status_page, strip, text,
    text_field, toggle,
};
use crate::element::{Act, Element, IntoElement, MadeAt};
use crate::layout::{Align, Length, Room, Space, col, responsive, row, spacer};
use crate::{
    Commands, Component, Dialog, Reason, Shared, Standard, Text, Url, format, task_dialog,
};

/// The width of the find bar's field and of a download's bar.
const FIELD: f64 = 220.0;
const DOWNLOAD: f64 = 140.0;

/// Where a page wants to go that its view does not show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Navigation {
    pub(super) address: String,
    pub(super) clicked: bool,
}

impl Navigation {
    /// The address, of whatever scheme. It is the page's own, or a
    /// stranger's that it names.
    #[must_use]
    pub fn address(&self) -> &str {
        &self.address
    }

    /// The address if it is one that [`Cx::open_url`](crate::Cx::open_url)
    /// opens outside the app: a web address or one of mail,
    /// `mailto:dana@example.org`. A page that [`WebCommand::Load`] shows has
    /// the scheme `https` or `http`.
    #[must_use]
    pub fn url(&self) -> Option<Url> {
        Url::parse(&self.address).ok()
    }

    /// Whether the person clicked or pressed a key for it, and not a script
    /// by itself.
    #[must_use]
    pub fn clicked(&self) -> bool {
        self.clicked
    }
}

/// The commands of what stands around a page, all of which are the page's.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Around {}

impl Commands for Around {
    fn id(&self) -> &'static str {
        match *self {}
    }

    fn attributes(&self) -> Attributes {
        match *self {}
    }
}

impl Uses<WebCommand> for Around {
    fn route() -> Route {
        Route::model::<WebCommand>()
    }
}

/// `inside` as what a control around the page sends.
pub(super) fn act(inside: Inside) -> Act {
    Act::new(Rc::new(WebCommand::Inside(inside)), Route::model::<WebCommand>())
}

/// A view of a web page, as [`web_view`] makes it.
pub struct WebView<C> {
    page: Shared<WebPage>,
    description: Text,
    allows: Option<Act>,
    navigates: Option<Navigates>,
    fallback: Option<Element<C>>,
    /// Where the app's code made it.
    made: MadeAt,
}

/// Shows `page`. `description` names the view for a screen reader while the
/// page has no title.
///
/// It takes the room it is given. The view answers the standard commands that
/// fit a page, such as Back, Zoom In and Find, for the shortcuts and menus of
/// its window; for buttons that stand beside it, see
/// [`page`](IntoElement::page).
///
/// ```no_run
/// use dukui::prelude::*;
/// use dukui::web::{WebPage, web_view};
///
/// fn help<C: 'static>(page: &Shared<WebPage>) -> Element<C> {
///     web_view(page, Text::verbatim("Help")).into_element()
/// }
/// ```
#[track_caller]
pub fn web_view<C>(page: &Shared<WebPage>, description: impl Into<Text>) -> WebView<C> {
    WebView {
        page: page.clone(),
        description: description.into(),
        allows: None,
        navigates: None,
        fallback: None,
        made: MadeAt::here(),
    }
}

impl<C> WebView<C> {
    /// Adds a button to the bar about pictures that were held back, which
    /// loads them and sends the command that `make` gives for
    /// [`RemotePictures::Always`], so that the app keeps the sender.
    #[must_use]
    pub fn on_allow<G: Commands>(mut self, make: impl Fn(RemotePictures) -> G) -> WebView<C>
    where
        C: Uses<G>,
    {
        self.allows = Some(Act::new(Rc::new(make(RemotePictures::Always)), C::route()));
        self
    }

    /// Has the app decide of a link to where the view does not go, in place
    /// of the person's browser: the command that `make` gives is sent, and
    /// its `run` answers with [`WebCommand::Load`] or with nothing. Its
    /// `cx.origin()` is the page where a script goes there by itself.
    #[must_use]
    pub fn on_navigate<G: Commands>(
        mut self,
        make: impl Fn(Navigation) -> G + 'static,
    ) -> WebView<C>
    where
        C: Uses<G>,
    {
        let route = C::route();
        self.navigates = Some(Navigates(Rc::new(move |to| Act::new(Rc::new(make(to)), route))));
        self
    }

    /// What shows in its place on a system without a web engine. Without
    /// one it shows the description, and a link that opens the page in the
    /// person's browser.
    #[must_use]
    pub fn fallback<T>(mut self, method: impl Fn(&T) -> Element<C> + 'static) -> WebView<C>
    where
        C: 'static,
        T: Component<Command = C>,
    {
        self.fallback = Some(responsive(move |component: &T, _: Room| method(component)));
        self
    }
}

impl<C: 'static> IntoElement<C> for WebView<C> {
    fn into_element(self) -> Element<C> {
        let shows = if engine::is_there() {
            let open = self.page.get();
            let name = match open.title() {
                "" => self.description,
                title => Text::data(title),
            };
            shown(&open, name, self.allows, self.navigates)
        } else if let Some(fallback) = self.fallback {
            return fallback;
        } else {
            nothing(&self.page.get(), self.description)
        };
        of_page(held_as(shows), &self.page).made(self.made)
    }
}

/// `element` as one whose view may hold other commands. Each command in it
/// knows its own way.
fn held_as<A, B>(element: Element<A>) -> Element<B> {
    Element::from_rc(element.node)
}

/// `element` with the standard commands of `page` around it.
pub(crate) fn of_page<C>(element: Element<C>, page: &Shared<WebPage>) -> Element<C> {
    let offer = |standard: &Standard| {
        Act::new(Rc::new(WebCommand::standard(*standard)), Route::model::<WebCommand>())
    };
    let offering = STANDARDS.iter().map(offer).fold(element, Element::offering);
    offering.model(page)
}

fn message(id: &'static str) -> Text {
    Text::message(id)
}

/// The view where there is no engine.
fn nothing(page: &WebPage, description: Text) -> Element<Around> {
    let words = text(description).muted();
    let outside = page.url().cloned().map(|url| link(WebCommand::Inside(Inside::OpenOutside(url))));
    col([words.into_element(), outside.into_element()])
        .align(Align::Center)
        .spacing(Space::Related)
        .center()
        .width(Length::Fill)
        .height(Length::Fill)
}

fn shown(
    page: &WebPage,
    name: Text,
    allows: Option<Act>,
    navigates: Option<Navigates>,
) -> Element<Around> {
    let question = page.question();
    let content = match page.error() {
        Some(_) => failed(page),
        None => {
            let link = page.link();
            let page = held_as(surface(link, name, question.is_none(), navigates));
            let page = match question {
                Some(_) => page,
                None => dragging::takes_drops(page, link),
            };
            context_menu_of(page, &menu::of(link))
        }
    };
    let parts = [
        page.holds_back.then(|| held_back(allows)).into_element(),
        page.find().map(find_bar).into_element(),
        content.width(Length::Fill).height(Length::Fill).key("page"),
        downloads(&page.asked.downloads).into_element(),
    ];
    let asks = question.and_then(|question| ask(page, question));
    col(parts).spacing(0.0).width(Length::Fill).height(Length::Fill).dialog(asks)
}

/// Why the page is not there, in its place.
fn failed(page: &WebPage) -> Element<Around> {
    let Some(why) = page.error().map(Reason::reason) else { return Element::empty() };
    let mut shows = status_page("dialog-warning", why);
    if let Some(url) = page.url() {
        shows = shows.description(Text::data(url.host()));
    }
    shows.command(WebCommand::Inside(Inside::Reload)).into_element()
}

fn held_back(allows: Option<Act>) -> Element<Around> {
    let press = |inside| button(WebCommand::Inside(inside));
    let always = allows.map(|act| press(Inside::AlwaysLoadPictures).also(act).into_element());
    let mut buttons = vec![press(Inside::LoadPictures).into_element()];
    buttons.extend(always);
    buttons.push(close_mark(act(Inside::HidePictures)));
    strip(InfoKind::Info, None, message("dukui-web-held-back"), buttons).key("held back")
}

fn find_bar(find: &Find) -> Element<Around> {
    let field = search_field(&find.text, |text| WebCommand::Inside(Inside::Find(text)))
        .selected()
        .on_submit(WebCommand::standard(Standard::FindNext))
        .on_cancel(WebCommand::Inside(Inside::EndFind))
        .accessible_name(message("dukui-find-words"))
        .width(Length::Fixed(FIELD))
        .initial_focus();
    let case = toggle(find.match_case, |on| WebCommand::Inside(Inside::MatchCase(on)));
    let found = match (find.count, find.text.is_empty()) {
        (_, true) => None,
        (0, false) => Some(message("dukui-find-none")),
        (count, false) => Some(
            message("dukui-find-place")
                .arg("place", format::number(find.current))
                .arg("count", format::number(count)),
        ),
    };
    let arrow = |standard| button(WebCommand::standard(standard)).icon_only().into_element();
    let parts = [
        field,
        case.into_element(),
        found.map(|found| text(found).muted()).into_element(),
        spacer(),
        arrow(Standard::FindPrevious),
        arrow(Standard::FindNext),
        close_mark(act(Inside::EndFind)),
    ];
    row(parts)
        .align(Align::Center)
        .spacing(Space::Related)
        .padding(Space::Related)
        .width(Length::Fill)
        .modified(|modifiers| modifiers.takes_focus = true)
        // Asked for again, it is another bar, whose words are all selected.
        .key(("find", find.asked))
}

fn downloads(downloads: &[Download]) -> Option<Element<Around>> {
    if downloads.is_empty() {
        return None;
    }
    let rows = downloads.iter().map(download);
    Some(col(rows).spacing(Space::Related).padding(Space::Related).width(Length::Fill))
}

fn download(of: &Download) -> Element<Around> {
    let (state, end) = match of.state {
        Transfer::Running if of.size > 0 => (
            message("dukui-web-download-part")
                .arg("part", format::bytes(of.has))
                .arg("whole", format::bytes(of.size)),
            Inside::StopDownload(of.number),
        ),
        Transfer::Running => (format::bytes(of.has), Inside::StopDownload(of.number)),
        Transfer::Done => (message("dukui-web-download-done"), Inside::HideDownload(of.number)),
        Transfer::Failed => (message("dukui-web-download-failed"), Inside::HideDownload(of.number)),
    };
    let bar = (of.state == Transfer::Running).then(|| {
        let bar = match of.size {
            0 => progress::busy(),
            #[expect(clippy::cast_precision_loss, reason = "a bar has fewer steps")]
            size => progress::progress(of.has as f64 / size as f64),
        };
        bar.accessible_name(Text::data(&of.name)).width(Length::Fixed(DOWNLOAD))
    });
    let parts = [
        text(Text::data(&of.name)).single_line().into_element(),
        spacer(),
        bar.into_element(),
        text(state).muted().single_line().into_element(),
        button(WebCommand::Inside(end)).into_element(),
    ];
    row(parts).align(Align::Center).spacing(Space::Related).width(Length::Fill).key(of.number)
}

/// The dialog that asks `question`, which the system's choosers do not.
fn ask(page: &WebPage, question: &Question) -> Option<Dialog<Around>> {
    let asked = &page.asked;
    let (yes, no) = (WebCommand::Inside(Inside::Yes), WebCommand::Inside(Inside::No));
    let ok = message("dukui-web-ok");
    let asks = match &question.what {
        What::Dialog { dialog: Asks::Leave, .. } => {
            // What a page would say here itself was used to scare people, so
            // no browser shows it.
            task_dialog(message("dukui-web-leave"))
                .content(message("dukui-web-leave-why"))
                .answer(message("dukui-web-leave-yes"), yes)
                .on_cancel(no)
                .cancel_words(message("dukui-web-leave-no"))
        }
        What::Dialog { dialog, origin, words, .. } => {
            let asks = task_dialog(says(origin)).content(Text::data(words));
            match dialog {
                Asks::Prompt => {
                    let typed =
                        text_field(&asked.typed, |text| WebCommand::Inside(Inside::Type(text)));
                    asks.fields(typed.selected().initial_focus()).answer(ok, yes).on_cancel(no)
                }
                Asks::Confirm => asks.answer(ok, yes).on_cancel(no),
                Asks::Alert | Asks::Leave => asks.answer(ok, yes.clone()).on_cancel(yes),
            }
        }
        What::SignIn { origin, words } => {
            let name = text_field(&asked.name, |text| WebCommand::Inside(Inside::Name(text)));
            let password = password_field(&asked.password, |secret| {
                WebCommand::Inside(Inside::Password(secret))
            });
            let named = |words: &'static str, field: Element<Around>| {
                col([text(message(words)).into_element(), field.width(Length::Fill)])
                    .spacing(Space::Tight)
                    .width(Length::Fill)
            };
            let name = name.accessible_name(message("dukui-web-name")).initial_focus();
            let password = password.accessible_name(message("dukui-web-password"));
            let fields =
                col([named("dukui-web-name", name), named("dukui-web-password", password)]);
            let mut asks = task_dialog(message("dukui-web-sign-in").arg("site", site(origin)));
            if !words.is_empty() {
                asks = asks.content(message("dukui-web-site-says").arg("words", Text::data(words)));
            }
            asks.fields(fields.spacing(Space::Related))
                .answer(message("dukui-web-sign-in-yes"), yes)
                .on_cancel(no)
        }
        What::Files { .. } | What::Download { .. } | What::Leave { .. } => return None,
    };
    let asks = asks.step(question.number.into());
    let is_script_s = matches!(question.what, What::Dialog { .. });
    Some(if is_script_s && asked.dialogs > 1 {
        asks.verification(asked.no_more, |no_more| WebCommand::Inside(Inside::NoMore(no_more)))
    } else {
        asks
    })
}

/// Who says what a script's dialog holds.
fn says(origin: &str) -> Text {
    match Url::parse(origin) {
        Ok(url) if url.scheme() == "https" => {
            message("dukui-web-says").arg("site", Text::data(url.host()))
        }
        _ => message("dukui-web-page-says"),
    }
}

/// The host of `origin`, or all of it where it is none.
fn site(origin: &str) -> Text {
    Url::parse(origin).map_or_else(|_| Text::data(origin), |url| Text::data(url.host()))
}
