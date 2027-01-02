// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use file_work::git_settings::{Settings, Signing, SigningFormat};
use sysapi::time::thread_cpu_ns;

use super::files::{Files, plain};
use super::{Unreadable, read, settings};

mod against_git;

/// A home of its own, removed with the test.
struct Home(PathBuf);

impl Home {
    fn new() -> Home {
        static LAST: AtomicU32 = AtomicU32::new(0);
        let number = LAST.fetch_add(1, Ordering::Relaxed);
        let name = format!("docd-git-{}-{number}", std::process::id());
        let path = std::env::temp_dir().join(name);
        fs::create_dir_all(path.join(".config/git")).unwrap();
        Home(path.canonicalize().unwrap())
    }

    fn write(&self, name: &str, text: impl AsRef<[u8]>) {
        fs::write(self.0.join(name), text).unwrap();
    }

    fn read(&self) -> Result<Settings, Unreadable> {
        read(&self.0)
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Numbers that look random and are the same in every run.
struct Dice(u64);

impl Dice {
    fn of(&mut self, count: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 % count as u64).unwrap()
    }
}

#[test]
fn the_values_and_what_differs_under_a_condition_are_told() {
    let home = Home::new();
    home.write(
        ".config/git/config",
        "[user]\nname = Old\nemail = ada@example.org\n[init]\ndefaultBranch = main\n",
    );
    home.write(
        ".gitconfig",
        "[user]\nname = Ada\nsigningKey = ~/.ssh/id.pub\n[gpg]\nformat = ssh\n\
         [commit]\ngpgSign\n[includeIf \"gitdir:~/Work/\"]\npath = work\n\
         [includeIf \"gitdir:~/Same/\"]\npath = same\n\
         [includeIf \"hasconfig:remote.*.url:git@host:**\"]\npath = open\n",
    );
    home.write("work", "[user]\nemail = ada@work.example\nsigningKey = 0xABCDEF0123456789\n");
    home.write("same", "[user]\nname = Ada\n[core]\nsshCommand = x\n");
    home.write("open", "[commit]\ngpgSign = false\n");
    let settings = home.read().unwrap();
    assert_eq!(settings.usual.name.as_deref(), Some("Ada"));
    assert_eq!(settings.usual.email.as_deref(), Some("ada@example.org"));
    let key = "~/.ssh/id.pub".to_owned();
    assert_eq!(settings.usual.signing, Some(Signing { format: SigningFormat::Ssh, key }));
    assert_eq!(settings.signs_commits, Some(true));
    assert_eq!(settings.default_branch.as_deref(), Some("main"));
    assert_eq!(settings.left_out, 0);
    let [work, open] = &settings.rules[..] else { panic!("{:?}", settings.rules) };
    assert_eq!(work.condition(), "gitdir:~/Work/");
    assert_eq!(work.identity.name, None);
    assert_eq!(work.identity.email.as_deref(), Some("ada@work.example"));
    let key = "0xABCDEF0123456789".to_owned();
    assert_eq!(work.identity.signing, Some(Signing { format: SigningFormat::Ssh, key }));
    assert_eq!(open.condition(), "hasconfig:remote.*.url:git@host:**");
    assert_eq!(open.signs_commits, Some(false));
}

#[test]
fn no_files_say_nothing() {
    assert_eq!(Home::new().read(), Ok(Settings::default()));
}

#[test]
fn nothing_of_a_dangerous_key_leaves_the_module() {
    let home = Home::new();
    let keys = [
        "credential \"https://x\"]\nhelper",
        "credential]\nusername",
        "http]\nextraHeader",
        "http \"https://x\"]\nproxy",
        "url \"https://SECRET@host/\"]\ninsteadOf",
        "core]\nsshCommand",
        "core]\nhooksPath",
        "core]\nfsmonitor",
        "core]\npager",
        "core]\neditor",
        "alias]\nlg",
        "gpg]\nprogram",
        "gpg \"ssh\"]\nprogram",
        "gpg \"ssh\"]\ndefaultKeyCommand",
        "filter \"x\"]\nclean",
        "diff]\nexternal",
        "sendemail]\nsmtpPass",
        "github]\ntoken",
        "user]\npassword",
        "user \"SECRET\"]\nname",
        "remote \"origin\"]\nurl",
    ];
    let mut text = String::new();
    for key in keys {
        text += &format!("[{key} = SECRET\n");
    }
    text += "[includeIf \"onbranch:SECRET\"]\npath = other\n";
    text += "[includeIf \"gitdir:~/w/\"]\npath = SECRET\n";
    home.write("SECRET", "[core]\nsshCommand = SECRET\n");
    home.write("other", "[user]\nname = n\n");
    home.write(".gitconfig", text);
    let settings = home.read().unwrap();
    assert_eq!(settings.left_out, 1, "the condition on a branch");
    let answer = serde_json::to_string(&settings).unwrap();
    assert!(!answer.contains("SECRET"), "{answer}");
}

#[test]
fn a_condition_with_a_password_in_its_address_is_left_out_and_counted() {
    let home = Home::new();
    home.write("other", "[user]\nname = n\n");
    let told = |condition: &str| {
        home.write(".gitconfig", format!("[includeIf \"{condition}\"]\npath = other\n"));
        let settings = home.read().unwrap();
        assert_eq!(settings.rules.len() + settings.left_out as usize, 1, "{condition}");
        settings.rules.first().is_some_and(|rule| rule.condition() == condition)
    };
    for address in [
        "https://SECRET@host/**",
        "https://ada:SECRET@host/**",
        "https://ada:SEC/RET@host/**",
        "HTTPS://SECRET@host/**",
        "ssh://ada:SECRET@host/**",
        "ada:SECRET@host:team/**",
        "**SECRET@host/**",
        "https://host/team/**?private_token=SECRET",
    ] {
        assert!(!told(&format!("hasconfig:remote.*.url:{address}")), "{address}");
    }
    for address in
        ["https://host/**", "ssh://git@host/**", "git@host:team/**", "**/team/**", "/srv/a@b/**"]
    {
        let is_told = told(&format!("hasconfig:remote.*.url:{address}"));
        // The last is a path, and no more than careful.
        assert_eq!(is_told, !address.starts_with("/srv"), "{address}");
    }
    assert!(told("gitdir:~/a@b/") && told("gitdir/i:~/work/"));
    // Kinds that no app can judge, and a path from the folder of its file.
    for condition in ["onbranch:main", "hasconfig:user.name:x", "gitdir:./work/", "other"] {
        assert!(!told(condition), "{condition}");
    }
}

/// Neither a private key where its public half belongs, nor what stands in the
/// file whose path is told.
#[test]
fn a_signing_key_is_told_by_what_names_it_and_by_nothing_that_signs() {
    let home = Home::new();
    home.write("id", "-----BEGIN OPENSSH PRIVATE KEY-----\nSECRET\n");
    let told = |key: &str| {
        home.write(".gitconfig", format!("[user]\nsigningKey = \"{key}\"\n"));
        let settings = home.read().unwrap();
        let key = settings.usual.signing.map(|signing| signing.key);
        assert_eq!(settings.left_out, u32::from(key.is_none()), "{key:?}");
        key
    };
    for key in [
        "-----BEGIN OPENSSH PRIVATE KEY-----",
        "b3BlbnNzaC1rZXktdjEAAAAA",
        "hunter2",
        "",
        "DEADBEEF0",
        "ssh-ed25519",
        "ssh-ed25519 not base64!",
        "ssh-ed25519 AAAAC3Nz!",
        "other AAAAC3Nz",
    ] {
        assert_eq!(told(key), None, "{key}");
    }
    let path = home.0.join("id").display().to_string();
    let fingerprint = "0x".to_owned() + &"0123456789ABCDEF".repeat(4);
    for key in ["DEADBEEF!", "~/id", &path, &fingerprint, "sk-ssh-ed25519@openssh.com AAAAGnNr"] {
        assert_eq!(told(key).as_deref(), Some(key));
    }
    // The words behind it name a computer.
    let key = "key::ssh-ed25519 AAAAC3Nz";
    assert_eq!(told(&format!("{key} ada@laptop of Ada")).as_deref(), Some(key));
}

#[test]
fn what_a_rule_empties_or_a_second_condition_says_is_counted() {
    let home = Home::new();
    let usual = "[user]\nemail = a@b\nsigningKey = /k\n";
    home.write(
        ".gitconfig",
        format!("{usual}[includeIf \"gitdir:~/w/\"]\npath = w\n[user]\nemail = a@b\n"),
    );
    home.write("w", "[user]\nemail = x@y\nsigningKey =\n");
    let settings = home.read().unwrap();
    // The email that wins is the one behind the rule.
    assert_eq!((settings.rules.len(), settings.left_out), (0, 1), "an emptied key");
    home.write("w", "[user]\nname =\n[gpg]\nformat = ssh\n");
    let settings = home.read().unwrap();
    assert_eq!(settings.left_out, 1, "an emptied name");
    let key = Some(Signing { format: SigningFormat::Ssh, key: "/k".into() });
    assert_eq!(settings.rules[0].identity.signing, key, "the usual key, of another kind");
    let open = "[includeIf \"gitdir:~/w/open/\"]\npath = open\n";
    home.write("w", format!("{open}{open}[user]\nname = n\n"));
    home.write("open", "[user]\nname = open\n");
    let settings = home.read().unwrap();
    assert_eq!((settings.rules.len(), settings.left_out), (1, 1), "a condition within one");
    assert_eq!(settings.rules[0].identity.name.as_deref(), Some("n"));
}

#[test]
fn a_file_of_secrets_that_is_included_gives_nothing() {
    let home = Home::new();
    home.write(".gitconfig", "[user]\nname = n\n[include]\npath = ~/.netrc\n");
    // Not git's format: nothing is told at all.
    home.write(".netrc", "machine host\nlogin ada password SECRET\n");
    let told = home.read().map(|settings| serde_json::to_string(&settings).unwrap());
    assert!(told.is_err() || !told.clone().unwrap().contains("SECRET"), "{told:?}");
    // git's format by chance, with no key that is told.
    home.write(".netrc", "[login]\npassword = SECRET\n");
    let told = serde_json::to_string(&home.read().unwrap()).unwrap();
    assert!(!told.contains("SECRET"), "{told}");
}

#[test]
fn what_is_no_plain_file_or_has_no_end_is_not_read() {
    let home = Home::new();
    let config = home.0.join(".gitconfig");
    let fifo = Command::new("mkfifo").arg(&config).status().unwrap();
    assert!(fifo.success());
    assert_eq!(home.read(), Err(Unreadable), "a fifo");
    for device in ["/dev/zero", "/dev/null"] {
        fs::remove_file(&config).unwrap();
        std::os::unix::fs::symlink(device, &config).unwrap();
        assert_eq!(home.read(), Err(Unreadable), "{device}");
    }
    fs::remove_file(&config).unwrap();
    home.write(".gitconfig", "#".repeat(1 << 20));
    assert!(home.read().is_ok(), "1 MiB is read");
    home.write(".gitconfig", "#".repeat((1 << 20) + 1));
    assert_eq!(home.read(), Err(Unreadable), "past 1 MiB");
    home.write(".gitconfig", "[include]\npath = .gitconfig\n");
    assert_eq!(home.read(), Err(Unreadable), "it includes itself");
    let (one, four) = ("#".repeat(1 << 20), "[include]\npath = 1\npath = 2\npath = 3\npath = 4\n");
    for (name, text) in [("1", &*one), ("2", &one), ("3", &one), ("4", &one), (".gitconfig", four)]
    {
        home.write(name, text);
    }
    assert_eq!(home.read(), Err(Unreadable), "past 4 MiB");
    // Ten deep is taken, as by git, and eleven not.
    let chain = |deep: usize| {
        home.write(".gitconfig", "[include]\npath = 1\n");
        for file in 1..=deep {
            let next = if file < deep { file + 1 } else { 0 };
            home.write(&file.to_string(), format!("[include]\npath = {next}\n"));
        }
        home.read()
    };
    assert!(chain(10).is_ok());
    assert_eq!(chain(11), Err(Unreadable));
    for path in ["1", "missing"] {
        home.write(".gitconfig", format!("[include]\npath = {path}\n").repeat(65));
        home.write("1", "");
        assert_eq!(home.read(), Err(Unreadable), "65 files");
        home.write(".gitconfig", format!("[include]\npath = {path}\n").repeat(64));
        assert!(home.read().is_ok(), "64 files");
    }
}

#[test]
fn files_that_are_made_to_cost_much_cost_little() {
    let home = Home::new();
    let mebibyte = |begin: String, line: &str| {
        let lines = ((1 << 20) - begin.len()) / line.len();
        begin + &line.repeat(lines)
    };
    // What this thread works, which other programs add nothing to.
    let begun = thread_cpu_ns();
    // A copy of the header for each line would be 100 GB.
    home.write(".gitconfig", mebibyte(format!("[{}]\n", "a".repeat(500_000)), "a\n"));
    assert!(home.read().is_ok());
    let header = format!("[includeIf \"gitdir:{}\"]\n", "a".repeat(500_000));
    home.write(".gitconfig", mebibyte(header, "path\n"));
    assert_eq!(home.read().map(|settings| settings.left_out), Ok(1));
    let met = Files::new(&home.0, &plain).values(None).map(|(_, met)| met).unwrap();
    assert_eq!((met.len(), met[0].len()), (1, 1025), "one copy, and no longer than it has to be");
    let mut conditions = String::new();
    for name in 0..30_000 {
        conditions += &format!("[includeIf \"gitdir:{name}\"]path=x\n");
    }
    home.write(".gitconfig", conditions);
    assert_eq!(home.read().map(|settings| settings.left_out), Ok(30_000 - 64));
    // A file counts as often as it is gone through.
    home.write("1", mebibyte("[user]\n".into(), "name\n"));
    for (times, is_read) in [(3, true), (4, false)] {
        home.write(".gitconfig", "[include]\npath = 1\n".repeat(times));
        assert_eq!(home.read().is_ok(), is_read, "{times} times");
    }
    // As do files that no two conditions have in common.
    for (count, is_read) in [(3, true), (4, false)] {
        let mut text = String::new();
        for name in 1..=count {
            home.write(&name.to_string(), "#".repeat(1 << 20));
            text += &format!("[includeIf \"gitdir:/{name}/\"]\npath = {name}\n");
        }
        home.write(".gitconfig", text);
        assert_eq!(home.read().is_ok(), is_read, "{count} files");
    }
    let took = Duration::from_nanos(thread_cpu_ns() - begun);
    assert!(took < Duration::from_secs(20), "{took:?}");
    println!("{took:?}");
}

#[test]
fn a_value_with_a_character_that_does_not_show_is_left_out_and_counted() {
    let home = Home::new();
    home.write(
        ".gitconfig",
        "[user]\nname = Ada\u{202e}ecalevoL\nemail = a\u{200b}@b\n[init]\ndefaultBranch = \"a\\n\"\n",
    );
    let settings = home.read().unwrap();
    assert_eq!(settings.usual.name, None);
    assert_eq!(settings.usual.email, None);
    assert_eq!((settings.default_branch, settings.left_out), (None, 3));
}

#[test]
fn a_long_value_and_what_is_past_the_answer_are_left_out() {
    let home = Home::new();
    let long = "x".repeat(1025);
    home.write(".gitconfig", format!("[user]\nname = {long}\n"));
    assert_eq!(home.read().unwrap().left_out, 1);
    let mut text = String::new();
    for rule in 0..70 {
        text += &format!("[includeIf \"gitdir:/{rule}/\"]\npath = {}\n", rule % 2);
    }
    for file in ["0", "1"] {
        home.write(file, format!("[user]\nname = {}\n", "n".repeat(1024)));
    }
    home.write(".gitconfig", text);
    let settings = home.read().unwrap();
    assert!(serde_json::to_vec(&settings).unwrap().len() <= 64 << 10);
    assert_eq!(settings.rules.len() + settings.left_out as usize, 70);
}

#[test]
fn no_bytes_make_the_reading_fall() {
    let mut dice = Dice(7);
    for _ in 0..20_000 {
        let text: Vec<u8> = (0..dice.of(40))
            .map(|_| b"[]\"\\\n\r\t =#;.ab-\xef\xbb\xbf\0\xff"[dice.of(20)])
            .collect();
        let read = |_: &Path| Ok(Some(text.clone()));
        let _ = settings(&mut Files::new(Path::new("/h"), &read));
    }
}

#[test]
fn a_name_under_home_and_one_beside_its_file_are_found() {
    let home = Home::new();
    fs::create_dir_all(home.0.join("d")).unwrap();
    home.write("d/one", "[include]\npath = two\n");
    home.write("d/two", "[user]\nname = two\n");
    home.write(".gitconfig", "[include]\npath = ~//d/one\n");
    assert_eq!(home.read().unwrap().usual.name.as_deref(), Some("two"));
    for other in ["~root/x", "%(prefix)/x"] {
        home.write(".gitconfig", format!("[include]\npath = {other}\n"));
        assert_eq!(home.read(), Err(Unreadable), "{other}");
    }
    assert!(!Path::new("~root/x").exists());
}
