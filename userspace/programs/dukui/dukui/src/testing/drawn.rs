// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is wrong with a preview: the rules of the screen reader's tree
//! (`inspector/check.rs`), and those of what a person sees, read from the
//! picture. Its words show whole, stand out from what is behind them and are
//! covered by no control; no control covers another.
//!
//! Contrast is measured, not worked out from tokens: the window is drawn
//! once without its words and once with a block in each word's color where
//! the word is, so a picture behind words, a layer that fades them and a
//! ground of the app's own all count. When a finding looks wrong, compare
//! these two pictures where it says it is.

use std::collections::HashMap;

use dukui_host::report::{self, Level};
use dukui_host::shown::{Allowed, LONG_WORDS, Shown};
use dukui_render::color::Color;
use dukui_render::geometry::{Point, Rect, Size, Vector};
use dukui_render::golden::{self, Picture};
use dukui_render::scene::Scene;
use dukui_render::tiles::{CallingThread, Renderer};
use dukui_render::words::{InPlace, Words};
use dukui_tokens::Token;
use reading::tree::{Node, State, Tree};

use super::TestApp;
use crate::controls::look::LEAST_CONTRAST;
use crate::host::WindowHost;
use crate::inspector::check::{Culprit, Finding, Rule, called, is_control, named};
use crate::inspector::read::as_read;
use crate::layout::PageTurn;
use crate::window_tree::WindowTree;
use crate::window_tree::drawn::Seen;
use crate::window_tree::paint;

/// How far a thing may reach over another, or past an edge, before a person
/// sees it, in logical pixels.
const HAIR: f64 = 1.5;

/// The least contrast that large words have with their ground, as WCAG 2.2
/// has it.
const LEAST_LARGE: f64 = 3.0;

/// From where on words are large, in logical pixels: 18 points of print, and
/// 14 when they are bold.
const LARGE: f64 = 24.0;
const LARGE_BOLD: f64 = 14.0 * 4.0 / 3.0;

/// The part of a line that may stand out too little: a rule or the edge of a
/// picture behind a few letters leaves the line to be read.
const FAINT_MOST: usize = 4;

/// The part of a line, one in so many, from which on it counts as hidden.
const HIDDEN_LEAST: usize = 10;

/// How far apart two channels of a pixel may be where nothing is to be seen: a
/// plate that is nearly opaque lets a trace of what is under it through.
const TRACE: u8 = 12;

/// How far letters reach above the baseline and below it, in ems.
const ABOVE: f64 = 0.72;
const BELOW: f64 = 0.2;

/// The most of a text that a finding quotes, in characters.
const QUOTED: usize = 48;

/// How tall the window is made at most to see what its scrolls hold, in
/// points: a few screens, which a picture of takes milliseconds.
const TALLEST: u32 = 4000;

/// How many pages of what scrolls are looked at between its start and its
/// end.
const PAGES_MOST: usize = 8;

/// A finding to report.
struct Broken {
    culprit: Culprit,
    /// Whether it is of something that scrolls.
    scrolled: bool,
    finding: report::Finding,
}

/// What is drawn on one surface: the window's own content, or a popup's or a
/// dialog's.
struct Drawing {
    scene: Scene,
    /// Where it is in the window, in logical pixels.
    place: Rect,
}

impl Drawing {
    /// Whether all of it is of one color.
    fn is_blank(&self) -> bool {
        let (width, height) = (self.place.width(), self.place.height());
        let picture = golden::draw(&self.scene, width, height, &Renderer::new(), &CallingThread);
        let mut pixels = picture.data.as_chunks::<4>().0.iter();
        let first = pixels.next();
        pixels.all(|pixel| Some(pixel) == first)
    }
}

/// Words that a person sees some of.
struct Said<'d> {
    words: &'d Words,
    /// The element that draws them.
    path: &'d [usize],
    /// Where each line's letters are in the window, and what is seen of them.
    lines: Vec<(Rect, Seen)>,
}

