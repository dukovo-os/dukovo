// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! bmc(8): what the machine's baseboard management controller says, over
//! the kernel's IPMI interface at `/devices/ipmi0`: its sensors, its event
//! log, its inventory, its network settings, its clock and watchdog, the
//! chassis power and what the next start boots from, the power the machine
//! draws and its cap, its accounts, and the identify light, which it also
//! changes. An account's password is read from the standard input or
//! typed at the terminal, never given as an argument (ADR 0561).
//!
//! The commands are in the `ipmi` module; `views` holds the text and the
//! JSON of each answer, and `waits` the two commands that wait for
//! something: the BMC's answer after its reset, and a ping to its new
//! address. A blink longer than the 255 seconds IPMI counts is kept by
//! metricsd, through the file `/system/live/metrics/identify-until`
//! (`metricsd/bmc.rs`). Where to look when it misbehaves: `bmc --json`
//! shows what the BMC says of itself, and the kernel's log has the line
//! that says which interface it found ("IPMI: BMC ...").

mod views;
mod waits;

pub(crate) use views::{EventView, SensorView};

use std::ffi::OsString;
use std::fs;
use std::io::{self, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use sysapi::signal::{self, Caught};

use crate::args::{Arg, Args};
use crate::ipmi::{self, BootDevice, Identify, Limit, PowerLimit, Privilege, Transport};
use crate::ping::{self, Echo};
use crate::prompt;
use crate::util::{Fail, fail, usage};
use views::{
    AssetTagView, BootView, ClockView, EventList, FruView, IdentifyView, LanView, PowerView,
    Report, ResetView, SensorList, StatusView, Summary, UsersView, WatchdogView,
};

const USAGE: &str = "usage: bmc [--json]\n       bmc sensors [--json]\n       bmc events \
                     [--clear [--keep FILE]] [--json]\n       bmc fru [--json]\n       bmc \
                     identify [SECONDS | on | off] [--json]\n       bmc status [--json]\n       \
                     bmc boot [--json]\n       bmc boot next none|network|disk|setup|cd \
                     [--json]\n       bmc clock [--json]\n       bmc clock set [--json]\n       \
                     bmc watchdog [--json]\n       bmc reset [--json]\n       bmc power \
                     [--json]\n       bmc power cap WATTS|off [--json]\n       bmc asset-tag \
                     [TEXT | --none] [--json]\n       bmc lan [--json]\n       bmc lan set \
                     address ADDRESS/PREFIX [gateway GATEWAY] [--check] [--json]\n       bmc lan \
                     set dhcp [--check] [--json]\n       bmc users [--json]\n       bmc users add \
                     NAME --may administer|operate|look [--json]\n       bmc users password NAME \
                     [--json]\n       bmc users on|off NAME [--json]\n       bmc users may NAME \
                     administer|operate|look [--json]";

/// The most times `events --clear` reads a log that gains entries while it
/// is read.
const CLEAR_READS: usize = 5;

/// Seconds the identify light is on when none are given, as the
/// specification's default.
const IDENTIFY_DEFAULT: u16 = 15;

/// The most seconds IPMI's identify interval byte holds.
const IDENTIFY_INTERVAL_MAX: u16 = 255;

/// The longest blink bmc takes, in seconds.
const IDENTIFY_MAX: u16 = 3600;

/// Where a blink longer than the interval byte holds writes its end, for
/// metricsd to keep the light on until then.
const IDENTIFY_UNTIL: &str = "/system/live/metrics/identify-until";

/// How long the BMC is given to answer after its reset.
const RESET_WAIT: Duration = Duration::from_secs(60);

/// How long a new address is pinged for.
const CHECK_WAIT: Duration = Duration::from_secs(120);

/// Set by a signal that asks a change of the BMC's address to stop.
static STOP: Caught = Caught::new();

/// The BMC's identify light, as a person asks for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Blink {
    /// On for this many seconds, 1 to 3600.
    Seconds(u16),
    On,
    Off,
}

/// What `bmc power cap` does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cap {
    Watts(u16),
    Off,
}

/// What `bmc asset-tag` does.
#[derive(Debug, PartialEq, Eq)]
enum AssetTag {
    Show,
    Set(String),
    Clear,
}

