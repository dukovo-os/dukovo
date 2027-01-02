// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use super::group::Members;
use super::item::{self, About};
use super::lifecycle::{Day, Expiry, LifecycleChange};
use super::managed::{AiActions, Allows, Installs, Places, RulesChange, Window};
use super::request::{
    Answer, BlockedEntry, CONTINUE, Choice, ClientsWork, DriveLock, HelpEnded, HelpEvent, HelpKept,
    HelpProof, HelpStarted, INSTALL_FIELD_MAX, InstallCheck, JOB_TEXT_MAX, KeepRunning, Kind,
    Launched, Mode, Opens, PLAN_WHAT_MOST, PLAN_WORDS_MAX, PROMPT_SHOWN_MAX, PlanWords, PressAsked,
    Prompt, Prompted, Question, REQUEST_MAX, Relay, Request, SSH_COMMAND_MAX, SshProof, SshRun,
    StartedFor, TerminalShows, WorkWaits, ended, ended_status, signal, stopped, stopped_signal,
};
use super::security_keys::{KeyKind, KeyUse};
use super::*;

const PASSWD_TEXT: &str = "root:x:0:0:root:/:/system/commands/nukesh
# a note an administrator left
alice:x:1000:1000:Alice Liddell:/users/alice:/system/commands/nukesh
broken line
";

#[test]
fn files_keep_what_they_do_not_read() {
    let mut users = users(PASSWD_TEXT);
    assert_eq!(users.entries().count(), 2);
    let alice = users.entries().find(|u| u.name == "alice").unwrap();
    assert_eq!((alice.uid, alice.gid, alice.full_name.as_str()), (1000, 1000, "Alice Liddell"));
    assert!(alice.is_person() && !users.entries().next().unwrap().is_person());
    users.push(User {
        name: "bob".into(),
        uid: 1001,
        gid: 1001,
        full_name: String::new(),
        home: "/users/bob".into(),
        shell: SHELL.into(),
    });
    assert_eq!(
        users.text(),
        format!("{PASSWD_TEXT}bob:x:1001:1001::/users/bob:/system/commands/nukesh\n")
    );
}

#[test]
fn groups_and_administrators() {
    let mut groups = groups("root:x:0:\nadmins:x:10:alice,carol\nbob:x:1001:\n");
    let group = |name: &str| groups.entries().find(|g| g.name == name).cloned().unwrap();
    assert_eq!(group("admins").members, ["alice", "carol"]);
    assert!(group("bob").members.is_empty());
    let user = |name: &str, uid| User {
        name: name.into(),
        uid,
        gid: uid,
        full_name: String::new(),
        home: String::new(),
        shell: String::new(),
    };
    assert!(is_admin(&user("alice", 1000), &groups));
    assert!(is_admin(&user("root", 0), &groups));
    assert!(!is_admin(&user("bob", 1001), &groups));
    groups.entries_mut().find(|g| g.name == "admins").unwrap().members.push("bob".into());
    assert!(is_admin(&user("bob", 1001), &groups));
    assert!(groups.text().contains("admins:x:10:alice,carol,bob\n"));
}

#[test]
fn new_accounts_take_the_lowest_free_number() {
    let users = users("root:x:0:0::/:/bin/sh\na:x:1000:1000::/users/a:/bin/sh\n");
    let groups = groups("root:x:0:\na:x:1000:\nstaff:x:1001:\n");
    assert_eq!(free_number(&users, &groups, &[]), Some(1002));
    // A removed account's number is never given again.
    let retired = retired("1002:carol:2026-10-31\nbroken\n1003:dave:2026-10-31\n");
    assert_eq!(retired, [1002, 1003]);
    assert_eq!(free_number(&users, &groups, &retired), Some(1004));
}

#[test]
fn new_accounts_never_take_a_guests_number() {
    let none = users("root:x:0:0::/:/bin/sh\n");
    let no_groups = groups("root:x:0:\n");
    // Every number below the guests' block gone: none is left to give.
    let below: Vec<u32> = (FIRST_USER..guest::FIRST).collect();
    assert_eq!(free_number(&none, &no_groups, &below), None);
    let all_but_last: Vec<u32> = (FIRST_USER..guest::FIRST - 1).collect();
    assert_eq!(free_number(&none, &no_groups, &all_but_last), Some(guest::FIRST - 1));
}

#[test]
fn removing_accounts() {
    let mut users = users(
        "root:x:0:0::/:/bin/sh\nalice:x:1000:1000::/users/alice:/bin/sh\n\
         bob:x:1001:1001::/users/bob:/bin/sh\n",
    );
    let mut groups = groups("admins:x:10:alice,bob\nalice:x:1000:\nbob:x:1001:\nstaff:x:50:bob\n");
    let bob = remove(&mut users, &mut groups, "bob").unwrap();
    assert_eq!((bob.uid, bob.home.as_str()), (1001, "/users/bob"));
    assert_eq!(users.entries().map(|u| u.name.as_str()).collect::<Vec<_>>(), ["root", "alice"]);
    assert_eq!(groups.text(), "admins:x:10:alice\nalice:x:1000:\nstaff:x:50:\n");
    assert!(remove(&mut users, &mut groups, "bob").unwrap_err().contains("no account bob"));
    assert_eq!(retired_line(bob.uid, &bob.name, "2026-10-31"), "1001:bob:2026-10-31\n");
}

#[test]
fn renaming_accounts() {
    let mut users =
        users("alice:x:1000:1000:Alice:/users/alice:/bin/sh\nbob:x:1001:1001::/data/bob:/bin/sh\n");
    let mut groups = groups("admins:x:10:alice\nalice:x:1000:\nbob:x:1001:alice\n");
    let (before, after) = rename(&mut users, &mut groups, "alice", "ally").unwrap();
    assert_eq!((before.home.as_str(), after.home.as_str()), ("/users/alice", "/users/ally"));
    assert_eq!((after.uid, after.full_name.as_str()), (1000, "Alice"));
    assert_eq!(groups.text(), "admins:x:10:ally\nally:x:1000:\nbob:x:1001:ally\n");
    // A home elsewhere stays where it is.
    let (_, bob) = rename(&mut users, &mut groups, "bob", "robert").unwrap();
    assert_eq!(bob.home, "/data/bob");
    for (name, new, why) in [
        ("ally", "robert", "an account robert"),
        ("ally", "admins", "a group admins"),
        ("ally", "Ally", "cannot be a name"),
        ("carol", "caz", "no account carol"),
    ] {
        assert!(rename(&mut users, &mut groups, name, new).unwrap_err().contains(why), "{new}");
    }
}

#[test]
fn administrators_come_and_go() {
    let mut groups = groups("alice:x:1000:\n");
    set_admin(&mut groups, "alice", false).unwrap();
    assert_eq!(groups.text(), "alice:x:1000:\n");
    set_admin(&mut groups, "alice", true).unwrap();
    set_admin(&mut groups, "alice", true).unwrap();
    set_admin(&mut groups, "bob", true).unwrap();
    assert_eq!(groups.text(), "alice:x:1000:\nadmins:x:10:alice,bob\n");
    set_admin(&mut groups, "alice", false).unwrap();
    assert_eq!(groups.text(), "alice:x:1000:\nadmins:x:10:bob\n");
    let mut taken = self::groups("staff:x:10:\n");
    assert!(set_admin(&mut taken, "alice", true).unwrap_err().contains("another group"));
}

#[test]
fn a_system_group_stays_within_the_line_the_c_library_reads() {
    // 15 members of 32 characters fill "admins:x:10:" to 506 bytes.
    let names: Vec<String> = (0..16).map(|n| format!("{}{n:x}", "a".repeat(31))).collect();
    let mut groups = groups("");
    for name in &names[..15] {
        set_admin(&mut groups, name, true).unwrap();
    }
    let before = groups.clone();
    assert_eq!(before.text().len(), 507);
    let refused = set_admin(&mut groups, &names[15], true).unwrap_err();
    assert!(
        refused.starts_with("the group file's line for admins would be 540 bytes"),
        "{refused}"
    );
    assert_eq!(groups, before);
    // A member there already, and one taken out, change no length check.
    set_admin(&mut groups, &names[0], true).unwrap();
    set_admin(&mut groups, &names[0], false).unwrap();
    assert_eq!(groups.entries().next().unwrap().members.len(), 14);
}

#[test]
fn the_names_of_the_systems_groups_are_no_accounts() {
    let mut users = users(
        "root:x:0:0:root:/:/system/commands/nukesh
",
    );
    let mut groups = groups(
        "root:x:0:
",
    );
    for name in ["console", "elevate-without-password", "nobody", "nogroup"] {
        let refused = add(&mut users, &mut groups, name, "", false, &[]).unwrap_err();
        assert_eq!(
            refused,
            format!("{name} is kept for the system's own groups: choose another name")
        );
    }
    add(&mut users, &mut groups, "alice", "", false, &[]).unwrap();
    let refused = rename(&mut users, &mut groups, "alice", "console").unwrap_err();
    assert!(refused.contains("kept for the system's own groups"), "{refused}");
    assert_eq!(groups.text(), "root:x:0:\nalice:x:1000:\n");
}

#[test]
fn names_show_on_one_line() {
    assert_eq!(shown("alice"), "alice");
    assert_eq!(shown("x\n<86>spark: forged"), "x?<86>spark: forged");
    assert_eq!(shown("\u{1b}[2J\r\t"), "?[2J??");
    assert_eq!(shown(&"é".repeat(100)).chars().count(), SHOWN_MAX);
}

#[test]
fn an_administrator_may_elevate_without_a_password_as_a_cloud_account_does() {
    let mut groups = groups("admins:x:10:alice,bob\ncarol:x:1002:\n");
    let user = |name: &str, uid: u32| User {
        name: name.into(),
        uid,
        gid: uid,
        full_name: String::new(),
        home: format!("/users/{name}"),
        shell: SHELL.into(),
    };
    let (alice, carol) = (user("alice", 1000), user("carol", 1002));
    assert!(!elevates_without_password(&alice, &groups));
    set_without_password(&mut groups, "alice", true).unwrap();
    set_without_password(&mut groups, "carol", true).unwrap();
    assert_eq!(
        groups.text(),
        "admins:x:10:alice,bob\ncarol:x:1002:\nelevate-without-password:x:11:alice,carol\n"
    );
    assert!(elevates_without_password(&alice, &groups));
    // Only an administrator elevates at all.
    assert!(!elevates_without_password(&carol, &groups));
    set_without_password(&mut groups, "alice", false).unwrap();
    assert!(!elevates_without_password(&alice, &groups));
}

#[test]
fn adding_accounts() {
    let mut users = users("root:x:0:0:root:/:/system/commands/nukesh\n");
    let mut groups = groups("root:x:0:\n");
    let alice = add(&mut users, &mut groups, "alice", "Alice Liddell", true, &[]).unwrap();
    assert_eq!((alice.uid, alice.gid, alice.home.as_str()), (1000, 1000, "/users/alice"));
    let bob = add(&mut users, &mut groups, "bob", "", false, &[]).unwrap();
    assert_eq!(bob.uid, 1001);
    assert!(is_admin(&alice, &groups) && !is_admin(&bob, &groups));
    assert_eq!(groups.text(), "root:x:0:\nadmins:x:10:alice\nalice:x:1000:\nbob:x:1001:\n");
    assert!(users.text().ends_with(
        "alice:x:1000:1000:Alice Liddell:/users/alice:/system/commands/nukesh\n\
         bob:x:1001:1001::/users/bob:/system/commands/nukesh\n"
    ));
    for (name, full_name) in
        [("alice", ""), ("root", ""), ("admins", ""), ("Eve", ""), ("eve", "a:b")]
    {
        assert!(add(&mut users, &mut groups, name, full_name, false, &[]).is_err(), "{name}");
    }
    // The administrators' number taken by another group: no account.
    let mut groups = self::groups("staff:x:10:\n");
    assert!(
        add(&mut users, &mut groups, "carol", "", true, &[]).unwrap_err().contains("another group")
    );
}

