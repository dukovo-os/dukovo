// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tests of the tracing of an app: records as the kernel writes them and
//! marks as an app does, and what is told of them.

use std::io::Write;

use dkv::trace::{Reader, To};
use radix_abi::startup::{SLOT_FD_BASE, SLOT_ROOT};
use radix_abi::{address_space, capability, directory, file};
use sysapi::marks::Room;

use super::*;
use crate::bundles::advice::lookups::question;
use crate::bundles::advice::tests::{APP, Call as Made, at};

/// A slot of the app's, for the thing it opens as number `number`.
const fn slot(number: u32) -> u32 {
    SLOT_FD_BASE + number
}

/// `path` is opened at `folder`, as descriptor `number`.
fn open(folder: u32, path: &str, number: u32) -> Made {
    let words = [0x7000, path.len() as u64, 0, 1, slot(number).into(), 0];
    Made::new(directory::OPEN, folder, &words, path.as_bytes())
}

/// Descriptor `number` gives `bytes`.
fn reads(number: u32, bytes: &[u8]) -> Made {
    let words = [0, 0x7000, 4096];
    let read = Made::new(file::READ, slot(number), &words, b"");
    Made { results: vec![bytes.len() as u64], output: bytes.to_vec(), ..read }
}

/// The socket at `path` is connected to, by descriptor `number`.
fn connects(path: &str, number: u32) -> Made {
    let words = [0x7000, path.len() as u64, slot(number).into()];
    Made::new(directory::CONNECT_SOCKET, SLOT_ROOT, &words, path.as_bytes())
}

/// A call of `label` on descriptor `number` that names another slot.
fn on(label: u32, number: u32, other: u32) -> Made {
    Made::new(label, slot(number), &[slot(other).into(), 0, 0], b"")
}

fn event(event: TraceEvent, value: u64) -> Made {
    Made { event, value, ..Made::new(0, 0, &[], b"") }
}

fn teller(data: bool) -> Teller {
    teller_of(data, Stacks::new("/a/program", "/a", File::open("/dev/null").unwrap()))
}

/// The same for the program that `stacks` knows.
fn teller_of(data: bool, stacks: Stacks) -> Teller {
    let about = About { name: "Notes".into(), ..About::default() };
    let mut teller = Teller::new(Wanted { data }, stacks, about, "notes");
    teller.begins(APP);
    teller
}

/// What a trace says, with its texts in place of their numbers.
#[derive(Debug, Default)]
struct Read {
    texts: Vec<String>,
    /// Each call's name, what it went to, the name of that, how many bytes
    /// it moved and its error.
    calls: Vec<(String, To, String, u64, String)>,
    data: Vec<(Vec<u8>, Vec<u8>)>,
    processes: Vec<(u64, u64, String)>,
    threads: Vec<(u64, u64, String)>,
    spans: Vec<(String, u64, u64, String)>,
    /// How many places in the program each stack has.
    stacks: Vec<usize>,
    lost: Vec<(Lost, u64)>,
    ended: Option<Ended>,
}

impl Read {
    fn of(mut bytes: &[u8]) -> Read {
        let (mut reader, mut read) = (Reader::default(), Read::default());
        while let Some((part, length)) = reader.next(bytes).unwrap() {
            bytes = &bytes[length..];
            read.part(&part.unwrap());
        }
        assert_eq!(bytes, b"");
        read
    }

    fn text(&self, number: u32) -> String {
        number.checked_sub(1).map_or_else(String::new, |at| self.texts[at as usize].clone())
    }

