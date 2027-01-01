// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Against logs made here as firmware writes them, one event after the
//! other; the boot case `encrypted-root` foretells a real firmware's.

use startup_image::pe::{test_stub, with_sections};

use super::*;

const ACTION: u32 = 0x8000_0007;
const SEPARATOR: u32 = 4;
const AUTHORITY: u32 = 0x8000_00e0;
const SHA256: u16 = 0x000b;

/// A log with a bank of SHA-256 alone.
fn log(events: &[(u32, u32, [u8; 32], Vec<u8>)]) -> Vec<u8> {
    let mut spec = b"Spec ID Event03\0".to_vec();
    spec.extend_from_slice(&[0, 0, 0, 0, 0, 2, 0, 2, 1, 0, 0, 0]);
    spec.extend_from_slice(&[SHA256.to_le_bytes(), 32u16.to_le_bytes()].concat());
    spec.push(0);
    let mut log = [0u32.to_le_bytes(), EV_NO_ACTION.to_le_bytes()].concat();
    log.extend_from_slice(&[0; 20]);
    log.extend_from_slice(&(spec.len() as u32).to_le_bytes());
    log.extend_from_slice(&spec);
    for (pcr, kind, digest, data) in events {
        for word in [*pcr, *kind, 1] {
            log.extend_from_slice(&word.to_le_bytes());
        }
        log.extend_from_slice(&SHA256.to_le_bytes());
        log.extend_from_slice(digest);
        log.extend_from_slice(&(data.len() as u32).to_le_bytes());
        log.extend_from_slice(data);
    }
    log
}

fn data(name: &str, value: &[u8]) -> Vec<u8> {
    let name: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let mut data = vec![7; 16];
    data.extend_from_slice(&(name.len() as u64 / 2).to_le_bytes());
    data.extend_from_slice(&(value.len() as u64).to_le_bytes());
    data.extend_from_slice(&name);
    data.extend_from_slice(value);
    data
}

/// A program, which differs by `mark`.
fn program(mark: u8) -> Vec<u8> {
    with_sections(&test_stub(), &[(".cmdline", &[mark; 40]), (".linux", &[mark; 600])]).unwrap()
}

/// What a start is made of.
#[derive(Clone)]
struct Machine {
    manager: Vec<u8>,
    image: Vec<u8>,
    dbx: Option<Vec<u8>>,
    /// Whether a program of the maker's runs before the boot manager.
    diagnostics: bool,
}

impl Machine {
    fn log(&self) -> Vec<u8> {
        let action = |pcr, text: &[u8]| (pcr, ACTION, parts::sha256(text), text.to_vec());
        let separator = |pcr| (pcr, SEPARATOR, parts::sha256(&[0; 4]), vec![0; 4]);
        let started = |image: &[u8]| {
            (4, STARTED_PROGRAM, pe::image_hash(image).unwrap(), b"device path".to_vec())
        };
        let variable = |name, value: &[u8]| {
            let data = data(name, value);
            (7, READ_VARIABLE, parts::sha256(&data), data)
        };
        let mut events = vec![
            (0, 8, [1; 32], b"version".to_vec()),
            variable("SecureBoot", &[1]),
            variable("db", b"certificates"),
            variable("dbx", self.dbx.as_deref().unwrap_or_default()),
            separator(7),
            (4, EV_NO_ACTION, [9; 32], b"not extended".to_vec()),
            action(4, b"Calling EFI Application from Boot Option"),
            separator(4),
        ];
        if self.diagnostics {
            events.push(started(&program(99)));
        }
        events.push((7, AUTHORITY, [5; 32], b"who signed it".to_vec()));
        events.push(started(&self.manager));
        events.push(started(&self.image));
        log(&events)
    }

    /// What the registers hold after such a start.
    fn values(&self) -> Values {
        let bytes = self.log();
        let log = Log::parse(&bytes).unwrap();
        let of = |pcr| log.replay(pcr, Algorithm::Sha256, &|_| None);
        let parts = sections(&self.image, Layout::File).unwrap();
        Values([of(4), of(7), parts::expected(&parts, "")])
    }

    fn variable(&self, name: &str) -> std::io::Result<Option<Vec<u8>>> {
        Ok(match name {
            "SecureBoot" => Some(vec![1]),
            "db" => Some(b"certificates".to_vec()),
            "dbx" => self.dbx.clone(),
            _ => return Err(std::io::ErrorKind::NotFound.into()),
        })
    }

    /// The registers of a start as `next`, foretold while this one runs.
    fn foretell(&self, next: &Machine) -> Result<Values, NotPredicted> {
        let log = self.log();
        let start = Start::read(&log, &self.values()).unwrap();
        start.predict(&super::program(&next.manager)?, &next.image, &|_, name| next.variable(name))
    }
}

fn machine() -> Machine {
    Machine { manager: program(1), image: program(2), dbx: None, diagnostics: false }
}

#[test]
fn what_changes_is_foretold() {
    let revoked = Some(b"revoked".to_vec());
    for diagnostics in [false, true] {
        let now = Machine { diagnostics, ..machine() };
        let others = [
            now.clone(),
            Machine { image: program(3), ..now.clone() },
            Machine { manager: program(4), ..now.clone() },
            Machine { dbx: revoked.clone(), ..now.clone() },
            Machine { manager: program(4), image: program(3), dbx: revoked.clone(), ..now.clone() },
        ];
        for (at, next) in others.iter().enumerate() {
            assert_eq!(now.foretell(next).unwrap(), next.values(), "{at}");
            assert!(at == 0 || next.values() != now.values());
            assert_eq!(next.foretell(&now).unwrap(), now.values(), "{at}");
        }
    }
}

