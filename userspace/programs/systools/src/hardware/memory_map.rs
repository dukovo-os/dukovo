// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `hardware memory`: each slot with its module and its errors by day, and
//! the advice that would make the memory faster or safer (ADR 0669).
//!
//! The slots and modules come from the firmware's tables, which only an
//! administrator may read. Which processor, channel and row a slot belongs
//! to is told only for boards in a table that was checked against the board
//! itself ([`Board`]); on any other machine the slots are listed as the
//! firmware names them, grouped by processor where every name says one.
//! `hardware check population` judges the memory with the same [`advise`].
//!
//! Where to look when it is wrong: `elevate hwinfo` for the tables,
//! `/kernel/devices/system/node` for what each processor has, and
//! `/system/state/metrics/errors-by-day.json`.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::{self, Write as _};

use radix_smbios::memory::{self, MemoryDevice};
use radix_smbios::{Entry, Table, kind};
use serde::Serialize;

use super::processors::ledger_file;
use super::ras::device_name;
use super::topology::Topology;
use crate::admin_about::{Sources, dmi};
use crate::args::Args;
use crate::hwinfo::{self, Tables};
use crate::metricsd::ledger::{self, Ledger};
use crate::util::{self, Fail, fail};

/// The days of errors each slot shows.
const DAYS: i64 = 30;

/// The corrected errors in a day above which a module is worth replacing.
const LIMIT: u64 = 24;

const REFUSED: &str = "only an administrator may read what the memory is made of";

/// A board whose slots were checked: two processors of six channels, with
/// slots A1 to A12 and B1 to B12, where 1 to 6 (white tabs) and 7 to 12
/// (black tabs) are each channels 1 to 6.
struct Board {
    maker: &'static str,
    model: &'static str,
    /// What the board is called in words.
    name: &'static str,
}

const BOARDS: [Board; 1] = [Board { maker: "Dell Inc.", model: "PowerEdge R740", name: "R740" }];

const CHANNELS: usize = 6;
const ROWS: usize = 2;
const LETTERS: [char; 2] = ['A', 'B'];

/// A module in a slot.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
struct Module {
    bytes: Option<u64>,
    kind: String,
    speed: Option<u32>,
    registered: bool,
    maker: Option<String>,
    part: Option<String>,
    serial: Option<String>,
}

/// A slot as the tables list it.
#[derive(Clone, Debug)]
struct Listed {
    locator: String,
    /// The name its errors are kept by ([`device_name`]).
    name: String,
    module: Option<Module>,
}

/// A slot's errors of the last 30 days.
#[derive(Debug, PartialEq, Eq, Serialize)]
struct Errors {
    today: u64,
    month: u64,
    uncorrected: u64,
    /// The corrected errors of each day, the oldest first.
    days: Vec<u64>,
}

#[derive(Debug, Serialize)]
struct Slot {
    slot: String,
    channel: Option<usize>,
    row: Option<usize>,
    module: Option<Module>,
    errors: Option<Errors>,
}

#[derive(Debug, Serialize)]
struct Group {
    processor: Option<usize>,
    nodes: Vec<u32>,
    rows: Vec<&'static str>,
    channels: Option<usize>,
    slots: Vec<Slot>,
}

/// One thing to say of how the memory is filled.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Advice {
    pub(crate) tone: &'static str,
    pub(crate) problem: Option<&'static str>,
    pub(crate) words: String,
}

/// What `hardware memory --json` says.
#[derive(Debug, Serialize)]
struct Map {
    format: u32,
    total_bytes: u64,
    modules: usize,
    slots: usize,
    kind: Option<String>,
    speed: Option<u32>,
    registered: bool,
    layout: &'static str,
    about: String,
    limit: u64,
    since: Option<String>,
    groups: Vec<Group>,
    advice: Vec<Advice>,
}

