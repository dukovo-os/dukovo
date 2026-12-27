// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What each command does, and which can be done now.

use std::path::{Path, PathBuf};
use std::process::ExitStatus;
use std::time::Instant;

use dukui::clipboard::ClipboardData;
use dukui::prelude::*;
use dukui_host::Input;
use dukui_host::wire::Wants;
use dukui_platform::PointerKind;
use dukui_platform::clipboard::{Content, Offer};

use super::command::PreviewCommand;
use super::editor::{self, Spot};
use super::past::{self, Past, WasCommand};
use super::stage::{self, Fitted, Stage};
use super::viewing::{View, ViewingCommand};
use super::with::WithCommand;
use super::{Window, files, none, panel};
use crate::session::scene::{Errand, Scene};
use crate::session::screen::{Runs, Starts};
use crate::session::{Event, Failed, Opened};

/// The page about previews.
const ABOUT_PREVIEWS: &str = "https://developer.dukovo.org/previews";

/// The zoom at which the picture is as large as the app is on the screen, in
/// percent.
const REAL_SIZE: u32 = 100;

/// How large the window with the app as it was is, where the app says no
/// size.
const PAST_SIZE: Size = Size { width: 760.0, height: 480.0 };

impl<S: Starts + 'static> Window<S> {
    pub(super) fn does(&mut self, command: PreviewCommand, cx: &mut Cx<Self>) {
        use PreviewCommand as Does;
        match command {
            Does::Heard(event) => self.heard(event.into_inner(), cx),
            Does::Presented => self.session.presented(),
            Does::Input(input) => self.input(input.into_inner(), cx),
            Does::LeavePicture => cx.focus("previews"),
            Does::Staged(width, height, pixels) => {
                self.staged(Size::new(width, height), pixels);
            }
            Does::TimeIsUp => {
                self.session.time();
                self.after(cx);
            }
            Does::WithChanged => self.show_with(cx),
            Does::WasChanged => {
                if let Some(room) = self.was.get().room() {
                    self.session.past_has_room(room);
                }
            }
            Does::ViewingChanged => {
                let view = self.viewing.get().view;
                self.session.show_grid(view == View::All);
                self.session.show_golden(view == View::Differences);
                self.session.input(Input::Read(view == View::Reader));
            }
            Does::Larger | Does::Smaller | Does::RealSize => self.zoom(&command),
            Does::SetSearch(search) => {
                self.listing.look_for(search, self.session.previews().unwrap_or_default());
            }
            Does::Select(change) => {
                if let Some(test) = change.keys().first().cloned() {
                    self.choose(test, cx);
                }
            }
            Does::Choose(test) => self.choose(test, cx),
            Does::ShowPanel(shows) => self.shows_panel = shows,
            Does::ShowPrinted => self.shows_printed = true,
            Does::HidePrinted => self.shows_printed = false,
            Does::Follow(follows) => self.session.follow(follows),
            Does::StartAgain => self.session.begin_anew(),
            Does::Allow => self.session.answer(true, false),
            Does::AllowOnce => self.session.answer(true, true),
            Does::Refuse => self.session.answer(false, false),
            Does::PressNotice(id) => self.session.press(&id, None),
            Does::PressNoticeButton(id, button) => self.session.press(&id, Some(button as usize)),
            Does::Done(done) => _ = cx.show_note(done.unwrap_or_else(|reason| reason)),
            Does::TestWritten(words, spot) => cx.show_note(words).command(Does::ShowCode(spot)),
            Does::SelectVariant(change) => self.variants.select(change),
            Does::OnlyThisTheme(only) => {
                self.variants.show_one_theme(only, self.session.grid().cells());
            }
            Does::OpenVariant(variant) => {
                cx.send(&self.with, WithCommand::Variant(variant));
                cx.send(&self.viewing, ViewingCommand::View(View::One));
            }
            Does::SelectDifference(change) => self.differing.select(change),
            Does::Take(name) => self.settle(&[name], true),
            Does::Leave(name) => self.settle(&[name], false),
            Does::TakeChosen | Does::LeaveChosen => {
                if let Some(name) = self.chosen_difference().map(|one| one.name.clone()) {
                    self.settle(&[name], command == Does::TakeChosen);
                }
            }
            Does::PointAt(x, y) => self.pointed = Some((x, y)),
            Does::LookAtElement => self.wants_element(Wants::Inspector),
            Does::ShowElementCode => self.wants_element(Wants::Code),
            Does::CopyElementPath => self.wants_element(Wants::Path),
            Does::PlayGame(_)
            | Does::NextFrame
            | Does::FrameBefore
            | Does::ShowFrame(_)
            | Does::PaceGame(_)
            | Does::BeginGame
            | Does::LeftGame => self.does_with_game(&command, cx),
            Does::TakeAllOfPreview => self.settle(&self.names_of_preview(), true),
            Does::TakeAll => self.settle(&self.names(), true),
            other => self.outside(other, cx),
        }
    }

    /// What reaches out of the window: files, the clipboard, other programs.
    fn outside(&mut self, command: PreviewCommand, cx: &mut Cx<Self>) {
        use PreviewCommand as Does;
        match command {
            Does::OpenAnother => {
                let request = FolderRequest::new().title(t!("files-open-title"));
                cx.choose_folder(request, Does::OpenFolder);
            }
            Does::OpenFolder(Some(folder)) => self.open_folder(&folder, cx),
            Does::SavePicture => self.save_picture(cx),
            Does::SaveInto(Some(file)) => self.save_into(file, cx),
            Does::SavePictures | Does::SaveAllPictures => {
                let chosen = command == Does::SavePictures;
                let request = FolderRequest::new().title(t!("files-save-all-title"));
                cx.choose_folder(request, move |folder| Does::SaveAllInto(folder, chosen));
            }
            Does::SaveAllInto(Some(folder), chosen) => self.save_all_into(folder, chosen, cx),
            Does::CopyPicture => self.copy_picture(cx),
            Does::PutPicture(bytes) => {
                cx.copy(ClipboardData::image(bytes.into_inner().to_vec()));
                cx.show_note(t!("files-copied"));
            }
            Does::OpenInEditor => {
                if let Some(spot) = self.spot() {
                    self.edit(&spot, cx);
                }
            }
            Does::ShowCode(spot) => self.edit(&spot, cx),
            Does::OpenLine(place) => {
                let made = self.lines.get(place).and_then(|line| line.made.as_ref());
                if let Some((file, line)) = made {
                    let spot = Spot::new(&self.whole_path(file.as_ref()), *line, 1);
                    self.edit(&spot, cx);
                }
            }
            Does::CopyName => {
                if let Some(found) = self.found() {
                    cx.copy(ClipboardData::text(found.listed.name.clone()));
                }
            }
            Does::CopyExample => cx.copy(ClipboardData::text(none::EXAMPLE)),
            Does::ReadMore => open_link(ABOUT_PREVIEWS, cx),
            _ => {}
        }
    }

    /// Opens `spot` in the person's editor, or says why not.
    fn edit(&self, spot: &Spot, cx: &mut Cx<Self>) {
        let post = self.session.post();
        let failed = move |name, ended: ExitStatus| {
            let how = ended.to_string();
            post.put(Event::Failed(Failed { what: Opened::Editor, name, how }));
        };
        if let Err(reason) = editor::open(spot, failed) {
            cx.show_note(reason);
        }
    }

    fn heard(&mut self, event: Event, cx: &mut Cx<Self>) {
        if matches!(event, Event::Ends) {
            cx.close_window();
            return;
        }
        if let Event::Failed(failed) = &event {
            cx.show_note(files::failed_words(failed));
            return;
        }
        let lists = matches!(event, Event::Listed(..));
        let compares = matches!(event, Event::Golden(..));
        match self.session.hear(event) {
            Some(Errand::Copy(offer)) => {
                if let Some(data) = copied(offer) {
                    cx.copy(data);
                }
            }
            Some(Errand::Open(address)) => open_link(&address, cx),
            Some(Errand::Test { file, step }) => self.write_test(file, step, cx),
            Some(Errand::Edit { file, line, column }) => {
                self.edit(&Spot::new(&self.whole_path(&file), line, column), cx);
            }
            Some(Errand::CopyPath(path)) => cx.copy(ClipboardData::text(path)),
            Some(Errand::NoElement) => _ = cx.show_note(t!("preview-no-element")),
            None => {}
        }
        if lists {
            self.listing.place(self.session.previews().unwrap_or_default());
            if let Some(found) = self.session.chosen() {
                self.chosen.select(found.listed.test.clone());
            }
            self.languages = panel::languages(files::languages_of(&self.session.project().folder));
        }
        if compares {
            self.differing.follow(self.session.golden().seen());
        }
        self.after(cx);
    }

    /// Follows what the session has after something was heard or done.
    fn after(&mut self, cx: &mut Cx<Self>) {
        self.fit();
        self.after_game();
        self.follow_past(cx);
        self.variants.follow(self.session.grid().cells());
        let is_read = self.viewing.get().view == View::Reader;
        let scene = self.session.screen().scene().filter(|_| is_read);
        self.lines = scene.map_or_else(Vec::new, Scene::lines);
        let wakes = self.session.wakes_at();
        if wakes != self.waits.map(|(instant, _)| instant) {
            self.waits = wakes.map(|instant| {
                let left = instant.saturating_duration_since(Instant::now());
                (instant, cx.now().plus(left))
            });
        }
    }

    /// Has the window of the copy show the app as it was, as the session
    /// has it: there is one only while a copy shows.
    fn follow_past(&mut self, cx: &mut Cx<Self>) {
        let past = self.session.screen().past();
        if self.past.changes == past.changes() {
            return;
        }
        self.past.changes = past.changes();
        let shown = past.shown();
        let size = shown.as_ref().and_then(|copy| copy.scene.size);
        let is_shown = shown.is_some();
        let shown = shown.map(|copy| past::Shown::of(&copy));
        cx.send(&self.was, WasCommand::Shows(Carried::new(shown)));
        let window = self.past.window.take_if(|(_, open)| open.strong_count() > 0);
        self.past.window = match window {
            Some(window) if is_shown => Some(window),
            Some((id, _)) => {
                cx.close_window_id(id);
                None
            }
            None if is_shown => {
                let size = size.map(|size| Size::new(size.width.into(), size.height.into()));
                let (window, open) = Past::window(&self.was, size.unwrap_or(PAST_SIZE));
                Some((cx.open_window(window), open))
            }
            None => None,
        };
    }

    fn choose(&mut self, test: String, cx: &mut Cx<Self>) {
        self.session.choose(&test);
        if self.chosen.only() != Some(&test) {
            self.chosen.select(test.clone());
            cx.reveal("previews", test);
        }
        self.after(cx);
    }

    fn settle(&mut self, names: &[String], takes: bool) {
        self.session.settle(names, takes);
        self.differing.follow(self.session.golden().seen());
    }

    /// Asks the app for what it `wants` of the element that the person
    /// pointed at last, or else of the one with the focus.
    fn wants_element(&self, wants: Wants) {
        self.session.element(self.pointed, wants);
    }

    fn input(&mut self, input: Input, cx: &mut Cx<Self>) {
        match input {
            Input::Focus(is_inside) => {
                self.is_inside = is_inside;
                if !is_inside && self.game().is_some() {
                    // The press may be one that holds the game, which is then
                    // not to hear that it lost the keyboard.
                    cx.run_next(PreviewCommand::LeftGame);
                    return;
                }
            }
            // The person goes on in the app, and looks at something else.
            Input::Key(_) | Input::Pointer { kind: PointerKind::Button { .. }, .. } => {
                self.pointed = None;
            }
            _ => {}
        }
        self.session.input(input);
    }

    fn staged(&mut self, size: Size, pixels: f64) {
        // The person's own text size makes all of the window larger, and
        // the app in it is shown as it is told to be.
        let points = dukui::system::accessibility().text_size();
        self.stage = Some(Stage { size, pixels, points });
        self.fit();
    }

    fn show_with(&mut self, cx: &mut Cx<Self>) {
        let scale = self.stage.map_or(100, |stage| stage.scale());
        let shown = self.with.get().shown(scale, cx.today());
        self.session.show_with(shown);
        self.fit();
    }

    /// How large the picture is made and drawn, once there is room for it.
    pub(super) fn fitted(&self) -> Option<Fitted> {
        let stage = self.stage?;
        let scale = self.with.get().scale.unwrap_or_else(|| stage.scale());
        Some(stage.fit(self.size(), self.zoom, f64::from(scale) / 100.0))
    }

    /// Tells the program how much room it has, when that is another than it
    /// was told.
    fn fit(&mut self) {
        let Some(Fitted { room, .. }) = self.fitted() else { return };
        if self.room != Some(room) {
            self.room = Some(room);
            self.session.input(Input::Room(room));
        }
    }

    fn zoom(&mut self, how: &PreviewCommand) {
        self.zoom = self.zoomed(how);
        self.fit();
    }

    /// The zoom after `how`. It is none once all of the picture shows, below
    /// which it does not go.
    fn zoomed(&self, how: &PreviewCommand) -> Option<u32> {
        if matches!(how, PreviewCommand::RealSize) {
            return Some(REAL_SIZE);
        }
        let now = self.fitted().map_or(REAL_SIZE, |fitted| fitted.zoom);
        let next = stage::step(now, matches!(how, PreviewCommand::Larger))?;
        let whole = self.stage.map(|stage| stage.fit(self.size(), None, 1.0).zoom);
        (next > whole.unwrap_or(REAL_SIZE)).then_some(next)
    }

    /// Where the code of what is chosen is.
    fn spot(&self) -> Option<Spot> {
        let builds = self.session.builds();
        let wrong = builds.wrong.iter().find_map(|problem| Some((problem.file.clone()?, problem)));
        if let Some((file, problem)) = wrong {
            return Some(Spot::new(&file, problem.line, problem.column));
        }
        let listed = &self.found()?.listed;
        Some(Spot::new(&self.whole_path(&listed.file), listed.line, 1))
    }

    /// The whole path of `file`, which the compiler names from the
    /// workspace of the app on.
    pub(super) fn whole_path(&self, file: &Path) -> PathBuf {
        self.session.project().package.workspace.join(file)
    }

    /// Whether `command` can be done now, and why not.
    pub(super) fn state_of(&self, command: &PreviewCommand) -> CommandState {
        use PreviewCommand as Does;
        let needs = |there: bool, reason: Text| {
            if there { CommandState::available() } else { CommandState::unavailable(reason) }
        };
        let has_preview = self.found().is_some();
        let has_previews = self.session.previews().is_some_and(|found| !found.is_empty());
        match command {
            Does::SavePicture | Does::CopyPicture => {
                needs(self.has_picture(), t!("preview-has-no-picture"))
            }
            Does::SaveAllPictures => needs(has_previews, t!("preview-has-none")),
            Does::SavePictures | Does::CopyName => needs(has_preview, t!("preview-has-none")),
            Does::OpenInEditor => needs(self.spot().is_some(), t!("preview-has-none")),
            Does::ShowPrinted
            | Does::StartAgain
            | Does::LookAtElement
            | Does::ShowElementCode
            | Does::CopyElementPath => {
                needs(self.session.screen().number().is_some(), t!("preview-not-started"))
            }
            Does::PlayGame(_)
            | Does::NextFrame
            | Does::FrameBefore
            | Does::ShowFrame(_)
            | Does::PaceGame(_)
            | Does::BeginGame => self.state_with_game(command),
            Does::Larger => {
                let now = self.fitted().map_or(REAL_SIZE, |fitted| fitted.zoom);
                needs(stage::step(now, true).is_some(), t!("preview-is-largest"))
            }
            Does::Smaller => needs(self.zoom.is_some(), t!("preview-shows-whole")),
            Does::RealSize => {
                let now = self.fitted().map(|fitted| fitted.zoom);
                needs(now != Some(REAL_SIZE), t!("preview-is-real-size"))
            }
            // The pictures that show are gone, and others come.
            Does::Take(_)
            | Does::Leave(_)
            | Does::TakeChosen
            | Does::LeaveChosen
            | Does::TakeAll
            | Does::TakeAllOfPreview
                if self.session.golden().is_looking() =>
            {
                CommandState::unavailable(t!("preview-compares"))
            }
            Does::TakeChosen | Does::LeaveChosen | Does::TakeAll | Does::TakeAllOfPreview => {
                needs(!self.names().is_empty(), t!("differences-none"))
            }
            Does::Choose(test) if self.found_by(test).is_none() => {
                CommandState::gone(t!("preview-is-gone"))
            }
            _ => CommandState::available(),
        }
    }

    /// Whether there is a picture to save or copy.
    fn has_picture(&self) -> bool {
        match self.viewing.get().view {
            View::One | View::Reader => {
                self.session.screen().scene().is_some_and(|scene| !scene.picture.is_empty())
            }
            View::All => self.chosen_cell().is_some_and(|cell| cell.picture.is_some()),
            View::Differences => self.chosen_difference().is_some(),
        }
    }

    /// The size the app's window asks for.
    fn size(&self) -> Option<Size> {
        let size = self.session.screen().scene()?.size?;
        Some(Size::new(size.width.into(), size.height.into()))
    }

    /// What the app printed, once the person asks for it.
    pub(super) fn printed(&self) -> Option<Dialog<PreviewCommand>> {
        let lines = self.shows_printed.then(|| self.session.screen().runs().map(Runs::printed))?;
        let lines = lines.unwrap_or_default();
        let shown = if lines.is_empty() {
            text(t!("preview-printed-nothing")).into_element()
        } else {
            text(Text::data(&lines.join("\n"))).mono().keep_direction()
        };
        let content = col![
            text(t!("preview-printed-title")).heading(),
            scroll(shown).both().height(Length::Fixed(280.0)).width(Length::Fixed(520.0)),
        ];
        let shown = dialog(content.spacing(Space::Unrelated));
        Some(shown.button(PreviewCommand::HidePrinted).on_cancel(PreviewCommand::HidePrinted))
    }
}

/// What the app copied, in the kinds that can be put on the clipboard.
fn copied(offer: Offer) -> Option<ClipboardData> {
    let of = |one: Content| ClipboardData::from_mime(&one.mime, one.bytes.get().to_vec()).ok();
    let data = offer.contents.into_iter().filter_map(of).reduce(ClipboardData::and)?;
    Some(if offer.sensitive { data.sensitive() } else { data })
}

/// Opens `address` in the person's browser, if it is one of the web.
fn open_link<S: Starts + 'static>(address: &str, cx: &mut Cx<Window<S>>) {
    if let Ok(url) = Url::parse(address) {
        cx.open_url(&url);
    }
}
