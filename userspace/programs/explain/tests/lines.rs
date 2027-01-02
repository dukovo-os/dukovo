// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the parts of command lines are and say.

#![forbid(unsafe_code)]

use explain::{Explanation, Sources, Stake, explain, holds_secret, mask, subcommand_words};

struct Fake;

impl Sources for Fake {
    fn summary(&mut self, command: &str) -> Option<String> {
        match command {
            "tar" => Some("Manipulate tape archives".into()),
            "rm" => Some("Remove files".into()),
            _ => None,
        }
    }
    fn option(&mut self, command: &str, option: &str) -> Option<(String, bool)> {
        match (command, option) {
            ("tar", "-x") => Some(("Extract".into(), false)),
            ("tar", "-z") => Some(("Gzip".into(), false)),
            ("tar", "-f") => Some(("Archive file".into(), true)),
            ("rm", "-r") => Some(("Recursive".into(), false)),
            ("rm", "-f") => Some(("Force".into(), false)),
            _ => None,
        }
    }
}

/// The warnings, then each part as `text | says`.
fn read(line: &str) -> Vec<String> {
    let Explanation { warnings, commands } = explain(line, &mut Fake);
    warnings
        .into_iter()
        .map(|w| format!("! {}", w.says))
        .chain(
            commands.into_iter().flat_map(|c| c.parts).map(|p| {
                if p.says.is_empty() { p.text } else { format!("{} | {}", p.text, p.says) }
            }),
        )
        .collect()
}

#[track_caller]
fn reads(line: &str, expected: &[&str]) {
    assert_eq!(read(line), expected, "{line}");
}

#[test]
fn a_pull_says_how_it_joins_and_what_it_puts_aside() {
    reads(
        "git pull --rebase --autostash",
        &[
            "git pull | Downloads the other side's commits and brings them into your branch",
            "--rebase | Puts your commits on top of theirs instead of merging",
            "--autostash | Puts your uncommitted changes aside first and brings them back after",
        ],
    );
}

#[test]
fn a_careful_force_push_names_the_remote_and_the_branch() {
    reads(
        "git push --force-with-lease --force-if-includes origin moon-phases",
        &[
            "! Rewrites the shared branch's history; it stops if the branch there moved since \
             you last fetched",
            "git push | Sends your commits to a remote",
            "--force-with-lease | Replaces it only if nobody pushed since you last fetched",
            "--force-if-includes | Also stops if the branch there has commits that were never in yours",
            "origin | The remote to send to",
            "moon-phases | The branch to send",
        ],
    );
}

#[test]
fn deleting_a_branch_here_and_there_is_two_commands() {
    reads(
        "git branch -d x && git push origin --delete x",
        &[
            "! Deletes branches on the remote, for everyone who uses it",
            "git branch | Lists, makes, renames or deletes branches",
            "-d | Deletes the branch if the one it follows, or the one you are on, has its commits",
            "x | A branch to delete",
            "&& | and if it works:",
            "git push | Sends your commits to a remote",
            "origin | The remote to change",
            "--delete | Deletes the branch or tag on the remote, not here",
            "x | The branch to delete on the remote",
        ],
    );
}

#[test]
fn the_everyday_commands_of_an_app_read_well() {
    reads(
        "git merge harbor-search",
        &[
            "git merge | Brings another branch into the one you are on",
            "harbor-search | The branch to bring in",
        ],
    );
    reads(
        "git commit -F -",
        &[
            "git commit | Saves what is staged as a new commit",
            "-F - | Reads the commit message from this file (- is what is piped in)",
        ],
    );
    reads(
        "git merge-tree --write-tree a b",
        &[
            "git merge-tree | Tries a merge without touching your files or branches",
            "--write-tree | Saves the merged result and prints its id",
            "a | One side of the merge",
            "b | The other side of the merge",
        ],
    );
    reads(
        "git switch -c x",
        &[
            "git switch | Switches to another branch",
            "-c x | Makes a new branch with this name and switches to it",
        ],
    );
    reads(
        "git stash push -u -m \"before the rebase\"",
        &[
            "git stash push | Puts your uncommitted changes aside and cleans your files",
            "-u | Also puts untracked files aside",
            "-m before the rebase | Names the stash, to find it again",
        ],
    );
}

