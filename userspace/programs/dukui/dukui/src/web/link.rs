// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a page's model, its view, the loop that draws it and the engine
//! have between them, each on a thread of its own.
//!
//! What the app asks goes out from whichever thread asks. What the engine
//! tells comes in on the thread that reads its connection ([`Ear`]): pictures
//! stay here for the loop, which is woken, and the rest waits in order for
//! the model, which takes it in one command however much has come.

use std::collections::{HashSet, VecDeque};
use std::fmt;
use std::fs::File;
use std::mem;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, Waker};
use std::time::{Duration, Instant};

use dukui_actions_protocol::Arguments;
use dukui_render::image::Image;
use futures_core::Stream;
use reading::tree::Update;
use serde_json::Value;
use window_protocols::accessibility::UPDATE_MOST;
use window_protocols::web::messages::{Ask, Ears, Source, Told};
use window_protocols::web::{JSON_MOST, OFFER_MOST, Reply, STRING_MOST};

use super::dragging::{self, Over};
use super::engine::{self, Line};
use super::files;
use super::menu::On;
use super::painting::Turn;
use super::picture::Pictures;
use super::view::Navigation;
use crate::Url;
use crate::clipboard::{ClipboardData, DataKind};
use crate::game::link::Link as GameLink;
use crate::layout::Point;
use crate::log;

/// The most requests that wait for a page that is still being opened. The
/// engine can take seconds to start, and a person doesn't wait that long to
/// move the pointer.
const MOST_WAITING: usize = 512;

/// The longest that what the person does waits for what goes before it, as
/// what they paste is read from a program that may hang.
const LONGEST_HOLD: Duration = Duration::from_secs(2);

/// The most that waits for the model. One that takes nothing any more has
/// ended, or its app hangs, and a page must not fill its memory.
const MOST_NEWS: usize = 4096;

/// The most calls that a page makes over the bridge in a second.
const CALLS_A_SECOND: u32 = 20;

/// The most updates of a page's tree that wait for the view, some seconds of
/// them.
const MOST_UPDATES: usize = 64;

/// A page's place between the threads.
pub(crate) struct Link {
    calls: Mutex<Calls>,
    /// What the page's context menu is on.
    menu: Mutex<On>,
    /// The forms of what the page copies or has dragged, until it says that
    /// these are all.
    copied: Mutex<Option<ClipboardData>>,
    /// What the person drags over the page.
    over: Mutex<Over>,
    line: Mutex<Opening>,
    news: Mutex<News>,
    watching: Mutex<Watching>,
    view: Mutex<View>,
}

/// The way to the engine.
#[derive(Default)]
struct Opening {
    /// Counts the times that the page was opened: after a crash it is opened
    /// again, and what is still told of the one before is not of this one.
    number: u64,
    way: Way,
    /// What is asked while something goes first, and since when.
    held: Option<(Instant, Vec<Ask>)>,
}

#[derive(Default)]
enum Way {
    #[default]
    Closed,
    /// What is asked meanwhile waits here.
    Waits(Vec<Ask>),
    Open(Box<dyn Line>),
}

impl Opening {
    fn ask(&mut self, ask: Ask) {
        match &mut self.way {
            Way::Waits(waiting) if waiting.len() < MOST_WAITING => waiting.push(ask),
            Way::Closed | Way::Waits(_) => {}
            Way::Open(line) => line.ask(ask),
        }
    }

    fn let_go(&mut self) {
        if let Some((_, held)) = self.held.take() {
            held.into_iter().for_each(|ask| self.ask(ask));
        }
    }
}

/// Something for the model.
#[derive(Debug)]
pub(crate) enum New {
    Told(Told),
    /// The person copied this in the page.
    Copied(ClipboardData),
    /// The engine is gone, or was never there.
    Lost,
}

#[derive(Default)]
struct News {
    new: VecDeque<New>,
    /// Something came that the model wasn't told of.
    is_untold: bool,
    waker: Option<Waker>,
    /// The model went.
    is_over: bool,
}

/// Something that a page asks for and that needs a window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Wish {
    /// What the person allows or not, in a chooser.
    Ask,
    /// The page wants to go elsewhere.
    Leave {
        /// The number of the engine's question.
        question: u32,
        /// Where the page is.
        page: Url,
        to: Navigation,
    },
}

