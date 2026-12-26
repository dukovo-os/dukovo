// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What an app under development was refused, and which of its permissions
//! it used (ADR 1245).
//!
//! An app in its sandbox that lacks a permission sees an empty folder or
//! an error, and its developer guesses. When `bundle develop` runs an app
//! from its developer's folder and somebody listens to its news, the runner
//! has the kernel trace the app from its first system call
//! (radix-process(2)'s `trace_new`), with the flags that leave out all but
//! what matters here (radix-trace(2)): calls that were refused, with where
//! in the program they were made, and the first call to each address and
//! socket the app reaches. A thread of the runner reads the trace. It
//! turns each call into the permission it stands for ([`judge`], by the
//! [`table`] made from the sandbox's own) and into places in the program
//! ([`frames`]), and sends each thing once as `News::Refused`; how often
//! each came, and the permissions used, are in `News::Ended`, which who
//! runs the app sends ([`Developed::ended`]).
//!
//! An installed app is never followed: its run has no [`Developed`], so no
//! trace is asked for ([`followed`]), and nothing here runs. The way to
//! show notifications is the one thing that differs in the sandbox of an
//! app under development: every installed app has it, asked for or not,
//! and there it takes the permission, or nobody would hear that it is
//! missing ([`may_notify`]).
//!
//! What services refuse as they are used comes the same way, as far as
//! they can refuse. The network's refusals are the kernel's. The keyring
//! and the clipboard's watchers are not refused, as nothing is there to
//! ask; the table says why for each. Sound has no permission, and files
//! are not handed over by a portal yet.
//!
//! Only programs of Dukovo's own are followed: the trace does not see what
//! a Linux bundle's program asks (ADR 0625).
//!
//! Where to start when a refusal is not said: `rtrace -f` on the app shows
//! its calls with their errors. A call with an error that radix-trace(2)
//! does not name as a refusal never comes here.

pub(super) mod frames;
pub(super) mod judge;
pub(super) mod lookups;
mod table;

use std::collections::{BTreeSet, HashMap};
use std::fs::File;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{ErrorKind, Read};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use dkv::develop::{News, Refused};
use manifest::bundle::permissions::LIST;
use radix_abi::trace::{TRACE_BUFFER, TraceEvent, TraceFlags, TraceRecordFlags};
use radix_abi::{directory, file};

use self::frames::Program;
use self::judge::{Judge, Said};
use self::lookups::Lookups;
use super::guarded::Guarded;
use super::run::{Given, Plan};
use super::tracing::Asked;
use crate::reach::Home;
use crate::rtrace::{self, Record};

/// The most things said of one run, however many ways an app finds to be
/// refused: as many as `dukovo` keeps of one.
const SAID_MOST: usize = 64;

/// How many calls are remembered by what they said, so that a program that
/// asks for the same again and again costs a look: more than the calls an
/// app makes in a loop. Past it, they are judged anew.
const KNOWN_MOST: usize = 4096;

/// How many calls wait to be judged before the app waits for them: with the
/// kernel's own bound on those that carry a stack (TRACE_CALLERS_MAX), some
/// 30 MiB, and more than an app is refused while its program is read.
const WAITING_MOST: usize = 4096;

/// How long the runner waits, once the app has ended, for the last of what
/// it was refused to be said: it lies in the trace already, and the first
/// of it may have the program's names read.
const LAST_WORDS: Duration = Duration::from_secs(5);

/// Hears the news of an app under development, on whichever thread has it.
pub(crate) type Listener = Arc<dyn Fn(News) + Send + Sync>;

/// That a run is of an app under development, from its developer's folder;
/// a run of an installed app has none. One serves every start of a run, as
/// an app may start itself again.
pub(crate) struct Developed {
    /// Where news of the app goes; none when nobody listens, and then the
    /// app is not followed.
    news: Option<Listener>,
    heard: Arc<Mutex<Heard>>,
    /// Whether it is traced, and then not followed.
    pub(super) trace: Asked,
}

/// What was heard of a run.
#[derive(Default)]
struct Heard {
    /// The permission and the words of each thing said, in order, and how
    /// often it came.
    said: Vec<(Refused, u32)>,
    /// The permissions used, and those of which nobody can tell.
    used: BTreeSet<&'static str>,
    /// Whether the end of the run was told: nothing is said after it.
    over: bool,
}

impl Developed {
    /// A run whose news goes to `news`.
    pub(crate) fn new(news: Option<Listener>) -> Developed {
        Developed { news, heard: Arc::default(), trace: Asked::default() }
    }

    /// The same, traced as `trace` says.
    pub(crate) fn traced(self, trace: Asked) -> Developed {
        Developed { trace, ..self }
    }

