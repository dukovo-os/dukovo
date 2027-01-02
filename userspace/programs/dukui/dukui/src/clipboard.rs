// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The clipboard (section 16.5 of the design): what an app copies
//! ([`ClipboardData`]), what it learns of the clipboard without reading it
//! ([`system::clipboard`](crate::system::clipboard)), and why a paste
//! fails ([`PasteError`]).
//!
//! `cx.copy` and `cx.paste` only record what they are asked: a copy is
//! held to the person's own input by the chain's [`Origin`](crate::Origin) and a paste
//! likewise, and the runtime carries both out after `run` returns, through
//! the platform's clipboard (`exchange`). A paste's bytes are read on the
//! blocking pool and come back as a command, as a task's result does.
//!
//! When Paste is dimmed wrongly or a copy does not arrive, read the log:
//! each refused copy and paste names the command that asked.

mod exchange;
#[cfg(test)]
mod tests;

use std::cell::RefCell;
use std::fmt;

use std::sync::Arc;
use std::time::Duration;

use dukui_platform::clipboard::Bytes;
use dukui_platform::{Content, Offer};
use window_protocols::drag::{CUT_KIND, FILES_KIND, FILES_TO_CHANGE, MAIN_DISK_KIND};

pub(crate) use exchange::{Calls, Exchange, Piped, Reading, ask, brought, read, read_from};

use crate::file::service::{Service, or_said};
use crate::file::uri::{escaped, path_of};
use crate::{CommandState, FileRef, Text};

/// The kinds of data a clipboard holds, each of which is read from
/// several MIME types.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum DataKind {
    /// Plain text.
    Text,
    /// Marked-up text, as HTML.
    Rich,
    /// Marked-up text, as Markdown.
    Markdown,
    /// A picture, as PNG.
    Image,
    /// Files, as a list of their paths.
    Files,
    /// The mark beside files that they were cut, so that a paste moves them
    /// ([`ClipboardData::cut`]).
    Cut,
    /// The mark beside dragged files that all of them are on the computer's
    /// main disk, where a drop moves them and copies nothing
    /// ([`DragData::on_main_disk`](crate::drag::DragData::on_main_disk)).
    MainDisk,
    /// A value of the app's own, which a drag carries within the app
    /// (section 16.4): it has no MIME type, so it never reaches the
    /// clipboard, another app or the window server.
    Own(OwnKind),
}

/// The type of an app's own value that a drag carries, as
/// [`DataKind::own`] names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct OwnKind {
    type_id: std::any::TypeId,
    name: &'static str,
}

impl DataKind {
    /// The kind of an app's own value of type `T`, which
    /// `DragData::own` carries and a drop target in the app lists among
    /// its kinds.
    #[must_use]
    pub fn own<T: crate::CommandArg>() -> DataKind {
        let type_id = std::any::TypeId::of::<T>();
        DataKind::Own(OwnKind { type_id, name: std::any::type_name::<T>() })
    }

    /// The kind of all that a web page's own drag carries.
    pub(crate) fn of_page() -> DataKind {
        struct Page;
        let name = std::any::type_name::<Page>();
        DataKind::Own(OwnKind { type_id: std::any::TypeId::of::<Page>(), name })
    }

    /// Every kind the clipboard holds.
    pub(crate) const ALL: [DataKind; 7] = [
        DataKind::Text,
        DataKind::Rich,
        DataKind::Markdown,
        DataKind::Image,
        DataKind::Files,
        DataKind::Cut,
        DataKind::MainDisk,
    ];

    /// The MIME types the kind is copied as and read from, the one that
    /// is read first leading.
    #[must_use]
    pub fn mimes(self) -> &'static [&'static str] {
        match self {
            DataKind::Text => &["text/plain;charset=utf-8", "text/plain", "UTF8_STRING"],
            DataKind::Rich => &["text/html"],
            DataKind::Markdown => &["text/markdown;charset=utf-8", "text/markdown"],
            DataKind::Image => &["image/png"],
            DataKind::Files => &[URIS],
            DataKind::Cut => &[CUT_KIND],
            DataKind::MainDisk => &[MAIN_DISK_KIND],
            DataKind::Own(_) => &[],
        }
    }

    /// The MIME types the kind is read from when another program holds it:
    /// those it is copied as, and for files before them the ticket by which
    /// docd(8) hands them over, which an app in a sandbox can use where a
    /// path of another program's is of no use to it.
    fn read_from(self) -> impl Iterator<Item = &'static str> {
        let ticket = (self == DataKind::Files).then_some(FILES_KIND);
        ticket.into_iter().chain(self.mimes().iter().copied())
    }

    /// Whether the data of this kind is text that must be valid UTF-8.
    fn is_text(self) -> bool {
        matches!(self, DataKind::Text | DataKind::Rich | DataKind::Markdown | DataKind::Files)
    }
}