/// The memory slots the tables list, empty ones too.
fn listed(tables: &Tables) -> Vec<Listed> {
    let Some(entry) = Entry::parse(&tables.entry) else { return Vec::new() };
    let table = Table::new(&tables.structures, entry.count);
    let text = |s: Option<radix_smbios::Str<'_>>| {
        let text = s?.to_string().trim().to_string();
        Some(text).filter(|text| !text.is_empty())
    };
    let devices: Vec<(u16, MemoryDevice<'_>, bool)> = table
        .of(kind::MEMORY_DEVICE)
        .filter_map(|structure| {
            // Bit 13 of the type detail says the module is registered.
            let registered = structure.word(0x13).is_some_and(|detail| detail & 0x2000 != 0);
            Some((structure.handle, MemoryDevice::parse(&structure)?, registered))
        })
        .collect();
    // The kernel counts the populated devices, so only their locators
    // make a name shared.
    let shared = |locator: &str| {
        let populated = devices.iter().filter(|(_, device, _)| device.is_present());
        populated.filter(|(_, device, _)| text(device.locator).as_deref() == Some(locator)).count()
            > 1
    };
    devices
        .iter()
        .enumerate()
        .map(|(at, (handle, device, registered))| {
            let told = text(device.locator);
            let shared = told.as_deref().is_some_and(shared);
            Listed {
                name: device_name(told.as_deref(), u32::from(*handle), shared),
                locator: told.unwrap_or_else(|| format!("Slot {}", at + 1)),
                module: device.is_present().then(|| Module {
                    bytes: device.size,
                    kind: memory::kind_name(device.kind).to_string(),
                    speed: device.configured_speed.or(device.speed),
                    registered: *registered,
                    maker: text(device.manufacturer),
                    part: text(device.part_number),
                    serial: text(device.serial),
                }),
            }
        })
        .collect()
}

/// What tells each memory module of the `tables` from another one in its
/// slot, by the name its errors are kept by: its part and serial number,
/// where the tables say either.
pub(crate) fn modules(tables: &Tables) -> BTreeMap<String, String> {
    listed(tables)
        .into_iter()
        .filter_map(|listed| {
            let module = listed.module?;
            let told: Vec<String> = [module.part, module.serial].into_iter().flatten().collect();
            (!told.is_empty()).then(|| (format!("dimm:{}", listed.name), told.join(" ")))
        })
        .collect()
}

/// The processor's letter and the slot's number of a locator such as `A1`,
/// `DIMM A1` or `DIMM_A1`.
fn board_slot(locator: &str) -> Option<(usize, usize)> {
    let name = locator.strip_prefix("DIMM").unwrap_or(locator).trim_start_matches([' ', '_']);
    let mut letters = name.chars();
    let letter = letters.next()?;
    let processor = LETTERS.iter().position(|&l| l == letter)?;
    let number: usize = letters.as_str().parse().ok()?;
    (1..=CHANNELS * ROWS).contains(&number).then_some((processor, number))
}

/// The checked board this machine is, when every slot name fits it.
fn board(sources: &Sources, slots: &[Listed]) -> Option<&'static Board> {
    let maker = dmi(sources, "sys_vendor")?;
    let model = dmi(sources, "product_name")?;
    let found = BOARDS.iter().find(|b| b.maker == maker && b.model == model)?;
    let mut named: Vec<(usize, usize)> =
        slots.iter().filter_map(|s| board_slot(&s.locator)).collect();
    named.sort_unstable();
    named.dedup();
    let all = LETTERS.len() * CHANNELS * ROWS;
    (slots.len() == all && named.len() == all).then_some(found)
}

