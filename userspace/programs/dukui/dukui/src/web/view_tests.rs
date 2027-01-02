// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The web view as a person has it: what it shows, and what the keyboard,
//! the pointer, the reader and the standard commands do in it.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use window_protocols::web::messages::Told;
use window_protocols::web::{Dialog as Asks, HowMany, Reply, Transfer};

use super::stand_in::Answered;
use super::*;
use crate::Origin;
use crate::access::Action;
use crate::clipboard::ClipboardData;
use crate::prelude::*;
use crate::testing::{Answer, Modifiers, Role, TestApp, TestWeb};

const HOME: &str = "https://learn.example.org/";

/// A program with a web view, a button before it and a field after it.
struct Browser {
    page: Shared<WebPage>,
    decides: bool,
    note: String,
    seen: Rc<RefCell<Seen>>,
}

/// What the program was told, for the test to look at.
#[derive(Default)]
struct Seen {
    page: Option<Shared<WebPage>>,
    went: Vec<(String, bool, Origin)>,
    allowed: bool,
    cleared: Vec<bool>,
}

#[derive(Commands)]
enum BrowserCommand {
    /// Tells the page something.
    Tell,
    #[command(internal)]
    /// The page goes elsewhere.
    Goes(Navigation),
    /// Signs out of the site.
    SignOut,
    #[command(internal)]
    /// What the site kept is gone.
    Cleared(Result<(), Text>),
    #[command(internal)]
    /// Pictures from elsewhere are always wanted.
    Allow(RemotePictures),
    /// Writes the note.
    Note(String),
}

impl Component for Browser {
    type Command = BrowserCommand;

    fn view(&self) -> Element<BrowserCommand> {
        let mut view =
            web_view(&self.page, Text::verbatim("Lessons")).on_allow(BrowserCommand::Allow);
        if self.decides {
            view = view.on_navigate(BrowserCommand::Goes);
        }
        col([
            button(BrowserCommand::Tell).into_element(),
            view.into_element().height(Length::Fill),
            text_field(&self.note, BrowserCommand::Note).into_element(),
            button(BrowserCommand::SignOut).into_element(),
        ])
    }

    fn run(&mut self, command: BrowserCommand, cx: &mut Cx<Self>) {
        match command {
            BrowserCommand::Tell => {
                cx.send(&self.page, WebCommand::Post { message: "hello".to_owned() });
            }
            BrowserCommand::SignOut => {
                cx.spawn(
                    WebStore::clear_origin("https://learn.example.org/"),
                    BrowserCommand::Cleared,
                );
            }
            BrowserCommand::Cleared(done) => self.seen.borrow_mut().cleared.push(done.is_ok()),
            BrowserCommand::Goes(to) => {
                let address = to.address().to_owned();
                self.seen.borrow_mut().went.push((address, to.clicked(), cx.origin().clone()));
            }
            BrowserCommand::Allow(pictures) => {
                self.seen.borrow_mut().allowed = pictures == RemotePictures::Always;
            }
            BrowserCommand::Note(note) => self.note = note,
        }
    }
}

fn pages() -> TestWeb {
    TestWeb::with([
        (
            HOME,
            "<title>Lessons</title><h1>Verbs</h1><a href='/1'>First lesson</a>
             <a href='https://other.example.org/'>Elsewhere</a>
             <input name=Answer><button>Send</button>",
        ),
        ("https://learn.example.org/1", "<title>Lesson 1</title><h1>To be</h1><p>to be or not</p>"),
        ("https://other.example.org/", "<title>Other</title><h1>Other site</h1>"),
    ])
}

/// An app whose window has a browser of `source`, which it makes as it opens:
/// a page is made while an app runs.
fn app_of(source: WebSource, decides: bool, web: Option<TestWeb>) -> (TestApp, Rc<RefCell<Seen>>) {
    let seen: Rc<RefCell<Seen>> = Rc::default();
    let shared = Rc::clone(&seen);
    let app = App::new("org.dukovo.test").window(move || {
        let page = WebPage::open(source.clone());
        shared.borrow_mut().page = Some(page.clone());
        Browser { page, decides, note: String::new(), seen: Rc::clone(&shared) }
    });
    let mut app = TestApp::new(app);
    if let Some(web) = web {
        app.set_web(web);
    }
    app.settle();
    (app, seen)
}

