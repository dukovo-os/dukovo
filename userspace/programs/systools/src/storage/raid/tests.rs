// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The verbs of `storage raid`, against a controller's files and a control
//! file that answers from a script.

use std::cell::RefCell;
use std::io::{self, Cursor};
use std::rc::Rc;

use super::*;
use crate::raid::control::fake::Fake;
use crate::raid::control::{Channel, Transaction};
use crate::raid::fixture::Tree;

struct Shared(Rc<Fake>);

impl Channel for Shared {
    fn transact(&self, line: &str) -> io::Result<Transaction> {
        self.0.transact(line)
    }
}

/// A PERC with a RAID 1 in bays 0 and 1, a disk passed through in bay 2,
/// three free disks in bays 3 to 5 and a foreign one in bay 6.
fn server() -> Tree {
    let tree = Tree::new();
    tree.put(
        0,
        "controller",
        "levels raid0,raid1,raid5,raid6,raid10\nmax-disks 32\nmax-spans 8\nstripe-min 65536\n\
         stripe-max 1048576\nforeign 1\n",
    );
    tree.put(0, "volumes", "target=0\tname=data\tlevel=raid1\tsize=1000000\tos=sda\tdisks=10,11\n");
    let mut disks = String::new();
    for (bay, state, extra) in [
        (0, "online", "volume=0"),
        (1, "online", "volume=0"),
        (2, "jbod", "os=sdb"),
        (3, "unconfigured-good", ""),
        (4, "unconfigured-good", ""),
        (5, "unconfigured-good", ""),
        (6, "unconfigured-good", "foreign=yes"),
    ] {
        disks.push_str(&format!(
            "id={}\tenclosure=32\tindex=0\tslot={bay}\tstate={state}\tinterface=sas\tmedia=hdd\t\
             serial=S{bay}\tsize=1000204140544\t{extra}\n",
            bay + 10
        ));
    }
    tree.put(0, "disks", &disks);
    tree
}

struct Run {
    result: Result<i32, Fail>,
    out: String,
    asked: Vec<String>,
}

