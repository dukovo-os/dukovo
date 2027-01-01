// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Against swtpm, a TPM 2.0 in software built on the specification's own
//! reference code. Each test starts one of its own.

use std::cell::Cell;
use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use sha2::{Digest as _, Sha256};
use zeroize::Zeroizing;

use crate::policy::Policy;
use crate::seal::{Sealed, seal, unseal};
use crate::{Error, Tpm, Transport};

/// A running swtpm, ended and wiped when dropped.
struct Chip {
    dir: PathBuf,
    process: Child,
}

impl Chip {
    /// One with no state yet; `None`, with a note, where swtpm is not
    /// installed, which only CI minds.
    fn new() -> Option<Chip> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("tpm2-{}-{number}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        match Chip::start(&dir) {
            Ok(process) => Some(Chip { dir, process }),
            Err(err) => {
                let _ = std::fs::remove_dir_all(&dir);
                assert!(std::env::var_os("CI").is_none(), "swtpm does not start: {err}");
                eprintln!("not tested: swtpm does not start: {err}");
                None
            }
        }
    }

    fn start(dir: &Path) -> io::Result<Child> {
        let socket = dir.join("socket");
        let _ = std::fs::remove_file(&socket);
        let process = Command::new("swtpm")
            .args(["socket", "--tpm2", "--flags", "not-need-init,startup-clear", "--tpmstate"])
            .arg(format!("dir={}", dir.display()))
            .arg("--server")
            .arg(format!("type=unixio,path={}", socket.display()))
            .stdout(Stdio::null())
            .spawn()?;
        let start = Instant::now();
        while !socket.exists() && start.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(10));
        }
        Ok(process)
    }

    /// A restart of the computer: the registers start anew, and what was
    /// sealed stays.
    fn restart(&mut self) {
        self.process.kill().unwrap();
        self.process.wait().unwrap();
        self.process = Chip::start(&self.dir).unwrap();
    }

    fn socket(&self) -> Socket {
        Socket(UnixStream::connect(self.dir.join("socket")).unwrap())
    }

    fn open(&self) -> Tpm {
        Tpm::with(Box::new(self.socket())).unwrap()
    }
}

