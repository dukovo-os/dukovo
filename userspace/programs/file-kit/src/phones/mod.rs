// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The person's phones and cameras, as phone-files(8) tells of them
//! ([`file_work::phones`]): which there are and whether they show their
//! files ([`Phones::follow`]), the photos on one ([`Phones::photos`], which
//! [`photos`](crate::photos) sorts), letting go of one, and the words for
//! all that ([`words`]).
//!
//! phone-files runs while somebody is connected to it, so nothing here
//! connects before a phone is plugged in. When one does not show though it
//! is plugged in, `log phone-files` and `log authd` say why.

use std::io::BufReader;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::{fs, io, thread};

use file_work::lines;
use file_work::phones::{Ask, Phone, Photo, Say};
use file_work::said::Why;
use file_work::served::Folder;
use futures_core::Stream;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::sync::oneshot;

use follow::Followed;

mod follow;
pub mod words;

/// The phones there are now, in no order that means anything.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct News(pub Arc<[Phone]>);

/// What is told while the photos of a phone are looked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Look {
    /// Some of them.
    Found(Vec<Photo>),
    /// That is all of them.
    Done,
    /// That is all but so many files, which the phone could not read just
    /// then.
    AllBut(u64),
    /// The rest was not found.
    Failed(Why),
}

/// Where the phones are told of.
#[derive(Clone, Debug)]
pub struct Phones {
    /// The socket of the person's phone-files.
    socket: PathBuf,
    /// The folder that has a device for each phone, whoever's it is.
    devices: PathBuf,
    /// The kernel's count of the changes to devices.
    changes: PathBuf,
}

impl Phones {
    /// Those of the person with the account `uid`.
    #[must_use]
    pub fn of(uid: u32) -> Phones {
        Phones {
            socket: Folder::Phones.socket(uid).into(),
            devices: "/devices".into(),
            changes: "/kernel/device_changes".into(),
        }
    }

    /// Tells which phones there are, now and after each change.
    pub fn follow(&self) -> impl Stream<Item = News> + Send + Unpin + use<> {
        Followed::start(self.clone())
    }

    /// Looks for the photos on the phone at `path`, and tells of them while
    /// it does. It stops looking once nobody listens.
    pub fn photos(&self, path: &str) -> impl Stream<Item = Look> + Send + Unpin + use<> {
        let (to, looks) = unbounded_channel();
        let (socket, path, last) = (self.socket.clone(), path.to_owned(), to.clone());
        let looks_for = move || {
            let look = match look(&socket, path, &to) {
                Ok(look) => look,
                Err(error) => Look::Failed(Why::Other(error.to_string())),
            };
            // Whoever asked may be gone.
            let _ = to.send(look);
        };
        if let Err(error) = thread::Builder::new().name("photos".to_owned()).spawn(looks_for) {
            let _ = last.send(Look::Failed(Why::Other(error.to_string())));
        }
        Looks(looks)
    }

    /// Lets go of the phone at `path`, so that it can be unplugged. It is
    /// not there again before that was done.
    ///
    /// # Errors
    ///
    /// Why it was not let go of: [`Why::InUse`] while something is copied
    /// to it or from it.
    pub async fn disconnect(&self, path: &str) -> Result<(), Why> {
        let other = |error: io::Error| Why::Other(error.to_string());
        let (sender, answer) = oneshot::channel();
        let (socket, ask) = (self.socket.clone(), Ask::Disconnect(path.to_owned()));
        let thread = thread::Builder::new().name("disconnect".to_owned());
        let started = thread.spawn(move || {
            let said = connect(&socket, &ask).and_then(|mut from| lines::read(&mut from));
            let _ = sender.send(match said {
                Ok(Some(Say::Done)) => Ok(()),
                Ok(Some(Say::Refused(why))) => Err(why),
                Ok(_) => Err(other(io::ErrorKind::UnexpectedEof.into())),
                Err(error) => Err(other(error)),
            });
        });
        started.map_err(other)?;
        answer.await.unwrap_or_else(|_| Err(other(io::ErrorKind::UnexpectedEof.into())))
    }

    /// Whether any phone is plugged in, this person's or another's.
    fn is_one_there(&self) -> bool {
        let names = fs::read_dir(&self.devices).into_iter().flatten().flatten();
        names.map(|entry| entry.file_name()).any(|name| {
            let number = name.to_str().and_then(|name| name.strip_prefix("image"));
            number.is_some_and(|number| number.bytes().all(|byte| byte.is_ascii_digit()))
        })
    }
}

/// Asks phone-files at `socket`.
fn connect(socket: &Path, ask: &Ask) -> io::Result<BufReader<UnixStream>> {
    let mut stream = UnixStream::connect(socket)?;
    lines::write(&mut stream, ask)?;
    Ok(BufReader::new(stream))
}

/// Tells of the photos on the phone at `path`; what to tell last.
fn look(socket: &Path, path: String, to: &UnboundedSender<Look>) -> io::Result<Look> {
    let mut from = connect(socket, &Ask::Photos(path))?;
    loop {
        match lines::read(&mut from)? {
            Some(Say::Photos(photos)) => {
                if to.send(Look::Found(photos)).is_err() {
                    return Ok(Look::Done);
                }
            }
            Some(Say::Done) => return Ok(Look::Done),
            Some(Say::AllBut(unread)) => return Ok(Look::AllBut(unread)),
            Some(Say::Refused(why)) => return Ok(Look::Failed(why)),
            // It ended, and the phone with it.
            None => return Ok(Look::Failed(Why::DriveGone)),
            Some(_) => return Err(io::ErrorKind::InvalidData.into()),
        }
    }
}

struct Looks(UnboundedReceiver<Look>);

impl Stream for Looks {
    type Item = Look;

    fn poll_next(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Option<Look>> {
        self.0.poll_recv(context)
    }
}

#[cfg(test)]
mod tests;
