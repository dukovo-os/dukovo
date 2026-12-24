// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `offer TYPE PORT`: a server of this machine has discoverd offer it on
//! the local networks while it holds its connection, as
//! `sysapi::discovery` does for smbd(8), nfsd(8) and sshd(8).

use std::collections::BTreeSet;
use std::io::{self, Write};
use std::os::unix::net::UnixStream;
use std::sync::{Mutex, PoisonError};

use mdns_sd::{ServiceDaemon, ServiceInfo};

/// The services a server may offer: the file sharing the file manager's
/// Network place lists.
const OFFERABLE: [&str; 3] = ["_smb._tcp", "_nfs._tcp", "_sftp-ssh._tcp"];

/// The types offered now.
#[derive(Default)]
pub(super) struct Offered(Mutex<BTreeSet<&'static str>>);

/// Offers `NAME.KIND.local.` on `port`, with the addresses of each card:
/// what withdraws it.
pub(super) fn announce(
    daemon: &ServiceDaemon,
    name: &str,
    kind: &str,
    port: u16,
) -> Result<impl FnOnce() + use<>, String> {
    let info = ServiceInfo::new(
        &format!("{kind}.local."),
        name,
        &format!("{name}.local."),
        (),
        port,
        None,
    )
    .map_err(|e| format!("{name}: {e}"))?
    .enable_addr_auto();
    let fullname = info.get_fullname().to_string();
    daemon.register(info).map_err(|e| format!("offering {name}: {e}"))?;
    let daemon = daemon.clone();
    Ok(move || {
        // Fails only as discoverd ends.
        let _ = daemon.unregister(&fullname);
    })
}

/// What `offer` with `words` asks for, from the user numbered `user`.
fn asked(user: u32, words: &[&str]) -> Result<(&'static str, u16), &'static str> {
    if user != 0 {
        return Err("only root may offer a service");
    }
    let [kind, port] = words else { return Err("say offer TYPE PORT") };
    let Some(&kind) = OFFERABLE.iter().find(|offerable| *offerable == kind) else {
        return Err("only _smb._tcp, _nfs._tcp and _sftp-ssh._tcp can be offered");
    };
    match port.parse() {
        Ok(port) if port != 0 => Ok((kind, port)),
        _ => Err("a port is a number from 1 to 65535"),
    }
}

/// Answers `offer` with `words` on `stream`, from the user numbered
/// `user`: offers the service with `announce` until the connection ends,
/// and withdraws it.
pub(super) fn hold<W: FnOnce()>(
    offered: &Offered,
    user: u32,
    words: &[&str],
    mut stream: &UnixStream,
    announce: impl FnOnce(&'static str, u16) -> Result<W, String>,
) -> io::Result<()> {
    let lock = || offered.0.lock().unwrap_or_else(PoisonError::into_inner);
    let (kind, port) = match asked(user, words) {
        Ok(asked) => asked,
        Err(why) => return writeln!(stream, "error {why}"),
    };
    if !lock().insert(kind) {
        return writeln!(stream, "error {kind} is offered already");
    }
    let held = match announce(kind, port) {
        Ok(withdraw) => {
            let held = writeln!(stream, "ok")
                .and_then(|()| io::copy(&mut stream, &mut io::sink()).map(drop));
            withdraw();
            held
        }
        Err(why) => writeln!(stream, "error {why}"),
    };
    // After the withdrawal, so that the next offer of the type comes
    // after it.
    lock().remove(kind);
    held
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::io::{BufRead, BufReader, Read};
    use std::thread;

    use super::*;

    /// The answer to a request that is refused.
    fn refusal(offered: &Offered, user: u32, words: &[&str]) -> String {
        let (ours, mut theirs) = UnixStream::pair().unwrap();
        hold(offered, user, words, &ours, |_, _| -> Result<fn(), String> {
            panic!("{words:?} was offered")
        })
        .unwrap();
        drop(ours);
        let mut answer = String::new();
        theirs.read_to_string(&mut answer).unwrap();
        answer
    }

    #[test]
    fn only_root_may_offer() {
        let answer = refusal(&Offered::default(), 1000, &["_smb._tcp", "445"]);
        assert_eq!(answer, "error only root may offer a service\n");
    }

    #[test]
    fn only_file_sharing_on_a_real_port_can_be_offered() {
        for words in [
            &["_http._tcp", "80"][..],
            &["_smb._tcp", "0"],
            &["_smb._tcp", "65536"],
            &["_smb._tcp"],
            &["_smb._tcp", "445", "more"],
        ] {
            assert!(refusal(&Offered::default(), 0, words).starts_with("error "), "{words:?}");
        }
    }

    #[test]
    fn a_type_is_offered_once_until_its_connection_ends() {
        let offered = Offered::default();
        let (ours, theirs) = UnixStream::pair().unwrap();
        thread::scope(|scope| {
            let holding = scope.spawn(|| {
                let withdrawn = Cell::new(false);
                hold(&offered, 0, &["_nfs._tcp", "2049"], &ours, |kind, port| {
                    assert_eq!((kind, port), ("_nfs._tcp", 2049));
                    Ok(|| withdrawn.set(true))
                })
                .unwrap();
                withdrawn.get()
            });
            let mut answer = String::new();
            BufReader::new(&theirs).read_line(&mut answer).unwrap();
            assert_eq!(answer, "ok\n");
            let second = refusal(&offered, 0, &["_nfs._tcp", "2049"]);
            assert_eq!(second, "error _nfs._tcp is offered already\n");
            theirs.shutdown(std::net::Shutdown::Both).unwrap();
            assert!(holding.join().unwrap(), "withdrawn");
        });
        assert!(offered.0.lock().unwrap().is_empty());
    }
}
