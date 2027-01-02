// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The code of the guides.

#![allow(
    clippy::needless_pass_by_value,
    clippy::trivially_copy_pass_by_ref,
    clippy::unused_self,
    reason = "DukUI's builders take methods and functions of these shapes"
)]

mod accessibility;
mod capture;
mod charts;
mod children;
mod coming_from;
mod commands;
mod data;
mod documents;
mod fields;
mod files;
mod first_app;
mod flows;
mod forms;
mod git_settings;
mod keys;
mod layout;
mod lists;
mod models;
mod network;
mod notifications;
mod permissions;
mod printing;
mod progress;
mod servers;
mod settings;
mod tasks;
mod terminal;
mod terminal_pane;
mod testing;
mod web_pages;
mod windows;
mod words;
mod works_in;

/// Checks that each block of code of the manual page `page` is in `source`,
/// line for line. `...` in a block stands for what it leaves out.
///
/// # Panics
///
/// When the page shows what is not built, or no code at all.
fn shows_only(page: &str, source: &str) {
    let lines = |code: &str| code.lines().map(str::trim).collect::<Vec<_>>().join("\n");
    let source = lines(source);
    let shown: Vec<&str> = page.split("\n```\n").skip(1).step_by(2).collect();
    assert!(shown.len() >= 5, "{}", shown.len());
    for code in shown {
        for part in code.split("\n...\n") {
            assert!(source.contains(&lines(part)), "the page shows what is not built:\n{part}");
        }
    }
}
