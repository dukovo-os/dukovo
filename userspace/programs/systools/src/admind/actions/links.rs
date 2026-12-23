// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The networking actions for the ports, their modules, bonds and VLANs
//! (ADR 0518). The area is `network`, as the card settings' is.
//!
//! The reads run `network ports|bonds|optics --json` and, for what
//! metricsd kept of the modules' light, `metrics network --json`. Only the
//! modules are read as an administrator: their memory is root's.
//!
//! A change is an [`Edit`], checked by the command's own checks
//! ([`crate::network::link::check`]) and run as its words, so that the
//! page, the API and the terminal refuse the same values with the same
//! words. With `try` it is tried, in the trial `network`, which
//! `network.keep` and `network.undo` end. A change writes the settings
//! file, which is what the journal compares.

use serde::{Deserialize, Serialize};
use serde_json::json;

use super::trial::{TRY, check_try, refusal, try_words};
use super::{Action, Args, Bad, Examples, Field, Nothing, Runs, Tests, Trial, Undo};
use crate::netd;
use crate::network::link::{self, Bond, BondChange, Edit, HASHES, MODES, RATES};
use crate::network::set::{TRIAL, is_card};

const AREA: &str = "network";

const READ_TESTS: Tests = Tests {
    checks: "admind::actions::links::tests",
    route: "admin-actions",
    same_as_command: "admin-actions",
    browser: "web-console/networking",
    ansible: "web-console/ansible",
};

const CHANGE_TESTS: Tests = Tests {
    checks: "admind::actions::links::tests",
    route: "admin-trials",
    same_as_command: "admin-actions",
    browser: "web-console/networking",
    ansible: "web-console/ansible",
};

/// The most characters of a card's name or MAC address, and of a bond's or
/// VLAN's name.
const CARD_MAX: usize = 17;
const NAME_MAX: usize = 15;
/// Eight ports by their MAC addresses, with a space between them.
const PORTS_MAX: usize = 143;

const CARD_PATTERN: &str = "^[A-Za-z0-9][A-Za-z0-9:._-]*$";
const PORTS_PATTERN: &str = "^[A-Za-z0-9][A-Za-z0-9:._-]*( [A-Za-z0-9][A-Za-z0-9:._-]*)*$";
const NAME_PATTERN: &str = "^[a-z][a-z0-9_-]*$";
const VLAN_PATTERN: &str = "^[a-z][a-z0-9_-]*\\.[0-9]+$";

/// The errors the changes' commands give, as `network set`'s.
const CHANGE_ERRORS: &[&str] =
    &["NET-176", "NET-178", "NET-181", "NET-186", "NET-187", "NET-188", "NET-189"];

const NAME: Field = Field::text(
    "name",
    "The bond's name: small letters, digits, - and _, as bond0.",
    1,
    NAME_MAX,
    Some(NAME_PATTERN),
);
const PORTS: Field = Field::text(
    "ports",
    "The bond's ports, by name or MAC address, with a space between them.",
    1,
    PORTS_MAX,
    Some(PORTS_PATTERN),
);
const MODE: Field = Field::one_of("mode", "How the bond uses its ports.", &MODES);
const HASH: Field = Field::one_of("hash", "What picks a connection's port.", &HASHES);
const RATE: Field = Field::one_of("rate", "How often the switch sends LACP's frames.", &RATES);
const PRIMARY: Field = Field::text(
    "primary",
    "The port the bond sends on while its link is up; none in bond-set prefers none.",
    1,
    CARD_MAX,
    Some(CARD_PATTERN),
);
const CARD: Field = Field::text(
    "card",
    "The card's or bond's name, or a card's MAC address.",
    1,
    CARD_MAX,
    Some(CARD_PATTERN),
);

