// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! docd(8), the person's file service, as an app asks it about files that
//! the person hands over (ADRs 1221 and 1225 to 1227): the chooser, the
//! tickets that files are dragged and copied by, and a descriptor to read a
//! file by at the speed of its disk.
//!
//! An app in a sandbox finds docd at a socket of its own, and any other
//! program of the person's at theirs; docd tells them apart by the socket
//! alone. Each question has a connection of its own, which ends with the
//! answer. All of them wait for docd, so they are asked on the blocking
//! pool or on a thread made for one, and never on the UI thread.
//!
//! Where docd is not there, as in the installer and for a program of the
//! administrator's, an app does without: DukUI's own chooser opens, and
//! files are dragged and copied as the paths they have. The log says why
//! docd did not do what was asked.

// The connection to docd, which only Dukovo has. The tests on Linux have a
// stand-in for it.
#[cfg(any(target_os = "linux", target_os = "radix"))]
pub(crate) mod follows;
#[cfg_attr(not(any(target_os = "linux", target_os = "radix")), path = "service/elsewhere.rs")]
mod link;
mod open;
#[cfg(test)]
pub(crate) mod stand_in;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::fmt;
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
#[cfg(feature = "testing")]
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

use file_work::allow::{self, APPS_AT};
use file_work::apps::{
    self, Choose, DOCUMENTS, DocumentReply, Handed, Offer, Offered, Refused, Reply, SaveReply,
    Sender, Settings, Yes,
};
use file_work::said::Why;
use file_work::sign_in::SignIn;
use file_work::versions::{Draft, Kept, NoVersions, Version};
use file_work::write::Saving;

pub(crate) use self::link::Closer;
pub(super) use self::link::sealed;
use self::link::{Asking, BESIDE_MAX};
pub(crate) use self::link::{Lasting, asks_authd, asks_lasting};
pub(crate) use self::open::{Open, OpenLink};
use super::{FileError, FileErrorKind, FileRef, within};
use crate::log;
use crate::{Reason, Text};

/// Why docd did not do what was asked.
#[derive(Debug)]
pub(crate) enum NotDone {
    /// It is not there, or went before it answered.
    Gone(io::Error),
    /// It says why.
    Refused(Refused),
}

/// What docd is asked to have `link` opened: a page of Settings or of the
/// manual is no link to it, and has an ask of its own. The press of the
/// person's does not count for a client.
fn asked_for(link: String, press: Option<String>, client: Option<String>) -> apps::Ask {
    match crate::permission::page_of(&link) {
        Some(page) => apps::Ask::Page { page, press: press.filter(|_| client.is_none()) },
        None => apps::Ask::Link { link, press, client },
    }
}

impl From<io::Error> for NotDone {
    fn from(error: io::Error) -> NotDone {
        NotDone::Gone(error)
    }
}

impl NotDone {
    /// Why, as the person reads it.
    pub(crate) fn reason(&self) -> Text {
        let kind = match self {
            NotDone::Refused(Refused::Busy) => return Text::message("dukui-file-busy"),
            NotDone::Refused(Refused::NotYours | Refused::NotAllowed) => FileErrorKind::Denied,
            NotDone::Refused(Refused::Failed(why)) => match why {
                Why::Denied | Why::ReadOnly | Why::Kept(_) => FileErrorKind::Denied,
                Why::Missing => FileErrorKind::NotFound,
                Why::Full => FileErrorKind::Full,
                Why::Taken => FileErrorKind::Exists,
                Why::TooLarge => FileErrorKind::TooLarge,
                Why::DriveGone | Why::ServerGone => FileErrorKind::Gone,
                Why::Unreadable | Why::Differs => FileErrorKind::Damaged,
                _ => FileErrorKind::Other,
            },
            _ => FileErrorKind::Other,
        };
        FileError::of(kind).reason()
    }
}

impl fmt::Display for NotDone {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NotDone::Gone(error) => write!(f, "the file service is not there: {error}"),
            NotDone::Refused(why) => write!(f, "the file service refuses: {why:?}"),
        }
    }
}

