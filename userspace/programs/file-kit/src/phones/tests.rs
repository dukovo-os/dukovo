// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A phone-files that the test plays, and a kernel whose devices are files
//! in a folder and whose count of changes is a pipe.

use std::io::Write;
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixListener;

use file_work::phones::Kind;

use super::*;
use crate::scratch::{Scratch, next};

/// What the test plays.
struct Played {
    scratch: Scratch,
    listener: UnixListener,
    /// What the kernel's count is read from, open for as long as this is.
    _count: io::PipeReader,
    change: io::PipeWriter,
    phones: Phones,
}

impl Played {
    fn new() -> Played {
        let scratch = Scratch::new();
        scratch.folder("devices");
        let listener = UnixListener::bind(scratch.path("socket")).unwrap();
        let (count, change) = io::pipe().unwrap();
        let phones = Phones {
            socket: scratch.path("socket").into(),
            devices: scratch.path("devices").into(),
            changes: format!("/proc/self/fd/{}", count.as_raw_fd()).into(),
        };
        // What the first note reads.
        (&change).write_all(b"0\n").unwrap();
        Played { scratch, listener, _count: count, change, phones }
    }

    /// Plugs a device in or pulls it out.
    fn plug(&self, name: &str, is_there: bool) {
        let name = format!("devices/{name}");
        if is_there {
            self.scratch.write(&name, "");
        } else {
            self.scratch.remove(&name);
        }
        (&self.change).write_all(b"1\n").unwrap();
    }

    /// The next connection, which asks for `ask`.
    fn asked(&self, ask: &Ask) -> UnixStream {
        let (stream, _) = self.listener.accept().unwrap();
        let asked: Ask = lines::read(&mut BufReader::new(&stream)).unwrap().unwrap();
        assert_eq!(asked, *ask);
        stream
    }
}

fn phone(name: &str, is_open: bool) -> Phone {
    let path = format!("/phones/{name}");
    Phone { path, name: name.into(), kind: Kind::Phone, known_by: "1".into(), is_open }
}

fn waits<T: Send + 'static>(future: impl Future<Output = T> + Send + 'static) -> T {
    let runtime = tokio::runtime::Builder::new_current_thread().build().unwrap();
    runtime.block_on(future)
}

#[test]
fn phones_are_followed_and_nothing_is_asked_without_one() {
    let played = Played::new();
    let mut followed = played.phones.follow();
    assert_eq!(next(&mut followed).0.len(), 0);
    played.plug("sda", true);
    played.plug("image0", true);
    let mut stream = played.asked(&Ask::Phones);
    for phones in [vec![phone("a", false)], vec![phone("a", true)]] {
        lines::write(&mut stream, &Say::Phones(phones.clone())).unwrap();
        assert_eq!(*next(&mut followed).0, *phones);
    }

    // It is let go of once no phone is plugged in, so that it can end.
    played.plug("image0", false);
    assert_eq!(next(&mut followed).0.len(), 0);
    assert_eq!(lines::read::<Ask>(&mut BufReader::new(&stream)).unwrap(), None);

    // One that ends is asked again.
    played.plug("image1", true);
    let mut stream = played.asked(&Ask::Phones);
    lines::write(&mut stream, &Say::Phones(vec![phone("b", true)])).unwrap();
    assert_eq!(next(&mut followed).0[0].name, "b");
    drop(stream);
    assert_eq!(next(&mut followed).0.len(), 0);
    let stream = played.asked(&Ask::Phones);

    drop(followed);
    assert_eq!(lines::read::<Ask>(&mut BufReader::new(&stream)).unwrap(), None);
}

#[test]
fn photos_are_told_as_they_are_found() {
    let played = Played::new();
    let photo = |name: &str| Photo {
        path: format!("/phones/a/{name}"),
        size: 1,
        taken: None,
        video: false,
    };
    let says = |lines: &[Say]| {
        let mut looks = played.phones.photos("/phones/a");
        let mut stream = played.asked(&Ask::Photos("/phones/a".into()));
        lines.iter().for_each(|line| lines::write(&mut stream, line).unwrap());
        drop(stream);
        lines.iter().map(|_| next(&mut looks)).collect::<Vec<_>>()
    };
    let (one, two) = (vec![photo("1.jpg")], vec![photo("2.jpg"), photo("3.jpg")]);
    let looks = says(&[Say::Photos(one.clone()), Say::Photos(two.clone()), Say::Done]);
    assert_eq!(looks, [Look::Found(one.clone()), Look::Found(two), Look::Done]);
    let looks = says(&[Say::Photos(one), Say::Refused(Why::DriveGone)]);
    assert_eq!(looks[1], Look::Failed(Why::DriveGone));

    let mut looks = played.phones.photos("/phones/a");
    drop(played.asked(&Ask::Photos("/phones/a".into())));
    assert_eq!(next(&mut looks), Look::Failed(Why::DriveGone), "it ended");
}

#[test]
fn a_phone_is_let_go_of_or_the_answer_says_why_not() {
    let played = Played::new();
    for (says, result) in [(Say::Done, Ok(())), (Say::Refused(Why::InUse), Err(Why::InUse))] {
        let phones = played.phones.clone();
        let asker =
            thread::spawn(move || waits(async move { phones.disconnect("/phones/a").await }));
        let mut stream = played.asked(&Ask::Disconnect("/phones/a".into()));
        lines::write(&mut stream, &says).unwrap();
        assert_eq!(asker.join().unwrap(), result);
    }
    let gone = Phones { socket: "/nowhere".into(), ..played.phones.clone() };
    assert!(matches!(waits(async move { gone.disconnect("/a").await }), Err(Why::Other(_))));
}
