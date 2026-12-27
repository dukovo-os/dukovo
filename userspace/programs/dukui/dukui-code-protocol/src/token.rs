// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a part of a text is, for the theme to color.

use std::ops::Range;

/// Makes [`Token`] with the number and the name of each.
macro_rules! tokens {
    ($($(#[$about:meta])* $token:ident = $number:literal, $name:literal;)*) => {
        /// What a part of a text is. A grammar's file names it by
        /// [`Token::name`], and the theme gives each its color.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        #[non_exhaustive]
        #[repr(u8)]
        pub enum Token {
            $($(#[$about])* $token = $number,)*
        }

        impl Token {
            /// Each of them, in the order of their numbers.
            pub const ALL: &[Token] = &[$(Token::$token),*];

            /// Its name in a grammar's file.
            #[must_use]
            pub fn name(self) -> &'static str {
                match self { $(Token::$token => $name,)* }
            }

            /// The one with this number.
            #[must_use]
            pub fn from_number(number: u8) -> Option<Token> {
                match number { $($number => Some(Token::$token),)* _ => None }
            }
        }
    };
}

tokens! {
    /// A remark for people.
    Comment = 1, "comment";
    /// A text.
    String = 2, "string";
    /// What stands for another character in a text, such as `\n`.
    Escape = 3, "escape";
    /// A number, a day or a time.
    Number = 4, "number";
    /// A value that the language names itself, such as `true`.
    Constant = 5, "constant";
    /// The name that a value is kept under: of a member, a setting, an
    /// attribute.
    Key = 6, "key";
    /// A word of the language itself.
    Keyword = 7, "keyword";
    /// A name that something is given: a variable, an anchor.
    Name = 8, "name";
    /// The name of a type.
    Type = 9, "type";
    /// The name of something that is called.
    Function = 10, "function";
    /// A sign that does something with values.
    Operator = 11, "operator";
    /// A sign that holds things apart or together.
    Punctuation = 12, "punctuation";
    /// What is told to the tool that reads the text: a tag, an annotation,
    /// the first line of a script.
    Directive = 13, "directive";
    /// A heading, or the name of a section.
    Heading = 14, "heading";
    /// Words that weigh more.
    Strong = 15, "strong";
    /// Words said with stress.
    Emphasis = 16, "emphasis";
    /// Words that no longer count.
    Struck = 17, "struck";
    /// Where something leads.
    Link = 18, "link";
    /// Code in a text.
    Code = 19, "code";
    /// A line that was added.
    Added = 20, "added";
    /// A line that was taken away.
    Removed = 21, "removed";
    /// A day and a time in a log.
    Time = 22, "time";
    /// The word by which a log says that something failed.
    Error = 23, "error";
    /// The word by which it says that something may be wrong.
    Warning = 24, "warning";
    /// The word by which it says that all is as it should be.
    Info = 25, "info";
    /// The word of a line that is for the program's makers.
    Debug = 26, "debug";
    /// A computer's address on a network.
    Address = 27, "address";
}

impl Token {
    /// The one that a grammar's file names so.
    #[must_use]
    pub fn named(name: &str) -> Option<Token> {
        Token::ALL.iter().copied().find(|token| token.name() == name)
    }
}

/// A part of a text, and what it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span {
    /// Its bytes in the text.
    pub range: Range<usize>,
    /// What it is.
    pub token: Token,
}
