// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tests of what an update makes of the settings, with the files that
//! releases shipped.

use alloc::vec;

use super::*;

/// The files of a service as 1.0.0-alpha.1 shipped them and as they are
/// now.
macro_rules! service {
    ($name:literal) => {
        (
            include_str!(concat!(
                "../../../../earlier-settings/1.0.0-alpha.1/spark/services/",
                $name,
                ".toml"
            )),
            include_str!(concat!("../../../../defaults/spark/services/", $name, ".toml")),
        )
    };
}

/// The service files that changed since 1.0.0-alpha.1.
const CHANGED: [(&str, (&str, &str)); 6] = [
    ("authd", service!("authd")),
    ("metricsd", service!("metricsd")),
    ("netd", service!("netd")),
    ("notifyd", service!("notifyd")),
    ("sysupdate", service!("sysupdate")),
    ("volumed", service!("volumed")),
];

/// `text` with `from`, which must be in it once, as `to`.
fn with(text: &str, from: &str, to: &str) -> String {
    assert_eq!(text.matches(from).count(), 1, "{from}");
    text.replace(from, to)
}

/// The value at the dotted `path` of the file `text`.
fn value(text: &str, path: &str) -> Option<Value> {
    let path: Path = path.split('.').map(ToOwned::to_owned).collect();
    leaves(text).unwrap().get(&path).cloned()
}

/// The strings of the list at `path`.
fn strings(text: &str, path: &str) -> Vec<String> {
    let value = value(text, path).unwrap();
    value.as_array().unwrap().iter().map(|v| v.as_str().unwrap().into()).collect()
}

#[test]
fn a_file_nobody_edited_takes_the_releases_text() {
    for (name, (old, new)) in CHANGED {
        let settled = settle_service(name, old, None, new, old);
        assert_eq!(settled.file.write.as_deref(), Some(new), "{name}");
        assert!(!settled.file.edited && settled.file.told.is_none(), "{name}");
        assert_eq!(settle_service(name, new, None, new, new), ServiceSettled::default());
    }
}

#[test]
fn a_service_turned_off_stays_off_and_counts_as_not_edited() {
    let (old, new) = service!("notifyd");
    let mine = service::with_enabled(old, false);
    let settled = settle_service("notifyd", &mine, None, new, old);
    let text = settled.file.write.unwrap();
    assert_eq!(text, service::with_enabled(new, false));
    assert!(!settled.file.edited && settled.file.told.is_none());
}

#[test]
fn an_edited_file_keeps_its_edits_and_gets_the_rights_the_release_ships() {
    let (old, new) = service!("authd");
    let mine = with(old, "admin.time = true\n", "admin.time = false\n");
    let settled = settle_service("authd", &mine, None, new, old);
    let text = settled.file.write.unwrap();
    assert_eq!(value(&text, "permissions.admin.time"), Some(Value::Boolean(false)));
    assert_eq!(value(&text, "permissions.people"), Some(Value::Boolean(true)));
    assert_eq!(value(&text, "permissions.domain"), None);
    assert!(settled.file.edited);
    let told = settled.file.told.unwrap();
    assert!(told.contains("stay as they were set: permissions.admin.time;"), "{told}");
    // Only that line is another than the release's.
    assert_eq!(text, with(new, "admin.time = true\n", "admin.time = false\n"));
    // The next start finds it settled.
    let again = settle_service("authd", &text, None, new, new);
    assert_eq!((again.file.write, again.file.told), (None, None));
}

#[test]
fn a_right_taken_out_stays_out() {
    let (old, new) = service!("authd");
    let mine = with(old, "admin.firewall = true\n", "");
    let text = settle_service("authd", &mine, None, new, old).file.write.unwrap();
    assert_eq!(value(&text, "permissions.admin.firewall"), None);
    assert!(text.contains("# admin.firewall = true\n"), "{text}");
    assert_eq!(value(&text, "permissions.people"), Some(Value::Boolean(true)));
}

