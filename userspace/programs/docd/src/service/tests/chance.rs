// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Programs that ask anything at any time, jobs that say anything a job
//! says, and what holds whatever they do.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use file_work::allow::Refused;
use file_work::ask::{Answer, Ask, Hello, Say, Saying, VERSION};
use file_work::plan::{Act, Item, Word};
use file_work::said::{Answer as Choices, Choice, Ended, How, Left, Limits, Report, Why};

use super::{Does, Heard, ONE, TWO, World, ended, made};
use crate::desk::Conn;
use crate::who::Who;

/// Numbers by chance, the same for the same seed.
struct Chance(u64);

impl Chance {
    fn of(&mut self, below: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % below
    }

    fn one<T: Clone>(&mut self, of: &[T]) -> T {
        of[self.of(of.len() as u64) as usize].clone()
    }
}

/// A job that is played.
#[derive(Debug, Default)]
struct Played {
    is_undo: bool,
    disk: Option<&'static str>,
    halted: bool,
    holds: bool,
    stops: bool,
    /// Since when it runs beside another on its disk.
    beside: Option<Duration>,
}

struct Play {
    world: World,
    chance: Chance,
    jobs: BTreeMap<u64, Played>,
    asking: Option<u64>,
    /// The requests that are owed an end.
    owed: BTreeSet<(Conn, u32)>,
    id: u32,
}

impl Play {
    fn new(seed: u64) -> Play {
        Play {
            world: World::new(),
            chance: Chance(seed | 1),
            jobs: BTreeMap::new(),
            asking: None,
            owed: BTreeSet::new(),
            id: 0,
        }
    }

    /// Does what the service wanted done, and checks what it may want.
    fn follow(&mut self) {
        for does in self.world.does() {
            match does {
                Does::Start { job, order } => {
                    let is_undo = order.plan.act == Act::Undo && !order.plan.clearing;
                    assert!(!is_undo || self.jobs.values().all(|job| !job.is_undo), "two undos");
                    self.jobs.insert(job, Played { is_undo, ..Played::default() });
                }
                Does::Allow { job, .. } => {
                    assert_eq!(self.asking.replace(job), None, "two prompts");
                }
                Does::Cancel { job } => assert_eq!(self.asking.take(), Some(job)),
                Does::Tell { job, word } => {
                    // A word may come after the job ended.
                    let Some(played) = self.jobs.get_mut(&job) else { continue };
                    match word {
                        Word::Pause => played.holds = !played.halted,
                        Word::Go if played.halted => {
                            played.halted = false;
                            self.world.says(job, Report::Going);
                        }
                        Word::Go => played.holds = false,
                        Word::Answer(_) => {
                            assert!(played.halted);
                            played.halted = false;
                            self.world.says(job, Report::Going);
                        }
                        Word::Stop => played.stops = true,
                        _ => {}
                    }
                }
                _ => {}
            }
        }
        for (request, answers) in std::mem::take(&mut self.world.answers) {
            for answer in answers {
                if matches!(answer, Answer::Ended(_) | Answer::Refused(_)) {
                    assert!(self.owed.remove(&request), "{request:?} ended twice: {answer:?}");
                }
            }
        }
        if !self.world.does.is_empty() || !self.world.answers.is_empty() {
            self.follow();
        }
    }

    fn asks(&mut self) {
        let conn = self.chance.one(&[ONE, TWO]);
        self.id += 1;
        let job = self.chance.of(self.id.into()) + 1;
        let say = |say| Ask::Say(Say { job, say });
        let ask = match self.chance.of(20) {
            0..5 => {
                let act = self.chance.one(&[Act::Trash, Act::Delete]);
                self.owed.insert((conn, self.id));
                return self.world.asks(conn, self.id, work(act));
            }
            5 | 6 => Ask::Undo { act: self.last(true) },
            7 | 8 => Ask::Redo { act: self.last(false) },
            9 => Ask::Empty { drive: None },
            10 => say(Saying::Pause),
            11..14 => say(Saying::Go),
            14 => say(Saying::Stop),
            15 => say(Saying::First),
            16 => {
                let others = Choice::KeepBoth;
                say(Saying::Answer(Choices {
                    rows: Vec::new(),
                    unchosen: Vec::new(),
                    others,
                    leave_same: false,
                }))
            }
            17 => say(Saying::Again { administrator: self.chance.of(2) == 0 }),
            18 => say(Saying::Seen),
            _ => {
                if self.chance.of(4) > 0 {
                    return;
                }
                self.world.hears(Heard::Left { conn });
                self.owed.retain(|(whose, _)| *whose != conn);
                self.world.hears(Heard::Connected { conn, who: Who::Person(1) });
                return self
                    .world
                    .hears(Heard::Greeted { conn, hello: Hello { version: VERSION } });
            }
        };
        self.owed.insert((conn, self.id));
        self.world.asks(conn, self.id, ask);
        // What is said to a job is answered at once.
        if self.world.answers.get(&(conn, self.id)).is_some_and(|said| said.contains(&Answer::Ok)) {
            self.owed.remove(&(conn, self.id));
        }
    }

    /// The act that can be undone, or done again.
    fn last(&self, undo: bool) -> u64 {
        let back = self.world.service.history.back();
        let last = if undo { back.undo } else { back.redo };
        last.map_or(0, |doing| doing.id)
    }

