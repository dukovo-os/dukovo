// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! HTTP as far as the protocol needs it: a request and its answer on a
//! connection of their own, each at most [`MESSAGE_MAX`] bytes, both ends
//! with a limit on the time.

use std::io::{self, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpStream};
use std::time::{Duration, Instant};

use crate::{Error, MESSAGE_MAX, Reply, Request};

/// The most bytes of a message's head.
const HEAD_MAX: usize = 8 * 1024;

/// Where a server is, from its URL.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    /// Its name or address; an IPv6 address without its brackets.
    pub host: String,
    /// Its port.
    pub port: u16,
    /// What comes before the protocol's own paths, mostly nothing.
    pub prefix: String,
}

impl Place {
    /// Reads `url`: `http://HOST[:PORT][/PREFIX]`, or `HOST[:PORT]`, as a
    /// person types it.
    ///
    /// # Errors
    ///
    /// A sentence for the person.
    pub fn of(url: &str) -> Result<Place, String> {
        let wrong = || format!("{url} is no address of a key server: say http://HOST:PORT");
        let rest = match url.split_once("://") {
            Some(("http", rest)) => rest,
            Some(("https", _)) => {
                return Err("a key server is asked over http://: what it is asked tells nobody \
                            anything, and its answer is checked"
                    .into());
            }
            Some(_) => return Err(wrong()),
            None => url,
        };
        let (place, prefix) = rest.find('/').map_or((rest, ""), |at| rest.split_at(at));
        let (host, port) = match place.strip_prefix('[') {
            Some(rest) => {
                let (host, after) = rest.split_once(']').ok_or_else(wrong)?;
                host.parse::<std::net::Ipv6Addr>().map_err(|_| wrong())?;
                (host, after.strip_prefix(':').or(after.is_empty().then_some("80")))
            }
            None => match place.split_once(':') {
                Some((host, port)) => (host, Some(port)),
                None => (place, Some("80")),
            },
        };
        let port = port.and_then(|port| port.parse().ok()).filter(|port| *port != 0);
        let plain = |c: char| c.is_ascii_alphanumeric() || ".-_:".contains(c);
        let port = port.filter(|_| !host.is_empty() && host.chars().all(plain));
        let quiet = prefix.chars().all(|c| c.is_ascii_graphic());
        let port = port.filter(|_| quiet).ok_or_else(wrong)?;
        let prefix = prefix.trim_end_matches('/').to_owned();
        Ok(Place { host: host.to_owned(), port, prefix })
    }

    /// The URL, as a binding keeps it.
    pub fn url(&self) -> String {
        format!("http://{}{}", self.authority(), self.prefix)
    }

    /// The host and port, as the `Host` header has them.
    fn authority(&self) -> String {
        if self.host.contains(':') {
            format!("[{}]:{}", self.host, self.port)
        } else {
            format!("{}:{}", self.host, self.port)
        }
    }

    /// Asks the server, which answers at `address`, within `wait` in all.
    ///
    /// # Errors
    ///
    /// [`Error::Unreached`], or [`Error::Status`] for another answer than
    /// 200.
    pub fn ask(
        &self,
        address: IpAddr,
        request: &Request,
        wait: Duration,
    ) -> Result<Vec<u8>, Error> {
        let until = Instant::now() + wait;
        let unreached = |err: io::Error| Error::Unreached(said(&err));
        let to = SocketAddr::new(address, self.port);
        let mut stream = TcpStream::connect_timeout(&to, wait).map_err(unreached)?;
        let mut head = format!(
            "{} {}{} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n",
            request.method,
            self.prefix,
            request.path,
            self.authority()
        );
        if request.method == "POST" {
            let length = request.body.len();
            head += &format!("Content-Type: application/jwk+json\r\nContent-Length: {length}\r\n");
        }
        let mut message = head.into_bytes();
        message.extend_from_slice(b"\r\n");
        message.extend_from_slice(&request.body);
        stream.set_write_timeout(Some(left(until).map_err(unreached)?)).map_err(unreached)?;
        stream.write_all(&message).map_err(unreached)?;
        let (status, body) = read_answer(&mut stream, until)?;
        if status == 200 { Ok(body) } else { Err(Error::Status(status)) }
    }
}

/// What a person is told of a failure of the network.
fn said(err: &io::Error) -> String {
    match err.kind() {
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut => "it does not answer".into(),
        io::ErrorKind::ConnectionRefused => "nothing listens on its port".into(),
        _ => err.to_string(),
    }
}

