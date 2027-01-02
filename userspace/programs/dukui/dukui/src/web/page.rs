// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `WebPage`: a page as the app and its views read it.
//!
//! It is a model that DukUI gives, one for each page. It holds what the engine
//! told of the page last and what the person is asked for it; the pictures
//! and the pointer's shape go past it to the view (`link.rs`). All of it is
//! what strangers wrote, so nothing of it is ever a message's name or an
//! address that is opened without a look.

use std::fmt;
use std::sync::Arc;

use window_protocols::web::messages::{Ask, Source, Start, Told};
use window_protocols::web::{self as told, HTML_MOST, JSON_MOST, Security, Step};

use super::clip::Clip;
use super::command::{Inside, WebCommand};
use super::error::WebError;
use super::link::{Link, New};
use super::questions::{Asked, Question};
use super::{WebSource, dragging, files, news};
use crate::component::Declare;
use crate::subscription::{self, Subscriptions};
use crate::subscriptions;
use crate::{CommandState, Model, ModelCx, Shared, Standard, Text, Url, log};

/// The steps of the zoom commands, in hundredths, as browsers have them.
const ZOOMS: [u32; 17] =
    [25, 33, 50, 67, 75, 80, 90, 100, 110, 125, 150, 175, 200, 250, 300, 400, 500];

/// The standard commands that a page answers, wherever one reaches it.
pub(super) const STANDARDS: [Standard; 18] = [
    Standard::Back,
    Standard::Forward,
    Standard::Refresh,
    Standard::StopLoading,
    Standard::ZoomIn,
    Standard::ZoomOut,
    Standard::ZoomReset,
    Standard::Find,
    Standard::FindNext,
    Standard::FindPrevious,
    Standard::Undo,
    Standard::Redo,
    Standard::Cut,
    Standard::Copy,
    Standard::Paste,
    Standard::PasteAsText,
    Standard::Delete,
    Standard::SelectAll,
];

/// How far a page is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum PageState {
    /// It is on its way.
    Loading,
    /// It is there.
    Loaded,
    /// It is not, and [`WebPage::error`] says why.
    Failed,
}

/// What the person looks for in a page.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Find {
    pub(super) text: String,
    pub(super) match_case: bool,
    pub(super) count: usize,
    pub(super) current: usize,
    /// How often the person asked for the find bar, which takes the keyboard
    /// each time.
    pub(super) asked: u32,
}

impl Find {
    /// The words looked for.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// How many times the page has them.
    #[must_use]
    pub fn count(&self) -> usize {
        self.count
    }

    /// Which of these is marked now, from 1; 0 where there is none.
    #[must_use]
    pub fn current(&self) -> usize {
        self.current
    }
}

/// A web page, which a [`web_view`](crate::web::web_view) shows and which
/// lives while a component or a model holds it.
///
/// `self.page.get()` reads it, and a view that does is built again when it
/// changes.
pub struct WebPage {
    /// What it is, for when it has to be opened again.
    source: Source,
    link: Arc<Link>,
    url: Option<Url>,
    title: String,
    state: PageState,
    progress: f64,
    /// Bits of [`told::can`].
    can: u32,
    security: Security,
    /// In hundredths.
    zoom: u32,
    find: Option<Find>,
    error: Option<WebError>,
    /// Whether pictures were held back and the person has not been heard.
    pub(super) holds_back: bool,
    pub(super) asked: Asked,
    clip: Clip,
}

/// Its name in a built program tells `dukovo` that the program shows web
/// pages, which its bundle has to say (`app_build::facts`).
#[inline(never)]
fn dukovo_shows_web_pages() {
    std::hint::black_box(());
}

impl WebPage {
    /// Opens the page that `source` says.
    ///
    /// ```no_run
    /// use dukui::prelude::*;
    /// use dukui::web::{WebPage, WebSource};
    ///
    /// let page: Shared<WebPage> = WebPage::open(WebSource::asset("index.html"));
    /// ```
    #[must_use]
    pub fn open(source: WebSource) -> Shared<WebPage> {
        dukovo_shows_web_pages();
        let url = source.address();
        Shared::new(WebPage {
            source: source.into_told(),
            link: Link::new(),
            url,
            title: String::new(),
            state: PageState::Loading,
            progress: 0.0,
            can: 0,
            security: Security::None,
            zoom: 100,
            find: None,
            error: None,
            holds_back: false,
            asked: Asked::default(),
            clip: Clip::default(),
        })
    }

    /// Where it is, as a site gave the address: none for a page of the app's
    /// own HTML.
    #[must_use]
    pub fn url(&self) -> Option<&Url> {
        self.url.as_ref()
    }

