// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the thread of a search tells, with no findd and with one that says
//! what a test wants.

use std::collections::BTreeMap;
use std::io::BufReader;
use std::os::unix::net::{UnixListener, UnixStream};
use std::pin::Pin;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use file_work::lines;
use finding::ask::{Answer, Answered, Ask, Asked, Done, Find, Hello, Row, VERSION};
use finding::class::Class;
use finding::lines::Line as Shown;
use finding::order::Why;
use futures_core::Stream;
use tokio::runtime::{Builder, Runtime};

use crate::language::Language;
use crate::list::item::{FoundIn, Item};
use crate::list::line::{self, Line};
use crate::list::news::{Change, News, Told};
use crate::list::{Phase, Source};
use crate::names::Name;
use crate::order::{Column, Order};
use crate::scratch::Scratch;
use crate::search::{Finder, Progress, Search, Within};

/// A test that waits for longer has failed.
const PATIENCE: Duration = Duration::from_secs(20);

/// Stands for the window: it has the rows as it was told of them.
struct Window {
    line: Arc<Line>,
    news: Pin<Box<dyn Stream<Item = News> + Send>>,
    /// The news keeps an alarm on its clock from one to the next.
    runtime: Runtime,
    rows: BTreeMap<String, Arc<Item>>,
    /// Every row that was told of, in that order: with a minus once it was
    /// gone.
    told: Vec<String>,
    progress: Vec<Progress>,
    facts: Vec<(usize, usize)>,
    is_ready: bool,
    top: String,
}

impl Window {
    /// A window that searches in `folder`.
    fn new(folder: &Scratch) -> Window {
        let top = folder.path("");
        let line = Arc::new(Line::new(Language::new("en-US"), Order::BEST, false));
        line.look_for(Arc::new(Search::from(top.as_str())));
        let finder = Finder { socket: folder.path(".find").into(), home: top.clone() };
        let news = Box::pin(line::start(&line, Source::Search(finder)));
        let mut window = Window {
            line,
            news,
            runtime: Builder::new_current_thread().enable_time().build().unwrap(),
            rows: BTreeMap::new(),
            told: Vec::new(),
            progress: Vec::new(),
            facts: Vec::new(),
            is_ready: false,
            top,
        };
        // Nothing is typed yet, so there is nothing to find.
        assert_eq!(window.until_done().found, 0);
        window
    }

    fn search(&self) -> Search {
        Search::from(self.top.as_str())
    }

    fn types(&mut self, typed: &str) {
        self.look_for(Search { typed: typed.into(), ..self.search() });
    }

    fn look_for(&mut self, search: Search) {
        self.is_ready = false;
        self.line.look_for(Arc::new(search));
    }

    fn sees(&self, names: &[&str]) {
        let path = |name: &&str| Name::from(format!("{}/{name}", self.top));
        self.line.want(names.iter().map(path).collect());
    }

    /// Hears news until `there` says that what was waited for is there.
    fn until(&mut self, there: impl Fn(&Window) -> bool) {
        while !there(self) {
            let news = &mut self.news;
            let next = std::future::poll_fn(|context| news.as_mut().poll_next(context));
            let next = async { tokio::time::timeout(PATIENCE, next).await };
            let News(told) = self.runtime.block_on(next).expect("nothing was told").unwrap();
            self.hear(&told);
        }
    }

    fn hear(&mut self, told: &Told) {
        let short = |key: &Name| key[self.top.len() + 1..].to_owned();
        match told {
            Told::Rows { changes, .. } => {
                for change in changes {
                    match change {
                        Change::Here(item) => {
                            self.told.push(short(&item.key));
                            self.rows.insert(short(&item.key), Arc::clone(item));
                        }
                        Change::Gone(key) => {
                            self.told.push(format!("-{}", short(key)));
                            self.rows.remove(&short(key)).expect("a row that goes was there");
                        }
                    }
                }
            }
            Told::Phase(phase) => self.is_ready |= *phase == Phase::Ready,
            Told::Search(progress) => self.progress.push(progress.clone()),
            Told::Facts(there, of) => self.facts.push((*there, *of)),
            Told::Only(_) | Told::Inside(_) | Told::About(..) => {}
        }
    }

