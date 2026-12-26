// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! [`Currency`], an ISO 4217 code with the number of digits its minor unit
//! has (section 14.6 of the design). A `NumberFormat::currency` shows an
//! amount in it, and the digits say how many places the amount has.

use std::fmt;

/// Names an ISO 4217 currency: `Currency::EUR`, or one read from data with
/// [`Currency::code`]. Every code of ISO 4217's active list has a
/// constant, funds codes, metals and `XXX` included.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Currency {
    code: &'static str,
    minor_unit_digits: Option<u8>,
}

impl Currency {
    const fn new(code: &'static str, minor_unit_digits: Option<u8>) -> Currency {
        Currency { code, minor_unit_digits }
    }

    /// The currency whose three-letter code is `code`, in capitals as ISO
    /// 4217 writes it. `None` for any other text, and for a code that
    /// ISO 4217 has withdrawn.
    #[must_use]
    pub fn code(code: &str) -> Option<Currency> {
        let found = ALL.binary_search_by_key(&code, |currency| currency.code).ok()?;
        Some(ALL[found])
    }

    /// The code: `"EUR"`.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        self.code
    }

    /// The digits after the point of the currency's minor unit: 2 for
    /// `EUR`, 0 for `JPY`, 3 for `KWD`. `None` for the codes ISO 4217 gives
    /// no minor unit (`XAU`, `XDR`, `XXX`).
    #[must_use]
    pub fn minor_unit_digits(self) -> Option<u8> {
        self.minor_unit_digits
    }
}

impl fmt::Debug for Currency {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Currency({})", self.code)
    }
}

impl fmt::Display for Currency {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.pad(self.code)
    }
}

