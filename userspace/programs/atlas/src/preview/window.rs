// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The window of a preview, over the window it was asked from. The arrows go
//! through the files that show there, in their order, or through those that
//! were chosen. From a file that was opened by itself, as from the desktop,
//! they go to those of its class in its folder. What a person has done with a
//! file is done by the window it was asked from, as its questions belong
//! there; without one a window of files is opened for it.

use std::cell::Cell;
use std::sync::Arc;

use dukui::clipboard::ClipboardData;
use dukui::icon;
use dukui::image::ImageKind;
use dukui::layout::Size;
use dukui::menu::{self, ContextMenu};
use dukui::prelude::*;
use dukui::task::Sender;
use file_kit::earlier::Was;
use file_kit::kinds::{self, Class};
use file_kit::list::{self, Item};
use file_kit::menus::{Around, Does, Line, shown};
use file_kit::opening::PREVIEW;
use file_kit::order::Column;
use file_kit::paste::{self, on_clipboard};
use file_kit::pictures::framed;
use file_kit::places::{Place, Where};
use file_kit::views::{self, View};
use file_kit::{names, wallpaper};
use file_work::inside::Fact;
use file_work::split;

use super::command::{OnFind, OnSight, PreviewCommand};
use super::find::Find;
use super::pane::OnPreview;
use super::parts::{self, quiet, strong};
use super::peek::{OnPeek, Peek, Peeks, Seen, Subject};
use super::sight::Sight;
use super::stage::{Staged, stage};
use crate::commands::AtlasCommand;
use crate::common::{Common, CommonCommand};
use crate::inside;
use crate::listed::ListId;
use crate::look::{self, sized};
use crate::pictured::Pictured;
use crate::window::Atlas;
use crate::words;

/// How high the foot of the window is at least, with a button in it or with
/// none.
const FOOT: f64 = 46.0;
/// How large the window opens, in points.
const SIZE: (f64, f64) = (728.0, 648.0);
/// How small it can be made.
const LEAST: (f64, f64) = (360.0, 240.0);
/// The longer side of a picture as it is asked for first, in pixels: enough
/// for the window as it opens on a screen with two for each point.
const SIDE: u32 = 2048;
/// How large the icon is of what has no picture, and the picture of a song,
/// in points.
const ICON: f64 = 80.0;
const COVER: f64 = 220.0;
/// How wide the field is to find something in a text, in points.
const FIND: f64 = 220.0;

/// The name of the ground, for the keyboard.
const GROUND: &str = "atlas.preview.ground";
/// The name of the field to find something, for the keyboard.
const FIELD: &str = "atlas.preview.find";

/// The window of files that a preview was asked from.
#[derive(Debug)]
pub struct From {
    /// By what it is told.
    pub tell: Sender<AtlasCommand>,
    /// Where it was then.
    pub place: Where,
    /// How it showed that.
    pub view: View,
    /// The list whose choice goes along with the arrows; none where several
    /// files were chosen, which stay so.
    pub list: Option<ListId>,
    /// Whether it chooses for a program: there is less to be done there.
    pub chooses: bool,
}

/// The window of a preview.
pub struct Preview {
    common: Shared<Common>,
    pictured: Shared<Pictured>,
    from: Option<From>,
    /// The folder that the files were in, for one version of a file.
    past: Option<Was>,
    /// The files, in the order of the arrows, and which of them shows. There
    /// is one at least.
    files: Vec<Arc<Item>>,
    at: usize,
    peek: Peek,
    sight: Sight,
    /// What is looked for in the text, while the field for it shows.
    find: Option<Find>,
    /// What could not be done, until it is read.
    trouble: Option<Text>,
    now: DateTime,
    /// How much room the picture had when it was drawn last: what the
    /// pointer does to it is about that.
    room: Cell<Size>,
}

impl Preview {
    /// A preview of `files`, that at `at` first, for the window `from`, or
    /// for nobody's.
    #[must_use]
    pub fn new(
        common: Shared<Common>,
        from: Option<From>,
        files: Vec<Arc<Item>>,
        at: usize,
    ) -> Preview {
        Preview {
            common,
            pictured: Shared::of_app(),
            from,
            past: None,
            files,
            at,
            peek: Peek::new(SIDE),
            sight: Sight::default(),
            find: None,
            trouble: None,
            now: dukui::system::now(),
            room: Cell::new(Size::new(SIZE.0, SIZE.1)),
        }
    }