/// The app, and the page it shows as the engine has it.
fn with_page() -> (TestApp, Engine) {
    let web = pages();
    let (app, _) = app_of(WebSource::url(HOME), false, Some(web.clone()));
    (app, Engine(web))
}

/// What the page's engine says that no person does.
struct Engine(TestWeb);

impl Engine {
    /// Tells what `make` gives for the number of a question, which it
    /// returns.
    fn asks(&self, app: &mut TestApp, make: impl FnOnce(u32) -> Told) -> u32 {
        let question = self.0.world().ask(0, make);
        app.settle();
        question
    }

    fn answer(&self, question: u32) -> Option<Answered> {
        self.0.world().read(0, |page| page.answers.get(&question).cloned())
    }

    fn says(&self, app: &mut TestApp, dialog: Asks, words: &str) -> u32 {
        self.asks(app, |question| Told::Dialog {
            question,
            dialog,
            origin: "https://learn.example.org".to_owned(),
            words: words.to_owned(),
            given: "given".to_owned(),
        })
    }
}

fn browser() -> TestApp {
    with_page().0
}

#[test]
fn a_page_shows_and_the_reader_reads_what_is_in_it() {
    let mut app = browser();
    app.expect(Role::WebView, "Lessons");
    app.expect(Role::Heading, "Verbs");
    app.expect(Role::Link, "First lesson");
}

#[test]
fn a_click_on_a_link_goes_there_and_back_comes_back() {
    let mut app = browser();
    app.click(Role::Link, "First lesson");
    app.expect(Role::Heading, "To be");
    assert_eq!(app.web_page(0).address(), "https://learn.example.org/1");
    app.press("Alt+Left");
    app.expect(Role::Heading, "Verbs");
    app.press("Alt+Right");
    app.expect(Role::Heading, "To be");
}

#[test]
fn typing_goes_into_the_page_s_field() {
    let mut app = browser();
    app.click(Role::TextField, "Answer");
    app.type_text("hello");
    assert_eq!(app.find(Role::TextField, "Answer").value(), "hello");
}

#[test]
fn a_page_without_an_engine_shows_its_words_and_a_link() {
    let (mut app, _) = app_of(WebSource::url(HOME), false, None);
    app.expect(Role::Label, "Lessons");
}

#[test]
fn a_link_to_another_site_opens_in_the_person_s_browser() {
    let mut app = browser();
    app.click(Role::Link, "Elsewhere");
    app.expect(Role::Heading, "Verbs");
    let opened = app.opened_links();
    let [link] = opened.as_slice() else { panic!("one link, not {opened:?}") };
    assert_eq!(link.url().as_str(), "https://other.example.org/");
    // The page chose the address, though the person clicked.
    assert_eq!(*link.origin(), Origin::page(&Url::parse(HOME).expect("an address")));
    assert!(app.cards().is_empty());
}

#[test]
fn a_script_that_leaves_by_itself_is_the_page_s_and_not_the_person_s() {
    let mut app = browser();
    app.web_page(0).go("https://other.example.org/");
    assert!(app.opened_links().is_empty());
    let card = app.card().expect("a card for the address");
    assert_eq!(card.text, "https://other.example.org/");
    assert!(card.client.is_some_and(|line| line.ends_with(": learn.example.org")));
    app.answer_card(Answer::Allow);
    let opened = app.opened_links();
    let [link] = opened.as_slice() else { panic!("one link, not {opened:?}") };
    assert_eq!(*link.origin(), Origin::page(&Url::parse(HOME).expect("an address")));
}

#[test]
fn an_app_that_decides_where_links_go_is_asked_and_nothing_opens() {
    let (mut app, seen) = app_of(WebSource::url(HOME), true, Some(pages()));
    app.click(Role::Link, "Elsewhere");
    app.web_page(0).go("https://other.example.org/2");
    let page = Origin::page(&Url::parse(HOME).expect("an address"));
    let wanted = [
        ("https://other.example.org/".to_owned(), true, Origin::Person),
        ("https://other.example.org/2".to_owned(), false, page),
    ];
    assert_eq!(seen.borrow().went, wanted);
    assert!(app.opened_links().is_empty());
}