/// What to do.
#[derive(Debug, PartialEq, Eq)]
enum Command {
    Summary,
    Sensors,
    Events { clear: bool, keep: Option<PathBuf> },
    Fru,
    Identify(Blink),
    Status,
    Boot,
    BootNext(BootDevice),
    Clock,
    ClockSet,
    Watchdog,
    Reset,
    Power,
    PowerCap(Cap),
    AssetTag(AssetTag),
    Lan,
    LanStatic { address: Ipv4Addr, mask: Ipv4Addr, gateway: Option<Ipv4Addr>, check: bool },
    LanDhcp { check: bool },
    Users,
    UserAdd { name: String, may: Privilege },
    UserPassword { name: String },
    UserOn { name: String },
    UserOff { name: String },
    UserMay { name: String, may: Privilege },
}

/// The command line.
#[derive(Debug, PartialEq, Eq)]
struct Options {
    command: Command,
    json: bool,
}

/// What a command reaches beyond the BMC: this machine's clock and
/// files and its network, and the waits.
struct World {
    /// Says a line while a command waits.
    progress: Box<dyn FnMut(&str)>,
    /// The seconds since 1970, now.
    clock: Box<dyn Fn() -> i64>,
    /// Where the end of a long blink is written.
    identify_until: PathBuf,
    /// Whether the address answers a ping.
    ping: Box<dyn FnMut(Ipv4Addr) -> bool>,
    /// The pause between two looks while a command waits.
    pause: Duration,
    /// How long after a reset the BMC is left alone.
    settle: Duration,
    /// How long the BMC is given to answer again after its reset.
    reset_wait: Duration,
    /// How long a new address is pinged for.
    check_wait: Duration,
    /// Whether a signal has asked the command to stop.
    stopped: Box<dyn Fn() -> bool>,
    /// The new password of the account it names.
    password: Box<AskPassword>,
}

/// What gives the new password of the account it is told the name of.
type AskPassword = dyn FnMut(&str) -> Result<Vec<u8>, ipmi::Error>;

impl World {
    /// This machine. The lines said while waiting go to standard output,
    /// or to standard error when the answer is JSON, which owns the
    /// output.
    fn system(json: bool) -> World {
        // A line that cannot be written, as to a terminal that went away,
        // must not end a command that has settings to put back.
        let progress: Box<dyn FnMut(&str)> = if json {
            Box::new(|line| {
                let _ = writeln!(io::stderr(), "{line}");
            })
        } else {
            Box::new(|line| {
                let _ = writeln!(io::stdout(), "{line}");
            })
        };
        World {
            progress,
            clock: Box::new(machine_seconds),
            identify_until: PathBuf::from(IDENTIFY_UNTIL),
            ping: Box::new(|address| {
                let to = SocketAddr::new(IpAddr::V4(address), 0);
                matches!(ping::echo(to, 56, Duration::from_secs(2)), Ok(Echo::Answered(_)))
            }),
            pause: Duration::from_secs(1),
            settle: Duration::from_secs(5),
            reset_wait: RESET_WAIT,
            check_wait: CHECK_WAIT,
            stopped: Box::new(|| STOP.is_set()),
            password: Box::new(new_password),
        }
    }

    fn say(&mut self, line: &str) {
        (self.progress)(line);
    }
}

/// The new password of the account `name`: typed twice at the terminal,
/// not shown, or the standard input's one line.
fn new_password(name: &str) -> Result<Vec<u8>, ipmi::Error> {
    let typed = |question: &str| match prompt::ask(question, false) {
        Ok(prompt::Answer::Line(line)) => Ok(line),
        Ok(prompt::Answer::Stopped) => Err(ipmi::Error::Refused("stopped; nothing changed".into())),
        Err(error) => Err(ipmi::Error::Transport(error)),
    };
    if !prompt::interactive() {
        return read_password();
    }
    let mut first = typed(&format!("New password of {name} on the BMC: "))?;
    let mut again = typed("Again: ")?;
    let same = first == again;
    accounts::wipe(&mut again);
    if !same {
        accounts::wipe(&mut first);
        return Err(ipmi::Error::Refused("the two passwords differ; nothing changed".into()));
    }
    Ok(first)
}

/// The password on the standard input: one line, without its newline.
fn read_password() -> Result<Vec<u8>, ipmi::Error> {
    use std::io::Read;
    let mut password = Vec::new();
    // Past the most and its newline, to tell a password too long.
    let limit = ipmi::USER_PASSWORD_MAX as u64 + 2;
    if let Err(error) = io::stdin().lock().take(limit).read_to_end(&mut password) {
        accounts::wipe(&mut password);
        return Err(ipmi::Error::Transport(error));
    }
    if password.ends_with(b"\n") {
        password.pop();
    }
    Ok(password)
}

