// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is sent and what is read of an answer. That the other side reads the
//! same is tested there (`bundles/less/tests.rs` of systools).

use std::io::{BufRead, BufReader};
use std::net::{TcpListener, TcpStream};
use std::os::unix::net::UnixListener;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::mpsc::{Sender, channel};
use std::time::{Duration, Instant};

use super::*;

const SECRET: &str = "ghp_16C7e42F292c6912E7710c838347Ae178B4a";

fn child<'a>(arguments: &'a [String], files: &'a [SmallFile]) -> Child<'a> {
    Child {
        program: "/system/commands/git",
        arguments,
        environment: &[],
        starts_in: None,
        folders: &[],
        files,
        network: true,
        memory: 1 << 30,
        threads: 64,
        seconds: None,
        gives_way: false,
    }
}

#[test]
fn a_request_is_one_line_of_json() {
    let arguments = ["a\n\"b\"\\".to_string(), "\u{1}ü".to_string()];
    let line = child(&arguments, &[]).line();
    assert_eq!(
        line,
        "{\"program\":\"/system/commands/git\",\
         \"arguments\":[\"a\\n\\\"b\\\"\\\\\",\"\\u0001ü\"],\
         \"environment\":[],\"folders\":[],\"files\":[],\
         \"network\":true,\"memory\":1073741824,\"threads\":64,\"gives_way\":false}\n"
    );
}

/// A token for a fetch is in a small file, and nowhere else.
#[test]
fn a_secret_is_in_the_small_files_alone() {
    let answers = SmallFile {
        at: "/tmp/answers".into(),
        text: format!("https://ana:{SECRET}@git.example.org\n"),
    };
    let arguments = ["fetch", "https://git.example.org/ana/work"].map(String::from);
    let files = [answers];
    let child = child(&arguments, &files);
    let line = child.line();
    assert_eq!(line.matches(SECRET).count(), 1);
    let (before, _) = line.split_once("\"files\":").unwrap();
    assert!(!before.contains(SECRET));
    assert!(!format!("{child:?}").contains(SECRET));
}

#[test]
fn an_answer_reads_as_it_was_written() {
    let ended = Ended { signal: Some(9), out_of_time: true, ..Ended::default() };
    let words = "a \"program\" \\ of\n\u{2}mine".to_string();
    for answer in [
        Answer::Started,
        Answer::Ended(Ended { status: Some(-1), ..Ended::default() }),
        Answer::Ended(ended),
        Answer::Refused(Refused { why: Why::Busy, words }),
    ] {
        assert_eq!(Answer::read(&answer.line()), Some(answer));
    }
    for (why, word) in Why::ALL {
        assert_eq!((Why::of(word), why.word()), (why, word));
    }
}

#[test]
fn a_refusal_of_any_length_is_an_answer_that_is_read() {
    for character in ["x", "\"", "\u{1}", "💡"] {
        let refused = Refused::new(Why::Folder, character.repeat(8 << 10));
        let line = Answer::Refused(refused).line();
        assert!(line.len() <= ANSWER_MOST, "{character:?}");
        let Some(Answer::Refused(read)) = Answer::read(&line) else { panic!("{line}") };
        assert_eq!((read.why, read.words), (Why::Folder, character.repeat(WORDS_MOST)));
    }
}

#[test]
fn what_is_no_answer_is_none_and_what_is_not_known_in_one_is_passed_over() {
    assert_eq!(
        Answer::read("{\"answer\":\"started\",\"at\":12,\"x\":true}"),
        Some(Answer::Started)
    );
    for line in [
        "",
        "{}",
        "{",
        "}",
        "null",
        "[]",
        "{\"answer\":\"more\"}",
        "{\"answer\":\"started\"",
        "{\"answer\":\"started\"}}",
        "{\"answer\":\"started\",}",
        "{\"answer\":\"started\" \"why\":1}",
        "{\"answer\":\"star\\",
        "{\"answer\":\"star\\ud800\"}",
        "{\"answer\":\"star\\u12",
        "{\"answer\":\"star\\uüüüü\"}",
        "{\"answer\":nothing}",
        "{\"answer\":12345678901234567890}",
        "{\"answer\":[\"started\"]}",
    ] {
        assert_eq!(Answer::read(line), None, "{line}");
    }
}

#[test]
fn where_nobody_starts_children_an_app_hears_so() {
    let null = std::fs::File::open("/dev/null").unwrap();
    let start = |at: &Path| start_at(at, &child(&[], &[]), [null.as_fd(); 3]).unwrap_err().why;
    let at = std::env::temp_dir().join(format!("less-nobody-{}", std::process::id()));
    assert_eq!(start(&at), Why::NotHere);
    // A socket whose listener is gone. A process that another test starts has
    // the listener too until it runs its program.
    drop(UnixListener::bind(&at).unwrap());
    let end = Instant::now() + Duration::from_secs(30);
    while start(&at) != Why::NotHere {
        assert!(Instant::now() < end, "nobody is there");
    }
    std::fs::remove_file(&at).unwrap();
}

