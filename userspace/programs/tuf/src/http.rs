// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! HTTP/1.1 GET, over TCP or TLS, read as it arrives: what a TUF client
//! fetches is checked by its signatures and hashes, not by how it came
//! (ADR 0380), so this only has to fetch it, follow redirects and say
//! when a file is not there.
//!
//! One connection per request, closed after it, and no compression. A
//! redirect is followed to http or https alike, five at most.
//!
//! A GET goes through the proxy the usual variables name: `https_proxy` or
//! `HTTPS_PROXY` for https, by a `CONNECT` tunnel, and `http_proxy` for
//! http, but for the hosts of `no_proxy` or `NO_PROXY` and for this
//! computer's own. Certificates are those the system trusts.
//!
//! [`exchange`] sends any other request, with its own headers and body,
//! for a client of an interface such as S3's (backup(8), ADR 0465) or an
//! ACME authority's (cert(8), ADR 0513), which signs each request and reads
//! every status and header itself. [`exchange_to`] is the same, at
//! addresses its caller resolved and checked and until a moment it names, for
//! a server that a stranger chose: alertd's push to a browser (ADR 0566) and
//! DukUI's pictures from the web refuse a private address.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use crate::url::Url;
use base64::Engine;
use rustls::crypto::ring;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, ServerName};
use rustls::{ClientConfig, ClientConnection, RootCertStore, StreamOwned};

/// How long a connection or a read may take before the fetch fails.
pub const TIMEOUT: Duration = Duration::from_secs(30);

/// The most redirects one fetch follows.
pub const REDIRECTS: usize = 5;

/// The longest a status line and its headers may be.
const HEAD: usize = 64 * 1024;

/// The root certificates' files: the system's, by the name Linux's programs
/// read them by and then its own file (dukovo-certificates(7)), and on a
/// host that has no store of its own, the usual Linux one.
const ROOTS: [&str; 3] = [
    "/system/settings/ssl/certs/ca-certificates.crt",
    "/system/resources/certificates/ca-certificates.crt",
    "/etc/ssl/certs/ca-certificates.crt",
];

/// Why a fetch failed.
#[derive(Debug)]
pub enum Error {
    /// The server says the file is not there: 404 or 410, or 403, which
    /// some stores answer for a file that is not there.
    NotFound(u16),
    /// Any other answer than 200, or a redirect without a place.
    Status(u16),
    /// Neither http nor https, or no host.
    Url(String),
    /// More than [`REDIRECTS`] redirects.
    Redirects,
    /// The connection, TLS, or a malformed answer.
    Io(io::Error),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::NotFound(code) => write!(f, "not there (HTTP {code})"),
            Error::Status(code) => write!(f, "the server answered HTTP {code}"),
            Error::Url(why) => write!(f, "{why}"),
            Error::Redirects => write!(f, "more than {REDIRECTS} redirects"),
            Error::Io(err) => write!(f, "{err}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Io(err) => Some(err),
            _ => None,
        }
    }
}

impl From<io::Error> for Error {
    fn from(err: io::Error) -> Self {
        Error::Io(err)
    }
}

/// A TCP connection each of whose reads and writes ends after [`TIMEOUT`],
/// and all of them at `until` where there is one: a server that sends a byte
/// now and then is within the first for as long as it likes.
struct Timed {
    stream: TcpStream,
    until: Option<Instant>,
}

/// How long a step may take that begins now, which ends at `until`.
fn time_left(until: Option<Instant>) -> io::Result<Duration> {
    let Some(until) = until else { return Ok(TIMEOUT) };
    let left = until.saturating_duration_since(Instant::now());
    if left.is_zero() {
        return Err(io::Error::new(io::ErrorKind::TimedOut, "the server took too long"));
    }
    Ok(left.min(TIMEOUT))
}

impl Read for Timed {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.until.is_some() {
            self.stream.set_read_timeout(Some(time_left(self.until)?))?;
        }
        self.stream.read(buf)
    }
}

impl Write for Timed {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.until.is_some() {
            self.stream.set_write_timeout(Some(time_left(self.until)?))?;
        }
        self.stream.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.stream.flush()
    }
}

/// A connection, plain or over TLS.
enum Connection {
    Plain(Timed),
    Tls(Box<StreamOwned<ClientConnection, Timed>>),
}

impl Read for Connection {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Connection::Plain(stream) => stream.read(buf),
            Connection::Tls(stream) => match stream.read(buf) {
                // A server that closes without TLS's close_notify has
                // still sent what it framed: the framing says whether the
                // body is whole.
                Err(err) if err.kind() == io::ErrorKind::UnexpectedEof => Ok(0),
                other => other,
            },
        }
    }
}

impl Write for Connection {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            Connection::Plain(stream) => stream.write(buf),
            Connection::Tls(stream) => stream.write(buf),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Connection::Plain(stream) => stream.flush(),
            Connection::Tls(stream) => stream.flush(),
        }
    }
}

/// How the body of an answer ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Framing {
    /// After this many more bytes.
    Length(u64),
    /// In chunks: this many bytes left of the chunk being read, or none
    /// read yet; then the last chunk.
    Chunked { left: u64, started: bool, done: bool },
    /// When the server closes the connection.
    Close,
}

/// The body of an answer, read as it arrives.
pub struct Body {
    reader: BufReader<Box<dyn Read + Send>>,
    framing: Framing,
}

