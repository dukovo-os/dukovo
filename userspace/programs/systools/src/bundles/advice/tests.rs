// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tests of the following of an app: traces as the kernel writes them, and
//! what is said of them.

use std::io::Cursor;
use std::path::Path;
use std::sync::mpsc;

use radix_abi::errors::{File as FileError, Kernel};
use radix_abi::network::{Address, AddressFamily};
use radix_abi::startup::{SLOT_NETWORK, SLOT_ROOT};
use radix_abi::trace::{TRACE_DATA_MAX, TraceRecord};
use radix_abi::{Status, network, syscalls};

use super::*;

/// The number of the app's process.
pub(in crate::bundles) const APP: u64 = 40;

/// A method's call, as the kernel records it.
pub(in crate::bundles) struct Call {
    pub(in crate::bundles) event: TraceEvent,
    /// Whether records before it were lost.
    pub(in crate::bundles) lost: bool,
    pub(in crate::bundles) process: u64,
    pub(in crate::bundles) thread: u64,
    pub(in crate::bundles) time_ns: u64,
    pub(in crate::bundles) label: u32,
    pub(in crate::bundles) status: u64,
    /// The slot it is called on, then its words.
    pub(in crate::bundles) slot: u32,
    pub(in crate::bundles) words: Vec<u64>,
    pub(in crate::bundles) data: Vec<u8>,
    pub(in crate::bundles) caller: Vec<u8>,
    /// What came of it: its result words, its output and the record's value.
    pub(in crate::bundles) results: Vec<u64>,
    pub(in crate::bundles) output: Vec<u8>,
    pub(in crate::bundles) value: u64,
}

impl Call {
    pub(in crate::bundles) fn new(label: u32, slot: u32, words: &[u64], data: &[u8]) -> Call {
        Call {
            event: TraceEvent::Call,
            lost: false,
            process: APP,
            thread: APP,
            time_ns: 1_000,
            label,
            status: 0,
            slot,
            words: words.to_vec(),
            data: data.to_vec(),
            caller: Vec::new(),
            results: Vec::new(),
            output: Vec::new(),
            value: 0,
        }
    }

    pub(in crate::bundles) fn status(self, status: Status) -> Call {
        Call { status: status.0, ..self }
    }

    /// The record's bytes.
    pub(in crate::bundles) fn bytes(&self) -> Vec<u8> {
        let data = &self.data[..self.data.len().min(2 * TRACE_DATA_MAX as usize)];
        let mut bytes = vec![0u8; TraceRecord::SIZE];
        bytes.extend_from_slice(data);
        bytes.extend_from_slice(&self.output);
        bytes.resize(bytes.len().next_multiple_of(8), 0);
        bytes.extend_from_slice(&self.caller);
        bytes.resize(bytes.len().next_multiple_of(8), 0);
        let size = bytes.len() as u32;
        let mut put = |at: usize, value: &[u8]| bytes[at..at + value.len()].copy_from_slice(value);
        put(TraceRecord::OFFSET_SIZE, &size.to_le_bytes());
        put(TraceRecord::OFFSET_EVENT, &self.event.raw().to_le_bytes());
        let flags = if self.lost { TraceRecordFlags::LOST } else { TraceRecordFlags::NONE };
        put(TraceRecord::OFFSET_FLAGS, &(flags.bits() as u16).to_le_bytes());
        put(TraceRecord::OFFSET_PROCESS, &self.process.to_le_bytes());
        put(TraceRecord::OFFSET_THREAD, &self.thread.to_le_bytes());
        put(TraceRecord::OFFSET_TIME_NS, &self.time_ns.to_le_bytes());
        put(TraceRecord::OFFSET_NUMBER, &(syscalls::CAP_CALL as u32).to_le_bytes());
        put(TraceRecord::OFFSET_LABEL, &self.label.to_le_bytes());
        put(TraceRecord::OFFSET_DATA_IN, &(data.len() as u32).to_le_bytes());
        put(TraceRecord::OFFSET_DATA_OUT, &(self.output.len() as u32).to_le_bytes());
        put(TraceRecord::OFFSET_VALUE, &self.value.to_le_bytes());
        for (n, word) in self.results.iter().enumerate() {
            put(TraceRecord::OFFSET_RESULTS + 8 * (n + 2), &word.to_le_bytes());
        }
        put(TraceRecord::OFFSET_CALLER, &(self.caller.len() as u32).to_le_bytes());
        put(TraceRecord::OFFSET_STATUS, &self.status.to_le_bytes());
        let args = [u64::from(self.slot), u64::from(self.label)];
        for (n, word) in args.iter().chain(&self.words).enumerate() {
            put(TraceRecord::OFFSET_ARGS + 8 * n, &word.to_le_bytes());
        }
        bytes
    }

