// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Opening the line of the app's code that a thing is from, in the person's
//! own editor.

use std::path::{Component, Path};
use std::process::ExitStatus;

use dukui::prelude::*;
use window_parts::editor::{Spot, Trouble, open};

/// Opens line `line` of `file`, which a trace names, of the app in `project`.
/// If that cannot be, says why. `failed` is told why the editor did not open
/// it, if it started and ends without having done so.
pub fn show(
    project: &Path,
    file: &str,
    line: u32,
    failed: impl FnOnce(Text) + Send + 'static,
) -> Result<(), Text> {
    let Some(file) = within(project, file) else { return Err(t!("why-no-line")) };
    let failed = |program: String, ended: ExitStatus| {
        failed(t!("editor-failed", program = program, how = ended.to_string()));
    };
    open(&Spot::new(&file, line, 1), failed).map_err(|trouble| match trouble {
        Trouble::NoEditor => t!("editor-none"),
        Trouble::NeedsTerminal(program) => t!("editor-in-a-terminal", program = program),
        Trouble::NotStarted { program, reason } => {
            t!("editor-not-started", program = program, reason = reason)
        }
    })
}

/// The file `file` of the app in `project`. None for one that is elsewhere:
/// the name comes from a file, and an editor may do more than show what it is
/// given.
fn within(project: &Path, file: &str) -> Option<std::path::PathBuf> {
    let file = Path::new(file);
    let is_below = file.components().all(|part| matches!(part, Component::Normal(_)));
    (is_below && !file.as_os_str().is_empty()).then(|| project.join(file))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_file_of_the_app_is_opened() {
        let project = Path::new("/work/notes");
        let file = within(project, "src/library.rs");
        assert_eq!(file.as_deref(), Some(Path::new("/work/notes/src/library.rs")));
        for other in ["../secrets", "/etc/passwd", "", "src/../../other.rs"] {
            assert_eq!(within(project, other), None, "{other}");
        }
    }
}