/// The seconds since 1970 on this machine's clock.
fn machine_seconds() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// bmc(8).
pub fn main(args: &mut Args) -> Result<i32, Fail> {
    let options = parse(args)?;
    let mut device = open(&options.command)?;
    if matches!(options.command, Command::LanStatic { .. } | Command::LanDhcp { .. }) {
        // A change of the BMC's address that a signal stops is undone, not
        // left as far as it got.
        for number in [libc::SIGHUP, libc::SIGINT, libc::SIGQUIT, libc::SIGTERM] {
            signal::catch(number, &STOP, libc::SA_RESTART)
                .map_err(|error| fail(format!("cannot catch signals: {error}")))?;
        }
    }
    let report = run(&mut device, &options.command, &mut World::system(options.json))?;
    if options.json {
        println!("{}", report.json()?);
    } else {
        print!("{}", report.text());
    }
    Ok(report.exit_code())
}

/// Opens the BMC's interface, or says why the machine has none for this
/// program.
fn open(command: &Command) -> Result<ipmi::Device, Fail> {
    ipmi::Device::open().map_err(|error| open_failure(&error, command))
}

fn open_failure(error: &std::io::Error, command: &Command) -> Fail {
    match error.kind() {
        std::io::ErrorKind::NotFound => {
            fail("this machine has no BMC that Dukovo reaches".to_string())
        }
        std::io::ErrorKind::PermissionDenied => {
            fail(format!("the BMC is for an administrator: run elevate bmc {}", command.word()))
        }
        _ => fail(format!("cannot open /devices/ipmi0: {}", crate::util::strip_os_error(error))),
    }
}

impl Command {
    /// The words of the command, for the advice to run it elevated.
    fn word(&self) -> &'static str {
        match self {
            Command::Summary => "",
            Command::Sensors => "sensors",
            Command::Events { clear: true, .. } => "events --clear",
            Command::Events { clear: false, .. } => "events",
            Command::Fru => "fru",
            Command::Identify(_) => "identify",
            Command::Status => "status",
            Command::Boot => "boot",
            Command::BootNext(_) => "boot next",
            Command::Clock => "clock",
            Command::ClockSet => "clock set",
            Command::Watchdog => "watchdog",
            Command::Reset => "reset",
            Command::Power => "power",
            Command::PowerCap(_) => "power cap",
            Command::AssetTag(_) => "asset-tag",
            Command::Lan => "lan",
            Command::LanStatic { .. } | Command::LanDhcp { .. } => "lan set",
            Command::Users => "users",
            Command::UserAdd { .. } => "users add",
            Command::UserPassword { .. } => "users password",
            Command::UserOn { .. } => "users on",
            Command::UserOff { .. } => "users off",
            Command::UserMay { .. } => "users may",
        }
    }
}

/// The options of the command line, besides its words.
#[derive(Default)]
struct Flags {
    json: bool,
    clear: bool,
    keep: Option<PathBuf>,
    check: bool,
    none: bool,
    may: Option<String>,
}

fn parse(args: &mut Args) -> Result<Options, Fail> {
    let mut flags = Flags::default();
    let mut words: Vec<String> = Vec::new();
    while let Some(arg) = args.next()? {
        match arg {
            Arg::Long(name) if name == "json" => flags.json = true,
            Arg::Long(name) if name == "clear" => flags.clear = true,
            Arg::Long(name) if name == "keep" => flags.keep = Some(PathBuf::from(args.value()?)),
            Arg::Long(name) if name == "check" => flags.check = true,
            Arg::Long(name) if name == "none" => flags.none = true,
            Arg::Long(name) if name == "may" => flags.may = Some(text(args.value()?)?),
            Arg::Operand(word) => words.push(text(word)?),
            other => return Err(args.unknown(&other)),
        }
    }
    let mut words = words.into_iter();
    let name = words.next();
    let rest: Vec<String> = words.collect();
    refuse_misplaced(&flags, name.as_deref(), &rest)?;
    let command = match name.as_deref() {
        None => no_words(&rest, Command::Summary)?,
        Some("sensors") => no_words(&rest, Command::Sensors)?,
        Some("events") => {
            no_words(&rest, Command::Events { clear: flags.clear, keep: flags.keep })?
        }
        Some("fru") => no_words(&rest, Command::Fru)?,
        Some("identify") => identify_command(&rest)?,
        Some("status") => no_words(&rest, Command::Status)?,
        Some("boot") => boot_command(&rest)?,
        Some("clock") => clock_command(&rest)?,
        Some("watchdog") => no_words(&rest, Command::Watchdog)?,
        Some("reset") => no_words(&rest, Command::Reset)?,
        Some("power") => power_command(&rest)?,
        Some("asset-tag") => asset_tag_command(&rest, flags.none)?,
        Some("lan") => lan_command(&rest, flags.check)?,
        Some("users") => users_command(&rest, flags.may.as_deref())?,
        Some(other) => {
            return Err(usage(format!("no command named {other}\n{USAGE}")));
        }
    };
    Ok(Options { command, json: flags.json })
}

