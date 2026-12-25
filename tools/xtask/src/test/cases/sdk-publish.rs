// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A bundle that `dukovo publish` put out, as the people get it who install
//! it from its publisher's page (ADR 1248). The host's own `dukovo`
//! publishes it before the boot, to a folder that QEMU's user network
//! serves at 10.0.2.100: 1.0.0; 1.1.0, whose key is another, which `dukovo
//! key move` made; and two test versions of 1.2.0.
//!
//! Alice installs 1.0.0 from an https address, which a server in her own
//! session has. The same address is refused before the machine trusts its
//! authority, and so is one that is not https. bundle update --check then
//! finds 1.1.0 in the app's feed and says what is new in it, and bundle
//! update takes it: the link in it leads from the old key to the new one,
//! and the feed's root is signed by both. She installs a test version, gets
//! the next one from the test versions' own feed, and goes back to 1.1.0
//! from its file.

use std::path::{Path, PathBuf};
use std::process::Command;

use super::super::*;

/// The disk's label.
const LABEL: &str = "PUBLISHED";

/// Where Spark mounts it: the second virtio disk's name.
const VOLUME: &str = "/volumes/vdb";

/// What the host makes and serves, from the top of the tree, which QEMU runs
/// in.
const DIR: &str = "out/test/sdk-publish";

/// The test's network, with the host's server at [`ADDRESS`].
const NETDEV: &str = "user,id=n0,guestfwd=tcp:10.0.2.100:80-cmd:out/test/sdk-publish/serve";

/// Where the app says it is published.
const ADDRESS: &str = "http://10.0.2.100/dunes/";

const ID: &str = "org.example.dunes";

/// What is new in 1.1.0, in its publisher's words.
const NEWS: &str = "A dune at night.";

/// The files of the disk: 1.0.0, which the server in the machine has; the
/// first test version; and 1.1.0, to go back to.
const FILES: [&str; 3] = ["dunes.dkv", "test.dkv", "back.dkv"];

/// Serves the disk's first file at https://127.0.0.1:8443/, with a
/// certificate of an authority made here, which nobody trusts yet. The files
/// are in alice's home, since each account has a /tmp of its own.
const WEB: &str = r"set -eu
mkdir -p /users/alice/web
cp /volumes/vdb/dunes.dkv /users/alice/web/
cd /users/alice/web
for name in ca server; do
	openssl genpkey -algorithm EC -pkeyopt ec_paramgen_curve:P-256 -out $name.key 2>/dev/null
done
openssl req -x509 -new -key ca.key -out ca.pem -days 2 -subj '/CN=Test authority' \
	-addext basicConstraints=critical,CA:TRUE -addext keyUsage=critical,keyCertSign 2>/dev/null
printf '%s\n' basicConstraints=critical,CA:FALSE keyUsage=critical,digitalSignature \
	extendedKeyUsage=serverAuth subjectAltName=IP:127.0.0.1 >server.ext
openssl req -new -key server.key -subj /CN=127.0.0.1 -out server.csr 2>/dev/null
openssl x509 -req -in server.csr -CA ca.pem -CAkey ca.key -CAcreateserial -days 2 \
	-extfile server.ext -out server.pem 2>/dev/null
openssl s_server -quiet -accept 8443 -cert server.pem -key server.key -WWW >server.log 2>&1 &
tries=0
until nc -z 127.0.0.1 8443 2>/dev/null; do
	tries=$((tries + 1))
	[ $tries -gt 100 ] && exit 1
	sleep 0.1
done
echo 'the page is served'
";

/// What an administrator does to have the machine trust that authority: a
/// file of its own takes the place of the link to the system's, as
/// dukovo-certificates(7) says.
const TRUSTED: &str = "cd /system/settings/ssl/certs && cat \
    /system/resources/certificates/ca-certificates.crt /users/alice/web/ca.pem >new.crt && \
    chmod 644 new.crt && mv new.crt ca-certificates.crt";

const DISKS: &[Disk] = &[
    Disk { label: image::ROOT_LABEL, ..btrfs_disk(Bus::Virtio, 512, ROOT, root_checked) },
    Disk { fat: SDK_PUBLISH_FILES, ..feed_files_disk(16 * 1024, LABEL) },
];

/// The test.
pub const CASE: Case = Case {
    name: "sdk-publish",
    about: "a bundle that the host's dukovo publish put out, as people get it (ADR 1248): bundle install takes it from an https address, and refuses http and a certificate nobody trusts; bundle update --check says what is new, and the update follows the publisher to a new key; a test version finds the next one in a feed of its own, and the released version installs over it again",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: &["-netdev", NETDEV, "-device", "virtio-net-pci,netdev=n0"],
    script: sdk_publish,
    disks: DISKS,
    second: None,
};

/// The publisher's computer: a folder with the project, a home and what was
/// published.
struct Desk {
    folder: PathBuf,
    /// The host's `dukovo`.
    program: PathBuf,
}