    /// For `News::Ended`, once the app has: how often each thing was
    /// refused, in the order it was said, and the permissions that were
    /// used or of which nobody can tell.
    pub(crate) fn ended(&self) -> (Vec<u32>, Vec<String>) {
        let mut heard = lock(&self.heard);
        heard.over = true;
        let counts = heard.said.iter().map(|(_, count)| *count).collect();
        (counts, heard.used.iter().map(|name| (*name).to_string()).collect())
    }

    /// A start of an app that was `given` this was not followed to its end,
    /// or not at all, as a Linux bundle's never is: nobody can tell which
    /// of its permissions it used.
    pub(crate) fn not_followed(&self, given: &Given) {
        lock(&self.heard).cannot_tell(&given.names);
    }
}

/// What was heard, whoever panicked with it.
fn lock(heard: &Mutex<Heard>) -> MutexGuard<'_, Heard> {
    heard.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Heard {
    /// Counts `refused`, and says it to `news` if it is the first of it:
    /// its place among the things said. None past [`SAID_MOST`], and once
    /// the run is over. The news is given on with this locked, as a start of
    /// the app that is heard late and the next one say theirs in the order
    /// their counts have.
    fn refused(&mut self, refused: Refused, news: &Listener) -> Option<usize> {
        let same = |(said, _): &(Refused, u32)| {
            said.permission == refused.permission && said.what == refused.what
        };
        if let Some(at) = self.said.iter().position(same) {
            self.again(at);
            return Some(at);
        }
        if self.over || self.said.len() >= SAID_MOST {
            return None;
        }
        self.said.push((refused.clone(), 1));
        // Nobody listens any more: the app runs on all the same.
        news(News::Refused(refused));
        Some(self.said.len() - 1)
    }

    /// The thing said at `at` came again.
    fn again(&mut self, at: usize) {
        let count = &mut self.said[at].1;
        *count = count.saturating_add(1);
    }

    /// Nobody can tell whether the permissions `names` were used, so they
    /// count as used.
    fn cannot_tell(&mut self, names: &[String]) {
        let listed = LIST.iter().map(|permission| permission.name);
        self.used.extend(listed.filter(|name| names.iter().any(|given| given == name)));
    }
}

/// How an app whose run has `developed` is traced: not at all when it is
/// installed, or when nobody listens.
#[cfg_attr(not(target_os = "radix"), allow(dead_code))]
pub(crate) fn followed(developed: Option<&Developed>) -> Option<TraceFlags> {
    developed?.news.as_ref()?;
    let flags = [
        TraceFlags::CHILDREN,
        TraceFlags::DATA,
        TraceFlags::REFUSED,
        TraceFlags::REACHED,
        TraceFlags::CALLER,
    ];
    Some(flags.into_iter().fold(TraceFlags::NONE, TraceFlags::union))
}

/// Whether the sandbox of an app that was `given` this has the way to show
/// notifications. notifyd takes them from any app, so an app under
/// development that does not ask for `notifications` is not given the way,
/// and hears of it here rather than from the first person who reads what
/// the app may do.
#[cfg_attr(not(target_os = "radix"), allow(dead_code))]
pub(crate) fn may_notify(developed: Option<&Developed>, given: &Given) -> bool {
    developed.is_none() || given.names.iter().any(|name| name == table::NOTIFICATIONS)
}

/// The following of one start of an app, made ready before its sandbox is
/// built.
pub(crate) struct Following {
    judge: Judge,
    news: Listener,
    heard: Arc<Mutex<Heard>>,
}

impl Following {
    /// To follow the program `plan` starts; none for an installed app, for
    /// one that nobody listens to, or when its program cannot be kept open.
    #[cfg_attr(not(target_os = "radix"), allow(dead_code))]
    pub(crate) fn of(plan: &Plan<'_>) -> Option<Following> {
        followed(plan.developed)?;
        let developed = plan.developed?;
        let program = File::from(plan.program.try_clone().ok()?);
        let (uid, guarded) = (sysapi::process::uid(), &Guarded::NONE);
        let home = Home { uid, path: plan.home, names: &[], guarded };
        let bundle = &plan.sealed.path;
        let permissions = plan.sealed.manifest.permissions.iter();
        let judge = Judge {
            table: table::table(&home),
            given: plan.given.clone(),
            asks: permissions.map(|(name, asks)| (name.to_string(), asks.clone())).collect(),
            home: plan.home.into(),
            own: [&plan.data.own.path, bundle, "/tmp"].map(PathBuf::from).to_vec(),
            program: Program::new(plan.path, bundle, program),
            lookups: Lookups::default(),
        };
        let news = developed.news.clone()?;
        Some(Following { judge, news, heard: Arc::clone(&developed.heard) })
    }

