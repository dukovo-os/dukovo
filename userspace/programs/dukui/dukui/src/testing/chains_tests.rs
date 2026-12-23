// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a test reads of each chain, what fails a test, and the marks of
//! clients on the app's state from one run of the app to the next
//! (sections 8.4 and 23.2 of the design).

use std::collections::BTreeMap;
use std::fs;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;

use futures_core::Stream;

use super::recorded::take_asked;
use super::{Ending, TestApp, run_as};
use crate::access::Role;
use crate::command::uses;
use crate::element::{Element, IntoElement};
use crate::ids::Address;
use crate::outbound::{OutboundError, outbound};
use crate::{
    App, Attributes, Commands, Component, Cx, Model, ModelCommands, ModelCx, Origin, Restore,
    Shared, Stored, Subscriptions, Text, Url, button, col, every, subscription, subscriptions,
    text,
};

#[derive(Clone, Debug, PartialEq)]
enum DraftCommand {
    Write(u64),
    Send(u64),
    /// Sends, and says nothing of it.
    SendUnsaid(u64),
    /// Sends, though it says it stays on this computer.
    SendLocal(u64),
    /// Removes the draft for good.
    Discard(u64),
    /// Puts the draft back as a load of them all does, which names none.
    Load(u64),
    Sent,
}

impl Commands for DraftCommand {
    fn id(&self) -> &'static str {
        match self {
            DraftCommand::Write(_) => "draft.write",
            DraftCommand::Send(_) => "draft.send",
            DraftCommand::SendUnsaid(_) => "draft.send-unsaid",
            DraftCommand::SendLocal(_) => "draft.send-local",
            DraftCommand::Discard(_) => "draft.discard",
            DraftCommand::Load(_) => "draft.load",
            DraftCommand::Sent => "draft.sent",
        }
    }

    fn attributes(&self) -> Attributes {
        const SENDS: &[&str] = &[uses::NETWORK_OUTBOUND];
        match self {
            DraftCommand::Send(_) => Attributes::new().uses(SENDS),
            DraftCommand::SendLocal(_) => Attributes::new().uses(SENDS).local(),
            DraftCommand::Discard(_) => Attributes::new().destructive(),
            DraftCommand::Sent => Attributes::new().internal(),
            _ => Attributes::new(),
        }
    }
}

impl ModelCommands for DraftCommand {
    type Model = Drafts;
}

#[derive(Stored, Clone, Debug, Default, PartialEq)]
#[stored(name = "drafts")]
struct Drafts {
    drafts: BTreeMap<String, u32>,
}

impl Model for Drafts {
    type Command = DraftCommand;

    fn declare(d: &mut crate::Declare<Drafts>) {
        d.reports_touched();
    }