    fn until_done(&mut self) -> &Progress {
        self.until(|window| window.is_ready);
        self.progress.last().expect("how it went is told before it is ready")
    }

    fn names(&self) -> String {
        self.rows.keys().map(String::as_str).collect::<Vec<_>>().join(", ")
    }

    fn found_in(&self, name: &str) -> FoundIn {
        self.rows[name].found.as_ref().expect("a row of a search").at
    }
}

/// Serves the socket in `folder` as findd does. `says` gives the answers to
/// each question after the pause before each; with none the connection
/// ends.
fn findd(folder: &Scratch, says: impl Fn(&Ask) -> Vec<(u64, Answer)> + Send + Sync + 'static) {
    let socket = UnixListener::bind(folder.path(".find")).unwrap();
    let says = Arc::new(says);
    // Both end with the test's process.
    thread::spawn(move || {
        for stream in socket.incoming().flatten() {
            let says = Arc::clone(&says);
            // The other end may be gone at any time.
            thread::spawn(move || serve(&stream, &*says).ok());
        }
    });
}

fn serve(stream: &UnixStream, says: &dyn Fn(&Ask) -> Vec<(u64, Answer)>) -> std::io::Result<()> {
    let (mut hears, mut tells) = (BufReader::new(stream), stream);
    let _: Option<Hello> = lines::read(&mut hears)?;
    lines::write(&mut tells, &Hello { version: VERSION })?;
    while let Some(Asked { id, ask }) = lines::read(&mut hears)? {
        let answers = says(&ask);
        if answers.is_empty() {
            return Ok(());
        }
        for (pause, answer) in answers {
            thread::sleep(Duration::from_millis(pause));
            lines::write(&mut tells, &Answered { id, answer })?;
        }
    }
    Ok(())
}

fn row(folder: &str, name: &str, why: Why) -> Row {
    let path = format!("{folder}/{name}");
    Row { path, class: Class::of(name), size: 1, changed: 7, why, opened: 0 }
}

fn done(found: u64) -> (u64, Answer) {
    (0, Answer::Done(Done { found, ..Done::default() }))
}

#[test]
fn without_findd_the_folders_are_looked_through_here() {
    let folder = Scratch::new();
    folder.folder("house");
    folder.folder(".old");
    folder.write("tax.txt", "nothing");
    folder.write("house/tax 2026.txt", "nothing");
    folder.write("house/notes.txt", "one\nthe tax papers\n");
    folder.write(".old/tax.txt", "");
    let mut window = Window::new(&folder);
    window.types("tax");
    let progress = window.until_done().clone();
    assert_eq!(window.names(), "house/tax 2026.txt, tax.txt");
    assert_eq!((progress.is_done, progress.found), (true, 2));
    assert_eq!(progress.walked, [folder.path("")]);
    assert_eq!(window.found_in("tax.txt"), FoundIn::Here);
    assert_eq!(window.found_in("house/tax 2026.txt"), FoundIn::Below);
    let item = &window.rows["house/tax 2026.txt"];
    assert_eq!((&*item.name, item.size()), ("tax 2026.txt", Some(7)));
    assert_eq!(item.path("/elsewhere"), folder.path("house/tax 2026.txt"));

    let reads = Search { typed: "tax".into(), reads: true, hidden: true, ..window.search() };
    window.look_for(reads);
    window.until_done();
    let all = ".old/tax.txt, house/notes.txt, house/tax 2026.txt, tax.txt";
    assert_eq!(window.names(), all);
    assert!(!window.rows[".old/tax.txt"].hidden, "what is found is shown");
    window.sees(&["house/notes.txt"]);
    let line = |window: &Window| -> Option<(String, String)> {
        let line = window.rows["house/notes.txt"].found.as_ref()?.line.clone()?;
        let Shown { text, hits } = line;
        let marked = hits.iter().map(|hit| &text[hit.start as usize..hit.end as usize]).collect();
        Some((text, marked))
    };
    window.until(|window| line(window).is_some());
    assert_eq!(line(&window), Some(("the tax papers".into(), "tax".into())));
}