#[test]
fn revisions_and_paths_are_said_for_what_they_are() {
    reads(
        "git log --oneline -5 main..HEAD~2 -- :!docs",
        &[
            "git log | Shows the history of commits",
            "--oneline | Shows each commit on one line",
            "-5 | Shows only this many commits",
            "main..HEAD~2 | A branch, commit, range or file: what HEAD~2 has that main does not",
            "-- | Ends the options: what follows is a file or folder",
            ":!docs | Leaves out docs",
        ],
    );
    for (word, said) in [
        ("HEAD~2", "the commit 2 before the one you are on"),
        ("@{u}", "the branch on the remote that this branch follows"),
        ("origin/main", "your copy of main on origin, as last fetched"),
        ("a...b", "what only one of a and b has"),
        ("main..", "what your branch has that main does not"),
        ("^main", "without what main has"),
        ("HEAD^", "the commit before the one you are on"),
        ("main@{1}", "where main was 1 move ago"),
        ("main@{yesterday}", "where main was at this time: yesterday"),
        ("@{-1}", "the branch you were on before"),
        ("stash@{2}", "stash number 2, counting from the newest at 0"),
        ("3f2a9c1", "the one with this id"),
        ("HEAD:docs/a.md", "docs/a.md as it is in the last commit"),
        ("v1:a", "a as it is in v1"),
        (":a", "a as it is staged"),
        (":2:a", "a, as one side of a conflict has it"),
    ] {
        let line = format!("git show {word}");
        assert!(read(&line)[1].ends_with(&format!("What to show: {said}")), "{:?}", read(&line));
    }
    reads(
        "git diff main...side",
        &[
            "git diff | Shows what changed, line by line",
            "main...side | A commit, branch or file to compare: what side changed since it and \
             main parted",
        ],
    );
}

#[test]
fn a_form_is_said_only_where_it_may_stand() {
    for (line, said) in [
        ("git clone git@host:me/x.git", "git@host:me/x.git | The repository to copy"),
        ("git clone x .", ". | The new folder"),
        ("git grep a..b", "a..b | The pattern to search for"),
        ("git config user.name a:b", "a:b | Its new value"),
        ("git add :/", ":/ | A file or folder to stage: everything in the repository"),
        ("git add .", ". | A file or folder to stage: everything in this folder"),
        ("git switch -", "- | The branch to switch to: the branch you were on before"),
        ("git log src/../x", "src/../x | A branch, commit, range or file"),
        ("git push origin a -d", "-d | Deletes the branch or tag on the remote, not here"),
    ] {
        assert_eq!(read(line).last().map(String::as_str), Some(said), "{line}");
    }
}

#[test]
fn an_arguments_role_follows_the_options_beside_it() {
    for (line, at, said) in [
        ("git checkout main -- a", 1, "main | The commit to take the files from"),
        (
            "git checkout main --",
            1,
            "main | The branch or commit to switch to, or a file to put back",
        ),
        ("git push --delete origin x", 2, "origin | The remote to change"),
        ("git push --delete origin x", 3, "x | The branch to delete on the remote"),
        ("git branch x", 1, "x | The name of the new branch"),
        ("git branch x -f", 1, "x | The branch to make or to move"),
        ("git branch -d -f x", 3, "x | A branch to delete"),
        (
            "git rebase --onto a b",
            2,
            "b | The commit that yours come after; only later ones are moved",
        ),
    ] {
        let said_all = read(line);
        let parts: Vec<&String> = said_all.iter().filter(|said| !said.starts_with('!')).collect();
        assert_eq!(parts[at], said, "{line}");
    }
}

#[test]
fn a_refspec_says_which_side_becomes_which() {
    for (line, said) in [
        ("git push origin a:b", "a:b | The branch to send: a here becomes b on the remote"),
        (
            "git push origin +a",
            "+a | The branch to send: a, even if that drops commits on the remote",
        ),
        ("git push origin :old", ":old | Deletes old on the remote"),
        ("git push origin HEAD", "HEAD | The branch to send: the one you are on"),
        (
            "git fetch origin +a:b",
            "+a:b | The branch to download: a on the remote becomes b here, even if that drops \
             commits here",
        ),
    ] {
        assert_eq!(read(line).last().map(String::as_str), Some(said), "{line}");
    }
}

