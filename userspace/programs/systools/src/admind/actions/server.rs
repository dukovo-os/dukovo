// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Server page's actions (ADR 0666): the server as the person sees it,
//! its firmware, the BMC's own settings, accounts, inventory, power and
//! next start, and the changes to them. The area is `hardware`, the scope
//! a token needs, as the Hardware page's.
//!
//! `hardware.server` and `hardware.firmware` run as the person: what they
//! print comes from world-readable files, the BMC's from metricsd's
//! snapshot (`/system/live/metrics/bmc`), so a page that reads every
//! minute costs the BMC nothing. Every other action talks to the BMC
//! through its interface, which is root's, and runs as an administrator:
//! the reads of what the snapshot leaves out (accounts, serial numbers,
//! the power limit, the next start) and every change.
//!
//! No change to the BMC has a probe: the probe runs as the person, who
//! cannot ask the BMC, and the snapshot is a minute old. So each is
//! always `changed`, as a restart is. The rack location and the
//! electricity rate are a file of the settings, `server.toml(5)`, which
//! the journal keeps; `hardware server --json`, as the person, is their
//! probe.
//!
//! `hardware.bmc-address` checks the BMC answers at its new address from
//! this machine before it keeps it, and puts the old one back when it
//! does not (`bmc lan set ... --check`); `check` false sets it without
//! that, for a management network this machine cannot reach. The check
//! takes up to two minutes and the BMC's reset up to one, so both are
//! tasks. Clearing the event log keeps a copy of it first, in
//! `/system/state/hardware/bmc-events-cleared.json`, which is outside the
//! folders admind may name as a change's files, so the journal does not
//! keep it (ADR 0666).
//!
//! An account's password is read on the command's input, never an
//! argument (ADR 0561): IPMI's are 1 to 20 printable ASCII characters.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{Action, Args, Bad, Examples, Field, Nothing, Runs, Secret, Tests, Undo};
use crate::hardware::server;

/// The area of these actions: the scope a token needs, `hardware`.
const AREA: &str = "hardware";

/// The tests of these actions, which `lab/actions.toml` names: the boot
/// test runs QEMU's BMC, and the browser test the Server page.
const TESTS: Tests = Tests {
    checks: "admind::actions::server::tests",
    route: "admin-server",
    same_as_command: "admin-server",
    browser: "web-console/server",
    ansible: "web-console/ansible",
};

/// Where `bmc events --clear` keeps the log it clears.
pub const CLEARED_EVENTS: &str = "/system/state/hardware/bmc-events-cleared.json";

/// The settings file of the rack location and the electricity rate.
pub const SERVER_SETTINGS: &str = "/system/settings/server.toml";

/// What a BMC account's name is made of here: IPMI's 16 bytes of ASCII,
/// kept to the characters a part of an address carries as it is, and
/// starting with a letter or a digit, so that `bmc` never reads it as an
/// option.
const USER_PATTERN: &str = "^[A-Za-z0-9][A-Za-z0-9._-]{0,15}$";

/// The most characters of an account's name: IPMI's 16 bytes.
const USER_MAX: usize = 16;

/// The most bytes of a BMC account's password: IPMI 2.0's 20.
const PASSWORD_MAX: usize = 20;

/// An IPv4 address, written as `bmc lan set` reads one: four numbers of 0
/// to 255, each with no leading zero.
const IPV4_PATTERN: &str = "^((25[0-5]|2[0-4][0-9]|1[0-9][0-9]|[1-9]?[0-9])\\.){3}\
                            (25[0-5]|2[0-4][0-9]|1[0-9][0-9]|[1-9]?[0-9])$";

/// The most characters of an IPv4 address.
const IPV4_MAX: usize = 15;

/// The asset tag, as DCMI keeps it: 1 to 63 printable ASCII characters.
const TAG_PATTERN: &str = "^[ -~]{1,63}$";

/// The most characters of an asset tag.
const TAG_MAX: usize = 63;

/// The rack location: 1 to 64 characters with no control character.
const RACK_PATTERN: &str = "^[^\x00-\x1f\x7f-\u{9f}]{1,64}$";

/// The most characters of a rack location.
const RACK_MAX: usize = 64;

/// The price of a kilowatt-hour as written: a whole number of up to three
/// digits, and up to six after the point. Its range, 0.001 to 100, is the
/// code's (`hardware server set rate`).
const RATE_PATTERN: &str = "^[0-9]{1,3}(\\.[0-9]{1,6})?$";

/// The most characters of a rate.
const RATE_MAX: usize = 10;

/// A currency: its ISO 4217 code.
const CURRENCY_PATTERN: &str = "^[A-Z]{3}$";

/// The probe of the rack location and the electricity rate: the Server
/// page's picture, which reads them from [`SERVER_SETTINGS`].
fn server_probe() -> Vec<String> {
    read(&["hardware", "server"])
}

/// The member `key` of the machine in `hardware server --json`'s `output`.
fn machine(key: &str, output: &str) -> Option<String> {
    let shown: Value = serde_json::from_str(output).ok()?;
    shown.get("machine")?.get(key).map(Value::to_string)
}

/// `text` as the last word of a command, after `--` when it starts with a
/// dash, so that the command reads it as text and never as an option.
fn operand(text: &str) -> Vec<String> {
    let text = text.to_string();
    if text.starts_with('-') { vec!["--".into(), text] } else { vec![text] }
}

/// What the reads that take nothing are tried with.
fn reads() -> Examples<Nothing> {
    Examples { good: vec![Nothing {}], bad: vec![json!({ "all": true })], undo: None }
}

/// The words of a read: the program, its words, and `--json`.
fn read(words: &[&str]) -> Vec<String> {
    words.iter().map(|word| (*word).to_string()).chain(["--json".to_string()]).collect()
}

/// `hardware server --json`: the Server page's picture, as the person:
/// the BMC as metricsd last read it (null with no BMC), the machine, its
/// bays, slots, ports, supplies, power, cooling and event log.
pub struct Server;

impl Action for Server {
    const ID: &'static str = "hardware.server";
    const AREA: &'static str = AREA;
    const CHANGES: bool = false;
    const PATH: &'static str = "/api/1/hardware/server";
    const RUNS: Runs = Runs::AsThePerson;
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Show the server";
    type Args = Nothing;

    fn argv(_: &Nothing) -> Vec<String> {
        read(&["hardware", "server"])
    }

    fn examples() -> Examples<Nothing> {
        reads()
    }
}

/// `hardware firmware --json`: the version and date of each part's
/// firmware this machine can tell, as the person.
pub struct Firmware;

impl Action for Firmware {
    const ID: &'static str = "hardware.firmware";
    const AREA: &'static str = AREA;
    const CHANGES: bool = false;
    const PATH: &'static str = "/api/1/hardware/firmware";
    const RUNS: Runs = Runs::AsThePerson;
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Show the firmware";
    type Args = Nothing;

    fn argv(_: &Nothing) -> Vec<String> {
        read(&["hardware", "firmware"])
    }

    fn examples() -> Examples<Nothing> {
        reads()
    }
}

/// Declares a read of the BMC that takes nothing and runs as an
/// administrator: its type, ID, address, title and `bmc` words.
macro_rules! bmc_read {
    ($(#[$doc:meta])* $name:ident, $id:literal, $path:literal, $title:literal, $words:expr) => {
        $(#[$doc])*
        pub struct $name;

        impl Action for $name {
            const ID: &'static str = $id;
            const AREA: &'static str = AREA;
            const CHANGES: bool = false;
            const PATH: &'static str = $path;
            const RUNS: Runs = Runs::AsAdministrator;
            const TESTS: Tests = TESTS;
            const TITLE: &'static str = $title;
            type Args = Nothing;

            fn argv(_: &Nothing) -> Vec<String> {
                read($words)
            }

            fn examples() -> Examples<Nothing> {
                reads()
            }
        }
    };
}

bmc_read!(
    /// `bmc --json`: the BMC itself, its network settings, its clock
    /// beside this machine's and its watchdog.
    Bmc,
    "hardware.bmc",
    "/api/1/hardware/bmc",
    "Show the BMC",
    &["bmc"]
);

bmc_read!(
    /// `bmc users --json`: the accounts of the BMC's network channel, each
    /// with what it may do, and whether it still has its maker's password.
    BmcUsers,
    "hardware.bmc-users",
    "/api/1/hardware/bmc/users",
    "Show the BMC's accounts",
    &["bmc", "users"]
);

bmc_read!(
    /// `bmc fru --json`: the inventory the BMC keeps, with the serial
    /// numbers, which are an administrator's to read.
    BmcFru,
    "hardware.bmc-fru",
    "/api/1/hardware/bmc/fru",
    "Show the BMC's inventory",
    &["bmc", "fru"]
);

bmc_read!(
    /// `bmc power --json`: the power reading and the power limit, through
    /// DCMI where the BMC has it.
    BmcPower,
    "hardware.bmc-power",
    "/api/1/hardware/bmc/power",
    "Show the power reading and limit",
    &["bmc", "power"]
);

bmc_read!(
    /// `bmc boot --json`: what the next start is set to start from.
    BmcBoot,
    "hardware.bmc-boot",
    "/api/1/hardware/bmc/boot",
    "Show what the next start starts from",
    &["bmc", "boot"]
);

/// What the next start starts from: the firmware's setup, the network
/// once, the first disk, or as usual.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Device {
    pub device: String,
}

/// The devices the Restart into menu has, as `bmc boot next` takes them.
const DEVICES: [&str; 4] = ["setup", "network", "disk", "none"];

impl Args for Device {
    const FIELDS: &'static [Field] = &[Field::one_of(
        "device",
        "What the next start starts from: setup, network or disk; none for as usual.",
        &DEVICES,
    )];

    fn check(&self) -> Result<(), Bad> {
        if DEVICES.contains(&self.device.as_str()) {
            return Ok(());
        }
        Err(Bad {
            field: "device",
            why: "The next start is from setup, network or disk, or none. Nothing was set.".into(),
        })
    }
}

