// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The window of a sign-in: which app asks and whose page it is, the page,
//! and what becomes of it.
//!
//! Every link to an `https` address stays in the window, since one site
//! sends people on to another to sign in. The web engine asks before the
//! page goes anywhere else, so the address that leads back to the app is
//! never loaded.

use std::cell::RefCell;
use std::rc::Rc;

use dukui::clipboard::ClipboardData;
use dukui::prelude::*;
use dukui::web::{Navigation, WebCommand, WebPage, WebSource, web_view};
use dukui::{Commands, Standard, Url, icon, sheet, subscription};
use file_kit::work::{Failure, Told, WithEnd};
use file_work::sign_in::{SignIn, Signing};

use crate::{Common, WAITS};

/// How large it is at first, and at the least.
const SIZE: (f64, f64) = (520.0, 720.0);
const LEAST: (f64, f64) = (380.0, 420.0);
/// The height of the one that says that no app waits.
const OVER: f64 = 160.0;
/// The size of the marks beside the words.
const MARK: f64 = 16.0;

/// The window of a sign-in.
pub(crate) struct SignInWindow {
    common: Shared<Common>,
    number: u64,
    sign_in: SignIn,
    /// What the app is called.
    app: Text,
    page: Shared<WebPage>,
    /// Ends when the app waits no longer.
    waits: Rc<RefCell<Option<WithEnd<Signing>>>>,
    /// Whether the person came back to the app, which is being told.
    is_back: bool,
    trouble: Option<Text>,
}

/// What reaches the window.
#[derive(Commands)]
pub(crate) enum SignInCommand {
    /// The address of the page goes to the clipboard.
    #[command(not_scriptable, icon = "edit-copy")]
    Copy,
    /// The person does not sign in after all.
    #[command(not_scriptable)]
    Cancel,
    /// The page wants to go where the window does not.
    #[command(internal)]
    Goes(Navigation),
    /// docd told the app, or why it did not.
    #[command(internal)]
    Back(Result<(), Failure>),
    /// Whether the app still waits.
    #[command(internal)]
    Waits(bool),
}

/// The window of the sign-in with this number, if an app waits for it.
pub(crate) fn of_number(number: u64) -> Option<Window<SignInWindow>> {
    let common = Shared::<Common>::of_app();
    let mut waits = common.get().docd.signing(number);
    let asked = waits.wait(WAITS)?;
    Some(window(common, number, asked, waits))
}

/// What shows where no app waits for the sign-in that the program was started
/// with, such as one that the app gave up as the window was about to open.
struct Over;

/// Nothing is done in it.
#[derive(Commands)]
enum OverCommand {}

impl Component for Over {
    type Command = OverCommand;

    fn view(&self) -> Element<OverCommand> {
        col![info_bar(InfoKind::Info, t!("sign-in-over"))]
            .padding(Space::Margin)
            .window_title(t!("sign-in-over-title"))
    }

    fn run(&mut self, command: OverCommand, _cx: &mut Cx<Over>) {
        match command {}
    }
}

/// The program's first window, which a link that gives one of its own does
/// not open.
pub(crate) fn over() -> Window<impl Component> {
    Window::new(Over).size(LEAST.0, OVER).private()
}

fn window(
    common: Shared<Common>,
    number: u64,
    asked: Signing,
    waits: Told<Signing>,
) -> Window<SignInWindow> {
    let Signing { sign_in, app } = asked;
    let app = common.get().name_of(app.as_deref());
    let mut source = WebSource::url(&*sign_in.address).anywhere();
    if sign_in.private {
        source = source.private();
    }
    let over = sign_in.window.clone();
    let shown = SignInWindow {
        common,
        number,
        sign_in,
        app,
        page: WebPage::open(source),
        waits: Rc::new(RefCell::new(Some(waits.with_end()))),
        is_back: false,
        trouble: None,
    };
    Window::new(shown)
        .size(SIZE.0, SIZE.1)
        .min_size(LEAST.0, LEAST.1)
        .unique(("sign-in", number))
        .private()
        .over(over)
}

impl SignInWindow {
    /// The address of the page, or before it is there the one it opens at.
    fn address(&self) -> Option<Url> {
        let page = self.page.get();
        page.url().cloned().or_else(|| Url::parse(&self.sign_in.address).ok())
    }