    fn run(&mut self, command: DraftCommand, cx: &mut ModelCx<Drafts>) {
        match command {
            DraftCommand::Write(key) => {
                *self.drafts.entry(key.to_string()).or_default() += 1;
                cx.touched(key);
            }
            DraftCommand::Send(_) | DraftCommand::SendUnsaid(_) | DraftCommand::SendLocal(_) => {
                let to = Url::parse("https://mail.example/send").expect("an address");
                cx.spawn(async move { outbound(&to).await.is_ok() }, |_: bool| DraftCommand::Sent);
            }
            DraftCommand::Discard(key) => {
                self.drafts.remove(&key.to_string());
                cx.removed(key);
                cx.undo(DraftCommand::Load(key));
            }
            DraftCommand::Load(key) => {
                self.drafts.insert(key.to_string(), 1);
                cx.touched_all();
            }
            DraftCommand::Sent => {}
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum MailCommand {
    /// Sends the draft of the key, by a command that says so or not.
    Send(u64),
    SendUnsaid(u64),
    /// As a timer does: sends the draft of the key and names it.
    Retry(u64),
    Note(u32),
    Site,
    SiteUnsaid,
    /// Opens the site by a command that says nothing of it.
    Help,
    /// Opens the site as a timer does, and says nothing of it.
    News,
    /// Removes the draft of the key.
    Clean(u64),
    /// Removes it by a command that says so, in a chain apart.
    CleanApart(u64),
    Purge(u64),
    /// As a timer does: writes the window's note to the draft of the key.
    Autosave(u64),
}

impl Commands for MailCommand {
    fn id(&self) -> &'static str {
        match self {
            MailCommand::Send(_) => "mail.send",
            MailCommand::SendUnsaid(_) => "mail.send-unsaid",
            MailCommand::Retry(_) => "mail.retry",
            MailCommand::Note(_) => "mail.note",
            MailCommand::Site => "mail.site",
            MailCommand::SiteUnsaid => "mail.site-unsaid",
            MailCommand::Help => "mail.help",
            MailCommand::News => "mail.news",
            MailCommand::Clean(_) => "mail.clean",
            MailCommand::CleanApart(_) => "mail.clean-apart",
            MailCommand::Purge(_) => "mail.purge",
            MailCommand::Autosave(_) => "mail.autosave",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            MailCommand::Send(_) => Attributes::new().uses(&[uses::NETWORK_OUTBOUND]),
            MailCommand::Retry(_) | MailCommand::News | MailCommand::Autosave(_) => {
                Attributes::new().internal()
            }
            MailCommand::Purge(_) => Attributes::new().destructive(),
            MailCommand::Site | MailCommand::Help => Attributes::new().uses(&[uses::LINK_OPEN]),
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(self.id()))
    }
}

struct Mail {
    drafts: Shared<Drafts>,
    note: u32,
}

impl Mail {
    fn new() -> Mail {
        Mail { drafts: Shared::of_app(), note: 0 }
    }
}

impl Component for Mail {
    type Command = MailCommand;

    fn view(&self) -> Element<MailCommand> {
        col![
            text(Text::data(&format!("Note {}", self.note))),
            button(MailCommand::Send(1)),
            button(MailCommand::Site),
        ]
    }

    fn run(&mut self, command: MailCommand, cx: &mut Cx<Mail>) {
        match command {
            MailCommand::Send(key) | MailCommand::SendUnsaid(key) => {
                cx.send(&self.drafts, DraftCommand::Send(key));
            }
            MailCommand::Retry(key) => {
                cx.sending_from(&self.drafts, &key);
                cx.send(&self.drafts, DraftCommand::Send(key));
            }
            MailCommand::Note(note) => self.note = note,
            MailCommand::Help => cx.run_next(MailCommand::SiteUnsaid),
            MailCommand::Clean(key) | MailCommand::Purge(key) => {
                cx.send(&self.drafts, DraftCommand::Discard(key));
            }
            MailCommand::CleanApart(key) => cx.run_apart(MailCommand::Purge(key)),
            MailCommand::Autosave(key) => {
                cx.send(&self.drafts, DraftCommand::Write(key));
            }
            MailCommand::Site | MailCommand::SiteUnsaid | MailCommand::News => {
                cx.open_url(&Url::parse("https://mail.example/help").expect("an address"));
            }
        }
    }
}

#[derive(Stored, Clone, Debug, Default, PartialEq)]
struct MailSaved {
    note: u32,
}

impl Restore for Mail {
    type Saved = MailSaved;

    fn name(&self) -> String {
        "mail".to_owned()
    }

    fn save(&self) -> MailSaved {
        MailSaved { note: self.note }
    }

    fn restore(saved: MailSaved) -> Mail {
        Mail { note: saved.note, ..Mail::new() }
    }
}

fn mail_app() -> App {
    App::new("org.example.mail").stored::<Drafts>().window(Mail::new).restores::<Mail>()
}

fn terminal() -> Origin {
    Origin::client("Terminal")
}

/// Whose marks are on the window's component.
fn window_marks(app: &mut TestApp) -> Vec<Origin> {
    app.settle();
    let host = &mut app.engine_mut().host;
    let root = host.shown().root();
    let marks = host.runtime_mut().marks_on(Address::Instance(root));
    marks.into_iter().map(|(_, mark)| mark.origin).collect()
}

#[test]
fn a_chain_s_record_has_its_commands_and_what_its_work_used() {
    let mut app = TestApp::new(mail_app());
    assert_eq!(app.last_chain(), None);
    app.click(Role::Button, "mail.send");
    app.settle();
    let chain = app.last_chain().expect("the click began a chain");
    assert_eq!((chain.first, &chain.origin), ("mail.send", &Origin::Person));
    assert_eq!(chain.commands, ["mail.send", "draft.send", "draft.sent"]);
    assert_eq!(chain.permissions, [uses::NETWORK_OUTBOUND]);
    app.run(DraftCommand::Write(1));
    let firsts: Vec<&str> = app.chains().iter().map(|chain| chain.first).collect();
    assert_eq!(firsts, ["mail.send", "draft.write"]);
}

#[test]
#[should_panic(
    expected = "`mail.send-unsaid` leaves \"network.outbound\" out of its `uses`, and its chain \
                used it in `draft.send`"
)]
fn a_first_command_that_leaves_out_what_its_chain_uses_fails_the_test() {
    let mut app = TestApp::new(mail_app());
    app.run(MailCommand::SendUnsaid(1));
    app.settle();
}