#[test]
fn a_log_that_says_less_than_was_measured_foretells_nothing() {
    let now = machine();
    let (log, held) = (now.log(), now.values());
    for (at, pcr) in [(0, 4), (1, 7)] {
        let mut held = held;
        held.0[at][31] ^= 1;
        let read = Start::read(&log, &held);
        assert!(matches!(read, Err(NotPredicted::Differs(of)) if of == pcr));
    }
    // Dukovo measures into PCR 11 once more while it starts.
    let mut later = held;
    later.0[2] = [3; 32];
    assert!(Start::read(&log, &later).is_ok());
    assert!(matches!(Start::read(&log[..50], &held), Err(NotPredicted::Log(_))));
}

#[test]
fn what_is_not_understood_foretells_nothing() {
    let now = machine();
    let predict = |log: &[u8], variable: &Variable<'_>| {
        let parsed = Log::parse(log).unwrap();
        let of = |pcr| parsed.replay(pcr, Algorithm::Sha256, &|_| None);
        let held = Values([of(4), of(7), [0; 32]]);
        let manager = super::program(&now.manager).unwrap();
        Start::read(log, &held).unwrap().predict(&manager, &now.image, variable)
    };
    let same = |_: &[u8; 16], name: &str| now.variable(name);

    let one = log(&[(4, STARTED_PROGRAM, [1; 32], Vec::new())]);
    assert!(matches!(predict(&one, &same), Err(NotPredicted::Programs)));
    let failing = |_: &[u8; 16], _: &str| Err(std::io::ErrorKind::PermissionDenied.into());
    assert!(matches!(predict(&now.log(), &failing), Err(NotPredicted::Variable(_))));

    // A firmware that hashes the value alone: fine until it changes.
    let programs = [(4, STARTED_PROGRAM, [1; 32], vec![]), (4, STARTED_PROGRAM, [2; 32], vec![])];
    let odd = |value: &[u8]| {
        let odd = (7, READ_VARIABLE, parts::sha256(value), data("db", value));
        log(&[&programs[..], &[odd]].concat())
    };
    assert!(predict(&odd(b"certificates"), &same).is_ok());
    assert!(matches!(predict(&odd(b"older"), &same), Err(NotPredicted::Variable(_))));

    // Lengths that lie.
    for (at, byte) in [(16, 200), (24, 200), (23, 255), (31, 255)] {
        let mut lie = data("db", b"certificates");
        lie[at] = byte;
        let lie = (7, READ_VARIABLE, parts::sha256(&lie), lie);
        let lie = log(&[&programs[..], &[lie]].concat());
        assert!(matches!(predict(&lie, &same), Err(NotPredicted::Variable(_))), "{at}");
    }

    let log = now.log();
    let start = Start::read(&log, &now.values()).unwrap();
    let manager = super::program(&now.manager).unwrap();
    assert!(matches!(start.predict(&manager, b"no program", &same), Err(NotPredicted::Image(_))));
    assert!(matches!(super::program(b"MZ"), Err(NotPredicted::Image(_))));
}

/// A slot's files in a new folder; one without `unlocks` is from before a
/// root could be encrypted.
fn installed(slot: Slot, manager: &[u8], image: &[u8], unlocks: bool) -> Installed {
    let name = format!("predict-{}-{}", std::process::id(), slot.letter());
    let folder = std::env::temp_dir().join(name);
    let mut files = vec![(MANAGER, manager), (IMAGE, image)];
    if unlocks {
        files.push((UNLOCKER, b"program"));
    }
    for (path, bytes) in files {
        let path = folder.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }
    Installed { slot, folder }
}

#[test]
fn each_slot_is_foretold_with_each_boot_manager_that_may_start_it() {
    let now = Machine { manager: program(1), image: program(2), dbx: None, diagnostics: true };
    let log = now.log();
    let start = Start::read(&log, &now.values()).unwrap();
    assert_eq!(start.manager(), Some(super::program(&now.manager).unwrap()));

    // The firmware's entry still has the boot manager from before A's.
    let a = installed(Slot::A, &program(3), &now.image, true);
    let b = installed(Slot::B, &program(4), &program(5), true);
    let wanted = start.wanted(&[a.clone(), b.clone()], start.manager(), &|_, n| now.variable(n));
    let wanted = wanted.unwrap();
    for (slot, image) in [(Slot::A, 2), (Slot::B, 5)] {
        for manager in [1, 3, 4] {
            let next = Machine { manager: program(manager), image: program(image), ..now.clone() };
            assert!(wanted.contains(&Wanted { slot, values: next.values() }), "{manager}, {image}");
        }
    }
    assert_eq!(wanted.len(), 6);

    std::fs::remove_file(b.folder.join(UNLOCKER)).unwrap();
    let wanted = start.wanted(&[a.clone(), b.clone()], None, &|_, name| now.variable(name));
    assert_eq!(wanted.unwrap().len(), 1);
    let none = start.wanted(std::slice::from_ref(&b), None, &|_, name| now.variable(name));
    assert!(matches!(none, Err(NotPredicted::Slots)));
    for installed in [a, b] {
        std::fs::remove_dir_all(installed.folder).unwrap();
    }
}