    fn a_job_says(&mut self) {
        let Some((&job, played)) = self.jobs.iter_mut().nth(self.chance.of(4) as usize) else {
            return;
        };
        let path = || "/b".to_owned();
        if self.chance.of(25) == 0 {
            self.jobs.remove(&job);
            return self.world.hears(Heard::Over { job });
        }
        if !played.stops && (played.halted || played.holds) {
            return;
        }
        if played.stops || self.chance.of(6) == 0 {
            let how = if played.stops { How::Stopped } else { How::Done };
            let left = self.chance.of(4) / 3;
            if left > 0 {
                let left = Left { path: path(), to: None, why: Why::Denied, entry: None };
                self.world.says(job, Report::Left(vec![left]));
            }
            if played.is_undo && (left > 0 || played.stops) {
                self.world.says(job, Report::Rest(vec![made("/rest")]));
            }
            self.jobs.remove(&job);
            self.world.says(job, Report::Ended(Ended { how, ..ended(left) }));
            return self.world.hears(Heard::Over { job });
        }
        let Some(_) = played.disk else {
            let disk = self.chance.one(&["sda", "sdb"]);
            played.disk = Some(disk);
            return self.world.on(job, disk);
        };
        let report = match self.chance.of(8) {
            0 => Report::Before(Limits { room: Some((2, 1)), ..Limits::default() }),
            1 => Report::Clashes { rows: Vec::new(), more: false },
            2 => Report::Held { why: Why::Full, path: path(), by_itself: false },
            _ => return self.world.says(job, Report::Steps(vec![made("/b")])),
        };
        played.halted = true;
        self.world.says(job, report);
    }

    fn allows(&mut self) {
        let Some(job) = self.asking.take() else { return };
        if self.chance.of(3) == 0 {
            let allowed = Err(Refused::Canceled);
            return self.world.hears(Heard::Allowed { job, allowed });
        }
        self.jobs.insert(job, Played::default());
        self.world.hears(Heard::Allowed { job, allowed: Ok(()) });
    }

    /// Two jobs share a disk for no longer than a moment.
    fn check_turns(&mut self) {
        let mut on: BTreeMap<&str, u64> = BTreeMap::new();
        let runs = |played: &&mut Played| !played.halted && !played.holds && !played.stops;
        for played in self.jobs.values_mut().filter(runs) {
            *on.entry(played.disk.unwrap_or_default()).or_default() += 1;
        }
        let tick = self.world.tick;
        for played in self.jobs.values_mut() {
            let shares = runs(&played) && played.disk.is_some_and(|disk| on[disk] > 1);
            if !shares {
                played.beside = None;
            } else {
                let since = *played.beside.get_or_insert(tick);
                assert!(tick - since < Duration::from_secs(4), "{:?}", self.jobs);
            }
        }
    }

    fn step(&mut self) {
        match self.chance.of(10) {
            0..3 => self.asks(),
            3..7 => self.a_job_says(),
            7 => self.allows(),
            _ => {
                let time = Duration::from_millis(self.chance.of(1_500));
                self.world.pass(time);
            }
        }
        self.follow();
        self.world.hears(Heard::Ticked);
        self.follow();
        self.check_turns();
    }

    /// Has all come to an end, as a person would who answers everything.
    fn finish(&mut self) {
        for _ in 0..10_000 {
            if self.world.service.jobs.iter().all(|job| !job.is_open()) {
                break;
            }
            for (job, say) in self.wishes() {
                self.world.says_to(job, say);
                self.follow();
            }
            self.a_job_says();
            self.allows();
            self.follow();
            self.world.pass(Duration::from_millis(100));
            self.follow();
        }
        for row in self.world.rows() {
            self.world.says_to(row.doing.id, Saying::Seen);
            self.follow();
        }
    }

    fn wishes(&self) -> Vec<(u64, Saying)> {
        let others = Choice::KeepBoth;
        let answer = Choices { rows: Vec::new(), unchosen: Vec::new(), others, leave_same: false };
        let jobs = self.world.service.jobs.iter().filter(|job| job.halted.is_some() || job.paused);
        let wish = |job: &crate::jobs::Job| match job.halted {
            Some(crate::jobs::Halted::Clashes) => Saying::Answer(answer.clone()),
            _ => Saying::Go,
        };
        jobs.map(|job| (job.doing.id, wish(job))).collect()
    }
}

fn work(act: Act) -> Ask {
    let items = file_work::ask::Items { items: vec![Item::new("/a")], more: false };
    Ask::Do(file_work::ask::Work { act, items, check: false, ledger: None, client: None })
}

#[test]
fn every_request_comes_to_one_end() {
    let seeds = std::env::var("DOCD_SEEDS").ok().and_then(|seeds| seeds.parse().ok());
    for seed in 1..seeds.unwrap_or(300) {
        let mut play = Play::new(u64::wrapping_mul(seed, 0x9e37_79b9_7f4a_7c15));
        for _ in 0..200 {
            play.step();
        }
        // Each is seen first, so that what was cut off is over too.
        for _ in 0..4 {
            play.finish();
        }
        assert_eq!(play.owed, BTreeSet::new(), "seed {seed}");
        let jobs: Vec<_> = play.world.service.jobs.iter().collect();
        assert!(jobs.is_empty(), "seed {seed}: {jobs:?}");
        assert!(play.world.records.is_empty(), "seed {seed}");
        assert!(play.jobs.is_empty() && play.asking.is_none(), "seed {seed}");
    }
}