/// What the rules of the picture read.
struct Sight<'t> {
    window: &'t WindowHost,
    tree: &'t WindowTree,
    reader: &'t Tree,
    /// The path of each element that shows, by its serial.
    paths: HashMap<u64, Vec<usize>>,
}

impl TestApp {
    /// What is wrong with the window, which is shown with `shown` and
    /// `rests`: as it is, and with what is scrolled away.
    pub(crate) fn wrong(&mut self, shown: &Shown, rests: bool) -> Vec<report::Finding> {
        let mut found = self.wrong_as_it_is(shown);
        if rests {
            self.look_at_the_rest(shown, &mut found);
        }
        found.into_iter().map(|broken| broken.finding).collect()
    }

    /// Adds to `found` what is wrong with what is scrolled away. The window
    /// is made as tall as what it scrolls, for one picture of it all, and
    /// what a taller window shows no more of, such as a list of a fixed
    /// height, goes on page by page, and then to its end. What does not
    /// scroll is not looked at again: nobody has so tall a window.
    fn look_at_the_rest(&mut self, shown: &Shown, found: &mut Vec<Broken>) {
        let left_out = self.engine_mut().host.shown_mut().tree_mut().left_out();
        if left_out > 0.0 {
            #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "bounded")]
            let more = (left_out * self.text_size()).ceil().min(f64::from(TALLEST)) as u32;
            self.size.1 = self.size.1.saturating_add(more).min(TALLEST.max(self.size.1));
            self.give_look();
            if !self.look_again(shown, found) {
                return;
            }
        }
        let pages = [PageTurn::Next; PAGES_MOST];
        for turn in [PageTurn::First].into_iter().chain(pages).chain([PageTurn::Last]) {
            let turned = self.engine_mut().host.shown_mut().tree_mut().turn_pages(turn);
            if turned && !self.look_again(shown, found) {
                return;
            }
        }
    }

    /// Adds to `found` what else is wrong with what scrolls, once the
    /// window is at rest again. Returns whether it came to rest.
    fn look_again(&mut self, shown: &Shown, found: &mut Vec<Broken>) -> bool {
        if self.try_settle().is_err() {
            return false;
        }
        for broken in self.wrong_as_it_is(shown) {
            let known = |other: &Broken| {
                other.culprit == broken.culprit && other.finding.rule == broken.finding.rule
            };
            if broken.scrolled && !found.iter().any(known) {
                found.push(broken);
            }
        }
        true
    }

    fn wrong_as_it_is(&mut self, shown: &Shown) -> Vec<Broken> {
        let mut found: Vec<(Finding, Level)> =
            self.broken_rules(1.0).into_iter().map(|broken| (broken, Level::Error)).collect();
        let drawings = self.drawings();
        let window = self.engine().host.shown();
        let tree = window.tree();
        let sight = Sight { window, tree, reader: self.tree(), paths: tree.shown_paths() };
        let said: Vec<Vec<Said<'_>>> = drawings.iter().map(|drawing| sight.said(drawing)).collect();
        // What is cut only where there is little room is for the developer
        // to weigh; a language with longer words and larger text are for
        // everyone.
        let all_must_show = shown.language == LONG_WORDS || shown.text >= 200;
        let cut = if all_must_show { Level::Error } else { Level::Advice };
        for (drawing, said) in drawings.iter().zip(&said) {
            found.extend(said.iter().filter_map(|said| Some((sight.cut(said)?, cut))));
            let faint = sight.faint(drawing, said);
            found.extend(faint.into_iter().map(|faint| (faint, Level::Error)));
        }
        let all: Vec<&Said<'_>> = said.iter().flatten().collect();
        let controls = sight.controls();
        found.extend(sight.covered(&controls, &all).into_iter().map(|found| (found, Level::Error)));
        let draws = || tree.has_drawing() && !drawings.iter().all(Drawing::is_blank);
        if shown.allowed == Allowed::Nothing && all.is_empty() && controls.is_empty() && !draws() {
            found.push((nothing_shows(), Level::Error));
        }
        let numbers = tree.numbered_paths();
        let told = |(finding, level): (Finding, Level)| {
            let path = match finding.culprit {
                Culprit::Node(number) => numbers.get(&number),
                Culprit::Element(serial) => sight.paths.get(&serial),
                Culprit::Window => None,
            };
            let made = path.and_then(|path| tree.made_by_app(path));
            let told = report::Finding {
                rule: finding.rule.name().to_owned(),
                level,
                what: finding.what,
                short: finding.short,
                place: path.and_then(|path| tree.place_in_points(path)),
                made: made.map(|made| (made.file().into(), made.line())),
            };
            let scrolled = path.is_some_and(|path| tree.is_scrolled(path));
            Broken { culprit: finding.culprit, scrolled, finding: told }
        };
        found.into_iter().map(told).collect()
    }