#[test]
#[should_panic(expected = "`draft.send-unsaid` leaves \"network.outbound\" out of its `uses`")]
fn a_command_run_alone_that_leaves_out_what_it_uses_fails_the_test() {
    let mut app = TestApp::new(mail_app());
    app.run(DraftCommand::SendUnsaid(1));
    app.settle();
}

#[test]
#[should_panic(
    expected = "`draft.send-local` is `local`, and its chain sent data out by \"network.outbound\""
)]
fn a_local_command_that_sends_fails_the_test() {
    let mut app = TestApp::new(mail_app());
    app.run(DraftCommand::SendLocal(1));
    app.settle();
}

#[test]
#[should_panic(expected = "`mail.site-unsaid` used \"link.open\" and leaves it out of its `uses`")]
fn a_later_command_s_own_work_is_held_to_its_own_uses() {
    let mut app = TestApp::new(mail_app());
    app.run(MailCommand::Help);
    app.settle();
}

#[test]
#[should_panic(expected = "`mail.news` used \"link.open\" and leaves it out of its `uses`")]
fn so_is_that_of_an_internal_first_command() {
    let mut app = TestApp::new(mail_app());
    app.send_as(MailCommand::News, Origin::App);
    app.settle();
}

#[test]
fn a_chain_s_record_has_the_commands_it_was_not_asked_about() {
    let mut app = TestApp::new(mail_app());
    app.run(DraftCommand::Write(1));
    app.send_as(MailCommand::Clean(1), terminal());
    let refused = app.last_chain().unwrap();
    assert_eq!((refused.commands, refused.stricter), (vec!["mail.clean"], vec!["draft.discard"]));
    app.run(MailCommand::Clean(1));
    let ran = app.last_chain().unwrap();
    assert_eq!(ran.commands, ["mail.clean", "draft.discard"]);
    assert_eq!(ran.stricter, ["draft.discard"], "a client would be refused it");
    app.run(DraftCommand::Discard(1));
    assert!(app.last_chain().unwrap().stricter.is_empty());
}

#[test]
fn so_has_that_of_a_chain_that_sets_one_going_apart() {
    let mut app = TestApp::new(mail_app());
    app.run(DraftCommand::Write(1));
    let mut stricter = |origin| {
        app.send_as(MailCommand::CleanApart(1), origin);
        let chain = app.chains().into_iter().rfind(|chain| chain.first == "mail.clean-apart");
        (chain.unwrap().stricter, app.stored::<Drafts>().drafts.len())
    };
    // The client is refused it in the chain apart as in its own.
    assert_eq!(stricter(terminal()), (vec!["mail.purge"], 1));
    // A test in which the person runs it finds what a client would be.
    assert_eq!(stricter(Origin::Person), (vec!["mail.purge", "draft.discard"], 0));
}

/// The texts of the drafts' marked keys.
fn marked_drafts(app: &mut TestApp) -> Vec<Option<String>> {
    app.marks::<Drafts>().into_iter().map(|mark| mark.key).collect()
}

#[test]
fn an_undo_that_loads_all_the_drafts_brings_a_mark_back_in_the_file_too() {
    let mut app = TestApp::new(mail_app());
    app.send_as(DraftCommand::Write(3), terminal());
    app.run(DraftCommand::Discard(3));
    assert_eq!(marked_drafts(&mut app), []);
    app.press("Ctrl+Z");
    assert_eq!(marked_drafts(&mut app), [Some("3".to_owned())]);
    let mut app = app.restarted(Ending::Quit, mail_app());
    assert_eq!(marked_drafts(&mut app), [Some("3".to_owned())]);
}

