// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Small pictures of windows and desktops, as the desktop's panels and the
//! offers after a snap show them.
//!
//! A copy is asked for by what it is of and by the room it has on its
//! screen, in that screen's pixels ([`Asked`]). It is drawn from what the
//! window itself is drawn from ([`sources`]), larger than it is and then
//! made smaller step by step, so that every pixel of the window has its part
//! in it ([`plan`]), and kept until what it is drawn from changes. While
//! that goes on it is drawn again a few times a second, and once more when
//! it is over ([`rhythm`]).
//!
//! **The order of a frame.** Before the screens are drawn, whoever shows
//! copies says which ones it needs on the screens that are due
//! ([`Copies::renew`]), and those that there are none of are drawn. While
//! the screens are drawn it takes them as pieces of the frame
//! ([`Copies::piece`]). Once the frames are on their way, and the most time
//! is left until the next, the copies are drawn again of what changed
//! ([`Copies::freshen`]): they show with the next frame, and none is late
//! for them. A copy that nobody asked for with the last frame of its screen
//! is let go of, and so is one that is to show something else at once: the
//! copy of a desktop stays with that when its place in the row changes, and
//! ends as one of its windows turns private ([`Subject`]).
//!
//! **What it costs.** With each frame a few milliseconds of copies are
//! drawn at the most: the others come with the next frames, those that have
//! nothing to show yet first. There are [`COPIES_MOST`] copies at the most,
//! of [`BYTES_MOST`] bytes together. A desktop at rest draws none and wakes
//! for none.
//!
//! A private window has no copy
//! ([`Windows::private`](crate::windows::Windows::private)).

use smithay::backend::renderer::Frame;
use smithay::backend::renderer::element::utils::CropRenderElement;
use smithay::backend::renderer::element::{Element, Id, RenderElement};
use smithay::backend::renderer::pixman::{PixmanError, PixmanFrame, PixmanRenderer, PixmanTexture};
use smithay::backend::renderer::utils::{CommitCounter, DamageSet};
use smithay::desktop::Window;
use smithay::output::Output;
use smithay::utils::{Buffer, Logical, Physical, Point, Rectangle, Scale, Size, Transform};
use sysapi::time::monotonic_ns;

use crate::scene::Piece;
use crate::scene::leave_out::{For, Has, Hides, Thing, has};
use crate::screens::Failed;
use plan::Plan;
use rhythm::Rhythm;
use sources::{Sources, Subject, Told};

mod plan;
mod rhythm;
pub mod sources;

/// How many copies there are at the most: every window of a full desktop in
/// a few panels at once. Each is looked at with every frame, which for so
/// many takes a small part of one.
const COPIES_MOST: usize = 256;

/// How many bytes the copies have together at the most, 128 MiB: four times
/// the pixels of a screen of 3840 by 2160.
const BYTES_MOST: usize = 128 << 20;

/// How long copies are drawn with a frame before the rest is left to the
/// next, in nanoseconds. The last one that is begun comes on top of that:
/// with one of a window that fills a screen it is four milliseconds or so.
const SPENT_MOST_NS: u64 = 2_000_000;

/// What a copy is of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Of {
    /// A window with its frame.
    Window(Window),
    /// The desktop at this place in its screen's row.
    Desktop(usize),
    /// The desktop that shows on this screen, which may be another than the
    /// one that the copy is shown on.
    Screen(Output),
}

/// A copy as it is asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asked {
    screen: Output,
    of: Of,
    /// The room it has, in the screen's pixels: it is as large as fits.
    room: Size<i32, Physical>,
}

impl Asked {
    /// The copy of `of` that fits a box of `size` points on `screen`. For
    /// the magnifier it is the same one, which is then drawn larger.
    pub fn on(screen: &Output, of: Of, size: Size<i32, Logical>) -> Asked {
        Asked::fitting(screen, of, size.to_f64())
    }

    /// As [`Asked::on`], for a box that is no whole number of points large.
    pub fn fitting(screen: &Output, of: Of, size: Size<f64, Logical>) -> Asked {
        let zoom = screen.current_scale().fractional_scale();
        Asked { screen: screen.clone(), of, room: size.to_physical_precise_round(zoom) }
    }

