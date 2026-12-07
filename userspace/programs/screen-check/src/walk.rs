// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The walk through one screen's check: what it tells the person
//! first, the pictures in turn, the question whether each was whole and
//! even, and, if not, what was wrong with them. The keys move through
//! it, and it ends in an answer.

use crate::pictures::Picture;

/// What a person saw that a screen should not show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flaw {
    /// Dots that stay dark or lit.
    Dots,
    /// Lines or bands.
    Lines,
    /// Color or brightness that is not even.
    Uneven,
    /// A picture cut off at an edge.
    Cut,
}

impl Flaw {
    /// The flaws, in the order they are asked.
    pub const ALL: [Flaw; 4] = [Flaw::Dots, Flaw::Lines, Flaw::Uneven, Flaw::Cut];

    /// The word a result's line has for the flaw.
    pub const fn word(self) -> &'static str {
        match self {
            Flaw::Dots => "dots",
            Flaw::Lines => "lines",
            Flaw::Uneven => "uneven",
            Flaw::Cut => "cut",
        }
    }

    /// The flaw as the person is asked it.
    pub const fn asked(self) -> &'static str {
        match self {
            Flaw::Dots => "Dots that stay dark or lit",
            Flaw::Lines => "Lines or bands",
            Flaw::Uneven => "Uneven color or brightness",
            Flaw::Cut => "A picture cut off at an edge",
        }
    }
}

/// How a screen's check ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    /// Every picture was whole and even.
    Whole,
    /// Some were not: what was seen, in the order of [`Flaw::ALL`].
    Flawed(Vec<Flaw>),
    /// The person skipped the screen.
    Skipped,
    /// The person ended the check.
    Left,
}

/// A key, as the walk takes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// Space or Enter: on.
    On,
    /// Backspace: back.
    Back,
    /// Esc: the check ends.
    End,
    /// A letter or a number the key types, a letter in lowercase.
    Typed(char),
}

/// Where in a screen's check the person is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// What the check is, and its keys.
    Start,
    /// A picture.
    Shows(Picture),
    /// Whether every picture was whole and even.
    Asks,
    /// What was wrong, with which flaws are marked so far.
    Which([bool; 4]),
}

/// What a key did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Went {
    /// Nothing: it is no key of this step.
    Nowhere,
    /// The screen shows something else now. With words, they are said
    /// to a person who uses the reader, on top of what the step says.
    Moved(Option<String>),
    /// The screen's check ended.
    Ended(Answer),
}

/// The walk through one screen's check.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Walk {
    step: Step,
}

impl Default for Walk {
    fn default() -> Walk {
        Walk::new()
    }
}

impl Walk {
    /// A walk at its start.
    pub const fn new() -> Walk {
        Walk { step: Step::Start }
    }

    /// Where the person is.
    pub const fn step(&self) -> Step {
        self.step
    }

    /// Goes to `step`.
    fn to(&mut self, step: Step) -> Went {
        self.step = step;
        Went::Moved(None)
    }

    /// Takes the key `key`.
    pub fn key(&mut self, key: Key) -> Went {
        if key == Key::End {
            return Went::Ended(Answer::Left);
        }
        match (self.step, key) {
            (Step::Start, Key::On) => self.to(Step::Shows(Picture::ALL[0])),
            (Step::Shows(picture), Key::On) => match after(picture) {
                Some(next) => self.to(Step::Shows(next)),
                None => self.to(Step::Asks),
            },
            (Step::Shows(picture), Key::Back) => match before(picture) {
                Some(last) => self.to(Step::Shows(last)),
                None => self.to(Step::Start),
            },
            (Step::Asks, Key::Typed('y')) => Went::Ended(Answer::Whole),
            (Step::Asks, Key::Typed('n')) => self.to(Step::Which([false; 4])),
            (Step::Asks, Key::Typed('s')) => Went::Ended(Answer::Skipped),
            (Step::Asks, Key::Back) => self.to(Step::Shows(Picture::ALL[Picture::ALL.len() - 1])),
            (Step::Which(mut marked), Key::Typed(number @ '1'..='4')) => {
                let index = number as usize - '1' as usize;
                marked[index] = !marked[index];
                self.step = Step::Which(marked);
                let now = if marked[index] { "marked" } else { "not marked" };
                Went::Moved(Some(format!("{}: {now}", Flaw::ALL[index].asked())))
            }
            (Step::Which(marked), Key::On) => {
                let flaws: Vec<Flaw> = Flaw::ALL
                    .into_iter()
                    .zip(marked)
                    .filter_map(|(flaw, is)| is.then_some(flaw))
                    .collect();
                if flaws.is_empty() {
                    // An answer of no with nothing wrong says nothing.
                    Went::Moved(Some("Mark what you saw first, with 1 to 4.".to_owned()))
                } else {
                    Went::Ended(Answer::Flawed(flaws))
                }
            }
            (Step::Which(_), Key::Back) => self.to(Step::Asks),
            _ => Went::Nowhere,
        }
    }
}