/// Declares a constant for each currency and `ALL`, in the order given,
/// which is the order of the codes, so `Currency::code` can search it.
macro_rules! currencies {
    ($($(#[$doc:meta])* $code:ident => $digits:expr,)*) => {
        impl Currency {
            $(
                $(#[$doc])*
                pub const $code: Currency = Currency::new(stringify!($code), $digits);
            )*
        }

        const ALL: &[Currency] = &[$(Currency::$code),*];
    };
}

// The codes and names are those of Debian's iso-codes 4.16.0
// (`iso_4217.json`, January 2024), generated into this block on 2026-12-19
// with the amendments since applied by hand: BGN, CUC, HRK, SLL, ZWL and
// ANG are withdrawn, and XCG and ZWG took the place of ANG and ZWL. The
// minor units are ISO 4217's list one. The block is replaced whole from
// the registration authority's list-one.xml when an amendment changes it.
currencies! {
    /// UAE Dirham.
    AED => Some(2),
    /// Afghani.
    AFN => Some(2),
    /// Lek.
    ALL => Some(2),
    /// Armenian Dram.
    AMD => Some(2),
    /// Kwanza.
    AOA => Some(2),
    /// Argentine Peso.
    ARS => Some(2),
    /// Australian Dollar.
    AUD => Some(2),
    /// Aruban Florin.
    AWG => Some(2),
    /// Azerbaijan Manat.
    AZN => Some(2),
    /// Convertible Mark.
    BAM => Some(2),
    /// Barbados Dollar.
    BBD => Some(2),
    /// Taka.
    BDT => Some(2),
    /// Bahraini Dinar.
    BHD => Some(3),
    /// Burundi Franc.
    BIF => Some(0),
    /// Bermudian Dollar.
    BMD => Some(2),
    /// Brunei Dollar.
    BND => Some(2),
    /// Boliviano.
    BOB => Some(2),
    /// Mvdol.
    BOV => Some(2),
    /// Brazilian Real.
    BRL => Some(2),
    /// Bahamian Dollar.
    BSD => Some(2),
    /// Ngultrum.
    BTN => Some(2),
    /// Pula.
    BWP => Some(2),
    /// Belarusian Ruble.
    BYN => Some(2),
    /// Belize Dollar.
    BZD => Some(2),
    /// Canadian Dollar.
    CAD => Some(2),
    /// Congolese Franc.
    CDF => Some(2),
    /// WIR Euro.
    CHE => Some(2),
    /// Swiss Franc.
    CHF => Some(2),
    /// WIR Franc.
    CHW => Some(2),
    /// Unidad de Fomento.
    CLF => Some(4),
    /// Chilean Peso.
    CLP => Some(0),
    /// Yuan Renminbi.
    CNY => Some(2),
    /// Colombian Peso.
    COP => Some(2),
    /// Unidad de Valor Real.
    COU => Some(2),
    /// Costa Rican Colon.
    CRC => Some(2),
    /// Cuban Peso.
    CUP => Some(2),
    /// Cabo Verde Escudo.
    CVE => Some(2),
    /// Czech Koruna.
    CZK => Some(2),
    /// Djibouti Franc.
    DJF => Some(0),
    /// Danish Krone.
    DKK => Some(2),
    /// Dominican Peso.
    DOP => Some(2),
    /// Algerian Dinar.
    DZD => Some(2),
    /// Egyptian Pound.
    EGP => Some(2),
    /// Nakfa.
    ERN => Some(2),
    /// Ethiopian Birr.
    ETB => Some(2),
    /// Euro.
    EUR => Some(2),
    /// Fiji Dollar.
    FJD => Some(2),
    /// Falkland Islands Pound.
    FKP => Some(2),
    /// Pound Sterling.
    GBP => Some(2),
    /// Lari.
    GEL => Some(2),
    /// Ghana Cedi.
    GHS => Some(2),
    /// Gibraltar Pound.
    GIP => Some(2),
    /// Dalasi.
    GMD => Some(2),
    /// Guinean Franc.
    GNF => Some(0),
    /// Quetzal.
    GTQ => Some(2),
    /// Guyana Dollar.
    GYD => Some(2),
    /// Hong Kong Dollar.
    HKD => Some(2),
    /// Lempira.
    HNL => Some(2),
    /// Gourde.
    HTG => Some(2),
    /// Forint.
    HUF => Some(2),
    /// Rupiah.
    IDR => Some(2),
    /// New Israeli Sheqel.
    ILS => Some(2),
    /// Indian Rupee.
    INR => Some(2),
    /// Iraqi Dinar.
    IQD => Some(3),
    /// Iranian Rial.
    IRR => Some(2),
    /// Iceland Krona.
    ISK => Some(0),
    /// Jamaican Dollar.
    JMD => Some(2),
    /// Jordanian Dinar.
    JOD => Some(3),
    /// Yen.
    JPY => Some(0),
    /// Kenyan Shilling.
    KES => Some(2),
    /// Som.
    KGS => Some(2),
    /// Riel.
    KHR => Some(2),
    /// Comorian Franc.
    KMF => Some(0),
    /// North Korean Won.
    KPW => Some(2),
    /// Won.
    KRW => Some(0),
    /// Kuwaiti Dinar.
    KWD => Some(3),
    /// Cayman Islands Dollar.
    KYD => Some(2),
    /// Tenge.
    KZT => Some(2),
    /// Lao Kip.
    LAK => Some(2),
    /// Lebanese Pound.
    LBP => Some(2),
    /// Sri Lanka Rupee.
    LKR => Some(2),
    /// Liberian Dollar.
    LRD => Some(2),
    /// Loti.
    LSL => Some(2),
    /// Libyan Dinar.
    LYD => Some(3),
    /// Moroccan Dirham.
    MAD => Some(2),
    /// Moldovan Leu.
    MDL => Some(2),
    /// Malagasy Ariary.
    MGA => Some(2),
    /// Denar.
    MKD => Some(2),
    /// Kyat.
    MMK => Some(2),
    /// Tugrik.
    MNT => Some(2),
    /// Pataca.
    MOP => Some(2),
    /// Ouguiya.
    MRU => Some(2),
    /// Mauritius Rupee.
    MUR => Some(2),
    /// Rufiyaa.
    MVR => Some(2),
    /// Malawi Kwacha.
    MWK => Some(2),
    /// Mexican Peso.
    MXN => Some(2),
    /// Mexican Unidad de Inversion (UDI).
    MXV => Some(2),
    /// Malaysian Ringgit.
    MYR => Some(2),
    /// Mozambique Metical.
    MZN => Some(2),
    /// Namibia Dollar.
    NAD => Some(2),
    /// Naira.
    NGN => Some(2),
    /// Cordoba Oro.
    NIO => Some(2),
    /// Norwegian Krone.
    NOK => Some(2),
    /// Nepalese Rupee.
    NPR => Some(2),
    /// New Zealand Dollar.
    NZD => Some(2),
    /// Rial Omani.
    OMR => Some(3),
    /// Balboa.
    PAB => Some(2),
    /// Sol.
    PEN => Some(2),
    /// Kina.
    PGK => Some(2),
    /// Philippine Peso.
    PHP => Some(2),
    /// Pakistan Rupee.
    PKR => Some(2),
    /// Zloty.
    PLN => Some(2),
    /// Guarani.
    PYG => Some(0),
    /// Qatari Rial.
    QAR => Some(2),
    /// Romanian Leu.
    RON => Some(2),
    /// Serbian Dinar.
    RSD => Some(2),
    /// Russian Ruble.
    RUB => Some(2),
    /// Rwanda Franc.
    RWF => Some(0),
    /// Saudi Riyal.
    SAR => Some(2),
    /// Solomon Islands Dollar.
    SBD => Some(2),
    /// Seychelles Rupee.
    SCR => Some(2),
    /// Sudanese Pound.
    SDG => Some(2),
    /// Swedish Krona.
    SEK => Some(2),
    /// Singapore Dollar.
    SGD => Some(2),
    /// Saint Helena Pound.
    SHP => Some(2),
    /// Leone.
    SLE => Some(2),
    /// Somali Shilling.
    SOS => Some(2),
    /// Surinam Dollar.
    SRD => Some(2),
    /// South Sudanese Pound.
    SSP => Some(2),
    /// Dobra.
    STN => Some(2),
    /// El Salvador Colon.
    SVC => Some(2),
    /// Syrian Pound.
    SYP => Some(2),
    /// Lilangeni.
    SZL => Some(2),
    /// Baht.
    THB => Some(2),
    /// Somoni.
    TJS => Some(2),
    /// Turkmenistan New Manat.
    TMT => Some(2),
    /// Tunisian Dinar.
    TND => Some(3),
    /// Pa’anga.
    TOP => Some(2),
    /// Turkish Lira.
    TRY => Some(2),
    /// Trinidad and Tobago Dollar.
    TTD => Some(2),
    /// New Taiwan Dollar.
    TWD => Some(2),
    /// Tanzanian Shilling.
    TZS => Some(2),
    /// Hryvnia.
    UAH => Some(2),
    /// Uganda Shilling.
    UGX => Some(0),
    /// US Dollar.
    USD => Some(2),
    /// US Dollar (Next day).
    USN => Some(2),
    /// Uruguay Peso en Unidades Indexadas (UI).
    UYI => Some(0),
    /// Peso Uruguayo.
    UYU => Some(2),
    /// Unidad Previsional.
    UYW => Some(4),
    /// Uzbekistan Sum.
    UZS => Some(2),
    /// Bolívar Soberano.
    VED => Some(2),
    /// Bolívar Soberano.
    VES => Some(2),
    /// Dong.
    VND => Some(0),
    /// Vatu.
    VUV => Some(0),
    /// Tala.
    WST => Some(2),
    /// CFA Franc BEAC.
    XAF => Some(0),
    /// Silver.
    XAG => None,
    /// Gold.
    XAU => None,
    /// Bond Markets Unit European Composite Unit (EURCO).
    XBA => None,
    /// Bond Markets Unit European Monetary Unit (E.M.U.-6).
    XBB => None,
    /// Bond Markets Unit European Unit of Account 9 (E.U.A.-9).
    XBC => None,
    /// Bond Markets Unit European Unit of Account 17 (E.U.A.-17).
    XBD => None,
    /// East Caribbean Dollar.
    XCD => Some(2),
    /// Caribbean Guilder.
    XCG => Some(2),
    /// SDR (Special Drawing Right).
    XDR => None,
    /// CFA Franc BCEAO.
    XOF => Some(0),
    /// Palladium.
    XPD => None,
    /// CFP Franc.
    XPF => Some(0),
    /// Platinum.
    XPT => None,
    /// Sucre.
    XSU => None,
    /// Codes specifically reserved for testing purposes.
    XTS => None,
    /// ADB Unit of Account.
    XUA => None,
    /// The codes assigned for transactions where no currency is involved.
    XXX => None,
    /// Yemeni Rial.
    YER => Some(2),
    /// Rand.
    ZAR => Some(2),
    /// Zambian Kwacha.
    ZMW => Some(2),
    /// Zimbabwe Gold.
    ZWG => Some(2),
}

#[cfg(test)]
mod tests;
