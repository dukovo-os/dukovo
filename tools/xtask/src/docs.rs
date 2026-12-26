// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `ob docs`: man pages and the handbook.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::process::{self, step};
use crate::{COMMANDS, Context, Ctx, Error, Result, config, test, userspace};

/// A man page source such as `docs/man/dukovo.toml.5.scd`.
#[derive(Debug, PartialEq, Eq)]
pub struct Page {
    pub name: String,
    pub section: String,
    pub source: PathBuf,
}

impl Page {
    /// Splits `<name>.<section>.scd`.
    fn from_path(path: &Path) -> Option<Self> {
        let file = path.file_name()?.to_str()?.strip_suffix(".scd")?;
        let (name, section) = file.rsplit_once('.')?;
        let valid = !name.is_empty() && section.starts_with(|c: char| ('1'..='9').contains(&c));
        valid.then(|| Self { name: name.into(), section: section.into(), source: path.into() })
    }

    pub fn output(&self, man_dir: &Path) -> PathBuf {
        man_dir
            .join(format!("man{}", &self.section[..1]))
            .join(format!("{}.{}", self.name, self.section))
    }
}

pub fn pages(ctx: &Ctx) -> Result<Vec<Page>> {
    let dir = ctx.root.join("docs/man");
    let mut pages = Vec::new();
    for entry in std::fs::read_dir(&dir).context(|| format!("reading {}", dir.display()))? {
        let path = entry.context(|| format!("reading {}", dir.display()))?.path();
        if path.extension().is_some_and(|ext| ext == "scd") {
            match Page::from_path(&path) {
                Some(page) => pages.push(page),
                None => crate::bail!("{} is not named <name>.<section>.scd", ctx.display(&path)),
            }
        }
    }
    pages.sort_by(|a, b| a.source.cmp(&b.source));
    Ok(pages)
}

/// The man(2) pages ridlc generates from `abi/*.ridl`, written as scdoc
/// into `out/docs/man-src/`.
fn generated_pages(ctx: &Ctx) -> Result<Vec<Page>> {
    let dir = ctx.out.join("docs/man-src");
    process::create_dir(&dir)?;
    let mut pages = Vec::new();
    for (name, text) in ridlc::man_pages(&userspace::abi(ctx)?) {
        let path = dir.join(&name);
        std::fs::write(&path, text).context(|| format!("writing {}", path.display()))?;
        match Page::from_path(&path) {
            Some(page) => pages.push(page),
            None => crate::bail!("ridlc named a man page {name}, not <name>.<section>.scd"),
        }
    }
    Ok(pages)
}

/// dukovo-boot-tests(7), made from the `//!` lines of the boot tests in
/// tools/xtask/src/test/cases, written as scdoc into `out/docs/man-src/`.
fn boot_tests_page(ctx: &Ctx) -> Result<Page> {
    let mut text = String::from(
        "dukovo-boot-tests(7) \"Dukovo\" \"Dukovo Manual\"\n\n\
         # NAME\n\n\
         dukovo-boot-tests - the boot tests that have a file each\n\n\
         # DESCRIPTION\n\n\
         *ob test* runs these after those *ob*(1) describes. Each is a file of\n\
         _tools/xtask/src/test/cases_, whose first lines this page is made from.\n\n",
    );
    for (case, doc) in test::described_cases() {
        text.push_str(&format!("*{}*\n", case.name));
        for line in doc.lines() {
            if line.is_empty() {
                text.push('\n');
            } else {
                text.push_str(&format!("\t{line}\n"));
            }
        }
        text.push('\n');
    }
    text.push_str("# SEE ALSO\n\n*ob*(1)\n");
    let dir = ctx.out.join("docs/man-src");
    process::create_dir(&dir)?;
    let path = dir.join("dukovo-boot-tests.7.scd");
    std::fs::write(&path, text).context(|| format!("writing {}", path.display()))?;
    Ok(Page::from_path(&path).expect("named <name>.<section>.scd"))
}

/// Every man page: those in docs/man and those made from the source.
pub fn all_pages(ctx: &Ctx) -> Result<Vec<Page>> {
    let mut pages = pages(ctx)?;
    let mut generated = generated_pages(ctx)?;
    generated.push(boot_tests_page(ctx)?);
    step(&format!(
        "Building {} man pages, {} of them generated from abi/*.ridl",
        pages.len() + generated.len(),
        generated.len()
    ));
    pages.extend(generated);
    Ok(pages)
}