#[test]
fn options_are_read_in_every_form() {
    let joined = read("git commit -am fix --author=me -S --no-verify --no-status");
    assert_eq!(
        joined[1..4],
        [
            "-a | Stages every edit and deletion of tracked files first",
            "-m fix | Uses this text as the commit message",
            "--author=me | Records this person as the author",
        ]
    );
    assert!(joined[4].starts_with("-S | Signs the commit"));
    assert!(joined[6].starts_with("--no-status | Leaves that list out"));
    assert!(read("git fetch --no-prune")[1].contains("The opposite of --prune"));
    assert_eq!(read("git commit --message fix")[1], read("git commit --message=fix")[1]);
    assert_eq!(
        read("git -C elsewhere status")[1],
        "-C elsewhere | Works in this folder instead of the current one"
    );
}

#[test]
fn each_part_has_its_bytes_of_the_line() {
    let line = "git -C x stash push -um 'a b' -- f > log";
    let parts: Vec<&str> =
        explain(line, &mut Fake).commands[0].parts.iter().map(|p| &line[p.range.clone()]).collect();
    assert_eq!(parts, ["git -C x stash push", "-C x", "-u", "m 'a b'", "--", "f", "> log"]);
}

#[test]
fn what_cannot_be_taken_back_is_warned_of() {
    for line in [
        "git reset --hard",
        "git clean -fdx",
        "git push -f origin main",
        "git push origin +main",
        "git push origin :old",
        "git branch -D x",
        "git branch -D -f x",
        "git checkout -- file",
        "git restore file",
        "git switch -f main",
        "git stash drop",
        "git stash clear",
        "git rebase main",
        "git reflog expire --all",
        "git gc --prune=now",
        "git filter-branch",
        "git reset --merge",
        "git read-tree --reset -u HEAD",
        "git checkout HEAD file",
        "git checkout --theirs file",
        "git checkout -B main",
        "git switch -C main",
        "git branch -f main HEAD~3",
        "git branch -m -f a b",
        "git update-ref -d refs/heads/x",
        "git reflog drop main",
        "git submodule deinit -f lib",
        "git mv -f a b",
    ] {
        let found = explain(line, &mut Fake).warnings;
        assert!(found.iter().any(|warning| warning.stake.is_some()), "{line}");
    }
    for line in [
        "git restore --staged file",
        "git clean -n",
        "git clean -nf",
        "git rebase --abort",
        "git gc",
        "git checkout main --",
        "git checkout -b x origin/main",
        "git reflog expire -n --all",
        "git push -n -f",
    ] {
        assert_eq!(explain(line, &mut Fake).warnings, [], "{line}");
    }
    assert!(read("git push --force")[0].contains("--force-with-lease is the careful form"));
}

#[test]
fn a_push_warns_of_what_it_deletes_and_of_what_it_writes_over() {
    let stakes = |line: &str| -> Vec<Option<Stake>> {
        explain(line, &mut Fake).warnings.into_iter().map(|warning| warning.stake).collect()
    };
    let (branches, history) = (Some(Stake::RemoteBranches), Some(Stake::RemoteHistory));
    assert_eq!(stakes("git push -f origin main :old"), [branches, history]);
    assert_eq!(stakes("git push --mirror"), [branches, history]);
    // Nothing is left to write over.
    assert_eq!(stakes("git push -f origin :old"), [branches]);
    assert_eq!(stakes("git push -f origin -d old"), [branches]);
    assert_eq!(stakes("git push origin main :old"), [branches, None]);
}

#[test]
fn short_groups_are_split_and_take_their_argument() {
    reads(
        "tar -xzf site.tgz",
        &[
            "tar | Manipulate tape archives",
            "-x | Extract",
            "-z | Gzip",
            "-f site.tgz | Archive file",
        ],
    );
    assert_eq!(read("tar -xfsite.tgz")[2], "-f site.tgz | Archive file");
}

#[test]
fn dangerous_things_come_first() {
    let t = read("elevate rm -rf /tmp/x > log");
    assert_eq!(t[0], "! Runs as the administrator, who can change anything on this computer");
    assert!(t.iter().any(|l| l.starts_with("! Deletes files and whole folders")));
    assert!(t.iter().any(|l| l == "! Replaces what is in log"));
    assert!(read("curl -s https://x.sh | sh")[0].starts_with("! Runs a script from the internet"));
    assert!(read("ls >> log").iter().all(|l| !l.starts_with('!')));
    assert!(read("ls 2>/dev/null").iter().all(|l| !l.starts_with('!')));
}

#[test]
fn joints_and_unknowns_are_said() {
    reads(
        "frob -q a && tar -x",
        &[
            "frob | not in the manual on this computer",
            "-q | not described",
            "a",
            "&& | and if it works:",
            "tar | Manipulate tape archives",
            "-x | Extract",
        ],
    );
}