/// `bmc boot next DEVICE`: the next start only starts from `device`, and
/// the BMC keeps that past its 60 seconds, for a shut down that takes
/// longer. The page's restart dialog then restarts.
pub struct BootNext;

impl Action for BootNext {
    const ID: &'static str = "hardware.boot-next";
    const AREA: &'static str = AREA;
    const CHANGES: bool = true;
    const PATH: &'static str = "/api/1/hardware/bmc/boot";
    const RUNS: Runs = Runs::AsAdministrator;
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Choose what the next start starts from";
    type Args = Device;

    fn argv(args: &Device) -> Vec<String> {
        ["bmc", "boot", "next", args.device.as_str()].map(String::from).to_vec()
    }

    fn subject(args: &Device) -> Option<String> {
        Some(args.device.clone())
    }

    fn examples() -> Examples<Device> {
        Examples {
            good: vec![Device { device: "setup".into() }, Device { device: "none".into() }],
            bad: vec![
                json!({ "device": "cd" }),
                json!({ "device": "menu" }),
                json!({ "device": "Setup" }),
                json!({}),
            ],
            undo: Some(Undo { action: "hardware.boot-next", args: json!({ "device": "none" }) }),
        }
    }
}

/// The BMC's network address: fixed, with its prefix and a gateway, or
/// from DHCP; and whether this machine checks the BMC answers there.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Address {
    pub mode: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub address: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prefix: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gateway: Option<String>,
    pub check: bool,
}

/// Why `text`, which the pattern takes, is not an address the BMC can be
/// given: one that names no one machine on a network.
fn unicast(field: &'static str, text: &str) -> Result<std::net::Ipv4Addr, Bad> {
    let address: std::net::Ipv4Addr = text.parse().map_err(|_| Bad {
        field,
        why: "That is not an IPv4 address. Nothing was changed.".into(),
    })?;
    if address.is_unspecified()
        || address.is_loopback()
        || address.is_multicast()
        || address.is_broadcast()
        || address.octets()[0] == 0
    {
        return Err(Bad {
            field,
            why: format!(
                "{address} is not the address of one machine on a network. Nothing was changed."
            ),
        });
    }
    Ok(address)
}

impl Args for Address {
    const FIELDS: &'static [Field] = &[
        Field::one_of(
            "mode",
            "static for an address of its own, dhcp to ask DHCP.",
            &["static", "dhcp"],
        ),
        Field::text(
            "address",
            "The BMC's IPv4 address, with static.",
            7,
            IPV4_MAX,
            Some(IPV4_PATTERN),
        )
        .optional(),
        Field::number("prefix", "The length of its network's prefix, 1 to 32, with static.", 1, 32)
            .optional(),
        Field::text(
            "gateway",
            "The gateway, on the BMC's network, with static; left out, none.",
            7,
            IPV4_MAX,
            Some(IPV4_PATTERN),
        )
        .optional(),
        Field::flag(
            "check",
            "Whether this machine checks that the BMC answers at its new address before it is \
             kept.",
        ),
    ];

    fn check(&self) -> Result<(), Bad> {
        match self.mode.as_str() {
            "dhcp" => {
                for (field, given) in [
                    ("address", self.address.is_some()),
                    ("prefix", self.prefix.is_some()),
                    ("gateway", self.gateway.is_some()),
                ] {
                    if given {
                        return Err(Bad {
                            field,
                            why: "DHCP gives the address, its prefix and the gateway. Nothing \
                                  was changed."
                                .into(),
                        });
                    }
                }
                Ok(())
            }
            "static" => {
                let Some(address) = &self.address else {
                    return Err(Bad {
                        field: "address",
                        why: "A fixed address needs the address. Nothing was changed.".into(),
                    });
                };
                let address = unicast("address", address)?;
                let Some(prefix) = self.prefix else {
                    return Err(Bad {
                        field: "prefix",
                        why: "A fixed address needs its prefix's length. Nothing was changed."
                            .into(),
                    });
                };
                if !(1..=32).contains(&prefix) {
                    return Err(Bad {
                        field: "prefix",
                        why: "A prefix is 1 to 32 bits long. Nothing was changed.".into(),
                    });
                }
                let mask = u32::MAX << (32 - u32::from(prefix));
                // A network of 31 or 32 bits has no address of its own and
                // no broadcast one (RFC 3021).
                let host = u32::from(address) & !mask;
                if prefix <= 30 && (host == 0 || host == !mask) {
                    return Err(Bad {
                        field: "address",
                        why: format!(
                            "{address} is the network's own address or its broadcast one in \
                             /{prefix}. Nothing was changed."
                        ),
                    });
                }
                if let Some(gateway) = &self.gateway {
                    let gateway = unicast("gateway", gateway)?;
                    if u32::from(gateway) & mask != u32::from(address) & mask {
                        return Err(Bad {
                            field: "gateway",
                            why: format!(
                                "{gateway} is not on the BMC's network, {address}/{prefix}. \
                                 Nothing was changed."
                            ),
                        });
                    }
                    if gateway == address {
                        return Err(Bad {
                            field: "gateway",
                            why: "The gateway is another machine than the BMC. Nothing was \
                                  changed."
                                .into(),
                        });
                    }
                }
                Ok(())
            }
            _ => Err(Bad {
                field: "mode",
                why: "The mode is static or dhcp. Nothing was changed.".into(),
            }),
        }
    }
}

/// `bmc lan set address A/P [gateway G] [--check]`, or `bmc lan set dhcp
/// [--check]`: the BMC's network settings. With the check, this machine
/// asks the BMC at its new address for up to two minutes, and the BMC's
/// old settings come back when it does not answer.
pub struct BmcAddress;

impl Action for BmcAddress {
    const ID: &'static str = "hardware.bmc-address";
    const AREA: &'static str = AREA;
    const CHANGES: bool = true;
    const PATH: &'static str = "/api/1/hardware/bmc/address";
    const RUNS: Runs = Runs::AsAdministrator;
    const LONG: bool = true;
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Change the BMC's network address";
    type Args = Address;

    fn argv(args: &Address) -> Vec<String> {
        let mut argv: Vec<String> = ["bmc", "lan", "set"].map(String::from).to_vec();
        match (&args.address, args.prefix) {
            (Some(address), Some(prefix)) if args.mode == "static" => {
                argv.extend(["address".into(), format!("{address}/{prefix}")]);
                if let Some(gateway) = &args.gateway {
                    argv.extend(["gateway".into(), gateway.clone()]);
                }
            }
            _ => argv.push("dhcp".into()),
        }
        if args.check {
            argv.push("--check".into());
        }
        argv
    }

    fn examples() -> Examples<Address> {
        Examples {
            good: vec![
                Address {
                    mode: "static".into(),
                    address: Some("10.0.30.41".into()),
                    prefix: Some(24),
                    gateway: Some("10.0.30.1".into()),
                    check: true,
                },
                Address {
                    mode: "dhcp".into(),
                    address: None,
                    prefix: None,
                    gateway: None,
                    check: false,
                },
            ],
            bad: vec![
                json!({ "mode": "static", "address": "10.0.30.41", "prefix": 33, "check": true }),
                json!({ "mode": "static", "address": "10.0.30.256", "prefix": 24, "check": true }),
                json!({ "mode": "static", "address": "010.0.30.41", "prefix": 24, "check": true }),
                json!({ "mode": "static", "address": "10.0.30.41/24", "prefix": 24, "check": true }),
                json!({ "mode": "dhcp" }),
                json!({ "mode": "ipv6", "check": false }),
                // What only the code can say: the fields that go together.
                json!({ "mode": "static", "prefix": 24, "check": true }),
                json!({ "mode": "dhcp", "address": "10.0.30.41", "check": false }),
                json!({
                    "mode": "static",
                    "address": "10.0.30.41",
                    "prefix": 24,
                    "gateway": "10.0.31.1",
                    "check": true,
                }),
            ],
            undo: None,
        }
    }
}

/// `bmc clock set`: the BMC's clock is set to this machine's, which NTP
/// keeps.
pub struct BmcClock;

impl Action for BmcClock {
    const ID: &'static str = "hardware.bmc-clock";
    const AREA: &'static str = AREA;
    const CHANGES: bool = true;
    const PATH: &'static str = "/api/1/hardware/bmc/clock";
    const RUNS: Runs = Runs::AsAdministrator;
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Set the BMC's clock to this machine's";
    type Args = Nothing;

    fn argv(_: &Nothing) -> Vec<String> {
        ["bmc", "clock", "set"].map(String::from).to_vec()
    }

    fn examples() -> Examples<Nothing> {
        Examples { good: vec![Nothing {}], bad: vec![json!({ "time": 0 })], undo: None }
    }
}

/// `bmc reset`: the BMC starts again, and is waited for for up to a
/// minute. The server runs on; its fans may run fast while the BMC is
/// away.
pub struct BmcReset;