#[test]
#[should_panic(expected = "met a mark of Client(\"Terminal\"), and `mail.note`, which began")]
fn a_draft_saved_from_a_window_a_client_changed_is_the_client_s_in_the_next_run() {
    let mut app = TestApp::new(mail_app());
    app.send_as(MailCommand::Note(5), terminal());
    app.send_as(MailCommand::Autosave(3), Origin::App);
    app.run(DraftCommand::Write(4));
    assert_eq!(marked_drafts(&mut app), [Some("3".to_owned())]);
    let mut app = app.restarted(Ending::Quit, mail_app());
    assert_eq!(marked_drafts(&mut app), [Some("3".to_owned())]);
    app.send_as(MailCommand::Retry(4), Origin::App);
    app.send_as(MailCommand::Retry(3), Origin::App);
}

#[test]
fn a_draft_s_mark_ends_with_it_in_the_file_too() {
    let mut app = TestApp::new(mail_app());
    app.send_as(DraftCommand::Write(3), terminal());
    app.send_as(DraftCommand::Write(4), terminal());
    app.run(DraftCommand::Discard(3));
    assert_eq!(marked_drafts(&mut app), [Some("4".to_owned())]);
    let mut app = app.restarted(Ending::Quit, mail_app());
    assert_eq!(marked_drafts(&mut app), [Some("4".to_owned())]);
}

#[test]
#[should_panic(expected = "`mail.site-unsaid` leaves \"link.open\" out of its `uses`")]
fn a_test_that_ends_before_it_settles_fails_too() {
    TestApp::new(mail_app()).run(MailCommand::SiteUnsaid);
}

#[test]
fn every_test_leaves_a_record_of_its_chains() {
    take_asked();
    let mut window = Mail { drafts: Shared::new(Drafts::default()), note: 0 };
    run_as(terminal(), &mut window, MailCommand::Note(1));
    assert_eq!(take_asked(), ["mail.note"]);
    let mut app = TestApp::new(mail_app());
    app.run(MailCommand::Note(1));
    app.settle();
    assert!(take_asked().is_empty(), "its chains may go on");
    drop(app.restarted(Ending::Quit, mail_app()));
    assert_eq!(take_asked(), ["mail.note"]);
    // One that fails too, which has the most to tell.
    let failed = std::panic::catch_unwind(|| {
        TestApp::new(mail_app()).run(MailCommand::SiteUnsaid);
    });
    assert!(failed.is_err());
    assert_eq!(take_asked(), ["mail.site-unsaid"]);
    let failed = std::panic::catch_unwind(|| {
        let mut window = Mail { drafts: Shared::new(Drafts::default()), note: 0 };
        run_as(terminal(), &mut window, MailCommand::SiteUnsaid);
    });
    assert!(failed.is_err());
    assert_eq!(take_asked(), ["mail.site-unsaid"]);
}

/// A model whose `start` sends, and a window that sends what others change.
struct Feed;

impl Model for Feed {
    type Command = FeedCommand;

    fn start(&self, cx: &mut ModelCx<Feed>) {
        let from = Url::parse("https://feed.example/").expect("an address");
        cx.spawn(async move { outbound(&from).await.is_ok() }, FeedCommand::Read);
    }

    fn run(&mut self, FeedCommand::Read(read): FeedCommand, _cx: &mut ModelCx<Feed>) {
        assert!(read, "the app's own work may send");
    }
}

#[derive(Clone, Debug, PartialEq)]
enum FeedCommand {
    Read(bool),
}

impl Commands for FeedCommand {
    fn id(&self) -> &'static str {
        "feed.read"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new().internal()
    }
}

impl ModelCommands for FeedCommand {
    type Model = Feed;
}

#[test]
fn what_a_start_uses_is_recorded_and_held_to_no_command_s_uses() {
    let mut app = TestApp::new(mail_app().model(Feed));
    app.settle();
    let chain = app.last_chain().expect("the model's start began a chain");
    assert_eq!((chain.first, chain.origin), ("start", Origin::App));
    assert_eq!(chain.commands, ["feed.read"]);
    assert_eq!(chain.permissions, [uses::NETWORK_OUTBOUND]);
}

