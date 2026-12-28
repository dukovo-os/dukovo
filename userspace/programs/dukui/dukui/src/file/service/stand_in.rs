// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A stand-in for docd(8), for tests: it speaks docd's words on a socket in
//! a folder of the test's, hands files over by links in a folder of its own,
//! and notes what it was asked.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, Read};
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::fs::symlink;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread;

use file_work::apps::Answer;
use file_work::ask::{self, Answered, Asked, Hello, VERSION};
use file_work::said::Group;
use file_work::wire::{Reader, send};
use file_work::write::{Mistake, NoSave, Saving};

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
    /// Who sent each link, by its number.
    senders: HashMap<String, apps::Sender>,
    /// How many tickets and files it gave.
    given: usize,
    /// What the person does with the next chooser.
    chosen: Option<Choice>,
    /// How many choosers closed before the person was done.
    closed: usize,
    /// How the files it hands over can be saved.
    saves: Saving,
    /// The texts that came to be written or checked.
    texts: Vec<Vec<u8>>,
    /// Why no text is written, if none is.
    keeps: Option<NoSave>,
    ended: bool,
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

    /// Has the files that it hands over be saved as `saves` says, and no text
    /// written if it says why.
    pub(crate) fn saves(&self, saves: Saving, keeps: Option<NoSave>) {
        let mut known = self.shared.known();
        (known.saves, known.keeps) = (saves, keeps);
    }

    /// The texts that came to be written or checked.
    pub(crate) fn texts(&self) -> Vec<Vec<u8>> {
        self.shared.known().texts.clone()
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
        saves: Saving::Freely,
    };
    (handed, file)
}

impl Shared {
    /// What a program is told of files, each saved as the test says.
    fn told(&self, rows: Vec<(Handed, Option<File>)>) -> Said {
        let (mut rows, files): (Vec<_>, Vec<_>) = rows.into_iter().unzip();
        rows.iter_mut().for_each(|row| row.saves = self.known().saves.clone());
        let files = files.into_iter().flatten().collect();
        (Answer::Handed(Group { rows, more: false }), files)
    }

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
            asks => reader.beside(asks.beside())?,
        };
        self.known().asked.push(asks.clone());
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
                self.told(files.into_iter().map(again).collect::<io::Result<_>>()?)
            }
            apps::Ask::Choose(_) => match self.chosen(link)? {
                Ok(files) => self.handed(&files, true)?,
                Err(why) => (Answer::Refused(why), vec![]),
            },
            // docd knows an app's files by what is in its hands.
            apps::Ask::Show { file, .. } if Path::new(&file).starts_with(&self.documents) => {
                (Answer::Ok, vec![])
            }
            apps::Ask::Show { .. } => (Answer::Refused(Refused::NotYours), vec![]),
            apps::Ask::Link { link, .. } if link.starts_with("mailto:") => (Answer::Ok, vec![]),
            apps::Ask::Link { .. } => (Answer::Refused(Refused::NoApp), vec![]),
            apps::Ask::SentBy { sent } => match self.known().senders.remove(&sent) {
                Some(sender) => (Answer::SentBy(sender), vec![]),
                None => (Answer::Refused(Refused::NoTicket), vec![]),
            },
            apps::Ask::Page { .. } => (Answer::Ok, vec![]),
            apps::Ask::Write { file, .. } => (self.written(beside, Some(&file))?, vec![]),
            apps::Ask::Unwrite { .. } => (self.written(beside, None)?, vec![]),
            apps::Ask::Check(_) => {
                self.keep_text(beside)?;
                let words = "it has no such key".to_owned();
                let mistake = Mistake { line: Some(3), column: None, words };
                (Answer::Checked(vec![mistake]), vec![])
            }
            other => panic!("asked {other:?}"),
        };
        let mut lines = line(&Hello { version: VERSION })?;
        lines.extend(line(&Answered { id: asked.id, answer: ask::Answer::App(answer) })?);
        let beside: Vec<BorrowedFd<'_>> = files.iter().map(AsFd::as_fd).collect();
        send(link, &lines, &beside)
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

    /// Keeps the text that came, and gives it.
    fn keep_text(&self, beside: Vec<OwnedFd>) -> io::Result<Vec<u8>> {
        let mut text = Vec::new();
        for file in beside {
            assert!(sysapi::memory::is_sealed(file.as_fd()));
            let mut file = File::from(file);
            io::Seek::rewind(&mut file)?;
            file.read_to_end(&mut text)?;
        }
        self.known().texts.push(text.clone());
        Ok(text)
    }

    /// Writes the text that came as the `file`, unless it is to keep that.
    fn written(&self, beside: Vec<OwnedFd>, file: Option<&str>) -> io::Result<Answer> {
        let text = self.keep_text(beside)?;
        if let Some(why) = self.known().keeps.clone() {
            return Ok(Answer::NotWritten(why));
        }
        if let Some(file) = file {
            fs::write(file, text)?;
        }
        Ok(Answer::Written(self.known().texts.len() as u64))
    }

    /// The files at `paths`, in the program's hands.
    fn handed(&self, paths: &[PathBuf], change: bool) -> io::Result<Said> {
        let handed = |path: &PathBuf| Ok(row(&self.serves(path)?, path, change));
        Ok(self.told(paths.iter().map(handed).collect::<io::Result<_>>()?))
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