impl std::fmt::Debug for Body {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Body").field("framing", &self.framing).finish_non_exhaustive()
    }
}

impl Body {
    fn new(reader: BufReader<Box<dyn Read + Send>>, framing: Framing) -> Self {
        Body { reader, framing }
    }

    /// Reads the size line of the next chunk, and the trailer after the
    /// last.
    fn next_chunk(&mut self) -> io::Result<u64> {
        let line = read_line(&mut self.reader)?;
        let size = line.split(';').next().unwrap_or_default().trim();
        let size = u64::from_str_radix(size, 16).map_err(|_| malformed("a chunk's size"))?;
        if size == 0 {
            // The trailer's fields, up to an empty line.
            while !read_line(&mut self.reader)?.is_empty() {}
        }
        Ok(size)
    }
}

impl Read for Body {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        match self.framing {
            Framing::Close => self.reader.read(buf),
            Framing::Length(0) => Ok(0),
            Framing::Length(left) => {
                let want = usize::try_from(left).unwrap_or(usize::MAX).min(buf.len());
                let read = self.reader.read(&mut buf[..want])?;
                if read == 0 {
                    return Err(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        "the server closed before the end of the file",
                    ));
                }
                self.framing = Framing::Length(left - read as u64);
                Ok(read)
            }
            Framing::Chunked { done: true, .. } => Ok(0),
            Framing::Chunked { left: 0, started, .. } => {
                if started {
                    // The CRLF after a chunk's data.
                    if !read_line(&mut self.reader)?.is_empty() {
                        return Err(malformed("the end of a chunk"));
                    }
                }
                let size = self.next_chunk()?;
                self.framing = Framing::Chunked { left: size, started: true, done: size == 0 };
                self.read(buf)
            }
            Framing::Chunked { left, .. } => {
                let want = usize::try_from(left).unwrap_or(usize::MAX).min(buf.len());
                let read = self.reader.read(&mut buf[..want])?;
                if read == 0 {
                    return Err(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        "the server closed inside a chunk",
                    ));
                }
                self.framing =
                    Framing::Chunked { left: left - read as u64, started: true, done: false };
                Ok(read)
            }
        }
    }
}

fn malformed(what: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        format!("the server's answer has a malformed {what}"),
    )
}

/// Reads a line ended by LF (or CRLF), without its end; fails on a line
/// longer than [`HEAD`] or the end of the connection.
fn read_line<R: BufRead>(reader: &mut R) -> io::Result<String> {
    let mut line = Vec::new();
    let read = reader.take(HEAD as u64).read_until(b'\n', &mut line)?;
    if read == 0 || line.last() != Some(&b'\n') {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "the server closed in the middle of its answer",
        ));
    }
    line.pop();
    if line.last() == Some(&b'\r') {
        line.pop();
    }
    String::from_utf8(line).map_err(|_| malformed("line"))
}

/// The status and headers of an answer, and how its body ends.
#[derive(Debug, PartialEq, Eq)]
struct Head {
    status: u16,
    location: Option<String>,
    /// Every header, its name in lowercase, in the order they came; a
    /// name sent twice is here twice.
    headers: Vec<(String, String)>,
    framing: Framing,
}

/// Reads the status line and headers.
fn read_head<R: BufRead>(reader: &mut R) -> io::Result<Head> {
    let status_line = read_line(reader)?;
    let mut parts = status_line.splitn(3, ' ');
    let version = parts.next().unwrap_or_default();
    if !version.starts_with("HTTP/1.") {
        return Err(malformed("status line"));
    }
    let status: u16 =
        parts.next().and_then(|code| code.parse().ok()).ok_or_else(|| malformed("status"))?;
    let mut location = None;
    let mut headers = Vec::new();
    let mut length = None;
    let mut chunked = false;
    let mut total = status_line.len();
    loop {
        let line = read_line(reader)?;
        total += line.len();
        if total > HEAD {
            return Err(malformed("set of headers, which is too long,"));
        }
        if line.is_empty() {
            break;
        }
        let Some((name, value)) = line.split_once(':') else {
            return Err(malformed("header"));
        };
        let value = value.trim();
        let name = name.trim().to_ascii_lowercase();
        headers.push((name.clone(), value.to_string()));
        match name.as_str() {
            "location" => location = Some(value.to_string()),
            "content-length" => {
                length = Some(value.parse::<u64>().map_err(|_| malformed("Content-Length"))?);
            }
            "transfer-encoding" => {
                chunked = value
                    .rsplit(',')
                    .next()
                    .is_some_and(|last| last.trim().eq_ignore_ascii_case("chunked"));
            }
            _ => {}
        }
    }
    // RFC 9112 6.3: chunked wins over a length; no body for these.
    let framing = if status == 204 || status == 304 || (100..200).contains(&status) {
        Framing::Length(0)
    } else if chunked {
        Framing::Chunked { left: 0, started: false, done: false }
    } else if let Some(length) = length {
        Framing::Length(length)
    } else {
        Framing::Close
    };
    Ok(Head { status, location, headers, framing })
}

/// The certificates a server's chain must lead to. Elsewhere than on
/// Dukovo they are those of the system's own store (which `SSL_CERT_FILE`
/// replaces), and the files of [`ROOTS`] where it has none.
fn trusted_roots() -> RootCertStore {
    let mut roots = RootCertStore::empty();
    #[cfg(not(target_os = "radix"))]
    {
        // A certificate the store holds and that cannot be read is left out,
        // as other programs leave it out.
        roots.add_parsable_certificates(rustls_native_certs::load_native_certs().certs);
        if !roots.is_empty() {
            return roots;
        }
    }
    for path in ROOTS {
        if let Ok(certificates) = CertificateDer::pem_file_iter(path) {
            let (added, _) = roots.add_parsable_certificates(certificates.flatten());
            if added > 0 {
                break;
            }
        }
    }
    roots
}

