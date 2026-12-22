// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which tools a client was last shown. A tool that runs another by its
//! name leaves alone one the client's list held, so that the client's own
//! question to its user, which is about that tool, is asked.

use std::collections::BTreeSet;

use serde_json::Value;

/// The most bytes that the names of the tools last listed come to.
pub const LISTED_BYTES: usize = 1024 * 1024;

/// The names on the pages of the client's last `tools/list`.
#[derive(Debug, Default)]
pub(crate) struct Listed {
    names: BTreeSet<String>,
    bytes: usize,
    /// A name found no room.
    cut: bool,
}

impl Listed {
    /// Takes the page `tools` of a list, the `first` or one after it. A
    /// first page begins a new list.
    pub(crate) fn page(&mut self, first: bool, tools: &Value) {
        if first {
            *self = Listed::default();
        }
        for tool in tools.as_array().into_iter().flatten() {
            let Some(name) = tool.get("name").and_then(Value::as_str) else {
                continue;
            };
            if self.names.contains(name) {
                continue;
            }
            if self.bytes + name.len() > LISTED_BYTES {
                self.cut = true;
                return;
            }
            self.bytes += name.len();
            self.names.insert(name.to_string());
        }
    }

    /// The bytes of the names kept.
    pub(crate) fn bytes(&self) -> usize {
        self.bytes
    }

    /// Whether the list held `tool`. When not every name found room, any
    /// may have been on it, and each counts as listed.
    pub(crate) fn holds(&self, tool: &str) -> bool {
        self.cut || self.names.contains(tool)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_list_too_long_to_remember_counts_every_tool_as_listed() {
        let tool = |letter: &str, length: usize| json!([{ "name": letter.repeat(length) }]);
        let mut listed = Listed::default();
        listed.page(true, &tool("a", LISTED_BYTES - 1));
        listed.page(false, &tool("a", LISTED_BYTES - 1));
        listed.page(false, &tool("b", 1));
        assert_eq!(listed.bytes(), LISTED_BYTES);
        assert!(listed.holds("b") && !listed.holds("c"));
        listed.page(false, &tool("c", 1));
        assert!(listed.holds("c") && listed.holds("d"));
        assert_eq!(listed.bytes(), LISTED_BYTES);
        listed.page(true, &tool("b", 1));
        assert!(listed.holds("b") && !listed.holds("d"));
    }
}