    /// The preview of the file `item` as it was in the folder `past`.
    #[must_use]
    pub fn of_version(common: Shared<Common>, item: Arc<Item>, past: Was) -> Preview {
        Preview { past: Some(past), ..Preview::new(common, None, vec![item], 0) }
    }

    /// The window around it, which stays over the one it was asked from.
    #[must_use]
    pub fn window(self) -> Window<Preview> {
        let is_asked = self.from.is_some();
        let window = Window::new(self).size(SIZE.0, SIZE.1).min_size(LEAST.0, LEAST.1);
        if is_asked { window.owned() } else { window }
    }

    /// The file that shows.
    fn item(&self) -> &Arc<Item> {
        &self.files[self.at.min(self.files.len() - 1)]
    }

    fn path_of(&self, item: &Item) -> String {
        match self.from.as_ref().map(|from| &from.place) {
            Some(Where::Folder(folder) | Where::Administrator(folder)) => item.path(folder),
            Some(Where::Earlier(was)) => item.path(was.path()),
            // The rows of any other place, and files that were asked for by
            // their paths, lie in many folders: the key of each is its path.
            _ => item.key.to_string(),
        }
    }

    fn path(&self) -> String {
        self.path_of(self.item())
    }

    /// Where the file is, for its menu.
    fn place(&self) -> Where {
        match &self.from {
            Some(from) => from.place.clone(),
            None => {
                if let Some(was) = &self.past {
                    return Where::Earlier(was.clone());
                }
                let path = self.path();
                Where::Folder(split(&path).map_or("/", |(folder, _)| folder).to_owned())
            }
        }
    }

    /// The place that the folder which shows is, if it is one.
    fn known(&self) -> Option<Place> {
        let item = self.item();
        if item.kind.class() != Class::Folder {
            return None;
        }
        let common = self.common.get();
        match self.place() {
            Where::Trash => None,
            // It is called as it is now.
            Where::Earlier(was) => common.places().place_in(&was.now(), &item.name),
            _ => common.places().place(&self.path()).filter(|place| *place != Place::Home),
        }
    }

    /// What people call what shows: the words of a place, or else its name.
    fn name(&self) -> Text {
        let own = || Text::data(&names::shown(&self.item().name));
        self.known().map_or_else(own, Place::words)
    }

    /// Looks into the file that shows.
    fn look(&mut self, cx: &mut Cx<Preview>) {
        let subject = Subject { path: self.path(), item: Arc::clone(self.item()) };
        let docd = self.common.get().docd().clone();
        self.peek.at(Some(subject), &docd, cx);
    }

    /// Looks for the files that the arrows go to from one that was opened
    /// alone: those of its class in its folder, as that is sorted.
    fn look_beside(&self, cx: &mut Cx<Preview>) {
        if self.from.is_some() || self.past.is_some() || self.files.len() > 1 {
            return;
        }
        let (path, now) = (self.path(), self.now);
        let order = self.common.get().view(&self.place()).order;
        let look = move || {
            let (files, at) = list::beside(&path, order, now)?;
            Some((files.into_iter().map(Arc::new).collect(), at))
        };
        cx.spawn_blocking(look, PreviewCommand::Beside);
    }

    /// Goes to the next file, or to the one before, if there is one.
    fn go(&mut self, on: bool, cx: &mut Cx<Preview>) {
        let to = if on { self.at.checked_add(1) } else { self.at.checked_sub(1) };
        let Some(to) = to.filter(|to| *to < self.files.len()) else { return };
        self.at = to;
        self.sight = Sight::default();
        self.find = None;
        self.trouble = None;
        self.look(cx);
        // The keyboard may have been in the text of the file before.
        cx.focus(GROUND);
        if let Some(From { tell, list: Some(list), .. }) = &self.from {
            let chose = OnPreview::Went(*list, Arc::clone(&self.item().key));
            tell.send(AtlasCommand::Previewed(chose));
        }
    }