/// The MIME type of a list of files by their paths (RFC 2483).
const URIS: &str = "text/uri-list";

/// Whether two MIME types name the same kind: their case and the spaces
/// between their parameters do not matter.
fn same_mime(one: &str, other: &str) -> bool {
    let mut one = one.chars().filter(|letter| !letter.is_whitespace());
    let mut other = other.chars().filter(|letter| !letter.is_whitespace());
    loop {
        match (one.next(), other.next()) {
            (None, None) => return true,
            (Some(a), Some(b)) if a.eq_ignore_ascii_case(&b) => {}
            _ => return false,
        }
    }
}

/// How long `ClipboardData::secret` leaves what it copied on the
/// clipboard.
pub const SECRET_EXPIRY: Duration = Duration::from_secs(90);

/// One kind of what is copied, in one MIME type.
#[derive(Clone)]
struct Part {
    kind: DataKind,
    mime: String,
    bytes: Arc<[u8]>,
    /// The files that `bytes` lists, where they are known by more than their
    /// paths.
    files: Option<Arc<[FileRef]>>,
}

/// What it holds is in its bytes, the paths of files too.
impl PartialEq for Part {
    fn eq(&self, other: &Part) -> bool {
        (self.kind, &self.mime, &self.bytes) == (other.kind, &other.mime, &other.bytes)
    }
}

impl Eq for Part {}

/// What `cx.copy` puts on the clipboard, and what `cx.paste` gets back:
/// one or several kinds of the same thing, each readable by any app that
/// reads its MIME types.
#[derive(Clone, PartialEq, Eq)]
pub struct ClipboardData {
    parts: Vec<Part>,
    sensitive: bool,
    expires: Option<Duration>,
}

impl ClipboardData {
    /// One kind, written as each of its MIME types.
    fn of(kind: DataKind, bytes: Vec<u8>) -> ClipboardData {
        let bytes: Arc<[u8]> = bytes.into();
        let parts = kind
            .mimes()
            .iter()
            .map(|mime| {
                let bytes = Arc::clone(&bytes);
                Part { kind, mime: (*mime).to_owned(), bytes, files: None }
            })
            .collect();
        ClipboardData { parts, sensitive: false, expires: None }
    }

    /// Plain text.
    #[must_use]
    pub fn text(text: impl Into<String>) -> ClipboardData {
        ClipboardData::of(DataKind::Text, text.into().into_bytes())
    }

    /// Marked-up text as `html`, with `plain`, the same without its
    /// markup, for every app that reads no HTML.
    #[must_use]
    pub fn rich(html: impl Into<String>, plain: impl Into<String>) -> ClipboardData {
        ClipboardData::of(DataKind::Rich, html.into().into_bytes()).and(ClipboardData::text(plain))
    }

    /// Marked-up text as `markdown`, which goes beside the HTML and the
    /// plain text for the programs that write Markdown.
    #[must_use]
    pub fn markdown(markdown: impl Into<String>) -> ClipboardData {
        ClipboardData::of(DataKind::Markdown, markdown.into().into_bytes())
    }

    /// A picture, as the bytes of a PNG file.
    #[must_use]
    pub fn image(png: impl Into<Vec<u8>>) -> ClipboardData {
        ClipboardData::of(DataKind::Image, png.into())
    }

    /// Files: ones the app was given, or its own by [`FileRef::at`].
    #[must_use]
    pub fn files(files: impl IntoIterator<Item = impl Into<FileRef>>) -> ClipboardData {
        let files: Arc<[FileRef]> = files.into_iter().map(Into::into).collect();
        let mut list = Vec::new();
        for file in &*files {
            let path = file.path();
            list.extend_from_slice(b"file://");
            list.extend_from_slice(escaped(path.as_os_str().as_encoded_bytes()).as_bytes());
            // RFC 2483: each URI ends its line with a carriage return and
            // a line feed.
            list.extend_from_slice(b"\r\n");
        }
        let mut data = ClipboardData::of(DataKind::Files, list);
        for part in &mut data.parts {
            part.files = Some(Arc::clone(&files));
        }
        data
    }

