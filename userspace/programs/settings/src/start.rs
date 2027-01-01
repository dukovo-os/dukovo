// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How a page starts another program: any command, and Atlas, the file
//! manager, at a folder or with a link that says what to do. Atlas is started
//! by its launcher (launchers(5)), as the desktop starts it, so what a task
//! opens is said in one place.
//!
//! Settings that the desktop started runs apart from everything else of the
//! person's, in a resource domain and a POSIX session of its own, so that
//! nothing else can signal it while an administrator lets its page change the
//! computer (ADR 1272). What it started itself would run beside it there. So
//! authd(8) starts it then, where the desktop's programs run ([`Starter`]).
//! That also lets AI clients use an Atlas that the person opened from here, as
//! one from the desktop (ADR 1266), also once Settings is closed.
//!
//! All of it waits, so none is for the thread that draws.

use std::io::{self, Read, Write};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use accounts::request::{Answer, Request, StartedFor};
use accounts::screens::ScreenRefusal;
use file_work::administrator::APART;
use sysapi::deadline::Deadline;

/// How long authd has to say whether a program started. It waits as long for
/// a command of the person's.
const SAYS_IN: Duration = Duration::from_secs(30);

/// The most bytes of its answer that are read: more than the names of a full
/// keyring take.
const ANSWER_MOST: u64 = 512 * 1024;

/// The ID of Atlas's launcher.
const ATLAS: &str = "atlas";

/// The ID of the launcher for updates, and its task that installs what waits
/// and restarts the computer.
const UPDATES: (&str, &str) = ("updates", "restart");

/// What Atlas is to show of the folder that it is started in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shows {
    /// Its files.
    Files,
    /// What takes the most room in it, first.
    BySize,
}

impl Shows {
    /// The task of the launcher that does it.
    fn task(self) -> &'static str {
        match self {
            Shows::Files => "here",
            Shows::BySize => "by-size",
        }
    }
}

/// Who starts what a page starts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Starter {
    /// The socket of authd(8), which does it in the screen session of this
    /// number where Settings runs apart. Else Settings does it itself.
    authd: Option<(PathBuf, u64)>,
}

impl Starter {
    /// The one for this process, with authd's socket at `authd`.
    #[must_use]
    pub fn of_this_process(authd: &Path) -> Starter {
        let status = std::fs::read(status_of(std::process::id())).unwrap_or_default();
        Starter { authd: apart_in(&status).map(|number| (authd.to_owned(), number)) }
    }

    /// Makes this process a POSIX session of its own if it runs apart: those
    /// of one session may signal each other whatever their domain is.
    pub fn leave_session(&self) {
        if self.authd.is_some()
            && let Err(why) = sysapi::process::new_session()
        {
            eprintln!("settings: it stays in the session of what started it: {why}");
        }
    }

    /// Starts `command`, which goes on when Settings is closed.
    ///
    /// # Errors
    ///
    /// Why it did not start.
    pub fn begin(&self, mut command: Command) -> Result<(), String> {
        if let Some((authd, number)) = &self.authd {
            return asks(authd, &run(*number, &command)?);
        }
        command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        let mut child = command.spawn().map_err(|why| why.to_string())?;
        // Waited for, so that no ended process stays behind.
        std::thread::spawn(move || child.wait());
        Ok(())
    }

    /// Has the update that waits installed and the computer restarted, as the
    /// desktop's power menu does: by the task of the launcher in the folder
    /// `launchers`, for which the system asks the administrator. Outside of a
    /// session of authd's, `terminal` runs it through `elevate`.
    ///
    /// # Errors
    ///
    /// Why it did not start.
    pub fn update_and_restart(
        &self,
        launchers: &Path,
        terminal: &Path,
        elevate: &Path,
    ) -> Result<(), String> {
        let (name, task) = UPDATES;
        if let Some((authd, number)) = &self.authd {
            let request = Request::ScreenProgram {
                number: *number,
                name: name.to_owned(),
                task: Some(task.to_owned()),
                folder: None,
                whom: StartedFor::Administrator,
                activation: None,
            };
            return asks(authd, &request);
        }
        let words = launchers::system_launcher(launchers, name)?.command(Some(task));
        let mut command = Command::new(terminal);
        command.arg(elevate).args(words.ok_or("the launcher for updates cannot restart")?);
        self.begin(command)
    }

