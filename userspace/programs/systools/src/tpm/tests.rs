// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::cell::Cell;
use std::ffi::OsString;
use std::path::PathBuf;
use std::rc::Rc;

use super::*;

/// A chip whose registers are all zero but those set here.
#[derive(Clone, Default)]
struct Fake {
    registers: Vec<(u32, [u8; 32])>,
    cleared: Rc<Cell<bool>>,
}

impl Chip for Fake {
    fn pcr(&mut self, index: u32) -> io::Result<[u8; 32]> {
        let set = self.registers.iter().find(|(pcr, _)| *pcr == index);
        Ok(set.map_or([0; 32], |&(_, value)| value))
    }

    fn clear(&mut self) -> io::Result<()> {
        self.cleared.set(true);
        Ok(())
    }
}

/// A `/kernel/tpm` of its own, taken away when it is dropped.
struct Sysfs(PathBuf);

impl Sysfs {
    fn new(name: &str, log: &[u8]) -> Sysfs {
        let dir = std::env::temp_dir().join(format!("tpm-{name}-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        for (file, text) in [
            ("version", "2.0\n"),
            ("maker", "INTC\n"),
            ("firmware", "403.1.0.0\n"),
            ("interface", "crb\n"),
            ("held", "0\n"),
        ] {
            fs::write(dir.join(file), text).unwrap();
        }
        fs::write(dir.join("event-log"), log).unwrap();
        Sysfs(dir)
    }
}

impl Drop for Sysfs {
    fn drop(&mut self) {
        // A folder that stays is only litter in /tmp.
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn tpm(dir: &Path, fake: &Fake, answer: &str, words: &[&str]) -> (Result<i32, String>, String) {
    let mut args = Args::new("tpm", words.iter().map(OsString::from).collect());
    let mut out = Vec::new();
    let open = || Ok(Box::new(fake.clone()) as Box<dyn Chip>);
    let ask = |_: &str| Ok(answer.to_string());
    let code = run(&mut args, dir, &open, &ask, &mut out).map_err(|fail| fail.message);
    (code, String::from_utf8(out).unwrap())
}

/// An event with the SHA-256 digest of `measured`.
fn event(pcr: u32, kind: u32, measured: &[u8], data: &[u8]) -> Vec<u8> {
    let mut event = Vec::new();
    for word in [pcr, kind, 1] {
        event.extend_from_slice(&word.to_le_bytes());
    }
    event.extend_from_slice(&0x0B_u16.to_le_bytes());
    event.extend_from_slice(&parts::sha256(measured));
    event.extend_from_slice(&u32::try_from(data.len()).unwrap().to_le_bytes());
    event.extend_from_slice(data);
    event
}

fn utf16z(text: &str) -> Vec<u8> {
    text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
}

fn sample() -> Vec<u8> {
    let mut spec = b"Spec ID Event03\0".to_vec();
    spec.extend_from_slice(&[0, 0, 0, 0, 0, 2, 0, 2, 1, 0, 0, 0, 0x0B, 0, 32, 0, 0]);
    let mut log = Vec::new();
    log.extend_from_slice(&0u32.to_le_bytes());
    log.extend_from_slice(&EV_NO_ACTION.to_le_bytes());
    log.extend_from_slice(&[0; 20]);
    log.extend_from_slice(&u32::try_from(spec.len()).unwrap().to_le_bytes());
    log.extend_from_slice(&spec);

    let mut variable = vec![0; 16];
    variable.extend_from_slice(&10u64.to_le_bytes());
    variable.extend_from_slice(&1u64.to_le_bytes());
    variable.extend_from_slice(&utf16z("SecureBoot")[..20]);
    variable.push(1);

    let file = utf16z(r"\EFI\Dukovo\boot.efi");
    let mut loaded = vec![0; 32];
    loaded.extend_from_slice(&[4, 4]);
    loaded.extend_from_slice(&u16::try_from(file.len() + 4).unwrap().to_le_bytes());
    loaded.extend_from_slice(&file);
    loaded.extend_from_slice(&[0x7F, 0xFF, 4, 0]);

    log.extend(event(7, 0x8000_0001, b"v", &variable));
    log.extend(event(4, 0x8000_0003, b"m", &loaded));
    log.extend(event(8, EV_IPL, b"line", b"quiet \x1b[2J\0"));
    log.extend(event(11, EV_IPL, b"words", b"words\0"));
    log
}

fn after(measured: &[&[u8]]) -> [u8; 32] {
    measured.iter().fold([0; 32], |value, bytes| extend(&value, &parts::sha256(bytes)))
}

/// The chip as the sample log leaves it, with Spark's phase in PCR 11.
fn chip_of_sample() -> Fake {
    let registers = vec![
        (4, after(&[b"m"])),
        (7, after(&[b"v"])),
        (8, after(&[b"line"])),
        (11, after(&[b"words", b"dukovo:root-open"])),
    ];
    Fake { registers, ..Fake::default() }
}

#[test]
fn the_log_is_named_and_agrees() {
    let dir = Sysfs::new("log", &sample());
    let (code, out) = tpm(&dir.0, &chip_of_sample(), "", &["log"]);
    assert_eq!(code, Ok(0), "{out}");
    for line in [
        "  7  Secure Boot's variable SecureBoot\n",
        "  4  Dukovo's boot manager, \\EFI\\Dukovo\\boot.efi\n",
        "  8  the kernel's command line: quiet \u{FFFD}[2J\n",
        " 11  what was asked of the startup image beyond a usual start\n",
        "  8  agree\n",
        " 11  agree, after dukovo:root-open\n",
    ] {
        assert!(out.contains(line), "{line:?} is not in:\n{out}");
    }
}

#[test]
fn a_register_the_log_does_not_account_for() {
    let dir = Sysfs::new("differs", &sample());
    let mut chip = chip_of_sample();
    chip.registers[2].1 = [9; 32];
    let (code, out) = tpm(&dir.0, &chip, "", &["log", "--json"]);
    assert_eq!(code, Ok(1));
    let document: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(document["events"].as_array().unwrap().len(), 4);
    assert_eq!(document["registers"][2]["pcr"], 8);
    assert_eq!(document["registers"][2]["agrees"], false);
    assert_eq!(document["registers"][3]["phases"][0], "dukovo:root-open");
}

#[test]
fn status_and_registers() {
    let dir = Sysfs::new("status", &sample());
    let fake = chip_of_sample();
    let (code, out) = tpm(&dir.0, &fake, "", &[]);
    assert_eq!(code, Ok(0));
    assert!(out.contains("Maker:          INTC\n"), "{out}");
    assert!(out.contains("Measured start: yes, 4 events"), "{out}");
    let (_, out) = tpm(&dir.0, &fake, "", &["pcrs", "--json"]);
    let document: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(document.as_array().unwrap().len(), 24);
    assert_eq!(document[7]["sha256"], hex(&after(&[b"v"])));
}

#[test]
fn with_no_tpm() {
    let dir = Path::new("/nonexistent/tpm");
    let fake = Fake::default();
    assert_eq!(tpm(dir, &fake, "", &["--json"]).1, "{\"present\":false}\n");
    assert_eq!(tpm(dir, &fake, "", &["log"]).0, Err(NONE.into()));
}

#[test]
fn clearing_takes_the_words() {
    let dir = Sysfs::new("clear", b"");
    let fake = Fake::default();
    for answer in ["", "yes", "clear the tpm"] {
        let (code, _) = tpm(&dir.0, &fake, answer, &["clear"]);
        assert_eq!(code, Err("nothing was cleared".into()));
        assert!(!fake.cleared.get());
    }
    assert_eq!(tpm(&dir.0, &fake, CONFIRMATION, &["clear"]).0, Ok(0));
    assert!(fake.cleared.get());
}