    /// Marks files as cut: a program that pastes them moves them, which
    /// `system::clipboard().has(DataKind::Cut)` tells it beforehand.
    #[must_use]
    pub fn cut(self) -> ClipboardData {
        self.and(ClipboardData::mark(DataKind::Cut))
    }

    /// The mark `kind`, which says all by being there.
    pub(crate) fn mark(kind: DataKind) -> ClipboardData {
        ClipboardData::of(kind, b"1".to_vec())
    }

    /// A secret, such as a password a password manager's Copy Password
    /// copies: sensitive, and taken off the clipboard after
    /// [`SECRET_EXPIRY`].
    #[must_use]
    pub fn secret(text: impl Into<String>) -> ClipboardData {
        ClipboardData::text(text).sensitive().expires(SECRET_EXPIRY)
    }

    /// This and the kinds of `other`, copied together: an app that
    /// reads one of them is given that one.
    #[must_use]
    pub fn and(mut self, other: ClipboardData) -> ClipboardData {
        self.sensitive |= other.sensitive;
        self.expires = match (self.expires, other.expires) {
            (Some(one), Some(other)) => Some(one.min(other)),
            (one, other) => one.or(other),
        };
        self.parts.extend(other.parts);
        self
    }

    /// Marks what is copied as sensitive: it is left out of the
    /// clipboard's history and of remote sessions.
    #[must_use]
    pub fn sensitive(mut self) -> ClipboardData {
        self.sensitive = true;
        self
    }

    /// Clears what is copied from the clipboard after `after`, unless
    /// something else was copied since.
    #[must_use]
    pub fn expires(mut self, after: Duration) -> ClipboardData {
        self.expires = Some(after);
        self
    }

    /// Whether it is marked sensitive.
    #[must_use]
    pub fn is_sensitive(&self) -> bool {
        self.sensitive
    }

    /// How long after the copy it is cleared, if it expires.
    #[must_use]
    pub fn expiry(&self) -> Option<Duration> {
        self.expires
    }

    /// The kinds it holds, in the order they were put in.
    #[must_use]
    pub fn kinds(&self) -> Vec<DataKind> {
        let mut kinds = Vec::new();
        for part in &self.parts {
            if !kinds.contains(&part.kind) {
                kinds.push(part.kind);
            }
        }
        kinds
    }

    /// This with only the parts of `kinds`, as a drop serves its target.
    pub(crate) fn only(mut self, kinds: &[DataKind]) -> ClipboardData {
        self.parts.retain(|part| kinds.contains(&part.kind));
        self
    }

    /// Whether it holds the kind `kind`.
    #[must_use]
    pub fn has(&self, kind: DataKind) -> bool {
        self.parts.iter().any(|part| part.kind == kind)
    }

    /// The bytes of the first part of `kind`.
    fn bytes_of(&self, kind: DataKind) -> Option<&[u8]> {
        self.parts.iter().find(|part| part.kind == kind).map(|part| &part.bytes[..])
    }

    /// The text of the first part of `kind`, which is text when it was
    /// made or read as such.
    fn words_of(&self, kind: DataKind) -> Option<&str> {
        std::str::from_utf8(self.bytes_of(kind)?).ok()
    }

    /// The plain text, if it holds some.
    #[must_use]
    pub fn as_text(&self) -> Option<&str> {
        self.words_of(DataKind::Text)
    }

    /// The marked-up text, as HTML, if it holds some.
    #[must_use]
    pub fn as_rich(&self) -> Option<&str> {
        self.words_of(DataKind::Rich)
    }

    /// The marked-up text, as Markdown, if it holds some.
    #[must_use]
    pub fn as_markdown(&self) -> Option<&str> {
        self.words_of(DataKind::Markdown)
    }

    /// The bytes of the PNG, if it holds a picture.
    #[must_use]
    pub fn as_image(&self) -> Option<&[u8]> {
        self.bytes_of(DataKind::Image)
    }

