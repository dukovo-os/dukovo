// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What one program shows: its picture, and what it says of its windows and
//! of what is outside of it.
//!
//! The program may be broken, so what it says is kept to what a window has
//! a use for: lengths are cut and rows have an end.

use std::path::PathBuf;

use dukui_host::game::Game;
use dukui_host::wire::{Notice, Painted, Say};
use dukui_host::{Cursor, Field, News, Placed};
use dukui_platform::{Offer, Rect, Size};

use super::picture::Picture;
use super::reading::{Line, Reading};

/// How long a line of a program's is kept, in characters: more than shows
/// beside a picture.
const LINE_MOST: usize = 500;
/// How many notifications are kept, which is more than a corner has room
/// for.
const NOTICES_MOST: usize = 8;
/// How long a notification's ID is, in bytes. The app is told it whole, so a
/// longer one is not cut: its notification is passed over.
const ID_MOST: usize = 1000;
/// How many windows are kept, the front ones: more than fit on a screen.
const WINDOWS_MOST: usize = 64;
/// How many parts of a game's frame are kept, which is more than an app's
/// window is drawn in.
const PARTS_MOST: usize = 256;
/// How many buttons a notification has.
const BUTTONS_MOST: usize = 4;

/// A question for the person, which the developer answers for them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    /// Its number, which the answer names.
    pub number: u64,
    /// The permission's name, as in the manifest.
    pub permission: String,
    /// Why, in the app's words.
    pub reason: String,
}

/// What a program wants done outside of it.
#[derive(Clone, Debug, PartialEq)]
pub enum Errand {
    /// The person copied this in it.
    Copy(Offer),
    /// It has this address opened.
    Open(String),
    /// It has a test written into the project, which begins after `step` of
    /// what is written down in `file`.
    Test {
        /// The file.
        file: PathBuf,
        /// The step.
        step: u64,
    },
    /// The person asked for the code that makes an element of it.
    Edit {
        /// The file, as the compiler names it.
        file: PathBuf,
        /// The line, from 1.
        line: u32,
        /// The column, from 1.
        column: u32,
    },
    /// The person asked for what an element of it is in.
    CopyPath(String),
    /// There is no element where the person asked for one.
    NoElement,
}

/// What a program shows.
#[derive(Debug, Default)]
pub struct Scene {
    /// Its picture.
    pub picture: Picture,
    /// The title of its first window.
    pub title: String,
    /// The size that window asks for, in points.
    pub size: Option<Size>,
    /// What the pointer looks like over the picture.
    pub cursor: Option<Cursor>,
    /// The field that takes what is typed.
    pub field: Option<Field>,
    /// Its windows, the front one last.
    pub windows: Vec<Placed>,
    /// Its notifications, the newest last.
    pub notices: Vec<Notice>,
    /// The permission it asks for.
    pub question: Option<Question>,
    /// The game that it shows, as it is.
    pub game: Option<Game>,
    /// What the screen reader says of its windows, while that is wanted.
    reading: Reading,
}

impl Scene {
    /// Puts what changed of the picture into it.
    pub fn paint(&mut self, painted: &Painted) {
        self.picture.put(painted);
    }

    /// Keeps what `said` says of what shows, and gives what is to be done
    /// for it.
    pub fn hear(&mut self, said: Say) -> Option<Errand> {
        match said {
            Say::News(news) => return self.news(news),
            Say::Notice(notice) => self.notify(notice),
            Say::NoticeGone(id) => self.notices.retain(|notice| notice.id != id),
            Say::Asks { question, permission, reason } => {
                self.question = Some(Question {
                    number: question,
                    permission: cut(&permission),
                    reason: cut(&reason),
                });
            }
            Say::Game(game) => {
                self.game = game.map(|mut game| {
                    game.parts.truncate(PARTS_MOST);
                    game.seed = game.seed.map(|seed| cut(&seed));
                    *game
                });
            }
            Say::Made { file, line, column } => return Some(Errand::Edit { file, line, column }),
            Say::Path(path) => return Some(Errand::CopyPath(path)),
            Say::NoElement => return Some(Errand::NoElement),
            // They are about the program, and not of what it shows.
            Say::Saved { .. }
            | Say::NotSaved(_)
            | Say::Played { .. }
            | Say::Past { .. }
            | Say::PastEnd
            | Say::Test { .. } => {}
        }
        None
    }

    /// What was drawn again for the frame of the game that shows, in the
    /// pixels of the picture.
    pub fn game_parts(&self) -> Vec<Rect> {
        let Some(game) = &self.game else { return Vec::new() };
        let Some(shown) = self.windows.iter().find(|shown| shown.window == game.window) else {
            return Vec::new();
        };
        let place = |part: &Rect| {
            let along = |from: i32, by: u32| from.checked_add_unsigned(by)?.try_into().ok();
            let (x, y) = (along(shown.area.x, part.x)?, along(shown.area.y, part.y)?);
            Some(Rect { x, y, ..*part })
        };
        game.parts.iter().filter_map(place).collect()
    }

