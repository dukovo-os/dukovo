// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The window: one color in a window of DukUI's platform, and the lines
//! it says of what it hears.
//!
//! A line is said when the thing it tells has happened on the screen:
//! `shown` when the first frame is presented, `color` when the frame in
//! the new color is. Each frame is numbered, and the line waits for its
//! frame's `Presented` event. A frame that is discarded in favor of a
//! later one says nothing.
//!
//! The window is described as one with nothing in it: a test that looks for
//! something in every window waits for each to be described.

use accesskit::{Node, NodeId, Role, TreeId, TreeInfo, TreeUpdate};
use dukui_platform::{
    Content, Event, Frame, Key, KeyEvent, Named, Offer, Platform, PlatformError, Size, WindowId,
    WindowOptions,
};

use crate::told::Told;

/// The app ID of the window.
pub const APP_ID: &str = "org.dukovo.DukuiTest";

/// The size of the window before the window server says one.
const SIZE: Size = Size { width: 320, height: 200 };

/// The color of the window until a test tells it another, as 0xRRGGBB.
const FIRST_COLOR: u32 = 0x40_4040;

/// What the window copies as a secret: a line, so that a program that reads
/// lines has all of it if it is ever pasted.
const SECRET: &str = "dukui-test-secret\n";

/// The kind the secret is copied as.
const TEXT: &str = "text/plain;charset=utf-8";

/// The one node of what the window holds.
const ROOT: NodeId = NodeId(1);

/// The title of the window called `name`.
fn title(name: &str) -> String {
    format!("DukUI test {name}")
}

/// The window `name` and what it knows of itself.
#[derive(Debug)]
pub struct TestWindow {
    name: String,
    id: WindowId,
    color: u32,
    /// The size the window server last asked for, or the window's own.
    size: Size,
    /// The scale the window server last asked for.
    scale: f64,
    /// The number of the frame handed over last.
    frame: u64,
    /// The frame in the window's current color and size has not been
    /// handed over: no buffer was free, or the window is not configured.
    owed: bool,
    configured: bool,
    /// What is said when the frame of the number is presented: always
    /// the newest frame handed over, or the next, since a frame carries
    /// what the frames before it showed and the window server may show
    /// only the newest of those that came within one refresh.
    saying: Vec<(u64, Said)>,
    /// The next key has the window copy its secret: the window server takes
    /// a copy only right after a key.
    copies: bool,
    /// Whether a frame has been handed over yet.
    drawn: bool,
    over: bool,
}

/// What the window says of a frame once it is presented.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Said {
    /// The window showed, with frames of this width and height.
    Shown(u32, u32),
    /// The window shows this color, as 0xRRGGBB.
    Color(u32),
}

/// The name of the key `key`, as a line says it: the character it types,
/// or the lowercase name of a key that types none.
fn key_name(key: &Key) -> String {
    match key {
        Key::Character(typed) => typed.clone(),
        Key::Named(Named::F(number)) => format!("f{number}"),
        Key::Named(named) => format!("{named:?}").to_lowercase(),
        Key::Other(symbol) => format!("keysym-{symbol:x}"),
    }
}

impl TestWindow {
    /// Opens the window called `name`, which is drawn when the window
    /// server first configures it.
    ///
    /// # Errors
    ///
    /// When the platform cannot open a window.
    pub fn open(platform: &mut impl Platform, name: &str) -> Result<TestWindow, PlatformError> {
        let options = WindowOptions {
            title: title(name),
            app_id: APP_ID.to_owned(),
            size: SIZE,
            ..WindowOptions::default()
        };
        let id = platform.open(&options)?;
        Ok(TestWindow {
            name: name.to_owned(),
            id,
            color: FIRST_COLOR,
            size: SIZE,
            scale: 1.0,
            frame: 0,
            owed: false,
            configured: false,
            saying: Vec::new(),
            copies: false,
            drawn: false,
            over: false,
        })
    }

    /// Whether the window is closed and the program ends.
    pub fn over(&self) -> bool {
        self.over
    }