    /// The files, if it holds files: the `file://` ones of its list, in
    /// order. Nothing is read, and one the app cannot see gives
    /// [`FileErrorKind::Denied`](crate::FileErrorKind::Denied) at its first
    /// call.
    #[must_use]
    pub fn as_files(&self) -> Option<Vec<FileRef>> {
        let known = self.parts.iter().find(|part| part.kind == DataKind::Files);
        if let Some(files) = known.and_then(|part| part.files.as_ref()) {
            return Some(files.to_vec());
        }
        let list = self.words_of(DataKind::Files)?;
        let uris = list.lines().filter(|line| !line.starts_with('#'));
        let paths = uris.filter_map(path_of);
        Some(paths.map(FileRef::handed).collect())
    }

    /// What the platform offers: each part as its MIME type.
    pub(crate) fn offer(&self) -> Offer {
        self.offer_through(None, false)
    }

    /// [`ClipboardData::offer`], with files through `service` too if there
    /// is one, by a ticket that is made for each program that reads them.
    /// What is `dragged` can be asked for to be changed as well, which
    /// windowd does as the person has it.
    pub(crate) fn offer_through(&self, service: Option<&Arc<Service>>, dragged: bool) -> Offer {
        let mut contents = Vec::new();
        for part in &self.parts {
            if let (Some(service), Some(files)) = (service, &part.files) {
                let ticket = |mime: &str, change| Content {
                    mime: mime.to_owned(),
                    bytes: ticket_of(service, files, change),
                };
                contents.push(ticket(FILES_KIND, false));
                contents.extend(dragged.then(|| ticket(FILES_TO_CHANGE, true)));
            }
            let bytes = Bytes::Held(Arc::clone(&part.bytes));
            contents.push(Content { mime: part.mime.clone(), bytes });
        }
        Offer { contents, sensitive: self.sensitive }
    }

    /// What a platform's offer holds, in the kinds DukUI knows; the rest
    /// of the offer's types are left out.
    #[cfg(any(test, feature = "testing"))]
    pub(crate) fn from_offer(offer: &Offer) -> ClipboardData {
        let mut parts = Vec::new();
        for content in &offer.contents {
            let kind = DataKind::ALL
                .into_iter()
                .find(|kind| kind.mimes().iter().any(|mime| same_mime(mime, &content.mime)));
            if let Some(kind) = kind {
                let bytes = content.bytes.get();
                parts.push(Part { kind, mime: content.mime.clone(), bytes, files: None });
            }
        }
        ClipboardData { parts, sensitive: offer.sensitive, expires: None }
    }

    /// What `bytes` held in the MIME type `mime` read as, in the kind that
    /// type names: what a paste or a drop from another app gives.
    ///
    /// # Errors
    ///
    /// [`PasteError::NothingFits`] when no kind of DukUI's is read from
    /// `mime`, [`PasteError::TooLarge`] when `bytes` are more than a paste
    /// takes, and [`PasteError::Unreadable`] when text is not UTF-8.
    pub fn from_mime(mime: &str, bytes: Vec<u8>) -> Result<ClipboardData, PasteError> {
        let named = DataKind::ALL
            .into_iter()
            .find(|kind| kind.mimes().iter().any(|known| same_mime(known, mime)));
        let kind = named.ok_or(PasteError::NothingFits)?;
        if u64::try_from(bytes.len()).is_ok_and(|length| length > exchange::READ_MOST) {
            return Err(PasteError::TooLarge);
        }
        ClipboardData::read(kind, mime.to_owned(), bytes)
    }

    /// What a paste read: `bytes` of the kind `kind`, held in the MIME
    /// type `mime`.
    pub(crate) fn read(
        kind: DataKind,
        mime: String,
        bytes: Vec<u8>,
    ) -> Result<ClipboardData, PasteError> {
        if kind.is_text() && std::str::from_utf8(&bytes).is_err() {
            return Err(PasteError::Unreadable);
        }
        let part = Part { kind, mime, bytes: bytes.into(), files: None };
        Ok(ClipboardData { parts: vec![part], sensitive: false, expires: None })
    }
}