impl Action for BmcReset {
    const ID: &'static str = "hardware.bmc-reset";
    const AREA: &'static str = AREA;
    const CHANGES: bool = true;
    const PATH: &'static str = "/api/1/hardware/bmc/reset";
    const RUNS: Runs = Runs::AsAdministrator;
    const LONG: bool = true;
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Restart the BMC";
    type Args = Nothing;

    fn argv(_: &Nothing) -> Vec<String> {
        ["bmc", "reset"].map(String::from).to_vec()
    }

    fn examples() -> Examples<Nothing> {
        Examples { good: vec![Nothing {}], bad: vec![json!({ "warm": true })], undo: None }
    }
}

/// The name of one of the BMC's accounts.
const USER: Field = Field::text(
    "name",
    "The account's name on the BMC: 1 to 16 letters, digits and . _ -, starting with a letter \
     or a digit.",
    1,
    USER_MAX,
    Some(USER_PATTERN),
);

/// Checks `name` as [`USER_PATTERN`] says.
fn check_user(name: &str) -> Result<(), Bad> {
    let bytes = name.as_bytes();
    let fits = (1..=USER_MAX).contains(&bytes.len())
        && bytes[0].is_ascii_alphanumeric()
        && bytes.iter().all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(byte));
    if fits {
        return Ok(());
    }
    Err(Bad {
        field: "name",
        why: "A BMC account's name is 1 to 16 letters, digits and . _ -, starting with a letter \
              or a digit. Nothing was done."
            .into(),
    })
}

/// Checks a BMC password: 1 to 20 printable ASCII characters, as IPMI
/// keeps them.
fn check_bmc_password(password: &Secret) -> Result<(), Bad> {
    let bytes = password.bytes();
    let fits = (1..=PASSWORD_MAX).contains(&bytes.len())
        && bytes.iter().all(|byte| (0x20..=0x7e).contains(byte));
    if fits {
        return Ok(());
    }
    Err(Bad {
        field: "password",
        why: "A BMC password is 1 to 20 letters, digits, spaces and the signs on a US keyboard. \
              Nothing was done."
            .into(),
    })
}

/// A BMC account.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct User {
    pub name: String,
}

impl Args for User {
    const FIELDS: &'static [Field] = &[USER];

    fn check(&self) -> Result<(), Bad> {
        check_user(&self.name)
    }
}

/// What a BMC account may do, as `bmc users` says it: IPMI's
/// administrator, operator and user privileges.
const MAY: [&str; 3] = ["administer", "operate", "look"];

/// A new BMC account: its name, what it may do and its password.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct NewUser {
    pub name: String,
    pub may: String,
    pub password: Secret,
}

impl Args for NewUser {
    const FIELDS: &'static [Field] = &[
        USER,
        Field::one_of(
            "may",
            "What it may do: administer, operate (power and the console) or look.",
            &MAY,
        ),
        Field::secret(
            "password",
            "Its password: 1 to 20 printable ASCII characters.",
            PASSWORD_MAX,
        ),
    ];

    fn check(&self) -> Result<(), Bad> {
        check_user(&self.name)?;
        if !MAY.contains(&self.may.as_str()) {
            return Err(Bad {
                field: "may",
                why: "An account may administer, operate or look. Nothing was added.".into(),
            });
        }
        check_bmc_password(&self.password)
    }
}

/// `bmc users add NAME --may MAY`: an account on the BMC's network
/// channel, in its first free place, with the password on the input.
pub struct BmcUserAdd;

impl Action for BmcUserAdd {
    const ID: &'static str = "hardware.bmc-user-add";
    const AREA: &'static str = AREA;
    const CHANGES: bool = true;
    const PATH: &'static str = "/api/1/hardware/bmc/users";
    const RUNS: Runs = Runs::AsAdministrator;
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Add a BMC account";
    type Args = NewUser;

    fn argv(args: &NewUser) -> Vec<String> {
        ["bmc", "users", "add", args.name.as_str(), "--may", args.may.as_str()]
            .map(String::from)
            .to_vec()
    }

    fn input(args: &NewUser) -> Option<Secret> {
        Some(Secret::lines(&[&args.password]))
    }

    fn subject(args: &NewUser) -> Option<String> {
        Some(args.name.clone())
    }

    fn examples() -> Examples<NewUser> {
        Examples {
            good: vec![NewUser {
                name: "lab-ops".into(),
                may: "operate".into(),
                password: Secret::from("lab-bmc-pass-1".to_string()),
            }],
            bad: vec![
                json!({ "name": "lab-ops", "may": "operate" }),
                json!({ "name": "lab-ops", "may": "root", "password": "lab-bmc-pass-1" }),
                json!({ "name": "lab ops", "may": "operate", "password": "lab-bmc-pass-1" }),
                json!({ "name": "x".repeat(17), "may": "operate", "password": "lab-bmc-pass-1" }),
                json!({ "name": "lab-ops", "may": "operate", "password": "p".repeat(21) }),
                json!({ "name": "lab-ops", "may": "operate", "password": "" }),
            ],
            undo: Some(Undo {
                action: "hardware.bmc-user-off",
                args: json!({ "name": "lab-ops" }),
            }),
        }
    }
}

/// A BMC account and its new password.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct NewPassword {
    pub name: String,
    pub password: Secret,
}

impl Args for NewPassword {
    const FIELDS: &'static [Field] = &[
        USER,
        Field::secret(
            "password",
            "The new password: 1 to 20 printable ASCII characters.",
            PASSWORD_MAX,
        ),
    ];

    fn check(&self) -> Result<(), Bad> {
        check_user(&self.name)?;
        check_bmc_password(&self.password)
    }
}

/// `bmc users password NAME`: a BMC account's new password, read from
/// the input.
pub struct BmcUserPassword;

impl Action for BmcUserPassword {
    const ID: &'static str = "hardware.bmc-user-password";
    const AREA: &'static str = AREA;
    const CHANGES: bool = true;
    const PATH: &'static str = "/api/1/hardware/bmc/users/{name}/password";
    const RUNS: Runs = Runs::AsAdministrator;
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Change a BMC account's password";
    type Args = NewPassword;

    fn argv(args: &NewPassword) -> Vec<String> {
        ["bmc", "users", "password", args.name.as_str()].map(String::from).to_vec()
    }

    fn input(args: &NewPassword) -> Option<Secret> {
        Some(Secret::lines(&[&args.password]))
    }

    fn subject(args: &NewPassword) -> Option<String> {
        Some(args.name.clone())
    }

    fn examples() -> Examples<NewPassword> {
        Examples {
            good: vec![NewPassword {
                name: "lab-ops".into(),
                password: Secret::from("lab-bmc-pass-2".to_string()),
            }],
            bad: vec![
                json!({ "name": "lab-ops" }),
                json!({ "name": "lab-ops", "password": "two\nlines" }),
                json!({ "name": "lab/ops", "password": "lab-bmc-pass-2" }),
            ],
            undo: None,
        }
    }
}

/// `bmc users on NAME`: the account may sign in again.
pub struct BmcUserOn;

impl Action for BmcUserOn {
    const ID: &'static str = "hardware.bmc-user-on";
    const AREA: &'static str = AREA;
    const CHANGES: bool = true;
    const PATH: &'static str = "/api/1/hardware/bmc/users/{name}/on";
    const RUNS: Runs = Runs::AsAdministrator;
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Turn on a BMC account";
    type Args = User;

    fn argv(args: &User) -> Vec<String> {
        ["bmc", "users", "on", args.name.as_str()].map(String::from).to_vec()
    }

    fn subject(args: &User) -> Option<String> {
        Some(args.name.clone())
    }

    fn examples() -> Examples<User> {
        user_examples("hardware.bmc-user-off")
    }
}

/// `bmc users off NAME`: the account may not sign in, and keeps its name
/// and password for when it is turned on again.
pub struct BmcUserOff;

impl Action for BmcUserOff {
    const ID: &'static str = "hardware.bmc-user-off";
    const AREA: &'static str = AREA;
    const CHANGES: bool = true;
    const PATH: &'static str = "/api/1/hardware/bmc/users/{name}/off";
    const RUNS: Runs = Runs::AsAdministrator;
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Turn off a BMC account";
    type Args = User;

    fn argv(args: &User) -> Vec<String> {
        ["bmc", "users", "off", args.name.as_str()].map(String::from).to_vec()
    }

    fn subject(args: &User) -> Option<String> {
        Some(args.name.clone())
    }

    fn examples() -> Examples<User> {
        user_examples("hardware.bmc-user-on")
    }
}

/// What turning an account on or off is tried with; `undo` is the other.
fn user_examples(undo: &'static str) -> Examples<User> {
    Examples {
        good: vec![User { name: "lab-ops".into() }],
        bad: vec![json!({}), json!({ "name": "" }), json!({ "name": "lab ops" })],
        undo: Some(Undo { action: undo, args: json!({ "name": "lab-ops" }) }),
    }
}

/// The power limit: its watts, or none.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Cap {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub watts: Option<u32>,
}

impl Args for Cap {
    const FIELDS: &'static [Field] = &[Field::number(
        "watts",
        "The most watts the server may draw, 1 to 65535; left out, no limit.",
        1,
        65_535,
    )
    .optional()];

    fn check(&self) -> Result<(), Bad> {
        if self.watts.is_none_or(|watts| (1..=65_535).contains(&watts)) {
            return Ok(());
        }
        Err(Bad {
            field: "watts",
            why: "A power limit is 1 to 65535 watts. Nothing was changed.".into(),
        })
    }
}