    /// Every surface that shows, the window's own first.
    fn drawings(&mut self) -> Vec<Drawing> {
        // A list's rows are in the picture, where the render thread would
        // composite them from layers of their own.
        self.engine_mut().host.draw_told();
        let (scene, size) = self.scene();
        let own = Rect::new(Point::default(), Size::new(size.0, size.1));
        let surfaces = self.engine().host.shown().surface_scenes().into_iter();
        std::iter::once(((*scene).clone(), own))
            .chain(surfaces)
            .map(|(scene, place)| Drawing { scene, place })
            .collect()
    }
}

/// An app that was refused everything, and says nothing about it.
fn nothing_shows() -> Finding {
    Finding {
        rule: Rule::Refused,
        culprit: Culprit::Window,
        what: "With every permission and the network refused the window shows nothing: say what \
               is missing and what the person can do"
            .to_owned(),
        short: "nothing shows when all is refused".to_owned(),
    }
}

impl Sight<'_> {
    /// The words of `drawing` that a person sees some of, but for those behind
    /// a modal dialog, which cannot be used now.
    fn said<'d>(&'d self, drawing: &'d Drawing) -> Vec<Said<'d>> {
        let by_corner = Vector::new(drawing.place.left(), drawing.place.top());
        let of = |words: &'d Words| {
            let path = self.paths.get(&words.by)?;
            if self.tree.behind_modal(path) {
                return None;
            }
            let lines = words.lines.iter().filter_map(|line| {
                let (above, below) = (words.size * ABOVE, words.size * BELOW);
                let letters = if line.height() > above {
                    // A line that is turned has its letters in its width.
                    *line
                } else {
                    Rect::from_points(
                        Point::new(line.left(), line.bottom() - above),
                        Point::new(line.right(), line.bottom() + below),
                    )
                };
                let within = |rect: Rect, clip: &Option<Rect>| match clip {
                    Some(clip) => rect.intersect(clip),
                    None => Some(rect),
                };
                let moved = |rect: Rect, by: Vector| Rect::new(rect.origin + by, rect.size);
                // What the element cuts itself, as a field its long text, it
                // scrolls.
                let shown = moved(within(letters, &words.own_clip)?, by_corner);
                let seen = self.tree.seen_of(path, shown, drawing.place, HAIR);
                // So does what an element around it cuts with no clip that
                // the tree knows, as the bar of many tabs.
                let left = |part: Rect| {
                    Some(moved(within(moved(part, -by_corner), &words.clip)?, by_corner))
                };
                let seen = match seen {
                    Seen::Part(part) => Seen::Part(left(part)?),
                    Seen::Cut(part) => Seen::Cut(left(part)?),
                    Seen::Nothing => return None,
                };
                Some((shown, seen))
            });
            let lines: Vec<_> = lines.collect();
            (!lines.is_empty()).then_some(Said { words, path, lines })
        };
        drawing.scene.words().iter().filter_map(of).collect()
    }

    /// The controls that show, each with the part that a person sees.
    fn controls(&self) -> Vec<(&Node, Vec<usize>, Rect)> {
        let mut found = Vec::new();
        for (path, number) in self.tree.numbered_elements() {
            let Some(node) = self.reader.node(number).filter(|node| is_control(node)) else {
                continue;
            };
            let Some(place) = self.tree.place_of(&path) else { continue };
            let seen = self.tree.seen_of(&path, place, self.tree.end_of(&path), HAIR);
            if let Seen::Part(part) | Seen::Cut(part) = seen {
                found.push((node, path, part));
            }
        }
        found
    }

    /// The finding that `said` does not show whole, if a person misses some
    /// of it and nothing tells them the rest.
    fn cut(&self, said: &Said<'_>) -> Option<Finding> {
        let Said { words, path, lines } = said;
        let whole = as_read(&words.whole);
        let what = if let Some(left) = &words.trimmed {
            if self.window.tip_says(path, &words.whole) {
                return None;
            }
            // A text wraps, and the app says what is in its tooltip. The
            // label of a control does neither.
            let mend = if self.tree.node(path).is_some_and(|node| node.name == "text") {
                "give the words more room or let them wrap, or say them whole in the tooltip"
            } else {
                "give it more room or shorter words"
            };
            format!("{} is all that shows of {}: {mend}", quoted(&as_read(left)), quoted(&whole))
        } else if let Some((line, seen)) = lines.iter().find_map(|(line, seen)| match seen {
            Seen::Cut(seen) => Some((line, seen)),
            _ => None,
        }) {
            let missing = |all: f64, seen: f64| (100.0 * (1.0 - seen / all)).round();
            let across = missing(line.width(), seen.width());
            let (percent, side) = if across >= missing(line.height(), seen.height()) {
                (across, "width")
            } else {
                (missing(line.height(), seen.height()), "height")
            };
            format!(
                "{} is cut off with {percent} percent of its {side}: what holds the words ends \
                 before they do",
                quoted(&whole)
            )
        } else {
            let out = self.spilled(said)?;
            format!(
                "{} is drawn {out:.0} logical pixels past the edge of its own element, which has \
                 less room than it asks for: give it that, such as by a height of `Length::Fill` \
                 for what is beside it",
                quoted(&whole)
            )
        };
        Some(self.about(said, Rule::CutWords, what, "are cut"))
    }

    /// How far `said` goes past the edge of the element that draws it, in
    /// logical pixels, if that is more than a tail of a letter. An element
    /// asks for the room its words take, and draws past its edge when what
    /// is around it gives it less: over what is beside it, or under.
    fn spilled(&self, said: &Said<'_>) -> Option<f64> {
        let place = self.tree.place_of(said.path)?;
        let past = |line: &Rect| {
            let across = (place.left() - line.left()).max(line.right() - place.right());
            let down = (place.top() - line.top()).max(line.bottom() - place.bottom());
            across.max(down)
        };
        let out = said.lines.iter().map(|(line, _)| past(line)).fold(0.0, f64::max);
        (out > said.words.size * BELOW).then_some(out)
    }

    /// The finding `what` about `said`, whose words `wrong` in a few words.
    fn about(&self, said: &Said<'_>, rule: Rule, what: String, wrong: &str) -> Finding {
        let node = self.reader_node(said.path);
        let whose = node.map(|node| called(node.role)).filter(|role| *role != "text");
        let short = match whose {
            Some(role) => format!("the {role}'s words {wrong}"),
            None => format!("words {wrong}"),
        };
        Finding { rule, culprit: Culprit::Element(said.words.by), what, short }
    }

    /// The node the reader knows the element at `path` by.
    fn reader_node(&self, path: &[usize]) -> Option<&Node> {
        self.reader.node(self.tree.node(path)?.access_id?)
    }

    /// Whether the element at `path` cannot be used now, whose words WCAG
    /// lets be faint, as that says so.
    fn is_off(&self, path: &[usize]) -> bool {
        (0..=path.len()).any(|depth| {
            self.reader_node(&path[..depth]).is_some_and(|node| node.is(State::Disabled))
        })
    }

    /// The words of `drawing` that stand out too little, one finding for each
    /// element.
    fn faint(&self, drawing: &Drawing, said: &[Said<'_>]) -> Vec<Finding> {
        let said: Vec<&Said<'_>> = said.iter().filter(|said| !self.is_off(said.path)).collect();
        if said.is_empty() {
            return Vec::new();
        }
        // Where the window shows its glass, the ground is the pane's color,
        // which the glass is tinted with and which stands there when the
        // person reduces transparency.
        let pane = paint::color(self.tree.env().tokens().color(Token::Pane));
        let looks = Looks::new(drawing, pane);
        let mut found: Vec<(f64, Finding)> = Vec::new();
        for said in said {
            let Some(look) = looks.worst(said.words) else { continue };
            let bold = said.words.bold;
            let large = said.words.size >= if bold { LARGE_BOLD } else { LARGE };
            let least = if large { LEAST_LARGE } else { LEAST_CONTRAST };
            // The page has been looked at without the note that shades it.
            let is_shaded =
                || said.lines.iter().any(|(line, _)| self.tree.is_in_a_shadow(said.path, line));
            if look.ratio >= least || is_shaded() {
                continue;
            }
            let same = Culprit::Element(said.words.by);
            let earlier = found.iter_mut().find(|(_, finding)| finding.culprit == same);
            if earlier.as_ref().is_some_and(|(ratio, _)| *ratio <= look.ratio) {
                continue;
            }
            let better = match nearest(look.ink, look.ground, least) {
                Some(better) => format!("{} is the nearest color that is enough", hex(better)),
                None => "no color of the words is enough on it".to_owned(),
            };
            let what = format!(
                "{} is {} on {}, a contrast of {} to 1 where words of its size need {least}: \
                 {better}",
                quoted(&as_read(&said.words.whole)),
                hex(look.ink),
                hex(look.ground),
                (look.ratio * 100.0).floor() / 100.0,
            );
            let finding = self.about(said, Rule::Contrast, what, "are hard to see");
            match earlier {
                Some(earlier) => *earlier = (look.ratio, finding),
                None => found.push((look.ratio, finding)),
            }
        }
        found.into_iter().map(|(_, finding)| finding).collect()
    }

    /// The controls that cover each other or words that are not their own.
    fn covered(&self, controls: &[(&Node, Vec<usize>, Rect)], said: &[&Said<'_>]) -> Vec<Finding> {
        let covers = |one: &[usize], other: &[usize], places: [&Rect; 2]| {
            let [one_place, other_place] = places;
            let shared = one_place.intersect(other_place)?;
            let meant = self.tree.apart((one, one_place), (other, other_place), HAIR)
                || self.tree.end_of(one) != self.tree.end_of(other)
                || self.tree.may_cover(one, other);
            (!meant).then_some(shared.size)
        };
        let mut found = Vec::new();
        let mut add = |node: &Node, other: &str, by: Size, short: &str| {
            let what = format!(
                "{} and {other} cover each other, by {:.0} by {:.0} logical pixels",
                named(self.reader, node),
                by.width,
                by.height
            );
            let short = format!("the {} covers {short}", called(node.role));
            found.push(Finding {
                rule: Rule::Overlap,
                culprit: Culprit::Node(node.id),
                what,
                short,
            });
        };
        for (at, (node, path, place)) in controls.iter().enumerate() {
            for (other, other_path, other_place) in &controls[at + 1..] {
                if let Some(by) = covers(path, other_path, [place, other_place]) {
                    let short = format!("the {}", called(other.role));
                    add(node, &named(self.reader, other), by, &short);
                }
            }
            for said in said {
                let within = |(_, seen): &(Rect, Seen)| match seen {
                    Seen::Part(part) | Seen::Cut(part) => covers(path, said.path, [place, part]),
                    Seen::Nothing => None,
                };
                // Words of another control are that control's.
                let owned = controls.iter().any(|(_, owner, _)| said.path.starts_with(owner));
                if !owned && let Some(by) = said.lines.iter().find_map(within) {
                    let words = quoted(&as_read(&said.words.whole));
                    add(node, &format!("the words {words}"), by, "words");
                }
            }
        }
        found
    }
}

/// `words` in quotes, as much as a finding holds.
fn quoted(words: &str) -> String {
    match words.char_indices().nth(QUOTED) {
        Some((end, _)) => format!("{:?}", format!("{}…", words[..end].trim_end())),
        None => format!("{words:?}"),
    }
}

/// How the words of a line stand out.
#[derive(Clone, Copy, Debug)]
struct Look {
    ink: Color,
    ground: Color,
    ratio: f64,
}

/// A surface's pictures, which the contrast of its words is measured on.
struct Looks {
    scale: f64,
    /// The color where the surface shows what is behind it.
    under: Color,
    /// Without its words.
    ground: Picture,
    /// With blocks in their place.
    blocks: Picture,
    /// With marks in their place, when some words have nearly the color of
    /// their ground or are hidden by something.
    marks: Option<Picture>,
}

impl Looks {
    fn new(drawing: &Drawing, under: Color) -> Looks {
        let renderer = Renderer::new();
        let (width, height) = (drawing.place.width(), drawing.place.height());
        let draw = |what| {
            let scene = drawing.scene.with_words_as(what);
            golden::draw(&scene, width, height, &renderer, &CallingThread)
        };
        let mut looks = Looks {
            scale: drawing.scene.scale(),
            under,
            ground: draw(InPlace::Nothing),
            blocks: draw(InPlace::Blocks),
            marks: None,
        };
        let hardly = |at: usize| !differs(pixel(&looks.ground, at), pixel(&looks.blocks, at));
        let some_hardly = drawing
            .scene
            .words()
            .iter()
            .flat_map(|words| &words.lines)
            .any(|line| looks.within(line).any(hardly));
        if some_hardly {
            looks.marks = Some(draw(InPlace::Marks));
        }
        looks
    }

    /// The pixels wholly in `line`, by their number in the picture.
    fn within(&self, line: &Rect) -> impl Iterator<Item = usize> + use<> {
        let across = usize::from(self.ground.width);
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "held to the picture's sides"
        )]
        let side = |from: f64, to: f64, most: u16| {
            let held = |at: f64| (at.clamp(0.0, f64::from(most))) as usize;
            held((from * self.scale).ceil())..held((to * self.scale).floor())
        };
        let columns = side(line.left(), line.right(), self.ground.width);
        side(line.top(), line.bottom(), self.ground.height)
            .flat_map(move |row| columns.clone().map(move |column| row * across + column))
    }

    /// How the line of `words` that stands out least does, but for the part of
    /// it that may be faint. None when something hides a part of each.
    fn worst(&self, words: &Words) -> Option<Look> {
        words
            .lines
            .iter()
            .filter_map(|line| self.of(line))
            .min_by(|one, other| one.ratio.total_cmp(&other.ratio))
    }

    fn of(&self, line: &Rect) -> Option<Look> {
        let mut pairs: HashMap<[[u8; 4]; 2], usize> = HashMap::new();
        let mut whole = 0;
        for at in self.within(line) {
            whole += 1;
            let pair = [pixel(&self.blocks, at), pixel(&self.ground, at)];
            // Under a note over the page, whose ground lets a trace of it
            // through, even marks hardly show: nobody is to read words there.
            let shows = differs(pair[0], pair[1])
                || self.marks.as_ref().is_some_and(|marks| differs(pixel(marks, at), pair[1]));
            if shows {
                *pairs.entry(pair).or_default() += 1;
            }
        }
        let all: usize = pairs.values().sum();
        // Words that a clip or a note over the page cuts are faded by its
        // edge, and are not read there.
        if all * HIDDEN_LEAST < whole * (HIDDEN_LEAST - 1) {
            return None;
        }
        let mut looks: Vec<(Look, usize)> = pairs
            .into_iter()
            .map(|(pair, count)| {
                let [ink, ground] = pair.map(|pixel| self.over(pixel));
                (Look { ink, ground, ratio: ink.contrast(ground) }, count)
            })
            .collect();
        looks.sort_by(|(one, _), (other, _)| one.ratio.total_cmp(&other.ratio));
        let mut seen = 0;
        looks.into_iter().find_map(|(look, count)| {
            seen += count;
            (seen * FAINT_MOST > all).then_some(look)
        })
    }

    /// The color of a premultiplied `pixel` over what is under the surface.
    fn over(&self, [red, green, blue, alpha]: [u8; 4]) -> Color {
        if alpha == u8::MAX {
            return Color::rgb8(red, green, blue);
        }
        let left = 1.0 - f32::from(alpha) / 255.0;
        let under = self.under.srgb_channels();
        let mut over = [red, green, blue]
            .into_iter()
            .zip(under)
            .map(|(channel, under)| byte(f32::from(channel) / 255.0 + under * left));
        let mut next = || over.next().unwrap_or_default();
        Color::rgb8(next(), next(), next())
    }
}

