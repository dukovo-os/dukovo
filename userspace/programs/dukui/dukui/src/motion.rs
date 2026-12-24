// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How elements move (section 19 of the design): `.animate(motion)` moves
//! an element's place, size, opacity, offset, scale and rotation from one
//! view to the next, and `.transition(..)` brings an element in when it
//! first shows and takes it out when it goes.
//!
//! The motions are the spec's: `Motion::Short`, `Medium` and `Long` on its
//! one easing curve ([`ease`]), and springs ([`Motion::spring`]). The
//! window keeps what each element last showed and runs its motions
//! (`window_tree/motion.rs`); a canvas that animates its own drawing keeps
//! a [`Spring`] and advances it at each frame.
//!
//! With reduce motion on every change is instant, except a transition with
//! [`Transition::Fade`] in it, which fades over `Motion::Short`. A test
//! reads what moves an element with `Found::motion` and runs motions to
//! their ends with `TestApp::settle`.

use dukui_render::motion as render;

use crate::layout::Edge;

/// Holds a spring as a value, for a canvas that animates its own drawing. It keeps its position and
/// velocity, and `advance(target, since_last)` moves it by one frame's time (section 19.4).
pub use dukui_render::motion::Springing as Spring;
pub use dukui_render::motion::ease;

/// Says how an element gets from what it showed to what its next view shows.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum Motion {
    /// An instant change.
    None,
    /// The spec's short curve: 100 ms.
    Short,
    /// The spec's medium curve: 160 ms, as menus open.
    Medium,
    /// The spec's long curve: 240 ms, as windows open.
    Long,
    /// A spring, which has no fixed duration and keeps its velocity when
    /// its target moves.
    Spring(SpringMotion),
}

/// The response, in seconds, of a spring asked for with one that is not a
/// number: the middle of the range most interface motion reads well with
/// (section 19.4).
const SPRING_RESPONSE: f64 = 0.4;

/// The damping of a spring asked for with one that is not a number.
const SPRING_DAMPING: f64 = 0.9;

/// Holds the spring of a [`Motion::Spring`], which [`Motion::spring`] makes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpringMotion(render::Spring);

impl Motion {
    /// A spring that gets to its target in about `response` seconds and
    /// bounces as little as `damping` says, from 0 to 1: 1.0 arrives
    /// without overshooting. Values out of range are clamped to the
    /// shortest response and the least damping a spring can run with; a
    /// response or a damping that is not a number, or an endless response,
    /// is a response of 0.4 seconds and a damping of 0.9, as most
    /// interface motion takes, since such a spring would never arrive.
    #[must_use]
    pub fn spring(response: f64, damping: f64) -> Motion {
        let response = if response.is_finite() { response } else { SPRING_RESPONSE };
        let damping = if damping.is_nan() { SPRING_DAMPING } else { damping };
        Motion::Spring(SpringMotion(render::Spring::new(response, damping)))
    }

    /// The motion the render thread samples.
    pub(crate) fn render(self) -> render::Motion {
        match self {
            Motion::None => render::Motion::None,
            Motion::Short => render::Motion::Short,
            Motion::Medium => render::Motion::Medium,
            Motion::Long => render::Motion::Long,
            Motion::Spring(SpringMotion(spring)) => render::Motion::Spring(spring),
        }
    }
}

/// Says how an element arrives when it first shows, and leaves when it goes.
///
/// `Fade` is an opacity from 0; `SlideFrom(edge)` an offset of the
/// element's own width or height from that edge, `Start` and `End`
/// following the reading direction; `Grow` a height from 0, which pushes
/// what comes after it; `Scale(from)` a scale from `from`. `.and(..)`
/// joins two, and `.leaving(..)` gives the one used when the element goes,
/// which is otherwise the arriving one, reversed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transition {
    arriving: Effects,
    leaving: Option<Effects>,
}

/// The values a transition starts an arriving element from, or takes a
/// leaving one to.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Effects {
    pub(crate) fade: bool,
    pub(crate) slide: Option<Edge>,
    pub(crate) grow: bool,
    pub(crate) scale: Option<f64>,
}

#[allow(
    non_upper_case_globals,
    non_snake_case,
    reason = "the transitions read as an enum's variants: `Transition::Fade`"
)]
impl Transition {
    /// An opacity from 0.
    pub const Fade: Transition =
        Transition::of(Effects { fade: true, slide: None, grow: false, scale: None });

    /// A height from 0, laid out at each frame, so what comes after the
    /// element is pushed as it grows.
    pub const Grow: Transition =
        Transition::of(Effects { fade: false, slide: None, grow: true, scale: None });