    /// Its title in its own words, which may be empty.
    #[must_use]
    pub fn title(&self) -> &str {
        &self.title
    }

    /// How far it is.
    #[must_use]
    pub fn state(&self) -> PageState {
        self.state
    }

    /// Whether it is on its way.
    #[must_use]
    pub fn loading(&self) -> bool {
        self.state == PageState::Loading
    }

    /// How much of it is there while it loads, from 0 to 1.
    #[must_use]
    pub fn progress(&self) -> f64 {
        self.progress
    }

    /// Whether there is a page before it.
    #[must_use]
    pub fn can_go_back(&self) -> bool {
        self.can & told::can::BACK != 0
    }

    /// Whether there is one after it, which Back left.
    #[must_use]
    pub fn can_go_forward(&self) -> bool {
        self.can & told::can::FORWARD != 0
    }

    /// Whether all of it came over `https`, with a certificate that the
    /// system trusts, or is the bundle's own.
    #[must_use]
    pub fn secure(&self) -> bool {
        matches!(self.security, Security::Secure | Security::Bundle)
    }

    /// How large the site's pages show: 1 for their own size, which is that
    /// of the person's text.
    #[must_use]
    pub fn zoom(&self) -> f64 {
        f64::from(self.zoom) / 100.0
    }

    /// What the person looks for in it, while the find bar is open.
    #[must_use]
    pub fn find(&self) -> Option<&Find> {
        self.find.as_ref()
    }

    /// Why it is not there.
    #[must_use]
    pub fn error(&self) -> Option<&WebError> {
        self.error.as_ref()
    }

    pub(super) fn link(&self) -> &Arc<Link> {
        &self.link
    }