/// Where docd is found, and where an app finds what it was handed.
#[derive(Debug)]
pub(crate) struct Service {
    socket: PathBuf,
    documents: PathBuf,
    /// Whether the app is in a sandbox, whose files docd cannot reach by
    /// the paths the app has.
    confined: bool,
    /// Whether the person may write to a file themselves.
    theirs: fn(&Path) -> bool,
    /// The files that the app follows.
    #[cfg(any(target_os = "linux", target_os = "radix"))]
    follows: follows::Follows,
    /// How a stand-in saves, which serves no filesystem.
    #[cfg(test)]
    saves: OnceLock<stand_in::Saves>,
}

/// Two are the same where they are found at the same place.
impl PartialEq for Service {
    fn eq(&self, other: &Service) -> bool {
        (&self.socket, &self.documents, self.confined)
            == (&other.socket, &other.documents, other.confined)
    }
}

impl Eq for Service {}

/// What an answer brings: files, each with a descriptor if one came.
type Files = Vec<(Handed, Option<File>)>;

/// Whether the program tests apps, as a [`TestApp`](crate::testing::TestApp)
/// was made in it.
#[cfg(feature = "testing")]
static TESTS: AtomicBool = AtomicBool::new(false);

/// Has the program's apps ask no docd of the person's from now on. A test
/// that runs on Dukovo would else start it, and its files would be in the
/// trash and among the earlier versions of whoever runs the test.
#[cfg(feature = "testing")]
pub(crate) fn leave_the_persons_alone() {
    TESTS.store(true, Ordering::Relaxed);
}

/// Whether the program is to ask no docd of the person's.
fn leaves_the_persons_alone() -> bool {
    #[cfg(feature = "testing")]
    let tests = TESTS.load(Ordering::Relaxed);
    #[cfg(not(feature = "testing"))]
    let tests = false;
    cfg!(test) || tests
}

impl Service {
    /// The docd of who runs the app, if there is one: none for root, whose
    /// files it does not look after, and none for a test.
    pub(crate) fn of_the_person() -> Option<Arc<Service>> {
        if leaves_the_persons_alone() {
            return None;
        }
        static FOUND: OnceLock<Option<Arc<Service>>> = OnceLock::new();
        let found = FOUND.get_or_init(|| {
            let uid = link::euid()?;
            let inside = Path::new("/").join(APPS_AT).join("files");
            let confined = inside.exists();
            let socket = if confined { inside } else { allow::socket(uid).into() };
            (uid != 0 && socket.exists()).then(|| Service::at(socket, DOCUMENTS.into(), confined))
        });
        found.clone()
    }

    /// The docd at `socket`, which hands files over in `documents`.
    pub(crate) fn at(socket: PathBuf, documents: PathBuf, confined: bool) -> Arc<Service> {
        Arc::new(Service {
            socket,
            documents,
            confined,
            theirs: link::is_theirs,
            #[cfg(any(target_os = "linux", target_os = "radix"))]
            follows: follows::Follows::default(),
            #[cfg(test)]
            saves: OnceLock::new(),
        })
    }

    /// Asks docd for what `ask` says, with descriptors of the files
    /// `beside` it.
    fn begin(&self, ask: apps::Ask, beside: &[&File]) -> io::Result<Asking> {
        Asking::begin(&self.socket, ask, beside)
    }

    /// The files of `ask`, which is answered with files in the app's hands.
    fn handed(&self, ask: apps::Ask) -> Result<Files, NotDone> {
        self.begin(ask, &[])?.files()
    }

    /// A ticket for `files`, for one reader to be handed them, to be changed
    /// too if `change`.
    pub(crate) fn ticket(&self, files: &[FileRef], change: bool) -> Result<String, NotDone> {
        // A file the app has for itself goes by a descriptor, and is a copy
        // to whoever takes it.
        let mut own = Vec::new();
        let mut offered = Vec::with_capacity(files.len());
        for file in files {
            let path = file.path();
            if self.confined && !path.starts_with(&self.documents) {
                own.push(File::open(&path)?);
                offered.push(Offered::Made(file.name()));
            } else {
                offered.push(Offered::At(text(&path)?));
            }
        }
        if own.len() > BESIDE_MAX {
            return Err(NotDone::Refused(Refused::TooMany));
        }
        let beside: Vec<&File> = own.iter().collect();
        let offer = apps::Ask::Offer(Offer { files: offered, change });
        match self.begin(offer, &beside)?.answer()?.0 {
            Reply::Ticket(ticket) => Ok(ticket),
            Reply::Refused(why) => Err(NotDone::Refused(why)),
            Reply::Handed(_) | Reply::SignedIn(_) => Err(unknown()),
        }
    }

