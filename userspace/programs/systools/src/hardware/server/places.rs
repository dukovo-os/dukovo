// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where the cards of a server are: the slots the firmware lists, the
//! network ports each card has, and the devices built onto the board.
//!
//! `/kernel/firmware/slots` gives each slot's name and the PCI address of
//! the device in it (radix-sysfs(5)); `/kernel/bus/pci/devices/ADDRESS/label`
//! names a function the firmware calls an onboard device. A card is in a
//! slot when a function of it has the slot's segment, bus and device: the
//! firmware gives the address of the card's own first function, and the
//! card's other functions share the rest. A card behind a PCIe switch of
//! its own has other bus numbers and is not placed.
//!
//! A network card says its PCI address in `/kernel/class/net/NAME/card`
//! (`bus 0000:3b:00.0`); its ports are named by the order of their
//! functions: `Slot 2, port 1`.

use std::cmp::Ordering;
use std::fs;

use serde::Serialize;

use super::super::devices::pci_name;
use crate::admin_about::Sources;
use crate::lspci::{self, Function, Names};

/// Where the kernel lists the network cards and the system slots.
const NET: &str = "/kernel/class/net";
const SLOTS: &str = "/kernel/firmware/slots";

/// A slot of the case.
#[derive(Debug, PartialEq, Serialize)]
pub(crate) struct Slot {
    pub(crate) name: String,
    /// `available`, `in-use`, `unavailable` or `unknown`.
    pub(crate) usage: String,
    /// `x8`; null when the firmware does not say.
    pub(crate) width: Option<String>,
    /// What is in it; null for a slot with nothing, or nothing found.
    pub(crate) device: Option<String>,
    /// The address the firmware gives the slot.
    pub(crate) address: Option<String>,
    /// The network ports of the card in it, by function.
    pub(crate) ports: Vec<String>,
}

/// A device built onto the board that has network ports.
#[derive(Debug, PartialEq, Serialize)]
pub(crate) struct Onboard {
    pub(crate) name: String,
    pub(crate) device: String,
    pub(crate) ports: Vec<String>,
}

/// A network port that has a place.
#[derive(Debug, PartialEq, Serialize)]
pub(crate) struct Port {
    pub(crate) name: String,
    /// Where it is: `Slot 2, port 1`.
    pub(crate) label: String,
    pub(crate) link: bool,
    pub(crate) speed_mbps: Option<u64>,
    /// The most the card does. Nothing the kernel shows says it.
    pub(crate) most_mbps: Option<u64>,
}

/// The slots, the onboard devices and the ports they hold.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Places {
    pub(crate) slots: Vec<Slot>,
    pub(crate) onboard: Vec<Onboard>,
    pub(crate) ports: Vec<Port>,
}

/// A network card the kernel drives.
struct Card {
    name: String,
    /// Its PCI address, as `0000:3b:00.0`.
    address: String,
    link: bool,
    speed: Option<u64>,
}

/// The device of a PCI address: `0000:3b:00`, whichever function it is.
fn device_of(address: &str) -> &str {
    address.rsplit_once('.').map_or(address, |(device, _)| device)
}

/// The function of a PCI address, 0 to 7.
fn function_of(address: &str) -> u8 {
    address.rsplit_once('.').and_then(|(_, function)| function.parse().ok()).unwrap_or(0)
}

/// `net2` before `net10`.
fn by_name(a: &str, b: &str) -> Ordering {
    let split = |name: &str| {
        let at = name.find(|c: char| c.is_ascii_digit()).unwrap_or(name.len());
        (name[..at].to_string(), name[at..].parse::<u64>().unwrap_or(0))
    };
    split(a).cmp(&split(b))
}

/// The network cards of the machine that say where they sit.
fn cards(sources: &Sources) -> Vec<Card> {
    let Ok(entries) = fs::read_dir(sources.at(NET)) else { return Vec::new() };
    let mut found: Vec<Card> = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let dir = entry.path();
            let text = fs::read_to_string(dir.join("card")).ok()?;
            let address =
                text.lines().find_map(|line| line.strip_prefix("bus "))?.trim().to_lowercase();
            let file = |name: &str| fs::read_to_string(dir.join(name)).ok();
            Some(Card {
                name,
                address,
                link: file("operstate").is_some_and(|state| state.trim() == "up"),
                speed: file("speed").and_then(|speed| speed.trim().parse().ok()),
            })
        })
        .collect();
    found.sort_by(|a, b| by_name(&a.name, &b.name));
    found
}

