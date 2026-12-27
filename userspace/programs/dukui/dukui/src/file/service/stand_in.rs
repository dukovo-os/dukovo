// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A stand-in for docd(8), for tests: it speaks docd's words on a socket in
//! a folder of the test's, hands files over by links in a folder of its own,
//! and notes what it was asked. It says that a file may be another when the
//! test does.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, Read};
use std::net::Shutdown;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::fs::symlink;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread;

use file_work::apps::Answer;
use file_work::ask::{self, Answered, Asked, Hello, VERSION};
use file_work::said::{Group, Why};
use file_work::wire::{Reader, send};

use super::link::line;
use super::{Handed, Offered, Refused, Service, apps};
use crate::file::tests::Folder;

/// A stand-in, which ends with this.
pub(crate) struct StandIn {
    folder: Folder,
    shared: Arc<Shared>,
    /// It, as an app finds it.
    pub(crate) service: Arc<Service>,
}

struct Shared {
    documents: PathBuf,
    known: Mutex<Known>,
    /// An answer of the person's came.
    chosen: Condvar,
}

/// What it knows.
#[derive(Default)]
struct Known {
    asked: Vec<apps::Ask>,
    /// The files of each ticket, and whether they may be changed.
    tickets: HashMap<String, (Vec<PathBuf>, bool)>,
    /// How many tickets and files it gave.
    given: usize,
    /// What the person does with the next chooser.
    chosen: Option<Choice>,
    /// How many choosers closed before the person was done.
    closed: usize,
    /// The files that apps follow.
    followed: Vec<Followed>,
    /// Where the files were that are in the Trash.
    thrown: Vec<PathBuf>,
    ended: bool,
}

/// A file that an app follows: where the app finds it, the number of the
/// request, and the connection with a number of its own.
struct Followed {
    served: PathBuf,
    id: u32,
    link: UnixStream,
    conn: usize,
}

impl StandIn {
    /// A stand-in for the docd of an app in a sandbox, if `confined`, or of
    /// another program of the person's.
    pub(crate) fn new(confined: bool) -> StandIn {
        let folder = Folder::new();
        let (socket, documents) = (folder.0.join("socket"), folder.0.join("documents"));
        fs::create_dir(&documents).expect("a folder for the documents");
        let listener = UnixListener::bind(&socket).expect("a socket");
        let shared = Arc::new(Shared {
            documents: documents.clone(),
            known: Mutex::default(),
            chosen: Condvar::new(),
        });
        let serves = Arc::clone(&shared);
        thread::spawn(move || {
            for link in listener.incoming() {
                if serves.known().ended {
                    return;
                }
                let (link, serves) = (link.expect("a program"), Arc::clone(&serves));
                // A program that goes away has nothing to be told.
                thread::spawn(move || drop(serves.serve(&link)));
            }
        });
        let service = Service::at(socket, documents, confined);
        StandIn { folder, shared, service }
    }

    /// The file `name` of the person's, holding `bytes`.
    pub(crate) fn file(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.folder.0.join(name);
        fs::write(&path, bytes).expect("a file");
        path
    }

    /// Where the app finds the person's file at `path` that they opened with
    /// it.
    pub(crate) fn serves(&self, path: &Path) -> PathBuf {
        self.shared.serves(path).expect("a place for it")
    }

    /// What it was asked.
    pub(crate) fn asked(&self) -> Vec<apps::Ask> {
        self.shared.known().asked.clone()
    }

    /// The person chooses `files` in the chooser that is open or the next
    /// one, or docd refuses it.
    pub(crate) fn choose(&self, files: Choice) {
        self.shared.known().chosen = Some(files);
        self.shared.chosen.notify_all();
    }

    /// Whether the app follows the file that it finds at `served`.
    pub(crate) fn is_followed(&self, served: &Path) -> bool {
        self.shared.known().followed.iter().any(|one| one.served == served)
    }

    /// The file that the app finds at `served` may be another, or is followed
    /// no more, for this reason.
    pub(crate) fn tells(&self, served: &Path, over: Option<&Refused>) {
        let mut known = self.shared.known();
        for one in known.followed.iter().filter(|one| one.served == served) {
            let answer = over.cloned().map_or(Answer::Ok, Answer::Refused);
            says(&one.link, one.id, answer).expect("the app hears it");
        }
        known.followed.retain(|one| over.is_none() || one.served != served);
    }

