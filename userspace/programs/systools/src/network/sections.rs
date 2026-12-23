// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! network(5)'s file as sections of lines, which an edit changes a key at a
//! time, so that what a person wrote beside it stays as written. netd reads
//! the first section of a name, and so does this.

use super::set::{key_of, section_name};

/// The file's lines, each with its line end.
pub(super) struct File {
    lines: Vec<String>,
}

impl File {
    pub fn read(text: &str) -> File {
        let mut lines: Vec<String> = text.split_inclusive('\n').map(str::to_string).collect();
        if let Some(last) = lines.last_mut()
            && !last.ends_with('\n')
        {
            last.push('\n');
        }
        File { lines }
    }

    pub fn text(&self) -> String {
        self.lines.concat()
    }

    /// The header's line of the section `name`, and the line after its
    /// last.
    fn find(&self, name: &str) -> Option<(usize, usize)> {
        let name = name.to_ascii_lowercase();
        let header = self.lines.iter().position(|line| section_name(line) == Some(name.clone()))?;
        let end = self.lines[header + 1..]
            .iter()
            .position(|line| section_name(line).is_some())
            .map_or(self.lines.len(), |at| header + 1 + at);
        Some((header, end))
    }

    /// The settings of the section `name`, as keys and their lines.
    pub fn settings(&self, name: &str) -> Vec<(&str, &str)> {
        let Some((header, end)) = self.find(name) else { return Vec::new() };
        self.lines[header + 1..end]
            .iter()
            .filter_map(|line| Some((key_of(line)?, line.as_str())))
            .collect()
    }

    /// Writes `key = value` in place of the section's `key` lines, or takes
    /// them out; the section is made at the file's end when there is none.
    pub fn set(&mut self, name: &str, key: &str, value: Option<&str>) {
        if self.find(name).is_none() {
            if value.is_none() {
                return;
            }
            self.add(name);
        }
        let Some((header, mut end)) = self.find(name) else { return };
        let mut place = None;
        let mut at = header + 1;
        while at < end {
            if key_of(&self.lines[at]) == Some(key) {
                self.lines.remove(at);
                place.get_or_insert(at);
                end -= 1;
            } else {
                at += 1;
            }
        }
        if let Some(value) = value {
            let place = place.unwrap_or_else(|| self.after_last(header, end));
            self.lines.insert(place, format!("{key} = {value}\n"));
        }
    }

    /// Puts `lines`, settings of another section, at the end of `name`'s.
    pub fn append(&mut self, name: &str, lines: Vec<String>) {
        let Some((header, end)) = self.find(name) else { return };
        let at = self.after_last(header, end);
        self.lines.splice(at..at, lines);
    }

    /// The line after the section's own last one: comments below a blank
    /// line that follows its settings are about the next section.
    fn after_last(&self, header: usize, end: usize) -> usize {
        let section = &self.lines[header..end];
        let setting = section.iter().rposition(|line| key_of(line).is_some()).unwrap_or(0);
        let blank = section[setting + 1..].iter().position(|line| line.trim().is_empty());
        let own = match blank {
            Some(at) if end < self.lines.len() => &section[..setting + 1 + at],
            _ => section,
        };
        header + own.iter().rposition(|line| !line.trim().is_empty()).unwrap_or(0) + 1
    }

    /// A new section `name` at the file's end.
    pub fn add(&mut self, name: &str) {
        if self.lines.last().is_some_and(|line| !line.trim().is_empty()) {
            self.lines.push("\n".into());
        }
        self.lines.push(format!("[{name}]\n"));
        self.lines.push("# Set by network(8)\n".into());
    }

    /// Takes the section `name` out. Comments and blank lines above the
    /// next section's header stay with that section.
    pub fn remove(&mut self, name: &str) {
        let Some((header, mut end)) = self.find(name) else { return };
        if end < self.lines.len() {
            end = self.after_last(header, end);
            // The blank line that set this section apart goes with it.
            if self.lines.get(end).is_some_and(|line| line.trim().is_empty()) {
                end += 1;
            }
        }
        self.lines.drain(header..end);
        // No blank lines are left at the end of the file.
        while self.lines.last().is_some_and(|line| line.trim().is_empty()) {
            self.lines.pop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = "[net0]\n# mine\naddress = 10.0.0.2/24\n\n# the other\n[net1]\nmtu = 9000";

    #[test]
    fn a_key_is_changed_where_it_is_and_the_rest_stays() {
        let mut file = File::read(TEXT);
        file.set("net0", "address", Some("10.0.0.3/24"));
        file.set("net0", "mtu", Some("1500"));
        file.set("net1", "mtu", None);
        assert_eq!(
            file.text(),
            "[net0]\n# mine\naddress = 10.0.0.3/24\nmtu = 1500\n\n# the other\n[net1]\n"
        );
    }

    #[test]
    fn a_section_is_added_at_the_end_and_taken_out_without_its_neighbor_s_comment() {
        let mut file = File::read(TEXT);
        file.set("bond0", "ports", Some("net2"));
        assert!(file.text().ends_with("\n\n[bond0]\n# Set by network(8)\nports = net2\n"));
        file.remove("bond0");
        file.remove("net0");
        assert_eq!(file.text(), "# the other\n[net1]\nmtu = 9000\n");
    }
}