/// The cards on the device `key`, in the order of their functions.
fn cards_on<'a>(cards: &'a [Card], key: &str) -> Vec<&'a Card> {
    let mut found: Vec<&Card> =
        cards.iter().filter(|card| device_of(&card.address) == key).collect();
    found.sort_by(|a, b| {
        function_of(&a.address)
            .cmp(&function_of(&b.address))
            .then_with(|| by_name(&a.name, &b.name))
    });
    found
}

/// A line of the slots file.
struct Line {
    name: Option<String>,
    width: Option<String>,
    usage: String,
    address: Option<String>,
}

/// The lines of the slots file `text`: five fields split by tabs, `-` for
/// what the tables leave out.
fn parse_slots(text: &str) -> Vec<Line> {
    text.lines()
        .filter(|line| !line.is_empty())
        .map(|line| {
            let fields: Vec<&str> = line.split('\t').collect();
            let told = |at: usize| {
                fields
                    .get(at)
                    .filter(|word| !word.is_empty() && **word != "-")
                    .map(|word| (*word).to_string())
            };
            Line {
                name: told(0),
                width: told(2).filter(|width| width != "unknown"),
                usage: told(3).unwrap_or_else(|| "unknown".to_string()),
                address: told(4).map(|address| address.to_lowercase()),
            }
        })
        .collect()
}

/// What `label` says without the port number the maker adds to it:
/// `Integrated NIC 1 Port 1-1` is the card `Integrated NIC 1`.
fn card_label(label: &str) -> String {
    // ASCII's lower case keeps each byte where it was, so `at` is a place
    // in `label` too.
    let lower = label.to_ascii_lowercase();
    if let Some(at) = lower.rfind(" port ") {
        let number = &label[at + " port ".len()..];
        if !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit() || byte == b'-') {
            return label[..at].to_string();
        }
    }
    label.to_string()
}

/// Gives the ports of `on`, named `name, port N` by their order.
fn ports_of(name: &str, on: &[&Card], ports: &mut Vec<Port>) -> Vec<String> {
    for (index, card) in on.iter().enumerate() {
        ports.push(Port {
            name: card.name.clone(),
            label: format!("{name}, port {}", index + 1),
            link: card.link,
            speed_mbps: card.speed,
            most_mbps: None,
        });
    }
    on.iter().map(|card| card.name.clone()).collect()
}

/// The slots, onboard devices and ports of the machine under `sources`.
pub(crate) fn gather(sources: &Sources) -> Places {
    let functions = lspci::functions(&sources.at(lspci::DEVICES)).unwrap_or_default();
    let ids = fs::read_to_string(sources.at(lspci::IDS)).unwrap_or_default();
    let names = Names::read(&ids, &functions);
    let cards = cards(sources);
    let mut places = Places::default();
    let mut taken = Vec::new();
    let slots = fs::read_to_string(sources.at(SLOTS)).unwrap_or_default();
    for (index, line) in parse_slots(&slots).into_iter().enumerate() {
        let name = line.name.unwrap_or_else(|| format!("Slot {}", index + 1));
        let key = line.address.as_deref().map(device_of);
        let here: Vec<&Function> = functions
            .iter()
            .filter(|function| key == Some(device_of(&function.address())))
            .collect();
        let card = here
            .iter()
            .find(|function| Some(function.address()) == line.address)
            .or_else(|| here.first());
        let on = key.map_or_else(Vec::new, |key| cards_on(&cards, key));
        places.slots.push(Slot {
            device: card.map(|function| pci_name(function, &names)),
            ports: ports_of(&name, &on, &mut places.ports),
            name,
            usage: line.usage,
            width: line.width,
            address: line.address.clone(),
        });
        taken.extend(key.map(str::to_string));
    }
    onboard(sources, &functions, &names, &cards, &taken, &mut places);
    places.ports.sort_by(|a, b| by_name(&a.name, &b.name));
    places
}

