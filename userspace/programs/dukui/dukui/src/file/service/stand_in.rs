// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A stand-in for docd(8), for tests: it speaks docd's words on a socket in
//! a folder of the test's, hands files over by copies in a folder of its own,
//! and notes what it was asked. A copy has another number than the person's
//! file, as what docd serves has, and shows what is on the disk when the test
//! writes it with [`StandIn::write`] or says that it may be another. What an
//! app saves is copied into a new file, which keeps its time in steps of two
//! seconds, as a stick does.

use std::collections::HashMap;
use std::fmt;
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
use std::time::{Duration, UNIX_EPOCH};

use file_work::apps::{Answer, How};
use file_work::ask::{self, Answered, Asked, Hello, VERSION};
use file_work::said::{Group, Why};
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
    /// Where apps find the person's files, and where those are.
    served: Vec<(PathBuf, PathBuf)>,
    /// What goes wrong with the next save.
    fails: Option<Fails>,
    /// What the person does with the next chooser.
    chosen: Option<Choice>,
    /// How many choosers closed before the person was done.
    closed: usize,
    /// The files that apps follow.
    followed: Vec<Followed>,
    /// Where the files were that are in the Trash.
    thrown: Vec<PathBuf>,
    /// The folders that an app works in at their own paths, and why it does
    /// not at its next start.
    in_place: HashMap<PathBuf, Option<Refused>>,
    /// What came to be kept that the person left out of a file.
    left_out: Vec<String>,
    /// How the files it hands over can be saved.
    saves: Saving,
    /// The texts that came to be written or checked.
    texts: Vec<Vec<u8>>,
    /// Why no text is written, if none is.
    keeps: Option<NoSave>,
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

/// How a save goes wrong.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Fails {
    /// Another program writes this to the file while the new one is copied
    /// to its drive.
    Late(&'static [u8]),
    /// The file is in its place, and the drive refuses the last step.
    Unsure,
}

/// How an app's rename goes, as docd does it.
pub(super) struct Saves(Arc<Shared>);

impl fmt::Debug for Saves {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Saves").finish_non_exhaustive()
    }
}

impl Saves {
    /// Copies what the app `made` over the person's file that it finds at
    /// `served`.
    pub(super) fn save(&self, made: &Path, served: &Path) -> io::Result<()> {
        let (theirs, fails) = {
            let mut known = self.0.known();
            let theirs = known.served.iter().find(|(at, _)| at == served);
            (theirs.expect("a file that it serves").1.clone(), known.fails.take())
        };
        if let Some(Fails::Late(other)) = fails {
            fs::write(&theirs, other)?;
            Shared::shows(served, &theirs)?;
            return Err(io::Error::from_raw_os_error(libc::EBUSY));
        }
        // A new file, whose number no other has while the old one is there.
        let part = theirs.with_extension("part");
        fs::copy(made, &part)?;
        let file = File::options().write(true).open(&part)?;
        let since = file.metadata()?.modified()?.duration_since(UNIX_EPOCH).unwrap_or_default();
        file.set_modified(UNIX_EPOCH + Duration::from_secs(since.as_secs() / 2 * 2))?;
        fs::rename(&part, &theirs)?;
        Shared::shows(served, &theirs)?;
        if let Some(Fails::Unsure) = fails {
            return Err(io::Error::from_raw_os_error(libc::EIO));
        }
        fs::remove_file(made)
    }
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
        service.saves.set(Saves(Arc::clone(&shared))).expect("a service of its own");
        StandIn { folder, shared, service }
    }

    /// The file `name` of the person's, holding `bytes`.
    pub(crate) fn file(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.folder.0.join(name);
        fs::write(&path, bytes).expect("a file");
        path
    }

    /// Another program writes `bytes` to the person's file at `path`.
    pub(crate) fn write(&self, path: &Path, bytes: &[u8]) {
        fs::write(path, bytes).expect("a file");
        let served = self.shared.known().served.clone();
        for (served, _) in served.iter().filter(|(_, theirs)| theirs == path) {
            Shared::shows(served, path).expect("a place for it");
        }
    }

    /// The app works in the folder at `folder`, and is refused at its next
    /// start for the reason `why`, if there is one.
    pub(crate) fn has_in_place(&self, folder: &Path, why: Option<Refused>) {
        self.shared.known().in_place.insert(folder.to_owned(), why);
    }

    /// The next save goes wrong, in this way.
    pub(crate) fn fails(&self, how: Fails) {
        self.shared.known().fails = Some(how);
    }

    /// Ends, and starts again: each file that it serves has another number
    /// from then on, and what an app has open still says that it has a name.
    pub(crate) fn starts_again(&self) {
        let served = self.shared.known().served.clone();
        for (number, (served, theirs)) in served.iter().enumerate() {
            let before = self.folder.0.join(format!("before-{number}"));
            fs::rename(served, before).expect("a file that is there");
            Shared::shows(served, theirs).expect("a place for it");
        }
        self.lets_go();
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
    /// one, or docd refuses it. For a sign-in the first of them is what is
    /// added to the callback, and none is that the person canceled it.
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
        self.shared.looks(served);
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
        let mut known = self.shared.known();
        known.served.retain(|(at, _)| at != served);
        known.thrown.push(served.to_owned());
    }

    /// What it was given to keep that the person left out of a file.
    pub(crate) fn left_out(&self) -> Vec<String> {
        self.shared.known().left_out.clone()
    }

    /// Ends all connections on which files are followed, as a docd that
    /// ends does.
    pub(crate) fn lets_go(&self) {
        let served = self.shared.known().served.clone();
        served.iter().for_each(|(served, _)| self.shared.looks(served));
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
    let file = File::open(path).ok();
    let handed = Handed {
        path: text(served).to_owned(),
        place: Some(text(path).to_owned()),
        folder: path.is_dir(),
        change,
        copy: false,
        descriptor: file.is_some(),
        owner: None,
        saves: Saving::Freely,
    };
    (handed, file)
}