    /// Its box where the corner of that is at the pixel `corner` of a frame
    /// of its screen at `zoom`, which the magnifier may have made larger.
    pub fn lies(&self, corner: Point<i32, Physical>, zoom: f64) -> Rectangle<i32, Physical> {
        let times = zoom / self.screen.current_scale().fractional_scale();
        Rectangle::new(corner, self.room.to_f64().upscale(times).to_i32_round())
    }
}

/// A copy that is kept.
#[derive(Debug)]
struct Small {
    asked: Asked,
    subject: Subject,
    /// How it is drawn next.
    plan: Plan,
    /// What the renderer knows it by, and how often it was drawn.
    id: Id,
    commit: CommitCounter,
    /// Its pixels and its size, once it was drawn.
    drawn: Option<(PixmanTexture, Size<i32, Physical>)>,
    /// Why some pictures leave out the windows that show in it.
    hides: Vec<Hides>,
    /// What there was to draw it from when that was last looked at.
    told: Option<Told>,
    rhythm: Rhythm,
    /// When it needs a frame that nothing else brings about, until that
    /// frame was asked for.
    wakes_ns: Option<u64>,
}

impl Small {
    fn new(asked: Asked, subject: Subject, plan: Plan) -> Small {
        Small {
            asked,
            subject,
            plan,
            id: Id::new(),
            commit: CommitCounter::default(),
            drawn: None,
            hides: Vec::new(),
            told: None,
            rhythm: Rhythm::default(),
            wakes_ns: None,
        }
    }

    /// Whether it is the copy of `subject` that has the room and the screen
    /// of what is `asked` for.
    fn is(&self, subject: &Subject, asked: &Asked) -> bool {
        self.subject == *subject
            && self.asked.screen == asked.screen
            && self.asked.room == asked.room
    }

    /// How many bytes it has, now or once it is drawn next.
    fn bytes(&self) -> usize {
        let now = self.drawn.as_ref().map_or(0, |(_, size)| plan::bytes(*size));
        now.max(plan::bytes(self.plan.size))
    }

    /// Looks at what there is to draw it from at `now_ns`.
    fn look(
        &mut self,
        renderer: &mut PixmanRenderer,
        sources: Sources<'_>,
        now_ns: u64,
    ) -> Result<(), PixmanError> {
        let told = sources.told(renderer, &self.asked, &self.plan)?;
        if self.told.as_ref() != Some(&told) {
            self.told = Some(told);
            self.rhythm.changed(now_ns);
        }
        Ok(())
    }

    /// Draws it as what it is of looks at `now_ns`.
    fn draw(
        &mut self,
        renderer: &mut PixmanRenderer,
        sources: Sources<'_>,
        now_ns: u64,
    ) -> Result<(), Failed> {
        let changes = self.rhythm.changes_on(now_ns);
        let plan = if changes { self.plan.rough() } else { self.plan };
        let pieces = sources.pieces(renderer, &self.asked, &plan)?;
        let ground = sources.ground(&self.asked.of);
        self.hides = sources.hides(&self.asked);
        self.drawn = Some((plan.draw(renderer, &pieces, ground)?, plan.size));
        self.commit.increment();
        self.rhythm.drawn(now_ns, plan != self.plan);
        Ok(())
    }
}

/// The copies.
#[derive(Debug, Default)]
pub struct Copies {
    kept: Vec<Small>,
    /// How much of [`SPENT_MOST_NS`] is left, from when a frame is begun
    /// until it is on its way.
    left_ns: Option<u64>,
}

impl Copies {
    /// Has the copies that `screens` show in the frames they are due at
    /// `now_ns` be those `asked` for, and draws from `sources` those that
    /// were never drawn. One that is of nothing there is, or for which
    /// there is no room left, is passed over.
    ///
    /// # Errors
    ///
    /// What the renderer fails with. The copies that were not come to stay
    /// as they were.
    pub fn renew(
        &mut self,
        renderer: &mut PixmanRenderer,
        sources: Sources<'_>,
        (screens, asked): (&[Output], Vec<Asked>),
        now_ns: u64,
    ) -> Result<(), Failed> {
        self.left_ns = (!screens.is_empty()).then_some(SPENT_MOST_NS);
        self.keep(sources, screens, asked);
        for small in &mut self.kept {
            if screens.contains(&small.asked.screen) {
                small.hides = sources.hides(&small.asked);
                small.look(renderer, sources, now_ns)?;
            }
        }
        self.draw_due(renderer, sources, now_ns, |rhythm| rhythm.last_ns().is_none())?;
        Ok(())
    }