/// `ob docs [--check]`.
pub fn build(ctx: &Ctx, check: bool) -> Result<()> {
    for tool in ["scdoc", "mandoc", "mdbook"] {
        if process::find_program(tool).is_none() {
            return Err(Error::new(format!("{tool} is not installed"))
                .hint("run `./ob doctor` to see what is missing"));
        }
    }
    let pages = all_pages(ctx)?;
    let man_dir = ctx.out.join("docs/man");
    let mut problems = Vec::new();
    for page in &pages {
        let output = page.output(&man_dir);
        if let Err(err) = compile(ctx, page, &output) {
            problems.push(format!("{}: {err}", ctx.display(&page.source)));
            continue;
        }
        problems.extend(lint_page(ctx, &output)?);
        if check {
            problems.extend(check_title(ctx, page)?);
        }
    }

    if check {
        problems.extend(check_coverage(ctx)?);
        problems.extend(check_guides(ctx)?);
        problems.extend(crate::site::check::tree_problems(ctx)?);
        problems.extend(crate::release_notes::problems(ctx)?);
    }

    let credits = read(ctx, "CREDITS.md")?;
    let (merged, credit_problems) =
        merge_credits(&credits, &read_credits(&ctx.root.join("credits"))?);
    problems.extend(credit_problems);
    let credits_path = ctx.out.join("docs/CREDITS.md");
    process::create_dir(&ctx.out.join("docs"))?;
    std::fs::write(&credits_path, merged)
        .context(|| format!("writing {}", credits_path.display()))?;

    let (index, adr_problems) = adr_index(&read_adrs(&ctx.root.join("docs/adr"))?);
    problems.extend(adr_problems);
    let index_path = ctx.out.join("docs/adr/index.md");
    process::create_dir(&ctx.out.join("docs/adr"))?;
    std::fs::write(&index_path, index).context(|| format!("writing {}", index_path.display()))?;

    step("Building the handbook");
    let handbook_out = ctx.out.join("docs/handbook");
    let mut cmd = Command::new("mdbook");
    cmd.arg("build").arg(ctx.root.join("docs/handbook")).arg("--dest-dir").arg(&handbook_out);
    process::run(ctx, &mut cmd)?;

    if !problems.is_empty() {
        for problem in &problems {
            eprintln!("    {problem}");
        }
        crate::bail!("{} documentation problem(s)", problems.len());
    }
    step(&format!(
        "Docs ready: {} and {}/index.html",
        ctx.display(&man_dir),
        ctx.display(&handbook_out)
    ));
    eprintln!("    Read a page with: man -l {}", ctx.display(&man_dir.join("man1/ob.1")));
    Ok(())
}

/// Compiles `page` with scdoc into `output`. The page's date is the
/// commit's ([`page_date`]), not the clock's, so that two builds of one
/// commit write the same page on either side of midnight (ADR 0535).
pub fn compile(ctx: &Ctx, page: &Page, output: &Path) -> Result<()> {
    process::create_dir(output.parent().expect("man page has a section directory"))?;
    let input = std::fs::File::open(&page.source)
        .context(|| format!("opening {}", page.source.display()))?;
    let out_file =
        std::fs::File::create(output).context(|| format!("creating {}", output.display()))?;
    let mut cmd = Command::new("scdoc");
    cmd.stdin(input).stdout(out_file).stderr(Stdio::piped());
    if let Some(epoch) = page_date(ctx) {
        cmd.env("SOURCE_DATE_EPOCH", epoch);
    }
    process::output(ctx, &mut cmd).map(|_| ())
}

/// The time scdoc dates the pages with, as `SOURCE_DATE_EPOCH`: the one
/// the image's files have ([`crate::image::source_date_epoch`]), read
/// once a run. None outside a git checkout, where scdoc takes the clock.
fn page_date(ctx: &Ctx) -> Option<&'static str> {
    static DATE: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    DATE.get_or_init(|| crate::image::source_date_epoch(ctx)).as_deref()
}

