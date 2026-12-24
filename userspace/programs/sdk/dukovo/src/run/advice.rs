// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! From the news of a run to the advice on the app's permissions
//! ([`crate::advice`]).
//!
//! The machine says each thing the app was refused when it first happens,
//! and with the app's end how often each came and which permissions the
//! app used. What it says crosses the network and is in part the app's own
//! words, so it is cut to a length and shown without control characters.

use std::path::{Path, PathBuf};

use dkv::develop::{News, Refused};

use crate::advice::{Advice, RUNS_KEPT, Refusal, Run, WORDS_MOST};
use crate::permissions::Asked;
use crate::run::frames;
use crate::say::printable;

/// The most different refusals a run is told of: as many as the machine
/// says of one.
const REFUSALS_MOST: usize = 64;

/// The most permissions a run is told it used: there are fewer.
const USED_MOST: usize = 128;

/// What one run has shown so far.
#[derive(Debug)]
pub struct Seen {
    /// The program, whose lines the refusals are at.
    program: PathBuf,
    /// What the runs before showed.
    before: Advice,
    /// The permissions the app asks for.
    asked: Vec<String>,
    /// What this run was refused, in the order it was said.
    refusals: Vec<Refusal>,
    /// For each refusal in the news its place in `refusals`, as their
    /// counts come in the order they were said; none for one that is no
    /// finding.
    said: Vec<Option<usize>>,
    /// What this run used, once it has ended.
    used: Option<Vec<String>>,
}

impl Seen {
    /// Nothing yet of a run of `program`, which asks for the permissions
    /// `asked`, after the runs `before` showed.
    #[must_use]
    pub fn new(program: &Path, asked: &[Asked], before: Advice) -> Seen {
        Seen {
            program: program.to_path_buf(),
            before,
            asked: asked.iter().map(|one| one.name.clone()).collect(),
            refusals: Vec::new(),
            said: Vec::new(),
            used: None,
        }
    }

    /// Takes in a line of news. Gives what it says the app was refused, if
    /// that is a finding and the first word of it.
    pub fn hear(&mut self, news: &News) -> Option<&Refusal> {
        match news {
            News::Refused(refused) => self.refused(refused),
            News::Ended { refused, used, .. } => {
                for (at, &count) in self.said.iter().zip(refused) {
                    if let Some(at) = at {
                        self.refusals[*at].count = count.max(1);
                    }
                }
                let used = used.iter().take(USED_MOST);
                self.used = Some(used.map(|name| printable(name, WORDS_MOST)).collect());
                None
            }
            _ => None,
        }
    }

    /// Takes in a refusal. One that no permission would have allowed is no
    /// finding, and neither is one by a person: the app asked, and has to
    /// do without.
    fn refused(&mut self, refused: &Refused) -> Option<&Refusal> {
        if self.said.len() >= REFUSALS_MOST {
            return None;
        }
        let Some(permission) = refused.permission.as_deref().filter(|_| !refused.asked) else {
            self.said.push(None);
            return None;
        };
        self.said.push(Some(self.refusals.len()));
        self.refusals.push(Refusal {
            permission: printable(permission, WORDS_MOST),
            words: printable(&refused.what, WORDS_MOST),
            count: 1,
            place: frames::own(&self.program, &refused.frames).into_iter().next(),
        });
        self.refusals.last()
    }

    /// What the runs, this one with them, have shown: the last
    /// [`RUNS_KEPT`] of them. A run that did not say what it used, as one
    /// whose machine went away, is not one of them.
    #[must_use]
    pub fn end(self) -> Advice {
        let mut runs = self.before.runs;
        let asked = self.asked;
        runs.extend(self.used.map(|used| Run { asked, used }));
        runs.drain(..runs.len().saturating_sub(RUNS_KEPT));
        Advice { refusals: self.refusals, runs }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refused(permission: Option<&str>, what: &str, asked: bool) -> News {
        let permission = permission.map(String::from);
        News::Refused(Refused { permission, what: what.into(), asked, frames: vec![0x1234] })
    }

    fn ended(refused: &[u32], used: &[&str]) -> News {
        News::Ended {
            code: 0,
            why: None,
            frames: Vec::new(),
            refused: refused.to_vec(),
            used: used.iter().map(ToString::to_string).collect(),
        }
    }

    fn seen(before: Advice) -> Seen {
        let display = Asked { name: "display".into(), why: None, takes: Vec::new() };
        Seen::new(Path::new(""), &[display], before)
    }

    #[test]
    fn a_run_gives_its_findings_with_how_often_each_came() {
        let mut seen = seen(Advice::default());
        let connect = "connect to sync.example.org, port 443";
        let first = seen.hear(&refused(Some("network.outbound"), connect, false)).cloned();
        assert_eq!(first.unwrap().words, connect);
        // A person said no to this, and no permission allows that.
        assert_eq!(seen.hear(&refused(Some("files.folder"), "read ~/pictures", true)), None);
        assert_eq!(seen.hear(&refused(None, "trace a process", false)), None);
        seen.hear(&refused(Some("notifications"), "1 notification not shown", false));
        assert_eq!(seen.hear(&ended(&[3, 9, 9, 2], &["display"])), None);
        let advice = seen.end();
        let said: Vec<(&str, u32)> =
            advice.refusals.iter().map(|r| (r.permission.as_str(), r.count)).collect();
        assert_eq!(said, [("network.outbound", 3), ("notifications", 2)]);
        let display = || vec!["display".to_string()];
        assert_eq!(advice.runs, [Run { asked: display(), used: display() }]);
    }

    #[test]
    fn the_last_five_runs_are_kept_and_only_the_refusals_of_the_last() {
        let mut advice = Advice::default();
        for n in 0..RUNS_KEPT + 2 {
            let mut seen = seen(advice);
            let run = format!("run {n}");
            seen.hear(&refused(Some("notifications"), &run, false));
            seen.hear(&ended(&[1], &[&run]));
            advice = seen.end();
        }
        assert_eq!(advice.runs.len(), RUNS_KEPT);
        assert_eq!(advice.runs[0].used, ["run 2"]);
        assert_eq!(advice.refusals.len(), 1);
        assert_eq!(advice.refusals[0].words, format!("run {}", RUNS_KEPT + 1));
    }

    #[test]
    fn a_run_that_did_not_say_what_it_used_is_no_run_without_use() {
        let before = Advice { refusals: Vec::new(), runs: vec![Run::default()] };
        let mut seen = seen(before.clone());
        seen.hear(&News::Out { text: "hello".into() });
        assert_eq!(seen.end(), before);
    }

    #[test]
    fn news_past_its_bounds_is_cut_and_shows_no_control_character() {
        let mut seen = seen(Advice::default());
        for n in 0..3 * REFUSALS_MOST {
            let what = format!("{n}\u{1b}[2J{}", "a".repeat(WORDS_MOST));
            seen.hear(&refused(Some("network.outbound"), &what, false));
        }
        let names = vec!["a\u{7}"; 2 * USED_MOST];
        // More counts than refusals, and fewer.
        seen.hear(&ended(&[7; 1000], &names));
        seen.hear(&ended(&[8], &names));
        let advice = seen.end();
        assert_eq!(advice.refusals.len(), REFUSALS_MOST);
        assert!(advice.refusals[0].words.starts_with("0 [2J"));
        assert_eq!(advice.refusals[0].words.chars().count(), WORDS_MOST);
        assert_eq!((advice.refusals[0].count, advice.refusals[1].count), (8, 7));
        assert_eq!((advice.runs[0].used.len(), advice.runs[0].used[0].as_str()), (USED_MOST, "a "));
    }
}
