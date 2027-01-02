// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How the page looks: the box with Stop, the clients, what the chosen one may
//! do in the chosen app, what it did, and the dialogs.

use actions::page::{Actions, App, Class, Client, Done, Kind};
use dukui::dialog::{Dialog, dialog, task_dialog};
use dukui::format::in_words;
use dukui::icon::decorative;
use dukui::prelude::*;
use dukui::rich::{RichText, StyledText};
use dukui::{Measure, Weight, rich_text};

use super::told::{LOG_MOST, Seen};
use super::{Assistants, AssistantsCommand, Shows, words};
use crate::changed::{Line, lines};
use crate::look::{Face, press, title};
use crate::pages::{home, installed, services};

/// How large a picture is in a line, and that of the warning.
const PICTURE: f64 = 20.0;
const WARNING: f64 = 18.0;

/// How wide the names of a client's apps are at the most, and the choice
/// between asking and not.
const APPS: f64 = 200.0;
const CHOICE: f64 = 200.0;

/// How wide a dialog of more than a question is.
const DIALOG: f64 = 520.0;

/// How long before or after the log's own line a change of a setting was
/// noted that belongs to it: a command that asks an administrator is noted
/// while it runs.
const SAME: u64 = 10;

/// The address by which the words about AI assistants link to Help's answer.
const HOW: &str = "help:connect";

/// A heading of a part of the page.
fn heading(words: Text) -> Element<AssistantsCommand> {
    title(words, TextStyle::body().weight(Weight::Semibold), 2).into_element()
}

fn called(client: &Client) -> Text {
    Text::data(&client.name)
}

/// What the client `key` did, the last first, each with the change of
/// settings that was noted of it, if there is one that no other has.
fn with_notes(done: &[Done], key: &str, mut notes: Vec<Line>) -> Vec<(Done, Option<Line>)> {
    notes.retain(|line| line.client.as_deref() == Some(key));
    let with = |done: &Done| {
        let is_its = |line: &Line| done.ran && line.at.abs_diff(done.at) <= SAME;
        let sets = done.app == crate::ID || done.app == consent::DESKTOP;
        let near = notes.iter().enumerate().filter(|(_, line)| sets && is_its(line));
        let at = near.min_by_key(|(_, line)| line.at.abs_diff(done.at)).map(|(at, _)| at);
        (done.clone(), at.map(|at| notes.remove(at)))
    };
    done.iter().map(with).collect()
}

impl Assistants {
    pub(super) fn drawn(&self) -> Element<AssistantsCommand> {
        let shows = match &self.heard {
            None => return text(t!("ai-asking")).into_element(),
            Some(Err(why)) => info_bar(InfoKind::Error, why.clone()).into_element(),
            Some(Ok(seen)) => self.seen(seen),
        };
        shows.dialog(self.shows.as_ref().and_then(|shows| self.asked(shows)))
    }

    fn seen(&self, seen: &Seen) -> Element<AssistantsCommand> {
        let stopped = seen.all.stopped.then(|| info_bar(InfoKind::Warning, t!("ai-stopped")));
        let stopped = stopped.map(|bar| bar.into_element().key("stopped"));
        let not_kept = (!seen.all.not_kept.is_empty()).then(|| {
            let what = words::names(seen.all.not_kept.iter().map(String::as_str));
            info_bar(InfoKind::Warning, t!("ai-not-kept", what = what)).into_element()
        });
        let not_kept = not_kept.map(|bar| bar.key("not-kept"));
        let Some(client) = self.chosen(seen) else {
            let none = status_page("starred", t!("ai-none"))
                .description(t!("ai-about"))
                .command(AssistantsCommand::How);
            let none = none.into_element().key("none");
            let parts = stopped.into_iter().chain(not_kept).chain([none]);
            return col(parts).spacing(14.0).width(Length::Fill);
        };
        let clients = seen.clients.iter().map(|client| self.client(client, seen));
        let clients =
            col![heading(t!("ai-clients")), line_box(clients)].spacing(8.0).key("clients");
        let parts = [
            stopped.is_none().then(|| about().key("about")),
            stopped,
            not_kept,
            Some(clients),
            matches!(client.kind, Kind::Program).then(|| outside(client).key("outside")),
            self.app_of(client).map(|app| self.may(client, app, seen).key("may")),
            self.done(client).map(|done| done.key("done")),
            Some(self.foot(client, seen).key("foot")),
        ];
        col(parts.into_iter().flatten()).spacing(14.0).width(Length::Fill)
    }