    /// The files of `ticket`, once, to be changed too if the person said so
    /// (`change`) and its giver allows it.
    pub(crate) fn take(
        self: &Arc<Service>,
        ticket: String,
        change: bool,
    ) -> Result<Vec<FileRef>, NotDone> {
        let files = self.handed(apps::Ask::Take { ticket, change })?;
        let given = |(handed, file)| FileRef::given(self, handed, file, false);
        Ok(files.into_iter().map(given).collect())
    }

    /// Asks the person to choose. The answer is waited for apart, as they
    /// take their time.
    pub(crate) fn choose(self: &Arc<Service>, choose: Choose) -> Result<Choosing, NotDone> {
        let asking = self.begin(apps::Ask::Choose(choose), &[])?;
        Ok(Choosing { asking, service: Arc::clone(self) })
    }

    /// Has the person sign in with another party's account, until they are
    /// done or `link` is closed: the address they came back to the app at, or
    /// none if they did not.
    pub(crate) fn sign_in(
        &self,
        sign_in: SignIn,
        link: &OpenLink,
    ) -> Result<Option<String>, NotDone> {
        let mut asking = self.begin(apps::Ask::SignIn(sign_in), &[])?;
        if !link.holds(asking.closer()?) {
            return Ok(None);
        }
        match asking.answer()?.0 {
            Reply::SignedIn(address) => Ok(address),
            Reply::Refused(why) => Err(NotDone::Refused(why)),
            Reply::Handed(_) | Reply::Ticket(_) => Err(unknown()),
        }
    }

    /// Whether the app is in a sandbox.
    pub(crate) fn is_confined(&self) -> bool {
        self.confined
    }

    /// Whether the app works in the folder that was handed to it as `path`, at
    /// the folder's own place: what docd serves is among the documents.
    pub(super) fn is_in_place(&self, path: &Path) -> bool {
        self.confined && !path.starts_with(&self.documents)
    }

    /// Has the folder at `path`, in which the app worked before, be there
    /// again. It is looked through first, which may take half a minute.
    pub(super) fn has_again(self: &Arc<Service>, path: &Path) -> Result<FileRef, NotDone> {
        let files = self.handed(apps::Ask::Again { files: vec![text(path)?] })?;
        let (handed, file) = files.into_iter().next().ok_or(NotDone::Refused(Refused::NotYours))?;
        Ok(FileRef::given(self, handed, file, true))
    }

    /// The app needs the file at `path` no more.
    pub(super) fn let_go(&self, path: &Path) -> Result<(), NotDone> {
        match self.begin(apps::Ask::LetGo { files: vec![text(path)?] }, &[])?.answer()?.0 {
            DocumentReply::Ok => Ok(()),
            other => Err(unasked(&other)),
        }
    }

    /// A descriptor to read the file at `path` by, which the app was handed
    /// before.
    pub(super) fn again(&self, path: &Path) -> Result<File, NotDone> {
        let files = self.handed(apps::Ask::Again { files: vec![text(path)?] })?;
        let file = files.into_iter().next().and_then(|(_, file)| file);
        file.ok_or(NotDone::Refused(Refused::NotYours))
    }

    /// Has `made`, which the app made beside the file at `path`, take that
    /// file's place. The two are on different drives as likely as not: docd
    /// copies the one over the other as it is asked for the rename.
    #[cfg_attr(not(test), expect(clippy::unused_self, reason = "a test's saves in its own way"))]
    pub(super) fn save(&self, made: &Path, path: &Path) -> io::Result<()> {
        #[cfg(test)]
        if let Some(saves) = self.saves.get() {
            return saves.save(made, path);
        }
        std::fs::rename(made, path)
    }