/// Refuses an option the command does not take.
fn refuse_misplaced(flags: &Flags, name: Option<&str>, rest: &[String]) -> Result<(), Fail> {
    if flags.clear && name != Some("events") {
        return Err(usage("--clear is for bmc events".into()));
    }
    if flags.keep.is_some() && !flags.clear {
        return Err(usage("--keep is for bmc events --clear".into()));
    }
    if flags.check && !(name == Some("lan") && rest.first().map(String::as_str) == Some("set")) {
        return Err(usage("--check is for bmc lan set".into()));
    }
    if flags.none && name != Some("asset-tag") {
        return Err(usage("--none is for bmc asset-tag".into()));
    }
    if flags.may.is_some()
        && !(name == Some("users") && rest.first().map(String::as_str) == Some("add"))
    {
        return Err(usage("--may is for bmc users add".into()));
    }
    Ok(())
}

fn text(word: OsString) -> Result<String, Fail> {
    word.into_string().map_err(|word| usage(format!("'{}' is not UTF-8", word.to_string_lossy())))
}

/// `command`, for a command that takes no operands.
fn no_words(rest: &[String], command: Command) -> Result<Command, Fail> {
    match rest.first() {
        None => Ok(command),
        Some(extra) => Err(usage(format!("unexpected argument '{extra}'"))),
    }
}

fn identify_command(rest: &[String]) -> Result<Command, Fail> {
    let what = match rest {
        [] => Blink::Seconds(IDENTIFY_DEFAULT),
        [word] if word == "on" => Blink::On,
        [word] if word == "off" => Blink::Off,
        [word] => match word.parse::<u16>() {
            Ok(seconds @ 1..=IDENTIFY_MAX) => Blink::Seconds(seconds),
            _ => {
                return Err(usage(format!(
                    "'{word}' is not a number of seconds from 1 to {IDENTIFY_MAX}, on or off"
                )));
            }
        },
        [_, extra, ..] => return Err(usage(format!("unexpected argument '{extra}'"))),
    };
    Ok(Command::Identify(what))
}

fn boot_command(rest: &[String]) -> Result<Command, Fail> {
    let words: Vec<&str> = rest.iter().map(String::as_str).collect();
    let device = match words[..] {
        [] => return Ok(Command::Boot),
        ["next", "none"] => BootDevice::None,
        ["next", "network"] => BootDevice::Network,
        ["next", "disk"] => BootDevice::Disk,
        ["next", "setup"] => BootDevice::Setup,
        ["next", "cd"] => BootDevice::Cd,
        _ => {
            return Err(usage(format!(
                "bmc boot next takes none, network, disk, setup or cd\n{USAGE}"
            )));
        }
    };
    Ok(Command::BootNext(device))
}

fn clock_command(rest: &[String]) -> Result<Command, Fail> {
    let words: Vec<&str> = rest.iter().map(String::as_str).collect();
    match words[..] {
        [] => Ok(Command::Clock),
        ["set"] => Ok(Command::ClockSet),
        _ => Err(usage(format!("bmc clock takes nothing or set\n{USAGE}"))),
    }
}

fn power_command(rest: &[String]) -> Result<Command, Fail> {
    let words: Vec<&str> = rest.iter().map(String::as_str).collect();
    match words[..] {
        [] => Ok(Command::Power),
        ["cap", "off"] => Ok(Command::PowerCap(Cap::Off)),
        ["cap", watts] => match watts.parse::<u16>() {
            Ok(watts @ 1..) => Ok(Command::PowerCap(Cap::Watts(watts))),
            _ => Err(usage(format!("'{watts}' is not a number of watts from 1 to 65535, or off"))),
        },
        _ => Err(usage(format!("bmc power takes nothing or cap WATTS|off\n{USAGE}"))),
    }
}

fn asset_tag_command(rest: &[String], none: bool) -> Result<Command, Fail> {
    let tag = match (rest, none) {
        ([], false) => AssetTag::Show,
        ([], true) => AssetTag::Clear,
        ([_], true) => return Err(usage("--none takes no text".into())),
        ([tag], false) => {
            let printable = tag.bytes().all(|byte| (0x20..=0x7E).contains(&byte));
            if tag.is_empty() || tag.len() > ipmi::ASSET_TAG_MAX || !printable {
                return Err(usage(format!(
                    "an asset tag is 1 to {} printable ASCII characters; --none clears it",
                    ipmi::ASSET_TAG_MAX
                )));
            }
            AssetTag::Set(tag.clone())
        }
        ([_, extra, ..], _) => return Err(usage(format!("unexpected argument '{extra}'"))),
    };
    Ok(Command::AssetTag(tag))
}