    /// Another program moves the file that the app finds at `served` to the
    /// Trash.
    pub(crate) fn throws(&self, served: &Path) {
        fs::remove_file(served).expect("a file that is there");
        self.shared.known().thrown.push(served.to_owned());
    }

    /// Ends all connections on which files are followed, as a docd that
    /// ends does.
    pub(crate) fn lets_go(&self) {
        for one in self.shared.known().followed.drain(..) {
            let _ = one.link.shutdown(Shutdown::Both);
        }
    }

    /// How many choosers closed before the person was done with them.
    pub(crate) fn closed(&self) -> usize {
        self.shared.known().closed
    }
}

impl Drop for StandIn {
    fn drop(&mut self) {
        self.shared.known().ended = true;
        let _ = UnixStream::connect(self.folder.0.join("socket"));
    }
}

/// An answer, with the files whose descriptors come with it.
type Said = (Answer, Vec<File>);

/// What a program is told of the file at `path` that it finds at `served`,
/// with what it reads the file by.
fn row(served: &Path, path: &Path, change: bool) -> (Handed, Option<File>) {
    let text = |path: &Path| path.to_str().expect("a name in UTF-8").to_owned();
    let file = File::open(path).ok();
    let handed = Handed {
        path: text(served),
        place: Some(text(path)),
        folder: path.is_dir(),
        change,
        copy: false,
        descriptor: file.is_some(),
        owner: None,
    };
    (handed, file)
}

fn told(rows: Vec<(Handed, Option<File>)>) -> Said {
    let (rows, files): (Vec<_>, Vec<_>) = rows.into_iter().unzip();
    let files = files.into_iter().flatten().collect();
    (Answer::Handed(Group { rows, more: false }), files)
}