macro_rules! link_read {
    ($(#[$doc:meta])* $name:ident, $id:literal, $path:literal, $runs:ident, $title:literal,
     $argv:expr) => {
        $(#[$doc])*
        pub struct $name;

        impl Action for $name {
            const ID: &'static str = $id;
            const AREA: &'static str = AREA;
            const CHANGES: bool = false;
            const PATH: &'static str = $path;
            const RUNS: Runs = Runs::$runs;
            const TESTS: Tests = READ_TESTS;
            const TITLE: &'static str = $title;
            type Args = Nothing;

            fn argv(_: &Nothing) -> Vec<String> {
                $argv.map(String::from).to_vec()
            }

            fn examples() -> Examples<Nothing> {
                Examples { good: vec![Nothing {}], bad: vec![json!({ "all": true })], undo: None }
            }
        }
    };
}

link_read!(
    /// `network ports --json`.
    Ports,
    "network.ports",
    "/api/1/network/ports",
    AsThePerson,
    "List the network ports",
    ["network", "ports", "--json"]
);
link_read!(
    /// `network bonds --json`.
    Bonds,
    "network.bonds",
    "/api/1/network/bonds",
    AsThePerson,
    "List the bonds",
    ["network", "bonds", "--json"]
);
link_read!(
    /// `network optics --json`, which reads each module's memory.
    Optics,
    "network.optics",
    "/api/1/network/optics",
    AsAdministrator,
    "Read the optical modules",
    ["network", "optics", "--json"]
);
link_read!(
    /// `metrics network --json`: what metricsd kept of the modules, the
    /// cards' errors and the bonds' failovers.
    History,
    "network.optics-history",
    "/api/1/network/optics-history",
    AsThePerson,
    "Show the modules' history",
    ["metrics", "network", "--json"]
);

/// The command that makes `edit`, tried for `seconds` when given.
fn command(edit: &Edit, seconds: Option<i64>) -> Vec<String> {
    let mut argv = vec!["network".to_string()];
    argv.extend(link::words(edit));
    argv.extend(try_words(seconds));
    argv
}

/// `edit`, checked as the command checks it, and the window.
fn checked(edit: &Edit, seconds: Option<i64>) -> Result<(), Bad> {
    link::check(edit).map_err(|bad| Bad { field: bad.field, why: refusal(&bad.why) })?;
    check_try(seconds).map(|_| ())
}

fn split(words: &str) -> Vec<String> {
    words.split(' ').map(String::from).collect()
}

/// A change of network(5)'s file, which its arguments make.
macro_rules! link_change {
    ($(#[$doc:meta])* $name:ident, $args:ident, $id:literal, $path:literal, $title:literal,
     $subject:ident, $examples:expr) => {
        $(#[$doc])*
        pub struct $name;

        impl Action for $name {
            const ID: &'static str = $id;
            const AREA: &'static str = AREA;
            const CHANGES: bool = true;
            const PATH: &'static str = $path;
            const RUNS: Runs = Runs::AsAdministrator;
            const ERRORS: &'static [&'static str] = CHANGE_ERRORS;
            const TESTS: Tests = CHANGE_TESTS;
            const TITLE: &'static str = $title;
            type Args = $args;

            fn argv(args: &$args) -> Vec<String> {
                command(&args.edit(), args.seconds())
            }

            fn subject(args: &$args) -> Option<String> {
                Some(args.$subject.clone())
            }

            fn files(_: &$args) -> Vec<String> {
                vec![netd::SETTINGS.to_string()]
            }

            fn trial(args: &$args) -> Option<Trial> {
                args.seconds().map(|_| Trial::Begins(TRIAL))
            }

            fn examples() -> Examples<$args> {
                $examples
            }
        }
    };
}

/// The arguments of a change: the fields it has, and the edit they make.
macro_rules! arguments {
    ($name:ident, [$($field:expr),*], |$args:ident| $edit:expr, $seconds:expr) => {
        impl $name {
            fn edit(&self) -> Edit {
                let $args = self;
                $edit
            }

            fn seconds(&self) -> Option<i64> {
                let read: fn(&$name) -> Option<i64> = $seconds;
                read(self)
            }
        }

        impl Args for $name {
            const FIELDS: &'static [Field] = &[$($field),*];

            fn check(&self) -> Result<(), Bad> {
                checked(&self.edit(), self.seconds())
            }
        }
    };
}

/// What `network bond add` takes.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct NewBond {
    pub name: String,
    pub ports: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hash: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rate: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub primary: Option<String>,
    #[serde(default, rename = "try", skip_serializing_if = "Option::is_none")]
    pub seconds: Option<i64>,
}

arguments!(
    NewBond,
    [NAME, PORTS, MODE.optional(), HASH.optional(), RATE.optional(), PRIMARY.optional(), TRY],
    |args| Edit::BondAdd(Bond {
        name: args.name.clone(),
        ports: split(&args.ports),
        mode: args.mode.clone().unwrap_or_else(|| MODES[0].to_string()),
        hash: args.hash.clone(),
        rate: args.rate.clone(),
        primary: args.primary.clone(),
    }),
    |args| args.seconds
);

link_change!(
    /// `network bond add`.
    BondAdd,
    NewBond,
    "network.bond-add",
    "/api/1/network/bonds",
    "Add a bond",
    name,
    Examples {
        good: vec![NewBond {
            name: "bond0".into(),
            ports: "net1 net2".into(),
            mode: Some("802.3ad".into()),
            hash: Some("layer3+4".into()),
            rate: Some("fast".into()),
            primary: None,
            seconds: Some(30),
        }],
        bad: vec![
            json!({ "name": "net9", "ports": "net1" }),
            json!({ "name": "bond0", "ports": "net1 net1" }),
            json!({ "name": "bond0", "ports": "net1", "mode": "both" }),
            json!({ "name": "bond0", "ports": "net1", "mode": "802.3ad", "primary": "net1" }),
            json!({ "name": "bond0", "ports": "net1", "try": 5 }),
            json!({ "name": "bond0" }),
        ],
        undo: Some(Undo { action: "network.undo", args: json!({}) }),
    }
);

/// What `network bond set` takes.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ChangedBond {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ports: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hash: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rate: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub primary: Option<String>,
    #[serde(default, rename = "try", skip_serializing_if = "Option::is_none")]
    pub seconds: Option<i64>,
}

arguments!(
    ChangedBond,
    [
        NAME,
        PORTS.optional(),
        MODE.optional(),
        HASH.optional(),
        RATE.optional(),
        PRIMARY.optional(),
        TRY
    ],
    |args| Edit::BondSet(BondChange {
        name: args.name.clone(),
        ports: args.ports.as_deref().map(split),
        mode: args.mode.clone(),
        hash: args.hash.clone(),
        rate: args.rate.clone(),
        primary: args.primary.clone(),
    }),
    |args| args.seconds
);

link_change!(
    /// `network bond set`.
    BondSet,
    ChangedBond,
    "network.bond-set",
    "/api/1/network/bonds/{name}/set",
    "Change a bond",
    name,
    Examples {
        good: vec![ChangedBond {
            name: "bond0".into(),
            ports: Some("net1 net2".into()),
            mode: Some("active-backup".into()),
            hash: None,
            rate: None,
            primary: Some("net1".into()),
            seconds: Some(30),
        }],
        bad: vec![
            json!({ "name": "bond0" }),
            json!({ "name": "bond0", "hash": "layer4" }),
            json!({ "name": "bond0", "ports": "net1 net1" }),
            json!({ "name": "Bond0", "mode": "802.3ad" }),
        ],
        undo: Some(Undo { action: "network.undo", args: json!({}) }),
    }
);

/// A bond or a VLAN to take away.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Gone {
    pub name: String,
    #[serde(default, rename = "try", skip_serializing_if = "Option::is_none")]
    pub seconds: Option<i64>,
}

