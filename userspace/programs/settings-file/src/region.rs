// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How a person writes the time, the date and the week: as their country
//! does, until they choose (ADR 1212).
//!
//! The country is that of the computer's time zone: the link at
//! [`LOCALTIME`] names the zone, and the zone database's own table of
//! zones by country ([`country_of`]) names the country. [`Formats::of`]
//! puts the country's habits below what the person chose, which is
//! `region` in windowd.json(5) ([`Region`]), and [`Formats::tag`] writes
//! them as one BCP 47 tag, which is what programs are told.
//!
//! The habits of the countries are those of the Unicode CLDR 49: whether
//! the clock has 12 or 24 hours, the first day of the week, and the order
//! of a date in digits in the official language most of its people speak.
//! The lists here are of the countries that differ from the most.

use std::fs;
use std::path::Path;

use serde_json::Value;

use crate::{Reading, read};

/// The link that names the computer's time zone, by where it leads.
pub const LOCALTIME: &str = "/system/settings/localtime";

/// The time zone database.
pub const DATABASE: &str = "/system/resources/zoneinfo";

/// Where programs for Linux have it, which leads to [`DATABASE`]. A link
/// may name it too.
const DATABASE_OF_LINUX: &str = "/usr/share/zoneinfo";

/// The database's tables of zones by country, in the order they are asked.
/// The first has a line for each zone that differs from all others since
/// 1970, with the country of its largest city first; the second a line for
/// each country's own name of its zone, as Europe/Stockholm is Sweden's of
/// Europe/Berlin.
const TABLES: [&str; 2] = ["zone1970.tab", "zone.tab"];

/// The longest a BCP 47 tag may be, which RFC 5646 recommends for
/// storage.
const TAG_MOST: usize = 35;

/// The countries whose clocks have 12 hours.
const TWELVE_HOURS: &str = "AE AG AL AS AU BB BD BH BM BN BO BS BT CA CO CR CU CY DJ DM DO DZ \
    EC EG EH ER ET FJ FM GD GH GM GR GT GU GY HK HN IN IQ JM JO KH KI KN KP KR KW KY LB LC LR LS \
    LY MH MO MP MR MW MX MY NA NI NZ OM PA PE PG PH PK PR PS PW QA SA SB SD SG SL SO SS SV SY SZ \
    TC TD TN TO TT TW US VC VE VG VI VU WS YE";

/// The countries whose week begins on a Sunday, a Saturday or a Friday.
const FROM_SUNDAY: &str = "AG AS BD BR BS BT BW BZ CA CO DM DO ET GT GU HK HN ID IL IN IS JM JP \
    KE KH KR LA MH MM MO MT MX MZ NI NP PA PE PH PK PR PT PY SA SG SV TH TT TW US VE VI WS YE ZA \
    ZW";
const FROM_SATURDAY: &str = "AF BH DJ DZ EG IQ IR JO KW LY OM QA SD SY";
const FROM_FRIDAY: &str = "MV";

/// The countries that write the month first, and the year first.
const MONTH_FIRST: &str = "AS ER GU MH MP PA PH PR US VI";
const YEAR_FIRST: &str = "AF BT CA CN GL HU IR JP KP KR LK LS LT MG MN NP RW SE TW ZA ZW";

/// The languages that write the month first, and the year first, where a
/// locale names no country.
const MONTH_FIRST_IN: &str = "en fil";
const YEAR_FIRST_IN: &str = "dz eu fa hu ja ko lt mg mn ne rw si sv zh";

/// The variables that name the locale of a session's formats, the one that
/// goes before the others first.
const OF_A_SESSION: [&str; 4] = ["LC_ALL", "LC_TIME", "LC_NUMERIC", "LANG"];

/// The hours of a clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hours {
    /// 9:41 PM.
    Twelve,
    /// 21:41.
    TwentyFour,
}

impl Hours {
    /// The word for each, as the file has them.
    pub const WORDS: [(&str, Hours); 2] = [("12", Hours::Twelve), ("24", Hours::TwentyFour)];
}

/// The order of a date in digits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DateOrder {
    /// 12/9/2026 on the ninth of December.
    MonthFirst,
    /// 9/12/2026.
    DayFirst,
    /// 2026-12-09.
    YearFirst,
}

impl DateOrder {
    /// The word for each, as the file has them.
    pub const WORDS: [(&str, DateOrder); 3] = [
        ("month-first", DateOrder::MonthFirst),
        ("day-first", DateOrder::DayFirst),
        ("year-first", DateOrder::YearFirst),
    ];
}