    /// Has `does` done with the file, by the window that this was asked
    /// from, and goes out of its way.
    fn hand_on(&self, does: Does, cx: &mut Cx<Preview>) {
        let (item, path) = (Arc::clone(self.item()), self.path());
        match &self.from {
            Some(from) => {
                let what = OnPreview::Does(Box::new(does), item, path);
                from.tell.send(AtlasCommand::Previewed(what));
            }
            None => {
                if let Some(atlas) = Atlas::to_do(does, &[path]) {
                    cx.open_window(atlas.window());
                }
            }
        }
        cx.close_window();
    }

    fn act(&mut self, does: Does, cx: &mut Cx<Preview>) {
        match does {
            Does::Copy => {
                cx.copy(on_clipboard(&[self.path()], false));
                cx.send(&self.common, CommonCommand::Cut(Vec::new()));
            }
            Does::CopyPath => {
                cx.copy(ClipboardData::text(self.path()));
                cx.show_note(paste::path_copied(1));
            }
            Does::Wallpaper => {
                let (path, places) = (self.path(), self.common.get().places().clone());
                cx.spawn_blocking(move || wallpaper::set(&path, &places), PreviewCommand::Papered);
            }
            does => self.hand_on(does, cx),
        }
    }

    /// Why `does` cannot be done with the file.
    fn refusal(&self, does: &Does) -> Option<Text> {
        let common = self.common.get();
        let (place, chosen) = (self.place(), [Arc::clone(self.item())]);
        match place {
            Where::Trash if *does == Does::Open => return Some(t!("atlas-preview-trash")),
            Where::Earlier(_) if *does == Does::Open => return Some(t!("atlas-preview-earlier")),
            // The preview is what opens it.
            _ if *does == Does::Open && common.openers().are_previewed(self.item().kind) => {
                return Some(t!("atlas-preview-no-app"));
            }
            _ => {}
        }
        let view = self.view_of(&place);
        Around { chosen: &chosen, ..Around::new(common.places(), &place, &view) }.refusal(does)
    }

    fn view_of(&self, place: &Where) -> View {
        let common = self.common.get();
        let first = || views::first(place, common.files(), common.places());
        self.from.as_ref().map_or_else(first, |from| from.view.clone())
    }