    /// An offset of the element's own width or height from `edge`.
    #[must_use]
    pub fn SlideFrom(edge: Edge) -> Transition {
        Transition::of(Effects { slide: Some(edge), ..Effects::default() })
    }

    /// A scale from `from`, about the element's center.
    #[must_use]
    pub fn Scale(from: f64) -> Transition {
        let from = if from.is_finite() { from.max(0.0) } else { 0.0 };
        Transition::of(Effects { scale: Some(from), ..Effects::default() })
    }

    const fn of(arriving: Effects) -> Transition {
        Transition { arriving, leaving: None }
    }

    /// This transition and `other` at once: a row that slides and fades.
    /// Where both give a slide or a scale, `other`'s wins.
    #[must_use]
    pub fn and(self, other: Transition) -> Transition {
        let leaving = match (self.leaving, other.leaving) {
            (None, None) => None,
            (one, two) => Some(one.unwrap_or(self.arriving).joined(two.unwrap_or(other.arriving))),
        };
        Transition { arriving: self.arriving.joined(other.arriving), leaving }
    }

    /// This transition, with `leaving` used when the element goes in
    /// place of this one reversed.
    #[must_use]
    pub fn leaving(self, leaving: Transition) -> Transition {
        Transition { arriving: self.arriving, leaving: Some(leaving.arriving) }
    }

    /// An opacity from 0 when the element arrives, and nothing when it
    /// goes, which is at once: a menu's or a popover's surface (section
    /// 19.1).
    pub(crate) fn fade_in() -> Transition {
        Transition { arriving: Transition::Fade.arriving, leaving: Some(Effects::default()) }
    }

    /// What an arriving element starts from.
    pub(crate) fn arriving(&self) -> Effects {
        self.arriving
    }

    /// What a leaving element goes to.
    pub(crate) fn leaving_effects(&self) -> Effects {
        self.leaving.unwrap_or(self.arriving)
    }
}

impl Effects {
    fn joined(self, other: Effects) -> Effects {
        Effects {
            fade: self.fade || other.fade,
            slide: other.slide.or(self.slide),
            grow: self.grow || other.grow,
            scale: other.scale.or(self.scale),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_joined_transition_has_both_effects_and_reverses_them_when_it_leaves() {
        let transition = Transition::SlideFrom(Edge::End).and(Transition::Fade);
        let arriving = transition.arriving();
        assert!(arriving.fade);
        assert_eq!(arriving.slide, Some(Edge::End));
        assert_eq!(transition.leaving_effects(), arriving);
    }

    #[test]
    fn a_leaving_transition_replaces_the_reversed_one() {
        let transition = Transition::Grow.leaving(Transition::Fade);
        assert!(transition.arriving().grow);
        let leaving = transition.leaving_effects();
        assert!(leaving.fade && !leaving.grow);
    }

    #[test]
    fn joining_keeps_each_side_s_leaving_transition() {
        let transition = Transition::Grow.leaving(Transition::Fade).and(Transition::Scale(0.5));
        let leaving = transition.leaving_effects();
        assert!(leaving.fade && !leaving.grow);
        assert_eq!(leaving.scale, Some(0.5));
    }

    #[test]
    fn a_fade_in_fades_an_arriving_element_and_takes_nothing_from_a_leaving_one() {
        let transition = Transition::fade_in();
        assert!(transition.arriving().fade);
        assert_eq!(transition.leaving_effects(), Effects::default());
    }

    #[test]
    fn a_scale_transition_from_a_negative_or_endless_factor_starts_from_nothing() {
        assert_eq!(Transition::Scale(-2.0).arriving().scale, Some(0.0));
        assert_eq!(Transition::Scale(f64::NAN).arriving().scale, Some(0.0));
        assert_eq!(Transition::Scale(0.8).arriving().scale, Some(0.8));
    }

    #[test]
    fn a_spring_out_of_range_is_clamped_as_the_render_thread_s() {
        let Motion::Spring(SpringMotion(spring)) = Motion::spring(-1.0, 7.0) else {
            panic!("a spring");
        };
        let clamped = render::Spring::new(-1.0, 7.0);
        assert_eq!((spring.response(), spring.damping()), (clamped.response(), clamped.damping()));
        assert_eq!(Motion::Medium.render(), render::Motion::Medium);
    }

    #[test]
    fn a_spring_of_values_that_are_not_numbers_takes_the_usual_one() {
        for (response, damping) in [(f64::NAN, f64::NAN), (f64::INFINITY, 0.5)] {
            let Motion::Spring(SpringMotion(spring)) = Motion::spring(response, damping) else {
                panic!("a spring");
            };
            assert_eq!(spring.response(), SPRING_RESPONSE);
            assert!(spring.damping().is_finite(), "{}", spring.damping());
        }
    }
}
