// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What authd(8) answers sessiond(8) about screen sessions (ADR 1120),
//! and who a login session is (ADR 1121).
//!
//! A screen session is numbered by its login session, which is its
//! keeper's process number: authd answers `screen-session` with `ok N`,
//! and a refusal's words start with what kind of refusal it is
//! ([`ScreenRefusal`]), so that sessiond says the right thing on the
//! person's panel. `tiles` is answered with the tiles in order, each
//! [`Tile::encode`]d and joined by tabs. A `screen-events` connection
//! stays open, and authd writes it [`ScreenEvent`] lines.

use crate::request::{hex, unhex};

/// A tile of the sign-in screen: a person who may be picked there. It
/// tells nothing of whether the account is disabled, ended or managed,
/// which authd says only after a right password (ADR 1110).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tile {
    /// The account's name.
    pub name: String,
    /// Its full name, which may be empty.
    pub full_name: String,
    /// Whether it has a picture.
    pub picture: bool,
    /// The number of its screen session, when it has one.
    pub signed_in: Option<u64>,
    /// Whether it is the guest's.
    pub guest: bool,
    /// Whether its password is empty, so that the panel has a Sign in
    /// button in place of the field: anyone at the screen could sign in
    /// with an empty field, so this tells them nothing more.
    pub open: bool,
    /// Whether the person signs in with a security key or card too, so that
    /// their panel says so (ADR 0990).
    pub key: bool,
}

impl Tile {
    /// Its text: `NAME:FULL NAME:WORDS`, the words being `picture`,
    /// `signed-in=N`, `guest`, `open` and `key` as they hold, spaced. A full name
    /// holds no colon (`check_full_name`); a tab or another control character
    /// in it shows as a space.
    pub fn encode(&self) -> String {
        let full_name: String =
            self.full_name.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
        let mut words = Vec::new();
        if self.picture {
            words.push("picture".to_string());
        }
        if let Some(number) = self.signed_in {
            words.push(format!("signed-in={number}"));
        }
        if self.guest {
            words.push("guest".into());
        }
        if self.open {
            words.push("open".into());
        }
        if self.key {
            words.push("key".into());
        }
        format!("{}:{full_name}:{}", self.name, words.join(" "))
    }

    /// The tile in `text`; a word it does not know is passed over, so
    /// that a later authd may say more.
    pub fn decode(text: &str) -> Option<Tile> {
        let mut fields = text.splitn(3, ':');
        let (name, full_name, words) = (fields.next()?, fields.next()?, fields.next()?);
        if name.is_empty() {
            return None;
        }
        let mut tile = Tile {
            name: name.into(),
            full_name: full_name.into(),
            picture: false,
            signed_in: None,
            guest: false,
            open: false,
            key: false,
        };
        for word in words.split(' ') {
            match word.split_once('=') {
                Some(("signed-in", number)) => tile.signed_in = Some(number.parse().ok()?),
                _ if word == "picture" => tile.picture = true,
                _ if word == "guest" => tile.guest = true,
                _ if word == "open" => tile.open = true,
                _ if word == "key" => tile.key = true,
                _ => {}
            }
        }
        Some(tile)
    }

    /// The tiles in an answer's text, in order.
    pub fn decode_all(text: &str) -> Option<Vec<Tile>> {
        if text.is_empty() {
            return Some(Vec::new());
        }
        text.split('\t').map(Tile::decode).collect()
    }

    /// The text of an answer with `tiles`.
    pub fn encode_all(tiles: &[Tile]) -> String {
        tiles.iter().map(Tile::encode).collect::<Vec<_>>().join("\t")
    }
}

