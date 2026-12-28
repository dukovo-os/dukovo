// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Files that were dropped with the other button: the person is asked what
//! becomes of them, in a menu where they were dropped.

use dukui::{Text, t};
use file_work::plan::Act;

use crate::drag::{Dragged, Held, Target, on_drop};
use crate::menus::{Around, Does, Menu, Part};
use crate::paste::Paste;

/// Files that wait in a folder for what the person chooses.
#[derive(Clone, Debug, PartialEq)]
pub struct Asking {
    paste: Paste,
    /// The same as this program's own drag has them, if it is one.
    dragged: Option<Dragged>,
}

impl Asking {
    /// Asks about `paste`, whose files were dropped. `last` is what this
    /// program dragged last: more is known of its files than of another
    /// one's.
    #[must_use]
    pub fn of(paste: Paste, last: Option<&Dragged>) -> Asking {
        let dragged = last.filter(|dragged| dragged.paths() == paste.paths).cloned();
        Asking { paste, dragged }
    }

    /// The menu, with what cannot be done and why.
    #[must_use]
    pub fn menu(&self, around: &Around<'_>) -> Menu {
        let mut menu = around.dropped();
        for part in &mut menu.parts {
            if let Part::Line(line) = part {
                line.refusal = self.refusal(&line.does, around);
            }
        }
        menu
    }

    fn refusal(&self, does: &Does, around: &Around<'_>) -> Option<Text> {
        let dragged = self.dragged.as_ref()?;
        let held = match does {
            Does::DropCopy => Held { ctrl: true, ..Held::default() },
            Does::DropMove => Held { shift: true, ..Held::default() },
            Does::DropLink => Held { ctrl: true, shift: true, ..Held::default() },
            _ => return None,
        };
        let why = on_drop(dragged, Target::Folder(&self.paste.into), held, around.places).err()?;
        Some(why.unwrap_or_else(|| t!("file-kit-drop-is-there")))
    }

    /// What is to be done now that the person chose `does`: nothing if they
    /// think better of it.
    #[must_use]
    pub fn chosen(self, does: &Does) -> Option<Paste> {
        let act = match does {
            Does::DropCopy => Act::Copy,
            Does::DropMove => Act::Move,
            Does::DropLink => Act::Link,
            _ => return None,
        };
        Some(Paste { act, ..self.paste })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::places::{Places, Where};
    use crate::scratch::said;
    use crate::settings::Files;
    use crate::views;

    /// What is asked where `paths`, which this program drags, are dropped on
    /// the folder `into`.
    fn asked(paths: &[&str], into: &str, may_leave: bool) -> Asking {
        let paths: Vec<String> = paths.iter().map(|path| (*path).to_owned()).collect();
        let places = Places::new("/users/dana");
        let dragged = Dragged::new(paths.clone(), may_leave, &places);
        Asking::of(
            Paste { into: into.into(), act: Act::Copy, paths, cut: false, own: true },
            Some(&dragged),
        )
    }

    /// The lines of its menu, with why each cannot be done.
    fn lines(asking: &Asking) -> Vec<(Does, Option<String>)> {
        let places = Places::new("/users/dana");
        let at = Where::Folder("/users/dana".into());
        let view = views::first(&at, &Files::default(), &places);
        let menu = asking.menu(&Around::new(&places, &at, &view));
        menu.lines().map(|line| (line.does.clone(), line.refusal.as_ref().map(said))).collect()
    }

    #[test]
    fn the_menu_has_what_can_be_done_and_why_the_rest_cannot() {
        let all = [Does::DropCopy, Does::DropMove, Does::DropLink, Does::NeverMind];
        let elsewhere = lines(&asked(&["/users/dana/a"], "/users/dana/work", true));
        assert_eq!(elsewhere, all.clone().map(|does| (does, None)));
        let there = lines(&asked(&["/users/dana/a"], "/users/dana", true));
        assert_eq!(there[1].1.as_deref(), Some("It is in this folder already"));
        assert_eq!((&there[0].1, &there[2].1), (&None, &None));
        let into_itself = lines(&asked(&["/users/dana/work"], "/users/dana/work", true));
        let why = into_itself.iter().map(|(_, why)| why.is_some()).collect::<Vec<_>>();
        assert_eq!(why, [true, true, false, false]);
    }

    #[test]
    fn of_another_program_s_files_nothing_is_refused_before_docd_looks() {
        let paste = Paste {
            into: "/users/dana".into(),
            act: Act::Move,
            paths: vec!["/users/dana/a".into()],
            cut: false,
            own: false,
        };
        let places = Places::new("/users/dana");
        let last = Dragged::new(vec!["/users/dana/b".into()], true, &places);
        let asking = Asking::of(paste, Some(&last));
        assert!(lines(&asking).iter().all(|(_, why)| why.is_none()));
    }

    #[test]
    fn what_is_chosen_is_done_and_never_mind_does_nothing() {
        let asking = asked(&["/users/dana/a"], "/users/dana/work", true);
        for (does, act) in
            [(Does::DropCopy, Act::Copy), (Does::DropMove, Act::Move), (Does::DropLink, Act::Link)]
        {
            assert_eq!(asking.clone().chosen(&does).map(|paste| paste.act), Some(act));
        }
        assert_eq!(asking.chosen(&Does::NeverMind), None);
    }
}
