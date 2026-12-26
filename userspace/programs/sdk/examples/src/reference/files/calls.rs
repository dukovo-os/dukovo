// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Calls on a file, by the pages of a travel journal.

use dukui::testing::{TestApp, file_ref};
use dukui::{Access, FileError, FileHandle, FileKind, FileRef, FileToken, READ_MOST, RelativePath};

use super::folder::Journal;
use crate::wait;

// ANCHOR: FileRef
async fn add_line(page: FileRef, line: &str) -> Result<(), FileError> {
    let mut bytes = page.read().await?;
    bytes.extend_from_slice(line.as_bytes());
    page.write(bytes).await
}
// ANCHOR_END: FileRef

// ANCHOR: FileInfo
// ANCHOR: READ_MOST
/// Whether a page is small enough to read whole.
async fn fits(page: &FileRef) -> Result<bool, FileError> {
    let info = page.metadata().await?;
    Ok(!info.is_folder() && info.size() <= READ_MOST)
}
// ANCHOR_END: READ_MOST
// ANCHOR_END: FileInfo

// ANCHOR: RelativePath
async fn cover(journal: &FileRef) -> Result<FileRef, FileError> {
    journal.child(RelativePath::new("photos/cover.jpg")?).await
}
// ANCHOR_END: RelativePath

// ANCHOR: FileKind
fn is_photo(file: &FileRef) -> bool {
    file.kind().is(FileKind::Image)
}
// ANCHOR_END: FileKind

// ANCHOR: FileToken
/// Keeps the right to a page, for a list of recent pages that is stored.
async fn reopen(page: &FileRef) -> Result<FileRef, FileError> {
    let token: FileToken = page.keep();
    token.open().await
}
// ANCHOR_END: FileToken

// ANCHOR: Access
// ANCHOR: FileHandle
/// Opens a page to add to its end, a part at a time.
async fn open_log(page: &FileRef) -> Result<FileHandle, FileError> {
    page.open(Access::Append).await
}
// ANCHOR_END: FileHandle
// ANCHOR_END: Access

#[test]
fn a_page_grows_and_opens_again() -> Result<(), FileError> {
    let app = TestApp::showing(Journal::default());
    let folder = app.test_folder();
    let page = file_ref(folder.file("day-1.txt", "Arrived. ").path());
    folder.file("photos/cover.jpg", "");
    wait(add_line(page.clone(), "Slept."))?;
    assert!(wait(fits(&page))?);
    assert_eq!(wait(wait(reopen(&page))?.read())?, b"Arrived. Slept.");
    assert!(is_photo(&wait(cover(&file_ref(folder.path())))?));
    wait(open_log(&page))?;
    Ok(())
}