#[test]
fn a_key_no_client_touched_is_sent_in_a_later_chain() {
    let mut app = TestApp::new(mail_app());
    app.send_as(DraftCommand::Write(3), terminal());
    app.run(DraftCommand::Write(4));
    let marks = app.marks::<Drafts>();
    assert_eq!(marks.len(), 1);
    assert_eq!((marks[0].key.as_deref(), &marks[0].origin), (Some("3"), &terminal()));
    assert_eq!((&*marks[0].first, &*marks[0].command), ("draft.write", "draft.write"));
    app.send_as(MailCommand::Retry(4), Origin::App);
    let retry = app.last_chain().unwrap();
    assert_eq!(retry.permissions, [uses::NETWORK_OUTBOUND]);
    assert!(retry.marks.is_empty());
}

#[test]
#[should_panic(expected = "met a mark of Client(\"Terminal\"), and `draft.write`, which began")]
fn a_client_s_draft_sent_in_a_later_chain_fails_the_test() {
    let mut app = TestApp::new(mail_app());
    app.send_as(DraftCommand::Write(3), terminal());
    app.send_as(MailCommand::Retry(3), Origin::App);
}

#[test]
#[should_panic(expected = "met a mark of Client(\"Terminal\"), and `draft.write`, which began")]
fn so_does_one_whose_first_command_is_the_one_that_sends() {
    let mut app = TestApp::new(mail_app());
    app.send_as(DraftCommand::Write(3), terminal());
    app.send_as(DraftCommand::Send(3), Origin::App);
}

#[test]
#[should_panic(expected = "met a mark of Client(\"Terminal\"), and `draft.write`, which began")]
fn a_client_s_mark_is_there_in_the_app_s_next_run() {
    let mut app = TestApp::new(mail_app());
    app.send_as(DraftCommand::Write(3), terminal());
    let before = app.marks::<Drafts>();
    let file = app.data_folder().join("drafts.toml");
    let mut app = app.restarted(Ending::Quit, mail_app());
    assert!(fs::read_to_string(file).unwrap().contains("client = \"Terminal\""));
    assert_eq!(app.marks::<Drafts>(), before);
    app.send_as(MailCommand::Retry(3), Origin::App);
}

#[test]
fn a_window_comes_back_with_the_marks_it_had() {
    let mut app = TestApp::new(mail_app());
    app.send_as(MailCommand::Note(5), terminal());
    assert_eq!(window_marks(&mut app), [terminal()]);
    let mut app = app.restarted(Ending::SignOut, mail_app());
    app.expect(Role::Label, "Note 5");
    assert_eq!(window_marks(&mut app), [terminal()]);
}

/// The numbers of the marks on the drafts and on the window.
fn numbers(app: &mut TestApp) -> Vec<Option<u64>> {
    app.settle();
    let host = &mut app.engine_mut().host;
    let window = Address::Instance(host.shown().root());
    let runtime = host.runtime_mut();
    let drafts = Address::Model(Shared::<Drafts>::of_app().id());
    let mut marks = runtime.marks_on(drafts);
    marks.append(&mut runtime.marks_on(window));
    marks.iter().map(|(_, mark)| mark.known_by()).collect()
}

#[test]
fn a_mark_has_the_same_number_in_every_run_of_the_app() {
    let mut app = TestApp::new(mail_app());
    app.send_as(DraftCommand::Write(3), terminal());
    app.send_as(MailCommand::Note(5), terminal());
    let given = numbers(&mut app);
    assert_eq!(given.len(), 2);
    assert!(given.iter().all(Option::is_some) && given[0] != given[1]);
    let mut app = app.restarted(Ending::SignOut, mail_app());
    assert_eq!(numbers(&mut app), given);
}

#[test]
fn a_mark_without_a_number_in_a_file_is_given_one_that_the_file_keeps() {
    let mut app = TestApp::new(mail_app());
    app.send_as(DraftCommand::Write(3), terminal());
    let file = app.data_folder().join("drafts.toml");
    let mut app = app.restarted(Ending::Quit, mail_app());
    let has = |line: &&str| line.contains("number = ");
    let ours = fs::read_to_string(&file).unwrap();
    assert_eq!(ours.lines().filter(has).count(), 1);
    let kept: Vec<&str> = ours.lines().filter(|line| !has(line)).collect();
    fs::write(&file, kept.join("\n")).unwrap();
    // One more tells that another program wrote it.
    let given = numbers(&mut app);
    assert_eq!(given.len(), 2);
    let mut app = app.restarted(Ending::Quit, mail_app());
    let ours = fs::read_to_string(&file).unwrap();
    assert_eq!(ours.lines().filter(has).count(), 2);
    assert_eq!(numbers(&mut app), given);
}