fn users_command(rest: &[String], may: Option<&str>) -> Result<Command, Fail> {
    let words: Vec<&str> = rest.iter().map(String::as_str).collect();
    let level = |word: &str| {
        Privilege::named(word).ok_or_else(|| {
            usage(format!("an account may administer, operate or look, not '{word}'"))
        })
    };
    let named = |name: &str| {
        ipmi::check_user_name(name).map(|()| name.to_string()).map_err(|why| usage(why.to_string()))
    };
    match words[..] {
        [] => Ok(Command::Users),
        ["add", name] => {
            let may = may.ok_or_else(|| usage(format!("bmc users add needs --may\n{USAGE}")))?;
            Ok(Command::UserAdd { name: named(name)?, may: level(may)? })
        }
        ["password", name] => Ok(Command::UserPassword { name: named(name)? }),
        ["on", name] => Ok(Command::UserOn { name: named(name)? }),
        ["off", name] => Ok(Command::UserOff { name: named(name)? }),
        ["may", name, may] => Ok(Command::UserMay { name: named(name)?, may: level(may)? }),
        _ => Err(usage(format!("bmc users takes nothing, add, password, on, off or may\n{USAGE}"))),
    }
}

fn lan_command(rest: &[String], check: bool) -> Result<Command, Fail> {
    let words: Vec<&str> = rest.iter().map(String::as_str).collect();
    match words[..] {
        [] => Ok(Command::Lan),
        ["set", "dhcp"] => Ok(Command::LanDhcp { check }),
        ["set", "address", cidr] => static_command(cidr, None, check),
        ["set", "address", cidr, "gateway", gateway] => {
            let gateway = gateway
                .parse::<Ipv4Addr>()
                .map_err(|_| usage(format!("'{gateway}' is not an IPv4 address")))?;
            static_command(cidr, Some(gateway), check)
        }
        _ => Err(usage(format!("bmc lan set takes address ADDRESS/PREFIX or dhcp\n{USAGE}"))),
    }
}

/// `set address A/PREFIX` as a command.
fn static_command(cidr: &str, gateway: Option<Ipv4Addr>, check: bool) -> Result<Command, Fail> {
    let bad =
        || usage(format!("'{cidr}' is not an IPv4 address and prefix length, as 10.0.0.5/24"));
    let (address, prefix) = cidr.split_once('/').ok_or_else(bad)?;
    let address: Ipv4Addr = address.parse().map_err(|_| bad())?;
    let prefix: u32 = prefix.parse().map_err(|_| bad())?;
    if !(1..=32).contains(&prefix) || address.is_unspecified() || address.is_multicast() {
        return Err(bad());
    }
    let mask = Ipv4Addr::from(u32::MAX << (32 - prefix));
    Ok(Command::LanStatic { address, mask, gateway, check })
}

/// Runs `command` on the BMC `link` talks to.
fn run(link: &mut dyn Transport, command: &Command, world: &mut World) -> Result<Report, Fail> {
    run_ipmi(link, command, world).map_err(|error| fail(error.to_string()))
}