    /// Whether `standard` can run on the page now.
    pub(super) fn standard_state(&self, standard: Standard) -> CommandState {
        let can = |bit: u32, reason: &'static str| {
            if self.can & bit != 0 {
                CommandState::available()
            } else {
                CommandState::unavailable(Text::message(reason))
            }
        };
        match standard {
            Standard::Back => can(told::can::BACK, "dukui-web-first"),
            Standard::Forward => can(told::can::FORWARD, "dukui-web-last"),
            Standard::StopLoading if !self.loading() => {
                CommandState::unavailable(Text::message("dukui-web-is-loaded"))
            }
            Standard::ZoomIn if self.zoom >= ZOOMS[ZOOMS.len() - 1] => {
                CommandState::unavailable(Text::message("dukui-web-largest"))
            }
            Standard::ZoomOut if self.zoom <= ZOOMS[0] => {
                CommandState::unavailable(Text::message("dukui-web-smallest"))
            }
            Standard::FindNext | Standard::FindPrevious
                if self.find.as_ref().is_none_or(|find| find.count == 0) =>
            {
                CommandState::unavailable(Text::message("dukui-web-nothing-found"))
            }
            Standard::Undo => can(told::can::UNDO, "dukui-web-nothing-to-undo"),
            Standard::Redo => can(told::can::REDO, "dukui-web-nothing-to-redo"),
            Standard::Cut => can(told::can::CUT, "dukui-web-nothing-to-cut"),
            Standard::Copy => can(told::can::COPY, "dukui-web-nothing-to-copy"),
            Standard::Paste | Standard::PasteAsText => can(told::can::PASTE, "dukui-web-no-field"),
            Standard::Delete => can(told::can::CUT, "dukui-web-nothing-to-cut"),
            _ => CommandState::available(),
        }
    }

    fn run_standard(&mut self, standard: Standard, cx: &mut ModelCx<WebPage>) {
        match standard {
            Standard::Back => self.link.ask(Ask::Go { step: Step::Back }),
            Standard::Forward => self.link.ask(Ask::Go { step: Step::Forward }),
            Standard::Refresh => self.load_again(),
            Standard::StopLoading => self.link.ask(Ask::Go { step: Step::Stop }),
            Standard::ZoomIn => {
                let next = ZOOMS.iter().find(|zoom| **zoom > self.zoom);
                self.show_at(next.copied().unwrap_or(self.zoom));
            }
            Standard::ZoomOut => {
                let next = ZOOMS.iter().rev().find(|zoom| **zoom < self.zoom);
                self.show_at(next.copied().unwrap_or(self.zoom));
            }
            Standard::ZoomReset => self.show_at(100),
            Standard::Find => {
                self.find.get_or_insert_default().asked += 1;
            }
            Standard::FindNext => self.link.ask(Ask::FindNext { backward: false }),
            Standard::FindPrevious => self.link.ask(Ask::FindNext { backward: true }),
            Standard::Undo => self.edit(told::Edit::Undo),
            Standard::Redo => self.edit(told::Edit::Redo),
            Standard::Cut => self.edit(told::Edit::Cut),
            Standard::Copy => self.edit(told::Edit::Copy),
            Standard::Paste => self.clip.paste(Some(false), &self.link, cx),
            Standard::PasteAsText => self.clip.paste(Some(true), &self.link, cx),
            Standard::Delete => self.edit(told::Edit::Delete),
            Standard::SelectAll => self.edit(told::Edit::SelectAll),
            _ => log::debug(format_args!("{standard:?} is nothing a web page does")),
        }
    }

    fn edit(&self, edit: told::Edit) {
        self.link.ask(Ask::Edit { edit });
    }

    fn show_at(&mut self, zoom: u32) {
        self.zoom = zoom;
        self.link.ask(Ask::SetZoom { zoom });
    }

    /// Loads the page again: a new one where the engine that had it is gone.
    fn load_again(&mut self) {
        if self.error.as_ref().is_some_and(WebError::is_of_the_engine) {
            if let Some(url) = self.url.as_ref().filter(|url| url.scheme() == "https") {
                self.source.start = Start::Address(url.as_str().to_owned());
            }
            self.open_anew();
        } else {
            self.link.ask(Ask::Go { step: Step::Reload });
        }
    }

    fn open_anew(&mut self) {
        self.can = 0;
        self.holds_back = false;
        self.asked = Asked::default();
        self.begin();
        self.link.open(self.source.clone());
        news::wake(&self.link);
    }

    /// The page is on its way to somewhere.
    fn begin(&mut self) {
        (self.state, self.progress, self.error) = (PageState::Loading, 0.0, None);
    }

    fn load(&mut self, start: Start) {
        self.url = match &start {
            Start::Address(address) => Url::parse(address).ok(),
            Start::Asset(_) | Start::Html(..) => None,
        };
        if self.error.as_ref().is_some_and(WebError::is_of_the_engine) {
            self.source.start = start;
            return self.open_anew();
        }
        let ask = match start {
            Start::Address(address) => Ask::Load { address },
            Start::Html(text, base) => match files::put(text.as_bytes(), HTML_MOST) {
                Ok((file, size)) => Ask::LoadHtml { file, size, base },
                Err(why) => {
                    log::bug(format_args!(
                        "the HTML of {} bytes is not shown: {why}. A page holds {HTML_MOST} at \
                         most",
                        text.len()
                    ));
                    return;
                }
            },
            Start::Asset(_) => return,
        };
        self.begin();
        self.link.ask(ask);
    }

    fn post(&self, message: &str) {
        match files::put(message.as_bytes(), JSON_MOST) {
            Ok((file, size)) => self.link.ask(Ask::Post { file, size }),
            Err(why) => log::bug(format_args!(
                "a message of {} bytes does not reach the page: {why}. One holds {JSON_MOST} \
                 at most",
                message.len()
            )),
        }
    }

    /// Takes what the engine told. Returns whether a view would show any of
    /// it.
    fn take_news(&mut self, cx: &mut ModelCx<WebPage>) -> bool {
        let news = self.link.take_news();
        news.into_iter().fold(false, |changed, new| self.take(new, cx) | changed)
    }

    fn take(&mut self, new: New, cx: &mut ModelCx<WebPage>) -> bool {
        let told = match new {
            New::Told(told) => told,
            New::Copied(data) => {
                cx.copy(data);
                return false;
            }
            New::Lost => {
                self.fail(WebError::engine_is_gone());
                return true;
            }
        };
        match told {
            Told::Address { address, .. } => set(&mut self.url, Url::parse(&address).ok()),
            Told::Title { title } => set(&mut self.title, title),
            Told::State { state, progress } => {
                let state = match state {
                    told::State::Loading => PageState::Loading,
                    told::State::Loaded => PageState::Loaded,
                    told::State::Failed => PageState::Failed,
                };
                let progress = f64::from(progress.min(1000)) / 1000.0;
                if state != PageState::Failed {
                    self.error = None;
                }
                if state == PageState::Loading && self.state != state {
                    self.holds_back = false;
                }
                set(&mut self.state, state) | set(&mut self.progress, progress)
            }
            Told::Failed { reason, words } => {
                self.fail(WebError::new(reason, words));
                true
            }
            Told::Security { security } => set(&mut self.security, security),
            Told::Can { can } => set(&mut self.can, can),
            Told::Zoom { zoom } => set(&mut self.zoom, zoom),
            Told::HeldBack => set(&mut self.holds_back, true),
            Told::Found { count, current } => {
                let Some(find) = &mut self.find else { return false };
                let place = |number: u32| usize::try_from(number).unwrap_or(usize::MAX);
                set(&mut find.count, place(count)) | set(&mut find.current, place(current))
            }
            told => self.asked.take(told),
        }
    }

    fn fail(&mut self, error: WebError) {
        self.state = PageState::Failed;
        self.title.clear();
        self.find = None;
        self.can &= told::can::BACK | told::can::FORWARD;
        if error.is_of_the_engine() {
            self.can = 0;
        }
        self.error = Some(error);
    }

    fn look_for(&mut self, change: impl FnOnce(&mut Find)) {
        let Some(find) = &mut self.find else { return };
        change(find);
        if find.text.is_empty() {
            (find.count, find.current) = (0, 0);
        }
        self.link.ask(Ask::Find { text: find.text.clone(), match_case: find.match_case });
    }

    fn run_inside(&mut self, inside: Inside, cx: &mut ModelCx<WebPage>) {
        match inside {
            Inside::Heard => {
                if self.take_news(cx) {
                    cx.touched_all();
                }
                self.asked.tell(self.url.as_ref(), &self.link);
                news::wake(&self.link);
                return;
            }
            Inside::Standard(standard) => self.run_standard(standard, cx),
            Inside::PasteKey => return self.clip.paste(None, &self.link, cx),
            Inside::Offer(data) => return self.clip.offer(data, &self.link, cx),
            Inside::Dropped(data) => return dragging::dropped(&data, &self.link, cx),
            Inside::DropOffered => return dragging::drop_offered(&self.link),
            Inside::Reload => self.load_again(),
            Inside::LoadPictures | Inside::AlwaysLoadPictures => {
                self.holds_back = false;
                self.link.ask(Ask::LoadRemote);
            }
            Inside::OpenOutside(url) => return cx.open_url(&url),
            Inside::HidePictures => self.holds_back = false,
            Inside::Pick(menu, pick) => self.link.ask(Ask::Pick { menu, pick }),
            Inside::Find(text) => self.look_for(|find| find.text = text),
            Inside::MatchCase(value) => self.look_for(|find| find.match_case = value),
            Inside::EndFind => {
                self.find = None;
                self.link.ask(Ask::Find { text: String::new(), match_case: false });
            }
            inside => {
                self.asked.run(inside, &self.link, cx);
                self.asked.tell(self.url.as_ref(), &self.link);
                news::wake(&self.link);
            }
        }
        cx.touched_all();
    }

    /// The question that the view is to show now.
    pub(super) fn question(&self) -> Option<&Question> {
        self.asked.shown()
    }
}

