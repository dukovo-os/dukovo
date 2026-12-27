// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The way to a computer's SFTP server, over SSH: who the computer is, who
//! the person is, and the stream between.
//!
//! A computer is known by its key. One that shows another key than it had is
//! not spoken to, and one that was never met waits for the person's word.
//! The keys of both sides are with another process ([`crate::keys`]).
//!
//! russh works in tasks of an asynchronous runtime. One thread runs them for
//! all connections, so that a connection nobody uses goes on answering the
//! computer; whoever uses one waits on a thread of its own.

use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use file_work::network::{Secret, Why};
use russh::client::{self, AuthResult, KeyboardInteractiveAuthResponse, Msg};
use russh::keys::PublicKeyOrCertificate;
use russh::keys::agent::AgentIdentity;
use russh::keys::ssh_key::{Algorithm, EcdsaCurve, HashAlg, PublicKey};
use russh::{ChannelMsg, ChannelStream, MethodKind, MethodSet, Preferred};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::runtime::Handle;
use tokio::time::timeout_at;

use crate::keys::{self, Ask, Keys, Met, Say};
use crate::trouble::Trouble;

/// How long nothing may come from a computer before it is asked for a word,
/// and how many such words may stay unanswered.
const QUIET: Duration = Duration::from_secs(30);
const UNANSWERED: usize = 3;

/// The kinds of keys that a computer may show, as far as nothing says that
/// it had one of them.
const KINDS: [Algorithm; 4] = [
    Algorithm::Ed25519,
    Algorithm::Ecdsa { curve: EcdsaCurve::NistP256 },
    Algorithm::Ecdsa { curve: EcdsaCurve::NistP384 },
    Algorithm::Ecdsa { curve: EcdsaCurve::NistP521 },
];

/// Who signs in, and with what.
pub struct Who<'a> {
    /// The name there.
    pub user: &'a str,
    /// The password, if it is known.
    pub password: Option<&'a Secret>,
    /// Whether they just typed it: it then goes before their keys.
    pub has_typed: bool,
    /// The passphrase kept for a sealed key, by its file.
    pub passphrase: &'a dyn Fn(&str) -> Option<Secret>,
    /// The fingerprint of the key that the person says is the computer's.
    pub trusted: Option<&'a str>,
}

/// The runtime that all connections share.
fn runtime() -> io::Result<Handle> {
    static RUNTIME: OnceLock<Handle> = OnceLock::new();
    if let Some(handle) = RUNTIME.get() {
        return Ok(handle.clone());
    }
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
    let handle = runtime.handle().clone();
    // Two that come at once both make one, and the second's goes unused.
    let handle = RUNTIME.get_or_init(|| handle).clone();
    thread::Builder::new().name("ssh".into()).spawn(move || {
        runtime.block_on(std::future::pending::<()>());
    })?;
    Ok(handle)
}

/// What the computer showed, and what is made of it.
struct Meeting {
    known: Vec<Met>,
    trusted: Option<String>,
    /// Why the computer is not spoken to.
    trouble: Arc<Mutex<Option<Trouble>>>,
    /// The key to write down.
    new: Arc<Mutex<Option<String>>>,
}

fn set<T>(place: &Mutex<Option<T>>, value: T) {
    *place.lock().unwrap_or_else(PoisonError::into_inner) = Some(value);
}

fn take<T>(place: &Mutex<Option<T>>) -> Option<T> {
    place.lock().unwrap_or_else(PoisonError::into_inner).take()
}

impl Meeting {
    /// What to do about the computer's key: nothing if it is the one it had.
    fn look_at(&self, key: &PublicKey) -> Result<(), Trouble> {
        let shown = keys::bare(key).ok_or_else(|| Trouble::other("a key that cannot be read"))?;
        let fingerprint = key.fingerprint(HashAlg::Sha256).to_string();
        let other = |met: &Met| {
            let (fingerprint, file, line) = (fingerprint.clone(), met.file.clone(), met.line);
            Err(Trouble::Failed(Why::OtherHostKey { fingerprint, file, line }))
        };
        if let Some(met) = self.known.iter().find(|met| met.is_revoked && met.key == shown) {
            return other(met);
        }
        let had = || self.known.iter().filter(|met| !met.is_revoked);
        if had().any(|met| met.key == shown) {
            return Ok(());
        }
        // The kinds of key that it had were asked for first, so it no longer
        // has them. But for one that nothing here can check, as RSA's: it
        // may still have that, and the person is asked.
        if let Some(met) = had().find(|met| KINDS.iter().any(|kind| is_of(met, kind))) {
            return other(met);
        }
        if self.trusted.as_ref() == Some(&fingerprint) {
            set(&self.new, shown);
            return Ok(());
        }
        let kind = match key.algorithm() {
            Algorithm::Ed25519 => "ED25519".into(),
            Algorithm::Ecdsa { .. } => "ECDSA".into(),
            other => other.to_string(),
        };
        Err(Trouble::HostKey { fingerprint, kind, has_another: had().next().is_some() })
    }
}