    /// The record, read.
    pub(in crate::bundles) fn record(&self) -> Record {
        rtrace::split_records(&mut self.bytes()).pop().unwrap()
    }
}

/// An address's bytes, as a program gives them.
pub(in crate::bundles) fn at(ip: [u8; 4], port: u16) -> Vec<u8> {
    let mut bytes = vec![0u8; Address::SIZE];
    bytes[Address::OFFSET_FAMILY..][..4].copy_from_slice(&AddressFamily::Ipv4.raw().to_le_bytes());
    bytes[Address::OFFSET_PORT..][..2].copy_from_slice(&port.to_le_bytes());
    bytes[Address::OFFSET_IP..][..4].copy_from_slice(&ip);
    bytes
}

/// A connection to `ip` and `port` through the first network slot.
pub(super) fn connect(ip: [u8; 4], port: u16) -> Call {
    let words = [u64::from(SLOT_NETWORK), 0x7000, Address::SIZE as u64];
    Call::new(file::CONNECT_ADDRESS, 70, &words, &at(ip, port))
}

/// A use of the socket at `path` of the view.
pub(super) fn connect_socket(path: &str) -> Call {
    let words = [0x7000, path.len() as u64, 71];
    Call::new(directory::CONNECT_SOCKET, SLOT_ROOT, &words, path.as_bytes())
}

pub(super) fn not_found() -> Status {
    FileError::NotFound.status(0)
}

/// A judge for an app that was given nothing, whose person's home is
/// `home`.
pub(super) fn judge(home: &Path) -> Judge {
    let home = home.to_str().unwrap();
    Judge {
        table: table::table(&Home { uid: 1000, path: home, names: &[], guarded: &Guarded::NONE }),
        given: Given::default(),
        asks: Vec::new(),
        home: home.into(),
        own: vec![format!("{home}/app-data/notes").into()],
        program: Program::new("/a/program", "/a", File::open("/dev/null").unwrap()),
        lookups: Lookups::default(),
    }
}

/// Has `following` hear what the trace `bytes` has of [`APP`].
fn listen(following: &mut Following, bytes: Vec<u8>) {
    let (sender, read) = mpsc::channel();
    super::calls(Cursor::new(bytes), APP, |call| sender.send(call).is_ok());
    drop(sender);
    following.hear(read);
}

/// Who hears news, and what they heard.
fn channel() -> (Listener, Receiver<News>) {
    let (sender, heard) = mpsc::channel();
    // A test that does not look at the news has let go of them.
    (Arc::new(move |news| drop(sender.send(news))), heard)
}

/// What `calls` made an app under development say, and what its run knows
/// after.
fn heard(judge: Judge, calls: &[Call]) -> (Vec<News>, Developed) {
    let (news, said) = channel();
    let developed = Developed::new(Some(Arc::clone(&news)));
    let mut following = Following { judge, news, heard: Arc::clone(&developed.heard) };
    let bytes: Vec<u8> = calls.iter().flat_map(Call::bytes).collect();
    listen(&mut following, bytes);
    (said.try_iter().collect(), developed)
}

fn whats(news: &[News]) -> Vec<&str> {
    news.iter()
        .map(|news| match news {
            News::Refused(refused) => refused.what.as_str(),
            other => panic!("{other:?}"),
        })
        .collect()
}

#[test]
fn an_installed_app_is_never_followed() {
    // Its run has no `Developed`, so no flag of a trace is asked for and
    // its sandbox is what it always was.
    assert_eq!(followed(None), None);
    assert!(may_notify(None, &Given::default()));
    // An app under development is not either while nobody listens.
    assert_eq!(followed(Some(&Developed::new(None))), None);
    let (news, _said) = channel();
    let flags = followed(Some(&Developed::new(Some(news)))).unwrap();
    assert!(flags.contains(TraceFlags::REFUSED) && flags.contains(TraceFlags::CALLER));
}