fn run_ipmi(
    link: &mut dyn Transport,
    command: &Command,
    world: &mut World,
) -> Result<Report, ipmi::Error> {
    Ok(match command {
        Command::Summary => summary(link, world)?,
        Command::Sensors => Report::Sensors(sensor_list(link)?),
        Command::Events { clear, keep } => Report::Events(events(link, *clear, keep.as_deref())?),
        Command::Fru => Report::Fru(Box::new(FruView::new(ipmi::read_fru(link, 0)?))),
        Command::Identify(what) => blink(link, *what, world)?,
        Command::Status => Report::Status(StatusView::new(&ipmi::chassis_status(link)?)),
        Command::Boot => Report::Boot(BootView::new(ipmi::read_boot(link)?)),
        Command::BootNext(device) => {
            ipmi::set_boot_next(link, *device)?;
            Report::Boot(BootView::new(ipmi::read_boot(link)?))
        }
        Command::Clock => Report::Clock(clock(link, world)?),
        Command::ClockSet => {
            let now = u32::try_from((world.clock)()).map_err(|_| {
                ipmi::Error::Refused("this machine's clock is outside what the BMC can hold".into())
            })?;
            ipmi::set_log_time(link, now)?;
            Report::Clock(clock(link, world)?)
        }
        Command::Watchdog => {
            let timer = ipmi::watchdog(link).map_err(without_watchdog)?;
            Report::Watchdog(WatchdogView::new(&timer))
        }
        Command::Reset => {
            Report::Reset(ResetView { answered_after_seconds: waits::reset_and_wait(link, world)? })
        }
        Command::Power => Report::Power(power(link)?),
        Command::PowerCap(cap) => {
            set_cap(link, *cap)?;
            Report::Power(power(link)?)
        }
        Command::AssetTag(tag) => Report::AssetTag(asset_tag(link, tag)?),
        Command::Lan => Report::Lan(LanView::new(&read_first_lan(link)?)),
        Command::LanStatic { address, mask, gateway, check } => {
            let channel = lan_channel(link)?;
            let old = ipmi::read_lan(link, channel)?;
            waits::refuse_taken(*address, &old, world)?;
            let change = |link: &mut dyn Transport| {
                ipmi::set_static(link, channel, *address, *mask, *gateway)
            };
            let expected = check.then_some(Some(*address));
            Report::LanChange(waits::change_lan(link, &old, expected, change, world)?)
        }
        Command::LanDhcp { check } => {
            let channel = lan_channel(link)?;
            let old = ipmi::read_lan(link, channel)?;
            let change = |link: &mut dyn Transport| ipmi::set_dhcp(link, channel);
            let expected = check.then_some(None);
            Report::LanChange(waits::change_lan(link, &old, expected, change, world)?)
        }
        Command::Users => users(link)?,
        Command::UserAdd { name, may } => {
            let channel = lan_channel(link)?;
            with_password(name, world, |password| {
                ipmi::add_user(link, channel, name, *may, password).map(|_| ())
            })?;
            users(link)?
        }
        Command::UserPassword { name } => {
            let channel = lan_channel(link)?;
            let id = ipmi::find_user(link, channel, name)?;
            with_password(name, world, |password| ipmi::set_user_password(link, id, password))?;
            users(link)?
        }
        Command::UserOn { name } | Command::UserOff { name } => {
            let channel = lan_channel(link)?;
            let id = ipmi::find_user(link, channel, name)?;
            ipmi::enable_user(link, id, matches!(command, Command::UserOn { .. }))?;
            users(link)?
        }
        Command::UserMay { name, may } => {
            let channel = lan_channel(link)?;
            let id = ipmi::find_user(link, channel, name)?;
            ipmi::set_user_privilege(link, channel, id, *may)?;
            users(link)?
        }
    })
}

/// Does `change` with the new password of the account `name`, checked
/// before anything is sent, and wipes it after.
fn with_password(
    name: &str,
    world: &mut World,
    change: impl FnOnce(&[u8]) -> Result<(), ipmi::Error>,
) -> Result<(), ipmi::Error> {
    let mut password = (world.password)(name)?;
    let done = ipmi::check_user_password(&password).and_then(|()| change(&password));
    accounts::wipe(&mut password);
    done
}

/// The accounts of the network channel, with whether the maker's account
/// still has the maker's password: one test, which changes nothing.
fn users(link: &mut dyn Transport) -> Result<Report, ipmi::Error> {
    let channel = lan_channel(link)?;
    let users = ipmi::users(link, channel)?;
    let maker = ipmi::device_id(link)?.manufacturer;
    let factory = match ipmi::factory_account(maker) {
        Some((name, password)) => match users.iter().find(|user| user.name == name) {
            Some(user) => {
                Some((user.id, ipmi::test_user_password(link, user.id, password.as_bytes())?))
            }
            None => None,
        },
        None => None,
    };
    Ok(Report::Users(UsersView::new(channel, &users, factory)))
}

/// The accounts that are on and still have the factory password.
///
/// # Errors
///
/// If the BMC does not answer.
pub(crate) fn factory_password_accounts(
    link: &mut dyn Transport,
) -> Result<Vec<String>, ipmi::Error> {
    let Report::Users(view) = users(link)? else { return Ok(Vec::new()) };
    Ok(view.still_factory())
}

/// The summary: the BMC, and its clock and watchdog when it has them.
fn summary(link: &mut dyn Transport, world: &mut World) -> Result<Report, ipmi::Error> {
    let id = ipmi::device_id(link)?;
    let guid = ipmi::system_guid(link)?;
    let lan = match ipmi::find_lan_channel(link)? {
        Some(channel) => Some(ipmi::read_lan(link, channel)?),
        None => None,
    };
    let machine = (world.clock)();
    let clock = lacking(ipmi::log_time(link))?.map(|bmc| ClockView::new(bmc, machine));
    let watchdog = lacking(ipmi::watchdog(link))?.map(|timer| WatchdogView::new(&timer));
    Ok(Report::Summary(Box::new(Summary::new(&id, guid, lan.as_ref(), clock, watchdog))))
}

