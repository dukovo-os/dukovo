// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::collections::HashSet;

use super::{ALL, Currency};

#[test]
fn the_list_is_in_order_of_the_codes_with_no_code_twice() {
    assert!(ALL.windows(2).all(|pair| pair[0].as_str() < pair[1].as_str()));
}

#[test]
fn every_code_is_three_capital_letters() {
    for currency in ALL {
        let code = currency.as_str();
        assert!(code.len() == 3 && code.bytes().all(|byte| byte.is_ascii_uppercase()), "{code}");
    }
}

#[test]
fn a_constant_is_the_currency_of_its_code() {
    assert_eq!(Currency::EUR.as_str(), "EUR");
    assert_eq!(Currency::code("EUR"), Some(Currency::EUR));
    for currency in ALL {
        assert_eq!(Currency::code(currency.as_str()), Some(*currency));
    }
}

#[test]
fn the_active_list_has_its_well_known_members() {
    for code in ["USD", "EUR", "GBP", "JPY", "CHF", "CNY", "INR", "BRL", "XCG", "ZWG", "XXX"] {
        assert!(Currency::code(code).is_some(), "{code}");
    }
    assert_eq!(ALL.len(), ALL.iter().copied().collect::<HashSet<_>>().len());
}

#[test]
fn a_code_withdrawn_from_the_standard_is_not_a_currency() {
    for code in ["BGN", "HRK", "CUC", "SLL", "ZWL", "ANG", "DEM", "FRF"] {
        assert_eq!(Currency::code(code), None, "{code}");
    }
}

#[test]
fn a_code_is_read_in_capitals_and_whole() {
    for text in ["", "eur", "Eur", "EU", "EURO", " EUR", "EUR ", "E\u{dc}R"] {
        assert_eq!(Currency::code(text), None, "{text:?}");
    }
}

#[test]
fn minor_units_follow_the_standard() {
    assert_eq!(Currency::EUR.minor_unit_digits(), Some(2));
    assert_eq!(Currency::USD.minor_unit_digits(), Some(2));
    assert_eq!(Currency::JPY.minor_unit_digits(), Some(0));
    assert_eq!(Currency::KRW.minor_unit_digits(), Some(0));
    assert_eq!(Currency::ISK.minor_unit_digits(), Some(0));
    assert_eq!(Currency::KWD.minor_unit_digits(), Some(3));
    assert_eq!(Currency::BHD.minor_unit_digits(), Some(3));
    assert_eq!(Currency::CLF.minor_unit_digits(), Some(4));
    assert_eq!(Currency::XAU.minor_unit_digits(), None);
    assert_eq!(Currency::XXX.minor_unit_digits(), None);
}

#[test]
fn a_currency_prints_as_its_code() {
    assert_eq!(Currency::GBP.to_string(), "GBP");
    assert_eq!(format!("{:>5}", Currency::GBP), "  GBP");
    assert_eq!(format!("{:?}", Currency::GBP), "Currency(GBP)");
}

#[test]
fn currencies_order_by_their_codes() {
    assert!(Currency::EUR < Currency::GBP);
    assert!(Currency::USD > Currency::GBP);
}