    /// Draws again what is due at `now_ns` once the frames that were due
    /// then are on their way, if any was. Returns whether there is a copy
    /// to show that those do not have.
    ///
    /// # Errors
    ///
    /// As [`Copies::renew`].
    pub fn freshen(
        &mut self,
        renderer: &mut PixmanRenderer,
        sources: Sources<'_>,
        now_ns: u64,
    ) -> Result<bool, Failed> {
        let drew = self.draw_due(renderer, sources, now_ns, |_| true)?;
        if self.left_ns.take().is_some() {
            self.kept.iter_mut().for_each(|small| small.wakes_ns = small.rhythm.due());
        }
        Ok(drew)
    }

    /// Draws those of the copies that are due at `now_ns` which `among`
    /// takes, for as long as there is time left. Returns whether any was.
    fn draw_due(
        &mut self,
        renderer: &mut PixmanRenderer,
        sources: Sources<'_>,
        now_ns: u64,
        among: impl Fn(&Rhythm) -> bool,
    ) -> Result<bool, Failed> {
        let Some(left_ns) = &mut self.left_ns else { return Ok(false) };
        let due = |small: &&mut Small| {
            among(&small.rhythm) && small.rhythm.due().is_some_and(|due| due <= now_ns)
        };
        let mut due: Vec<&mut Small> = self.kept.iter_mut().filter(due).collect();
        // One that was never drawn comes before any time.
        due.sort_by_key(|small| small.rhythm.last_ns());
        let mut drew = false;
        for small in due {
            if *left_ns == 0 {
                break;
            }
            let began = monotonic_ns();
            small.draw(renderer, sources, now_ns)?;
            *left_ns = left_ns.saturating_sub(monotonic_ns().saturating_sub(began));
            drew = true;
        }
        Ok(drew)
    }

    /// Keeps of the copies of `screens` those `asked` for, with one for each
    /// that there is none of.
    fn keep(&mut self, sources: Sources<'_>, screens: &[Output], asked: Vec<Asked>) {
        let of_these = |small: &mut Small| screens.contains(&small.asked.screen);
        let mut before: Vec<Small> = self.kept.extract_if(.., of_these).collect();
        self.kept.retain(|small| sources.has(&small.asked.screen));
        let mut bytes: usize = self.kept.iter().map(Small::bytes).sum();
        for asked in asked {
            if self.kept.len() == COPIES_MOST {
                break;
            }
            if self.kept.iter().any(|small| small.asked == asked) {
                continue;
            }
            let Some((subject, plan)) = sources.plan(&asked) else { continue };
            let small = match before.iter().position(|small| small.is(&subject, &asked)) {
                Some(at) => Small { asked, plan, ..before.swap_remove(at) },
                None => Small::new(asked, subject, plan),
            };
            if bytes + small.bytes() <= BYTES_MOST {
                bytes += small.bytes();
                self.kept.push(small);
            }
        }
    }

    /// The copy `asked` for as a piece of a frame of its screen, for a box
    /// that is `onto` there: whole, in the middle of the box, and cut to
    /// `within`. `strength` is how much of it shows, of 1. `None` if it was
    /// not asked for before the frame ([`Copies::renew`]), if there is
    /// nothing to show of it, or if it comes with a later frame. In a
    /// picture for `whom` there is none of a window that it leaves out, nor
    /// of a desktop with one ([`crate::scene::leave_out`]).
    pub fn piece(
        &self,
        asked: &Asked,
        onto: Rectangle<i32, Physical>,
        within: Rectangle<i32, Physical>,
        (strength, whom): (f32, Option<For>),
    ) -> Option<Piece> {
        let small = self.kept.iter().find(|small| small.asked == *asked)?;
        let shows = |why: &Hides, whom| has(Thing::Window(Some(*why)), whom) == Has::Itself;
        if whom.is_some_and(|whom| !small.hides.iter().all(|why| shows(why, whom))) {
            return None;
        }
        let (texture, size) = small.drawn.as_ref()?;
        let laid = Laid {
            texture: texture.clone(),
            id: small.id.clone(),
            commit: small.commit,
            size: *size,
            onto: middle_of(onto, asked.room, *size),
            strength,
        };
        CropRenderElement::from_element(laid, 1.0, within).map(Piece::Small)
    }