    /// The picture of an app, or of what `client` is where it is none.
    fn picture_of(&self, client: &Client) -> Element<AssistantsCommand> {
        match &client.kind {
            Kind::App { id } | Kind::Plugin { id, .. } => self.picture(id),
            Kind::Terminal | Kind::Program => decorative("utilities-terminal").into_element(),
            Kind::Boxed { .. } => decorative("starred").into_element(),
        }
    }

    fn picture(&self, id: &str) -> Element<AssistantsCommand> {
        let own = self.pictures.get(id).and_then(Option::as_ref);
        installed::picture(own, id, PICTURE)
    }

    fn client(&self, client: &Client, seen: &Seen) -> BoxLine<AssistantsCommand> {
        let name = called(client);
        let key = || client.key.clone();
        let who = col![
            text(name.clone()).style(TextStyle::body().weight(Weight::Semibold)),
            text(words::is(client)).caption(),
        ];
        let stop = client.works.is_some().then(|| {
            button(AssistantsCommand::Stop(key()))
                .accessible_name(t!("ai-stop-of", name = name.clone()))
        });
        let take = button(AssistantsCommand::TakeBack(key()))
            .accessible_name(t!("ai-take-back-of", name = name.clone()));
        let is_chosen = self.chosen(seen).is_some_and(|chosen| chosen.key == client.key);
        box_line(who.spacing(2.0).read_as_one())
            .icon(self.picture_of(client))
            .beside(text(words::may_use(client)).into_element().max_width(APPS))
            .beside(text(words::did(client, self.now)).caption())
            .at_end(row![stop, take].spacing(8.0))
            .chosen(is_chosen)
            .on_choose(AssistantsCommand::Client(key(), name))
            .key(key())
    }

    /// What `client` may do in `app`.
    fn may(&self, client: &Client, app: &App, seen: &Seen) -> Element<AssistantsCommand> {
        let of = Text::data(&app.name);
        let words = heading(t!("ai-in", name = called(client), app = of));
        let several = (client.apps.len() > 1).then(|| {
            let name = |id: &String| {
                let named = client.apps.iter().find(|app| app.id == *id);
                Text::data(named.map_or(id, |app| &app.name))
            };
            choice(app.id.clone(), AssistantsCommand::App)
                .of(client.apps.iter().map(|app| app.id.clone()))
                .label(name)
                .combo()
                .accessible_name(t!("ai-app"))
        });
        let head = row![words.width(Length::Fill), several].align(Align::Center).spacing(10.0);
        // Which of its settings no client is offered Settings tells no one,
        // so actionsd knows of none.
        let never =
            Actions { class: Class::NeverOffered, titles: Vec::new(), count: 0, loosened: None };
        let has_none = !app.classes.iter().any(|one| one.class == Class::NeverOffered);
        let never = (words::is_ours(app) && has_none).then_some(&never);
        let classes = app.classes.iter().chain(never);
        let lines: Vec<_> = classes.map(|actions| self.class(client, app, actions, seen)).collect();
        // An app that is gone, or no longer offers what it did.
        let listed = if lines.is_empty() {
            text(t!("ai-offers-nothing", app = Text::data(&app.name))).caption().into_element()
        } else {
            line_box(lines).into_element()
        };
        let holds = seen.all.asks_each.then(|| text(t!("ai-each-holds")).caption());
        col![head, listed, holds].spacing(8.0).width(Length::Fill)
    }

    fn class(
        &self,
        client: &Client,
        app: &App,
        actions: &Actions,
        seen: &Seen,
    ) -> BoxLine<AssistantsCommand> {
        let class = actions.class;
        let what = words::what(app, class);
        let titles = !words::is_ours(app) && !actions.titles.is_empty();
        let titles = titles.then(|| text(words::titles(actions)).caption());
        let said = col![text(what.clone()), titles].spacing(2.0).read_as_one();
        let line = box_line(said).key(format!("{class:?}"));
        let caption = |words: Text| text(words).caption().into_element();
        let (asks, more) = match class {
            Class::Reads | Class::Changes => {
                let (client_, app_) = (client.key.clone(), app.id.clone());
                let make =
                    move |asks| AssistantsCommand::Ask(client_.clone(), app_.clone(), class, asks);
                let asks = choice(actions.loosened.is_none(), make)
                    .of([true, false])
                    .label(|&asks| if asks { t!("ai-asks") } else { t!("ai-not-again") })
                    .combo()
                    .accessible_name(t!("ai-choice-of", what = what, name = called(client)))
                    .width(Length::Fixed(CHOICE));
                let holds = actions.loosened.as_ref().filter(|_| !seen.all.asks_each);
                let holds =
                    holds.map(|loosened| caption(words::holds(actions, loosened, self.now)));
                (asks, holds)
            }
            Class::Looks => (caption(words::asks(app, class)), None),
            Class::EachConversation | Class::AlwaysAsked => {
                (text(words::asks(app, class)).into_element(), Some(caption(t!("ai-fixed"))))
            }
            Class::NeverOffered => {
                let never = text(words::asks(app, class))
                    .style(TextStyle::body().weight(Weight::Semibold))
                    .into_element();
                let why = press(Face::Link, t!("ai-why"), AssistantsCommand::Why);
                (never, Some(why.into_element()))
            }
        };
        line.beside(asks).beside(more.unwrap_or_else(Element::empty))
    }