/// `None` for what the BMC refuses: a command it lacks is not a failure
/// of the summary.
fn lacking<T>(result: ipmi::Result<T>) -> Result<Option<T>, ipmi::Error> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(ipmi::Error::Completion(_)) => Ok(None),
        Err(error) => Err(error),
    }
}

/// The failure of Get Watchdog Timer, with the words for a BMC that has
/// no watchdog.
fn without_watchdog(error: ipmi::Error) -> ipmi::Error {
    match error {
        ipmi::Error::Completion(0xC1) => {
            ipmi::Error::Refused("this BMC has no watchdog timer".into())
        }
        other => other,
    }
}

fn clock(link: &mut dyn Transport, world: &mut World) -> Result<ClockView, ipmi::Error> {
    let bmc = ipmi::log_time(link)?;
    Ok(ClockView::new(bmc, (world.clock)()))
}

fn lan_channel(link: &mut dyn Transport) -> Result<u8, ipmi::Error> {
    ipmi::find_lan_channel(link)?
        .ok_or_else(|| ipmi::Error::Refused("this BMC has no LAN channel".into()))
}

fn read_first_lan(link: &mut dyn Transport) -> Result<ipmi::Lan, ipmi::Error> {
    let channel = lan_channel(link)?;
    ipmi::read_lan(link, channel)
}

fn sensor_list(link: &mut dyn Transport) -> Result<SensorList, ipmi::Error> {
    let mut views = Vec::new();
    for sensor in ipmi::sensors(link)? {
        let reading =
            if sensor.readable_here() { Some(ipmi::read_sensor(link, &sensor)?) } else { None };
        views.push(SensorView::new(link, &sensor, reading.as_ref())?);
    }
    Ok(SensorList { sensors: views })
}

/// The log, with the sensors' names from the repository when it can be
/// read; a BMC with no repository still has its log.
fn event_list(link: &mut dyn Transport) -> Result<EventList, ipmi::Error> {
    let entries = ipmi::read_log(link)?;
    let sensors = ipmi::sensors(link).unwrap_or_default();
    let mut events = Vec::new();
    for entry in &entries {
        events.push(EventView::new(link, entry, &sensors)?);
    }
    Ok(EventList { events, cleared: false })
}

/// The log, and with `clear` the log erased after it was read and, when
/// `keep` names a file, written there first: the log is not erased
/// when the copy cannot be kept.
fn events(
    link: &mut dyn Transport,
    clear: bool,
    keep: Option<&Path>,
) -> Result<EventList, ipmi::Error> {
    if !clear {
        return event_list(link);
    }
    // A long log takes seconds to read, and Clear SEL erases whatever the
    // BMC added meanwhile, so the log is read again when it moved.
    for _ in 0..CLEAR_READS {
        let before = ipmi::log_info(link)?;
        let mut list = event_list(link)?;
        if let Some(file) = keep {
            let line = crate::json::line(&list).map_err(|why| ipmi::Error::Refused(why.message))?;
            keep_copy(file, &line).map_err(|error| {
                ipmi::Error::Refused(format!(
                    "cannot keep a copy of the event log in {}: {}; the log is not cleared",
                    file.display(),
                    crate::util::strip_os_error(&error)
                ))
            })?;
        }
        let after = ipmi::log_info(link)?;
        if (after.entries, after.added) == (before.entries, before.added) {
            ipmi::clear_log(link)?;
            list.cleared = true;
            return Ok(list);
        }
    }
    Err(ipmi::Error::Refused(
        "the BMC keeps adding to the event log, which is not cleared; try again later".into(),
    ))
}

/// Writes `line` and a newline to `file`, readable by its owner only: it
/// is written beside it and renamed, so that a copy that is there is whole.
fn keep_copy(file: &Path, line: &str) -> io::Result<()> {
    if let Some(folder) = file.parent().filter(|folder| !folder.as_os_str().is_empty()) {
        fs::create_dir_all(folder)?;
    }
    let mut partial = file.as_os_str().to_owned();
    partial.push(".partial");
    let partial = PathBuf::from(partial);
    // A file left by an earlier try keeps the mode it had.
    match fs::remove_file(&partial) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    let mut out = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&partial)?;
    out.write_all(line.as_bytes())?;
    out.write_all(b"\n")?;
    out.sync_all()?;
    drop(out);
    fs::rename(&partial, file)
}