/// Why authd did not open a screen session, or unlock one: the words of
/// a `no` answer, whose first word is the kind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ScreenRefusal {
    /// The name or the password is wrong.
    Wrong {
        /// How long the next try waits, in seconds.
        wait_s: u64,
        /// How many wrong ones came in a row, this one too.
        tries: u32,
    },
    /// The account is disabled or ended, in words: said only after a
    /// right password.
    Closed(String),
    /// Not now: outside a managed account's sign-in hours, at a place it
    /// may not sign in from, or while its time is up, in words.
    NotNow(String),
    /// The password was right, and the account is to choose a new one
    /// first (ADR 1115): `screen-new-password` with this ticket.
    ChangePassword(Vec<u8>),
    /// Too many screen sessions (SES-101), or one for the account is open
    /// or being opened, in words.
    Busy(String),
    /// Anything else, in words.
    Failed(String),
}

impl ScreenRefusal {
    /// Its words.
    pub fn encode(&self) -> String {
        match self {
            ScreenRefusal::Wrong { wait_s, tries } => format!("wrong {wait_s} {tries}"),
            ScreenRefusal::Closed(words) => format!("closed {words}"),
            ScreenRefusal::NotNow(words) => format!("not-now {words}"),
            ScreenRefusal::ChangePassword(ticket) => format!("change-password {}", hex(ticket)),
            ScreenRefusal::Busy(words) => format!("busy {words}"),
            ScreenRefusal::Failed(words) => format!("failed {words}"),
        }
    }

    /// The refusal in a `no` answer's words; words of an older authd, or
    /// of no kind it knows, are [`ScreenRefusal::Failed`].
    pub fn decode(words: &str) -> ScreenRefusal {
        let (kind, rest) = words.split_once(' ').unwrap_or((words, ""));
        match kind {
            "wrong" => {
                let mut numbers = rest.split(' ').map(str::parse::<u64>);
                match (numbers.next(), numbers.next()) {
                    (Some(Ok(wait_s)), Some(Ok(tries))) => ScreenRefusal::Wrong {
                        wait_s,
                        tries: u32::try_from(tries).unwrap_or(u32::MAX),
                    },
                    _ => ScreenRefusal::Failed(words.into()),
                }
            }
            "closed" => ScreenRefusal::Closed(rest.into()),
            "not-now" => ScreenRefusal::NotNow(rest.into()),
            "change-password" => match unhex(rest) {
                Some(ticket) if !ticket.is_empty() => ScreenRefusal::ChangePassword(ticket),
                _ => ScreenRefusal::Failed(words.into()),
            },
            "busy" => ScreenRefusal::Busy(rest.into()),
            "failed" => ScreenRefusal::Failed(rest.into()),
            _ => ScreenRefusal::Failed(words.into()),
        }
    }
}

/// How a screen session ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ended {
    /// It was signed out: sessiond asked, or its first program ended.
    SignedOut,
    /// It was ended forced: by sessiond, or by an administrator.
    Forced,
    /// Its keeper ended, so its desktop cannot go on (SES-102).
    Keeper,
}

impl Ended {
    /// Its word.
    pub fn word(self) -> &'static str {
        match self {
            Ended::SignedOut => "signed-out",
            Ended::Forced => "forced",
            Ended::Keeper => "keeper",
        }
    }

    /// The one with the word `word`.
    pub fn of(word: &str) -> Option<Ended> {
        [Ended::SignedOut, Ended::Forced, Ended::Keeper].into_iter().find(|e| e.word() == word)
    }
}

/// A screen session authd keeps, in its answer to `screen-sessions`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeptScreen {
    /// The session.
    pub number: u64,
    /// The processes of the terminals authd started in it that still run,
    /// the oldest first: sessiond, which tells each window server of them,
    /// has them from here once it started again.
    pub terminals: Vec<u64>,
}

impl KeptScreen {
    /// The answer's words, one for each of `kept`: `412=640,702`, or `412`
    /// for a session with no terminal.
    pub fn encode_all(kept: &[KeptScreen]) -> String {
        let word = |kept: &KeptScreen| {
            let terminals: Vec<String> = kept.terminals.iter().map(u64::to_string).collect();
            let mark = if terminals.is_empty() { "" } else { "=" };
            format!("{}{mark}{}", kept.number, terminals.join(","))
        };
        kept.iter().map(word).collect::<Vec<_>>().join(" ")
    }