    /// The lines that `make` makes of what is around the file, as a menu.
    fn lines(&self, make: impl Fn(&Around<'_>) -> file_kit::menus::Menu) -> file_kit::menus::Menu {
        let common = self.common.get();
        let (place, chosen) = (self.place(), [Arc::clone(self.item())]);
        let view = self.view_of(&place);
        let mut openers = common.openers().of_all([self.item().kind]);
        // This is the window that one opens.
        openers.retain(|app| app.launcher != PREVIEW);
        let around = Around {
            chosen: &chosen,
            openers: &openers,
            ..Around::new(common.places(), &place, &view)
        };
        let menu = make(&around);
        let chooses = self.from.as_ref().is_some_and(|from| from.chooses);
        if chooses { menu.for_chooser() } else { menu }
    }

    /// The menu of what shows.
    fn menu(&self) -> ContextMenu<PreviewCommand> {
        let is_elsewhere = !matches!(
            self.from.as_ref().map(|from| &from.place),
            Some(Where::Folder(_) | Where::Administrator(_) | Where::Trash | Where::Earlier(_))
        );
        let lines = self.lines(|around| around.previewed(is_elsewhere));
        let is_picture = self.staged().is_some();
        let is_still = self.peek.picture().is_some();
        ContextMenu::untitled(|entries| {
            shown::put(&lines.parts, &|line| PreviewCommand::Line(Box::new(line.clone())), entries);
            if is_still {
                entries.push(menu::item(PreviewCommand::CopyPicture));
            }
            if is_picture {
                entries.push(menu::separator());
                for command in PreviewCommand::ways_to_see() {
                    entries.push(menu::item(command));
                }
            }
        })
    }

    /// The menu of "Open with".
    fn apps(&self) -> ContextMenu<PreviewCommand> {
        #[expect(
            clippy::redundant_closure_for_method_calls,
            reason = "the method itself holds for one lifetime of what is around, not for each"
        )]
        let lines = self.lines(|around| around.openers_menu());
        ContextMenu::untitled(|entries| {
            shown::put(&lines.parts, &|line| PreviewCommand::Line(Box::new(line.clone())), entries);
        })
    }

    /// The picture that takes the whole window, if the file has one: its
    /// own, or the small one until that is there.
    fn staged(&self) -> Option<Staged> {
        let class = self.item().kind.class();
        if matches!(class, Class::Song | Class::Folder) {
            return None;
        }
        let pictured = self.pictured.get();
        let path = self.path();
        let picture = match self.peek.seen() {
            Seen::Reading => pictured.get(&path)?,
            Seen::Inside(inside) if inside.text.is_none() && inside.holds.is_none() => {
                self.peek.picture()?
            }
            _ => return None,
        };
        let facts = self.peek.inside().map(|inside| &inside.facts);
        let facts = facts.or_else(|| Some(&pictured.about(&path)?.facts));
        let size = facts.into_iter().flatten().find_map(|fact| match fact {
            Fact::Size { width, height } => Some((f64::from(*width), f64::from(*height))),
            _ => None,
        });
        let own = (f64::from(picture.width()), f64::from(picture.height()));
        let (width, height) = size.unwrap_or(own);
        let full = Size::new(width, height);
        Some(Staged { picture: picture.clone(), full, sight: self.sight })
    }

    /// Looks at the picture in another way.
    fn see(&mut self, see: OnSight, cx: &mut Cx<Preview>) {
        let Some(Staged { full, picture, .. }) = self.staged() else { return };
        let (sight, room) = (self.sight, self.room.get());
        self.sight = match see {
            OnSight::Zoom(factor, at) => sight.zoomed(factor, at, full, room),
            OnSight::Move(by) => sight.moved(by, full, room),
            OnSight::Toggle(at) => sight.toggled(at, full, room),
            OnSight::Full => sight.full(None, full, room),
            OnSight::Whole => sight.whole(),
            OnSight::Turn(right) => sight.turned_by(if right { 1 } else { -1 }),
        };
        let has_all = f64::from(picture.width()) >= full.width;
        if self.sight.is_large() && !has_all && self.peek.inside().is_some() {
            let docd = self.common.get().docd().clone();
            self.peek.sharpen(&docd, cx);
        }
    }

    fn in_find(&mut self, said: OnFind, cx: &mut Cx<Preview>) {
        let Some(text) = self.peek.inside().and_then(|inside| inside.text.as_ref()) else { return };
        match said {
            OnFind::Typed(typed) => {
                self.find.get_or_insert_default().look_for(typed, &text.text);
            }
            // The keys for the next place open the field first.
            OnFind::Go(on) if self.find.is_some() => {
                self.find.get_or_insert_default().go(on);
            }
            OnFind::Open | OnFind::Go(_) => {
                self.find.get_or_insert_default();
                cx.focus(FIELD);
            }
        }
    }

    /// What the window shows of the file.
    fn shown(&self) -> Element<PreviewCommand> {
        let ground = responsive(|preview: &Preview, room: dukui::Room| {
            preview.room.set(room.size());
            stage(preview.staged(), preview.said()).id(GROUND).initial_focus()
        });
        let over = if self.staged().is_some() { None } else { self.over() };
        stack![ground, over].width(Length::Fill).context_menu(Self::menu)
    }

    /// What a reader says of the file.
    fn said(&self) -> Text {
        let common = self.common.get();
        let is_served = common.household().serves(self.item().inode(), || self.path());
        names::read_out(self.item(), is_served, self.now, common.units())
    }

    /// What stands on the ground where the file is no picture.
    fn over(&self) -> Option<Element<PreviewCommand>> {
        let front = self.find.as_ref().and_then(Find::chosen);
        let units = self.common.get().units();
        let text = parts::text_of::<Preview>(&self.peek, self.name(), front);
        let holds = || parts::holds::<Preview>(&self.peek, self.name(), self.now, units);
        if let Some(whole) = text.or_else(holds) {
            return Some(whole.width(Length::Fill).height(Length::Fill));
        }
        Some(stack![self.card()?.center()].width(Length::Fill).height(Length::Fill))
    }

    /// The icon of the file with what is known of it beside it.
    fn card(&self) -> Option<Element<PreviewCommand>> {
        let item = self.item();
        let units = self.common.get().units();
        let mut lines: Vec<Text> = Vec::new();
        let mut facts = Vec::new();
        match self.peek.seen() {
            // Most are there at once: a word would only flash by.
            Seen::Reading => return None,
            Seen::Folder { .. } => lines = parts::of_folder(&self.peek, self.now, units),
            Seen::Inside(inside) => {
                lines.push(self.kind());
                facts.extend(inside::pairs(&inside.facts, self.now.date()));
            }
            Seen::Nothing(why) => {
                lines.extend([self.kind(), parts::why(*why, item.kind.class())]);
            }
        }
        let picture = match self.peek.picture() {
            Some(cover) => framed(cover, COVER),
            None => {
                let icon = self.known().map_or_else(|| kinds::icon(item), Place::icon);
                sized(icon::decorative(icon), ICON)
            }
        };
        let lines = lines.into_iter().map(quiet).enumerate().map(|(at, line)| line.key(at));
        let about = col![
            strong(self.name()),
            col(lines).spacing(Space::Tight),
            (!facts.is_empty()).then(|| parts::facts(facts)),
        ];
        let card = row![picture, about.spacing(Space::Tight).shrink_priority(1)];
        Some(card.spacing(14.0).align(Align::Center).padding(16.0))
    }

    /// "Shell script, 1 KB".
    fn kind(&self) -> Text {
        let (item, common) = (self.item(), self.common.get());
        let kind = words::kind(item, &common);
        match words::cell(item, Column::Size, &common, self.now) {
            Some(size) if !item.is_folder() => t!("atlas-tip-size", what = kind, size = size),
            _ => kind,
        }
    }

    /// The line at the foot: which file it is of how many, or what is looked
    /// for, and the apps that open it.
    fn foot(&self) -> Element<PreviewCommand> {
        let start = match &self.find {
            Some(find) => find_row(find),
            None => text(self.line()).caption().single_line().into_element(),
        };
        let is_away = matches!(self.place(), Where::Trash | Where::Earlier(_));
        let can_open = !self.item().is_folder() && !is_away;
        let chooses = self.from.as_ref().is_some_and(|from| from.chooses);
        let ways = if can_open && !chooses { self.ways_out() } else { Vec::new() };
        let line = row![start.width(Length::Fill).shrink_priority(1), row(ways)];
        look::foot(line.align(Align::Center).spacing(Space::Unrelated).min_height(FOOT))
    }

    /// The buttons at the foot: what unpacks an archive, or else the apps that
    /// open the file.
    fn ways_out(&self) -> Vec<Element<PreviewCommand>> {
        #[expect(
            clippy::redundant_closure_for_method_calls,
            reason = "the method itself holds for one lifetime of what is around, not for each"
        )]
        let unpacks = self.lines(|around| around.unpacking_menu());
        let mut ways: Vec<_> = unpacks.lines().cloned().collect();
        // The usual way is the last one, where the button of a sheet is.
        ways.reverse();
        let is_usual = |line: &Line| line.does == Does::ExtractHere;
        let ways = ways.into_iter().map(|line| {
            let (words, is_usual) = (line.words.clone(), is_usual(&line));
            let way = button(PreviewCommand::Line(Box::new(line))).content(text(words));
            if is_usual { way.primary().into_element() } else { way.into_element() }
        });
        let ways: Vec<_> = ways.enumerate().map(|(at, way)| way.key(at)).collect();
        if ways.is_empty() {
            return vec![menu_button(t!("atlas-preview-open-with"), Self::apps).key("apps")];
        }
        ways
    }

    /// "3 of 48 · Space closes", or what the file is where it is alone.
    fn line(&self) -> Text {
        let of = self.files.len();
        let units = self.common.get().units();
        let holds = self.peek.inside().and_then(|inside| inside.holds);
        if let Some(holds) = holds {
            let bytes = self.item().size().unwrap_or(0);
            return parts::packed(holds, bytes, units);
        }
        if of == 1 {
            return self.kind();
        }
        let place = t!("atlas-preview-place", at = self.at + 1, of = of);
        match &self.from {
            Some(_) => t!("atlas-preview-closes", place = place),
            None => place,
        }
    }
}