impl Shared {
    fn known(&self) -> MutexGuard<'_, Known> {
        self.known.lock().expect("no test panics as it holds this")
    }

    fn serve(self: Arc<Shared>, link: &UnixStream) -> io::Result<()> {
        let mut reader = Reader::default();
        let hello: Hello = next(&mut reader, link)?;
        assert_eq!(hello.version, VERSION);
        let asked: Asked = next(&mut reader, link)?;
        let ask::Ask::App(asks) = asked.ask else { panic!("asked {:?}", asked.ask) };
        let beside = match &asks {
            apps::Ask::Offer(offer) => {
                let made = |file: &&Offered| matches!(file, Offered::Made(_));
                reader.beside(offer.files.iter().filter(made).count())?
            }
            _ => Vec::new(),
        };
        self.known().asked.push(asks.clone());
        if let apps::Ask::Watch { file } = asks {
            return self.follows(&mut reader, link, (asked.id, file));
        }
        let (answer, files) = match asks {
            apps::Ask::Offer(offer) => (self.offered(offer.files, beside, offer.change)?, vec![]),
            apps::Ask::Take { ticket, change } => {
                let taken = self.known().tickets.remove(&ticket);
                match taken {
                    Some((files, may)) => self.handed(&files, change && may)?,
                    None => (Answer::Refused(Refused::NoTicket), vec![]),
                }
            }
            apps::Ask::Again { files } => {
                let again = |served| {
                    let served = PathBuf::from(served);
                    Ok(row(&served, &fs::canonicalize(&served)?, false))
                };
                told(files.into_iter().map(again).collect::<io::Result<_>>()?)
            }
            apps::Ask::Choose(_) => match self.chosen(link)? {
                Ok(files) => self.handed(&files, true)?,
                Err(why) => (Answer::Refused(why), vec![]),
            },
            apps::Ask::InTrash { file } => {
                let is_there = self.known().thrown.contains(&PathBuf::from(file));
                let none = Answer::Refused(Refused::Failed(Why::Missing));
                (if is_there { Answer::Ok } else { none }, vec![])
            }
            other => panic!("asked {other:?}"),
        };
        let mut lines = line(&Hello { version: VERSION })?;
        lines.extend(line(&Answered { id: asked.id, answer: ask::Answer::App(answer) })?);
        let beside: Vec<BorrowedFd<'_>> = files.iter().map(AsFd::as_fd).collect();
        send(link, &lines, &beside)
    }

    /// Takes that the program at `link` follows `first`, with the number of
    /// its request, and what more it asks there.
    fn follows(
        &self,
        reader: &mut Reader,
        link: &UnixStream,
        first: (u32, String),
    ) -> io::Result<()> {
        send(link, &line(&Hello { version: VERSION })?, &[])?;
        let conn = {
            let mut known = self.known();
            known.given += 1;
            known.given
        };
        let mut asks = Some(first);
        loop {
            if let Some((id, file)) = asks.take() {
                let (served, link) = (file.into(), link.try_clone()?);
                says(&link, id, Answer::Ok)?;
                self.known().followed.push(Followed { served, id, link, conn });
            }
            let Ok(asked) = next::<Asked>(reader, link) else {
                self.known().followed.retain(|one| one.conn != conn);
                return Ok(());
            };
            match asked.ask {
                ask::Ask::App(apps::Ask::Watch { file }) => asks = Some((asked.id, file)),
                ask::Ask::Close => {
                    let is_it = |one: &Followed| one.conn == conn && one.id == asked.id;
                    self.known().followed.retain(|one| !is_it(one));
                }
                other => panic!("asked {other:?}"),
            }
        }
    }

    /// A ticket for `files`, those that a program made read from `beside`.
    fn offered(
        &self,
        files: Vec<Offered>,
        beside: Vec<OwnedFd>,
        change: bool,
    ) -> io::Result<Answer> {
        let mut beside = beside.into_iter().map(File::from);
        let mut paths = Vec::new();
        for file in files {
            paths.push(match file {
                Offered::At(path) => fs::canonicalize(path)?,
                Offered::Made(name) => {
                    let mut bytes = Vec::new();
                    beside.next().expect("a descriptor for it").read_to_end(&mut bytes)?;
                    let copy = self.documents.with_file_name(name);
                    fs::write(&copy, bytes)?;
                    copy
                }
            });
        }
        let mut known = self.known();
        known.given += 1;
        let ticket = format!("ticket-{}", known.given);
        known.tickets.insert(ticket.clone(), (paths, change));
        Ok(Answer::Ticket(ticket))
    }

    /// The files at `paths`, in the program's hands.
    fn handed(&self, paths: &[PathBuf], change: bool) -> io::Result<Said> {
        let handed = |path: &PathBuf| Ok(row(&self.serves(path)?, path, change));
        Ok(told(paths.iter().map(handed).collect::<io::Result<_>>()?))
    }

    /// Where a program finds the file at `path` from now on.
    fn serves(&self, path: &Path) -> io::Result<PathBuf> {
        let number = {
            let mut known = self.known();
            known.given += 1;
            known.given
        };
        let served = self.documents.join(number.to_string());
        fs::create_dir(&served)?;
        let served = served.join(path.file_name().expect("a file"));
        symlink(path, &served)?;
        Ok(served)
    }

    /// What the person does with the chooser of the program at `link`: they
    /// choose nothing if it closes the chooser.
    fn chosen(self: &Arc<Shared>, link: &UnixStream) -> io::Result<Choice> {
        let (shared, mut gone) = (Arc::clone(self), link.try_clone()?);
        let done = Arc::new(AtomicBool::new(false));
        let answered = Arc::clone(&done);
        thread::spawn(move || {
            // It says no more: what ends the read is that it closed.
            let _ = gone.read(&mut [0]);
            let mut known = shared.known();
            if !answered.load(Ordering::Relaxed) {
                known.closed += 1;
                known.chosen = Some(Ok(Vec::new()));
                shared.chosen.notify_all();
            }
        });
        let mut known = self
            .chosen
            .wait_while(self.known(), |known| known.chosen.is_none())
            .expect("no test panics as it holds this");
        done.store(true, Ordering::Relaxed);
        Ok(known.chosen.take().expect("it was waited for"))
    }
}

/// What the person does with a chooser: they choose files, or docd refuses.
type Choice = Result<Vec<PathBuf>, Refused>;

/// Says `answer` to the request `id` of the program at `link`.
fn says(link: &UnixStream, id: u32, answer: Answer) -> io::Result<()> {
    send(link, &line(&Answered { id, answer: ask::Answer::App(answer) })?, &[])
}

/// The next thing the program at `link` says.
fn next<T: serde::de::DeserializeOwned>(reader: &mut Reader, link: &UnixStream) -> io::Result<T> {
    loop {
        if let Some(line) = reader.line()? {
            return Ok(serde_json::from_slice(line)?);
        }
        if !reader.receive(link)? {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
    }
}