    /// The sessions the answer `text` names. A word of another form is
    /// passed over.
    pub fn decode_all(text: &str) -> Vec<KeptScreen> {
        let read = |word: &str| {
            let (number, terminals) = word.split_once('=').unwrap_or((word, ""));
            let terminals = terminals.split(',').filter(|_| !terminals.is_empty());
            Some(KeptScreen {
                number: number.parse().ok()?,
                terminals: terminals.map(str::parse).collect::<Result<_, _>>().ok()?,
            })
        };
        text.split_whitespace().filter_map(read).collect()
    }
}

/// A line authd writes on a `screen-events` connection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ScreenEvent {
    /// A screen session ended: `ended N HOW`.
    Ended {
        /// The session.
        number: u64,
        /// How it ended.
        how: Ended,
    },
    /// The guest's last session is being erased, and the guest cannot
    /// sign in until it is (ADR 1126): `guest-wiping`.
    GuestWiping,
    /// The guest may sign in, or went off: the tiles are to be asked
    /// again (ADR 1126). `guest-ready`.
    GuestReady,
    /// The programs of screen session `number` pause a moment from now, as
    /// its managed person's hours end (ADR 1111), or go on after all, which
    /// [`ScreenEvent::Thawed`] says: `pausing N`.
    Pausing {
        /// The session.
        number: u64,
    },
    /// The managed person of screen session `number` is past their hours
    /// (ADR 1111): sessiond locks it with the time-up screen until
    /// `until`, the second of the Unix clock their hours start again, 0
    /// when nothing today ends it. `frozen N UNTIL`.
    Frozen {
        /// The session.
        number: u64,
        /// When their hours start again.
        until: u64,
    },
    /// The session's person has time again, given or come: `thawed N`.
    Thawed {
        /// The session.
        number: u64,
    },
    /// What the file service of the session's person is doing, for a
    /// sign-out to wait for, as it is their last session (ADR 1222):
    /// `working N WORK`, and `working N` once there is nothing.
    Working {
        /// The session.
        number: u64,
        /// The work, a line of JSON whose words are file-work's
        /// (`allow::Running`), which whoever shows it reads.
        work: Option<String>,
    },
}

impl ScreenEvent {
    /// Its line.
    pub fn encode(&self) -> String {
        match self {
            ScreenEvent::Ended { number, how } => format!("ended {number} {}\n", how.word()),
            ScreenEvent::GuestWiping => "guest-wiping\n".into(),
            ScreenEvent::GuestReady => "guest-ready\n".into(),
            ScreenEvent::Pausing { number } => format!("pausing {number}\n"),
            ScreenEvent::Frozen { number, until } => format!("frozen {number} {until}\n"),
            ScreenEvent::Thawed { number } => format!("thawed {number}\n"),
            ScreenEvent::Working { number, work: None } => format!("working {number}\n"),
            ScreenEvent::Working { number, work: Some(work) } => {
                format!("working {number} {work}\n")
            }
        }
    }

    /// The event in `line`; a line of a kind it does not know is `None`,
    /// for a later authd may say more.
    pub fn decode(line: &str) -> Option<ScreenEvent> {
        let line = line.trim_end_matches('\n');
        if let Some(rest) = line.strip_prefix("working ") {
            let (number, work) = match rest.split_once(' ') {
                Some((number, work)) => (number, Some(work.to_owned())),
                None => (rest, None),
            };
            return Some(ScreenEvent::Working { number: number.parse().ok()?, work });
        }
        let words: Vec<&str> = line.split(' ').collect();
        match words[..] {
            ["ended", number, how] => {
                Some(ScreenEvent::Ended { number: number.parse().ok()?, how: Ended::of(how)? })
            }
            ["guest-wiping"] => Some(ScreenEvent::GuestWiping),
            ["guest-ready"] => Some(ScreenEvent::GuestReady),
            ["pausing", number] => Some(ScreenEvent::Pausing { number: number.parse().ok()? }),
            ["frozen", number, until] => Some(ScreenEvent::Frozen {
                number: number.parse().ok()?,
                until: until.parse().ok()?,
            }),
            ["thawed", number] => Some(ScreenEvent::Thawed { number: number.parse().ok()? }),
            _ => None,
        }
    }
}