impl client::Handler for Meeting {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        shown: &PublicKeyOrCertificate,
    ) -> Result<bool, russh::Error> {
        let looked = match shown {
            PublicKeyOrCertificate::PublicKey { key, .. } => self.look_at(key),
            // None was asked for.
            PublicKeyOrCertificate::Certificate(_) => {
                Err(Trouble::other("a certificate in place of a key"))
            }
        };
        let is_it = looked.is_ok();
        looked.err().into_iter().for_each(|trouble| set(&self.trouble, trouble));
        Ok(is_it)
    }
}

fn is_of(met: &Met, kind: &Algorithm) -> bool {
    met.key.split(' ').next() == Some(kind.as_str())
}

/// [`KINDS`] with those of the keys that the computer had first, so that it
/// shows one of them if it still can.
fn kinds(known: &[Met]) -> Vec<Algorithm> {
    let had = |kind: &Algorithm| known.iter().any(|met| is_of(met, kind));
    let (mut first, rest): (Vec<_>, Vec<_>) = KINDS.into_iter().partition(had);
    first.extend(rest);
    first
}

/// What let the person in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LetIn {
    /// Nothing that they know: the computer asked for nothing, or took a key
    /// that is not sealed.
    Freely,
    /// The password.
    ByPassword,
    /// The passphrase of the key in this file.
    ByPassphrase(String),
}

/// Signs by asking for it.
struct Signer<'a, K: Keys> {
    keys: &'a mut K,
    file: &'a str,
    passphrase: &'a dyn Fn(&str) -> Option<Secret>,
    /// Whether the key is sealed and what was tried did not open it.
    sealed: Option<bool>,
    /// Whether a passphrase opened it.
    is_opened: bool,
}

/// Why there is no signature.
#[derive(Debug)]
struct NotSigned(String);

impl From<russh::SendError> for NotSigned {
    fn from(_: russh::SendError) -> NotSigned {
        NotSigned("the connection ended".into())
    }
}

impl<K: Keys + Send> russh::Signer for Signer<'_, K> {
    type Error = NotSigned;

    // The two waits in it are for the process next door, on the thread of
    // whoever connects.
    fn auth_sign(
        &mut self,
        _: &AgentIdentity,
        _: Option<HashAlg>,
        mut data: Vec<u8>,
    ) -> impl Future<Output = Result<Vec<u8>, NotSigned>> + Send {
        let signed = self.sign(&data);
        async move {
            let signature = signed?;
            let length =
                u32::try_from(signature.len()).map_err(|_| NotSigned("too long".into()))?;
            data.extend_from_slice(&length.to_be_bytes());
            data.extend_from_slice(&signature);
            Ok(data)
        }
    }
}

impl<K: Keys> Signer<'_, K> {
    fn sign(&mut self, data: &[u8]) -> Result<Vec<u8>, NotSigned> {
        let mut passphrase = None;
        loop {
            let has_tried = passphrase.is_some();
            let (file, data) = (self.file.to_owned(), data.to_vec());
            match self.keys.ask(Ask::Sign { file, data, passphrase }).map_err(NotSigned)? {
                Say::Signed(signature) => {
                    self.is_opened = has_tried;
                    return Ok(signature);
                }
                Say::Sealed if !has_tried => {
                    passphrase = (self.passphrase)(self.file);
                    if passphrase.is_none() {
                        self.sealed = Some(false);
                        return Err(NotSigned("the key is sealed".into()));
                    }
                }
                Say::Wrong => {
                    self.sealed = Some(true);
                    return Err(NotSigned("the passphrase is wrong".into()));
                }
                Say::Failed(why) => return Err(NotSigned(why)),
                other => return Err(NotSigned(format!("no signature but {other:?}"))),
            }
        }
    }
}