/// How long until `until`.
fn left(until: Instant) -> io::Result<Duration> {
    let left = until.saturating_duration_since(Instant::now());
    if left.is_zero() { Err(io::ErrorKind::TimedOut.into()) } else { Ok(left) }
}

/// Reads on from `stream` into `bytes`; whether there was more.
fn read_more(stream: &mut TcpStream, bytes: &mut Vec<u8>, until: Instant) -> io::Result<bool> {
    let mut piece = [0; 4096];
    loop {
        stream.set_read_timeout(Some(left(until)?))?;
        match stream.read(&mut piece) {
            Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
            Err(err) => return Err(err),
            Ok(count) => {
                bytes.extend_from_slice(&piece[..count]);
                return Ok(count > 0);
            }
        }
    }
}

/// The status and the body that come from `stream`.
fn read_answer(stream: &mut TcpStream, until: Instant) -> Result<(u16, Vec<u8>), Error> {
    const WHAT: &str = "its answer";
    let unreached = |err: io::Error| Error::Unreached(said(&err));
    let mut bytes = Vec::new();
    let (status, start, length) = loop {
        let more = read_more(stream, &mut bytes, until).map_err(unreached)?;
        let mut headers = [httparse::EMPTY_HEADER; 32];
        let mut answer = httparse::Response::new(&mut headers);
        match answer.parse(&bytes).map_err(|_| Error::Malformed(WHAT))? {
            httparse::Status::Complete(start) => {
                let length = body_length(answer.headers).ok_or(Error::Malformed(WHAT))?;
                break (answer.code.unwrap_or(0), start, length);
            }
            httparse::Status::Partial if !more || bytes.len() > HEAD_MAX => {
                return Err(Error::Malformed(WHAT));
            }
            httparse::Status::Partial => {}
        }
    };
    let mut body = bytes.split_off(start);
    loop {
        if body.len() > MESSAGE_MAX {
            return Err(Error::Malformed(WHAT));
        }
        if length.is_some_and(|length| body.len() >= length) {
            break;
        }
        if !read_more(stream, &mut body, until).map_err(unreached)? {
            break;
        }
    }
    match length {
        Some(length) if body.len() < length => Err(Error::Malformed("its answer ends early")),
        Some(length) => {
            body.truncate(length);
            Ok((status, body))
        }
        None => Ok((status, body)),
    }
}