/// The calls of the bridge.
#[derive(Default)]
struct Calls {
    /// The numbers of those that the page waits for.
    open: HashSet<u32>,
    /// When the second began in which they are counted, and how many came in
    /// it.
    second: Option<(Instant, u32)>,
}

impl Calls {
    /// Counts a call that comes at `now`. Returns whether it goes on: a page
    /// has [`CALLS_A_SECOND`].
    fn takes(&mut self, now: Instant) -> bool {
        let is_over = |began: Instant| now.duration_since(began) >= Duration::from_secs(1);
        let (_, count) = match &mut self.second {
            Some(second) if !is_over(second.0) => second,
            second => second.insert((now, 0)),
        };
        *count += 1;
        *count <= CALLS_A_SECOND
    }
}

/// What a page asks the app for over the bridge.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PageCall {
    pub(crate) caller: PageCaller,
    /// The page's origin.
    pub(crate) origin: Url,
    /// The command's ID.
    pub(crate) command: String,
    pub(crate) arguments: Arguments,
}

/// The page that waits for the answer of a call.
#[derive(Clone)]
pub(crate) struct PageCaller {
    link: Arc<Link>,
    /// The engine's number of the call, which it gives no other while the
    /// page waits.
    number: u32,
}

impl PartialEq for PageCaller {
    fn eq(&self, other: &PageCaller) -> bool {
        Arc::ptr_eq(&self.link, &other.link) && self.number == other.number
    }
}

impl fmt::Debug for PageCaller {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("PageCaller").field(&self.number).finish()
    }
}

impl PageCaller {
    /// Whether the page waits still.
    pub(crate) fn waits(&self) -> bool {
        lock(&self.link.calls).open.contains(&self.number)
    }

    /// The call gave `value`.
    pub(crate) fn answer(self, value: &Value) {
        match files::put(value.to_string().as_bytes(), JSON_MOST) {
            Ok((file, size)) => self.tell(Ask::AnswerCall { question: self.number, file, size }),
            Err(why) => {
                log::info(format_args!("a page does not get its answer: {why}"));
                self.refuse("The answer is too long.");
            }
        }
    }

    /// The call came to nothing, because of `why`.
    pub(crate) fn refuse(self, why: &str) {
        let words = why[..why.floor_char_boundary(STRING_MOST)].to_owned();
        self.tell(Ask::RefuseCall { question: self.number, words });
    }

    fn tell(&self, ask: Ask) {
        if lock(&self.link.calls).open.remove(&self.number) {
            self.link.ask(ask);
        }
    }
}

/// What only the view is told, and which of a window's widgets it is.
#[derive(Default)]
struct Watching {
    new: VecDeque<Told>,
    tree: Vec<Update>,
    wish: Option<Wish>,
    calls: Vec<PageCall>,
    drag: Option<Dragged>,
    view: Option<u64>,
}

/// What the page lets the person drag out of it.
#[derive(Debug)]
pub(super) struct Dragged {
    pub(super) holds: Option<ClipboardData>,
    pub(super) allowed: u32,
    pub(super) picture: Result<Image, String>,
    pub(super) grab: (i32, i32),
}

/// What the loop that draws the page needs.
#[derive(Default)]
struct View {
    pictures: Pictures,
    /// The pixels to a unit of the page's, as the engine was told last.
    scale: f64,
    /// The page has something to draw.
    wants_frame: bool,
    /// Counts what is new to draw.
    turn: u64,
    /// The loop of the view that shows the page.
    drawer: Option<Arc<GameLink>>,
}

fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Link {
    pub(super) fn new() -> Arc<Link> {
        Arc::new(Link {
            calls: Mutex::default(),
            menu: Mutex::default(),
            copied: Mutex::default(),
            over: Mutex::default(),
            line: Mutex::default(),
            news: Mutex::default(),
            watching: Mutex::default(),
            view: Mutex::default(),
        })
    }

    /// Has the engine open `source`, in place of what is open.
    pub(super) fn open(self: &Arc<Link>, source: Source) {
        let mut line = lock(&self.line);
        line.number += 1;
        line.held = None;
        let before = mem::replace(&mut line.way, Way::Waits(Vec::new()));
        // Those of the page that was open are over with it.
        lock(&self.calls).open.clear();
        *lock(&self.over) = Over::default();
        *lock(&self.copied) = None;
        let ear = Arc::new(Ear { link: Arc::clone(self), opening: line.number });
        drop(line);
        // Outside of the lock: closing a page may take the engine's own.
        drop(before);
        lock(&self.view).pictures.clear();
        engine::of_app().open(source, ear);
    }

    /// Lets go of the page.
    pub(super) fn close(&self) {
        let before = mem::take(&mut lock(&self.line).way);
        drop(before);
        lock(&self.calls).open.clear();
        let mut news = lock(&self.news);
        news.is_over = true;
        news.new.clear();
        if let Some(waker) = news.waker.take() {
            waker.wake();
        }
    }

    /// Asks `ask` of the page, once it is open.
    pub(super) fn ask(&self, ask: Ask) {
        let mut line = lock(&self.line);
        if line.held.as_ref().is_some_and(|(since, _)| since.elapsed() > LONGEST_HOLD) {
            line.let_go();
        }
        match &mut line.held {
            Some((_, held)) if held.len() < MOST_WAITING => held.push(ask),
            Some(_) => {}
            None => line.ask(ask),
        }
    }

    /// Has all that is asked from here on wait until [`Link::let_go`].
    pub(super) fn hold(&self) {
        lock(&self.line).held.get_or_insert_with(|| (Instant::now(), Vec::new()));
    }

    /// Asks `ask` before all that is held.
    pub(super) fn ask_first(&self, ask: Ask) {
        lock(&self.line).ask(ask);
    }

    /// Asks what was held, and holds no more.
    pub(super) fn let_go(&self) {
        lock(&self.line).let_go();
    }

    /// Takes what came for the model since the last time.
    pub(super) fn take_news(&self) -> VecDeque<New> {
        mem::take(&mut lock(&self.news).new)
    }

    /// The widget numbered `view` shows the page from now on.
    pub(super) fn watched_by(&self, view: u64) {
        let mut watching = lock(&self.watching);
        if watching.view.replace(view) != Some(view) {
            watching.new.clear();
        }
    }

    /// The widget numbered `view` shows it no more.
    pub(super) fn left_by(&self, view: u64) {
        lock(&self.watching).view.take_if(|shows| *shows == view);
    }

    /// The number of the widget that shows the page and has news to take.
    pub(super) fn waits_for_view(&self) -> Option<u64> {
        let watching = lock(&self.watching);
        let is_idle = watching.new.is_empty()
            && watching.tree.is_empty()
            && watching.wish.is_none()
            && watching.calls.is_empty()
            && watching.drag.is_none();
        watching.view.filter(|_| !is_idle)
    }

    /// Has the view send the command that opens what the page asks for.
    pub(super) fn ask_view(&self, wish: Wish) {
        lock(&self.watching).wish = Some(wish);
    }

    /// Takes what the page asks for that needs a window.
    pub(super) fn take_wish(&self) -> Option<Wish> {
        lock(&self.watching).wish.take()
    }

    /// Takes what came for the view since the last time.
    pub(super) fn take_view_news(&self) -> VecDeque<Told> {
        mem::take(&mut lock(&self.watching).new)
    }

    /// What the page's context menu is on.
    pub(super) fn menu_on(&self) -> On {
        *lock(&self.menu)
    }

    /// The next menu that opens is on this: nothing of the page's, where the
    /// engine was not asked.
    pub(super) fn set_menu(&self, on: On) {
        *lock(&self.menu) = on;
    }

    /// Changes or reads what is over the page.
    pub(super) fn over<T>(&self, change: impl FnOnce(&mut Over) -> T) -> T {
        change(&mut lock(&self.over))
    }

    /// Takes what the page lets the person drag, and how many pixels there are
    /// to a unit of its.
    pub(super) fn take_drag(&self) -> Option<(Dragged, f64)> {
        let drag = lock(&self.watching).drag.take()?;
        Some((drag, lock(&self.view).scale))
    }

    /// A form of what the page copies or has dragged, read here on the
    /// engine's thread. A page names no files: what it says of one is only
    /// words.
    fn tell_copied(&self, form: &str, file: &File, size: u32) {
        let data = files::take(file, size, OFFER_MOST)
            .map_err(|why| why.to_string())
            .and_then(|bytes| ClipboardData::from_mime(form, bytes).map_err(|why| why.to_string()));
        match data {
            Ok(data) if !data.has(DataKind::Files) => {
                let mut copied = lock(&self.copied);
                *copied = Some(match copied.take() {
                    Some(before) => before.and(data),
                    None => data,
                });
            }
            Ok(_) => {}
            Err(why) => log::debug(format_args!("a page's {form} can't be read: {why}")),
        }
    }

    /// The person drags something out of the page, which the engine waits to
    /// hear the end of.
    fn tell_drag(&self, mut drag: Dragged) {
        drag.holds = lock(&self.copied).take();
        let mut watching = lock(&self.watching);
        if watching.view.is_none() {
            drop(watching);
            return self.ask(Ask::DragEnded { done: 0 });
        }
        watching.drag = Some(drag);
        drop(watching);
        lock(&self.news).tell();
    }

    /// Takes what the page called over the bridge since the last time.
    pub(super) fn take_calls(&self) -> Vec<PageCall> {
        mem::take(&mut lock(&self.watching).calls)
    }

    /// The page calls over the bridge. The call is read here, on the engine's
    /// thread, so that a large one does not hold up the window.
    fn tell_call(&self, caller: PageCaller, origin: &str, command: String, file: &File, size: u32) {
        lock(&self.calls).open.insert(caller.number);
        if !lock(&self.calls).takes(Instant::now()) {
            return caller.refuse("The page calls too often.");
        }
        let read = files::take(file, size, JSON_MOST).ok();
        let arguments = match read.and_then(|bytes| serde_json::from_slice(&bytes).ok()) {
            Some(Value::Object(arguments)) => arguments,
            Some(Value::Null) => Arguments::new(),
            _ => return caller.refuse("The arguments are no object."),
        };
        let Ok(origin) = Url::parse(origin) else {
            return caller.refuse("The page has no origin.");
        };
        let mut watching = lock(&self.watching);
        if watching.view.is_none() {
            drop(watching);
            return caller.refuse("The page is not shown.");
        }
        watching.calls.push(PageCall { caller, origin, command, arguments });
        drop(watching);
        lock(&self.news).tell();
    }

    /// Takes what came of the page's tree since the last time.
    pub(super) fn take_tree(&self) -> Vec<Update> {
        mem::take(&mut lock(&self.watching).tree)
    }

    /// Has the engine tell the page's tree, all of it first.
    pub(super) fn describe(&self) {
        lock(&self.watching).tree.clear();
        self.ask(Ask::SetDescribed { described: false });
        self.ask(Ask::SetDescribed { described: true });
    }

    /// Reads an update of the page's tree here, on the engine's thread, so
    /// that a large one does not hold up the window.
    fn tell_tree(&self, file: &File, size: u32) {
        let read = files::take(file, size, UPDATE_MOST).map(|bytes| Update::read(&bytes));
        let Ok(Some(update)) = read else {
            log::info(format_args!("a web page told a tree that can't be read"));
            return;
        };
        let mut watching = lock(&self.watching);
        if watching.tree.len() >= MOST_UPDATES {
            // The window does not come to them. It gets all of it once more,
            // since those after one that is left out tell too little.
            drop(watching);
            return self.describe();
        }
        watching.tree.push(update);
        drop(watching);
        lock(&self.news).tell();
    }

    /// Tells, each time that there is something to take, that there is.
    pub(super) fn listen(self: &Arc<Link>) -> impl Stream<Item = ()> + Send + 'static {
        Listening(Arc::clone(self))
    }

    /// The page shows at `scale` device pixels to a unit of its own.
    pub(super) fn set_scale(&self, scale: f64) {
        lock(&self.view).scale = scale;
    }

    /// The loop of `drawer` draws the page from now on.
    pub(super) fn drawn_by(&self, drawer: Arc<GameLink>) {
        lock(&self.view).drawer = Some(drawer);
    }

    /// The loop of `drawer` does not draw it any more. Returns whether no
    /// other does.
    pub(super) fn not_drawn_by(&self, drawer: &Arc<GameLink>) -> bool {
        let mut view = lock(&self.view);
        view.drawer.take_if(|drew| Arc::ptr_eq(drew, drawer)).is_some()
    }

    /// Whether there is a picture of the page.
    pub(super) fn has_picture(&self) -> bool {
        lock(&self.view).pictures.has_page()
    }

    /// Hands `draw` the pictures, on the thread of the loop. Returns whether
    /// the page waits to be told that it may draw another.
    pub(super) fn draw(&self, draw: impl FnOnce(&Pictures)) -> bool {
        let mut view = lock(&self.view);
        draw(&view.pictures);
        mem::take(&mut view.wants_frame)
    }

    /// Keeps `told` for the view, which hears of it with the model.
    fn tell_view(&self, told: Told) {
        let mut watching = lock(&self.watching);
        if watching.view.is_none() || watching.new.len() >= MOST_NEWS {
            return;
        }
        watching.new.push_back(told);
        drop(watching);
        lock(&self.news).tell();
    }

    fn tell(&self, new: New) {
        let mut news = lock(&self.news);
        if news.is_over || news.new.len() >= MOST_NEWS {
            return;
        }
        // How far it is with loading counts only as it is now.
        if let (Some(New::Told(last @ Told::State { .. })), New::Told(Told::State { state, .. })) =
            (news.new.back_mut(), &new)
            && matches!(last, Told::State { state: before, .. } if before == state)
        {
            let New::Told(told) = new else { return };
            *last = told;
            return;
        }
        news.new.push_back(new);
        news.tell();
    }

    /// Changes what there is to draw, and wakes the loop that draws it.
    fn change_view(self: &Arc<Link>, change: impl FnOnce(&mut View)) {
        let mut view = lock(&self.view);
        change(&mut view);
        view.turn += 1;
        let turn = Turn::new(self, view.turn);
        if let Some(drawer) = &view.drawer {
            drawer.give(Box::new(turn));
        }
    }
}