/// Runs `storage raid` with `words` and `options` on `tree`, with `typed`
/// on standard input and the control file answering as `fake` says.
fn run(
    tree: &Tree,
    words: &[&str],
    options: &[(&'static str, &str)],
    typed: &str,
    fake: Fake,
) -> Run {
    let fake = Rc::new(fake);
    let channel = {
        let fake = fake.clone();
        move |_: u32| -> Box<dyn Channel> { Box::new(Shared(fake.clone())) }
    };
    let mut input = Cursor::new(typed.as_bytes().to_vec());
    let mut out = Vec::new();
    let json = options.iter().any(|(name, _)| *name == "json");
    let options = options
        .iter()
        .filter(|(name, _)| *name != "json")
        .map(|(name, value)| (*name, (*value).to_string()))
        .collect();
    let mut raid = Raid {
        root: tree.path(),
        control: &channel,
        input: &mut input,
        out: &mut out,
        json,
        options: Options::new(options),
    };
    let result = raid.dispatch(words);
    let asked = RefCell::borrow(&fake.asked).clone();
    Run { result, out: String::from_utf8(out).unwrap(), asked }
}

fn ok(run: &Run) -> &str {
    assert!(matches!(run.result, Ok(0)), "{:?} {}", run.result, run.out);
    &run.out
}

fn error(run: &Run) -> &str {
    &run.result.as_ref().unwrap_err().message
}

fn plain(words: &[&str], options: &[(&'static str, &str)]) -> Run {
    run(&server(), words, options, "", Fake::default())
}

#[test]
fn create_asks_for_the_disks_named_and_says_what_was_made() {
    let fake = Fake::default().then(None, "result=done\tvolume=1\tos=sdc\n");
    let made = run(
        &server(),
        &["create"],
        &[("level", "raid5"), ("bays", "3,4,5"), ("name", "scratch"), ("write", "through")],
        "",
        fake,
    );
    assert_eq!(
        made.asked,
        ["create\tlevel=raid5\tdisks=13,14,15\tspans=1\twrite=through\tstart=fast\tname=scratch"]
    );
    let out = ok(&made);
    assert!(out.starts_with("Volume 1 is made as sdc: RAID 5, 1.9T.\n"), "{out}");
    assert!(out.contains("in the background"), "{out}");
    let json = plain(&["create"], &[("level", "0"), ("bays", "3"), ("json", "")]);
    assert_eq!(ok(&json), "{\"format\":1,\"volume\":null,\"os\":null}\n");
}

#[test]
fn create_refuses_what_the_disks_cannot_make_without_asking() {
    for (options, why) in [
        (&[("level", "raid5"), ("bays", "3,4")][..], "RAID 5 takes 3 disks or more"),
        (&[("level", "raid1"), ("bays", "0,1")], "Bay 0 is not ready"),
        (&[("level", "raid0"), ("bays", "6")], "another controller's setup"),
        (&[("level", "raid0"), ("bays", "3,3")], "named twice"),
        (&[("level", "raid0"), ("bays", "9")], "no disk in bay 9"),
        (&[("level", "raid0"), ("bays", "3"), ("size", "2T")], "at most 932G"),
        (&[("level", "raid0"), ("bays", "3"), ("name", "a\tb")], "printable ASCII"),
        (&[("level", "raid0"), ("bays", "3"), ("off", "")], "--off does not go"),
        (&[("bays", "3")], "create needs --level"),
    ] {
        let refused = plain(&["create"], options);
        assert!(error(&refused).contains(why), "{}", error(&refused));
        assert!(refused.asked.is_empty());
    }
}

#[test]
fn what_loses_data_needs_the_name_or_bay_typed() {
    let tree = server();
    for (words, typed, line) in [
        (&["delete", "data"][..], "data", "delete\tvolume=0\tsize=1000000\tname=data"),
        (&["delete", "sda"], "data", "delete\tvolume=0\tsize=1000000\tname=data"),
        (&["offline", "1"], "1", "disk\tdisk=11\tserial=S1\tto=offline"),
        (&["with-raid", "2"], "2", "disk\tdisk=12\tserial=S2\tto=ready"),
        (&["foreign", "clear"], "clear", "clear-foreign"),
    ] {
        let wrong = run(&tree, words, &[], "no\n", Fake::default());
        assert!(error(&wrong).contains("not confirmed"), "{words:?}");
        assert!(wrong.asked.is_empty() && wrong.out.contains(&format!("Type {typed} to go on")));
        assert!(run(&tree, words, &[], "", Fake::default()).asked.is_empty(), "{words:?}");
        let typed = run(&tree, words, &[], &format!("{typed}\n"), Fake::default());
        assert_eq!(typed.asked, [line]);
        let yes = run(&tree, words, &[("yes", "")], "", Fake::default());
        assert_eq!((ok(&yes).contains("Type "), yes.asked), (false, vec![line.to_string()]));
    }
}

/// An answer typed while the volume it is about goes and another takes its
/// number.
struct Slow<'a> {
    tree: &'a Tree,
    typed: Cursor<&'static [u8]>,
}

impl io::Read for Slow<'_> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        self.typed.read(out)
    }
}

impl BufRead for Slow<'_> {
    fn fill_buf(&mut self) -> io::Result<&[u8]> {
        self.tree.put(0, "volumes", "target=0\tname=new\tlevel=raid0\tsize=5000\tdisks=13\n");
        self.typed.fill_buf()
    }

    fn consume(&mut self, taken: usize) {
        self.typed.consume(taken);
    }
}

#[test]
fn a_change_is_asked_of_what_the_person_was_shown() {
    let tree = server();
    let fake = Rc::new(Fake::default());
    let channel = {
        let fake = fake.clone();
        move |_: u32| -> Box<dyn Channel> { Box::new(Shared(fake.clone())) }
    };
    let mut raid = Raid {
        root: tree.path(),
        control: &channel,
        input: &mut Slow { tree: &tree, typed: Cursor::new(b"data\n") },
        out: &mut Vec::new(),
        json: false,
        options: Options::new(Vec::new()),
    };
    raid.dispatch(&["delete", "data"]).unwrap();
    assert_eq!(*fake.asked.borrow(), ["delete\tvolume=0\tsize=1000000\tname=data"]);

    // What another program saw is said with an option.
    for (words, option, why) in [
        (&["delete", "raid0:vol0"][..], ("size", "1000000"), "not a volume of 1000000 bytes"),
        (&["offline", "1"], ("serial", "S7"), "does not have the serial number S7"),
        (&["remove", "1"], ("serial", "S7"), "does not have the serial number S7"),
        (&["spare", "3"], ("serial", "S7"), "does not have the serial number S7"),
    ] {
        let refused = run(&tree, words, &[option, ("yes", "")], "", Fake::default());
        assert!(error(&refused).contains(why), "{}", error(&refused));
        assert!(refused.asked.is_empty(), "{words:?}");
    }
    let right = run(&tree, &["unspare", "3"], &[("serial", "S3")], "", Fake::default());
    assert_eq!(right.asked, ["unspare\tdisk=13\tserial=S3"]);
}