    /// Draws the window in its color at its size, if it can be.
    fn draw(&mut self, platform: &mut impl Platform) -> Result<(), PlatformError> {
        if !self.configured || self.over {
            return Ok(());
        }
        let Size { width, height } = self.size.pixels(self.scale);
        // Opaque, so that the premultiplied pixel is the color itself.
        let pixels = vec![0xff00_0000 | self.color; width as usize * height as usize];
        let frame = Frame { number: self.frame + 1, width, height, pixels: &pixels, damage: &[] };
        self.owed = !platform.present(self.id, &frame)?;
        if self.owed {
            return Ok(());
        }
        self.frame += 1;
        for (frame, said) in &mut self.saying {
            *frame = self.frame;
            if let Said::Shown(..) = said {
                *said = Said::Shown(width, height);
            }
        }
        if !self.drawn {
            self.drawn = true;
            self.saying.insert(0, (self.frame, Said::Shown(width, height)));
        }
        Ok(())
    }

    /// The whole of what the window holds, as a screen reader is told it.
    fn described(&self) -> TreeUpdate {
        let mut window = Node::new(Role::Window);
        window.set_label(title(&self.name));
        TreeUpdate {
            nodes: vec![(ROOT, window)],
            tree: Some(TreeInfo::new(ROOT)),
            tree_id: TreeId::ROOT,
            focus: ROOT,
        }
    }

    /// What the window server said, as this window hears it. Returns
    /// the lines to say.
    ///
    /// # Errors
    ///
    /// When the window server is gone or has no clipboard.
    pub fn heard(
        &mut self,
        platform: &mut impl Platform,
        event: Event,
    ) -> Result<Vec<String>, PlatformError> {
        let mut said = Vec::new();
        match event {
            Event::Configure { window, size, scale, .. } if window == self.id => {
                let size = size.unwrap_or(self.size);
                // A configure that changes only the window's state, as
                // its activation does, changes none of its pixels.
                let changed = !self.configured || size != self.size || scale != self.scale;
                (self.size, self.scale, self.configured) = (size, scale, true);
                if changed {
                    self.draw(platform)?;
                }
            }
            Event::Free(window) if window == self.id && self.owed => self.draw(platform)?,
            Event::Presented { window, frame, .. } if window == self.id => {
                said.extend(self.presented(frame));
            }
            Event::Key(KeyEvent { window, key, pressed: true, repeat: false, .. })
                if window == self.id =>
            {
                said.push(format!("key {} {}", self.name, key_name(&key)));
                if core::mem::take(&mut self.copies) {
                    let secret = Content { mime: TEXT.to_owned(), bytes: SECRET.as_bytes().into() };
                    platform.clipboard().set(Offer { contents: vec![secret], sensitive: true })?;
                    said.push(format!("secret {}", self.name));
                }
            }
            Event::TreeWanted { window, wanted: true } if window == self.id => {
                platform.access(window, self.described())?;
            }
            Event::Close(window) if window == self.id => said.extend(self.close(platform)),
            _ => {}
        }
        Ok(said)
    }

    /// What a test told the window on its socket. Returns the lines to
    /// say.
    ///
    /// # Errors
    ///
    /// When the window server is gone.
    pub fn told(
        &mut self,
        platform: &mut impl Platform,
        told: Told,
    ) -> Result<Vec<String>, PlatformError> {
        match told {
            Told::Color(rgb) => {
                self.color = rgb;
                // A color that never showed is not said.
                self.saying.retain(|(_, said)| !matches!(said, Said::Color(_)));
                self.saying.push((self.frame + 1, Said::Color(rgb)));
                self.draw(platform)?;
                Ok(Vec::new())
            }
            Told::Secret => {
                self.copies = true;
                Ok(Vec::new())
            }
            // The window of this mode draws no timeline.
            Told::Timeline => Ok(Vec::new()),
            Told::Quit => Ok(self.close(platform)),
        }
    }