    /// Has the desktop show the file at `path` in its folder, in front if
    /// `press` is a good token of the person's press.
    pub(crate) fn show(&self, path: &Path, press: Option<String>) -> Result<(), NotDone> {
        match self.begin(apps::Ask::Show { file: text(path)?, press }, &[])?.answer()?.0 {
            DocumentReply::Ok => Ok(()),
            other => Err(unasked(&other)),
        }
    }

    /// Has the desktop start the app that opens `link`, in front if `press`
    /// is a good token of the person's press. `client` is the client or the
    /// page whose chain opens it.
    pub(crate) fn link(
        &self,
        link: String,
        press: Option<String>,
        client: Option<String>,
    ) -> Result<(), NotDone> {
        match self.begin(asked_for(link, press, client), &[])?.answer()?.0 {
            DocumentReply::Ok => Ok(()),
            other => Err(unasked(&other)),
        }
    }

    /// Who sent the link that the app was started with, by the number `sent`
    /// that came with it.
    pub(crate) fn sender(&self, sent: String) -> Result<Sender, NotDone> {
        match self.begin(apps::Ask::SentBy { sent }, &[])?.answer()?.0 {
            DocumentReply::SentBy(sender) => Ok(sender),
            other => Err(unasked(&other)),
        }
    }

    /// How the text of the `file`, as [`Service::saves`] names it, can be
    /// saved.
    pub(super) fn saving(&self, file: String) -> Result<Saving, NotDone> {
        let files = self.handed(apps::Ask::Again { files: vec![file] })?;
        let handed = files.into_iter().next().map(|(handed, _)| handed);
        handed.map(|handed| handed.saves).ok_or(NotDone::Refused(Refused::NotYours))
    }

    /// What docd answers to `ask`, with a descriptor of the file `beside` it.
    /// It is asked no more once `link` is closed.
    pub(super) fn asks(
        &self,
        ask: apps::Ask,
        beside: Option<&File>,
        link: &OpenLink,
    ) -> Result<SaveReply, NotDone> {
        let mut asking = self.begin(ask, beside.as_slice())?;
        if !link.holds(asking.closer()?) {
            return Err(NotDone::Gone(io::ErrorKind::Interrupted.into()));
        }
        Ok(asking.answer()?.0)
    }

    /// `files`, with what docd says of those that it serves and that nothing
    /// was said of yet. Without its answer they stay as they are.
    pub(super) fn tells_of(self: &Arc<Service>, files: Vec<FileRef>) -> Vec<FileRef> {
        let of = |file: &FileRef| {
            let path = file.path();
            let is_asked = file.0.given.is_none() && self.serves(&path);
            is_asked.then(|| text(&path).ok()).flatten()
        };
        let asked: Vec<String> = files.iter().filter_map(of).collect();
        if asked.is_empty() {
            return files;
        }
        let told = self.handed(apps::Ask::Again { files: asked });
        let told = or_said("where the files are is not known", told).unwrap_or_default();
        let mut told: HashMap<String, _> =
            told.into_iter().map(|(handed, file)| (handed.path.clone(), (handed, file))).collect();
        let told = |file: FileRef| match of(&file).and_then(|path| told.remove(&path)) {
            Some((handed, by)) => file.told_by(self, handed, by),
            None => file,
        };
        files.into_iter().map(told).collect()
    }

    /// Keeps a version of the file at `path` as it is on the disk now, as
    /// the app `app`, and waits until the copy is there to stay.
    pub(crate) fn keep_version(&self, path: &Path, why: Kept, app: &str) -> Result<(), NotDone> {
        let app = self.said(app);
        let keep = apps::Ask::Keep { file: reached(path)?, why, beside: false, app };
        match self.begin(keep, &[])?.answer()?.0 {
            DocumentReply::Ok => Ok(()),
            other => Err(unasked(&other)),
        }
    }

