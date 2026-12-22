// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where a PCI function sits, as a person finds it on the case, and whether
//! its link runs at what it can (ADR 0668). `hardware devices`, `hardware
//! errors` and `hardware server` share it.
//!
//! A function's place is the first of these that fits: the slot of
//! `/kernel/firmware/slots` with its segment, bus and device; the slot with
//! the address of a bridge it is behind, the nearest first; the name the
//! firmware gives it (`label`), less the port number; `On the board` on a
//! machine that gives any slot an address; else none.

use std::fs;
use std::path::Path;

use serde::Serialize;

/// The words for a function no slot and no label names.
pub(crate) const ON_BOARD: &str = "On the board";

/// The device of a PCI address: `0000:3b:00`, whichever function it is.
pub(crate) fn device_of(address: &str) -> &str {
    address.rsplit_once('.').map_or(address, |(device, _)| device)
}

/// A line of the slots file.
pub(crate) struct SlotLine {
    pub(crate) name: Option<String>,
    pub(crate) width: Option<String>,
    pub(crate) usage: String,
    pub(crate) address: Option<String>,
}

/// The lines of the slots file `text`: five fields split by tabs, `-` for
/// what the tables leave out.
pub(crate) fn parse_slots(text: &str) -> Vec<SlotLine> {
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
            SlotLine {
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
pub(crate) fn card_label(label: &str) -> String {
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

/// A lane's speed and the lanes of a link.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Lanes {
    width: u32,
    generation: u32,
}

/// The PCIe generation of a speed such as `8.0 GT/s PCIe`; 0 for a link
/// that is down.
fn generation(speed: &str) -> u32 {
    match speed.split_whitespace().next() {
        Some("2.5") => 1,
        Some("5.0" | "5") => 2,
        Some("8.0" | "8") => 3,
        Some("16.0" | "16") => 4,
        Some("32.0" | "32") => 5,
        Some("64.0" | "64") => 6,
        _ => 0,
    }
}

/// The `current` or `max` link of the function whose folder is `dir`.
fn lanes(dir: &Path, which: &str) -> Option<Lanes> {
    let read = |file: &str| fs::read_to_string(dir.join(format!("{which}_link_{file}"))).ok();
    Some(Lanes {
        width: read("width")?.trim().parse().ok()?,
        generation: generation(&read("speed")?),
    })
}

/// A function's link, as `hardware devices --json` has it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Link {
    pub(crate) width: u32,
    pub(crate) generation: u32,
    pub(crate) most_width: u32,
    pub(crate) most_generation: u32,
    /// When it got less than it can, why.
    pub(crate) narrow: Option<String>,
}

/// A PCI function as far as its place and link need it.
#[derive(Debug, Default)]
struct Point {
    address: String,
    label: Option<String>,
    /// The buses behind a bridge.
    buses: Option<(u8, u8)>,
    current: Option<Lanes>,
    most: Option<Lanes>,
}

/// The segment and the bus of an address such as `0000:3b:00.0`.
fn segment_bus(address: &str) -> Option<(&str, u8)> {
    let mut parts = address.split(':');
    let segment = parts.next()?;
    Some((segment, u8::from_str_radix(parts.next()?, 16).ok()?))
}

/// The machine's slots and PCI functions.
pub(crate) struct Places {
    slots: Vec<SlotLine>,
    points: Vec<Point>,
}

impl Places {
    /// Reads the functions of the folder `devices` and the slots file
    /// `slots`.
    pub(crate) fn read(devices: &Path, slots: &Path) -> Places {
        let slots = parse_slots(&fs::read_to_string(slots).unwrap_or_default());
        let points = fs::read_dir(devices)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| {
                let address = entry.file_name().into_string().ok()?;
                let dir = entry.path();
                let text = |file: &str| fs::read_to_string(dir.join(file)).ok();
                let bus = |file: &str| text(file)?.trim().parse::<u8>().ok();
                Some(Point {
                    label: text("label").map(|l| l.trim().to_string()).filter(|l| !l.is_empty()),
                    buses: bus("secondary_bus_number").zip(bus("subordinate_bus_number")),
                    current: lanes(&dir, "current"),
                    most: lanes(&dir, "max"),
                    address,
                })
            })
            .collect();
        Places { slots, points }
    }

    /// The bridges `address` is behind, the nearest first.
    fn above(&self, address: &str) -> Vec<&Point> {
        let Some((segment, bus)) = segment_bus(address) else { return Vec::new() };
        let mut found: Vec<&Point> = self
            .points
            .iter()
            .filter(|point| {
                point.address != address
                    && segment_bus(&point.address).is_some_and(|(s, _)| s == segment)
                    && point.buses.is_some_and(|(from, to)| (from..=to).contains(&bus))
            })
            .collect();
        found.sort_by_key(|point| std::cmp::Reverse(point.buses.map(|(from, _)| from)));
        found
    }

    /// The name of the slot `address` is in, if any.
    fn slot_of(&self, address: &str) -> Option<String> {
        let name = |at: usize, line: &SlotLine| {
            line.name.clone().unwrap_or_else(|| format!("Slot {}", at + 1))
        };
        let lines = || self.slots.iter().enumerate();
        let device = Some(device_of(address));
        if let Some((at, line)) =
            lines().find(|(_, line)| line.address.as_deref().map(device_of) == device)
        {
            return Some(name(at, line));
        }
        self.above(address).iter().find_map(|bridge| {
            lines()
                .find(|(_, line)| line.address.as_deref() == Some(&bridge.address))
                .map(|(at, line)| name(at, line))
        })
    }

    /// Whether the function at `address` is in a slot.
    pub(crate) fn in_slot(&self, address: &str) -> bool {
        self.slot_of(address).is_some()
    }

    /// Where the function at `address` is.
    pub(crate) fn place(&self, address: &str) -> Option<String> {
        self.slot_of(address).or_else(|| {
            let label = self.points.iter().find(|p| p.address == address)?.label.as_deref();
            label.map(card_label).or_else(|| {
                self.slots.iter().any(|line| line.address.is_some()).then(|| ON_BOARD.to_string())
            })
        })
    }

    /// The link of the function at `address`; none without the files, or
    /// for a bridge.
    pub(crate) fn link(&self, address: &str) -> Option<Link> {
        let point = self.points.iter().find(|p| p.address == address)?;
        if point.buses.is_some() {
            return None;
        }
        let (now, most) = (point.current?, point.most?);
        let port = self.above(address).first().and_then(|bridge| bridge.most);
        let slot = self.slot_of(address).is_some();
        Some(Link {
            width: now.width,
            generation: now.generation,
            most_width: most.width,
            most_generation: most.generation,
            narrow: narrow(now, most, port, slot),
        })
    }
}