/// Signs in on `session`.
async fn sign_in<K: Keys + Send>(
    session: &mut client::Handle<Meeting>,
    who: &Who<'_>,
    keys: &mut K,
) -> Result<LetIn, Trouble> {
    let mut methods = match session.authenticate_none(who.user).await.map_err(lost)? {
        AuthResult::Success => return Ok(LetIn::Freely),
        AuthResult::Failure { remaining_methods, .. } => remaining_methods,
    };
    let mut sealed = None;
    if methods.contains(&MethodKind::PublicKey) && !who.has_typed {
        let own = match keys.ask(Ask::Keys).map_err(Trouble::other)? {
            Say::Keys(own) => own,
            other => return Err(Trouble::other(format!("no keys but {other:?}"))),
        };
        for key in own {
            let Ok(public) = PublicKey::from_openssh(&key.public) else { continue };
            let passphrase = who.passphrase;
            let mut signer =
                Signer { keys, file: &key.file, passphrase, sealed: None, is_opened: false };
            let done =
                session.authenticate_publickey_with(who.user, public, None, &mut signer).await;
            let (is_sealed, is_opened) = (signer.sealed, signer.is_opened);
            match done {
                Ok(AuthResult::Success) if is_opened => return Ok(LetIn::ByPassphrase(key.file)),
                Ok(AuthResult::Success) => return Ok(LetIn::Freely),
                Ok(AuthResult::Failure { remaining_methods, .. }) => methods = remaining_methods,
                Err(why) => match is_sealed {
                    Some(is_wrong) => {
                        sealed.get_or_insert(Trouble::Passphrase { key: key.file, is_wrong });
                    }
                    None => return Err(Trouble::other(why.0)),
                },
            }
        }
    }
    let takes_password = |methods: &MethodSet| {
        methods.contains(&MethodKind::Password)
            || methods.contains(&MethodKind::KeyboardInteractive)
    };
    let Some(password) = who.password else {
        return Err(match sealed {
            Some(sealed) => sealed,
            None if takes_password(&methods) => Trouble::SignIn { is_wrong: false },
            None => Trouble::Failed(Why::Refused),
        });
    };
    if methods.contains(&MethodKind::Password) {
        let done = session.authenticate_password(who.user, password.0.as_str()).await;
        match done.map_err(lost)? {
            AuthResult::Success => return Ok(LetIn::ByPassword),
            AuthResult::Failure { .. } => return Err(Trouble::SignIn { is_wrong: true }),
        }
    }
    if methods.contains(&MethodKind::KeyboardInteractive) {
        return converse(session, who.user, password).await.map(|()| LetIn::ByPassword);
    }
    Err(Trouble::Failed(Why::Refused))
}

/// Signs in where the computer asks its questions one by one, if the
/// password is the only one.
async fn converse(
    session: &mut client::Handle<Meeting>,
    user: &str,
    password: &Secret,
) -> Result<(), Trouble> {
    let start = session.authenticate_keyboard_interactive_start(user, None::<String>).await;
    let mut said = start.map_err(lost)?;
    let mut has_answered = false;
    loop {
        let answers = match said {
            KeyboardInteractiveAuthResponse::Success => return Ok(()),
            KeyboardInteractiveAuthResponse::Failure { .. } => {
                return Err(Trouble::SignIn { is_wrong: true });
            }
            KeyboardInteractiveAuthResponse::InfoRequest { prompts, .. } => match &prompts[..] {
                [] => Vec::new(),
                [prompt] if !prompt.echo && !has_answered => {
                    has_answered = true;
                    vec![password.0.clone()]
                }
                // Asked anew after a wrong one, by a computer that does not
                // call it a failure; or a code of some device.
                _ if has_answered => return Err(Trouble::SignIn { is_wrong: true }),
                _ => return Err(Trouble::other("it asks more than a password")),
            },
        };
        let answered = session.authenticate_keyboard_interactive_respond(answers).await;
        said = answered.map_err(lost)?;
    }
}

/// The trouble of a connection that failed under a call.
fn lost(error: russh::Error) -> Trouble {
    Trouble::Failed(match error {
        russh::Error::IO(_)
        | russh::Error::Disconnect
        | russh::Error::HUP
        | russh::Error::SendError
        | russh::Error::RecvError
        | russh::Error::ConnectionTimeout
        | russh::Error::KeepaliveTimeout => Why::NoAnswer,
        russh::Error::NoCommonAlgo { .. } => Why::TooOld,
        error => Why::Other(error.to_string()),
    })
}