impl fmt::Debug for WebPage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WebPage")
            .field("url", &self.url)
            .field("state", &self.state)
            .finish_non_exhaustive()
    }
}

impl Model for WebPage {
    type Command = WebCommand;

    fn run(&mut self, command: WebCommand, cx: &mut ModelCx<WebPage>) {
        match command {
            WebCommand::Load(url) => self.load(Start::Address(url.as_str().to_owned())),
            WebCommand::LoadHtml { html, base } => {
                let base = base.map_or_else(String::new, |base| base.as_str().to_owned());
                self.load(Start::Html(html, base));
            }
            WebCommand::Post { message } => return self.post(&message),
            WebCommand::Inside(inside) => return self.run_inside(inside, cx),
        }
        cx.touched_all();
    }

    fn command_state(&self, command: &WebCommand) -> CommandState {
        match command {
            WebCommand::Inside(Inside::Standard(standard)) => self.standard_state(*standard),
            _ => CommandState::available(),
        }
    }

    fn start(&self, _cx: &mut ModelCx<WebPage>) {
        self.link.open(self.source.clone());
    }

    fn subscriptions(&self) -> Subscriptions<WebCommand> {
        let news =
            subscription::service(self.link.listen(), |()| WebCommand::Inside(Inside::Heard));
        subscriptions![news]
    }

    fn declare(d: &mut Declare<WebPage>) {
        // What the engine tells that no view shows builds none again.
        d.reports_touched();
    }
}

impl Drop for WebPage {
    fn drop(&mut self) {
        self.link.close();
    }
}

/// Puts `new` in `place`, and says whether that is another value.
pub(super) fn set<T: PartialEq>(place: &mut T, new: T) -> bool {
    let is_other = *place != new;
    *place = new;
    is_other
}