/// Lights or puts out the identify light. A blink longer than the 255
/// seconds the BMC counts is a light forced on, and the end of it is
/// written for metricsd, which sends the BMC the seconds that are left
/// until then.
fn blink(link: &mut dyn Transport, what: Blink, world: &mut World) -> Result<Report, ipmi::Error> {
    let mut until = None;
    match what {
        Blink::Seconds(seconds) if seconds > IDENTIFY_INTERVAL_MAX => {
            let end = (world.clock)() + i64::from(seconds);
            write_until(&world.identify_until, end)?;
            until = Some(end);
            if let Err(error) = ipmi::identify(link, Identify::ForceOn) {
                // The light did not go on, so nothing is to keep it.
                let _ = fs::remove_file(&world.identify_until);
                return Err(error);
            }
        }
        Blink::Seconds(seconds) => {
            remove_until(&world.identify_until)?;
            let seconds = u8::try_from(seconds).unwrap_or(u8::MAX);
            ipmi::identify(link, Identify::Seconds(seconds))?;
        }
        Blink::On => {
            remove_until(&world.identify_until)?;
            ipmi::identify(link, Identify::ForceOn)?;
        }
        Blink::Off => {
            remove_until(&world.identify_until)?;
            ipmi::identify(link, Identify::Off)?;
        }
    }
    Ok(Report::Identify(IdentifyView::new(what, until)))
}

fn write_until(file: &Path, end: i64) -> Result<(), ipmi::Error> {
    let text = format!("{}\n", crate::json::time(end));
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder).map_err(|error| until_failure(file, &error))?;
    }
    crate::util::replace_whole(file, &text, 0o644).map_err(|error| until_failure(file, &error))
}

/// Takes the end of an earlier long blink away, so that metricsd does not
/// light the light again.
fn remove_until(file: &Path) -> Result<(), ipmi::Error> {
    match fs::remove_file(file) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(until_failure(file, &error)),
        _ => Ok(()),
    }
}

fn until_failure(file: &Path, error: &io::Error) -> ipmi::Error {
    ipmi::Error::Refused(format!(
        "cannot write the end of the blink to {}: {}",
        file.display(),
        crate::util::strip_os_error(error)
    ))
}

/// The power the machine draws and its cap, from DCMI. A BMC without
/// DCMI power management gives a view with nothing in it.
fn power(link: &mut dyn Transport) -> Result<PowerView, ipmi::Error> {
    let manages = ipmi::dcmi_capabilities(link)?.is_some_and(|found| found.power_management);
    if !manages {
        return Ok(PowerView::new(None, None));
    }
    let reading = ipmi::power_reading(link)?;
    let limit = ipmi::power_limit(link)?;
    Ok(PowerView::new(reading.as_ref(), limit.as_ref()))
}

/// Sets the cap, keeping the action and times of a limit the BMC has, and
/// activates it; or deactivates it.
fn set_cap(link: &mut dyn Transport, cap: Cap) -> Result<(), ipmi::Error> {
    let manages = ipmi::dcmi_capabilities(link)?.is_some_and(|found| found.power_management);
    if !manages {
        return Err(ipmi::Error::Refused("this BMC has no DCMI power management".into()));
    }
    match cap {
        Cap::Off => ipmi::activate_power_limit(link, false),
        Cap::Watts(watts) => {
            let limit = match ipmi::power_limit(link)? {
                Some(Limit::Set(old)) => PowerLimit { watts, ..old },
                _ => PowerLimit::watts(watts),
            };
            ipmi::set_power_limit(link, &limit)?;
            ipmi::activate_power_limit(link, true)
        }
    }
}

fn asset_tag(link: &mut dyn Transport, what: &AssetTag) -> Result<AssetTagView, ipmi::Error> {
    let without_dcmi = |error| match error {
        ipmi::Error::Completion(0xC1) => {
            ipmi::Error::Refused("this BMC has no DCMI, so no asset tag".into())
        }
        other => other,
    };
    match what {
        AssetTag::Show => {}
        AssetTag::Set(tag) => ipmi::set_asset_tag(link, tag).map_err(without_dcmi)?,
        AssetTag::Clear => ipmi::set_asset_tag(link, "").map_err(without_dcmi)?,
    }
    let tag = ipmi::asset_tag(link)?
        .ok_or_else(|| ipmi::Error::Refused("this BMC has no DCMI, so no asset tag".into()))?;
    Ok(AssetTagView::new(tag))
}

#[cfg(test)]
mod tests;
