// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::{AsFd, AsRawFd};
use std::os::unix::fs::FileExt;
use std::thread;

use wayland_backend::protocol::ArgumentType;

use super::*;
use crate::web::{Focus, PAGE, RemotePictures, STRINGS_MOST, Security, page};

/// What a page told, in the order of its telling.
#[derive(Default)]
struct Kept(Mutex<Vec<String>>);

impl Ears for Kept {
    fn hear(&self, told: Told) {
        let told = match told {
            // The number of a file is no news.
            Told::Tree { size, .. } => format!("Tree {size}"),
            told => format!("{told:?}"),
        };
        self.0.lock().unwrap().push(told);
    }

    fn lost(&self) {
        self.0.lock().unwrap().push("lost".into());
    }
}

/// A message as it is on the wire.
fn wire(object: u32, opcode: u16, args: &[u8]) -> Vec<u8> {
    let length = u32::try_from(8 + args.len()).unwrap();
    let mut bytes = object.to_ne_bytes().to_vec();
    bytes.extend((length << 16 | u32::from(opcode)).to_ne_bytes());
    bytes.extend(args);
    bytes
}

fn string(text: &str) -> Vec<u8> {
    let mut bytes = u32::try_from(text.len() + 1).unwrap().to_ne_bytes().to_vec();
    bytes.extend(text.bytes());
    bytes.push(0);
    bytes.resize(bytes.len().next_multiple_of(4), 0);
    bytes
}

fn numbers(numbers: &[u32]) -> Vec<u8> {
    numbers.iter().flat_map(|number| number.to_ne_bytes()).collect()
}

/// The next message that came to the engine: its object, its number and its
/// arguments.
fn next(engine: &mut UnixStream) -> (u32, u16, Vec<u8>) {
    let mut head = [0; 8];
    engine.read_exact(&mut head).unwrap();
    let word = |at: usize| u32::from_ne_bytes(head[at..at + 4].try_into().unwrap());
    let mut args = vec![0; usize::try_from(word(4) >> 16).unwrap() - 8];
    engine.read_exact(&mut args).unwrap();
    (word(0), u16::try_from(word(4) & 0xffff).unwrap(), args)
}

/// The program's side and the engine's, which has greeted.
fn met() -> (Web, UnixStream) {
    let (ours, mut theirs) = UnixStream::pair().unwrap();
    let engine = thread::spawn(move || {
        let (display, opcode, registry) = next(&mut theirs);
        assert_eq!((display, opcode), (1, GET_REGISTRY));
        let registry = u32::from_ne_bytes(registry.try_into().unwrap());
        let other = [numbers(&[4]), string("wl_seat"), numbers(&[9])].concat();
        theirs.write_all(&wire(registry, GLOBAL, &other)).unwrap();
        let global = [numbers(&[7]), string(ENGINE.name), numbers(&[1])].concat();
        theirs.write_all(&wire(registry, GLOBAL, &global)).unwrap();
        theirs
    });
    let web = Web::within(ours, Duration::from_secs(10)).unwrap();
    assert!(web.flush().unwrap());
    let mut engine = engine.join().unwrap();
    let (_, bind, args) = next(&mut engine);
    assert_eq!(bind, crate::client::BIND);
    assert_eq!(args[..4], 7_u32.to_ne_bytes());
    (web, engine)
}

fn source(start: Start) -> Source {
    Source {
        start,
        sites: vec!["https://learn.example.org".into()],
        bridge: Vec::new(),
        scripts_from: Vec::new(),
        is_private: true,
        runs_scripts: false,
        goes_anywhere: false,
        remote_pictures: RemotePictures::Never,
    }
}

/// Reads until the program's side of the socket is empty.
fn read_all(web: &Web) {
    while wait_readable(web.poll_fd(), Duration::from_millis(200)).unwrap() {
        if web.read().is_err() {
            return;
        }
    }
}