/// A VLAN to take away: its name has a dot, so the edit differs.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct GoneVlan {
    pub name: String,
    #[serde(default, rename = "try", skip_serializing_if = "Option::is_none")]
    pub seconds: Option<i64>,
}

arguments!(Gone, [NAME, TRY], |args| Edit::BondRemove(args.name.clone()), |args| args.seconds);
arguments!(
    GoneVlan,
    [Field::text("name", "The VLAN's name, as bond0.20.", 1, NAME_MAX, Some(VLAN_PATTERN)), TRY],
    |args| Edit::VlanRemove(args.name.clone()),
    |args| args.seconds
);

link_change!(
    /// `network bond remove`.
    BondRemove,
    Gone,
    "network.bond-remove",
    "/api/1/network/bonds/{name}/remove",
    "Remove a bond",
    name,
    Examples {
        good: vec![Gone { name: "bond0".into(), seconds: Some(30) }],
        bad: vec![json!({ "name": "net0" }), json!({ "name": "bond0", "try": 5 }), json!({})],
        undo: Some(Undo { action: "network.undo", args: json!({}) }),
    }
);

/// A VLAN to make.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct NewVlan {
    pub parent: String,
    pub number: i64,
    #[serde(default, rename = "try", skip_serializing_if = "Option::is_none")]
    pub seconds: Option<i64>,
}

arguments!(
    NewVlan,
    [
        Field::text("parent", "The card or bond the VLAN is on.", 1, NAME_MAX, Some(NAME_PATTERN)),
        Field::number("number", "The VLAN's number.", 1, 4094),
        TRY
    ],
    |args| Edit::VlanAdd {
        parent: args.parent.clone(),
        // Out of range is refused by the check, which 0 is.
        number: u16::try_from(args.number).unwrap_or(0),
    },
    |args| args.seconds
);