impl News {
    /// Has the model be told that something came.
    fn tell(&mut self) {
        self.is_untold = true;
        if let Some(waker) = self.waker.take() {
            waker.wake();
        }
    }
}

impl fmt::Debug for Link {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Link").finish_non_exhaustive()
    }
}

/// What hears the engine for one opening of a page.
pub(crate) struct Ear {
    link: Arc<Link>,
    opening: u64,
}

impl Ear {
    /// The page is open, and answers on `line`.
    pub(super) fn opened(&self, line: Box<dyn Line>) {
        let mut open = lock(&self.link.line);
        // A page that is closed by now is dropped, which tells the engine.
        if open.number != self.opening {
            return;
        }
        if let Way::Waits(waiting) = &mut open.way {
            mem::take(waiting).into_iter().for_each(|ask| line.ask(ask));
            open.way = Way::Open(line);
        }
    }

    fn is_heard(&self) -> bool {
        let open = lock(&self.link.line);
        open.number == self.opening && !matches!(open.way, Way::Closed)
    }
}

impl Ears for Ear {
    fn hear(&self, told: Told) {
        if !self.is_heard() {
            return;
        }
        let link = &self.link;
        match told {
            Told::Buffer { buffer, file, width, height, stride } => {
                lock(&link.view).pictures.add(buffer, file, (width, height), stride);
            }
            Told::BufferGone { buffer } => lock(&link.view).pictures.remove(buffer),
            Told::Surface { surface, x, y, width, .. } => {
                let at = Point::new(x.into(), y.into());
                link.change_view(|view| view.pictures.place(surface, at, width));
            }
            Told::Picture { surface, buffer, damage } => {
                link.change_view(|view| {
                    view.pictures.drawn(surface, buffer, &damage, view.scale);
                });
                link.ask(Ask::Release { buffer });
            }
            Told::WantsFrame => link.change_view(|view| view.wants_frame = true),
            Told::Call { question, origin, command, file, size } => {
                let caller = PageCaller { link: Arc::clone(link), number: question };
                link.tell_call(caller, &origin, command, &file, size);
            }
            // No card of the system's says yet which site it would be for, so
            // no page gets any.
            Told::WantsPermission { question, permission, origin } => {
                log::info(format_args!("{origin} may not use {permission:?}: no page may"));
                link.ask(Ask::Answer { question, answer: Reply::No });
            }
            Told::Tree { file, size } => link.tell_tree(&file, size),
            Told::Copied { kind, file, size } => link.tell_copied(&kind, &file, size),
            Told::Copy { .. } => {
                if let Some(data) = lock(&link.copied).take() {
                    link.tell(New::Copied(data));
                }
            }
            Told::DragBegan { allowed, file, width, height, x, y } => {
                let picture = dragging::picture_of(&file, width, height);
                link.tell_drag(Dragged { holds: None, allowed, picture, grab: (x, y) });
            }
            told if is_for_view(&told) => link.tell_view(told),
            told => {
                match told {
                    Told::Closed { question } => {
                        lock(&link.calls).open.remove(&question);
                    }
                    // Nobody of the page is left to hear an answer.
                    Told::Failed { .. } => lock(&link.calls).open.clear(),
                    _ => {}
                }
                link.tell(New::Told(told));
            }
        }
    }

