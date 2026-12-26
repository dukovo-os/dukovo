// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! phone-files: the server of a person's `/phones` (phone-files(8)).

#![forbid(unsafe_code)]

use std::io;
use std::os::fd::OwnedFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::process::ExitCode;
use std::thread;

use file_work::served::{CONNECTION, LINK, LISTENER, first_node};
use folder_server::{Begins, Tree, Who, serve};
use phone_files::report;
use phone_files::server::Server;
use sysapi::{fd, process};

const USAGE: &str = "usage: phone-files --serve N";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let before = match args.as_slice() {
        ["--serve", before] => before.parse().ok(),
        ["--help" | "-h"] => {
            println!("{USAGE}\n\nauthd(8) starts it, for the person who looks into /phones.");
            return ExitCode::SUCCESS;
        }
        ["--version"] => {
            println!("phone-files {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        _ => None,
    };
    let Some(before) = before else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    std::panic::set_hook(Box::new(|fault| report(&fault.to_string())));
    match run(before) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            report(&format!("cannot serve /phones: {error}"));
            ExitCode::FAILURE
        }
    }
}

/// Serves until there is nothing left to do, or authd says that it is over.
fn run(before: u64) -> io::Result<()> {
    let connection = fd::handed_down(CONNECTION)?;
    let listener = UnixListener::from(fd::handed_down(LISTENER)?);
    let link = UnixStream::from(fd::handed_down(LINK)?);
    let owner = Who { uid: process::uid(), gid: process::gid() };
    let tree = Tree::new(owner, first_node(before)).reports(report);
    let server = Server::new(tree.clone(), owner);
    ends_with(move || served(&tree, connection));
    let answers = server.clone();
    ends_with(move || answers.answer(&listener));
    let idle = server.clone();
    let (done, ended) = std::sync::mpsc::channel();
    let by_itself = done.clone();
    thread::spawn(move || {
        idle.wait_idle();
        let _ = by_itself.send(());
    });
    let told = server.clone();
    thread::spawn(move || {
        told.listen_to_authd(&link);
        let _ = done.send(());
    });
    let _ = ended.recv();
    server.end();
    Ok(())
}

fn served(tree: &Tree, connection: OwnedFd) -> io::Result<()> {
    serve(tree, connection, Begins::Going)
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