    fn part(&mut self, part: &Part<'_>) {
        match *part {
            Part::Text(text) => self.texts.push(text.into()),
            Part::Call(call) => self.calls.push((
                self.text(call.name),
                call.to,
                self.text(call.subject),
                call.amount,
                self.text(call.error),
            )),
            Part::Data { input, output } => self.data.push((input.into(), output.into())),
            Part::Process { process, parent, name } => {
                self.processes.push((process, parent, self.text(name)));
            }
            Part::Thread { thread, process, name } => {
                self.threads.push((thread, process, self.text(name)));
            }
            Part::Span(span) => {
                let file = self.text(span.file);
                self.spans.push((self.text(span.name), span.start_ns, span.took_ns, file));
            }
            Part::Stack(ref places) => self.stacks.push(places.len()),
            Part::Lost { what, count, .. } => self.lost.push((what, count)),
            Part::Ended(ended) => self.ended = Some(ended),
            _ => {}
        }
    }

    /// The names of the calls and what they went to.
    fn went(&self) -> Vec<(&str, To, &str)> {
        self.calls.iter().map(|(name, to, what, ..)| (name.as_str(), *to, what.as_str())).collect()
    }
}

/// What is told of `made`, with the data if `data`: the bytes of the trace.
fn told(made: &[Made], data: bool) -> Vec<u8> {
    let mut teller = teller(data);
    made.iter().for_each(|call| teller.record(&call.record()));
    teller.telling.take()
}

#[test]
fn a_call_on_a_descriptor_is_told_with_what_that_is() {
    let answer = Made {
        data: [at([10, 0, 0, 1], 53), question("sync.example.org")].concat(),
        ..{
            let words = [1, 0x7000, 28, 0x7100, 34, 0];
            Made::new(file::SEND_TO, slot(12), &words, b"")
        }
    };
    let address = at([93, 184, 215, 14], 443);
    let connection = Made::new(file::CONNECT_ADDRESS, slot(13), &[1, 0x7000, 28], &address);
    let read = Read::of(&told(
        &[
            open(SLOT_ROOT, "/users/alex/notes", 10),
            open(slot(10), "today.txt", 11),
            reads(11, b"milk"),
            on(capability::DERIVE, 11, 20),
            on(capability::DELETE, 11, 0),
            reads(20, b"milk"),
            reads(11, b""),
            connects("/system/live/notify/socket", 14),
            Made {
                results: vec![9],
                ..Made::new(file::SEND, slot(14), &[0x7000, 9, 0], b"a message")
            },
            connects("system/live/desktop/wayland-0", 15),
            reads(15, b"event"),
            answer,
            connection,
            reads(13, b"200 OK"),
            Made::new(address_space::FUTEX_WAIT, 2, &[0x7000, 1, 0], b""),
            reads(0, b""),
        ],
        false,
    ));
    let note = "/users/alex/notes/today.txt";
    assert_eq!(
        read.went(),
        [
            ("directory.open", To::File, "/users/alex/notes"),
            ("directory.open", To::File, note),
            ("file.read", To::File, note),
            ("capability.derive", To::File, note),
            ("capability.delete", To::File, note),
            ("file.read", To::File, note),
            ("file.read", To::File, ""),
            ("directory.connect_socket", To::Service, "notifyd"),
            ("file.send", To::Service, "notifyd"),
            ("directory.connect_socket", To::Desktop, "desktop"),
            ("file.read", To::Desktop, "desktop"),
            ("file.send_to", To::Network, "look up sync.example.org"),
            ("file.connect_address", To::Network, "sync.example.org:443"),
            ("file.read", To::Network, "sync.example.org:443"),
            ("address_space.futex_wait", To::Wait, ""),
            ("file.read", To::File, "standard input"),
        ]
    );
    let amounts: Vec<u64> = read.calls.iter().map(|call| call.3).filter(|&n| n > 0).collect();
    assert_eq!(amounts, [4, 4, 9, 5, 6]);
}