/// Who a login session is (ADR 1121), as authd answers `session-of`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoginReport {
    /// The account it acts for.
    pub account: String,
    /// Its kind's name, as `/processes/N/status` gives it: `screen`,
    /// `console`, `ssh`.
    pub kind: String,
    /// Its terminal, as who(1) shows it: `pts/3`, `screen 7`.
    pub terminal: String,
    /// When it started, in seconds since 1970.
    pub started: i64,
    /// For an SSH session, the client's address.
    pub address: Option<String>,
}

impl LoginReport {
    /// Its text: its fields, joined by tabs.
    pub fn encode(&self) -> String {
        let mut fields = vec![
            self.account.clone(),
            self.kind.clone(),
            self.terminal.clone(),
            self.started.to_string(),
        ];
        fields.extend(self.address.clone());
        fields.join("\t")
    }

    /// The report in `text`.
    pub fn decode(text: &str) -> Option<LoginReport> {
        let fields: Vec<&str> = text.split('\t').collect();
        let (account, kind, terminal, started, address) = match fields[..] {
            [account, kind, terminal, started] => (account, kind, terminal, started, None),
            [account, kind, terminal, started, address] => {
                (account, kind, terminal, started, Some(address.to_string()))
            }
            _ => return None,
        };
        Some(LoginReport {
            account: account.into(),
            kind: kind.into(),
            terminal: terminal.into(),
            started: started.parse().ok()?,
            address,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiles_say_who_and_whether_signed_in_and_nothing_else() {
        let tiles = vec![
            Tile {
                name: "ana".into(),
                full_name: "Ana Lima".into(),
                picture: true,
                signed_in: Some(412),
                guest: false,
                open: false,
                key: false,
            },
            Tile {
                name: "bo".into(),
                full_name: String::new(),
                picture: false,
                signed_in: None,
                guest: false,
                open: true,
                key: false,
            },
        ];
        let text = Tile::encode_all(&tiles);
        assert_eq!(text, "ana:Ana Lima:picture signed-in=412\tbo::open");
        assert_eq!(Tile::decode_all(&text), Some(tiles));
        assert_eq!(Tile::decode_all(""), Some(Vec::new()));
    }

    #[test]
    fn a_tab_in_a_full_name_does_not_split_the_tiles() {
        let tile = Tile {
            name: "cy".into(),
            full_name: "Cy\tTab".into(),
            picture: false,
            signed_in: None,
            guest: false,
            open: false,
            key: false,
        };
        let decoded = Tile::decode_all(&Tile::encode_all(&[tile])).unwrap();
        assert_eq!(decoded[0].full_name, "Cy Tab");
    }

    #[test]
    fn a_later_word_on_a_tile_is_passed_over() {
        let tile = Tile::decode("dee:Dee:guest frozen").unwrap();
        assert!(tile.guest);
        assert_eq!(Tile::decode(":nameless:"), None);
        assert_eq!(Tile::decode("ana:Ana:signed-in=x"), None);
    }

    #[test]
    fn each_refusal_reads_back_as_it_was_said() {
        for refusal in [
            ScreenRefusal::Wrong { wait_s: 4, tries: 4 },
            ScreenRefusal::Closed("This account is turned off.".into()),
            ScreenRefusal::NotNow("You can use this computer again at 7:00 AM.".into()),
            ScreenRefusal::ChangePassword(vec![0xab, 0x01]),
            ScreenRefusal::Busy("Too many people are signed in.".into()),
            ScreenRefusal::Failed("cannot start the desktop".into()),
        ] {
            assert_eq!(ScreenRefusal::decode(&refusal.encode()), refusal);
        }
    }

    #[test]
    fn words_of_no_kind_are_a_failure_as_said() {
        let words = "the account alice is disabled";
        assert_eq!(ScreenRefusal::decode(words), ScreenRefusal::Failed(words.into()));
        assert_eq!(ScreenRefusal::decode("wrong soon"), ScreenRefusal::Failed("wrong soon".into()));
        let empty_ticket = ScreenRefusal::decode("change-password ");
        assert_eq!(empty_ticket, ScreenRefusal::Failed("change-password ".into()));
    }

    #[test]
    fn an_ended_line_reads_back() {
        for how in [Ended::SignedOut, Ended::Forced, Ended::Keeper] {
            let event = ScreenEvent::Ended { number: 412, how };
            assert_eq!(ScreenEvent::decode(&event.encode()), Some(event));
        }
        assert_eq!(ScreenEvent::decode("frozen 412\n"), None);
        assert_eq!(ScreenEvent::decode("ended 412 melted\n"), None);
    }

    #[test]
    fn time_up_and_time_again_read_back() {
        let frozen = ScreenEvent::Frozen { number: 412, until: 1_765_000_000 };
        assert_eq!(frozen.encode(), "frozen 412 1765000000\n");
        let thawed = ScreenEvent::Thawed { number: 412 };
        assert_eq!(thawed.encode(), "thawed 412\n");
        let pausing = ScreenEvent::Pausing { number: 412 };
        assert_eq!(pausing.encode(), "pausing 412\n");
        for event in [pausing, frozen, thawed, ScreenEvent::Frozen { number: 7, until: 0 }] {
            assert_eq!(ScreenEvent::decode(&event.encode()), Some(event));
        }
        assert_eq!(ScreenEvent::decode("thawed x\n"), None);
    }

    #[test]
    fn what_holds_a_sign_out_is_passed_on_as_it_was_said() {
        let work = r#"{"what":"Copying 214 files","more":0}"#.to_owned();
        let working = ScreenEvent::Working { number: 412, work: Some(work) };
        assert_eq!(working.encode(), "working 412 {\"what\":\"Copying 214 files\",\"more\":0}\n");
        for event in [working, ScreenEvent::Working { number: 7, work: None }] {
            assert_eq!(ScreenEvent::decode(&event.encode()), Some(event));
        }
        assert_eq!(ScreenEvent::decode("working x {}\n"), None);
    }

    #[test]
    fn the_guests_lines_read_back() {
        assert_eq!(ScreenEvent::GuestWiping.encode(), "guest-wiping\n");
        assert_eq!(ScreenEvent::GuestReady.encode(), "guest-ready\n");
        for event in [ScreenEvent::GuestWiping, ScreenEvent::GuestReady] {
            assert_eq!(ScreenEvent::decode(&event.encode()), Some(event));
        }
        assert_eq!(ScreenEvent::decode("guest-ready 59001\n"), None);
    }

    #[test]
    fn a_login_report_reads_back_with_and_without_an_address() {
        let screen = LoginReport {
            account: "ana".into(),
            kind: "screen".into(),
            terminal: "screen 412".into(),
            started: 1_765_500_000,
            address: None,
        };
        assert_eq!(screen.encode(), "ana\tscreen\tscreen 412\t1765500000");
        assert_eq!(LoginReport::decode(&screen.encode()), Some(screen));
        let ssh = LoginReport {
            account: "bo".into(),
            kind: "ssh".into(),
            terminal: "pts/2".into(),
            started: 1_765_500_100,
            address: Some("192.0.2.7".into()),
        };
        assert_eq!(LoginReport::decode(&ssh.encode()), Some(ssh));
        assert_eq!(LoginReport::decode("ana\tscreen"), None);
    }
}
