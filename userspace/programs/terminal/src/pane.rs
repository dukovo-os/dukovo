// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The terminal in a place of an app's window (ADR 1476).
//!
//! The window server has `terminal --pane` started for an app, as the person
//! and outside the app's sandbox, and lays its window into the app's. It is
//! the only one that speaks with the terminal here, over
//! `dukovo_pane_terminal_v1`: what it sends of the app's is the folder, the
//! lines for the prompt and the app's name. The terminal opens the folder
//! itself ([`folder`]), and a line goes the way that each one does
//! ([`crate::lines`]). What it says back is what became of a line and that a
//! command ended.

use std::cell::{Cell, RefCell};
use std::os::fd::AsFd;
use std::rc::Rc;
use std::time::{Duration, Instant};

use laid_line::Line;
use sysapi::dir::{self, Dir};
use window_protocols::client::{NotSent, PaneTerminal};
use window_protocols::terminal_pane::Answer;

use crate::lines::Laid;
use crate::tab::Tab;

/// How long the window server has to say which folder the terminal opens in.
/// It knows of the terminal a moment after that runs. One that somebody else
/// started is told nothing.
const TOLD_WITHIN: Duration = Duration::from_secs(5);

/// The pane that the terminal was started for, until its window lies in it no
/// more.
#[derive(Debug)]
pub struct Pane {
    /// Until when the folder has to be known; none once it is.
    pub until: Option<Instant>,
    /// What became of the lines, by their numbers, where the window server
    /// has not heard it yet.
    answers: Rc<RefCell<Vec<(u32, Answer)>>>,
    /// Whether a command ended in a tab since it heard of one.
    ended: Rc<Cell<bool>>,
}

impl Pane {
    /// The pane of a terminal that was started at `now`.
    pub fn new(now: Instant) -> Pane {
        Pane { until: Some(now + TOLD_WITHIN), answers: Rc::default(), ended: Rc::default() }
    }

    /// `tab` is one of its: the app hears that commands end there.
    pub fn has(&self, tab: &mut Tab) {
        let ended = self.ended.clone();
        tab.on_command_ended(move || ended.set(true));
    }

    /// Has the line `line` of the app `from` put at the prompt of `tab`. What
    /// becomes of it is told by `number`.
    pub fn lay(&self, tab: &mut Tab, number: u32, line: &str, from: &str) {
        let answers = self.answers.clone();
        let answer = move |answer| answers.borrow_mut().push((number, answer));
        match Line::new(line) {
            Ok(line) => tab.lay(&line, from, move |laid| {
                answer(match laid {
                    Laid::There => Answer::There,
                    Laid::Busy => Answer::Busy,
                    Laid::NotThisLine => Answer::NotThisLine,
                    Laid::NotThisShell => Answer::NotThisShell,
                });
            }),
            Err(_) => answer(Answer::NotThisLine),
        }
    }

    /// Tells the window server over `to` what it has not heard.
    ///
    /// # Errors
    ///
    /// When it is gone.
    pub fn tell(&self, to: &PaneTerminal) -> Result<(), NotSent> {
        for (number, answer) in self.answers.take() {
            to.laid(number, answer)?;
        }
        if self.ended.take() { to.command_ended() } else { Ok(()) }
    }
}

/// The folder at `path`, where that is the one that the app has open as
/// `named`. The path is followed from the top through folders alone: a link
/// on the way could lead elsewhere by the time the shell starts, and the
/// prompt would show another place than the app says. Nor is a path taken
/// that shows other than it is.
pub fn folder(path: &str, named: impl AsFd) -> Option<Dir> {
    if !path.starts_with('/') || laid_line::hides_characters(path) {
        return None;
    }
    let mut folder = Dir::open("/").ok()?;
    for name in path.split('/').filter(|name| !name.is_empty()) {
        folder = folder.dir_at(name).ok()?;
    }
    dir::same(&folder.stat().ok()?, &dir::stat(named).ok()?).then_some(folder)
}

/// Whether the terminal in a pane takes `text`, which the person dropped on
/// it. What they dragged is often of the app, which drew what they saw of it:
/// nothing in the text may run, or act as a key, before they read it.
pub fn takes_drop(text: &str) -> bool {
    !text.contains(char::is_control)
}

#[cfg(test)]
mod tests {
    use std::fs::{self, File};
    use std::io::Write as _;
    use std::os::unix::net::UnixStream;

    use laid_line::ToTerminal;

    use super::*;
    use crate::lines::ShellLines;
    use crate::tab::tests::tab;

    #[test]
    fn a_folder_is_taken_where_path_and_descriptor_are_one_and_no_link_is_on_the_way() {
        let base = std::env::temp_dir().canonicalize().unwrap();
        let base = base.join(format!("terminal-pane-{}", std::process::id()));
        fs::create_dir_all(base.join("work/draw")).unwrap();
        fs::create_dir_all(base.join("turned\u{202e}")).unwrap();
        fs::write(base.join("work/file"), "").unwrap();
        std::os::unix::fs::symlink(base.join("work"), base.join("link")).unwrap();
        let taken = |path: &str, named: &str| {
            let named = File::open(base.join(named)).unwrap();
            folder(&format!("{}/{path}", base.display()), named).is_some()
        };
        assert!(taken("work/draw", "work/draw") && taken("work/", "work"));
        // Another folder than the app has open.
        assert!(!taken("work", "work/draw"));
        assert!(!taken("link/draw", "work/draw") && !taken("link", "work"));
        assert!(!taken("work/../work", "work") && !taken("gone", "work"));
        assert!(!taken("work/file", "work/file"));
        assert!(!taken("turned\u{202e}", "turned\u{202e}"));
        assert!(folder("work", File::open(base.join("work")).unwrap()).is_none());
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn what_became_of_a_line_is_told_by_its_number() {
        let pane = Pane::new(Instant::now());
        let (mut other, _program) = tab(20, 4);
        pane.lay(&mut other, 1, "git status", "Draw");
        pane.lay(&mut other, 2, "git status\n", "Draw");
        let (lines, shell) = ShellLines::pair().unwrap();
        let mut shell = UnixStream::from(shell);
        let (mut own, _program) = tab(20, 4);
        own.set_lines(lines);
        pane.has(&mut own);
        let mut says = |own: &mut Tab, message: ToTerminal| {
            shell.write_all(&laid_line::encode(&message)).unwrap();
            own.hear_shell();
        };
        says(&mut own, ToTerminal::Waits { prompt: 1 });
        pane.lay(&mut own, 3, "git status", "Draw");
        says(&mut own, ToTerminal::Laid { number: 1 });
        let told = [(1, Answer::NotThisShell), (2, Answer::NotThisLine), (3, Answer::There)];
        assert_eq!(pane.answers.take(), told);
        assert!(!pane.ended.get());
        says(&mut own, ToTerminal::Runs);
        says(&mut own, ToTerminal::Waits { prompt: 2 });
        assert!(pane.ended.take());
    }

    #[test]
    fn a_dropped_text_that_could_run_by_itself_is_not_taken() {
        assert!(takes_drop("'/home/alex/draw/a b.png'") && takes_drop("caf\u{e9}"));
        for text in ["ls\n", "ls\r", "\u{3}", "\u{1b}[A", "a\tb", "a\u{85}b"] {
            assert!(!takes_drop(text), "{text:?}");
        }
    }
}