/// The pages of what runs on the build host, which the image leaves out.
const HOST_PAGES: &[&str] = &["ob.1", "dukovo.toml.5"];

/// Compiles Dukovo's own manual pages, and those generated from
/// `abi/*.ridl`, into `out/sysroot/system/resources/man` for the image, but
/// not the build host's ([`HOST_PAGES`]), and returns each one's place in
/// the boot archive and file.
pub fn image_pages(ctx: &Ctx) -> Result<Vec<(String, PathBuf)>> {
    if process::find_program("scdoc").is_none() {
        return Err(
            Error::new("scdoc is not installed").hint("run `./ob doctor` to see what is missing")
        );
    }
    let mut pages = pages(ctx)?;
    pages.extend(generated_pages(ctx)?);
    let sysroot = ctx.out.join("sysroot");
    let man_dir = sysroot.join(crate::manuals::MAN_DIR);
    let mut files = Vec::new();
    for page in &pages {
        if HOST_PAGES.contains(&format!("{}.{}", page.name, page.section).as_str()) {
            continue;
        }
        let output = page.output(&man_dir);
        compile(ctx, page, &output)
            .map_err(|err| Error::new(format!("compiling {}: {err}", ctx.display(&page.source))))?;
        let path = output.strip_prefix(&sysroot).expect("the page is in the sysroot");
        files.push((path.to_string_lossy().into_owned(), output));
    }
    Ok(files)
}

/// Runs `mandoc -T lint` and reports warnings and errors.
///
/// scdoc emits a `.PP` after every heading and blank line, which mandoc
/// reports as "skipping paragraph macro". Those are artefacts of the
/// generator, not of the page, so they are not counted.
fn lint_page(ctx: &Ctx, page: &Path) -> Result<Vec<String>> {
    let mut cmd = Command::new("mandoc");
    cmd.args(["-T", "lint", "-W", "warning"]).arg(page);
    if ctx.verbose {
        eprintln!("+ {}", process::render(&cmd));
    }
    let out = cmd.output().context(|| "running mandoc".to_string())?;
    let text =
        String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
    Ok(text
        .lines()
        .filter(|line| !line.trim().is_empty() && !line.contains("skipping paragraph macro"))
        .map(str::to_string)
        .collect())
}

/// The first line of an scdoc page must be `<name>(<section>)`.
fn check_title(ctx: &Ctx, page: &Page) -> Result<Vec<String>> {
    let text = std::fs::read_to_string(&page.source)
        .context(|| format!("reading {}", page.source.display()))?;
    let expected = format!("{}({})", page.name, page.section);
    let first = text.lines().next().unwrap_or_default();
    if first.split_whitespace().next() == Some(expected.as_str()) {
        Ok(Vec::new())
    } else {
        Ok(vec![format!("{}: first line should start with {expected}", ctx.display(&page.source))])
    }
}

/// Every `ob` command, boot test, dukovo.toml key, kernel flag, kdb
/// command and self-test, service file setting, and bundle manifest field
/// and permission must be documented, in bold, in its man page.
fn check_coverage(ctx: &Ctx) -> Result<Vec<String>> {
    let ob_commands: Vec<&str> = COMMANDS.iter().map(|&(name, _)| name).collect();
    // The tests in test/cases are described by their files instead.
    let own: Vec<&str> = test::described_cases().map(|(case, _)| case.name).collect();
    let boot_tests: Vec<&str> =
        test::all_cases().map(|case| case.name).filter(|name| !own.contains(name)).collect();
    let kernel_flags: Vec<&str> = radix_hal::cmdline::FLAGS.iter().map(|f| f.name).collect();
    let kdb_commands: Vec<&str> = radix_kdb::COMMANDS.iter().map(|c| c.name).collect();
    let permissions: Vec<&str> =
        manifest::bundle::permissions::LIST.iter().map(|p| p.name).collect();
    let lists: [(&str, &str, &[&str]); 10] = [
        ("docs/man/ob.1.scd", "command", &ob_commands),
        ("docs/man/ob.1.scd", "boot test", &boot_tests),
        ("docs/man/dukovo.toml.5.scd", "key", config::KEYS),
        ("docs/man/service.toml.5.scd", "setting", manifest::service::KEYS),
        ("docs/man/manifest.json.5.scd", "field", manifest::bundle::KEYS),
        ("docs/man/manifest.json.5.scd", "reserved field", manifest::bundle::RESERVED),
        ("docs/man/manifest.json.5.scd", "permission", &permissions),
        ("docs/man/dukovo-boot.7.scd", "kernel flag", &kernel_flags),
        ("docs/man/radix-debug.7.scd", "kdb command", &kdb_commands),
        ("docs/man/radix-debug.7.scd", "self-test", radix_hal::cmdline::SELFTESTS),
    ];
    let mut problems = Vec::new();
    for (page, what, names) in lists {
        let text = read(ctx, page)?;
        for name in undocumented(&text, names) {
            problems.push(format!("{page} does not document the {what} `{name}`"));
        }
    }
    let boot = read(ctx, "docs/man/dukovo-boot.7.scd")?;
    for (name, says) in unmarked_refusals(&boot, radix_hal::cmdline::FLAGS) {
        problems.push(format!(
            "docs/man/dukovo-boot.7.scd: the entry of the kernel flag `{name}` does not say \
             \"{says}\", as lockdown refuses it (ADR 0968)"
        ));
    }
    Ok(problems)
}