/// Adds the onboard devices that have network ports, or are network
/// controllers, to `places`. A device a slot holds is not one.
fn onboard(
    sources: &Sources,
    functions: &[Function],
    names: &Names,
    cards: &[Card],
    taken: &[String],
    places: &mut Places,
) {
    let label_of = |function: &Function| {
        let text =
            fs::read_to_string(sources.at(lspci::DEVICES).join(function.address()).join("label"))
                .ok()?;
        Some(text.trim().to_string()).filter(|label| !label.is_empty())
    };
    let mut seen: Vec<String> = Vec::new();
    for function in functions {
        let address = function.address();
        let key = device_of(&address).to_string();
        if taken.contains(&key) || seen.contains(&key) {
            continue;
        }
        let Some(label) = label_of(function) else { continue };
        seen.push(key.clone());
        let on = cards_on(cards, &key);
        if on.is_empty() && function.base_class() != 0x02 {
            continue;
        }
        let name = card_label(&label);
        places.onboard.push(Onboard {
            device: pci_name(function, names),
            ports: ports_of(&name, &on, &mut places.ports),
            name,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::super::fixture::{self, Machine};
    use super::*;

    #[test]
    fn card_names_sort_by_their_number() {
        let mut names = vec!["net10", "net2", "eth0", "net1", "net"];
        names.sort_by(|a, b| by_name(a, b));
        assert_eq!(names, ["eth0", "net", "net1", "net2", "net10"]);
    }

    #[test]
    fn an_address_is_split_into_its_device_and_function() {
        assert_eq!(device_of("0000:3b:00.1"), "0000:3b:00");
        assert_eq!(function_of("0000:3b:00.1"), 1);
        assert_eq!(function_of("0000:3b:00"), 0);
    }

    #[test]
    fn the_port_number_the_maker_adds_to_a_label_is_not_the_cards_name() {
        assert_eq!(card_label("Integrated NIC 1 Port 1-1"), "Integrated NIC 1");
        assert_eq!(card_label("Embedded NIC 2 port 3"), "Embedded NIC 2");
        assert_eq!(card_label("Integrated NIC 1"), "Integrated NIC 1");
        assert_eq!(card_label("NIC Port A"), "NIC Port A");
        assert_eq!(card_label("Port 1"), "Port 1");
        // A letter whose lower case is longer does not move the cut.
        assert_eq!(
            card_label("\u{130}nt\u{e9}gr\u{e9} NIC Port 1-1"),
            "\u{130}nt\u{e9}gr\u{e9} NIC"
        );
    }

    #[test]
    fn the_slots_file_has_a_dash_for_what_the_tables_leave_out() {
        let lines = parse_slots(
            "Slot 2\tPCI Express 3 x8\tx8\tin-use\t0000:3B:00.0\n-\t-\tunknown\t-\t-\n\nshort\n",
        );
        assert_eq!(lines.len(), 3);
        let first = &lines[0];
        assert_eq!(first.name.as_deref(), Some("Slot 2"));
        assert_eq!((first.width.as_deref(), first.usage.as_str()), (Some("x8"), "in-use"));
        assert_eq!(first.address.as_deref(), Some("0000:3b:00.0"));
        let none = &lines[1];
        assert_eq!(
            (none.name.as_deref(), none.width.as_deref(), none.usage.as_str()),
            (None, None, "unknown")
        );
        assert_eq!(none.address, None);
        assert_eq!(
            (lines[2].name.as_deref(), lines[2].usage.as_str(), lines[2].address.as_deref()),
            (Some("short"), "unknown", None)
        );
    }

    #[test]
    fn a_card_is_in_the_slot_that_has_the_address_of_its_device_and_its_ports_are_by_function() {
        let places = gather(&fixture::r740().sources());
        let slot = &places.slots[1];
        assert_eq!(
            (slot.name.as_str(), slot.usage.as_str(), slot.width.as_deref()),
            ("Slot 2", "in-use", Some("x8"))
        );
        assert_eq!(slot.device.as_deref(), Some("Mellanox ConnectX-4 Lx"));
        assert_eq!(slot.address.as_deref(), Some("0000:3b:00.0"));
        assert_eq!(slot.ports, ["net4", "net5"]);
        let empty = &places.slots[0];
        assert_eq!(
            (empty.usage.as_str(), empty.device.as_deref(), empty.address.as_deref()),
            ("available", None, None)
        );
        assert!(empty.ports.is_empty());
        let labels: Vec<(&str, &str)> =
            places.ports.iter().map(|port| (port.name.as_str(), port.label.as_str())).collect();
        assert_eq!(
            labels[4..],
            [
                ("net4", "Slot 2, port 1"),
                ("net5", "Slot 2, port 2"),
                ("net6", "Slot 3, port 1"),
                ("net7", "Slot 3, port 2")
            ]
        );
    }

    #[test]
    fn the_onboard_card_is_one_device_with_a_port_for_each_function() {
        let places = gather(&fixture::r740().sources());
        assert_eq!(
            places.onboard,
            [Onboard {
                name: "Integrated NIC 1".into(),
                device: "Broadcom BCM5720".into(),
                ports: ["net0", "net1", "net2", "net3"].map(String::from).to_vec(),
            }]
        );
        let labels: Vec<&str> = places.ports[..4].iter().map(|port| port.label.as_str()).collect();
        assert_eq!(
            labels,
            [
                "Integrated NIC 1, port 1",
                "Integrated NIC 1, port 2",
                "Integrated NIC 1, port 3",
                "Integrated NIC 1, port 4"
            ]
        );
    }

    #[test]
    fn a_port_says_its_link_and_its_speed_and_the_most_it_can_is_not_known() {
        let places = gather(&fixture::r740().sources());
        let port = |name: &str| places.ports.iter().find(|port| port.name == name).unwrap();
        assert_eq!((port("net0").link, port("net0").speed_mbps), (true, Some(1000)));
        assert_eq!((port("net2").link, port("net2").speed_mbps), (false, None));
        assert_eq!((port("net6").link, port("net6").speed_mbps), (true, Some(10_000)));
        assert!(places.ports.iter().all(|port| port.most_mbps.is_none()));
    }

    #[test]
    fn a_machine_with_no_slots_file_and_no_labels_has_no_places() {
        let machine = Machine::new();
        assert_eq!(gather(&machine.sources()), Places::default());
        machine.put("kernel/class/net/net0/card", "driver radix-intel-net\nbus 0000:00:03.0\n");
        assert_eq!(gather(&machine.sources()), Places::default());
    }

    #[test]
    fn a_slot_whose_card_is_not_found_has_no_device_and_a_card_on_other_buses_has_no_slot() {
        let machine = Machine::new();
        machine.put(
            "kernel/firmware/slots",
            "Slot 1\tPCI Express 3 x8\tx8\tin-use\t0000:3b:00.0\n\tx\n",
        );
        machine.put("kernel/class/net/net0/card", "driver radix-intel-net\nbus 0000:3c:00.0\n");
        let places = gather(&machine.sources());
        assert_eq!(places.slots.len(), 2);
        assert_eq!(places.slots[0].device, None);
        assert!(places.slots[0].ports.is_empty());
        assert!(places.ports.is_empty());
        assert_eq!(places.slots[1].name, "Slot 2");
    }

    #[test]
    fn a_device_a_slot_holds_is_not_also_onboard_and_a_labeled_disk_controller_is_not_a_network_card()
     {
        let machine = fixture::r740();
        machine.put("kernel/bus/pci/devices/0000:3b:00.0/label", "Integrated NIC 9\n");
        machine.put("kernel/bus/pci/devices/0000:00:11.5/vendor", "0x8086\n");
        machine.put("kernel/bus/pci/devices/0000:00:11.5/device", "0xa1d2\n");
        machine.put("kernel/bus/pci/devices/0000:00:11.5/class", "0x010601\n");
        machine.put("kernel/bus/pci/devices/0000:00:11.5/label", "Embedded SATA 1\n");
        let places = gather(&machine.sources());
        let names: Vec<&str> = places.onboard.iter().map(|card| card.name.as_str()).collect();
        assert_eq!(names, ["Integrated NIC 1"]);
    }

    #[test]
    fn a_network_controller_with_no_driver_is_still_an_onboard_card() {
        let machine = Machine::new();
        machine.put("kernel/bus/pci/devices/0000:01:00.0/vendor", "0x14e4\n");
        machine.put("kernel/bus/pci/devices/0000:01:00.0/device", "0x165f\n");
        machine.put("kernel/bus/pci/devices/0000:01:00.0/class", "0x020000\n");
        machine.put("kernel/bus/pci/devices/0000:01:00.0/label", "Integrated NIC 1 Port 1-1\n");
        let places = gather(&machine.sources());
        assert_eq!(places.onboard.len(), 1);
        assert_eq!(places.onboard[0].device, "Device 14e4:165f");
        assert!(places.onboard[0].ports.is_empty() && places.ports.is_empty());
    }
}