    /// What `client` did last, or all that the log has of it.
    fn done(&self, client: &Client) -> Option<Element<AssistantsCommand>> {
        let log = self.log.as_ref().filter(|log| log.key == client.key);
        let (done, note) = match log.map(|log| &log.done) {
            None => (&client.done, None),
            Some(None) => (&client.done, Some(t!("ai-log-reading"))),
            Some(Some(Err(why))) => (&client.done, Some(why.clone())),
            Some(Some(Ok(done))) => {
                let more = (done.len() == LOG_MOST).then(|| t!("ai-log-most", most = LOG_MOST));
                (done, more)
            }
        };
        if done.is_empty() {
            return None;
        }
        let notes = services::among(lines(&self.store.get()), &self.by_services);
        let done = with_notes(done, &client.key, notes);
        let listed = line_box(done.iter().map(|(done, note)| self.did(done, note.as_ref())));
        let note = note.map(|note| text(note).caption());
        Some(col![heading(t!("ai-done")), listed, note].spacing(8.0).width(Length::Fill))
    }

    fn did(&self, done: &Done, note: Option<&Line>) -> BoxLine<AssistantsCommand> {
        let when = text(words::when(done.at, self.now)).caption();
        if done.more > 0 {
            return box_line(text(t!("ai-more-done", count = done.more)))
                .before(when)
                .icon(self.picture(&done.app));
        }
        let what = match note {
            Some(line) => home::said_whole(line),
            None if done.ran => Text::data(&done.title),
            None => t!("ai-not-done", what = Text::data(&done.title)),
        };
        let back = note.filter(|line| line.can_go_back).map(|line| {
            let back = match line.service {
                Some(service) => AssistantsCommand::TurnBack(service),
                None => AssistantsCommand::PutBack(line.numbers()),
            };
            let of = t!("home-put-back-of", what = line.what[0].title.clone());
            press(Face::Link, t!("ai-put-back"), back).spoken(of)
        });
        box_line(text(what))
            .before(when)
            .icon(self.picture(&done.app))
            .beside(text(words::answer(done)).caption())
            .at_end(back.map_or_else(Element::empty, IntoElement::into_element))
    }

    fn foot(&self, client: &Client, seen: &Seen) -> Element<AssistantsCommand> {
        let whole = self.log.as_ref().is_some_and(|log| log.key == client.key);
        let words = if whole { t!("ai-log-less") } else { t!("ai-log") };
        let log = (!client.done.is_empty())
            .then(|| press(Face::Link, words, AssistantsCommand::Log(client.key.clone())));
        let each = toggle(seen.all.asks_each, AssistantsCommand::Each);
        let log = log.map(|log| log.into_element().key("log"));
        let parts = log.into_iter().chain([each.into_element().key("each")]);
        wrap(parts.collect::<Vec<_>>()).spacing(24.0)
    }