/// The flags lockdown refuses (ADR 0968) whose entry in dukovo-boot(7)
/// does not say so, each with the words it lacks: "Refused under Secure
/// Boot" for a flag refused in any form, and "*off* is refused under
/// Secure Boot" for each value refused of one refused only with some.
/// An entry is the line that starts with the flag in bold and the
/// indented lines after it, read as one line.
fn unmarked_refusals(
    page: &str,
    flags: &[radix_hal::cmdline::Flag],
) -> Vec<(&'static str, String)> {
    use radix_hal::cmdline::Locked;
    let mut unmarked = Vec::new();
    for flag in flags {
        let wanted: Vec<String> = match flag.locked {
            Locked::Allowed => continue,
            Locked::Refused => vec!["Refused under Secure Boot".into()],
            Locked::RefusedValues(values) => values
                .iter()
                .map(|value| format!("*{value}* is refused under Secure Boot"))
                .collect(),
        };
        let entry = entry(page, flag.name);
        for says in wanted {
            if !entry.contains(&says) {
                unmarked.push((flag.name, says));
            }
        }
    }
    unmarked
}

/// The entry of `name` in a page's list: its heading, `*name*` at the
/// start of a line, and the indented lines after it, joined by spaces.
/// Empty if there is no such heading.
fn entry(page: &str, name: &str) -> String {
    let heading = format!("*{name}*");
    let mut lines = page.lines().skip_while(|line| {
        line.strip_prefix(&heading)
            .is_none_or(|rest| !(rest.is_empty() || rest.starts_with(['=', '[', ' '])))
    });
    let Some(first) = lines.next() else { return String::new() };
    let body = lines.take_while(|line| line.starts_with('\t')).map(str::trim);
    core::iter::once(first).chain(body).collect::<Vec<_>>().join(" ")
}

/// Each decision record in `dir` (docs/adr): its file name and text, in
/// the order of their names.
fn read_adrs(dir: &Path) -> Result<Vec<(String, String)>> {
    let mut adrs = Vec::new();
    for entry in std::fs::read_dir(dir).context(|| format!("reading {}", dir.display()))? {
        let path = entry.context(|| format!("reading {}", dir.display()))?.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else { continue };
        let numbered = name.as_bytes().first().is_some_and(u8::is_ascii_digit);
        if numbered && path.extension().is_some_and(|ext| ext == "md") {
            let text = std::fs::read_to_string(&path).context(|| format!("reading {name}"))?;
            adrs.push((name.to_string(), text));
        }
    }
    adrs.sort();
    Ok(adrs)
}

/// The credit files in `dir` (credits/), other than its README: each
/// name and text, in the order of their names.
fn read_credits(dir: &Path) -> Result<Vec<(String, String)>> {
    let mut credits = Vec::new();
    for entry in std::fs::read_dir(dir).context(|| format!("reading {}", dir.display()))? {
        let path = entry.context(|| format!("reading {}", dir.display()))?.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else { continue };
        if name != "README.md" && path.extension().is_some_and(|ext| ext == "md") {
            let text = std::fs::read_to_string(&path).context(|| format!("reading {name}"))?;
            credits.push((name.to_string(), text));
        }
    }
    credits.sort();
    Ok(credits)
}

