// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The names that files have here, made of what a phone calls its objects.
//! A phone may call one anything, and two in a folder the same.

/// The most bytes of a name.
const NAME_MAX: usize = 255;

/// `said`, as far as it can be the name of a file: without a slash or what
/// a terminal would obey, and no longer than one may be; `none` for what
/// then says nothing.
#[must_use]
pub fn safe(said: &str, none: &str) -> String {
    let mut name: String =
        said.chars().map(|c| if c == '/' || c.is_control() { '_' } else { c }).collect();
    if name.len() > NAME_MAX {
        // Its end says what kind of file it is.
        let end = extension(&name).to_owned();
        name.truncate(name.floor_char_boundary(NAME_MAX - end.len()));
        name.push_str(&end);
    }
    if matches!(name.trim(), "" | "." | "..") { none.to_owned() } else { name }
}

/// `name`, or if `is_taken` says that it is, one of `name (2)`, `name (3)`
/// and on that is not, before its extension: the first, unless one between
/// others is free again. It is found in few steps, as a device may have
/// very many of one name.
pub fn free(name: String, is_taken: impl Fn(&str) -> bool) -> String {
    if !is_taken(&name) {
        return name;
    }
    let end = extension(&name);
    let start = &name[..name.len() - end.len()];
    let numbered = |number: u64| {
        let end = format!(" ({number}){end}");
        let start = &start[..start.floor_char_boundary(NAME_MAX - end.len())];
        format!("{start}{end}")
    };
    let (mut taken, mut free) = (1, 2);
    while is_taken(&numbered(free)) {
        (taken, free) = (free, free * 2);
    }
    while free - taken > 1 {
        let between = taken + (free - taken) / 2;
        if is_taken(&numbered(between)) { taken = between } else { free = between }
    }
    numbered(free)
}

/// The dot of `name` and what follows it, if that is an extension.
fn extension(name: &str) -> &str {
    match name.rfind('.') {
        Some(at) if at > 0 && name.len() - at <= 16 => &name[at..],
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::{NAME_MAX, free, safe};

    #[test]
    fn a_name_cannot_lead_elsewhere_or_say_nothing() {
        assert_eq!(safe("../../etc/passwd", "x"), ".._.._etc_passwd");
        assert_eq!(safe("a\u{1b}[31m\nb", "x"), "a_[31m_b");
        for nothing in ["", " ", ".", ".."] {
            assert_eq!(safe(nothing, "Unnamed"), "Unnamed");
        }
    }

    #[test]
    fn very_many_of_one_name_are_numbered_in_few_steps() {
        let mut taken = std::collections::HashSet::new();
        for number in 1..5000 {
            let steps = std::cell::Cell::new(0);
            let name = free("a.jpg".into(), |name| {
                steps.set(steps.get() + 1);
                taken.contains(name)
            });
            let expected = if number == 1 { "a.jpg".into() } else { format!("a ({number}).jpg") };
            assert_eq!(name, expected);
            assert!(steps.get() < 30, "{number}: {steps:?}");
            taken.insert(name);
        }
    }

    #[test]
    fn a_long_name_keeps_its_end() {
        let name = safe(&format!("{}.jpg", "ä".repeat(300)), "x");
        assert!(name.len() <= NAME_MAX && name.ends_with("ä.jpg"), "{name}");
        let second = free(name.clone(), |taken| taken == name);
        assert!(second.len() <= NAME_MAX && second.ends_with("ä (2).jpg"), "{second}");
    }

    #[test]
    fn a_name_that_is_taken_gets_a_number() {
        let taken = ["a.jpg", "a (2).jpg", ".nomedia"];
        let free = |name: &str| free(name.to_owned(), |name| taken.contains(&name));
        assert_eq!(free("a.jpg"), "a (3).jpg");
        assert_eq!(free("b.jpg"), "b.jpg");
        assert_eq!(free(".nomedia"), ".nomedia (2)");
    }
}