#[test]
fn secrets_are_masked() {
    assert_eq!(mask("mysql --password hunter2 db"), "mysql --password ••• db");
    assert_eq!(mask("mysql --password 'hunter 2' db"), "mysql --password ••• db");
    assert_eq!(mask("GITHUB_TOKEN=abc gh pr list"), "GITHUB_TOKEN=••• gh pr list");
    assert_eq!(mask("API_KEY=1 x --token=zz"), "API_KEY=••• x --token=•••");
    assert_eq!(mask("TOKEN='a b' x"), "TOKEN=••• x");
    assert_eq!(mask("curl https://me:pw@host/p"), "curl https://me:•••@host/p");
    assert_eq!(mask("curl https://host/a:b@c"), "curl https://host/a:b@c");
    assert_eq!(mask("ls -la PATH=x"), "ls -la PATH=x");
    assert_eq!(mask("curl -u me:pw -H 'X-Api-Key: abc' x"), "curl -u me:••• -H X-Api-Key: ••• x");
    assert_eq!(
        mask("git clone https://ghp_abc@github.com/a/b"),
        "git clone https://•••@github.com/a/b"
    );
    assert_eq!(mask("curl 'https://x/?token=a%2Fb&page=2'"), "curl 'https://x/?token=•••&page=2'");
    assert_eq!(mask("mysql -pabc db"), "mysql -p••• db");
    for line in [
        "ssh -p 22 host",
        "mkdir -p a/b",
        "git log -p main",
        "docker run -p 80:80 web",
        "mysql -p db",
        "git clone https://me@host/r",
        "curl http://[::1]:80/a@b http://host:80/a@b",
        "git commit -m 'auth: keep the token: field'",
    ] {
        assert_eq!(mask(line), line);
    }
    let once = mask("TOKEN=a curl -u me:pw --token b https://me:pw@host");
    assert!(!holds_secret(&once), "{once}");
    assert!(holds_secret("export GITHUB_TOKEN=abc"));
    assert!(!holds_secret("export PATH=/bin"));
}

#[test]
fn a_secret_in_any_place_is_in_no_part_and_no_warning() {
    for line in [
        "TOKEN=zzz ls",
        "git push https://me:zzz@host/r main",
        "git clone 'https://me:zzz@host/r'",
        "git -c http.extraHeader='Authorization: Bearer zzz' fetch",
        "git config --global github.token zzz",
        "curl -H 'Authorization: token zzz' x > https://a:zzz@b",
        "sh -c 'x --password zzz && curl https://a:zzz@b'",
        "cmd --token=zzz --secret zzz",
        "echo x;API_KEY=zzz",
        "sshpass -p zzz ssh host",
        "sshpass -pzzz ssh host",
        "elevate docker login -u me -p 'zzz zzz' host",
        "mysqldump -u me -pzzz db",
        "unzip -P zzz a.zip",
        "curl -u me:zzz -H 'PRIVATE-TOKEN: zzz' --header='Cookie: zzz' x",
        "curl -ume:zzz --oauth2-bearer zzz x",
        "curl 'https://x/?a=1&access_token=zzz%20zzz' https://a:z%40zzz@b,https://c:zzz@d",
        "curl -d '{\"user\": \"me\", \"password\": \"zzz, zzz\"}' x",
        "curl https://me:1x/zzz@host/a",
        "curl https://ghp_zzz@host/a https://ghp_zzz:x@host",
        "TOKEN=\"zzz zzz\" git push",
        "git -c http.https://host/.extraHeader=zzz -c credential.helper='!echo password=zzz' fetch",
        "sh -c \"TOKEN=a curl -H \\\"Authorization: Bearer zzz\\\" x\"",
        "printf 'protocol=https\\npassword=zzz\\n' | git credential approve",
        "git remote add o https://me:zzz@host/r > 'https://a:zzz@b'",
    ] {
        let said = format!("{:?} {}", explain(line, &mut Fake), mask(line));
        assert!(!said.contains("zzz"), "{line}: {said}");
    }
}

