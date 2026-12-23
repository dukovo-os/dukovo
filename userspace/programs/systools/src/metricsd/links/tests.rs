// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use super::*;
use crate::optics::{Lane, Limits, Reading};

const DAY: i64 = 86_400;
const START: i64 = 1_766_400_000;

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("metricsd-links-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn module(serial: &str, receive: f64) -> Module {
    let limits = |low_alarm, low_warning, high_warning, high_alarm| {
        Some(Limits { low_alarm, low_warning, high_warning, high_alarm })
    };
    Module {
        is_optical: true,
        what: "10GBASE-SR, 850 nm, 300 m".into(),
        maker: "Intel".into(),
        part: "FTLX8574D3BCV".into(),
        serial: serial.into(),
        revision: "A".into(),
        made: None,
        temperature: Some(Reading { now: 39.0, limits: limits(-13.0, -8.0, 70.0, 75.0) }),
        voltage: None,
        lanes: vec![Lane {
            transmit: Reading { now: -2.5, limits: limits(-9.3, -7.3, -1.0, 0.0) },
            receive: Reading { now: receive, limits: limits(-11.9, -9.9, -1.0, 0.5) },
            bias: Reading { now: 6.0, limits: None },
        }],
    }
}

fn port(up: bool, mbps: u64, module: Option<Module>) -> Port {
    Port { name: "net7".into(), up, mbps, fastest: 25_000, errors: [0; 4], module }
}

fn keys(keeper: &Keeper, bonds: &[Bond]) -> Vec<String> {
    keeper.alerts(bonds).into_iter().map(|alert| alert.key).collect()
}

/// Gives `keeper` one reading of one port with its module read.
fn step(keeper: &mut Keeper, at: i64, port: Port) {
    keeper.take(at, &[port], &[], true).unwrap();
}