#[test]
fn the_data_of_a_read_and_a_write_is_told_only_if_it_was_asked_for() {
    let write = Made::new(file::WRITE, slot(11), &[0, 0x7000, 10], b"my secret!");
    let made = || {
        [
            open(SLOT_ROOT, "/users/alex/diary", 11),
            reads(11, b"another secret"),
            Made {
                results: vec![10],
                ..Made::new(write.label, write.slot, &write.words, &write.data)
            },
        ]
    };
    let without = told(&made(), false);
    let has = |bytes: &[u8], text: &str| bytes.windows(text.len()).any(|at| at == text.as_bytes());
    assert!(!has(&without, "secret"));
    assert!(has(&without, "/users/alex/diary"), "a path is no data");
    assert!(Read::of(&without).data.is_empty());
    let with = Read::of(&told(&made(), true));
    let data = [(vec![], b"another secret".to_vec()), (b"my secret!".to_vec(), vec![])];
    assert_eq!(with.data, data);
}

#[test]
fn an_error_is_told_in_words_and_a_path_that_is_cut_says_so() {
    let long = format!("/{}", "a".repeat(400));
    let mut open = open(SLOT_ROOT, &long, 11);
    open.data.truncate(256);
    let made = [open.status(radix_abi::errors::File::NotFound.status(0)), reads(11, b"")];
    let read = Read::of(&told(&made, false));
    assert_eq!(read.calls[0].4, "No such file or directory");
    let path = &read.calls[0].2;
    assert!(path.ends_with("a…") && path.len() < 270, "{path}");
    assert_eq!(read.calls[1].2, "", "nothing was opened");
}

#[test]
fn a_child_has_what_its_parent_had_and_its_own_name_once_it_runs_a_program() {
    let child = |made: Made| Made { process: 41, thread: 41, ..made };
    let exec =
        child(Made { data: b"/system/commands/sort".to_vec(), ..event(TraceEvent::Exec, 0) });
    let read = Read::of(&told(
        &[
            open(SLOT_ROOT, "/a", 11),
            event(TraceEvent::Fork, 41),
            on(capability::DELETE, 11, 0),
            child(reads(11, b"x")),
            exec,
            child(event(TraceEvent::Exit, 0)),
            child(reads(11, b"x")),
        ],
        false,
    ));
    let named = |process, parent, name: &str| (process, parent, name.to_string());
    let processes = [named(APP, 0, "notes"), named(41, APP, "notes"), named(41, APP, "sort")];
    assert_eq!(read.processes, processes);
    let read_by_child: Vec<_> = read.went().into_iter().filter(|w| w.0 == "file.read").collect();
    assert_eq!(read_by_child, [("file.read", To::File, "/a"), ("file.read", To::File, "")]);
}

#[test]
fn after_a_loss_no_descriptor_has_a_name() {
    let made = [
        open(SLOT_ROOT, "/a", 11),
        Made { lost: true, ..reads(11, b"x") },
        reads(MARKS, b""),
        open(SLOT_ROOT, "/b", 11),
        reads(11, b"x"),
    ];
    let read = Read::of(&told(&made, false));
    assert_eq!(read.lost, [(Lost::Calls, 1)]);
    let subjects: Vec<&str> = read.calls.iter().map(|call| call.2.as_str()).collect();
    assert_eq!(subjects, ["/a", "", "/b", "/b"], "the marks stay left out");
}

#[test]
fn a_thread_is_told_before_its_calls_and_again_with_its_name() {
    let of = |thread, made: Made| Made { thread, ..made };
    let name = Made::new(process::SET_THREAD_NAME, 6, &[0, 0x7000, 6], b"dukui1");
    let made = [reads(0, b""), of(44, reads(0, b"")), of(44, name), of(44, reads(0, b""))];
    let read = Read::of(&told(&made, false));
    let named = |thread, name: &str| (thread, APP, name.to_string());
    assert_eq!(read.threads, [named(APP, ""), named(44, ""), named(44, "dukui1")]);
}

/// A tracing of what comes through two pipes, whose other ends are given
/// too, and the pieces it gives.
fn tracing() -> (Tracing, File, OwnedFd, Receiver<Vec<u8>>, File) {
    let (trace, kernel) = sysapi::fd::pipe().unwrap();
    let marks = sysapi::fd::pipe().unwrap();
    let app = marks.1.try_clone().unwrap();
    let (sender, pieces) = mpsc::channel();
    let to: Taker = Arc::new(move |piece| drop(sender.send(piece)));
    (Tracing { to, teller: teller(false), marks }, kernel.into(), app, pieces, trace.into())
}