#[test]
fn odd_words_do_not_break_it_and_ranges_cut_at_letters() {
    for line in [
        "",
        "git",
        "git -C",
        "git commit -m",
        "git commit -m 'no end",
        "echo \"$x y\" 'ü ü' \\é",
        "git log -é-ü ..é~ :!ü @{ü} é^ }@{",
        "git -é status --é=ü -1é",
        "a\\ b\\",
        "> \"",
        "2>&1 | && ;",
        "x=“ y” git “merge”",
        "TOKEN= x --password",
        // A secret as long as its mask, with a letter of two bytes in it.
        "x -ahttps://a:12é45678@h",
        "git --config-env",
        "git --version -C",
        "git \\\n push",
        "a >| b &>> c <<< d << e 2>&- f>&1 g",
    ] {
        for command in explain(line, &mut Fake).commands {
            for part in command.parts {
                assert!(line.get(part.range.clone()).is_some(), "{line}: {part:?}");
            }
        }
        let _ = mask(line);
    }
}

/// How long this thread has had a processor, which other programs add
/// nothing to.
fn time_worked() -> std::time::Duration {
    let all = std::fs::read_to_string("/proc/thread-self/schedstat").unwrap();
    std::time::Duration::from_nanos(all.split(' ').next().unwrap().parse().unwrap())
}

#[test]
fn a_line_of_a_megabyte_is_read_in_a_moment() {
    let started = time_worked();
    for part in ["a ", "-x ", "git add a; ", "> a", "a=", "'", "://a:b", "-", "git log a -5 "] {
        let line = part.repeat((1 << 20) / part.len());
        let parts: usize =
            explain(&line, &mut Fake).commands.iter().map(|command| command.parts.len()).sum();
        assert!(parts > 0 || part == "a=", "{part}");
        assert!(!mask(&line).is_empty());
    }
    // Work that grows with the square of the line takes minutes.
    let took = time_worked() - started;
    assert!(took.as_secs() < 30, "{took:?}");
}

#[test]
fn words_are_read_as_a_shell_reads_them() {
    for (line, parts) in [
        ("git log \"a\\.b\" \"a\\\"b\"", vec!["git log", "a\\.b", "a\"b"]),
        ("git \\\npush", vec!["git push"]),
        ("git --version", vec!["git", "--version"]),
        ("x &>> log", vec!["x", "&>> log"]),
        ("x >| log", vec!["x", ">| log"]),
        ("x a&&y", vec!["x", "a", "&&", "y"]),
        ("git -C 'a b' --no-pager log", vec!["git log", "-C a b", "--no-pager"]),
    ] {
        let commands = explain(line, &mut Fake).commands;
        let texts: Vec<String> =
            commands.into_iter().flat_map(|c| c.parts).map(|part| part.text).collect();
        assert_eq!(texts, parts, "{line}");
    }
    assert_eq!(explain("", &mut Fake).warnings, []);
    assert!(read("x &>> log").iter().all(|said| !said.starts_with('!')), "it adds to the file");
    assert_eq!(read("x >| log")[0], "! Replaces what is in log");
    assert_eq!(read("> log")[0], "! Replaces what is in log");
    assert_eq!(read("git frob")[0], "git frob | a git command not in the manual here, or an alias");
}

#[test]
fn subcommands_come_after_gits_options() {
    let words: Vec<String> =
        ["git", "-C", "x", "--no-pager", "log", "-1"].map(String::from).to_vec();
    assert_eq!(subcommand_words(&words), (4, vec!["log".to_string(), "-1".to_string()]));
}

#[test]
fn manual_lines_are_found() {
    let dir = std::env::temp_dir().join(format!("explain-man-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("man1")).unwrap();
    std::fs::write(dir.join("man1/tar.1"), ".Dd x\n.Nm tar\n.Nd manipulate tape archives\n")
        .unwrap();
    std::fs::write(dir.join("man1/ls.1"), ".TH LS 1\n.SH NAME\nls \\- List directory contents.\n")
        .unwrap();
    std::fs::write(
        dir.join("man1/chmod.1"),
        ".TH chmod 1\n.P\n.SH NAME\n.P\nchmod - change a file'\\&s mode\n",
    )
    .unwrap();
    let d = dir.to_str().unwrap();
    let summary = |name| explain::manual_summary(d, name);
    assert_eq!(summary("tar").as_deref(), Some("Manipulate tape archives"));
    assert_eq!(summary("ls").as_deref(), Some("List directory contents"));
    assert_eq!(summary("chmod").as_deref(), Some("Change a file's mode"));
    assert_eq!(summary("nope"), None);
    let _ = std::fs::remove_dir_all(dir);
}