fn text(path: &Path) -> &str {
    path.to_str().expect("a name in UTF-8")
}

/// What an app is told of the folder at `path` that it works in.
fn in_place(path: &Path) -> Answer {
    let (handed, _) = row(path, path, true);
    let handed = Handed { place: None, descriptor: false, ..handed };
    Answer::Handed(Group { rows: vec![handed], more: false })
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
        let beside = reader.beside(asks.beside())?;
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
            apps::Ask::Again { files } if !files[0].starts_with(text(&self.documents)) => {
                let folder = PathBuf::from(&files[0]);
                match self.known().in_place.get(&folder) {
                    Some(None) => (in_place(&folder), vec![]),
                    Some(Some(why)) => (Answer::Refused(why.clone()), vec![]),
                    None => (Answer::Refused(Refused::NotYours), vec![]),
                }
            }
            apps::Ask::LetGo { files } => {
                self.known()
                    .in_place
                    .retain(|folder, _| !files.iter().any(|its| text(folder) == its));
                (Answer::Ok, vec![])
            }
            apps::Ask::Again { files } => {
                let again = |served| {
                    let served = PathBuf::from(served);
                    Ok(row(&served, &self.theirs(&served)?, false))
                };
                self.told(files.into_iter().map(again).collect::<io::Result<_>>()?)
            }
            apps::Ask::Choose(choose) => match self.chosen(link)? {
                Ok(files) if choose.how == How::FolderInPlace && !files.is_empty() => {
                    self.known().in_place.insert(files[0].clone(), None);
                    (in_place(&files[0]), vec![])
                }
                Ok(files) => self.handed(&files, true)?,
                Err(why) => (Answer::Refused(why), vec![]),
            },
            apps::Ask::Keep { .. } => {
                let kept = beside.into_iter().map(|one| io::read_to_string(File::from(one)));
                let kept = kept.collect::<io::Result<Vec<_>>>()?;
                self.known().left_out.extend(kept);
                (Answer::Ok, vec![])
            }
            apps::Ask::InTrash { file } => {
                let is_there = self.known().thrown.contains(&PathBuf::from(file));
                let none = Answer::Refused(Refused::Failed(Why::Missing));
                (if is_there { Answer::Ok } else { none }, vec![])
            }
            apps::Ask::SignIn(sign_in) => match self.chosen(link)? {
                Ok(files) => {
                    let added = files.first().map(|added| added.to_string_lossy().into_owned());
                    (Answer::SignedIn(added.map(|added| sign_in.callback + &added)), vec![])
                }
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
                Offered::At(path) => self.theirs(Path::new(&path))?,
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
            let place = self.theirs(Path::new(file))?;
            fs::write(place, text)?;
            self.looks(Path::new(file));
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
        if path.is_dir() {
            symlink(path, &served)?;
            return Ok(served);
        }
        Shared::shows(&served, path)?;
        self.known().served.push((served.clone(), path.to_owned()));
        Ok(served)
    }

    /// The person's file that a program finds at `path`, there or where the
    /// file is.
    fn theirs(&self, path: &Path) -> io::Result<PathBuf> {
        let theirs = self.known().served.iter().find(|(served, _)| served == path).cloned();
        theirs.map_or_else(|| fs::canonicalize(path), |(_, theirs)| Ok(theirs))
    }

    /// Has what a program finds at `served` be what the file `theirs` is, in
    /// the same file if there is one. A name that the person chose to save to
    /// has none yet.
    fn shows(served: &Path, theirs: &Path) -> io::Result<()> {
        if !theirs.exists() {
            return Ok(());
        }
        fs::write(served, fs::read(theirs)?)?;
        let modified = fs::metadata(theirs)?.modified()?;
        File::options().write(true).open(served)?.set_modified(modified)
    }

    /// Looks at the disk for what a program finds at `served`, if it serves
    /// a file there.
    fn looks(&self, served: &Path) {
        let theirs = self.known().served.iter().find(|(at, _)| at == served).cloned();
        if let Some((_, theirs)) = theirs {
            Shared::shows(served, &theirs).expect("a file that is there");
        }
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
