// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use super::*;

/// The profile every part of the project tests with. The reports server
/// (infra, reports/tests/data) takes the same bytes.
const SAMPLE: &str = include_str!("sample.json");

fn pci(id: &str, class: &str, driver: Option<&str>, state: State) -> Device {
    Device::Pci {
        id: id.into(),
        subsystem: Some("1028:06b9".into()),
        class: class.into(),
        driver: driver.map(str::to_string),
        state,
        marked: None,
    }
}

fn usb(id: &str, class: &str, place: &'static str, driver: Option<&str>) -> Device {
    Device::Usb {
        id: id.into(),
        class: class.into(),
        place: Some(place),
        driver: driver.map(str::to_string),
        state: if driver.is_some() { State::Working } else { State::NoDriver },
        marked: None,
    }
}

fn listed(name: &str, part: Part) -> Listed {
    Listed { part, name: name.into(), class: None, error: None, count: 1 }
}

/// An OptiPlex with a network card, a display with no driver of its own, a
/// receiver of a wireless keyboard, a disk and a monitor.
pub(in crate::reportd) fn found() -> Found {
    let some = |text: &str| Some(text.to_string());
    Found {
        system: System {
            version: "1.0.0-alpha.2".into(),
            channel: Some("beta"),
            edition: Some("server"),
        },
        first_share: true,
        facts: Facts {
            machine: Machine {
                maker: some("Dell Inc."),
                model: some("OptiPlex 7040"),
                family: some("OptiPlex"),
                kind: Some("desktop"),
                host: None,
            },
            board: Board { maker: some("Dell Inc."), name: some("0Y7WYT") },
            firmware: Firmware {
                maker: some("Dell Inc."),
                version: some("1.23.0"),
                year: Some(2023),
                boot: Some("uefi"),
                secure_boot: Some(false),
                tpm: Some("2.0"),
            },
            processor: Processor {
                vendor: some("GenuineIntel"),
                family: Some(6),
                model: Some(94),
                stepping: Some(3),
                microcode: some("0xf0"),
                name: some("Intel(R) Core(TM) i7-6700 CPU @ 3.40GHz"),
                sockets: 1,
                cores: 4,
                threads: 8,
                hybrid: false,
            },
            memory: Memory {
                gib: 32,
                kind: Some("DDR4"),
                speed: Some(2133),
                modules: Some(4),
                ecc: Some(false),
            },
        },
        parts: vec![
            listed(
                "Intel Corporation Ethernet Connection (2) I219-LM",
                Part::Device(pci("8086:15b7", "0200", Some("radix-e1000"), State::Working)),
            ),
            listed(
                "Intel Corporation HD Graphics 530",
                Part::Device(pci("8086:1912", "0300", Some("simple-framebuffer"), State::Basic)),
            ),
            listed(
                "Logitech, Inc. Unifying Receiver",
                Part::Device(usb("046d:c52b", "03", PLUGGED_IN, Some("usbhid"))),
            ),
            listed(
                "Samsung SSD 970 EVO Plus 1TB, 1000 GB",
                Part::Disk(Disk {
                    bus: "nvme",
                    model: some("Samsung SSD 970 EVO Plus 1TB"),
                    firmware: some("2B2QEXM7"),
                    gb: 1000,
                    solid_state: Some(true),
                }),
            ),
            listed(
                "DELL U2415, 1920 by 1200",
                Part::Monitor(Monitor {
                    maker: some("DEL"),
                    product: some("a0c4"),
                    name: some("DELL U2415"),
                    width: 1920,
                    height: 1200,
                    hz: Some(60),
                }),
            ),
        ],
        ..Found::default()
    }
}

fn choice(leave_out: &[u32], problems: &[u32]) -> Choice {
    Choice { leave_out: leave_out.into(), problems: problems.into() }
}

#[test]
fn a_profile_is_sent_as_these_bytes() {
    let text = found().profile(&choice(&[], &[2])).unwrap().text();
    assert_eq!(text, SAMPLE);
}