/// CREDITS.md with each credit file's lines at the end of the section its
/// `Section:` line names (credits/README.md), and the problems: a file
/// that names no section CREDITS.md has.
fn merge_credits(credits: &str, files: &[(String, String)]) -> (String, Vec<String>) {
    let mut problems = Vec::new();
    let mut additions: Vec<(&str, Vec<&str>)> = Vec::new();
    for (name, text) in files {
        let mut lines = text.lines().skip_while(|line| {
            line.is_empty()
                || line.starts_with("<!--")
                || line.starts_with("SPDX-")
                || line.starts_with("-->")
        });
        let section = lines.next().and_then(|line| line.strip_prefix("Section: "));
        let body: Vec<&str> = lines.filter(|line| !line.is_empty()).collect();
        match section {
            Some(section) if credits.lines().any(|l| l.strip_prefix("## ") == Some(section)) => {
                additions.push((section, body));
            }
            _ => problems.push(format!(
                "credits/{name}: its first line must be `Section: ` and a section of CREDITS.md"
            )),
        }
    }
    let mut out = String::new();
    let mut current: Option<&str> = None;
    let flush = |out: &mut String, current: Option<&str>| {
        // Before the blank lines that end the section.
        let trimmed = out.trim_end_matches('\n').len();
        let tail = out.split_off(trimmed);
        for (_, body) in additions.iter().filter(|(s, _)| Some(*s) == current) {
            for line in body {
                out.push('\n');
                out.push_str(line);
            }
        }
        out.push_str(&tail);
    };
    for line in credits.lines() {
        if let Some(section) = line.strip_prefix("## ") {
            flush(&mut out, current);
            current = Some(section);
        }
        out.push_str(line);
        out.push('\n');
    }
    flush(&mut out, current);
    (out, problems)
}

/// The index of the decision records, made from their files so that no
/// pull request edits a shared table (threads that build phases in
/// parallel added rows at the same place, and conflicted), and the
/// problems with them: a number two records take, or a title that does
/// not start with its file's number.
fn adr_index(adrs: &[(String, String)]) -> (String, Vec<String>) {
    let mut index = String::from(
        "# Architecture decision records\n\n| Number | Decision | Status |\n| --- | --- | --- |\n",
    );
    let mut problems = Vec::new();
    let mut previous = "";
    for (name, text) in adrs {
        let number = name.split('-').next().unwrap_or_default();
        if number.len() != 4 || !number.bytes().all(|b| b.is_ascii_digit()) {
            problems.push(format!("docs/adr/{name} is not named NNNN-title.md"));
            continue;
        }
        if number == previous {
            problems
                .push(format!("docs/adr/{name} takes number {number}, which another record has"));
        }
        previous = number;
        let heading = text.lines().find_map(|line| line.strip_prefix("# ")).unwrap_or_default();
        let title = match heading.strip_prefix(&format!("{number}. ")) {
            Some(title) => title,
            None if number == "0000" => heading,
            None => {
                problems.push(format!("docs/adr/{name}'s title does not start with `{number}. `"));
                heading
            }
        };
        let status = text
            .lines()
            .find_map(|line| line.strip_prefix("- Status: "))
            .and_then(|status| status.split(';').next())
            .unwrap_or_default();
        index.push_str(&format!("| [{number}]({name}) | {title} | {status} |\n"));
    }
    (index, problems)
}

/// The line that marks a section of the handbook as an app's guide, above
/// its heading: `<!-- guide: ID -->` (ADR 0907).
const GUIDE_MARK: (&str, &str) = ("<!-- guide: ", " -->");