#[test]
fn an_app_under_development_shows_notifications_only_if_it_asks_to() {
    let developed = Developed::new(None);
    let mut given = Given::default();
    assert!(!may_notify(Some(&developed), &given));
    given.names.push("notifications".into());
    assert!(may_notify(Some(&developed), &given));
}

#[test]
fn each_thing_is_said_once_and_counted() {
    let refused = || connect([192, 0, 2, 1], 443).status(Kernel::MissingRights.status(1 << 3));
    let other = connect([192, 0, 2, 2], 443).status(Kernel::MissingRights.status(1 << 3));
    let calls = [refused(), refused(), other, refused()];
    let (news, developed) = heard(judge(Path::new("/nowhere")), &calls);
    let expected = ["connect to 192.0.2.1, port 443", "connect to 192.0.2.2, port 443"];
    assert_eq!(whats(&news), expected);
    assert_eq!(developed.ended().0, [3, 1]);
}

#[test]
fn no_more_is_said_of_a_run_than_a_reader_keeps() {
    let calls: Vec<Call> = (0..200u8)
        .map(|n| connect([192, 0, 2, n], 443).status(Kernel::MissingRights.status(1 << 3)))
        .collect();
    let (news, developed) = heard(judge(Path::new("/nowhere")), &calls);
    assert_eq!((news.len(), developed.ended().0.len()), (SAID_MOST, SAID_MOST));
}

#[test]
fn a_run_is_heard_until_the_app_ends_and_through_each_start_of_it() {
    let refused =
        |port: u16| connect([192, 0, 2, 1], port).status(Kernel::MissingRights.status(1 << 3));
    let exit =
        |process: u64| Call { event: TraceEvent::Exit, process, ..Call::new(0, 0, &[], &[]) };
    // A child of the app's ends, and then the app; what comes after is not
    // the app's.
    let calls = [refused(1), exit(APP + 1), refused(2), exit(APP), refused(3)];
    let (news, developed) = heard(judge(Path::new("/nowhere")), &calls);
    assert_eq!(news.len(), 2);
    // The app started again: what was said is not said again.
    let (sender, said) = channel();
    let heard = Arc::clone(&developed.heard);
    let mut again = Following { judge: judge(Path::new("/nowhere")), news: sender, heard };
    listen(&mut again, refused(1).bytes());
    assert_eq!(said.try_iter().count(), 0);
    assert_eq!(developed.ended().0, [2, 1]);
}

#[test]
fn what_an_app_used_is_what_it_reached_and_what_nobody_can_tell() {
    let mut given = judge(Path::new("/nowhere"));
    given.given.outbound = true;
    let names = ["network.outbound", "notifications", "clipboard.read", "files.folder"];
    given.given.names = names.map(String::from).to_vec();
    let (sender, _said) = channel();
    let developed = Developed::new(Some(Arc::clone(&sender)));
    let following = Following { judge: given, news: sender, heard: Arc::clone(&developed.heard) };
    let trace = std::env::temp_dir().join(format!("advice-used-{}", std::process::id()));
    std::fs::write(&trace, connect([192, 0, 2, 1], 443).bytes()).unwrap();
    assert!(following.start(File::open(&trace).unwrap(), APP).unwrap().ended());
    std::fs::remove_file(&trace).unwrap();
    // It showed no notification, and the other two cannot be told.
    assert_eq!(developed.ended().1, ["clipboard.read", "files.folder", "network.outbound"]);
}

/// A judge for an app that was given `names`.
fn judge_given(names: &[&str]) -> Judge {
    let mut judge = judge(Path::new("/nowhere"));
    judge.given.names = names.iter().map(ToString::to_string).collect();
    judge
}

#[test]
fn a_run_that_was_not_seen_whole_leaves_no_permission_unused() {
    let names = ["network.listen", "notifications"];
    let exit = || Call { event: TraceEvent::Exit, ..Call::new(0, 0, &[], &[]) };
    let (_, developed) = heard(judge_given(&names), &[exit()]);
    assert_eq!(developed.ended().1, Vec::<String>::new());
    // The last record says that some before it were lost.
    let (news, developed) = heard(judge_given(&names), &[Call { lost: true, ..exit() }]);
    assert!(news.is_empty());
    assert_eq!(developed.ended().1, names);
    // Nobody followed it.
    let developed = Developed::new(None);
    developed.not_followed(&judge_given(&names).given);
    assert_eq!(developed.ended(), (Vec::new(), names.map(String::from).to_vec()));
}

