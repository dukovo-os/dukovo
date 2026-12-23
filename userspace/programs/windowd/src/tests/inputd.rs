// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! inputd started again under a desktop (ADR 0849): the devices it
//! handed out are heard on, the inputd that is there is asked, and its
//! devices take the place of the ones before.

use std::io::{self, Write as _};
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;

use input::abi::{
    BTN_LEFT, EV_KEY, EV_SYN, InputEvent, KEY_A, KEY_LEFTCTRL, SYN_PAUSED, SYN_REPORT, SYN_RESUMED,
};
use input::kind::Kinds;
use input::service::{REFUSED_FULL, REFUSED_VERSION, Record};
use sysapi::net;
use window_test::Heard;

use super::World;
use crate::devices::Devices;

const SECOND: u64 = 1_000_000_000;

/// The size of the window's own pixels.
const SIZE: (u32, u32) = (320, 200);

/// Where inputd listens in a test: a folder of the test's own, which is
/// gone with it.
struct Listens {
    folder: PathBuf,
    listener: UnixListener,
}

impl Listens {
    fn new(test: &str) -> Listens {
        let folder =
            std::env::temp_dir().join(format!("windowd-inputd-{}-{test}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let listener = UnixListener::bind(folder.join("devices")).unwrap();
        Listens { folder, listener }
    }

    fn socket(&self) -> PathBuf {
        self.folder.join("devices")
    }

    /// The inputd the desktop asked: its end of the connection, once
    /// it has read the desktop's first record and what came with it.
    fn asked(&self) -> UnixStream {
        let (inputd, _) = self.listener.accept().unwrap();
        let mut bytes = [0u8; Record::SIZE];
        let mut came = Vec::new();
        let read = net::receive_with_fds(&inputd, &mut bytes, &mut came, 1).unwrap();
        assert_eq!((read, came.len()), (Record::SIZE, 1), "no holder was named");
        assert_eq!(Record::from_bytes(&bytes), Record::holder());
        inputd
    }
}

impl Drop for Listens {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

/// A description in the place of one that names the desktop's holder
/// of the screens.
fn holder() -> io::Result<OwnedFd> {
    Ok(OwnedFd::from(UnixStream::pair()?.0))
}

/// Fails if a holder is asked for: no try is due.
fn no_holder() -> io::Result<OwnedFd> {
    panic!("inputd is asked when no try is due")
}

/// `inputd` hands out the device `number`, which is `kinds`. Returns
/// the other end of the device's file, which says nothing.
fn hands(inputd: &UnixStream, number: u32, kinds: Kinds) -> UnixStream {
    let (file, device) = UnixStream::pair().unwrap();
    let record = Record::device(number, kinds).to_bytes();
    net::send_with_fds(inputd, &record, &[file.as_fd()]).unwrap();
    device
}

/// `inputd` says `record`, with which nothing comes.
fn says(inputd: &UnixStream, record: Record) {
    net::send_with_fds(inputd, &record.to_bytes(), &[]).unwrap();
}

/// Has `devices` take in everything inputd sent, at `now_ns`. One read
/// returns what came with one description.
fn takes_in(devices: &mut Devices, world: &mut World, now_ns: u64) {
    for _ in 0..8 {
        devices.inputd_wrote(now_ns, &mut world.desktop);
    }
}

#[test]
fn the_inputd_that_is_started_again_is_asked_and_its_devices_take_the_place_of_the_old() {
    let listens = Listens::new("again");
    let mut world = World::one_screen();
    let program = world.program();
    world.show(&program, SIZE, 7);
    world.heard(&program, |heard| *heard == Heard::Keyboard(true));
    let (ours, first) = UnixStream::pair().unwrap();
    ours.set_nonblocking(true).unwrap();
    let mut devices = Devices::of(ours, &listens.socket());
    let now = world.now();
    let _old = [hands(&first, 0, Kinds::KEYBOARD), hands(&first, 1, Kinds::POINTER)];
    says(&first, Record::ready(2));
    takes_in(&mut devices, &mut world, now);
    assert_eq!(devices.waited_on().count(), 2);
    assert_eq!(devices.due(), None);
    // A key is held when inputd goes: the devices are heard on.
    world.desktop.key(now, KEY_A, true);
    let pressed = Heard::Key { code: u32::from(KEY_A), pressed: true };
    world.heard(&program, move |heard| *heard == pressed);
    drop(first);
    takes_in(&mut devices, &mut world, now);
    assert!(devices.inputd().is_none());
    assert_eq!(devices.waited_on().count(), 2);
    // It is asked a second later, and not before.
    assert_eq!(devices.due(), Some(now + SECOND));
    devices.ask_again(now + SECOND - 1, no_holder);
    devices.ask_again(now + SECOND, holder);
    let second = listens.asked();
    assert!(devices.inputd().is_some());
    assert_eq!(devices.due(), None);
    // Until it speaks, the old devices are the desktop's.
    takes_in(&mut devices, &mut world, now + SECOND);
    assert_eq!(devices.waited_on().count(), 2);
    // Its first device takes the place of them all, and the key that
    // was held is let go: no device is left to say so.
    let _keyboard = hands(&second, 0, Kinds::KEYBOARD);
    takes_in(&mut devices, &mut world, now + SECOND);
    assert_eq!(devices.waited_on().count(), 1);
    let released = Heard::Key { code: u32::from(KEY_A), pressed: false };
    world.heard(&program, move |heard| *heard == released);
    // And those that come and go from then on are its own to say.
    let _pointer = hands(&second, 1, Kinds::POINTER);
    says(&second, Record::ready(2));
    let _plugged_in = hands(&second, 5, Kinds::POINTER);
    takes_in(&mut devices, &mut world, now + SECOND);
    assert_eq!(devices.waited_on().count(), 3);
    says(&second, Record::gone(1));
    takes_in(&mut devices, &mut world, now + SECOND);
    assert_eq!(devices.waited_on().count(), 2);
}

#[test]
fn an_inputd_that_stays_away_is_asked_ever_more_slowly_and_one_that_refuses_no_more() {
    let listens = Listens::new("away");
    let mut world = World::one_screen();
    let (ours, first) = UnixStream::pair().unwrap();
    ours.set_nonblocking(true).unwrap();
    let mut devices = Devices::of(ours, &listens.socket());
    let _old = hands(&first, 0, Kinds::KEYBOARD);
    takes_in(&mut devices, &mut world, 0);
    drop(first);
    takes_in(&mut devices, &mut world, 0);
    assert_eq!(devices.due(), Some(SECOND));
    // No holder to name: the next try is twice as long after.
    devices.ask_again(SECOND, || Err(io::Error::other("no place is left")));
    assert_eq!(devices.due(), Some(3 * SECOND));
    // It takes the connection and ends before it speaks.
    devices.ask_again(3 * SECOND, holder);
    drop(listens.asked());
    takes_in(&mut devices, &mut world, 3 * SECOND);
    assert_eq!(devices.due(), Some(7 * SECOND));
    // It serves as many programs as it can: one of them may go.
    devices.ask_again(7 * SECOND, holder);
    says(&listens.asked(), Record::refused(REFUSED_FULL));
    takes_in(&mut devices, &mut world, 7 * SECOND);
    assert!(devices.inputd().is_none());
    assert_eq!(devices.due(), Some(15 * SECOND));
    // It does not take the desktop's words: that is its last word, and
    // the devices of the first inputd are heard on.
    devices.ask_again(15 * SECOND, holder);
    says(&listens.asked(), Record::refused(REFUSED_VERSION));
    takes_in(&mut devices, &mut world, 15 * SECOND);
    assert!(devices.inputd().is_none());
    assert_eq!(devices.due(), None);
    assert_eq!(devices.waited_on().count(), 1);
    // Nothing listens: the tries go on, a minute apart at the most.
    drop(listens);
}

/// The device whose file's other end `device` is says `events`: the time,
/// the kind, the code and the value of each.
fn wrote(mut device: &UnixStream, events: &[(u64, u16, u16, i32)]) {
    for &(time_ns, kind, code, value) in events {
        let mut event = [0; InputEvent::SIZE];
        event[InputEvent::OFFSET_TIME_NS..][..8].copy_from_slice(&time_ns.to_le_bytes());
        event[InputEvent::OFFSET_KIND..][..2].copy_from_slice(&kind.to_le_bytes());
        event[InputEvent::OFFSET_CODE..][..2].copy_from_slice(&code.to_le_bytes());
        event[InputEvent::OFFSET_VALUE..][..4].copy_from_slice(&value.to_le_bytes());
        device.write_all(&event).unwrap();
    }
}

#[test]
fn a_key_pressed_as_the_desktop_comes_to_the_front_stays_down_whatever_other_files_say_late() {
    let listens = Listens::new("front");
    let mut world = World::one_screen();
    let program = world.program();
    world.show(&program, SIZE, 7);
    world.heard(&program, |heard| *heard == Heard::Keyboard(true));
    let (ours, inputd) = UnixStream::pair().unwrap();
    ours.set_nonblocking(true).unwrap();
    let mut devices = Devices::of(ours, &listens.socket());
    let first = hands(&inputd, 0, Kinds::KEYBOARD);
    let second = hands(&inputd, 1, Kinds::KEYBOARD);
    let mouse = hands(&inputd, 2, Kinds::POINTER);
    says(&inputd, Record::ready(3));
    takes_in(&mut devices, &mut world, 0);
    // The desktop goes to the back at 20 and comes to the front at 30.
    // Then Ctrl and a button go down, which it reads before what the second
    // keyboard has said until then: that a key was down at 10, among it.
    let front = [(20, EV_SYN, SYN_PAUSED, 0), (30, EV_SYN, SYN_RESUMED, 0)];
    let end = |time_ns| (time_ns, EV_SYN, SYN_REPORT, 0);
    wrote(&first, &front);
    wrote(&first, &[(40, EV_KEY, KEY_LEFTCTRL, 1), end(40)]);
    devices.devices_wrote([0], &mut world.desktop);
    wrote(&mouse, &front);
    wrote(&mouse, &[(50, EV_KEY, BTN_LEFT, 1), end(50)]);
    wrote(&second, &[(10, EV_KEY, KEY_A, 1), end(10)]);
    wrote(&second, &front);
    devices.devices_wrote([2, 1], &mut world.desktop);
    let key = |code: u16, pressed| Heard::Key { code: u32::from(code), pressed };
    let heard = world.heard(&program, move |heard| *heard == key(KEY_A, false));
    let keys: Vec<_> = heard.iter().filter(|heard| matches!(heard, Heard::Key { .. })).collect();
    assert_eq!(keys, [&key(KEY_LEFTCTRL, true), &key(KEY_A, true), &key(KEY_A, false)]);
    let up = |heard: &Heard| matches!(heard, Heard::Button { pressed: false, .. });
    assert!(!heard.iter().any(up), "the button is let go");
    // Both go up as their own devices say.
    wrote(&mouse, &[(60, EV_KEY, BTN_LEFT, 0), end(60)]);
    wrote(&first, &[(70, EV_KEY, KEY_LEFTCTRL, 0), end(70)]);
    devices.devices_wrote([0, 2], &mut world.desktop);
    let heard = world.heard(&program, up);
    assert!(heard.contains(&key(KEY_LEFTCTRL, false)), "{heard:?}");
}
