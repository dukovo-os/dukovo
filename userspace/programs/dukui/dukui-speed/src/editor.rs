// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A window with a `text_editor` over a file, opened as DukUI's handbook
//! opens one: a window for each file (`App::opens_files`), whose component
//! reads the file on the blocking pool. Until the text is read the window is
//! empty, so the first frame that shapes a screen of paragraphs is the first
//! that shows the text.

use std::io::{self, Write};

use dukui::prelude::*;
use dukui::{Carried, Edit, FileError, TextDocument};

/// The window's size.
const SIZE: (f64, f64) = (800.0, 600.0);

/// The app, with the ID `id`.
pub fn app(id: &str) -> App {
    App::new(id)
        .window(|| window(Editor::empty()))
        .opens_files(|file| window(Editor::of(file.clone())).unique(file))
}

fn window(editor: Editor) -> Window<Editor> {
    Window::new(editor).size(SIZE.0, SIZE.1)
}

/// Writes a text of `bytes` bytes to `out`: numbered lines, the same on
/// every run.
///
/// # Errors
///
/// When `out` cannot be written.
pub fn write_text(out: &mut impl Write, bytes: u64) -> io::Result<()> {
    let mut left = bytes;
    let mut number = 0_u64;
    while left > 0 {
        number += 1;
        let line = format!("{number:08} The quick brown fox jumps over the lazy dog.\n");
        let take = usize::try_from(left).map_or(line.len(), |left| left.min(line.len()));
        out.write_all(&line.as_bytes()[..take])?;
        left -= take as u64;
    }
    out.flush()
}

/// The text of one window.
pub struct Editor {
    file: Option<FileRef>,
    /// None while the file is read, and when it could not be.
    document: Option<TextDocument>,
    unreadable: Option<FileError>,
}

/// What an editor's window does.
#[derive(Commands)]
pub enum EditorCommand {
    /// The file's text as it was read, or why it was not.
    #[command(internal)]
    Read(Carried<Result<TextDocument, FileError>>),
    /// The person changes the text.
    #[command(internal)]
    Edit(Edit),
}

impl Editor {
    fn empty() -> Editor {
        Editor { file: None, document: Some(TextDocument::new()), unreadable: None }
    }

    fn of(file: FileRef) -> Editor {
        Editor { file: Some(file), document: None, unreadable: None }
    }
}

impl Component for Editor {
    type Command = EditorCommand;

    fn start(&self, cx: &mut Cx<Self>) {
        let Some(file) = self.file.clone() else { return };
        cx.spawn_blocking(
            move || {
                let bytes = file.read_blocking();
                bytes.map(|bytes| TextDocument::decode(&bytes).into_document())
            },
            EditorCommand::Read,
        );
    }

    fn view(&self) -> Element<EditorCommand> {
        let title = self.file.as_ref().map(|file| Text::data(&file.name()));
        let editor = self.document.as_ref().map(|document| {
            text_editor(document, EditorCommand::Edit)
                .accessible_name(t!("editor-text"))
                .height(Length::Fill)
        });
        let why = self.unreadable.as_ref().map(|why| text(why.reason()));
        col![editor, why].window_title(title)
    }

    fn run(&mut self, command: EditorCommand, cx: &mut Cx<Self>) {
        match command {
            EditorCommand::Read(read) => match read.into_inner() {
                Ok(document) => self.document = Some(document),
                Err(why) => self.unreadable = Some(why),
            },
            EditorCommand::Edit(edit) => {
                // An edit that no longer fits the text changes nothing.
                let applied = self.document.as_mut().map(|document| document.apply(edit));
                if let Some(Ok(inverse)) = applied {
                    cx.undo(EditorCommand::Edit(inverse));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use dukui::testing::{Role, TestApp};

    use super::*;

    fn written(bytes: u64) -> Vec<u8> {
        let mut text = Vec::new();
        write_text(&mut text, bytes).unwrap();
        text
    }

    #[test]
    fn the_text_is_the_size_asked_for_and_the_same_every_time() {
        assert_eq!(written(0), b"");
        assert_eq!(written(100_000).len(), 100_000);
        assert_eq!(written(100_000), written(100_000));
        assert!(written(120).starts_with(b"00000001 The quick brown fox"));
        assert_eq!(written(120).iter().filter(|&&byte| byte == b'\n').count(), 2);
    }

    #[test]
    fn a_file_opens_in_an_editor_that_takes_typing_at_its_end() {
        let mut app = TestApp::new(app("org.dukovo.speed.editor"));
        let folder = app.test_folder();
        let file = folder.file("text.txt", written(3_000));
        app.open_files([&file]);
        app.settle();
        app.click(Role::TextField, "Text");
        app.press("Ctrl+End");
        app.type_text("end");
        let value = app.find(Role::TextField, "Text").value();
        assert!(value.starts_with("00000001 ") && value.ends_with("end"), "{value}");
    }
}