#[test]
fn services_get_accounts_of_their_own() {
    let mut users = users("root:x:0:0:root:/:/system/commands/nukesh\n");
    let mut groups = groups("root:x:0:\nstaff:x:100:\n");
    let home = "/shared/services/org.example.web";
    // The lowest free number from 100, past a group's and a retired one.
    let web =
        add_service(&mut users, &mut groups, "web", "org.example.web", home, &[101], None).unwrap();
    assert_eq!((web.uid, web.gid, web.shell.as_str()), (102, 102, NO_SHELL));
    assert!(web.is_service() && !web.is_person());
    assert!(users.text().ends_with(
        "web:x:102:102:org.example.web:/shared/services/org.example.web:/system/commands/false\n"
    ));
    // Again, the same: kept; another home, or a person's name: refused.
    let again =
        add_service(&mut users, &mut groups, "web", "org.example.web", home, &[], None).unwrap();
    assert_eq!(again, web);
    assert!(
        add_service(&mut users, &mut groups, "web", "x", "/shared/services/x", &[], None).is_err()
    );
    add(&mut users, &mut groups, "alice", "", false, &[]).unwrap();
    assert!(add_service(&mut users, &mut groups, "alice", "x", home, &[], None).is_err());
    assert_eq!(add(&mut users, &mut groups, "bob", "", false, &[]).unwrap().uid, 1001);
}

#[test]
fn a_removed_service_account_comes_back_to_its_number() {
    let mut users = users("root:x:0:0:root:/:/system/commands/nukesh\n");
    let mut groups = groups("root:x:0:\nstaff:x:100:\n");
    let home = "/shared/services/org.example.web/web";
    let retired_text = "150:web:2026-11-20\n151:web-socket:2026-11-20\n152:db:2026-11-20\n";
    let retired = retired(retired_text);
    assert_eq!(retired_as(retired_text, "web"), [150]);
    let web = add_service(&mut users, &mut groups, "web", "x", home, &retired, Some(150)).unwrap();
    assert_eq!((web.uid, web.gid), (150, 150));
    assert!(groups.text().contains("web:x:150:\n"));
    // A number someone has now, or one outside a service's range: a new one.
    let other = "/shared/services/org.example.db/db";
    let db = add_service(&mut users, &mut groups, "db", "x", other, &retired, Some(150)).unwrap();
    assert_eq!(db.uid, 101);
    let home = "/shared/services/org.example.mail/mail";
    let mail =
        add_service(&mut users, &mut groups, "mail", "x", home, &retired, Some(1000)).unwrap();
    assert_eq!(mail.uid, 102);
}

#[test]
fn a_socket_group_is_its_bundles_and_goes_with_the_service() {
    let mut users = users("root:x:0:0:root:/:/system/commands/nukesh\n");
    let mut groups = groups("root:x:0:\nstaff:x:100:\n");
    let home = "/shared/services/org.example.web";
    // No account of the bundle yet: nothing to make a group for.
    assert!(add_socket_group(&users, &mut groups, "web-socket", "org.example.web", &[]).is_err());
    add_service(&mut users, &mut groups, "web", "A service of org.example.web", home, &[], None)
        .unwrap();
    add_service(
        &mut users,
        &mut groups,
        "other",
        "A service of org.example.other",
        home,
        &[],
        None,
    )
    .unwrap();
    // A number from a service's range, no members; again, the same.
    let gid = add_socket_group(&users, &mut groups, "web-socket", "org.example.web", &[]).unwrap();
    assert!((FIRST_SERVICE..=LAST_SERVICE).contains(&gid));
    assert!(groups.text().contains(&format!("web-socket:x:{gid}:\n")));
    assert_eq!(
        add_socket_group(&users, &mut groups, "web-socket", "org.example.web", &[]).unwrap(),
        gid
    );
    // Another bundle's, a name that is no socket's, a person's group.
    assert!(add_socket_group(&users, &mut groups, "web-socket", "org.example.other", &[]).is_err());
    assert!(add_socket_group(&users, &mut groups, "web", "org.example.web", &[]).is_err());
    assert!(add_socket_group(&users, &mut groups, "other-socket", "org.example.web", &[]).is_err());
    groups.push(Group { name: "other-socket".into(), gid: 1500, members: Vec::new() });
    assert!(
        add_socket_group(&users, &mut groups, "other-socket", "org.example.other", &[]).is_err()
    );
    // It is the account's socket group, whose number is retired with it.
    let web = users.entries().find(|u| u.name == "web").unwrap().clone();
    assert_eq!(socket_group_of(&web, &groups).map(|g| g.gid), Some(gid));
    // Not root's, which has none, nor other's, whose group of that name
    // has a person's number.
    let root = users.entries().find(|u| u.name == "root").unwrap().clone();
    assert!(socket_group_of(&root, &groups).is_none());
    let other = users.entries().find(|u| u.name == "other").unwrap().clone();
    assert!(socket_group_of(&other, &groups).is_none());
    // It goes with its service's account, and not another's.
    remove(&mut users, &mut groups, "web").unwrap();
    assert!(!groups.text().contains("web-socket"));
    assert!(groups.text().contains("other-socket"));
}

#[test]
fn password_lines() {
    let table = passwords("alice:$argon2id$v=19$x:\nbob::\ncarol:!:19000:0:99999:7:::\n");
    let hashes: Vec<(&str, &str)> =
        table.entries().map(|p| (p.name.as_str(), p.hash.as_str())).collect();
    assert_eq!(hashes, [("alice", "$argon2id$v=19$x"), ("bob", ""), ("carol", "!")]);
    // Fields after the hash, as /etc/shadow's, are not kept: authd
    // writes none.
    assert_eq!(table.text(), "alice:$argon2id$v=19$x:\nbob::\ncarol:!:\n");
    // A disabled account keeps its password behind the mark.
    let mut alice = table.entries().next().unwrap().clone();
    assert!(!alice.is_disabled());
    alice.set_disabled(true);
    alice.set_disabled(true);
    assert_eq!((alice.hash.as_str(), alice.own_hash()), ("!$argon2id$v=19$x", "$argon2id$v=19$x"));
    assert!(alice.is_disabled());
    alice.set_disabled(false);
    assert_eq!(alice.hash, "$argon2id$v=19$x");
    let carol = table.entries().nth(2).unwrap();
    assert!(carol.is_disabled() && carol.own_hash().is_empty());
}

#[test]
fn names() {
    for good in ["alice", "_build", "x", "mary-jane", "j.r", "user2"] {
        assert_eq!(check_name(good), Ok(()), "{good}");
    }
    for bad in ["", "Alice", "2fast", "-x", "a b", "a:b", "été", "a/b", &"a".repeat(33), "help"] {
        assert!(check_name(bad).is_err(), "{bad}");
    }
    assert!(check_full_name("Alice Liddell, Room 2").is_ok());
    assert!(check_full_name("a:b").is_err() && check_full_name("a\nb").is_err());
}

#[test]
fn passwords_get_warnings_and_no_rules() {
    assert!(password_warning("alice", "").unwrap().contains("anyone at this machine"));
    assert!(password_warning("alice", "abc").unwrap().contains("3 characters"));
    assert_eq!(password_warning("alice", "correct horse"), None);
    // Characters, not bytes.
    assert!(password_warning("alice", "ééééééé").is_some());
    assert_eq!(password_warning("alice", "éééééééé"), None);
}