    fn lost(&self) {
        let mut open = lock(&self.link.line);
        if open.number != self.opening || matches!(open.way, Way::Closed) {
            return;
        }
        let before = mem::take(&mut open.way);
        drop(open);
        drop(before);
        lock(&self.link.calls).open.clear();
        self.link.tell(New::Lost);
    }
}

/// Whether `told` changes nothing that an app reads of its page, and only
/// what the view does.
fn is_for_view(told: &Told) -> bool {
    matches!(
        told,
        Told::Cursor { .. }
            | Told::CursorPicture { .. }
            | Told::Hint { .. }
            | Told::KeyUnused { .. }
            | Told::FocusLeft { .. }
            | Told::Field { .. }
            | Told::FieldText { .. }
            | Told::Selected { .. }
            | Told::DragTakes { .. }
            | Told::Menu { .. }
    )
}

/// The news of a link, as a task's stream.
struct Listening(Arc<Link>);

impl Stream for Listening {
    type Item = ();

    fn poll_next(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Option<()>> {
        let mut news = lock(&self.0.news);
        if news.is_over {
            return Poll::Ready(None);
        }
        if mem::take(&mut news.is_untold) {
            return Poll::Ready(Some(()));
        }
        news.waker = Some(context.waker().clone());
        Poll::Pending
    }
}

/// Writes down what the engine is asked.
#[cfg(test)]
#[derive(Clone, Default)]
struct Written(Arc<Mutex<Vec<Ask>>>);

#[cfg(test)]
impl Line for Written {
    fn ask(&self, ask: Ask) {
        lock(&self.0).push(ask);
    }
}

#[cfg(test)]
impl Written {
    /// What was asked since the last time.
    fn all(&self) -> Vec<Ask> {
        mem::take(&mut lock(&self.0))
    }
}

/// An open page, and what it was asked since the last time.
#[cfg(test)]
pub(super) fn written() -> (Arc<Link>, impl Fn() -> Vec<Ask>) {
    let (link, line) = (Link::new(), Written::default());
    lock(&link.line).way = Way::Open(Box::new(line.clone()));
    (link, move || line.all())
}

#[cfg(test)]
mod tests {
    use window_protocols::web::State;