    /// Keeps what `left_out` holds, which the person left out of the file at
    /// `path`, as a version of it.
    pub(crate) fn keep_left_out(
        &self,
        path: &Path,
        left_out: &File,
        app: &str,
    ) -> Result<(), NotDone> {
        let app = self.said(app);
        let keep = apps::Ask::Keep { file: reached(path)?, why: Kept::LeftOut, beside: true, app };
        match self.begin(keep, &[left_out])?.answer()?.0 {
            DocumentReply::Ok => Ok(()),
            other => Err(unasked(&other)),
        }
    }

    /// The earlier versions of the file at `path`, the last one first, and
    /// why no more are kept, if none are.
    pub(crate) fn versions(
        &self,
        path: &Path,
    ) -> Result<(Vec<Version>, Option<NoVersions>), NotDone> {
        let mut asking = self.begin(apps::Ask::Versions { file: reached(path)? }, &[])?;
        let mut versions = Vec::new();
        loop {
            match asking.answer()?.0 {
                DocumentReply::Versions(part) => {
                    versions.extend(part.rows.rows);
                    if !part.rows.more {
                        return Ok((versions, part.none));
                    }
                }
                other => return Err(unasked(&other)),
            }
        }
    }

    /// The version `id` of the file at `path`, to be read.
    pub(crate) fn version(&self, path: &Path, id: String) -> Result<File, NotDone> {
        let (answer, beside) =
            self.begin(apps::Ask::Version { file: reached(path)?, id }, &[])?.answer()?;
        match (answer, beside.into_iter().next()) {
            (DocumentReply::Version(_), Some(file)) => Ok(file),
            (other, _) => Err(unasked(&other)),
        }
    }

    /// Gives the file at `path` another name, moves it to `folder`, or does
    /// both, and gives it back at its new place.
    pub(crate) fn move_file(
        self: &Arc<Service>,
        path: &Path,
        name: Option<String>,
        folder: Option<&Path>,
    ) -> Result<FileRef, NotDone> {
        let folder = folder.map(reached).transpose()?;
        let files = self.handed(apps::Ask::Move { file: reached(path)?, name, folder })?;
        let moved = files.into_iter().next();
        let (handed, file) = moved.ok_or(NotDone::Refused(Refused::NotYours))?;
        Ok(FileRef::given(self, handed, file, false))
    }

    /// Takes the file that was at `path` out of the Trash.
    pub(crate) fn put_back(&self, path: &Path) -> Result<(), NotDone> {
        match self.begin(apps::Ask::PutBack { file: reached(path)? }, &[])?.answer()?.0 {
            DocumentReply::Ok => Ok(()),
            other => Err(unasked(&other)),
        }
    }

    /// Whether the file that was at `path` is in the Trash.
    pub(crate) fn is_in_trash(&self, path: &Path) -> Result<bool, NotDone> {
        match self.begin(apps::Ask::InTrash { file: reached(path)? }, &[])?.answer()?.0 {
            Yes::Ok => Ok(true),
            Yes::Refused(Refused::Failed(Why::Missing | Why::Taken)) => Ok(false),
            Yes::Refused(why) => Err(NotDone::Refused(why)),
        }
    }

    /// Tells docd all that the app `app` has that was never saved, and gives
    /// the IDs of those the person deleted in Settings.
    pub(crate) fn drafts(&self, drafts: Vec<Draft>, app: &str) -> Result<Vec<String>, NotDone> {
        let app = self.said(app);
        match self.begin(apps::Ask::Drafts { drafts, app }, &[])?.answer()?.0 {
            DocumentReply::Dropped(ids) => Ok(ids),
            other => Err(unasked(&other)),
        }
    }

    /// What the person chose for the documents of every app.
    pub(crate) fn settings(&self) -> Result<Settings, NotDone> {
        match self.begin(apps::Ask::Settings, &[])?.answer()?.0 {
            DocumentReply::Settings(settings) => Ok(settings),
            other => Err(unasked(&other)),
        }
    }

    /// The person's Git settings, if they let this app read them.
    pub(crate) fn git_settings(&self) -> Result<crate::git_settings::Settings, NotDone> {
        match self.begin(apps::Ask::GitSettings, &[])?.answer()?.0 {
            DocumentReply::GitSettings(settings) => Ok(settings),
            other => Err(unasked(&other)),
        }
    }