impl Peeks for Preview {
    fn peek(&self) -> &Peek {
        &self.peek
    }

    fn peeked(said: OnPeek) -> PreviewCommand {
        PreviewCommand::Peek(said)
    }
}

/// The field of what is looked for in a text, and which place of how many is
/// shown.
fn find_row(find: &Find) -> Element<PreviewCommand> {
    let field = search_field(find.typed(), |typed| PreviewCommand::Find(OnFind::Typed(typed)))
        .on_submit(PreviewCommand::Find(OnFind::Go(true)))
        .width(Length::Fixed(FIND))
        .id(FIELD);
    let (at, of) = find.count();
    let count = match (find.typed().is_empty(), of) {
        (true, _) => words::none(),
        (false, 0) => t!("atlas-preview-find-none"),
        _ => t!("atlas-preview-place", at = at, of = of),
    };
    let go = |on| button(PreviewCommand::Find(OnFind::Go(on))).icon_only();
    row![field, go(false), go(true), text(count).caption().single_line()]
        .spacing(Space::Related)
        .align(Align::Center)
}

impl Component for Preview {
    type Command = PreviewCommand;

    fn view(&self) -> Element<PreviewCommand> {
        let trouble = self
            .trouble
            .clone()
            .map(|why| info_bar(InfoKind::Error, why).command(PreviewCommand::Read).into_element());
        let window = col![trouble, self.shown().height(Length::Fill), self.foot()]
            .spacing(0.0)
            .window_title(self.name());
        let picture = self.staged().is_some().then(PreviewCommand::keyed_for_picture);
        let has_text = self.peek.inside().is_some_and(|inside| inside.text.is_some());
        let of_text = has_text.then(PreviewCommand::keyed_for_text);
        PreviewCommand::keyed()
            .chain(picture.into_iter().flatten())
            .chain(of_text.into_iter().flatten())
            .fold(window, |window, command| window.offer(command))
    }