impl Desk {
    /// Runs `program` in the project, as the publisher and with nothing of
    /// who runs the test.
    fn run(&self, program: &Path, arguments: &[&str]) -> Result<(), String> {
        let home = self.folder.join("home");
        let path = std::env::var_os("PATH").unwrap_or_default();
        let output = Command::new(program)
            .args(arguments)
            .current_dir(self.folder.join("app"))
            .env_clear()
            .env("PATH", path)
            .env("HOME", &home)
            .env("DUKOVO_HOME", home.join("dukovo"))
            .env("GIT_CONFIG_GLOBAL", self.folder.join("gitconfig"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            // The address is the test machine's. Nothing answers it here,
            // which this says at once.
            .env("http_proxy", "http://127.0.0.1:9")
            .output()
            .map_err(|err| format!("running {}: {err}", program.display()))?;
        if output.status.success() {
            return Ok(());
        }
        let said = [&output.stdout, &output.stderr].map(|text| String::from_utf8_lossy(text));
        Err(format!("{} {}: {}", program.display(), arguments.join(" "), said.concat()))
    }

    fn dukovo(&self, arguments: &[&str]) -> Result<(), String> {
        self.run(&self.program, &[&["--yes"], arguments].concat())
    }

    fn write(&self, path: &str, text: &str) -> Result<(), String> {
        let path = self.folder.join(path);
        let folder = path.parent().unwrap_or(&self.folder);
        std::fs::create_dir_all(folder)
            .and_then(|()| std::fs::write(&path, text))
            .map_err(|err| format!("writing {}: {err}", path.display()))
    }

    /// Has the project be `version` and publishes it, as `words` of `dukovo
    /// publish` say, and keeps what is served then as `name` of `feeds`.
    fn publishes(
        &self,
        ctx: &Ctx,
        version: [&str; 2],
        words: &[&str],
        name: &str,
    ) -> Result<(), String> {
        let bundle = self.folder.join("app/bundle.toml");
        let text = std::fs::read_to_string(&bundle)
            .map_err(|err| format!("reading {}: {err}", bundle.display()))?;
        let [before, now] = version.map(|version| format!("version = \"{version}\""));
        self.write("app/bundle.toml", &text.replace(&before, &now))?;
        // What the installed app shows of its version.
        self.write("app/share/dunes.txt", &format!("sand of {name}\n"))?;
        self.run(Path::new("git"), &["add", "--all"])?;
        self.run(Path::new("git"), &["commit", "--quiet", "--message", name])?;
        self.dukovo(&[&["publish"], words].concat())?;
        copy(ctx, &self.folder.join("published"), &self.folder.join("feeds").join(name))
    }
}

fn copy(ctx: &Ctx, from: &Path, to: &Path) -> Result<(), String> {
    crate::ports::copy_tree(ctx, from, to).map_err(|err| err.to_string())
}

/// Publishes the bundle's versions, and makes the disk of them.
pub fn make_disk(ctx: &Ctx, disk: &Disk, path: &Path) -> Result<(), String> {
    let failed = |err: Error| err.to_string();
    let mut build =
        crate::userspace::host_cargo_of(ctx, "build", &["dukovo"]).map_err(failed)?;
    process::run(ctx, &mut build).map_err(failed)?;
    let folder = ctx.root.join(DIR);
    image::fresh_dir(&folder).map_err(failed)?;
    let desk = Desk { folder, program: ctx.target.join("programs-host/debug/dukovo") };
    let key = publisher_key(0x61)?;
    desk.write("key", &key.file("sdk-publish", &[0x61; 32]))?;
    desk.write(
        "gitconfig",
        "[user]\nname = Alex\nemail = alex@example.org\n[init]\ndefaultBranch = main\n",
    )?;
    desk.write(
        "app/bundle.toml",
        &format!(
            "id = \"{ID}\"\nname = \"Dunes\"\nsummary = \"Backgrounds of sand\"\n\
             kind = \"files\"\nversion = \"1.0.0\"\nsdk = \"{}\"\nlicense = \"CC0-1.0\"\n\
             publisher = \"Alex Example\"\n\n[files]\nfolders = [\"share\"]\n\n[publish]\nto = \"../published\"\n\
             address = \"{ADDRESS}\"\nkey = \"{}\"\n",
            crate::sdk::number(),
            key.public().encoded()
        ),
    )?;
    desk.write("app/README.md", "# Dunes\n\nPictures of sand.\n")?;
    desk.write("app/CHANGELOG.md", &format!("# Changes\n\n## 1.1.0\n\n{NEWS}\n"))?;
    desk.write("app/.gitignore", "/target/\n")?;
    desk.run(Path::new("git"), &["init", "--quiet"])?;
    desk.dukovo(&["key", "use", "../key"])?;
    // Nothing on this computer can say what the address serves.
    desk.publishes(ctx, ["1.0.0"; 2], &["--first"], "first")?;
    desk.dukovo(&["key", "move"])?;
    desk.publishes(ctx, ["1.0.0", "1.1.0"], &[], "second")?;
    desk.publishes(ctx, ["1.1.0", "1.2.0"], &["--test", "--first"], "third")?;
    desk.publishes(ctx, ["1.2.0"; 2], &["--test"], "fourth")?;

    desk.write("serve", FEED_SERVER)?;
    let serve = desk.folder.join("serve");
    std::fs::set_permissions(&serve, std::os::unix::fs::PermissionsExt::from_mode(0o755))
        .map_err(|err| format!("{}: {err}", serve.display()))?;
    copy(ctx, &desk.folder.join("feeds/second"), &desk.folder.join("site/dunes"))?;

    let mut mkfs = Command::new(fat_tool("mkfs.fat"));
    mkfs.args(["-F", "32", "-n", disk.label, "-i", "4f525448", "-C"])
        .arg(path)
        .arg(disk.kib.to_string());
    host_tool(&mut mkfs)?;
    desk.write("web.sh", WEB)?;
    let image = path.display().to_string();
    let feeds = ["first/dunes.dkv", "third/test/dunes.dkv", "second/dunes.dkv"];
    let files = feeds.iter().map(|feed| desk.folder.join("feeds").join(feed)).zip(FILES);
    for (from, to) in files.chain([(desk.folder.join("web.sh"), "web.sh")]) {
        let mut mcopy = Command::new("mcopy");
        host_tool(mcopy.args(["-i", &image]).arg(from).arg(format!("::/{to}")))?;
    }
    Ok(())
}

fn sdk_publish(vm: &mut Vm, case: &Case) -> Result<(), String> {
    owner_signs_in(vm, case)?;
    vm.expect_anywhere("bundled: 0 bundles installed; answering at /system/live/bundled/socket")?;
    vm.expect_anywhere(&format!("spark: mounted the FAT filesystem of vdb at {VOLUME}"))?;
    vm.expect_anywhere("netd: net0 has 10.0.2.15/24")?;
    let mut says = |command: &str, lines: &[&str]| -> Result<(), String> {
        answer_prompt(vm, "$", &format!("clear; {command}"))?;
        vm.expect_screen(lines)
    };
    let [first, test, back] = FILES;
    says(&format!("sh {VOLUME}/web.sh"), &["the page is served"])?;

    // From its publisher's address, which has to say who it is.
    let install = format!("bundle install --yes https://127.0.0.1:8443/{first}");
    says(
        &format!("bundle install --yes {ADDRESS}{first}"),
        &["only an address that begins with https://"],
    )?;
    says(&install, &["certificate"])?;
    says(
        &format!("echo 'queen of hearts' | elevate -S sh -c '{TRUSTED}'; echo \"trust $?\""),
        &["trust 0"],
    )?;
    says(
        &install,
        &[
            &format!("It updates from its own feed at {ADDRESS}"),
            &format!("installed {ID} 1.0.0, for you"),
        ],
    )?;

    // The next version, with its news, whose key is another.
    says("bundle update --check", &[&format!("new: {NEWS}"), "1 to update, 0 up to date"])?;
    says(
        "bundle update --yes",
        &[&format!("installed {ID} 1.1.0 in place of 1.0.0, for you"), "1 updated, 0 not"],
    )?;

    // A test version, the next one, and back.
    says(
        &format!("bundle install --yes {VOLUME}/{test}"),
        &[&format!("installed {ID} 1.2.0-test.1 in place of 1.1.0, for you")],
    )?;
    serve(&Path::new(DIR).join("feeds/fourth"))?;
    says(
        "bundle update --yes",
        &[&format!("installed {ID} 1.2.0-test.2 in place of 1.2.0-test.1, for you")],
    )?;
    says(
        &format!("bundle install --yes {VOLUME}/{back}; cat applications/dunes/share/dunes.txt"),
        &[&format!("installed {ID} 1.1.0 in place of 1.2.0-test.2, for you"), "sand of second"],
    )?;
    says("bundle update --check", &["0 to update, 1 up to date"])?;
    vm.press_power_button()?;
    vm.expect("spark: every service has stopped")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}

/// Serves `feed` in place of what is served.
fn serve(feed: &Path) -> Result<(), String> {
    let to = Path::new(DIR).join("site/dunes");
    std::fs::remove_dir_all(&to).map_err(|err| format!("removing {}: {err}", to.display()))?;
    super::bundle_feed::copy(feed, &to)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_server_s_script_is_shell_and_serves_a_file_of_the_disk() {
        let checked = Command::new("sh").args(["-n", "-c", WEB]).output().unwrap();
        assert!(checked.status.success(), "{}", String::from_utf8_lossy(&checked.stderr));
        assert!(WEB.contains(&format!("{VOLUME}/{} ", FILES[0])));
    }
}