    /// The frame `number` was presented: says what waited for it.
    fn presented(&mut self, number: u64) -> Vec<String> {
        let (now, later): (Vec<_>, Vec<_>) =
            core::mem::take(&mut self.saying).into_iter().partition(|(frame, _)| *frame <= number);
        self.saying = later;
        let name = &self.name;
        let line = |said| match said {
            Said::Shown(width, height) => format!("shown {name} {width}x{height}"),
            Said::Color(rgb) => format!("color {name} {rgb:06x}"),
        };
        now.into_iter().map(|(_, said)| line(said)).collect()
    }

    /// Closes the window. Returns the line that says so.
    fn close(&mut self, platform: &mut impl Platform) -> Vec<String> {
        platform.close(self.id);
        self.over = true;
        vec![format!("closed {}", self.name)]
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use dukui_platform::{Headless, Modifiers, WindowState};

    use super::*;

    /// A window `one` on a platform with no screen, and what it said
    /// of the first events.
    fn opened() -> (Headless, TestWindow, Vec<String>) {
        let mut platform = Headless::default();
        let mut window = TestWindow::open(&mut platform, "one").unwrap();
        let said = pump(&mut platform, &mut window);
        (platform, window, said)
    }

    /// Has the window hear what the platform has told it, and the screen
    /// refresh once: what the window said.
    fn pump(platform: &mut Headless, window: &mut TestWindow) -> Vec<String> {
        let mut said = Vec::new();
        for _ in 0..2 {
            for event in platform.events() {
                said.extend(window.heard(platform, event).unwrap());
            }
            platform.tick(Duration::from_millis(16));
        }
        for event in platform.events() {
            said.extend(window.heard(platform, event).unwrap());
        }
        said
    }

    fn key(window: WindowId, key: Key, pressed: bool, repeat: bool) -> Event {
        Event::Key(KeyEvent {
            window,
            key,
            code: 30,
            text: None,
            latin: None,
            pressed,
            repeat,
            modifiers: Modifiers::default(),
            time: Duration::ZERO,
        })
    }

    #[test]
    fn the_first_presented_frame_is_said_with_its_size() {
        let (platform, window, said) = opened();
        assert_eq!(said, ["shown one 320x200"]);
        let shown = platform.shown(window.id).unwrap();
        assert_eq!((shown.width, shown.height), (320, 200));
        assert!(shown.pixels.iter().all(|&pixel| pixel == 0xff40_4040));
        assert_eq!(platform.title(window.id), Some("DukUI test one"));
    }

    #[test]
    fn a_reader_that_listens_is_told_of_a_window_with_nothing_in_it() {
        let (mut platform, mut window, _) = opened();
        for _ in 0..2 {
            platform.listen(window.id, true);
            pump(&mut platform, &mut window);
            let root = platform.tree(window.id).unwrap().root().expect("the window is described");
            assert_eq!((root.name.as_str(), root.children.len()), ("DukUI test one", 0));
            platform.listen(window.id, false);
            pump(&mut platform, &mut window);
        }
    }

    #[test]
    fn a_first_frame_the_next_replaces_before_a_refresh_is_said_with_the_next() {
        let mut platform = Headless::default();
        let mut window = TestWindow::open(&mut platform, "one").unwrap();
        let mut said = Vec::new();
        for event in platform.events() {
            said.extend(window.heard(&mut platform, event).unwrap());
        }
        // The window server resizes it before the first frame shows:
        // only the second is presented.
        let configure = Event::Configure {
            window: window.id,
            size: Some(Size { width: 400, height: 300 }),
            state: WindowState { active: true, ..WindowState::default() },
            scale: 1.0,
            serial: None,
        };
        said.extend(window.heard(&mut platform, configure).unwrap());
        said.extend(pump(&mut platform, &mut window));
        assert_eq!(said, ["shown one 400x300"]);
    }

    #[test]
    fn a_configure_that_changes_only_the_state_draws_nothing() {
        let (mut platform, mut window, _) = opened();
        let frame = window.frame;
        let configure = Event::Configure {
            window: window.id,
            size: None,
            state: WindowState { active: true, ..WindowState::default() },
            scale: 1.0,
            serial: None,
        };
        window.heard(&mut platform, configure).unwrap();
        assert_eq!(window.frame, frame);
    }

    #[test]
    fn of_two_colors_before_a_refresh_only_the_one_that_shows_is_said() {
        let (mut platform, mut window, _) = opened();
        window.told(&mut platform, Told::Color(0x11_2233)).unwrap();
        window.told(&mut platform, Told::Color(0x22_66aa)).unwrap();
        assert_eq!(pump(&mut platform, &mut window), ["color one 2266aa"]);
    }

    #[test]
    fn a_color_is_said_once_the_frame_in_it_is_presented_and_not_before() {
        let (mut platform, mut window, _) = opened();
        let at_once = window.told(&mut platform, Told::Color(0x22_66aa)).unwrap();
        assert!(at_once.is_empty());
        assert_eq!(pump(&mut platform, &mut window), ["color one 2266aa"]);
        assert!(
            platform.shown(window.id).unwrap().pixels.iter().all(|&pixel| pixel == 0xff22_66aa)
        );
    }

    #[test]
    fn a_window_server_that_resizes_the_window_gets_a_frame_of_that_size() {
        let (mut platform, mut window, _) = opened();
        let configure = Event::Configure {
            window: window.id,
            size: Some(Size { width: 400, height: 300 }),
            state: WindowState::default(),
            scale: 2.0,
            serial: None,
        };
        window.heard(&mut platform, configure).unwrap();
        pump(&mut platform, &mut window);
        let shown = platform.shown(window.id).unwrap();
        assert_eq!((shown.width, shown.height), (800, 600));
    }

    #[test]
    fn a_key_press_is_said_by_its_character_or_name_and_a_release_or_repeat_is_not() {
        let (mut platform, mut window, _) = opened();
        let id = window.id;
        let mut said = Vec::new();
        for event in [
            key(id, Key::Character("a".into()), true, false),
            key(id, Key::Character("a".into()), true, true),
            key(id, Key::Character("a".into()), false, false),
            key(id, Key::Named(Named::PageDown), true, false),
            key(id, Key::Named(Named::F(5)), true, false),
        ] {
            said.extend(window.heard(&mut platform, event).unwrap());
        }
        assert_eq!(said, ["key one a", "key one pagedown", "key one f5"]);
    }

    #[test]
    fn a_secret_is_copied_as_one_at_the_next_key_and_no_key_after_it() {
        let (mut platform, mut window, _) = opened();
        let id = window.id;
        let press = || key(id, Key::Character("s".into()), true, false);
        assert!(window.told(&mut platform, Told::Secret).unwrap().is_empty());
        assert_eq!(platform.memory_clipboard().contents(), None);
        assert_eq!(window.heard(&mut platform, press()).unwrap(), ["key one s", "secret one"]);
        let copied = platform.memory_clipboard().contents().unwrap();
        assert!(copied.sensitive);
        assert_eq!(copied.bytes(TEXT).as_deref(), Some(SECRET.as_bytes()));
        assert_eq!(window.heard(&mut platform, press()).unwrap(), ["key one s"]);
    }

    #[test]
    fn quit_and_the_window_server_s_close_both_close_the_window_and_say_so() {
        let (mut platform, mut window, _) = opened();
        assert_eq!(window.told(&mut platform, Told::Quit).unwrap(), ["closed one"]);
        assert!(window.over());
        let (mut platform, mut window, _) = opened();
        let said = window.heard(&mut platform, Event::Close(window.id)).unwrap();
        assert_eq!((said, window.over()), (vec!["closed one".to_owned()], true));
    }

    #[test]
    fn the_events_of_another_window_are_none_of_this_one_s() {
        let (mut platform, mut window, _) = opened();
        let other = WindowId(window.id.0 + 7);
        let said = window.heard(&mut platform, key(other, Key::Character("a".into()), true, false));
        assert!(said.unwrap().is_empty());
        assert!(window.heard(&mut platform, Event::Close(other)).unwrap().is_empty());
        assert!(!window.over());
    }
}
