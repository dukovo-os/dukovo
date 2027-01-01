// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The programs of the system that AI clients use, such as Atlas, and how
//! one is reached (ADR 1266).
//!
//! What a program offers is in the sealed image, a folder of [`OFFERED`] by
//! its ID with a `manifest.json` as an app has one, and the launcher that
//! names the ID says which program it is. bundled lists those before the
//! apps that are installed, and one of the same ID is not listed beside it.
//!
//! An app of a bundle listens in its sandbox's own `/tmp`, where no other
//! program reaches it. A program of the system listens in its person's
//! runtime folder, where any program of theirs can have put another socket,
//! so nothing of a call may go there. **Who answers is told by the process
//! that connects.** bundled only [knocks](Programs::reach) at the socket.
//! The program that hears it connects to bundled itself and says
//! `takes-calls`, and [`started_by`] tells whether that process is the
//! program, and whether the person started it: who starts a program may have
//! it do anything, so an Atlas that a script started is no better than the
//! script.
//!
//! [`started_by`]: crate::started_by
//!
//! The same look tells a choice that the person made in Atlas or in Settings
//! from one that a program made for them ([`is_the_persons`]).

use std::fs;
use std::io::Write;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

use launchers::System;

use crate::bundles::folder::Dir;
use crate::bundles::protocol::{Answer, AppFrom, Offering, app_socket};
use crate::bundles::{MANIFEST, signed};
use crate::started_by::{self, Is, STARTERS};
use crate::{signin, util};

/// Where the image has what each program offers, a folder by its ID.
const OFFERED: &str = "/system/resources/actions/apps";

/// How long a program that was knocked at has to connect. It does so beside
/// its own work, so one that takes longer is stuck, or is no such program.
const CONNECTS_WITHIN: Duration = Duration::from_secs(5);

/// The desktop's own program, and the window server that starts it.
const DESKTOP: &str = "/system/commands/desktopd";
const WINDOWD: &str = "/system/commands/windowd";

/// A program of the system that AI clients use.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Program {
    id: String,
    /// Its name, in words for the person.
    name: String,
    version: String,
    /// Its folder in the image.
    folder: String,
    /// The file it runs.
    file: String,
    /// Whether it is reached here. The desktop is not: the window server
    /// hands its connection to actionsd(8), and takes the calls of nobody
    /// who says to be it.
    is_reached: bool,
}

/// The programs, and those that are waited for.
pub(super) struct Programs {
    /// Read at the first use: the image is sealed and changes with a start.
    known: OnceLock<Vec<Program>>,
    /// Where the image has them, and its launchers.
    image: (PathBuf, PathBuf),
    /// The people's runtime folders, each named by its person's number.
    runtime: PathBuf,
    waiting: Mutex<Vec<Waiting>>,
    /// How many waits there were, by which each has a number of its own.
    waits: AtomicU64,
}

/// One that was knocked at and has not connected.
struct Waiting {
    /// Which of them this is: two may wait for the same program.
    number: u64,
    uid: u32,
    id: String,
    reached: Sender<Result<UnixStream, String>>,
}

/// Why a program of the system was not reached.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Unreached {
    /// It does not run, or does not answer: it may be started.
    Gone(String),
    /// It runs, and AI clients may not use it as it was started.
    Refused(String),
}

impl Default for Programs {
    fn default() -> Programs {
        Programs::of((OFFERED, launchers::DIR), signin::RUN)
    }
}

/// Whether the program at the other end of `stream` speaks for the person
/// `uid` themselves: it is one in which they act, as they started it.
pub(super) fn is_the_persons(stream: &UnixStream, uid: u32) -> bool {
    let is = |program| started_by::who(stream, uid, program, &STARTERS);
    STARTERS.iter().any(|program| is(program).is_ok_and(|is| is == Is::Theirs))
}

/// Whether the program at the other end of `stream` is the desktop of the
/// person `uid`, as their window server started it.
pub(super) fn is_the_desktop(stream: &UnixStream, uid: u32) -> bool {
    started_by::who(stream, uid, DESKTOP, &[WINDOWD]).is_ok_and(|is| is == Is::Theirs)
}

impl Programs {
    fn of((offered, launchers): (&str, &str), runtime: &str) -> Programs {
        Programs {
            known: OnceLock::new(),
            image: (offered.into(), launchers.into()),
            runtime: runtime.into(),
            waiting: Mutex::default(),
            waits: AtomicU64::default(),
        }
    }