    use super::*;

    /// The texts that `asked` types.
    fn typed(asked: Vec<Ask>) -> Vec<String> {
        let text = |ask| match ask {
            Ask::Type { text, .. } => text,
            other => format!("{other:?}"),
        };
        asked.into_iter().map(text).collect()
    }

    /// Something to ask that a test knows again.
    fn say(words: &str) -> Ask {
        Ask::Type { before: 0, after: 0, text: words.to_owned() }
    }

    /// A page that is being opened for the `number`th time.
    fn opening(link: &Arc<Link>, number: u64) -> Ear {
        *lock(&link.line) = Opening { number, way: Way::Waits(Vec::new()), held: None };
        Ear { link: Arc::clone(link), opening: number }
    }

    fn loading(progress: u32) -> Told {
        Told::State { state: State::Loading, progress }
    }

    #[test]
    fn what_is_asked_early_waits_for_the_page_up_to_so_much() {
        let link = Link::new();
        link.ask(say("nobody hears this"));
        let ear = opening(&link, 1);
        (0..MOST_WAITING + 5).for_each(|at| link.ask(say(&at.to_string())));
        let line = Written::default();
        ear.opened(Box::new(line.clone()));
        link.ask(say("then"));
        let asked = typed(line.all());
        assert_eq!(asked.len(), MOST_WAITING + 1);
        assert_eq!((&asked[0][..], &asked[MOST_WAITING][..]), ("0", "then"));
    }