/// The picture shown after `picture`.
fn after(picture: Picture) -> Option<Picture> {
    let at = Picture::ALL.iter().position(|other| *other == picture)?;
    Picture::ALL.get(at + 1).copied()
}

/// The picture shown before `picture`.
fn before(picture: Picture) -> Option<Picture> {
    let at = Picture::ALL.iter().position(|other| *other == picture)?;
    Picture::ALL.get(at.checked_sub(1)?).copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A walk that has been through every picture, at the question.
    fn asked() -> Walk {
        let mut walk = Walk::new();
        for _ in 0..=Picture::ALL.len() {
            assert_eq!(walk.key(Key::On), Went::Moved(None));
        }
        assert_eq!(walk.step(), Step::Asks);
        walk
    }

    #[test]
    fn the_pictures_come_in_turn_and_then_the_question() {
        let mut walk = Walk::new();
        assert_eq!(walk.step(), Step::Start);
        let mut shown = Vec::new();
        while walk.step() != Step::Asks {
            assert_eq!(walk.key(Key::On), Went::Moved(None));
            if let Step::Shows(picture) = walk.step() {
                shown.push(picture);
            }
        }
        assert_eq!(shown, Picture::ALL);
        // Space goes no further than the question, which wants a letter.
        assert_eq!(walk.key(Key::On), Went::Nowhere);
        assert_eq!(walk.key(Key::Typed('x')), Went::Nowhere);
        assert_eq!(walk.key(Key::Typed('y')), Went::Ended(Answer::Whole));
    }

    #[test]
    fn backspace_goes_back_as_far_as_the_start() {
        let mut walk = asked();
        assert_eq!(walk.key(Key::Back), Went::Moved(None));
        assert_eq!(walk.step(), Step::Shows(Picture::Bars));
        assert_eq!(walk.key(Key::Back), Went::Moved(None));
        assert_eq!(walk.step(), Step::Shows(Picture::Grid));
        for _ in 0..Picture::ALL.len() - 1 {
            walk.key(Key::Back);
        }
        assert_eq!(walk.step(), Step::Start);
        assert_eq!(walk.key(Key::Back), Went::Nowhere);
    }

    #[test]
    fn a_screen_is_skipped_or_the_check_left() {
        assert_eq!(asked().key(Key::Typed('s')), Went::Ended(Answer::Skipped));
        // Esc ends the check wherever the person is.
        assert_eq!(Walk::new().key(Key::End), Went::Ended(Answer::Left));
        assert_eq!(asked().key(Key::End), Went::Ended(Answer::Left));
        let mut walk = asked();
        walk.key(Key::Typed('n'));
        assert_eq!(walk.key(Key::End), Went::Ended(Answer::Left));
    }

    #[test]
    fn what_was_wrong_is_marked_and_given_in_the_order_asked() {
        let mut walk = asked();
        assert_eq!(walk.key(Key::Typed('n')), Went::Moved(None));
        assert_eq!(walk.step(), Step::Which([false; 4]));
        // Nothing marked is no answer.
        let Went::Moved(Some(said)) = walk.key(Key::On) else { panic!("an answer of nothing") };
        assert_eq!(said, "Mark what you saw first, with 1 to 4.");
        assert_eq!(
            walk.key(Key::Typed('4')),
            Went::Moved(Some("A picture cut off at an edge: marked".to_owned()))
        );
        walk.key(Key::Typed('1'));
        walk.key(Key::Typed('2'));
        assert_eq!(
            walk.key(Key::Typed('2')),
            Went::Moved(Some("Lines or bands: not marked".to_owned()))
        );
        assert_eq!(walk.step(), Step::Which([true, false, false, true]));
        assert_eq!(walk.key(Key::Typed('5')), Went::Nowhere);
        assert_eq!(walk.key(Key::On), Went::Ended(Answer::Flawed(vec![Flaw::Dots, Flaw::Cut])));
    }

    #[test]
    fn backspace_leaves_what_was_wrong_for_the_question() {
        let mut walk = asked();
        walk.key(Key::Typed('n'));
        walk.key(Key::Typed('3'));
        assert_eq!(walk.key(Key::Back), Went::Moved(None));
        assert_eq!(walk.step(), Step::Asks);
        // Asked again, nothing is marked.
        walk.key(Key::Typed('n'));
        assert_eq!(walk.step(), Step::Which([false; 4]));
    }
}