/// A day that a week can begin on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "the days of the week are named for what they are")]
pub enum Day {
    Monday,
    Tuesday,
    Wednesday,
    Thursday,
    Friday,
    Saturday,
    Sunday,
}

impl Day {
    /// The word for each, as the file has them. The first three letters
    /// are the locale extension's.
    pub const WORDS: [(&str, Day); 7] = [
        ("monday", Day::Monday),
        ("tuesday", Day::Tuesday),
        ("wednesday", Day::Wednesday),
        ("thursday", Day::Thursday),
        ("friday", Day::Friday),
        ("saturday", Day::Saturday),
        ("sunday", Day::Sunday),
    ];
}

/// Whether `tag` is a BCP 47 tag as far as the desktop looks: ASCII
/// letters and digits in parts of up to eight, joined by hyphens, the
/// first all letters.
pub fn is_tag(tag: &str) -> bool {
    let mut parts = tag.split('-');
    let first = parts.next().is_some_and(|part| {
        (2..=8).contains(&part.len()) && part.bytes().all(|byte| byte.is_ascii_alphabetic())
    });
    let rest = parts.all(|part| {
        (1..=8).contains(&part.len()) && part.bytes().all(|byte| byte.is_ascii_alphanumeric())
    });
    first && rest && tag.len() <= TAG_MOST
}

/// The tag of the POSIX locale name `name` (`en_US.UTF-8@euro` is
/// `en-US`): none for the C locale, which says nothing of a language.
#[must_use]
pub fn tag_of_locale(name: &str) -> Option<String> {
    let base = name.split(['.', '@']).next().unwrap_or_default();
    let tag = base.replace('_', "-");
    (!matches!(tag.as_str(), "" | "C" | "POSIX") && is_tag(&tag)).then_some(tag)
}

/// The locale whose formats a session has that names one, where `get` reads
/// its environment. They are the person's who chose none.
#[must_use]
pub fn formats_of_session(get: &dyn Fn(&str) -> Option<String>) -> Option<String> {
    OF_A_SESSION.iter().filter_map(|name| get(name)).find_map(|value| tag_of_locale(&value))
}

/// Whether `part` of a tag or of a table is a country's code: two letters,
/// or three digits for a part of the world.
fn is_country(part: &str) -> bool {
    let all = |is: fn(&u8) -> bool| part.as_bytes().iter().all(is);
    (part.len() == 2 && all(u8::is_ascii_alphabetic))
        || (part.len() == 3 && all(u8::is_ascii_digit))
}

/// The language, the script if it is said, and the country if it is, of
/// the tag `tag`. What follows them, a variant or an extension, says
/// nothing here.
fn parts_of(tag: &str) -> (&str, Option<&str>, Option<&str>) {
    let mut parts = tag.split('-').peekable();
    let language = parts.next().unwrap_or_default();
    let script = parts
        .next_if(|part| part.len() == 4 && part.bytes().all(|byte| byte.is_ascii_alphabetic()));
    (language, script, parts.next_if(|part| is_country(part)))
}

/// The locale of the parts [`parts_of`] gives.
fn joined((language, script, country): (&str, Option<&str>, Option<&str>)) -> String {
    let parts = [Some(language), script, country];
    parts.into_iter().flatten().collect::<Vec<_>>().join("-")
}

/// What a person chose of how they write the time and the date: `region`
/// in windowd.json(5). What they left out is their country's.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Region {
    /// The locale whose formats they have, such as `en-US`.
    pub formats: Option<String>,
    /// The hours of their clocks.
    pub hours: Option<Hours>,
    /// The order of a date in digits.
    pub date: Option<DateOrder>,
    /// The day their week begins on.
    pub first_day: Option<Day>,
}

impl Region {
    /// Lays `value`, what a file has at `group`, over these. A key that is
    /// wrong stays as it was.
    pub fn lay(&mut self, reading: &mut Reading<'_>, group: &str, value: &Value) {
        let Some(entries) = reading.object(group, value) else { return };
        for (name, value) in entries {
            let key = &format!("{group}.{name}");
            match name.as_str() {
                "formats" => match value.as_str().filter(|tag| is_tag(tag)) {
                    Some(tag) => self.formats = Some(tag.to_owned()),
                    None => reading
                        .complain(key, format_args!("is {value}, not a locale such as \"en-US\"")),
                },
                "hours" => self.hours = reading.word(key, value, &Hours::WORDS).or(self.hours),
                "date" => self.date = reading.word(key, value, &DateOrder::WORDS).or(self.date),
                "first_day" => {
                    self.first_day = reading.word(key, value, &Day::WORDS).or(self.first_day);
                }
                _ => reading.complain(key, "is not a setting windowd knows"),
            }
        }
    }
}