impl Drop for Chip {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

struct Socket(UnixStream);

impl Transport for Socket {
    fn transmit(&mut self, command: &[u8]) -> io::Result<Zeroizing<Vec<u8>>> {
        self.0.write_all(command)?;
        let mut answer = Zeroizing::new(vec![0; 4096]);
        let len = self.0.read(&mut answer)?;
        answer.truncate(len);
        Ok(answer)
    }
}

/// A probe on the bus: keeps what goes by, and can change one answer.
struct Probe {
    inner: Socket,
    seen: Rc<std::cell::RefCell<Vec<u8>>>,
    /// The number of a command, and which byte from the end of its answer
    /// to change; 0 for none.
    spoil: Rc<Cell<(u32, usize)>>,
}

impl Transport for Probe {
    fn transmit(&mut self, command: &[u8]) -> io::Result<Zeroizing<Vec<u8>>> {
        let mut answer = self.inner.transmit(command)?;
        let mut seen = self.seen.borrow_mut();
        seen.extend_from_slice(command);
        seen.extend_from_slice(&answer);
        let (number, back) = self.spoil.get();
        if command[6..10] == number.to_be_bytes() {
            let at = answer.len() - back;
            answer[at] ^= 1;
        }
        Ok(answer)
    }
}

const SECRET: &[u8] = b"the key of an encrypted disk, 32";

/// Sealed to what registers 7 and 11 hold now.
fn policy(tpm: &mut Tpm, pin: bool) -> Policy {
    let registers = [7, 11].map(|number| (number, tpm.register(number).unwrap())).to_vec();
    Policy { registers, pin }
}

fn open(tpm: &mut Tpm, sealed: &Sealed, pin: Option<&[u8]>) -> Result<Vec<u8>, Error> {
    unseal(tpm, sealed, &[7, 11], pin).map(|secret| secret.to_vec())
}

#[test]
fn registers_are_read_and_extended() {
    let Some(chip) = Chip::new() else { return };
    let mut tpm = chip.open();
    assert_eq!(tpm.register(11).unwrap(), [0; 32]);
    assert_eq!(tpm.register(17).unwrap(), [0xff; 32]);
    tpm.extend(11, b"an event").unwrap();
    let mut expected = [0; 64];
    expected[32..].copy_from_slice(&Sha256::digest(b"an event"));
    assert_eq!(tpm.register(11).unwrap(), <[u8; 32]>::from(Sha256::digest(expected)));
}

#[test]
fn a_secret_opens_while_the_registers_hold() {
    let Some(mut chip) = Chip::new() else { return };
    let mut tpm = chip.open();
    tpm.extend(11, b"this release").unwrap();
    let asked = policy(&mut tpm, false);
    let sealed = seal(&mut tpm, SECRET, &asked, b"").unwrap();
    assert_eq!(open(&mut tpm, &sealed, None).unwrap(), SECRET);
    // Another start's registers, and then the same as before again.
    drop(tpm);
    chip.restart();
    let mut tpm = chip.open();
    assert!(matches!(open(&mut tpm, &sealed, None), Err(Error::State)));
    tpm.extend(11, b"this release").unwrap();
    assert_eq!(open(&mut tpm, &sealed, None).unwrap(), SECRET);
    // Once the disk is open, the start goes on and the secret is out of
    // reach.
    tpm.extend(11, b"open").unwrap();
    assert!(matches!(open(&mut tpm, &sealed, None), Err(Error::State)));
}

/// Sealed to registers as a start that has not been yet will leave them.
#[test]
fn a_secret_is_sealed_to_the_next_start() {
    let Some(chip) = Chip::new() else { return };
    let mut tpm = chip.open();
    let mut next = policy(&mut tpm, false);
    let mut text = next.registers[1].1.to_vec();
    text.extend_from_slice(&Sha256::digest(b"the next release"));
    next.registers[1].1 = Sha256::digest(text).into();
    let sealed = seal(&mut tpm, SECRET, &next, b"").unwrap();
    assert!(matches!(open(&mut tpm, &sealed, None), Err(Error::State)));
    tpm.extend(11, b"the next release").unwrap();
    assert_eq!(open(&mut tpm, &sealed, None).unwrap(), SECRET);
}

#[test]
fn a_pin_is_asked_for_and_guesses_run_out() {
    let Some(chip) = Chip::new() else { return };
    let mut tpm = chip.open();
    let asked = policy(&mut tpm, true);
    assert!(seal(&mut tpm, SECRET, &asked, b"").is_err());
    // One that ends in a zero, which the TPM does not count.
    for pin in [&b"482913"[..], b"48\0"] {
        let sealed = seal(&mut tpm, SECRET, &asked, pin).unwrap();
        assert_eq!(open(&mut tpm, &sealed, Some(pin)).unwrap(), SECRET);
        assert!(matches!(open(&mut tpm, &sealed, Some(b"482914")), Err(Error::Pin)));
        // Leaving out that there is a PIN shows another policy.
        assert!(matches!(open(&mut tpm, &sealed, None), Err(Error::State)));
    }
    let sealed = seal(&mut tpm, SECRET, &asked, b"1").unwrap();
    let locked =
        (0..40).any(|_| matches!(open(&mut tpm, &sealed, Some(b"2")), Err(Error::LockedOut)));
    assert!(locked);
    assert!(matches!(open(&mut tpm, &sealed, Some(b"1")), Err(Error::LockedOut)));
}

#[test]
fn another_tpm_or_a_cleared_one_opens_nothing() {
    let (Some(chip), Some(other)) = (Chip::new(), Chip::new()) else { return };
    let (mut tpm, mut other) = (chip.open(), other.open());
    let asked = policy(&mut tpm, false);
    let sealed = seal(&mut tpm, SECRET, &asked, b"").unwrap();
    assert!(matches!(open(&mut other, &sealed, None), Err(Error::OtherTpm)));
    // Nor does it when the record of whose it is was changed to fit.
    let theirs = seal(&mut other, b"x", &asked, b"").unwrap().storage;
    let changed = Sealed { storage: theirs, ..sealed.clone() };
    assert!(open(&mut other, &changed, None).is_err());

    tpm.clear().unwrap();
    assert!(matches!(open(&mut tpm, &sealed, None), Err(Error::OtherTpm)));
}

#[test]
fn a_probe_on_the_bus_reads_and_changes_nothing() {
    let Some(chip) = Chip::new() else { return };
    let (seen, spoil) = (Rc::default(), Rc::new(Cell::new((0, 0))));
    let (kept, spoiled) = (Rc::clone(&seen), Rc::clone(&spoil));
    let probe = Probe { inner: chip.socket(), seen, spoil };
    let mut tpm = Tpm::with(Box::new(probe)).unwrap();
    let asked = policy(&mut tpm, true);
    let sealed = seal(&mut tpm, SECRET, &asked, b"a long PIN").unwrap();
    assert_eq!(open(&mut tpm, &sealed, Some(b"a long PIN")).unwrap(), SECRET);
    {
        let seen = kept.borrow();
        let went_by = |text: &[u8]| seen.windows(text.len()).any(|part| part == text);
        assert!(went_by(&sealed.private));
        assert!(!went_by(&SECRET[..8]) && !went_by(b"a long"));
    }
    // An answer changed on its way: its proof, its nonce, and its secret.
    for back in [1, 40, 90] {
        spoiled.set((crate::tpm::command::UNSEAL, back));
        let opened = open(&mut tpm, &sealed, Some(b"a long PIN"));
        assert!(matches!(opened, Err(Error::Forged | Error::Answer)), "{back}: {opened:?}");
    }
    spoiled.set((0, 0));
    assert_eq!(open(&mut tpm, &sealed, Some(b"a long PIN")).unwrap(), SECRET);
}

/// What one program left in the TPM does not keep the next one from it:
/// it has room for three objects.
#[test]
fn what_was_left_in_it_goes() {
    let Some(chip) = Chip::new() else { return };
    let mut tpm = chip.open();
    let asked = policy(&mut tpm, false);
    let sealed = seal(&mut tpm, SECRET, &asked, b"").unwrap();
    for _ in 0..3 {
        // Made, and not let go of.
        let parameters = [
            0, 4, 0, 0, 0, 0, 0, 26, 0, 0x23, 0, 0xb, 0, 3, 4, 0x72, 0, 0, 0, 6, 0, 128, 0, 0x43,
            0, 0x10, 0, 3, 0, 0x10, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        ];
        tpm.with_empty_password(
            crate::tpm::command::CREATE_PRIMARY,
            crate::tpm::handle::OWNER,
            true,
            &parameters,
        )
        .unwrap();
    }
    assert!(open(&mut tpm, &sealed, None).is_err());
    let mut tpm = Tpm::with(tpm.into_transport()).unwrap();
    assert_eq!(open(&mut tpm, &sealed, None).unwrap(), SECRET);
}

/// Answers cut short or full of noise are refused, and nothing panics.
#[test]
fn answers_that_make_no_sense_are_refused() {
    struct Noise(u64, usize);
    impl Transport for Noise {
        fn transmit(&mut self, _: &[u8]) -> io::Result<Zeroizing<Vec<u8>>> {
            let mut answer = Zeroizing::new(vec![0x80, 2, 0, 0, 0, self.1 as u8, 0, 0, 0, 0]);
            while answer.len() < self.1 {
                self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                answer.push((self.0 >> 56) as u8 & 0x3f);
            }
            answer.truncate(self.1);
            Ok(answer)
        }
    }
    for len in 0..200 {
        for seed in 0..20 {
            assert!(Tpm::with(Box::new(Noise(seed, len))).is_err());
            let mut tpm = Tpm::without_look(Box::new(Noise(seed, len)));
            let asked = Policy { registers: vec![(7, [0; 32])], pin: false };
            assert!(seal(&mut tpm, SECRET, &asked, b"").is_err());
            let _ = tpm.register(7);
        }
    }
}