    #[test]
    fn what_the_person_does_waits_for_what_goes_first() {
        let link = Link::new();
        let line = Written::default();
        opening(&link, 1).opened(Box::new(line.clone()));
        link.hold();
        link.ask(say("key"));
        link.ask_first(say("words"));
        assert_eq!(typed(line.all()), ["words"]);
        link.let_go();
        link.ask(say("next key"));
        assert_eq!(typed(line.all()), ["key", "next key"]);
    }

    #[test]
    fn a_hold_that_lasts_too_long_ends_with_the_next_thing_asked() {
        let link = Link::new();
        let line = Written::default();
        opening(&link, 1).opened(Box::new(line.clone()));
        link.hold();
        link.ask(say("key"));
        let began = Instant::now().checked_sub(LONGEST_HOLD * 2).expect("the clock runs so long");
        lock(&link.line).held.as_mut().expect("it holds").0 = began;
        link.ask(say("next key"));
        assert_eq!(typed(line.all()), ["key", "next key"]);
    }

    #[test]
    fn a_page_that_was_replaced_is_not_heard_any_more() {
        let link = Link::new();
        let before = opening(&link, 1);
        let now = opening(&link, 2);
        before.opened(Box::new(Written::default()));
        before.hear(loading(5));
        before.lost();
        assert!(link.take_news().is_empty());
        now.hear(loading(7));
        now.lost();
        // Gone is gone: nothing more is told of it, and it is lost once.
        now.hear(loading(9));
        now.lost();
        let news: Vec<New> = link.take_news().into();
        assert!(
            matches!(news[..], [New::Told(Told::State { progress: 7, .. }), New::Lost]),
            "{news:?}"
        );
    }

    #[test]
    fn of_a_page_that_loads_the_model_hears_only_how_far_it_is_now() {
        let link = Link::new();
        let ear = opening(&link, 1);
        (0..50).for_each(|progress| ear.hear(loading(progress)));
        ear.hear(Told::State { state: State::Loaded, progress: 100 });
        let news: Vec<New> = link.take_news().into();
        let [New::Told(Told::State { progress: 49, .. }), New::Told(Told::State { state, .. })] =
            &news[..]
        else {
            panic!("{news:?}")
        };
        assert_eq!(*state, State::Loaded);
    }

    #[test]
    fn a_model_that_takes_nothing_is_not_filled_up() {
        let link = Link::new();
        let ear = opening(&link, 1);
        (0..MOST_NEWS + 9).for_each(|_| ear.hear(Told::Zoom { zoom: 100 }));
        assert_eq!(link.take_news().len(), MOST_NEWS);
        link.close();
        ear.hear(Told::Zoom { zoom: 100 });
        assert!(link.take_news().is_empty());
    }

    #[test]
    fn a_drag_out_of_a_page_that_no_view_shows_ends_at_once() {
        let link = Link::new();
        let line = Written::default();
        let ear = opening(&link, 1);
        ear.opened(Box::new(line.clone()));
        let (file, _) = files::put(&[0; 4], OFFER_MOST).expect("a file in memory");
        ear.hear(Told::DragBegan { allowed: 1, file, width: 1, height: 1, x: 0, y: 0 });
        assert_eq!(line.all().len(), 1);
        assert!(link.take_drag().is_none());
    }

    #[test]
    fn a_page_has_so_many_calls_a_second_and_then_more_again() {
        let mut calls = Calls::default();
        let start = Instant::now();
        assert!((0..CALLS_A_SECOND).all(|_| calls.takes(start)));
        assert!(!calls.takes(start + Duration::from_millis(999)));
        assert!(calls.takes(start + Duration::from_secs(1)));
    }
}