/// `offer`, which holds what a program copied, with a ticket of `service`
/// for the files that it names by their paths alone: an app in its sandbox
/// is told of files only by a ticket.
pub(crate) fn with_ticket(offer: Arc<Offer>, service: Option<&Arc<Service>>) -> Arc<Offer> {
    let holds = |mime: &str| offer.contents.iter().find(|content| content.mime == mime);
    let (Some(service), Some(list), None) = (service, holds(URIS), holds(FILES_KIND)) else {
        return offer;
    };
    let list = ClipboardData::from_mime(URIS, list.bytes.get().to_vec());
    let Some(files) = list.ok().and_then(|list| list.as_files()) else { return offer };
    let ticket = ticket_of(service, &files.into(), false);
    let mut contents = vec![Content { mime: FILES_KIND.to_owned(), bytes: ticket }];
    contents.extend(offer.contents.iter().cloned());
    Arc::new(Offer { contents, sensitive: offer.sensitive })
}

/// A ticket for `files`, made by `service` for each program that reads it.
fn ticket_of(service: &Arc<Service>, files: &Arc<[FileRef]>, change: bool) -> Bytes {
    let (service, files) = (Arc::clone(service), Arc::clone(files));
    Bytes::Made(Arc::new(move || {
        let ticket = or_said("files are not handed over", service.ticket(&files, change));
        ticket.map_or_default(String::into_bytes)
    }))
}

/// What it prints leaves out the bytes, which may be a password.
impl fmt::Debug for ClipboardData {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ClipboardData")
            .field("kinds", &self.kinds())
            .field("sensitive", &self.sensitive)
            .field("expires", &self.expires)
            .finish_non_exhaustive()
    }
}

/// Why `cx.paste` gave no data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum PasteError {
    /// The person did not ask: the chain was not begun by the person's
    /// own input, and the command is not the standard Paste.
    NotAsked,
    /// The clipboard holds none of the kinds asked for.
    NothingFits,
    /// The data is larger than a paste takes.
    TooLarge,
    /// The clipboard could not be read, or what it gave is not what its
    /// kind says.
    Unreadable,
}

impl fmt::Display for PasteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            PasteError::NotAsked => "the person did not ask to paste",
            PasteError::NothingFits => "the clipboard holds nothing of the kinds asked for",
            PasteError::TooLarge => "the clipboard's data is larger than a paste takes",
            PasteError::Unreadable => "the clipboard could not be read",
        })
    }
}

impl std::error::Error for PasteError {}

thread_local! {
    /// What the clipboard held when it was last told, as MIME types.
    static HELD: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// The MIME types the clipboard holds.
pub(crate) fn held() -> Vec<String> {
    HELD.with_borrow(Clone::clone)
}

/// Takes the MIME types the platform says the clipboard holds.
pub(crate) fn hold(mimes: Vec<String>) {
    HELD.with_borrow_mut(|held| *held = mimes);
}

/// The kind of the first MIME type of `held` that one of `asked` is read
/// from, in the order of `asked`, with that type as `held` spells it.
pub(crate) fn pick(held: &[String], asked: &[DataKind]) -> Option<(DataKind, String)> {
    asked.iter().find_map(|kind| {
        let mime = kind.read_from().find_map(|mime| held.iter().find(|h| same_mime(h, mime)))?;
        Some((*kind, mime.clone()))
    })
}

/// What the clipboard holds, without its data, as a view or a
/// `command_state` reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Clipboard {
    kinds: Vec<DataKind>,
}

impl Clipboard {
    /// Whether the clipboard holds something of `kind`.
    #[must_use]
    pub fn has(&self, kind: DataKind) -> bool {
        self.kinds.contains(&kind)
    }

    /// The kinds the clipboard holds.
    #[must_use]
    pub fn kinds(&self) -> &[DataKind] {
        &self.kinds
    }

    /// The state of a Paste that reads `kinds`: available when the
    /// clipboard holds one of them, and else unavailable, for DukUI's
    /// reason.
    #[must_use]
    pub fn paste_state(&self, kinds: &[DataKind]) -> CommandState {
        if kinds.iter().any(|kind| self.has(*kind)) {
            CommandState::available()
        } else {
            CommandState::unavailable(Text::message("dukui-clipboard-nothing-to-paste"))
        }
    }
}

/// What the clipboard holds now (`system::clipboard()`).
#[must_use]
pub fn current() -> Clipboard {
    let kinds = HELD.with_borrow(|held| {
        let asked: Vec<DataKind> = DataKind::ALL.to_vec();
        asked.into_iter().filter(|kind| pick(held, &[*kind]).is_some()).collect()
    });
    Clipboard { kinds }
}

crate::recording::kept::own_variants!(PasteError { NotAsked, NothingFits, TooLarge, Unreadable });
