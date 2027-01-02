// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The apps' icons, drawn once at each size they show at.
//!
//! An icon comes from the system's folder or from bundled, and is drawn
//! away from the panels' thread. Until it is there, and where there is
//! none or it cannot be drawn, the plain program's shows. The icons in the
//! title bars of the windows, which the window server draws, are drawn with
//! them ([`crate::title_icons`]).

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use dukui::image::Image;
use dukui::shell::Picture;
use dukui::style::Color;
use dukui_render::icon::SYSTEM_ICONS;

use crate::apps::{App, Apps};
use crate::title_icons::{self, Titles};

/// The color a button glows in whose icon has none of its own.
const PLAIN_GLOW: Color = Color::rgb8(120, 200, 255);

/// How far apart a pixel's channels are, of 255, for its color to count.
const COLORED: u8 = 48;

/// A size that icons show at.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Side {
    /// On the taskbar and in lists.
    Bar,
    /// On a tile of the Super menu.
    Tile,
    /// Beside an app's details.
    Large,
    /// On the desktop, at this many points.
    Desktop(u16),
}

impl Side {
    /// How wide and high it is, in points.
    #[must_use]
    pub const fn points(self) -> f64 {
        match self {
            Side::Bar => 26.0,
            Side::Tile => 34.0,
            Side::Large => 72.0,
            Side::Desktop(points) => points as f64,
        }
    }
}

/// An app's icon at one size.
#[derive(Clone, Debug)]
pub struct Icon {
    /// The picture.
    pub image: Image,
    /// The color that most of it has, for the light around it.
    pub glow: Color,
}

/// Where an icon's file is.
#[derive(Clone, Debug, PartialEq, Eq)]
enum File {
    System(PathBuf),
    Bundle { id: String, file: String },
}

impl File {
    fn of(app: &App) -> Option<File> {
        let launcher = &app.launcher;
        if launcher.icon.is_empty() {
            return None;
        }
        Some(if app.own.is_some() && !launcher.icon.starts_with('/') {
            File::System(Path::new(SYSTEM_ICONS).join(format!("{}.svg", launcher.icon)))
        } else if app.elevates() {
            File::System(launcher.icon.clone().into())
        } else {
            File::Bundle { id: launcher.id.clone(), file: launcher.icon.clone() }
        })
    }

    fn read(&self, bundled: &Path) -> io::Result<Vec<u8>> {
        match self {
            File::System(path) => app_icon::read(path),
            File::Bundle { id, file } => app_icon::fetch(bundled, id, file),
        }
    }
}

/// Icons to be drawn, which [`Work::draw`] does on any thread.
#[derive(Debug)]
pub struct Work {
    bundled: PathBuf,
    scale: f64,
    wanted: Vec<Wanted>,
    /// Which list of the apps it is from, from 1.
    list: u64,
}

/// What is to be drawn of an app's icon.
#[derive(Debug)]
struct Wanted {
    id: String,
    /// Its file, unless the app has none, which only the window server is
    /// told.
    file: Option<File>,
    sides: Vec<Side>,
    /// How many pixels wide and high for the title bars.
    titles: Vec<u16>,
}

/// The icons that a piece of work drew.
#[derive(Clone, Debug)]
pub struct Made {
    scale: f64,
    icons: Arc<[(String, Side, Icon)]>,
    list: u64,
    /// The icons for title bars, or none for an app that has none.
    titles: Vec<(String, Option<Picture>)>,
    /// Why one could not be drawn, in words for the system log.
    pub failed: Vec<String>,
}

impl PartialEq for Made {
    fn eq(&self, other: &Made) -> bool {
        Arc::ptr_eq(&self.icons, &other.icons)
    }
}

impl Work {
    /// Draws them.
    #[must_use]
    pub fn draw(self) -> Made {
        let (mut icons, mut titles, mut failed) = (Vec::new(), Vec::new(), Vec::new());
        for wanted in self.wanted {
            let id = &wanted.id;
            match wanted.draw(&self.bundled, self.scale) {
                Ok((drawn, bars)) => {
                    icons.extend(drawn.into_iter().map(|(side, icon)| (id.clone(), side, icon)));
                    titles.extend(bars.into_iter().map(|bar| (id.clone(), Some(bar))));
                }
                Err(why) => {
                    // What only a title bar was to show was said to have
                    // failed with the app's other icons.
                    if let Some(why) = why.filter(|_| !wanted.sides.is_empty()) {
                        failed.push(format!("the icon of {id} is not shown: {why}"));
                    }
                    if !wanted.titles.is_empty() {
                        titles.push((id.clone(), None));
                    }
                }
            }
        }
        Made { scale: self.scale, icons: icons.into(), list: self.list, titles, failed }
    }
}

/// An app's icon, drawn for the desktop itself and for title bars.
type Drawn = (Vec<(Side, Icon)>, Vec<Picture>);