#[test]
fn a_refusal_of_the_kernel_has_its_reason() {
    let fake = Fake::default()
        .then(Some(io::ErrorKind::ResourceBusy), "result=failed\twhy=the volume is in use\n");
    let refused = run(&server(), &["delete", "data"], &[("yes", "")], "", fake);
    assert_eq!(error(&refused), "volume data was not deleted: the volume is in use");
}

#[test]
fn each_verb_sends_its_line() {
    for (words, options, lines) in [
        (&["blink", "3", "4"][..], &[][..], &["blink\tdisk=13,14\tto=on"][..]),
        (&["blink", "data"], &[("off", "")], &["blink\tdisk=10,11\tto=off"]),
        (&["rename", "data", "old"], &[], &["set\tvolume=0\tname=old"]),
        (
            &["cache", "data"],
            &[("write", "back"), ("read", "none"), ("disk-cache", "off")],
            &["set\tvolume=0\twrite=back\tread=none\tdisk-cache=off"],
        ),
        (&["spare", "3"], &[], &["spare\tdisk=13\tserial=S3"]),
        (&["spare", "3"], &[("for", "data")], &["spare\tdisk=13\tserial=S3\tvolume=0"]),
        (&["unspare", "3"], &[], &["unspare\tdisk=13\tserial=S3"]),
        (&["rebuild", "1"], &[], &["disk\tdisk=11\tserial=S1\tto=rebuild"]),
        (&["online", "1"], &[], &["disk\tdisk=11\tserial=S1\tto=online"]),
        (&["without-raid", "3"], &[], &["disk\tdisk=13\tserial=S3\tto=jbod"]),
        (&["remove", "3"], &[], &["power\tdisk=13\tserial=S3\tto=off", "blink\tdisk=13\tto=on"]),
        (&["patrol", "start"], &[], &["patrol\tto=start"]),
        (&["patrol", "stop"], &[], &["patrol\tto=stop"]),
        (
            &["patrol", "schedule", "auto"],
            &[("every", "7d"), ("next", "1h")],
            &["patrol\tmode=auto\tevery=604800\tnext=3600"],
        ),
        (&["foreign", "import"], &[], &["import"]),
    ] {
        let done = plain(words, options);
        ok(&done);
        assert_eq!(done.asked, lines, "{words:?}");
    }
}

#[test]
fn the_volume_without_raid_and_the_import_give_the_sd_names() {
    let fake = Fake::default().then(None, "result=done\tos=sdc\n");
    let without = run(&server(), &["without-raid", "3"], &[("json", "")], "", fake);
    assert_eq!(ok(&without), "{\"format\":1,\"volume\":null,\"os\":\"sdc\"}\n");
    let fake = Fake::default().then(None, "result=done\tvolumes=2\tos=sdd,sdc\n");
    let imported = run(&server(), &["foreign", "import"], &[], "", fake);
    assert!(ok(&imported).starts_with("2 volumes of") && imported.out.contains("as sdc, sdd"));
}

#[test]
fn words_that_are_no_command_are_mistakes_and_nothing_is_asked() {
    for (words, options) in [
        (&["destroy"][..], &[][..]),
        (&["delete"], &[]),
        (&["blink"], &[]),
        (&["patrol", "schedule"], &[]),
        (&["patrol", "schedule", "daily"], &[]),
        (&["patrol", "schedule", "off"], &[("every", "1d")]),
        (&["cache", "data"], &[]),
        (&["rename", "data", "a\tb"], &[]),
        (&["unspare", "3"], &[("json", "")]),
        (&["test", "3", "long"], &[]),
    ] {
        let mistake = plain(words, options);
        assert!(mistake.result.as_ref().unwrap_err().usage, "{words:?}");
        assert!(mistake.asked.is_empty(), "{words:?}");
    }
}