    /// How many are kept, and how many of them have something to show.
    #[cfg(test)]
    pub fn count(&self) -> (usize, usize) {
        (self.kept.len(), self.kept.iter().filter(|small| small.drawn.is_some()).count())
    }

    /// When a copy needs a frame that nothing else brings about, on the
    /// monotonic clock.
    pub fn due(&self) -> Option<u64> {
        self.kept.iter().filter_map(|small| small.wakes_ns).min()
    }

    /// Whether a copy needs one at `now_ns`. It is said once: the frame may
    /// be a while in coming, and until then nothing more is due for it.
    pub fn wake(&mut self, now_ns: u64) -> bool {
        let taken = |small: &mut Small| small.wakes_ns.take_if(|wakes| *wakes <= now_ns);
        self.kept.iter_mut().filter_map(taken).count() > 0
    }
}

/// Where a copy of `size` lies in the box `onto` of a frame, which has room
/// for a copy of `room`: in the middle, and as many times larger as the
/// magnifier has the box.
fn middle_of(
    onto: Rectangle<i32, Physical>,
    room: Size<i32, Physical>,
    size: Size<i32, Physical>,
) -> Rectangle<i32, Physical> {
    let spare = room - size;
    let from = Point::<i32, Physical>::from((spare.w / 2, spare.h / 2));
    if onto.size == room {
        return Rectangle::new(onto.loc + from, size);
    }
    let times = Scale::from((
        f64::from(onto.size.w) / f64::from(room.w),
        f64::from(onto.size.h) / f64::from(room.h),
    ));
    let to = from + size.to_point();
    let place = |at: Point<i32, Physical>| onto.loc + at.to_f64().upscale(times).to_i32_round();
    Rectangle::from_extremities(place(from), place(to))
}

/// A copy where it lies in a screen's frame.
#[derive(Debug)]
pub struct Laid {
    texture: PixmanTexture,
    id: Id,
    commit: CommitCounter,
    size: Size<i32, Physical>,
    /// The pixels of the frame it fills.
    onto: Rectangle<i32, Physical>,
    /// How much of it shows, of 1.
    strength: f32,
}

// It names no opaque region: the corners of a window's frame are round.
impl Element for Laid {
    fn id(&self) -> &Id {
        &self.id
    }

    fn current_commit(&self) -> CommitCounter {
        self.commit
    }

    fn src(&self) -> Rectangle<f64, Buffer> {
        Rectangle::from_size((f64::from(self.size.w), f64::from(self.size.h)).into())
    }

    fn geometry(&self, _scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.onto
    }

    fn damage_since(
        &self,
        _scale: Scale<f64>,
        commit: Option<CommitCounter>,
    ) -> DamageSet<i32, Physical> {
        if commit == Some(self.commit) {
            DamageSet::default()
        } else {
            DamageSet::from_slice(&[Rectangle::from_size(self.onto.size)])
        }
    }

    fn alpha(&self) -> f32 {
        self.strength
    }
}

impl RenderElement<PixmanRenderer> for Laid {
    fn draw(
        &self,
        frame: &mut PixmanFrame<'_, '_>,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaque_regions: &[Rectangle<i32, Physical>],
    ) -> Result<(), PixmanError> {
        let (upright, strength) = (Transform::Normal, self.strength);
        frame.render_texture_from_to(
            &self.texture,
            src,
            dst,
            damage,
            opaque_regions,
            upright,
            strength,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: i32, y: i32, w: i32, h: i32) -> Rectangle<i32, Physical> {
        Rectangle::new((x, y).into(), (w, h).into())
    }

    #[test]
    fn a_copy_lies_in_the_middle_of_its_box_pixel_for_pixel() {
        let onto = rect(10, 20, 200, 100);
        assert_eq!(middle_of(onto, onto.size, (161, 100).into()), rect(29, 20, 161, 100));
        assert_eq!(middle_of(onto, onto.size, (200, 100).into()), onto);
    }

    #[test]
    fn the_magnifier_shows_a_copy_as_many_times_larger_as_its_box() {
        let onto = rect(-30, 7, 300, 150);
        let room = Size::from((200, 100));
        assert_eq!(middle_of(onto, room, (100, 100).into()), rect(45, 7, 150, 150));
    }
}