impl Wanted {
    /// Draws it. The error is none where there is no file.
    fn draw(&self, bundled: &Path, scale: f64) -> Result<Drawn, Option<io::Error>> {
        let bytes = self.file.as_ref().ok_or(None)?.read(bundled)?;
        let icon = |side: &Side| draw(&bytes, *side, scale).map(|icon| (*side, icon));
        let icons = self.sides.iter().map(icon).collect::<io::Result<_>>()?;
        let title = |side: &u16| title_icons::draw(&bytes, *side);
        Ok((icons, self.titles.iter().map(title).collect::<io::Result<_>>()?))
    }
}

fn draw(bytes: &[u8], side: Side, scale: f64) -> io::Result<Icon> {
    let pixels = (side.points() * scale).ceil().clamp(1.0, 1024.0) as u16;
    let image = Image::decode_within(bytes, pixels, pixels).map_err(io::Error::other)?;
    // The first frame that shows it has nothing left to convert.
    image.prepare();
    let glow = glow(image.drawn_pixels());
    Ok(Icon { image, glow })
}

/// The mean of the pixels that have a color, made as light as a light is.
fn glow(pixels: &[u8]) -> Color {
    let mut sum = [0_u64; 3];
    for pixel in pixels.as_chunks::<4>().0 {
        let channels = [pixel[0], pixel[1], pixel[2]];
        let (least, most) =
            channels.iter().fold((u8::MAX, 0), |(least, most), &c| (least.min(c), most.max(c)));
        if most - least >= COLORED {
            for (sum, channel) in sum.iter_mut().zip(channels) {
                *sum += u64::from(channel);
            }
        }
    }
    let most = sum.iter().copied().max().unwrap_or(0);
    if most == 0 {
        return PLAIN_GLOW;
    }
    let [red, green, blue] = sum.map(|channel| (channel as f64 / most as f64) as f32);
    // Pure hues are lifted, so that the light is one and not a stain.
    Color::mix(Color::srgb(red, green, blue), Color::rgb8(255, 255, 255), 0.2)
}

/// The icons there are.
#[derive(Debug, Default)]
pub struct Icons {
    /// Whether the icons of bundles are left out.
    plain: bool,
    /// How many pixels a point has where most are needed.
    scale: f64,
    /// Each app's file, and what was drawn from it.
    held: HashMap<String, Held>,
    /// How many lists of the apps there were.
    lists: u64,
    /// What the window server asked for.
    titles: Titles,
}

#[derive(Debug)]
struct Held {
    file: File,
    drawn: HashMap<Side, Icon>,
}

impl Held {
    /// What is to be drawn for the app `id`, whose icon it is, to show at
    /// `side`.
    fn wanted(&self, id: &str, side: Side) -> Wanted {
        let file = Some(self.file.clone());
        Wanted { id: id.to_owned(), file, sides: vec![side], titles: Vec::new() }
    }
}

impl Icons {
    /// Icons without those of bundles.
    #[must_use]
    pub fn plain() -> Icons {
        Icons { plain: true, ..Icons::default() }
    }

    /// Takes in the list `apps`, of which those named in `updated` have a
    /// new version, for screens with `scale` pixels to a point, and says
    /// what is to be drawn now, reading from bundled at `bundled`. An app
    /// with another icon than before has it drawn for its title bars too.
    pub fn list(
        &mut self,
        apps: &Apps,
        updated: &[String],
        scale: f64,
        bundled: &Path,
    ) -> Option<Work> {
        let other = self.scale != scale;
        self.scale = scale;
        self.lists += 1;
        let before = std::mem::take(&mut self.held);
        let mut before: HashMap<String, Held> =
            before.into_iter().filter(|(id, _)| !updated.contains(id)).collect();
        let mut wanted = Vec::new();
        for app in apps.all() {
            let id = &app.launcher.id;
            let left_out = |file: &File| self.plain && matches!(file, File::Bundle { .. });
            let file = File::of(app).filter(|file| !left_out(file));
            let held = before.remove(id).filter(|held| Some(&held.file) == file.as_ref());
            let titles =
                if held.is_none() { self.titles.changed(id, self.lists) } else { Vec::new() };
            let mut sides = Vec::new();
            if file.is_some() && (held.is_none() || other) {
                // What was drawn at another scale shows until it is anew.
                sides.extend([Side::Bar, Side::Tile]);
                let others = held.iter().flat_map(|held| held.drawn.keys().copied());
                sides.extend(others.filter(|side| !matches!(side, Side::Bar | Side::Tile)));
            }
            if !sides.is_empty() || !titles.is_empty() {
                wanted.push(Wanted { id: id.clone(), file: file.clone(), sides, titles });
            }
            if let Some(file) = file {
                let held = held.unwrap_or_else(|| Held { file, drawn: HashMap::new() });
                self.held.insert(id.clone(), held);
            }
        }
        self.work(wanted, bundled)
    }

    /// What is to be drawn for `id` to show large, if it was not yet.
    #[must_use]
    pub fn enlarge(&self, id: &str, bundled: &Path) -> Option<Work> {
        let held = self.held.get(id).filter(|held| !held.drawn.contains_key(&Side::Large))?;
        self.work(vec![held.wanted(id, Side::Large)], bundled)
    }