/// The TLS settings, made once: ring's provider and the system's roots.
fn tls_config() -> Arc<ClientConfig> {
    static CONFIG: OnceLock<Arc<ClientConfig>> = OnceLock::new();
    CONFIG
        .get_or_init(|| {
            let roots = trusted_roots();
            let config = ClientConfig::builder_with_provider(Arc::new(ring::default_provider()))
                .with_safe_default_protocol_versions()
                .expect("ring's provider has the default versions")
                .with_root_certificates(roots)
                .with_no_client_auth();
            Arc::new(config)
        })
        .clone()
}

/// Reads the certificates that are trusted, which the first request over TLS
/// does otherwise: for a program that lets go of the right to open files
/// before it sends one.
pub fn read_certificates() {
    let _ = tls_config();
}

/// The port `url` names, or its scheme's.
#[must_use]
pub fn port_of(url: &Url) -> u16 {
    url.port().unwrap_or(if url.scheme() == "https" { 443 } else { 80 })
}

/// `url`'s host without the brackets of a literal IPv6 address, which the
/// resolver and TLS do not take.
#[must_use]
pub fn bare_host(url: &Url) -> &str {
    url.host().trim_start_matches('[').trim_end_matches(']')
}

/// The addresses that a caller resolved from an address' host and checked,
/// and until when all of an exchange with one of them may take.
type Checked<'a> = (&'a [SocketAddr], Instant);

/// Connects to `url`'s host, over TLS for https: at one of the addresses of
/// `checked` when given, else at those the resolver gives now.
fn connect_to(url: &Url, checked: Option<Checked<'_>>) -> Result<Connection, Error> {
    let tls = is_tls(url)?;
    let tcp = match checked {
        Some((addresses, until)) => tcp(url.host(), addresses, Some(until))?,
        None => {
            let resolved: Vec<SocketAddr> =
                (bare_host(url), port_of(url)).to_socket_addrs()?.collect();
            tcp(url.host(), &resolved, None)?
        }
    };
    if tls { secure(url, tcp) } else { Ok(Connection::Plain(tcp)) }
}

/// Whether `url` is fetched over TLS.
fn is_tls(url: &Url) -> Result<bool, Error> {
    match url.scheme() {
        "http" => Ok(false),
        "https" => Ok(true),
        other => Err(Error::Url(format!("{other}: is not http or https"))),
    }
}

/// A connection to the first of `addresses`, those of `host`, that takes
/// one, which ends at `until`.
fn tcp(host: &str, addresses: &[SocketAddr], until: Option<Instant>) -> Result<Timed, Error> {
    let mut last = io::Error::new(io::ErrorKind::NotFound, format!("{host} has no address"));
    let mut tcp = None;
    for address in addresses {
        match TcpStream::connect_timeout(address, time_left(until)?) {
            Ok(stream) => {
                tcp = Some(stream);
                break;
            }
            Err(err) => last = err,
        }
    }
    let stream = tcp.ok_or(last)?;
    stream.set_read_timeout(Some(TIMEOUT))?;
    stream.set_write_timeout(Some(TIMEOUT))?;
    let _ = stream.set_nodelay(true);
    Ok(Timed { stream, until })
}

/// TLS with `url`'s host over `tcp`, whose certificate is checked against
/// the host's name.
fn secure(url: &Url, tcp: Timed) -> Result<Connection, Error> {
    let name = ServerName::try_from(bare_host(url).to_string())
        .map_err(|_| Error::Url(format!("{} is not a server name", url.host())))?;
    let connection = ClientConnection::new(tls_config(), name).map_err(io::Error::other)?;
    let mut stream = StreamOwned::new(connection, tcp);
    while stream.conn.is_handshaking() {
        stream.conn.complete_io(&mut stream.sock)?;
    }
    Ok(Connection::Tls(Box::new(stream)))
}

/// An HTTP proxy a request goes through.
#[derive(Debug, PartialEq, Eq)]
struct Proxy {
    /// Its host, without the brackets of an IPv6 address.
    host: String,
    port: u16,
    /// The `Proxy-Authorization` of the user and password its address
    /// names.
    authorization: Option<String>,
}

impl Proxy {
    /// The proxy `text` names: `[http://][USER[:PASSWORD]@]HOST[:PORT]`,
    /// its port 80 when none is named.
    fn parse(text: &str) -> Result<Proxy, Error> {
        // The text is left out of the message: it may hold a password.
        let bad = || Error::Url("the proxy's address cannot be read".into());
        let rest = match text.split_once("://") {
            Some((scheme, rest)) if scheme.eq_ignore_ascii_case("http") => rest,
            Some(_) => return Err(Error::Url("only a proxy at an http:// address is used".into())),
            None => text,
        };
        let authority = rest.split('/').next().unwrap_or_default();
        let (user, host) = match authority.rsplit_once('@') {
            Some((user, host)) => (Some(user), host),
            None => (None, authority),
        };
        let url = Url::parse(&format!("http://{host}/")).map_err(|_| bad())?;
        let authorization = user.map(|user| {
            let (name, password) = user.split_once(':').unwrap_or((user, ""));
            let mut plain = percent_decoded(name);
            plain.push(b':');
            plain.extend(percent_decoded(password));
            format!("Basic {}", base64::engine::general_purpose::STANDARD.encode(plain))
        });
        Ok(Proxy { host: bare_host(&url).to_string(), port: port_of(&url), authorization })
    }