link_change!(
    /// `network vlan add`.
    VlanAdd,
    NewVlan,
    "network.vlan-add",
    "/api/1/network/vlans",
    "Add a VLAN",
    parent,
    Examples {
        good: vec![NewVlan { parent: "net1".into(), number: 20, seconds: Some(30) }],
        bad: vec![
            json!({ "parent": "net1", "number": 0 }),
            json!({ "parent": "net1", "number": 4095 }),
            json!({ "parent": "bond0.20", "number": 2 }),
            json!({ "parent": "net1" }),
        ],
        undo: Some(Undo { action: "network.undo", args: json!({}) }),
    }
);

link_change!(
    /// `network vlan remove`.
    VlanRemove,
    GoneVlan,
    "network.vlan-remove",
    "/api/1/network/vlans/{name}/remove",
    "Remove a VLAN",
    name,
    Examples {
        good: vec![GoneVlan { name: "net1.20".into(), seconds: Some(30) }],
        bad: vec![json!({ "name": "net1" }), json!({ "name": "net1.5000" }), json!({})],
        undo: Some(Undo { action: "network.undo", args: json!({}) }),
    }
);

/// A card's longest packet.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Longest {
    pub card: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mtu: Option<i64>,
    #[serde(default, rename = "try", skip_serializing_if = "Option::is_none")]
    pub seconds: Option<i64>,
}

arguments!(
    Longest,
    [
        CARD,
        Field::number("mtu", "The bytes; left out for the card's own default.", 1280, 65_535)
            .optional(),
        TRY
    ],
    |args| Edit::Mtu {
        card: args.card.clone(),
        // What does not fit is out of range, which the check refuses.
        mtu: args.mtu.map(|mtu| u32::try_from(mtu).unwrap_or(0)),
    },
    |args| args.seconds
);

link_change!(
    /// `network mtu`.
    Mtu,
    Longest,
    "network.mtu",
    "/api/1/network/cards/{card}/mtu",
    "Set a card's MTU",
    card,
    Examples {
        good: vec![Longest { card: "net0".into(), mtu: Some(1500), seconds: Some(30) }],
        bad: vec![
            json!({ "card": "net0", "mtu": 100 }),
            json!({ "card": "net0", "mtu": 70_000 }),
            json!({ "card": "../x" }),
        ],
        undo: Some(Undo { action: "network.undo", args: json!({}) }),
    }
);

/// Whether a card says who the machine is.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Says {
    pub card: String,
    pub says: bool,
}

arguments!(
    Says,
    [CARD, Field::flag("says", "Whether the card says who the machine is, over LLDP.")],
    |args| Edit::Lldp { card: args.card.clone(), says: args.says },
    |_| None
);

link_change!(
    /// `network lldp`, which takes effect at once.
    Lldp,
    Says,
    "network.lldp",
    "/api/1/network/cards/{card}/lldp",
    "Say who the machine is on a card",
    card,
    Examples {
        good: vec![Says { card: "net0".into(), says: true }],
        bad: vec![json!({ "card": "net0" }), json!({ "card": "../x", "says": true })],
        undo: Some(Undo { action: "network.lldp", args: json!({ "card": "net0", "says": false }) }),
    }
);

/// A port whose lights to blink.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Light {
    pub port: String,
    pub seconds: i64,
}

/// The longest the kernel blinks a port's lights.
const BLINK_MOST: i64 = 3600;

impl Args for Light {
    const FIELDS: &'static [Field] = &[
        Field::text("port", "The port's name.", 1, CARD_MAX, Some(CARD_PATTERN)),
        Field::number("seconds", "How long to blink; 0 stops.", 0, BLINK_MOST),
    ];

    fn check(&self) -> Result<(), Bad> {
        if !is_card(&self.port) {
            let why =
                "A port is named by 1 to 15 letters, digits, ., - and _, or by its MAC address";
            return Err(Bad { field: "port", why: refusal(why) });
        }
        if !(0..=BLINK_MOST).contains(&self.seconds) {
            let why = format!("Lights blink for at most {BLINK_MOST} seconds");
            return Err(Bad { field: "seconds", why: refusal(&why) });
        }
        Ok(())
    }
}

/// `network blink`: blinks a port's lights, which changes no settings.
pub struct Blink;

impl Action for Blink {
    const ID: &'static str = "network.blink";
    const AREA: &'static str = AREA;
    const CHANGES: bool = true;
    const PATH: &'static str = "/api/1/network/ports/{port}/blink";
    const RUNS: Runs = Runs::AsAdministrator;
    const TESTS: Tests = Tests { route: "admin-actions", ..CHANGE_TESTS };
    const TITLE: &'static str = "Blink a port's lights";
    type Args = Light;

    fn argv(args: &Light) -> Vec<String> {
        let how_long = match args.seconds {
            0 => "stop".to_string(),
            seconds => seconds.to_string(),
        };
        vec!["network".into(), "blink".into(), args.port.clone(), how_long]
    }