#[test]
fn requests_go_and_come_back() {
    let requests = vec![
        Request::Check { name: "alice".into(), password: b"s3cret".to_vec() },
        Request::Passwd { name: "alice".into(), current: Vec::new(), new: b"new".to_vec() },
        Request::Add {
            name: "bob".into(),
            full_name: "Bob Smith".into(),
            kind: Kind::Administrator,
            password: b"\xffnot utf-8".to_vec(),
            lifecycle: LifecycleChange::default(),
        },
        Request::Add {
            name: "dana".into(),
            full_name: String::new(),
            kind: Kind::Standard,
            password: Vec::new(),
            lifecycle: LifecycleChange::default(),
        },
        Request::Add {
            name: "dana".into(),
            full_name: "Dana".into(),
            kind: Kind::Managed(vec!["chase".into(), "alice".into()]),
            password: b"her secret".to_vec(),
            lifecycle: LifecycleChange::default(),
        },
        Request::NeedsOwner,
        Request::Owner { name: "chase".into(), full_name: String::new(), password: Vec::new() },
        Request::Reset { name: "alice".into(), password: b"queen of hearts".to_vec() },
        Request::Reset { name: "alice".into(), password: Vec::new() },
        Request::Session {
            name: "alice".into(),
            password: b"s3cret".to_vec(),
            term: "linux".into(),
            command: None,
            console: None,
        },
        Request::Session {
            name: "alice".into(),
            password: b"s3cret".to_vec(),
            term: "linux".into(),
            command: Some("report failure".into()),
            console: None,
        },
        Request::Session {
            name: "alice".into(),
            password: b"s3cret".to_vec(),
            term: "linux".into(),
            command: None,
            console: Some(2),
        },
        Request::Session {
            name: "alice".into(),
            password: b"s3cret".to_vec(),
            term: "linux".into(),
            command: Some("report failure".into()),
            console: Some(12),
        },
        Request::Elevate {
            mode: Mode::Command,
            password: None,
            ask: false,
            term: "linux".into(),
            directory: b"/users/alice".to_vec(),
            display: b"/tmp/runtime-1000/wayland-0".to_vec(),
            language: vec!["LANG=C.UTF-8".into()],
            command: vec![b"dmesg".to_vec(), b"--".to_vec(), b"\xff".to_vec()],
        },
        Request::Elevate {
            mode: Mode::Login,
            password: Some(Vec::new()),
            ask: false,
            term: String::new(),
            directory: b"/".to_vec(),
            display: Vec::new(),
            language: Vec::new(),
            command: Vec::new(),
        },
        Request::Elevate {
            mode: Mode::Shell,
            password: None,
            ask: true,
            term: "linux".into(),
            directory: b"/".to_vec(),
            display: Vec::new(),
            language: Vec::new(),
            command: Vec::new(),
        },
        Request::Administrator { asked: r#""look""#.into(), password: None },
        Request::Presses,
        Request::Pressed { id: 7, window: Some(0) },
        Request::Pressed { id: 7, window: Some(u64::MAX) },
        Request::Pressed { id: u64::MAX, window: None },
        Request::Left { window: Some(3) },
        Request::Left { window: None },
        Request::ClientsWork(ClientsWork::Waits),
        Request::ClientsWork(ClientsWork::GoesOn),
        Request::ClientsWork(ClientsWork::Ends),
        Request::Files { asked: r#"{"allow":{"program":412}}"#.into(), password: None },
        Request::Drives { asked: r#"{"eject":{"name":"A\nB c"}}"#.into(), typed: None },
        Request::Unlock { password: Some(b"s3cret".to_vec()), ask: false },
        Request::Unlock { password: None, ask: false },
        Request::Unlock { password: None, ask: true },
        Request::Forget,
        Request::Prompts { screen: false },
        Request::Prompts { screen: true },
        Request::Prompted { id: 7, typed: Prompted::Password(b"s3cret".to_vec()) },
        Request::Prompted { id: 0, typed: Prompted::Password(Vec::new()) },
        Request::Prompted {
            id: 12,
            typed: Prompted::DriveKey { key: b"s3cret".to_vec(), keep: true },
        },
        Request::Prompted { id: 13, typed: Prompted::DriveKey { key: Vec::new(), keep: false } },
        Request::Prompted { id: u64::MAX, typed: Prompted::Cancelled },
        Request::Prompted { id: 8, typed: Prompted::Elsewhere },
        Request::Prompted { id: 9, typed: Prompted::Chose(Choice::Once) },
        Request::Prompted { id: 10, typed: Prompted::Chose(Choice::Always) },
        Request::Prompted { id: 11, typed: Prompted::Chose(Choice::Never) },
        Request::Choose {
            terminal: "pts/1".into(),
            login: 0,
            name: "alice".into(),
            question: Question::Warning,
            text: "Notes asks to: use all of your files".into(),
        },
        Request::Choose {
            terminal: "none".into(),
            login: 412,
            name: "alice".into(),
            question: Question::Permission,
            text: "Notes asks to: use the camera".into(),
        },
        Request::Disable { name: "bob".into() },
        Request::Enable { name: "bob".into() },
        Request::StepsOf { name: "bob".into() },
        Request::StepsReset { name: "bob".into() },
        Request::TokenRemoveOf { name: "bob".into(), token: "ansible".into() },
        Request::SecurityKeys { name: "bob".into() },
        Request::SecurityKeys { name: String::new() },
        Request::SecurityKeyAdd {
            name: "bob".into(),
            password: b"s3cret".to_vec(),
            kind: KeyKind::SecurityKey,
            label: "Blue key".into(),
            uses: KeyUse::ALL.to_vec(),
            pin: Vec::new(),
            card_key: Vec::new(),
        },
        Request::SecurityKeyAdd {
            name: "bob".into(),
            password: Vec::new(),
            kind: KeyKind::Card,
            label: "Work".into(),
            uses: vec![KeyUse::Elevate],
            pin: b"123456".to_vec(),
            card_key: vec![48, 0, 255],
        },
        Request::SecurityKeyRemove { name: "bob".into(), number: 3 },
        Request::KeyProof { name: "bob".into(), purpose: KeyUse::SignIn, pin: b"1234".to_vec() },
        Request::EndSession { name: "bob".into(), session: 4123, kill: false },
        Request::EndSession { name: "bob".into(), session: 4123, kill: true },
        Request::Remove { name: "bob".into() },
        Request::Service {
            name: "web".into(),
            whose: "org.example.web".into(),
            home: "/shared/services/org.example.web".into(),
        },
        Request::SocketGroup { name: "web-socket".into(), whose: "org.example.web".into() },
        Request::Rename { name: "bob".into(), new: "robert".into() },
        Request::GroupAdd { name: "family".into(), members: vec!["alice".into(), "bob".into()] },
        Request::GroupAdd { name: "family".into(), members: Vec::new() },
        Request::GroupRemove { name: "family".into() },
        Request::GroupRename { name: "family".into(), new: "household".into() },
        Request::GroupMembers {
            name: "family".into(),
            change: Members::Set(vec!["alice".into(), "bob".into()]),
        },
        Request::GroupMembers { name: "family".into(), change: Members::Set(Vec::new()) },
        Request::GroupMembers {
            name: "family".into(),
            change: Members::Change { add: vec!["carol".into()], remove: vec!["bob".into()] },
        },
        Request::Set {
            name: "bob".into(),
            full_name: Some("Bob Smith".into()),
            admin: None,
            without_password: None,
            console: None,
            jobs_signed_out: None,
            managers: None,
            lifecycle: LifecycleChange::default(),
        },
        Request::Set {
            name: "bob".into(),
            full_name: Some(String::new()),
            admin: Some(true),
            without_password: None,
            console: None,
            jobs_signed_out: None,
            managers: None,
            lifecycle: LifecycleChange::default(),
        },
        Request::Set {
            name: "bob".into(),
            full_name: None,
            admin: Some(false),
            without_password: None,
            console: None,
            jobs_signed_out: None,
            managers: None,
            lifecycle: LifecycleChange::default(),
        },
        Request::Set {
            name: "bob".into(),
            full_name: None,
            admin: None,
            without_password: Some(true),
            console: None,
            jobs_signed_out: None,
            managers: None,
            lifecycle: LifecycleChange::default(),
        },
        Request::Set {
            name: "bob".into(),
            full_name: None,
            admin: None,
            without_password: None,
            console: Some(true),
            jobs_signed_out: None,
            managers: None,
            lifecycle: LifecycleChange::default(),
        },
        Request::Set {
            name: "bob".into(),
            full_name: None,
            admin: None,
            without_password: None,
            console: None,
            jobs_signed_out: Some(false),
            managers: None,
            lifecycle: LifecycleChange::default(),
        },
        Request::Set {
            name: "bob".into(),
            full_name: None,
            admin: None,
            without_password: None,
            console: None,
            jobs_signed_out: Some(true),
            managers: None,
            lifecycle: LifecycleChange::default(),
        },
        Request::Job {
            owner: "alice".into(),
            label: "crontab alice".into(),
            folder: "/users/alice".into(),
            command: "backup --quiet".into(),
            environment: vec!["SHELL=/bin/sh".into(), "A=b=c".into()],
        },
        Request::Job {
            owner: "root".into(),
            label: "at 12".into(),
            folder: "/".into(),
            command: "echo hi\nsleep 1\n".into(),
            environment: Vec::new(),
        },
        Request::KeepRunning,
        Request::SetKeepRunning { chosen: Some(true) },
        Request::SetKeepRunning { chosen: Some(false) },
        Request::SetKeepRunning { chosen: None },
        Request::SshFailed {
            connection: "2001:db8::7 51234 2001:db8::1 22".into(),
            name: "root".into(),
        },
        Request::SshFailed {
            connection: "192.0.2.7 51234 192.0.2.1 22".into(),
            name: String::new(),
        },
        Request::Blocked,
        Request::Unblock { address: "2001:db8:4:7::/64".into() },
        Request::NeverBlock { network: "192.168.1.0/24".into(), remove: false },
        Request::NeverBlock { network: "192.168.1.0/24".into(), remove: true },
        Request::HelpStart {
            minutes: 60,
            key: None,
            open_ssh: false,
            term: "xterm-256color".into(),
            password: Vec::new(),
        },
        Request::HelpStart {
            minutes: 30,
            key: Some(b"\0\0\0\x0bssh-ed25519".to_vec()),
            open_ssh: true,
            term: "linux".into(),
            password: b"her secret".to_vec(),
        },
        Request::HelpEnd,
        Request::HelpLog { id: None },
        Request::HelpLog { id: Some("k7q2mx".into()) },
        Request::HelpAllowElevate { password: b"her secret".to_vec() },
        Request::SshHelpKey { key: b"\0\0\0\x0bssh-ed25519".to_vec() },
        Request::SshHelpEnded { id: "k7q2mx".into() },
        Request::SshHelp {
            connection: "192.0.2.7 51234 192.0.2.1 22".into(),
            proof: HelpProof::Code("KQ7RM2XW9HTP4BZE".into()),
        },
        Request::SshHelp {
            connection: "192.0.2.7 51234 192.0.2.1 22".into(),
            proof: HelpProof::Key { signed: vec![0, 0, 0, 32, 0xff], signature: vec![1, 2] },
        },
        Request::SharePassword {
            name: "alice".into(),
            current: b"s3cret".to_vec(),
            new: Some(b"for windows".to_vec()),
        },
        Request::SharePassword { name: "alice".into(), current: Vec::new(), new: None },
        Request::ShareSignIn {
            from: "192.0.2.7".into(),
            negotiate: b"NTLMSSP\0\x01".to_vec(),
            challenge: Vec::new(),
            authenticate: vec![0, 0xff, 0x80],
        },
        Request::EndShares,
        Request::SshKey { name: "alice".into(), key: b"\0\0\0\x0bssh-ed25519".to_vec() },
        Request::SshPassword {
            connection: "192.0.2.7 51234 192.0.2.1 22".into(),
            name: "alice".into(),
            password: b"s3cret with spaces".to_vec(),
        },
        Request::SshSession {
            connection: "192.0.2.7 51234 192.0.2.1 22".into(),
            name: "alice".into(),
            proof: SshProof::Key { signed: vec![0, 0, 0, 32, 0xff], signature: vec![1, 2] },
            term: "xterm-256color".into(),
            run: SshRun::Shell,
            language: vec!["LANG=C.UTF-8".into(), "LC_TIME=en_GB.UTF-8".into()],
        },
        Request::SshSession {
            connection: "::1 40000 ::1 22".into(),
            name: "alice".into(),
            proof: SshProof::Key { signed: Vec::new(), signature: Vec::new() },
            term: String::new(),
            run: SshRun::Command(b"ls -l 'my files'".to_vec()),
            language: Vec::new(),
        },
        Request::SshSession {
            connection: String::new(),
            name: "alice".into(),
            proof: SshProof::Ticket(vec![7; request::SSH_TICKET_LENGTH]),
            term: String::new(),
            run: SshRun::Command(Vec::new()),
            language: Vec::new(),
        },
        Request::SshSession {
            connection: "a 1 b 22".into(),
            name: "alice".into(),
            proof: SshProof::Ticket(vec![0xab; request::SSH_TICKET_LENGTH]),
            term: String::new(),
            run: SshRun::Sftp,
            language: Vec::new(),
        },
        Request::SshSession {
            connection: "a 1 b 22".into(),
            name: "alice".into(),
            proof: SshProof::Key { signed: vec![1], signature: vec![2] },
            term: String::new(),
            run: SshRun::Forward,
            language: Vec::new(),
        },
        Request::SshEnded { ticket: vec![0xcd; request::SSH_TICKET_LENGTH] },
        Request::KeyringSet { name: "git https://example.org".into(), secret: vec![0, 1, 255] },
        Request::KeyringItems,
        Request::SshAgentServes { process: 1 << 40 },
        Request::KeyringItem { name: "a password".into() },
        Request::KeyringItemSet {
            name: "a password".into(),
            about: About {
                details: [("site".to_owned(), "example.org".to_owned())].into(),
                ..About::new(item::Kind::Password, 0)
            },
            secret: Some(vec![0, 1, 255]),
        },
        Request::KeyringItemSet {
            name: "a note".into(),
            about: About::new(item::Kind::Note, 0),
            secret: None,
        },
        Request::KeyringGet { name: "x".into() },
        Request::KeyringList,
        Request::KeyringRemove { name: "x".into() },
        Request::KeyringUnlock { password: b"pw".to_vec() },
        Request::KeyringLock,
        Request::KerberosTickets { uid: 1000 },
    ];
    for request in requests {
        assert_eq!(Request::decode(&request.encode()), Ok(request));
    }
    for request in managed_requests() {
        assert_eq!(Request::decode(&request.encode()), Ok(request));
    }
    assert_eq!(
        Request::Check { name: "a".into(), password: b"b".to_vec() }.encode(),
        b"check\0a\0b\0"
    );
    assert_eq!(Request::NeedsOwner.encode(), b"needs-owner\0");
    // A session's command is one more field; a request without it, as
    // older sign-in programs send, still starts a shell.
    let session = |command: Option<&str>, console| Request::Session {
        name: "alice".into(),
        password: b"pw".to_vec(),
        term: "linux".into(),
        command: command.map(String::from),
        console,
    };
    let plain = session(None, None);
    assert_eq!(plain.encode(), b"session\0alice\0pw\0linux\0");
    assert_eq!(Request::decode(b"session\0alice\0pw\0linux\0"), Ok(plain));
    let reporting = session(Some("report failure"), None);
    assert_eq!(reporting.encode(), b"session\0alice\0pw\0linux\0report failure\0");
    assert_eq!(Request::decode(b"session\0alice\0pw\0linux\0report failure\0"), Ok(reporting));
    // A console's number is one field more, after the command's, which
    // is there and empty when the session runs the shell.
    let at_console = session(None, Some(2));
    assert_eq!(at_console.encode(), b"session\0alice\0pw\0linux\0\x002\0");
    assert_eq!(Request::decode(b"session\0alice\0pw\0linux\0\x002\0"), Ok(at_console));
    let reporting_there = session(Some("report failure"), Some(12));
    assert_eq!(reporting_there.encode(), b"session\0alice\0pw\0linux\0report failure\x0012\0");
    // An empty command alone, a console's number that is none, and a
    // field after it are no request.
    assert!(Request::decode(b"session\0alice\0pw\0linux\0\0").is_err());
    assert!(Request::decode(b"session\0alice\0pw\0linux\0a\0b\0").is_err());
    assert!(Request::decode(b"session\0alice\0pw\0linux\0\0\0").is_err());
    assert!(Request::decode(b"session\0alice\0pw\0linux\0\0-1\0").is_err());
    assert!(Request::decode(b"session\0alice\0pw\0linux\0\x002\x003\0").is_err());
    assert_eq!(
        Request::Reset { name: "alice".into(), password: b"pw".to_vec() }.encode(),
        b"reset\0alice\0pw\0"
    );
    let elevate = Request::Elevate {
        mode: Mode::Shell,
        password: Some(b"pw".to_vec()),
        ask: true,
        term: "linux".into(),
        directory: b"/x".to_vec(),
        display: b"/d/wayland-0".to_vec(),
        language: vec!["LANG=C".into()],
        command: vec![b"id".to_vec()],
    };
    // A password typed is sent whatever `ask` says.
    assert_eq!(
        elevate.encode(),
        b"elevate\0shell\0password\0pw\0linux\0/x\0/d/wayland-0\0LANG=C\0--\0id\0"
    );
    assert_eq!(Request::Unlock { password: None, ask: true }.encode(), b"unlock\0ask\0\0");
    assert_eq!(Request::Disable { name: "bob".into() }.encode(), b"disable\0bob\0");
    assert_eq!(Request::StepsOf { name: "bob".into() }.encode(), b"steps-of\0bob\0");
    assert_eq!(
        Request::TokenRemoveOf { name: "bob".into(), token: "ansible".into() }.encode(),
        b"token-remove-of\0bob\0ansible\0"
    );
    assert_eq!(
        Request::EndSession { name: "bob".into(), session: 4123, kill: false }.encode(),
        b"end-session\0bob\x004123\0hang-up\0"
    );
    // A secret goes in hexadecimal, so that it may hold any byte.
    assert_eq!(
        Request::KeyringSet { name: "a b".into(), secret: b"\0z".to_vec() }.encode(),
        b"keyring-set\0a b\x00007a\0"
    );
    assert_eq!(
        Request::Rename { name: "bob".into(), new: "rob".into() }.encode(),
        b"rename\0bob\0rob\0"
    );
    // A group's members go joined by commas, as a managed account's
    // managers do.
    assert_eq!(
        Request::GroupAdd { name: "family".into(), members: vec!["alice".into(), "bob".into()] }
            .encode(),
        b"group-add\0family\0alice,bob\0"
    );
    assert_eq!(
        Request::GroupMembers {
            name: "family".into(),
            change: Members::Change { add: vec!["carol".into()], remove: Vec::new() },
        }
        .encode(),
        b"group-members\0family\0change\0carol\0\0"
    );
    assert_eq!(
        Request::decode(b"group-members\0family\0set\0alice,,bob\0"),
        Ok(Request::GroupMembers {
            name: "family".into(),
            change: Members::Set(vec!["alice".into(), "bob".into()]),
        })
    );
    for malformed in [
        &b"group-add\0family\0"[..],
        b"group-remove\0family\0x\0",
        b"group-rename\0family\0",
        b"group-members\0family\0add\0bob\0",
        b"group-members\0family\0set\0bob\0x\0",
        b"group-members\0family\0change\0bob\0",
    ] {
        assert!(Request::decode(malformed).is_err(), "{malformed:?}");
    }
    assert_eq!(
        Request::Set {
            name: "bob".into(),
            full_name: Some("Bob".into()),
            admin: Some(false),
            without_password: None,
            console: None,
            jobs_signed_out: None,
            managers: None,
            lifecycle: LifecycleChange::default(),
        }
        .encode(),
        b"set\0bob\0full-name\0Bob\0admin\0no\0"
    );
    assert_eq!(
        Request::Set {
            name: "bob".into(),
            full_name: None,
            admin: None,
            without_password: None,
            console: Some(false),
            jobs_signed_out: None,
            managers: None,
            lifecycle: LifecycleChange::default(),
        }
        .encode(),
        b"set\0bob\0console\0no\0"
    );
    assert_eq!(
        Request::Prompted { id: 12, typed: Prompted::Password(b"pw".to_vec()) }.encode(),
        b"prompted\x0012\0password\0pw\0"
    );
    assert_eq!(
        Request::Prompted { id: 3, typed: Prompted::Chose(Choice::Always) }.encode(),
        b"prompted\x003\0always\0\0"
    );
    let choose = Request::Choose {
        terminal: "pts/2".into(),
        login: 7,
        name: "bob".into(),
        question: Question::Grant,
        text: "Give Notes".into(),
    };
    assert_eq!(choose.encode(), b"choose\0pts/2\x007\0bob\0grant\0Give Notes\0");
    assert_eq!(Request::Prompts { screen: false }.encode(), b"prompts\0");
    assert_eq!(Request::Prompts { screen: true }.encode(), b"prompts\0screen\0");
    assert_eq!(
        Request::ShareSignIn {
            from: "::1".into(),
            negotiate: vec![0x4e, 0],
            challenge: vec![0xab],
            authenticate: Vec::new(),
        }
        .encode(),
        b"share-signin\0::1\x004e00\0ab\0\0"
    );
    assert_eq!(
        Request::SharePassword { name: "bob".into(), current: b"pw".to_vec(), new: None }.encode(),
        b"share-password\0bob\0pw\0clear\0\0"
    );
    assert_eq!(
        Request::SshKey { name: "bob".into(), key: vec![0, 0xab] }.encode(),
        b"ssh-key\0bob\x0000ab\0"
    );
    let ssh = Request::SshSession {
        connection: "a 1 b 22".into(),
        name: "bob".into(),
        proof: SshProof::Key { signed: vec![1], signature: vec![2] },
        term: "linux".into(),
        run: SshRun::Command(b"id".to_vec()),
        language: vec!["LANG=C".into()],
    };
    assert_eq!(
        ssh.encode(),
        b"ssh-session\0a 1 b 22\0bob\0key\x0001\x0002\0linux\0command\0id\0LANG=C\0"
    );
    let ticket = "ab".repeat(request::SSH_TICKET_LENGTH);
    let sftp = Request::SshSession {
        connection: "a 1 b 22".into(),
        name: "bob".into(),
        proof: SshProof::Ticket(vec![0xab; request::SSH_TICKET_LENGTH]),
        term: String::new(),
        run: SshRun::Sftp,
        language: Vec::new(),
    };
    assert_eq!(
        sftp.encode(),
        format!("ssh-session\0a 1 b 22\0bob\0ticket\0{ticket}\0\0\0subsystem\0sftp\0").as_bytes()
    );
    let forward = Request::SshSession {
        connection: "a 1 b 22".into(),
        name: "bob".into(),
        proof: SshProof::Ticket(vec![0xab; request::SSH_TICKET_LENGTH]),
        term: String::new(),
        run: SshRun::Forward,
        language: Vec::new(),
    };
    assert_eq!(
        forward.encode(),
        format!("ssh-session\0a 1 b 22\0bob\0ticket\0{ticket}\0\0\0forward\0\0").as_bytes()
    );
    assert_eq!(
        Request::SshPassword {
            connection: "a 1 b 22".into(),
            name: "bob".into(),
            password: b"pw".to_vec()
        }
        .encode(),
        b"ssh-password\0a 1 b 22\0bob\0pw\0"
    );
    // A password over SSH is not shown, nor a ticket.
    let password = Request::SshPassword {
        connection: "a 1 b 22".into(),
        name: "bob".into(),
        password: b"hunter2".to_vec(),
    };
    assert!(!format!("{password:?}").contains("hunter2"));
    assert!(!format!("{sftp:?}").contains("abab"));
    // A ticket of another length, a ticket with a second field, or a
    // subsystem other than SFTP is no request.
    let short = "ab".repeat(request::SSH_TICKET_LENGTH - 1);
    for bad in [
        format!("ssh-session\0a\0bob\0ticket\0{short}\0\0\0shell\0\0"),
        format!("ssh-session\0a\0bob\0ticket\0{ticket}\0ab\0\0shell\0\0"),
        format!("ssh-session\0a\0bob\0password\0{ticket}\0\0\0shell\0\0"),
        format!("ssh-session\0a\0bob\0ticket\0{ticket}\0\0\0subsystem\0netconf\0"),
        format!("ssh-session\0a\0bob\0ticket\0{ticket}\0\0\0subsystem\0\0"),
        format!("ssh-session\0a\0bob\0ticket\0{ticket}\0\0\0forward\0x\0"),
        format!("ssh-ended\0{short}\0"),
        format!("ssh-ended\0{ticket}\0x\0"),
        "ssh-password\0a\0bob\0".to_string(),
    ] {
        assert!(Request::decode(bad.as_bytes()).is_err(), "{bad:?}");
    }
    // A question with a line break, an empty field or a kind authd does
    // not know is no request.
    for bad in [
        &b"choose\0pts/2\0bob\0grant\0a\nb\0"[..],
        b"choose\0pts/2\0bob\0grant\0\0",
        b"choose\0\0bob\0grant\0x\0",
        b"choose\0pts/2\0bob\0maybe\0x\0",
        b"prompted\x003\0sometimes\0\0",
        b"prompted\x003\0always\0x\0",
        b"share-password\0bob\0pw\0clear\0x\0",
        b"share-password\0bob\0pw\0keep\0x\0",
        b"share-signin\0x\0abc\0\0\0",
        b"share-signin\0x\0zz\0\0\0",
        b"end-shares\0x\0",
        // A key or signature that is not hexadecimal; a shell with a
        // command, or a kind of session there is not; a language setting
        // that is not one; a command too long.
        b"ssh-key\0bob\0zz\0",
        b"ssh-key\0bob\0",
        b"ssh-session\0a\0bob\0key\0zz\0\0linux\0shell\0\0",
        b"ssh-session\0a\0bob\0key\0\0\0linux\0shell\0id\0",
        b"ssh-session\0a\0bob\0key\0\0\0linux\0exec\0id\0",
        b"ssh-session\0a\0bob\0key\0\0\0linux\0shell\0\0LANG\0",
        b"ssh-session\0a\0bob\0key\0\0\0linux\0",
        b"ssh-session\0a\0bob\0\0\0linux\0shell\0\0",
    ] {
        assert!(Request::decode(bad).is_err(), "{bad:?}");
    }
    for bad in [
        &b"check\0a\0"[..],
        b"check\0a\0b",
        b"check\0a\0b\0c\0",
        b"add\0a\0b\0root\0c\0",
        b"session\0a\0b\0",
        b"needs-owner\0x\0",
        b"",
        // A command, with nothing to run; no `--`; an unknown kind of
        // password; a password with `none`; a language setting that is
        // not one.
        b"elevate\0command\0none\0\0linux\0/\0\0--\0",
        b"elevate\0command\0none\0\0linux\0/\0\0id\0",
        b"elevate\0command\0maybe\0\0linux\0/\0\0--\0id\0",
        b"elevate\0command\0none\0x\0linux\0/\0\0--\0id\0",
        b"elevate\0command\0none\0\0linux\0/\0\0LANG\0--\0id\0",
        b"elevate\0root\0none\0\0linux\0/\0\0--\0id\0",
        b"unlock\0none\0",
        b"unlock\0ask\0x\0",
        b"forget\0now\0",
        // A prompt's number that is not one; an answer with words where
        // none go, or of a kind there is not.
        b"prompts\0x\0",
        b"prompted\0seven\0cancelled\0\0",
        b"prompted\0-1\0cancelled\0\0",
        b"prompted\x007\0cancelled\0x\0",
        b"prompted\x007\0elsewhere\0x\0",
        b"prompted\x007\0maybe\0\0",
        b"prompted\x007\0password\0",
        // An account's request with a field too many or too few; settings
        // with none, one twice, or a value there is not.
        b"disable\0",
        b"enable\0bob\0x\0",
        b"rename\0bob\0",
        b"set\0bob\0",
        b"set\0bob\0full-name\0",
        b"set\0bob\0admin\0maybe\0",
        b"set\0bob\0admin\0yes\0admin\0no\0",
        b"set\0bob\0shell\0/bin/sh\0",
        b"set\0bob\0jobs-signed-out\0yes\0",
        // A session that is not a number, a signal that is not one of the
        // two, or a field missing.
        b"end-session\0bob\0x\0hang-up\0",
        b"end-session\0bob\0-1\0kill\0",
        b"end-session\0bob\x004123\0term\0",
        b"end-session\0bob\x004123\0",
        // A job with no command, a folder that is not a path, a setting
        // that is not NAME=value, an empty owner, or a label on two
        // lines; keep-running with a word it does not know, or two.
        b"job\0alice\0at 1\0/\0\0",
        b"job\0alice\0at 1\0users\0id\0",
        b"job\0alice\0at 1\0/\0id\0SHELL\0",
        b"job\0alice\0at 1\0/\0id\0=x\0",
        b"job\0\0at 1\0/\0id\0",
        b"job\0alice\0at\n1\0/\0id\0",
        b"job\0alice\0at 1\0/\0",
        b"keep-running\0maybe\0",
        b"keep-running\0on\0off\0",
    ] {
        assert!(Request::decode(bad).is_err(), "{bad:?}");
    }
    assert!(Request::decode(&vec![b'a'; REQUEST_MAX + 1]).is_err());
    let mut long = b"ssh-session\0a\0bob\0key\0\0\0\0command\0".to_vec();
    long.extend(vec![b'x'; SSH_COMMAND_MAX + 1]);
    long.push(0);
    assert!(Request::decode(&long).is_err());
    // A job's command and environment are at most JOB_TEXT_MAX together.
    let job = |command: usize, setting: usize| {
        let mut bytes = b"job\0alice\0at 1\0/\0".to_vec();
        bytes.extend(vec![b'x'; command]);
        bytes.extend(b"\0A=");
        bytes.extend(vec![b'y'; setting]);
        bytes.push(0);
        Request::decode(&bytes)
    };
    assert!(job(JOB_TEXT_MAX - 1024, 1024 - 2).is_ok());
    assert!(job(JOB_TEXT_MAX - 1024, 1024 - 1).is_err());
}

#[test]
fn keep_running_says_its_words_and_reads_them_back() {
    for chosen in [None, Some(true), Some(false)] {
        for default in [true, false] {
            for barred in [true, false] {
                let setting = KeepRunning { chosen, default, barred };
                assert_eq!(KeepRunning::from_words(&setting.words()), Some(setting));
                assert_eq!(setting.on(), !barred && chosen.unwrap_or(default));
            }
        }
    }
    assert_eq!(
        KeepRunning { chosen: None, default: false, barred: false }.words(),
        "default off allowed"
    );
    for bad in ["", "on", "on off", "yes off allowed", "on off maybe", "on off allowed x"] {
        assert_eq!(KeepRunning::from_words(bad), None, "{bad}");
    }
}

#[test]
fn a_help_code_is_read_however_it_is_typed() {
    let code = "KQ7RM2XW9HTP4BZE";
    for typed in [code, "KQ7R-M2XW-9HTP-4BZE", "kq7r m2xw 9htp 4bze", "kq7rM2XW9htp4bze"] {
        assert_eq!(request::help_code(typed).as_deref(), Some(code), "{typed}");
    }
    // Too short or long, or with a look-alike that is not in the code's
    // letters.
    for wrong in ["", "KQ7R-M2XW-9HTP", "KQ7RM2XW9HTP4BZEA", "KQ7RM2XW9HTP4BZO", "KQ7RM2XW9HTP4BZ1"]
    {
        assert_eq!(request::help_code(wrong), None, "{wrong}");
    }
    assert_eq!(request::help_code_shown(code), "KQ7R-M2XW-9HTP-4BZE");
    assert_eq!(request::HELP_CODE_LETTERS.len(), 32);
}

#[test]
fn a_transcript_keeps_one_line_for_each_and_shows_what_is_not_printable() {
    assert_eq!(request::help_transcript_line(12, "typed", b"ls -l"), "12 typed ls -l\n");
    assert_eq!(request::help_printable(b"a\tb\x1b[A\x7f\\\xc3\xa9"), "a^Ib^[[A^?\\\\\\xc3\\xa9");
    assert_eq!(request::help_printable(b"line\r\nnext"), "line^M^Jnext");
}

#[test]
fn a_helper_s_typing_is_kept_a_line_for_each_however_it_ends() {
    let mut lines = request::HelpLines::default();
    assert_eq!(lines.take(b"ls -l\r"), [b"ls -l".to_vec()]);
    // The line feed after a carriage return ends nothing more.
    assert_eq!(lines.take(b"\ncd /tmp\r\n"), [b"cd /tmp".to_vec()]);
    // An empty line is one too: Enter alone.
    assert_eq!(lines.take(b"\r"), [Vec::<u8>::new()]);
    assert_eq!(lines.take(b"vi notes\n\x1b[A"), [b"vi notes".to_vec()]);
    assert_eq!(lines.rest(), b"\x1b[A");
    assert_eq!(lines.end(), Some(b"\x1b[A".to_vec()));
    assert_eq!(lines.end(), None);
    // A long line, as a paste, is kept in parts.
    let ended = lines.take(&[b'x'; request::HELP_LINE_MAX + 10]);
    assert_eq!(ended, [vec![b'x'; request::HELP_LINE_MAX]]);
    assert_eq!(lines.rest().len(), 10);
}

#[test]
fn help_answers_and_events_say_their_words_and_read_them_back() {
    let started = HelpStarted {
        id: "k7q2mx".into(),
        until: 1_794_652_320,
        code: Some("KQ7RM2XW9HTP4BZE".into()),
        host_key: Some("SHA256:Ab3dE5fG7hJ9kL1mN3pQ5rS7tU9vW1xY3zA5bC7dE9f".into()),
    };
    assert_eq!(HelpStarted::from_words(&started.words()), Some(started.clone()));
    let keyed = HelpStarted { code: None, host_key: None, ..started };
    assert_eq!(keyed.words(), "k7q2mx 1794652320 - -");
    assert_eq!(HelpStarted::from_words(&keyed.words()), Some(keyed));
    let events = [
        HelpEvent::Helper { address: "192.0.2.7".into(), key: "code".into() },
        HelpEvent::Left { minutes: 5 },
        HelpEvent::Elevate { minutes: 15 },
        HelpEvent::Spent,
        HelpEvent::Ended(HelpEnded::Deadline),
        HelpEvent::Ended(HelpEnded::Spent),
        HelpEvent::Ended(HelpEnded::Owner),
    ];
    for event in events {
        assert!(event.line().ends_with('\n'));
        assert_eq!(HelpEvent::parse(&event.line()), Some(event));
    }
    assert_eq!(HelpEvent::parse("ended soon"), None);
    let kept = HelpKept { id: "k7q2mx".into(), owner: "alice".into(), started: 10, ended: 0 };
    assert_eq!(HelpKept::from_words(&kept.words()), Some(kept));
}

#[test]
fn a_list_of_blocks_says_its_words_and_reads_them_back() {
    let entries = [
        BlockedEntry {
            address: "203.0.113.9".into(),
            until: 1_794_652_320,
            times: 2,
            why: "5 wrong passwords over SSH in 2 minutes, for root, admin and test".into(),
        },
        BlockedEntry {
            address: "2001:db8:4:7::/64".into(),
            until: 1_794_650_000,
            times: 1,
            why: "5 refused SSH sign-ins in 4 minutes".into(),
        },
    ];
    let answer = BlockedEntry::list(&entries);
    assert!(!answer.contains('\n'));
    assert_eq!(BlockedEntry::parse_list(&answer), entries);
    assert!(BlockedEntry::parse_list("").is_empty());
    // A reason is kept to its line, whatever it holds.
    let odd = BlockedEntry { why: "a\tb\nc".into(), ..entries[0].clone() };
    assert_eq!(BlockedEntry::parse_list(&BlockedEntry::list(&[odd]))[0].why, "a b c");
    for bad in ["203.0.113.9", "203.0.113.9 soon 1 why", "203.0.113.9 1 -1 why"] {
        assert_eq!(BlockedEntry::from_words(bad), None, "{bad}");
    }
}

#[test]
fn an_ssh_session_takes_language_settings_and_nothing_else() {
    for taken in ["LANG=de_DE.UTF-8", "LANGUAGE=de:en", "LC_ALL=C", "LC_TIME=en_DK.UTF-8", "LANG="]
    {
        assert!(request::ssh_language(taken), "{taken}");
    }
    let long = format!("LANG={}", "x".repeat(request::SSH_SETTING_MAX + 1));
    for passed_over in [
        "LANG",
        "LC_=C",
        "LC_all=C",
        "LD_PRELOAD=/tmp/x.so",
        "PATH=/tmp",
        "TERM=xterm",
        "LANG=a b",
        "LANG=a\nb",
        long.as_str(),
    ] {
        assert!(!request::ssh_language(passed_over), "{passed_over}");
    }
}

#[test]
fn debug_leaves_out_passwords() {
    let request = Request::Check { name: "alice".into(), password: b"hunter2".to_vec() };
    assert!(!format!("{request:?}").contains("hunter2"));
    let session = Request::Session {
        name: "alice".into(),
        password: b"hunter2".to_vec(),
        term: "linux".into(),
        command: None,
        console: None,
    };
    assert!(!format!("{session:?}").contains("hunter2"));
    let elevate = Request::Elevate {
        mode: Mode::Command,
        password: Some(b"hunter2".to_vec()),
        ask: false,
        term: "linux".into(),
        directory: b"/".to_vec(),
        display: Vec::new(),
        language: Vec::new(),
        command: vec![b"id".to_vec()],
    };
    assert!(!format!("{elevate:?}").contains("hunter2"));
    assert!(
        !format!("{:?}", Request::Unlock { password: Some(b"hunter2".to_vec()), ask: false })
            .contains("hunter2")
    );
    let prompted = Request::Prompted { id: 3, typed: Prompted::Password(b"hunter2".to_vec()) };
    assert!(!format!("{prompted:?}").contains("hunter2"));
    let proof = Request::KeyProof {
        name: "alice".into(),
        purpose: KeyUse::SignIn,
        pin: b"hunter2".to_vec(),
    };
    let add = Request::SecurityKeyAdd {
        name: "alice".into(),
        password: b"hunter2".to_vec(),
        kind: KeyKind::SecurityKey,
        label: "Blue".into(),
        uses: KeyUse::ALL.to_vec(),
        pin: b"hunter2".to_vec(),
        card_key: Vec::new(),
    };
    assert!(!format!("{proof:?} {add:?}").contains("hunter2"));
    let reset = Request::Reset { name: "alice".into(), password: b"hunter2".to_vec() };
    assert_eq!(format!("{reset:?}"), r#"Reset { name: "alice" }"#);
}

#[test]
fn prompt_lines() {
    let ask = Prompt::Ask {
        id: 4,
        terminal: "pts/2".into(),
        name: "alice".into(),
        shown: "/system/commands/user add bob".into(),
    };
    assert_eq!(ask.encode(), "ask 4 pts/2 alice /system/commands/user add bob\n");
    assert_eq!(Prompt::decode(&ask.encode()), Some(ask));
    // An unlock shows no command.
    let unlock =
        Prompt::Ask { id: 5, terminal: "pts/0".into(), name: "bob".into(), shown: String::new() };
    assert_eq!(unlock.encode(), "ask 5 pts/0 bob \n");
    assert_eq!(Prompt::decode(&unlock.encode()), Some(unlock));
    assert_eq!(Prompt::decode("done 4\n"), Some(Prompt::Done { id: 4 }));
    assert_eq!(Prompt::Done { id: 9 }.encode(), "done 9\n");
    assert_eq!(Prompt::decode(&Prompt::Key { id: 9 }.encode()), Some(Prompt::Key { id: 9 }));
    // A control character in the command, or a space in a name, cannot
    // make a line of its own or move a field.
    let odd = Prompt::Ask {
        id: 6,
        terminal: "pts/1".into(),
        name: "a b".into(),
        shown: "echo\nask 7 pts/1 root x".into(),
    };
    assert_eq!(odd.encode(), "ask 6 pts/1 a?b echo?ask 7 pts/1 root x\n");
    let long = Prompt::Ask {
        id: 1,
        terminal: "pts/1".into(),
        name: "a".into(),
        shown: "x".repeat(PROMPT_SHOWN_MAX + 10),
    };
    assert_eq!(long.encode().len(), "ask 1 pts/1 a \n".len() + PROMPT_SHOWN_MAX);
    let choose = Prompt::Choose {
        id: 8,
        terminal: "pts/3".into(),
        name: "alice".into(),
        question: Question::Permission,
        text: "Notes asks to: use your documents folder".into(),
    };
    assert_eq!(
        choose.encode(),
        "choose 8 pts/3 alice permission Notes asks to: use your documents folder\n"
    );
    assert_eq!(Prompt::decode(&choose.encode()), Some(choose));
    let sneaky = Prompt::Choose {
        id: 9,
        terminal: "pts/3".into(),
        name: "alice".into(),
        question: Question::Grant,
        text: "x\ndone 8".into(),
    };
    assert_eq!(sneaky.encode(), "choose 9 pts/3 alice grant x?done 8\n");
    // The secure screen's: the session, and the asker's program, which
    // cannot move a field either.
    let screen = Prompt::ScreenAsk {
        id: 10,
        session: 412,
        name: "ana".into(),
        asker: "elevate".into(),
        app: "terminal".into(),
        bundle: String::new(),
        shown: "/system/commands/user add bob".into(),
    };
    assert_eq!(
        screen.encode(),
        "screen-ask 10 412 ana elevate terminal - /system/commands/user add bob\n"
    );
    assert_eq!(Prompt::decode(&screen.encode()), Some(screen));
    // An app's, by its full ID, which is checked as the line is read.
    let of_an_app = Prompt::ScreenAsk {
        id: 10,
        session: 412,
        name: "ana".into(),
        asker: "elevate".into(),
        app: String::new(),
        bundle: "org.dukovo.disks".into(),
        shown: "x".into(),
    };
    let line = "screen-ask 10 412 ana elevate ? org.dukovo.disks x\n";
    assert_eq!(of_an_app.encode(), line);
    let Some(Prompt::ScreenAsk { bundle, .. }) = Prompt::decode(line) else { panic!("{line}") };
    assert_eq!(bundle, "org.dukovo.disks");
    for odd in ["disks", "../mail", "org.dukovo.disks@x"] {
        let line = format!("screen-ask 10 412 ana elevate ? {odd} x\n");
        assert_eq!(Prompt::decode(&line), None, "{odd}");
    }
    let odd = Prompt::ScreenAsk {
        id: 11,
        session: 412,
        name: "ana".into(),
        asker: "elevate".into(),
        app: "my app\nok".into(),
        bundle: "not one\ndone 1".into(),
        shown: String::new(),
    };
    assert_eq!(odd.encode(), "screen-ask 11 412 ana elevate my?app?ok - \n");
    let nameless = Prompt::ScreenAsk {
        id: 12,
        session: 4,
        name: "ana".into(),
        asker: String::new(),
        app: String::new(),
        bundle: String::new(),
        shown: "x".into(),
    };
    assert_eq!(nameless.encode(), "screen-ask 12 4 ana ? ? - x\n");
    let screen_choose = Prompt::ScreenChoose {
        id: 13,
        session: 412,
        name: "ana".into(),
        question: Question::Warning,
        text: "Notes asks to: use all of your files\ndone 1".into(),
    };
    assert_eq!(
        screen_choose.encode(),
        "screen-choose 13 412 ana warning Notes asks to: use all of your files?done 1\n"
    );
    assert_eq!(
        Prompt::decode("screen-choose 13 412 ana grant Give Notes"),
        Some(Prompt::ScreenChoose {
            id: 13,
            session: 412,
            name: "ana".into(),
            question: Question::Grant,
            text: "Give Notes".into(),
        })
    );
    let files = Prompt::ScreenPlan {
        id: 14,
        session: 412,
        name: "ana".into(),
        again: false,
        work: PlanWords {
            heading: "Delete 5 files for good?".into(),
            what: vec!["a\tb\n!c, 3 KB".into(), "and 4 more".into()],
            places: vec!["in /shared/plans".into()],
            warnings: vec!["Think.".into()],
        },
    };
    let line = "screen-plan 14 412 ana first ?Delete 5 files for good?\t-a?b?!c, 3 KB\t-and 4 more\
                \t/in /shared/plans\t!Think.\n";
    assert_eq!(files.encode(), line);
    assert_eq!(Prompt::decode(line).unwrap().encode(), line);
    let long = PlanWords {
        heading: "a".repeat(PLAN_WORDS_MAX + 1),
        what: vec!["b".into(); PLAN_WHAT_MOST + 1],
        ..PlanWords::default()
    };
    let name = "ana".to_owned();
    let long = Prompt::ScreenPlan { id: 15, session: 412, name, again: true, work: long };
    assert!(long.encode().starts_with("screen-plan 15 412 ana again ?a"));
    let Some(Prompt::ScreenPlan { work, .. }) = Prompt::decode(&long.encode()) else { panic!() };
    assert_eq!((work.heading.len(), work.what.len()), (PLAN_WORDS_MAX, PLAN_WHAT_MOST));
    let drive = Prompt::ScreenDrive {
        id: 16,
        session: 412,
        name: "ana".into(),
        again: true,
        lock: DriveLock::Either,
        keeps: true,
        drive: "Old\tlaptop".into(),
        about: "465 GB, locked with BitLocker.".into(),
    };
    let line = "screen-drive 16 412 ana again either keeps Old?laptop\t465 GB, locked with \
                BitLocker.\n";
    assert_eq!(drive.encode(), line);
    assert_eq!(Prompt::decode(line).unwrap().encode(), line);
    for bad in [
        "screen-drive 16 412 ana again either keeps Old",
        "screen-drive 16 412 ana again either keeps \t465 GB",
        "screen-drive 16 412 ana again either yes Old\t465 GB",
        "screen-drive 16 412 ana again any - Old\t465 GB",
        "screen-plan 1 4 ana",
        "screen-plan 1 4 ana ?a",
        "screen-plan 1 4 ana first ?",
        "screen-plan 1 4 ana first -a",
        "screen-plan 1 4 ana first ?a\tb",
        "screen-plan 1 4 ana first ?a\t",
        "screen-plan 1 4 ana first ?a\t-1\t-2\t-3\t-4\t-5",
        "ask",
        "ask 1 pts/1",
        "ask x pts/1 a b",
        "ask 1  a b",
        "done",
        "done x",
        "wait 1",
        "",
        "choose 1 pts/1 a permission",
        "choose 1 pts/1 a maybe x",
        "choose 1 pts/1 a grant ",
        "screen-ask 1 x ana elevate terminal ls",
        "screen-ask 1 4 ana",
        "screen-ask 1 4 ana elevate",
        "screen-ask 1 4  elevate terminal ls",
        "screen-choose 1 4 ana grant ",
        "screen-choose 1 4 ana maybe x",
    ] {
        assert_eq!(Prompt::decode(bad), None, "{bad}");
    }
}

#[test]
fn elevate_s_lines() {
    assert_eq!(stopped(20), "stopped 20\n");
    assert_eq!(stopped_signal(&stopped(20)), Some(20));
    assert_eq!(stopped_signal(&ended(0)), None);
    assert_eq!(Relay::decode(signal(2).trim_end()), Some(Relay::Signal(2)));
    assert_eq!(Relay::decode(CONTINUE.trim_end()), Some(Relay::Continue));
    for bad in ["signal 0", "signal 65", "signal -9", "signal", "go on", ""] {
        assert_eq!(Relay::decode(bad), None, "{bad}");
    }
}

#[test]
fn other_groups_are_those_that_list_the_user() {
    let groups =
        groups("admins:x:10:alice,bob\nalice:x:1000:\naudio:x:29:alice\nagain:x:10:alice\n");
    let users = users(PASSWD_TEXT);
    let alice = users.entries().find(|u| u.name == "alice").unwrap();
    assert_eq!(other_groups(alice, &groups, 32), [10, 29]);
    assert_eq!(other_groups(alice, &groups, 1), [10]);
}

#[test]
fn every_person_but_the_guest_is_in_the_group_of_everyone() {
    let mut groups = groups("admins:x:10:alice\nalice:x:1000:\n");
    assert_eq!(add_everyone(&mut groups), Ok(true));
    assert_eq!(add_everyone(&mut groups), Ok(false));
    assert_eq!(groups.text(), "admins:x:10:alice\nalice:x:1000:\neveryone:x:14:\n");
    let user = |name: &str, uid| User {
        name: name.into(),
        uid,
        gid: uid,
        full_name: String::new(),
        home: format!("/users/{name}"),
        shell: String::new(),
    };
    assert_eq!(other_groups(&user("alice", 1000), &groups, 32), [10, 14]);
    assert_eq!(other_groups(&user("guest", guest::FIRST), &groups, 32), [0; 0]);
    assert_eq!(other_groups(&user("web", FIRST_SERVICE), &groups, 32), [0; 0]);
    assert_eq!(other_groups(&user("root", 0), &groups, 32), [0; 0]);
    // A name or number that is another group's is not taken from it.
    for taken in ["everyone:x:1005:\n", "staff:x:14:\n"] {
        let mut groups = self::groups(taken);
        assert!(add_everyone(&mut groups).is_err());
        assert_eq!(groups.text(), taken);
        assert_eq!(other_groups(&user("alice", 1000), &groups, 32), [0; 0]);
    }
}

#[test]
fn a_session_ends_with_its_status() {
    assert_eq!(ended(256), "ended 256\n");
    assert_eq!(ended_status(&ended(-1)), Some(-1));
    assert_eq!(ended_status("ok 41\n"), None);
}

#[test]
fn answers() {
    for answer in [
        Answer::Done(String::new()),
        Answer::Done("made bob".into()),
        Answer::Refused("wrong".into()),
    ] {
        assert_eq!(Answer::decode(&answer.encode()), answer);
    }
    assert_eq!(Answer::Refused("a\nb".into()).encode(), "no a b\n");
    assert!(matches!(Answer::decode("what"), Answer::Refused(_)));
}

#[test]
fn wiping_leaves_nothing() {
    let mut secret = b"hunter2".to_vec();
    wipe(&mut secret);
    assert!(secret.is_empty());
}

#[cfg(feature = "hash")]
mod hashes {
    use base64ct::{Base64Unpadded, Encoding};

    use crate::hash::{Cost, cost_of, derive, hash, readable, verify};

    const SALT: [u8; 16] = *b"0123456789abcdef";

    #[test]
    fn verifies_what_it_hashed() {
        let phc = hash(b"correct horse", &SALT, Cost::TEST).unwrap();
        assert!(phc.starts_with("$argon2id$v=19$m=8192,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZg$"));
        assert_eq!(verify(b"correct horse", &phc), Ok(true));
        assert_eq!(verify(b"correct horsf", &phc), Ok(false));
        assert_eq!(verify(b"", &phc), Ok(false));
        let empty = hash(b"", &SALT, Cost::TEST).unwrap();
        assert_eq!(verify(b"", &empty), Ok(true));
    }

    /// RFC 9106's test vector needs a secret and associated data, which
    /// PHC strings have no room for; these are the reference
    /// implementation's, libargon2 20190702 as Python's argon2-cffi
    /// bundles it (`hash_secret(b"password", b"somesalt", time_cost=2,
    /// memory_cost=65536, parallelism=4, hash_len=32, type=Type.ID)`).
    #[test]
    fn agrees_with_the_reference_implementation() {
        let phc = "$argon2id$v=19$m=65536,t=2,p=4$c29tZXNhbHQ$\
                   GpZ3sK/oH9p7VIiV56G/64Zo/8GaUw434IimaPqxwCo";
        assert_eq!(verify(b"password", phc), Ok(true));
        assert_eq!(verify(b"Password", phc), Ok(false));
        assert_eq!(
            hash(b"correct horse", &SALT, Cost::TEST).unwrap(),
            "$argon2id$v=19$m=8192,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZg$\
             64zw4y6hGNSGW1HTKDajc74EIkJpCJ+AUBXDspyrFEU"
        );
    }

    /// A key made from a password is the hash's bytes, made the same way,
    /// at the cost the hash says.
    #[test]
    fn derives_a_key_as_it_hashes() {
        let phc = hash(b"correct horse", &SALT, Cost::TEST).unwrap();
        let cost = cost_of(&phc).unwrap();
        assert_eq!(cost, Cost::TEST);
        assert_eq!(Cost::from_text(&cost.text()), Some(cost));
        assert_eq!(Cost::from_text("m=99999999,t=1,p=1"), None);
        let mut key = [0u8; 32];
        derive(b"correct horse", &SALT, cost, &mut key).unwrap();
        assert!(phc.ends_with(&Base64Unpadded::encode_string(&key)));
    }

    #[test]
    fn refuses_what_it_cannot_read() {
        for bad in [
            "",
            "!",
            "$argon2i$v=19$m=8192,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZg$AAAAAAAAAAAAAAAAAAAAAA",
            "$argon2id$v=16$m=8192,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZg$AAAAAAAAAAAAAAAAAAAAAA",
            "$argon2id$v=19$m=8192,t=1,q=1$MDEyMzQ1Njc4OWFiY2RlZg$AAAAAAAAAAAAAAAAAAAAAA",
            "$argon2id$v=19$m=99999999,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZg$AAAAAAAAAAAAAAAAAAAAAA",
            "$6$salt$sha512crypt",
        ] {
            assert!(!readable(bad), "{bad}");
            assert!(verify(b"x", bad).is_err(), "{bad}");
        }
    }
}

fn install_check() -> InstallCheck {
    InstallCheck {
        number: 1002,
        update: false,
        id: "org.example.meander".into(),
        key: "RWQf6LRCGA9i53mlYecO4IzT51TGPpvWucNSCh1CBM0QTaLn73Y7GFO3".into(),
        name: "Meander".into(),
        version: "1.4.0".into(),
        publisher: "Example Games".into(),
        asks_for: vec!["network".into(), "your access".into()],
    }
}

/// The requests of managed accounts (ADR 1110), each of its forms.
fn managed_requests() -> Vec<Request> {
    let change = RulesChange {
        installs: Some(Installs::Never),
        places: Some(Places::parse("screen ssh").unwrap()),
        ai_actions: Some(AiActions::Ask),
        connecting: Some(Allows::Never),
        sharing: Some(Allows::Allowed),
        hours: Some(vec![
            Window::parse("mon-fri 07:00-20:00").unwrap(),
            Window::parse("sat,sun 08:00-21:30").unwrap(),
        ]),
        more: Some(30),
    };
    vec![
        Request::Set {
            name: "dana".into(),
            full_name: None,
            admin: None,
            without_password: None,
            console: None,
            jobs_signed_out: None,
            managers: Some(vec!["chase".into(), "alice".into()]),
            lifecycle: LifecycleChange::default(),
        },
        Request::Set {
            name: "dana".into(),
            full_name: None,
            admin: None,
            without_password: None,
            console: None,
            jobs_signed_out: None,
            managers: Some(Vec::new()),
            lifecycle: LifecycleChange::default(),
        },
        Request::Rules { name: "dana".into(), change: None, password: None, ask: false },
        Request::Rules {
            name: "dana".into(),
            change: Some(change),
            password: Some(b"s3cret".to_vec()),
            ask: false,
        },
        Request::Rules {
            name: "dana".into(),
            change: Some(RulesChange { hours: Some(Vec::new()), ..RulesChange::default() }),
            password: None,
            ask: true,
        },
        Request::Rules {
            name: "dana".into(),
            change: Some(RulesChange { more: Some(0), ..RulesChange::default() }),
            password: None,
            ask: false,
        },
        Request::AskTime { minutes: 30 },
        Request::InstallCheck(install_check()),
        Request::InstallCheck(InstallCheck {
            update: true,
            asks_for: Vec::new(),
            ..install_check()
        }),
        Request::Asks { password: None, ask: false },
        Request::Asks { password: None, ask: true },
        Request::Asks { password: Some(b"s3cret".to_vec()), ask: false },
        Request::Rules { name: "dana".into(), change: None, password: None, ask: true },
        Request::Rules {
            name: "dana".into(),
            change: None,
            password: Some(b"s3cret".to_vec()),
            ask: false,
        },
        Request::Rules {
            name: "dana".into(),
            change: Some(RulesChange {
                ai_actions: Some(AiActions::Never),
                ..RulesChange::default()
            }),
            password: None,
            ask: false,
        },
        Request::AiActions { number: 1002, client: String::new() },
        Request::AiActions { number: 1002, client: "python3 export.py".into() },
        Request::AskAiActions { number: 1002, client: "python3 export.py".into() },
        Request::AnswerAsk { id: 7, yes: true, password: None, ask: true },
        Request::AnswerAsk { id: 8, yes: false, password: Some(b"s3cret".to_vec()), ask: false },
    ]
}

#[test]
fn managed_requests_are_written_as_their_man_page_shows() {
    assert_eq!(
        Request::Add {
            name: "dana".into(),
            full_name: "Dana".into(),
            kind: Kind::Managed(vec!["chase".into(), "alice".into()]),
            password: b"her secret".to_vec(),
            lifecycle: LifecycleChange::default(),
        }
        .encode(),
        b"add\0dana\0Dana\0managed\0chase,alice\0her secret\0"
    );
    assert_eq!(
        Request::Rules { name: "dana".into(), change: None, password: None, ask: false }.encode(),
        b"rules\0dana\0"
    );
    let change = RulesChange { installs: Some(Installs::Ask), ..RulesChange::default() };
    assert_eq!(
        Request::Rules { name: "dana".into(), change: Some(change), password: None, ask: true }
            .encode(),
        b"rules\0dana\0ask\0\0installs\0ask\0"
    );
    assert_eq!(
        Request::AnswerAsk { id: 7, yes: true, password: None, ask: false }.encode(),
        b"answer\x007\0yes\0none\0\0"
    );
    assert_eq!(Request::Asks { password: None, ask: false }.encode(), b"asks\0");
    let rule = Request::AiActions { number: 1002, client: String::new() };
    assert_eq!(rule.encode(), b"ai-actions\x001002\0\0");
    let client = Request::AiActions { number: 1002, client: "claw".into() };
    assert_eq!(client.encode(), b"ai-actions\x001002\0claw\0");
}

#[test]
fn malformed_managed_requests_are_refused() {
    for bytes in [
        // A change that changes nothing, or a key twice.
        b"rules\0dana\0none\0\0".as_slice(),
        b"rules\0dana\0none\0\0installs\0ask\0installs\0never\0",
        // A rule that is no rule, a window across midnight, too many minutes.
        b"rules\0dana\0none\0\0installs\0sometimes\0",
        b"rules\0dana\0none\0\0ai-actions\0sometimes\0",
        b"rules\0dana\0none\0\0connecting\0ask\0",
        b"rules\0dana\0none\0\0sharing\0never\0sharing\0never\0",
        b"asks\0none\0\0",
        b"ai-actions\0dana\0",
        b"ai-actions\x001002\0",
        b"ai-actions\0dana\0\0",
        b"ai-actions\x001002\0cl\x1baw\0",
        b"ask-ai-actions\x001002\0\0",
        b"ask-ai-actions\x001002\0cl\x1baw\0",
        b"rules\0dana\0none\0\0hours\0mon 20:00-07:00\0",
        b"rules\0dana\0none\0\0more\x00241\0",
        b"ask-time\x000\0",
        b"ask-time\x00241\0",
        b"answer\x007\0maybe\0none\0\0",
        b"install-check\x001002\0again\0id\0key\0name\x001\0who\0\0",
        // A name with a control character, to be shown to a manager.
        b"install-check\x001002\0first\0id\0key\0Mean\x1b[2Jder\x001\0who\0\0",
    ] {
        assert!(Request::decode(bytes).is_err(), "{:?}", String::from_utf8_lossy(bytes));
    }
    let long = "x".repeat(INSTALL_FIELD_MAX + 1);
    let check = InstallCheck { name: long, ..install_check() };
    assert!(Request::decode(&Request::InstallCheck(check).encode()).is_err());
}

#[test]
fn the_passwords_of_managed_requests_stay_out_of_their_debug() {
    let shown = format!(
        "{:?}",
        Request::AnswerAsk { id: 7, yes: true, password: Some(b"s3cret".to_vec()), ask: false }
    );
    assert!(!shown.contains("s3cret") && shown.contains("password: true"));
}

#[test]
fn lifecycle_and_policy_requests_go_and_come_back_as_their_man_page_shows() {
    let june = Day::parse("2027-06-30").unwrap();
    let ends = LifecycleChange { expires: Some(Expiry::After(june)), change_password: Some(true) };
    let requests = [
        (
            Request::Add {
                name: "erin".into(),
                full_name: String::new(),
                kind: Kind::Standard,
                password: b"pw".to_vec(),
                lifecycle: ends,
            },
            b"add\0erin\0\0user\0pw\0expires\x002027-06-30\0change-password\0yes\0".as_slice(),
        ),
        (
            Request::Add {
                name: "erin".into(),
                full_name: String::new(),
                kind: Kind::Managed(vec!["chase".into()]),
                password: Vec::new(),
                lifecycle: LifecycleChange { change_password: Some(false), ..ends },
            },
            b"add\0erin\0\0managed\0chase\0\0expires\x002027-06-30\0change-password\0no\0",
        ),
        (
            Request::Set {
                name: "erin".into(),
                full_name: None,
                admin: None,
                without_password: None,
                console: None,
                jobs_signed_out: None,
                managers: None,
                lifecycle: LifecycleChange { expires: Some(Expiry::Never), change_password: None },
            },
            b"set\0erin\0expires\0never\0",
        ),
        (
            Request::Set {
                name: "erin".into(),
                full_name: Some("Erin".into()),
                admin: None,
                without_password: None,
                console: None,
                jobs_signed_out: None,
                managers: None,
                lifecycle: ends,
            },
            b"set\0erin\0full-name\0Erin\0expires\x002027-06-30\0change-password\0yes\0",
        ),
        (Request::Lifecycle { name: "erin".into() }, b"lifecycle\0erin\0"),
        (Request::PasswordPolicy { policy: None }, b"password-policy\0off\0"),
        (
            Request::PasswordPolicy {
                policy: Some(policy::Policy { least: 15, common: true, name: false }),
            },
            b"password-policy\0least\x0015\0common\0yes\0name\0no\0",
        ),
    ];
    for (request, bytes) in requests {
        assert_eq!(request.encode(), bytes, "{request:?}");
        assert_eq!(Request::decode(bytes), Ok(request));
    }
}

#[test]
fn lifecycle_and_policy_requests_that_are_not_are_refused() {
    for bytes in [
        // A key twice, a key with no value, a day that is not one.
        b"add\0erin\0\0user\0pw\0expires\0never\0expires\0never\0".as_slice(),
        b"add\0erin\0\0user\0pw\0expires\0",
        b"add\0erin\0\0user\0pw\0expires\x002027-02-30\0",
        b"add\0erin\0\0user\0pw\0change-password\0maybe\0",
        b"add\0erin\0\0user\0pw\0admin\0yes\0",
        b"set\0erin\0expires\0tomorrow\0",
        b"set\0erin\0change-password\0yes\0change-password\0no\0",
        b"lifecycle\0",
        b"lifecycle\0erin\0bob\0",
        // A least length out of its range, and the policy's keys out of
        // order.
        b"password-policy\0least\x007\0common\0yes\0name\0yes\0",
        b"password-policy\0least\x0065\0common\0yes\0name\0yes\0",
        b"password-policy\0common\0yes\0least\x0015\0name\0yes\0",
        b"password-policy\0on\0",
    ] {
        assert!(Request::decode(bytes).is_err(), "{:?}", String::from_utf8_lossy(bytes));
    }
}

#[test]
fn the_screen_sessions_requests_read_back_and_hide_their_secrets() {
    let requests = [
        (Request::Tiles, b"tiles\0".to_vec()),
        (
            Request::ScreenSession { name: "ana".into(), password: b"pw".to_vec() },
            b"screen-session\0ana\0pw\0".to_vec(),
        ),
        (
            Request::ScreenNewPassword { ticket: vec![0x9f, 0x86], new: b"new pw".to_vec() },
            b"screen-new-password\x009f86\0new pw\0".to_vec(),
        ),
        (Request::ScreenReady { number: 412, terminal: false }, b"screen-ready\x00412\0".to_vec()),
        (
            Request::ScreenReady { number: 412, terminal: true },
            b"screen-ready\x00412\0terminal\0".to_vec(),
        ),
        (
            Request::ScreenTerminal { number: 412, shows: TerminalShows::Shell },
            b"screen-terminal\x00412\0".to_vec(),
        ),
        (
            Request::ScreenTerminal { number: 412, shows: TerminalShows::Log },
            b"screen-terminal\x00412\0log\0".to_vec(),
        ),
        (
            Request::ScreenTerminal {
                number: 412,
                shows: TerminalShows::LogOf("Terminal's client".into()),
            },
            b"screen-terminal\x00412\0log\0Terminal's client\0".to_vec(),
        ),
        (Request::ScreenAiService { number: 412 }, b"screen-ai-service\x00412\0".to_vec()),
        (Request::ScreenNotifications { number: 412 }, b"screen-notifications\x00412\0".to_vec()),
        (
            Request::ScreenApp {
                number: 412,
                id: "org.example.notes".into(),
                opens: Opens::Behind,
                launched: None,
                activation: None,
            },
            b"screen-app\x00412\0org.example.notes\0quiet\0".to_vec(),
        ),
        (
            Request::ScreenApp {
                number: 412,
                id: "org.nodejs.node@24".into(),
                opens: Opens::InFront,
                launched: None,
                activation: None,
            },
            b"screen-app\x00412\0org.nodejs.node@24\0shown\0".to_vec(),
        ),
        (
            Request::ScreenApp {
                number: 412,
                id: "org.example.notes".into(),
                opens: Opens::Nothing,
                launched: None,
                activation: None,
            },
            b"screen-app\x00412\0org.example.notes\0windowless\0".to_vec(),
        ),
        (
            Request::ScreenApp {
                number: 412,
                id: "org.example.notes".into(),
                opens: Opens::InTerminal,
                launched: Some(Launched { launcher: "list".into(), task: None }),
                activation: None,
            },
            b"screen-app\x00412\0org.example.notes\0terminal\0list\0".to_vec(),
        ),
        (
            Request::ScreenApp {
                number: 412,
                id: "org.example.notes".into(),
                opens: Opens::InFront,
                launched: Some(Launched { launcher: "main".into(), task: Some("today".into()) }),
                activation: None,
            },
            b"screen-app\x00412\0org.example.notes\0shown\0main\0today\0".to_vec(),
        ),
        (
            Request::ScreenApp {
                number: 412,
                id: "org.example.notes".into(),
                opens: Opens::InFront,
                launched: Some(Launched { launcher: "main".into(), task: None }),
                activation: Some("a1pw".into()),
            },
            b"screen-app\x00412\0org.example.notes\0shown\0main\0\0a1pw\0".to_vec(),
        ),
        (
            Request::ScreenProgram {
                number: 412,
                name: "terminal".into(),
                task: None,
                folder: None,
                whom: StartedFor::Administrator,
                activation: None,
            },
            b"screen-program\x00412\0administrator\0terminal\0".to_vec(),
        ),
        (
            Request::ScreenProgram {
                number: 412,
                name: "terminal".into(),
                task: None,
                folder: Some("/volumes/My stick".into()),
                whom: StartedFor::Person,
                activation: None,
            },
            b"screen-program\x00412\0person\0terminal\0\0/volumes/My stick\0".to_vec(),
        ),
        (
            Request::ScreenProgram {
                number: 412,
                name: "logs".into(),
                task: Some("boot".into()),
                folder: Some("/home/ana".into()),
                whom: StartedFor::Person,
                activation: Some("a1pw".into()),
            },
            b"screen-program\x00412\0person\0logs\0boot\0/home/ana\0a1pw\0".to_vec(),
        ),
        (
            Request::ScreenProgram {
                number: 412,
                name: "logs".into(),
                task: Some("boot".into()),
                folder: None,
                whom: StartedFor::Person,
                activation: None,
            },
            b"screen-program\x00412\0person\0logs\0boot\0".to_vec(),
        ),
        (
            Request::ScreenProgram {
                number: 412,
                name: "atlas".into(),
                task: None,
                folder: None,
                whom: StartedFor::Client,
                activation: None,
            },
            b"screen-program\x00412\0client\0atlas\0".to_vec(),
        ),
        (
            Request::ScreenRun {
                number: 412,
                shown: true,
                terminal: false,
                administrator: false,
                activation: Some("a1pw".into()),
                folder: String::new(),
                words: vec!["./backup photos.sh".into(), String::new(), "--password=pw".into()],
            },
            b"screen-run\x00412\0shown\0window\0person\0a1pw\0\0./backup photos.sh\0\0--password=pw\0"
                .to_vec(),
        ),
        (
            Request::ScreenRun {
                number: 412,
                shown: false,
                terminal: true,
                administrator: true,
                activation: None,
                folder: "/users/ana/scripts".into(),
                words: vec!["network".into(), "show".into()],
            },
            b"screen-run\x00412\0quiet\0terminal\0administrator\0\0/users/ana/scripts\0network\0show\0"
                .to_vec(),
        ),
        (
            Request::RunApp {
                id: "org.example.notes".into(),
                display: b"/system/live/authd/screens/412/wayland-0".to_vec(),
            },
            b"run-app\0org.example.notes\0/system/live/authd/screens/412/wayland-0\0".to_vec(),
        ),
        (
            Request::RunData { id: "org.example.notes".into() },
            b"run-data\0org.example.notes\0".to_vec(),
        ),
        (Request::AppDesktop, b"app-desktop\0".to_vec()),
        (Request::AppAgain, b"app-again\0".to_vec()),
        (
            Request::ScreenUnlock { number: 412, password: b"pw".to_vec() },
            b"screen-unlock\x00412\0pw\0".to_vec(),
        ),
        (
            Request::EndScreenSession { number: 412, forced: false },
            b"end-screen-session\x00412\0asked\0".to_vec(),
        ),
        (
            Request::EndScreenSession { number: 412, forced: true },
            b"end-screen-session\x00412\0forced\0".to_vec(),
        ),
        (
            Request::EndProgram { number: 412, process: 803 },
            b"end-program\x00412\x00803\0".to_vec(),
        ),
        (
            Request::GoOnProgram { number: 412, process: 803 },
            b"go-on-program\x00412\x00803\0".to_vec(),
        ),
        (Request::ScreenEvents, b"screen-events\0".to_vec()),
        (
            Request::ScreenSessions { numbers: vec![412, 530] },
            b"screen-sessions\x00412,530\0".to_vec(),
        ),
        (Request::ScreenSessions { numbers: Vec::new() }, b"screen-sessions\0\0".to_vec()),
        (Request::SessionOf { login: 412 }, b"session-of\x00412\0".to_vec()),
    ];
    for (request, bytes) in requests {
        assert_eq!(request.encode(), bytes);
        let shown = format!("{request:?}");
        assert!(!shown.contains("pw"), "{shown}");
        assert_eq!(Request::decode(&bytes), Ok(request));
    }
    for malformed in [
        b"screen-new-password\0\0new pw\0".as_slice(),
        b"screen-ready\0-1\0",
        b"screen-app\x00412\0org.example.notes\0shown\0\0today\0",
        b"screen-app\x00412\0org.example.notes\0shown\0main\0today\0a1\0more\0",
        b"screen-program\x00412\0person\0logs\0boot\0/home/ana\0a1\0more\0",
        b"screen-run\x00412\0shown\0window\0person\0\0",
        b"screen-run\x00412\0shown\0window\0root\0\0\0vi\0",
        b"end-screen-session\x00412\0maybe\0",
        b"end-program\x00412\0",
        b"end-program\x00412\0-803\0",
        b"end-program\x00412\x00803\0now\0",
        b"screen-sessions\x00412,,x\0",
    ] {
        assert!(Request::decode(malformed).is_err(), "{malformed:?}");
    }
}

#[test]
fn the_sessions_authd_keeps_come_with_their_terminals() {
    use super::screens::KeptScreen;
    let kept = [
        KeptScreen { number: 412, terminals: vec![640, 702] },
        KeptScreen { number: 530, terminals: Vec::new() },
    ];
    let words = KeptScreen::encode_all(&kept);
    assert_eq!(words, "412=640,702 530");
    assert_eq!(KeptScreen::decode_all(&words), kept);
    assert_eq!(KeptScreen::decode_all(""), []);
    // A word that names no session, or no process, is passed over.
    assert_eq!(
        KeptScreen::decode_all("x 412=640,x 412= 530"),
        [KeptScreen { number: 412, terminals: Vec::new() }, kept[1].clone(),]
    );
}

#[test]
fn the_guest_requests_read_back() {
    let requests = [
        (Request::Guest { on: true, now: false }, b"guest\0on\0".to_vec()),
        (Request::Guest { on: false, now: false }, b"guest\0off\0".to_vec()),
        (Request::Guest { on: false, now: true }, b"guest\0off\0now\0".to_vec()),
    ];
    for (request, bytes) in requests {
        assert_eq!(request.encode(), bytes);
        assert_eq!(Request::decode(&bytes), Ok(request));
    }
    assert_eq!(
        format!("{:?}", Request::Guest { on: false, now: true }),
        "Guest { on: false, now: true }"
    );
    // `now` ends a session for `off` alone: turning the guest on ends none.
    for malformed in
        [b"guest\0on\0now\0".as_slice(), b"guest\0\0", b"guest\0yes\0", b"guest\0off\0later\0"]
    {
        assert!(Request::decode(malformed).is_err(), "{malformed:?}");
    }
}

#[test]
fn pictures_more_time_at_the_lock_and_started_sessions_read_back() {
    let requests = [
        (Request::SetPicture { name: "ana".into(), remove: false }, b"set-picture\0ana\0".to_vec()),
        (
            Request::SetPicture { name: "ana".into(), remove: true },
            b"set-picture\0ana\0remove\0".to_vec(),
        ),
        (
            Request::AskTimeFor { name: "kim".into(), password: b"pw".to_vec(), minutes: 30 },
            b"ask-time-for\0kim\x0030\0pw\0".to_vec(),
        ),
        (
            Request::ScreenStart { name: "bo".into(), auto: true, command: Vec::new() },
            b"screen-start\0bo\0auto\0".to_vec(),
        ),
        (
            Request::ScreenStart {
                name: "bo".into(),
                auto: false,
                command: vec!["terminal".into(), "-e".into()],
            },
            b"screen-start\0bo\0asked\0terminal\0-e\0".to_vec(),
        ),
    ];
    for (request, bytes) in requests {
        assert_eq!(request.encode(), bytes);
        let shown = format!("{request:?}");
        assert!(!shown.contains("pw"), "{shown}");
        assert_eq!(Request::decode(&bytes), Ok(request));
    }
    let mut asked =
        Request::AskTimeFor { name: "kim".into(), password: b"pw".to_vec(), minutes: 5 };
    asked.wipe();
    let Request::AskTimeFor { password, .. } = &asked else { unreachable!() };
    assert!(password.iter().all(|&byte| byte == 0));
    for malformed in [
        b"set-picture\0ana\0keep\0".as_slice(),
        b"ask-time-for\0kim\x000\0pw\0",
        b"ask-time-for\0kim\0x\0pw\0",
        b"screen-start\0",
        b"screen-start\0bo\0",
        b"screen-start\0bo\0maybe\0",
    ] {
        assert!(Request::decode(malformed).is_err(), "{malformed:?}");
    }
}

#[test]
fn a_password_typed_at_a_prompt_goes_with_its_request() {
    let mut prompted = Request::Prompted { id: 3, typed: Prompted::Password(b"hunter2".to_vec()) };
    prompted.wipe();
    let Request::Prompted { typed: Prompted::Password(password), .. } = &prompted else {
        panic!("{prompted:?}");
    };
    assert!(password.is_empty());
}

#[test]
fn a_question_about_a_press_is_read_only_as_it_is_written() {
    let asked = crate::request::PressAsked { id: 7, process: 640, serial: 31 };
    let line = asked.encode();
    assert_eq!(line, "press 7 640 31\n");
    assert!(line.len() <= crate::request::PressAsked::LINE_MAX);
    assert_eq!(crate::request::PressAsked::decode(line.trim_end()), Some(asked));
    for wrong in ["", "press", "press 7 640", "press 7 640 31 1", "press 7 640 -1", "ok"] {
        assert_eq!(crate::request::PressAsked::decode(wrong), None, "{wrong}");
    }
    for wrong in [&b"pressed\x007\0maybe\0"[..], b"pressed\0x\0yes\0", b"presses\0now\0"] {
        assert!(Request::decode(wrong).is_err(), "{wrong:?}");
    }
}

#[test]
fn a_window_server_tells_the_two_lines_of_authds_apart() {
    let (waits, press) = (WorkWaits(3), PressAsked { id: 3, process: 640, serial: 31 });
    assert_eq!((waits.encode(), press.encode()), ("waits 3\n".into(), "press 3 640 31\n".into()));
    assert_eq!(WorkWaits::decode("waits 3"), Some(waits));
    assert_eq!(PressAsked::decode("waits 3"), None);
    for line in ["press 3 640 31", "waits", "waits 3 4", "waits -1", "waits x"] {
        assert_eq!(WorkWaits::decode(line), None, "{line}");
    }
}

#[test]
fn a_request_for_a_key_names_a_kind_and_uses_there_are() {
    for malformed in [
        b"security-key-add\0bob\0pw\0tag\0x\0elevate\0pin4\0\0".as_slice(),
        b"security-key-add\0bob\0pw\0card\0x\0\0pin4\0\0",
        b"security-key-add\0bob\0pw\0card\0x\0elevate\0pin4\0zz\0",
        b"security-key-remove\0bob\0-1\0",
        b"key-proof\0bob\0ssh\0pin4\0",
        b"key-proof\0bob\0elevate\0",
    ] {
        assert!(Request::decode(malformed).is_err(), "{malformed:?}");
    }
}