    /// What the screen reader says of the windows that show.
    pub fn lines(&self) -> Vec<Line> {
        self.reading.lines(|id| self.windows.iter().any(|shown| shown.window == id))
    }

    fn news(&mut self, news: News) -> Option<Errand> {
        match news {
            News::Main { title, size, .. } => {
                (self.title, self.size) = (cut(&title), Some(size));
            }
            News::Empty => self.windows.clear(),
            News::Cursor(cursor) => self.cursor = Some(cursor),
            News::Field(field) => self.field = field,
            News::Windows(mut windows) => {
                windows.drain(..windows.len().saturating_sub(WINDOWS_MOST));
                self.windows = windows;
            }
            News::Copied(offer) => return Some(Errand::Copy(offer)),
            News::Link(address) => return Some(Errand::Open(address)),
            News::Tree { window, update } => self.reading.hear(window, update),
            News::Minimized(_) => {}
        }
        None
    }

    fn notify(&mut self, notice: Notice) {
        if notice.id.len() > ID_MOST {
            return;
        }
        let notice = Notice {
            id: notice.id,
            title: cut(&notice.title),
            body: cut(&notice.body),
            buttons: notice.buttons.iter().take(BUTTONS_MOST).map(|words| cut(words)).collect(),
        };
        self.notices.retain(|shown| shown.id != notice.id);
        if self.notices.len() == NOTICES_MOST {
            self.notices.remove(0);
        }
        self.notices.push(notice);
    }
}

/// `text` as one line that has an end and nothing that is not seen.
pub fn cut(text: &str) -> String {
    let shown = text.chars().map(|one| if one.is_whitespace() { ' ' } else { one });
    shown.filter(|one| !one.is_control()).take(LINE_MOST).collect()
}

#[cfg(test)]
mod tests {
    use dukui_platform::{Area, WindowId};

    use super::*;

    fn notice(id: usize, title: &str) -> Say {
        let buttons = vec!["Yes".to_owned(); 2 * BUTTONS_MOST];
        Say::Notice(Notice { id: id.to_string(), title: title.into(), body: "x".into(), buttons })
    }

    #[test]
    fn a_later_notification_takes_the_place_of_the_one_with_its_id() {
        let mut scene = Scene::default();
        for (id, title) in [(1, "one"), (2, "two"), (1, "one\nagain")] {
            assert_eq!(scene.hear(notice(id, title)), None);
        }
        let titles: Vec<&str> = scene.notices.iter().map(|one| one.title.as_str()).collect();
        assert_eq!(titles, ["two", "one again"]);
        assert_eq!(scene.notices[0].buttons.len(), BUTTONS_MOST);
        scene.hear(Say::NoticeGone("2".into()));
        assert_eq!(scene.notices.len(), 1);
    }

    #[test]
    fn an_app_that_never_stops_notifying_shows_the_newest() {
        let mut scene = Scene::default();
        for id in 0..2 * NOTICES_MOST {
            scene.hear(notice(id, &"\u{7}long".repeat(LINE_MOST)));
        }
        assert_eq!(scene.notices.len(), NOTICES_MOST);
        assert_eq!(scene.notices.last().unwrap().id, (2 * NOTICES_MOST - 1).to_string());
        let title = &scene.notices[0].title;
        assert!(title.starts_with("longlong") && title.chars().count() == LINE_MOST, "{title}");
        let last = scene.notices.last().cloned();
        let id = "x".repeat(ID_MOST + 1);
        scene.hear(Say::Notice(Notice { id, ..Notice::default() }));
        assert_eq!(scene.notices.last().cloned(), last, "one with such an ID is passed over");
    }

    #[test]
    fn of_windows_without_end_the_front_ones_are_kept() {
        let mut scene = Scene::default();
        let area = Area { x: 0, y: 0, width: 1, height: 1 };
        let windows = (0..2 * WINDOWS_MOST as u32).map(WindowId);
        let placed =
            |window| Placed { window, parent: None, title: String::new(), area, keyboard: false };
        scene.hear(Say::News(News::Windows(windows.map(placed).collect())));
        assert_eq!(scene.windows.len(), WINDOWS_MOST);
        assert_eq!(scene.windows.last().unwrap().window, WindowId(2 * WINDOWS_MOST as u32 - 1));
    }

    #[test]
    fn what_is_to_be_done_outside_the_app_is_given_to_its_window() {
        let mut scene = Scene::default();
        let address = "https://example.org".to_owned();
        let done = scene.hear(Say::News(News::Link(address.clone())));
        assert_eq!(done, Some(Errand::Open(address)));
        let done = scene.hear(Say::News(News::Copied(Offer::default())));
        assert_eq!(done, Some(Errand::Copy(Offer::default())));
    }
}