/// `bmc power cap WATTS`, or `bmc power cap off`: the BMC keeps the server
/// under the limit by slowing it down, through DCMI.
pub struct PowerCap;

impl Action for PowerCap {
    const ID: &'static str = "hardware.power-cap";
    const AREA: &'static str = AREA;
    const CHANGES: bool = true;
    const PATH: &'static str = "/api/1/hardware/bmc/power-cap";
    const RUNS: Runs = Runs::AsAdministrator;
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Set the server's power limit";
    type Args = Cap;

    fn argv(args: &Cap) -> Vec<String> {
        let limit = args.watts.map_or_else(|| "off".to_string(), |watts| watts.to_string());
        vec!["bmc".into(), "power".into(), "cap".into(), limit]
    }

    fn examples() -> Examples<Cap> {
        Examples {
            good: vec![Cap { watts: Some(450) }, Cap { watts: None }],
            bad: vec![
                json!({ "watts": 0 }),
                json!({ "watts": 65_536 }),
                json!({ "watts": "off" }),
                json!({ "watts": 450.5 }),
            ],
            undo: Some(Undo { action: "hardware.power-cap", args: json!({}) }),
        }
    }
}

/// The asset tag, or none.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Tag {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
}

impl Args for Tag {
    const FIELDS: &'static [Field] = &[Field::text(
        "tag",
        "The asset tag: 1 to 63 printable ASCII characters; left out, none.",
        1,
        TAG_MAX,
        Some(TAG_PATTERN),
    )
    .optional()];

    fn check(&self) -> Result<(), Bad> {
        let fits = |tag: &String| {
            (1..=TAG_MAX).contains(&tag.len())
                && tag.bytes().all(|byte| (0x20..=0x7e).contains(&byte))
        };
        if self.tag.as_ref().is_none_or(fits) {
            return Ok(());
        }
        Err(Bad {
            field: "tag",
            why: "An asset tag is 1 to 63 letters, digits, spaces and the signs on a US \
                  keyboard. Nothing was changed."
                .into(),
        })
    }
}

/// `bmc asset-tag TEXT`, or `bmc asset-tag --none`: the asset tag the BMC
/// keeps, through DCMI.
pub struct AssetTag;

impl Action for AssetTag {
    const ID: &'static str = "hardware.asset-tag";
    const AREA: &'static str = AREA;
    const CHANGES: bool = true;
    const PATH: &'static str = "/api/1/hardware/bmc/asset-tag";
    const RUNS: Runs = Runs::AsAdministrator;
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Set the asset tag";
    type Args = Tag;

    fn argv(args: &Tag) -> Vec<String> {
        let mut argv: Vec<String> = ["bmc", "asset-tag"].map(String::from).to_vec();
        match &args.tag {
            Some(tag) => argv.extend(operand(tag)),
            None => argv.push("--none".into()),
        }
        argv
    }

    fn examples() -> Examples<Tag> {
        Examples {
            good: vec![Tag { tag: Some("LAB-0042".into()) }, Tag { tag: None }],
            bad: vec![
                json!({ "tag": "" }),
                json!({ "tag": "x".repeat(64) }),
                json!({ "tag": "caf\u{e9}" }),
                json!({ "tag": "two\nlines" }),
            ],
            undo: Some(Undo { action: "hardware.asset-tag", args: json!({}) }),
        }
    }
}

/// `bmc events --clear --keep FILE`: the BMC's event log is emptied, after
/// its entries are written to [`CLEARED_EVENTS`].
pub struct BmcEventsClear;

impl Action for BmcEventsClear {
    const ID: &'static str = "hardware.bmc-events-clear";
    const AREA: &'static str = AREA;
    const CHANGES: bool = true;
    const PATH: &'static str = "/api/1/hardware/bmc/events/clear";
    const RUNS: Runs = Runs::AsAdministrator;
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Clear the BMC's event log";
    type Args = Nothing;

    fn argv(_: &Nothing) -> Vec<String> {
        ["bmc", "events", "--clear", "--keep", CLEARED_EVENTS].map(String::from).to_vec()
    }

    fn examples() -> Examples<Nothing> {
        Examples { good: vec![Nothing {}], bad: vec![json!({ "keep": false })], undo: None }
    }
}

/// The server's place in its rack, or none.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Rack {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rack: Option<String>,
}

impl Args for Rack {
    const FIELDS: &'static [Field] = &[Field::text(
        "rack",
        "Where the server is: 1 to 64 characters, such as Rack B4, U12; left out, none.",
        1,
        RACK_MAX,
        Some(RACK_PATTERN),
    )
    .optional()];

    fn check(&self) -> Result<(), Bad> {
        let fits = |rack: &String| {
            (1..=RACK_MAX).contains(&rack.chars().count()) && !rack.chars().any(char::is_control)
        };
        if self.rack.as_ref().is_none_or(fits) {
            return Ok(());
        }
        Err(Bad {
            field: "rack",
            why: "A rack location is 1 to 64 characters on one line. Nothing was changed.".into(),
        })
    }
}

/// `hardware server set rack TEXT`, or `--none`: where the server is, in
/// [`SERVER_SETTINGS`].
pub struct ServerRack;

impl Action for ServerRack {
    const ID: &'static str = "hardware.server-rack";
    const AREA: &'static str = AREA;
    const CHANGES: bool = true;
    const PATH: &'static str = "/api/1/hardware/server/rack";
    const RUNS: Runs = Runs::AsAdministrator;
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Set the server's rack location";
    type Args = Rack;

    fn argv(args: &Rack) -> Vec<String> {
        let mut argv: Vec<String> =
            ["hardware", "server", "set", "rack"].map(String::from).to_vec();
        match &args.rack {
            Some(rack) => argv.extend(operand(rack)),
            None => argv.push("--none".into()),
        }
        argv
    }

    fn files(_: &Rack) -> Vec<String> {
        vec![SERVER_SETTINGS.into()]
    }

    fn probe(_: &Rack) -> Option<Vec<String>> {
        Some(server_probe())
    }

    fn probed(_: &Rack, output: &str) -> Option<String> {
        machine("rack", output)
    }

    /// The server's rack location is the one asked for, or none is.
    fn settled(args: &Rack, now: &str) -> Option<bool> {
        Some(serde_json::from_str::<Value>(now).ok()? == json!(args.rack))
    }

    /// The command writes nothing when the file says it already.
    fn keeps_file(args: &Rack, _: &str, text: Option<&str>) -> Option<bool> {
        server::keeps(&Self::argv(args)[3..], text.unwrap_or_default())
    }

    fn examples() -> Examples<Rack> {
        Examples {
            good: vec![Rack { rack: Some("Lab rack, U12".into()) }, Rack { rack: None }],
            bad: vec![
                json!({ "rack": "" }),
                json!({ "rack": "x".repeat(65) }),
                json!({ "rack": "two\nlines" }),
                json!({ "rack": 12 }),
            ],
            undo: Some(Undo { action: "hardware.server-rack", args: json!({}) }),
        }
    }
}

/// The price of electricity, or none: the price of a kilowatt-hour and
/// its currency, together.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Rate {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub per_kwh: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub currency: Option<String>,
}

/// The least and the most a kilowatt-hour may cost.
const RATE_RANGE: std::ops::RangeInclusive<f64> = 0.001..=100.0;

impl Args for Rate {
    const FIELDS: &'static [Field] = &[
        Field::text(
            "per_kwh",
            "What a kilowatt-hour costs, 0.001 to 100, such as 0.25; left out with the \
             currency, no rate.",
            1,
            RATE_MAX,
            Some(RATE_PATTERN),
        )
        .optional(),
        Field::text(
            "currency",
            "The rate's currency, as its three capital letters: EUR, USD.",
            3,
            3,
            Some(CURRENCY_PATTERN),
        )
        .optional(),
    ];

    fn check(&self) -> Result<(), Bad> {
        match (&self.per_kwh, &self.currency) {
            (None, None) => Ok(()),
            (Some(_), None) => Err(Bad {
                field: "currency",
                why: "A rate needs its currency. Nothing was changed.".into(),
            }),
            (None, Some(_)) => Err(Bad {
                field: "per_kwh",
                why: "A currency needs the rate in it. Nothing was changed.".into(),
            }),
            (Some(per_kwh), Some(currency)) => {
                let digits = |text: &str, most: usize| {
                    (1..=most).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_digit())
                };
                let shaped = match per_kwh.split_once('.') {
                    Some((whole, fraction)) => digits(whole, 3) && digits(fraction, 6),
                    None => digits(per_kwh, 3),
                };
                if !shaped || !per_kwh.parse::<f64>().is_ok_and(|rate| RATE_RANGE.contains(&rate)) {
                    return Err(Bad {
                        field: "per_kwh",
                        why: "A kilowatt-hour costs 0.001 to 100, written as 0.25. Nothing was \
                              changed."
                            .into(),
                    });
                }
                if currency.len() != 3 || !currency.bytes().all(|byte| byte.is_ascii_uppercase()) {
                    return Err(Bad {
                        field: "currency",
                        why: "A currency is its three capital letters, such as EUR or USD. \
                              Nothing was changed."
                            .into(),
                    });
                }
                Ok(())
            }
        }
    }
}