    /// The proxy for `url`, as the variables `variable` reads say. Only the
    /// lowercase name counts for http, since a web server hands a request's
    /// `Proxy` header to its programs as `HTTP_PROXY`.
    fn of(url: &Url, variable: &dyn Fn(&str) -> Option<String>) -> Result<Option<Proxy>, Error> {
        let names: &[&str] =
            if url.scheme() == "https" { &["https_proxy", "HTTPS_PROXY"] } else { &["http_proxy"] };
        let set = |name: &&str| variable(name).filter(|value| !value.is_empty());
        let Some(address) = names.iter().find_map(set) else { return Ok(None) };
        let except = ["no_proxy", "NO_PROXY"].iter().find_map(set).unwrap_or_default();
        if bypasses(url, &except) {
            return Ok(None);
        }
        Proxy::parse(&address).map(Some)
    }

    /// A connection to the proxy.
    fn connect(&self) -> Result<Timed, Error> {
        let addresses: Vec<SocketAddr> =
            (self.host.as_str(), self.port).to_socket_addrs()?.collect();
        tcp(&self.host, &addresses, None)
    }

    /// A tunnel through the proxy to `url`'s host.
    fn tunnel(&self, url: &Url) -> Result<Timed, Error> {
        let to = format!("{}:{}", url.host(), port_of(url));
        let mut request = format!("CONNECT {to} HTTP/1.1\r\nHost: {to}\r\n");
        if let Some(authorization) = &self.authorization {
            request.push_str(&format!("Proxy-Authorization: {authorization}\r\n"));
        }
        request.push_str("\r\n");
        let mut stream = self.connect()?;
        stream.write_all(request.as_bytes())?;
        // A byte at a time: what follows the head is TLS's.
        let mut reader = BufReader::with_capacity(1, &mut stream);
        let status = read_head(&mut reader)?.status;
        if !(200..300).contains(&status) {
            let why = format!("the proxy refused a connection to {to} (HTTP {status})");
            return Err(Error::Io(io::Error::other(why)));
        }
        Ok(stream)
    }
}

/// `text` with its `%XX` escapes decoded, as a proxy's user and password
/// are written; a `%` that escapes nothing stays.
fn percent_decoded(text: &str) -> Vec<u8> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let escaped = text.get(at + 1..at + 3).and_then(|hex| u8::from_str_radix(hex, 16).ok());
        match (bytes[at], escaped) {
            (b'%', Some(byte)) => {
                out.push(byte);
                at += 3;
            }
            (byte, _) => {
                out.push(byte);
                at += 1;
            }
        }
    }
    out
}

/// Whether `url` is fetched without a proxy: this computer's own names and
/// addresses, and those `except` lists. A name in the list stands for the
/// hosts below it too, `*` for every host, and an entry with a port for
/// that port alone.
fn bypasses(url: &Url, except: &str) -> bool {
    let host = bare_host(url);
    let loopback = host == "localhost"
        || host.parse::<std::net::IpAddr>().is_ok_and(|address| address.is_loopback());
    loopback
        || except.split(',').map(str::trim).filter(|entry| !entry.is_empty()).any(|entry| {
            let (name, port) = match entry.rsplit_once(':') {
                // More than one colon is an IPv6 address.
                Some((name, port)) if !name.contains(':') || name.ends_with(']') => {
                    (name, port.parse::<u16>().ok())
                }
                _ => (entry, None),
            };
            if port.is_some_and(|port| port != port_of(url)) {
                return false;
            }
            let name = name.trim_start_matches('[').trim_end_matches(']');
            let name = name.trim_start_matches("*.").trim_start_matches('.').to_ascii_lowercase();
            name == "*"
                || host == name
                || host.strip_suffix(&name).is_some_and(|rest| rest.ends_with('.'))
        })
}

/// The Host header of a request for `url`: its host, and its port when
/// the address names one.
#[must_use]
pub fn host_header(url: &Url) -> String {
    match url.port() {
        Some(port) => format!("{}:{port}", url.host()),
        None => url.host().to_string(),
    }
}

/// The request for `url`, from byte `offset` on when it is not 0, as it is
/// sent to the server, or to `proxy`, which is given the whole address.
fn request(url: &Url, offset: u64, proxy: Option<&Proxy>) -> String {
    let host = host_header(url);
    let target = match proxy {
        Some(_) => format!("{}://{host}{}", url.scheme(), url.path_and_query()),
        None => url.path_and_query().to_string(),
    };
    let authorization = proxy
        .and_then(|proxy| proxy.authorization.as_ref())
        .map_or_else(String::new, |value| format!("Proxy-Authorization: {value}\r\n"));
    let range = if offset > 0 { format!("Range: bytes={offset}-\r\n") } else { String::new() };
    format!(
        "GET {target} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: Dukovo-tuf/1\r\n\
         Accept: */*\r\nAccept-Encoding: identity\r\n{range}{authorization}\
         Connection: close\r\n\r\n"
    )
}