/// The number of the processor a slot's name tells: `P1-DIMMA1`,
/// `CPU1_DIMM_A1`, `Proc 1 DIMM 1`.
fn told_processor(locator: &str) -> Option<usize> {
    let upper = locator.to_ascii_uppercase();
    let rest = ["CPU", "PROC", "P"].iter().find_map(|word| upper.strip_prefix(word))?;
    let rest = rest.trim_start_matches([' ', '_']);
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

/// The bytes in each channel of each processor of a checked board.
fn channel_bytes(slots: &[Listed]) -> [[u64; CHANNELS]; 2] {
    let mut found = [[0; CHANNELS]; 2];
    for slot in slots {
        let Some((processor, number)) = board_slot(&slot.locator) else { continue };
        let bytes = slot.module.as_ref().and_then(|m| m.bytes).unwrap_or(0);
        found[processor][(number - 1) % CHANNELS] += bytes;
    }
    found
}

/// `bytes` in GiB, whole where it is whole.
fn gib(bytes: u64) -> String {
    let text = format!("{:.1}", bytes as f64 / (1u64 << 30) as f64);
    format!("{} GiB", text.trim_end_matches(".0"))
}

/// The empty channels' first slots, as `A3 to A6` or `A2, A4 and A6`.
fn empty_slots(letter: char, channels: &[usize]) -> String {
    let names: Vec<String> = channels.iter().map(|c| format!("{letter}{c}")).collect();
    let run = channels.windows(2).all(|pair| pair[1] == pair[0] + 1);
    match names.as_slice() {
        [first, .., last] if run && names.len() > 2 => format!("{first} to {last}"),
        [first @ .., last] if !first.is_empty() => format!("{} and {last}", first.join(", ")),
        _ => names.concat(),
    }
}

fn warning(problem: &'static str, words: String) -> Advice {
    Advice { tone: "warning", problem: Some(problem), words }
}

/// The processors, numbered from 1, whose nodes have no memory while
/// another has.
fn bare_processors(topology: &Topology) -> Vec<usize> {
    let bytes: Vec<u64> = topology.packages.iter().map(|p| topology.memory_of(p)).collect();
    if topology.nodes.is_empty() || bytes.iter().all(|&b| b == 0) {
        return Vec::new();
    }
    (0..bytes.len()).filter(|&at| bytes[at] == 0).map(|at| at + 1).collect()
}

/// HW-192 and HW-193 for a checked board, from the bytes in each channel of
/// each processor that is there.
fn channel_advice(channels: &[[u64; CHANNELS]], bare: &[usize]) -> Vec<Advice> {
    let mut found = Vec::new();
    let mut uneven = Vec::new();
    let totals: Vec<u64> = channels.iter().map(|c| c.iter().sum()).collect();
    for (at, held) in channels.iter().enumerate() {
        let processor = at + 1;
        let used: Vec<usize> = (0..CHANNELS).filter(|&c| held[c] > 0).collect();
        if used.is_empty() {
            continue;
        }
        if used.len() < CHANNELS {
            let empty: Vec<usize> =
                (0..CHANNELS).filter(|&c| held[c] == 0).map(|c| c + 1).collect();
            found.push(warning(
                "HW-192",
                format!(
                    "Processor {processor} uses {} of its {CHANNELS} memory channels, so its \
                     memory can be read at most {}/{CHANNELS} as fast as it could be. Add modules \
                     in {}.",
                    used.len(),
                    used.len(),
                    empty_slots(LETTERS[at], &empty)
                ),
            ));
        }
        if used.iter().any(|&c| held[c] != held[used[0]]) {
            let each: Vec<String> =
                used.iter().map(|&c| format!("channel {} has {}", c + 1, gib(held[c]))).collect();
            uneven.push(format!("processor {processor}'s {}", each.join(", ")));
        }
    }
    if !bare.is_empty() {
        return found;
    }
    let words = match totals[..] {
        [first, second] if first != second => {
            format!("Processor 1 has {} and processor 2 has {}.", gib(first), gib(second))
        }
        _ if !uneven.is_empty() => {
            format!("The channels hold different amounts: {}.", uneven.join("; "))
        }
        _ => return found,
    };
    found.push(warning("HW-193", words));
    found
}

/// What to say of how the memory is filled: `board` is the bytes in each
/// channel of each processor of a checked board.
fn advise_parts(topology: &Topology, board: Option<&[[u64; CHANNELS]; 2]>) -> Vec<Advice> {
    let bare = if topology.packages.len() > 1 { bare_processors(topology) } else { Vec::new() };
    let mut found: Vec<Advice> = bare
        .iter()
        .map(|&processor| {
            let other = (1..=topology.packages.len()).find(|n| !bare.contains(n)).unwrap_or(1);
            let into = match (board, LETTERS.get(processor - 1)) {
                (Some(_), Some(letter)) => format!("slots {letter}1 to {letter}{CHANNELS}"),
                _ => "its slots".to_string(),
            };
            warning(
                "HW-191",
                format!(
                    "Processor {processor} has no memory: it reads all of it through processor \
                     {other}. Move modules to {into}."
                ),
            )
        })
        .collect();
    if let Some(channels) = board {
        // The slots of a processor that is not there stay empty.
        let installed = match topology.packages.len() {
            0 => channels.len(),
            some => some.min(channels.len()),
        };
        found.extend(channel_advice(&channels[..installed], &bare));
        if found.is_empty() {
            let of = if installed == 1 { "the processor" } else { "both processors" };
            let words = format!("Every channel of {of} has the same memory.");
            found.push(Advice { tone: "ok", problem: None, words });
        }
    }
    found
}

/// The advice for this machine, and whether there is anything to judge:
/// two processors or more, or a checked board.
pub(super) fn advise(sources: &Sources, tables: &Tables) -> Option<Vec<Advice>> {
    let topology = Topology::read(&sources.at("/kernel"));
    let slots = listed(tables);
    let board = board(sources, &slots).map(|_| channel_bytes(&slots));
    (topology.packages.len() > 1 || board.is_some())
        .then(|| advise_parts(&topology, board.as_ref()))
}

/// The errors of the slot whose device is named `name` over the `days`.
fn errors(ledger: Option<&Ledger>, name: &str, days: &[String]) -> Option<Errors> {
    let part = ledger?.parts.get(&format!("dimm:{name}"));
    let of = |day: &String| part.and_then(|p| p.days.get(day)).copied().unwrap_or([0, 0]);
    let counts: Vec<[u64; 2]> = days.iter().map(of).collect();
    let corrected: Vec<u64> = counts.iter().map(|c| c[0]).collect();
    Some(Errors {
        today: corrected.last().copied().unwrap_or(0),
        month: corrected.iter().sum(),
        uncorrected: counts.iter().map(|c| c[1]).sum(),
        days: corrected,
    })
}

/// What the slots of a map are made from.
struct Parts<'a> {
    slots: &'a [Listed],
    topology: &'a Topology,
    ledger: Option<&'a Ledger>,
    days: Vec<String>,
}