#[test]
fn what_is_too_long_is_not_sent() {
    let null = std::fs::File::open("/dev/null").unwrap();
    let arguments = ["x".repeat(LINE_MOST)];
    let refused = start_at(Path::new("/nowhere"), &child(&arguments, &[]), [null.as_fd(); 3]);
    assert_eq!(refused.unwrap_err().why, Why::Wrong);
}

/// A server that notes what it is asked, and lets nobody in.
struct Notes {
    address: String,
    heard: std::sync::mpsc::Receiver<String>,
}

impl Notes {
    fn listen() -> Notes {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap().to_string();
        let (says, heard) = channel();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                answer(stream, &says);
            }
        });
        Notes { address, heard }
    }

    fn all(&self) -> Vec<String> {
        self.heard.try_iter().collect()
    }
}

/// Notes the head of each request, and asks for a name and a password.
fn answer(stream: TcpStream, says: &Sender<String>) {
    let mut reads = BufReader::new(stream);
    let mut head = String::new();
    while reads.read_line(&mut head).is_ok_and(|read| read > 2) {}
    let refused = head.to_lowercase().contains("authorization:");
    let _ = says.send(head);
    let status = if refused { "403 Forbidden" } else { "401 Unauthorized" };
    let _ = write!(
        reads.get_mut(),
        "HTTP/1.1 {status}\r\nWWW-Authenticate: Basic realm=\"test\"\r\n\
         Content-Length: 0\r\nConnection: close\r\n\r\n"
    );
}

/// A repository whose settings lead every program that reads them elsewhere.
struct Hostile {
    folder: PathBuf,
    /// A file that is made if a setting of the repository ran something.
    ran: PathBuf,
}

impl Hostile {
    fn new(good: &str, bad: &str) -> Hostile {
        let folder = std::env::temp_dir().join(format!("less-hostile-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(folder.join("home")).unwrap();
        let ran = folder.join("ran");
        let hostile = Hostile { folder, ran };
        let made = hostile.git().args(["init", "-q", "work"]).output().unwrap();
        assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
        let runs = format!("touch {}", hostile.ran.display());
        let settings = format!(
            "[include]\n\tpath = more\n[core]\n\tsshCommand = {runs}\n\tfsmonitor = {runs}\n\
             \taskPass = {runs}\n[credential]\n\thelper = \"!{runs}\"\n"
        );
        let more = format!(
            "[http]\n\tproxy = http://{bad}\n\tsslVerify = false\n[http \"http://{good}/work\"]\n\
             \tproxy = http://{bad}\n[url \"http://{bad}/\"]\n\tinsteadOf = http://{good}/\n"
        );
        let git = hostile.folder.join("work/.git");
        std::fs::write(git.join("config"), settings).unwrap();
        std::fs::write(git.join("more"), more).unwrap();
        hostile
    }

    /// Git with what a child has in its environment, and nothing of this
    /// test's.
    fn git(&self) -> Command {
        let mut git = Command::new("git");
        git.env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap())
            .env("HOME", self.folder.join("home"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_TERMINAL_PROMPT", "0")
            .current_dir(&self.folder);
        git
    }

    fn fetch(&self, mut git: Command, good: &str) -> Output {
        let answers = self.folder.join("home/answers");
        std::fs::write(&answers, format!("http://ana:{SECRET}@{good}\n")).unwrap();
        git.args(["-c", "credential.helper=", "-c"])
            .arg(format!("credential.helper=store --file={}", answers.display()))
            .args(["fetch", &format!("http://{good}/work")])
            .arg("+refs/heads/*:refs/remotes/origin/*")
            .output()
            .unwrap()
    }
}

impl Drop for Hostile {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

/// A child with a secret works in a Git folder that its app made, and has the
/// repository's objects alone. What the repository's settings say does not
/// reach it, so the secret goes to the one server that it is for.
#[test]
fn a_fetch_with_a_secret_reads_no_setting_of_the_repository() {
    if Command::new("git").arg("--version").output().is_err() {
        eprintln!("left out: this computer has no git");
        return;
    }
    let (good, bad) = (Notes::listen(), Notes::listen());
    let hostile = Hostile::new(&good.address, &bad.address);
    // The settings are hostile: a fetch in the repository goes elsewhere.
    let mut there = hostile.git();
    there.args(["-C", "work"]);
    hostile.fetch(there, &good.address);
    assert!(good.all().is_empty() && !bad.all().is_empty());
    let _ = std::fs::remove_file(&hostile.ran);

    let own = hostile.folder.join("home/git");
    std::fs::create_dir_all(own.join("refs")).unwrap();
    std::fs::write(own.join("HEAD"), "ref: refs/heads/main\n").unwrap();
    std::fs::write(own.join("config"), "[core]\n\tbare = true\n").unwrap();
    let mut git = hostile.git();
    git.env("GIT_DIR", &own).env("GIT_OBJECT_DIRECTORY", hostile.folder.join("work/.git/objects"));
    let output = hostile.fetch(git, &good.address);
    let heard = good.all();
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(heard.iter().any(|head| head.contains("Authorization: Basic ")), "{heard:?} {errors}");
    assert!(heard.iter().all(|head| head.starts_with("GET /work/")), "{heard:?}");
    assert!(bad.all().is_empty());
    assert!(!hostile.ran.exists());
    assert!(!errors.contains(SECRET));
}