#[test]
fn a_list_takes_what_both_added_and_loses_what_either_took_out() {
    let base = r#"program = "/system/commands/a"
[permissions]
files.read = ["/a", "/b", "/c"]
"#;
    let mine = with(base, r#""/a", "/b""#, r#""/a", "/mine""#);
    let new = with(base, r#""/a", "/b""#, r#""/b", "/new""#);
    let text = merge(base, &mine, &new).unwrap().text;
    assert_eq!(strings(&text, "permissions.files.read"), ["/new", "/c", "/mine"]);
}

#[test]
fn a_merge_adds_no_right_that_neither_file_had() {
    let (old, new) = service!("netd");
    let mine = with(old, "[permissions]\n", "[permissions]\nfiles.read = [\"/shared/x\"]\n");
    let Ok(merged) = merge(old, &mine, new) else {
        // The file has the list already: put the folder into it.
        panic!("netd's file reads a folder now: give this test another service");
    };
    let had = |path: &Path, value: &Value| {
        [mine.as_str(), new].iter().any(|text| match leaves(text).unwrap().get(path) {
            Some(Value::Array(list)) => list.contains(value),
            other => other == Some(value),
        })
    };
    for (path, value) in leaves(&merged.text).unwrap() {
        match &value {
            Value::Array(list) => assert!(list.iter().all(|v| had(&path, v)), "{path:?}"),
            value => assert!(had(&path, value), "{path:?}"),
        }
    }
    assert!(strings(&merged.text, "permissions.files.read").contains(&"/shared/x".into()));
}

#[test]
fn a_service_that_runs_another_program_gets_none_of_the_rights() {
    let (old, new) = service!("netd");
    let program = "program = \"/system/commands/netd\"";
    let mine = with(old, program, "program = \"/shared/mine\"");
    let settled = settle_service("netd", &mine, None, new, old);
    assert_eq!(settled.file.write, None);
    assert!(settled.file.told.unwrap().contains("names another program"));
}

#[test]
fn an_override_takes_what_the_release_added_to_a_list_it_sets() {
    let (old, new) = service!("notifyd");
    let mut paths = strings(old, "permissions.files.read-write");
    paths.push("/shared/notices".into());
    let over = format!("# Mine.\n[permissions]\nfiles.read-write = {paths:?}\n");
    let settled = settle_service("notifyd", old, Some(&over), new, old);
    let after = settled.over.unwrap();
    assert!(after.starts_with("# Mine.\n"), "{after}");
    let after = strings(&after, "permissions.files.read-write");
    assert!(after.contains(&"/shared/notices".into()));
    for path in strings(new, "permissions.files.read-write") {
        assert!(after.contains(&path), "{path}");
    }
    assert_eq!(settled.file.write.as_deref(), Some(new));
    assert!(settled.file.told.is_some());
    // One that sets another program is left alone.
    let over = format!("program = \"/shared/mine\"\n{over}");
    assert_eq!(settle_service("notifyd", old, Some(&over), new, old).over, None);
}

#[test]
fn a_file_this_release_cannot_read_gives_way_to_its_own() {
    let (old, new) = service!("authd");
    let settled = settle_service("authd", "not = [toml", None, new, old);
    assert_eq!(settled.file.write.as_deref(), Some(new));
    assert!(settled.file.edited && settled.file.told.is_some());
}

#[test]
fn an_edited_setting_that_is_no_service_stays_and_is_told_of_once() {
    assert_eq!(settle("a = 2\n", "b = 1\n", &["a = 1\n"]).write, None);
    assert!(settle("a = 2\n", "b = 1\n", &["a = 1\n"]).told.is_some());
    assert!(settle("a = 2\n", "a = 1\n", &["a = 1\n"]).told.is_none());
    assert_eq!(settle("a = 1\n", "b = 1\n", &["a = 1\n"]).write.as_deref(), Some("b = 1\n"));
}

#[test]
fn an_override_that_does_not_read_keeps_no_file_from_its_update() {
    let (old, new) = service!("authd");
    let settled = settle_service("authd", old, Some("not = [toml"), new, old);
    assert_eq!((settled.file.write.as_deref(), settled.over), (Some(new), None));
}

#[test]
fn a_service_that_was_off_stays_off_when_its_file_gives_way() {
    let (old, new) = service!("notifyd");
    let off = service::with_enabled(new, false);
    let unknown = with(old, "[permissions]\n", "[permissions]\nno.such.right = true\n");
    for mine in [service::with_enabled(&unknown, false), "enabled = false\nnot = [toml".into()] {
        let settled = settle_service("notifyd", &mine, None, new, old);
        assert_eq!(settled.file.write.as_deref(), Some(off.as_str()), "{mine}");
        assert!(settled.file.told.unwrap().contains("the release's own file"));
    }
}

#[test]
fn an_override_this_release_cannot_read_is_told_of() {
    let (old, new) = service!("notifyd");
    let settled = settle_service("notifyd", old, Some("no-such-key = 1\n"), new, old);
    assert_eq!(settled.file.write.as_deref(), Some(new));
    assert!(settled.file.told.unwrap().contains("cannot read its override"));
}

#[test]
fn a_right_taken_out_of_one_release_s_file_is_not_taken_for_an_older_release_s() {
    // The keys that are left are those 0.15.0 shipped, the text is not.
    let first = include_str!("../../../../earlier-settings/0.15.0/spark/services/timed.toml");
    let last = include_str!("../../../../earlier-settings/1.0.0-alpha.1/spark/services/timed.toml");
    let mine = with(last, "network.listen = [123, 4460]\n", "");
    let new = with(last, "description = \"", "description = \"New: ");
    for bases in [[first, last], [last, first]] {
        let base = nearest(&mine, &new, &bases);
        assert_eq!(base, last);
        let text = settle_service("timed", &mine, None, &new, base).file.write.unwrap();
        assert_eq!(value(&text, "permissions.network.listen"), None);
        assert!(text.contains("description = \"New: "));
    }
    assert_eq!(nearest(first, &new, &[last, first]), first);
}

/// Files in memory. Once `left` writes are done, every one fails, as when
/// the power goes.
#[derive(Clone, Default)]
struct Memory {
    files: BTreeMap<String, Vec<u8>>,
    left: Option<usize>,
}

impl Memory {
    fn spend(&mut self) -> Result<(), String> {
        match &mut self.left {
            Some(0) => Err("the power went".into()),
            Some(left) => {
                *left -= 1;
                Ok(())
            }
            None => Ok(()),
        }
    }

    fn text(&self, path: &str) -> Option<&str> {
        self.files.get(path).map(|bytes| core::str::from_utf8(bytes).unwrap())
    }

    fn put(&mut self, path: &str, text: &str) {
        self.files.insert(path.into(), text.into());
    }
}

impl Files for Memory {
    fn read(&self, path: &str) -> Result<Option<Vec<u8>>, String> {
        Ok(self.files.get(path).cloned())
    }

    fn names(&self, path: &str) -> Result<Vec<(String, bool)>, String> {
        let top = format!("{}/", path.trim_end_matches('/'));
        let names: BTreeSet<(String, bool)> = self
            .files
            .keys()
            .filter_map(|file| file.strip_prefix(&top))
            .map(|rest| match rest.split_once('/') {
                Some((folder, _)) => (folder.into(), true),
                None => (rest.into(), false),
            })
            .collect();
        Ok(names.into_iter().collect())
    }

    fn write(&mut self, path: &str, bytes: &[u8], _like: &str) -> Result<(), String> {
        self.spend()?;
        self.files.insert(path.into(), bytes.into());
        Ok(())
    }

    fn write_soon(&mut self, path: &str, bytes: &[u8], like: &str) -> Result<(), String> {
        self.write(path, bytes, like).inspect_err(|_| self.put(path, "torn"))
    }

    fn remove(&mut self, path: &str) -> Result<(), String> {
        self.spend()?;
        self.files.remove(path);
        Ok(())
    }

    fn sync(&mut self) -> Result<(), String> {
        self.spend()
    }
}

/// Checks that the files `now`, after a cut at write `cut`, are `whole`.
fn same<T: PartialEq>(now: &BTreeMap<String, T>, whole: &BTreeMap<String, T>, cut: usize) {
    let paths = now.keys().chain(whole.keys());
    let other: Vec<&String> = paths.filter(|path| now.get(*path) != whole.get(*path)).collect();
    assert!(other.is_empty(), "cut after {cut} writes: {other:?} differ");
}

/// The settings 1.0.0-alpha.1 left, authd's file edited, beneath this
/// release.
fn updated() -> Memory {
    let mut files = Memory::default();
    files.put(DEFAULTS_SUM, "this release\n");
    for (name, (old, new)) in CHANGED {
        let path = format!("spark/services/{name}.toml");
        files.put(&format!("{DEFAULTS}/{path}"), new);
        files.put(&format!("{EARLIER}/1.0.0-alpha.1/{path}"), old);
        files.put(&format!("{SETTINGS}/{path}"), old);
    }
    let (old, _) = service!("authd");
    let edited = with(old, "admin.time = true\n", "admin.time = false\n");
    files.put("system/settings/spark/services/authd.toml", &edited);
    for (path, old, mine, new) in
        [("snap.toml", "a = 1\n", "a = 1\n", "a = 2\n"), ("hosts", "one\n", "mine\n", "two\n")]
    {
        files.put(&format!("{DEFAULTS}/{path}"), new);
        files.put(&format!("{EARLIER}/1.0.0-alpha.1/{path}"), old);
        files.put(&format!("{SETTINGS}/{path}"), mine);
    }
    files
}

#[test]
fn an_update_brings_every_setting_up_to_date_once() {
    let mut files = updated();
    let done = bring_up_to_date(&mut files).unwrap().unwrap();
    assert_eq!(done.failed, Vec::<String>::new());
    assert_eq!(done.updated, CHANGED.len() + 1);
    assert_eq!(done.told.len(), 2, "{:?}", done.told);
    assert_eq!(files.text("system/settings/snap.toml"), Some("a = 2\n"));
    assert_eq!(files.text("system/settings/hosts"), Some("mine\n"));
    assert_eq!(files.text("system/settings/hosts.default"), Some("two\n"));
    let authd = "system/settings/spark/services/authd.toml";
    assert!(files.text(&format!("{authd}.before")).unwrap().contains("domain = true"));
    assert_eq!(files.text(&format!("{authd}.default")), Some(service!("authd").1));
    assert!(files.text("system/settings/spark/services/netd.toml.before").is_none());
    assert_eq!(bring_up_to_date(&mut files), Ok(None));
}

#[test]
fn a_power_cut_at_any_point_ends_the_same_at_the_next_start() {
    let mut whole = updated();
    bring_up_to_date(&mut whole).unwrap();
    for cut in 0.. {
        let mut files = updated();
        files.left = Some(cut);
        let first = bring_up_to_date(&mut files);
        files.left = None;
        let finished = first.is_ok_and(|done| done.is_some_and(|done| done.failed.is_empty()));
        assert_eq!(files.files.contains_key(SHIPPED_SUM), finished, "cut after {cut} writes");
        bring_up_to_date(&mut files).unwrap();
        same(&files.files, &whole.files, cut);
        if finished {
            assert!(cut > 2 * CHANGED.len());
            return;
        }
    }
}

#[test]
fn the_next_release_goes_by_what_this_one_shipped() {
    let mut files = updated();
    bring_up_to_date(&mut files).unwrap();
    // A release that ships no earlier texts at all.
    files.files.retain(|path, _| !path.starts_with(EARLIER));
    files.put(DEFAULTS_SUM, "the next release\n");
    let netd = with(service!("netd").1, "order = ", "give-up-after = 9\norder = ");
    files.put(&format!("{DEFAULTS}/spark/services/netd.toml"), &netd);
    let done = bring_up_to_date(&mut files).unwrap().unwrap();
    assert_eq!(done.updated, 1);
    assert_eq!(files.text("system/settings/spark/services/netd.toml"), Some(netd.as_str()));
}

#[test]
fn a_right_this_release_added_and_the_administrator_took_out_stays_out() {
    let mut files = updated();
    bring_up_to_date(&mut files).unwrap();
    let at = "system/settings/spark/services/authd.toml";
    let default = format!("{DEFAULTS}/spark/services/authd.toml");
    let mine = with(files.text(at).unwrap(), "memory.jit = true\n", "");
    files.put(at, &mine);
    for release in ["second", "third"] {
        files.put(DEFAULTS_SUM, release);
        let next = format!("{}# {release}\n", service!("authd").1);
        files.put(&default, &next);
        bring_up_to_date(&mut files).unwrap().unwrap();
        let text = files.text(at).unwrap();
        assert!(text.ends_with(&format!("# {release}\n")));
        assert_eq!(value(text, "permissions.memory.jit"), None, "{release}");
        assert_eq!(value(text, "permissions.admin.time"), Some(Value::Boolean(false)));
    }
}

#[test]
fn a_power_cut_with_a_record_ends_the_same_too() {
    let next = || {
        let mut files = updated();
        bring_up_to_date(&mut files).unwrap();
        files.put(DEFAULTS_SUM, "the next release\n");
        for (name, (_, new)) in CHANGED {
            let new = with(new, "description = \"", "description = \"New: ");
            files.put(&format!("{DEFAULTS}/spark/services/{name}.toml"), &new);
        }
        files
    };
    let mut whole = next();
    bring_up_to_date(&mut whole).unwrap();
    for cut in 0.. {
        let mut files = next();
        files.left = Some(cut);
        let finished =
            bring_up_to_date(&mut files).is_ok_and(|done| done.unwrap().failed.is_empty());
        files.left = None;
        bring_up_to_date(&mut files).unwrap();
        same(&files.files, &whole.files, cut);
        if finished {
            return;
        }
    }
}

#[test]
fn a_link_in_a_setting_s_place_is_told_of_when_the_release_changed_the_setting() {
    let mut files = updated();
    files.files.remove("system/settings/spark/services/netd.toml");
    let done = bring_up_to_date(&mut files).unwrap().unwrap();
    assert!(done.told.iter().any(|line| line.contains("netd.toml: it is a link")), "{done:?}");
}

/// The settings and defaults of 1.0.0-alpha.1, as a rollback finds them
/// after `files`' update.
const OLDER: Older<'_> =
    Older { defaults: "slot.a/default-settings", before: Some("snapshots/settings") };

/// [`updated`], with what a rollback goes by beside it, brought up to date.
fn to_go_back() -> Memory {
    let mut files = updated();
    for (path, bytes) in files.files.clone() {
        if let Some(rest) = path.strip_prefix(&format!("{SETTINGS}/")) {
            files.files.insert(format!("snapshots/settings/{rest}"), bytes);
        } else if let Some(rest) = path.strip_prefix(&format!("{EARLIER}/1.0.0-alpha.1/")) {
            files.files.insert(format!("{}/{rest}", OLDER.defaults), bytes);
        }
    }
    // One that only this release has, which Spark adds before.
    for top in [DEFAULTS, SETTINGS] {
        files.put(&format!("{top}/spark/services/inputd.toml"), "program = \"/i\"\n");
    }
    bring_up_to_date(&mut files).unwrap();
    files
}

/// The settings among `files`, less what an update puts beside them.
fn settings(files: &Memory) -> BTreeMap<String, String> {
    let beside = |path: &str| path.ends_with(".before") || path.ends_with(".default");
    files
        .files
        .iter()
        .filter(|(path, _)| path.starts_with(SETTINGS) && !beside(path))
        .map(|(path, bytes)| (path.clone(), String::from_utf8(bytes.clone()).unwrap()))
        .collect()
}

#[test]
fn going_back_finds_every_file_as_it_was_and_updating_again_works() {
    let mut files = to_go_back();
    let new = settings(&files);
    assert_eq!(take_back(&mut files, OLDER), Ok(Vec::new()));
    assert_eq!(settings(&files), settings(&updated()));
    files.put("system/settings/spark/services/inputd.toml", "program = \"/i\"\n");
    bring_up_to_date(&mut files).unwrap().unwrap();
    assert_eq!(settings(&files), new);
}

#[test]
fn an_edit_made_after_the_update_goes_back_too() {
    let mut files = to_go_back();
    let authd = "system/settings/spark/services/authd.toml";
    let edited =
        with(files.text(authd).unwrap(), "admin.firewall = true", "admin.firewall = false");
    files.put(authd, &edited);
    take_back(&mut files, OLDER).unwrap();
    let text = files.text(authd).unwrap();
    for (path, on) in [("admin.time", false), ("admin.firewall", false), ("domain", true)] {
        assert_eq!(value(text, &format!("permissions.{path}")), Some(Value::Boolean(on)), "{path}");
    }
    assert_eq!(value(text, "permissions.people"), None);
}

#[test]
fn a_power_cut_while_going_back_ends_the_same_at_the_next_start() {
    let whole = settings(&to_go_back());
    for cut in 0.. {
        let mut files = to_go_back();
        files.left = Some(cut);
        let finished = take_back(&mut files, OLDER) == Ok(Vec::new());
        files.left = None;
        if finished {
            assert!(cut > CHANGED.len());
            return;
        }
        // Spark adds what is missing first.
        files.put("system/settings/spark/services/inputd.toml", "program = \"/i\"\n");
        bring_up_to_date(&mut files).unwrap();
        same(&settings(&files), &whole, cut);
    }
}

#[test]
fn what_cannot_be_set_in_the_text_is_refused() {
    let text = "program = \"/a\"\nlimits = { memory = \"1M\" }\n";
    let path: Path = vec!["limits".into(), "memory".into()];
    assert!(with_value(text, &path, Some(&Value::String("2M".into()))).is_ok());
    let path: Path = vec!["limits".into(), "threads".into()];
    assert!(with_value(text, &path, Some(&Value::Integer(4))).is_err());
}