#[test]
fn the_rows_stay_until_those_of_the_next_letter_are_there() {
    let folder = Scratch::new();
    for name in ["tax.txt", "taxi.txt", "toast.txt"] {
        folder.write(name, "x");
    }
    let top = folder.path("");
    findd(&folder, move |ask| {
        let Ask::Find(find) = ask else { return vec![done(0)] };
        let names: &[&str] = match &*find.question.words[0].text {
            "t" => &["tax.txt", "taxi.txt", "toast.txt"],
            _ => &["tax.txt", "taxi.txt"],
        };
        let rows = |names: &[&str]| {
            Answer::Found(names.iter().map(|name| row(&top, name, Why::Begins)).collect())
        };
        // It comes in two parts, as names and what is inside do.
        vec![(10, rows(&names[..1])), (10, rows(&names[1..])), done(names.len() as u64)]
    });
    let mut window = Window::new(&folder);
    window.types("t");
    window.until_done();
    assert_eq!(window.names(), "tax.txt, taxi.txt, toast.txt");
    window.told.clear();
    window.types("ta");
    let progress = window.until_done().clone();
    assert_eq!(window.told, ["-toast.txt"], "what fits both is not told again");
    assert_eq!((progress.found, progress.walked.len()), (2, 0));
    assert!(progress.took >= Duration::from_millis(20));
    // An empty question finds nothing, and asks nobody.
    window.types("");
    assert_eq!(window.until_done().found, 0);
    assert_eq!(window.names(), "");
}

#[test]
fn when_there_are_many_the_first_show_and_then_all() {
    let folder = Scratch::new();
    let names: Vec<String> = (0..700).map(|at| format!("tax {at:03}")).collect();
    names.iter().for_each(|name| folder.write(name, ""));
    let top = folder.path("");
    findd(&folder, move |ask| {
        let Ask::Find(Find { most, .. }) = ask else { return vec![done(0)] };
        let first = names.iter().take(*most as usize);
        let rows = first.map(|name| row(&top, name, Why::Begins)).collect();
        vec![(0, Answer::Found(rows)), done(700)]
    });
    let mut window = Window::new(&folder);
    window.types("tax");
    window.until(|window| !window.rows.is_empty());
    assert_eq!(window.rows.len(), 500);
    assert_eq!(window.until_done().found, 700);
    assert_eq!((window.rows.len(), window.told.len()), (700, 700));
    let is_done = window.progress.iter().filter(|progress| progress.is_done).count();
    assert_eq!(is_done, 2, "for no letters, and once all are there");
    // The disk is asked for each of them once the order needs it.
    window.line.want_for(Order::default().sorted_by(Column::Size));
    window.until(|window| window.facts.last().is_some_and(|(there, of)| there == of));
    assert!(window.rows.values().all(|item| item.facts.is_some()));
}

#[test]
fn a_file_that_the_index_still_has_does_not_show() {
    let folder = Scratch::new();
    folder.write("tax.txt", "x");
    let top = folder.path("");
    findd(&folder, move |_| {
        let rows = ["tax.txt", "tax gone.txt", "gone/tax.txt"];
        let rows = rows.map(|name| row(&top, name, Why::Begins)).to_vec();
        vec![(0, Answer::Found(rows)), done(3)]
    });
    let mut window = Window::new(&folder);
    window.types("tax");
    assert_eq!(window.until_done().found, 1);
    assert_eq!(window.told, ["tax.txt"]);
}

