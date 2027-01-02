// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The guide to web pages, by the exercises of a language school, whose pages
//! count their points in the app. The rest of what it shows is in
//! `reference/web.rs`.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::{Answer, TestApp, TestWeb, json};
use dukui::web::{WebPage, WebSource, web_view};

const EXERCISES: &str = "https://learn.example.org/exercises";

struct Exercises {
    page: Shared<WebPage>,
    points: u32,
}

#[derive(Commands)]
#[commands(prefix = "exercises")]
enum ExercisesCommand {
    // ANCHOR: bridge-commands
    /// Adds the points of an exercise.
    #[command(bridge, returns = u32)]
    AddPoints { points: u32 },
    /// Forgets all points.
    #[command(bridge, confirm)]
    StartOver,
    // ANCHOR_END: bridge-commands
}

impl Component for Exercises {
    type Command = ExercisesCommand;

    fn view(&self) -> Element<ExercisesCommand> {
        col![
            text(t!("exercises-points", points = self.points)),
            web_view(&self.page, t!("exercises-title")).into_element().height(Length::Fill),
        ]
        .window_title(t!("exercises-title"))
    }

    // ANCHOR: bridge-run
    fn run(&mut self, command: ExercisesCommand, cx: &mut Cx<Self>) {
        match command {
            ExercisesCommand::AddPoints { points } => {
                // No exercise has more than ten.
                self.points += points.min(10);
                cx.reply(self.points);
            }
            ExercisesCommand::StartOver => self.points = 0,
        }
    }
    // ANCHOR_END: bridge-run
}

fn exercises() -> TestApp {
    let mut app = TestApp::new(App::new("org.example.course").window(|| Exercises {
        page: WebPage::open(WebSource::url(EXERCISES).bridge(["https://learn.example.org"])),
        points: 0,
    }));
    app.set_web(TestWeb::with([(EXERCISES, "<h1>Exercises</h1>")]));
    app
}

#[test]
fn no_page_adds_more_than_an_exercise_has() {
    let mut app = exercises();
    let answer =
        app.web_page(0).bridge_send("exercises.add-points", &json!({ "points": 4_000_000 }));
    assert_eq!(answer, Some(Ok(json!(10))));
    assert!(app.has(Role::Label, "10 points"));
}

#[test]
fn a_page_starts_over_once_the_person_says_yes() {
    let mut app = exercises();
    app.web_page(0).bridge_send("exercises.add-points", &json!({ "points": 3 }));
    let call = app.web_page(0).bridge_begin("exercises.start-over", &json!({}));
    assert_eq!(app.web_page(0).bridge_answer(call), None, "it waits for the person");
    app.answer_card(Answer::Allow);
    assert!(app.web_page(0).bridge_answer(call).unwrap().is_ok());
    assert!(app.has(Role::Label, "0 points"));
}