    fn waiting(&self) -> MutexGuard<'_, Vec<Waiting>> {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn known(&self) -> &[Program] {
        self.known.get_or_init(|| {
            let (launchers, _) = launchers::system(&self.image.1);
            launchers.into_iter().filter_map(|launcher| self.read(launcher)).collect()
        })
    }

    /// The program of `launcher`, if AI clients may use it.
    fn read(&self, launcher: System) -> Option<Program> {
        let id = launcher.app?;
        let folder = self.image.0.join(&id);
        let read = fs::read(folder.join(MANIFEST)).map_err(|e| util::strip_os_error(&e));
        match read.and_then(|bytes| signed::parse_manifest(&bytes)) {
            Ok(manifest) => Some(Program {
                id,
                name: launcher.launcher.name,
                version: manifest.version.0,
                folder: folder.display().to_string(),
                file: launcher.program,
                is_reached: launcher.starts,
            }),
            Err(why) => {
                eprintln!("bundled: no AI client can use {id}: {}: {why}", folder.display());
                None
            }
        }
    }

    fn get(&self, id: &str) -> Option<&Program> {
        self.known().iter().find(|program| program.id == id)
    }

    /// Whether `id` is a program of the system's.
    pub(super) fn has(&self, id: &str) -> bool {
        self.get(id).is_some()
    }

    /// The programs as `apps` lists them.
    pub(super) fn offerings(&self) -> impl Iterator<Item = Offering> {
        self.known().iter().map(|program| Offering {
            id: program.id.clone(),
            version: program.version.clone(),
            from: AppFrom::Sealed,
            folder: program.folder.clone(),
        })
    }

    /// `reach`: a connection that the program `id`, which runs for `uid`,
    /// made to bundled for AI clients' calls. Knocks at the program's socket
    /// and waits for it.
    pub(super) fn reach(&self, uid: u32, id: &str) -> Result<UnixStream, Unreached> {
        self.reach_within(uid, id, CONNECTS_WITHIN)
    }

    /// Has `reached` wait for the program `id` of `uid`'s. The number is that
    /// of no other wait, also of none that is over: `connected` takes one off
    /// the list before its caller does, who then takes off none but its own.
    fn wait(&self, uid: u32, id: &str, reached: Sender<Result<UnixStream, String>>) -> u64 {
        let number = self.waits.fetch_add(1, Ordering::Relaxed);
        self.waiting().push(Waiting { number, uid, id: id.to_owned(), reached });
        number
    }

    fn reach_within(&self, uid: u32, id: &str, within: Duration) -> Result<UnixStream, Unreached> {
        let gone = |why: &str| Unreached::Gone(format!("{id} {why}"));
        if self.get(id).is_some_and(|program| !program.is_reached) {
            return Err(gone("is reached over the window server alone"));
        }
        let (reached, connects) = mpsc::channel();
        // Before the knock: the program may be there at once.
        let number = self.wait(uid, id, reached);
        let connected = match self.knock(uid, id) {
            Ok(()) => connects.recv_timeout(within).map_err(|_| gone("does not answer")),
            Err(why) => Err(gone(&format!("takes nothing now: {why}"))),
        };
        self.waiting().retain(|waiting| waiting.number != number);
        connected?.map_err(Unreached::Refused)
    }

    /// Has whatever listens as the program `id` of `uid`'s know that it is
    /// wanted: that root connects is all there is to hear. No link leads the
    /// connection out of the person's runtime folder.
    fn knock(&self, uid: u32, id: &str) -> Result<(), String> {
        let folder = self.runtime.join(uid.to_string());
        let failed = |e| util::strip_os_error(&e);
        let folder = Dir::open(&folder.display().to_string()).map_err(failed)?;
        // An app knows the socket by the same name below its own `/tmp`.
        let socket = app_socket(id);
        let socket = socket.strip_prefix("runtime").unwrap_or(&socket);
        sysapi::net::connect_beneath(&folder, socket).map(drop).map_err(failed)
    }

    /// `takes-calls`: hands `stream`, on which a process of `uid`'s says that
    /// it is the program `id`, to who waits for that program.
    ///
    /// # Errors
    ///
    /// When it is not that program, or not as the person started it, or
    /// nobody waits for it. One that is another program ends no wait.
    pub(super) fn takes_calls(
        &self,
        stream: &UnixStream,
        uid: u32,
        id: &str,
    ) -> Result<(), String> {
        let Some(program) = self.get(id) else {
            return Err(format!("{id} is no program of the system that AI clients use"));
        };
        let is = started_by::who(stream, uid, &program.file, &STARTERS)
            .map_err(|e| format!("who connects is not known: {}", util::strip_os_error(&e)))?;
        self.connected(stream, (uid, program), is)
    }

    /// The process at the other end of `stream`, which `is` the program that
    /// it says, or not, connected for `uid`.
    fn connected(
        &self,
        mut stream: &UnixStream,
        (uid, program): (u32, &Program),
        is: Is,
    ) -> Result<(), String> {
        let Program { id, name, .. } = program;
        if is == Is::Another {
            return Err(format!("only {name} takes calls as {id}"));
        }
        let waiting = {
            let mut waiting = self.waiting();
            let its = |waiting: &Waiting| waiting.uid == uid && waiting.id == *id;
            waiting.iter().position(its).map(|at| waiting.remove(at))
        };
        let Some(Waiting { reached, .. }) = waiting else {
            return Err(format!("nobody waits for {id}"));
        };
        if is == Is::Doubtful {
            let why = format!(
                "{name} was not opened from the desktop, so AI clients cannot use it. Close it, \
                 and open it from the desktop."
            );
            // Whoever waited may have given up meanwhile, here and below.
            let _ = reached.send(Err(why.clone()));
            return Err(why);
        }
        // The service that has the stream next speaks first.
        let taken = Answer::Ok(format!("{id} takes calls")).bytes();
        let taken = stream.write_all(&taken).and_then(|()| stream.try_clone());
        let _ = reached.send(Ok(taken.map_err(|e| util::strip_os_error(&e))?));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::io::Read;
    use std::os::unix::net::UnixListener;
    use std::sync::Arc;
    use std::thread;

    use super::*;

    /// An image and a runtime folder of their own, which go with this.
    struct Image(PathBuf);

    impl Image {
        fn new(name: &str) -> Image {
            let folder = format!("bundled-programs-{name}-{}", std::process::id());
            let folder = std::env::temp_dir().join(folder);
            let _ = fs::remove_dir_all(&folder);
            fs::create_dir_all(folder.join("launchers")).unwrap();
            fs::create_dir_all(folder.join("run/1000/dukui")).unwrap();
            Image(folder)
        }

        /// Has a launcher of the program `name`, and what it offers.
        fn offers(self, name: &str, manifest: Option<&str>) -> Image {
            let id = format!("org.dukovo.{name}");
            let launcher = format!(
                "id = \"{name}\"\nname = \"The {name}\"\nsummary = \"For tests\"\n\
                 program = \"/system/commands/{name}\"\napp = \"{id}\"\n"
            );
            fs::write(self.0.join(format!("launchers/{name}.toml")), launcher).unwrap();
            if let Some(manifest) = manifest {
                let folder = self.0.join("offered").join(&id);
                fs::create_dir_all(&folder).unwrap();
                fs::write(folder.join("manifest.json"), manifest).unwrap();
            }
            self
        }

        fn programs(&self) -> Programs {
            let path = |name: &str| self.0.join(name).display().to_string();
            Programs::of((&path("offered"), &path("launchers")), &path("run"))
        }

        /// Listens as Atlas does for the account 1000.
        fn listens(&self) -> UnixListener {
            UnixListener::bind(self.0.join("run/1000/dukui/org.dukovo.atlas.sock")).unwrap()
        }
    }

    impl Drop for Image {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    const ATLAS_ID: &str = "org.dukovo.atlas";

    const OFFERS: &str = r#"{
  "manifest_version": 2,
  "id": "org.dukovo.atlas",
  "name": "Atlas",
  "version": "1.2.3",
  "summary": "Your files and folders",
  "publisher": { "name": "Dukovo" },
  "license": "Apache-2.0 OR MIT",
  "requires_os": "1.0.0",
  "architectures": ["x86_64"],
  "programs": { "atlas": { "path": { "x86_64": "bin/atlas" } } }
}"#;

    #[test]
    fn the_image_s_programs_are_those_whose_manifest_reads() {
        let image = Image::new("listed");
        let image = image.offers("atlas", Some(OFFERS)).offers("logs", None);
        // Its folder goes with it, and is read when the list is wanted.
        let image = image.offers("settings", Some("{}"));
        let programs = image.programs();
        let listed: Vec<Offering> = programs.offerings().collect();
        let [atlas] = listed.as_slice() else { panic!("{listed:?}") };
        assert_eq!((&*atlas.id, &*atlas.version), (ATLAS_ID, "1.2.3"));
        assert!(
            atlas.from == AppFrom::Sealed && atlas.folder.ends_with("offered/org.dukovo.atlas")
        );
        assert!(programs.has(ATLAS_ID) && !programs.has("org.dukovo.logs"));
    }

    /// Has a process that `is` Atlas or not connect to `programs` as each
    /// says in turn, once Atlas's socket in `image` was knocked at. Returns
    /// what each heard.
    fn answers(
        image: &Image,
        programs: &Arc<Programs>,
        all: &[Is],
    ) -> thread::JoinHandle<Vec<String>> {
        let (listener, programs, all) = (image.listens(), Arc::clone(programs), all.to_vec());
        thread::spawn(move || {
            let (mut knock, _) = listener.accept().unwrap();
            assert_eq!(knock.read(&mut [0; 8]).unwrap(), 0, "a knock says nothing");
            let each = |is: &Is| {
                let (mut ours, theirs) = UnixStream::pair().unwrap();
                let atlas = programs.get(ATLAS_ID).unwrap();
                match programs.connected(&theirs, (1000, atlas), *is) {
                    Ok(()) => {
                        let mut heard = [0; 32];
                        let count = ours.read(&mut heard).unwrap();
                        ours.write_all(b"hello").unwrap();
                        String::from_utf8_lossy(&heard[..count]).into_owned()
                    }
                    Err(why) => why,
                }
            };
            all.iter().map(each).collect()
        })
    }

    #[test]
    fn a_program_that_is_knocked_at_brings_the_connection_itself() {
        let image = Image::new("reached").offers("atlas", Some(OFFERS));
        let programs = Arc::new(image.programs());
        // Another program that connects first ends no wait.
        let heard = answers(&image, &programs, &[Is::Another, Is::Theirs, Is::Theirs]);
        let mut link = programs.reach_within(1000, ATLAS_ID, Duration::from_secs(20)).unwrap();
        let mut said = [0; 5];
        link.read_exact(&mut said).unwrap();
        assert_eq!(&said, b"hello");
        let heard = heard.join().unwrap();
        assert_eq!(
            heard,
            [
                "only The atlas takes calls as org.dukovo.atlas",
                "ok org.dukovo.atlas takes calls\n",
                "nobody waits for org.dukovo.atlas",
            ]
        );
    }

    #[test]
    fn a_wait_that_is_over_leaves_its_number_to_no_other() {
        let image = Image::new("numbers").offers("atlas", Some(OFFERS));
        let programs = image.programs();
        let (reached, _connects) = mpsc::channel();
        let first = programs.wait(1000, ATLAS_ID, reached.clone());
        // It connects, and who waited for it has not heard so.
        let (_ours, theirs) = UnixStream::pair().unwrap();
        let atlas = programs.get(ATLAS_ID).unwrap();
        programs.connected(&theirs, (1000, atlas), Is::Theirs).unwrap();
        assert_ne!(programs.wait(1000, ATLAS_ID, reached), first);
    }

    #[test]
    fn a_program_that_the_person_did_not_start_is_refused_in_words() {
        let image = Image::new("refused").offers("atlas", Some(OFFERS));
        let programs = Arc::new(image.programs());
        let heard = answers(&image, &programs, &[Is::Doubtful]);
        let refused = programs.reach_within(1000, ATLAS_ID, Duration::from_secs(20)).unwrap_err();
        let Unreached::Refused(why) = refused else { panic!("{refused:?}") };
        assert!(why.starts_with("The atlas was not opened from the desktop"), "{why}");
        assert_eq!(heard.join().unwrap(), [why]);
    }

    #[test]
    fn the_desktop_is_listed_and_neither_knocked_at_nor_waited_for() {
        let manifest = OFFERS.replace(ATLAS_ID, "org.dukovo.desktop");
        let image = Image::new("desktop").offers("desktop", Some(&manifest));
        let file = image.0.join("launchers/desktop.toml");
        let launcher = fs::read_to_string(&file).unwrap();
        fs::write(&file, format!("{launcher}listed = false\nstarts = false\n")).unwrap();
        // Any program of the person's can listen there under its name.
        let socket = image.0.join("run/1000/dukui/org.dukovo.desktop.sock");
        let listener = UnixListener::bind(socket).unwrap();
        listener.set_nonblocking(true).unwrap();
        let programs = image.programs();
        assert_eq!(programs.offerings().count(), 1);
        let reached = programs.reach(1000, "org.dukovo.desktop").unwrap_err();
        assert!(matches!(&reached, Unreached::Gone(why) if why.contains("window server")));
        assert!(listener.accept().is_err() && programs.waiting().is_empty());
    }

    #[test]
    fn a_program_that_is_not_there_or_says_nothing_is_gone() {
        let image = Image::new("gone").offers("atlas", Some(OFFERS));
        let programs = image.programs();
        let reach = |uid| programs.reach_within(uid, ATLAS_ID, Duration::from_millis(20));
        for uid in [1000, 1001] {
            assert!(matches!(reach(uid), Err(Unreached::Gone(_))), "{uid}");
        }
        let _listener = image.listens();
        let why = "org.dukovo.atlas does not answer".to_owned();
        assert_eq!(reach(1000).unwrap_err(), Unreached::Gone(why));
        assert!(programs.waiting().is_empty());
    }
}