/// Every key a profile may have: a new one is a change of ADR 0750 and of
/// the form's number first.
#[test]
fn a_profile_has_the_keys_of_the_record_and_no_other() {
    fn keys(value: &serde_json::Value, at: &str, all: &mut Vec<String>) {
        match value {
            serde_json::Value::Object(object) => {
                for (key, value) in object {
                    let at = format!("{at}{key}");
                    keys(value, &format!("{at}."), all);
                    all.push(at);
                }
            }
            serde_json::Value::Array(items) => {
                items.iter().for_each(|item| keys(item, at, all));
            }
            _ => {}
        }
    }
    let mut all = Vec::new();
    keys(&serde_json::from_str(SAMPLE).unwrap(), "", &mut all);
    all.sort();
    all.dedup();
    let record = "board board.maker board.name devices devices.bus devices.class devices.driver \
                  devices.id devices.marked devices.place devices.state devices.subsystem disks \
                  disks.bus disks.firmware disks.gb disks.model disks.solid_state firmware \
                  firmware.boot firmware.maker firmware.secure_boot firmware.tpm \
                  firmware.version firmware.year first_share format machine machine.family \
                  machine.kind machine.maker machine.model machine.virtual memory memory.ecc \
                  memory.gib memory.kind memory.modules memory.speed monitors monitors.height \
                  monitors.hz monitors.maker monitors.name monitors.product monitors.width \
                  processor processor.cores processor.family processor.hybrid \
                  processor.microcode processor.model processor.name processor.sockets \
                  processor.stepping processor.threads processor.vendor system system.channel \
                  system.edition system.version";
    assert_eq!(all, record.split_whitespace().collect::<Vec<_>>());
}

#[test]
fn a_machine_that_says_nothing_has_nulls_and_empty_lists() {
    let found = Found {
        system: System { version: "1.0.0".into(), channel: None, edition: None },
        ..Found::default()
    };
    let text = found.profile(&Choice::default()).unwrap().text();
    let json: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(json["machine"]["maker"], serde_json::Value::Null);
    assert_eq!(json["processor"]["sockets"], 1);
    assert_eq!(json["devices"], serde_json::json!([]));
    assert!(
        text.ends_with("  \"devices\": [],\n  \"disks\": [],\n  \"monitors\": []\n}\n"),
        "{text}"
    );
}

#[test]
fn a_part_left_out_is_in_no_list_and_moves_no_number() {
    let found = found();
    let profile = found.profile(&choice(&[1, 3, 4, 5], &[2, 3])).unwrap();
    let ids: Vec<&str> = profile.devices.iter().map(Device::id).collect();
    assert_eq!(ids, ["8086:1912"]);
    assert!(profile.disks.is_empty() && profile.monitors.is_empty());
    let text = profile.text();
    assert!(!text.contains("c52b") && !text.contains("Samsung") && !text.contains("U2415"));
    // The mark is of the device with number 2, whatever else is left out.
    assert!(text.contains("\"state\": \"basic\", \"marked\": \"problems\"}"), "{text}");
    assert_eq!(text.matches("marked").count(), 1);
}

#[test]
fn a_choice_of_what_is_not_there_is_refused() {
    let found = found();
    assert!(found.profile(&choice(&[0], &[])).unwrap_err().contains("no part 0"));
    assert!(found.profile(&choice(&[6], &[])).unwrap_err().contains("no part 6"));
    assert!(found.profile(&choice(&[], &[u32::MAX])).unwrap_err().contains("no part"));
    assert!(found.profile(&choice(&[], &[4])).unwrap_err().contains("not a device"));
}

#[test]
fn a_text_is_folded_cut_and_shows_whole() {
    assert_eq!(text("  Dell \t Inc.\n").as_deref(), Some("Dell Inc."));
    let long = "Precision Tower ".repeat(8);
    let cut = text(&long).unwrap();
    assert_eq!(cut.chars().count(), 63, "{cut:?}");
    assert!(cut.ends_with("Tower"));
    assert_eq!(text("Größe 2").as_deref(), Some("Größe 2"));
    for hidden in ["a\u{200b}b", "a\u{202e}b", "a\u{0}b", "a\u{1b}[31mb", "a\u{fe0f}", "\u{e000}"] {
        assert_eq!(text(hidden), None, "{hidden:?}");
    }
}

#[test]
fn what_firmware_leaves_in_a_field_says_nothing() {
    for filler in [
        "",
        "   ",
        "To Be Filled By O.E.M.",
        "Default string",
        "System Product Name",
        "N/A",
        "None",
        "0000000",
        "xxxx",
        "........",
        "-",
        "Not Specified",
    ] {
        assert_eq!(text(filler), None, "{filler:?}");
    }
    for name in ["111", "A00", "OptiPlex 7040", "0Y7WYT", "1.0", "X"] {
        assert_eq!(text(name).as_deref(), Some(name));
    }
}

#[test]
fn states_are_ordered_from_the_best_to_the_worst() {
    use State::*;
    let order = [Working, NotTold, Basic, NoDriver, Failed];
    assert!(order.is_sorted());
    for state in order {
        assert_eq!(line(&state), format!("\"{}\"", state.as_str()));
    }
}