/// `hardware server set rate N CURRENCY`, or `--none`: what electricity
/// costs, which the Power card says the server's energy costs in, in
/// [`SERVER_SETTINGS`].
pub struct ServerRate;

impl Action for ServerRate {
    const ID: &'static str = "hardware.server-rate";
    const AREA: &'static str = AREA;
    const CHANGES: bool = true;
    const PATH: &'static str = "/api/1/hardware/server/rate";
    const RUNS: Runs = Runs::AsAdministrator;
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Set the price of electricity";
    type Args = Rate;

    fn argv(args: &Rate) -> Vec<String> {
        let mut argv: Vec<String> =
            ["hardware", "server", "set", "rate"].map(String::from).to_vec();
        match (&args.per_kwh, &args.currency) {
            (Some(per_kwh), Some(currency)) => argv.extend([per_kwh.clone(), currency.clone()]),
            _ => argv.push("--none".into()),
        }
        argv
    }

    fn files(_: &Rate) -> Vec<String> {
        vec![SERVER_SETTINGS.into()]
    }

    fn probe(_: &Rate) -> Option<Vec<String>> {
        Some(server_probe())
    }

    fn probed(_: &Rate, output: &str) -> Option<String> {
        machine("rate", output)
    }

    /// The rate is the one asked for, however it is written, or none is.
    fn settled(args: &Rate, now: &str) -> Option<bool> {
        let price = args.per_kwh.as_ref().map(|price| price.parse::<f64>()).transpose().ok()?;
        let asked = price.map(|price| json!({ "per_kwh": price, "currency": args.currency }));
        Some(serde_json::from_str::<Value>(now).ok()? == json!(asked))
    }

    /// The command writes nothing when the file says it already.
    fn keeps_file(args: &Rate, _: &str, text: Option<&str>) -> Option<bool> {
        server::keeps(&Self::argv(args)[3..], text.unwrap_or_default())
    }