    /// Follows the app's process `number` by `trace`, on threads of its
    /// own, until it ends. One only reads, as the app waits while its trace
    /// is full and judging what a program is refused can take a while: the
    /// program's own names are read for its first refusal.
    #[cfg_attr(not(target_os = "radix"), allow(dead_code))]
    pub(crate) fn start(mut self, trace: File, number: u64) -> Option<Listening> {
        let unseen = self.judge.table.iter().filter(|row| row.used.is_none());
        let unseen = unseen.map(|row| row.permission);
        let given = |name: &&str| self.judge.given.names.iter().any(|given| given == name);
        lock(&self.heard).used.extend(unseen.filter(given));
        let (reading, read) = mpsc::sync_channel(WAITING_MOST);
        let (listening, listened) = mpsc::channel();
        let thread = |name: &str| std::thread::Builder::new().name(name.into());
        let started = thread("advice-trace")
            .spawn(move || calls(trace, number, |call| reading.send(call).is_ok()))
            .and_then(|_| {
                thread("advice").spawn(move || {
                    self.hear(read);
                    // The runner may have waited long enough.
                    let _ = listening.send(());
                })
            });
        started.inspect_err(|err| eprintln!("bundle: cannot follow the app: {err}")).ok()?;
        Some(Listening(listened))
    }

    /// Hears the app's calls, in the order it made them.
    fn hear(&mut self, calls: impl IntoIterator<Item = Record>) {
        let mut known = HashMap::new();
        for call in calls {
            self.call(&call, &mut known);
        }
    }

    /// Hears one call of the app's; `known` has what those before it
    /// said, by [`same`]. One with a place in the program is the first from
    /// there, and is judged again: where it comes from can change what it
    /// says, as a connection is refused in the way a name's lookup is.
    fn call(&mut self, call: &Record, known: &mut HashMap<u64, Option<usize>>) {
        if call.flags.contains(TraceRecordFlags::LOST) {
            // What is lost may have been the use of any of them.
            lock(&self.heard).cannot_tell(&self.judge.given.names);
        }
        let key = same(call);
        if let Some(&said) = known.get(&key).filter(|_| call.caller.is_empty()) {
            if let Some(at) = said {
                lock(&self.heard).again(at);
            }
            return;
        }
        let said = match self.judge.hear(call) {
            Some(Said::Used(used)) => {
                lock(&self.heard).used.extend(used);
                return;
            }
            Some(Said::Refused(refused)) => lock(&self.heard).refused(refused, &self.news),
            None => None,
        };
        if known.len() >= KNOWN_MOST {
            // What programs look for in vain is most of it, and is judged
            // anew at no harm; without what was said, a call with no place
            // in the program could be said in other words.
            known.retain(|_, said| said.is_some());
            if known.len() >= KNOWN_MOST {
                known.clear();
            }
        }
        known.insert(key, said);
    }
}

/// Reads `trace` and gives each call in it to `hear`, and any other record
/// that says that some before it were lost, until `hear` says that it is
/// enough, process `number` has ended, or everything the trace follows has.
/// What the app started and left running is not waited for.
fn calls(mut trace: impl Read, number: u64, hear: impl Fn(Record) -> bool) {
    let mut buffer = vec![0u8; TRACE_BUFFER as usize];
    let mut pending = Vec::new();
    loop {
        match trace.read(&mut buffer) {
            Ok(0) => return,
            Ok(read) => pending.extend_from_slice(&buffer[..read]),
            Err(err) if err.kind() == ErrorKind::Interrupted => continue,
            Err(_) => return,
        }
        for record in rtrace::split_records(&mut pending) {
            let ends = record.event == TraceEvent::Exit.raw() && record.process == number;
            let tells = record.event == TraceEvent::Call.raw()
                || record.flags.contains(TraceRecordFlags::LOST);
            if (tells && !hear(record)) || ends {
                return;
            }
        }
    }
}

/// The thread that hears an app's calls.
pub(crate) struct Listening(Receiver<()>);

impl Listening {
    /// The app has ended: waits until what it was refused is said, and no
    /// longer than [`LAST_WORDS`], as the record of its end can be lost
    /// while something it started runs on. Whether all of it was heard.
    #[cfg_attr(not(target_os = "radix"), allow(dead_code))]
    pub(crate) fn ended(self) -> bool {
        self.0.recv_timeout(LAST_WORDS).is_ok()
    }
}

/// A number for what `call` asked, the same for one that asks it again:
/// its method, how it went, the slots and flags among its words, and its
/// data. The words that are addresses in the program's memory are left
/// out.
fn same(call: &Record) -> u64 {
    let mut hash = DefaultHasher::new();
    (call.label, call.status, call.args[0], &call.data_in).hash(&mut hash);
    match call.label {
        file::CONNECT_ADDRESS | file::SEND_TO | file::BIND_ADDRESS => call.args[2].hash(&mut hash),
        directory::OPEN => call.args[4..6].hash(&mut hash),
        _ => {}
    }
    hash.finish()
}

#[cfg(test)]
pub(super) mod tests;