#[test]
fn the_find_bar_counts_goes_on_and_goes_away() {
    let mut app = browser();
    app.click(Role::Link, "First lesson");
    app.press("Ctrl+F");
    app.type_text("be");
    app.expect(Role::Label, "1 of 2");
    app.press("Enter");
    app.expect(Role::Label, "2 of 2");
    // Asked for again, its words are selected, so typing replaces them.
    app.press("Ctrl+F");
    app.type_text("no such words");
    app.expect(Role::Label, "Nothing found");
    app.press("Escape");
    app.expect_none(Role::Label, "Nothing found");
}

#[test]
fn tab_goes_into_the_page_through_it_and_out_again() {
    let mut app = browser();
    app.click(Role::Button, "Tell");
    let focused = |app: &mut TestApp| app.focused().map(|found| found.text());
    let mut stops = Vec::new();
    for _ in 0..5 {
        app.press("Tab");
        stops.push(focused(&mut app).unwrap_or_default());
    }
    assert_eq!(stops, ["First lesson", "Elsewhere", "Answer", "Send", "Note"]);
    app.press("Shift+Tab");
    assert_eq!(focused(&mut app).as_deref(), Some("Send"));
}

#[test]
fn a_key_that_the_page_does_not_use_is_the_window_s() {
    let (mut app, seen) = app_of(WebSource::url(HOME), false, Some(pages()));
    app.click(Role::Heading, "Verbs");
    app.press("Ctrl++");
    app.click(Role::TextField, "Answer");
    app.press("Ctrl++");
    let zoom = seen.borrow().page.as_ref().map_or_default(|page| page.get().zoom());
    assert!((zoom - 1.25).abs() < 1e-9, "{zoom}");
}

#[test]
fn the_reader_presses_and_writes_in_the_page() {
    let mut app = browser();
    app.find(Role::Button, "Send").perform(Action::Default);
    assert_eq!(app.web_page(0).pressed(), ["Send"]);
    app.find(Role::TextField, "Answer").perform(Action::SetText("42".to_owned()));
    assert_eq!(app.find(Role::TextField, "Answer").value(), "42");
}

#[test]
fn a_page_that_is_not_there_says_why_and_is_loaded_again() {
    let nowhere = WebSource::url("https://nowhere.example.org/");
    let (mut app, _) = app_of(nowhere, false, Some(pages()));
    app.expect_none(Role::WebView, "Lessons");
    app.expect(Role::Button, "Reload");
}

#[test]
fn a_page_whose_process_ends_is_loaded_again() {
    let mut app = browser();
    app.web_page(0).crash();
    app.click(Role::Button, "Reload");
    app.expect(Role::Heading, "Verbs");
}

#[test]
fn an_engine_that_ends_is_started_again_with_the_page_that_was_shown() {
    let (mut app, engine) = with_page();
    app.click(Role::Link, "First lesson");
    engine.0.world().crash(0, true);
    app.settle();
    app.click(Role::Button, "Reload");
    app.expect(Role::Heading, "To be");
}

#[test]
fn pictures_from_elsewhere_wait_for_the_person() {
    let letter = "<p>Dear reader</p><img src='https://track.example.org/1.png' alt=Cat>";
    let (mut app, seen) = app_of(WebSource::html(letter, None), false, Some(pages()));
    app.click(Role::Button, "Always Load Pictures from This Sender");
    app.expect_none(Role::Button, "Always Load Pictures from This Sender");
    assert!(seen.borrow().allowed);
}

#[test]
fn a_script_s_question_shows_whose_it_is_and_is_answered_once() {
    let (mut app, engine) = with_page();
    let first = engine.says(&mut app, Asks::Confirm, "Delete all?");
    app.expect(Role::Heading, "learn.example.org says");
    app.expect(Role::Label, "Delete all?");
    app.click(Role::Button, "OK");
    assert_eq!(engine.answer(first), Some(Answered::Reply(Reply::Yes)));
    app.expect_none(Role::Label, "Delete all?");

    let second = engine.says(&mut app, Asks::Prompt, "Your name?");
    app.type_text("Ada");
    app.press("Enter");
    assert_eq!(engine.answer(second), Some(Answered::Text("Ada".to_owned())));

    let third = engine.says(&mut app, Asks::Alert, "Again");
    app.press("Escape");
    assert_eq!(engine.answer(third), Some(Answered::Reply(Reply::Yes)));
}

