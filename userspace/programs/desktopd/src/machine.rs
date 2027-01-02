// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the notification area shows of the machine: the battery, the
//! network and the volume, read from files, with no daemon asked.
//!
//! The battery is the kernel's (`/kernel/class/power_supply`), in the words
//! of the supplies crate. The network is the kernel's `/kernel/class/net`
//! and routes. The volume is audio.toml(5), which audiod(8) applies. When a
//! part is missing or wrong, `battery`, `network show` and `audio` say what
//! the machine has.
//!
//! What to wake for: [`supplies::CHANGES`] polls readable when the battery
//! or the mains changes; [`AUDIO`] can be watched as a settings file is
//! (`settings_file::Watched`); the network tells of no change, so it is
//! read again every [`POLL_EVERY`], which also brings the time left up to
//! date.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::path::{Path, PathBuf};
use std::time::Duration;

use launchers::which::{Apps, Facts};

use audio::settings::Settings;
use dukui::{Text, t};
use supplies::{Charge, State, words};

use crate::store;

/// The file that has the volume.
pub const AUDIO: &str = audio::settings::PATH;

/// How often what tells of no change is read again.
pub const POLL_EVERY: Duration = Duration::from_secs(60);

/// The most cards looked at, far more than a desktop has.
const CARDS_MOST: usize = 64;

/// The most bytes read of one of the files, which each is far below.
const FILE_MOST: u64 = 64 * 1024;

/// Where the files are.
#[derive(Clone, Debug)]
struct Sources {
    supplies: PathBuf,
    cards: PathBuf,
    routes: PathBuf,
    audio: PathBuf,
    outputs: PathBuf,
}

impl Sources {
    fn system() -> Sources {
        Sources {
            supplies: supplies::POWER_SUPPLY.into(),
            cards: "/kernel/class/net".into(),
            routes: "/processes/net/route".into(),
            audio: AUDIO.into(),
            outputs: "/devices/audio".into(),
        }
    }
}

/// The batteries together.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Battery {
    /// What they hold and do.
    pub charge: Charge,
    /// Seconds until empty or full at the power drawn now.
    pub seconds: Option<u64>,
}

impl Battery {
    /// Whether they take charge.
    #[must_use]
    pub fn charging(&self) -> bool {
        self.charge.state == State::Charging
    }

    /// What it holds and does, such as "82 percent, about 4 hours left".
    #[must_use]
    pub fn words(&self) -> Text {
        Text::from(words::level(&self.charge, self.seconds))
    }
}

/// The network over a cable.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Network {
    /// Whether a cable's link is up.
    pub plugged: bool,
    /// The address others reach the machine by; none until it has one.
    pub address: Option<IpAddr>,
}

impl Network {
    /// Whether the machine is on a network.
    #[must_use]
    pub fn connected(&self) -> bool {
        self.address.is_some()
    }

    /// How the machine is connected, such as "Connected by cable,
    /// 192.168.1.20".
    #[must_use]
    pub fn words(&self) -> Text {
        match (self.address, self.plugged) {
            (Some(address), _) => t!("network-on", address = address.to_string()),
            (None, true) => t!("network-waits"),
            (None, false) => t!("network-off"),
        }
    }
}

/// The sound's volume.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Volume {
    /// 0 to 100.
    pub percent: u8,
    /// Whether the sound is muted.
    pub muted: bool,
}

impl Volume {
    /// How loud it is, such as "Volume 60%".
    #[must_use]
    pub fn words(&self) -> Text {
        if self.muted { t!("volume-muted") } else { t!("volume", percent = self.percent) }
    }
}

/// A card of the network, or a tunnel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Card {
    /// What the kernel calls it.
    pub name: String,
    /// Whether it is a WireGuard tunnel, the only kind there is.
    pub tunnel: bool,
    /// Whether its link is up.
    pub up: bool,
    /// The address others reach the machine by over it.
    pub address: Option<IpAddr>,
}

/// The cards and tunnels of `folder`, the kernel's `/kernel/class/net`, as
/// the kernel numbers them, without the loopback.
#[must_use]
pub fn cards(folder: &Path) -> Vec<Card> {
    let Ok(entries) = fs::read_dir(folder) else { return Vec::new() };
    let mut found: Vec<(u32, Card)> = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let at = entry.path();
            // 772 is the loopback.
            if text(&at, "type") == "772" || name.chars().any(char::is_control) {
                return None;
            }
            let tunnel = text(&at, "link").starts_with("tunnel");
            let up = text(&at, "carrier") == "1";
            let address = address(&at).filter(|_| up);
            Some((text(&at, "ifindex").parse().ok()?, Card { name, tunnel, up, address }))
        })
        .take(CARDS_MOST)
        .collect();
    found.sort_by_key(|(index, _)| *index);
    found.into_iter().map(|(_, card)| card).collect()
}