/// Why the link runs below what the function can do, when something a
/// person can act on or should know makes it.
fn narrow(now: Lanes, most: Lanes, port: Option<Lanes>, slot: bool) -> Option<String> {
    if now.width == 0 {
        return None;
    }
    let mut said = Vec::new();
    if now.width < most.width {
        said.push(match port {
            Some(port) if port.width <= now.width => {
                let holds = if slot { "The slot has" } else { "Its connection has" };
                let user = if slot { "the card" } else { "it" };
                format!("{holds} {} lanes; {user} can use {}.", now.width, most.width)
            }
            Some(_) if slot => format!(
                "It runs on {} of its {} lanes. Take the card out and put it back in; if it \
                 stays so, try another slot.",
                now.width, most.width
            ),
            _ => format!("It runs on {} of its {} lanes.", now.width, most.width),
        });
    }
    // A card slows its link while idle, so a lower speed counts only when
    // the port above can do no more.
    if now.generation < most.generation && port.is_some_and(|p| p.generation == now.generation) {
        let (holds, user) =
            if slot { ("The slot is", "the card") } else { ("Its connection is", "it") };
        said.push(format!(
            "{holds} PCIe {}; {user} can do PCIe {}.",
            now.generation, most.generation
        ));
    }
    (!said.is_empty()).then(|| said.join(" "))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Writes the function `address` under `root`, with `files`.
    fn put(root: &Path, address: &str, files: &[(&str, &str)]) {
        let dir = root.join("devices").join(address);
        fs::create_dir_all(&dir).unwrap();
        for (file, text) in files {
            fs::write(dir.join(file), format!("{text}\n")).unwrap();
        }
    }

    fn link(root: &Path, address: &str, now: (&str, &str), most: (&str, &str)) {
        put(
            root,
            address,
            &[
                ("current_link_width", now.0),
                ("current_link_speed", now.1),
                ("max_link_width", most.0),
                ("max_link_speed", most.1),
            ],
        );
    }

    const GEN3: &str = "8.0 GT/s PCIe";

    #[test]
    fn a_card_is_placed_by_slot_bridge_label_or_on_the_board() {
        let dir = crate::hardware::topology::tests::folder("place");
        // A card in a slot of its own, a controller behind the bridge of
        // slot 6, and a network port behind bridges in no slot.
        put(&dir, "0000:3b:00.1", &[]);
        put(
            &dir,
            "0000:17:00.0",
            &[("secondary_bus_number", "24"), ("subordinate_bus_number", "24")],
        );
        put(&dir, "0000:18:00.0", &[]);
        put(&dir, "0000:19:00.0", &[("label", "Integrated NIC 1 Port 1-1")]);
        put(&dir, "0000:00:14.0", &[]);
        fs::write(
            dir.join("slots"),
            "PCIe Slot 3\tx\tx8\tin-use\t0000:3b:00.0\nPCIe Slot 6\tx\tx8\tin-use\t0000:17:00.0\n",
        )
        .unwrap();
        let places = Places::read(&dir.join("devices"), &dir.join("slots"));
        let place = |address: &str| places.place(address);
        assert_eq!(place("0000:3b:00.1").as_deref(), Some("PCIe Slot 3"));
        assert_eq!(place("0000:18:00.0").as_deref(), Some("PCIe Slot 6"));
        assert_eq!(place("0000:19:00.0").as_deref(), Some("Integrated NIC 1"));
        assert_eq!(place("0000:00:14.0").as_deref(), Some(ON_BOARD));
        let none = Places::read(&dir.join("devices"), &dir.join("nothing"));
        assert_eq!(none.place("0000:00:14.0"), None);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_link_says_why_it_is_below_what_the_card_can_do() {
        let dir = crate::hardware::topology::tests::folder("link");
        link(&dir, "0000:5e:00.0", ("4", GEN3), ("8", "16.0 GT/s PCIe"));
        link(&dir, "0000:00:01.0", ("4", GEN3), ("4", GEN3));
        put(
            &dir,
            "0000:00:01.0",
            &[("secondary_bus_number", "94"), ("subordinate_bus_number", "94")],
        );
        let read = || Places::read(&dir.join("devices"), &dir.join("slots"));
        let found = read().link("0000:5e:00.0").unwrap();
        assert_eq!((found.width, found.generation, found.most_width), (4, 3, 8));
        assert_eq!(
            found.narrow.as_deref(),
            Some(
                "Its connection has 4 lanes; it can use 8. Its connection is PCIe 3; it can do \
                 PCIe 4."
            )
        );
        assert_eq!(read().link("0000:00:01.0"), None);
        link(&dir, "0000:00:01.0", ("4", GEN3), ("16", "16.0 GT/s PCIe"));
        let found = read().link("0000:5e:00.0").unwrap();
        assert_eq!(found.narrow.as_deref(), Some("It runs on 4 of its 8 lanes."));
        link(&dir, "0000:5e:00.0", ("0", "Unknown"), ("8", GEN3));
        assert_eq!(read().link("0000:5e:00.0").unwrap().narrow, None);
        let _ = fs::remove_dir_all(dir);
    }
}