/// The name of the time zone that the link `localtime` names, such as
/// `Europe/Berlin`, whichever name of the database it leads to. A link
/// that is missing or leads elsewhere names none.
pub fn zone_of(localtime: &Path) -> Option<String> {
    let target = fs::read_link(localtime).ok()?;
    let zone =
        [DATABASE, DATABASE_OF_LINUX].iter().find_map(|folder| target.strip_prefix(folder).ok())?;
    let zone = zone.to_str()?;
    let word = |part: &str| {
        part.bytes().any(|byte| byte != b'.')
            && part.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"+-_.".contains(&byte))
    };
    zone.split('/').all(word).then(|| zone.to_owned())
}

/// The first country of the line for `zone` in `table`, one of [`TABLES`]:
/// lines of the countries' codes, the place, the zone and a comment, with
/// tabs between them.
fn country_in(table: &str, zone: &str) -> Option<String> {
    let lines = table.lines().filter(|line| !line.starts_with('#'));
    let codes = lines.filter_map(|line| {
        let mut fields = line.split('\t');
        let codes = fields.next()?;
        (fields.nth(1)? == zone).then_some(codes)
    });
    let country = codes.filter_map(|codes| codes.split(',').next()).find(|code| is_country(code));
    country.map(str::to_ascii_uppercase)
}

/// The country of the time zone `zone`, as the tables of the time zone
/// database `database` have it: that of the zone's largest city where
/// more than one country has the zone, and none for UTC and the zones
/// that are only an offset. An old name, as US/Eastern is, has the
/// country of the zone it leads to.
pub fn country_of(database: &Path, zone: &str) -> Option<String> {
    let tables = TABLES.map(|table| read(&database.join(table)).ok().flatten());
    let listed = |zone: &str| tables.iter().flatten().find_map(|table| country_in(table, zone));
    listed(zone).or_else(|| {
        let folder = fs::canonicalize(database).ok()?;
        let leads_to = fs::canonicalize(folder.join(zone)).ok()?;
        listed(leads_to.strip_prefix(folder).ok()?.to_str()?)
    })
}

/// Whether `country` is one of `countries`.
fn among(countries: &str, country: &str) -> bool {
    countries.split(' ').any(|one| one.eq_ignore_ascii_case(country))
}

/// How a person writes the time and the date, with nothing left out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Formats {
    /// The locale, whose words and signs a time and a date are written
    /// with: a language, a script if it is said, and mostly a country.
    pub locale: String,
    /// The hours of their clocks.
    pub hours: Hours,
    /// The day their week begins on.
    pub first_day: Day,
    /// The order of a date in digits, if it is not the locale's own.
    pub date: Option<DateOrder>,
    /// Whether sizes of files and drives count in steps of 1,024, which is
    /// `units` in files.json(5).
    pub in_1024s: bool,
}

impl Formats {
    /// The formats of a person who chose `region`, whose first language is
    /// `language`, at a computer whose time zone is in `country`. A
    /// computer on UTC has none, and there the formats are those of ISO
    /// 8601: 24 hours, the week from Monday and the year first.
    ///
    /// A locale the person chose is of a country itself, and its habits go
    /// before those of the computer's.
    pub fn of(region: &Region, language: &str, country: Option<&str>) -> Formats {
        let chosen = region.formats.as_deref().map(parts_of);
        let habits_of = chosen.and_then(|(.., own)| own).or(country);
        let (hours, first_day, order) = match habits_of {
            None => (Hours::TwentyFour, Day::Monday, DateOrder::YearFirst),
            Some(country) => (
                if among(TWELVE_HOURS, country) { Hours::Twelve } else { Hours::TwentyFour },
                match () {
                    () if among(FROM_SUNDAY, country) => Day::Sunday,
                    () if among(FROM_SATURDAY, country) => Day::Saturday,
                    () if among(FROM_FRIDAY, country) => Day::Friday,
                    () => Day::Monday,
                },
                match () {
                    () if among(MONTH_FIRST, country) => DateOrder::MonthFirst,
                    () if among(YEAR_FIRST, country) => DateOrder::YearFirst,
                    () => DateOrder::DayFirst,
                },
            ),
        };
        // The language of the person need not be the country's, and a
        // locale of the two, as English in Germany, need not be one whose
        // dates are written as the country's are.
        let theirs = parts_of(language);
        let (locale, order) = match chosen {
            Some(chosen) => (joined(chosen), None),
            None => (joined((theirs.0, theirs.1, country.or(theirs.2))), Some(order)),
        };
        Formats {
            locale,
            hours: region.hours.unwrap_or(hours),
            first_day: region.first_day.unwrap_or(first_day),
            date: region.date.or(order),
            in_1024s: false,
        }
    }

