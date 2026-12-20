// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Numbers a person edits (section 14.6 of the design): [`Decimal`], the
//! exact number for amounts of money, [`Currency`], and [`NumberFormat`],
//! which says how a number field shows its value and which values it
//! accepts. [`Number`] is what a field's value type implements.
//!
//! The person's own separators and digits are the formatter's: the field
//! turns the text into plain ASCII digits with `format`, and
//! [`Number::parse_plain`] reads it. A refused value's reason is a
//! message with the ID `dukui-number-*`, which the field shows through
//! `format::number`. Units (`NumberFormat::unit`) come with measures in
//! Phase 27.

mod currency;
mod decimal;
mod number_format;
mod value;
mod wide;

pub use currency::Currency;
pub use decimal::{Decimal, ParseDecimalError};
pub use number_format::{NumberError, NumberFormat, NumberStyle};
pub use value::Number;