#[test]
fn a_reading_past_a_limit_is_an_alert_after_two_readings_in_a_row() {
    let dir = folder("limit");
    let mut keeper = Keeper::new(&dir);
    step(&mut keeper, START, port(true, 10_000, Some(module("a", -10.5))));
    assert!(keys(&keeper, &[]).is_empty());
    step(&mut keeper, START + 3600, port(true, 10_000, Some(module("a", -10.5))));
    let alerts = keeper.alerts(&[]);
    assert_eq!(alerts.len(), 1);
    assert_eq!(alerts[0].key, "net-optics:net7");
    assert_eq!(alerts[0].severity, Severity::Warning);
    assert_eq!(alerts[0].title, "The optical module in net7 reads a receive light of -10.5 dBm");
    assert!(alerts[0].invalid().is_none() && alerts[0].detail.ends_with("(MET-117)"));
    // A restart of metricsd keeps the count, so the alert does not clear and
    // come again.
    let mut again = Keeper::new(&dir);
    step(&mut again, START + 7200, port(true, 10_000, Some(module("a", -12.5))));
    assert_eq!(again.alerts(&[])[0].severity, Severity::Critical);
    step(&mut again, START + 10_800, port(true, 10_000, Some(module("a", -3.0))));
    assert!(keys(&again, &[]).is_empty());
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn light_that_fell_2_db_is_an_alert_only_with_a_week_of_history() {
    let dir = folder("fall");
    let mut keeper = Keeper::new(&dir);
    step(&mut keeper, START, port(true, 10_000, Some(module("a", -3.0))));
    for day in [1, 2] {
        step(&mut keeper, START + day * DAY, port(true, 10_000, Some(module("a", -5.5))));
    }
    assert!(keys(&keeper, &[]).is_empty());
    for hour in [0, 1] {
        step(
            &mut keeper,
            START + 7 * DAY + hour * 3600,
            port(true, 10_000, Some(module("a", -5.5))),
        );
    }
    assert_eq!(keys(&keeper, &[]), ["net-optics:net7"]);
    // Another module starts its own history.
    step(&mut keeper, START + 8 * DAY, port(true, 10_000, Some(module("b", -5.5))));
    assert!(keys(&keeper, &[]).is_empty());
    let kept = Ledger::read(&dir.join(FILE));
    assert_eq!(kept.ports["net7"].light.len(), 1);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn a_cage_with_no_fiber_that_never_had_light_is_no_alert() {
    let dir = folder("dark");
    let mut keeper = Keeper::new(&dir);
    for hour in 0..3 {
        step(&mut keeper, START + hour * 3600, port(false, 0, Some(module("a", DARK))));
    }
    assert!(keys(&keeper, &[]).is_empty());
    // A fiber that was lit and went dark is one.
    step(&mut keeper, START + 4 * 3600, port(true, 10_000, Some(module("a", -3.0))));
    for hour in [5, 6] {
        step(&mut keeper, START + hour * 3600, port(false, 0, Some(module("a", DARK))));
    }
    assert_eq!(keys(&keeper, &[]), ["net-optics:net7"]);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn a_link_slower_than_it_has_run_is_an_alert_and_one_always_slow_is_none() {
    let dir = folder("slow");
    let mut keeper = Keeper::new(&dir);
    for minute in 0..3 {
        keeper.take(START + minute * 60, &[port(true, 1000, None)], &[], false).unwrap();
    }
    assert!(keys(&keeper, &[]).is_empty(), "always 1 Gb/s");
    keeper.take(START + 200, &[port(true, 25_000, None)], &[], false).unwrap();
    keeper.take(START + 260, &[port(true, 1000, None)], &[], false).unwrap();
    assert!(keys(&keeper, &[]).is_empty(), "one reading");
    keeper.take(START + 320, &[port(true, 1000, None)], &[], false).unwrap();
    assert_eq!(keys(&keeper, &[]), ["net-slow:net7"]);
    // After 30 days at this speed, it is the port's own.
    keeper.take(START + 31 * DAY, &[port(true, 1000, None)], &[], false).unwrap();
    assert!(keys(&keeper, &[]).is_empty());
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn a_1_gb_module_is_as_fast_as_it_can_be_at_1_gb() {
    let dir = folder("module-speed");
    let mut keeper = Keeper::new(&dir);
    step(&mut keeper, START, port(true, 10_000, None));
    let mut one_gig = module("a", -6.0);
    one_gig.what = "1000BASE-SX, 850 nm, 550 m".into();
    step(&mut keeper, START + 3600, port(true, 1000, Some(one_gig.clone())));
    step(&mut keeper, START + 7200, port(true, 1000, Some(one_gig)));
    assert!(keys(&keeper, &[]).is_empty());
    assert_eq!(module_mbps("Direct attach copper, 3 m"), 0);
    assert_eq!(module_mbps("10GBASE-SR, 850 nm, 300 m"), 10_000);
    let _ = fs::remove_dir_all(dir);
}

fn bond(ports_up: usize, partners: &[&str], failovers: u64) -> Bond {
    Bond {
        name: "bond0".into(),
        ports: 2,
        ports_up,
        ports_ready: ports_up,
        partners: partners.iter().map(ToString::to_string).collect(),
        failovers,
    }
}

#[test]
fn a_bond_with_no_spare_or_two_partners_is_an_alert_after_two_readings() {
    let dir = folder("bond");
    let mut keeper = Keeper::new(&dir);
    let take = |keeper: &mut Keeper, at, one: &Bond| {
        keeper.take(at, &[], std::slice::from_ref(one), false).unwrap();
        keys(keeper, std::slice::from_ref(one))
    };
    assert!(take(&mut keeper, START, &bond(1, &[], 0)).is_empty());
    assert_eq!(take(&mut keeper, START + 60, &bond(1, &[], 1)), ["net-bond:bond0"]);
    assert!(take(&mut keeper, START + 120, &bond(2, &["a:1"], 1)).is_empty());
    take(&mut keeper, START + 180, &bond(2, &["a:1", "b:1"], 3));
    assert_eq!(take(&mut keeper, START + 240, &bond(2, &["a:1", "b:1"], 3)), ["net-bond:bond0"]);
    // Each time the active port changed, when it was seen.
    let kept = Ledger::read(&dir.join(FILE));
    assert_eq!(kept.bonds["bond0"].failovers, [START + 60, START + 180, START + 180]);
    take(&mut keeper, START + 31 * DAY, &bond(2, &[], 3));
    assert!(Ledger::read(&dir.join(FILE)).bonds["bond0"].failovers.is_empty());
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn errors_are_added_by_the_hour_from_what_the_counters_grew() {
    let dir = folder("errors");
    let mut keeper = Keeper::new(&dir);
    let with = |receive, crc| Port { errors: [receive, crc, 0, 0], ..port(true, 10_000, None) };
    let hour = START - START.rem_euclid(3600);
    for (at, errors) in [(0, 10), (60, 12), (120, 13), (3600, 13), (3660, 14)] {
        keeper.take(hour + at, &[with(errors, errors / 2)], &[], false).unwrap();
    }
    // What the counters said at the first reading is not new.
    let kept = Ledger::read(&dir.join(FILE));
    assert_eq!(kept.ports["net7"].errors, [[hour, 3, 1, 0, 0], [hour + 3600, 1, 1, 0, 0]]);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn the_cards_and_bonds_are_read_from_their_files() {
    let root = folder("sysfs");
    let put = |path: &str, text: &str| {
        let file = root.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    };
    put("lo/link", "loopback\n");
    put("bond0/link", "bond\nport net0\nport net1\n");
    put("bond0/bonding/slaves", "net0 net1\n");
    put("bond0/bonding/failovers", "4\n");
    for (port, mii, partner) in
        [("net0", "up", "00:1e:c9:b4:00:01"), ("net1", "down", "00:00:00:00:00:00")]
    {
        put(&format!("{port}/link"), "card\nmaster bond0\n");
        put(&format!("{port}/bonding_slave/mii_status"), mii);
        put(&format!("{port}/bonding_slave/ad_partner_system"), partner);
    }
    put("net0/carrier", "1\n");
    put("net0/speed", "1000\n");
    put("net0/card", "driver radix-x\nfastest 25000\n");
    put("net0/statistics/rx_errors", "3\n");
    put("net1/speed", "-1\n");
    put("net1/module", "");
    let (ports, bonds) = read(&root, true);
    assert_eq!(ports.len(), 2);
    assert_eq!((ports[0].mbps, ports[0].fastest, ports[0].errors), (1000, 25_000, [3, 0, 0, 0]));
    assert_eq!((ports[1].up, ports[1].mbps, ports[1].module.clone()), (false, 0, None));
    assert_eq!(
        bonds,
        [Bond {
            name: "bond0".into(),
            ports: 2,
            ports_up: 1,
            ports_ready: 1,
            partners: vec!["00:1e:c9:b4:00:01".into()],
            failovers: 4,
        }]
    );
    // With LACP, a port that is up is ready once the switch agreed to it.
    put("net1/bonding_slave/mii_status", "up");
    assert_eq!(read(&root, false).1[0].ports_ready, 2);
    put("bond0/bonding/mode", "802.3ad 4\n");
    put("net0/bonding_slave/state", "active\n");
    put("net1/bonding_slave/state", "backup\n");
    let bond = read(&root, false).1.remove(0);
    assert_eq!((bond.ports_up, bond.ports_ready), (2, 1));
    assert_eq!(bond_trouble(&bond), Some("it has no spare port"));
    let _ = fs::remove_dir_all(root);
}

#[test]
fn a_scrape_says_each_modules_newest_light_and_a_bonds_failovers() {
    let dir = folder("scrape");
    let mut keeper = Keeper::new(&dir);
    let one = |failovers| bond(2, &[], failovers);
    keeper.take(START, &[port(true, 10_000, Some(module("a", -3.0)))], &[one(0)], true).unwrap();
    keeper.take(START + 60, &[port(true, 10_000, None)], &[one(2)], false).unwrap();
    let mut text = String::new();
    crate::metricsd::prometheus::links(&mut text, &Ledger::read(&dir.join(FILE)), START + 120);
    assert!(text.contains("dukovo_optics_receive_dbm{device=\"net7\"} -3\n"), "{text}");
    assert!(text.contains("dukovo_bond_failovers_30d{master=\"bond0\"} 2\n"), "{text}");
    // Light that metricsd has not read for hours is not the module's now.
    let mut later = String::new();
    crate::metricsd::prometheus::links(&mut later, &Ledger::read(&dir.join(FILE)), START + DAY);
    assert!(!later.contains("dukovo_optics_receive_dbm"), "{later}");
    let _ = fs::remove_dir_all(dir);
}
