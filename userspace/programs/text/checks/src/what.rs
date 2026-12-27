// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a finding is and what a fix does, with the facts their sentences
//! name. The crate writes no sentences: the app says each through Fluent,
//! with the message [`What::id`] and the arguments [`What::facts`], whose
//! English is in `text-checks.ftl` beside this crate.

/// A fact that a sentence names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fact<'a> {
    /// Words from the file or from its schema, to be shown as they are.
    Words(&'a str),
    /// A count or a line, for the person's number format and plurals.
    Number(u64),
}

/// Writes an enum whose variants each name a Fluent message and the facts
/// that its sentence takes.
macro_rules! said {
    (
        $(#[$meta:meta])*
        pub enum $name:ident {
            $(
                $(#[$doc:meta])*
                $variant:ident $({ $($(#[$field_doc:meta])* $field:ident: $kind:ty),+ $(,)? })?
                    => $id:literal,
            )+
        }
    ) => {
        $(#[$meta])*
        #[derive(Clone, Debug, PartialEq, Eq)]
        pub enum $name {
            $( $(#[$doc])* $variant $({ $($(#[$field_doc])* $field: $kind),+ })?, )+
        }

        impl $name {
            /// Every message a variant is said with.
            pub const IDS: &'static [&'static str] = &[$($id),+];

            /// The Fluent message that says it.
            pub fn id(&self) -> &'static str {
                match self {
                    $( $name::$variant { .. } => $id, )+
                }
            }

            /// The arguments of the message, by name.
            pub fn facts(&self) -> Vec<(&'static str, Fact<'_>)> {
                match self {
                    $(
                        $name::$variant $({ $($field),+ })? =>
                            vec![$($((stringify!($field), $field.fact())),+)?],
                    )+
                }
            }
        }
    };
}

/// The kinds of values that facts have.
trait AsFact {
    fn fact(&self) -> Fact<'_>;
}

impl AsFact for String {
    fn fact(&self) -> Fact<'_> {
        Fact::Words(self)
    }
}

impl AsFact for usize {
    fn fact(&self) -> Fact<'_> {
        Fact::Number(*self as u64)
    }
}

impl AsFact for char {
    fn fact(&self) -> Fact<'_> {
        // Brackets and quotes alone are named as characters.
        Fact::Words(match self {
            '{' => "{",
            '}' => "}",
            '[' => "[",
            ']' => "]",
            '"' => "\"",
            '\'' => "'",
            _ => "?",
        })
    }
}

said! {
    /// What a finding is.
    pub enum What {
        /// Two items with no comma between them.
        CommaMissing {
            /// The item the comma belongs after.
            after: String,
        } => "comma-missing",
        /// A key with no colon before its value.
        ColonMissing {
            /// The key.
            key: String,
        } => "colon-missing",
        /// A key, a colon or a comma with no value after it.
        ValueMissing {
            /// What the value belongs after.
            after: String,
        } => "value-missing",
        /// A colon with no key before it.
        KeyMissing => "key-missing",
        /// A comma after the last item.
        CommaTrailing => "comma-trailing",
        /// A comma where an item belongs.
        CommaExtra => "comma-extra",
        /// A comment in a file of strict JSON.
        CommentInJson => "comment-in-json",
        /// A comment that opens and never closes.
        CommentNotClosed => "comment-not-closed",
        /// A string that opens and never closes.
        StringNotClosed => "string-not-closed",
        /// A backslash before what it cannot stand before.
        BadEscape {
            /// The backslash and what follows it.
            escape: String,
        } => "bad-escape",
        /// A line break, tab or other control character inside a string.
        ControlInString {
            /// The character's code, as `U+0009`.
            code: String,
        } => "control-in-string",
        /// A string in single quotes.
        SingleQuotes => "single-quotes",
        /// A string in the curly quotes of a word processor.
        CurlyQuotes => "curly-quotes",
        /// A comment that starts with the sign of another format.
        CommentSign {
            /// The sign that starts a comment here.
            sign: String,
            /// The one that stands here.
            found: String,
        } => "comment-sign",
        /// A key with no quotes.
        KeyNotQuoted {
            /// The key.
            name: String,
        } => "key-not-quoted",
        /// A word that is no value.
        NotAValue {
            /// The word.
            word: String,
        } => "not-a-value",
        /// A number written in a way JSON does not have.
        BadNumber {
            /// The number as written.
            number: String,
        } => "bad-number",
        /// A bracket or brace that is never closed.
        NotClosed {
            /// The character that would close it.
            closer: char,
            /// The line it opens on.
            line: usize,
        } => "not-closed",
        /// A closer of the other sort than the one that is open.
        CloserWrong {
            /// The closer that belongs here.
            expected: char,
            /// The one that stands here.
            found: char,
        } => "closer-wrong",
        /// A closer with nothing open.
        CloserExtra {
            /// The closer.
            found: char,
        } => "closer-extra",
        /// Something that cannot stand where it does.
        Unexpected {
            /// What stands there.
            found: String,
        } => "unexpected",
        /// A file or line with no value in it.
        Empty => "empty",
        /// More after the file's one value.
        ExtraAfterValue => "extra-after-value",
        /// An empty line in a file of one value a line.
        EmptyLine => "empty-line",
        /// A space that is not the space or tab that programs expect.
        OddSpace {
            /// The character's code, as `U+00A0`.
            code: String,
        } => "odd-space",
        /// A character that is not seen, or changes the order text is shown in.
        Hidden {
            /// The character's code, as `U+202E`.
            code: String,
        } => "hidden-character",
        /// Lines that end in different ways.
        MixedEndings {
            /// How many lines end otherwise than most do.
            count: usize,
        } => "mixed-endings",
        /// Lines that end with a carriage return alone.
        ReturnAlone => "return-alone",
        /// A file too large for the part of the check that keeps all of it in
        /// memory.
        TooLarge => "too-large",
        /// The same key twice in one object, table or section.
        KeyTwice {
            /// The key.
            name: String,
            /// The line of its first use.
            line: usize,
        } => "key-twice",
        /// A table defined twice, or both as a table and as a value.
        TableTwice {
            /// Its name.
            name: String,
            /// The line it is first defined on.
            line: usize,
        } => "table-twice",
        /// A key with no `=` after it.
        EqualsMissing {
            /// The key.
            key: String,
        } => "equals-missing",
        /// Text that is a value only in quotes.
        NotQuoted {
            /// The text.
            word: String,
        } => "not-quoted",
        /// A word whose meaning is written otherwise in this format, such as
        /// `True`.
        WrittenAs {
            /// The word.
            word: String,
            /// How it is written here.
            with: String,
        } => "written-as",
        /// A date or time that no calendar or clock has.
        BadDate {
            /// As written.
            date: String,
        } => "bad-date",
        /// A whole number beyond 64 bits.
        NumberTooLarge {
            /// As written.
            number: String,
        } => "number-too-large",
        /// A control character where none may be.
        ControlCharacter {
            /// The character's code.
            code: String,
        } => "control-character",
        /// A tab used to indent YAML.
        TabIndent => "tab-indent",
        /// A `: ` in a value that has no quotes.
        ColonInValue => "colon-in-value",
        /// A key with no space after its colon, which so far is part of a
        /// word.
        SpaceMissing {
            /// The key and what follows it.
            word: String,
        } => "space-missing",
        /// A line that does not fit the indentation of the lines around it.
        BadIndent => "bad-indent",
        /// A `[` or `{` whose items do not go on as they should.
        FlowBroken {
            /// What would close it.
            closer: char,
        } => "flow-broken",
        /// An alias of a name that no anchor has.
        UnknownAlias => "unknown-alias",
        /// What YAML cannot read here.
        NotYaml => "not-yaml",
        /// A value of another type than the schema wants.
        WrongType {
            /// The type it wants, as JSON Schema names it: `string`,
            /// `integer`, `number`, `boolean`, `object`, `array`, `null`.
            expected: String,
            /// Another type it takes, `none`, or `other` where it takes more
            /// than one other.
            or: String,
        } => "schema-wrong-type",
        /// An object without a key the schema requires.
        KeyRequired {
            /// The key.
            name: String,
        } => "schema-key-required",
        /// An object without any of the keys of which the schema requires one.
        OneRequired {
            /// The keys.
            names: String,
        } => "schema-one-required",
        /// A key the schema does not have.
        KeyUnknown {
            /// The key.
            name: String,
        } => "schema-key-unknown",
        /// A key the schema does not have, close to one it has.
        KeyMisspelled {
            /// The key.
            name: String,
            /// The one that was likely meant.
            meant: String,
        } => "schema-key-misspelled",
        /// A value that is none of those the schema lists.
        NotAllowed {
            /// Those it takes.
            allowed: String,
        } => "schema-not-allowed",
        /// A number below what the schema takes.
        NumberBelow {
            /// The limit.
            limit: String,
        } => "schema-number-below",
        /// A number at or below what the schema wants it above.
        NumberNotAbove {
            /// The limit.
            limit: String,
        } => "schema-number-not-above",
        /// A number above what the schema takes.
        NumberAbove {
            /// The limit.
            limit: String,
        } => "schema-number-above",
        /// A number at or above what the schema wants it below.
        NumberNotBelow {
            /// The limit.
            limit: String,
        } => "schema-number-not-below",
        /// A number that is no multiple of what the schema wants.
        NotMultiple {
            /// Of what.
            of: String,
        } => "schema-not-multiple",
        /// Text of fewer characters than the schema wants.
        TooShort {
            /// The fewest.
            least: usize,
        } => "schema-too-short",
        /// Text of more characters than the schema takes.
        TooLong {
            /// The most.
            most: usize,
        } => "schema-too-long",
        /// Text that does not have the form the schema wants.
        NotMatching {
            /// The regular expression it wants.
            pattern: String,
        } => "schema-not-matching",
        /// A list of fewer items than the schema wants.
        TooFewItems {
            /// The fewest.
            least: usize,
        } => "schema-too-few-items",
        /// A list of more items than the schema takes.
        TooManyItems {
            /// The most.
            most: usize,
        } => "schema-too-many-items",
        /// An object of fewer keys than the schema wants.
        TooFewKeys {
            /// The fewest.
            least: usize,
        } => "schema-too-few-keys",
        /// An object of more keys than the schema takes.
        TooManyKeys {
            /// The most.
            most: usize,
        } => "schema-too-many-keys",
        /// An item twice in a list whose items must differ.
        ItemTwice => "schema-item-twice",
        /// A list that lacks an item of a form that it must hold.
        ItemMissing => "schema-item-missing",
        /// A value of none of the forms the schema takes.
        NoFormFits => "schema-no-form-fits",
        /// A value of more than one form where one must be meant.
        SeveralFormsFit => "schema-several-forms-fit",
        /// A value the schema says may not be here.
        Forbidden => "schema-forbidden",
        /// A TOML date where the schema wants text.
        DateNotText => "date-not-text",
        /// The schema took longer than a second to check with.
        SchemaTooSlow => "schema-too-slow",
        /// A plain `no`, `on` or their kin, which older programs read as
        /// true or false.
        OldBool {
            /// The word.
            word: String,
        } => "old-bool",
        /// A plain number with a zero in front, which older programs read in
        /// base 8 or as text.
        OldOctal {
            /// The number.
            number: String,
        } => "old-octal",
        /// Arrays or tables nested further than a reader follows them.
        TooDeep => "too-deep",
    }
}

said! {
    /// What a fix does, for the words on its button.
    pub enum FixKind {
        /// Puts a missing comma in.
        AddComma => "fix-add-comma",
        /// Puts a missing colon in.
        AddColon => "fix-add-colon",
        /// Takes a comma out.
        RemoveComma => "fix-remove-comma",
        /// Takes the comments out.
        RemoveComments => "fix-remove-comments",
        /// Puts a space in.
        AddSpace => "fix-add-space",
        /// Puts a missing quote in.
        AddQuote => "fix-add-quote",
        /// Puts the text in quotes.
        Quote => "fix-quote",
        /// Takes out the quotes around a number, or around true or false.
        Unquote => "fix-unquote",
        /// Puts a missing `=` in.
        AddEquals => "fix-add-equals",
        /// Writes the string in double quotes.
        DoubleQuotes => "fix-double-quotes",
        /// Puts the key in quotes.
        QuoteKey => "fix-quote-key",
        /// Writes the character as its escape.
        Escape => "fix-escape",
        /// Writes another word or name instead.
        Replace {
            /// What is written.
            with: String,
        } => "fix-replace",
        /// Puts the missing closer in.
        Close {
            /// The closer.
            closer: char,
        } => "fix-close",
        /// Takes the characters out.
        Remove => "fix-remove",
        /// Puts a plain space where an odd one is.
        PlainSpace => "fix-plain-space",
        /// Indents with spaces where tabs do.
        UseSpaces => "fix-use-spaces",
        /// Ends every line the way most lines end.
        SameEndings => "fix-same-endings",
    }
}

/// `words` as a sentence shows them: one line, cut where it grows long.
pub(crate) fn excerpt(words: &str) -> String {
    const SHOWN: usize = 40;
    // No more is looked at than is shown: `words` may be a whole file, and
    // this is asked for each of its many values.
    let mut chars = words.char_indices();
    let end = chars.by_ref().take(SHOWN).find(|&(_, c)| matches!(c, '\n' | '\r')).map(|(at, _)| at);
    match end.or_else(|| chars.next().map(|(at, _)| at)) {
        Some(end) => format!("{}…", &words[..end]),
        None => words.to_string(),
    }
}

/// `code` as a sentence names a character: `U+00A0`.
pub(crate) fn code_of(code: char) -> String {
    format!("U+{:04X}", u32::from(code))
}