/// Fetches `url`, following redirects: the body of its 200 answer, to
/// read as it arrives.
///
/// # Errors
///
/// [`Error::NotFound`] when the server says the file is not there; any
/// other failure to connect or to get a 200 answer.
pub fn get(url: &Url) -> Result<Body, Error> {
    fetch(url, false, 0).map(|(body, _)| body)
}

/// Fetches `url` from byte `offset` on, to go on with a download cut
/// short, following redirects as [`get`] does: the body, and whether it
/// starts at `offset` (206) or is the whole file (200), as from a server
/// that does not send parts.
///
/// # Errors
///
/// As [`get`]; [`Error::Status`] with 416 when the file is no longer than
/// `offset`.
pub fn get_from(url: &Url, offset: u64) -> Result<(Body, bool), Error> {
    fetch(url, false, offset)
}

/// Fetches `url` as [`get`] does, over TLS only: an `http://` address,
/// or a redirect to one, is refused before anything is asked of it. For
/// what no signature checks, such as an installer's setup file, whose
/// only protection on the way is TLS.
///
/// # Errors
///
/// [`Error::Url`] for an address or a redirect that is not `https://`;
/// otherwise as [`get`].
pub fn get_https(url: &Url) -> Result<Body, Error> {
    fetch(url, true, 0).map(|(body, _)| body)
}

/// An answer to [`exchange`]: its status, its headers, and its body to
/// read as it arrives.
#[derive(Debug)]
pub struct Answer {
    /// The status, such as 200 or 404.
    pub status: u16,
    /// Every header, its name in lowercase, in the order the server sent
    /// them; a name sent twice is here twice.
    pub headers: Vec<(String, String)>,
    /// The body; none for a HEAD request.
    pub body: Body,
}

/// Sends `method` for `url` with `headers` besides Host, Content-Length
/// and Connection, and `body`, and gives the answer whatever its status,
/// following no redirect.
///
/// # Errors
///
/// [`Error::Url`] for an address that is not http or https, or a header
/// with a line break in it; a failure to connect, send or read the
/// answer's head.
pub fn exchange(
    method: &str,
    url: &Url,
    headers: &[(&str, &str)],
    body: &[u8],
) -> Result<Answer, Error> {
    exchange_at(method, url, None, headers, body)
}

/// [`exchange`], connecting only to one of `addresses`, which the caller
/// resolved from `url`'s host and checked, so that no second lookup can
/// lead the request elsewhere; TLS still checks the certificate against
/// the host's name. The connection, the answer's head and its body, however
/// slowly it is read, end at `until`.
///
/// # Errors
///
/// As [`exchange`], and at `until`.
pub fn exchange_to(
    method: &str,
    url: &Url,
    (addresses, until): (&[SocketAddr], Instant),
    headers: &[(&str, &str)],
    body: &[u8],
) -> Result<Answer, Error> {
    exchange_at(method, url, Some((addresses, until)), headers, body)
}

/// [`exchange`] at the addresses of `checked` when given.
fn exchange_at(
    method: &str,
    url: &Url,
    checked: Option<Checked<'_>>,
    headers: &[(&str, &str)],
    body: &[u8],
) -> Result<Answer, Error> {
    let line_break = |text: &str| text.contains(['\r', '\n']);
    if line_break(method)
        || headers.iter().any(|(name, value)| line_break(name) || line_break(value))
    {
        return Err(Error::Url("a request's header has a line break in it".into()));
    }
    let mut head = format!(
        "{method} {} HTTP/1.1\r\nHost: {}\r\nUser-Agent: Dukovo/1\r\n\
         Accept-Encoding: identity\r\nConnection: close\r\nContent-Length: {}\r\n",
        url.path_and_query(),
        host_header(url),
        body.len()
    );
    for (name, value) in headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str("\r\n");
    let mut connection = connect_to(url, checked)?;
    connection.write_all(head.as_bytes())?;
    connection.write_all(body)?;
    connection.flush()?;
    let mut reader: BufReader<Box<dyn Read + Send>> =
        BufReader::with_capacity(64 * 1024, Box::new(connection));
    let answer = read_head(&mut reader)?;
    let framing = if method == "HEAD" { Framing::Length(0) } else { answer.framing };
    Ok(Answer { status: answer.status, headers: answer.headers, body: Body::new(reader, framing) })
}

/// Whether `url` may be fetched: any http or https address, or only an
/// https one when `https_only`.
fn allowed(url: &Url, https_only: bool) -> Result<(), Error> {
    if https_only && url.scheme() != "https" {
        return Err(Error::Url(format!("{}: only https:// addresses are used", url.scheme())));
    }
    Ok(())
}

/// [`get`], over TLS only when `https_only`, the first address and every
/// redirect alike, from byte `offset` on: the body, and whether it is a
/// part (206).
fn fetch(url: &Url, https_only: bool, offset: u64) -> Result<(Body, bool), Error> {
    fetch_through(url, https_only, offset, &|name| std::env::var(name).ok())
}