/// Connects by `stream` to the SFTP server of the computer that is `name` in
/// `known_hosts`, by `until`. Tells what let the person in.
///
/// # Errors
///
/// What the computer or the person has to say first, or why it fails.
pub fn connect<K: Keys + Send>(
    stream: TcpStream,
    name: &str,
    who: &Who<'_>,
    keys: &mut K,
    until: Instant,
) -> Result<(SshStream, LetIn), Trouble> {
    let known = match keys.ask(Ask::Met(name.into())).map_err(Trouble::other)? {
        Say::Met(known) => known,
        other => return Err(Trouble::other(format!("no keys of the computer but {other:?}"))),
    };
    let config = client::Config {
        preferred: Preferred { key: kinds(&known).into(), ..Preferred::DEFAULT },
        keepalive_interval: Some(QUIET),
        keepalive_max: UNANSWERED,
        nodelay: true,
        ..client::Config::default()
    };
    let (trouble, new) = (Arc::new(Mutex::new(None)), Arc::new(Mutex::new(None)));
    let trusted = who.trusted.map(str::to_owned);
    let meeting = Meeting { known, trusted, trouble: trouble.clone(), new: new.clone() };
    let runtime = runtime().map_err(Trouble::other)?;
    stream.set_nonblocking(true).map_err(Trouble::other)?;
    let _within = runtime.enter();
    let connected = async {
        let stream = tokio::net::TcpStream::from_std(stream).map_err(Trouble::other)?;
        let session = client::connect_stream(config.into(), stream, meeting).await;
        let mut session = session.map_err(|error| take(&trouble).unwrap_or_else(|| lost(error)))?;
        // Written down before anything is said to it, as the person's word
        // was for this key.
        if let Some(key) = take(&new) {
            match keys.ask(Ask::Meet { name: name.into(), key }).map_err(Trouble::other)? {
                Say::Done => {}
                other => return Err(Trouble::other(format!("not written down: {other:?}"))),
            }
        }
        let by = sign_in(&mut session, who, keys).await?;
        let mut channel = session.channel_open_session().await.map_err(lost)?;
        channel.request_subsystem(true, "sftp").await.map_err(lost)?;
        loop {
            match channel.wait().await {
                Some(ChannelMsg::Success) => break,
                Some(ChannelMsg::Failure | ChannelMsg::Close | ChannelMsg::Eof) => {
                    return Err(Trouble::Failed(Why::NotOffered));
                }
                None => return Err(Trouble::Failed(Why::NoAnswer)),
                Some(_) => {}
            }
        }
        Ok((session, channel.into_stream(), by))
    };
    let (session, stream, by) = runtime
        .block_on(async { timeout_at(until.into(), connected).await })
        .unwrap_or(Err(Trouble::Failed(Why::NoAnswer)))?;
    Ok((SshStream { runtime, stream: Some(stream), until, _session: session }, by))
}

/// The stream to a computer's SFTP server. The connection ends with it.
pub struct SshStream {
    runtime: Handle,
    /// There until it is let go of.
    stream: Option<ChannelStream<Msg>>,
    until: Instant,
    _session: client::Handle<Meeting>,
}

impl Drop for SshStream {
    fn drop(&mut self) {
        // russh tells the computer of the end in a task that it starts
        // here, and panics on a thread that is in no runtime.
        let _within = self.runtime.enter();
        drop(self.stream.take());
    }
}

impl SshStream {
    /// Does `work` with the stream, until its time is over.
    fn within<T>(
        &mut self,
        work: impl AsyncFnOnce(&mut ChannelStream<Msg>) -> io::Result<T>,
    ) -> io::Result<T> {
        let stream = self.stream.as_mut().ok_or(io::ErrorKind::NotConnected)?;
        let until = self.until.into();
        let done = self.runtime.block_on(async { timeout_at(until, work(stream)).await });
        done.unwrap_or(Err(io::ErrorKind::TimedOut.into()))
    }
}

impl Read for SshStream {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        self.within(async |stream| stream.read(bytes).await)
    }
}

impl Write for SshStream {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.within(async |stream| stream.write(bytes).await)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.within(async |stream| stream.flush().await)
    }
}

impl sftp::Stream for SshStream {
    fn give_up_at(&mut self, until: Instant) {
        self.until = until;
    }
}