/// The most processes counted, more than a desktop runs.
const PROCESSES_MOST: usize = 4096;

/// The most characters of a program's name.
const NAME_MOST: usize = 60;

/// What each process, by its number, has cost so far, with its name.
pub type Costs = BTreeMap<u64, (Named, u64)>;

/// The processor time a wake-up counts as, in nanoseconds, as `power usage`
/// counts it (power(8), ADR 1186).
const WAKE_NS: u64 = 100_000;

/// What a program that uses power is called.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Named {
    /// The app's name, or the file name of the program.
    pub name: String,
    /// The folder of its program, where its name alone would not tell it from
    /// another.
    pub folder: Option<String>,
}

/// What the process `process` of `folder` is called: by its app
/// ([`launchers::which`]), and else by the file name of its program.
fn named(apps: &Apps, folder: &Path, process: &processes::Process) -> Named {
    let program = process.program.as_deref().and_then(OsStr::to_str);
    let files = processes::program_files_in(folder, process.number);
    let facts = Facts { name: &process.name, program, files: &files };
    let app = apps.app(&apps.origin(&facts).0);
    let (name, place) = match app {
        Some(app) => (app.name, Some(app.folder)),
        None => {
            // A program that has no launcher and the name of one that has is
            // told from it by where it is.
            let systems = apps.is_systems_name(&process.name);
            let place = program.filter(|_| systems).and_then(|path| Path::new(path).parent());
            (process.name.clone(), place.map(Path::to_path_buf))
        }
    };
    let name = name.chars().filter(|c| !c.is_control()).take(NAME_MOST).collect();
    Named { name, folder: place.map(|place| place.display().to_string()) }
}

/// What the processes in `folder`, the kernel's `/processes`, have cost so
/// far, but for this one, each by the name that `apps` has for it.
#[must_use]
pub fn costs(folder: &Path, apps: &Apps) -> Costs {
    let own = u64::from(std::process::id());
    let numbers = processes::numbers_in(folder).unwrap_or_default();
    numbers
        .into_iter()
        .filter(|&number| number != own)
        .take(PROCESSES_MOST)
        .filter_map(|number| {
            let process = processes::process_in(folder, number).ok()?;
            let wakes = process.voluntary_switches.saturating_mul(WAKE_NS);
            let cost = process.cpu_ns().saturating_add(wakes);
            Some((number, (named(apps, folder, &process), cost)))
        })
        .collect()
}

/// The three programs that cost the most from `before` to `after`, each with
/// its share of what all cost, in percent. A folder is kept where two of one
/// name run.
#[must_use]
pub fn uses(before: &Costs, after: &Costs) -> Vec<(Named, u8)> {
    let mut programs: BTreeMap<&Named, u64> = BTreeMap::new();
    for (number, (named, cost)) in after {
        let was = before.get(number).map_or(0, |(_, cost)| *cost);
        *programs.entry(named).or_default() += cost.saturating_sub(was);
    }
    let all: u64 = programs.values().sum();
    let mut alike: BTreeMap<&str, usize> = BTreeMap::new();
    for named in programs.keys() {
        *alike.entry(&named.name).or_default() += 1;
    }
    let mut programs: Vec<_> = programs.into_iter().collect();
    programs.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
    programs
        .into_iter()
        .take(3)
        .map(|(named, cost)| {
            let share = (cost.saturating_mul(100) + all / 2).checked_div(all).unwrap_or(0);
            let folder = named.folder.clone().filter(|_| alike[named.name.as_str()] > 1);
            let named = Named { name: named.name.clone(), folder };
            (named, u8::try_from(share).unwrap_or(100))
        })
        .filter(|(_, share)| *share > 0)
        .collect()
}

/// The machine's state, each part none where the machine has none.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Machine {
    /// The battery.
    pub battery: Option<Battery>,
    /// The network.
    pub network: Option<Network>,
    /// The volume.
    pub volume: Option<Volume>,
}

impl Machine {
    /// The machine's state as its files have it.
    #[must_use]
    pub fn read() -> Machine {
        Machine::read_from(&Sources::system())
    }

    fn read_from(sources: &Sources) -> Machine {
        let battery = supplies::charge(&sources.supplies)
            .map(|charge| Battery { charge, seconds: charge.seconds_now() });
        Machine { battery, network: network(sources), volume: volume(sources) }
    }
}