    /// Has Atlas, whose launcher is in the folder `launchers`, do what `link`
    /// says: `atlas://connect`, or one of [`file_kit::asked::link`].
    ///
    /// # Errors
    ///
    /// Why it did not start.
    pub fn atlas_at(&self, launchers: &Path, link: &str) -> Result<(), String> {
        let command = link_command(launchers, link)?;
        // One of the launcher's pages, which authd starts by its name.
        let page = link.strip_prefix("atlas://").filter(|page| {
            launchers::system_launcher(launchers, ATLAS)
                .is_ok_and(|its| its.pages.iter().any(|known| known == page))
        });
        match (&self.authd, page) {
            (Some((authd, number)), Some(page)) => asks(authd, &atlas_task(*number, page, None)),
            _ => self.begin(command),
        }
    }

    /// Opens `folder` in Atlas, whose launcher is in the folder `launchers`.
    ///
    /// # Errors
    ///
    /// Why it did not start.
    pub fn atlas(&self, launchers: &Path, shows: Shows, folder: &Path) -> Result<(), String> {
        let command = atlas_command(launchers, shows, folder)?;
        let Some((authd, number)) = &self.authd else { return self.begin(command) };
        let folder = folder.to_str().ok_or("the folder's name is not UTF-8")?;
        asks(authd, &atlas_task(*number, shows.task(), Some(folder)))
    }
}

/// Where the kernel says how process `number` runs. There is no `self` in
/// `/processes`, as there is on Linux.
fn status_of(number: u32) -> PathBuf {
    PathBuf::from(format!("/processes/{number}/status"))
}

/// The screen session of the process whose `status` this is, if it runs apart.
fn apart_in(status: &[u8]) -> Option<u64> {
    let domain = sysapi::domain::value(status, "domain")?;
    let number = sysapi::domain::number(status, "login")?;
    (domain.starts_with(APART.as_bytes()) && number != 0).then_some(number)
}

/// What has authd start `command` in screen session `number`.
fn run(number: u64, command: &Command) -> Result<Request, String> {
    let text = |word: &std::ffi::OsStr| {
        word.to_str().map(str::to_owned).ok_or_else(|| "the command is not UTF-8".to_owned())
    };
    let words = std::iter::once(command.get_program()).chain(command.get_args()).map(text);
    let folder = command.get_current_dir().map_or(Ok(String::new()), |f| text(f.as_os_str()))?;
    Ok(Request::ScreenRun {
        number,
        shown: true,
        terminal: false,
        administrator: false,
        activation: None,
        folder,
        words: words.collect::<Result<_, _>>()?,
    })
}

/// What has authd start Atlas in screen session `number` with the task or the
/// page `task` of its launcher.
fn atlas_task(number: u64, task: &str, folder: Option<&str>) -> Request {
    Request::ScreenProgram {
        number,
        name: ATLAS.to_owned(),
        task: Some(task.to_owned()),
        folder: folder.map(str::to_owned),
        whom: StartedFor::Person,
        activation: None,
    }
}

/// Has the authd at `socket` do `request`.
fn asks(socket: &Path, request: &Request) -> Result<(), String> {
    says(socket, request).map(drop)
}

/// What the authd at `socket` answers to `request`, once it is done.
///
/// # Errors
///
/// Why it is not done, in words.
pub(crate) fn says(socket: &Path, request: &Request) -> Result<String, String> {
    let ask = || -> io::Result<String> {
        let link = UnixStream::connect(socket)?;
        let mut stream = Deadline::new(&link, SAYS_IN)?;
        stream.write_all(&request.encode())?;
        link.shutdown(Shutdown::Write)?;
        let mut said = String::new();
        stream.take(ANSWER_MOST).read_to_string(&mut said)?;
        Ok(said)
    };
    match Answer::decode(&ask().map_err(|why| why.to_string())?) {
        Answer::Done(said) => Ok(said),
        Answer::Refused(why) => match ScreenRefusal::decode(&why) {
            ScreenRefusal::Failed(why) => Err(why),
            _ => Err(why),
        },
    }
}

/// The command that opens `folder` in Atlas, as the launcher has it.
fn atlas_command(launchers: &Path, shows: Shows, folder: &Path) -> Result<Command, String> {
    let launcher = launchers::system_launcher(launchers, ATLAS)?;
    let words = launcher.command(Some(shows.task())).unwrap_or_default();
    let (program, words) = words.split_first().ok_or("Atlas's launcher does not have the task")?;
    let mut command = Command::new(program);
    command.args(words).current_dir(folder);
    Ok(command)
}