impl Parts<'_> {
    fn slot(&self, listed: &Listed, channel: Option<usize>, row: Option<usize>) -> Slot {
        Slot {
            errors: errors(self.ledger, &listed.name, &self.days),
            slot: listed.locator.clone(),
            channel,
            row,
            module: listed.module.clone(),
        }
    }

    /// The nodes of the processor `number`, from 1.
    fn nodes_of(&self, number: usize) -> Vec<u32> {
        let package = self.topology.packages.get(number.wrapping_sub(1));
        package.map_or_else(Vec::new, |p| p.nodes.clone())
    }

    /// The groups of a checked board: a processor's slots by number.
    fn board_groups(&self) -> Vec<Group> {
        (0..LETTERS.len())
            .map(|processor| {
                let mut held: Vec<(usize, Slot)> = self
                    .slots
                    .iter()
                    .filter_map(|listed| {
                        let (letter, number) = board_slot(&listed.locator)?;
                        let channel = (number - 1) % CHANNELS + 1;
                        let row = (number - 1) / CHANNELS + 1;
                        (letter == processor)
                            .then(|| (number, self.slot(listed, Some(channel), Some(row))))
                    })
                    .collect();
                held.sort_by_key(|(number, _)| *number);
                Group {
                    processor: Some(processor + 1),
                    nodes: self.nodes_of(processor + 1),
                    rows: vec!["White tabs", "Black tabs"],
                    channels: Some(CHANNELS),
                    slots: held.into_iter().map(|(_, slot)| slot).collect(),
                }
            })
            .collect()
    }

    /// The groups of any other machine, in the firmware's order: one for
    /// each processor when every slot's name tells one, else one for all.
    fn firmware_groups(&self) -> Vec<Group> {
        let told: Option<Vec<usize>> =
            self.slots.iter().map(|slot| told_processor(&slot.locator)).collect();
        let Some(told) = told else {
            let slots = self.slots.iter().map(|listed| self.slot(listed, None, None)).collect();
            let nodes = self.topology.nodes.iter().map(|node| node.id).collect();
            return vec![Group { processor: None, nodes, rows: Vec::new(), channels: None, slots }];
        };
        // Some boards count their processors from 0.
        let shift = usize::from(told.contains(&0));
        let mut numbers = told.clone();
        numbers.sort_unstable();
        numbers.dedup();
        numbers
            .into_iter()
            .map(|number| Group {
                processor: Some(number + shift),
                nodes: self.nodes_of(number + shift),
                rows: Vec::new(),
                channels: None,
                slots: self
                    .slots
                    .iter()
                    .zip(&told)
                    .filter(|(_, told)| **told == number)
                    .map(|(listed, _)| self.slot(listed, None, None))
                    .collect(),
            })
            .collect()
    }
}