    /// What is to be drawn for the title bars of the windows of `id`, whose
    /// icon the window server asked for at `side` pixels. It is told nothing
    /// yet of an app that is not among `apps`, which has its icon drawn when
    /// a list has it.
    pub fn title(&mut self, apps: &Apps, id: &str, side: u16, bundled: &Path) -> Option<Work> {
        self.titles.ask(id, side);
        apps.get(id)?;
        let file = self.held.get(id).map(|held| held.file.clone());
        let (id, titles) = (id.to_owned(), vec![side]);
        self.work(vec![Wanted { id, file, sides: Vec::new(), titles }], bundled)
    }

    fn work(&self, wanted: Vec<Wanted>, bundled: &Path) -> Option<Work> {
        let (bundled, scale, list) = (bundled.to_owned(), self.scale, self.lists);
        (!wanted.is_empty()).then_some(Work { bundled, scale, wanted, list })
    }

    /// What is to be drawn for the apps `ids` to stand on the desktop at
    /// `side`, if it was not yet.
    #[must_use]
    pub fn stand(&self, ids: &[String], side: Side, bundled: &Path) -> Option<Work> {
        let wanted = ids.iter().filter_map(|id| {
            let held = self.held.get(id).filter(|held| !held.drawn.contains_key(&side))?;
            Some(held.wanted(id, side))
        });
        self.work(wanted.collect(), bundled)
    }

    /// The icons for title bars that `made` has, for the window server: each
    /// with its app's launcher, or none for an app that has none. One of an
    /// app that has another icon by now is left out: that is being drawn.
    #[must_use]
    pub fn titles(&self, made: &Made) -> Vec<(String, Option<Picture>)> {
        let its = made.titles.iter().filter(|(id, _)| self.titles.is_its(id, made.list));
        its.cloned().collect()
    }

    /// Takes in what was drawn. What was drawn for a scale that is no more
    /// is dropped: the icons are being drawn again.
    pub fn made(&mut self, made: &Made) {
        if made.scale != self.scale {
            return;
        }
        for (id, side, icon) in &*made.icons {
            if let Some(held) = self.held.get_mut(id) {
                // The desktop has one size at a time.
                if matches!(side, Side::Desktop(_)) {
                    held.drawn.retain(|other, _| !matches!(other, Side::Desktop(_)));
                }
                held.drawn.insert(*side, icon.clone());
            }
        }
    }

    /// The icon of the app `id` at `side`, or at a size near it while that
    /// is being drawn.
    #[must_use]
    pub fn get(&self, id: &str, side: Side) -> Option<&Icon> {
        let drawn = &self.held.get(id)?.drawn;
        [side, Side::Large, Side::Tile, Side::Bar].iter().find_map(|side| drawn.get(side))
    }

    /// The color the button of the app `id` glows in.
    #[must_use]
    pub fn glow(&self, id: Option<&str>) -> Color {
        id.and_then(|id| self.get(id, Side::Bar)).map_or(PLAIN_GLOW, |icon| icon.glow)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use launchers::{Launcher, System};

    use super::*;
    use crate::text::Language;

    #[test]
    fn an_own_launchers_icon_is_a_picture_or_one_of_the_systems_set() {
        let icons = [("", None), ("backup", Some("/system/resources/icons/backup.svg"))];
        for (icon, path) in icons.into_iter().chain([("/u/me.png", Some("/u/me.png"))]) {
            let own = launchers::own::Own {
                file: "a".into(),
                name: "A".into(),
                icon: icon.into(),
                ..launchers::own::Own::default()
            };
            let apps = Apps::join(&[], &[], &[own], &Language::new("en"));
            let file = File::of(apps.get("own/a").unwrap());
            assert_eq!(file, path.map(|path| File::System(path.into())), "{icon}");
        }
    }

    #[test]
    fn plain_icons_leave_out_those_of_bundles() {
        let launcher = |id: &str| Launcher {
            id: id.into(),
            name: id.into(),
            icon: "/nonexistent/icon.svg".into(),
            ..Launcher::default()
        };
        let system = System {
            launcher: launcher("terminal"),
            program: "/system/commands/terminal".into(),
            arguments: Vec::new(),
            task_arguments: BTreeMap::new(),
            pages: Vec::new(),
            links: None,
            app: None,
            starts: true,
            administrator: Vec::new(),
        };
        let apps = Apps::join(&[launcher("a.b/main")], &[system], &[], &Language::new("en"));
        // Neither file is there, so what could not be drawn is what was tried.
        let tried = |mut icons: Icons| {
            let work = icons.list(&apps, &[], 1.0, Path::new("/nonexistent/socket")).unwrap();
            let failed = work.draw().failed;
            ["terminal", "a.b/main"].map(|id| failed.iter().any(|why| why.contains(id)))
        };
        assert_eq!(tried(Icons::default()), [true, true]);
        assert_eq!(tried(Icons::plain()), [true, false]);
    }
}