    /// `app` as docd is told it: it knows a confined app by its socket.
    fn said(&self, app: &str) -> Option<String> {
        (!self.confined).then(|| app.to_owned())
    }

    /// Whether the file at `path` is one that docd serves, so that it can
    /// give a descriptor of the file itself.
    pub(super) fn serves(&self, path: &Path) -> bool {
        self.confined && path.starts_with(&self.documents)
    }

    /// The file at `path` in docd's words, if docd has a say in how it is
    /// saved: one that it serves, or for a program outside a sandbox one that
    /// the person may not write to.
    pub(super) fn saves(&self, path: &Path) -> Option<io::Result<String>> {
        if self.confined {
            return self.serves(path).then(|| text(path));
        }
        // docd goes through no link on the way to a file, and says of one
        // that is a link where it leads.
        let real = || {
            let (folder, name) = path.parent().zip(path.file_name())?;
            Some(folder.canonicalize().ok()?.join(name))
        };
        (!(self.theirs)(path)).then(|| text(&real().unwrap_or_else(|| path.to_owned())))
    }

    /// Whether `path` is where docd serves a file, or a folder, that it
    /// handed over by itself: its folder there is the app's alone.
    pub(crate) fn hands_alone(&self, path: &Path) -> bool {
        let under = path.strip_prefix(&self.documents);
        self.confined && under.is_ok_and(|under| under.components().count() == 2)
    }
}

/// `path` as docd is told of it. docd knows nothing of the folder that the
/// app's file calls stay within, so it is not asked about what is outside.
fn reached(path: &Path) -> Result<String, NotDone> {
    within::reaches(path).map_err(|_| NotDone::Refused(Refused::NotAllowed))?;
    Ok(text(path)?)
}

/// `path` in docd's words, which are text.
pub(super) fn text(path: &Path) -> io::Result<String> {
    let whole = || io::Error::new(io::ErrorKind::InvalidInput, "a name that is not UTF-8");
    path.to_str().map(str::to_owned).ok_or_else(whole)
}

/// Why the documents' `reply` is not what was asked for.
fn unasked(reply: &DocumentReply) -> NotDone {
    match reply {
        DocumentReply::Refused(why) => NotDone::Refused(why.clone()),
        _ => unknown(),
    }
}

/// An answer to something else than was asked.
pub(super) fn unknown() -> NotDone {
    NotDone::Gone(io::Error::new(io::ErrorKind::InvalidData, "an unknown answer"))
}

impl Asking {
    /// The files docd answers with, which may come in several parts.
    fn files(mut self) -> Result<Files, NotDone> {
        let mut files = Files::new();
        loop {
            let (answer, beside) = self.answer()?;
            let group = match answer {
                Reply::Handed(group) => group,
                Reply::Refused(why) => return Err(NotDone::Refused(why)),
                Reply::Ticket(_) | Reply::SignedIn(_) => return Err(unknown()),
            };
            let mut beside = beside.into_iter();
            files.extend(group.rows.into_iter().map(|handed| {
                let file = if handed.descriptor { beside.next() } else { None };
                (handed, file)
            }));
            if !group.more {
                return Ok(files);
            }
        }
    }
}

/// A chooser that docd opened, until the person is done with it.
pub(crate) struct Choosing {
    asking: Asking,
    service: Arc<Service>,
}

impl Choosing {
    /// What closes it when nobody waits for its answer any more.
    pub(crate) fn closer(&self) -> io::Result<Closer> {
        self.asking.closer()
    }

    /// The files that the person chose, once they did: none if they closed
    /// it. It reads the disk.
    pub(crate) fn wait(self) -> Result<Vec<FileRef>, NotDone> {
        let files = self.asking.files()?;
        let given = |(handed, file)| FileRef::given(&self.service, handed, file, true);
        Ok(files.into_iter().map(given).collect())
    }
}

/// `tried`, or none, with why in the log.
pub(crate) fn or_said<T>(what: &str, tried: Result<T, NotDone>) -> Option<T> {
    tried.inspect_err(|why| log::info(format_args!("{what}: {why}"))).ok()
}