#[test]
fn a_run_is_told_whole_and_its_end_last() {
    let (mut tracing, mut kernel, app, pieces, trace) = tracing();
    // `start` says how the trace begins.
    tracing.teller.telling.take();
    let texts = tracing.teller.telling.text("the last text before");
    tracing.teller.telling.take();
    let running = tracing.start(trace, APP).unwrap();
    for call in [open(SLOT_ROOT, "/a", 11), reads(11, b"x"), reads(11, b"x")] {
        kernel.write_all(&call.bytes()).unwrap();
    }
    let mut room = Room::new();
    let now = sysapi::time::monotonic_ns();
    let span = marks::Span {
        thread: 44,
        start_ns: now,
        end_ns: now + 500,
        doing: 2,
        of: "Library",
        name: "sort-by-date",
        file: "src/library.rs",
        line: 131,
        ..marks::Span::default()
    };
    room.put(&Mark::Span(span), &app);
    room.write(&app);
    kernel.write_all(&event(TraceEvent::Exit, 0).bytes()).unwrap();
    // Both pipes stay open, as with something that the app started.
    running.ended(7);
    let mut read = Read { texts: (1..=texts).map(|_| String::new()).collect(), ..Read::default() };
    let bytes: Vec<u8> = pieces.try_iter().flatten().collect();
    let (mut reader, mut rest) = (Reader::default(), &bytes[..]);
    while let Some((part, length)) = reader.next(rest).unwrap() {
        assert!(read.ended.is_none(), "{part:?} comes after the end");
        read.part(&part.unwrap());
        rest = &rest[length..];
    }
    assert_eq!(read.calls.len(), 3);
    let (name, _, took_ns, file) = &read.spans[0];
    let told = (name.as_str(), *took_ns, file.as_str());
    assert_eq!(told, ("Library: SortByDate", 500, "src/library.rs"));
    assert_eq!(read.ended.map(|ended| ended.code), Some(7));
}

#[test]
fn what_the_app_left_running_does_not_keep_its_trace_open() {
    let (tracing, mut kernel, app, pieces, trace) = tracing();
    let running = tracing.start(trace, APP).unwrap();
    let floods = std::thread::spawn(move || {
        let call = reads(0, b"").bytes();
        // Until nobody reads it.
        while kernel.write_all(&call).is_ok() {}
        drop(app);
    });
    running.ended(0);
    floods.join().unwrap();
    assert!(!pieces.try_iter().flatten().collect::<Vec<u8>>().is_empty());
}

/// A queue to `to`, of which `waiting` bytes were put aside.
fn queue(to: Sender<Chunk>, waiting: Arc<AtomicUsize>) -> Queue {
    Queue { to, waiting, lost: [0; 2], caller: Vec::new() }
}

#[test]
fn what_nobody_takes_in_time_is_dropped_and_counted() {
    let (to, waiting) = mpsc::channel();
    let mut queue = queue(to, Arc::default());
    let chunk = || Chunk::Calls(vec![0; 10]);
    queue.put(chunk(), [1, 0]);
    queue.waiting.fetch_add(WAITING_MOST - 15, Ordering::Relaxed);
    queue.put(chunk(), [3, 0]);
    queue.put(Chunk::Marks(vec![0; 10]), [0, 2]);
    queue.waiting.store(0, Ordering::Relaxed);
    queue.put(chunk(), [1, 0]);
    let got: Vec<Chunk> = waiting.try_iter().collect();
    let dropped = || Chunk::Dropped { counts: [3, 2], caller: Vec::new() };
    assert_eq!(got, [chunk(), dropped(), chunk()]);
    // And told: the calls and the marks each.
    let mut teller = teller(false);
    let (to, waiting) = mpsc::channel();
    to.send(dropped()).unwrap();
    drop(to);
    teller.tell(&waiting, &AtomicUsize::new(0), &mut |_| {});
    let read = Read::of(&teller.telling.take());
    assert_eq!(read.lost, [(Lost::Calls, 3), (Lost::Marks, 2)]);
}