#[test]
fn a_prompt_that_waited_begins_with_its_own_words() {
    let (mut app, engine) = with_page();
    let first = engine.says(&mut app, Asks::Prompt, "Your name?");
    let second = engine.says(&mut app, Asks::Prompt, "Your town?");
    app.type_text("Ada");
    app.press("Enter");
    assert_eq!(engine.answer(first), Some(Answered::Text("Ada".to_owned())));
    app.expect(Role::Label, "Your town?");
    app.click(Role::Button, "OK");
    assert_eq!(engine.answer(second), Some(Answered::Text("given".to_owned())));
}

#[test]
fn a_page_that_asks_again_can_be_told_to_stop() {
    let (mut app, engine) = with_page();
    let never = "Don't let this page ask again";
    engine.says(&mut app, Asks::Alert, "One");
    app.expect_none(Role::CheckBox, never);
    app.click(Role::Button, "OK");
    let second = engine.says(&mut app, Asks::Confirm, "Two");
    app.click(Role::CheckBox, never);
    app.click(Role::Button, "OK");
    assert_eq!(engine.answer(second), Some(Answered::Reply(Reply::NoMore)));
}

#[test]
fn a_form_gets_the_files_that_the_person_chooses_or_hears_that_there_are_none() {
    let (mut app, engine) = with_page();
    let photo = app.data_folder().join("photo.png");
    std::fs::write(&photo, "a picture").unwrap();
    let wants =
        |question| Told::WantsFiles { question, files: HowMany::Many, types: "image/*".to_owned() };
    let first = engine.asks(&mut app, wants);
    app.answer_file_chooser([photo, app.data_folder().join("gone.png")]);
    app.settle();
    assert_eq!(engine.answer(first), Some(Answered::Files(vec!["photo.png".to_owned()])));
    let second = engine.asks(&mut app, wants);
    app.cancel_file_chooser();
    assert_eq!(engine.answer(second), Some(Answered::Reply(Reply::No)));
}

#[test]
fn a_question_that_the_page_takes_back_goes() {
    let (mut app, engine) = with_page();
    let question = engine.says(&mut app, Asks::Confirm, "Delete all?");
    app.expect(Role::Label, "Delete all?");
    engine.0.world().tell(0, Told::Closed { question });
    app.settle();
    app.expect_none(Role::Label, "Delete all?");
    assert_eq!(engine.answer(question), None);
}

#[test]
fn a_server_that_wants_a_name_gets_what_the_person_typed() {
    let (mut app, engine) = with_page();
    let question = engine.asks(&mut app, |question| Told::WantsName {
        question,
        origin: "https://learn.example.org".to_owned(),
        words: "Staff only".to_owned(),
    });
    app.type_text("ada");
    app.press("Tab");
    app.type_text("secret");
    app.press("Enter");
    let answer = Answered::Name("ada".to_owned(), "secret".to_owned());
    assert_eq!(engine.answer(question), Some(answer));
}

#[test]
fn a_download_goes_where_the_person_saves_it_and_shows_how_far_it_is() {
    let (mut app, engine) = with_page();
    let folder = app.data_folder();
    let question = engine.asks(&mut app, |question| Told::WantsDownload {
        question,
        origin: "https://learn.example.org".to_owned(),
        name: "words.pdf".to_owned(),
        kind: "application/pdf".to_owned(),
        size: 2000,
    });
    app.answer_file_chooser([folder.join("words.pdf")]);
    app.settle();
    assert_eq!(engine.answer(question), Some(Answered::Download));
    let transfer = Transfer::Running;
    engine.0.world().tell(0, Told::Download { question, transfer, size: 1000 });
    app.settle();
    app.expect(Role::Label, "words.pdf");
    let transfer = Transfer::Done;
    engine.0.world().tell(0, Told::Download { question, transfer, size: 2000 });
    app.settle();
    app.expect(Role::Label, "Saved");
}