/// [`fetch`], with the proxy the variables `variable` reads name.
fn fetch_through(
    url: &Url,
    https_only: bool,
    offset: u64,
    variable: &dyn Fn(&str) -> Option<String>,
) -> Result<(Body, bool), Error> {
    let mut url = url.clone();
    for _ in 0..=REDIRECTS {
        allowed(&url, https_only)?;
        let tls = is_tls(&url)?;
        // Each address of a redirect has its own proxy, or none.
        let proxy = Proxy::of(&url, variable)?;
        let (mut connection, forwarded) = match &proxy {
            None => (connect_to(&url, None)?, None),
            Some(proxy) if tls => (secure(&url, proxy.tunnel(&url)?)?, None),
            Some(proxy) => (Connection::Plain(proxy.connect()?), Some(proxy)),
        };
        connection.write_all(request(&url, offset, forwarded).as_bytes())?;
        connection.flush()?;
        let mut reader: BufReader<Box<dyn Read + Send>> =
            BufReader::with_capacity(64 * 1024, Box::new(connection));
        let head = read_head(&mut reader)?;
        match head.status {
            200 => return Ok((Body::new(reader, head.framing), false)),
            206 if offset > 0 => return Ok((Body::new(reader, head.framing), true)),
            301 | 302 | 303 | 307 | 308 => {
                let location = head.location.ok_or(Error::Status(head.status))?;
                url = url
                    .resolve(&location)
                    .map_err(|err| Error::Url(format!("a redirect: {err}")))?;
            }
            403 | 404 | 410 => return Err(Error::NotFound(head.status)),
            other => return Err(Error::Status(other)),
        }
    }
    Err(Error::Redirects)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::thread;

    fn head(text: &str) -> io::Result<Head> {
        read_head(&mut BufReader::new(text.as_bytes()))
    }

    fn body(framing: Framing, bytes: &'static [u8]) -> io::Result<Vec<u8>> {
        let reader: BufReader<Box<dyn Read + Send>> = BufReader::new(Box::new(bytes));
        let mut out = Vec::new();
        Body::new(reader, framing).read_to_end(&mut out)?;
        Ok(out)
    }

    fn variables(set: &'static [(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        |name| set.iter().find(|(known, _)| *known == name).map(|(_, value)| (*value).to_string())
    }

    #[test]
    fn a_proxy_is_read_from_the_usual_variables() {
        let url = Url::parse("https://github.com/a").unwrap();
        let of = |set| Proxy::of(&url, &variables(set)).unwrap();
        assert_eq!(of(&[]), None);
        let upper = of(&[("HTTPS_PROXY", "http://proxy.corp:3128/")]).unwrap();
        assert_eq!((upper.host.as_str(), upper.port), ("proxy.corp", 3128));
        let lower = of(&[("HTTPS_PROXY", "http://a:1"), ("https_proxy", "b")]).unwrap();
        assert_eq!((lower.host.as_str(), lower.port), ("b", 80));
        let named = of(&[("https_proxy", "http://alex:p%40ss@[::1]:8")]).unwrap();
        assert_eq!(named.host, "::1");
        assert_eq!(named.authorization.as_deref(), Some("Basic YWxleDpwQHNz"));
        // Only the lowercase name counts for http.
        let plain = Url::parse("http://github.com/a").unwrap();
        let upper = variables(&[("HTTP_PROXY", "http://a:1"), ("HTTPS_PROXY", "http://a:1")]);
        assert_eq!(Proxy::of(&plain, &upper).unwrap(), None);
        for bad in ["socks5://a:1", "https://a:1", "http://a:b c"] {
            let why = Proxy::parse(bad).unwrap_err().to_string();
            assert!(why.contains("proxy"), "{why}");
        }
    }

    #[test]
    fn no_proxy_names_hosts_their_subdomains_and_ports() {
        let skips = |url: &str, except: &str| bypasses(&Url::parse(url).unwrap(), except);
        assert!(skips("https://github.com/x", "example.org, github.com"));
        assert!(skips("https://objects.github.com/x", ".github.com"));
        assert!(skips("https://objects.github.com/x", "*.github.com"));
        assert!(skips("https://github.com/x", "*"));
        assert!(skips("https://github.com/x", "github.com:443"));
        assert!(!skips("https://github.com/x", "github.com:80"));
        assert!(!skips("https://notgithub.com/x", "github.com"));
        assert!(!skips("https://github.com/x", ""));
        for own in ["http://localhost:1/", "http://127.0.0.2/", "http://[::1]:5/"] {
            assert!(skips(own, ""), "{own}");
        }
    }

    #[test]
    fn a_proxy_is_given_the_whole_address_and_tunnels_https() {
        let (proxy, server) = serve(vec![
            "HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok",
            "HTTP/1.1 407 Proxy Authentication Required\r\nContent-Length: 0\r\n\r\n",
        ]);
        let address = proxy.to_string();
        let address = address.strip_prefix("http://").unwrap().trim_end_matches('/').to_string();
        let through = move |name: &str| match name {
            "http_proxy" | "https_proxy" => Some(format!("http://u:p@{address}")),
            _ => None,
        };
        let url = Url::parse("http://sdk.invalid/index/1.root.json").unwrap();
        let mut text = String::new();
        fetch_through(&url, false, 0, &through).unwrap().0.read_to_string(&mut text).unwrap();
        assert_eq!(text, "ok");
        let secure = Url::parse("https://sdk.invalid/x").unwrap();
        let why = fetch_through(&secure, false, 0, &through).unwrap_err().to_string();
        assert!(why.contains("407"), "{why}");
        let requests = server.join().unwrap();
        assert!(requests[0].starts_with("GET http://sdk.invalid/index/1.root.json HTTP/1.1\r\n"));
        assert!(requests[0].contains("\r\nProxy-Authorization: Basic dTpw\r\n"), "{requests:?}");
        assert!(requests[1].starts_with("CONNECT sdk.invalid:443 HTTP/1.1\r\n"), "{requests:?}");
        assert!(requests[1].contains("\r\nProxy-Authorization: Basic dTpw\r\n"));
    }

    #[test]
    fn only_https_is_fetched_when_asked() {
        let plain = Url::parse("http://example.org/install.json").unwrap();
        let secure = Url::parse("https://example.org/install.json").unwrap();
        assert!(allowed(&plain, false).is_ok());
        assert!(allowed(&secure, true).is_ok());
        let refused = allowed(&plain, true).unwrap_err().to_string();
        assert_eq!(refused, "http: only https:// addresses are used");
        // Refused before any connection is made.
        assert!(matches!(get_https(&plain), Err(Error::Url(_))));
    }

    #[test]
    fn heads_say_how_bodies_end() {
        let ok = head("HTTP/1.1 200 OK\r\nContent-Length: 12\r\n\r\n").unwrap();
        assert_eq!(
            ok,
            Head {
                status: 200,
                location: None,
                headers: vec![("content-length".into(), "12".into())],
                framing: Framing::Length(12),
            }
        );
        let chunked = head(
            "HTTP/1.1 200 OK\r\ncontent-length: 3\r\nTransfer-Encoding: gzip, chunked\r\n\r\n",
        )
        .unwrap();
        assert_eq!(chunked.framing, Framing::Chunked { left: 0, started: false, done: false });
        let close = head("HTTP/1.0 200 OK\nServer: x\n\n").unwrap();
        assert_eq!(close.framing, Framing::Close);
        let moved = head("HTTP/1.1 301 Moved\r\nLocation: /b/c.json\r\n\r\n").unwrap();
        assert_eq!(moved.location.as_deref(), Some("/b/c.json"));
        assert!(head("SSH-2.0-OpenSSH\r\n\r\n").is_err());
        assert!(head("HTTP/1.1 200 OK\r\nContent-Length: x\r\n\r\n").is_err());
        assert!(head("HTTP/1.1 200 OK\r\nno colon\r\n\r\n").is_err());
        assert!(head("HTTP/1.1 200 OK\r\n").is_err());
    }

    #[test]
    fn every_header_is_kept_in_order_with_its_name_in_lowercase() {
        let found = head(
            "HTTP/1.1 200 OK\r\nReplay-Nonce: abc\r\nLink: <a>;rel=\"up\"\r\n\
             link:  <b>;rel=\"alternate\" \r\nRetry-After: 3\r\nContent-Length: 0\r\n\r\n",
        )
        .unwrap();
        let names: Vec<&str> = found.headers.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, ["replay-nonce", "link", "link", "retry-after", "content-length"]);
        assert_eq!(found.headers[0].1, "abc");
        // A value is kept whole, without the spaces around it.
        assert_eq!(found.headers[1].1, "<a>;rel=\"up\"");
        assert_eq!(found.headers[2].1, "<b>;rel=\"alternate\"");
    }

    #[test]
    fn headers_that_make_the_head_longer_than_the_cap_are_refused() {
        let line = format!("X-Padding: {}\r\n", "a".repeat(1000));
        let lines = HEAD / line.len();
        let within = format!("HTTP/1.1 200 OK\r\n{}\r\n", line.repeat(lines - 1));
        assert_eq!(head(&within).unwrap().headers.len(), lines - 1);
        let over = format!("HTTP/1.1 200 OK\r\n{}\r\n", line.repeat(lines + 1));
        assert!(head(&over).unwrap_err().to_string().contains("too long"));
    }

    #[test]
    fn bodies_end_where_their_framing_says() {
        assert_eq!(body(Framing::Length(5), b"hello world").unwrap(), b"hello");
        assert!(body(Framing::Length(20), b"hello world").is_err());
        assert_eq!(body(Framing::Close, b"hello world").unwrap(), b"hello world");
        let chunked = Framing::Chunked { left: 0, started: false, done: false };
        let text = b"5\r\nhello\r\n6;ext=1\r\n world\r\n0\r\nTrailer: x\r\n\r\nafter";
        assert_eq!(body(chunked, text).unwrap(), b"hello world");
        assert!(body(chunked, b"5\r\nhel").is_err());
        assert!(body(chunked, b"5\r\nhelloXX\r\n0\r\n\r\n").is_err());
        assert!(body(chunked, b"zz\r\n").is_err());
    }

    /// Serves each of `answers` to one connection in turn, and gives back
    /// the requests it was sent.
    fn serve(answers: Vec<&'static str>) -> (Url, thread::JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
        let server = thread::spawn(move || {
            let mut requests = Vec::new();
            for answer in answers {
                let (mut stream, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut request = String::new();
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line == "\r\n" || line.is_empty() {
                        break;
                    }
                    request.push_str(&line);
                }
                requests.push(request);
                stream.write_all(answer.as_bytes()).unwrap();
            }
            requests
        });
        (url, server)
    }

    #[test]
    fn a_download_goes_on_from_where_it_was_cut() {
        let (url, server) = serve(vec![
            "HTTP/1.1 206 Partial Content\r\nContent-Length: 3\r\n\r\ndef",
            "HTTP/1.1 200 OK\r\nContent-Length: 6\r\n\r\nabcdef",
            "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Length: 0\r\n\r\n",
        ]);
        let url = url.resolve("files/abc").unwrap();
        let mut text = String::new();
        let (mut body, part) = get_from(&url, 3).unwrap();
        body.read_to_string(&mut text).unwrap();
        assert_eq!((text.as_str(), part), ("def", true));
        // A server that sends the whole file again.
        let (mut body, part) = get_from(&url, 3).unwrap();
        text.clear();
        body.read_to_string(&mut text).unwrap();
        assert_eq!((text.as_str(), part), ("abcdef", false));
        assert!(matches!(get_from(&url, 6), Err(Error::Status(416))));
        let requests = server.join().unwrap();
        assert!(requests.iter().all(|r| r.contains("\r\nRange: bytes=")), "{requests:?}");
        assert!(requests[0].starts_with("GET /files/abc HTTP/1.1\r\n"));
    }

    #[test]
    fn an_exchange_sends_its_method_headers_and_body() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let url = Url::parse(&format!("http://{address}/bucket/a%20b?x-id=1")).unwrap();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut head = String::new();
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line == "\r\n" || line.is_empty() {
                    break;
                }
                head.push_str(&line);
            }
            let length: usize = head
                .lines()
                .find_map(|l| l.strip_prefix("Content-Length: "))
                .unwrap()
                .parse()
                .unwrap();
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            stream
                .write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 7\r\n\r\ndenied!")
                .unwrap();
            (head, body)
        });
        let mut answer =
            exchange("PUT", &url, &[("x-amz-date", "20130524T000000Z")], b"hello").unwrap();
        let mut text = String::new();
        answer.body.read_to_string(&mut text).unwrap();
        assert_eq!((answer.status, text.as_str()), (403, "denied!"));
        assert_eq!(answer.headers, [("content-length".to_string(), "7".to_string())]);
        let (head, body) = server.join().unwrap();
        assert!(head.starts_with("PUT /bucket/a%20b?x-id=1 HTTP/1.1\r\n"), "{head}");
        assert!(head.contains(&format!("\r\nHost: {address}\r\n")), "{head}");
        assert!(head.contains("\r\nContent-Length: 5\r\n"), "{head}");
        assert!(head.contains("\r\nx-amz-date: 20130524T000000Z\r\n"), "{head}");
        assert_eq!(body, b"hello");
        // A header that would start another is refused before any
        // connection is made.
        assert!(matches!(exchange("GET", &url, &[("a", "b\r\nEvil: 1")], b""), Err(Error::Url(_))));
    }

    #[test]
    fn a_server_that_drips_its_head_or_its_body_is_left_at_the_time_it_was_given() {
        for start in ["HTTP/1.1 200 OK\r\nX-Slow: ", "HTTP/1.1 200 OK\r\n\r\n"] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let address = listener.local_addr().unwrap();
            let server = thread::spawn(move || {
                let (mut stream, _) = listener.accept().unwrap();
                stream.write_all(start.as_bytes()).unwrap();
                // Until the other end is gone.
                while stream.write_all(b"a").is_ok() {
                    thread::sleep(Duration::from_millis(20));
                }
            });
            let url = Url::parse(&format!("http://{address}/a")).unwrap();
            let began = Instant::now();
            let until = began + Duration::from_millis(300);
            let got = exchange_to("GET", &url, (&[address], until), &[], &[])
                .map_err(io::Error::other)
                .and_then(|answer| io::copy(&mut { answer.body }, &mut io::sink()));
            assert!(got.is_err(), "{start:?}");
            assert!(began.elapsed() < TIMEOUT / 3, "{start:?}");
            server.join().unwrap();
        }
        // Nothing is begun after it.
        let url = Url::parse("http://127.0.0.1:9/a").unwrap();
        let past = (&["127.0.0.1:9".parse().unwrap()][..], Instant::now());
        assert!(exchange_to("GET", &url, past, &[], &[]).is_err());
    }

    #[test]
    fn a_fetch_follows_redirects_and_says_what_is_not_there() {
        let (url, server) = serve(vec![
            "HTTP/1.1 302 Found\r\nLocation: /real/1.root.json?x=1\r\nContent-Length: 0\r\n\r\n",
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\n{}\r\n0\r\n\r\n",
            "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n",
            "HTTP/1.1 500 Oops\r\nContent-Length: 0\r\n\r\n",
        ]);
        let mut text = String::new();
        get(&url.resolve("1.root.json").unwrap()).unwrap().read_to_string(&mut text).unwrap();
        assert_eq!(text, "{}");
        assert!(matches!(get(&url.resolve("2.root.json").unwrap()), Err(Error::NotFound(404))));
        assert!(matches!(get(&url.resolve("timestamp.json").unwrap()), Err(Error::Status(500))));
        let requests = server.join().unwrap();
        assert!(requests[0].starts_with("GET /1.root.json HTTP/1.1\r\n"), "{}", requests[0]);
        assert!(requests[1].starts_with("GET /real/1.root.json?x=1 HTTP/1.1\r\n"));
        assert!(requests[1].contains(&format!("Host: 127.0.0.1:{}\r\n", url.port().unwrap())));
        assert!(matches!(get(&Url::parse("ftp://example.org/x").unwrap()), Err(Error::Url(_))));
    }

    #[test]
    fn redirects_end() {
        let (url, server) =
            serve(vec!["HTTP/1.1 301 Moved\r\nLocation: /again\r\n\r\n"; REDIRECTS + 1]);
        assert!(matches!(get(&url), Err(Error::Redirects)));
        assert_eq!(server.join().unwrap().len(), REDIRECTS + 1);
    }
}