fn pixel(picture: &Picture, at: usize) -> [u8; 4] {
    picture.data.as_chunks().0[at]
}

/// Whether a person can tell `one` pixel from `other` at all.
fn differs(one: [u8; 4], other: [u8; 4]) -> bool {
    one.iter().zip(other).any(|(one, other)| one.abs_diff(other) > TRACE)
}

/// A channel from 0 to 1 as a byte.
fn byte(channel: f32) -> u8 {
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "held to a byte")]
    let byte = (channel.clamp(0.0, 1.0) * 255.0).round() as u8;
    byte
}

fn bytes(color: Color) -> [u8; 3] {
    color.srgb_channels().map(byte)
}

fn hex(color: Color) -> String {
    let [red, green, blue] = bytes(color);
    format!("#{red:02x}{green:02x}{blue:02x}")
}

/// The color nearest to `ink` that has a contrast of `least` with `ground`:
/// `ink` made lighter or darker, its hue kept.
fn nearest(ink: Color, ground: Color, least: f64) -> Option<Color> {
    /// How finely the share of white or black is looked for: past this, two
    /// shares give the same bytes.
    const STEPS: u32 = 512;
    let rounded = |color: Color| {
        let [red, green, blue] = bytes(color);
        Color::rgb8(red, green, blue)
    };
    let towards = |end: Color| {
        #[expect(clippy::cast_precision_loss, reason = "a small whole number")]
        let mixed = |step: u32| rounded(Color::mix(ink, end, step as f32 / STEPS as f32));
        let enough = |step: &u32| mixed(*step).contrast(ground) >= least;
        // Toward black or white the contrast can fall before it grows, so
        // every step is looked at.
        (0..=STEPS).find(enough).map(mixed)
    };
    let far = |color: &Color| -> f32 {
        let (one, other) = (color.srgb_channels(), ink.srgb_channels());
        one.into_iter().zip(other).map(|(one, other)| (one - other).powi(2)).sum()
    };
    [Color::rgb8(255, 255, 255), Color::rgb8(0, 0, 0)]
        .into_iter()
        .filter_map(towards)
        .min_by(|one, other| far(one).total_cmp(&far(other)))
}

#[cfg(test)]
mod tests;