    /// The order of a date in digits, the locale's own too.
    #[must_use]
    pub fn order(&self) -> DateOrder {
        let (language, _, country) = parts_of(&self.locale);
        let (month_first, year_first, one) = match country {
            Some(country) => (MONTH_FIRST, YEAR_FIRST, country),
            None => (MONTH_FIRST_IN, YEAR_FIRST_IN, language),
        };
        self.date.unwrap_or(match () {
            () if among(month_first, one) => DateOrder::MonthFirst,
            () if among(year_first, one) => DateOrder::YearFirst,
            () => DateOrder::DayFirst,
        })
    }

    /// The formats as one BCP 47 tag: the locale with its extensions for
    /// the hours of the clock and the first day of the week, such as
    /// `en-US-u-hc-h12-fw-sun`. The extensions have none for the order of
    /// a date and for sizes in steps of 1,024, so these are in the part for
    /// private use, at the end: `x` with `mdy`, `dmy` or `ymd`, and with
    /// `kib`.
    pub fn tag(&self) -> String {
        let hours = match self.hours {
            Hours::Twelve => "h12",
            Hours::TwentyFour => "h23",
        };
        let day = Day::WORDS.iter().find(|(_, day)| *day == self.first_day);
        let day = day.map_or("mon", |(word, _)| &word[..3]);
        let date = self.date.map(|date| match date {
            DateOrder::MonthFirst => "-mdy",
            DateOrder::DayFirst => "-dmy",
            DateOrder::YearFirst => "-ymd",
        });
        let own = [date, self.in_1024s.then_some("-kib")].into_iter().flatten().collect::<String>();
        let own = if own.is_empty() { own } else { format!("-x{own}") };
        format!("{}-u-hc-{hours}-fw-{day}{own}", self.locale)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::os::unix::fs::symlink;

    use serde_json::json;

    use super::*;

    /// Lines of the tables of tzdata 2026f.
    const ZONE_1970: &str = "\
# tzdb timezone descriptions
#country-
#codes\tcoordinates\tTZ\tcomments
AU\t-3352+15113\tAustralia/Sydney\tNew South Wales (most areas)
CN\t+3114+12128\tAsia/Shanghai\tBeijing Time
DE,DK,NO,SE,SJ\t+5230+01322\tEurope/Berlin\tmost of Germany
EG\t+3003+03115\tAfrica/Cairo
GB,GG,IM,JE\t+513030-0000731\tEurope/London
IN\t+2232+08822\tAsia/Kolkata
JP,AU\t+353916+1394441\tAsia/Tokyo\tEyre Bird Observatory
MV,TF\t+0410+07330\tIndian/Maldives\tKerguelen, St Paul I, Amsterdam I
US\t+404251-0740023\tAmerica/New_York\tEastern (most areas)
";
    const ZONE: &str = "\
DE\t+5230+01322\tEurope/Berlin\tmost of Germany
SE\t+5920+01803\tEurope/Stockholm
";

    /// A time zone database of a test's own, gone with the test.
    struct Database(std::path::PathBuf);

    impl Database {
        fn new(name: &str) -> Database {
            let path = std::env::temp_dir().join(format!("region-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            for folder in ["America", "US"] {
                fs::create_dir_all(path.join(folder)).unwrap();
            }
            fs::write(path.join("America/New_York"), "TZif").unwrap();
            symlink("../America/New_York", path.join("US/Eastern")).unwrap();
            fs::write(path.join("zone1970.tab"), ZONE_1970).unwrap();
            fs::write(path.join("zone.tab"), ZONE).unwrap();
            Database(path)
        }
    }

    impl Drop for Database {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// The region of the JSON `value`, which has nothing wrong.
    fn region(value: &Value) -> Region {
        let mut region = Region::default();
        let mut reading = Reading::new("f");
        region.lay(&mut reading, "region", value);
        assert_eq!(reading.into_wrong(), [""; 0]);
        region
    }

    #[test]
    fn the_formats_are_those_of_the_country_of_the_time_zone() {
        let database = Database::new("countries");
        for (zone, language, tag) in [
            ("America/New_York", "en-US", "en-US-u-hc-h12-fw-sun-x-mdy"),
            ("Europe/London", "en-GB", "en-GB-u-hc-h23-fw-mon-x-dmy"),
            ("Europe/Berlin", "de", "de-DE-u-hc-h23-fw-mon-x-dmy"),
            ("Asia/Tokyo", "ja-JP", "ja-JP-u-hc-h23-fw-sun-x-ymd"),
            ("Asia/Kolkata", "hi-IN", "hi-IN-u-hc-h12-fw-sun-x-dmy"),
            ("Africa/Cairo", "ar-EG", "ar-EG-u-hc-h12-fw-sat-x-dmy"),
            ("Asia/Shanghai", "zh-Hans-CN", "zh-Hans-CN-u-hc-h23-fw-mon-x-ymd"),
            ("Australia/Sydney", "en-AU", "en-AU-u-hc-h12-fw-mon-x-dmy"),
            ("Indian/Maldives", "en-US", "en-MV-u-hc-h23-fw-fri-x-dmy"),
            // The person's language need not be the country's.
            ("Europe/Berlin", "en-US", "en-DE-u-hc-h23-fw-mon-x-dmy"),
        ] {
            let country = country_of(&database.0, zone);
            let formats = Formats::of(&Region::default(), language, country.as_deref());
            assert_eq!(formats.tag(), tag, "{zone}");
        }
    }

    #[test]
    fn a_computer_on_utc_has_the_formats_of_iso_8601() {
        let database = Database::new("utc");
        for zone in ["UTC", "Etc/GMT+5", "Mars/Olympus"] {
            assert_eq!(country_of(&database.0, zone), None, "{zone}");
        }
        let formats = Formats::of(&Region::default(), "en-US", None);
        assert_eq!(formats.tag(), "en-US-u-hc-h23-fw-mon-x-ymd");
    }

    #[test]
    fn a_countrys_own_and_old_names_of_a_zone_have_its_country() {
        let database = Database::new("names");
        assert_eq!(country_of(&database.0, "Europe/Stockholm").as_deref(), Some("SE"));
        assert_eq!(country_of(&database.0, "US/Eastern").as_deref(), Some("US"));
        // Without the tables no zone has one.
        assert_eq!(country_of(Path::new("/nowhere"), "Europe/Berlin"), None);
    }

    #[test]
    fn the_time_zone_is_the_one_its_link_names_in_the_database_alone() {
        let database = Database::new("link");
        let link = database.0.join("localtime");
        for (target, zone) in [
            ("/system/resources/zoneinfo/Europe/Berlin", Some("Europe/Berlin")),
            ("/usr/share/zoneinfo/Etc/GMT+5", Some("Etc/GMT+5")),
            ("/system/resources/zoneinfo/../../etc/passwd", None),
            ("/system/resources/zoneinfo", None),
            ("/system/resources/zoneinfo/a\tb", None),
            ("/home/me/zone", None),
        ] {
            let _ = fs::remove_file(&link);
            symlink(target, &link).unwrap();
            assert_eq!(zone_of(&link).as_deref(), zone, "{target}");
        }
        assert_eq!(zone_of(&database.0.join("missing")), None);
    }

    #[test]
    fn what_the_person_chose_goes_before_the_countrys() {
        let chosen = region(&json!({"hours": "24", "date": "year-first", "first_day": "monday"}));
        let formats = Formats::of(&chosen, "en-US", Some("US"));
        assert_eq!(formats.tag(), "en-US-u-hc-h23-fw-mon-x-ymd");
        // One choice leaves the others the country's.
        let chosen = region(&json!({"hours": "24"}));
        let formats = Formats::of(&chosen, "en-US", Some("US"));
        assert_eq!(formats.tag(), "en-US-u-hc-h23-fw-sun-x-mdy");
        let formats = Formats { in_1024s: true, ..formats };
        assert_eq!(formats.tag(), "en-US-u-hc-h23-fw-sun-x-mdy-kib");
        assert_eq!(Formats { date: None, ..formats }.tag(), "en-US-u-hc-h23-fw-sun-x-kib");
    }

    #[test]
    fn a_locale_the_person_chose_has_its_own_countrys_habits_and_its_own_dates() {
        let of = |formats: &str, country| {
            Formats::of(&region(&json!({"formats": formats})), "de-DE", country).tag()
        };
        assert_eq!(of("en-US", Some("DE")), "en-US-u-hc-h12-fw-sun");
        assert_eq!(of("en-US", None), "en-US-u-hc-h12-fw-sun");
        assert_eq!(of("sv", Some("DE")), "sv-u-hc-h23-fw-mon");
        // Its extensions are not the person's choice of hours, which has a
        // key of its own.
        assert_eq!(of("en-GB-u-hc-h12", Some("DE")), "en-GB-u-hc-h23-fw-mon");
        assert_eq!(of("zh-Hant-TW", None), "zh-Hant-TW-u-hc-h12-fw-sun");
    }

    #[test]
    fn the_order_of_a_date_is_known_where_it_is_the_locales_own_too() {
        let order = |formats: &str, country| {
            Formats::of(&region(&json!({"formats": formats})), "de-DE", country).order()
        };
        assert_eq!(order("en-US", None), DateOrder::MonthFirst);
        assert_eq!(order("en-GB", Some("US")), DateOrder::DayFirst);
        assert_eq!(order("zh-Hant-TW", None), DateOrder::YearFirst);
        // Without a country it is the one the language is written with.
        assert_eq!(order("en", Some("DE")), DateOrder::MonthFirst);
        assert_eq!(order("sv", None), DateOrder::YearFirst);
        assert_eq!(order("de", None), DateOrder::DayFirst);
        let chosen = region(&json!({"formats": "en-US", "date": "day-first"}));
        assert_eq!(Formats::of(&chosen, "en-US", None).order(), DateOrder::DayFirst);
    }

    #[test]
    fn a_session_names_the_locale_of_its_formats_unless_it_is_the_c_locale() {
        let of = |set: &[(&str, &str)]| {
            let set: BTreeMap<_, _> = set.iter().map(|(name, value)| (*name, *value)).collect();
            formats_of_session(&|name| set.get(name).map(|value| (*value).to_owned()))
        };
        assert_eq!(of(&[("LANG", "C.UTF-8")]), None);
        assert_eq!(of(&[("LANG", "en_US.UTF-8")]).as_deref(), Some("en-US"));
        let both = [("LANG", "en_US.UTF-8"), ("LC_TIME", "de_DE.UTF-8@euro")];
        assert_eq!(of(&both).as_deref(), Some("de-DE"));
        assert_eq!(of(&[("LANG", "de_DE"), ("LC_ALL", "C")]).as_deref(), Some("de-DE"));
    }

    #[test]
    fn a_choice_that_is_wrong_is_named_and_stays_as_it_was() {
        let mut region = region(&json!({"hours": "12", "first_day": "saturday"}));
        let before = region.clone();
        let mut reading = Reading::new("f");
        let wrong = json!({
            "date": "dmy", "first_day": "sun", "formats": "en_US", "hours": 24, "zone": "UTC",
        });
        region.lay(&mut reading, "region", &wrong);
        region.lay(&mut reading, "region", &json!("en-US"));
        assert_eq!(region, before);
        assert_eq!(
            reading.into_wrong(),
            [
                "f: `region.date` is \"dmy\", not \"month-first\", \"day-first\" or \
                 \"year-first\"",
                "f: `region.first_day` is \"sun\", not \"monday\", \"tuesday\", \"wednesday\", \
                 \"thursday\", \"friday\", \"saturday\" or \"sunday\"",
                "f: `region.formats` is \"en_US\", not a locale such as \"en-US\"",
                "f: `region.hours` is 24, not \"12\" or \"24\"",
                "f: `region.zone` is not a setting windowd knows",
                "f: `region` is not an object",
            ]
        );
    }

    #[test]
    fn no_country_is_in_two_lists_that_exclude_each_other() {
        for (one, other) in [
            (FROM_SUNDAY, FROM_SATURDAY),
            (FROM_SUNDAY, FROM_FRIDAY),
            (FROM_SATURDAY, FROM_FRIDAY),
            (MONTH_FIRST, YEAR_FIRST),
        ] {
            assert_eq!(one.split(' ').find(|country| among(other, country)), None);
        }
        for list in [TWELVE_HOURS, FROM_SUNDAY, FROM_SATURDAY, MONTH_FIRST, YEAR_FIRST] {
            assert!(list.split(' ').all(|country| country.len() == 2), "{list}");
            assert!(list.split(' ').is_sorted(), "{list}");
        }
    }
}
