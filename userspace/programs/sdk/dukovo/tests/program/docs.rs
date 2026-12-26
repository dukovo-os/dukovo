// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukovo docs`: its exit codes, what a program reads of it, and what it
//! starts for `--open`.

use std::process::Output;

use serde_json::Value;

use crate::computer::Computer;

fn docs(computer: &Computer, words: &[&str]) -> Output {
    computer.dukovo("elsewhere").arg("docs").args(words).output().unwrap()
}

fn out(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).unwrap()
}

#[test]
fn a_page_is_shown_without_colors_when_nobody_reads_it_on_a_terminal() {
    let computer = Computer::new();
    let shown = docs(&computer, &["menu", "button"]);
    assert_eq!(out(&shown), "# menu_button\n\nWhat menu_button is about. Then more.\n");
    assert!(shown.status.success() && shown.stderr.is_empty(), "{shown:?}");
}

#[test]
fn nothing_found_ends_with_1_and_a_wrong_line_with_2() {
    let computer = Computer::new();
    let nothing = docs(&computer, &["buton"]);
    assert_eq!(nothing.status.code(), Some(1));
    let why = String::from_utf8(nothing.stderr).unwrap();
    assert!(why.contains("Nothing by that name") && why.contains("reference/button"), "{why}");
    assert_eq!(docs(&computer, &["--opne"]).status.code(), Some(2));
    let all = docs(&computer, &[]);
    assert!(all.status.success() && out(&all).contains("Reference"), "{all:?}");
}

#[test]
fn a_program_reads_a_page_as_one_object() {
    let computer = Computer::new();
    let shown = out(&docs(&computer, &["--json", "files"]));
    let page: Value = serde_json::from_str(&shown).unwrap();
    assert_eq!((&page["kind"], &page["page"]), (&"page".into(), &"guides/files".into()));
    assert_eq!(page["text"], "# Files\n\nWhat Files is about. Then *more*.\n");
}

/// What macOS and Windows start stands at a fixed place, and no stand-in can
/// take it.
#[cfg(all(unix, not(target_os = "macos")))]
#[test]
fn a_page_is_opened_from_the_disk_with_its_address_as_one_word() {
    use crate::project::program;
    let computer = Computer::new();
    std::fs::rename(computer.at("home"), computer.at("a $(home) & more")).unwrap();
    let told = computer.at("told");
    program(&computer, "xdg-open", &format!("printf '%s|' \"$@\" > '{}'", told.display()));
    let mut open = computer.dukovo("elsewhere");
    open.env("DUKOVO_HOME", computer.at("a $(home) & more")).args(["docs", "--open", "files"]);
    let said = open.output().unwrap();
    assert!(said.status.success(), "{said:?}");
    let folder = computer.0.display();
    let address = format!(
        "file://{folder}/a%20%24%28home%29%20%26%20more/sdk/1.1/dev/docs/guides/files.html"
    );
    assert_eq!(std::fs::read_to_string(told).unwrap(), format!("{address}|"));
    assert!(
        String::from_utf8_lossy(&said.stderr).contains(&address) || out(&said).contains(&address)
    );
}
