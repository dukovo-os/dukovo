// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a derive knows of the app, written where `dukovo` reads it from the
//! built program without running it: the `.dukovo.facts` section, which no
//! run loads, so it costs the app nothing but its few bytes on disk.
//!
//! Each line is a record with tabs between its parts: `dukui` and its
//! version, `command` with the package and the command's ID, or `stored`
//! with a model's name and the version of its form. `app_build::facts`
//! reads them.

use proc_macro2::{Literal, TokenStream};
use quote::{format_ident, quote};

/// The DukUI version of the program the record is in.
const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The tokens that put `records`, lines without the version's, into the
/// section. `unique` names the module they are in, which nothing else in the
/// scope of the derived type has.
pub(crate) fn section(unique: &str, records: &[String]) -> TokenStream {
    if records.is_empty() {
        return TokenStream::new();
    }
    let mut lines = format!("dukui\t{VERSION}\n");
    records.iter().for_each(|record| lines.push_str(&format!("{record}\n")));
    let bytes: Vec<String> = lines.bytes().map(|byte| byte.to_string()).collect();
    // As numbers, since braces and quotes would mean something in the
    // assembler's template.
    let bytes = Literal::string(&format!(".byte {}", bytes.join(",")));
    let module = format_ident!("__dukui_facts_{unique}");
    quote! {
        // The sections of ELF files, which is what Dukovo runs. A module
        // holds the assembly, as a `const` block takes none.
        #[cfg(all(unix, not(target_vendor = "apple")))]
        #[allow(non_snake_case)]
        mod #module {
            ::core::arch::global_asm!(
                ".pushsection .dukovo.facts,\"\",%progbits",
                #bytes,
                ".popsection",
            );
        }
    }
}

/// The record of a command `id` of the package being compiled; none when
/// that is DukUI itself, whose own commands are not the app's.
pub(crate) fn command(package: &str, id: &str) -> Option<String> {
    (package != "dukui").then(|| format!("command\t{package}\t{id}"))
}

/// The record of a model that is stored under `name` in its form `version`.
pub(crate) fn stored(name: &str, version: u32) -> String {
    format!("stored\t{name}\t{version}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes_of(records: &[String]) -> String {
        let code = section("test", records).to_string();
        let at = code.find(".byte ").unwrap() + ".byte ".len();
        let numbers = &code[at..at + code[at..].find('"').unwrap()];
        let bytes: Vec<u8> = numbers.split(',').map(|n| n.parse().unwrap()).collect();
        String::from_utf8(bytes).unwrap()
    }

    #[test]
    fn records_are_lines_after_the_versions_in_a_section_no_run_loads() {
        let records = [command("notes", "note.new").unwrap(), stored("prefs", 3)];
        assert_eq!(
            bytes_of(&records),
            format!("dukui\t{VERSION}\ncommand\tnotes\tnote.new\nstored\tprefs\t3\n")
        );
        let code = section("test", &records).to_string();
        assert!(code.contains("mod __dukui_facts_test"), "{code}");
        assert!(code.contains(".dukovo.facts") && code.contains("%progbits"), "{code}");
    }

    #[test]
    fn nothing_is_written_of_dukuis_own_commands_or_of_nothing() {
        assert_eq!(command("dukui", "edit.undo"), None);
        assert!(section("test", &[]).is_empty());
    }
}