    fn examples() -> Examples<Rate> {
        Examples {
            good: vec![
                Rate { per_kwh: Some("0.25".into()), currency: Some("EUR".into()) },
                Rate { per_kwh: None, currency: None },
            ],
            bad: vec![
                json!({ "per_kwh": "0,25", "currency": "EUR" }),
                json!({ "per_kwh": ".25", "currency": "EUR" }),
                json!({ "per_kwh": "0.25", "currency": "eur" }),
                json!({ "per_kwh": 0.25, "currency": "EUR" }),
                // What only the code can say: the range, and both or neither.
                json!({ "per_kwh": "0", "currency": "EUR" }),
                json!({ "per_kwh": "0.25" }),
            ],
            undo: Some(Undo { action: "hardware.server-rate", args: json!({}) }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Caller, Found, REGISTRY, Registered, authorize, find, schema};
    use super::*;
    use crate::admind::errors::Kind;
    use crate::admind::scopes::Scopes;

    /// The registered action `id`.
    fn action(id: &str) -> &'static dyn Registered {
        *REGISTRY.iter().find(|action| action.id() == id).unwrap()
    }

    /// The command `id` makes for `args`.
    fn argv(id: &str, args: Value) -> Vec<String> {
        action(id).prepare(args).unwrap().argv
    }

    /// Why `id` refuses `args`: the kind, the field and the words.
    fn refused(id: &str, args: Value) -> (Kind, Option<&'static str>, String) {
        let failure = action(id).prepare(args).unwrap_err();
        (failure.kind, failure.field, failure.detail)
    }

    /// The arguments of the first example of `id`.
    fn first_example(id: &str) -> Value {
        action(id).example_values().0.remove(0)
    }

    /// Each action of the page: its id, its address, whether it changes
    /// anything, who runs it, and the command its first example makes.
    const ACTIONS: [(&str, &str, bool, Runs, &[&str]); 20] = [
        (
            "hardware.server",
            "/api/1/hardware/server",
            false,
            Runs::AsThePerson,
            &["hardware", "server", "--json"],
        ),
        (
            "hardware.firmware",
            "/api/1/hardware/firmware",
            false,
            Runs::AsThePerson,
            &["hardware", "firmware", "--json"],
        ),
        ("hardware.bmc", "/api/1/hardware/bmc", false, Runs::AsAdministrator, &["bmc", "--json"]),
        (
            "hardware.bmc-users",
            "/api/1/hardware/bmc/users",
            false,
            Runs::AsAdministrator,
            &["bmc", "users", "--json"],
        ),
        (
            "hardware.bmc-fru",
            "/api/1/hardware/bmc/fru",
            false,
            Runs::AsAdministrator,
            &["bmc", "fru", "--json"],
        ),
        (
            "hardware.bmc-power",
            "/api/1/hardware/bmc/power",
            false,
            Runs::AsAdministrator,
            &["bmc", "power", "--json"],
        ),
        (
            "hardware.bmc-boot",
            "/api/1/hardware/bmc/boot",
            false,
            Runs::AsAdministrator,
            &["bmc", "boot", "--json"],
        ),
        (
            "hardware.boot-next",
            "/api/1/hardware/bmc/boot",
            true,
            Runs::AsAdministrator,
            &["bmc", "boot", "next", "setup"],
        ),
        (
            "hardware.bmc-address",
            "/api/1/hardware/bmc/address",
            true,
            Runs::AsAdministrator,
            &["bmc", "lan", "set", "address", "10.0.30.41/24", "gateway", "10.0.30.1", "--check"],
        ),
        (
            "hardware.bmc-clock",
            "/api/1/hardware/bmc/clock",
            true,
            Runs::AsAdministrator,
            &["bmc", "clock", "set"],
        ),
        (
            "hardware.bmc-reset",
            "/api/1/hardware/bmc/reset",
            true,
            Runs::AsAdministrator,
            &["bmc", "reset"],
        ),
        (
            "hardware.bmc-user-add",
            "/api/1/hardware/bmc/users",
            true,
            Runs::AsAdministrator,
            &["bmc", "users", "add", "lab-ops", "--may", "operate"],
        ),
        (
            "hardware.bmc-user-password",
            "/api/1/hardware/bmc/users/{name}/password",
            true,
            Runs::AsAdministrator,
            &["bmc", "users", "password", "lab-ops"],
        ),
        (
            "hardware.bmc-user-on",
            "/api/1/hardware/bmc/users/{name}/on",
            true,
            Runs::AsAdministrator,
            &["bmc", "users", "on", "lab-ops"],
        ),
        (
            "hardware.bmc-user-off",
            "/api/1/hardware/bmc/users/{name}/off",
            true,
            Runs::AsAdministrator,
            &["bmc", "users", "off", "lab-ops"],
        ),
        (
            "hardware.power-cap",
            "/api/1/hardware/bmc/power-cap",
            true,
            Runs::AsAdministrator,
            &["bmc", "power", "cap", "450"],
        ),
        (
            "hardware.asset-tag",
            "/api/1/hardware/bmc/asset-tag",
            true,
            Runs::AsAdministrator,
            &["bmc", "asset-tag", "LAB-0042"],
        ),
        (
            "hardware.bmc-events-clear",
            "/api/1/hardware/bmc/events/clear",
            true,
            Runs::AsAdministrator,
            &["bmc", "events", "--clear", "--keep", CLEARED_EVENTS],
        ),
        (
            "hardware.server-rack",
            "/api/1/hardware/server/rack",
            true,
            Runs::AsAdministrator,
            &["hardware", "server", "set", "rack", "Lab rack, U12"],
        ),
        (
            "hardware.server-rate",
            "/api/1/hardware/server/rate",
            true,
            Runs::AsAdministrator,
            &["hardware", "server", "set", "rate", "0.25", "EUR"],
        ),
    ];

    /// The reads the person runs.
    const THE_PERSON_S: [&str; 2] = ["hardware.server", "hardware.firmware"];

    /// The changes that run as tasks: the address's check and the reset
    /// wait for the BMC.
    const TASKS: [&str; 2] = ["hardware.bmc-address", "hardware.bmc-reset"];

    /// The changes of the settings file, which a probe reads back.
    const SETTINGS: [&str; 2] = ["hardware.server-rack", "hardware.server-rate"];

    /// The changes that take a password.
    const PASSWORDS: [&str; 2] = ["hardware.bmc-user-add", "hardware.bmc-user-password"];

    #[test]
    fn each_action_runs_the_command_the_design_names_for_the_caller_it_names() {
        for (id, path, changes, runs, words) in ACTIONS {
            let action = action(id);
            let prepared = action.prepare(first_example(id)).unwrap();
            assert_eq!(prepared.argv, words, "{id}");
            assert_eq!(
                (action.changes(), action.runs(), action.area(), action.path()),
                (changes, runs, "hardware", path),
                "{id}"
            );
            assert_eq!(prepared.ansible.become_root, runs == Runs::AsAdministrator, "{id}");
            assert_eq!(prepared.ansible.module, "ansible.builtin.command", "{id}");
            assert_eq!(prepared.ansible.params["argv"], json!(words), "{id}");
            assert_eq!(prepared.ansible.changed_when.as_deref() == Some("false"), !changes, "{id}");
            assert_eq!(prepared.trial, None, "{id}");
            let tests = action.tests();
            assert_eq!(
                (tests.checks, tests.route, tests.same_as_command, tests.browser, tests.ansible),
                (TESTS.checks, TESTS.route, TESTS.same_as_command, TESTS.browser, TESTS.ansible),
                "{id}"
            );
            assert_eq!(action.long(), TASKS.contains(&id), "{id}");
            assert_eq!(action.answers(), [0], "{id}");
            assert_eq!(action.errors(), [""; 0], "{id}");
            assert!(!action.lines() && !action.secret_answer(), "{id}");
            assert_eq!(action.not_self(), None, "{id}");
            assert_eq!(action.cuts_off_on(), None, "{id}");
            assert!(action.restarts().is_none(), "{id}");
            assert_eq!(runs == Runs::AsThePerson, THE_PERSON_S.contains(&id), "{id}");
        }
        let ours: Vec<_> = REGISTRY.iter().filter(|a| a.tests().checks == TESTS.checks).collect();
        assert_eq!(ours.len(), ACTIONS.len());
    }

    #[test]
    fn only_the_settings_are_probed_and_named_as_files_and_only_passwords_are_input() {
        for (id, ..) in ACTIONS {
            let action = action(id);
            let prepared = action.prepare(first_example(id)).unwrap();
            let settings = SETTINGS.contains(&id);
            assert_eq!(action.compares(), settings, "{id}");
            let probe =
                settings.then(|| ["hardware", "server", "--json"].map(String::from).to_vec());
            assert_eq!(prepared.probe, probe, "{id}");
            let files = if settings { vec![SERVER_SETTINGS.to_string()] } else { vec![] };
            assert_eq!(prepared.files, files, "{id}");
            assert_eq!(prepared.input.is_some(), PASSWORDS.contains(&id), "{id}");
        }
        // The kept copy of a cleared log is outside what admind may name,
        // so it is in the command and not in the files.
        assert!(!CLEARED_EVENTS.starts_with("/system/settings/"));
        assert!(!CLEARED_EVENTS.starts_with("/system/state/admind/"));
    }

    #[test]
    fn the_probe_of_the_settings_picks_the_machine_s_rack_and_rate_and_nothing_else() {
        let shown = |rack: &str, rate: &str, up: u64| {
            format!(
                r#"{{"format":1,"bmc":null,"machine":{{"maker":"Dell Inc.","up_seconds":{up},"rack":{rack},"rate":{rate}}},"bays":[]}}"#
            )
        };
        let rack = |output: &str| action("hardware.server-rack").probed(&json!({}), output);
        let rate = |output: &str| action("hardware.server-rate").probed(&json!({}), output);
        let before = shown(r#""Rack B4, U12""#, r#"{"per_kwh":0.25,"currency":"EUR"}"#, 100);
        assert_eq!(rack(&before).as_deref(), Some(r#""Rack B4, U12""#));
        assert_eq!(rate(&before).as_deref(), Some(r#"{"currency":"EUR","per_kwh":0.25}"#));
        // The time the machine has been up moves; what is compared does not.
        let later = shown(r#""Rack B4, U12""#, r#"{"per_kwh":0.25,"currency":"EUR"}"#, 160);
        assert_eq!(rack(&before), rack(&later));
        assert_eq!(rate(&before), rate(&later));
        let none = shown("null", "null", 100);
        assert_eq!(rack(&none).as_deref(), Some("null"));
        assert_eq!(rate(&none).as_deref(), Some("null"));
        for output in ["", "not json", "{}", r#"{"machine":null}"#, r#"{"machine":{}}"#] {
            assert_eq!(rack(output), None, "{output}");
            assert_eq!(rate(output), None, "{output}");
        }
    }

    #[test]
    fn the_person_reads_the_server_and_its_firmware_and_an_unlocked_administrator_the_rest() {
        for (id, ..) in ACTIONS {
            let action = action(id);
            let session = |admin, unlocked| {
                authorize(&Caller::Session { name: "ann", admin, unlocked }, action)
            };
            let person = THE_PERSON_S.contains(&id);
            assert_eq!(session(false, false).is_ok(), person, "{id}");
            assert_eq!(session(false, true).is_ok(), person, "{id}");
            assert!(session(true, true).is_ok(), "{id}");
            assert_eq!(session(true, false).is_ok(), person, "{id}");
            if !person {
                assert_eq!(session(false, true).unwrap_err().kind, Kind::NotAdmin, "{id}");
                assert_eq!(session(true, false).unwrap_err().kind, Kind::Locked, "{id}");
            }
        }
    }

    #[test]
    fn a_token_needs_the_hardware_scope_and_for_the_bmc_the_whole_of_it() {
        let call = |list: &str, id: &str| {
            let scopes = Scopes::parse(list).unwrap();
            authorize(&Caller::Token { name: "ci", scopes: &scopes }, action(id))
        };
        for (id, ..) in ACTIONS {
            for list in ["hardware", "*"] {
                assert!(call(list, id).is_ok(), "{id} {list}");
            }
            assert_eq!(call("hardware:read", id).is_ok(), THE_PERSON_S.contains(&id), "{id}");
            for list in ["storage", "network", "console:read"] {
                assert_eq!(call(list, id).unwrap_err().kind, Kind::OutOfScope, "{id} {list}");
            }
        }
    }

    #[test]
    fn each_address_finds_its_action_and_a_read_shares_one_with_the_change_it_reads() {
        for (path, read, change) in [
            ("/api/1/hardware/server", Some("hardware.server"), None),
            ("/api/1/hardware/firmware", Some("hardware.firmware"), None),
            ("/api/1/hardware/bmc", Some("hardware.bmc"), None),
            ("/api/1/hardware/bmc/fru", Some("hardware.bmc-fru"), None),
            ("/api/1/hardware/bmc/power", Some("hardware.bmc-power"), None),
            (
                "/api/1/hardware/bmc/users",
                Some("hardware.bmc-users"),
                Some("hardware.bmc-user-add"),
            ),
            ("/api/1/hardware/bmc/boot", Some("hardware.bmc-boot"), Some("hardware.boot-next")),
            ("/api/1/hardware/bmc/address", None, Some("hardware.bmc-address")),
            ("/api/1/hardware/bmc/clock", None, Some("hardware.bmc-clock")),
            ("/api/1/hardware/bmc/reset", None, Some("hardware.bmc-reset")),
            ("/api/1/hardware/bmc/power-cap", None, Some("hardware.power-cap")),
            ("/api/1/hardware/bmc/asset-tag", None, Some("hardware.asset-tag")),
            ("/api/1/hardware/bmc/events/clear", None, Some("hardware.bmc-events-clear")),
            ("/api/1/hardware/server/rack", None, Some("hardware.server-rack")),
            ("/api/1/hardware/server/rate", None, Some("hardware.server-rate")),
        ] {
            for (post, id) in [(false, read), (true, change)] {
                let found = find(REGISTRY, post, path);
                match id {
                    Some(id) => {
                        let Found::Action(action, params) = found else { panic!("{path}") };
                        assert_eq!((action.id(), params.is_empty()), (id, true), "{path}");
                    }
                    None => assert!(matches!(found, Found::WrongMethod), "{path} {post}"),
                }
            }
        }
        // An account's changes name it in the address, as `name`.
        for (path, id) in [
            ("/api/1/hardware/bmc/users/lab-ops/password", "hardware.bmc-user-password"),
            ("/api/1/hardware/bmc/users/lab-ops/on", "hardware.bmc-user-on"),
            ("/api/1/hardware/bmc/users/lab-ops/off", "hardware.bmc-user-off"),
        ] {
            let Found::Action(action, params) = find(REGISTRY, true, path) else {
                panic!("{path}")
            };
            assert_eq!(action.id(), id, "{path}");
            assert_eq!(params.get("name"), Some(&json!("lab-ops")), "{path}");
        }
        for path in [
            "/api/1/hardware/server/",
            "/api/1/hardware/server/rack/x",
            "/api/1/hardware/bmc/users/",
            "/api/1/hardware/bmc/users/lab-ops",
            "/api/1/hardware/bmc/users/lab-ops/remove",
            "/api/1/hardware/bmc/events/clear/x",
            "/api/1/hardware/bmc/boot/next",
            "/api/1/hardware/bmc/lan",
        ] {
            assert!(matches!(find(REGISTRY, false, path), Found::None), "{path}");
            assert!(matches!(find(REGISTRY, true, path), Found::None), "{path}");
        }
    }

    #[test]
    fn a_read_takes_nothing_and_neither_do_the_bmc_s_own_changes() {
        for (id, _, changes, ..) in ACTIONS {
            if changes {
                continue;
            }
            assert!(action(id).fields().is_empty(), "{id}");
            for args in [json!({ "all": true }), json!({ "name": "root" }), json!([1])] {
                assert_eq!(refused(id, args.clone()).0, Kind::BadRequest, "{id} {args}");
            }
        }
        // Nor do the changes that ask the BMC for one thing.
        for id in ["hardware.bmc-clock", "hardware.bmc-reset", "hardware.bmc-events-clear"] {
            assert!(action(id).fields().is_empty(), "{id}");
            assert_eq!(refused(id, json!({ "now": true })).0, Kind::BadRequest, "{id}");
        }
    }

    #[test]
    fn the_next_start_is_from_setup_the_network_or_the_disk_once_and_none_puts_it_back() {
        for device in DEVICES {
            assert_eq!(
                argv("hardware.boot-next", json!({ "device": device })),
                ["bmc", "boot", "next", device],
                "{device}"
            );
        }
        let (_, _, undo) = action("hardware.boot-next").example_values();
        assert_eq!(
            undo,
            Some(Undo { action: "hardware.boot-next", args: json!({ "device": "none" }) })
        );
        // `bmc` also takes cd, which the page does not offer: a server with
        // no drive has nothing to start from there.
        for device in ["cd", "Setup", "pxe", "", "setup "] {
            assert_eq!(
                refused("hardware.boot-next", json!({ "device": device })).0,
                Kind::BadValue,
                "{device:?}"
            );
        }
        let task = action("hardware.boot-next").prepare(json!({ "device": "network" })).unwrap();
        assert_eq!(task.ansible.name, "Choose what the next start starts from: network");
    }

    /// What the BMC's address is given as, with `fields` over a fixed
    /// address with a gateway, checked.
    fn address(fields: Value) -> Value {
        let mut args = json!({
            "mode": "static",
            "address": "10.0.30.41",
            "prefix": 24,
            "gateway": "10.0.30.1",
            "check": true,
        });
        let Value::Object(fields) = fields else { panic!("the fields are an object: {fields}") };
        for (key, value) in fields {
            if value.is_null() {
                args.as_object_mut().unwrap().remove(&key);
            } else {
                args[key.as_str()] = value;
            }
        }
        args
    }

    #[test]
    fn the_bmc_s_address_is_set_fixed_or_from_dhcp_with_the_check_unless_asked_not_to() {
        let said = |fields: Value| argv("hardware.bmc-address", address(fields));
        let head = ["bmc", "lan", "set"];
        assert_eq!(
            said(json!({})),
            [&head[..], &["address", "10.0.30.41/24", "gateway", "10.0.30.1", "--check"]].concat()
        );
        assert_eq!(
            said(json!({ "gateway": null, "check": false })),
            [&head[..], &["address", "10.0.30.41/24"]].concat()
        );
        assert_eq!(
            said(json!({ "address": "192.168.0.120", "prefix": 32, "gateway": null })),
            [&head[..], &["address", "192.168.0.120/32", "--check"]].concat()
        );
        let dhcp = json!({ "mode": "dhcp", "address": null, "prefix": null, "gateway": null });
        assert_eq!(said(dhcp.clone()), [&head[..], &["dhcp", "--check"]].concat());
        let mut unchecked = dhcp;
        unchecked["check"] = json!(false);
        assert_eq!(said(unchecked), [&head[..], &["dhcp"]].concat());
        // A /31's two addresses are both the machines' (RFC 3021).
        for (given, prefix) in [("10.0.30.0", 31), ("10.0.30.1", 31), ("10.0.30.255", 32)] {
            let fields = json!({ "address": given, "prefix": prefix, "gateway": null });
            assert!(action("hardware.bmc-address").prepare(address(fields)).is_ok(), "{given}");
        }
    }

    #[test]
    fn an_address_that_is_no_one_machine_s_or_fields_that_do_not_go_together_are_refused() {
        let end = "Nothing was changed.";
        let why = |fields: Value| refused("hardware.bmc-address", address(fields));
        for given in ["0.0.0.0", "127.0.0.1", "224.0.0.1", "255.255.255.255", "0.1.2.3"] {
            assert_eq!(
                why(json!({ "address": given, "gateway": null })),
                (
                    Kind::BadValue,
                    Some("address"),
                    format!("{given} is not the address of one machine on a network. {end}")
                ),
                "{given}"
            );
        }
        for (given, prefix) in [("10.0.30.0", 24), ("10.0.30.255", 24), ("10.0.30.3", 30)] {
            assert_eq!(
                why(json!({ "address": given, "prefix": prefix, "gateway": null })),
                (
                    Kind::BadValue,
                    Some("address"),
                    format!(
                        "{given} is the network's own address or its broadcast one in /{prefix}. \
                         {end}"
                    )
                ),
                "{given}/{prefix}"
            );
        }
        assert_eq!(
            why(json!({ "gateway": "10.0.31.1" })),
            (
                Kind::BadValue,
                Some("gateway"),
                format!("10.0.31.1 is not on the BMC's network, 10.0.30.41/24. {end}")
            )
        );
        assert_eq!(
            why(json!({ "gateway": "10.0.30.41" })),
            (
                Kind::BadValue,
                Some("gateway"),
                format!("The gateway is another machine than the BMC. {end}")
            )
        );
        assert_eq!(why(json!({ "gateway": "127.0.0.1" })).1, Some("gateway"));
        assert_eq!(
            why(json!({ "address": null })),
            (Kind::BadValue, Some("address"), format!("A fixed address needs the address. {end}"))
        );
        assert_eq!(
            why(json!({ "prefix": null })),
            (
                Kind::BadValue,
                Some("prefix"),
                format!("A fixed address needs its prefix's length. {end}")
            )
        );
        let dhcp = format!("DHCP gives the address, its prefix and the gateway. {end}");
        for (field, fields) in [
            ("address", json!({ "mode": "dhcp" })),
            ("prefix", json!({ "mode": "dhcp", "address": null })),
            ("gateway", json!({ "mode": "dhcp", "address": null, "prefix": null })),
        ] {
            assert_eq!(why(fields), (Kind::BadValue, Some(field), dhcp.clone()), "{field}");
        }
        for fields in [
            json!({ "prefix": 0 }),
            json!({ "prefix": 33 }),
            json!({ "prefix": "24" }),
            json!({ "address": "10.0.30.41/24" }),
            json!({ "address": " 10.0.30.41" }),
            json!({ "address": "fe80::1" }),
            json!({ "address": "010.0.30.41" }),
            json!({ "mode": "fixed" }),
            json!({ "check": null }),
            json!({ "check": "yes" }),
        ] {
            assert!(matches!(why(fields.clone()).0, Kind::BadRequest | Kind::BadValue), "{fields}");
        }
    }

    #[test]
    fn the_address_pattern_takes_what_the_parser_takes_and_no_more() {
        let pattern = |text: &str| {
            let schema = schema(action("hardware.bmc-address").fields());
            let mut args = address(json!({ "gateway": null }));
            args["address"] = json!(text);
            super::super::tests::validate::validate(&schema, &args).is_ok()
        };
        for text in ["10.0.30.41", "0.0.0.0", "255.255.255.255", "1.2.3.4", "192.168.100.200"] {
            assert!(pattern(text), "{text}");
            assert!(text.parse::<std::net::Ipv4Addr>().is_ok(), "{text}");
        }
        for text in
            ["256.0.0.1", "1.2.3", "1.2.3.4.5", "01.2.3.4", "1.2.3.04", "1.2.3.4 ", "a.b.c.d"]
        {
            assert!(!pattern(text), "{text}");
            assert!(text.parse::<std::net::Ipv4Addr>().is_err(), "{text}");
        }
    }

    #[test]
    fn an_account_is_added_with_its_password_on_the_input_and_turned_off_to_undo_it() {
        let args = json!({ "name": "lab-ops", "may": "administer", "password": "pa ss~1" });
        let prepared = action("hardware.bmc-user-add").prepare(args).unwrap();
        assert_eq!(prepared.argv, ["bmc", "users", "add", "lab-ops", "--may", "administer"]);
        assert_eq!(prepared.input.unwrap().bytes(), b"pa ss~1\n");
        // The password is never in the words, the arguments kept, or the task.
        assert_eq!(prepared.args["password"], json!(super::super::secret::SHOWN));
        assert!(!prepared.ansible.name.contains("pa ss"));
        assert_eq!(prepared.ansible.name, "Add a BMC account: lab-ops");
        let (_, _, undo) = action("hardware.bmc-user-add").example_values();
        assert_eq!(
            undo,
            Some(Undo { action: "hardware.bmc-user-off", args: json!({ "name": "lab-ops" }) })
        );
        for may in MAY {
            let args = json!({ "name": "a", "may": may, "password": "x" });
            assert_eq!(argv("hardware.bmc-user-add", args)[5], may, "{may}");
        }
        let prepared = action("hardware.bmc-user-password")
            .prepare(json!({ "name": "root", "password": "calvin-no-more" }))
            .unwrap();
        assert_eq!(prepared.argv, ["bmc", "users", "password", "root"]);
        assert_eq!(prepared.input.unwrap().bytes(), b"calvin-no-more\n");
    }

    #[test]
    fn a_bmc_password_is_one_to_20_printable_ascii_characters() {
        let why = "A BMC password is 1 to 20 letters, digits, spaces and the signs on a US \
                   keyboard. Nothing was done.";
        for id in PASSWORDS {
            let given = |password: Value| {
                let mut args = first_example(id);
                args["password"] = password;
                action(id).prepare(args)
            };
            for password in ["x", " ", "~", "a".repeat(20).as_str(), "P@ss w0rd!\"#$%&'()*+,"] {
                let password = &password[..password.len().min(20)];
                assert!(given(json!(password)).is_ok(), "{id} {password:?}");
            }
            for password in ["caf\u{e9}", "\u{1f511}", "tab\there", "del\u{7f}", "\u{e9}"] {
                let failure = given(json!(password)).unwrap_err();
                assert_eq!(
                    (failure.kind, failure.field, failure.detail.as_str()),
                    (Kind::BadValue, Some("password"), why),
                    "{id} {password:?}"
                );
            }
            for password in [json!("a".repeat(21)), json!(""), json!("a\nb"), json!(7)] {
                assert!(given(password.clone()).is_err(), "{id} {password}");
            }
        }
    }

    #[test]
    fn an_account_s_name_is_one_to_16_letters_digits_and_dots_dashes_and_underscores() {
        let why = "A BMC account's name is 1 to 16 letters, digits and . _ -, starting with a \
                   letter or a digit. Nothing was done.";
        for name in ["root", "ADMIN", "USERID", "a", "7", "lab.ops_2-dc", "x".repeat(16).as_str()] {
            for id in ["hardware.bmc-user-on", "hardware.bmc-user-off"] {
                assert_eq!(argv(id, json!({ "name": name }))[3], name, "{id} {name}");
            }
        }
        let ids = ["hardware.bmc-user-on", "hardware.bmc-user-off", "hardware.bmc-user-password"];
        for name in [
            "-x",
            "--may",
            ".hidden",
            "_x",
            "..",
            "lab ops",
            "lab/ops",
            "a@b",
            "caf\u{e9}",
            "a\nb",
            "",
            "x".repeat(17).as_str(),
        ] {
            for id in ids {
                let mut args = first_example(id);
                args["name"] = json!(name);
                assert_eq!(
                    refused(id, args),
                    (Kind::BadValue, Some("name"), why.into()),
                    "{id} {name:?}"
                );
            }
        }
        for (id, other) in [
            ("hardware.bmc-user-on", "hardware.bmc-user-off"),
            ("hardware.bmc-user-off", "hardware.bmc-user-on"),
        ] {
            let (_, _, undo) = action(id).example_values();
            assert_eq!(undo, Some(Undo { action: other, args: json!({ "name": "lab-ops" }) }));
        }
    }

    #[test]
    fn the_power_limit_and_the_asset_tag_are_set_or_cleared_by_leaving_them_out() {
        assert_eq!(argv("hardware.power-cap", json!({ "watts": 1 })), ["bmc", "power", "cap", "1"]);
        assert_eq!(
            argv("hardware.power-cap", json!({ "watts": 65_535 })),
            ["bmc", "power", "cap", "65535"]
        );
        for args in [json!({}), json!({ "watts": null })] {
            assert_eq!(argv("hardware.power-cap", args), ["bmc", "power", "cap", "off"]);
        }
        for watts in [json!(0), json!(65_536), json!(-1), json!("off"), json!(1.5)] {
            assert!(action("hardware.power-cap").prepare(json!({ "watts": watts })).is_err());
        }
        assert_eq!(
            argv("hardware.asset-tag", json!({ "tag": " Lab #42 ~ " })),
            ["bmc", "asset-tag", " Lab #42 ~ "]
        );
        assert_eq!(argv("hardware.asset-tag", json!({})), ["bmc", "asset-tag", "--none"]);
        // A tag that starts with a dash comes after `--`, so that `bmc`
        // reads it as the tag and never as an option: `--none` clears it.
        assert_eq!(
            argv("hardware.asset-tag", json!({ "tag": "--none" })),
            ["bmc", "asset-tag", "--", "--none"]
        );
        assert_eq!(argv("hardware.asset-tag", json!({ "tag": "-" }))[2..], ["--", "-"]);
        let why = "An asset tag is 1 to 63 letters, digits, spaces and the signs on a US \
                   keyboard. Nothing was changed.";
        for tag in ["", "caf\u{e9}", "a\nb", "a\tb", "x".repeat(64).as_str()] {
            assert_eq!(
                refused("hardware.asset-tag", json!({ "tag": tag })),
                (Kind::BadValue, Some("tag"), why.into()),
                "{tag:?}"
            );
        }
        for id in ["hardware.power-cap", "hardware.asset-tag"] {
            let (_, _, undo) = action(id).example_values();
            assert_eq!(undo, Some(Undo { action: id, args: json!({}) }), "{id}");
        }
    }

    #[test]
    fn the_rack_and_the_rate_are_written_to_the_settings_or_cleared() {
        assert_eq!(
            argv("hardware.server-rack", json!({ "rack": "Raum 2, Reihe B, HE 12" })),
            ["hardware", "server", "set", "rack", "Raum 2, Reihe B, HE 12"]
        );
        assert_eq!(argv("hardware.server-rack", json!({ "rack": "Bâtiment C" }))[4], "Bâtiment C");
        assert_eq!(
            argv("hardware.server-rack", json!({})),
            ["hardware", "server", "set", "rack", "--none"]
        );
        assert_eq!(
            argv("hardware.server-rack", json!({ "rack": "-1 basement" }))[4..],
            ["--", "-1 basement"]
        );
        let why = "A rack location is 1 to 64 characters on one line. Nothing was changed.";
        for rack in ["", "a\nb", "a\tb", "a\u{7f}", "a\u{85}", "\u{e9}".repeat(65).as_str()] {
            assert_eq!(
                refused("hardware.server-rack", json!({ "rack": rack })),
                (Kind::BadValue, Some("rack"), why.into()),
                "{rack:?}"
            );
        }
        // 64 characters, of two bytes each.
        assert!(
            action("hardware.server-rack").prepare(json!({ "rack": "\u{e9}".repeat(64) })).is_ok()
        );

        let rate = |per_kwh: &str| json!({ "per_kwh": per_kwh, "currency": "USD" });
        for per_kwh in ["0.001", "0.25", "1", "12.5", "100", "100.000000", "0.123456"] {
            assert_eq!(
                argv("hardware.server-rate", rate(per_kwh)),
                ["hardware", "server", "set", "rate", per_kwh, "USD"],
                "{per_kwh}"
            );
        }
        assert_eq!(
            argv("hardware.server-rate", json!({})),
            ["hardware", "server", "set", "rate", "--none"]
        );
        let costs = "A kilowatt-hour costs 0.001 to 100, written as 0.25. Nothing was changed.";
        for per_kwh in
            ["0", "0.0009", "100.1", "1000", "0.1234567", ".5", "5.", "1e2", "-1", "0,25", ""]
        {
            let (kind, field, words) = refused("hardware.server-rate", rate(per_kwh));
            assert_eq!(field, Some("per_kwh"), "{per_kwh:?}");
            assert_eq!(kind, Kind::BadValue, "{per_kwh:?}");
            assert_eq!(words, costs, "{per_kwh:?}");
        }
        let currency = "A currency is its three capital letters, such as EUR or USD. Nothing was \
                        changed.";
        for given in ["usd", "US", "USDX", "U5D", "\u{c4}BC"] {
            let args = json!({ "per_kwh": "0.25", "currency": given });
            assert_eq!(
                refused("hardware.server-rate", args),
                (Kind::BadValue, Some("currency"), currency.into()),
                "{given}"
            );
        }
        assert_eq!(
            refused("hardware.server-rate", json!({ "per_kwh": "0.25" })),
            (
                Kind::BadValue,
                Some("currency"),
                "A rate needs its currency. Nothing was changed.".into()
            )
        );
        assert_eq!(
            refused("hardware.server-rate", json!({ "currency": "EUR" })),
            (
                Kind::BadValue,
                Some("per_kwh"),
                "A currency needs the rate in it. Nothing was changed.".into()
            )
        );
        for id in SETTINGS {
            let (_, _, undo) = action(id).example_values();
            assert_eq!(undo, Some(Undo { action: id, args: json!({}) }), "{id}");
        }
    }

    #[test]
    fn the_examples_work_and_the_bad_ones_do_not() {
        for (id, ..) in ACTIONS {
            let (good, bad, undo) = action(id).example_values();
            assert!(!bad.is_empty(), "{id}");
            for args in good {
                assert!(action(id).prepare(args.clone()).is_ok(), "{id} {args}");
            }
            for args in bad {
                assert!(action(id).prepare(args.clone()).is_err(), "{id} {args}");
            }
            // Each undo is a change that takes what it is given.
            if let Some(undo) = undo {
                assert!(action(undo.action).changes(), "{id}");
                assert!(action(undo.action).prepare(undo.args).is_ok(), "{id}");
            }
        }
    }

    #[test]
    fn check_mode_knows_a_rack_and_a_rate_that_are_set_already() {
        let told = |id: &str, args: Value, now: &str, text| {
            let action = action(id);
            (action.settled(&args, now), action.keeps_file(&args, SERVER_SETTINGS, text))
        };
        let rack = |args, now, text| told("hardware.server-rack", args, now, text);
        let rate = |args, now, text| told("hardware.server-rate", args, now, text);
        let same = (Some(true), Some(true));
        let moved = (Some(false), Some(false));

        let file = Some("rack = \"-1 basement\"\nrate = 0.25\ncurrency = \"EUR\"\n");
        let now = "\"-1 basement\"";
        assert_eq!(rack(json!({ "rack": "-1 basement" }), now, file), same);
        assert_eq!(rack(json!({ "rack": "Raum 2" }), now, file), moved);
        assert_eq!(rack(json!({}), now, file), moved);
        assert_eq!(rack(json!({}), "null", None), same);

        let now = "{\"per_kwh\":0.25,\"currency\":\"EUR\"}";
        assert_eq!(rate(json!({ "per_kwh": "0.250", "currency": "EUR" }), now, file), same);
        assert_eq!(rate(json!({ "per_kwh": "0.25", "currency": "USD" }), now, file), moved);
        assert_eq!(rate(json!({}), now, file), moved);
        assert_eq!(rate(json!({}), "null", None), same);
        // The command fails on a file that does not read.
        assert_eq!(rate(json!({}), "null", Some("rate = [\n")), (Some(true), None));
    }
}