/// The length that `headers` give the body, or that they give none; `None`
/// for one sent in a way that is not read here.
fn body_length(headers: &[httparse::Header<'_>]) -> Option<Option<usize>> {
    let mut length = None;
    for header in headers {
        if header.name.eq_ignore_ascii_case("transfer-encoding") {
            return None;
        }
        if header.name.eq_ignore_ascii_case("content-length") {
            let number = std::str::from_utf8(header.value).ok()?.trim();
            if !number.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            let number = number.parse().ok()?;
            if length.is_some_and(|before| before != number) {
                return None;
            }
            length = Some(number);
        }
    }
    Some(length)
}

/// Reads the request that `stream`'s client sends, within `wait`; `Err` is
/// the HTTP status that refuses it, `None` a client that is gone.
///
/// # Errors
///
/// 400, 408, 413 or 431.
pub fn read_request(stream: &mut TcpStream, wait: Duration) -> Result<Request, Option<u16>> {
    let until = Instant::now() + wait;
    let failed = |err: io::Error| match err.kind() {
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut => Some(408),
        _ => None,
    };
    let mut bytes = Vec::new();
    let (mut request, start, length) = loop {
        let more = read_more(stream, &mut bytes, until).map_err(failed)?;
        let mut headers = [httparse::EMPTY_HEADER; 32];
        let mut asked = httparse::Request::new(&mut headers);
        match asked.parse(&bytes).map_err(|_| Some(400))? {
            httparse::Status::Complete(start) => {
                let length = body_length(asked.headers).ok_or(Some(400))?.unwrap_or(0);
                let (method, path) = (asked.method.unwrap_or(""), asked.path.unwrap_or(""));
                let (method, path) = (method.to_owned(), path.to_owned());
                break (Request { method, path, body: Vec::new() }, start, length);
            }
            httparse::Status::Partial if !more => return Err(None),
            httparse::Status::Partial if bytes.len() > HEAD_MAX => return Err(Some(431)),
            httparse::Status::Partial => {}
        }
    };
    if length > MESSAGE_MAX {
        return Err(Some(413));
    }
    request.body = bytes.split_off(start);
    while request.body.len() < length {
        if !read_more(stream, &mut request.body, until).map_err(failed)? {
            return Err(None);
        }
    }
    request.body.truncate(length);
    Ok(request)
}

/// Sends `reply` to `stream`'s client, which then may close.
///
/// # Errors
///
/// If the client is gone.
pub fn write_reply(stream: &mut TcpStream, reply: &Reply, wait: Duration) -> io::Result<()> {
    let words = match reply.status {
        200 => "OK",
        400 => "Bad Request",
        404 => "Not Found",
        405 => "Method Not Allowed",
        408 => "Request Timeout",
        413 => "Content Too Large",
        431 => "Request Header Fields Too Large",
        503 => "Service Unavailable",
        _ => "",
    };
    let mut head = format!("HTTP/1.1 {} {words}\r\nConnection: close\r\n", reply.status);
    if !reply.kind.is_empty() {
        head += &format!("Content-Type: {}\r\n", reply.kind);
    }
    head += &format!("Content-Length: {}\r\n\r\n", reply.body.len());
    let mut message = head.into_bytes();
    message.extend_from_slice(&reply.body);
    stream.set_write_timeout(Some(wait))?;
    stream.write_all(&message)
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;

    use super::*;

    const WAIT: Duration = Duration::from_secs(5);

    /// What `place` is answered by a server that sends `answer` and closes.
    fn answered(answer: &'static [u8]) -> Result<Vec<u8>, Error> {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let asked = read_request(&mut stream, WAIT).unwrap();
            stream.write_all(answer).unwrap();
            asked
        });
        let place = Place::of(&format!("http://127.0.0.1:{}/keys/", address.port())).unwrap();
        let request =
            Request { method: "POST".into(), path: "/rec/a".into(), body: b"{}".to_vec() };
        let answer = place.ask(address.ip(), &request, WAIT);
        let asked = server.join().unwrap();
        assert_eq!((asked.path.as_str(), &asked.body[..]), ("/keys/rec/a", &b"{}"[..]));
        answer
    }

    #[test]
    fn an_answer_is_read_to_its_length_or_its_end() {
        let ok = |text| answered(text).unwrap();
        assert_eq!(ok(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nabc"), b"ab");
        assert_eq!(ok(b"HTTP/1.0 200 OK\r\n\r\nabc"), b"abc");
        assert_eq!(answered(b"HTTP/1.1 404 Not Found\r\n\r\n"), Err(Error::Status(404)));
        for wrong in [
            &b"HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\nabc"[..],
            b"HTTP/1.1 200 OK\r\nContent-Length: +3\r\n\r\nabc",
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n",
            b"HTTP/1.1 200",
            b"SSH-2.0-OpenSSH\r\n",
        ] {
            assert!(matches!(answered(wrong), Err(Error::Malformed(_))), "{wrong:?}");
        }
    }

    #[test]
    fn a_server_that_says_nothing_is_not_waited_for() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let place = Place { host: "a".into(), port: address.port(), prefix: String::new() };
        let request = Request { method: "GET".into(), path: "/adv".into(), body: Vec::new() };
        let answer = place.ask(address.ip(), &request, Duration::from_millis(50));
        assert_eq!(answer, Err(Error::Unreached("it does not answer".into())));
    }

    #[test]
    fn an_address_is_read_as_people_write_it() {
        let read = |url: &str| Place::of(url).map(|place| place.url());
        assert_eq!(read("10.0.0.5:7500").unwrap(), "http://10.0.0.5:7500");
        assert_eq!(read("http://keys.lan").unwrap(), "http://keys.lan:80");
        assert_eq!(read("http://[fd00::5]:7500/").unwrap(), "http://[fd00::5]:7500");
        assert_eq!(read("http://keys.lan/tang/").unwrap(), "http://keys.lan:80/tang");
        for wrong in [
            "",
            "http://",
            "https://keys.lan",
            "ftp://keys.lan",
            "keys.lan:0",
            "keys.lan:99999",
            "fd00::5",
            "http://[keys.lan]",
            "http://me@keys.lan",
            "http://keys.lan/a b",
        ] {
            assert!(read(wrong).is_err(), "{wrong}");
        }
    }
}