    fn start(&self, cx: &mut Cx<Preview>) {
        cx.run_next(PreviewCommand::Shared);
        self.look_beside(cx);
    }

    fn run(&mut self, command: PreviewCommand, cx: &mut Cx<Preview>) {
        match command {
            PreviewCommand::Peek(said) => self.peek.hear(said),
            PreviewCommand::Key(does) => self.act(does, cx),
            PreviewCommand::Line(line) => self.act(line.does, cx),
            PreviewCommand::Close => cx.close_window(),
            PreviewCommand::Leave => match self.find.take() {
                Some(_) => cx.focus(GROUND),
                None => cx.close_window(),
            },
            PreviewCommand::Go(on) => self.go(on, cx),
            PreviewCommand::See(see) => self.see(see, cx),
            PreviewCommand::CopyPicture => {
                if let Some(picture) = self.peek.picture().cloned() {
                    cx.spawn_blocking(
                        move || picture.encode(ImageKind::Png).ok(),
                        |png| PreviewCommand::Written(Carried::new(png)),
                    )
                    .replacing("copy-picture");
                }
            }
            PreviewCommand::Written(png) => {
                if let Some(png) = png.into_inner() {
                    cx.copy(ClipboardData::image(png));
                    cx.show_note(t!("atlas-preview-copied"));
                }
            }
            PreviewCommand::Find(said) => self.in_find(said, cx),
            PreviewCommand::Papered(Ok(())) => {
                cx.show_note(t!("atlas-papered"));
            }
            PreviewCommand::Papered(Err(why)) => self.trouble = Some(why),
            PreviewCommand::Read => self.trouble = None,
            PreviewCommand::Beside(Some((files, at))) => (self.files, self.at) = (files, at),
            PreviewCommand::Beside(None) => {}
            PreviewCommand::Shared => self.look(cx),
        }
    }

    fn command_state(&self, command: &PreviewCommand) -> CommandState {
        let refusal = match command {
            PreviewCommand::Key(does) => self.refusal(does),
            PreviewCommand::Line(line) => line.refusal.clone(),
            PreviewCommand::Go(false) if self.at == 0 => Some(t!("atlas-preview-first")),
            PreviewCommand::Go(true) if self.at + 1 >= self.files.len() => {
                Some(t!("atlas-preview-last"))
            }
            _ => None,
        };
        refusal.map_or_else(CommandState::available, CommandState::unavailable)
    }

    fn subscriptions(&self) -> Subscriptions<PreviewCommand> {
        subscriptions![self.peek.waits::<Preview>()]
    }
}