/// Every bundle of the catalog's ports has its guide in the handbook, one
/// section a bundle, marked by the line [`GUIDE_MARK`] above its heading,
/// and every mark names a bundle of `ports/` (ADR 0907).
fn check_guides(ctx: &Ctx) -> Result<Vec<String>> {
    let ids: Vec<String> = crate::ports::recipes(ctx)?
        .into_iter()
        .filter_map(|(recipe, _)| recipe.bundle.map(|bundle| bundle.id))
        .collect();
    let dir = ctx.root.join("docs/handbook/src");
    let mut pages = Vec::new();
    for entry in std::fs::read_dir(&dir).context(|| format!("reading {}", dir.display()))? {
        let path = entry.context(|| format!("reading {}", dir.display()))?.path();
        if path.extension().is_some_and(|e| e == "md") {
            let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            pages.push((
                name,
                std::fs::read_to_string(&path).context(|| format!("reading {}", path.display()))?,
            ));
        }
    }
    pages.sort();
    Ok(guide_problems(&ids, &pages))
}

/// What is wrong with the guides of the bundles `ids` in the handbook's
/// `pages`, each a file name and its text.
fn guide_problems(ids: &[String], pages: &[(String, String)]) -> Vec<String> {
    let mut found: Vec<(&str, &str)> = Vec::new();
    let mut problems = Vec::new();
    for (name, text) in pages {
        let lines: Vec<&str> = text.lines().collect();
        for (n, line) in lines.iter().enumerate() {
            let Some(id) = line
                .trim()
                .strip_prefix(GUIDE_MARK.0)
                .and_then(|rest| rest.strip_suffix(GUIDE_MARK.1))
            else {
                continue;
            };
            let next = lines[n + 1..].iter().find(|line| !line.trim().is_empty());
            if !next.is_some_and(|line| line.starts_with('#')) {
                problems.push(format!(
                    "docs/handbook/src/{name}:{}: the guide of {id} is not above a heading",
                    n + 1
                ));
            }
            if !ids.iter().any(|known| known == id) {
                problems.push(format!(
                    "docs/handbook/src/{name}:{}: {id} is no bundle of ports/",
                    n + 1
                ));
            }
            if let Some((_, other)) = found.iter().find(|(seen, _)| *seen == id) {
                problems.push(format!(
                    "docs/handbook/src/{name}:{}: {id} has a guide in {other} too",
                    n + 1
                ));
            }
            found.push((id, name));
        }
    }
    for id in ids {
        if !found.iter().any(|(seen, _)| seen == id) {
            problems.push(format!(
                "the bundle {id} has no guide in the handbook: put `{}{id}{}` above the heading of its section",
                GUIDE_MARK.0, GUIDE_MARK.1
            ));
        }
    }
    problems
}

/// The names that do not appear in bold (`*name*`) in `page`.
fn undocumented<'a>(page: &str, names: &[&'a str]) -> Vec<&'a str> {
    names.iter().copied().filter(|name| !page.contains(&format!("*{name}*"))).collect()
}