#[test]
fn a_download_that_is_not_wanted_or_cannot_be_written_is_refused() {
    let (mut app, engine) = with_page();
    let folder = app.data_folder();
    let wants = |question| Told::WantsDownload {
        question,
        origin: "https://learn.example.org".to_owned(),
        name: "words.pdf".to_owned(),
        kind: "application/pdf".to_owned(),
        size: 0,
    };
    let first = engine.asks(&mut app, wants);
    app.cancel_file_chooser();
    assert_eq!(engine.answer(first), Some(Answered::Reply(Reply::No)));
    app.expect_none(Role::Label, "words.pdf");

    let second = engine.asks(&mut app, wants);
    app.answer_file_chooser([folder.join("no such folder/words.pdf")]);
    app.settle();
    assert_eq!(engine.answer(second), Some(Answered::Reply(Reply::No)));
    app.expect(Role::Label, "words.pdf");
}

#[test]
fn what_the_app_posts_reaches_the_page() {
    let mut app = browser();
    app.click(Role::Button, "Tell");
    assert_eq!(app.web_page(0).posted(), ["hello"]);
}

#[test]
fn a_page_that_is_pasted_into_has_the_words_before_the_keys_after_them() {
    let mut app = browser();
    app.set_clipboard(&ClipboardData::text("from elsewhere"));
    app.click(Role::TextField, "Answer");
    app.press("Ctrl+V");
    app.type_text("!");
    app.settle();
    assert_eq!(app.find(Role::TextField, "Answer").value(), "from elsewhere!");
}

#[test]
fn the_context_menu_is_of_what_the_press_was_on() {
    let mut app = browser();
    app.right_click(Role::Heading, "Verbs");
    for item in ["Back", "Forward", "Refresh", "Select All"] {
        app.expect(Role::MenuItem, item);
    }
    app.press("Escape");
    app.right_click(Role::Link, "First lesson");
    app.expect(Role::MenuItem, "Copy link");
    app.expect_none(Role::MenuItem, "Refresh");
    app.click(Role::MenuItem, "Open link");
    app.expect(Role::Heading, "To be");
}

#[test]
fn what_a_page_says_of_a_place_shows_beside_a_pointer_that_rests() {
    let (mut app, engine) = with_page();
    let say = |app: &mut TestApp, words: &str, link: &str| {
        let (words, link) = (words.to_owned(), link.to_owned());
        engine.0.world().tell(0, Told::Hint { words, link });
        app.settle();
    };
    app.hover(Role::Heading, "Verbs");
    say(&mut app, "What a person does", "https://elsewhere.example/verbs");
    assert!(app.surfaces().is_empty(), "not before the pointer rests");
    app.advance(Duration::from_millis(700));
    assert_eq!(app.surfaces().len(), 1);
    app.expect(Role::Label, "What a person does");
    app.expect(Role::Label, "https://elsewhere.example/verbs");
    say(&mut app, "", "");
    app.advance(Duration::from_millis(300));
    assert!(app.surfaces().is_empty());
    // A page of the app has an address that is nobody's business.
    say(&mut app, "", "dukovo-app://lessons/verbs.html");
    app.advance(Duration::from_millis(700));
    assert!(app.surfaces().is_empty());
}

#[test]
fn a_page_is_let_use_neither_a_camera_nor_the_place() {
    let (mut app, engine) = with_page();
    for permission in window_protocols::web::Permission::ALL {
        let origin = "https://learn.example.org".to_owned();
        let asked = |question| Told::WantsPermission { question, permission: *permission, origin };
        let question = engine.asks(&mut app, asked);
        assert_eq!(engine.answer(question), Some(Answered::Reply(Reply::No)));
    }
    assert!(app.cards().is_empty());
}