#[test]
fn a_page_is_opened_by_its_source_asked_and_heard() {
    let (web, mut engine) = met();
    let kept = Arc::new(Kept::default());
    let start = Start::Address("https://learn.example.org/start".into());
    let opened = web.open(&source(start), Arc::<Kept>::clone(&kept) as _).unwrap();
    opened.ask(&Ask::Focus { focus: Focus::First }).unwrap();
    opened.ask(&Ask::Frame { time: 0x1_0000_0002, interval: 16_667 }).unwrap();
    assert!(opened.flush().unwrap());

    let (object, opcode, made) = next(&mut engine);
    assert_eq!(opcode, engine::CREATE_SOURCE);
    let from = u32::from_ne_bytes(made.try_into().unwrap());
    let asked = [(); 4].map(|()| next(&mut engine));
    let site = string("https://learn.example.org");
    assert_eq!(asked[0], (from, source::ADD_SITE, site));
    let address = string("https://learn.example.org/start");
    assert_eq!(asked[1], (from, source::SET_ADDRESS, address));
    assert_eq!(asked[2], (from, source::SET_RULES, numbers(&[rules::PRIVATE, 2])));
    assert_eq!((asked[3].0, asked[3].1), (from, source::OPEN));
    let number = u32::from_ne_bytes(asked[3].2.clone().try_into().unwrap());
    assert_eq!(next(&mut engine), (number, page::FOCUS, numbers(&[2])));
    assert_eq!(next(&mut engine), (number, page::FRAME, numbers(&[1, 2, 16_667])));

    let mut said = wire(object, engine::VERSION, &string("Test 1"));
    said.extend(wire(number, page::TITLE, &string("Lesson 1")));
    said.extend(wire(number, page::SECURITY, &numbers(&[2])));
    // No state has that number, so this is not told.
    said.extend(wire(number, page::STATE, &numbers(&[9, 1000])));
    said.extend(wire(number, page::CAN, &numbers(&[3])));
    engine.write_all(&said).unwrap();
    read_all(&web);
    assert_eq!(web.version(), "Test 1");
    let secure = format!("{:?}", Told::Security { security: Security::Secure });
    assert_eq!(
        kept.0.lock().unwrap().split_off(0),
        ["Title { title: \"Lesson 1\" }", &secure, "Can { can: 3 }"]
    );

    drop(opened);
    assert_eq!(next(&mut engine), (number, page::DESTROY, Vec::new()));
}

#[test]
fn an_engine_that_ends_takes_its_pages_with_it() {
    let (web, engine) = met();
    let kept = Arc::new(Kept::default());
    let page = web.open(&source(Start::Asset("start.html".into())), Arc::<Kept>::clone(&kept) as _);
    let page = page.unwrap();
    web.flush().unwrap();
    drop(engine);
    read_all(&web);
    assert_eq!(*kept.0.lock().unwrap(), ["lost"]);
    let _ = page.ask(&Ask::LoadRemote);
    assert!(page.flush().is_err());
}

#[test]
fn an_engine_that_says_nothing_is_not_waited_for_without_end() {
    let (ours, _theirs) = UnixStream::pair().unwrap();
    let why = Web::within(ours, Duration::from_millis(20)).unwrap_err();
    assert_eq!(why.kind(), io::ErrorKind::TimedOut);
    let (ours, theirs) = UnixStream::pair().unwrap();
    drop(theirs);
    assert!(Web::within(ours, Duration::from_secs(10)).is_err());
}

#[test]
fn who_empties_the_store_hears_when_it_is_empty() {
    let (web, mut engine) = met();
    let done = Arc::new(Mutex::new(Vec::new()));
    for name in ["first", "second"] {
        let done = Arc::clone(&done);
        web.clear(name, Box::new(move || done.lock().unwrap().push(name))).unwrap();
    }
    web.flush().unwrap();
    let (object, opcode, args) = next(&mut engine);
    // What pads a string to whole words is not held to be anything.
    let clear = [numbers(&[1]), string("first")].concat();
    assert_eq!((opcode, &args[..14]), (engine::CLEAR, &clear[..14]));
    let said = [2, 2, 1].map(|number| wire(object, engine::CLEARED, &numbers(&[number])));
    engine.write_all(&said.concat()).unwrap();
    read_all(&web);
    assert_eq!(*done.lock().unwrap(), ["second", "first"]);
}

#[test]
fn what_is_too_long_or_has_a_zero_byte_opens_nothing() {
    let (web, mut engine) = met();
    let kept = Arc::new(Kept::default());
    let ears = || Arc::<Kept>::clone(&kept) as Arc<dyn Ears>;
    let long = "x".repeat(crate::web::STRING_MOST + 1);
    assert!(web.open(&source(Start::Asset(long)), ears()).is_err());
    assert!(web.open(&source(Start::Asset("a\0b".into())), ears()).is_err());
    let mut many = source(Start::Asset("start.html".into()));
    many.sites = vec!["https://example.org".into(); ORIGINS_MOST + 1];
    assert!(web.open(&many, ears()).is_err());
    // Two strings in one message are shorter.
    let long = "x".repeat(STRINGS_MOST + 1);
    assert_eq!(web.set_place(&long, "Europe/Oslo"), Err(NotSent::TooLong));
    web.set_look(1, 0x00_12_34_56).unwrap();
    web.flush().unwrap();
    let first = next(&mut engine);
    assert_eq!((first.1, first.2), (engine::SET_LOOK, numbers(&[1, 0x00_12_34_56])));
}

/// A value of each kind of argument.
fn one(kind: ArgumentType, file: &File) -> Argument<ObjectId, RawFd> {
    match kind {
        ArgumentType::Uint => Argument::Uint(0),
        ArgumentType::Int => Argument::Int(-1),
        ArgumentType::Fixed => Argument::Fixed(0),
        ArgumentType::Str(_) => Argument::Str(Some(Box::new(c"text".to_owned()))),
        ArgumentType::Array => Argument::Array(Box::new(vec![1, 2, 3, 4])),
        ArgumentType::Fd => Argument::Fd(file.as_raw_fd()),
        kind => panic!("no page has a {kind:?}"),
    }
}

