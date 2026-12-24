// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Offering a service of this machine on its local networks, through
//! discoverd(8): a server holds a connection to discoverd's socket for as
//! long as it serves, and discoverd offers the service while the
//! connection is open. A refusal is said in the server's log.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::thread;
use std::time::Duration;

/// discoverd's socket.
pub const SOCKET: &str = "/system/live/discoverd/socket";

/// How long until discoverd is tried again, when it is not there, ended,
/// or refused.
const RETRY: Duration = Duration::from_mins(1);

/// Has discoverd offer this machine's service of the type `service_type`,
/// as `_smb._tcp`, on `port`, from a thread that waits for discoverd, so
/// the server goes on whether or not discoverd runs.
pub fn offer(service_type: &'static str, port: u16) {
    let waiting = move || {
        let mut said = None;
        loop {
            // discoverd not being there is nothing to say: a machine may
            // run without it.
            if let Ok(Some(why)) = hold(Path::new(SOCKET), service_type, port)
                && said.as_ref() != Some(&why)
            {
                eprintln!("cannot offer {service_type} on the local networks: {why}");
                said = Some(why);
            }
            thread::sleep(RETRY);
        }
    };
    if let Err(err) = thread::Builder::new().name("offer".into()).spawn(waiting) {
        eprintln!("cannot offer {service_type} on the local networks: no thread: {err}");
    }
}

/// Asks the discoverd at `socket` for the offer and holds it until
/// discoverd ends the connection: why it refused, if it did.
fn hold(socket: &Path, service_type: &str, port: u16) -> io::Result<Option<String>> {
    let mut stream = UnixStream::connect(socket)?;
    writeln!(stream, "offer {service_type} {port}")?;
    let mut answer = BufReader::new(stream).take(512);
    let mut line = String::new();
    answer.read_line(&mut line)?;
    if let Some(why) = line.strip_prefix("error ") {
        return Ok(Some(why.trim().to_string()));
    }
    // The connection stays open for as long as discoverd makes the offer.
    io::copy(&mut answer.into_inner(), &mut io::sink())?;
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixListener;

    /// Answers one request with `answer` and ends the connection: the
    /// request, and what `hold` made of the answer.
    fn answered(answer: &'static str) -> (String, Option<String>) {
        let name = format!("sysapi-offer-{}-{}", std::process::id(), answer.len());
        let path = std::env::temp_dir().join(name);
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path).unwrap();
        let server = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut line = String::new();
            BufReader::new(&stream).read_line(&mut line).unwrap();
            (&stream).write_all(answer.as_bytes()).unwrap();
            line
        });
        let refused = hold(&path, "_smb._tcp", 445).unwrap();
        std::fs::remove_file(&path).unwrap();
        (server.join().unwrap(), refused)
    }

    #[test]
    fn an_offer_is_held_until_discoverd_ends_it() {
        assert_eq!(answered("ok\n"), ("offer _smb._tcp 445\n".into(), None));
    }

    #[test]
    fn a_refusal_says_why() {
        let (_, refused) = answered("error only root may offer\n");
        assert_eq!(refused.as_deref(), Some("only root may offer"));
    }
}