/// The map of the memory of the machine under `sources`, with `tables`,
/// `now` seconds after 1970.
fn gather(sources: &Sources, tables: &Tables, now: i64) -> Map {
    let slots = listed(tables);
    let topology = Topology::read(&sources.at("/kernel"));
    let ledger = Ledger::read(&sources.at(ledger_file())).ok().flatten();
    let found = board(sources, &slots);
    let channels = found.map(|_| channel_bytes(&slots));
    let modules: Vec<&Module> = slots.iter().filter_map(|s| s.module.as_ref()).collect();
    let parts = Parts {
        slots: &slots,
        topology: &topology,
        ledger: ledger.as_ref(),
        days: ledger::days(now, DAYS),
    };
    let about = match found {
        Some(board) => format!(
            "Slots as the {}'s board labels them: A for processor 1 and B for processor 2, 1 to \
             6 with white tabs and 7 to 12 with black tabs, one of each for every channel.",
            board.name
        ),
        None => "Slots as the firmware names them.".to_string(),
    };
    Map {
        format: 1,
        total_bytes: modules.iter().filter_map(|m| m.bytes).sum(),
        modules: modules.len(),
        slots: slots.len(),
        kind: modules.first().map(|m| m.kind.clone()),
        speed: modules.first().and_then(|m| m.speed),
        registered: !modules.is_empty() && modules.iter().all(|m| m.registered),
        layout: if found.is_some() { "board" } else { "firmware" },
        about,
        limit: LIMIT,
        since: ledger.as_ref().map(|l| l.since.clone()),
        groups: if found.is_some() { parts.board_groups() } else { parts.firmware_groups() },
        advice: advise_parts(&topology, channels.as_ref()),
    }
}

impl Map {
    /// The text a terminal shows: a line for each slot, then the advice.
    fn text(&self) -> String {
        let mut text =
            format!("{} in {} of {} slots\n", gib(self.total_bytes), self.modules, self.slots);
        for group in &self.groups {
            if let Some(processor) = group.processor {
                let _ = writeln!(text, "\nProcessor {processor}");
            } else {
                text.push('\n');
            }
            for slot in &group.slots {
                let module = slot.module.as_ref().map_or("empty".to_string(), |m| {
                    format!("{} {}", m.bytes.map_or("?".into(), gib), m.kind)
                });
                let _ = write!(text, "  {:<12} {module}", slot.slot);
                if let Some(errors) = slot.errors.as_ref().filter(|e| e.month + e.uncorrected > 0) {
                    let _ = write!(
                        text,
                        ", {} corrected and {} uncorrected errors in 30 days",
                        errors.month, errors.uncorrected
                    );
                }
                text.push('\n');
            }
        }
        for advice in &self.advice {
            let _ = writeln!(text, "\n{}", advice.words);
        }
        text
    }
}