#[test]
fn a_findd_that_ends_at_each_question_is_not_asked_forever() {
    let folder = Scratch::new();
    folder.write("tax.txt", "x");
    findd(&folder, |_| Vec::new());
    let mut window = Window::new(&folder);
    window.types("tax");
    assert_eq!(window.until_done().walked, [folder.path("")]);
    assert_eq!(window.names(), "tax.txt");
}

#[test]
fn a_findd_that_ended_is_asked_again_and_what_is_done_with_a_file_shows() {
    let folder = Scratch::new();
    folder.write("tax.txt", "x");
    let top = folder.path("");
    let asked = std::sync::atomic::AtomicU32::new(0);
    findd(&folder, move |_| {
        if asked.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 {
            return Vec::new();
        }
        let names = ["tax.txt", "tax 2.txt"].into_iter();
        let there = names.filter(|name| std::fs::exists(format!("{top}/{name}")).unwrap());
        let rows: Vec<Row> = there.map(|name| row(&top, name, Why::Begins)).collect();
        let count = rows.len() as u64;
        vec![(0, Answer::Found(rows)), done(count)]
    });
    let mut window = Window::new(&folder);
    window.types("tax");
    window.until_done();
    assert_eq!(window.names(), "tax.txt");
    // The window knows of the name that went, and the index of the new one.
    folder.rename("tax.txt", "tax 2.txt");
    window.line.look_at([Name::from(folder.path("tax.txt"))]);
    window.until(|window| window.names() == "tax 2.txt");
    assert_eq!(window.told, ["tax.txt", "-tax.txt", "tax 2.txt"]);
}

#[test]
fn a_search_that_is_ended_keeps_what_it_found() {
    let folder = Scratch::new();
    folder.write("tax.txt", "x");
    let top = folder.path("");
    findd(&folder, move |_| {
        let looking = |seen| (1, Answer::Looking { folder: "/volumes/STICK".into(), seen });
        let found = Answer::Found(vec![row(&top, "tax.txt", Why::Inside)]);
        std::iter::once((0, found)).chain((0..60_000).map(looking)).collect()
    });
    let mut window = Window::new(&folder);
    window.look_for(Search { typed: "tax".into(), within: Within::Everywhere, ..window.search() });
    window.until(|window| window.progress.last().is_some_and(|last| last.looking.is_some()));
    assert_eq!(window.names(), "tax.txt");
    assert!(!window.is_ready);
    window.line.end_search();
    let progress = window.until_done();
    assert!(progress.is_done && progress.is_stopped);
    assert_eq!((window.names().as_str(), window.found_in("tax.txt")), ("tax.txt", FoundIn::Inside));
}

#[test]
fn a_search_that_is_ended_while_all_files_come_keeps_the_first() {
    let folder = Scratch::new();
    let names: Vec<String> = (0..600).map(|at| format!("tax {at:03}")).collect();
    names.iter().for_each(|name| folder.write(name, ""));
    let top = folder.path("");
    findd(&folder, move |ask| {
        let Ask::Find(Find { most, .. }) = ask else { return vec![done(0)] };
        let looking = |seen| (1, Answer::Looking { folder: "/volumes/STICK".into(), seen });
        if *most > 500 {
            return (0..60_000).map(looking).collect();
        }
        let first = names.iter().take(500);
        let rows = first.map(|name| row(&top, name, Why::Begins)).collect();
        vec![(0, Answer::Found(rows)), done(600)]
    });
    let mut window = Window::new(&folder);
    window.types("tax");
    window.until(|window| window.progress.last().is_some_and(|last| last.looking.is_some()));
    window.line.end_search();
    let progress = window.until_done().clone();
    assert_eq!((progress.is_stopped, progress.found, window.rows.len()), (true, 500, 500));
    // Asked for once more, it looks again and says so.
    window.line.read_again();
    window.until(|window| !window.progress.last().unwrap().is_done);
    assert!(!window.progress.last().unwrap().is_stopped);
    assert_eq!(window.rows.len(), 500);
}