    /// Who asks, and whose page it is, whole: a long name of a site that is
    /// cut off could be read as another's. The lock is there once the site
    /// proved who it is.
    fn head(&self) -> Element<SignInCommand> {
        let site = self.address().map_or_default(|address| address.host().to_owned());
        let host = text(Text::data(&site)).subheading().into_element();
        let is_secure = self.page.get().secure();
        let host = if is_secure {
            host.accessible_name(t!("sign-in-at", site = Text::data(&site)))
        } else {
            host
        };
        let words = col![
            text(t!("sign-in-asks", app = self.app.clone())),
            row![is_secure.then(|| mark("lock")), host.width(Length::Fill)]
                .spacing(Space::Related)
                .align(Align::Center),
        ];
        let buttons = row![
            button(Standard::Back).icon_only(),
            button(Standard::Refresh).icon_only(),
            button(SignInCommand::Copy).icon_only(),
        ];
        row![mark("shield"), words.width(Length::Fill), buttons.page(&self.page)]
            .spacing(Space::Related)
            .align(Align::Center)
    }

    /// The page wants to go where the window does not: back to the app, or
    /// into a window of its own.
    fn goes(&mut self, to: &Navigation, cx: &mut Cx<SignInWindow>) {
        if self.is_back {
            return;
        }
        if self.sign_in.is_back_at(to.address()) {
            self.is_back = true;
            let (docd, number) = (self.common.get().docd.clone(), self.number);
            let address = to.address().to_owned();
            cx.spawn(async move { docd.signed_in(number, address).await }, SignInCommand::Back);
            return;
        }
        match to.url().filter(|url| url.scheme().eq_ignore_ascii_case("https")) {
            Some(url) => {
                cx.send(&self.page, WebCommand::Load(url));
            }
            None => {
                let address = dukui::format::file_name(to.address()).into_owned();
                self.trouble = Some(t!("sign-in-elsewhere", address = address));
            }
        }
    }
}

fn mark(name: &'static str) -> Element<SignInCommand> {
    icon::decorative(name).into_element().width(Length::Fixed(MARK)).height(Length::Fixed(MARK))
}

impl Component for SignInWindow {
    type Command = SignInCommand;

    fn view(&self) -> Element<SignInCommand> {
        let trouble = self.trouble.clone().map(|why| info_bar(InfoKind::Warning, why));
        let page = web_view(&self.page, t!("sign-in-page")).on_navigate(SignInCommand::Goes);
        let foot = text(t!("sign-in-foot", app = self.app.clone())).caption().into_element();
        let foot = row![foot.width(Length::Fill), button(SignInCommand::Cancel)]
            .spacing(Space::Unrelated)
            .align(Align::Center);
        let title = t!("sign-in-title", app = self.app.clone());
        let all = col![
            self.head(),
            trouble,
            page.into_element().height(Length::Fill).initial_focus(),
            foot,
        ]
        .spacing(Space::Related);
        // Over the app's window it has no title bar and no ground.
        sheet(title.clone(), all).window_title(title)
    }

    fn run(&mut self, command: SignInCommand, cx: &mut Cx<SignInWindow>) {
        match command {
            SignInCommand::Copy => {
                if let Some(address) = self.address() {
                    cx.copy(ClipboardData::text(address.as_str()));
                }
            }
            SignInCommand::Cancel => cx.close_window(),
            SignInCommand::Goes(to) => self.goes(&to, cx),
            SignInCommand::Back(Ok(())) => cx.close_window(),
            SignInCommand::Back(Err(why)) => {
                eprintln!("sign-in-window: the app is not told: {why:?}");
                self.trouble = Some(t!("sign-in-lost", app = self.app.clone()));
            }
            // Also as docd told the app, which the answer to that says.
            SignInCommand::Waits(false) => cx.close_window(),
            SignInCommand::Waits(true) => {}
        }
    }

    fn subscriptions(&self) -> Subscriptions<SignInCommand> {
        let (waits, docd) = (Rc::clone(&self.waits), self.common.get().docd.clone());
        let number = self.number;
        let waits = move || waits.take().unwrap_or_else(|| docd.signing(number).with_end());
        let news = subscription::stream(("sign-in.waits", number), waits);
        subscriptions![news.map(|told: Option<Signing>| SignInCommand::Waits(told.is_some()))]
    }
}