#[test]
fn a_page_gets_what_is_dropped_on_it_where_it_takes_it() {
    let (mut app, engine) = with_page();
    let words = ClipboardData::rich("<b>to be</b>", "to be");
    let does = app.drag_from_another_app(&words, (Role::TextField, "Answer"), Modifiers::NONE);
    assert_eq!(does, Some(DropOperation::Copy));
    assert_eq!(app.find(Role::TextField, "Answer").value(), "to be");
    let refused = app.drag_from_another_app(&words, (Role::Heading, "Verbs"), Modifiers::NONE);
    assert_eq!(refused, None);
    let is_empty = engine.0.world().read(0, |page| page.dropped.is_empty());
    assert!(is_empty, "a drag of words has no files");
}

#[test]
fn a_page_gets_the_files_that_are_dropped_on_it_by_their_names_alone() {
    let (mut app, engine) = with_page();
    let folder = std::env::temp_dir().join(format!("dukui-web-drop-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join("verbs.txt");
    std::fs::write(&file, "to be").unwrap();
    app.drop_files((Role::TextField, "Answer"), &[&file]);
    app.settle_work();
    std::fs::remove_dir_all(&folder).unwrap();
    assert_eq!(engine.0.world().read(0, |page| page.dropped.clone()), ["verbs.txt"]);
}

#[test]
fn a_page_hears_what_became_of_what_was_dragged_out_of_it() {
    let (mut app, engine) = with_page();
    let ended = || engine.0.world().read(0, |page| page.drag_ended);
    let begin = |app: &mut TestApp| {
        let (x, y) = app.middle_of(Role::Heading, "Verbs");
        app.press_at((x, y));
        app.drag_to((x + 9.0, y));
        let (file, size) = files::put(b"Verbs", 64).unwrap();
        engine.0.world().tell(0, Told::Copied { kind: "text/plain".to_owned(), file, size });
        let (file, size) = files::put(b"file:///etc/passwd", 64).unwrap();
        engine.0.world().tell(0, Told::Copied { kind: "text/uri-list".to_owned(), file, size });
        let (file, _) = files::put(&[0; 16], 64).unwrap();
        let allowed = window_protocols::web::drag::COPY;
        let (width, height, x, y) = (2, 2, 1, 1);
        engine.0.world().tell(0, Told::DragBegan { allowed, file, width, height, x, y });
        app.settle();
    };
    begin(&mut app);
    let offered = app.dragged().expect("other apps can take it");
    assert_eq!(offered.as_text(), Some("Verbs"));
    assert!(offered.as_files().is_none(), "a page names no files");
    let to = app.middle_of(Role::TextField, "Answer");
    app.drag_to(to);
    app.settle();
    app.release_at(to);
    app.settle_work();
    assert_eq!(app.find(Role::TextField, "Answer").value(), "Verbs");
    assert_eq!(ended(), Some(window_protocols::web::drag::COPY));

    begin(&mut app);
    app.press("Escape");
    app.settle();
    assert_eq!(ended(), Some(0));
    app.click(Role::Button, "Send");
    assert_eq!(app.web_page(0).pressed(), ["Send"], "the pointer is the page's again");
}

#[test]
fn an_app_empties_what_a_site_keeps_and_hears_when_it_is_empty() {
    let engine = pages();
    let held = Engine(engine.clone());
    let (mut app, seen) = app_of(WebSource::url(HOME), false, Some(engine));
    app.click(Role::Button, "Sign Out");
    app.settle_work();
    assert_eq!(held.0.world().cleared(), [Some("https://learn.example.org".to_owned())]);
    assert_eq!(seen.borrow().cleared, [true]);
}

#[test]
fn a_page_is_told_how_the_persons_desktop_looks_and_speaks() {
    use window_protocols::web::look;

    let engine = pages();
    let held = Engine(engine.clone());
    let (mut app, _) = app_of(WebSource::url(HOME), false, Some(engine));
    app.set_scheme(Scheme::HighContrast);
    app.set_reduce_motion(true);
    app.set_languages(&["pt-BR", "en"], "");
    let person = held.0.world().person();
    assert_eq!(person.look, look::DARK | look::HIGH_CONTRAST | look::REDUCED_MOTION);
    assert_eq!(person.languages, "pt-BR,en");
    app.set_scheme(Scheme::Light);
    app.set_reduce_motion(false);
    assert_eq!(held.0.world().person().look, 0);
}