#[test]
fn every_event_of_the_table_is_told_with_its_arguments() {
    let file = File::open("/dev/null").unwrap();
    for (opcode, event) in PAGE.events.iter().enumerate() {
        let args = event.signature.iter().map(|kind| match one(*kind, &file) {
            Argument::Fd(_) => Argument::Fd(file.as_fd().try_clone_to_owned().unwrap()),
            Argument::Uint(number) => Argument::Uint(number),
            Argument::Int(number) => Argument::Int(number),
            Argument::Str(string) => Argument::Str(string),
            Argument::Array(bytes) => Argument::Array(bytes),
            _ => unreachable!("no event has another"),
        });
        let message = Message {
            sender_id: ObjectId::null(),
            opcode: u16::try_from(opcode).unwrap(),
            args: args.collect(),
        };
        let told = Told::from_sent(message);
        let told = format!("{:?}", told.unwrap_or_else(|| panic!("{} is lost", event.name)));
        let name: String = event.name.split('_').collect();
        assert!(told.to_lowercase().starts_with(&name), "{told} is no {name}");
    }
}

/// One of each request, but for the one that closes a page.
fn asks() -> Vec<Ask> {
    use crate::web::{Edit, Phase, Pick, Reply, ScrollSource, Step};
    let file = || File::open("/dev/null").unwrap();
    let text = || String::from("text");
    vec![
        Ask::SetSize { width: 640, height: 480, scale: 120 },
        Ask::SetScreen { width: 640, height: 480 },
        Ask::SetShown { shown: true },
        Ask::Frame { time: 1, interval: 2 },
        Ask::Release { buffer: 1 },
        Ask::Load { address: text() },
        Ask::LoadHtml { file: file(), size: 1, base: text() },
        Ask::Go { step: Step::Back },
        Ask::LoadRemote,
        Ask::Focus { focus: Focus::Given },
        Ask::Pointer { time: 1, x: 1.5, y: 2.5, modifiers: 0 },
        Ask::PointerLeft { time: 1 },
        Ask::Button { time: 1, button: 272, pressed: true, clicks: 1 },
        Ask::Scroll { time: 1, x: 0.0, y: 9.0, source: ScrollSource::Wheel, phase: Phase::Moved },
        Ask::Touch { time: 1, finger: 0, phase: Phase::Began, x: 1.0, y: 1.0 },
        Ask::Key {
            number: 1,
            time: 1,
            key: 30,
            symbol: 97,
            text: text(),
            pressed: true,
            modifiers: 0,
        },
        Ask::Compose { text: text(), begin: 0, end: 4 },
        Ask::Type { before: 0, after: 0, text: text() },
        Ask::Edit { edit: Edit::Copy },
        Ask::Offer { kind: text(), file: file(), size: 1 },
        Ask::OfferFile { name: text(), file: file() },
        Ask::Paste { plain: false },
        Ask::DragOver { x: 1.0, y: 1.0, allowed: 1, modifiers: 0 },
        Ask::DragLeft,
        Ask::Drop,
        Ask::DragEnded { done: 1 },
        Ask::Pick { menu: 1, pick: Pick::CopyLink },
        Ask::Find { text: text(), match_case: false },
        Ask::FindNext { backward: true },
        Ask::SetZoom { zoom: 100 },
        Ask::Print {
            number: 1,
            width: 595,
            height: 842,
            margin: 36,
            grounds: false,
            pages: text(),
        },
        Ask::Answer { question: 1, answer: Reply::Yes },
        Ask::AnswerText { question: 1, text: text() },
        Ask::AnswerName { question: 1, name: text(), password: text() },
        Ask::AnswerFiles { question: 1 },
        Ask::AnswerDownload { question: 1, file: file() },
        Ask::AnswerCall { question: 1, file: file(), size: 1 },
        Ask::RefuseCall { question: 1, words: text() },
        Ask::Post { file: file(), size: 1 },
        Ask::SetMuted { muted: true },
        Ask::SetDescribed { described: true },
        Ask::Act { node: 1, action: 0, argument: text() },
    ]
}

#[test]
fn every_request_is_sent_as_the_table_has_it() {
    let asks = asks();
    assert_eq!(asks.len(), PAGE.requests.len() - 1);
    for (ask, request) in asks.iter().zip(&PAGE.requests[1..]) {
        let (opcode, args) = ask.sent().unwrap();
        assert_eq!(PAGE.requests[usize::from(opcode)].name, request.name);
        let kinds: Vec<ArgumentType> = args.iter().map(Argument::get_type).collect();
        assert!(kinds.iter().zip(request.signature).all(|(one, other)| one.same_type(*other)));
        assert_eq!(kinds.len(), request.signature.len(), "{}", request.name);
    }
}

#[test]
fn a_file_holds_what_was_put_in_it_and_no_more_than_it_may() {
    let (file, size) = part::sealed(b"<p>Hello", 8).unwrap();
    let mut held = vec![0; usize::try_from(size).unwrap()];
    file.read_exact_at(&mut held, 0).unwrap();
    assert_eq!(held, b"<p>Hello");
    assert!(part::sealed(b"<p>Hello", 7).is_err());
}
