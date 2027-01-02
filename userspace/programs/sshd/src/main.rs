// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! sshd(8): lets people sign in to this computer over SSH, with a key
//! their `~/.ssh/authorized_keys` lists, or a password once
//! sshd_config(5) lets them, each session served as them by authd(8)
//! (ADRs 0347 and 0348): a shell, a command or SFTP. Their clients may
//! forward ports, through a forwarder that runs as them (ADR 0349).
//!
//! - `sshd`, as Spark runs it once `service enable sshd` turns it on,
//!   reads sshd_config, makes the host's key the first time, listens on
//!   port 22, and starts a process for each connection.
//! - `sshd --connection --settings TEXT` serves one connection, its
//!   standard input, with the settings the listener read; a helper signs
//!   in there to a help session (ADR 0540).
//! - `sshd --forward`, which authd(8) starts as the person, forwards a
//!   connection's ports, passing frames with it on its standard input
//!   and output.
//! - `sshd -t` checks sshd_config, with `-f -` the text on its standard
//!   input in its stead (ADR 1351), and `sshd -T` shows what it says.

#![forbid(unsafe_code)]

mod authd;
mod connection;
mod forward;
mod forwarder;
mod help;
mod hostkey;
mod listener;
mod pty;
mod session;

use std::process::ExitCode;

use accounts::sshd_config;

const USAGE: &str = "usage: sshd [-t [-f -] | -T]";

const HELP: &str = "Lets people sign in to this computer over SSH with a key, or a password
once sshd_config(5) lets them. Spark runs it once `service sshd enable`
turns it on: see sshd(8).

  sshd     reads /system/settings/ssh/sshd_config, makes the host key,
           listens on port 22, and starts a process for each connection
  sshd -t  checks sshd_config: says each mistake, and ends with 1 if any
  sshd -t -f -  checks the text on the standard input as sshd_config: says
           each mistake, and `checked` once all of it was read
  sshd -T  shows the settings sshd_config makes";

/// The longest sshd_config that is checked before it is there.
const INPUT_MAX: u64 = 20 << 20;

/// What is wrong with `text` as sshd_config, each mistake with its line.
fn mistakes(text: &[u8]) -> Vec<String> {
    let Ok(text) = std::str::from_utf8(text) else {
        return vec!["sshd_config: it is not UTF-8 text".into()];
    };
    let mistakes = sshd_config::parse(text).err().unwrap_or_default();
    mistakes.iter().map(|one| format!("sshd_config:{}: {}", one.line, one.why)).collect()
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        [] => listener::run(),
        ["--connection", "--settings", settings] => match sshd_config::parse(settings) {
            Ok(settings) => connection::run(settings),
            Err(_) => {
                eprintln!("sshd: the listener's settings do not read");
                ExitCode::FAILURE
            }
        },
        ["--forward"] => forwarder::run(),
        ["-t"] => match sshd_config::read() {
            Ok(_) => ExitCode::SUCCESS,
            Err(why) => {
                eprintln!("{why}");
                ExitCode::FAILURE
            }
        },
        ["-t", "-f", "-"] => match sysapi::alone::check(INPUT_MAX, mistakes) {
            Ok(()) => ExitCode::SUCCESS,
            Err(why) => {
                eprintln!("sshd: the standard input: {why}");
                ExitCode::FAILURE
            }
        },
        ["-T"] => match sshd_config::read() {
            Ok(settings) => {
                print!("{}", settings.text());
                ExitCode::SUCCESS
            }
            Err(why) => {
                eprintln!("{why}");
                ExitCode::FAILURE
            }
        },
        ["--help" | "-h"] => {
            println!("{USAGE}\n\n{HELP}");
            ExitCode::SUCCESS
        }
        ["--version"] => {
            println!("sshd {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}
