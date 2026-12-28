// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukovo publish` as a developer runs it, from the first version of a
//! bundle to one that is withdrawn, against a folder and against GitHub.
//!
//! Nothing leaves this computer. A small web server stands in for the
//! developer's and for GitHub's pages, a repository in a folder for the one
//! on GitHub, and a script for its command `gh`. The bundle is one of files,
//! which needs no toolchain to be made.
#![forbid(unsafe_code)]
#![cfg(unix)]

use std::fs;
use std::io::{BufRead as _, BufReader, Write as _};
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};

use bundle_feed::{Address, Feed, Version};
use dkv::minisign::{PublicKey, SecretKey};

const PROGRAM: &str = env!("CARGO_BIN_EXE_dukovo");
const GH: &str = include_str!("publish/gh.sh");
const ID: &str = "org.example.dunes";

/// A developer's computer: a folder with its project, its settings and what
/// stands in for the rest of the world.
struct Desk {
    folder: PathBuf,
    /// The developer's key.
    key: PublicKey,
}

impl Drop for Desk {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

/// Answers each request for a path with what `files` has there.
fn serve(files: impl Fn(&str) -> Option<Vec<u8>> + Send + 'static) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    // It ends with the tests' process.
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut reader = BufReader::new(stream.unwrap());
            let mut first = String::new();
            let _ = reader.read_line(&mut first);
            let mut line = String::new();
            while reader.read_line(&mut line).is_ok_and(|read| read > 2) {
                line.clear();
            }
            let path = first.split(' ').nth(1).unwrap_or("/").trim_start_matches('/');
            let (status, body) = match files(path) {
                Some(body) => ("200 OK", body),
                None => ("404 Not Found", Vec::new()),
            };
            let head = format!(
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let mut stream = reader.into_inner();
            let _ = stream.write_all(&[head.as_bytes(), &body].concat());
        }
    });
    port
}