fn read(ctx: &Ctx, relative: &str) -> Result<String> {
    let path = ctx.root.join(relative);
    std::fs::read_to_string(&path).context(|| format!("reading {relative}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_bundle_has_one_guide_above_a_heading() {
        let ids = ["org.example.a".to_string(), "org.example.b".to_string()];
        let page = |text: &str| ("x.md".to_string(), text.to_string());
        let good =
            page("<!-- guide: org.example.a -->\n\n## A\n\n<!-- guide: org.example.b -->\n# B\n");
        assert_eq!(guide_problems(&ids, &[good]), Vec::<String>::new());
        let bad = page(
            "<!-- guide: org.example.a -->\ntext\n<!-- guide: org.example.a -->\n## A\n<!-- guide: org.example.c -->\n## C\n",
        );
        let problems = guide_problems(&ids, &[bad]);
        assert!(problems[0].ends_with("org.example.a is not above a heading"), "{problems:?}");
        assert!(problems[1].ends_with("org.example.a has a guide in x.md too"), "{problems:?}");
        assert!(problems[2].ends_with("org.example.c is no bundle of ports/"), "{problems:?}");
        assert!(problems[3].starts_with("the bundle org.example.b has no guide"), "{problems:?}");
        assert_eq!(problems.len(), 4);
    }

    /// The repository's bundles each have their guide (ADR 0907).
    #[test]
    fn the_repositorys_bundles_have_their_guides() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let ctx = Ctx {
            out: root.join("out"),
            target: root.join("target"),
            root,
            config: config::Config::default(),
            verbose: false,
        };
        assert_eq!(check_guides(&ctx).unwrap(), Vec::<String>::new());
    }

    #[test]
    fn splits_page_names() {
        let page = Page::from_path(Path::new("docs/man/dukovo.toml.5.scd")).unwrap();
        assert_eq!((page.name.as_str(), page.section.as_str()), ("dukovo.toml", "5"));
        assert_eq!(page.output(Path::new("out")), Path::new("out/man5/dukovo.toml.5"));
        assert!(Page::from_path(Path::new("docs/man/README.scd")).is_none());
        assert!(Page::from_path(Path::new("docs/man/ob.x.scd")).is_none());
    }

    #[test]
    fn finds_the_refused_flags_whose_entry_does_not_say_so() {
        use radix_hal::cmdline::{Flag, Locked};
        let flag = |name, locked| Flag { name, value: None, summary: "", locked };
        let flags = [
            flag("kdb", Locked::Refused),
            flag("kdbx", Locked::Refused),
            flag("iommu", Locked::RefusedValues(&["off"])),
            flag("tsx", Locked::RefusedValues(&["on"])),
            flag("trace", Locked::Allowed),
        ];
        let page = "*kdb*\n\tStart the debugger.\n\tRefused under Secure\n\tBoot.\n\n\
                    *kdbx*\n\tAnother.\n\nRefused under Secure Boot\n\n\
                    *iommu*=off\n\tLeave it off. *off* is refused under Secure Boot.\n\n\
                    *tsx*=_mode_\n\t*off* is refused under Secure Boot.\n";
        assert_eq!(
            unmarked_refusals(page, &flags),
            [
                ("kdbx", "Refused under Secure Boot".to_string()),
                ("tsx", "*on* is refused under Secure Boot".to_string())
            ]
        );
    }

    #[test]
    fn finds_undocumented_names() {
        let page = "*kdb*\n\tstart the debugger\n*trace* [*on*|*off*]";
        assert_eq!(undocumented(page, &["kdb", "trace", "on", "regs"]), ["regs"]);
    }

    #[test]
    fn indexes_decision_records_and_finds_clashes() {
        let adr = |name: &str, text: &str| (name.to_string(), text.to_string());
        let (index, problems) = adr_index(&[
            adr("0001-a.md", "# 0001. A\n\n- Status: Accepted; changed by 0002\n"),
            adr("0002-b.md", "# 0002. B\n\n- Status: Accepted\n"),
            adr("0002-c.md", "# 0003. C\n"),
        ]);
        assert!(index.contains("| [0001](0001-a.md) | A | Accepted |\n"));
        assert_eq!(
            problems,
            [
                "docs/adr/0002-c.md takes number 0002, which another record has",
                "docs/adr/0002-c.md's title does not start with `0002. `",
            ]
        );
    }

    /// The records in the tree, so that `cargo test` finds a clash of
    /// numbers between pull requests before the docs job does.
    #[test]
    fn decision_records_have_numbers_of_their_own() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/adr");
        let adrs = read_adrs(&dir).unwrap();
        let (_, problems) = adr_index(&adrs);
        assert!(problems.is_empty(), "{problems:#?}");
    }

    #[test]
    fn credit_files_go_at_the_end_of_their_section() {
        let credits = "# Credits\n\n## A\n\n| x |\n| y |\n\n## B\n\n| z |\n";
        let files = [
            ("one.md".to_string(), "<!--\nSPDX-x\n-->\n\nSection: A\n| new |\n".to_string()),
            ("two.md".to_string(), "Section: B\n| last |\n".to_string()),
            ("bad.md".to_string(), "Section: C\n| lost |\n".to_string()),
        ];
        let (merged, problems) = merge_credits(credits, &files);
        assert_eq!(
            merged,
            "# Credits\n\n## A\n\n| x |\n| y |\n| new |\n\n## B\n\n| z |\n| last |\n"
        );
        assert_eq!(problems.len(), 1);
    }

    /// The credit files in the tree, so that `cargo test` finds one that
    /// names no section before the docs job does.
    #[test]
    fn credit_files_name_sections_of_credits_md() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let credits = std::fs::read_to_string(root.join("CREDITS.md")).unwrap();
        let (_, problems) = merge_credits(&credits, &read_credits(&root.join("credits")).unwrap());
        assert!(problems.is_empty(), "{problems:#?}");
    }
}