/// What the file `name` of `folder` says, or nothing.
fn text(folder: &Path, name: &str) -> String {
    let bytes = store::read(&folder.join(name), FILE_MOST).unwrap_or_default();
    String::from_utf8_lossy(&bytes).trim().to_string()
}

/// The names of the cards with a default route.
fn routed(routes: &Path) -> Vec<String> {
    let table = store::read(routes, FILE_MOST).unwrap_or_default();
    String::from_utf8_lossy(&table)
        .lines()
        .skip(1)
        .filter_map(|line| {
            let fields: Vec<&str> = line.split('\t').map(str::trim).collect();
            // The name, the destination and, eighth, the mask.
            let default = fields.get(1) == Some(&"00000000") && fields.get(7) == Some(&"00000000");
            default.then(|| fields[0].to_string())
        })
        .collect()
}

/// The first address of the card in `folder` that reaches past its own
/// link: an IPv4 one before an IPv6 one.
fn address(folder: &Path) -> Option<IpAddr> {
    let before_prefix = |text: &str| text.split('/').next().map(str::to_string);
    let v4 = text(folder, "ipv4")
        .lines()
        .filter_map(|line| before_prefix(line)?.parse::<Ipv4Addr>().ok())
        .find(|a| !a.is_loopback() && !a.is_link_local() && !a.is_unspecified());
    if let Some(address) = v4 {
        return Some(address.into());
    }
    // `address ADDRESS/PREFIX KIND preferred T valid T [tentative]`.
    text(folder, "ipv6").lines().find_map(|line| {
        let words: Vec<&str> = line.split_whitespace().collect();
        match words[..] {
            ["address", cidr, "stable" | "temporary" | "given", ..]
                if !words.contains(&"tentative") =>
            {
                before_prefix(cidr)?.parse::<Ipv6Addr>().ok().map(IpAddr::from)
            }
            _ => None,
        }
    })
}

/// The network by the card with the default route, else the first with an
/// address, else the first with its link up.
fn network(sources: &Sources) -> Option<Network> {
    let mut cards: Vec<(u32, String)> = fs::read_dir(&sources.cards)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let folder = entry.path();
            // 772 is the loopback, and a tunnel is no cable.
            let cable =
                text(&folder, "type") != "772" && !text(&folder, "link").starts_with("tunnel");
            cable.then_some((text(&folder, "ifindex").parse().ok()?, name))
        })
        .take(CARDS_MOST)
        .collect();
    cards.sort();
    let routed = routed(&sources.routes);
    cards
        .iter()
        .map(|(_, name)| {
            let folder = sources.cards.join(name);
            let plugged = text(&folder, "carrier") == "1";
            let address = address(&folder).filter(|_| plugged);
            let rank = (routed.contains(name) && address.is_some(), address.is_some(), plugged);
            (rank, Network { plugged, address })
        })
        // The first of the best, as the kernel numbers them.
        .rev()
        .max_by_key(|(rank, _)| *rank)
        .map(|(_, network)| network)
}