/// `hardware memory`. A refusal ends with 1.
pub(super) fn command(args: &mut Args) -> Result<i32, Fail> {
    let json = super::json_only(args)?;
    let tables = hwinfo::read_tables().map_err(|_| fail(REFUSED.into()))?;
    let now = (util::now_ns() / 1_000_000_000) as i64;
    let map = gather(&Sources::machine(), &tables, now);
    let mut out = io::stdout().lock();
    if json {
        let text = serde_json::to_string(&map)
            .map_err(|error| fail(format!("cannot write JSON: {error}")))?;
        writeln!(out, "{text}")?;
    } else {
        write!(out, "{}", map.text())?;
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use serde_json::{Value, json};

    use super::*;
    use crate::hardware::topology::tests::{folder, r740};

    /// A memory device structure of 32 GiB of registered DDR4, or empty.
    fn device(locator: &str, filled: bool) -> Vec<u8> {
        let mut fields = vec![0u8; 0x5c - 4];
        let mut set = |offset: usize, bytes: &[u8]| {
            fields[offset - 4..offset - 4 + bytes.len()].copy_from_slice(bytes);
        };
        if filled {
            set(0x0c, &0x8000_u16.wrapping_sub(1).to_le_bytes());
            set(0x1c, &32768_u32.to_le_bytes());
        }
        set(0x10, &[1]);
        set(0x12, &[0x1a]);
        set(0x13, &0x2080_u16.to_le_bytes());
        set(0x15, &2666_u16.to_le_bytes());
        set(0x18, &[2]);
        let mut out = vec![17, 0x5c, 0, 0];
        out.extend(fields);
        for text in [locator, "MADE-UP-0001"] {
            out.extend(text.bytes());
            out.push(0);
        }
        out.push(0);
        out
    }

    /// The tables of a board with slots A1 to B12, the `filled` ones full.
    fn tables(filled: &[&str]) -> Tables {
        let mut structures = Vec::new();
        for letter in LETTERS {
            for number in 1..=12_u8 {
                let name = format!("{letter}{number}");
                let mut one = device(&name, filled.contains(&name.as_str()));
                // Its handle, apart from every other device's.
                one[2] = number + if letter == 'B' { 12 } else { 0 };
                one[3] = 0x11;
                structures.extend(one);
            }
        }
        structures.extend([127, 4, 0, 0, 0, 0]);
        let mut entry = vec![0u8; 0x18];
        entry[..5].copy_from_slice(b"_SM3_");
        entry[6] = 0x18;
        entry[7] = 3;
        entry[0x0a] = 1;
        entry[0x0c..0x10].copy_from_slice(&u32::try_from(structures.len()).unwrap().to_le_bytes());
        entry[5] = 0u8.wrapping_sub(entry.iter().fold(0u8, |sum, b| sum.wrapping_add(*b)));
        Tables { entry, structures }
    }

    fn put(root: &Path, path: &str, text: &str) {
        let file = root.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }

    fn machine(name: &str, node_kib: [u64; 2]) -> std::path::PathBuf {
        let root = folder(name);
        r740(&root.join("kernel"), node_kib);
        put(&root, "kernel/class/dmi/id/sys_vendor", "Dell Inc.\n");
        put(&root, "kernel/class/dmi/id/product_name", "PowerEdge R740\n");
        root
    }

    fn words(map: &Map) -> Vec<(Option<&str>, &str)> {
        map.advice.iter().map(|a| (a.problem, a.words.as_str())).collect()
    }

    #[test]
    fn a_module_is_told_apart_by_its_serial_number_and_twins_by_their_handles() {
        let told = modules(&tables(&["A1", "B1"]));
        let names: Vec<&str> = told.keys().map(String::as_str).collect();
        assert_eq!(names, ["dimm:A1", "dimm:B1"]);
        assert_eq!(told["dimm:A1"], "MADE-UP-0001");
        // A locator that two devices have, as two processors' slots may.
        let mut two = tables(&["A1", "A2"]);
        let at = two.structures.windows(3).position(|w| w == b"A2\0").unwrap();
        two.structures[at + 1] = b'1';
        let names: Vec<String> = modules(&two).into_keys().collect();
        assert_eq!(names.len(), 2);
        assert!(names.iter().all(|name| name.starts_with("dimm:A1 (0x")), "{names:?}");
    }

    #[test]
    fn an_r740_shows_its_24_slots_by_processor_channel_and_row() {
        let root = machine("map", [33_554_432, 33_554_432]);
        put(
            &root,
            "system/state/metrics/errors-by-day.json",
            r#"{"format":1,"since":"2026-12-01","boot":1,"parts":{"dimm:A1":
               {"corrected":65,"uncorrected":0,"days":{"2026-12-21":[34,0],"2026-12-22":[31,0]}}}}"#,
        );
        let map = gather(&Sources::under(&root), &tables(&["A1", "B1"]), 1_797_940_800);
        let value: Value = serde_json::to_value(&map).unwrap();
        assert_eq!(
            (&value["slots"], &value["modules"], &value["layout"], &value["registered"]),
            (&json!(24), &json!(2), &json!("board"), &json!(true))
        );
        let first = &value["groups"][0]["slots"][0];
        assert_eq!((&first["channel"], &first["row"]), (&json!(1), &json!(1)));
        assert_eq!(first["module"]["serial"], json!("MADE-UP-0001"));
        assert_eq!(
            (&first["errors"]["today"], &first["errors"]["month"]),
            (&json!(31), &json!(65))
        );
        assert_eq!(first["errors"]["days"].as_array().unwrap().len(), 30);
        let seventh = &value["groups"][1]["slots"][6];
        assert_eq!((&seventh["slot"], &seventh["row"]), (&json!("B7"), &json!(2)));
        assert_eq!(
            words(&map)[0],
            (
                Some("HW-192"),
                "Processor 1 uses 1 of its 6 memory channels, so its memory can be read at most \
                 1/6 as fast as it could be. Add modules in A2 to A6."
            )
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn a_processor_with_no_memory_is_hw_191_and_not_also_uneven() {
        let root = machine("bare", [33_554_432, 0]);
        let map = gather(&Sources::under(&root), &tables(&["A1"]), 0);
        let said = words(&map);
        assert_eq!(
            said[0],
            (
                Some("HW-191"),
                "Processor 2 has no memory: it reads all of it through processor 1. Move modules \
                 to slots B1 to B6."
            )
        );
        assert_eq!(said.iter().map(|s| s.0).collect::<Vec<_>>(), [Some("HW-191"), Some("HW-192")]);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn different_totals_are_hw_193_and_a_full_even_fill_is_ok() {
        let root = machine("even", [1000, 1000]);
        let all: Vec<String> =
            ["A", "B"].iter().flat_map(|l| (1..=6).map(move |n| format!("{l}{n}"))).collect();
        let mut filled: Vec<&str> = all.iter().map(String::as_str).collect();
        let map = gather(&Sources::under(&root), &tables(&filled), 0);
        assert_eq!(words(&map), [(None, "Every channel of both processors has the same memory.")]);
        filled.push("A7");
        let map = gather(&Sources::under(&root), &tables(&filled), 0);
        assert_eq!(
            words(&map),
            [(Some("HW-193"), "Processor 1 has 224 GiB and processor 2 has 192 GiB.")]
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn a_board_with_one_processor_is_judged_by_that_one_alone() {
        let root = machine("one-processor", [1000, 0]);
        let system = root.join("kernel/devices/system");
        fs::remove_dir_all(system.join("node/node1")).unwrap();
        for cpu in (1..88).step_by(2) {
            fs::remove_dir_all(system.join(format!("cpu/cpu{cpu}"))).unwrap();
        }
        let filled = ["A1", "A2", "A3", "A4", "A5", "A6"];
        let map = gather(&Sources::under(&root), &tables(&filled), 0);
        assert_eq!(words(&map), [(None, "Every channel of the processor has the same memory.")]);
        let map = gather(&Sources::under(&root), &tables(&filled[..5]), 0);
        assert_eq!(words(&map).iter().map(|s| s.0).collect::<Vec<_>>(), [Some("HW-192")]);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn slot_names_that_count_processors_from_0_are_numbered_from_1() {
        let slots: Vec<Listed> = ["P0_DIMM_A", "P1_DIMM_A"]
            .map(|name| Listed { locator: name.into(), name: name.into(), module: None })
            .into();
        let topology = Topology::default();
        let parts = Parts { slots: &slots, topology: &topology, ledger: None, days: Vec::new() };
        let groups = parts.firmware_groups();
        assert_eq!(groups.iter().map(|g| g.processor).collect::<Vec<_>>(), [Some(1), Some(2)]);
        assert_eq!(groups[0].slots[0].slot, "P0_DIMM_A");
    }

    #[test]
    fn another_board_is_grouped_only_as_its_slot_names_say() {
        assert_eq!(told_processor("P1-DIMMA1"), Some(1));
        assert_eq!(told_processor("CPU2_DIMM_A1"), Some(2));
        assert_eq!(told_processor("Proc 1 DIMM 1"), Some(1));
        assert_eq!(told_processor("DIMM A1"), None);
        let root = folder("firmware-layout");
        let map = gather(&Sources::under(&root), &tables(&["A1"]), 0);
        assert_eq!((map.layout, map.groups.len()), ("firmware", 1));
        assert_eq!((map.groups[0].processor, map.groups[0].slots.len()), (None, 24));
        assert!(map.advice.is_empty());
        let _ = fs::remove_dir_all(root);
    }
}