#[test]
fn a_mark_that_the_person_ended_leaves_the_files_too() {
    let mut app = TestApp::new(mail_app());
    app.send_as(DraftCommand::Write(3), terminal());
    app.send_as(MailCommand::Note(5), terminal());
    let ends: Vec<u64> = numbers(&mut app).into_iter().flatten().collect();
    app.engine_mut().host.runtime_mut().end_marks(&ends);
    assert_eq!(numbers(&mut app), []);
    let mut app = app.restarted(Ending::SignOut, mail_app());
    app.expect(Role::Label, "Note 5");
    assert_eq!(numbers(&mut app), []);
    app.send_as(MailCommand::Retry(3), Origin::App);
}

#[test]
fn a_window_another_program_put_in_the_list_is_marked() {
    let mut app = TestApp::new(mail_app());
    app.run(MailCommand::Note(5));
    let list = app.data_folder().join(".dukui").join("windows.toml");
    let mut app = app.restarted(Ending::SignOut, mail_app());
    let ours = fs::read_to_string(&list).unwrap();
    fs::write(&list, ours.replace("note = 5", "note = 6")).unwrap();
    app.expect(Role::Label, "Note 6");
    assert_eq!(window_marks(&mut app), [Origin::client("Another program")]);

    let mut app = app.restarted(Ending::SignOut, mail_app());
    app.expect(Role::Label, "Note 6");
    assert_eq!(window_marks(&mut app).len(), 1, "DukUI wrote the list, with the mark");
}

#[test]
fn an_address_opens_for_the_person_and_for_no_client() {
    let mut app = TestApp::new(mail_app());
    app.click(Role::Button, "mail.site");
    let opened = app.opened_links();
    assert_eq!(opened.len(), 1);
    assert_eq!(opened[0].url().as_str(), "https://mail.example/help");
    assert_eq!(*opened[0].origin(), Origin::Person);
    assert_eq!(app.last_chain().unwrap().permissions, [uses::LINK_OPEN]);
    app.send_as(MailCommand::Site, terminal());
    assert_eq!(app.opened_links().len(), 1, "nobody could be asked about the address");
}

/// A window that follows the feed a command names.
#[derive(Default)]
struct Reader {
    feed: Option<u64>,
    came: Vec<u64>,
}

#[derive(Clone, Debug, PartialEq)]
enum ReaderCommand {
    Follow(u64),
    Came(u64),
}

impl Commands for ReaderCommand {
    fn id(&self) -> &'static str {
        match self {
            ReaderCommand::Follow(_) => "reader.follow",
            ReaderCommand::Came(_) => "reader.came",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }
}

/// One article, and then the end.
struct Article(Option<u64>);

impl Stream for Article {
    type Item = u64;

    fn poll_next(mut self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Option<u64>> {
        Poll::Ready(self.0.take())
    }
}

impl Component for Reader {
    type Command = ReaderCommand;

    fn view(&self) -> Element<ReaderCommand> {
        text(self.came.len().to_string()).into_element()
    }

    fn subscriptions(&self) -> Subscriptions<ReaderCommand> {
        subscriptions![self.feed.map(|feed| {
            subscription::stream(feed, move || async move {
                let address = format!("https://feed.example/{feed}");
                outbound(&Url::parse(&address).expect("an address")).await?;
                Ok::<_, OutboundError>(Article(Some(feed)))
            })
            .map(ReaderCommand::Came)
        })]
    }

    fn run(&mut self, command: ReaderCommand, _cx: &mut Cx<Reader>) {
        match command {
            ReaderCommand::Follow(feed) => self.feed = Some(feed),
            ReaderCommand::Came(article) => self.came.push(article),
        }
    }
}

#[test]
fn a_stream_connects_where_the_person_said() {
    let mut app = TestApp::showing(Reader::default());
    app.run(ReaderCommand::Follow(3));
    app.settle();
    let chain = app.last_chain().expect("the article began a chain");
    assert_eq!((chain.first, &chain.origin), ("reader.came", &Origin::App));
}

#[test]
#[should_panic(expected = "met a mark of Client(\"Terminal\"), and `reader.follow`, which began")]
fn a_stream_that_connects_where_a_client_said_fails_the_test() {
    let mut app = TestApp::showing(Reader::default());
    app.send_as(ReaderCommand::Follow(3), terminal());
    app.settle();
}

/// A window that shows the app's site as it opens.
struct Welcome;

impl Component for Welcome {
    type Command = MailCommand;