impl Desk {
    fn new() -> Desk {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let folder = std::env::temp_dir();
        let folder = folder.join(format!("dukovo-publishes-{}-{number}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        for name in ["app/share", "bin", "home", "github"] {
            fs::create_dir_all(folder.join(name)).unwrap();
        }
        let key = SecretKey::generate(&[7; 40]).unwrap();
        let desk = Desk { folder, key: key.public() };
        desk.program("bin/gh", GH);
        desk.write(
            "gitconfig",
            &format!(
                "[user]\nname = Alex\nemail = alex@example.org\n[init]\ndefaultBranch = main\n\
                 [url \"{}\"]\ninsteadOf = git@github.com:alex/dunes.git\n",
                desk.at("dunes.git").display()
            ),
        );
        desk.write("app/share/dunes.txt", "sand\n");
        desk.write("app/README.md", "# Dunes\n\nPictures of *sand* for the background.\n");
        desk.write("app/.gitignore", "/target/\n");
        desk.git(&["init", "--quiet"]);
        desk.write("key", &key.file("Alex", &[0; 32]));
        desk.dukovo(&["key", "use", "../key"]);
        desk
    }

    fn at(&self, path: &str) -> PathBuf {
        self.folder.join(path)
    }

    fn write(&self, path: &str, text: &str) {
        fs::write(self.at(path), text).unwrap();
    }

    /// Writes a script that is run as a program.
    fn program(&self, path: &str, script: &str) {
        self.write(path, script);
        fs::set_permissions(self.at(path), fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn read(&self, path: &str) -> String {
        fs::read_to_string(self.at(path)).unwrap()
    }

    /// `program` in the project, with the environment of this computer and
    /// nothing of who runs the tests.
    fn command(&self, program: impl AsRef<Path>) -> Command {
        let mut command = Command::new(program.as_ref());
        let path = std::env::var("PATH").unwrap();
        command
            .current_dir(self.at("app"))
            .stdin(Stdio::null())
            .env_clear()
            .env("PATH", format!("{}:{path}", self.at("bin").display()))
            .env("HOME", self.at("home"))
            .env("DUKOVO_HOME", self.at("home/dukovo"))
            .env("GIT_CONFIG_GLOBAL", self.at("gitconfig"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GITHUB_HERE", self.at("github"))
            .env("REPOSITORY_HERE", self.at("dunes.git"));
        command
    }

    fn git(&self, arguments: &[&str]) -> String {
        said(&self.command("git").args(arguments).output().unwrap())
    }

    /// Runs `dukovo` with `arguments`, and gives what it said, which it must
    /// have succeeded in.
    fn dukovo(&self, arguments: &[&str]) -> String {
        said(&self.command(PROGRAM).arg("--yes").args(arguments).output().unwrap())
    }

    /// What `dukovo` says as it refuses `arguments`.
    fn refused(&self, arguments: &[&str]) -> String {
        let output = self.command(PROGRAM).arg("--yes").args(arguments).output().unwrap();
        assert!(!output.status.success(), "{arguments:?}: {}", all(&output));
        String::from_utf8(output.stderr).unwrap()
    }

    /// Gives the project the version `version`, published to `to`, and
    /// commits it.
    fn version(&self, version: &str, to: &str, address: &str) {
        self.write(
            "app/bundle.toml",
            &format!(
                "id = \"{ID}\"\nname = \"Dunes\"\nsummary = \"Backgrounds of sand\"\n\
                 kind = \"files\"\nversion = \"{version}\"\nsdk = \"1.0\"\nlicense = \"CC0-1.0\"\n\
                 publisher = \"Alex Example\"\n\n[publish]\nto = \"{to}\"\naddress = \"{address}\"\n\
                 key = \"{}\"\n\n[files]\nfolders = [\"share\"]\n",
                self.key.encoded()
            ),
        );
        self.commit(&format!("Version {version}"));
    }

    fn commit(&self, message: &str) {
        self.git(&["add", "--all"]);
        self.git(&["commit", "--quiet", "--message", message]);
    }
}

fn all(output: &Output) -> String {
    [&output.stdout, &output.stderr].map(|text| String::from_utf8_lossy(text)).concat()
}

fn said(output: &Output) -> String {
    assert!(output.status.success(), "{}", all(output));
    String::from_utf8(output.stdout.clone()).unwrap()
}

/// The versions a computer finds at `address`, the newest first.
fn versions(address: &str) -> Vec<Version> {
    Feed::read(&Address::new(address).unwrap()).unwrap().unwrap().versions()
}

fn names(versions: &[Version]) -> Vec<&str> {
    versions.iter().map(|version| version.version.as_str()).collect()
}

#[test]
fn a_bundle_is_published_to_a_folder_updated_and_withdrawn() {
    let desk = Desk::new();
    let site = desk.at("site");
    let port = serve(move |path| fs::read(site.join(path)).ok());
    let address = format!("http://127.0.0.1:{port}/dunes/");
    desk.version("1.0.0", "../site/dunes", &address);

    desk.write("app/share/more.txt", "not committed\n");
    let why = desk.refused(&["publish"]);
    assert!(why.contains("not committed: share/more.txt"), "{why}");
    fs::remove_file(desk.at("app/share/more.txt")).unwrap();

    let first = desk.dukovo(&["publish"]);
    assert!(first.contains("clean copy in Git, 1.0.0 is its first version"), "{first}");
    assert!(first.contains("takes an address that begins with https:// alone"), "{first}");
    assert_eq!(names(&versions(&address)), ["1.0.0"]);
    let page = desk.read("site/dunes/index.html");
    assert!(page.contains("Pictures of <em>sand</em> for the background."), "{page}");
    let is_out = desk.refused(&["publish"]);
    assert!(is_out.contains("1.0.0 is out already, and a version never changes"), "{is_out}");

    // The words of the changelog go with the next one.
    desk.write(
        "app/CHANGELOG.md",
        "# Changes\n\n## 1.1.0\n\n- A dune at night.\n\n## 1.0.0\n\nThe first.\n",
    );
    desk.version("1.1.0", "../site/dunes", &address);
    let second = desk.dukovo(&["publish"]);
    assert!(second.contains("1.1.0 is higher than 1.0.0"), "{second}");
    let listed = versions(&address);
    assert_eq!(names(&listed), ["1.1.0", "1.0.0"]);
    assert_eq!(listed[0].notes.as_deref(), Some("- A dune at night."));
    let newest = fs::read(desk.at("site/dunes/dunes.dkv")).unwrap();
    assert_eq!(newest.len() as u64, listed[0].length);

    // A copy of the site from before is no site to go on from.
    let old = desk.read("site/dunes/metadata/timestamp.json");
    desk.dukovo(&["publish", "--withdraw", "1.1.0", "--because", "The night is too dark."]);
    let listed = versions(&address);
    assert_eq!(listed[0].withdrawn.as_deref(), Some("The night is too dark."));
    let page = desk.read("site/dunes/index.html");
    assert!(page.contains("Withdrawn: The night is too dark."), "{page}");
    assert!(page.contains("1.0.0 · "), "people get the one before: {page}");
    let taken_back = fs::read(desk.at("site/dunes/dunes.dkv")).unwrap();
    assert_eq!(taken_back.len() as u64, listed[1].length);
    let now = desk.read("site/dunes/metadata/timestamp.json");
    desk.write("site/dunes/metadata/timestamp.json", &old);
    let why = desk.refused(&["publish", "--renew"]);
    assert!(why.contains("older"), "{why}");
    desk.write("site/dunes/metadata/timestamp.json", &now);

    let renewed = desk.dukovo(&["publish", "--renew"]);
    assert!(renewed.contains("the feed of dunes is good until"), "{renewed}");
    let none = desk.refused(&["publish", "--withdraw", "3.0.0", "--because", "Never was."]);
    assert!(none.contains("there is no version 3.0.0"), "{none}");
}

#[test]
fn a_version_is_withdrawn_though_the_file_of_the_one_before_is_another() {
    let desk = Desk::new();
    let site = desk.at("site");
    let port = serve(move |path| fs::read(site.join(path)).ok());
    let address = format!("http://127.0.0.1:{port}/");
    for version in ["1.0.0", "1.1.0"] {
        desk.version(version, "../site", &address);
        desk.dukovo(&["publish"]);
    }
    let listed = versions(&address);
    let before = desk.at("site").join(Feed::file_of(&listed[1]));
    fs::write(before, vec![b'x'; usize::try_from(listed[1].length).unwrap()]).unwrap();

    let withdrawn = desk.dukovo(&["publish", "--withdraw", "1.1.0", "--because", "Too dark."]);
    assert!(withdrawn.contains("There is no other version to get."), "{withdrawn}");
    assert_eq!(versions(&address)[0].withdrawn.as_deref(), Some("Too dark."));
    assert!(!desk.at("site/dunes.dkv").exists());
    assert!(!desk.read("site/index.html").contains("dunes.dkv"));
    desk.version("1.2.0", "../site", &address);
    desk.dukovo(&["publish"]);
    assert!(desk.at("site/dunes.dkv").exists());
}

#[test]
fn a_feed_begins_where_nothing_was_only_when_that_is_known() {
    let desk = Desk::new();
    // Nothing answers there.
    desk.version("1.0.0", "../site", "http://127.0.0.1:1/");
    let why = desk.refused(&["publish"]);
    assert!(why.contains("whether http://127.0.0.1:1/ serves one could not be seen"), "{why}");
    assert!(why.contains("dukovo publish --first"), "{why}");
    desk.dukovo(&["publish", "--first"]);
    assert!(desk.at("site/dunes.dkv").exists());
}

#[test]
fn a_page_that_the_developer_wrote_stays() {
    let desk = Desk::new();
    let site = desk.at("site");
    let port = serve(move |path| fs::read(site.join(path)).ok());
    let address = format!("http://127.0.0.1:{port}/");
    let theirs = "<h1>Alex</h1>\n";
    fs::create_dir_all(desk.at("site")).unwrap();
    desk.write("site/index.html", theirs);
    desk.version("1.0.0", "../site", &address);
    let why = desk.refused(&["publish"]);
    assert!(why.contains("a page that `dukovo` did not write"), "{why}");
    let without = desk.read("app/bundle.toml").replace("[publish]\n", "[publish]\npage = false\n");
    desk.write("app/bundle.toml", &without);
    desk.commit("No page");
    desk.dukovo(&["publish"]);
    assert_eq!(desk.read("site/index.html"), theirs);
    assert_eq!(names(&versions(&address)), ["1.0.0"]);
}

#[test]
fn what_a_version_is_made_of_is_all_in_its_commit() {
    let desk = Desk::new();
    let site = desk.at("site");
    let port = serve(move |path| fs::read(site.join(path)).ok());
    desk.write("app/.gitignore", "/target/\n*.secret\n");
    desk.version("1.0.0", "../site", &format!("http://127.0.0.1:{port}/"));
    // Whatever the developer has Git show.
    desk.git(&["config", "status.showUntrackedFiles", "no"]);
    desk.write("app/share/new.txt", "sand\n");
    let why = desk.refused(&["publish"]);
    assert!(why.contains("not committed: share/new.txt"), "{why}");
    fs::remove_file(desk.at("app/share/new.txt")).unwrap();
    desk.write("app/share/my.secret", "sand\n");
    let why = desk.refused(&["publish"]);
    assert!(why.contains("Git ignores share/my.secret"), "{why}");
    let said = desk.dukovo(&["pack"]);
    assert!(said.contains("Git does not know: share/my.secret"), "{said}");
    fs::remove_file(desk.at("app/share/my.secret")).unwrap();
    desk.dukovo(&["publish"]);
}

#[test]
fn a_test_version_is_beside_the_app_and_counts_on() {
    let desk = Desk::new();
    let site = desk.at("site");
    let port = serve(move |path| fs::read(site.join(path)).ok());
    let address = format!("http://127.0.0.1:{port}/");
    desk.version("1.0.0", "../site", &address);
    let first = desk.dukovo(&["publish", "--test"]);
    assert!(first.contains("dunes 1.0.0-test.1"), "{first}");
    desk.dukovo(&["publish", "--test"]);
    let tests = format!("{address}test/");
    assert_eq!(names(&versions(&tests)), ["1.0.0-test.2", "1.0.0-test.1"]);
    assert!(Feed::read(&Address::new(&address).unwrap()).unwrap().is_none(), "nothing is out");
    // Who has a test version looks for the next one there.
    let package = fs::File::open(desk.at("site/test/dunes.dkv")).unwrap();
    let archive = dkv::zip::Archive::read(&package).unwrap();
    let manifest = archive.read_small(archive.file(dkv::MANIFEST).unwrap(), 1 << 20).unwrap();
    assert!(String::from_utf8(manifest).unwrap().contains(&tests));

    desk.dukovo(&["publish"]);
    assert_eq!(names(&versions(&address)), ["1.0.0"]);
    let why = desk.refused(&["publish", "--test"]);
    assert!(why.contains("1.0.0 is out already"), "{why}");
}

#[test]
fn an_app_whose_key_moved_goes_on_with_both_and_then_with_the_new_one() {
    let desk = Desk::new();
    let site = desk.at("site");
    let port = serve(move |path| fs::read(site.join(path)).ok());
    let address = format!("http://127.0.0.1:{port}/");
    desk.version("1.0.0", "../site", &address);
    desk.dukovo(&["publish"]);
    let old = desk.read("app/bundle.toml");
    let before = Feed::read(&Address::new(&address).unwrap()).unwrap().unwrap();

    let moved = desk.dukovo(&["key", "move"]);
    assert!(moved.contains("commit bundle.toml and rollover"), "{moved}");
    let new = desk.read("app/bundle.toml");
    assert_ne!(old, new);
    // One that ended before it wrote bundle.toml goes on to the same key.
    let links = desk.read("app/rollover");
    desk.write("app/bundle.toml", &old);
    desk.dukovo(&["key", "move"]);
    assert_eq!(desk.read("app/bundle.toml"), new);
    assert_eq!(desk.read("app/rollover"), links);
    let after = Feed::read(&Address::new(&address).unwrap()).unwrap().unwrap();
    assert!(after.version() > before.version(), "the feed was signed again at once");

    desk.write("app/bundle.toml", &new.replace("1.0.0", "1.1.0"));
    desk.commit("Version 1.1.0");
    desk.dukovo(&["publish"]);
    assert_eq!(names(&versions(&address)), ["1.1.0", "1.0.0"]);
    // What an install checks of the new bundle, for who has the old one.
    let package = fs::File::open(desk.at("site/dunes.dkv")).unwrap();
    let checked = dkv::signed::unpack(&package, None).unwrap();
    assert!(new.contains(&checked.key.encoded()));
    let links = dkv::rollover::read(&desk.read("app/rollover")).unwrap();
    assert!(old.contains(&links[0].from.encoded()));
    dkv::rollover::chain(&links, ID, &links[0].from, &checked.key, None).unwrap();
}

/// The remote as the clone has it, which Git finds in a folder of the desk.
const REMOTE: &str = "git@github.com:alex/dunes.git";

impl Desk {
    /// Makes the repository on GitHub, whose pages have a domain of their
    /// own and a file that somebody put there, and gives their address.
    fn on_github(&self) -> String {
        let bare = self.at("dunes.git");
        self.git(&["init", "--quiet", "--bare", &bare.display().to_string()]);
        // GitHub knows each push.
        self.there(&["config", "core.logAllRefUpdates", "always"]);
        let port = serve(move |path| {
            let path = if path.is_empty() { "index.html" } else { path };
            let mut git = Command::new("git");
            git.arg("--git-dir").arg(&bare).args(["show", &format!("gh-pages:{path}")]);
            let said = git.output().unwrap();
            said.status.success().then_some(said.stdout)
        });
        let theirs = self.at("theirs").display().to_string();
        self.git(&["clone", "--quiet", REMOTE, &theirs]);
        self.write("theirs/CNAME", &format!("127.0.0.1:{port}\n"));
        self.write("theirs/robots.txt", "User-agent: *\n");
        self.git(&["-C", &theirs, "add", "--all"]);
        self.git(&["-C", &theirs, "commit", "--quiet", "--message", "Our domain"]);
        self.git(&["-C", &theirs, "push", "--quiet", "origin", "HEAD:gh-pages"]);
        self.git(&["remote", "add", "origin", REMOTE]);
        format!("http://127.0.0.1:{port}/")
    }

    /// What Git says of the repository on GitHub.
    fn there(&self, arguments: &[&str]) -> String {
        let mut git = self.command("git");
        said(&git.arg("--git-dir").arg(self.at("dunes.git")).args(arguments).output().unwrap())
    }

    /// Makes the project a clone that was made a moment ago, as a job of CI
    /// has it.
    fn clone_anew(&self) {
        fs::remove_dir_all(self.at("app/.git")).unwrap();
        self.git(&["init", "--quiet"]);
        self.git(&["remote", "add", "origin", REMOTE]);
        self.git(&["fetch", "--quiet", "origin", "main"]);
        self.git(&["reset", "--quiet", "FETCH_HEAD"]);
    }

    /// A job of CI that has the developer's key.
    fn job(&self, arguments: &[&str]) -> Output {
        self.keyless_job(arguments).env("DUKOVO_KEY", self.read("key")).output().unwrap()
    }

    /// The same in a repository that was not given the key.
    fn keyless_job(&self, arguments: &[&str]) -> Command {
        let mut job = self.command(PROGRAM);
        job.env("CI", "true").env("DUKOVO_HOME", self.at("home/job"));
        job.arg("--yes").args(arguments);
        job
    }
}

#[test]
fn a_job_without_the_key_fails_only_when_something_is_left_to_do() {
    let desk = Desk::new();
    let address = desk.on_github();
    let job = |arguments: &[&str]| desk.keyless_job(arguments).output().unwrap();
    let refused = |arguments: &[&str]| {
        let output = job(arguments);
        assert!(!output.status.success(), "{}", all(&output));
        all(&output)
    };
    desk.version("1.0.0", "github", &address);
    let why = refused(&["publish", "--built", "nowhere"]);
    assert!(why.contains("1.0.0 is not published: this job lacks the app's key"), "{why}");
    assert!(why.contains("dukovo key github"), "{why}");
    let left = said(&job(&["publish", "--renew"]));
    assert!(left.contains("nothing is published at"), "{left}");

    desk.dukovo(&["publish"]);
    let left = said(&job(&["publish", "--built", "nowhere"]));
    assert!(left.contains("1.0.0 is out already"), "{left}");
    let left = said(&job(&["publish", "--renew"]));
    assert!(left.contains("this job lacks the key to renew it"), "{left}");
}

#[test]
fn a_bundle_is_published_to_the_pages_and_releases_of_its_repository() {
    let desk = Desk::new();
    let address = desk.on_github();
    desk.version("1.0.0", "github", &address);
    let first = desk.dukovo(&["publish"]);
    assert_eq!(names(&versions(&address)), ["1.0.0"], "{first}");
    let head = desk.git(&["rev-parse", "HEAD"]);
    assert_eq!(desk.there(&["rev-parse", "main"]), head, "the commit was pushed");
    assert_eq!(desk.read("github/releases/v1.0.0/about"), format!("{head}Dunes 1.0.0\n"));
    let released = fs::read(desk.at("github/releases/v1.0.0/files/dunes-1.0.0.dkv")).unwrap();
    assert_eq!(released.len() as u64, versions(&address)[0].length);
    assert_eq!(desk.there(&["show", "gh-pages:robots.txt"]), "User-agent: *\n");
    assert_eq!(desk.there(&["show", "gh-pages:.nojekyll"]), "");

    desk.version("1.1.0", "github", &address);
    desk.dukovo(&["publish"]);
    let commits = desk.there(&["log", "--format=%s", "gh-pages"]);
    assert_eq!(commits, "Publish dunes 1.1.0\nOur domain\n", "one commit holds what is out");
    // The project itself never had the files of its pages.
    assert!(!desk.at("app/index.html").exists());
    assert_eq!(desk.git(&["status", "--porcelain"]), "");

    // The line broke before the release was made: once more makes it alone,
    // of the commit that the version is made of.
    fs::remove_dir_all(desk.at("github/releases/v1.1.0")).unwrap();
    let made_of = desk.git(&["rev-parse", "HEAD"]);
    desk.dukovo(&["publish", "--renew"]);
    desk.write("app/README.md", "# Dunes\n\nMore of them.\n");
    desk.commit("More words");
    let again = desk.dukovo(&["publish"]);
    assert!(again.contains("1.1.0 is out, and has its release now"), "{again}");
    assert!(desk.at("github/releases/v1.1.0/files/dunes-1.1.0.dkv").exists());
    assert_eq!(desk.read("github/releases/v1.1.0/about"), format!("{made_of}Dunes 1.1.0\n"));
}

#[test]
fn an_old_feed_that_somebody_put_back_is_not_signed_as_the_newest() {
    let desk = Desk::new();
    let address = desk.on_github();
    fs::write(desk.at("github/pages"), "").unwrap();
    for version in ["1.0.0", "1.1.0"] {
        desk.version(version, "github", &address);
        desk.dukovo(&["publish"]);
    }
    let old = desk.there(&["rev-parse", "gh-pages"]);
    desk.dukovo(&["publish", "--withdraw", "1.1.0", "--because", "It loses pictures."]);
    let newest = desk.there(&["rev-parse", "gh-pages"]);
    desk.git(&["push", "--quiet", "origin", "main"]);

    // A job remembers nothing, and asks GitHub, whether or not its clone has
    // the commit that is the newest.
    desk.there(&["update-ref", "refs/heads/gh-pages", old.trim()]);
    for is_anew in [false, true] {
        if is_anew {
            desk.clone_anew();
        }
        let refused = desk.job(&["publish", "--renew"]);
        let why = all(&refused);
        assert!(!refused.status.success(), "{why}");
        assert!(why.contains("gh-pages of alex/dunes had a newer feed than it has now"), "{why}");
        assert!(why.contains(&format!("{}:refs/heads/gh-pages", newest.trim())), "{why}");
    }
    desk.there(&["update-ref", "refs/heads/gh-pages", newest.trim()]);
    said(&desk.job(&["publish", "--renew"]));
    assert_eq!(versions(&address)[0].withdrawn.as_deref(), Some("It loses pictures."));

    // Nor is an app without its feed one that is new, for a job that never
    // saw it.
    fs::remove_dir_all(desk.at("home/job")).unwrap();
    desk.there(&["update-ref", "refs/heads/gh-pages", "gh-pages^"]);
    let refused = desk.job(&["publish", "--renew"]);
    let why = all(&refused);
    assert!(!refused.status.success() && why.contains("the app was published"), "{why}");
    desk.there(&["update-ref", "-d", "refs/heads/gh-pages"]);
    let refused = desk.job(&["publish", "--renew"]);
    let why = all(&refused);
    assert!(!refused.status.success() && why.contains("has no branch gh-pages"), "{why}");
}

#[test]
fn an_old_version_that_people_get_again_comes_from_its_release() {
    let desk = Desk::new();
    let address = desk.on_github();
    for minor in 0..5 {
        desk.version(&format!("1.{minor}.0"), "github", &address);
        desk.dukovo(&["publish"]);
    }
    let files = desk.there(&["ls-tree", "-r", "--name-only", "gh-pages"]);
    let packages = files.matches(".dkv\n").count();
    assert_eq!(packages, 4, "the newest three and the one of the button: {files}");
    for minor in [4, 3, 2] {
        let version = format!("1.{minor}.0");
        desk.dukovo(&["publish", "--withdraw", &version, "--because", "It is broken."]);
    }
    let button = desk
        .command("git")
        .arg("--git-dir")
        .arg(desk.at("dunes.git"))
        .args(["show", "gh-pages:dunes.dkv"])
        .output()
        .unwrap();
    let released = fs::read(desk.at("github/releases/v1.1.0/files/dunes-1.1.0.dkv")).unwrap();
    assert!(button.stdout == released, "the button gives 1.1.0");
    // And whoever has the app finds the file where the feed says it is.
    let listed = versions(&address).into_iter().find(|listed| listed.version == "1.1.0").unwrap();
    let files = desk.there(&["ls-tree", "-r", "--name-only", "gh-pages"]);
    assert!(files.lines().any(|file| file == Feed::file_of(&listed)), "{files}");
}

#[test]
fn a_job_with_the_key_publishes_what_one_without_it_built() {
    let desk = Desk::new();
    let address = desk.on_github();
    fs::write(desk.at("github/pages"), "").unwrap();
    // The weekly job has nothing to do before the first version.
    desk.write(
        "app/bundle.toml",
        "id = \"org.example.dunes\"\nname = \"Dunes\"\nkind = \"files\"\n\
                                   version = \"1.0.0\"\nsdk = \"1.0\"\n",
    );
    let left = said(&desk.job(&["publish", "--renew"]));
    assert!(left.contains("the app is not published from this repository"), "{left}");
    desk.version("1.0.0", "github", &address);
    let left = said(&desk.job(&["publish", "--renew"]));
    assert!(left.contains("nothing is published at"), "{left}");
    // Nor does a job begin the feed: it could not tell that one is gone.
    desk.git(&["tag", "v1.0.0"]);
    let refused = desk.job(&["publish", "--built", "nowhere"]);
    let why = all(&refused);
    assert!(!refused.status.success() && why.contains("1.0.0 has no feed at"), "{why}");
    desk.dukovo(&["publish"]);
    desk.version("1.1.0", "github", &address);

    let report = |arguments: &[&str]| {
        let mut dukovo = desk.command(PROGRAM);
        said(&dukovo.env("DUKOVO_REPORT", desk.at("report")).args(arguments).output().unwrap())
    };
    report(&["check"]);
    report(&["pack", "--yes"]);
    let gathered = report(&["report", "--gather", "../gathered", "--mark", "pr12"]);
    let package = desk.at("app/../gathered/dunes-1.1.0-pr12.dkv");
    let built = desk.at("app/../gathered/built").display().to_string();
    assert_eq!(gathered, format!("package={}\nbuilt={built}\n", package.display()));
    let text = report(&["report", "--package-at", "https://example.org/1", "--mark", "pr12"]);
    assert!(text.contains("<b>dunes-1.1.0-pr12.dkv</b>"), "{text}");
    assert!(text.contains("Nothing to look at."), "{text}");
    desk.git(&["push", "--quiet", "origin", "main"]);

    let refused = desk.job(&["publish", "--built", &built]);
    let why = all(&refused);
    assert!(
        !refused.status.success() && why.contains("the tag v1.1.0 is not at this commit"),
        "{why}"
    );
    desk.git(&["tag", "v1.1.0"]);
    let refused = desk.job(&["publish"]);
    let why = all(&refused);
    assert!(!refused.status.success() && why.contains("DUKOVO_KEY is set"), "{why}");

    let done = said(&desk.job(&["publish", "--built", &built]));
    assert!(done.contains("the package is of this commit"), "{done}");
    assert_eq!(names(&versions(&address)), ["1.1.0", "1.0.0"]);
    let calls = desk.read("github/calls");
    assert!(calls.contains("--method POST repos/alex/dunes/pages/builds"), "{calls}");
    // The job that runs again, as for a tag pushed twice, finds nothing to do.
    let again = said(&desk.job(&["publish", "--built", &built]));
    assert!(again.contains("1.1.0 is out already"), "{again}");

    // A package of something else is not signed.
    desk.version("1.2.0", "github", &address);
    desk.git(&["tag", "v1.2.0"]);
    desk.git(&["push", "--quiet", "origin", "main"]);
    let refused = desk.job(&["publish", "--built", &built]);
    let why = all(&refused);
    assert!(!refused.status.success() && why.contains("has another manifest"), "{why}");
    assert_eq!(names(&versions(&address)), ["1.1.0", "1.0.0"]);
}

#[test]
fn a_job_without_the_key_packs_an_app_whose_key_moved() {
    let desk = Desk::new();
    let address = desk.on_github();
    fs::write(desk.at("github/pages"), "").unwrap();
    desk.version("1.0.0", "github", &address);
    desk.dukovo(&["publish"]);
    desk.write("new-key", &SecretKey::generate(&[8; 40]).unwrap().file("Alex", &[0; 32]));
    desk.dukovo(&["key", "use", "../new-key", "--replace"]);
    desk.dukovo(&["key", "move"]);
    let moved = desk.read("app/bundle.toml").replace("1.0.0", "1.1.0");
    desk.write("app/bundle.toml", &moved);
    desk.commit("Version 1.1.0");
    desk.git(&["push", "--quiet", "origin", "main"]);
    desk.git(&["tag", "v1.1.0"]);

    let packed = desk.keyless_job(&["pack", "--out", "../built/dunes.dkv"]).output().unwrap();
    assert!(all(&packed).contains("an update of the app it is not"), "{}", all(&packed));
    said(&packed);
    let mut job = desk.keyless_job(&["publish", "--built", "../built"]);
    said(&job.env("DUKOVO_KEY", desk.read("new-key")).output().unwrap());
    assert_eq!(names(&versions(&address)), ["1.1.0", "1.0.0"]);
    // Who has the version before the move gets this one.
    let mut git = desk.command("git");
    git.arg("--git-dir").arg(desk.at("dunes.git")).args(["show", "gh-pages:dunes.dkv"]);
    fs::write(desk.at("dunes.dkv"), git.output().unwrap().stdout).unwrap();
    let package = fs::File::open(desk.at("dunes.dkv")).unwrap();
    let checked = dkv::signed::unpack(&package, None).unwrap();
    let links = dkv::rollover::read(&desk.read("app/rollover")).unwrap();
    let signed_at = checked.signed_at();
    dkv::rollover::chain(&links, ID, &desk.key, &checked.key, signed_at).unwrap();
}

#[test]
fn a_feed_that_is_gone_is_not_begun_anew_without_a_word() {
    let desk = Desk::new();
    let address = desk.on_github();
    for version in ["1.0.0", "1.1.0"] {
        desk.version(version, "github", &address);
        desk.dukovo(&["publish"]);
    }
    desk.dukovo(&["publish", "--withdraw", "1.1.0", "--because", "It loses pictures."]);
    // A computer that never signed the feed, and pages that lost it.
    fs::remove_dir_all(desk.at("home/dukovo/config/published")).unwrap();
    desk.there(&["update-ref", "refs/heads/gh-pages", "gh-pages^"]);
    desk.version("1.2.0", "github", &address);
    let why = desk.refused(&["publish"]);
    assert!(why.contains("the pages of alex/dunes have no feed"), "{why}");
    assert!(why.contains("versions of the app in its releases"), "{why}");
    assert!(why.contains("dukovo publish --first"), "{why}");
    assert_eq!(desk.there(&["log", "--format=%s", "gh-pages"]), "Our domain\n");

    // The test versions of an app that is out begin beside it, and the
    // developer may say that the app's own feed begins too.
    desk.dukovo(&["publish", "--test"]);
    desk.dukovo(&["publish", "--first"]);
    assert_eq!(names(&versions(&address)), ["1.2.0"]);
}

#[test]
fn a_version_whose_number_was_out_with_another_file_is_not_put_out_again() {
    let desk = Desk::new();
    let address = desk.on_github();
    desk.version("1.0.0", "github", &address);
    desk.dukovo(&["publish"]);
    fs::remove_dir_all(desk.at("home/dukovo/config/published")).unwrap();
    desk.there(&["update-ref", "refs/heads/gh-pages", "gh-pages^"]);
    desk.write("app/share/dunes.txt", "other sand\n");
    desk.commit("Other sand");
    let why = desk.refused(&["publish", "--first"]);
    assert!(why.contains("the release v1.0.0 has another dunes-1.0.0.dkv"), "{why}");
    assert!(why.contains("Give the app a higher version."), "{why}");
    assert_eq!(desk.there(&["log", "--format=%s", "gh-pages"]), "Our domain\n");

    // Nor is one that is out taken as whole when its release has another.
    desk.write("app/share/dunes.txt", "sand\n");
    desk.commit("The same sand");
    desk.dukovo(&["publish", "--first"]);
    desk.write("github/releases/v1.0.0/files/dunes-1.0.0.dkv", "another");
    let why = desk.refused(&["publish"]);
    assert!(why.contains("the release v1.0.0 has another dunes-1.0.0.dkv"), "{why}");
}

#[test]
fn what_is_published_is_of_the_commit_it_began_with() {
    let desk = Desk::new();
    let address = desk.on_github();
    desk.version("1.0.0", "github", &address);
    // The developer goes on working while the version is made.
    desk.write(
        "github/meanwhile",
        "echo \"more sand\" >share/more.txt\n\
         git add share\n\
         git commit --quiet --message \"More sand\"\n",
    );
    let why = desk.refused(&["publish"]);
    assert!(why.contains("the project is at another commit than when this began"), "{why}");
    assert_eq!(desk.there(&["log", "--format=%s", "gh-pages"]), "Our domain\n");
    assert!(!desk.at("github/releases").exists());

    // Nor is one of a file that is there only while it is packed.
    desk.write("github/meanwhile", "echo \"red sand\" >share/red.txt\n");
    desk.program(
        "bin/git",
        "#!/bin/sh\n\
         case \"$*\" in\n\
         status*) test ! -e target/dukovo/bundle || rm -f share/red.txt ;;\n\
         esac\n\
         PATH=${PATH#*:} exec git \"$@\"\n",
    );
    fs::remove_dir_all(desk.at("app/target")).unwrap();
    let why = desk.refused(&["publish"]);
    assert!(why.contains("what was packed has share/red.txt, which the project does"), "{why}");
    fs::remove_file(desk.at("github/meanwhile")).unwrap();
    desk.dukovo(&["publish"]);
    assert_eq!(names(&versions(&address)), ["1.0.0"]);
}

#[test]
fn a_build_is_asked_for_only_where_there_is_one() {
    let desk = Desk::new();
    desk.version("1.0.0", "../site", "http://127.0.0.1:1/");
    for way in [&["--renew"][..], &["--built", "../built"], &["--withdraw", "1.0.0"]] {
        let why = desk.refused(&[&["publish", "--reproducible"], way].concat());
        assert!(why.contains("--reproducible is for a version that is built here"), "{why}");
    }
    desk.dukovo(&["publish", "--reproducible", "--first"]);
    assert!(desk.at("site/dunes.dkv").exists());
}

#[test]
fn the_key_becomes_a_secret_that_only_a_release_gets() {
    let desk = Desk::new();
    let address = desk.on_github();
    desk.version("1.0.0", "github", &address);
    let given = desk.dukovo(&["key", "github"]);
    assert_eq!(desk.read("github/policies"), "tag v*\nbranch main\n");
    assert!(desk.read("github/environment").contains("\"custom_branch_policies\":true"));
    let secret = desk.read("github/secret");
    let read = SecretKey::read(&secret).unwrap();
    assert_eq!(read.public(), desk.key);
    let line = secret.lines().last().unwrap();
    assert!(!given.contains(line) && !desk.read("github/calls").contains(line));
    // Once more changes nothing but the secret.
    desk.dukovo(&["key", "github"]);
    assert_eq!(desk.read("github/policies"), "tag v*\nbranch main\n");
}

#[test]
fn the_key_is_not_given_where_other_branches_would_get_it() {
    let desk = Desk::new();
    let address = desk.on_github();
    desk.version("1.0.0", "github", &address);
    let settings = "https://github.com/alex/dunes/settings/environments";
    // Rules that somebody made are not changed without a word.
    desk.write("github/environment", "{}\n");
    desk.write("github/rules", "required_reviewers\n");
    let why = desk.refused(&["key", "github"]);
    assert!(why.contains("has rules of its own") && why.contains(settings), "{why}");
    fs::remove_file(desk.at("github/rules")).unwrap();
    desk.write("github/policies", "branch main\nbranch dev\n");
    let why = desk.refused(&["key", "github"]);
    assert!(why.contains("version tags and main: branch dev") && why.contains(settings), "{why}");
    assert!(!desk.at("github/secret").exists());
}