/// The volume audio.toml(5) keeps, for a machine with a sound output.
fn volume(sources: &Sources) -> Option<Volume> {
    // `default` leads to one of the others. A folder that cannot be listed
    // says nothing, and the file is then the word.
    if let Ok(outputs) = fs::read_dir(&sources.outputs)
        && !outputs.flatten().any(|output| output.file_name() != "default")
    {
        return None;
    }
    let settings = match store::read(&sources.audio, FILE_MOST) {
        Ok(bytes) => Settings::parse(&String::from_utf8_lossy(&bytes)),
        // No file until the volume is first changed.
        Err(why) if why.kind() == std::io::ErrorKind::NotFound => Settings::parse(""),
        Err(_) => return None,
    };
    Some(Volume { percent: settings.volume, muted: settings.muted })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::english;

    fn write(folder: &Path, files: &[(&str, &str)]) {
        fs::create_dir_all(folder).unwrap();
        for (name, value) in files {
            fs::write(folder.join(name), format!("{value}\n")).unwrap();
        }
    }

    fn machine() -> Sources {
        let root = crate::scratch::folder("machine");
        Sources {
            supplies: root.join("supplies"),
            cards: root.join("net"),
            routes: root.join("route"),
            audio: root.join("audio.toml"),
            outputs: root.join("outputs"),
        }
    }

    fn card(sources: &Sources, name: &str, index: &str, carrier: &str, ipv4: &str) {
        let files = [("ifindex", index), ("type", "1"), ("carrier", carrier), ("ipv4", ipv4)];
        write(&sources.cards.join(name), &files);
    }

    #[test]
    fn cards_and_tunnels_are_listed_and_the_three_that_use_the_most() {
        let sources = machine();
        card(&sources, "net0", "2", "1", "192.168.1.20/24");
        card(&sources, "wg0", "3", "1", "10.8.0.2/24");
        write(&sources.cards.join("wg0"), &[("link", "tunnel")]);
        let found = cards(&sources.cards);
        assert_eq!(found.len(), 2);
        assert!(found[1].tunnel && found[1].up && !found[0].tunnel);
        assert_eq!(found[1].address, Some("10.8.0.2".parse().unwrap()));
        let folder = sources.cards.with_file_name("processes");
        let status = |number: u32, name: &str, ns: u64| {
            let text = format!("name: {name}\nuser_ns: {ns}\nvoluntary_switches: 0");
            write(&folder.join(number.to_string()), &[("status", &text)]);
        };
        status(1, "a", 10);
        status(2, "My\\040App", 0);
        let apps = Apps::default();
        let before = costs(&folder, &apps);
        status(1, "a", 20);
        status(2, "My\\040App", 70);
        status(3, "c", 20);
        status(4, "d", 1);
        let used = uses(&before, &costs(&folder, &apps));
        let names: Vec<&str> = used.iter().map(|(named, _)| named.name.as_str()).collect();
        assert_eq!(names, ["My App", "c", "a"]);
    }

    #[test]
    fn two_programs_of_one_name_are_told_apart_by_their_folders() {
        let named = |folder: &str| Named { name: "Notes".into(), folder: Some(folder.into()) };
        let cost = |ns: u64| Costs::from([(1, (named("/a"), ns)), (2, (named("/b"), ns / 2))]);
        let used = uses(&cost(0), &cost(100));
        assert_eq!(used, [(named("/a"), 67), (named("/b"), 33)]);
        let one = Costs::from([(1, (named("/a"), 5))]);
        assert_eq!(uses(&Costs::new(), &one)[0].0.folder, None);
    }

    #[test]
    fn a_machine_with_nothing_says_nothing() {
        let sources = machine();
        write(&sources.outputs, &[]);
        let read = Machine::read_from(&sources);
        assert_eq!(read, Machine::default());
    }

    #[test]
    fn battery_network_and_volume_are_said_in_words() {
        let sources = machine();
        write(
            &sources.supplies.join("BAT0"),
            &[("type", "Battery"), ("status", "Discharging"), ("capacity", "72")],
        );
        card(&sources, "lo", "1", "1", "127.0.0.1/8");
        write(&sources.cards.join("lo"), &[("type", "772")]);
        card(&sources, "net0", "2", "1", "192.168.1.20/24");
        write(&sources.outputs, &[("hda0", "")]);
        write(sources.audio.parent().unwrap(), &[("audio.toml", "volume = 55")]);
        let Machine { battery, network, volume } = Machine::read_from(&sources);
        assert_eq!(english(&battery.unwrap().words()), "On battery, 72%");
        assert_eq!(english(&network.unwrap().words()), "Connected by cable, 192.168.1.20");
        assert_eq!(english(&volume.unwrap().words()), "Volume 55%");
        fs::write(&sources.audio, "muted = true\n").unwrap();
        assert_eq!(english(&Machine::read_from(&sources).volume.unwrap().words()), "Sound muted");
    }

    #[test]
    fn the_card_with_the_default_route_counts_and_a_pulled_cable_has_no_address() {
        let sources = machine();
        card(&sources, "br0", "2", "1", "10.1.0.1/24");
        card(&sources, "net0", "3", "1", "192.168.1.20/24");
        fs::write(
            &sources.routes,
            "Iface\tDestination\tGateway\tFlags\tRefCnt\tUse\tMetric\tMask\n\
             net0\t00000000\t0101A8C0\t0003\t0\t0\t0\t00000000\n",
        )
        .unwrap();
        let network = |s: &Sources| Machine::read_from(s).network.unwrap();
        assert_eq!(network(&sources).address, Some("192.168.1.20".parse().unwrap()));
        card(&sources, "net0", "3", "0", "192.168.1.20/24");
        fs::write(sources.cards.join("br0/carrier"), "0\n").unwrap();
        assert_eq!(network(&sources), Network { plugged: false, address: None });
        assert_eq!(english(&network(&sources).words()), "Not connected");
        card(&sources, "net0", "3", "1", "169.254.7.7/16");
        assert_eq!(english(&network(&sources).words()), "Cable plugged in, no address yet");
        write(
            &sources.cards.join("net0"),
            &[(
                "ipv6",
                "address fe80::1/64 link-local preferred forever valid forever\n\
                        address 2001:db8::5/64 stable preferred 10 valid 20",
            )],
        );
        assert_eq!(network(&sources).address, Some("2001:db8::5".parse().unwrap()));
    }
}
