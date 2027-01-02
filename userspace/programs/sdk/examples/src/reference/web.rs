// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Web pages in an app, by a language school's: its lessons on its site, a
//! page of its bundle, a teacher's letter, and an account at the school.
//! The guide to web pages shows them too.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::{BridgeCall, TestApp, TestWeb, json};
use dukui::web::{
    Clearing, Navigation, PageState, RemotePictures, WebCommand, WebError, WebPage, WebSource,
    WebStore, web_view,
};

const LESSONS: &str = "https://learn.example.org/";

struct Course {
    page: Shared<WebPage>,
    points: u32,
    has_all_pictures: bool,
    problem: Option<Text>,
}

#[derive(Commands)]
#[commands(prefix = "course")]
enum CourseCommand {
    /// Adds the points of an exercise. A page of the school's may send it.
    #[command(bridge, returns = u32)]
    AddPoints { points: u32 },
    /// Shows the first lesson.
    #[command(uses("link.open"))]
    FirstLesson,
    /// Shows the letter of the week.
    #[command(uses("link.open"))]
    Letter,
    #[command(internal, uses("link.open"))]
    Goes(Navigation),
    #[command(internal)]
    Pictures(RemotePictures),
    /// Signs in at the school.
    #[command(uses("network.outbound"))]
    SignIn,
    #[command(internal)]
    SignedIn(Result<Secret, Text>),
    /// Signs out, and forgets what the lessons kept on this computer.
    SignOut,
    #[command(internal)]
    Forgotten(Result<(), Text>),
}

impl Course {
    // ANCHOR: WebSource
    fn new() -> Course {
        let source = WebSource::url(LESSONS)
            // Links to these open in the view, all others in the browser.
            .sites(["https://learn.example.org", "https://words.example.org"])
            // Only this one may send commands to the app.
            .bridge(["https://learn.example.org"]);
        Course { page: WebPage::open(source), points: 0, has_all_pictures: false, problem: None }
    }
    // ANCHOR_END: WebSource
}

impl Component for Course {
    type Command = CourseCommand;

    // ANCHOR: web_view
    fn view(&self) -> Element<CourseCommand> {
        let lessons = web_view(&self.page, t!("course-lessons"))
            .on_navigate(CourseCommand::Goes)
            .on_allow(CourseCommand::Pictures)
            .fallback(Course::without_pages);
        col![
            row![
                button(CourseCommand::FirstLesson),
                button(CourseCommand::Letter),
                spacer(),
                text(t!("course-points", points = self.points)),
                button(CourseCommand::SignIn),
                button(CourseCommand::SignOut),
            ]
            .padding(Space::Margin),
            self.problem.clone().map(text),
            lessons.into_element().height(Length::Fill),
            self.why().map(text),
        ]
        .window_title(self.title())
    }
    // ANCHOR_END: web_view

    fn run(&mut self, command: CourseCommand, cx: &mut Cx<Self>) {
        match command {
            CourseCommand::AddPoints { points } => {
                self.points += points.min(10);
                cx.reply(self.points);
            }
            // ANCHOR: WebCommand
            CourseCommand::FirstLesson => {
                if let Ok(lesson) = Url::parse("https://learn.example.org/lessons/1") {
                    cx.send(&self.page, WebCommand::Load(lesson));
                }
            }
            CourseCommand::Letter => {
                let html = "<h1>This week</h1><p>We meet in the garden.</p>".to_owned();
                cx.send(&self.page, WebCommand::LoadHtml { html, base: None });
            }
            // ANCHOR_END: WebCommand
            // ANCHOR: Navigation
            CourseCommand::Goes(to) => match to.url() {
                // The old site's lessons are at the new one's address.
                Some(url) if to.clicked() && url.host() == "old.example.org" => {
                    cx.run_next(CourseCommand::FirstLesson);
                }
                Some(url) => cx.open_url(&url),
                None => self.problem = Some(t!("course-no-link")),
            },
            // ANCHOR_END: Navigation
            CourseCommand::Pictures(kept) => {
                self.has_all_pictures = kept == RemotePictures::Always;
            }
            // ANCHOR: Authentication
            CourseCommand::SignIn => {
                // A real one has a `state` and a proof key of its own (PKCE).
                if let Ok(url) = Url::parse("https://id.example.org/authorize?client=course") {
                    let callback = "org.example.course:/signed-in";
                    cx.authenticate(url, callback, CourseCommand::SignedIn).private();
                }
            }
            CourseCommand::SignedIn(Ok(address)) => {
                let has_code = address.expose_secret().contains("code=");
                self.problem = (!has_code).then(|| t!("course-not-signed-in"));
            }
            CourseCommand::SignedIn(Err(why)) => self.problem = Some(why),
            // ANCHOR_END: Authentication
            // ANCHOR: WebStore
            CourseCommand::SignOut => {
                let clearing: Clearing = WebStore::clear();
                cx.spawn(clearing, CourseCommand::Forgotten);
            }
            CourseCommand::Forgotten(done) => self.problem = done.err(),
            // ANCHOR_END: WebStore
        }
    }
}