/// The command that has Atlas do what `link` says, as the desktop hands it
/// such a link.
fn link_command(launchers: &Path, link: &str) -> Result<Command, String> {
    let words = launchers::system_launcher(launchers, ATLAS)?.command(None).unwrap_or_default();
    let mut command = Command::new(words.first().ok_or("Atlas's launcher has no command")?);
    command.arg(link);
    Ok(command)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atlas_is_started_in_the_folder_by_a_task_that_its_launcher_has() {
        let launchers = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../launchers");
        let words = |shows| {
            let command = atlas_command(&launchers, shows, Path::new("/data")).unwrap();
            assert_eq!(command.get_program(), "/system/commands/atlas");
            assert_eq!(command.get_current_dir(), Some(Path::new("/data")));
            command.get_args().map(|word| word.to_str().unwrap().to_owned()).collect::<Vec<_>>()
        };
        assert_eq!(words(Shows::Files), ["."]);
        assert_eq!(words(Shows::BySize), ["atlas://by-size", "."]);
        let itself = Starter::default();
        assert!(itself.atlas(Path::new("/nowhere"), Shows::Files, Path::new("/")).is_err());
        let command = link_command(&launchers, "atlas://connect").unwrap();
        assert_eq!(command.get_program(), "/system/commands/atlas");
        assert_eq!(command.get_args().collect::<Vec<_>>(), ["atlas://connect"]);
    }

    #[test]
    fn a_process_finds_how_it_runs_by_its_number() {
        assert_eq!(status_of(195), Path::new("/processes/195/status"));
    }

    #[test]
    fn only_what_authd_started_apart_has_it_start_programs() {
        let apart = "domain: people/=system-ana\nlogin: 40\n";
        assert_eq!(apart_in(apart.as_bytes()), Some(40));
        for other in [
            "",
            "domain: people/ana\nlogin: 40\n",
            "domain: people/ana/=system-ana\nlogin: 40\n",
            "domain: people/=system-ana\nlogin: 0\n",
        ] {
            assert_eq!(apart_in(other.as_bytes()), None, "{other}");
        }
    }

    #[test]
    fn what_runs_apart_starts_nothing_beside_itself() {
        let launchers = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../launchers");
        let socket = std::env::temp_dir().join(format!("starter-{}", std::process::id()));
        let _ = std::fs::remove_file(&socket);
        let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        let starter = Starter { authd: Some((socket.clone(), 40)) };
        // Each would fail at once if this process started it.
        let mut tries = Command::new("backup-photos");
        tries.args(["--to", "disk"]).current_dir("/nowhere");
        let link = file_kit::asked::link(&file_kit::menus::Does::Share, &["/data".to_owned()]);
        let link = link.unwrap();
        let heard = std::thread::scope(|scope| {
            let authd = scope.spawn(|| {
                let answers = [
                    "ok 7\n",
                    "no failed there is no program\n",
                    "ok 8\n",
                    "ok 9\n",
                    "ok 10 terminal\n",
                ];
                answers.map(|answer| {
                    let (mut stream, _) = listener.accept().unwrap();
                    let mut asked = Vec::new();
                    stream.read_to_end(&mut asked).unwrap();
                    stream.write_all(answer.as_bytes()).unwrap();
                    Request::decode(&asked).unwrap()
                })
            });
            assert_eq!(starter.begin(tries), Ok(()));
            let refused = starter.atlas(&launchers, Shows::BySize, Path::new("/data"));
            assert_eq!(refused, Err("there is no program".to_owned()));
            assert_eq!(starter.atlas_at(&launchers, "atlas://connect"), Ok(()));
            assert_eq!(starter.atlas_at(&launchers, &link), Ok(()));
            let nowhere = Path::new("/nowhere");
            assert_eq!(starter.update_and_restart(nowhere, nowhere, nowhere), Ok(()));
            authd.join().unwrap()
        });
        std::fs::remove_file(socket).unwrap();
        let runs = |folder: &str, words: &[&str]| Request::ScreenRun {
            number: 40,
            shown: true,
            terminal: false,
            administrator: false,
            activation: None,
            folder: folder.into(),
            words: words.iter().map(|&word| word.into()).collect(),
        };
        assert_eq!(heard[0], runs("/nowhere", &["backup-photos", "--to", "disk"]));
        assert_eq!(heard[1], atlas_task(40, "by-size", Some("/data")));
        assert_eq!(heard[2], atlas_task(40, "connect", None));
        assert_eq!(heard[3], runs("", &["/system/commands/atlas", &link]));
        // authd takes the command from the launcher that it has.
        let restarts = Request::ScreenProgram {
            number: 40,
            name: "updates".into(),
            task: Some("restart".into()),
            folder: None,
            whom: StartedFor::Administrator,
            activation: None,
        };
        assert_eq!(heard[4], restarts);
        let launcher = launchers::system_launcher(&launchers, "updates").unwrap();
        let words = launcher.command(Some("restart")).unwrap();
        assert_eq!(words, ["/system/commands/update", "apply", "--restart", "--tell"]);
    }
}