    fn start(&self, cx: &mut Cx<Welcome>) {
        cx.open_url(&Url::parse("https://mail.example/news").expect("an address"));
    }

    fn view(&self) -> Element<MailCommand> {
        Element::empty()
    }

    fn run(&mut self, _: MailCommand, _: &mut Cx<Welcome>) {}
}

#[test]
fn an_address_opens_from_start_too() {
    let mut app = TestApp::showing(Welcome);
    let opened = app.opened_links();
    assert_eq!(opened.len(), 1);
    assert_eq!(opened[0].url().as_str(), "https://mail.example/news");
    assert_eq!(*opened[0].origin(), Origin::App);
}

#[test]
fn the_effects_of_one_command_have_what_it_used() {
    let mut window = Mail { drafts: Shared::new(Drafts::default()), note: 0 };
    let effects = run_as(terminal(), &mut window, MailCommand::Site);
    assert_eq!(effects.chain(), ["mail.site"]);
    assert_eq!(effects.permissions(), [uses::LINK_OPEN]);
    assert_eq!(*effects.opened_links()[0].origin(), terminal());
}

/// A window that sends each draft a minute after it is written, as its
/// subscriptions or the answer of its task name it.
struct Courier {
    drafts: Shared<Drafts>,
    /// Whether the draft is named only when the task has ended.
    late: bool,
}

#[derive(Clone, Debug, PartialEq)]
enum CourierCommand {
    Look,
    Take(Option<String>),
}

impl Commands for CourierCommand {
    fn id(&self) -> &'static str {
        match self {
            CourierCommand::Look => "courier.look",
            CourierCommand::Take(_) => "courier.take",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            CourierCommand::Look => Attributes::new().internal(),
            CourierCommand::Take(_) => Attributes::new().internal().uses(&[uses::LINK_OPEN]),
        }
    }
}

/// The draft to send next, by the text of its key.
fn next(drafts: &Shared<Drafts>) -> Option<String> {
    drafts.get().drafts.keys().next().cloned()
}

impl Component for Courier {
    type Command = CourierCommand;

    fn view(&self) -> Element<CourierCommand> {
        text(Text::data(&next(&self.drafts).unwrap_or_default())).into_element()
    }

    fn subscriptions(&self) -> Subscriptions<CourierCommand> {
        const MINUTE: Duration = Duration::from_secs(60);
        if self.late {
            return subscriptions![every(MINUTE, |_| CourierCommand::Look)];
        }
        let next = next(&self.drafts);
        subscriptions![every(MINUTE, move |_| CourierCommand::Take(next.clone()))]
    }

    fn run(&mut self, command: CourierCommand, cx: &mut Cx<Courier>) {
        match command {
            CourierCommand::Look => {
                let drafts = self.drafts.clone();
                cx.spawn(async {}, move |()| CourierCommand::Take(next(&drafts)));
            }
            CourierCommand::Take(None) => {}
            CourierCommand::Take(Some(key)) => {
                // A command that names no model of its own, so its chain has
                // met the drafts only where the key came from.
                let to = Url::parse(&format!("https://mail.example/{key}")).expect("an address");
                cx.open_url(&to);
            }
        }
    }
}

fn couriers_app(late: bool) -> TestApp {
    let courier = move || Courier { drafts: Shared::of_app(), late };
    TestApp::new(App::new("org.example.mail").stored::<Drafts>().window(courier))
}

#[test]
#[should_panic(expected = "met a mark of Client(\"Terminal\"), and `draft.write`, which began")]
fn a_timer_s_command_meets_the_marks_of_what_its_subscription_was_made_of() {
    let mut app = couriers_app(false);
    app.send_as(DraftCommand::Write(3), terminal());
    app.advance(Duration::from_secs(61));
}

#[test]
#[should_panic(expected = "met a mark of Client(\"Terminal\"), and `draft.write`, which began")]
fn a_task_s_command_meets_the_marks_of_what_it_was_made_of() {
    let mut app = couriers_app(true);
    app.send_as(DraftCommand::Write(3), terminal());
    app.advance(Duration::from_secs(61));
}