#[test]
#[cfg_attr(not(target_os = "linux"), ignore = "it reads what Linux says in /proc")]
fn what_is_mapped_to_run_is_known_though_the_call_that_said_it_was_dropped() {
    let (stacks, [first, next]) = stacks::tests::said_twice();
    let (to, waiting) = mpsc::channel();
    let full = Arc::new(AtomicUsize::new(WAITING_MOST));
    let mut queue = queue(to, full);
    let calls = |caller| Chunk::Calls(Made { caller, ..reads(0, b"") }.bytes());
    queue.put(calls(first), [1, 0]);
    queue.put(calls(next.clone()), [1, 0]);
    queue.waiting.store(0, Ordering::Relaxed);
    queue.put(calls(next), [1, 0]);
    drop(queue);
    let mut teller = teller_of(false, stacks);
    teller.tell(&waiting, &AtomicUsize::new(0), &mut |_| {});
    let read = Read::of(&teller.telling.take());
    assert_eq!((&read.lost[..], read.calls.len()), (&[(Lost::Calls, 2)][..], 1));
    assert!(matches!(read.stacks[..], [places] if places > 2), "{:?}", read.stacks);
}

/// The bytes of a frame that the app says it showed.
fn a_frame() -> Vec<u8> {
    let (read, write) = sysapi::fd::pipe().unwrap();
    let mut room = Room::new();
    room.put(&Mark::Frame(marks::Frame { thread: APP, ..marks::Frame::default() }), &write);
    room.write(&write);
    drop(write);
    let mut bytes = Vec::new();
    std::io::Read::read_to_end(&mut File::from(read), &mut bytes).unwrap();
    bytes
}

#[test]
fn a_busy_app_is_told_in_pieces_that_a_line_of_news_can_stand_between() {
    let calls = reads(0, b"").bytes().repeat(20_000);
    let marks = a_frame().repeat(100_000);
    for chunk in [Chunk::Calls(calls), Chunk::Marks(marks)] {
        let mut teller = teller(false);
        let (to, waiting) = mpsc::channel();
        let length = chunk.len();
        to.send(chunk).unwrap();
        drop(to);
        let mut pieces = Vec::new();
        let held = AtomicUsize::new(usize::MAX);
        teller.tell(&waiting, &held, &mut |piece| pieces.push(piece));
        assert!(pieces.len() > 2, "{}", pieces.len());
        assert!(pieces.iter().all(|piece| piece.len() <= dkv::develop::TRACE_MOST));
        assert_eq!(held.load(Ordering::Relaxed), usize::MAX - length);
    }
}

#[test]
fn an_installed_app_and_one_without_a_sandbox_are_not_traced() {
    assert_eq!(may(true, true), Ok(()));
    assert!(may(false, true).unwrap_err().contains("it is installed"));
    assert!(may(true, false).unwrap_err().contains("outside a sandbox"));
}

#[test]
fn a_run_is_traced_once() {
    let asked = Asked::new(Wanted::default(), Arc::new(|_| {}));
    assert!(asked.is_next() && asked.is_next());
    assert!(asked.0.take().is_some());
    assert!(!asked.is_next() && !Asked::default().is_next());
}

#[test]
fn a_command_is_named_as_in_the_app_s_code() {
    for (said, named) in [
        ("Counter: increment", "Counter: Increment"),
        ("Library: sort-by-date", "Library: SortByDate"),
        ("sort", "Sort"),
        ("", ""),
        ("Library: ", "Library: "),
        ("Library: 2-à-b", "Library: 2àB"),
    ] {
        assert_eq!(command_name(said), named);
    }
}