    /// The dialog that is open, unless the client it is about went.
    fn asked(&self, shows: &Shows) -> Option<Dialog<AssistantsCommand>> {
        let Some(Ok(seen)) = &self.heard else { return None };
        let of = |key: &String| seen.clients.iter().find(|client| client.key == *key);
        Some(match shows {
            Shows::TakeBack(key) => {
                let client = of(key)?;
                let question = task_dialog(t!("ai-take-back-question", name = called(client)))
                    .content(t!("ai-take-back-note"))
                    .answer(t!("ai-take-back-all"), AssistantsCommand::Took(key.clone(), None));
                // The app that the page shows can go alone, if it has more.
                let app = self.app_of(client).filter(|_| {
                    client.apps.len() > 1 && self.chosen(seen).is_some_and(|its| its.key == *key)
                });
                let question = match app {
                    Some(app) => question.answer(
                        t!("ai-take-back-in", app = Text::data(&app.name)),
                        AssistantsCommand::Took(key.clone(), Some(app.id.clone())),
                    ),
                    None => question,
                };
                question.on_cancel(AssistantsCommand::Close)
            }
            Shows::Box(key) => {
                let client = of(key)?;
                let content = col![
                    title(t!("ai-box-title", name = called(client)), TextStyle::heading(), 1),
                    text(t!("ai-box-note")),
                    text(Text::verbatim(super::BOX)).mono(),
                    text(t!("ai-box-writes")).caption(),
                ];
                dialog(content.spacing(10.0).width(Length::Fill))
                    .width(DIALOG)
                    .button(AssistantsCommand::Copy)
                    .button(AssistantsCommand::Boxes)
                    .on_cancel(AssistantsCommand::Close)
            }
            Shows::Why => {
                let reasons = reasons().map(|(what, why)| {
                    let what = text(what).style(TextStyle::body().weight(Weight::Semibold));
                    col![what, text(why).caption()].spacing(1.0).read_as_one()
                });
                let title = title(t!("ai-why-title"), TextStyle::heading(), 1).into_element();
                let content = std::iter::once(title).chain(reasons).collect::<Vec<_>>();
                dialog(col(content).spacing(9.0).width(Length::Fill))
                    .width(DIALOG)
                    .button(AssistantsCommand::Close)
                    .on_cancel(AssistantsCommand::Close)
            }
        })
    }
}

/// What AI assistants do here, with the button that stops all of them.
fn about() -> Element<AssistantsCommand> {
    let words = StyledText::new()
        .plain(format!("{} ", in_words(&t!("ai-about"))))
        .strong(in_words(&t!("ai-none-built-in")))
        .plain(" ")
        .link(in_words(&t!("ai-how")), HOW);
    let words = RichText::builder().paragraph(words).build();
    let words = rich_text(&words)
        .measure(Measure::Start)
        .on_link(|link| (link.as_str() == HOW).then_some(AssistantsCommand::How))
        .accessible_name(t!("ai-assistants"));
    line_box([box_line(words).at_end(button(AssistantsCommand::StopAll).warns())]).into_element()
}

/// That `client` reaches everything, with the way to a box.
fn outside(client: &Client) -> Element<AssistantsCommand> {
    let warning =
        decorative("dialog-warning").width(Length::Fixed(WARNING)).height(Length::Fixed(WARNING));
    let words = text(t!("ai-outside", name = called(client))).width(Length::Fill);
    row![warning, words, button(AssistantsCommand::Box(client.key.clone()))]
        .spacing(9.0)
        .align(Align::Center)
}

/// What no client may do, each with why.
fn reasons() -> [(Text, Text); 10] {
    [
        (t!("ai-why-lock"), t!("ai-why-lock-is")),
        (t!("ai-why-questions"), t!("ai-why-questions-is")),
        (t!("ai-why-clients"), t!("ai-why-clients-is")),
        (t!("ai-why-permissions"), t!("ai-why-permissions-is")),
        (t!("ai-why-accounts"), t!("ai-why-accounts-is")),
        (t!("ai-why-passwords"), t!("ai-why-passwords-is")),
        (t!("ai-why-capture"), t!("ai-why-capture-is")),
        (t!("ai-why-pressing"), t!("ai-why-pressing-is")),
        (t!("ai-why-windows"), t!("ai-why-windows-is")),
        (t!("ai-why-clipboard"), t!("ai-why-clipboard-is")),
    ]
}

#[cfg(test)]
mod tests {
    use actions::page::Answer;

    use super::*;

    fn done(at: u64, app: &str) -> Done {
        let [app, name, action, title] = [app, "App", "a.b", "Do it"].map(str::to_owned);
        Done { at, app, name, action, title, answer: Answer::Yes, ran: true, more: 0 }
    }

    fn line(number: u64, at: u64, client: Option<&str>) -> Line {
        Line {
            number,
            others: Vec::new(),
            at,
            who: Text::data("Agent"),
            client: client.map(str::to_owned),
            icon: "starred",
            what: Vec::new(),
            can_go_back: true,
            of_computer: false,
            service: None,
        }
    }

    #[test]
    fn a_note_goes_with_the_nearest_command_of_its_own_client_and_with_no_other() {
        let did = [done(120, crate::ID), done(115, crate::ID), done(112, "org.example.notes")];
        let notes = vec![
            line(1, 121, Some("0f")),
            line(2, 114, Some("0f")),
            line(3, 120, Some("1f")),
            line(4, 112, None),
            line(5, 90, Some("0f")),
        ];
        let with = with_notes(&did, "0f", notes);
        let numbers: Vec<_> =
            with.iter().map(|(_, note)| note.as_ref().map(|n| n.number)).collect();
        assert_eq!(numbers, [Some(1), Some(2), None], "the third is no change of a setting");
    }
}