#[test]
fn which_controller_is_said_when_there_are_two() {
    let tree = server();
    tree.put(1, "disks", "id=1\tenclosure=32\tindex=0\tslot=3\tstate=hot-spare\n");
    let unsaid = run(&tree, &["unspare", "3"], &[], "", Fake::default());
    assert!(error(&unsaid).contains("say which with -c"), "{}", error(&unsaid));
    let said = run(&tree, &["unspare", "3"], &[("c", "1")], "", Fake::default());
    assert_eq!(said.asked, ["unspare\tdisk=1"]);
    let named = run(&tree, &["unspare", "raid1:bay3"], &[], "", Fake::default());
    assert_eq!(named.asked, ["unspare\tdisk=1"]);
    let other = run(&tree, &["unspare", "raid1:bay3"], &[("c", "0")], "", Fake::default());
    assert!(other.result.is_err() && other.asked.is_empty());
    let none = run(&tree, &["patrol"], &[("c", "4")], "", Fake::default());
    assert!(error(&none).contains("no controller 4"), "{}", error(&none));
}

#[test]
fn foreign_setups_and_patrol_reads_are_listed() {
    let tree = server();
    tree.put(
        0,
        "foreign",
        "config=0\tname=old\tlevel=raid5\tsize=2000000000\tdisks=16\tmembers=3\tmissing=2\t\
         after=offline\n",
    );
    tree.put(0, "patrol", "mode auto\nevery 604800\nnext-in 7200\nstate stopped\nruns 3\n");
    let listed = run(&tree, &["foreign"], &[], "", Fake::default());
    assert_eq!(
        ok(&listed),
        "Setup 0: old, RAID 5, 1.9G, 3 disks, 2 missing; here: Bay 6; once imported: offline\n"
    );
    let json = run(&tree, &["foreign"], &[("json", "")], "", Fake::default());
    assert!(ok(&json).starts_with("{\"format\":1,\"foreign\":[{\"config\":0,"), "{}", json.out);
    let patrol = run(&tree, &["patrol"], &[], "", Fake::default());
    assert_eq!(
        ok(&patrol),
        "Patrol reads: automatic, every 7 days\n  State: stopped, 3 run so far\n  Next: in 2 h\n"
    );
    let older = plain(&["patrol"], &[]);
    assert_eq!(ok(&older), "Patrol reads: the kernel does not say\n");
    let shown = run(&tree, &[], &[], "", Fake::default());
    assert!(ok(&shown).contains("1 setup of another controller"), "{}", shown.out);
}

#[test]
fn levels_says_what_the_disks_can_make_and_asks_the_controller_nothing() {
    let table = plain(&["levels"], &[("bays", "3,4")]);
    let out = ok(&table);
    assert!(out.starts_with("LEVEL"), "{out}");
    assert!(out.lines().any(|line| line.starts_with("RAID 1 ")), "{out}");
    assert!(out.contains("RAID 5 takes 3 disks or more"), "{out}");
    assert!(table.asked.is_empty());
    let json = plain(&["levels"], &[("bays", "3,4"), ("stripe", "64K"), ("json", "")]);
    assert!(
        ok(&json).starts_with("{\"format\":1,\"levels\":[{\"level\":\"raid0\","),
        "{}",
        json.out
    );
    assert!(error(&plain(&["levels"], &[])).contains("levels needs --bays"));
    assert!(error(&plain(&["levels"], &[("bays", "3,3")])).contains("named twice"));
}

#[test]
fn a_volume_s_number_named_with_its_controller_is_never_taken_for_a_name() {
    let tree = server();
    tree.put(0, "volumes", "target=0\tname=1\tlevel=raid1\ntarget=1\tname=data\tlevel=raid1\n");
    let by_name = run(&tree, &["rename", "1", "x"], &[], "", Fake::default());
    assert_eq!(by_name.asked, ["set\tvolume=0\tname=x"]);
    let by_number =
        run(&tree, &["rename", "raid0:vol1", "x"], &[("write", "back")], "", Fake::default());
    assert_eq!(by_number.asked, ["set\tvolume=1\twrite=back\tname=x"]);
    let deleted = run(&tree, &["delete", "raid0:vol1"], &[], "data\n", Fake::default());
    assert_eq!(deleted.asked, ["delete\tvolume=1\tname=data"]);
}