    fn subject(args: &Light) -> Option<String> {
        Some(args.port.clone())
    }

    fn examples() -> Examples<Light> {
        Examples {
            good: vec![Light { port: "net0".into(), seconds: 30 }],
            bad: vec![
                json!({ "port": "net0" }),
                json!({ "port": "net0", "seconds": 3601 }),
                json!({ "port": "-x", "seconds": 1 }),
            ],
            undo: Some(Undo {
                action: "network.blink",
                args: json!({ "port": "net0", "seconds": 0 }),
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;
    use crate::admind::actions::{REGISTRY, Registered};

    fn action(id: &str) -> &'static dyn Registered {
        *REGISTRY.iter().find(|action| action.id() == id).unwrap()
    }

    fn argv(id: &str, args: Value) -> Vec<String> {
        action(id).prepare(args).unwrap().argv
    }

    fn words(line: &str) -> Vec<&str> {
        line.split(' ').collect()
    }

    #[test]
    fn the_reads_ask_the_commands_for_json() {
        for (id, line) in [
            ("network.ports", "network ports --json"),
            ("network.bonds", "network bonds --json"),
            ("network.optics", "network optics --json"),
            ("network.optics-history", "metrics network --json"),
        ] {
            assert_eq!(argv(id, json!({})), words(line), "{id}");
        }
        // Only the modules' memory is root's.
        for id in ["network.ports", "network.bonds", "network.optics-history"] {
            assert_eq!(action(id).runs(), Runs::AsThePerson, "{id}");
        }
        assert_eq!(action("network.optics").runs(), Runs::AsAdministrator);
    }

    #[test]
    fn a_change_runs_the_words_of_the_command_with_the_window_last() {
        let cases = [
            (
                "network.bond-add",
                json!({ "name": "bond0", "ports": "net1 net2", "try": 120 }),
                "network bond add bond0 net1 net2 mode active-backup --try 120",
            ),
            (
                "network.bond-set",
                json!({ "name": "bond0", "primary": "none" }),
                "network bond set bond0 primary none",
            ),
            (
                "network.bond-remove",
                json!({ "name": "bond0", "try": 30 }),
                "network bond remove bond0 --try 30",
            ),
            (
                "network.vlan-add",
                json!({ "parent": "bond0", "number": 20 }),
                "network vlan add bond0 20",
            ),
            ("network.vlan-remove", json!({ "name": "bond0.20" }), "network vlan remove bond0.20"),
            ("network.mtu", json!({ "card": "net0" }), "network mtu net0 default"),
            ("network.mtu", json!({ "card": "net0", "mtu": 9000 }), "network mtu net0 9000"),
            ("network.lldp", json!({ "card": "net0", "says": true }), "network lldp net0 yes"),
            ("network.blink", json!({ "port": "net4", "seconds": 300 }), "network blink net4 300"),
            ("network.blink", json!({ "port": "net4", "seconds": 0 }), "network blink net4 stop"),
        ];
        for (id, args, line) in cases {
            assert_eq!(argv(id, args), words(line), "{id}");
        }
    }

    #[test]
    fn a_value_that_cannot_work_is_refused_on_its_field_in_the_commands_words() {
        let bad = |edit: &Edit| link::check(edit).unwrap_err();
        let fault = action("network.vlan-add")
            .prepare(json!({ "parent": "a-very-long-nm", "number": 20 }))
            .unwrap_err();
        let said = bad(&Edit::VlanAdd { parent: "a-very-long-nm".into(), number: 20 });
        assert_eq!(said.field, "parent");
        assert_eq!(fault.detail, refusal(&said.why));
        for (id, args) in [
            ("network.bond-add", json!({ "name": "net0", "ports": "net1" })),
            ("network.bond-add", json!({ "name": "bond0", "ports": "net1 mode" })),
            ("network.bond-set", json!({ "name": "bond0", "ports": "--try" })),
        ] {
            assert!(action(id).prepare(args.clone()).is_err(), "{id} {args}");
        }
    }

    #[test]
    fn a_change_of_the_settings_names_the_file_and_the_blink_names_none() {
        for action in ["network.bond-add", "network.lldp", "network.mtu"].map(action) {
            let good = action.example_values().0.remove(0);
            assert_eq!(action.prepare(good).unwrap().files, [netd::SETTINGS]);
        }
        let blink = action("network.blink").prepare(json!({ "port": "net0", "seconds": 1 }));
        assert!(blink.unwrap().files.is_empty());
    }
}