#[test]
fn a_run_whose_calls_were_not_all_judged_was_not_heard() {
    let (listening, listened) = mpsc::channel::<()>();
    // As when the thread that judges panics.
    drop(listening);
    assert!(!Listening(listened).ended());
}

#[test]
fn nothing_is_said_after_the_end_and_the_counts_are_of_what_was_said() {
    let refused = |port: u16| connect([192, 0, 2, 1], port).status(Kernel::MissingRights.status(8));
    let (sender, said) = channel();
    let developed = Developed::new(Some(Arc::clone(&sender)));
    let heard = Arc::clone(&developed.heard);
    let mut late = Following { judge: judge(Path::new("/nowhere")), news: sender, heard };
    listen(&mut late, refused(1).bytes());
    let counts = developed.ended().0;
    listen(&mut late, [refused(2), refused(3)].iter().flat_map(Call::bytes).collect());
    assert_eq!((said.try_iter().count(), counts.len()), (1, 1));
}

#[test]
fn a_program_that_looks_for_much_does_not_have_the_same_said_in_other_words() {
    let mut following = {
        let (news, _said) = channel();
        Following { judge: judge(Path::new("/nowhere")), news, heard: Arc::default() }
    };
    let mut known = HashMap::new();
    let refused = connect([192, 0, 2, 1], 443).status(Kernel::MissingRights.status(8)).record();
    following.call(&refused, &mut known);
    let at = known[&same(&refused)];
    assert_eq!(at, Some(0));
    known.extend((0..KNOWN_MOST as u64).map(|key| (key, None)));
    let other = connect([192, 0, 2, 2], 443).status(Kernel::MissingRights.status(8)).record();
    following.call(&other, &mut known);
    assert_eq!((known.len(), known[&same(&refused)]), (2, at));
}

#[test]
fn a_trace_that_is_none_ends_the_following_and_nothing_else() {
    let (news, developed) = heard(judge(Path::new("/nowhere")), &[]);
    assert!(news.is_empty() && developed.ended() == (Vec::new(), Vec::new()));
    let (sender, said) = channel();
    let heard = Arc::default();
    let mut following = Following { judge: judge(Path::new("/nowhere")), news: sender, heard };
    listen(&mut following, vec![7u8; 5000]);
    assert_eq!(said.try_iter().count(), 0);
}

#[test]
fn a_call_from_another_place_in_the_program_is_judged_by_itself() {
    let home = std::env::temp_dir().join(format!("advice-places-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    let home = std::fs::canonicalize(home).unwrap();
    let path = home.join("letters");
    let path = path.to_str().unwrap().trim_start_matches('/');
    let words = [0x7000, path.len() as u64, 0, 1, 80, 0];
    let open = || {
        let call = Call::new(directory::OPEN, SLOT_ROOT, &words, path.as_bytes());
        call.status(not_found())
    };
    let (sender, said) = channel();
    let heard = Arc::default();
    let mut following = Following { judge: judge(&home), news: sender, heard };
    let mut known = HashMap::new();
    following.call(&open().record(), &mut known);
    std::fs::create_dir(home.join("letters")).unwrap();
    // The same call again says what it said: nothing.
    following.call(&open().record(), &mut known);
    assert_eq!(said.try_iter().count(), 0);
    let elsewhere = Call { caller: vec![1; 48], ..open() };
    following.call(&elsewhere.record(), &mut known);
    let news: Vec<News> = said.try_iter().collect();
    assert_eq!(whats(&news), ["read ~/letters"]);
    std::fs::remove_dir_all(&home).unwrap();
}

#[test]
fn a_socket_refused_again_counts_with_the_first() {
    let socket = || {
        let slot = SLOT_NETWORK;
        Call::new(network::SOCKET, slot, &[80, 4, 1, 0], &[]).status(Kernel::EmptySlot.status(0))
    };
    let next = || Call { slot: SLOT_NETWORK + 1, ..socket() };
    let calls = [socket(), next(), socket(), next()];
    let (news, developed) = heard(judge(Path::new("/nowhere")), &calls);
    assert_eq!(whats(&news), ["open a network connection"]);
    // The C library's try at the second slot is not another refusal.
    assert_eq!(developed.ended().0, [2]);
}