impl Course {
    // ANCHOR: PageState
    fn title(&self) -> Text {
        let page = self.page.get();
        match page.state() {
            PageState::Failed => t!("course-unreachable"),
            _ if page.title().is_empty() => t!("course-lessons"),
            _ => Text::data(page.title()),
        }
    }
    // ANCHOR_END: PageState

    // ANCHOR: WebError
    /// Why the lessons can't be shown, for the line under them.
    fn why(&self) -> Option<Text> {
        self.page.get().error().map(WebError::reason)
    }
    // ANCHOR_END: WebError

    fn without_pages(&self) -> Element<CourseCommand> {
        text(t!("course-no-engine")).into_element()
    }
}

#[expect(dead_code, reason = "an app for mail calls it")]
// ANCHOR: RemotePictures
/// A letter that someone sent. Loading its pictures would tell them that it
/// was read, so the person is asked first.
fn letter(html: &str, is_trusted: bool) -> Shared<WebPage> {
    let pictures = if is_trusted { RemotePictures::Always } else { RemotePictures::Ask };
    WebPage::open(WebSource::html(html, None).remote(pictures))
}
// ANCHOR_END: RemotePictures

#[expect(dead_code, reason = "an app with pages of its own calls it")]
// ANCHOR: WebPage
/// The help that comes with the app, from its bundle's `web` folder.
fn help() -> Shared<WebPage> {
    WebPage::open(WebSource::asset("help/index.html"))
}
// ANCHOR_END: WebPage

fn course() -> TestApp {
    // ANCHOR: TestWeb
    let web = TestWeb::with([
        (
            LESSONS,
            "<title>Lessons</title><h1>Verbs</h1><a href='/lessons/2'>Second</a>
             <a href='https://other.example.org/'>A dictionary</a>",
        ),
        ("https://learn.example.org/lessons/1", "<title>Lesson 1</title><h1>To be</h1>"),
        ("https://learn.example.org/lessons/2", "<title>Lesson 2</title><h1>To have</h1>"),
    ]);
    let mut app = TestApp::new(App::new("org.example.course").window(Course::new));
    app.set_web(web);
    // ANCHOR_END: TestWeb
    app
}

// ANCHOR: TestWebPage
#[test]
fn an_exercise_adds_its_points() {
    let mut app = course();
    app.click(Role::Link, "Second");
    assert_eq!(app.web_page(0).address(), "https://learn.example.org/lessons/2");

    let call: BridgeCall =
        app.web_page(0).bridge_begin("course.add-points", &json!({ "points": 5 }));
    let answer = app.web_page(0).bridge_answer(call);
    assert_eq!(answer, Some(Ok(json!(5))));
    assert!(app.web_page(0).bridge_send("course.sign-out", &json!({})).unwrap().is_err());
}
// ANCHOR_END: TestWebPage

#[test]
fn the_window_is_named_after_the_lesson() {
    let mut app = course();
    app.click(Role::Button, "First lesson");
    app.settle();
    assert_eq!(app.web_page(0).address(), "https://learn.example.org/lessons/1");
    assert!(app.has(Role::Heading, "To be"));
}

// ANCHOR: PendingAuthentication
#[test]
fn a_canceled_sign_in_is_said() {
    let mut app = course();
    app.click(Role::Button, "Sign in…");
    let asked = app.pending_authentication().unwrap();
    assert!(asked.is_private());
    app.answer_authenticate(Err(Text::verbatim("You closed the window.")));
    assert!(app.has(Role::Label, "You closed the window."));
}
// ANCHOR_END: PendingAuthentication

#[test]
fn a_site_that_is_not_the_schools_opens_in_the_browser() {
    let mut app = course();
    app.click(Role::Link, "A dictionary");
    assert_eq!(app.web_page(0).address(), LESSONS);
    assert_eq!(app.opened_links()[0].url().as_str(), "https://other.example.org/");
}

#[test]
fn signing_out_forgets_the_pages() {
    let mut app = course();
    app.click(Role::Button, "Sign out");
    app.settle();
    assert!(!app.has(Role::Label, "This link opens nothing."));
}
