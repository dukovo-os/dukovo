// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! remote-files: the server of a person's `/network` (remote-files(8)), and
//! the reader of their SSH keys beside it.

#![forbid(unsafe_code)]

use std::io;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;
use std::thread;
use std::time::Duration;

use file_work::served::{CONNECTION, KEYS, LINK, LISTENER, STATE, first_node};
use folder_server::{Begins, Tree, serve};
use remote_files::connect::{Connector, Found};
use remote_files::keys::{self, Reader};
use remote_files::link::{Link, Over};
use remote_files::places::Places;
use remote_files::report;
use remote_files::secrets::Secrets;
use remote_files::server::{Server, owner};
use sysapi::fd;

const USAGE: &str = "usage: remote-files --serve N | --keys";

/// How long the places have to end in once the person signed out.
const END: Duration = Duration::from_secs(8);

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    std::panic::set_hook(Box::new(|fault| report(&fault.to_string())));
    let (what, done) = match args.as_slice() {
        ["--serve", before] => match before.parse() {
            Ok(before) => ("serve /network", run(before)),
            Err(_) => return usage(),
        },
        ["--keys"] => ("read the SSH keys", read_keys()),
        ["--help" | "-h"] => {
            println!("{USAGE}\n\nauthd(8) starts it, for the person who looks into /network.");
            return ExitCode::SUCCESS;
        }
        ["--version"] => {
            println!("remote-files {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        _ => return usage(),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            report(&format!("cannot {what}: {error}"));
            ExitCode::FAILURE
        }
    }
}

fn usage() -> ExitCode {
    eprintln!("{USAGE}");
    ExitCode::from(2)
}

/// The environment variable `name`, which authd sets.
fn setting(name: &str) -> io::Result<String> {
    std::env::var(name).map_err(|_| io::Error::other(format!("{name} is not set")))
}

fn read_keys() -> io::Result<()> {
    let stream = UnixStream::from(fd::handed_down(KEYS)?);
    let folder = PathBuf::from(setting("HOME")?).join(".ssh");
    keys::serve(&Reader::new(folder), &stream)
}

/// Serves until there is nothing left to do, or authd says that it is over.
fn run(before: u64) -> io::Result<()> {
    let connection = fd::handed_down(CONNECTION)?;
    let listener = UnixListener::from(fd::handed_down(LISTENER)?);
    let link = UnixStream::from(fd::handed_down(LINK)?);
    let (is_over, ended) = channel();
    // Held here, so that nothing but a sign-out ends the wait below.
    let _waits = is_over.clone();
    let lasts = Arc::new(AtomicBool::new(false));
    let is_left = lasts.clone();
    let link = Link::new(link, move |over| match over {
        Over::SignedOut => {
            let _ = is_over.send(());
        }
        Over::Gone => is_left.store(true, Ordering::SeqCst),
    })?;
    let owner = owner();
    let tree = Tree::new(owner, first_node(before)).reports(report);
    let connector =
        Connector { owner, secrets: Secrets::new(Arc::new(link)), found: Found::default() };
    let places = Places::new(tree.clone(), connector.clone(), setting(STATE)?.as_ref());
    let server = Server::new(tree.clone(), places, connector, &setting("USER")?);
    let served = tree.clone();
    ends_with(move || serve(&served, connection, Begins::Going));
    let answers = server.clone();
    ends_with(move || answers.answer(&listener));
    thread::spawn(move || {
        server.wait_idle();
        // While authd holds the folder's connection the next server goes on
        // with it, and is asked again what the kernel asked of this one just
        // now: none of that is answered by places that end. Without authd it
        // would end here, for programs that still see the folder.
        if !lasts.load(Ordering::SeqCst) {
            std::process::exit(0);
        }
    });
    let _ = ended.recv();
    tree.end(END);
    Ok(())
}

/// Runs `work`, without which the program is of no use, on a thread of its
/// own.
fn ends_with(work: impl FnOnce() -> io::Result<()> + Send + 'static) {
    thread::spawn(move || {
        let code = match work() {
            Ok(()) => 0,
            Err(error) => {
                report(&format!("it ends: {error}"));
                1
            }
        };
        std::process::exit(code);
    });
}
